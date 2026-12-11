//! The time or date at the right of a chat row (`Ui::FormatDialogsDate`).
use jiff::ZonedDateTime;

/// Everything in the last 20 hours shows as a time.
const RECENT_SECONDS: i64 = 20 * 3600;
const WEEK_DAYS: i64 = 7;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DialogDate {
    Time(String),
    /// Monday is 1, as in `lng_weekday1`.
    Weekday(u32),
    Date(String),
}

// shortcut: 24-hour time and dd.mm.yy dates; the system locale's formats come with OS integration in M7.
pub(crate) fn format(unix_time: i64, now: &ZonedDateTime) -> DialogDate {
    let Some(then) = crate::presentation::date_format::at(unix_time, now.time_zone()) else {
        return DialogDate::Date(String::new());
    };
    let days = now.date().duration_since(then.date()).as_hours().abs() / 24;
    if days == 0 || (now.timestamp().as_second() - unix_time).abs() < RECENT_SECONDS {
        DialogDate::Time(then.strftime("%H:%M").to_string())
    } else if days < WEEK_DAYS {
        DialogDate::Weekday(u32::from(
            then.weekday().to_monday_one_offset().unsigned_abs(),
        ))
    } else {
        DialogDate::Date(then.strftime("%d.%m.%y").to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: i8, hour: i8) -> ZonedDateTime {
        jiff::civil::datetime(2026, 10, day, hour, 30, 0, 0)
            .to_zoned_datetime(jiff::tz::offset(3).to_time_zone())
            .expect("valid time")
    }

    #[test]
    fn picks_time_weekday_or_date() {
        let now = at(26, 10); // a Monday
        assert_eq!(
            format(at(26, 8).timestamp().as_second(), &now),
            DialogDate::Time("08:30".to_owned())
        );
        // Yesterday evening is within 20 hours.
        assert_eq!(
            format(at(25, 20).timestamp().as_second(), &now),
            DialogDate::Time("20:30".to_owned())
        );
        assert_eq!(
            format(at(23, 9).timestamp().as_second(), &now),
            DialogDate::Weekday(5)
        );
        assert_eq!(
            format(at(10, 9).timestamp().as_second(), &now),
            DialogDate::Date("10.10.26".to_owned())
        );
    }
}
