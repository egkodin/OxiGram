//! Parts of a chat with a history of their own: a post's comments, a reply
//! thread, a Saved Messages topic (`Data::RepliesList`, `Data::SavedSublist`).

use std::future::Future;

use futures::FutureExt as _;
use td_api::enums::MessageSource;
use td_api::functions::{
    GetMessageThread, GetMessageThreadHistory, GetSavedMessagesTopicHistory, ViewMessages,
};
use td_api::types::{MessageSourceChatHistory, MessageSourceForumTopicHistory, Messages};

use crate::history::{PAGE, Page};
use crate::ids::{ChatId, MessageId};
use crate::message::{Message, Replies, Topic};
use crate::session::{RequestError, Session, done};

/// Which messages a history holds: a whole chat or one topic of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub chat: ChatId,
    pub topic: Option<Topic>,
}

impl From<ChatId> for Key {
    fn from(chat: ChatId) -> Self {
        Self { chat, topic: None }
    }
}

/// A thread as `getMessageThread` tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    /// The thread's own history: for a channel post, in its discussion group.
    pub key: Key,
    /// The messages it starts from, oldest first: the post, or an album.
    pub starters: Vec<Message>,
    pub replies: Option<Replies>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ForumOffset {
    date: i32,
    message: i64,
    topic: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForumTopic {
    pub id: i32,
    pub name: String,
    pub last: Option<Box<Message>>,
    pub unread: i32,
    pub mentions: i32,
    pub reactions: i32,
    pub pinned: bool,
    pub closed: bool,
    pub order: i64,
}

#[derive(Debug)]
pub struct ForumPage {
    pub topics: Vec<ForumTopic>,
    pub next: Option<ForumOffset>,
}

impl Session {
    /// Tells TDLib the user saw `message` in the chat, which reads it and
    /// its mention or reactions; nothing with `Views::Withhold`.
    pub fn view_message(
        &self,
        chat: ChatId,
        message: MessageId,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        self.view_messages(chat.into(), vec![message])
    }

    /// Tells TDLib the user sees `messages` in the chat's history, which
    /// refreshes their views and reactions and reads them; nothing with
    /// `Views::Withhold`.
    pub fn view_messages(
        &self,
        key: Key,
        messages: Vec<MessageId>,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        let request = (self.views() == crate::Views::Report).then(|| {
            self.client().request(&ViewMessages {
                chat_id: key.chat.0,
                message_ids: messages.into_iter().map(|id| id.0).collect(),
                source: Some(Box::new(match key.topic {
                    Some(Topic::Forum(_)) => {
                        MessageSource::ForumTopicHistory(MessageSourceForumTopicHistory {})
                    }
                    _ => MessageSource::ChatHistory(MessageSourceChatHistory {}),
                })),
                force_read: false,
            })
        });
        async move {
            match request {
                Some(request) => done(request.await),
                None => Ok(()),
            }
        }
    }

    pub fn message_forum(
        &self,
        chat: ChatId,
        id: MessageId,
    ) -> impl Future<Output = Result<Option<(i32, String)>, RequestError>> + Send + use<> {
        let message = self.message(chat, id);
        let client = self.client().clone();
        async move {
            let Some(Topic::Forum(forum_topic_id)) = message.await?.topic else {
                return Ok(None);
            };
            let topic = client
                .request(&td_api::functions::GetForumTopic {
                    chat_id: chat.0,
                    forum_topic_id,
                })
                .await?;
            Ok(Some((forum_topic_id, topic.info.name)))
        }
    }

    pub fn forum_topics(
        &self,
        chat: ChatId,
        offset: ForumOffset,
    ) -> impl Future<Output = Result<ForumPage, RequestError>> + Send + use<> {
        self.client()
            .request(&td_api::functions::GetForumTopics {
                chat_id: chat.0,
                query: String::new(),
                offset_date: offset.date,
                offset_message_id: offset.message,
                offset_forum_topic_id: offset.topic,
                limit: 100,
            })
            .map(move |result| {
                let page = result.map_err(RequestError::from)?;
                let next = ForumOffset {
                    date: page.next_offset_date,
                    message: page.next_offset_message_id,
                    topic: page.next_offset_forum_topic_id,
                };
                let topics = page
                    .topics
                    .into_iter()
                    .filter(|t| !t.info.is_hidden)
                    .map(|t| ForumTopic {
                        id: t.info.forum_topic_id,
                        name: t.info.name,
                        last: t.last_message.map(|m| Box::new(Message::from(*m))),
                        unread: t.unread_count,
                        mentions: t.unread_mention_count,
                        reactions: t.unread_reaction_count,
                        pinned: t.is_pinned,
                        closed: t.info.is_closed,
                        order: t.order,
                    })
                    .collect();
                Ok(ForumPage {
                    topics,
                    next: (next != offset && next != ForumOffset::default()).then_some(next),
                })
            })
    }

    /// One page of the messages `key` holds, newest first as TDLib sends them.
    pub fn history_page(
        &self,
        key: Key,
        page: Page,
    ) -> impl Future<Output = Result<Vec<Message>, RequestError>> + Send + use<> {
        let (from_message_id, offset) = page.to_td();
        match key.topic {
            None => self.chat_history(key.chat, page).boxed(),
            Some(Topic::Forum(forum_topic_id)) => self
                .client()
                .request(&td_api::functions::GetForumTopicHistory {
                    chat_id: key.chat.0,
                    forum_topic_id,
                    from_message_id,
                    offset,
                    limit: PAGE,
                })
                .map(messages)
                .boxed(),
            Some(Topic::Thread(root)) => self
                .client()
                .request(&GetMessageThreadHistory {
                    chat_id: key.chat.0,
                    message_id: root.0,
                    from_message_id,
                    offset,
                    limit: PAGE,
                })
                .map(messages)
                .boxed(),
            Some(Topic::Saved(topic)) => self
                .client()
                .request(&GetSavedMessagesTopicHistory {
                    saved_messages_topic_id: topic.0,
                    from_message_id,
                    offset,
                    limit: PAGE,
                })
                .map(messages)
                .boxed(),
        }
    }

    /// The thread of replies to `message`, which for a channel post lives
    /// in the discussion group.
    pub fn message_thread(
        &self,
        chat: ChatId,
        message: MessageId,
    ) -> impl Future<Output = Result<Thread, RequestError>> + Send + use<> {
        self.client()
            .request(&GetMessageThread {
                chat_id: chat.0,
                message_id: message.0,
            })
            .map(|result| {
                let info = result.map_err(RequestError::from)?;
                let mut starters: Vec<Message> =
                    info.messages.into_iter().map(Message::from).collect();
                starters.reverse();
                Ok(Thread {
                    key: Key {
                        chat: ChatId(info.chat_id),
                        topic: Some(Topic::Thread(MessageId(info.message_thread_id))),
                    },
                    starters,
                    replies: info.reply_info.map(|replies| Replies::from(*replies)),
                })
            })
    }
}

fn messages(result: Result<Messages, tg::TdError>) -> Result<Vec<Message>, RequestError> {
    result
        .map(|page| {
            page.messages
                .into_iter()
                .flatten()
                .map(Message::from)
                .collect()
        })
        .map_err(RequestError::from)
}
