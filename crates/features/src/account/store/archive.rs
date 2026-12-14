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
    WriteFailed,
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
        if self.deleted_archive().is_none() || (watching && !self.archive_allowed(key.chat)) {
            return;
        }
        let Some(archive) = &mut self.deleted_archive else {
            return;
        };
        if !archive.set_watching(key.chat, watching) {
            return;
        }
        if watching && let Some(history) = self.state.history(key) {
            for message in history.messages() {
                archive.observe(message, || sender_name(&self.state, message.sender));
            }
        }
        self.write_deleted_archive(cx);
        cx.notify();
    }

    pub(crate) fn clear_deleted_archive(&mut self, chat: ChatId, cx: &mut Context<Self>) {
        if matches!(self.archive_status, ArchiveStatus::Clearing { .. }) {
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
                store.archive_status = if success {
                    ArchiveStatus::Ready
                } else {
                    ArchiveStatus::ClearFailed(chat)
                };
                cx.notify();
                let archive = store.deleted_archive.as_mut()?;
                if success {
                    archive.finish_clear(clear);
                }
                dirty.then(|| archive.write())
            });
            if let Ok(Some(write)) = follow_up
                && let Err(error) = cx.background_executor().spawn(write).await
            {
                tracing::warn!(kind = ?error.kind(), "cannot write the deleted message archive");
                let _ = this.update(cx, Self::archive_write_failed);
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
        let previous = self.archive_write.take();
        self.archive_write = Some(cx.spawn(async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            if let Err(error) = cx.background_executor().spawn(write).await {
                tracing::warn!(kind = ?error.kind(), "cannot write the deleted message archive");
                let _ = this.update(cx, Self::archive_write_failed);
            }
        }));
    }
    fn archive_write_failed(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.archive_status, ArchiveStatus::Clearing { .. }) {
            self.archive_status = ArchiveStatus::WriteFailed;
            cx.notify();
        }
    }
}

fn observe(archive: &mut Archive, state: &State, event: &Event) -> bool {
    match event {
        Event::Chats(ChatChange::ProtectedContent {
            chat,
            enabled: true,
        }) => {
            archive.forget_candidates(*chat);
        }
        Event::Chats(ChatChange::AutoDeleteTime { chat, seconds }) if *seconds != 0 => {
            archive.forget_candidates(*chat);
        }
        Event::Chats(ChatChange::Chat(chat)) if !chat.allows_deleted_archive() => {
            archive.forget_candidates(chat.id);
        }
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
        for restriction in [
            ChatChange::ProtectedContent {
                chat,
                enabled: true,
            },
            ChatChange::AutoDeleteTime { chat, seconds: 60 },
        ] {
            observe(&mut archive, &state, &incoming(11));
            observe(&mut archive, &state, &Event::Chats(restriction));
            assert!(!observe(&mut archive, &state, &delete(11, false)));
        }
        assert_eq!(archive.entries(chat).count(), 1);
    }
}
