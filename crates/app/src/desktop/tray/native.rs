use gpui::App;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

use super::{Event, MenuLabels, RgbaImage, Sender, send};

pub(in crate::desktop) type Handle = TrayIcon;

pub(super) fn start(cx: &mut App, events: Sender, icon: RgbaImage, labels: MenuLabels) {
    match make(events, icon, labels) {
        Ok(tray) => crate::desktop::set_tray(cx, tray, true),
        Err(error) => tracing::warn!(%error, "the system tray is unavailable"),
    }
}

fn make(events: Sender, icon: RgbaImage, labels: MenuLabels) -> anyhow::Result<TrayIcon> {
    let menu = Menu::new();
    let open = MenuItem::new(labels.open, true, None);
    let quit = MenuItem::new(labels.quit, true, None);
    menu.append_items(&[&open, &quit])?;
    let (open, quit) = (open.id().clone(), quit.id().clone());
    let (width, height) = icon.dimensions();
    let tray = TrayIconBuilder::new()
        .with_tooltip(features::APP_NAME)
        .with_menu(Box::new(menu))
        // In the macOS menu bar the primary click opens the native menu.
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .with_icon(Icon::from_rgba(icon.into_raw(), width, height)?)
        .build()?;
    #[cfg(target_os = "windows")]
    {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

        let click_events = events.clone();
        let id = tray.id().clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(event, TrayIconEvent::Click {
                id: target, button: MouseButton::Left, button_state: MouseButtonState::Up, ..
            } if target == id)
            {
                send(&click_events, Event::Open);
            }
        }));
    }
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        if event.id == open {
            send(&events, Event::Open);
        } else if event.id == quit {
            send(&events, Event::Quit);
        }
    })));
    Ok(tray)
}
