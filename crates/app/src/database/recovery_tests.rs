use base64::{Engine as _, engine::general_purpose::STANDARD};
use model::Secret;

#[test]
fn legacy_access_is_per_account_and_never_exports_the_key() {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let base = tempfile::tempdir().unwrap();
    let other = base.path().join("account-2");
    std::fs::create_dir(&other).unwrap();
    let id = URL_SAFE_NO_PAD.encode([42; 16]);
    let key = Secret::new(STANDARD.encode([9; 32]));
    for root in [base.path(), other.as_path()] {
        std::fs::write(root.join("database-key-id"), &id).unwrap();
    }
    let dir = base.path().join("tdata");
    let grant = super::prepare_with(&dir, None, |_| panic!("unapproved lookup"))
        .err()
        .unwrap()
        .downcast::<super::LegacyConsent>()
        .unwrap();
    assert!(
        super::prepare_with(&other.join("tdata"), Some(&grant), |_| panic!(
            "different account"
        ))
        .err()
        .unwrap()
        .is::<super::LegacyConsent>()
    );
    assert!(
        super::prepare_with(&dir, Some(&grant), |_| anyhow::bail!("store locked"))
            .err()
            .unwrap()
            .is::<super::LegacyUnavailable>()
    );
    assert!(!base.path().join("database-key-store-approved").exists());
    for approved in [Some(&grant), None] {
        let opened = super::prepare_with(&dir, approved, |lookup| {
            assert_eq!(lookup, id);
            Ok(key.clone())
        })
        .unwrap();
        assert!(opened.key == key && opened.pending.is_none());
        assert!(!base.path().join("database-key").exists());
    }
    assert_eq!(
        std::fs::read_to_string(base.path().join("database-key-store-approved")).unwrap(),
        id
    );
    // Losing the identifier is not evidence that this is a fresh profile.
    std::fs::remove_file(base.path().join("database-key-id")).unwrap();
    assert!(super::prepare_with(&dir, None, |_| panic!("missing marker")).is_err());
    assert!(!base.path().join("database-key").exists());
}

#[test]
fn migrated_profile_never_queries_the_legacy_store() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("tdata");
    let local = super::prepare_with(&dir, None, |_| panic!("fresh profile")).unwrap();
    std::fs::write(root.path().join("database-key-id"), "old marker").unwrap();
    let db = super::prepare_with(&dir, None, |_| panic!("already local")).unwrap();
    assert!(db.key == local.key);
    std::fs::write(root.path().join("database-key"), "broken").unwrap();
    assert!(super::prepare_with(&dir, None, |_| panic!("invalid local key")).is_err());
    assert_eq!(
        std::fs::read(root.path().join("database-key")).unwrap(),
        b"broken"
    );
}

#[test]
fn completing_pending_legacy_migration_only_updates_the_identifier() {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("tdata");
    let id = URL_SAFE_NO_PAD.encode([12; 16]);
    let marker = root.path().join("database-key-id");
    std::fs::write(&marker, format!("migrate:{id}")).unwrap();
    let grant = super::prepare_with(&dir, None, |_| panic!("unapproved lookup"))
        .err()
        .unwrap()
        .downcast::<super::LegacyConsent>()
        .unwrap();
    let db = super::prepare_with(&dir, Some(&grant), |_| {
        Ok(Secret::new(STANDARD.encode([11; 32])))
    })
    .unwrap();
    let Some(super::Pending::Legacy(pending)) = db.pending else {
        panic!("expected legacy migration");
    };
    pending.finish().unwrap();
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), id);
    assert!(!root.path().join("database-key").exists());
}

#[test]
fn encrypted_legacy_database_reopens_without_export() {
    use super::tests::parameters;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use futures::{StreamExt as _, executor::block_on};
    use model::Session;
    use model::proxies::{Proxy, ProxyKind};
    use td_api::enums::NetworkType;
    use td_api::functions::SetNetworkType;
    use td_api::functions::{Close, SetLogVerbosityLevel};

    let _receiver = crate::TDLIB_TEST.lock().unwrap();
    tg::execute(&SetLogVerbosityLevel {
        new_verbosity_level: 0,
    })
    .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let params = parameters(&temp);
    let dir = std::path::Path::new(&params.database_directory);
    std::fs::create_dir(dir).unwrap();
    let original = Secret::new(STANDARD.encode([27; 32]));
    let id = URL_SAFE_NO_PAD.encode([13; 16]);
    std::fs::write(temp.path().join("database-key-id"), &id).unwrap();
    let saved = Proxy {
        server: "127.0.0.1".into(),
        port: 9,
        kind: ProxyKind::Socks5 {
            username: String::new(),
            password: String::new(),
        },
    };
    let runtime = tg::Runtime::start().unwrap();
    for launch in 0..3 {
        let (client, mut updates) = runtime.create_client();
        let session = Session::new(client.clone());
        let offline = client.request(&SetNetworkType {
            r#type: Some(Box::new(NetworkType::None(
                td_api::types::NetworkTypeNone {},
            ))),
        });
        if launch == 0 {
            block_on(session.set_parameters(&params, &original)).unwrap();
            block_on(offline).unwrap();
            block_on(session.add_proxy(&saved)).unwrap();
        } else {
            let grant = (launch == 1).then(|| {
                super::prepare_with(dir, None, |_| panic!("unexpected lookup"))
                    .err()
                    .unwrap()
                    .downcast::<super::LegacyConsent>()
                    .unwrap()
            });
            let db = super::prepare_with(dir, grant.as_ref(), |found| {
                assert_eq!(found, id);
                Ok(original.clone())
            })
            .unwrap();
            assert!(!block_on(db.open(&session, &params)).unwrap());
            block_on(offline).unwrap();
            assert!(
                block_on(session.proxies())
                    .unwrap()
                    .iter()
                    .any(|entry| entry.proxy == saved)
            );
            assert!(!temp.path().join("database-key").exists());
        }
        block_on(client.request(&Close {})).unwrap();
        block_on(async { while updates.next().await.is_some() {} });
    }
    runtime.stopper().stop();
}
