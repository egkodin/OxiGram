//! Paints selections and placeholders from text layout and animation values.

use std::ops::Range;

use gpui::{
    Bounds, Hsla, PaintQuad, Pixels, Point, ShapedLine, SharedString, Window, fill, point, px,
};

use super::layout::Layout;
use crate::anim::{interpolate, mix};
use crate::font::{font, font_height};
use crate::input::{plain_run, px_of};
use crate::theme::hsla;

/// A box under the selected part of each row.
pub(super) fn selection_quads(
    selected: &Range<usize>,
    layout: &Layout,
    origin: Point<Pixels>,
    color: Hsla,
) -> Vec<PaintQuad> {
    if selected.is_empty() {
        return Vec::new();
    }
    (layout.row_of(selected.start)..=layout.row_of(selected.end))
        .filter_map(|row| {
            let range = layout.row_range(row);
            let (start, end) = (selected.start.max(range.start), selected.end.min(range.end));
            if start >= end {
                return None;
            }
            // A wrapped row's first offset reads as the end of the row above.
            let left = if start == range.start {
                px(0.0)
            } else {
                layout.position(start).x
            };
            #[expect(clippy::cast_precision_loss, reason = "row counts are small")]
            let top = layout.line_height * row as f32;
            Some(fill(
                Bounds::from_corners(
                    origin + point(left, top),
                    origin + point(layout.position(end).x, top + layout.line_height),
                ),
                color,
            ))
        })
        .collect()
}

pub(super) struct Placeholder<'a> {
    pub(super) text: &'a SharedString,
    pub(super) margin: Pixels,
    pub(super) hidden: f32,
    pub(super) focused: f32,
}

/// The placeholder, sliding right and fading as text appears.
pub(super) fn placeholder_line(
    placeholder: Placeholder<'_>,
    st: &style::widgets::InputField,
    bounds: Bounds<Pixels>,
    palette: &style::color::Palette,
    window: &Window,
) -> Option<(ShapedLine, Point<Pixels>, Pixels)> {
    let Placeholder {
        text,
        margin,
        hidden,
        focused,
    } = placeholder;
    if text.is_empty() || hidden >= 1.0 {
        return None;
    }
    let mut color = hsla(mix(
        st.placeholder_fg.resolve(palette),
        st.placeholder_fg_active.resolve(palette),
        focused,
    ));
    color.a *= 1.0 - hidden;
    let run = plain_run(text.len(), &font(st.placeholder_font), color);
    let line = window.text_system().shape_line(
        text.clone(),
        px_of(st.placeholder_font.size),
        &[run],
        None,
    );
    #[expect(clippy::cast_precision_loss, reason = "style sizes are small")]
    let shift = px(interpolate(0.0, -st.placeholder_shift.0 as f32, hidden));
    let origin = point(
        bounds.left() + margin + px_of(st.placeholder_margins.left) + shift,
        bounds.top() + margin + px_of(st.placeholder_margins.top),
    );
    Some((line, origin, font_height(st.placeholder_font)))
}
