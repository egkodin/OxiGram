//! Child histories for forum topics and post discussions.

mod forum;
pub(in crate::history) use forum::Forum;

use std::sync::Arc;

use gpui::{AnyElement, Context, Entity, FocusHandle, IntoElement as _, Window};
use i18n::key;
use model::message::Message;
use model::thread::Thread;

use crate::Store;
use crate::history::{HistoryEvent, HistoryView, top_bar};
use crate::lang::plural_count;
use crate::lang::{strings, tr};
use crate::layers::Layers;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Section {
    Comments(Box<Thread>),
    Forum {
        chat: model::ChatId,
        topic: i32,
        title: String,
        target: Option<model::MessageId>,
    },
}

/// What a thread shows over its replies.
#[derive(Debug, Clone)]
pub(in crate::history) struct ThreadHead {
    /// The post, or its album, oldest first.
    starters: Vec<Arc<Message>>,
    // shortcut: the count as of opening; follows new comments with the replies list's full count (M4, sending).
    count: i32,
}

impl HistoryView {
    pub(crate) fn section(
        store: Entity<Store>,
        layers: Entity<Layers>,
        section: &Section,
        focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let key = match section {
            Section::Comments(thread) => thread.key,
            Section::Forum { chat, topic, .. } => model::thread::Key {
                chat: *chat,
                topic: Some(model::message::Topic::Forum(*topic)),
            },
        };
        let mut view = Self::new(store, layers, key, focus, window, cx);
        match section {
            Section::Comments(thread) => {
                view.thread = Some(ThreadHead {
                    starters: thread.starters.iter().cloned().map(Arc::new).collect(),
                    count: thread.replies.as_ref().map_or(0, |replies| replies.count),
                });
                view.sync(cx);
            }
            Section::Forum { title, target, .. } => {
                view.forum_title = Some(title.clone());
                if let Some(id) = target {
                    view.jump_to(*id, cx);
                }
            }
        }
        view
    }

    /// The replies after the post they answer, once the oldest one is
    /// loaded; `None` outside threads.
    pub(in crate::history) fn with_starters(
        &self,
        replies: &[Arc<Message>],
        has_oldest: bool,
    ) -> Option<Vec<Arc<Message>>> {
        let head = self.thread.as_ref()?;
        Some(compose(&head.starters, replies, has_oldest))
    }

    /// "Discussion started" under the post, or "No comments here yet..."
    /// (`RepliesList::injectRootDivider`).
    pub(in crate::history) fn thread_divider(
        &self,
        index: usize,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let head = self.thread.as_ref()?;
        let last = head.starters.last()?;
        if self
            .shown
            .get(index)
            .is_none_or(|message| message.id != last.id)
        {
            return None;
        }
        let text = if self.shown.len() > index + 1 {
            key::lng_replies_discussion_started
        } else {
            key::lng_replies_no_comments
        };
        Some(crate::history::pills::service_pill(tr(cx, text), cx).into_any_element())
    }

    /// "12 comments" after the back arrow.
    pub(in crate::history) fn thread_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let title = if let Some(title) = &self.forum_title {
            title.clone()
        } else if let Some(head) = &self.thread {
            if head.count > 0 {
                plural_count(strings(cx), key::lng_comments_header, head.count)
            } else {
                tr(cx, key::lng_comments_header_none).to_string()
            }
        } else {
            return None;
        };
        let weak = cx.weak_entity();
        Some(top_bar::section_bar(
            title.into(),
            Box::new(move |_, _, cx| {
                let _ = weak.update(cx, |_, cx| cx.emit(HistoryEvent::Close));
            }),
            cx,
        ))
    }

    /// Opens the comments under a channel post (`ShowCommentsClickHandler`).
    pub(in crate::history) fn open_comments(
        &mut self,
        post: model::MessageId,
        cx: &mut Context<Self>,
    ) {
        let task = crate::store::spawn(
            self.store
                .read(cx)
                .session()
                .message_thread(self.chat, post),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |_, cx| match result {
                Ok(thread) => cx.emit(HistoryEvent::OpenSection(Section::Comments(Box::new(
                    thread,
                )))),
                Err(error) => tracing::warn!(%error, "opening comments failed"),
            });
        })
        .detach();
    }
}

/// The starters, then the replies without them; the starters wait until
/// no older reply is left to load.
fn compose(
    starters: &[Arc<Message>],
    replies: &[Arc<Message>],
    has_oldest: bool,
) -> Vec<Arc<Message>> {
    if !has_oldest {
        return replies.to_vec();
    }
    let starts = |message: &Arc<Message>| starters.iter().any(|s| s.id == message.id);
    starters
        .iter()
        .cloned()
        .chain(replies.iter().filter(|m| !starts(m)).cloned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::message::{Content, Sender};
    use model::text::FormattedText;
    use model::{ChatId, MessageId, UserId};

    fn messages(ids: &[i64]) -> Vec<Arc<Message>> {
        ids.iter()
            .map(|&id| {
                Arc::new(Message::new(
                    MessageId(id),
                    ChatId(-100),
                    Sender::User(UserId(2)),
                    Content::text(FormattedText::plain("")),
                ))
            })
            .collect()
    }

    fn ids(messages: &[Arc<Message>]) -> Vec<i64> {
        messages.iter().map(|message| message.id.0).collect()
    }

    #[test]
    fn the_post_heads_its_replies_once_the_oldest_reply_is_loaded() {
        let (post, replies) = (messages(&[10]), messages(&[10, 11, 12]));
        assert_eq!(ids(&compose(&post, &replies, false)), [10, 11, 12]);
        assert_eq!(
            ids(&compose(&post, &replies[1..], false)),
            [11, 12],
            "older replies may still come between"
        );
        assert_eq!(
            ids(&compose(&post, &replies, true)),
            [10, 11, 12],
            "a post TDLib also sent as a reply shows once"
        );
        assert_eq!(ids(&compose(&post, &[], true)), [10]);
    }
}
