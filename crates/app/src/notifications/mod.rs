//! Bridges ordered TDLib notification/read updates to the operating system.
//! The background worker never inspects the UI and never logs message text.

mod platform;

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};

use features::settings::{Notify, NotifyView};
use model::chats::Change;
use model::message::Sender as MessageSender;
use model::notifications::{DesktopGroup, DesktopReactions, ReactionAudience};
use model::{ChatId, Event, MessageId, State, auth};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Telegram { group: i32, id: i32 },
    Reaction { chat: ChatId, message: MessageId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Message,
    Mention,
    Reaction,
}

#[derive(Debug, Clone, Copy)]
struct Tracked {
    id: u64,
    chat: ChatId,
    message: MessageId,
    kind: Kind,
}

#[derive(Debug)]
struct Banner {
    title: String,
    body: String,
    silent: bool,
}

enum Command {
    Show(u64, Banner),
    Close(u64),
}

#[derive(Default)]
pub(crate) struct AccountNotifications {
    visible: HashMap<Key, Tracked>,
    reactions: DesktopReactions,
}

impl AccountNotifications {
    pub(crate) fn update(
        &mut self,
        event: &Event,
        state: &State,
        settings: Notify,
        foreground: bool,
    ) {
        // Withdrawal is unconditional; muting or hiding the app must not
        // strand already posted banners in the notification center.
        if !settings.desktop {
            self.close_where(|_, _| true);
        }
        match event {
            Event::Auth(auth::State::LoggingOut | auth::State::Closing | auth::State::Closed) => {
                self.close_where(|_, _| true);
                self.reactions = DesktopReactions::default();
            }
            Event::Auth(auth::State::Ready) if settings.desktop => {
                // Initialize authorization and stale-banner cleanup before the first message.
                let _ = sender();
            }
            Event::DesktopReactionSettings(reactions) => self.reactions = *reactions,
            Event::DesktopNotifications(group) => self.group(group, state, settings, foreground),
            Event::Chats(change) => {
                self.close_where(|_, banner| was_read(change, banner));
                if let Change::MessageReactions {
                    chat,
                    message,
                    unread,
                    count,
                    ..
                } = change
                    && !unread.is_empty()
                    && *count > 0
                {
                    self.reaction(state, settings, foreground, *chat, *message, unread);
                }
            }
            _ => {}
        }
    }

    fn group(&mut self, group: &DesktopGroup, state: &State, settings: Notify, foreground: bool) {
        self.close_where(|key, _| {
            matches!(key, Key::Telegram { group: id, id: notice }
            if *id == group.id && (group.is_empty || group.removed.binary_search(notice).is_ok()))
        });
        if group.is_empty || !settings.desktop || foreground && state.is_chat_open(group.chat) {
            return;
        }
        let chat = state.chats().chat(group.chat);
        let kind = if group.mentions {
            Kind::Mention
        } else {
            Kind::Message
        };
        for notice in &group.added {
            if notice.pinned && !settings.about_pinned
                || kind == Kind::Message
                    && chat.is_some_and(|chat| notice.message <= chat.last_read_inbox)
            {
                continue;
            }
            let key = Key::Telegram {
                group: group.id,
                id: notice.id,
            };
            let banner = notice_text(
                settings,
                chat.map(|chat| chat.title.as_str()),
                notice.preview.as_deref(),
                if group.mentions {
                    "New mention or reply"
                } else {
                    "New message"
                },
                notice.silent,
            );
            self.show(key, group.chat, notice.message, kind, banner);
        }
    }

    fn reaction(
        &mut self,
        state: &State,
        settings: Notify,
        foreground: bool,
        chat_id: ChatId,
        message: MessageId,
        unread: &[MessageSender],
    ) {
        if !settings.desktop || foreground && state.is_chat_open(chat_id) {
            return;
        }
        let directory = state.chats();
        let Some(chat) = directory.chat(chat_id).filter(|chat| !chat.is_muted()) else {
            return;
        };
        let allowed = match self.reactions.audience {
            ReactionAudience::None => false,
            ReactionAudience::All => true,
            ReactionAudience::Contacts => unread.iter().any(|sender| {
                matches!(sender, MessageSender::User(id) if directory.user(*id).is_some_and(|user| user.is_contact))
            }),
        };
        if !allowed {
            return;
        }
        // Keep reaction banners bounded like TDLib's groups.
        let key = Key::Reaction {
            chat: chat_id,
            message,
        };
        if self.visible.contains_key(&key) {
            return;
        }
        if self
            .visible
            .values()
            .filter(|old| old.kind == Kind::Reaction)
            .count()
            >= 25
            && let Some(old) = self
                .visible
                .values()
                .filter(|old| old.kind == Kind::Reaction)
                .map(|old| old.id)
                .min()
        {
            self.close_where(|_, tracked| tracked.id == old);
        }
        let title = self.reactions.preview.then_some(chat.title.as_str());
        let banner = notice_text(settings, title, None, "New reaction", self.reactions.silent);
        self.show(key, chat_id, message, Kind::Reaction, banner);
    }

    fn show(&mut self, key: Key, chat: ChatId, message: MessageId, kind: Kind, banner: Banner) {
        if self.visible.contains_key(&key) {
            return;
        }
        static IDS: AtomicU64 = AtomicU64::new(1);
        let id = IDS.fetch_add(1, Ordering::Relaxed);
        if sender().is_some_and(|sender| sender.send(Command::Show(id, banner)).is_ok()) {
            self.visible.insert(
                key,
                Tracked {
                    id,
                    chat,
                    message,
                    kind,
                },
            );
        }
    }

    fn close_where(&mut self, mut pred: impl FnMut(&Key, &Tracked) -> bool) {
        for id in remove_matching(&mut self.visible, &mut pred) {
            if let Some(sender) = sender() {
                let _ = sender.send(Command::Close(id));
            }
        }
    }
}

impl Drop for AccountNotifications {
    fn drop(&mut self) {
        self.close_where(|_, _| true);
    }
}

fn was_read(change: &Change, banner: &Tracked) -> bool {
    match change {
        Change::ReadInbox {
            chat,
            last_read,
            unread_count,
        } => {
            banner.chat == *chat
                && banner.kind == Kind::Message
                && (*unread_count == 0 || banner.message <= *last_read)
        }
        Change::MentionRead {
            chat,
            message,
            count,
        } => {
            banner.chat == *chat
                && banner.kind == Kind::Mention
                && (*count == 0 || banner.message == *message)
        }
        Change::Mentions { chat, count: 0 } => banner.chat == *chat && banner.kind == Kind::Mention,
        Change::Reactions { chat, count: 0 } => {
            banner.chat == *chat && banner.kind == Kind::Reaction
        }
        Change::MessageReactions {
            chat,
            message,
            unread,
            count,
        } => {
            banner.chat == *chat
                && banner.kind == Kind::Reaction
                && (*count == 0 || unread.is_empty() && banner.message == *message)
        }
        _ => false,
    }
}

fn remove_matching(
    visible: &mut HashMap<Key, Tracked>,
    mut pred: impl FnMut(&Key, &Tracked) -> bool,
) -> Vec<u64> {
    let mut ids = Vec::new();
    visible.retain(|key, banner| {
        if pred(key, banner) {
            ids.push(banner.id);
            false
        } else {
            true
        }
    });
    ids
}

fn notice_text(
    settings: Notify,
    title: Option<&str>,
    preview: Option<&str>,
    fallback: &str,
    silent: bool,
) -> Banner {
    Banner {
        title: title
            .filter(|_| settings.view != NotifyView::Nothing)
            .unwrap_or("OxiGram")
            .to_owned(),
        body: preview
            .filter(|_| settings.view == NotifyView::NameAndPreview)
            .unwrap_or(fallback)
            .to_owned(),
        silent: silent || !settings.sound,
    }
}

fn sender() -> Option<&'static Sender<Command>> {
    static SENDER: OnceLock<Option<Sender<Command>>> = OnceLock::new();
    SENDER
        .get_or_init(|| {
            let (sender, receiver) = mpsc::channel();
            std::thread::Builder::new()
                .name("oxigram-notifications".to_owned())
                .spawn(move || {
                    let Some(mut backend) = platform::Backend::new() else {
                        tracing::info!("system notifications are unavailable");
                        return;
                    };
                    let mut shown = HashMap::new();
                    for action in receiver {
                        match action {
                            Command::Show(id, banner) => {
                                if let Some(handle) = backend.show(id, banner) {
                                    shown.insert(id, handle);
                                }
                            }
                            Command::Close(id) => {
                                if let Some(handle) = shown.remove(&id) {
                                    backend.close(handle);
                                }
                            }
                        }
                    }
                })
                .ok()
                .map(|_| sender)
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_withdrawal_keeps_unread_and_other_chats() {
        let mut visible = HashMap::new();
        for (id, chat, message, kind) in [
            (1, 3, 5, Kind::Message),
            (2, 3, 6, Kind::Message),
            (3, 4, 5, Kind::Message),
            (4, 3, 5, Kind::Mention),
        ] {
            visible.insert(
                Key::Telegram { group: 1, id },
                Tracked {
                    id: u64::try_from(id).expect("positive fixture ID"),
                    chat: ChatId(chat),
                    message: MessageId(message),
                    kind,
                },
            );
        }
        let inbox = Change::ReadInbox {
            chat: ChatId(3),
            last_read: MessageId(5),
            unread_count: 1,
        };
        assert_eq!(
            remove_matching(&mut visible, |_, entry| was_read(&inbox, entry)),
            vec![1]
        );
        assert_eq!(visible.len(), 3);
        let mention = Change::MentionRead {
            chat: ChatId(3),
            message: MessageId(5),
            count: 1,
        };
        assert_eq!(
            remove_matching(&mut visible, |_, entry| was_read(&mention, entry)),
            vec![4]
        );
        assert_eq!(visible.len(), 2);
    }

    #[test]
    fn reading_one_reaction_does_not_remove_other_reaction_banners() {
        let read = Change::MessageReactions {
            chat: ChatId(3),
            message: MessageId(5),
            unread: Vec::new(),
            count: 1,
        };
        let matching = Tracked {
            id: 1,
            chat: ChatId(3),
            message: MessageId(5),
            kind: Kind::Reaction,
        };
        assert!(was_read(&read, &matching));
        assert!(!was_read(
            &read,
            &Tracked {
                message: MessageId(6),
                ..matching
            }
        ));
        assert!(!was_read(
            &read,
            &Tracked {
                kind: Kind::Mention,
                ..matching
            }
        ));
    }

    #[test]
    fn no_preview_or_name_leaks_when_disabled() {
        let settings = Notify {
            view: NotifyView::Nothing,
            sound: false,
            ..Notify::default()
        };
        let banner = notice_text(
            settings,
            Some("Private chat"),
            Some("Private text"),
            "New message",
            false,
        );
        assert_eq!(banner.title, "OxiGram");
        assert_eq!(banner.body, "New message");
        assert!(banner.silent);
    }
}
