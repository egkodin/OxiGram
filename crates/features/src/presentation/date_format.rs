//! Local dates and times as displayed in the interface.

use i18n::{Key, Strings, key};
use jiff::civil::{Date, DateTime};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Timestamp, ZonedDateTime};

/// The local time at a Unix second in the given timezone.
pub(crate) fn at(seconds: i64, tz: &TimeZone) -> Option<ZonedDateTime> {
    Some(
        Timestamp::new(seconds, 0)
            .ok()?
            .to_zoned_datetime(tz.clone()),
    )
}

/// Select the first occurrence of a repeated local time, but reject skipped times.
pub(crate) fn earliest_in(tz: &TimeZone, civil: DateTime) -> Option<ZonedDateTime> {
    let candidate = tz.to_ambiguous_zoned_datetime(civil);
    if matches!(candidate.offset(), AmbiguousOffset::Gap { .. }) {
        return None;
    }
    candidate.earlier().ok()
}

/// The local day of a unix time.
pub(crate) fn day(unix_time: i32, tz: &TimeZone) -> Option<Date> {
    let instant = Timestamp::new(i64::from(unix_time), 0).ok()?;
    Some(tz.to_datetime(instant).date())
}

/// A message's time under its text.
// shortcut: 24-hour time as the chat list shows it; the system locale's format comes with OS integration in M7.
pub(crate) fn time(unix_time: i32, tz: &TimeZone) -> String {
    Timestamp::new(i64::from(unix_time), 0)
        .map(|instant| tz.to_datetime(instant).strftime("%H:%M").to_string())
        .unwrap_or_default()
}

/// "October 26 at 10:00", with the year once it is far from today
/// (`langDateTimeFull`).
pub(crate) fn date_time_full(strings: &Strings, unix_time: i32, now: &ZonedDateTime) -> String {
    let tz = now.time_zone();
    let day = day(unix_time, tz).unwrap_or_else(|| now.date());
    i18n::fill(
        strings.text(key::lng_mediaview_date_time),
        &[
            ("date", &date_badge(strings, day, now)),
            ("time", &time(unix_time, tz)),
        ],
    )
}

/// The badge text for `date` (`langDayOfMonthFull`): "October 26", with
/// the year once it is far from today.
pub(crate) fn date_badge(strings: &Strings, date: Date, now: &ZonedDateTime) -> String {
    month_day(strings, date, now, month_day_key(date.month()))
}

/// "Oct 26", with the year once it is far from today (`langDayOfMonth`).
pub(crate) fn short_date(strings: &Strings, date: Date, now: &ZonedDateTime) -> String {
    month_day(
        strings,
        date,
        now,
        SMALL_MONTHS[(date.month() - 1) as usize],
    )
}

fn month_day(strings: &Strings, date: Date, now: &ZonedDateTime, month: Key) -> String {
    let today = now.date();
    let month = strings.text(month);
    let day = date.day().to_string();
    if is_year_shown(date, today) {
        i18n::fill(
            strings.text(key::lng_month_day_year),
            &[
                ("month", month),
                ("day", &day),
                ("year", &date.year().to_string()),
            ],
        )
    } else {
        i18n::fill(
            strings.text(key::lng_month_day),
            &[("month", month), ("day", &day)],
        )
    }
}

/// `langDateMaybeWithYear`: other years show unless they are the next or
/// previous one within three months.
fn is_year_shown(date: Date, today: Date) -> bool {
    let months = |date: Date| i64::from(date.year()) * 12 + i64::from(date.month() - 1);
    let (year, current) = (date.year(), today.year());
    year != current && ((year - current).abs() > 1 || (months(date) - months(today)).abs() > 3)
}

pub(crate) const SMALL_MONTHS: [Key; 12] = [
    key::lng_month1_small,
    key::lng_month2_small,
    key::lng_month3_small,
    key::lng_month4_small,
    key::lng_month5_small,
    key::lng_month6_small,
    key::lng_month7_small,
    key::lng_month8_small,
    key::lng_month9_small,
    key::lng_month10_small,
    key::lng_month11_small,
    key::lng_month12_small,
];

fn month_day_key(month: i8) -> Key {
    match month {
        1 => key::lng_month_day1,
        2 => key::lng_month_day2,
        3 => key::lng_month_day3,
        4 => key::lng_month_day4,
        5 => key::lng_month_day5,
        6 => key::lng_month_day6,
        7 => key::lng_month_day7,
        8 => key::lng_month_day8,
        9 => key::lng_month_day9,
        10 => key::lng_month_day10,
        11 => key::lng_month_day11,
        _ => key::lng_month_day12,
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn local_times_reject_spring_gaps_and_choose_the_first_fall_fold() {
        let tz = TimeZone::get("America/New_York").expect("IANA zone");
        let gap = jiff::civil::datetime(2026, 3, 8, 2, 30, 0, 0);
        assert!(earliest_in(&tz, gap).is_none());
        let fold = jiff::civil::datetime(2026, 11, 1, 1, 30, 0, 0);
        let earlier = earliest_in(&tz, fold).expect("first occurrence");
        assert_eq!(earlier.offset(), jiff::tz::offset(-4));
        let later = tz
            .to_ambiguous_zoned_datetime(fold)
            .later()
            .expect("second occurrence");
        assert_eq!(
            later.timestamp().as_second() - earlier.timestamp().as_second(),
            3600
        );
        assert_eq!(
            at(earlier.timestamp().as_second(), &tz)
                .expect("Unix time")
                .datetime(),
            fold
        );
    }

    #[test]
    fn badges_show_the_year_only_far_from_today() {
        let strings = Strings::english();
        let now = jiff::civil::datetime(2026, 1, 15, 12, 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .expect("a valid fixed date");
        let date = |y, m, d| Date::new(y, m, d).expect("a valid date");
        assert_eq!(date_badge(&strings, date(2026, 1, 3), &now), "January 3");
        assert_eq!(
            date_badge(&strings, date(2025, 12, 31), &now),
            "December 31"
        );
        assert_eq!(date_badge(&strings, date(2025, 6, 1), &now), "June 1, 2025");
        assert_eq!(
            date_badge(&strings, date(2023, 1, 3), &now),
            "January 3, 2023"
        );
    }
}
