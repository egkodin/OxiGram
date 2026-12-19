//! Voice and round-video labels and eligibility for the playback queue.

use gpui::App;
use i18n::key;
use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use model::chats::ChatDirectory;
use model::message::{Content, Message, SelfDestruct, Sender, VoiceNote};

use super::Track;
use crate::lang::{strings, tr};

/// Who sent a voice or a round and when, for the player bar.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Origin {
    sender: Sender,
    is_mine: bool,
    date: i32,
}

impl Origin {
    pub(crate) fn of(message: &Message) -> Self {
        Self {
            sender: message.sender,
            is_mine: message.is_outgoing && !message.is_channel_post,
            date: message.date,
        }
    }

    /// "Name" and "today at 18:33" (`FormatVoiceName`).
    // shortcut: an older date reads "05.11.26", not tdesktop's "5 November 2026".
    pub(crate) fn track(self, chats: ChatDirectory<'_>, cx: &App) -> Track {
        let strings = strings(cx);
        let name = if self.is_mine {
            strings.text(key::lng_from_you).to_owned()
        } else {
            crate::message_presentation::service::sender_name(strings, chats, self.sender)
        };
        let date = crate::presentation::date_format::at(i64::from(self.date), &TimeZone::system())
            .map_or_else(String::new, |sent| {
                let time = sent.strftime("%H:%M").to_string();
                let days = ZonedDateTime::now()
                    .date()
                    .duration_since(sent.date())
                    .as_hours()
                    / 24;
                match days {
                    0 => i18n::fill(&tr(cx, key::lng_player_message_today), &[("time", &time)]),
                    1 => i18n::fill(
                        &tr(cx, key::lng_player_message_yesterday),
                        &[("time", &time)],
                    ),
                    _ => i18n::fill(
                        &tr(cx, key::lng_player_message_date),
                        &[
                            ("date", &sent.strftime("%d.%m.%y").to_string()),
                            ("time", &time),
                        ],
                    ),
                }
            });
        Track::Voice { name, date }
    }
}

pub(super) fn queueable_voice(
    content: &Content,
    self_destruct: Option<SelfDestruct>,
    is_sending: bool,
) -> Option<&VoiceNote> {
    match content {
        Content::Voice { note, .. } if self_destruct.is_none() && !is_sending => Some(note),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_regular_sent_voices_enter_the_queue() {
        let content = Content::Voice {
            caption: Default::default(),
            note: Box::new(VoiceNote {
                transcript: None,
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
        assert!(queueable_voice(&content, None, false).is_some());
        assert!(queueable_voice(&content, Some(SelfDestruct::Immediately), false).is_none());
        assert!(queueable_voice(&content, Some(SelfDestruct::Timer(5)), false).is_none());
        assert!(queueable_voice(&content, None, true).is_none());
    }
}
