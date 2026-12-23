use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::{
    credentials::{delete_secret, AccountSecret},
    models::{AuthMethod, ProviderKind, ServerConfig},
    providers::presets::capabilities_for,
};

fn account(email: &str, needs_reauth: bool) -> Account {
    Account {
        id: format!("qa-{}", Uuid::new_v4()),
        email: email.into(),
        display_name: "QA mailbox".into(),
        provider: ProviderKind::CustomImap,
        auth_method: AuthMethod::Password,
        color: "#3377ff".into(),
        signature: "This signature is not part of the credential vault.".into(),
        server_config: ServerConfig {
            imap_host: "imap.mail.example.test".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.mail.example.test".into(),
            smtp_port: 587,
            smtp_tls: "starttls".into(),
            ..Default::default()
        },
        capabilities: capabilities_for(&ProviderKind::CustomImap),
        needs_reauth,
        last_synced_at: None,
        unread_count: 0,
        created_at: 1,
    }
}

#[test]
fn receive_only_vault_bindings_do_not_require_smtp() {
    let mut mailbox = account("inbox@example.test", false);
    mailbox.server_config = ServerConfig {
        imap_host: "imap.example.test".into(),
        imap_port: 993,
        receive_only: true,
        ..Default::default()
    };
    assert!(Binding::from_account(&mailbox).unwrap().server.receive_only);
    mailbox.server_config.receive_only = false;
    assert!(Binding::from_account(&mailbox).is_none());
}

fn entry(account: &Account, password: &str) -> (String, Entry) {
    let binding = Binding::from_account(account).unwrap();
    (
        binding.identity(),
        Entry {
            binding,
            password: Password(password.into()),
        },
    )
}

fn snapshot(entries: Entries) -> Snapshot {
    Snapshot {
        id: Uuid::new_v4().to_string(),
        revision: 1,
        publisher: Some(Uuid::new_v4().to_string()),
        scope_id: Uuid::new_v4().to_string(),
        updated_at: 1,
        entries,
    }
}

fn setup_db() -> (Database, Connection) {
    let db = Database::open_in_memory().unwrap();
    let connection = Connection {
        url: "https://dav.example.test/waft/".into(),
        username: "fixture".into(),
        vault_id: Uuid::new_v4().to_string(),
        verified_writes: true,
        certificate: None,
    };
    let mut stored = super::super::Stored {
        connection: connection.clone(),
        salt: [19; 16],
        remote: super::super::Snapshot {
            revision: 1,
            profiles: Default::default(),
        },
        local: Default::default(),
        last_synced_at: 1,
    };
    assert!(!db
        .apply_account_sync(&Default::default(), &mut stored)
        .unwrap());
    (db, connection)
}

fn target(account: &Account, password: &str) -> Target {
    let (id, entry) = entry(account, password);
    Target {
        row: RestoreRow {
            id,
            email: account.email.clone(),
            outcome: Outcome::Ready,
        },
        account_id: account.id.clone(),
        entry,
    }
}

#[test]
fn webdav_credential_vault_uses_an_independent_key_and_rejects_rollback() {
    let key = Zeroizing::new([42u8; 32]);
    let code = format::recovery_code(&key);
    let imported = format::parse_recovery_code(code).unwrap();
    assert!(key == imported);
    assert!(format::parse_recovery_code("123456".into()).is_err());
    let mailbox = account("credential-test@example.test", false);
    let password = "synthetic-mail-password";
    let mut snapshot = snapshot([entry(&mailbox, password)].into_iter().collect());
    let (blob, anchor) = format::seal(&snapshot, &key).unwrap();
    assert!(!blob
        .windows(password.len())
        .any(|bytes| bytes == password.as_bytes()));
    assert!(!blob
        .windows(mailbox.email.len())
        .any(|bytes| bytes == mailbox.email.as_bytes()));
    assert_ne!(format::seal(&snapshot, &key).unwrap().0, blob);
    assert!(format::open(&blob, &Zeroizing::new([43; 32]), None).is_err());
    assert!(crypto::salt(&blob).is_err());
    let mut damaged = blob.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(format::open(&damaged, &key, None).is_err());
    let (read, _) = format::open(&blob, &imported, Some(&anchor)).unwrap();
    assert!(read.entries == snapshot.entries);
    snapshot.revision += 1;
    snapshot.entries.clear();
    snapshot.publisher = None;
    let (removed, now) = format::seal(&snapshot, &key).unwrap();
    assert!(format::open(&removed, &key, Some(&anchor))
        .unwrap()
        .0
        .entries
        .is_empty());
    assert!(format::open(&blob, &key, Some(&now)).is_err());
}

#[test]
fn webdav_credential_scope_defaults_off_and_refuses_unverified_and_oauth_accounts() {
    let (db, connection) = setup_db();
    assert!(preferences(&db, &connection).unwrap().is_none());
    let password = account("password@example.test", false);
    let unverified = account("needs-login@example.test", true);
    let mut oauth = account("oauth@example.test", false);
    oauth.provider = ProviderKind::Outlook;
    oauth.auth_method = AuthMethod::Oauth;
    for candidate in [&password, &unverified, &oauth] {
        db.insert_account(candidate).unwrap();
    }
    assert_eq!(selection(&db, &[password.id.clone()]).unwrap().len(), 1);
    assert!(selection(&db, &[]).is_err());
    assert!(selection(&db, &[oauth.id]).is_err());
    assert!(selection(&db, &[unverified.id]).is_err());
    assert!(selection(&db, &[password.id.clone(), password.id]).is_err());
}

#[test]
fn webdav_credential_scope_change_cannot_be_undone_by_stale_preferences() {
    let key = Zeroizing::new([16; 32]);
    let active = account("old-scope@example.test", false);
    let mut vault = snapshot([entry(&active, "scope-test-code")].into_iter().collect());
    let (_, anchor) = format::seal(&vault, &key).unwrap();
    let prefs = Preferences {
        connection_id: vault.publisher.clone().unwrap(),
        selected: [(
            active.id.clone(),
            Binding::from_account(&active)
                .unwrap()
                .fingerprint()
                .unwrap(),
        )]
        .into_iter()
        .collect(),
        scope_id: Some(vault.scope_id.clone()),
        anchor,
    };
    assert!(prefs.can_refresh(&vault).is_ok());
    vault.scope_id = Uuid::new_v4().to_string();
    vault.entries.clear();
    vault.revision += 1;
    assert_eq!(prefs.can_refresh(&vault), Err(CHANGED.into()));
    vault.publisher = None;
    assert_eq!(prefs.can_refresh(&vault), Err(WRONG_PUBLISHER.into()));
}

#[tokio::test]
async fn webdav_credential_binding_is_checked_before_any_login_attempt() {
    let (db, connection) = setup_db();
    let original = account("different@example.test", true);
    let mut tampered = original.clone();
    tampered.server_config.smtp_host = "different.example.test".into();
    db.insert_account(&tampered).unwrap();
    let named = [entry(&original, "synthetic-code")].into_iter().collect();
    let (ready, skipped) = plan_restore(named, &db.list_accounts().unwrap());
    assert!(ready.is_empty());
    assert_eq!(skipped[0].outcome, Outcome::ServerChanged);
    let attempts = AtomicUsize::new(0);
    let result = restore_target(
        &db,
        &WebDavSync::default(),
        &connection.vault_id,
        &mut target(&original, "synthetic-code"),
        async |_, _, _| {
            attempts.fetch_add(1, Ordering::Relaxed);
            true
        },
    )
    .await;
    assert_eq!(result, Err(Outcome::ServerChanged));
    assert_eq!(attempts.load(Ordering::Relaxed), 0);
    let mut tls_changed = original.clone();
    tls_changed.server_config.imap_tls = false;
    assert!(
        Binding::from_account(&original)
            .unwrap()
            .fingerprint()
            .unwrap()
            != Binding::from_account(&tls_changed)
                .unwrap()
                .fingerprint()
                .unwrap()
    );
    assert!(db.get_account(&tampered.id).unwrap().unwrap().needs_reauth);
}

#[tokio::test]
async fn webdav_credential_file_only_stores_selected_ciphertext_and_refuses_stale_writes() {
    let (url, fixture, server) =
        super::super::tests::server_file("waftmail-credentials.v1.enc").await;
    fixture.lock().unwrap().nutstore = true;
    let key = Zeroizing::new([91; 32]);
    let connection = Connection {
        url: url.to_string(),
        username: "fixture".into(),
        vault_id: Uuid::new_v4().to_string(),
        verified_writes: true,
        certificate: None,
    };
    let service = Service {
        connection,
        dav: Dav::nutstore_fixture(url, Dav::credentials),
        password: Zeroizing::new("fixture-app-password".into()),
    };
    let chosen = account("chosen@example.test", false);
    let mut vault = snapshot(
        [entry(&chosen, "sample-app-password")]
            .into_iter()
            .collect(),
    );
    let absent = service.read().await.unwrap();
    assert!(absent.is_none());
    let (first, second) = tokio::join!(
        service.write(None, &vault, &key),
        service.write(None, &vault, &key),
    );
    assert_ne!(first.is_ok(), second.is_ok());
    let winner = first.or(second).unwrap();
    assert!(fixture.lock().unwrap().uploads.is_empty());
    let old = service.read().await.unwrap().unwrap();
    let (restored, anchor) = open_remote(
        &old,
        &format::parse_recovery_code(format::recovery_code(&key)).unwrap(),
        None,
    )
    .unwrap();
    assert!(anchor == winner);
    assert!(restored.entries == vault.entries);
    assert_eq!(restored.entries.len(), 1);
    assert!(fixture
        .lock()
        .unwrap()
        .blob
        .as_ref()
        .unwrap()
        .starts_with(b"WAFTCRD1"));

    vault.entries.clear();
    vault.publisher = None;
    vault.revision += 1;
    let anchor = service.write(Some(&old), &vault, &key).await.unwrap();
    assert!(service.write(Some(&old), &vault, &key).await.is_err());
    let (current, _) = format::open(
        &service.read().await.unwrap().unwrap().blob,
        &key,
        Some(&anchor),
    )
    .unwrap();
    assert!(current.entries.is_empty());
    server.abort();
}

#[tokio::test]
async fn webdav_backup_recovers_or_withdraws_after_lost_writes_and_local_commit_failures() {
    let scratch = crate::reliability_tests::scratch();
    for withdraw in [false, true] {
        for (fault, nutstore) in [
            ("before read", false),
            ("before write", false),
            ("after write", false),
            ("local commit", false),
            ("before write", true),
            ("after write", true),
        ] {
            let (url, fixture, server) =
                super::super::tests::server_file("waftmail-credentials.v1.enc").await;
            let connection = Connection {
                url: url.to_string(),
                username: "fixture".into(),
                vault_id: Uuid::new_v4().to_string(),
                verified_writes: true,
                certificate: None,
            };
            let dav = if nutstore {
                fixture.lock().unwrap().nutstore = true;
                Dav::nutstore_fixture(url, Dav::credentials)
            } else {
                Dav::credentials(url).unwrap()
            };
            let service = Service {
                connection: connection.clone(),
                dav,
                password: Zeroizing::new("fixture-app-password".into()),
            };
            let key = Zeroizing::new([55; 32]);
            let qa = account("sample@example.test", false);
            let selected = BTreeMap::from([(
                qa.id.clone(),
                Binding::from_account(&qa).unwrap().fingerprint().unwrap(),
            )]);
            let password = "isolated-synthetic-mail-credential";
            let make_entries = move |account: &Account| Entries::from([entry(account, password)]);
            let mut snapshot = snapshot(make_entries(&qa));
            snapshot.publisher = Some(connection.vault_id.clone());
            let operation =
                BackupOperation::approved(&connection, selected, None, &snapshot, &key).unwrap();
            let path = scratch.join(format!("{}.sqlite", Uuid::new_v4()));
            let db = Database::open(&path).unwrap();
            db.save_mail_credential_backup(&operation).unwrap();
            let sqlite = rusqlite::Connection::open(&path).unwrap();
            match fault {
                "before read" => fixture.lock().unwrap().drop_next_read = true,
                "before write" => fixture.lock().unwrap().drop_next_write = true,
                "after write" => fixture.lock().unwrap().lose_next_ack = true,
                _ => sqlite
                    .execute_batch(
                        "CREATE TRIGGER fail_credential_settings BEFORE INSERT ON kv_settings
                     WHEN NEW.key = 'webdav_mail_credential_sync_v1'
                     BEGIN SELECT RAISE(FAIL, 'injected failure'); END;",
                    )
                    .unwrap(),
            }
            let source = qa.clone();
            assert!(
                operation
                    .publish(&db, &service, &key, move |_, _| Ok(make_entries(&source)))
                    .await
                    .is_err(),
                "{fault}"
            );
            assert!(db.mail_credential_sync().unwrap().is_none());
            assert!(fixture.lock().unwrap().uploads.is_empty());
            assert_eq!(service.read().await.unwrap().is_some(), !fault.starts_with("before"));
            sqlite
                .execute_batch("DROP TRIGGER IF EXISTS fail_credential_settings;")
                .unwrap();
            let stored: String = sqlite.query_row(
                "SELECT value_json FROM kv_settings WHERE key='webdav_mail_credential_backup_operation_v1'",
                [], |row| row.get(0),
            ).unwrap();
            assert!(!stored.contains(password));
            assert!(!stored.contains(&format::recovery_code(&key)));
            drop(sqlite);
            drop(db);
            let db = Database::open(&path).unwrap();
            let mut pending = db
                .mail_credential_backup(&connection.vault_id)
                .unwrap()
                .unwrap();
            if withdraw {
                pending.withdraw();
                db.save_mail_credential_backup(&pending).unwrap();
                fixture.lock().unwrap().lose_next_ack = true;
                assert!(pending
                    .clear_remote(&db, &service, &key, false)
                    .await
                    .is_err());
                let mut pending = db
                    .mail_credential_backup(&connection.vault_id)
                    .unwrap()
                    .unwrap();
                assert!(pending.phase() == Phase::Withdraw);
                pending
                    .clear_remote(&db, &service, &key, false)
                    .await
                    .unwrap();
                assert!(pending.phase() == Phase::Cleanup);
                let file = service.read().await.unwrap().unwrap();
                let (tombstone, _) = open_remote(&file, &key, None).unwrap();
                assert!(tombstone.publisher.is_none());
                assert!(tombstone.entries.is_empty());
                assert!(service.write(None, &snapshot, &key).await.is_err());
            } else {
                pending
                    .publish(&db, &service, &key, move |_, _| Ok(make_entries(&qa)))
                    .await
                    .unwrap();
                assert!(db
                    .mail_credential_backup(&connection.vault_id)
                    .unwrap()
                    .is_none());
                assert!(db.mail_credential_sync().unwrap().unwrap().enabled());
                let remote = service.read().await.unwrap().unwrap();
                let (published, _) = open_remote(&remote, &key, None).unwrap();
                assert!(published.entries == snapshot.entries);
            }
            server.abort();
        }
    }
    std::fs::remove_dir_all(scratch).unwrap();
}

#[tokio::test]
#[ignore = "requires an unlocked native credential store"]
async fn webdav_native_credentials_batch_restores_only_verified_missing_passwords() {
    let (db, connection) = setup_db();
    let good = account("valid@example.test", true);
    let expired = account("expired@example.test", true);
    let existing = account("existing@example.test", true);
    let interrupted = account("interrupted@example.test", true);
    for mailbox in [&good, &expired, &existing, &interrupted] {
        db.insert_account(mailbox).unwrap();
    }
    let make_secret = |password: &str| AccountSecret {
        password: Some(password.into()),
        access_token: None,
        refresh_token: None,
        expires_at: None,
        client_id: None,
    };
    let _cleanup = NativeCleanup([
        good.id.clone(),
        expired.id.clone(),
        existing.id.clone(),
        interrupted.id.clone(),
    ]);
    save_secret(&existing.id, &make_secret("existing-device-code")).unwrap();
    save_secret(&interrupted.id, &make_secret("backup-device-code")).unwrap();
    let sync = WebDavSync::default();
    let payload = snapshot(
        [
            entry(&good, "backup-device-code"),
            entry(&expired, "revoked-code"),
            entry(&existing, "backup-device-code"),
            entry(&interrupted, "backup-device-code"),
        ]
        .into_iter()
        .collect(),
    );
    let key = Zeroizing::new(crypto::random().unwrap());
    let (ciphertext, _) = format::seal(&payload, &key).unwrap();
    let (decoded, _) = format::open(
        &ciphertext,
        &format::parse_recovery_code(format::recovery_code(&key)).unwrap(),
        None,
    )
    .unwrap();
    let (targets, skipped) = plan_restore(decoded.entries, &db.list_accounts().unwrap());
    assert!(skipped.is_empty());

    let results: BTreeMap<_, _> = stream::iter(targets)
        .map(|mut target| {
            let db = &db;
            let sync = &sync;
            let connection_id = &connection.vault_id;
            async move {
                let outcome = restore_target(
                    db,
                    sync,
                    connection_id,
                    &mut target,
                    async |_, binding, password| {
                        assert_eq!(binding.server.smtp_host, "smtp.mail.example.test");
                        assert_ne!(binding.email, "existing@example.test");
                        password == "backup-device-code"
                    },
                )
                .await;
                (target.account_id, outcome)
            }
        })
        .buffer_unordered(3)
        .collect()
        .await;
    assert_eq!(results[&good.id], Ok(()));
    assert_eq!(results[&expired.id], Err(Outcome::LoginFailed));
    assert_eq!(results[&existing.id], Err(Outcome::AlreadyConnected));
    assert_eq!(results[&interrupted.id], Ok(()));
    assert!(!db.get_account(&good.id).unwrap().unwrap().needs_reauth);
    assert!(
        !db.get_account(&interrupted.id)
            .unwrap()
            .unwrap()
            .needs_reauth
    );
    assert!(db.get_account(&expired.id).unwrap().unwrap().needs_reauth);
    assert!(!account_has_secret(&expired.id).unwrap());
    assert_eq!(
        read_password(&existing.id).unwrap().0,
        "existing-device-code"
    );
    assert_eq!(read_password(&good.id).unwrap().0, "backup-device-code");
}

struct NativeCleanup([String; 4]);

impl Drop for NativeCleanup {
    fn drop(&mut self) {
        for account in &self.0 {
            let _ = delete_secret(account);
        }
    }
}
