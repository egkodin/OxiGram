//! Compatibility for pre-0.1.15 profiles. Only an opaque lookup ID is stored.
use anyhow::{Context as _, ensure};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use model::Secret;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

const MARKER: &str = "database-key-id";
const CONSENT: &str = "database-key-store-approved";

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("existing profile needs permission to use its original credential")]
pub(crate) struct Marker {
    root: PathBuf,
    id: String,
    pending: bool,
}

#[derive(Debug, thiserror::Error)]
#[error("could not open the original protected profile credential")]
pub(crate) struct Unavailable;

fn small_file(path: &Path) -> anyhow::Result<Option<String>> {
    let info = match path.symlink_metadata() {
        Ok(info) => info,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(info.is_file() && info.len() <= 64, "invalid profile marker");
    let mut value = String::new();
    std::fs::File::open(path)?
        .take(65)
        .read_to_string(&mut value)?;
    ensure!(value.len() <= 64, "invalid profile marker");
    Ok(Some(value))
}

fn save_id(path: &Path, id: &str) -> anyhow::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("missing profile")?)?;
    file.write_all(id.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub(super) fn load_key(id: &str) -> anyhow::Result<Secret> {
    let value = keyring::Entry::new("OxiGram.TDLib", id)?.get_password()?;
    ensure!(
        value.len() == 44 && STANDARD.decode(&value)?.len() == 32,
        "invalid credential"
    );
    Ok(Secret::new(value))
}

impl Marker {
    pub(super) fn read(root: &Path) -> anyhow::Result<Option<Self>> {
        let Some(value) = small_file(&root.join(MARKER))? else {
            ensure!(
                small_file(&root.join(CONSENT))?.is_none(),
                "missing original profile identifier"
            );
            return Ok(None);
        };
        let (id, pending) = value
            .strip_prefix("migrate:")
            .map_or((value.as_str(), false), |id| (id, true));
        ensure!(
            id.len() == 22 && URL_SAFE_NO_PAD.decode(id)?.len() == 16,
            "invalid profile identifier"
        );
        Ok(Some(Self {
            root: root.into(),
            id: id.into(),
            pending,
        }))
    }

    pub(super) fn open(
        self,
        grant: Option<&Self>,
        load: impl FnOnce(&str) -> anyhow::Result<Secret>,
    ) -> anyhow::Result<super::Database> {
        let consent = self.root.join(CONSENT);
        let remembered = small_file(&consent)?.as_deref() == Some(&self.id);
        if !remembered && grant != Some(&self) {
            return Err(self.into());
        }
        let key = load(&self.id).map_err(|_| Unavailable)?;
        if !remembered {
            save_id(&consent, &self.id)?;
        }
        Ok(super::Database {
            key,
            pending: self.pending.then_some(super::Pending::Legacy(self)),
        })
    }

    pub(super) fn finish(self) -> anyhow::Result<()> {
        ensure!(
            Self::read(&self.root)?.as_ref() == Some(&self),
            "profile identifier changed"
        );
        save_id(&self.root.join(MARKER), &self.id)
    }
}
