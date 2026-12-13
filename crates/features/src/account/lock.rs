//! Local UI lock policy and verifier, independent of the TDLib database key.
use gpui::{App, Global, Task};
use model::Secret;
use std::cell::Cell;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq as _;

const IDLE: Duration = Duration::from_secs(300);
const ROUNDS: u32 = 600_000;

pub(crate) struct Lock {
    path: PathBuf,
    enabled: bool,
    locked: bool,
    last: Cell<Instant>,
    timer: Option<Task<()>>,
    busy: bool,
}
impl Global for Lock {}

pub(crate) fn init(path: PathBuf, cx: &mut App) {
    let enabled = path.try_exists().unwrap_or(true);
    cx.set_global(Lock {
        path,
        enabled,
        locked: enabled,
        last: Cell::new(Instant::now()),
        timer: None,
        busy: false,
    });
}

pub(crate) fn enabled(cx: &App) -> bool {
    cx.try_global::<Lock>().is_some_and(|l| l.enabled)
}

pub(crate) fn locked(cx: &App) -> bool {
    cx.try_global::<Lock>().is_some_and(|l| l.locked)
}

pub(crate) fn note_input(cx: &App) {
    if let Some(lock) = cx.try_global::<Lock>() {
        lock.last.set(Instant::now());
    }
}

pub(crate) fn lock(cx: &mut App) {
    if enabled(cx) && !locked(cx) {
        let lock = cx.global_mut::<Lock>();
        lock.locked = true;
        lock.timer = None;
        cx.refresh_windows();
    }
}

fn unlock(cx: &mut App) {
    let timer = cx.spawn(async move |cx| {
        loop {
            let elapsed = cx.update(|cx| cx.global::<Lock>().last.get().elapsed());
            if elapsed >= IDLE {
                cx.update(lock);
                break;
            }
            cx.background_executor().timer(IDLE - elapsed).await;
        }
    });
    let state = cx.global_mut::<Lock>();
    state.last.set(Instant::now());
    state.locked = false;
    state.timer = state.enabled.then_some(timer);
    cx.refresh_windows();
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Create,
    Remove,
    Unlock,
}

fn derive(password: &str, salt: &[u8]) -> [u8; 32] {
    pbkdf2::pbkdf2_hmac_array::<sha2::Sha256, 32>(password.as_bytes(), salt, ROUNDS)
}

fn apply(path: &Path, action: Action, password: &Secret) -> io::Result<bool> {
    use std::io::Read as _;
    if action == Action::Create {
        let mut salt = [0; 16];
        getrandom::fill(&mut salt).map_err(|_| io::Error::other("randomness unavailable"))?;
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        file.write_all(&salt)?;
        file.write_all(&derive(password.expose(), &salt))?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path).map_err(|e| e.error)?;
        return Ok(true);
    }
    let mut data = [0; 48];
    let mut file = std::fs::File::open(path)?;
    if file.metadata()?.len() != 48 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    file.read_exact(&mut data)?;
    let hash = derive(password.expose(), &data[..16]);
    if !bool::from(hash.as_slice().ct_eq(&data[16..])) {
        return Ok(false);
    }
    if action == Action::Remove {
        std::fs::remove_file(path)?;
    }
    Ok(true)
}

pub(crate) fn begin(
    action: Action,
    password: Secret,
    cx: &mut App,
) -> Option<Task<io::Result<bool>>> {
    let state = cx.global_mut::<Lock>();
    if state.busy || (action == Action::Unlock) != state.locked {
        return None;
    }
    state.busy = true;
    let path = state.path.clone();
    Some(
        cx.background_executor()
            .spawn(async move { apply(&path, action, &password) }),
    )
}

pub(crate) fn finish(action: Action, success: bool, visible: bool, cx: &mut App) {
    let state = cx.global_mut::<Lock>();
    state.busy = false;
    if success {
        state.enabled = action != Action::Remove;
        if action == Action::Create && !visible {
            lock(cx);
        } else if action != Action::Unlock || visible {
            unlock(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn locked_on_start_and_after_window_closes(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lock");
        std::fs::write(&path, [0; 48]).unwrap();
        cx.update(|cx| {
            init(path, cx);
            assert!(locked(cx));
            assert_eq!(
                crate::notification_settings(cx).view,
                crate::settings::NotifyView::Nothing
            );
            finish(Action::Unlock, true, false, cx);
            assert!(locked(cx));
            finish(Action::Unlock, true, true, cx);
            assert!(!locked(cx));
            lock(cx);
            assert!(locked(cx));
        });
    }

    #[test]
    fn verifier_rejects_wrong_code_and_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lock");
        let code = Secret::new("synthetic passphrase");
        assert!(apply(&path, Action::Create, &code).unwrap());
        assert!(!apply(&path, Action::Remove, &Secret::new("wrong")).unwrap());
        assert!(apply(&path, Action::Unlock, &code).unwrap());
        std::fs::write(&path, [0; 8]).unwrap();
        assert!(apply(&path, Action::Unlock, &code).is_err());
    }
}
