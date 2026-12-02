//! Style values taken from Telegram Desktop by `tools/style-gen`.
//!
//! The generated modules mirror tdesktop's `.style` files ([`basic`],
//! [`widgets`], [`intro`]); the types they use are defined here. Sizes are
//! logical pixels at 100 % interface scale, and colors name palette entries so
//! a theme can replace them.

pub mod color;
mod generated;
pub mod geometry;
pub mod icons;
pub mod typography;

pub use generated::*;

#[cfg(test)]
mod tests {
    use super::color::{Color, ColorId, ColorRef, Palette};
    use super::geometry::{Margins, Px};
    use super::icons::icon_files;
    use super::intro;

    #[test]
    fn default_palette_matches_tdesktop() {
        let palette = Palette::default();
        assert_eq!(
            palette.get(ColorId::WindowBg),
            Color::rgba(0xff, 0xff, 0xff, 0xff)
        );
        // `windowFgOver: windowFg;` resolves to windowFg's value.
        assert_eq!(
            palette.get(ColorId::WindowFgOver),
            palette.get(ColorId::WindowFg)
        );
        // `shadowFg: #00000018;` keeps its alpha.
        assert_eq!(palette.get(ColorId::ShadowFg), Color::rgba(0, 0, 0, 0x18));
    }

    #[test]
    fn intro_styles_match_tdesktop() {
        // intro.style: `introNextButton: RoundButton(defaultActiveButton) { width: 300px; ... }`
        assert_eq!(intro::INTRO_NEXT_BUTTON.width, Px(300));
        assert_eq!(intro::INTRO_NEXT_BUTTON.radius, Px(6));
        // Inherited from defaultActiveButton in widgets.style.
        assert_eq!(
            intro::INTRO_NEXT_BUTTON.text_bg,
            ColorRef::Palette(ColorId::ActiveButtonBg)
        );
        assert!(intro::INTRO_NEXT_BUTTON.style.font.semibold);
        // `font(boxFontSize semibold)` with `boxFontSize: 14px` from basic.style.
        assert_eq!(intro::INTRO_NEXT_BUTTON.style.font.size, Px(14));
        // `introPhone: InputField(introCountry) { textMargins: ...; width: 225px; }`
        assert_eq!(intro::INTRO_PHONE.width, Px(225));
        assert_eq!(intro::INTRO_PHONE.height_min, Px(61));
        assert_eq!(intro::INTRO_PHONE.text_margins, Margins::new(12, 27, 12, 6));
        assert!(icon_files("intro_country_dropdown").is_some());
    }
}
