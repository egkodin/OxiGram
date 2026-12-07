//! Native tray adapters. They send typed commands without calling into GPUI
//! from a platform menu callback or D-Bus service thread.

use futures::channel::mpsc::UnboundedSender;
use gpui::App;
use image::{RgbaImage, imageops::FilterType};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use native as platform;

pub(super) use platform::Handle;

#[derive(Clone, Copy)]
pub(super) enum Event {
    Open,
    Quit,
    #[cfg(target_os = "linux")]
    Available(bool),
}

type Sender = UnboundedSender<Event>;

pub(super) fn start(cx: &mut App, events: Sender) {
    let icon = image::load_from_memory_with_format(
        include_bytes!("../../../../docs/images/oxigram-logo.png"),
        image::ImageFormat::Png,
    );
    let Ok(icon) = icon else {
        tracing::warn!("cannot decode the OxiGram tray icon");
        return;
    };
    let icon = image::imageops::resize(&icon.to_rgba8(), 32, 32, FilterType::Lanczos3);
    let menu = MenuLabels::new(cx);
    platform::start(cx, events, icon, menu);
}

struct MenuLabels {
    open: String,
    quit: String,
}

impl MenuLabels {
    fn new(cx: &App) -> Self {
        use features::lang::tr;
        use i18n::key;
        let label = |key| tr(cx, key).replace("Telegram", features::APP_NAME);
        Self {
            open: label(key::lng_open_from_tray),
            quit: label(key::lng_quit_from_tray),
        }
    }
}

fn send(events: &Sender, event: Event) {
    let _ = events.unbounded_send(event);
}
