//! Keep protected legacy profiles usable without exporting their keys.
use crate::{database, desktop, shutdown};
use futures::lock::Mutex;
use gpui::{AsyncApp, PromptButton, PromptLevel};
use model::{Parameters, Session};

pub(super) async fn open(
    slot: u32,
    parameters: Parameters,
    session: Session,
    dialogs: &Mutex<()>,
    cx: &mut AsyncApp,
) -> anyhow::Result<Option<(database::Database, bool)>> {
    let dir = std::path::PathBuf::from(&parameters.database_directory);
    let background = cx.background_executor().clone();
    let first = background
        .spawn(async move { database::prepare(&dir) })
        .await;
    let db = match first {
        Ok(db) => db,
        Err(error) => {
            let grant = error.downcast::<database::LegacyConsent>()?;
            // TDLib can ask for parameters for several accounts concurrently.
            let _guard = dialogs.lock().await;
            let Some(window) = desktop::wait_for_window(cx, &background).await else {
                return Ok(None);
            };
            if !confirm(window, slot, cx).await {
                cx.update(shutdown::quit);
                return Ok(None);
            }
            let dir = std::path::PathBuf::from(&parameters.database_directory);
            background
                .spawn(async move { database::prepare_approved(&dir, &grant) })
                .await?
        }
    };
    background
        .spawn(async move {
            let rekey = db.open(&session, &parameters).await?;
            Ok(Some((db, rekey)))
        })
        .await
}

async fn confirm(window: gpui::AnyWindowHandle, slot: u32, cx: &mut AsyncApp) -> bool {
    let title = format!(
        "Open existing encrypted OxiGram account {}?",
        u64::from(slot) + 1
    );
    let Ok(result) = window.update(cx, |_, window, cx| {
        window.prompt(
            PromptLevel::Warning,
            &title,
            Some("This account uses its original system-protected credential. Continue using that protection? No key will be exported. OxiGram will remember your choice for this account; the operating system may ask for permission."),
            &[PromptButton::cancel("Quit"), PromptButton::new("Use existing protection")],
            cx,
        )
    }) else { return false };
    matches!(result.await, Ok(1))
}

#[cfg(test)]
mod tests {
    #[gpui::test]
    fn legacy_prompt_requires_an_explicit_choice(cx: &mut gpui::TestAppContext) {
        use std::{cell::Cell, rc::Rc};
        let window = cx.add_window(|_, _| gpui::Empty).into();
        for (button, expected) in [("Quit", false), ("Use existing protection", true)] {
            let result = Rc::new(Cell::new(None));
            let finished = Rc::clone(&result);
            cx.update(|cx| {
                cx.spawn(async move |cx| {
                    finished.set(Some(super::confirm(window, 0, cx).await));
                })
                .detach()
            });
            cx.run_until_parked();
            assert!(cx.has_pending_prompt() && result.get().is_none());
            cx.simulate_prompt_answer(button);
            cx.run_until_parked();
            assert_eq!(result.get(), Some(expected));
        }
    }
}
