use gpui::{
    AnyElement, FontWeight, Hsla, IntoElement as _, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _,
};
use style::media_player::MEDIA_PLAYER_NAME;
use ui::{font, font_height};

use crate::px_of;

/// The performer in semibold, then the title (`textWithEntities(true)`).
pub(super) fn track_label(performer: &str, title: &str, fg: Hsla) -> AnyElement {
    let style = &MEDIA_PLAYER_NAME.style.font;
    let text = if performer.is_empty() {
        title.to_owned()
    } else {
        format!(" \u{2013} {title}")
    };
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .font(font(*style))
        .text_size(px_of(style.size))
        .line_height(font_height(*style))
        .text_color(fg)
        .when(!performer.is_empty(), |label| {
            label.child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(performer.to_owned()),
            )
        })
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(text),
        )
        .into_any_element()
}
