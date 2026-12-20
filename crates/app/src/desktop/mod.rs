//! Owns the main window independently of the Telegram clients. Closing it
//! leaves those clients running and drops the window's GPU and view state.

mod tray;

use anyhow::Context as _;
use features::{Accounts, Root};
use futures::StreamExt as _;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, Global, IntoElement,
    ParentElement, Render, SharedString, Styled, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, px, size,
};
use style::color::{ColorId, ColorRef};

use crate::shutdown;

// From Telegram/SourceFiles/window/window.style (windowDefault*, windowMin*);
// style-gen exports window.style with the first screens that need it.
const WINDOW_DEFAULT_WIDTH: f32 = 800.0;
const WINDOW_DEFAULT_HEIGHT: f32 = 600.0;
const WINDOW_MIN_WIDTH: f32 = 380.0;
const WINDOW_MIN_HEIGHT: f32 = 480.0;

#[derive(Clone)]
pub(crate) enum Content {
    Signed(Entity<Accounts>),
    Notice(SharedString),
}

struct Desktop {
    content: Content,
    window: Option<AnyWindowHandle>,
    bounds: Option<WindowBounds>,
    tray_available: bool,
    _tray: Option<tray::Handle>,
}

impl Global for Desktop {}

pub(crate) fn init(cx: &mut App, content: Content) -> anyhow::Result<()> {
    init_window(cx, content, |cx| {
        // AppKit can leave the app active after closing the last window.
        // Hide it so native background alerts can present.
        #[cfg(target_os = "macos")]
        cx.hide();
        #[cfg(not(target_os = "macos"))]
        let _ = cx;
    })?;
    let (events, mut receiver) = futures::channel::mpsc::unbounded();
    tray::start(cx, events);
    cx.spawn(async move |cx| {
        while let Some(event) = receiver.next().await {
            cx.update(|cx| match event {
                tray::Event::Open => show(cx),
                tray::Event::Quit => shutdown::quit(cx),
                #[cfg(target_os = "linux")]
                tray::Event::Available(available) => set_tray_available(cx, available),
            });
        }
    })
    .detach();
    Ok(())
}

fn init_window(cx: &mut App, content: Content, on_background: fn(&mut App)) -> anyhow::Result<()> {
    features::title_bar::enable(cx);
    cx.set_global(Desktop {
        content,
        window: None,
        bounds: None,
        tray_available: false,
        _tray: None,
    });
    cx.on_window_closed(move |cx, id| {
        let desktop = cx.global_mut::<Desktop>();
        if desktop
            .window
            .is_some_and(|window| window.window_id() == id)
        {
            desktop.window = None;
            cx.defer(features::release_closed_window_caches);
            cx.defer(move |cx| {
                if cx.global::<Desktop>().window.is_none() && !shutdown::is_quitting(cx) {
                    on_background(cx);
                }
            });
        }
    })
    .detach();
    open(cx)
}

pub(crate) fn show(cx: &mut App) {
    if !cx.has_global::<Desktop>() || shutdown::is_quitting(cx) {
        return;
    }
    if let Some(window) = cx.global::<Desktop>().window {
        if let Err(error) = window.update(cx, |_, window, _| window.activate_window()) {
            tracing::warn!(%error, "cannot activate OxiGram's window");
        }
    } else if let Err(error) = open(cx) {
        tracing::error!(%error, "cannot reopen OxiGram's window");
    }
    cx.activate(true);
}

fn set_tray(cx: &mut App, tray: tray::Handle, available: bool) {
    cx.global_mut::<Desktop>()._tray = Some(tray);
    set_tray_available(cx, available);
}

fn set_tray_available(cx: &mut App, available: bool) {
    let desktop = cx.global_mut::<Desktop>();
    desktop.tray_available = available;
    if !available && desktop.window.is_none() {
        // If a Linux panel disappears while we are hidden, do not strand the app.
        show(cx);
    }
}

pub(crate) fn visible_window(cx: &mut App) -> Option<AnyWindowHandle> {
    let handle = cx.try_global::<Desktop>()?.window?;
    handle
        .update(cx, |_, window, _| {
            window.is_window_active() && window.is_visible()
        })
        .ok()
        .filter(|visible| *visible)
        .map(|_| handle)
}

const HIDDEN_RETRY: std::time::Duration = std::time::Duration::from_secs(5);

pub(crate) async fn wait_for_window(
    cx: &gpui::AsyncApp,
    background: &gpui::BackgroundExecutor,
) -> Option<AnyWindowHandle> {
    loop {
        if cx.update(|cx| shutdown::is_quitting(cx)) {
            return None;
        }
        if let Some(window) = cx.update(visible_window) {
            return Some(window);
        }
        // A window can be recreated hours later; keep the pending prompt, not
        // the handle of the window that received the initial offer.
        background.timer(HIDDEN_RETRY).await;
    }
}

pub(crate) async fn proxy_stopped(cx: &mut gpui::AsyncApp) {
    use features::lang::tr;
    use i18n::key;
    let background = cx.background_executor().clone();
    while let Some(window) = wait_for_window(cx, &background).await {
        let Ok(decision) = window.update(cx, |_, window, cx| {
            window.prompt(
                gpui::PromptLevel::Warning,
                &tr(cx, key::oxigram_proxy_stopped),
                Some(&tr(cx, key::oxigram_proxy_stopped_detail)),
                &[
                    gpui::PromptButton::ok(tr(cx, key::lng_restart_button)),
                    gpui::PromptButton::cancel(tr(cx, key::lng_cancel)),
                ],
                cx,
            )
        }) else {
            background.timer(HIDDEN_RETRY).await;
            continue;
        };
        match decision.await {
            Ok(0) => {
                let _ = window.update(cx, |_, window, cx| {
                    window.dispatch_action(Box::new(features::RestartApp), cx);
                });
                return;
            }
            Ok(_) => return,
            Err(_) => background.timer(HIDDEN_RETRY).await,
        }
    }
}

/// Updates both the current root and what a future tray reopen displays.
pub(crate) fn set_content(cx: &mut App, content: Content) {
    let desktop = cx.global_mut::<Desktop>();
    desktop.content = content.clone();
    if let Some(handle) = desktop.window {
        let _ = handle.update(cx, |_, window, cx| match content {
            Content::Signed(accounts) => {
                window.replace_root(cx, |window, cx| Root::new(accounts, window, cx));
            }
            Content::Notice(notice) => {
                window.replace_root(cx, |_, _| Notice { notice });
            }
        });
    }
}

fn open(cx: &mut App) -> anyhow::Result<()> {
    let desktop = cx.global::<Desktop>();
    let content = desktop.content.clone();
    let bounds = desktop.bounds.unwrap_or_else(|| {
        WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(WINDOW_DEFAULT_WIDTH), px(WINDOW_DEFAULT_HEIGHT)),
            cx,
        ))
    });
    let options = WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(WINDOW_MIN_WIDTH), px(WINDOW_MIN_HEIGHT))),
        // The bar is drawn in the theme's colours (`features::title_bar`).
        titlebar: Some(TitlebarOptions {
            title: Some(features::APP_NAME.into()),
            appears_transparent: true,
            ..Default::default()
        }),
        app_id: Some("oxigram".to_owned()),
        ..Default::default()
    };
    let window = match content {
        Content::Signed(accounts) => cx
            .open_window(options, |window, cx| {
                window.on_window_should_close(cx, close_requested);
                cx.new(|cx| Root::new(accounts, window, cx))
            })
            .map(Into::into),
        Content::Notice(notice) => cx
            .open_window(options, |window, cx| {
                window.on_window_should_close(cx, close_requested);
                cx.new(|_| Notice { notice })
            })
            .map(Into::into),
    }
    .context("opening the main window (OxiGram needs a working GPU driver)")?;
    cx.global_mut::<Desktop>().window = Some(window);
    Ok(())
}

fn close_requested(window: &mut Window, cx: &mut App) -> bool {
    close_or_minimize(window, cx, |window, cx| {
        window.defer(cx, |window, _| window.minimize_window());
    })
}

fn close_or_minimize(
    window: &mut Window,
    cx: &mut App,
    minimize: impl FnOnce(&mut Window, &mut App),
) -> bool {
    if shutdown::is_quitting(cx) {
        return true;
    }
    features::lock_profile(cx);
    let desktop = cx.global_mut::<Desktop>();
    if desktop.tray_available {
        // Restore the last size/location, but don't reopen into fullscreen on a tray click.
        desktop.bounds = Some(match window.window_bounds() {
            WindowBounds::Fullscreen(bounds) => WindowBounds::Windowed(bounds),
            bounds => bounds,
        });
        true
    } else {
        // GNOME without an indicator extension (or a failed tray) must retain a
        // normal taskbar/overview entry so the app always remains reachable.
        minimize(window, cx);
        false
    }
}

/// Why OxiGram cannot start, such as missing API credentials.
struct Notice {
    notice: SharedString,
}

impl Render for Notice {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notice = div()
            .flex_1()
            .p_8()
            .flex()
            .items_center()
            .justify_center()
            .flex_col()
            .gap_3()
            .bg(ui::color(cx, ColorRef::Palette(ColorId::WindowBg)))
            .text_color(ui::color(cx, ColorRef::Palette(ColorId::WindowFg)))
            .child(self.notice.clone())
            .children(
                features::managed_proxy::active(cx)
                    .then(|| features::managed_proxy::control(cx))
                    .flatten(),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(features::title_bar::title_bar(
                features::APP_NAME,
                window,
                cx,
            ))
            .child(notice)
            .child(features::update_ui::pill(cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{QuitMode, TestAppContext, VisualTestContext};

    use super::*;

    struct BackgroundTransitions(usize);
    impl Global for BackgroundTransitions {}

    fn start(cx: &TestAppContext, tray_available: bool) -> AnyWindowHandle {
        cx.update(|cx| {
            cx.set_quit_mode(QuitMode::Explicit);
            ui::init(cx).expect("initialize test UI");
            features::init(cx);
            shutdown::init(cx, None);
            cx.set_global(BackgroundTransitions(0));
            // The test platform does not implement native AppKit hide.
            init_window(cx, Content::Notice("Offline fixture".into()), |cx| {
                cx.global_mut::<BackgroundTransitions>().0 += 1;
            })
            .expect("open fixture");
            set_tray_available(cx, tray_available);
            cx.global::<Desktop>().window.expect("main window")
        })
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn update_pill_on_the_startup_window_is_silent_when_current_and_installs_only_on_click(
        cx: &mut TestAppContext,
    ) {
        use features::update_ui::{self, Phase, Request};
        let handle = start(cx, true);
        let mut visual = VisualTestContext::from_window(handle, cx);
        let (send, mut commands) = futures::channel::mpsc::unbounded();
        cx.update(|cx| update_ui::enable(cx, send));
        let draw = |v: &mut VisualTestContext| {
            v.update(|window, cx| window.draw(cx).clear(cx));
        };
        draw(&mut visual);
        assert!(visual.debug_bounds("desktop-update-pill").is_some());
        cx.update(|cx| update_ui::set(cx, Phase::Current));
        draw(&mut visual);
        assert!(visual.debug_bounds("desktop-update-pill").is_none());
        cx.update(|cx| update_ui::set(cx, Phase::Available));
        draw(&mut visual);
        let button = visual
            .debug_bounds("desktop-update-pill")
            .expect("available update action");
        assert!(commands.try_recv().is_err());
        visual.simulate_click(button.center(), Default::default());
        assert_eq!(commands.try_recv(), Ok(Request::Install));
        draw(&mut visual);
        visual.simulate_click(button.center(), Default::default());
        assert!(commands.try_recv().is_err());
        assert!(!cx.has_pending_prompt());
    }

    #[gpui::test]
    fn closing_with_a_tray_does_not_quit_and_can_reopen(cx: &mut TestAppContext) {
        let first = start(cx, true);
        let mut visual = VisualTestContext::from_window(first, cx);
        assert!(visual.simulate_close());
        // The test platform reports the close decision; mirror the OS closing it.
        visual.update(|window, _| window.remove_window());
        cx.update(|cx| {
            assert!(cx.windows().is_empty());
            assert!(!shutdown::is_quitting(cx));
            assert_eq!(cx.global::<BackgroundTransitions>().0, 1);
            assert!(cx.global::<Desktop>().window.is_none());
            show(cx);
            assert_eq!(cx.windows().len(), 1);
            let restored = cx.global::<Desktop>().window.expect("restored window");
            assert_ne!(restored.window_id(), first.window_id());
            show(cx);
            assert_eq!(cx.windows().len(), 1);
        });
    }

    #[gpui::test]
    fn startup_failure_replaces_the_placeholder_and_survives_tray_reopen(cx: &mut TestAppContext) {
        let first = start(cx, true);
        let failure = SharedString::from("Cannot start the local proxy");
        let check_notice = |handle: AnyWindowHandle, cx: &mut App| {
            handle
                .update(cx, |_, window, cx| {
                    let notice = window.root::<Notice>().flatten().expect("notice root");
                    assert_eq!(notice.read(cx).notice, failure);
                })
                .expect("reachable window");
        };
        cx.update(|cx| {
            set_content(cx, Content::Notice(failure.clone()));
            check_notice(first, cx);
            assert_eq!(cx.windows().len(), 1);
            assert!(!shutdown::is_quitting(cx));
        });
        VisualTestContext::from_window(first, cx).update(|window, _| window.remove_window());
        cx.update(|cx| {
            assert!(cx.windows().is_empty());
            show(cx);
            let restored = cx.windows()[0];
            assert_ne!(restored.window_id(), first.window_id());
            check_notice(restored, cx);
        });
    }

    #[gpui::test]
    fn proxy_failure_waits_for_the_reopened_window(cx: &mut TestAppContext) {
        let first = start(cx, true);
        let mut visual = VisualTestContext::from_window(first, cx);
        visual.update(|window, _| window.remove_window());
        cx.update(|cx| cx.spawn(async move |cx| proxy_stopped(cx).await).detach());
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt());
        cx.update(show);
        // GPUI's test platform opens windows without the OS focus event.
        let restored = cx.windows()[0];
        assert_ne!(first.window_id(), restored.window_id());
        restored
            .update(cx, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        assert!(cx.update(visible_window).is_some());
        cx.executor().advance_clock(HIDDEN_RETRY);
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt());
        cx.update(|cx| assert!(!shutdown::is_quitting(cx)));
    }

    #[gpui::test]
    fn without_a_tray_closing_keeps_a_reachable_window(cx: &mut TestAppContext) {
        let handle = start(cx, false);
        let mut visual = VisualTestContext::from_window(handle, cx);
        // GPUI's test platform does not implement native minimize.
        let mut did_minimize = false;
        visual.update(|window, cx| {
            assert!(!close_or_minimize(window, cx, |_, _| did_minimize = true));
        });
        assert!(did_minimize);
        assert_eq!(cx.windows().len(), 1);
        cx.update(|cx| assert_eq!(cx.global::<BackgroundTransitions>().0, 0));
    }
}
