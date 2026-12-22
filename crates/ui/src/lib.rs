//! oxigram's widgets. Each one follows a lib_ui widget of Telegram Desktop and
//! takes its sizes and colors from the matching `style` struct.

/// Soft budgets for decoded images. Visible surfaces and GPU copies are separate.
pub mod pixel_budget {
    pub const TOTAL: usize = 48 << 20;
    pub const AVATARS: usize = 8 << 20;
    pub const ANIMATIONS: usize = 12 << 20;
    pub const PHOTOS: usize = TOTAL - AVATARS - ANIMATIONS;
}

pub mod anim;
mod controls;
mod font;
mod visuals;
#[macro_use]
mod input;
mod label;
mod layer;
mod popup_menu;
mod radial;
mod text_area;
mod text_buffer;
mod theme;

use std::borrow::Cow;

use gpui::App;

pub use controls::*;
pub use font::{FONT_FAMILY, font, font_height, text_style};
pub use input::{Corrector, InputEvent, InputField, InputMode, Paste};
pub use label::{FlatLabel, Markup};
pub use layer::BoxFrame;
pub use popup_menu::{MenuTone, PopupMenu};
pub use radial::{InfiniteRadial, RadialState, paint_arc};
pub use text_area::{SubmitKey, SubmitPolicy, TextArea, TextAreaEvent};
pub use theme::{Theme, color, hsla};
pub use visuals::*;

/// The fonts tdesktop bundles (`lib_ui/fonts`); Vazirmatn covers Arabic script.
const FONTS: [&[u8]; 6] = [
    include_bytes!("../fonts/OpenSans-Regular.ttf"),
    include_bytes!("../fonts/OpenSans-Italic.ttf"),
    include_bytes!("../fonts/OpenSans-SemiBold.ttf"),
    include_bytes!("../fonts/OpenSans-SemiBoldItalic.ttf"),
    include_bytes!("../fonts/Vazirmatn-UI-NL-Regular.ttf"),
    include_bytes!("../fonts/Vazirmatn-UI-NL-SemiBold.ttf"),
];

/// The text system rejected a bundled font.
#[derive(Debug, thiserror::Error)]
#[error("cannot load the bundled fonts")]
pub struct FontError(#[source] Box<dyn std::error::Error + Send + Sync>);

/// Loads the fonts, the default theme and the widgets' key bindings.
///
/// # Errors
///
/// Fails if the text system rejects a bundled font.
pub fn init(cx: &mut App) -> Result<(), FontError> {
    cx.text_system()
        .add_fonts(FONTS.iter().map(|font| Cow::Borrowed(*font)).collect())
        .map_err(|error| FontError(error.into()))?;
    cx.set_global(Theme::default());
    input::bind_keys(cx);
    text_area::bind_keys(cx);
    popup_menu::bind_keys(cx);
    Ok(())
}

/// Fixed origin for relative times. Tests advance by explicit offsets only.
#[cfg(test)]
static TEST_EPOCH: std::sync::LazyLock<std::time::Instant> =
    std::sync::LazyLock::new(|| gpui::PlatformDispatcher::now(&gpui::TestDispatcher::new(0)));
