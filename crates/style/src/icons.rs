//! Resolves each icon mask name to its vector or available bitmap scales.

use crate::color::{ColorId, ColorRef};
use crate::geometry::{Margins, Size};

macro_rules! svg {
    ($name:literal) => {
        (
            $name,
            IconFiles::Svg(include_bytes!(concat!("../../icons/", $name, ".svg"))),
        )
    };
}

macro_rules! png_scale {
    ($name:literal, $suffix:literal) => {
        Some(include_bytes!(concat!("../../icons/", $name, $suffix)))
    };
    ($name:literal) => {
        None
    };
}

macro_rules! png {
    ($name:literal $(, x2 = $x2:literal)? $(, x3 = $x3:literal)?) => {
        (
            $name,
            IconFiles::Png {
                x1: include_bytes!(concat!("../../icons/", $name, ".png")),
                x2: png_scale!($name $(, $x2)?),
                x3: png_scale!($name $(, $x3)?),
            },
        )
    };
}

mod assets;
use assets::ASSETS;

/// The embedded image files of the icon mask `name`.
#[must_use]
pub fn icon_files(name: &str) -> Option<IconFiles> {
    let index = ASSETS.binary_search_by(|(key, _)| key.cmp(&name)).ok()?;
    Some(ASSETS[index].1)
}

/// An icon: one or more single-color masks drawn on top of each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Icon {
    pub parts: &'static [MonoIcon],
}

impl Icon {
    pub const EMPTY: Self = Self { parts: &[] };

    #[must_use]
    pub const fn new(parts: &'static [MonoIcon]) -> Self {
        Self { parts }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MonoIcon {
    pub mask: IconMask,
    pub color: ColorRef,
    /// Offset of the mask inside the icon's box.
    pub padding: Margins,
}

impl MonoIcon {
    pub(crate) const fn themed(name: &'static str, color: ColorId) -> Self {
        Self::new(
            IconMask::File {
                name,
                modifiers: &[],
            },
            ColorRef::Palette(color),
            Margins::new(0, 0, 0, 0),
        )
    }

    #[must_use]
    pub const fn new(mask: IconMask, color: ColorRef, padding: Margins) -> Self {
        Self {
            mask,
            color,
            padding,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconMask {
    /// An image from [`icon_files`]; its alpha is the mask. Modifiers such as
    /// `flip_horizontal` or `24x24` apply in order.
    File {
        name: &'static str,
        modifiers: &'static [&'static str],
    },
    /// A filled rectangle.
    Rect(Size),
}

/// The embedded images of one icon mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconFiles {
    /// Bitmaps for 1×, 2× and 3× scale; tdesktop ships at least the first.
    Png {
        x1: &'static [u8],
        x2: Option<&'static [u8]>,
        x3: Option<&'static [u8]>,
    },
    Svg(&'static [u8]),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_every_embedded_icon_by_name() {
        let mut previous = "";
        for &(name, files) in ASSETS {
            assert!(previous < name, "asset names are sorted and unique: {name}");
            assert_eq!(icon_files(name), Some(files));
            previous = name;
        }
    }
}
