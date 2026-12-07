//! Image sources and visual components.

mod brand;
mod icon;
mod qr;
mod round_image;
mod userpic;

pub use brand::brand_logo;
pub use icon::{IconView, icon, icon_size};
pub use qr::{QrCode, QrData, QrError};
pub use userpic::{Userpic, UserpicSource, initials, jpeg_image, peer_palette_index};

/// Drops decoded UI images when no window can use them.
pub fn release_window_caches(cx: &mut gpui::App) {
    icon::release_window_cache(cx);
    round_image::release_window_cache(cx);
}
