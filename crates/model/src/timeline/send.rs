//! Sending messages (`Api::sendMessage`). The request answers with the
//! pending message; TDLib then reports it as new, and later as sent or
//! failed, through updates the history already applies.

use std::future::Future;
use std::ops::Range;

use td_api::enums::{
    DraftMessageContent, InputMessageContent, InputMessageReplyTo, MessageSchedulingState,
    MessageTopic, TextEntityType,
};
use td_api::functions::{
    EditMessageText, ForwardMessages, SendBotStartMessage, SendMessage, SetChatDraftMessage,
};
use td_api::types::{
    DraftMessage, DraftMessageContentText, FormattedText, InputMessageReplyToMessage,
    InputMessageText, MessageSchedulingStateSendAtDate, MessageSchedulingStateSendWhenOnline,
    MessageSendOptions, MessageTopicSavedMessages, MessageTopicThread, TextEntity,
    TextEntityTypeCustomEmoji,
};

use crate::ids::{ChatId, CustomEmojiId, MessageId, UserId};
use crate::message::{Schedule, Topic};
use crate::session::{RequestError, Session};

/// The longest text one message takes, in UTF-16 units (`MaxMessageSize`).
// shortcut: the default limit; read the `message_text_length_max` option once options reach the model.
pub const MAX_MESSAGE_LENGTH: usize = 4096;

/// An emoji picked in the composer, identified by its UTF-8 byte range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomEmojiSpan {
    pub range: Range<usize>,
    pub id: CustomEmojiId,
}

/// Whether the recipients hear the message arrive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sound {
    #[default]
    Normal,
    /// "Send without sound" (`disable_notification`).
    Silent,
}

/// How messages go (`Api::SendOptions`): now or later, with or without
/// sound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SendOptions {
    pub sound: Sound,
    pub schedule: Option<Schedule>,
}

impl SendOptions {
    pub(crate) fn to_td(self) -> Option<Box<MessageSendOptions>> {
        if self == Self::default() {
            return None;
        }
        let scheduling_state = self.schedule.map(|schedule| Box::new(schedule.to_td()));
        Some(Box::new(MessageSendOptions {
            suggested_post_info: None,
            disable_notification: self.sound == Sound::Silent,
            from_background: false,
            protect_content: false,
            allow_paid_broadcast: false,
            paid_message_star_count: 0,
            update_order_of_installed_sticker_sets: false,
            scheduling_state,
            effect_id: 0,
            sending_id: 0,
            only_preview: false,
        }))
    }
}

impl Schedule {
    pub(crate) fn to_td(self) -> MessageSchedulingState {
        match self {
            Self::At(date) => {
                MessageSchedulingState::SendAtDate(MessageSchedulingStateSendAtDate {
                    send_date: date,
                    repeat_period: 0,
                })
            }
            Self::WhenOnline => {
                MessageSchedulingState::SendWhenOnline(MessageSchedulingStateSendWhenOnline {})
            }
        }
    }
}

impl Topic {
    pub(crate) fn to_td(self) -> MessageTopic {
        match self {
            Self::Forum(forum_topic_id) => {
                MessageTopic::Forum(td_api::types::MessageTopicForum { forum_topic_id })
            }
            Self::Thread(message) => MessageTopic::Thread(MessageTopicThread {
                message_thread_id: message.0,
            }),
            Self::Saved(topic) => MessageTopic::SavedMessages(MessageTopicSavedMessages {
                saved_messages_topic_id: topic.0,
            }),
        }
    }
}

impl Session {
    /// Sends /start to a bot (`sendBotStartMessage`), for the Start bar.
    pub fn start_bot(
        &self,
        bot: UserId,
        chat: ChatId,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        let request = self.client().request(&SendBotStartMessage {
            bot_user_id: bot.0,
            chat_id: chat.0,
            parameter: String::new(),
        });
        async move { request.await.map(drop).map_err(RequestError::from) }
    }

    /// Saves `text` as the draft of `chat` or its topic
    /// (`setChatDraftMessage`); a blank text removes the draft. TDLib keeps
    /// it locally and syncs it to the cloud on its own.
    pub fn set_draft(
        &self,
        chat: ChatId,
        topic: Option<Topic>,
        text: &str,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        let draft = (!text.trim().is_empty()).then(|| {
            Box::new(DraftMessage {
                reply_to: None,
                // TDLib stamps the date itself.
                date: 0,
                content: Box::new(DraftMessageContent::Text(DraftMessageContentText {
                    text: Box::new(FormattedText {
                        text: text.to_owned(),
                        entities: Vec::new(),
                    }),
                    link_preview_options: None,
                })),
                effect_id: 0,
                suggested_post_info: None,
            })
        });
        let request = self.client().request(&SetChatDraftMessage {
            chat_id: chat.0,
            topic_id: topic.map(|topic| Box::new(topic.to_td())),
            draft_message: draft,
        });
        async move { request.await.map(drop).map_err(RequestError::from) }
    }

    /// Forwards `messages` of chat `from` to `chat` or its topic
    /// (`forwardMessages`), with their senders shown.
    pub fn forward_messages(
        &self,
        chat: ChatId,
        topic: Option<Topic>,
        from: ChatId,
        messages: &[MessageId],
        options: SendOptions,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        let mut message_ids: Vec<i64> = messages.iter().map(|message| message.0).collect();
        // TDLib wants them oldest first.
        message_ids.sort_unstable();
        let request = self.client().request(&ForwardMessages {
            chat_id: chat.0,
            topic_id: topic.map(|topic| Box::new(topic.to_td())),
            from_chat_id: from.0,
            message_ids,
            options: options.to_td(),
            send_copy: false,
            remove_caption: false,
        });
        async move { request.await.map(drop).map_err(RequestError::from) }
    }

    /// Replaces a message's text (`editMessageText`), trimmed.
    pub fn edit_text(
        &self,
        chat: ChatId,
        message: MessageId,
        text: &str,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        let request = self.client().request(&EditMessageText {
            chat_id: chat.0,
            message_id: message.0,
            reply_markup: None,
            input_message_content: Box::new(input_text(
                FormattedText {
                    text: text.trim().to_owned(),
                    entities: Vec::new(),
                },
                false,
            )),
        });
        async move { request.await.map(drop).map_err(RequestError::from) }
    }

    /// Sends `text` without its outer whitespace, split into as many
    /// messages as its length needs, in order, each replying to `reply_to`
    /// as tdesktop's parts do; nothing when it is blank.
    pub fn send_text(
        &self,
        chat: ChatId,
        topic: Option<Topic>,
        reply_to: Option<MessageId>,
        (text, emoji): (&str, &[CustomEmojiSpan]),
        options: SendOptions,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        let requests: Vec<_> = split_for_sending(text, MAX_MESSAGE_LENGTH, emoji)
            .into_iter()
            .enumerate()
            .map(|(index, part)| {
                self.client().request(&SendMessage {
                    chat_id: chat.0,
                    topic_id: topic.map(|topic| Box::new(topic.to_td())),
                    reply_to: reply(reply_to),
                    options: options.to_td(),
                    reply_markup: None,
                    // The draft goes with the first part.
                    input_message_content: Box::new(input_text(
                        custom_emoji(text, part, emoji),
                        index == 0,
                    )),
                })
            })
            .collect();
        async move {
            // One at a time, so the parts arrive in order.
            for request in requests {
                request.await.map_err(RequestError::from)?;
            }
            Ok(())
        }
    }
}

/// A plain reply to `message` in the same chat.
pub(crate) fn reply(message: Option<MessageId>) -> Option<Box<InputMessageReplyTo>> {
    message.map(|message| {
        Box::new(InputMessageReplyTo::Message(InputMessageReplyToMessage {
            message_id: message.0,
            quote: None,
            checklist_task_id: 0,
            poll_option_id: String::new(),
        }))
    })
}

fn custom_emoji(text: &str, part: Range<usize>, emoji: &[CustomEmojiSpan]) -> FormattedText {
    let entities = emoji
        .iter()
        .filter_map(|span| {
            let range = &span.range;
            if range.start < part.start || range.end > part.end || range.is_empty() {
                return None;
            }
            let offset = text.get(part.start..range.start)?.encode_utf16().count();
            let length = text.get(range.clone())?.encode_utf16().count();
            Some(TextEntity {
                offset: i32::try_from(offset).ok()?,
                length: i32::try_from(length).ok()?,
                r#type: Box::new(TextEntityType::CustomEmoji(TextEntityTypeCustomEmoji {
                    custom_emoji_id: span.id.0,
                })),
            })
        })
        .collect();
    FormattedText {
        text: text[part].to_owned(),
        entities,
    }
}

fn input_text(text: FormattedText, clear_draft: bool) -> InputMessageContent {
    InputMessageContent::InputMessageText(InputMessageText {
        text: Box::new(text),
        link_preview_options: None,
        clear_draft,
    })
}

/// Cuts at the last line break or space before the UTF-16 limit.
fn split_for_sending(text: &str, max: usize, emoji: &[CustomEmojiSpan]) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let mut rest = text.trim();
    if rest.is_empty() || max < 2 {
        return parts;
    }
    let mut start = text.len() - text.trim_start().len();
    while !rest.is_empty() {
        let limit = utf16_prefix(rest, max);
        if limit == rest.len() {
            parts.push(start..start + rest.len());
            break;
        }
        let head = &rest[..limit];
        let cut = head
            .rfind('\n')
            .or_else(|| head.rfind(char::is_whitespace))
            .filter(|cut| *cut > 0)
            .unwrap_or(limit);
        let cut = emoji
            .iter()
            .filter_map(|span| {
                let range = &span.range;
                (start < range.start
                    && range.start < start + cut
                    && range.end > start + cut
                    && text.is_char_boundary(range.start))
                .then(|| range.start - start)
            })
            .min()
            .unwrap_or(cut);
        parts.push(start..start + rest[..cut].trim_end().len());
        let next = rest[cut..].trim_start();
        start += rest.len() - next.len();
        rest = next;
    }
    parts
}

/// The byte length of the longest prefix of `text` within `max` UTF-16
/// units.
fn utf16_prefix(text: &str, max: usize) -> usize {
    let mut units = 0;
    for (index, c) in text.char_indices() {
        units += c.len_utf16();
        if units > max {
            return index;
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tagged_emoji_become_entities_even_after_trimming_and_splitting() {
        let text = "  😀a😀 b😀";
        let emoji = [
            CustomEmojiSpan {
                range: 7..11,
                id: CustomEmojiId(2),
            },
            CustomEmojiSpan {
                range: 13..17,
                id: CustomEmojiId(1),
            },
        ];
        let parts = split_for_sending(text, 5, &emoji);
        let first = custom_emoji(text, parts[0].clone(), &emoji);
        let second = custom_emoji(text, parts[1].clone(), &emoji);
        assert_eq!(
            (first.text.as_str(), second.text.as_str()),
            ("😀a😀", "b😀")
        );
        assert_eq!(first.entities.len(), 1);
        assert_eq!((first.entities[0].offset, first.entities[0].length), (3, 2));
        assert_eq!(second.entities.len(), 1);
        assert_eq!(
            (second.entities[0].offset, second.entities[0].length),
            (1, 2)
        );
    }

    #[test]
    fn a_valid_custom_emoji_is_kept_whole_at_a_message_boundary() {
        let text = "aaaa👍🏾x";
        let emoji = [CustomEmojiSpan {
            range: 4..12,
            id: CustomEmojiId(42),
        }];
        let parts = split_for_sending(text, 6, &emoji);
        assert_eq!(parts, [0..4, 4..13]);
        assert_eq!(
            custom_emoji(text, parts[1].clone(), &emoji).entities[0].length,
            4
        );
    }

    fn split(text: &str, max: usize) -> Vec<&str> {
        split_for_sending(text, max, &[])
            .into_iter()
            .map(|range| &text[range])
            .collect()
    }

    #[test]
    fn default_options_send_none_and_others_map_to_tdlib() {
        assert_eq!(SendOptions::default().to_td(), None);
        let options = SendOptions {
            sound: Sound::Silent,
            schedule: Some(Schedule::WhenOnline),
        }
        .to_td()
        .expect("non-default options");
        assert!(options.disable_notification);
        assert!(matches!(
            options.scheduling_state.as_deref(),
            Some(MessageSchedulingState::SendWhenOnline(_))
        ));
        let at = SendOptions {
            schedule: Some(Schedule::At(1_900_000_000)),
            ..SendOptions::default()
        }
        .to_td()
        .expect("non-default options");
        assert!(!at.disable_notification);
        assert!(matches!(
            at.scheduling_state.as_deref(),
            Some(MessageSchedulingState::SendAtDate(state)) if state.send_date == 1_900_000_000
        ));
    }

    #[test]
    fn blank_text_sends_nothing() {
        assert!(split(" \n\t ", 10).is_empty());
    }

    #[test]
    fn short_text_is_one_trimmed_message() {
        assert_eq!(split("  hi there \n", 4096), ["hi there"]);
    }

    #[test]
    fn long_text_breaks_at_lines_then_spaces() {
        assert_eq!(split("one two\nthree four", 12), ["one two", "three four"]);
        assert_eq!(split("alpha beta gamma", 12), ["alpha beta", "gamma"]);
        assert_eq!(split("abcdefgh", 3), ["abc", "def", "gh"]);
    }

    #[test]
    fn the_limit_counts_utf16_units() {
        // Each emoji is two units.
        assert_eq!(split("😀😀😀", 4), ["😀😀", "😀"]);
    }
}
