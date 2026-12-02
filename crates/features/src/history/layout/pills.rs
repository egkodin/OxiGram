//! Service and date pills shared by message rows and the scrolling date.

use gpui::{
    App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, StatefulInteractiveElement as _, Styled as _, div,
};
use style::chat::{MSG_MAX_WIDTH, MSG_SERVICE_FONT, MSG_SERVICE_MARGIN, MSG_SERVICE_PADDING};
use style::color::{ColorId, ColorRef};
use ui::{color, font, font_height};

use crate::history::OnClick;
use crate::px_of;

/// A day's badge over its first message; a click opens the calendar.
#[derive(Clone)]
pub(in crate::history) struct DateBadge {
    pub text: SharedString,
    pub id: ElementId,
    pub on_click: OnClick,
}

pub(in crate::history) fn date_pill(badge: DateBadge, cx: &App) -> Div {
    let on_click = badge.on_click;
    pill_row(
        pill(badge.text, cx)
            .id(badge.id)
            .cursor_pointer()
            .on_click(move |event, window, cx| on_click(event, window, cx)),
    )
}

/// A centered service pill, as the date badge (`ServiceMessagePainter`).
pub(in crate::history) fn service_pill(text: SharedString, cx: &App) -> Div {
    pill_row(pill(text, cx))
}

/// The row a pill sits centered in.
fn pill_row(pill: impl IntoElement) -> Div {
    div()
        .flex()
        .justify_center()
        .pt(px_of(MSG_SERVICE_MARGIN.top))
        .pb(px_of(MSG_SERVICE_MARGIN.bottom))
        .px(px_of(MSG_SERVICE_MARGIN.left))
        .child(pill)
}

fn pill_height() -> Pixels {
    px_of(MSG_SERVICE_PADDING.top)
        + font_height(MSG_SERVICE_FONT)
        + px_of(MSG_SERVICE_PADDING.bottom)
}

/// How far a date badge reaches below its message's top.
pub(in crate::history) fn date_row_height() -> Pixels {
    px_of(MSG_SERVICE_MARGIN.top) + pill_height()
}

fn pill(text: SharedString, cx: &App) -> Div {
    let height = pill_height();
    div()
        .min_h(height)
        .max_w(px_of(MSG_MAX_WIDTH))
        .pl(px_of(MSG_SERVICE_PADDING.left))
        .pr(px_of(MSG_SERVICE_PADDING.right))
        .pt(px_of(MSG_SERVICE_PADDING.top))
        .pb(px_of(MSG_SERVICE_PADDING.bottom))
        .rounded(height / 2.0)
        .bg(color(cx, ColorRef::Palette(ColorId::MsgServiceBg)))
        .text_center()
        .font(font(MSG_SERVICE_FONT))
        .text_size(px_of(MSG_SERVICE_FONT.size))
        .line_height(font_height(MSG_SERVICE_FONT))
        .text_color(color(cx, ColorRef::Palette(ColorId::MsgServiceFg)))
        .child(text)
}
