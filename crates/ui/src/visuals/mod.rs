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
