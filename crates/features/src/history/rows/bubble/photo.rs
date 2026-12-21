//! A photo in its bubble (`HistoryView::Photo`): sized from its dimensions
//! before it loads, the minithumbnail until the download completes, and the
//! time on a dark pill over it when no caption follows.

use gpui::prelude::FluentBuilder as _;
use gpui::{App, Corners, Div, ParentElement as _, Styled, div, px};
use model::message::{Content, Message};
use style::chat::{
    MEDIA_CAPTION_SKIP, MEDIA_IN_BUBBLE_SKIP, MSG_DATE_IMG_DELTA, MSG_DATE_IMG_PADDING,
    MSG_PADDING, WEB_PAGE_DESCRIPTION_FONT, WEB_PAGE_TITLE_FONT,
};
use style::color::ColorId;
use style::geometry::Px;
use ui::color;

use crate::history::album::{self, Pictures};
use crate::history::bubble::{self, Foot, InfoOn, Item};
use crate::px_of;

/// Stickers and round videos stand alone, outside any bubble
/// (`UnwrappedMedia`).
fn is_unwrapped(message: &Message) -> bool {
    matches!(
        message.content,
        Content::Sticker { .. } | Content::VideoNote { .. } | Content::Emoji { .. }
    )
}

/// The time on its pill in the photo's corner (`InfoDisplayType::Image`).
fn info_over(item: &Item<'_>, out: bool, cx: &App) -> Div {
    info_pill(item, out, cx)
        .absolute()
        .right(px_of(MSG_DATE_IMG_DELTA))
        .bottom(px_of(MSG_DATE_IMG_DELTA))
}

/// The time on its pill, wherever it goes.
pub(in crate::history) fn info_pill(item: &Item<'_>, out: bool, cx: &App) -> Div {
    // Unwrapped media have the time on the service pill (`InfoDisplayType::Background`).
    let bg = match (is_unwrapped(item.message), item.is_selected) {
        (true, false) => ColorId::MsgServiceBg,
        (true, true) => ColorId::MsgServiceBgSelected,
        (false, true) => ColorId::MsgDateImgBgSelected,
        (false, false) => ColorId::MsgDateImgBg,
    };
    div()
        .px(px_of(MSG_DATE_IMG_PADDING.x))
        .py(px_of(MSG_DATE_IMG_PADDING.y))
        .rounded_full()
        .bg(color(cx, bubble::palette(bg)))
        .child(bubble::info_content(item, out, InfoOn::Image, cx))
}

/// The bubble: name and headers, the picture, then the caption and the
/// reactions under it with the time.
pub(in crate::history) fn bubble(
    item: &mut Item<'_>,
    out: bool,
    pictures: Pictures,
    cx: &App,
) -> Div {
    let width = px_of(Px(pictures.width));
    let is_alone = is_unwrapped(item.message);
    // tdesktop paints the name inside a bubble only; stickers and rounds
    // have none (`Message::paintFromName`).
    let name = (!is_alone)
        .then(|| bubble::name_line(item, out, cx))
        .flatten();
    let headers = bubble::headers(item, out, cx);
    let has_header = name.is_some() || !headers.is_empty();
    let has_caption = bubble::caption(item.message).is_some_and(|caption| !caption.text.is_empty());
    let place = crate::history::location::lines(item.message, cx);
    let has_transcript = item.visible_transcript().is_some();
    let has_below = has_caption || has_transcript || place.is_some() || !item.reactions.is_empty();
    let comments = item.comments.take().map(|comments| {
        crate::history::comments::button(comments, item.message.id.0, item.is_selected, cx)
    });
    let foot = if has_below || comments.is_some() {
        Foot::Tail
    } else {
        Foot::Media
    };
    let (frame, fg) = bubble::frame(out, item.is_selected, &item.run, foot, cx);
    let edges = match &item.message.content {
        Content::Sticker { .. } | Content::Emoji { .. } => Corners::default(),
        Content::VideoNote { .. } => Corners::all(px_of(Px(pictures.width)) / 2.0),
        _ => bubble::corners(out, &item.run, foot),
    };
    // shortcut: a reply or forward on a sticker or round sits above it in a bubble; tdesktop draws it beside the media (`UnwrappedMedia::drawSurrounding`).
    let corners = if is_alone {
        edges
    } else {
        Corners {
            top_left: if has_header { px(0.0) } else { edges.top_left },
            top_right: if has_header { px(0.0) } else { edges.top_right },
            bottom_left: if has_below || comments.is_some() {
                px(0.0)
            } else {
                edges.bottom_left
            },
            bottom_right: if has_below || comments.is_some() {
                px(0.0)
            } else {
                edges.bottom_right
            },
        }
    };
    let header = has_header.then(|| {
        div()
            .pt(px_of(MSG_PADDING.top))
            .pl(px_of(MSG_PADDING.left))
            .pr(px_of(MSG_PADDING.right))
            .pb(px_of(MEDIA_IN_BUBBLE_SKIP))
            .children(name)
            .children(headers)
    });
    // Keep the circle on the wallpaper when the transcript opens.
    let (frame, below_frame) = if has_transcript && !has_header && comments.is_none() {
        (
            div().relative(),
            frame.p_0().mt(px_of(MEDIA_IN_BUBBLE_SKIP)),
        )
    } else if has_header || has_below || comments.is_some() {
        (frame, div())
    } else {
        (div().relative(), div())
    };
    let transcript = bubble::transcript_block(item, fg, has_caption, cx);
    let transcription = item.transcription.take().map(|button| {
        let accent = if out {
            ColorId::MsgFileOutBg
        } else {
            ColorId::MsgFileInBg
        };
        div()
            .absolute()
            .top_0()
            .when(out, |view| view.left_0())
            .when(!out, |view| view.right_0())
            .child(button.element(
                item.message.id.0.cast_unsigned(),
                bubble::palette(accent),
                cx,
            ))
    });
    let picture = div()
        .relative()
        .child(album::mosaic(pictures, corners, item.is_selected, cx))
        .children(transcription)
        .when(!has_below, |this| this.child(info_over(item, out, cx)));
    let below = has_below.then(|| {
        let room = bubble::info_content(item, out, InfoOn::Bubble, cx);
        let reactions = std::mem::take(&mut item.reactions);
        below_frame
            .relative()
            .pt(px_of(if has_caption || has_transcript {
                MEDIA_CAPTION_SKIP
            } else if place.is_some() {
                MEDIA_IN_BUBBLE_SKIP
            } else {
                Px(0)
            }))
            .pl(px_of(MSG_PADDING.left))
            .pr(px_of(MSG_PADDING.right))
            .pb(px_of(MSG_PADDING.bottom))
            .children(transcript)
            .when(has_caption, |this| {
                this.child(bubble::text_block(item, out, fg, cx))
            })
            .when_some(place, |this, place| {
                this.child(place_lines(
                    place,
                    (reactions.is_empty()).then(|| bubble::time_room(item, out, cx)),
                    fg,
                    cx,
                ))
            })
            .when(!reactions.is_empty(), |this| {
                this.child(crate::history::reactions::row(
                    reactions,
                    out,
                    item.is_selected,
                    room,
                    cx,
                ))
            })
            .child(bubble::info(item, out, cx))
    });
    frame
        .p_0()
        .w(width)
        .min_w_0()
        .children(header)
        .child(picture)
        .children(below)
        .children(comments.map(|button| {
            // The text bubble's padding, which the button's margins undo;
            // the gap over its line is the caption's own bottom padding.
            div()
                .mt(-px_of(MSG_PADDING.bottom))
                .pl(px_of(MSG_PADDING.left))
                .pr(px_of(MSG_PADDING.right))
                .pb(px_of(MSG_PADDING.bottom))
                .child(button)
        }))
}

/// A venue's title and address in the link preview's fonts, the time
/// beside the last line.
fn place_lines(
    (title, address): (String, String),
    room: Option<String>,
    fg: ColorId,
    cx: &App,
) -> Div {
    let fg = color(cx, bubble::palette(fg));
    let mut parts = vec![(title, WEB_PAGE_TITLE_FONT, fg, 2)];
    if !address.is_empty() {
        parts.push((address, WEB_PAGE_DESCRIPTION_FONT, fg, 3));
    }
    let last = parts.len() - 1;
    div().children(parts.into_iter().enumerate().map(|(index, part)| {
        crate::history::web_page::line(part, (index == last).then(|| room.clone()).flatten())
    }))
}
