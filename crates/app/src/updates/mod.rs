//! Optional release updates, entirely independent of the Telegram account.

mod install;
mod releases;
mod transfer;

use std::ffi::OsStr;
use std::process::Command;
use std::time::Duration;

use features::update_ui::{self, Phase, Request};
use futures::{
    StreamExt as _,
    channel::mpsc,
    future::{Either, select},
};
use gpui::{AnyWindowHandle, App, AsyncApp, PromptButton, PromptLevel};
use i18n::key;

use crate::{desktop, shutdown};

const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) fn schedule(cx: &mut App, profile: Option<std::path::PathBuf>) {
    if matches!(
        std::env::var("OXIGRAM_DISABLE_UPDATES").as_deref(),
        Ok("1" | "true")
    ) {
        return;
    }
    let background = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        if !releases::enabled() {
            return;
        }
        let Some(package) = background
            .spawn(async { install::Package::current() })
            .await
        else {
            return;
        };
        let Some(suffix) = package.suffix() else {
            return;
        };
        let (send, mut requests) = mpsc::unbounded();
        cx.update(|cx| update_ui::enable(cx, send));
        let mut candidate = None;
        let mut action = Request::Check;
        loop {
            if cx.update(|cx| shutdown::is_quitting(cx)) {
                return;
            }
            match action {
                Request::Check => {
                    cx.update(|cx| update_ui::set(cx, Phase::Checking));
                    let version = package.version.clone();
                    match background
                        .spawn(async move { releases::check(suffix, &version) })
                        .await
                    {
                        Ok(found) => {
                            candidate = found;
                            cx.update(|cx| {
                                update_ui::set(
                                    cx,
                                    if candidate.is_some() {
                                        Phase::Available
                                    } else {
                                        Phase::Current
                                    },
                                )
                            });
                        }
                        Err(error) => {
                            tracing::debug!(%error, "checking for updates failed");
                            // A transient recheck failure does not invalidate a signed offer.
                            cx.update(|cx| {
                                update_ui::set(
                                    cx,
                                    if candidate.is_some() {
                                        Phase::Available
                                    } else {
                                        Phase::CheckFailed
                                    },
                                )
                            });
                        }
                    }
                }
                Request::Install => {
                    if let Some(update) = &candidate {
                        install_with_retry(cx, &background, &package, update, profile.clone())
                            .await;
                        if cx.update(|cx| shutdown::is_quitting(cx)) {
                            return;
                        }
                        cx.update(|cx| update_ui::set(cx, Phase::Available));
                    }
                }
            }
            let timer = background.timer(CHECK_INTERVAL);
            futures::pin_mut!(timer);
            action = match select(requests.next(), timer).await {
                Either::Left((Some(action), _)) => action,
                Either::Left((None, _)) => return,
                Either::Right(_) => Request::Check,
            };
        }
    })
    .detach();
}

async fn install_with_retry(
    cx: &mut AsyncApp,
    background: &gpui::BackgroundExecutor,
    package: &install::Package,
    update: &releases::Update,
    profile: Option<std::path::PathBuf>,
) {
    loop {
        let local = package.clone();
        let candidate = update.clone();
        let profile = profile.clone();
        cx.update(|cx| update_ui::set(cx, Phase::Preparing));
        let (events, mut updates) = mpsc::unbounded();
        let worker = background.spawn(async move {
            local.prepare(&candidate, profile.as_deref(), |phase| {
                let _ = events.unbounded_send(phase);
            })
        });
        // Channel closes on every worker return. No polling/redraw timer runs
        // while idle; byte reports are throttled on the transferring worker.
        while let Some(phase) = updates.next().await {
            cx.update(|cx| update_ui::set(cx, phase));
        }
        let result = match worker.await {
            Ok(prepared) => cx.update(|cx| {
                if !shutdown::is_quitting(cx) {
                    prepared.launch()?;
                    shutdown::quit(cx);
                }
                Ok(())
            }),
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => return,
            Err(error) => tracing::warn!(%error, "installing the update failed"),
        }
        cx.update(|cx| update_ui::set(cx, Phase::InstallFailed));
        let Some(window) = desktop::wait_for_window(cx, background).await else {
            return;
        };
        match show_failure(window, cx).await {
            FailureAction::Retry => continue,
            FailureAction::ReleasePage => cx.update(|cx| cx.open_url(&update.page)),
            FailureAction::Dismiss => (),
        }
        return;
    }
}

#[derive(Debug, PartialEq, Eq)]
enum FailureAction {
    Retry,
    ReleasePage,
    Dismiss,
}

impl FailureAction {
    fn from_choice(choice: Option<usize>) -> Self {
        match choice {
            Some(0) => Self::Retry,
            Some(1) => Self::ReleasePage,
            _ => Self::Dismiss,
        }
    }
}

async fn show_failure(window: AnyWindowHandle, cx: &mut AsyncApp) -> FailureAction {
    let Ok(decision) = window.update(cx, |_, window, cx| {
        use features::lang::tr;

        let title = tr(cx, key::oxigram_update_failed);
        let detail = tr(cx, key::oxigram_update_failed_detail);
        let buttons = [
            PromptButton::ok(tr(cx, key::lng_bot_download_retry)),
            PromptButton::new(tr(cx, key::oxigram_update_release_page)),
            PromptButton::cancel(tr(cx, key::lng_cancel)),
        ];
        window.prompt(PromptLevel::Warning, &title, Some(&detail), &buttons, cx)
    }) else {
        return FailureAction::Dismiss;
    };
    FailureAction::from_choice(decision.await.ok())
}

fn quiet_command(program: impl AsRef<OsStr>) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;

        let mut command = command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    command
}

#[cfg(test)]
mod tests {
    use super::FailureAction;

    #[test]
    fn only_explicit_retry_restarts_installation() {
        assert_eq!(FailureAction::from_choice(Some(0)), FailureAction::Retry);
        assert_eq!(
            FailureAction::from_choice(Some(1)),
            FailureAction::ReleasePage
        );
        assert_eq!(FailureAction::from_choice(Some(2)), FailureAction::Dismiss);
        assert_eq!(FailureAction::from_choice(None), FailureAction::Dismiss);
    }
}
