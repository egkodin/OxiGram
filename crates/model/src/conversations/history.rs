//! The messages of open chats: loaded in pages (`getChatHistory`) around
//! where the user reads, and kept current by message updates.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;

use futures::FutureExt as _;
use td_api::enums::SearchMessagesFilter;
use td_api::enums::Update;
use td_api::functions::{
    CloseChat, GetChatHistory, GetChatMessageByDate, GetMessage, OpenChat, SearchChatMessages,
};
use td_api::types::FoundChatMessages;
use tg::TdError;

use crate::chats;
use crate::ids::{ChatId, MessageId};
use crate::message::{Content, Message, Replies, Topic, interaction};
use crate::reaction::Reactions;
use crate::scheduled::Scheduled;
use crate::search::FoundMessages;
use crate::session::{RequestError, Session, done};

/// How many messages one page asks for; TDLib may return fewer.
pub const PAGE: i32 = 50;
/// Trim around a known scroll anchor with room for several more pages.
pub const PAGE_WINDOW: usize = 4096;
/// TDLib's answer when no message is that old.
const NOT_FOUND: i32 = 404;

/// The most messages one `searchChatMessages` request returns.
const SEARCH_LIMIT: i32 = 100;

/// Messages the chat counts as unread besides its messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    Mentions,
    Reactions,
}

/// A change to messages that only the history shows.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Change {
    New(Box<Message>),
    Edited {
        chat: ChatId,
        message: MessageId,
        edit_date: i32,
    },
    /// Messages deleted for good; TDLib also reports ones it only dropped
    /// from its cache, which stay.
    Deleted {
        from_cache: bool,
        chat: ChatId,
        messages: Vec<MessageId>,
    },
    /// An outgoing message the server refused, under its new id.
    SendFailed {
        message: Box<Message>,
        old: MessageId,
    },
    /// New view or reply counts.
    Interaction {
        chat: ChatId,
        message: MessageId,
        views: i32,
        replies: Option<Replies>,
        reactions: Option<Reactions>,
    },
    Pinned {
        chat: ChatId,
        message: MessageId,
        is_pinned: bool,
    },
}

/// Which part of a history a page asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// The newest messages.
    Newest,
    /// Messages around `MessageId`, as jumping to the first unread does.
    Around(MessageId),
    /// Messages older than the oldest loaded one.
    Older(MessageId),
    /// Messages newer than the newest loaded one.
    Newer(MessageId),
}

impl Page {
    /// `getChatHistory`'s `from_message_id`, `offset` and `limit`. A
    /// negative offset adds that many newer messages.
    pub(crate) fn to_td(self) -> (i64, i32) {
        match self {
            Self::Newest => (0, 0),
            Self::Around(message) => (message.0, -PAGE / 2),
            Self::Older(message) => (message.0, 0),
            Self::Newer(message) => (message.0, 1 - PAGE),
        }
    }
}

/// Whether more messages exist past one end of what is loaded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Edge {
    #[default]
    More,
    Reached,
}

/// One chat's loaded messages: a single run without gaps, oldest first.
/// A changed message is a new `Arc`, so views can tell what to redraw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    messages: Vec<Arc<Message>>,
    revision: u64,
    // Prevent late page and reply lookups from restoring permanent deletions.
    deleted: HashSet<(ChatId, MessageId)>,
    pending: HashMap<(ChatId, MessageId), Option<Box<Content>>>,
    older: Edge,
    newer: Edge,
    /// Messages outside the loaded run that loaded ones point at: replied
    /// and pinned ones, perhaps in other chats.
    references: HashMap<(ChatId, MessageId), Arc<Message>>,
    /// The chat's pinned messages, oldest first.
    pinned: Vec<MessageId>,
    scheduled: Scheduled,
    /// The topic it holds; new messages outside it stay out.
    topic: Option<Topic>,
}

impl History {
    #[must_use]
    pub fn new(topic: Option<Topic>) -> Self {
        Self {
            topic,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn was_deleted(&self, chat: ChatId, id: MessageId) -> bool {
        self.deleted.contains(&(chat, id))
    }

    pub(crate) fn request_reference(&mut self, chat: ChatId, id: MessageId) {
        self.pending.entry((chat, id)).or_default();
    }

    pub(crate) fn forget(&mut self, chat: ChatId, ids: &[MessageId], local: bool) {
        for &id in ids {
            let known = self.references.remove(&(chat, id)).is_some();
            let pending = self.pending.remove(&(chat, id)).is_some();
            if local || known || pending {
                self.deleted.insert((chat, id));
            }
        }
    }

    /// Borrow the loaded messages in display order without sharing their storage.
    pub fn loaded_messages(&self) -> impl Iterator<Item = &Message> {
        self.messages.iter().map(Arc::as_ref)
    }

    pub fn messages(&self) -> &[Arc<Message>] {
        &self.messages
    }

    #[must_use]
    pub fn message(&self, id: MessageId) -> Option<&Message> {
        self.index(id).ok().map(|index| &*self.messages[index])
    }

    /// The message `id` of `chat`, loaded or referenced.
    #[must_use]
    pub fn find(&self, chat: ChatId, id: MessageId) -> Option<&Message> {
        self.message(id)
            .filter(|message| message.chat == chat)
            .or_else(|| self.references.get(&(chat, id)).map(Arc::as_ref))
    }

    /// Drops the loaded run, keeping references, so a page elsewhere can
    /// start a new one.
    pub fn clear_messages(&mut self) {
        self.revision += 1;
        self.messages.clear();
        self.older = Edge::More;
        self.newer = Edge::More;
    }

    #[must_use]
    pub fn pinned(&self) -> &[MessageId] {
        &self.pinned
    }

    /// The pinned messages of `chat` that are loaded or referenced, oldest
    /// first.
    #[must_use]
    pub fn pinned_list(&self, chat: ChatId) -> Vec<Arc<Message>> {
        self.pinned
            .iter()
            .filter_map(|&id| match self.index(id) {
                Ok(index) => Some(Arc::clone(&self.messages[index])),
                Err(_) => self.references.get(&(chat, id)).cloned(),
            })
            .collect()
    }

    /// Replaces the pinned messages with loaded ones, keeping them as
    /// references so the pinned bar can show them.
    /// The chat's scheduled messages, once the section loaded them.
    #[must_use]
    pub fn scheduled(&self) -> &[Arc<Message>] {
        self.scheduled.messages()
    }

    fn in_forum_scope(&self, message: &Message) -> bool {
        !matches!(self.topic, Some(Topic::Forum(_))) || message.topic == self.topic
    }

    pub(crate) fn set_scheduled(&mut self, mut messages: Vec<Message>) {
        messages.retain(|message| self.in_forum_scope(message));
        self.revision += 1;
        self.scheduled.set(messages);
    }

    pub fn set_pinned(&mut self, messages: Vec<Message>) {
        self.revision += 1;
        let mut ids: Vec<MessageId> = messages
            .iter()
            .filter(|m| !self.was_deleted(m.chat, m.id))
            .map(|message| message.id)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        self.pinned = ids;
        for message in messages {
            self.add_reference(message);
        }
    }

    pub fn add_reference(&mut self, mut message: Message) {
        if let Some(Some(content)) = self.pending.remove(&(message.chat, message.id)) {
            message.content = *content;
        }
        if self.was_deleted(message.chat, message.id) {
            return;
        }
        self.references
            .insert((message.chat, message.id), Arc::new(message));
    }

    /// Whether the newest message is loaded, so new ones join the end.
    #[must_use]
    pub fn has_newest(&self) -> bool {
        self.newer == Edge::Reached
    }

    /// Whether the oldest message is loaded.
    #[must_use]
    pub fn has_oldest(&self) -> bool {
        self.older == Edge::Reached
    }

    /// The page that loads older messages, unless the first one is loaded.
    #[must_use]
    pub fn older_page(&self) -> Option<Page> {
        let oldest = self.messages.first()?;
        (self.older == Edge::More).then_some(Page::Older(oldest.id))
    }

    /// The page that loads newer messages, unless the newest is loaded.
    #[must_use]
    pub fn newer_page(&self) -> Option<Page> {
        let newest = self.messages.last()?;
        (self.newer == Edge::More).then_some(Page::Newer(newest.id))
    }

    /// Adds a loaded page. A page that brings nothing past an end it asked
    /// for marks that end reached.
    pub fn add_page(&mut self, page: Page, mut messages: Vec<Message>) {
        self.revision += 1;
        messages.retain(|m| !self.was_deleted(m.chat, m.id) && self.in_forum_scope(m));
        let (oldest, newest) = match (self.messages.first(), self.messages.last()) {
            (Some(first), Some(last)) => (first.id, last.id),
            _ => match page {
                Page::Around(id) | Page::Older(id) | Page::Newer(id) => (id, id),
                Page::Newest => (MessageId(i64::MAX), MessageId(i64::MAX)),
            },
        };
        let brings_older = messages.iter().any(|message| message.id < oldest);
        let brings_newer = messages.iter().any(|message| message.id > newest);
        match page {
            Page::Newest => {
                self.newer = Edge::Reached;
                if messages.is_empty() {
                    self.older = Edge::Reached;
                }
            }
            Page::Older(_) if !brings_older => self.older = Edge::Reached,
            Page::Newer(_) if !brings_newer => self.newer = Edge::Reached,
            Page::Around(_) | Page::Older(_) | Page::Newer(_) => {}
        }
        // Insert a strictly older page in one shift instead of one shift per row.
        if messages.iter().all(|m| m.id < oldest) {
            messages.sort_by_key(|m| m.id);
            messages.dedup_by_key(|m| m.id);
            self.messages
                .splice(..0, messages.into_iter().map(Arc::new));
        } else {
            for message in messages {
                self.insert(message);
            }
        }
    }

    /// The reader may already have moved away from the requested page.
    /// Keep the visible run and make both discarded ranges reloadable.
    pub(crate) fn trim_around(&mut self, anchor: MessageId) {
        const RETAIN: usize = PAGE_WINDOW - 256;
        if self.messages.len() <= PAGE_WINDOW {
            return;
        }
        let Ok(at) = self.index(anchor) else {
            return;
        };
        let start = at
            .saturating_sub(RETAIN / 2)
            .min(self.messages.len() - RETAIN);
        if start + RETAIN < self.messages.len() {
            self.messages.truncate(start + RETAIN);
            self.newer = Edge::More;
        }
        if start > 0 {
            self.messages.drain(..start);
            self.older = Edge::More;
        }
        self.revision += 1;
        let replies: HashSet<_> = self
            .messages
            .iter()
            .filter_map(|m| m.reply_to.as_ref().map(|r| (r.chat, r.message)))
            .collect();
        self.references
            .retain(|pair, _| replies.contains(pair) || self.pinned.binary_search(&pair.1).is_ok());
    }

    fn index(&self, id: MessageId) -> Result<usize, usize> {
        self.messages
            .binary_search_by_key(&id, |message| message.id)
    }

    fn insert(&mut self, message: Message) {
        match self.index(message.id) {
            Ok(index) if *self.messages[index] == message => {}
            Ok(index) => self.messages[index] = Arc::new(message),
            Err(index) => self.messages.insert(index, Arc::new(message)),
        }
    }

    fn remove(&mut self, id: MessageId) {
        if let Ok(index) = self.index(id) {
            self.messages.remove(index);
        }
    }

    fn update(&mut self, id: MessageId, change: impl FnOnce(&mut Message)) {
        if let Ok(index) = self.index(id) {
            change(Arc::make_mut(&mut self.messages[index]));
        }
    }

    /// Replaces a sent or failed message, which TDLib gives a new id.
    fn replace(&mut self, old: MessageId, message: Message) {
        if self.index(old).is_ok() {
            self.remove(old);
            self.insert(message);
        }
    }

    pub(crate) fn apply(&mut self, change: Change) {
        self.revision += 1;
        match change {
            Change::New(message) | Change::SendFailed { message, .. }
                if !self.in_forum_scope(&message) => {}
            Change::New(message) if message.schedule.is_some() => self.scheduled.upsert(*message),
            Change::SendFailed { message, old } if message.schedule.is_some() => {
                self.scheduled.replace(old, *message);
            }
            Change::New(message) => {
                if self.has_newest() && self.topic.is_none_or(|topic| message.topic == Some(topic))
                {
                    self.insert(*message);
                }
            }
            Change::Edited {
                message, edit_date, ..
            } => self.update(message, |message| message.edit_date = edit_date),
            Change::Deleted { messages, chat, .. } => {
                self.forget(chat, &messages, true);
                self.scheduled.remove_all(&messages);
                self.pinned.retain(|id| !messages.contains(id));
                for id in messages {
                    self.remove(id);
                }
            }
            Change::SendFailed { message, old } => self.replace(old, *message),
            Change::Interaction {
                message,
                views,
                replies,
                reactions,
                ..
            } => self.update(message, |message| {
                message.views = views;
                message.replies = replies;
                message.reactions = reactions;
            }),
            Change::Pinned {
                message, is_pinned, ..
            } => match (self.pinned.binary_search(&message), is_pinned) {
                (Err(index), true) => self.pinned.insert(index, message),
                (Ok(index), false) => {
                    self.pinned.remove(index);
                }
                _ => {}
            },
        }
    }

    /// The chat list changes that touch messages.
    pub(crate) fn observe(&mut self, owner: ChatId, change: &chats::Change) {
        if let chats::Change::MessageContent {
            chat,
            message,
            content,
        } = change
        {
            if let Some(pending) = self.pending.get_mut(&(*chat, *message)) {
                *pending = Some(content.clone());
            }
            if let Some(reference) = self.references.get_mut(&(*chat, *message)) {
                Arc::make_mut(reference).content = (**content).clone();
            }
        }
        let affects_run = match change {
            chats::Change::MessageContent { chat, .. }
            | chats::Change::ContentOpened { chat, .. } => *chat == owner,
            chats::Change::MessageSent { message, .. } => message.chat == owner,
            chats::Change::Poll(_) => true,
            _ => false,
        };
        if !affects_run {
            return;
        }
        self.revision += 1;
        match change {
            chats::Change::MessageContent {
                message, content, ..
            } => {
                let content: &Content = content;
                self.scheduled.update_content(*message, content);
                self.update(*message, |message| message.content = content.clone());
            }
            chats::Change::MessageSent { message, old } => {
                if message.schedule.is_some() {
                    self.scheduled.replace(*old, Message::clone(message));
                }
                self.replace(*old, Message::clone(message));
            }
            chats::Change::Poll(poll) => {
                for message in &mut self.messages {
                    if matches!(&message.content, Content::Poll(old) if old.id == poll.id) {
                        Arc::make_mut(message).content = Content::Poll(poll.clone());
                    }
                }
            }
            chats::Change::ContentOpened { message, .. } => {
                self.update(*message, |message| {
                    message.content = message.content.opened()
                });
            }
            _ => {}
        }
    }
}

impl Change {
    /// The chat the change is about.
    #[must_use]
    pub fn chat(&self) -> ChatId {
        match self {
            Self::New(message) | Self::SendFailed { message, .. } => message.chat,
            Self::Edited { chat, .. }
            | Self::Deleted { chat, .. }
            | Self::Interaction { chat, .. }
            | Self::Pinned { chat, .. } => *chat,
        }
    }

    pub(crate) fn from_update(update: Update) -> Result<Self, Update> {
        Ok(match update {
            Update::NewMessage(update) => Self::New(Box::new(Message::from(*update.message))),
            Update::MessageEdited(update) => Self::Edited {
                chat: ChatId(update.chat_id),
                message: MessageId(update.message_id),
                edit_date: update.edit_date,
            },
            Update::DeleteMessages(update) if update.is_permanent => Self::Deleted {
                from_cache: update.from_cache,
                chat: ChatId(update.chat_id),
                messages: update.message_ids.into_iter().map(MessageId).collect(),
            },
            Update::MessageSendFailed(update) => Self::SendFailed {
                message: Box::new(Message::from(*update.message)),
                old: MessageId(update.old_message_id),
            },
            Update::MessageInteractionInfo(update) => {
                let (views, replies, reactions) = interaction(update.interaction_info);
                Self::Interaction {
                    chat: ChatId(update.chat_id),
                    message: MessageId(update.message_id),
                    views,
                    replies,
                    reactions,
                }
            }
            Update::MessageIsPinned(update) => Self::Pinned {
                chat: ChatId(update.chat_id),
                message: MessageId(update.message_id),
                is_pinned: update.is_pinned,
            },
            other => return Err(other),
        })
    }
}

impl Session {
    /// One page of `chat`'s history, newest first as TDLib sends it.
    pub fn chat_history(
        &self,
        chat: ChatId,
        page: Page,
    ) -> impl Future<Output = Result<Vec<Message>, RequestError>> + Send + use<> {
        let (from, offset) = page.to_td();
        self.client()
            .request(&GetChatHistory {
                chat_id: chat.0,
                from_message_id: from,
                offset,
                limit: PAGE,
                only_local: false,
            })
            .map(|result| {
                result
                    .map(|page| {
                        page.messages
                            .into_iter()
                            .flatten()
                            .map(Message::from)
                            .collect()
                    })
                    .map_err(RequestError::from)
            })
    }

    /// `chat`'s pinned messages, newest first.
    // shortcut: only the newest 100 pins; page with next_from_message_id when a chat has more.
    pub fn pinned_messages(
        &self,
        chat: ChatId,
    ) -> impl Future<Output = Result<Vec<Message>, RequestError>> + Send + use<> {
        self.filtered_messages(
            chat,
            SearchMessagesFilter::Pinned(td_api::types::SearchMessagesFilterPinned {}),
        )
    }

    /// `chat`'s unread mentions or reactions, newest first.
    // shortcut: only the newest 100; the oldest beyond them waits until these are read.
    pub fn unread_messages(
        &self,
        chat: ChatId,
        unread: Unread,
    ) -> impl Future<Output = Result<Vec<Message>, RequestError>> + Send + use<> {
        let filter = match unread {
            Unread::Mentions => SearchMessagesFilter::UnreadMention(
                td_api::types::SearchMessagesFilterUnreadMention {},
            ),
            Unread::Reactions => SearchMessagesFilter::UnreadReaction(
                td_api::types::SearchMessagesFilterUnreadReaction {},
            ),
        };
        self.filtered_messages(chat, filter)
    }

    /// Messages of `chat` containing `query`, newest first, and about how
    /// many match in all (`ComposeSearch`).
    // shortcut: the newest 100 matches; tdesktop loads more as the user steps past them.
    pub fn search_chat(
        &self,
        chat: ChatId,
        query: String,
    ) -> impl Future<Output = Result<FoundMessages, RequestError>> + Send + use<> {
        self.search_chat_messages(chat, query, None)
            .map(|result| result.map(FoundMessages::from))
    }

    fn filtered_messages(
        &self,
        chat: ChatId,
        filter: SearchMessagesFilter,
    ) -> impl Future<Output = Result<Vec<Message>, RequestError>> + Send + use<> {
        self.search_chat_messages(chat, String::new(), Some(filter))
            .map(|result| {
                result.map(|found| found.messages.into_iter().map(Message::from).collect())
            })
    }

    fn search_chat_messages(
        &self,
        chat: ChatId,
        query: String,
        filter: Option<SearchMessagesFilter>,
    ) -> impl Future<Output = Result<FoundChatMessages, RequestError>> + Send + use<> {
        self.client()
            .request(&SearchChatMessages {
                chat_id: chat.0,
                topic_id: None,
                query,
                sender_id: None,
                from_message_id: 0,
                offset: 0,
                limit: SEARCH_LIMIT,
                filter: filter.map(Box::new),
            })
            .map(|result| result.map_err(RequestError::from))
    }

    /// The last message of `chat` sent before `date` (Unix time); none when
    /// the chat starts later, as a jump to a day needs.
    pub fn message_before(
        &self,
        chat: ChatId,
        date: i64,
    ) -> impl Future<Output = Result<Option<MessageId>, RequestError>> + Send + use<> {
        self.client()
            .request(&GetChatMessageByDate {
                chat_id: chat.0,
                date: i32::try_from(date - 1).unwrap_or(i32::MAX),
            })
            .map(|result| match result {
                Ok(message) => Ok(Some(MessageId(message.id))),
                Err(TdError::Td {
                    code: NOT_FOUND, ..
                }) => Ok(None),
                Err(error) => Err(RequestError::from(error)),
            })
    }

    /// Tells TDLib the user looks at `chat`, so it sends view counts and
    /// other changes only open chats get.
    pub fn open_chat(
        &self,
        chat: ChatId,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        self.client()
            .request(&OpenChat { chat_id: chat.0 })
            .map(done)
    }

    /// One message, as a reply or a pin points at it.
    pub fn message(
        &self,
        chat: ChatId,
        message: MessageId,
    ) -> impl Future<Output = Result<Message, RequestError>> + Send + use<> {
        self.client()
            .request(&GetMessage {
                chat_id: chat.0,
                message_id: message.0,
            })
            .map(|result| result.map(Message::from).map_err(RequestError::from))
    }

    pub fn close_chat(
        &self,
        chat: ChatId,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        self.client()
            .request(&CloseChat { chat_id: chat.0 })
            .map(done)
    }
}

impl From<FoundChatMessages> for FoundMessages {
    fn from(found: FoundChatMessages) -> Self {
        Self {
            total_count: found.total_count,
            messages: found.messages.into_iter().map(Message::from).collect(),
            next_offset: (found.next_from_message_id != 0)
                .then(|| found.next_from_message_id.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::UserId;
    use crate::message::Sender;
    use crate::text::FormattedText;

    fn message(id: i64) -> Message {
        Message::new(
            MessageId(id),
            ChatId(1),
            Sender::User(UserId(2)),
            Content::text(FormattedText::plain(id.to_string())),
        )
    }

    fn ids(history: &History) -> Vec<i64> {
        history
            .messages()
            .iter()
            .map(|message| message.id.0)
            .collect()
    }

    fn page(ids: impl IntoIterator<Item = i64>) -> Vec<Message> {
        ids.into_iter().map(message).collect()
    }

    #[test]
    fn a_late_older_page_never_evicts_the_scroll_anchor() {
        let mut h = History::default();
        h.add_page(Page::Newest, (1..=10_000).map(message).collect());
        h.add_page(Page::Older(MessageId(1)), page([1, 0]));
        h.trim_around(MessageId(9000));
        assert!(h.messages.len() <= PAGE_WINDOW);
        assert!(h.message(MessageId(9000)).is_some());
        assert!(h.has_newest());
        assert!(h.older_page().is_some());
        let mut h = History::default();
        h.add_page(Page::Newest, (1..=10_000).map(message).collect());
        h.trim_around(MessageId(5000));
        assert!(h.message(MessageId(5000)).is_some());
        assert!(h.older_page().is_some());
        assert!(h.newer_page().is_some());
    }

    #[test]
    fn comments_are_unread_only_after_the_user_read_some() {
        let replies = |last_read, last| Replies {
            last_read: MessageId(last_read),
            last: MessageId(last),
            ..Replies::default()
        };
        assert!(replies(60, 70).has_unread());
        assert!(!replies(70, 70).has_unread());
        assert!(!replies(0, 70).has_unread(), "never opened");
    }

    #[test]
    fn a_thread_takes_only_its_own_new_messages() {
        let root = MessageId(10);
        let mut thread = History::new(Some(Topic::Thread(root)));
        thread.add_page(Page::Newest, page([20]));
        let mut reply = message(30);
        reply.topic = Some(Topic::Thread(root));
        thread.apply(Change::New(Box::new(message(25))));
        thread.apply(Change::New(Box::new(reply)));
        assert_eq!(ids(&thread), [20, 30]);
        let mut chat = History::default();
        chat.add_page(Page::Newest, page([20]));
        chat.apply(Change::New(Box::new(message(25))));
        assert_eq!(ids(&chat), [20, 25], "the whole chat takes every message");
    }

    #[test]
    fn forum_pages_and_updates_stay_in_the_selected_topic() {
        let topic = Some(Topic::Forum(22));
        let mut history = History::new(topic);
        let mut first = message(1);
        first.topic = topic;
        let mut other = message(2);
        other.topic = Some(Topic::Forum(23));
        history.add_page(Page::Newest, vec![other.clone(), first]);
        history.apply(Change::New(Box::new(other)));
        let mut next = message(3);
        next.topic = topic;
        history.apply(Change::New(Box::new(next)));
        assert_eq!(ids(&history), [1, 3]);
    }

    #[test]
    fn scheduled_messages_stay_out_of_the_history() {
        let mut history = History::default();
        history.add_page(Page::Newest, page([20]));
        let mut later = message(30);
        later.schedule = Some(crate::message::Schedule::At(1_900_000_000));
        history.apply(Change::New(Box::new(later)));
        assert_eq!(ids(&history), [20]);
    }

    #[test]
    fn pages_merge_in_order_and_mark_the_ends() {
        let mut history = History::default();
        history.add_page(Page::Newest, page([30, 20]));
        assert!(history.has_newest());
        assert_eq!(history.newer_page(), None);
        assert_eq!(history.older_page(), Some(Page::Older(MessageId(20))));
        // TDLib repeats the anchor message.
        history.add_page(Page::Older(MessageId(20)), page([20, 10]));
        assert_eq!(ids(&history), [10, 20, 30]);
        history.add_page(Page::Older(MessageId(10)), page([10]));
        assert_eq!(history.older_page(), None);
    }

    #[test]
    fn a_page_around_a_message_loads_both_ways() {
        let mut history = History::default();
        history.add_page(Page::Around(MessageId(20)), page([30, 20, 10]));
        assert!(!history.has_newest());
        history.apply(Change::New(Box::new(message(40))));
        assert_eq!(ids(&history), [10, 20, 30], "a gap would open");
        assert_eq!(history.newer_page(), Some(Page::Newer(MessageId(30))));
        history.add_page(Page::Newer(MessageId(30)), page([40, 30]));
        history.add_page(Page::Newer(MessageId(40)), page([40]));
        assert!(history.has_newest());
        history.apply(Change::New(Box::new(message(50))));
        assert_eq!(ids(&history), [10, 20, 30, 40, 50]);
    }

    #[test]
    fn updates_edit_replace_and_delete_messages() {
        let mut history = History::default();
        history.add_page(Page::Newest, page([3, 2, 1]));
        history.observe(
            ChatId(1),
            &chats::Change::MessageSent {
                message: Box::new(message(10)),
                old: MessageId(2),
            },
        );
        assert_eq!(ids(&history), [1, 3, 10]);
        history.apply(Change::Edited {
            chat: ChatId(1),
            message: MessageId(3),
            edit_date: 7,
        });
        assert_eq!(history.message(MessageId(3)).map(|m| m.edit_date), Some(7));
        history.apply(Change::Deleted {
            from_cache: false,
            chat: ChatId(1),
            messages: vec![MessageId(1), MessageId(99)],
        });
        assert_eq!(ids(&history), [3, 10]);
    }

    #[test]
    fn pins_stay_sorted_and_follow_updates() {
        let mut history = History::default();
        history.set_pinned(page([30, 10, 20]));
        assert_eq!(
            history.pinned(),
            [MessageId(10), MessageId(20), MessageId(30)]
        );
        assert!(history.find(ChatId(1), MessageId(20)).is_some());
        let pin = |id, is_pinned| Change::Pinned {
            chat: ChatId(1),
            message: MessageId(id),
            is_pinned,
        };
        history.apply(pin(25, true));
        history.apply(pin(25, true));
        history.apply(pin(10, false));
        history.apply(Change::Deleted {
            from_cache: false,
            chat: ChatId(1),
            messages: vec![MessageId(30)],
        });
        assert_eq!(history.pinned(), [MessageId(20), MessageId(25)]);
        let listed: Vec<i64> = history
            .pinned_list(ChatId(1))
            .iter()
            .map(|message| message.id.0)
            .collect();
        assert_eq!(listed, [20], "a pin never loaded is not listed");
    }
}
