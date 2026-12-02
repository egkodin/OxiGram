//! RGBA values and references resolved against the current palette.

mod colors;
mod ids;

pub use ids::ColorId;

/// An sRGB color with straight (not premultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// A color in a style value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorRef {
    /// A palette entry, which themes can change.
    Palette(ColorId),
    /// A fixed color: `transparent`, or a field the style left unset (black).
    Fixed(Color),
}

impl ColorRef {
    /// The color under `palette`.
    #[must_use]
    pub const fn resolve(self, palette: &Palette) -> Color {
        match self {
            Self::Palette(id) => palette.get(id),
            Self::Fixed(color) => color,
        }
    }
}

/// A bundled Telegram Desktop color theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette(usize);

impl Palette {
    /// The color `id` names.
    #[must_use]
    pub const fn get(&self, id: ColorId) -> Color {
        let [r, g, b, a] = colors::COLORS[id as usize][self.0].to_be_bytes();
        Color::rgba(r, g, b, a)
    }
}

impl Default for Palette {
    fn default() -> Self {
        Self::DEFAULT
    }
}
