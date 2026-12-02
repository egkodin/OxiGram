//! Shapes text and computes field decoration from presentation values.

use std::ops::Range;

use gpui::{
    Bounds, Pixels, Point, ShapedLine, SharedString, TextRun, UnderlineStyle, Window, fill, point,
    px, size,
};

use super::px_of;
use crate::anim::{interpolate, mix};
use crate::font::{font, font_height};
use crate::theme::hsla;

pub(super) struct Placeholder<'a> {
    pub(super) text: &'a SharedString,
    pub(super) shift: f32,
    pub(super) focused: f32,
    pub(super) error: f32,
}

/// The placeholder moves up and shrinks while taking the focus and error colors.
pub(super) fn placeholder_line(
    placeholder: Placeholder<'_>,
    st: &style::widgets::InputField,
    bounds: Bounds<Pixels>,
    palette: &style::color::Palette,
    window: &Window,
) -> (ShapedLine, Point<Pixels>, Pixels) {
    let Placeholder {
        text,
        shift,
        focused,
        error,
    } = placeholder;
    let fg = mix(
        mix(
            st.placeholder_fg.resolve(palette),
            st.placeholder_fg_active.resolve(palette),
            focused,
        ),
        st.placeholder_fg_error.resolve(palette),
        error,
    );
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the scale is between 0 and 1"
    )]
    let scale = 1.0 - (1.0 - st.placeholder_scale as f32) * shift;
    let size = px_of(st.placeholder_font.size) * scale;
    let run = plain_run(text.len(), &font(st.placeholder_font), hsla(fg));
    let shaped = window
        .text_system()
        .shape_line(text.clone(), size, &[run], None);
    #[expect(clippy::cast_precision_loss, reason = "style sizes are small")]
    let origin = point(
        bounds.left()
            + px_of(st.text_margins.left)
            + px_of(st.placeholder_margins.left)
            + px(interpolate(0.0, st.placeholder_shift_left.0 as f32, shift)),
        bounds.top()
            + px_of(st.text_margins.top)
            + px_of(st.placeholder_margins.top)
            + px(interpolate(0.0, st.placeholder_shift.0 as f32, shift)),
    );
    (shaped, origin, font_height(st.placeholder_font) * scale)
}

/// A rounded field takes the active fill and border colors when focused.
pub(super) fn round_surrounding(
    st: &style::widgets::InputField,
    bounds: Bounds<Pixels>,
    palette: &style::color::Palette,
    is_focused: bool,
) -> gpui::PaintQuad {
    let focused = if is_focused { 1.0 } else { 0.0 };
    let divide = if st.border_denominator > 0 {
        st.border_denominator
    } else {
        1
    };
    #[expect(clippy::cast_precision_loss, reason = "border widths are small")]
    let border = px(st.border.0 as f32 / divide as f32);
    gpui::quad(
        bounds,
        px_of(st.border_radius),
        hsla(mix(
            st.text_bg.resolve(palette),
            st.text_bg_active.resolve(palette),
            focused,
        )),
        border,
        hsla(mix(
            st.border_fg.resolve(palette),
            st.border_fg_active.resolve(palette),
            focused,
        )),
        gpui::BorderStyle::Solid,
    )
}

pub(super) struct Border {
    pub(super) shown: f32,
    pub(super) opacity: f32,
    pub(super) start: Option<Pixels>,
    pub(super) error: f32,
}

/// The resting bottom border and the active line growing from the click.
pub(super) fn border_quads(
    border: Border,
    st: &style::widgets::InputField,
    bounds: Bounds<Pixels>,
    palette: &style::color::Palette,
) -> Vec<gpui::PaintQuad> {
    let Border {
        shown,
        opacity,
        start,
        error,
    } = border;
    let mut quads = Vec::with_capacity(2);
    if st.border.0 > 0 {
        let height = px_of(st.border);
        quads.push(fill(
            Bounds::new(
                point(bounds.left(), bounds.bottom() - height),
                size(bounds.size.width, height),
            ),
            hsla(st.border_fg.resolve(palette)),
        ));
    }
    if st.border_active.0 == 0 || opacity <= 0.0 {
        return quads;
    }
    let width = f32::from(bounds.size.width);
    let start = start.map_or(width / 2.0, f32::from).clamp(0.0, width);
    let from = (start * (1.0 - shown)).round();
    let to = start + ((width - start) * shown).round();
    if to <= from {
        return quads;
    }
    let mut color = hsla(mix(
        st.border_fg_active.resolve(palette),
        st.border_fg_error.resolve(palette),
        error,
    ));
    color.a *= opacity;
    let height = px_of(st.border_active);
    quads.push(fill(
        Bounds::new(
            point(bounds.left() + px(from), bounds.bottom() - height),
            size(px(to - from), height),
        ),
        color,
    ));
    quads
}

pub(crate) fn plain_run(len: usize, font: &gpui::Font, color: gpui::Hsla) -> TextRun {
    TextRun {
        len,
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// Runs for the field's text: selected text in the selection color, marked
/// (composing) text underlined.
pub(crate) fn text_runs(
    text: &str,
    font: &gpui::Font,
    color: gpui::Hsla,
    selected_color: gpui::Hsla,
    selected: &Range<usize>,
    marked: Option<&Range<usize>>,
) -> Vec<TextRun> {
    let mut cuts = vec![0, text.len(), selected.start, selected.end];
    if let Some(marked) = marked {
        cuts.extend([marked.start, marked.end]);
    }
    cuts.retain(|cut| *cut <= text.len());
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter(|pair| pair[1] > pair[0])
        .map(|pair| {
            let range = pair[0]..pair[1];
            let is_selected = selected.start <= range.start && range.end <= selected.end;
            let is_marked =
                marked.is_some_and(|marked| marked.start <= range.start && range.end <= marked.end);
            let run_color = if is_selected { selected_color } else { color };
            TextRun {
                underline: is_marked.then(|| UnderlineStyle {
                    color: Some(run_color),
                    thickness: px(1.0),
                    wavy: false,
                }),
                ..plain_run(range.len(), font, run_color)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_split_at_selection_and_composition() {
        let font = gpui::font("Open Sans");
        let runs = text_runs(
            "hello world",
            &font,
            gpui::black(),
            gpui::white(),
            &(2..5),
            Some(&(4..8)),
        );
        let lens: Vec<usize> = runs.iter().map(|run| run.len).collect();
        assert_eq!(lens, vec![2, 2, 1, 3, 3]);
        assert_eq!(runs[1].color, gpui::white());
        assert!(runs[2].underline.is_some() && runs[3].underline.is_some());
    }
}
