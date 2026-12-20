//! The optional desktop updater. Its controller owns I/O; the UI only sends
//! explicit requests and renders facts reported by that controller.
use futures::channel::mpsc::UnboundedSender;
use gpui::{
    App, AppContext as _, Context, Entity, Global, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window, div, prelude::*, px,
};
use i18n::key;
use style::color::{ColorId, ColorRef};

use crate::lang::{strings, tr, tr_with};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Disabled,
    Checking,
    Current,
    CheckFailed,
    InstallFailed,
    Available,
    Preparing,
    Downloading {
        received: u64,
        total: u64,
    },
    Verifying,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Check,
    Install,
}

impl Phase {
    pub(crate) fn accepts(self, request: Request) -> bool {
        matches!(
            (self, request),
            (Self::Current | Self::CheckFailed, Request::Check)
                | (Self::Available, Request::Install)
        )
    }
    fn visible(self) -> bool {
        !matches!(
            self,
            Self::Disabled | Self::Current | Self::CheckFailed | Self::InstallFailed
        )
    }
    pub(crate) fn text(self, cx: &App) -> SharedString {
        match self {
            Self::Disabled => SharedString::default(),
            Self::Current => tr(cx, key::lng_settings_latest_installed),
            Self::CheckFailed => tr(cx, key::lng_settings_update_fail),
            Self::InstallFailed => tr(cx, key::oxigram_update_failed),
            Self::Checking => tr(cx, key::lng_settings_update_checking),
            Self::Available => tr(cx, key::lng_menu_update),
            Self::Preparing => tr(cx, key::lng_polls_media_uploading_toast_title),
            Self::Verifying => tr(cx, key::lng_proxy_box_table_checking),
            Self::Downloading { received, total } => {
                // The signed release manifest always has a nonzero, bounded size.
                let size = crate::file_sizes::progress_text(
                    strings(cx),
                    i64::try_from(received).unwrap_or(i64::MAX / 10),
                    i64::try_from(total).unwrap_or(i64::MAX / 10),
                );
                let percent = received
                    .saturating_mul(100)
                    .checked_div(total)
                    .unwrap_or(0)
                    .min(100);
                tr_with(
                    cx,
                    key::lng_settings_downloading_update,
                    &[("progress", &format!("{size} · {percent}%"))],
                )
                .into()
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Control {
    pub(crate) phase: Phase,
    send: Option<UnboundedSender<Request>>,
}
impl Global for Control {}

pub fn enable(cx: &mut App, send: UnboundedSender<Request>) {
    cx.set_global(Control {
        phase: Phase::Checking,
        send: Some(send),
    });
}

pub fn set(cx: &mut App, phase: Phase) {
    if cx.global::<Control>().phase != phase {
        cx.global_mut::<Control>().phase = phase;
    }
}

pub(crate) fn request(cx: &mut App, request: Request) {
    let state = cx.global::<Control>();
    if !state.phase.accepts(request) {
        return;
    }
    if state
        .send
        .as_ref()
        .is_some_and(|s| s.unbounded_send(request).is_ok())
    {
        // Claim the action synchronously so repeated clicks cannot queue work.
        set(
            cx,
            match request {
                Request::Check => Phase::Checking,
                Request::Install => Phase::Preparing,
            },
        );
    }
}

#[derive(Debug)]
pub struct Pill;
#[derive(Debug)]
struct SharedPill(Entity<Pill>);
impl Global for SharedPill {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Control::default());
    let pill = cx.new(|cx| {
        cx.observe_global::<Control>(|_, cx| cx.notify()).detach();
        cx.observe_global::<crate::Lang>(|_, cx| cx.notify())
            .detach();
        Pill
    });
    cx.set_global(SharedPill(pill));
}

pub fn pill(cx: &App) -> Entity<Pill> {
    cx.global::<SharedPill>().0.clone()
}

impl Render for Pill {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phase = cx.global::<Control>().phase;
        if !phase.visible() {
            return div().h(px(0.)).flex_none().into_any_element();
        }
        let action = phase == Phase::Available;
        let (bg, fg) = if action {
            (ColorId::ActiveButtonBg, ColorId::ActiveButtonFg)
        } else {
            (ColorId::WindowBg, ColorId::WindowFg)
        };
        let pill = div()
            .id("desktop-update-pill")
            .debug_selector(|| "desktop-update-pill".into())
            .rounded_full()
            .px_3()
            .py_1()
            .text_size(px(13.))
            .border_1()
            .border_color(ui::color(cx, ColorRef::Palette(ColorId::TitleShadow)))
            .bg(ui::color(cx, ColorRef::Palette(bg)))
            .text_color(ui::color(cx, ColorRef::Palette(fg)))
            .child(phase.text(cx));
        // A short in-flow row avoids covering the message composer, download
        // bar, or TDLib's independent bottom-left connection indicator.
        div()
            .flex_none()
            .flex()
            .px_2()
            .py_1()
            .bg(ui::color(cx, ColorRef::Palette(ColorId::WindowBg)))
            .child(if action {
                pill.cursor_pointer()
                    .on_click(|_, _, cx| request(cx, Request::Install))
            } else {
                pill
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn install_requires_one_click_on_a_verified_offer(cx: &mut gpui::TestAppContext) {
        let (send, mut rx) = futures::channel::mpsc::unbounded();
        cx.update(|cx| {
            cx.set_global(crate::Lang::default());
            init(cx);
            enable(cx, send);
            request(cx, Request::Install);
            assert!(rx.try_recv().is_err());
            set(cx, Phase::Available);
            request(cx, Request::Install);
            request(cx, Request::Install);
            request(cx, Request::Check);
            assert_eq!(rx.try_recv(), Ok(Request::Install));
            assert!(rx.try_recv().is_err());
            set(cx, Phase::Current);
            assert!(!Phase::Current.visible());
            request(cx, Request::Check);
            request(cx, Request::Check);
            assert_eq!(rx.try_recv(), Ok(Request::Check));
            assert!(rx.try_recv().is_err());
            assert!(
                Phase::Downloading {
                    received: 4,
                    total: 10
                }
                .text(cx)
                .contains("40%")
            );
        });
    }
}
