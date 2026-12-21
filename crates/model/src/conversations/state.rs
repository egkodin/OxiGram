use std::collections::HashMap;

use super::event::{ConnectionState, Event, UnreadMessages};
use crate::auth::{self, Terms, TermsId};
use crate::chats::{ChatDirectory, Chats};
use crate::downloads::Downloads;
use crate::history::{History, Page};
use crate::ids::{ChatId, UserId};
use crate::message::Message;
use crate::thread::Key;

/// Everything the UI shows, built only from [`Event`]s.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub auth: auth::State,
    /// Updated terms of service waiting for the user.
    pub terms_update: Option<(TermsId, Terms)>,
    pub connection: ConnectionState,
    /// The language pack TDLib suggests for the system language; empty when
    /// there is none.
    pub suggested_language: String,
    chats: Chats,
    /// The signed-in user, once TDLib told.
    pub me: Option<UserId>,
    /// The download list's progress, for the bar under the chat list.
    pub downloads: Downloads,
    /// Unread messages in the main list, for other accounts' badges.
    pub unread_messages: UnreadMessages,
    /// The messages of open chats; others get none, so memory stays flat.
    histories: HashMap<Key, History>,
}

impl State {
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Auth(state) => {
                if !state.is_signed_in() {
                    self.terms_update = None;
                }
                // A new client sends every chat again.
                if matches!(
                    state,
                    auth::State::LoggingOut | auth::State::Closing | auth::State::Closed
                ) {
                    self.chats = Chats::default();
                    self.histories.clear();
                    self.downloads = Downloads::default();
                    self.unread_messages = UnreadMessages::default();
                    self.me = None;
                }
                self.auth = state;
            }
            Event::TermsUpdate { id, terms } => self.terms_update = Some((id, terms)),
            Event::Connection(connection) => self.connection = connection,
            Event::SuggestedLanguage(language) => self.suggested_language = language,
            Event::Me(user) => self.me = Some(user),
            Event::Chats(change) => {
                for (key, history) in &mut self.histories {
                    history.observe(key.chat, &change);
                }
                self.chats.apply(change);
            }
            Event::DesktopNotifications(_)
            | Event::DesktopReactionSettings(_)
            | Event::GenerateRound(_) => {}
            Event::Downloads(change) => self.downloads.apply(change),
            Event::UnreadMessages(unread) => self.unread_messages = unread,
            Event::Messages(change) => {
                let chat = change.chat();
                for (key, history) in &mut self.histories {
                    if key.chat == chat {
                        history.apply(change.clone());
                    } else if let crate::history::Change::Deleted { messages, .. } = &change {
                        history.forget(chat, messages, false);
                    }
                }
            }
        }
    }

    /// Chat queries see the same updates as the account's history.
    pub fn chats(&self) -> ChatDirectory<'_> {
        self.chats.directory()
    }

    /// Account-bound data is available only after authorization for this user.
    #[must_use]
    pub fn is_signed_in_as(&self, user: UserId) -> bool {
        self.auth.is_signed_in() && self.me == Some(user)
    }

    /// The signed-in user once both their ID and profile have arrived.
    pub fn current_user(&self) -> Option<&crate::user::User> {
        self.me.and_then(|id| self.chats().user(id))
    }

    #[must_use]
    pub fn history(&self, key: Key) -> Option<&History> {
        self.histories.get(&key)
    }

    /// Whether any history of `chat` is open, its topics' included.
    #[must_use]
    pub fn is_chat_open(&self, chat: ChatId) -> bool {
        self.histories.keys().any(|key| key.chat == chat)
    }

    /// Starts keeping `key`'s messages, empty until a page loads.
    pub fn open_history(&mut self, key: Key) {
        self.histories
            .entry(key)
            .or_insert_with(|| History::new(key.topic));
    }

    pub fn close_history(&mut self, key: Key) {
        self.histories.remove(&key);
        if self.histories.is_empty() {
            self.chats.trim_files();
        }
    }

    /// Adds a loaded page to an open chat's history.
    pub fn add_history_page(&mut self, key: Key, page: Page, messages: Vec<Message>) {
        if let Some(history) = self.histories.get_mut(&key) {
            history.add_page(page, messages);
        }
    }

    pub fn trim_history(&mut self, key: Key, anchor: crate::MessageId) {
        if let Some(history) = self.histories.get_mut(&key) {
            history.trim_around(anchor);
        }
    }

    /// Empties an open chat's history before a jump loads another part.
    pub fn clear_history(&mut self, key: Key) {
        if let Some(history) = self.histories.get_mut(&key) {
            history.clear_messages();
        }
    }

    /// Sets an open chat's pinned messages.
    pub fn set_pinned(&mut self, key: Key, messages: Vec<Message>) {
        if let Some(history) = self.histories.get_mut(&key) {
            history.set_pinned(messages);
        }
    }

    /// Sets an open chat's scheduled messages.
    pub fn set_scheduled(&mut self, key: Key, messages: Vec<Message>) {
        if let Some(history) = self.histories.get_mut(&key) {
            history.set_scheduled(messages);
        }
    }

    pub fn request_reference(&mut self, key: Key, chat: ChatId, id: crate::MessageId) {
        if let Some(history) = self.histories.get_mut(&key) {
            history.request_reference(chat, id);
        }
    }

    /// Keeps a message that `chat`'s history points at.
    pub fn add_reference(&mut self, key: Key, message: Message) {
        if let Some(history) = self.histories.get_mut(&key) {
            history.add_reference(message);
        }
    }

    /// Forgets the terms update once the user accepted it; TDLib sends no
    /// update for that.
    pub fn accept_terms(&mut self, id: &TermsId) {
        if self
            .terms_update
            .as_ref()
            .is_some_and(|(pending, _)| pending == id)
        {
            self.terms_update = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_data_requires_a_matching_authorized_user() {
        let mut state = State::default();
        let owner = UserId(7);
        state.apply(Event::Me(owner));
        assert!(!state.is_signed_in_as(owner));
        state.apply(Event::Auth(auth::State::Ready));
        assert!(state.is_signed_in_as(owner));
        assert!(!state.is_signed_in_as(UserId(8)));
        state.apply(Event::Auth(auth::State::LoggingOut));
        assert!(!state.is_signed_in_as(owner));
    }

    #[test]
    fn deleted_replies_cannot_return_from_another_chat_or_late_page() {
        use crate::{
            MessageId,
            history::Change,
            message::{Content, Sender},
        };
        let mut state = State::default();
        let chat = ChatId(1);
        let id = MessageId(3);
        let msg = Message::new(id, chat, Sender::User(UserId(1)), Content::Unsupported);
        for key in [chat.into(), ChatId(2).into()] {
            state.open_history(key);
            state.add_reference(key, msg.clone());
        }
        state.add_history_page(chat.into(), Page::Newest, vec![msg.clone()]);
        state.apply(Event::Messages(Change::Deleted {
            from_cache: false,
            chat,
            messages: vec![id],
        }));
        state.add_history_page(chat.into(), Page::Newest, vec![msg.clone()]);
        for key in [chat.into(), ChatId(2).into()] {
            state.add_reference(key, msg.clone());
            assert!(state.history(key).unwrap().find(chat, id).is_none());
        }
    }

    #[test]
    fn cross_chat_edits_win_over_an_older_lookup_result() {
        use crate::{
            MessageId,
            message::{Content, Sender},
        };
        let mut state = State::default();
        let owner = ChatId(1);
        let other = ChatId(2);
        let id = MessageId(3);
        state.open_history(owner.into());
        let message = |chat| Message::new(id, chat, Sender::User(UserId(1)), Content::Unsupported);
        state.add_history_page(owner.into(), Page::Newest, vec![message(owner)]);
        state.request_reference(owner.into(), other, id);
        let edited = Content::Text {
            text: Default::default(),
            preview: None,
        };
        state.apply(Event::Chats(crate::chats::Change::MessageContent {
            chat: other,
            message: id,
            content: Box::new(edited.clone()),
        }));
        state.add_reference(owner.into(), message(other));
        let history = state.history(owner.into()).unwrap();
        assert_eq!(history.find(other, id).unwrap().content, edited);
        assert_eq!(
            history.find(owner, id).unwrap().content,
            Content::Unsupported
        );
    }

    #[test]
    fn signing_out_drops_a_pending_terms_update() {
        let mut state = State::default();
        state.apply(Event::Auth(auth::State::Ready));
        let id = TermsId("1".to_owned());
        state.apply(Event::TermsUpdate {
            id: id.clone(),
            terms: Terms::default(),
        });
        assert!(state.terms_update.is_some());
        state.apply(Event::Auth(auth::State::LoggingOut));
        assert_eq!(state.terms_update, None);
        assert_eq!(state.auth, auth::State::LoggingOut);
    }

    #[test]
    fn accepting_clears_only_the_matching_terms() {
        let mut state = State::default();
        state.apply(Event::Auth(auth::State::Ready));
        state.apply(Event::TermsUpdate {
            id: TermsId("2".to_owned()),
            terms: Terms::default(),
        });
        state.accept_terms(&TermsId("1".to_owned()));
        assert!(state.terms_update.is_some());
        state.accept_terms(&TermsId("2".to_owned()));
        assert_eq!(state.terms_update, None);
    }
}
