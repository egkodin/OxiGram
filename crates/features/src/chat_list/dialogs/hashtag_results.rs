//! Recently searched hashtags over the search results while a hashtag is
//! typed (`InnerWidget::HashtagResult`).

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _,
};
use style::basic::SMALL_CLOSE_ICON_OVER;
use style::chat_helpers::{
    MENTION_BG_OVER, MENTION_FG, MENTION_FG_ACTIVE, MENTION_FG_OVER, MENTION_FG_OVER_ACTIVE,
    MENTION_FONT, MENTION_HEIGHT, MENTION_TOP,
};
use style::color::{ColorId, ColorRef};
use style::dialogs::DEFAULT_DIALOG_ROW;
use ui::{color, font, font_height, icon, icon_size};

use crate::px_of;

pub(super) enum HashtagAction {
    Choose,
    Remove,
    Hover(bool),
}

/// A hashtag suggestion with the typed part emphasized.
pub(super) fn hashtag_row(
    id: ElementId,
    tag: &str,
    typed: usize,
    is_hovered: bool,
    cx: &App,
    on_action: impl Fn(HashtagAction, &mut App) + Clone + 'static,
) -> AnyElement {
    let split = tag
        .char_indices()
        .nth(typed)
        .map_or(tag.len(), |(at, _)| at);
    let (first, second) = if typed == 0 {
        (String::new(), format!("#{tag}"))
    } else {
        (format!("#{}", &tag[..split]), tag[split..].to_owned())
    };
    let (fg_active, fg) = if is_hovered {
        (MENTION_FG_OVER_ACTIVE, MENTION_FG_OVER)
    } else {
        (MENTION_FG_ACTIVE, MENTION_FG)
    };
    let close = icon_size(SMALL_CLOSE_ICON_OVER);
    let close_skip = (px_of(MENTION_HEIGHT) - close.height) / 2.0;
    let on_remove = on_action.clone();
    let on_hover = on_action.clone();
    div()
        .id(id)
        .relative()
        .h(px_of(MENTION_HEIGHT))
        .pt(px_of(MENTION_TOP))
        .pl(px_of(DEFAULT_DIALOG_ROW.padding.left))
        .pr(px_of(DEFAULT_DIALOG_ROW.padding.right))
        .bg(color(
            cx,
            if is_hovered {
                MENTION_BG_OVER
            } else {
                ColorRef::Palette(ColorId::DialogsBg)
            },
        ))
        .flex()
        .overflow_hidden()
        .whitespace_nowrap()
        .font(font(MENTION_FONT))
        .text_size(px_of(MENTION_FONT.size))
        .line_height(font_height(MENTION_FONT))
        .cursor_pointer()
        .child(
            div()
                .flex_none()
                .text_color(color(cx, fg_active))
                .child(first),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(color(cx, fg))
                .child(second),
        )
        .when(is_hovered, |row| {
            row.child(
                div()
                    .id("forget-hashtag")
                    .absolute()
                    .top(close_skip)
                    .right(close_skip)
                    .child(icon(SMALL_CLOSE_ICON_OVER))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        on_remove(HashtagAction::Remove, cx);
                    }),
            )
        })
        .on_hover(move |hovered: &bool, _, cx| on_hover(HashtagAction::Hover(*hovered), cx))
        .on_click(move |_, _, cx| on_action(HashtagAction::Choose, cx))
        .into_any_element()
}
