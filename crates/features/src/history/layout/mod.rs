//! How neighbors shape a message in the history: grouping into one bubble
//! run (`Element::computeIsAttachToPrevious`) and the date badges between
//! days.

pub(super) mod grouped_layout;
pub(super) mod headers;
pub(in crate::history) mod pills;
pub(super) mod reaction_icon;
pub(super) mod top_bar;

use jiff::tz::TimeZone;
use model::message::{Content, Message};

/// Messages closer than this join the previous one's run
/// (`kAttachMessageToPreviousSecondsDelta`).
const ATTACH_SECONDS: u32 = 900;

/// Whether `message` continues the run of `previous`: the same sender,
/// within 15 minutes, on the same day, and neither is a service message.
pub(crate) fn is_attached(previous: &Message, message: &Message, tz: &TimeZone) -> bool {
    !is_service(previous)
        && !is_service(message)
        && previous.sender == message.sender
        && message.date.abs_diff(previous.date) < ATTACH_SECONDS
        && crate::presentation::date_format::day(previous.date, tz)
            == crate::presentation::date_format::day(message.date, tz)
}

pub(crate) fn is_service(message: &Message) -> bool {
    matches!(message.content, Content::Service(_))
}

/// A count shortened past 10,000: "12.3K", "4M" (`FormatCountToShort`).
pub(crate) fn short_count(count: i32) -> String {
    let count = i64::from(count);
    let (divider, suffix) = match count.abs() {
        abs if abs >= 1_000_000_000 => (1_000_000_000, 'B'),
        abs if abs >= 1_000_000 => (1_000_000, 'M'),
        abs if abs >= 10_000 => (1_000, 'K'),
        _ => return count.to_string(),
    };
    let tenths = count / (divider / 10);
    match tenths % 10 {
        0 => format!("{}{suffix}", tenths / 10),
        rest => format!("{}.{}{suffix}", tenths / 10, rest.abs()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::message::Sender;
    use model::text::FormattedText;
    use model::{ChatId, MessageId, UserId};

    fn message(sender: i64, date: i32) -> Message {
        Message {
            date,
            ..Message::new(
                MessageId(1),
                ChatId(1),
                Sender::User(UserId(sender)),
                Content::text(FormattedText::plain("hi")),
            )
        }
    }

    #[test]
    fn same_sender_within_fifteen_minutes_on_one_day_attaches() {
        let utc = TimeZone::UTC;
        assert!(!is_attached(
            &message(1, i32::MIN),
            &message(1, i32::MAX),
            &utc
        ));
        let noon = 12 * 3600;
        assert!(is_attached(
            &message(1, noon),
            &message(1, noon + 899),
            &utc
        ));
        assert!(!is_attached(
            &message(1, noon),
            &message(1, noon + 900),
            &utc
        ));
        assert!(!is_attached(&message(1, noon), &message(2, noon + 1), &utc));
        // Midnight splits a run, as the date badge sits between.
        let midnight = 24 * 3600;
        assert!(!is_attached(
            &message(1, midnight - 10),
            &message(1, midnight + 10),
            &utc
        ));
        let mut service = message(1, noon + 1);
        service.content = Content::Service(model::message::Service::ScreenshotTaken);
        assert!(!is_attached(&message(1, noon), &service, &utc));
    }

    #[test]
    fn counts_shorten_past_ten_thousand() {
        assert_eq!(short_count(9_999), "9999");
        assert_eq!(short_count(12_345), "12.3K");
        assert_eq!(short_count(20_000), "20K");
        assert_eq!(short_count(4_000_000), "4M");
    }
}
