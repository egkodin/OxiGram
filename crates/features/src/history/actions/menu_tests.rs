//! Unit tests of the message menu's items.

use super::*;

const ALL: Abilities = Abilities {
    can_be_copied: true,
    can_be_deleted_only_for_self: true,
    can_be_deleted_for_all_users: true,
    can_get_link: true,
    can_be_pinned: true,
    can_be_replied: true,
    can_be_edited: true,
    can_recognize_speech: false,
    can_be_forwarded: true,
    can_get_read_date: false,
    can_get_viewers: false,
};

#[test]
fn a_plain_message_offers_copy_link_delete_and_select() {
    assert_eq!(
        items(Upon::Nothing, true, None, &[ALL]),
        [
            Item::Reply,
            Item::Edit,
            Item::CopyText,
            Item::CopyMessageLink,
            Item::Forward,
            Item::Delete,
            Item::Select
        ]
    );
}

#[test]
fn a_link_under_the_pointer_replaces_the_message_link() {
    let link = LinkCopy::Hashtag("#trail".to_owned());
    assert_eq!(
        items(Upon::Nothing, true, Some(link.clone()), &[ALL]),
        [
            Item::Reply,
            Item::Edit,
            Item::CopyText,
            Item::CopyLink(link),
            Item::Forward,
            Item::Delete,
            Item::Select
        ]
    );
}

#[test]
fn unknown_abilities_offer_only_what_needs_no_permission() {
    assert_eq!(
        items(Upon::Nothing, true, None, &[]),
        [Item::CopyText, Item::Select]
    );
}

#[test]
fn protected_content_is_not_copied() {
    let protected = Abilities {
        can_be_copied: false,
        ..ALL
    };
    assert_eq!(
        items(Upon::SelectedText, true, None, &[protected]),
        [
            Item::Reply,
            Item::Edit,
            Item::CopyMessageLink,
            Item::Forward,
            Item::Delete,
            Item::Select
        ]
    );
}

#[test]
fn selected_messages_delete_only_when_all_can() {
    let kept = Abilities {
        can_be_deleted_only_for_self: false,
        can_be_deleted_for_all_users: false,
        ..ALL
    };
    assert_eq!(
        items(Upon::SelectedMessage, true, None, &[ALL, kept]),
        [
            Item::CopySelectedMessages,
            Item::ForwardSelected,
            Item::ClearSelection
        ]
    );
    assert_eq!(
        items(Upon::OtherMessages, true, None, &[ALL]),
        [Item::Select, Item::SelectUpTo]
    );
}

#[test]
fn voice_transcription_requires_permission_and_skips_existing_results() {
    use model::message::{Sender, Transcript, VoiceNote};
    use model::{ChatId, UserId};
    let offered = |abilities: &[Abilities], transcript| {
        let content = Content::Voice {
            caption: Default::default(),
            note: Box::new(VoiceNote {
                transcript,
                duration: 1,
                waveform: vec![],
                file: model::file::File {
                    id: model::FileId(1),
                    path: None,
                    is_downloading: false,
                    downloaded: 0,
                    size: 10,
                    uploaded: 10,
                    is_uploading: false,
                    prefix: Default::default(),
                },
                is_listened: false,
            }),
        };
        let message = Message::new(MessageId(1), ChatId(1), Sender::User(UserId(1)), content);
        Facts {
            abilities,
            who_read: None,
            reactions: Vec::new(),
        }
        .choices(Upon::Nothing, &message, false, None, Default::default)
        .contains(&Item::Transcribe)
    };
    let allowed = [Abilities {
        can_recognize_speech: true,
        ..ALL
    }];
    assert!(!offered(&[], None));
    assert!(!offered(&[ALL], None));
    assert!(offered(&allowed, None));
    assert!(offered(
        &allowed,
        Some(Transcript::Failed(model::message::SpeechError::Temporary))
    ));
    assert!(!offered(&allowed, Some(Transcript::Pending(String::new()))));
    assert!(!offered(&allowed, Some(Transcript::Ready("ok".into()))));
}

#[test]
fn round_transcription_respects_permissions_and_expiry() {
    use model::message::{SelfDestruct, Sender, Transcript};
    use model::{ChatId, UserId};
    let offered = |allowed, expiry, transcript| {
        let mut message = Message::new(
            MessageId(3),
            ChatId(1),
            Sender::User(UserId(1)),
            Content::VideoNote {
                media: Box::default(),
                is_viewed: false,
                transcript,
            },
        );
        message.self_destruct = expiry;
        Facts {
            abilities: &[Abilities {
                can_recognize_speech: allowed,
                ..ALL
            }],
            who_read: None,
            reactions: Vec::new(),
        }
        .choices(Upon::Nothing, &message, false, None, Default::default)
        .contains(&Item::Transcribe)
    };
    assert!(offered(true, None, None));
    assert!(!offered(false, None, None));
    assert!(!offered(true, Some(SelfDestruct::Immediately), None));
    assert!(!offered(
        true,
        None,
        Some(Transcript::Ready("Example".into()))
    ));
}
