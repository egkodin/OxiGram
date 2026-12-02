//! The device glyph and gradient used in both the session list and its details.

use gpui::{App, Div, ParentElement, Styled, div, linear_color_stop, linear_gradient};
use model::sessions::Device;
use style::color::{ColorId, ColorRef};
use style::settings::SESSION_LIST_ITEM;
use style::settings_active_sessions as icons;
use ui::color;

use crate::px_of;

#[derive(Clone, Copy)]
pub(super) enum BadgeSize {
    Row,
    Cover,
}

pub(super) fn device_badge(device: Device, size: BadgeSize, cx: &App) -> Div {
    let (from, to) = device_colors(device);
    let side = match size {
        BadgeSize::Row => SESSION_LIST_ITEM.photo_size,
        BadgeSize::Cover => icons::SESSION_BIG_USERPIC_SIZE,
    };
    let icon = match (size, device) {
        (BadgeSize::Cover, Device::Web) => icons::SESSION_BIG_ICON_WEB,
        (BadgeSize::Cover, Device::Other) => icons::SESSION_BIG_ICON_OTHER,
        _ => device_icon(device),
    };
    div()
        .size(px_of(side))
        .rounded_full()
        .bg(linear_gradient(
            180.0,
            linear_color_stop(color(cx, ColorRef::Palette(from)), 0.0),
            linear_color_stop(color(cx, ColorRef::Palette(to)), 1.0),
        ))
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(icon))
}

/// `TypeIcon`.
fn device_icon(device: Device) -> style::icons::Icon {
    match device {
        Device::Windows => icons::SESSION_ICON_WINDOWS,
        Device::Mac => icons::SESSION_ICON_MAC,
        Device::Ubuntu => icons::SESSION_ICON_UBUNTU,
        Device::Linux => icons::SESSION_ICON_LINUX,
        Device::IPhone => style::settings::SESSION_ICONI_PHONE,
        Device::IPad => icons::SESSION_ICONI_PAD,
        Device::Android => style::settings::SESSION_ICON_ANDROID,
        Device::Web => icons::SESSION_ICON_WEB,
        Device::Chrome => icons::SESSION_ICON_CHROME,
        Device::Edge => icons::SESSION_ICON_EDGE,
        Device::Firefox => icons::SESSION_ICON_FIREFOX,
        Device::Safari => icons::SESSION_ICON_SAFARI,
        Device::Other => icons::SESSION_ICON_OTHER,
    }
}

/// `TypeColors`: the circle's gradient.
fn device_colors(device: Device) -> (ColorId, ColorId) {
    match device {
        Device::Windows | Device::Mac | Device::Other => (
            ColorId::HistoryPeer4UserpicBg,
            ColorId::HistoryPeer4UserpicBg2,
        ),
        Device::Ubuntu => (
            ColorId::HistoryPeer8UserpicBg,
            ColorId::HistoryPeer8UserpicBg2,
        ),
        Device::Linux => (
            ColorId::HistoryPeer5UserpicBg,
            ColorId::HistoryPeer5UserpicBg2,
        ),
        Device::IPhone | Device::IPad => (
            ColorId::HistoryPeer7UserpicBg,
            ColorId::HistoryPeer7UserpicBg2,
        ),
        Device::Android => (
            ColorId::HistoryPeer2UserpicBg,
            ColorId::HistoryPeer2UserpicBg2,
        ),
        Device::Web | Device::Chrome | Device::Edge | Device::Firefox | Device::Safari => (
            ColorId::HistoryPeer6UserpicBg,
            ColorId::HistoryPeer6UserpicBg2,
        ),
    }
}
