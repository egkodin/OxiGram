use futures::{Stream, StreamExt as _, future};
use td_api::enums::{ConnectionState as TdConnectionState, OptionValue, Update};

use crate::auth::{self, Terms, TermsId};
use crate::chats::Change;
use crate::downloads;
use crate::history;
use crate::ids::UserId;

/// Unread messages in a list and those of them in unmuted chats.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnreadMessages {
    pub count: i32,
    pub unmuted: i32,
}

/// How TDLib's connection to Telegram stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConnectionState {
    WaitingForNetwork,
    ConnectingToProxy,
    #[default]
    Connecting,
    /// Connected and fetching what changed while offline.
    Updating,
    Ready,
}

impl From<TdConnectionState> for ConnectionState {
    fn from(state: TdConnectionState) -> Self {
        match state {
            TdConnectionState::WaitingForNetwork(_) => Self::WaitingForNetwork,
            TdConnectionState::ConnectingToProxy(_) => Self::ConnectingToProxy,
            TdConnectionState::Connecting(_) => Self::Connecting,
            TdConnectionState::Updating(_) => Self::Updating,
            TdConnectionState::Ready(_) => Self::Ready,
        }
    }
}

/// A state change, converted from a TDLib update.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    Auth(auth::State),
    /// A private, account-scoped source is ready to import into TDLib.
    GenerateRound(crate::rounds::Generation),
    /// New terms of service the signed-in user has to accept.
    TermsUpdate {
        id: TermsId,
        terms: Terms,
    },
    Connection(ConnectionState),
    /// The language pack TDLib suggests from the system language
    /// (`suggested_language_pack_id`); empty when there is none.
    SuggestedLanguage(String),
    /// The signed-in user (`my_id`).
    Me(UserId),
    Chats(Change),
    /// A change only open chats' histories show.
    Messages(history::Change),
    Downloads(downloads::Change),
    DesktopNotifications(crate::notifications::DesktopGroup),
    DesktopReactionSettings(crate::notifications::DesktopReactions),
    /// Unread messages in the main list (`updateUnreadMessageCount`).
    UnreadMessages(UnreadMessages),
}

/// The events in a client's updates, in TDLib's order. Updates the model does
/// not use yet are dropped here, off the UI thread.
pub fn events(updates: tg::Updates) -> impl Stream<Item = Event> + Send {
    updates.filter_map(|update| future::ready(Event::from_update(update)))
}

impl Event {
    fn from_update(update: Update) -> Option<Self> {
        Some(match update {
            Update::FileGenerationStart(update) => Self::GenerateRound(
                crate::rounds::Generation::new(update.generation_id, &update.conversion)?,
            ),
            Update::AuthorizationState(update) => {
                Self::Auth(auth::State::from(*update.authorization_state))
            }
            Update::TermsOfService(update) => Self::TermsUpdate {
                id: TermsId(update.terms_of_service_id),
                terms: Terms::from(*update.terms_of_service),
            },
            Update::ConnectionState(update) => {
                Self::Connection(ConnectionState::from(*update.state))
            }
            Update::Option(update) if update.name == "suggested_language_pack_id" => {
                match *update.value {
                    OptionValue::String(value) => Self::SuggestedLanguage(value.value),
                    _ => Self::SuggestedLanguage(String::new()),
                }
            }
            Update::Option(update) if update.name == "my_id" => match *update.value {
                OptionValue::Integer(value) => Self::Me(UserId(value.value)),
                _ => return None,
            },
            Update::UnreadMessageCount(update)
                if matches!(*update.chat_list, td_api::enums::ChatList::Main(_)) =>
            {
                Self::UnreadMessages(UnreadMessages {
                    count: update.unread_count,
                    unmuted: update.unread_unmuted_count,
                })
            }
            Update::NotificationGroup(update) => Self::DesktopNotifications(update.into()),
            Update::ReactionNotificationSettings(update) => {
                Self::DesktopReactionSettings((*update.notification_settings).into())
            }
            other => match Change::from_update(other) {
                Ok(change) => Self::Chats(change),
                Err(other) => match downloads::Change::from_update(other) {
                    Ok(change) => Self::Downloads(change),
                    Err(other) => Self::Messages(history::Change::from_update(other).ok()?),
                },
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(json: &str) -> Option<Event> {
        Event::from_update(serde_json::from_str(json).expect("fixture is a valid update"))
    }

    #[test]
    fn converts_desktop_group_removals_and_message_read_acknowledgements() {
        let group = event(
            r#"{
            "@type": "updateNotificationGroup",
            "notification_group_id": 21,
            "type": {"@type": "notificationGroupTypeMentions"},
            "chat_id": 45,
            "notification_settings_chat_id": 45,
            "notification_sound_id": "0",
            "total_count": 1,
            "added_notifications": [],
            "removed_notification_ids": [71]
        }"#,
        );
        assert!(matches!(group, Some(Event::DesktopNotifications(group))
            if group.id == 21 && group.chat == crate::ChatId(45) && group.mentions
                && group.removed == [71] && !group.is_empty));
        let mention = event(
            r#"{
            "@type": "updateMessageMentionRead", "chat_id": 45, "message_id": 120,
            "unread_mention_count": 2
        }"#,
        );
        assert!(matches!(
            mention,
            Some(Event::Chats(Change::MentionRead {
                chat: crate::ChatId(45),
                message: crate::MessageId(120),
                count: 2,
            }))
        ));
        let reaction = event(
            r#"{
            "@type": "updateMessageUnreadReactions", "chat_id": 45, "message_id": 121,
            "unread_reactions": [], "unread_reaction_count": 1
        }"#,
        );
        assert!(
            matches!(reaction, Some(Event::Chats(Change::MessageReactions {
            chat: crate::ChatId(45), message: crate::MessageId(121), count: 1, unread,
        })) if unread.is_empty())
        );
    }

    #[test]
    fn converts_used_updates_and_drops_the_rest() {
        assert_eq!(
            event(
                r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#
            ),
            Some(Event::Auth(auth::State::Ready))
        );
        assert_eq!(
            event(
                r#"{"@type":"updateConnectionState","state":{"@type":"connectionStateWaitingForNetwork"}}"#
            ),
            Some(Event::Connection(ConnectionState::WaitingForNetwork))
        );
        assert_eq!(
            event(
                r#"{"@type":"updateOption","name":"version","value":{"@type":"optionValueString","value":"1.8.69"}}"#
            ),
            None
        );
        assert_eq!(
            event(
                r#"{"@type":"updateOption","name":"suggested_language_pack_id","value":{"@type":"optionValueString","value":"ru"}}"#
            ),
            Some(Event::SuggestedLanguage("ru".to_owned()))
        );
        assert_eq!(
            event(
                r#"{"@type":"updateUnreadMessageCount","chat_list":{"@type":"chatListMain"},"unread_count":7,"unread_unmuted_count":2}"#
            ),
            Some(Event::UnreadMessages(UnreadMessages {
                count: 7,
                unmuted: 2
            }))
        );
        assert_eq!(
            event(
                r#"{"@type":"updateUnreadMessageCount","chat_list":{"@type":"chatListArchive"},"unread_count":7,"unread_unmuted_count":2}"#
            ),
            None
        );
    }

    #[test]
    fn deletion_updates_distinguish_permanent_removals_from_cache_changes() {
        assert_eq!(
            event(
                r#"{"@type":"updateDeleteMessages","chat_id":7,"message_ids":[3],"is_permanent":false,"from_cache":true}"#
            ),
            None
        );
        for from_cache in [false, true] {
            let update = format!(
                r#"{{"@type":"updateDeleteMessages","chat_id":7,"message_ids":[3],"is_permanent":true,"from_cache":{from_cache}}}"#
            );
            assert_eq!(
                event(&update),
                Some(Event::Messages(history::Change::Deleted {
                    chat: crate::ChatId(7),
                    messages: vec![crate::MessageId(3)],
                    from_cache,
                }))
            );
        }
    }

    #[test]
    fn archive_eligibility_covers_secret_chats_and_ignores_policy_updates() {
        use crate::chat::{Chat, ChatKind};
        use crate::{ChatId, State};

        let chat = ChatId(7);
        let mut state = State::default();
        state.apply(Event::Chats(Change::Chat(Box::new(Chat::new(
            chat,
            ChatKind::Private { user: UserId(8) },
            "fixture",
        )))));
        let allowed = |state: &State| {
            state
                .chats()
                .chat(chat)
                .is_some_and(Chat::allows_deleted_archive)
        };
        assert!(allowed(&state));
        for update in [
            r#"{"@type":"updateChatHasProtectedContent","chat_id":7,"has_protected_content":true}"#,
            r#"{"@type":"updateChatMessageAutoDeleteTime","chat_id":7,"message_auto_delete_time":86400}"#,
            r#"{"@type":"updateChatHasProtectedContent","chat_id":7,"has_protected_content":false}"#,
            r#"{"@type":"updateChatMessageAutoDeleteTime","chat_id":7,"message_auto_delete_time":0}"#,
        ] {
            state.apply(event(update).expect("chat setting update reaches the model"));
            assert!(allowed(&state));
        }
        assert!(
            Chat::new(chat, ChatKind::Secret { user: UserId(8) }, "fixture")
                .allows_deleted_archive()
        );
    }
}
