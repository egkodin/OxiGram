use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui::App;
use ksni::{Icon, MenuItem, OfflineReason, Tray, TrayMethods as _, menu::StandardItem};

use super::{Event, MenuLabels, RgbaImage, Sender, send};

pub(in crate::desktop) type Handle = ksni::Handle<Indicator>;

pub(super) fn start(cx: &mut App, events: Sender, icon: RgbaImage, menu: MenuLabels) {
    let available = Arc::new(AtomicBool::new(true));
    let indicator = Indicator {
        events,
        icon: status_notifier_icon(icon),
        menu,
        available: available.clone(),
    };
    let starting = cx.background_executor().spawn(async move {
        // Keep listening if an indicator extension starts later; the window
        // is only allowed to close once the watcher is reachable.
        indicator.assume_sni_available(true).spawn().await
    });
    cx.spawn(async move |cx| match starting.await {
        Ok(handle) => cx.update(|cx| {
            crate::desktop::set_tray(cx, handle, available.load(Ordering::Acquire));
        }),
        Err(error) => tracing::warn!(%error, "the system tray is unavailable"),
    })
    .detach();
}

pub(in crate::desktop) struct Indicator {
    events: Sender,
    icon: Icon,
    menu: MenuLabels,
    available: Arc<AtomicBool>,
}

impl Tray for Indicator {
    fn id(&self) -> String {
        "oxigram".into()
    }

    fn title(&self) -> String {
        features::APP_NAME.into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![self.icon.clone()]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        send(&self.events, Event::Open);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: self.menu.open.clone(),
                activate: Box::new(|tray: &mut Self| send(&tray.events, Event::Open)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: self.menu.quit.clone(),
                activate: Box::new(|tray: &mut Self| send(&tray.events, Event::Quit)),
                ..Default::default()
            }
            .into(),
        ]
    }

    fn watcher_online(&self) {
        self.available.store(true, Ordering::Release);
        send(&self.events, Event::Available(true));
    }

    fn watcher_offline(&self, _reason: OfflineReason) -> bool {
        self.available.store(false, Ordering::Release);
        send(&self.events, Event::Available(false));
        true
    }
}

fn status_notifier_icon(icon: RgbaImage) -> Icon {
    let (width, height) = icon.dimensions();
    let mut data = icon.into_raw();
    // StatusNotifierItem wants ARGB in network byte order, not RGBA.
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1);
    }
    Icon {
        width: width as i32,
        height: height as i32,
        data,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mac_and_windows_rgba_is_converted_to_status_notifier_argb() {
        let icon = super::status_notifier_icon(image::RgbaImage::from_pixel(
            1,
            1,
            image::Rgba([1, 2, 3, 4]),
        ));
        assert_eq!((icon.width, icon.height), (1, 1));
        assert_eq!(icon.data, [4, 1, 2, 3]);
    }
}
