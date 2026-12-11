//! The calendar a date badge opens (`CalendarBox`): a month of days, and a
//! click on one jumps to its first message (`showCalendar`).

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, ZonedDateTime};
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Context, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement, Render, StatefulInteractiveElement as _, Styled, WeakEntity,
    Window, div, prelude::FluentBuilder as _,
};
use i18n::{Key, Strings, key};
use style::basic::NORMAL_FONT;
use style::boxes::{
    CALENDAR_NEXT, CALENDAR_NEXT_DISABLED, CALENDAR_PREVIOUS, CALENDAR_PREVIOUS_DISABLED,
    CALENDAR_TITLE_HEIGHT, DEFAULT_CALENDAR_SIZES,
};
use style::color::{ColorId, ColorRef};
use style::icons::Icon;
use style::layers::{BOX_TITLE_FONT, DEFAULT_BOX};
use style::widgets::IconButton as IconButtonStyle;
use ui::{BoxFrame, IconButton, RoundButton, color, font, font_height, icon};

use crate::history::HistoryView;
use crate::lang::{strings, tr};
use crate::layers::Layers;
use crate::px_of;
use crate::store::spawn;

const DAYS_IN_WEEK: u32 = 7;
/// Telegram started in August 2013, so no chat is older.
const TELEGRAM_START: (i16, i8, i8) = (2013, 8, 1);

const WEEKDAYS: [Key; 7] = [
    key::lng_weekday1,
    key::lng_weekday2,
    key::lng_weekday3,
    key::lng_weekday4,
    key::lng_weekday5,
    key::lng_weekday6,
    key::lng_weekday7,
];
const MONTHS: [Key; 12] = [
    key::lng_month1,
    key::lng_month2,
    key::lng_month3,
    key::lng_month4,
    key::lng_month5,
    key::lng_month6,
    key::lng_month7,
    key::lng_month8,
    key::lng_month9,
    key::lng_month10,
    key::lng_month11,
    key::lng_month12,
];

/// What a chosen day does.
type OnChosen = Rc<dyn Fn(Date, &mut Window, &mut App)>;

/// `month` moved by `delta` months, if the calendar has it.
fn shifted(month: Date, delta: i32) -> Option<Date> {
    month.checked_add(Span::new().months(delta)).ok()
}

/// The days the grid shows for `month`: whole weeks from Monday, the
/// neighbouring months' days at either end.
// shortcut: weeks start on Monday and one month shows at a time; tdesktop follows the locale's first weekday and scrolls through every month.
fn grid(month: Date) -> Vec<Date> {
    let first = month.first_of_month();
    let shift = u32::from(first.weekday().to_monday_zero_offset().unsigned_abs());
    let days = u32::from(first.days_in_month().unsigned_abs());
    let cells = (shift + days).div_ceil(DAYS_IN_WEEK) * DAYS_IN_WEEK;
    (0..cells)
        .filter_map(|cell| {
            first
                .checked_add(Span::new().days(i64::from(cell) - i64::from(shift)))
                .ok()
        })
        .collect()
}

/// "October 2026" (`lng_month_year`).
fn title(strings: &Strings, month: Date) -> String {
    let name = MONTHS[(month.month() - 1) as usize];
    i18n::fill(
        strings.text(key::lng_month_year),
        &[
            ("month", strings.text(name)),
            ("year", &month.year().to_string()),
        ],
    )
}

/// What the calendar shows and does.
pub(in crate::history) struct Calendar {
    pub highlighted: Date,
    pub min: Date,
    pub max: Date,
    pub on_chosen: OnChosen,
}

struct CalendarBox {
    month: Date,
    calendar: Calendar,
    layers: WeakEntity<Layers>,
    focus: FocusHandle,
}

impl Focusable for CalendarBox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CalendarBox {
    fn close(&self, window: &mut Window, cx: &mut App) {
        if let Some(layers) = self.layers.upgrade() {
            layers.update(cx, |layers, cx| layers.close(window, cx));
        }
    }

    /// The month `delta` away, unless it is past the chat's first or last day.
    fn target(&self, delta: i32) -> Option<Date> {
        let range = self.calendar.min.first_of_month()..=self.calendar.max.first_of_month();
        shifted(self.month, delta).filter(|month| range.contains(month))
    }

    fn arrow(
        &self,
        id: &'static str,
        delta: i32,
        (enabled, disabled): (&'static IconButtonStyle, Icon),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.target(delta).is_none() {
            return disabled_arrow(enabled, disabled);
        }
        let weak = cx.weak_entity();
        IconButton::new(id, enabled)
            .on_click(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(month) = this.target(delta) {
                        this.month = month;
                        cx.notify();
                    }
                });
            })
            .into_any_element()
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let st = &DEFAULT_CALENDAR_SIZES;
        let cell = px_of(st.cell_size.width);
        let days_fg = color(cx, ColorRef::Palette(ColorId::BoxTitleAdditionalFg));
        let title_row = div()
            .h(px_of(CALENDAR_TITLE_HEIGHT))
            .flex()
            .items_center()
            .pl(px_of(st.padding.left) + (cell - px_of(st.cell_inner)) / 2.0)
            .pr(px_of(st.padding.right))
            .child(
                div()
                    .flex_1()
                    .font(font(BOX_TITLE_FONT))
                    .text_size(px_of(BOX_TITLE_FONT.size))
                    .line_height(font_height(BOX_TITLE_FONT))
                    .text_color(color(cx, ColorRef::Palette(ColorId::BoxTitleFg)))
                    .child(title(strings(cx), self.month)),
            )
            .child(self.arrow(
                "calendar-previous",
                -1,
                (&CALENDAR_PREVIOUS, CALENDAR_PREVIOUS_DISABLED),
                cx,
            ))
            .child(self.arrow(
                "calendar-next",
                1,
                (&CALENDAR_NEXT, CALENDAR_NEXT_DISABLED),
                cx,
            ));
        let days = div()
            .h(px_of(st.days_height))
            .flex()
            .pl(px_of(st.padding.left))
            .font(font(NORMAL_FONT))
            .text_size(px_of(NORMAL_FONT.size))
            .line_height(font_height(NORMAL_FONT))
            .text_color(days_fg)
            .children(WEEKDAYS.map(|day| div().w(cell).text_center().child(tr(cx, day))));
        div().child(title_row).child(days)
    }

    fn day(&self, date: Date, cx: &mut Context<Self>) -> AnyElement {
        let st = &DEFAULT_CALENDAR_SIZES;
        let calendar = &self.calendar;
        let is_grayed = date.first_of_month() != self.month;
        let is_enabled = (calendar.min..=calendar.max).contains(&date);
        let is_highlighted = date == calendar.highlighted;
        let palette = |id| color(cx, ColorRef::Palette(id));
        let fg = match (is_highlighted, is_enabled, is_grayed) {
            (_, _, true) => palette(ColorId::WindowSubTextFg),
            (true, _, false) => palette(ColorId::DialogsNameFgActive),
            (false, true, false) => palette(ColorId::BoxTextFg),
            (false, false, false) => palette(ColorId::WindowSubTextFg),
        };
        let inner = px_of(st.cell_inner);
        let circle = div()
            .id((
                "calendar-day",
                u32::from(date.day_of_year().unsigned_abs()) << 16 | u32::from(date.year() as u16),
            ))
            .size(inner)
            .rounded(inner / 2.0)
            .flex()
            .items_center()
            .justify_center()
            .text_color(fg)
            .when(is_highlighted, |this| {
                this.bg(palette(if is_grayed {
                    ColorId::WindowBgOver
                } else {
                    ColorId::DialogsBgActive
                }))
            })
            .when(is_enabled, |this| {
                let weak = cx.weak_entity();
                this.cursor_pointer()
                    .when(!is_highlighted, |this| {
                        this.hover(|style| style.bg(palette(ColorId::WindowBgOver)))
                    })
                    .on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| this.choose(date, window, cx));
                    })
            })
            .child(date.day().to_string());
        div()
            .w(px_of(st.cell_size.width))
            .h(px_of(st.cell_size.height))
            .flex()
            .items_center()
            .justify_center()
            .child(circle)
            .into_any_element()
    }

    fn choose(&mut self, date: Date, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        (self.calendar.on_chosen)(date, window, cx);
    }
}

impl Render for CalendarBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let st = &DEFAULT_CALENDAR_SIZES;
        let days: Vec<_> = grid(self.month)
            .into_iter()
            .map(|date| self.day(date, cx))
            .collect();
        let rows = div()
            .flex()
            .flex_wrap()
            .pl(px_of(st.padding.left))
            .pr(px_of(st.padding.right))
            .font(font(NORMAL_FONT))
            .text_size(px_of(NORMAL_FONT.size))
            .line_height(font_height(NORMAL_FONT))
            .children(days);
        let entity = cx.entity();
        let close = RoundButton::new(
            "calendar-close",
            &DEFAULT_BOX.button,
            tr(cx, key::lng_close),
        )
        .on_click(move |_, window, cx| entity.update(cx, |this, cx| this.close(window, cx)));
        div().track_focus(&self.focus).child(
            BoxFrame::new("calendar-box", &DEFAULT_BOX)
                .width(px_of(st.width))
                .row(self.header(cx))
                .row(rows)
                .button(close),
        )
    }
}

/// Shows the calendar; Escape and a click outside close it.
/// An arrow that cannot step further: its dimmed icon in the button's place.
pub(in crate::history) fn disabled_arrow(enabled: &IconButtonStyle, disabled: Icon) -> AnyElement {
    div()
        .flex_none()
        .size(px_of(enabled.width))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(disabled))
        .into_any_element()
}

pub(in crate::history) fn show(
    layers: &gpui::Entity<Layers>,
    calendar: Calendar,
    window: &mut Window,
    cx: &mut App,
) {
    let weak = layers.downgrade();
    let view = cx.new(|cx| CalendarBox {
        month: calendar.highlighted.first_of_month(),
        calendar,
        layers: weak,
        focus: cx.focus_handle(),
    });
    layers.update(cx, |layers, cx| {
        layers.show_above(view, window, cx);
    });
}

/// The Unix time `date` starts at here.
fn day_start(date: Date) -> Option<i64> {
    let midnight = date.at(0, 0, 0, 0);
    crate::presentation::date_format::earliest_in(&TimeZone::system(), midnight)
        .map(|time| time.timestamp().as_second())
}

impl HistoryView {
    /// Opens the calendar at `day`, from the chat's first day to today.
    pub(in crate::history) fn show_calendar(
        &mut self,
        day: Date,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (year, month, first_day) = TELEGRAM_START;
        let start = Date::new(year, month, first_day).unwrap_or(day);
        let first_loaded = self
            .store
            .read(cx)
            .state()
            .history(self.key())
            .filter(|history| history.older_page().is_none())
            .and_then(|history| history.messages().first())
            .and_then(|message| {
                crate::presentation::date_format::day(message.date, &TimeZone::system())
            });
        let today = ZonedDateTime::now().date();
        let weak = cx.weak_entity();
        let calendar = Calendar {
            highlighted: day,
            min: first_loaded.unwrap_or(start).min(day),
            max: today.max(day),
            on_chosen: Rc::new(move |date, _, cx| {
                let _ = weak.update(cx, |this, cx| this.open_day(date, cx));
            }),
        };
        show(&self.layers, calendar, window, cx);
    }

    /// Jumps to the first message of `date` (`resolveJumpToDate`).
    fn open_day(&mut self, date: Date, cx: &mut Context<Self>) {
        let Some(start) = day_start(date) else {
            return;
        };
        let task = spawn(
            self.store
                .read(cx)
                .session()
                .message_before(self.chat, start),
            cx,
        );
        cx.spawn(async move |this, cx| match task.await {
            Ok(before) => {
                let _ = this.update(cx, |this, cx| this.jump_after(before, cx));
            }
            Err(error) => tracing::warn!(%error, "finding the day's first message failed"),
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i16, month: i8, day: i8) -> Date {
        Date::new(year, month, day).expect("a valid test date")
    }

    #[test]
    fn the_grid_covers_whole_weeks_from_monday() {
        // October 2026 starts on a Thursday and ends on a Saturday.
        let days = grid(date(2026, 10, 15));
        assert_eq!(days.len(), 35);
        assert_eq!(days.first(), Some(&date(2026, 9, 28)));
        assert_eq!(days.last(), Some(&date(2026, 11, 1)));
        // February 2027 starts on a Monday: four rows exactly.
        assert_eq!(grid(date(2027, 2, 1)).len(), 28);
    }

    #[test]
    fn the_title_names_the_month_and_year() {
        assert_eq!(
            title(&Strings::english(), date(2026, 10, 3)),
            "October 2026"
        );
    }

    #[test]
    fn months_shift_across_years() {
        assert_eq!(shifted(date(2026, 1, 1), -1), Some(date(2025, 12, 1)));
        assert_eq!(shifted(date(2026, 12, 1), 1), Some(date(2027, 1, 1)));
    }
}
