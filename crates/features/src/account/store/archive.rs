use super::{Store, deleted_archive::Archive, spawn};
use gpui::{AsyncApp, Context, Entity, Task};
use model::{
    ChatId, Event, State, UserId, chat::Chat, chats::Change as ChatChange,
    history::Change as MessageChange, message::Sender, thread::Key,
};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ArchiveStatus {
    #[default]
    Ready,
    Clearing {
        chat: ChatId,
        dirty: bool,
    },
    ClearFailed(ChatId),
    WritePending,
    WriteFailed,
    ReadFailed,
}

impl Store {
    /// Loads this user's local deleted-message archive before applying their updates.
    pub async fn load_deleted_archive(
        store: &Entity<Self>,
        directory: PathBuf,
        owner: UserId,
        key: [u8; 32],
        cx: &mut AsyncApp,
    ) {
        let current = store.read_with(cx, |store, _| {
            store.deleted_archive.as_ref().map(Archive::owner)
        });
        if current == Some(owner) {
            return;
        }
        if let Some(write) = store.update(cx, |store, cx| {
            store.archive_switching = true;
            cx.notify();
            store.finish_deleted_archive()
        }) {
            write.await;
        }
        let archive = cx
            .background_executor()
            .spawn(async move { Archive::load(&directory, owner, &key) })
            .await;
        store.update(cx, |store, cx| {
            store.archive_switching = false;
            store.archive_status = ArchiveStatus::Ready;
            store.deleted_archive = match archive {
                Ok(archive) => Some(archive),
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "cannot read the deleted message archive");
                    store.archive_status = ArchiveStatus::ReadFailed;
                    None
                }
            };
            cx.notify();
        });
    }

    /// Returns the last queued archive write so the account can finish it before closing.
    pub fn finish_deleted_archive(&mut self) -> Option<Task<()>> {
        self.archive_write.take()
    }

    pub(crate) fn archive_status(&self) -> ArchiveStatus {
        self.archive_status
    }

    pub(crate) fn set_archive_watching(
        &mut self,
        key: Key,
        watching: bool,
        cx: &mut Context<Self>,
    ) {
        if self.deleted_archive().is_none()
            || (watching
                && (!self.archive_allowed(key.chat)
                    || matches!(
                        self.archive_status,
                        ArchiveStatus::WritePending
                            | ArchiveStatus::WriteFailed
                            | ArchiveStatus::Clearing { .. }
                    )))
        {
            return;
        }
        let Some(archive) = &mut self.deleted_archive else {
            return;
        };
        if !archive.set_watching(key.chat, watching) {
            return;
        }
        if watching && let Some(history) = self.state.history(key) {
            for message in history.loaded_messages() {
                archive.observe(message, || sender_name(&self.state, message.sender));
            }
        }
        self.write_deleted_archive(cx);
        cx.notify();
    }

    pub(crate) fn clear_deleted_archive(&mut self, chat: ChatId, cx: &mut Context<Self>) {
        if matches!(
            self.archive_status,
            ArchiveStatus::Clearing { .. }
                | ArchiveStatus::WritePending
                | ArchiveStatus::WriteFailed
        ) {
            return;
        }
        let Some((clear, write)) = self
            .deleted_archive()
            .and_then(|archive| archive.stage_clear(chat))
        else {
            return;
        };
        self.archive_status = ArchiveStatus::Clearing { chat, dirty: false };
        cx.notify();
        let previous = self.archive_write.take();
        let persisted = spawn(
            async move {
                if let Some(previous) = previous {
                    previous.await;
                }
                write.await
            },
            cx,
        );
        self.archive_write = Some(cx.spawn(async move |this, cx| {
            let result = persisted.await;
            let success = result.is_ok();
            if let Err(error) = result {
                tracing::warn!(kind = ?error.kind(), "cannot clear the deleted message archive");
            }
            let follow_up = this.update(cx, |store, cx| {
                let dirty = matches!(
                    store.archive_status,
                    ArchiveStatus::Clearing { dirty: true, .. }
                );
                let final_status = if success {
                    ArchiveStatus::Ready
                } else {
                    ArchiveStatus::ClearFailed(chat)
                };
                store.archive_status = if dirty {
                    ArchiveStatus::WritePending
                } else {
                    final_status
                };
                cx.notify();
                let archive = store.deleted_archive.as_mut()?;
                if success {
                    archive.finish_clear(clear);
                }
                dirty.then(|| (archive.write(), store.archive_write_generation, final_status))
            });
            if let Ok(Some((write, generation, final_status))) = follow_up {
                let result = cx.background_executor().spawn(write).await;
                if let Err(error) = &result {
                    tracing::warn!(kind = ?error.kind(), "cannot write the deleted message archive");
                }
                let _ = this.update(cx, |store, cx| {
                    if store.archive_write_generation == generation {
                        store.archive_status = if result.is_ok() {
                            final_status
                        } else {
                            ArchiveStatus::WriteFailed
                        };
                        cx.notify();
                    }
                });
            }
        }));
    }

    pub(super) fn observe_page(&mut self, key: Key, ids: Vec<model::MessageId>) {
        if let Some(archive) = &mut self.deleted_archive
            && let Some(history) = self.state.history(key)
        {
            for id in ids {
                if let Some(message) = history.message(id) {
                    archive.observe(message, || sender_name(&self.state, message.sender));
                }
            }
        }
    }

    pub(super) fn archive_allowed(&self, chat: ChatId) -> bool {
        self.state
            .chats()
            .chat(chat)
            .is_some_and(Chat::allows_deleted_archive)
    }

    pub(super) fn observe_archive(&mut self, event: &Event, cx: &mut Context<Self>) {
        if self.deleted_archive().is_some()
            && let Some(archive) = &mut self.deleted_archive
            && observe(archive, &self.state, event)
        {
            self.write_deleted_archive(cx);
        }
    }

    pub(crate) fn retry_archive_write(&mut self, cx: &mut Context<Self>) {
        if self.archive_status == ArchiveStatus::WriteFailed {
            self.archive_status = ArchiveStatus::Ready;
            self.write_deleted_archive(cx);
            cx.notify();
        }
    }

    fn write_deleted_archive(&mut self, cx: &mut Context<Self>) {
        if let ArchiveStatus::Clearing { dirty, .. } = &mut self.archive_status {
            *dirty = true;
            return;
        }
        let Some(archive) = self.deleted_archive() else {
            return;
        };
        let write = archive.write();
        self.archive_status = ArchiveStatus::WritePending;
        self.archive_write_generation = self.archive_write_generation.wrapping_add(1);
        let generation = self.archive_write_generation;
        let previous = self.archive_write.take();
        self.archive_write = Some(cx.spawn(async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let result = cx.background_executor().spawn(write).await;
            if let Err(error) = &result {
                tracing::warn!(kind = ?error.kind(), "cannot write the deleted message archive");
            }
            let _ = this.update(cx, |store, cx| {
                if generation == store.archive_write_generation {
                    store.archive_status = if result.is_ok() {
                        ArchiveStatus::Ready
                    } else {
                        ArchiveStatus::WriteFailed
                    };
                    cx.notify();
                }
            });
        }));
    }
}

fn observe(archive: &mut Archive, state: &State, event: &Event) -> bool {
    match event {
        Event::Messages(MessageChange::New(message))
            if state
                .chats()
                .chat(message.chat)
                .is_some_and(Chat::allows_deleted_archive) =>
        {
            archive.observe(message, || sender_name(state, message.sender));
        }
        Event::Chats(ChatChange::MessageContent {
            chat,
            message,
            content,
        }) => {
            archive.edit(*chat, *message, content);
        }
        Event::Messages(MessageChange::Edited {
            chat,
            message,
            edit_date,
        }) => {
            archive.edited_at(*chat, *message, *edit_date);
        }
        Event::Chats(ChatChange::Poll(poll)) => {
            archive.observe_poll(poll);
        }
        Event::Messages(MessageChange::Deleted {
            chat,
            messages,
            from_cache: false,
        }) if state
            .chats()
            .chat(*chat)
            .is_some_and(Chat::allows_deleted_archive)
            && archive.deleted(*chat, messages) =>
        {
            return true;
        }
        _ => {}
    }
    false
}

fn sender_name(state: &State, sender: Sender) -> String {
    match sender {
        Sender::User(user) => state.chats().user(user).map(|user| user.name()),
        Sender::Chat(chat) => state.chats().chat(chat).map(|chat| chat.title.clone()),
    }
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{
        MessageId,
        chat::ChatKind,
        message::{Content, Message},
        poll::{Poll, PollKind, PollOption},
        text::FormattedText,
    };

    #[test]
    fn only_live_deletions_of_eligible_messages_reach_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let mut archive = Archive::load(dir.path(), UserId(1), &[1; 32]).unwrap();
        let chat = ChatId(7);
        let user = UserId(8);
        let mut state = State::default();
        state.apply(Event::Chats(ChatChange::Chat(Box::new(Chat::new(
            chat,
            ChatKind::Private { user },
            "fixture",
        )))));
        archive.set_watching(chat, true);
        let incoming = |id| {
            Event::Messages(MessageChange::New(Box::new(Message::new(
                MessageId(id),
                chat,
                Sender::User(user),
                Content::Text {
                    text: FormattedText {
                        text: "fixture".into(),
                        entities: Vec::new(),
                    },
                    preview: None,
                },
            ))))
        };
        let delete = |id, from_cache| {
            Event::Messages(MessageChange::Deleted {
                chat,
                messages: vec![MessageId(id)],
                from_cache,
            })
        };
        observe(&mut archive, &state, &incoming(10));
        assert!(!observe(&mut archive, &state, &delete(10, true)));
        assert!(observe(&mut archive, &state, &delete(10, false)));
        assert_eq!(archive.entries(chat).count(), 1);
    }

    #[test]
    fn poll_updates_refresh_candidates_before_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let mut archive = Archive::load(dir.path(), UserId(1), &[1; 32]).unwrap();
        let chat = ChatId(7);
        let user = UserId(8);
        let mut state = State::default();
        state.apply(Event::Chats(ChatChange::Chat(Box::new(Chat::new(
            chat,
            ChatKind::Private { user },
            "fixture",
        )))));
        archive.set_watching(chat, true);
        let mut poll = Poll {
            id: 42,
            question: FormattedText::plain("Lunch?"),
            options: vec![
                PollOption {
                    index: 0,
                    text: FormattedText::plain("Yes"),
                    voters: 0,
                    percentage: 0,
                    is_chosen: false,
                    is_being_chosen: false,
                },
                PollOption {
                    index: 1,
                    text: FormattedText::plain("No"),
                    voters: 1,
                    percentage: 100,
                    is_chosen: false,
                    is_being_chosen: false,
                },
            ],
            total_voters: 1,
            is_anonymous: true,
            allows_multiple_answers: false,
            allows_revoting: false,
            can_see_results: false,
            is_closed: false,
            close_date: 0,
            kind: PollKind::Regular,
        };
        let incoming = Event::Messages(MessageChange::New(Box::new(Message::new(
            MessageId(10),
            chat,
            Sender::User(user),
            Content::Poll(Box::new(poll.clone())),
        ))));
        assert!(!observe(&mut archive, &state, &incoming));

        poll.is_closed = true;
        poll.total_voters = 3;
        poll.options[0].voters = 2;
        poll.options[0].percentage = 66;
        poll.options[0].is_chosen = true;
        poll.options[1].voters = 1;
        poll.options[1].percentage = 34;
        let update = Event::Chats(ChatChange::Poll(Box::new(poll)));
        assert!(!observe(&mut archive, &state, &update));
        let deleted = Event::Messages(MessageChange::Deleted {
            chat,
            messages: vec![MessageId(10)],
            from_cache: false,
        });
        assert!(observe(&mut archive, &state, &deleted));

        let strings = i18n::Strings::english();
        let entry = archive.entries(chat).next().expect("saved poll");
        let description = entry.describe(&strings, state.chats());
        assert!(description.contains("Final results"), "{description}");
        assert!(description.contains("3 votes"), "{description}");
    }

    #[test]
    fn secret_chat_deletions_reach_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let mut archive = Archive::load(dir.path(), UserId(1), &[1; 32]).unwrap();
        let chat = ChatId(7);
        let user = UserId(8);
        let mut state = State::default();
        state.apply(Event::Chats(ChatChange::Chat(Box::new(Chat::new(
            chat,
            ChatKind::Secret { user },
            "fixture",
        )))));
        archive.set_watching(chat, true);
        let incoming = Event::Messages(MessageChange::New(Box::new(Message::new(
            MessageId(10),
            chat,
            Sender::User(user),
            Content::Text {
                text: FormattedText::plain("fixture"),
                preview: None,
            },
        ))));
        let deleted = Event::Messages(MessageChange::Deleted {
            chat,
            messages: vec![MessageId(10)],
            from_cache: false,
        });
        observe(&mut archive, &state, &incoming);
        assert!(observe(&mut archive, &state, &deleted));
        assert_eq!(archive.entries(chat).count(), 1);
    }

    #[test]
    fn chat_settings_do_not_stop_collection_or_remove_retained_messages() {
        let directory = tempfile::tempdir().unwrap();
        let owner = UserId(1);
        let mut archive = Archive::load(directory.path(), owner, &[1; 32]).unwrap();
        let chat = ChatId(7);
        let user = UserId(8);
        let mut state = State::default();
        state.apply(Event::Chats(ChatChange::Chat(Box::new(Chat::new(
            chat,
            ChatKind::Private { user },
            "fixture",
        )))));
        let incoming = |id, can_be_saved, has_auto_delete| {
            let mut message = Message::new(
                MessageId(id),
                chat,
                Sender::User(user),
                Content::Text {
                    text: FormattedText {
                        text: "fixture".into(),
                        entities: Vec::new(),
                    },
                    preview: None,
                },
            );
            message.can_be_saved = can_be_saved;
            message.has_auto_delete = has_auto_delete;
            Event::Messages(MessageChange::New(Box::new(message)))
        };
        let deleted = |id| {
            Event::Messages(MessageChange::Deleted {
                chat,
                messages: vec![MessageId(id)],
                from_cache: false,
            })
        };

        archive.set_watching(chat, true);
        observe(&mut archive, &state, &incoming(10, true, false));
        assert!(observe(&mut archive, &state, &deleted(10)));
        observe(&mut archive, &state, &incoming(11, true, false));
        for change in [
            ChatChange::ProtectedContent {
                chat,
                enabled: true,
            },
            ChatChange::AutoDeleteTime { chat, seconds: 60 },
        ] {
            let event = Event::Chats(change);
            assert!(!observe(&mut archive, &state, &event));
            state.apply(event);
            assert!(archive.watching(chat));
            assert_eq!(archive.entries(chat).count(), 1);
        }
        assert!(observe(&mut archive, &state, &deleted(11)));
        observe(&mut archive, &state, &incoming(12, false, true));
        assert!(observe(&mut archive, &state, &deleted(12)));
        futures::executor::block_on(archive.write()).unwrap();
        let mut reopened = Archive::load(directory.path(), owner, &[1; 32]).unwrap();
        assert!(reopened.watching(chat));
        assert_eq!(reopened.entries(chat).count(), 3);

        assert!(reopened.set_watching(chat, false));
        observe(&mut reopened, &state, &incoming(13, false, true));
        assert!(!observe(&mut reopened, &state, &deleted(13)));
        assert_eq!(reopened.entries(chat).count(), 3);
    }
}
