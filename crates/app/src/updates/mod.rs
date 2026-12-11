//! Optional release updates, entirely independent of the Telegram account.

mod install;
mod releases;

use std::ffi::OsStr;
use std::process::Command;
use std::time::Duration;

use gpui::{AnyWindowHandle, App, AsyncApp, PromptButton, PromptLevel};
use i18n::key;

use crate::{desktop, shutdown};

const FIRST_CHECK: Duration = Duration::from_secs(20);
const HIDDEN_RETRY: Duration = Duration::from_secs(5);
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
        background.timer(FIRST_CHECK).await;
        let Some(package) = background
            .spawn(async { install::Package::current() })
            .await
        else {
            return;
        };
        let Some(suffix) = package.suffix() else {
            return;
        };
        let mut offered = None;
        loop {
            let version = package.version.clone();
            let found = background
                .spawn(async move { releases::check(suffix, &version) })
                .await;
            match found {
                Ok(Some(update)) if offered.as_ref() != Some(&update.version) => {
                    offered = Some(update.version.clone());
                    let approved = loop {
                        let Some(window) = wait_for_window(cx, &background).await else {
                            return;
                        };
                        if let Some(approved) = offer(window, cx, &update).await {
                            break approved;
                        }
                        background.timer(HIDDEN_RETRY).await;
                    };
                    if approved {
                        install_with_retry(cx, &background, &package, &update, profile.clone())
                            .await;
                        if cx.update(|cx| shutdown::is_quitting(cx)) {
                            return;
                        }
                    }
                }
                Err(error) => tracing::debug!(%error, "checking for updates failed"),
                _ => {}
            }
            background.timer(CHECK_INTERVAL).await;
        }
    })
    .detach();
}

async fn wait_for_window(
    cx: &AsyncApp,
    background: &gpui::BackgroundExecutor,
) -> Option<AnyWindowHandle> {
    loop {
        if cx.update(|cx| shutdown::is_quitting(cx)) {
            return None;
        }
        if let Some(window) = cx.update(desktop::visible_window) {
            return Some(window);
        }
        // A window can be recreated hours later; keep the pending prompt, not
        // the handle of the window that received the initial offer.
        background.timer(HIDDEN_RETRY).await;
    }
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
        let result = match background
            .spawn(async move { local.prepare(&candidate, profile.as_deref()) })
            .await
        {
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
        let Some(window) = wait_for_window(cx, background).await else {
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

async fn offer(
    window: AnyWindowHandle,
    cx: &mut AsyncApp,
    update: &releases::Update,
) -> Option<bool> {
    let decision = window
        .update(cx, |_, window, cx| {
            use features::lang::{tr, tr_with};

            let version = update.version.to_string();
            let title = tr_with(cx, key::oxigram_update_available, &[("version", &version)]);
            let detail = tr(cx, key::oxigram_update_detail);
            let buttons = [
                PromptButton::ok(tr(cx, key::oxigram_update_install)),
                PromptButton::cancel(tr(cx, key::lng_cancel)),
            ];
            window.prompt(PromptLevel::Info, &title, Some(&detail), &buttons, cx)
        })
        .ok()?;
    decision.await.ok().map(|choice| choice == 0)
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
