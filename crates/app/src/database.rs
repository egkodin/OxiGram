//! Per-profile database keys: local files for new profiles, opt-in protected access for old ones.
use anyhow::{Context as _, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use model::{Parameters, Secret, Session};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

mod legacy;
#[cfg(test)]
mod recovery_tests;
pub(crate) use legacy::{Marker as LegacyConsent, Unavailable as LegacyUnavailable};

enum Pending {
    Local(PathBuf),
    Legacy(LegacyConsent),
}

pub(super) struct Database {
    key: Secret,
    pending: Option<Pending>,
}

fn random<const N: usize>() -> anyhow::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("system randomness unavailable"))?;
    Ok(bytes)
}

fn key_file(path: &Path, key: &Secret, pending: bool) -> anyhow::Result<tempfile::NamedTempFile> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().context("missing profile directory")?)?;
    if pending {
        file.write_all(b"migrate:")?;
    }
    file.write_all(key.expose().as_bytes())?;
    file.as_file().sync_all()?;
    Ok(file)
}

fn read_key(path: &Path) -> anyhow::Result<(Secret, bool)> {
    let metadata = path.symlink_metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= 64,
        "invalid profile key file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        ensure!(
            metadata.permissions().mode() & 0o077 == 0,
            "profile key must be private"
        );
    }
    let mut value = String::new();
    std::fs::File::open(path)?
        .take(65)
        .read_to_string(&mut value)?;
    let value = value.trim_end_matches(['\r', '\n']);
    let (key, pending) = value
        .strip_prefix("migrate:")
        .map_or((value, false), |key| (key, true));
    ensure!(
        key.len() == 44 && STANDARD.decode(key)?.len() == 32,
        "invalid database key"
    );
    Ok((Secret::new(key), pending))
}

pub(super) fn prepare(dir: &Path) -> anyhow::Result<Database> {
    prepare_with(dir, None, legacy::load_key)
}

pub(super) fn prepare_approved(dir: &Path, consent: &LegacyConsent) -> anyhow::Result<Database> {
    prepare_with(dir, Some(consent), legacy::load_key)
}

fn prepare_with(
    dir: &Path,
    consent: Option<&LegacyConsent>,
    load: impl FnOnce(&str) -> anyhow::Result<Secret>,
) -> anyhow::Result<Database> {
    let root = dir.parent().context("missing account directory")?;
    for folder in [dir, &root.join(crate::paths::FILES_DIR)] {
        crate::paths::create_private(folder)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let metadata = folder.symlink_metadata()?;
            ensure!(metadata.is_dir(), "profile directory expected");
            let mode = metadata.permissions().mode();
            if mode & 0o077 != 0 {
                std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode & !0o077))?;
            }
        }
    }
    let path = root.join("database-key");
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("database-key.lock"))?;
    lock.try_lock().context("profile key is being prepared")?;
    let missing = match path.symlink_metadata() {
        Ok(_) => false,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => return Err(e.into()),
    };
    if missing {
        if let Some(marker) = LegacyConsent::read(root)? {
            return marker.open(consent, load);
        }
        ensure!(consent.is_none(), "legacy profile changed");
        let legacy = dir.read_dir()?.next().transpose()?.is_some();
        let key = Secret::new(STANDARD.encode(random::<32>()?));
        key_file(&path, &key, legacy)?.persist_noclobber(&path)?;
    }
    let (key, legacy) = read_key(&path)?;
    Ok(Database {
        key,
        pending: legacy.then_some(Pending::Local(path)),
    })
}

impl Database {
    pub(super) fn archive_keys(&self) -> hkdf::Hkdf<sha2::Sha256> {
        hkdf::Hkdf::new(
            Some(b"OxiGram deleted messages v1"),
            self.key.expose().as_bytes(),
        )
    }

    /// The encrypted open is always tried first, even after an interrupted migration.
    pub(super) async fn open(&self, session: &Session, p: &Parameters) -> anyhow::Result<bool> {
        match session.set_parameters(p, &self.key).await {
            Ok(()) => Ok(false),
            Err(error) if self.pending.is_some() && error.invalid_database_key() => {
                session.set_parameters(p, &Secret::default()).await?;
                Ok(true)
            }
            Err(error) => Err(error.into()),
        }
    }

    pub(super) async fn finish(self, session: &Session, rekey: bool) -> anyhow::Result<()> {
        if let Some(target) = self.pending {
            // TDLib accepts setDatabaseEncryptionKey only after authorization.
            if rekey {
                session.encrypt_database(&self.key).await?;
            }
            match target {
                Pending::Local(path) => {
                    ensure!(read_key(&path)?.0 == self.key, "profile key changed");
                    key_file(&path, &self.key, false)?.persist(&path)?;
                }
                Pending::Legacy(marker) => marker.finish()?,
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use futures::{StreamExt, executor::block_on};
    use model::{Environment, Parameters, Secret, Session, Views};
    use td_api::functions::{Close, SetLogVerbosityLevel};

    pub(super) fn parameters(temp: &tempfile::TempDir) -> Parameters {
        let dir = |name: &str| temp.path().join(name).to_string_lossy().into_owned();
        Parameters {
            environment: Environment::Test,
            database_directory: dir("db"),
            files_directory: dir("media"),
            language_pack_database: dir("lang"),
            api_id: 1,
            api_hash: Secret::new("0".repeat(32)),
            system_language: "en".into(),
            device_model: "test".into(),
            system_version: "1".into(),
            application_version: "1".into(),
            views: Views::Withhold,
        }
    }

    #[test]
    #[ignore = "opens a disposable encrypted database with loopback proxies"]
    fn managed_proxy_rotates_on_reopen_and_preserves_manual_entries() {
        use model::proxies::{Proxy, ProxyKind};
        use std::net::{Ipv4Addr, TcpListener};

        let _receiver = crate::TDLIB_TEST.lock().unwrap();
        tg::execute(&SetLogVerbosityLevel {
            new_verbosity_level: 0,
        })
        .unwrap();
        let db = super::Database {
            key: Secret::new(STANDARD.encode([9; 32])),
            pending: None,
        };
        let temp = tempfile::tempdir().unwrap();
        let params = parameters(&temp);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let endpoint = |byte: u8| Proxy {
            server: Ipv4Addr::LOCALHOST.to_string(),
            port: listener.local_addr().unwrap().port(),
            kind: ProxyKind::Mtproto {
                secret: "dd".to_owned() + &format!("{byte:02x}").repeat(16),
            },
        };
        let manual = endpoint(3);
        let runtime = tg::Runtime::start().unwrap();
        for launch in [1, 2] {
            let (client, mut updates) = runtime.create_client();
            let session = Session::new(client.clone());
            let current = endpoint(launch);
            let configured = session.prepare_managed_proxy(&current);
            assert!(!block_on(db.open(&session, &params)).unwrap());
            block_on(configured).unwrap();
            let saved = block_on(session.proxies()).unwrap();
            assert_eq!(saved.iter().filter(|entry| entry.is_enabled).count(), 1);
            assert!(
                saved
                    .iter()
                    .any(|entry| entry.is_enabled && entry.proxy == current)
            );
            if launch == 1 {
                block_on(session.add_proxy(&manual)).unwrap();
            } else {
                assert_eq!(saved.len(), 2);
                assert!(
                    saved
                        .iter()
                        .any(|entry| !entry.is_enabled && entry.proxy == manual)
                );
            }
            block_on(client.request(&Close {})).unwrap();
            block_on(async { while updates.next().await.is_some() {} });
        }
        runtime.stopper().stop();
    }

    #[test]
    #[ignore = "disposable local TDLib database, no account"]
    fn encrypted_database_reopens_only_with_its_key() {
        let _receiver = crate::TDLIB_TEST.lock().unwrap();
        tg::execute(&SetLogVerbosityLevel {
            new_verbosity_level: 0,
        })
        .unwrap();
        let temp = tempfile::tempdir().unwrap();
        let p = parameters(&temp);
        let dir = |name: &str| temp.path().join(name).to_string_lossy().into_owned();
        let runtime = tg::Runtime::start().unwrap();
        let db_dir = std::path::Path::new(&p.database_directory);
        let key = super::prepare(db_dir).unwrap().key;
        let mut results = Vec::new();
        for step in 0..3 {
            let (client, mut updates) = runtime.create_client();
            let session = Session::new(client.clone());
            let attempt = if step == 1 {
                Secret::default()
            } else {
                super::prepare(db_dir).unwrap().key
            };
            let first = block_on(session.set_parameters(&p, &attempt));
            results.push(first);
            block_on(client.request(&Close {})).unwrap();
            block_on(async { while updates.next().await.is_some() {} });
        }
        let legacy = Parameters {
            database_directory: dir("legacy"),
            ..p
        };
        let db = super::Database {
            key,
            pending: Some(super::Pending::Local(temp.path().join("migrating"))),
        };
        let mut openings = Vec::new();
        for create in [true, false] {
            let (client, mut updates) = runtime.create_client();
            let session = Session::new(client.clone());
            let opening = if create {
                block_on(session.set_parameters(&legacy, &Secret::default()))
                    .map(|()| false)
                    .map_err(anyhow::Error::from)
            } else {
                block_on(db.open(&session, &legacy))
            };
            openings.push(opening);
            block_on(client.request(&Close {})).unwrap();
            block_on(async { while updates.next().await.is_some() {} });
        }
        runtime.stopper().stop();
        assert!(matches!(openings[0], Ok(false)));
        assert!(matches!(openings[1], Ok(true)));
        assert!(results[0].is_ok());
        assert!(results[1].as_ref().is_err_and(|e| e.invalid_database_key()));
        assert!(results[2].is_ok());
    }

    #[test]
    fn local_key_survives_restart_and_corruption_is_not_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("tdata");
        let db = super::prepare(&dir).unwrap();
        assert!(db.pending.is_none());
        assert!(super::prepare(&dir).unwrap().key == db.key);
        let path = root.path().join("database-key");
        std::fs::write(&path, "broken").unwrap();
        assert!(super::prepare(&dir).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"broken");
    }

    #[test]
    fn old_profile_requires_its_original_key() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("tdata");
        std::fs::write(root.path().join("database-key-id"), "lookup").unwrap();
        assert!(super::prepare(&dir).is_err());
        let path = root.path().join("database-key");
        assert!(!path.exists());
        let key = Secret::new(STANDARD.encode([9; 32]));
        super::key_file(&path, &key, false)
            .unwrap()
            .persist(&path)
            .unwrap();
        assert!(super::prepare(&dir).unwrap().key == key);
    }

    #[test]
    fn only_a_pending_migration_permits_a_legacy_open() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("tdata");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("legacy"), []).unwrap();
        let db = super::prepare(&dir).unwrap();
        let Some(super::Pending::Local(path)) = db.pending else {
            panic!("expected local migration");
        };
        super::key_file(&path, &db.key, false)
            .unwrap()
            .persist(&path)
            .unwrap();
        let reopened = super::prepare(&dir).unwrap();
        assert!(reopened.pending.is_none() && reopened.key == db.key);
    }
}
