//! One OS credential per TDLib profile. Only the random lookup id is on disk.
use anyhow::{Context as _, ensure};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use model::{Parameters, Secret, Session};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

pub(super) struct Database {
    key: Secret,
    pending: Option<PathBuf>,
}

fn random<const N: usize>() -> anyhow::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("system randomness unavailable"))?;
    Ok(bytes)
}

fn entry(id: &str) -> anyhow::Result<keyring::Entry> {
    ensure!(
        URL_SAFE_NO_PAD.decode(id)?.len() == 16,
        "invalid credential id"
    );
    keyring::Entry::new("OxiGram.TDLib", id).context("opening system key store")
}

fn load(id: &str) -> anyhow::Result<Secret> {
    let value = entry(id)?
        .get_password()
        .context("unlocking database credential")?;
    ensure!(
        STANDARD.decode(&value)?.len() == 32,
        "invalid database credential"
    );
    Ok(Secret::new(value))
}

fn write_marker(path: &Path, id: &str, pending: bool) -> anyhow::Result<()> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().context("missing profile directory")?)?;
    if pending {
        file.write_all(b"migrate:")?;
    }
    file.write_all(id.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn marker(path: &Path) -> anyhow::Result<(String, bool)> {
    let mut value = String::new();
    std::fs::File::open(path)?
        .take(100)
        .read_to_string(&mut value)?;
    Ok(match value.strip_prefix("migrate:") {
        Some(id) => (id.to_owned(), true),
        None => (value, false),
    })
}

pub(super) fn prepare(dir: &Path) -> anyhow::Result<Database> {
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
    let path = root.join("database-key-id");
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("database-key.lock"))?;
    lock.try_lock().context("profile key is being prepared")?;
    if !path.try_exists()? {
        let legacy = dir.try_exists()? && dir.read_dir()?.next().transpose()?.is_some();
        let id = URL_SAFE_NO_PAD.encode(random::<16>()?);
        let key = Secret::new(STANDARD.encode(random::<32>()?));
        let credential = entry(&id)?;
        credential.set_password(key.expose())?;
        ensure!(load(&id)? == key, "credential read-back failed");
        write_marker(&path, &id, legacy)?;
    }
    let (id, legacy) = marker(&path)?;
    Ok(Database {
        key: load(&id)?,
        pending: legacy.then_some(path),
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
        if let Some(path) = self.pending {
            // TDLib accepts setDatabaseEncryptionKey only after authorization.
            if rekey {
                session.encrypt_database(&self.key).await?;
            }
            let (id, _) = marker(&path)?;
            ensure!(load(&id)? == self.key, "profile key changed");
            write_marker(&path, &id, false)?;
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

    fn parameters(temp: &tempfile::TempDir) -> Parameters {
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
        tg::execute(&SetLogVerbosityLevel {
            new_verbosity_level: 0,
        })
        .unwrap();
        let temp = tempfile::tempdir().unwrap();
        let p = parameters(&temp);
        let dir = |name: &str| temp.path().join(name).to_string_lossy().into_owned();
        let runtime = tg::Runtime::start().unwrap();
        let key = Secret::new(STANDARD.encode([9; 32]));
        let mut results = Vec::new();
        for step in 0..3 {
            let (client, mut updates) = runtime.create_client();
            let session = Session::new(client.clone());
            let empty = Secret::default();
            let first = block_on(session.set_parameters(&p, if step == 1 { &empty } else { &key }));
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
            pending: Some(temp.path().join("migrating")),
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
    fn only_a_pending_migration_permits_a_legacy_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("id");
        super::write_marker(&path, "lookup", true).unwrap();
        assert_eq!(super::marker(&path).unwrap(), ("lookup".into(), true));
        super::write_marker(&path, "lookup", false).unwrap();
        assert_eq!(super::marker(&path).unwrap(), ("lookup".into(), false));
    }
}
