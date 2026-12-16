//! Preference shared by the direct and managed-proxy profiles. The checkbox
//! changes the next launch only; a running TDLib database never changes mode.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::FutureExt as _;
use futures::future::Shared;

use gpui::{App, AppContext as _, Global, ParentElement as _, Styled as _, div};
use i18n::key;
use style::color::{ColorId, ColorRef};
use style::layers::DEFAULT_BOX_CHECKBOX;
use style::widgets::DEFAULT_CHECK;
use ui::{Checkbox, Checked};

use crate::lang::tr;

#[derive(Debug)]
pub struct Preference {
    marker: PathBuf,
    saved: bool,
    forced: bool,
    save_failed: bool,
}

impl Preference {
    /// Reads the preference before the application's profile is opened.
    pub fn read(marker: PathBuf, forced: bool) -> io::Result<Self> {
        let saved = match std::fs::symlink_metadata(&marker) {
            Ok(meta) if meta.is_dir() => true,
            Ok(_) => return Err(io::Error::other("invalid built-in proxy preference")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
        Ok(Self {
            marker,
            saved,
            forced,
            save_failed: false,
        })
    }

    /// The launch option still takes precedence over the stored preference.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.saved || self.forced
    }

    pub fn install(self, cx: &mut App) {
        cx.set_global(ProxyMode {
            active: self.enabled(),
            preference: self,
            in_flight: None,
        });
    }
}

type Save = Shared<gpui::Task<Result<(), Arc<io::Error>>>>;

struct ProxyMode {
    active: bool,
    preference: Preference,
    in_flight: Option<Save>,
}

impl Global for ProxyMode {}

#[must_use]
pub fn active(cx: &App) -> bool {
    cx.try_global::<ProxyMode>().is_some_and(|mode| mode.active)
}

fn save(marker: &Path, enabled: bool) -> io::Result<()> {
    // Creating or removing an empty directory changes the entire preference
    // atomically, on Windows as well as Unix. No TDLib data is touched.
    match if enabled {
        std::fs::create_dir(marker)
    } else {
        std::fs::remove_dir(marker)
    } {
        Ok(()) => Ok(()),
        Err(error) if enabled && error.kind() == io::ErrorKind::AlreadyExists => {
            if std::fs::symlink_metadata(marker)?.is_dir() {
                Ok(())
            } else {
                Err(error)
            }
        }
        Err(error) if !enabled && error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn toggle(cx: &mut App) {
    let mode = cx.global_mut::<ProxyMode>();
    if mode.in_flight.is_some() {
        return;
    }
    let pref = &mut mode.preference;
    pref.save_failed = false;
    let (marker, enabled) = (pref.marker.clone(), !pref.saved);
    let worker = cx
        .background_executor()
        .spawn(async move { save(&marker, enabled).map_err(Arc::new) })
        .shared();
    cx.global_mut::<ProxyMode>().in_flight = Some(worker.clone());
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        let result = worker.await;
        cx.update(|cx| {
            let mode = cx.global_mut::<ProxyMode>();
            mode.in_flight = None;
            let pref = &mut mode.preference;
            match result {
                Ok(()) => pref.saved = enabled,
                Err(error) => {
                    tracing::warn!(%error, "saving built-in proxy preference failed");
                    pref.save_failed = true;
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

/// Wait for a just-clicked change before starting another instance.
pub fn flush(cx: &App) -> impl Future<Output = ()> + use<> {
    let job = cx
        .try_global::<ProxyMode>()
        .and_then(|mode| mode.in_flight.clone());
    async move {
        if let Some(job) = job {
            let _ = job.await;
        }
    }
}

/// Shared between the settings box and the recovery screen.
pub fn control(cx: &App) -> Option<gpui::Div> {
    let mode = cx.try_global::<ProxyMode>()?;
    let pref = &mode.preference;
    let busy = mode.in_flight.is_some();
    let checkbox = Checkbox::new(
        "managed-proxy",
        &DEFAULT_BOX_CHECKBOX,
        &DEFAULT_CHECK,
        tr(cx, key::oxigram_managed_proxy),
        if pref.saved {
            Checked::Yes
        } else {
            Checked::No
        },
    );
    let checkbox = if busy {
        checkbox
    } else {
        checkbox.on_toggle(|_, cx| toggle(cx))
    };
    let detail = if pref.save_failed {
        key::oxigram_managed_proxy_save_failed
    } else if busy {
        key::oxigram_managed_proxy_saving
    } else if pref.forced {
        key::oxigram_managed_proxy_forced
    } else if pref.saved != mode.active {
        key::oxigram_managed_proxy_pending
    } else {
        key::oxigram_managed_proxy_detail
    };
    Some(
        div().flex().flex_col().gap_1().p_3().child(checkbox).child(
            div()
                .text_sm()
                .text_color(ui::color(cx, ColorRef::Palette(ColorId::WindowFg)))
                .child(tr(cx, detail)),
        ),
    )
}

/// Allow changing the mode even when the proxy profile has not signed in yet.
pub(crate) fn sign_in_link(cx: &App, layers: gpui::Entity<crate::Layers>) -> Option<gpui::Div> {
    cx.try_global::<ProxyMode>()?;
    let link = ui::LinkButton::new(
        "intro-proxy",
        &style::widgets::DEFAULT_LINK_BUTTON,
        tr(cx, key::lng_proxy_settings),
    )
    .on_click(move |_, window, cx| {
        let handle = layers.clone();
        let view = cx.new(|cx| SignInProxyBox {
            layers: handle,
            focus: cx.focus_handle(),
        });
        layers.update(cx, |layers, cx| layers.show_above(view, window, cx));
    });
    Some(div().absolute().top_8().right_4().child(link))
}

struct SignInProxyBox {
    layers: gpui::Entity<crate::Layers>,
    focus: gpui::FocusHandle,
}

impl gpui::Focusable for SignInProxyBox {
    fn focus_handle(&self, _: &App) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl gpui::Render for SignInProxyBox {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let layers = self.layers.clone();
        ui::BoxFrame::new("sign-in-proxy", &style::layers::DEFAULT_BOX)
            .title(tr(cx, key::lng_proxy_settings))
            .row(div().children(control(cx)))
            .button(
                ui::RoundButton::new(
                    "sign-in-proxy-close",
                    &style::layers::DEFAULT_BOX.button,
                    tr(cx, key::lng_close),
                )
                .on_click(move |_, window, cx| {
                    layers.update(cx, |layers, cx| layers.close(window, cx));
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preference_survives_reopen_and_can_be_switched_off() {
        let dir = tempfile::tempdir().expect("temporary profile");
        let marker = dir.path().join("proxy");
        let read = |forced| Preference::read(marker.clone(), forced).expect("read preference");
        assert!(!read(false).enabled());
        assert!(read(true).enabled());
        assert!(!read(true).saved);
        save(&marker, true).expect("enable");
        save(&marker, true).expect("already enabled");
        assert!(read(false).enabled());
        save(&marker, false).expect("disable");
        save(&marker, false).expect("already disabled");
        assert!(!read(false).enabled());
    }

    #[gpui::test]
    async fn settings_click_changes_next_start_but_never_the_live_profile(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().expect("temporary profile");
        let marker = dir.path().join("proxy");
        let write = cx.update(|cx| {
            Preference::read(marker.clone(), false)
                .expect("preference")
                .install(cx);
            toggle(cx);
            assert!(!active(cx));
            flush(cx)
        });
        write.await;
        cx.run_until_parked();
        assert!(
            Preference::read(marker.clone(), false)
                .expect("reopen")
                .enabled()
        );
        cx.update(|cx| {
            assert!(cx.global::<ProxyMode>().preference.saved);
            assert!(!active(cx));
        });
        let write = cx.update(|cx| {
            Preference::read(marker.clone(), false)
                .expect("reopen")
                .install(cx);
            toggle(cx);
            assert!(active(cx));
            flush(cx)
        });
        write.await;
        cx.run_until_parked();
        assert!(!Preference::read(marker, false).expect("reopen").enabled());
        cx.update(|cx| assert!(active(cx)));
    }

    #[test]
    fn invalid_preferences_are_not_silently_overwritten() {
        let dir = tempfile::tempdir().expect("temporary profile");
        let marker = dir.path().join("proxy");
        std::fs::write(&marker, b"unexpected contents").expect("install invalid marker");
        assert!(Preference::read(marker.clone(), false).is_err());
        assert!(save(&marker, true).is_err());
        assert!(save(&marker, false).is_err());
        assert!(marker.is_file());
    }
}
