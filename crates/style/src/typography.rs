//! Font choices used by generated style values.

use crate::geometry::Px;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Font {
    pub size: Px,
    /// tdesktop draws both bold and semibold at the semibold weight.
    pub semibold: bool,
    pub italic: bool,
    pub underline: bool,
    pub family: &'static str,
}

impl Font {
    pub const DEFAULT: Self = Self {
        size: Px(13),
        semibold: false,
        italic: false,
        underline: false,
        family: "",
    };
}
