use std::sync::{Arc, Mutex};

use base64::{engine::general_purpose::STANDARD, Engine};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};

use super::*;
use crate::models::AccountProfileFields;
use crate::models::Pop3Config;

fn profile(email: &str, name: &str) -> Profile {
    Profile {
        email: email.into(),
        provider: ProviderKind::CustomImap,
        auth_method: AuthMethod::Password,
        display_name: name.into(),
        color: "#0090FF".into(),
        signature: "Regards, Fixture".into(),
        organization: AccountOrganization {
            alias: name.into(),
            group: "Example".into(),
        },
        gmail_client_id: None,
        server: Some(ServerConfig {
            imap_host: "imap.example.test".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.example.test".into(),
            smtp_port: 587,
            smtp_tls: "starttls".into(),
            ..Default::default()
        }),
    }
}

fn initial(profile: Profile) -> Snapshot {
    Snapshot {
        revision: 1,
        profiles: [(profile.identity(), profile)].into_iter().collect(),
    }
}

#[test]
fn receive_only_profiles_skip_only_the_outgoing_server() {
    let mut mailbox = profile("inbox@example.test", "Inbox");
    mailbox.server = Some(ServerConfig {
        imap_host: "imap.example.test".into(),
        imap_port: 993,
        receive_only: true,
        ..Default::default()
    });
    assert!(mailbox.validate());
    assert!(mailbox.disconnected_account().server_config.receive_only);
    mailbox.server.as_mut().unwrap().receive_only = false;
    assert!(!mailbox.validate());
    mailbox.server.as_mut().unwrap().receive_only = true;
    mailbox.server.as_mut().unwrap().imap_port = 0;
    assert!(!mailbox.validate());
}

#[test]
fn webdav_local_profile_edit_preserves_other_fields_and_refuses_a_same_field_conflict() {
    let db = Database::open_in_memory().unwrap();
    let before = profile("fixture@example.test", "Original");
    let account = before.disconnected_account();
    db.insert_account(&account).unwrap();
    let mut config = db.get_settings().unwrap();
    config
        .account_organization
        .insert(account.id.clone(), before.organization.clone());
    db.save_settings(&config).unwrap();
    let fields = |alias: &str, group: &str| AccountProfileFields {
        display_name: before.display_name.clone(),
        signature: before.signature.clone(),
        organization: AccountOrganization {
            alias: alias.into(),
            group: group.into(),
        },
    };
    let mut cloud = before.clone();
    cloud.signature = "Latest signature".into();
    cloud.organization.alias = "Latest alias".into();
    let mut next = stored(initial(cloud), Default::default());
    db.apply_account_sync(&db.account_sync_local().unwrap(), &mut next)
        .unwrap();

    db.edit_account_profile(
        &account.id,
        fields("Original", "Example"),
        fields("Original", "Projects"),
    )
    .unwrap();
    let saved = db.account_sync_local().unwrap();
    let saved = &saved[&before.identity()].profile;
    assert_eq!(saved.signature, "Latest signature");
    assert_eq!(saved.organization.alias, "Latest alias");
    assert_eq!(saved.organization.group, "Projects");
    assert!(db
        .edit_account_profile(
            &account.id,
            fields("Original", "Projects"),
            fields("Conflicting alias", "Wrong group")
        )
        .is_err());
    let after = db.account_sync_local().unwrap();
    assert_eq!(
        after[&before.identity()].profile.organization,
        saved.organization
    );
}

fn secret() -> Secret {
    Secret {
        password: Zeroizing::new("fixture-app-password".into()),
        key: Zeroizing::new([9; 32]),
    }
}

fn stored(remote: Snapshot, local: Profiles) -> Stored {
    Stored {
        connection: Connection {
            url: "https://dav.example.test/waft/".into(),
            username: "fixture".into(),
            vault_id: "fixture".into(),
            verified_writes: true,
            certificate: None,
        },
        salt: [7; 16],
        remote,
        local,
        last_synced_at: 1,
    }
}

#[test]
fn webdav_ciphertext_authenticates_format_passphrase_and_every_byte() {
    let source = profile("fixture@example.test", "Private fixture alias");
    let snapshot = initial(source);
    let salt = [3; 16];
    let key = crypto::derive("synthetic-passphrase-one", &salt).unwrap();
    let wrong = crypto::derive("synthetic-passphrase-two", &salt).unwrap();
    let blob = crypto::seal(&snapshot, &key, &salt).unwrap();
    assert!(crypto::open(&blob, &key, &salt).unwrap() == snapshot);
    assert!(crypto::open(&blob, &wrong, &salt).is_err());
    assert_ne!(blob, crypto::seal(&snapshot, &key, &salt).unwrap());
    for content in [
        b"fixture@example.test".as_slice(),
        b"Private fixture alias",
        b"Regards, Fixture",
    ] {
        assert!(!blob.windows(content.len()).any(|part| part == content));
    }
    for index in 0..blob.len() {
        let mut modified = blob.clone();
        modified[index] ^= 1;
        assert!(
            crypto::open(&modified, &key, &salt).is_err(),
            "byte {index}"
        );
    }
    assert!(crypto::salt(&blob[..30]).is_err());
    assert!(crypto::salt(&vec![0; crypto::MAX_FILE + 1]).is_err());
}

#[test]
fn webdav_applies_profile_without_touching_live_servers_or_losing_existing_mail() {
    let db = Database::open_in_memory().unwrap();
    let profile = profile("fixture@example.test", "Local");
    let identity = profile.identity();
    let mut account = profile.disconnected_account();
    account.needs_reauth = false;
    account.last_synced_at = Some(5);
    db.insert_account(&account).unwrap();
    db.ensure_default_folders(&account.id).unwrap();
    let folder = db
        .upsert_folder(&account.id, "Existing folder", "Existing", "label", None, 7)
        .unwrap();
    let mut cloud = profile.clone();
    cloud.organization.alias = "Cloud project".into();
    cloud.server.as_mut().unwrap().smtp_host = "new.example.test".into();
    let mut state = stored(initial(cloud), Profiles::new());
    assert!(db
        .apply_account_sync(&db.account_sync_local().unwrap(), &mut state)
        .unwrap());
    let refreshed = db.get_account(&account.id).unwrap().unwrap();
    assert_eq!(refreshed.server_config, account.server_config);
    assert_eq!(refreshed.last_synced_at, Some(5));
    assert!(!refreshed.needs_reauth);
    assert!(db
        .list_folders(Some(&account.id))
        .unwrap()
        .iter()
        .any(|item| item.id == folder));
    assert_eq!(
        db.get_settings().unwrap().account_organization[&account.id].alias,
        "Cloud project"
    );

    let disjoint_settings = crate::models::AppSettings {
        confirm_before_trash: true,
        ..Default::default()
    };
    let saved = db
        .save_settings_with_organization_patch(disjoint_settings, BTreeMap::new())
        .unwrap();
    assert!(saved.confirm_before_trash);
    assert_eq!(
        saved.account_organization[&account.id].alias,
        "Cloud project"
    );
    let local = db.account_sync_local().unwrap();
    assert!(!plan::build(
        Some(&state),
        &local,
        &state.remote.profiles,
        &Choices::new()
    )
    .unresolved());
    db.update_account_profile(&account.id, "Changed on this device", &account.color, "")
        .unwrap();
    let later = db.account_sync_local().unwrap();
    let plan = plan::build(
        Some(&state),
        &later,
        &state.remote.profiles,
        &Choices::new(),
    );
    assert_eq!(
        plan.profiles[&identity].server,
        state.remote.profiles[&identity].server
    );
    assert!(db.apply_account_sync(&local, &mut state).is_err());
    assert_eq!(
        db.get_account(&account.id).unwrap().unwrap().display_name,
        "Changed on this device"
    );
}

#[test]
fn webdav_rejects_rollback_and_does_not_remove_remote_deleted_accounts_locally() {
    let db = Database::open_in_memory().unwrap();
    let profile = profile("fixture@example.test", "Example");
    let mut state = stored(initial(profile.clone()), Profiles::new());
    assert!(db.apply_account_sync(&Local::new(), &mut state).unwrap());
    let local = db.account_sync_local().unwrap();
    let id = &local[&profile.identity()].id;
    assert!(db.get_account(id).unwrap().unwrap().needs_reauth);
    assert!(!db.can_sync_in_background(id).unwrap());
    assert!(crate::credentials::load_secret(id).is_err());
    assert_eq!(db.list_folders(Some(id)).unwrap().len(), 8);
    let empty = Profiles::new();
    let plan = plan::build(Some(&state), &local, &empty, &Choices::new());
    assert_eq!(plan.items.len(), 1);
    assert!(plan.items[0].action == plan::Action::StopSharing && plan.profiles.is_empty());
    let mut removed = stored(
        Snapshot {
            revision: 2,
            profiles: empty,
        },
        Profiles::new(),
    );
    assert!(!db.apply_account_sync(&local, &mut removed).unwrap());
    assert!(db.get_account(id).unwrap().is_some());
    assert!(plan::build(
        Some(&removed),
        &local,
        &removed.remote.profiles,
        &Choices::new()
    )
    .profiles
    .is_empty());

    let old = RemoteFile {
        etag: Some("\"old\"".into()),
        blob: crypto::seal(&state.remote, &secret().key, &state.salt).unwrap(),
    };
    assert!(read_snapshot(Some(&old), &secret(), &state.salt, Some(&removed)).is_err());
    assert!(read_snapshot(None, &secret(), &state.salt, Some(&state)).is_err());
}

#[test]
fn webdav_restores_public_legacy_gmail_registration_for_fresh_authorization() {
    let db = Database::open_in_memory().unwrap();
    let registration = "123456-fixture.apps.googleusercontent.com";
    let mut gmail = profile("mailbox@gmail.example.test", "Legacy");
    gmail.provider = ProviderKind::Gmail;
    gmail.auth_method = AuthMethod::Oauth;
    gmail.server = None;
    gmail.gmail_client_id = Some(registration.into());
    let source = gmail.disconnected_account();
    assert_eq!(
        Profile::from_account(&source, gmail.organization.clone())
            .unwrap()
            .gmail_client_id,
        gmail.gmail_client_id
    );
    let snapshot = initial(gmail);
    snapshot.validate().unwrap();
    let mut state = stored(snapshot, Profiles::new());
    assert!(db.apply_account_sync(&Local::new(), &mut state).unwrap());
    let imported = db.list_accounts().unwrap().remove(0);
    assert_eq!(
        imported.server_config.oauth_client_id.as_deref(),
        Some(registration)
    );
    assert!(imported.needs_reauth);
    assert!(crate::credentials::load_secret(&imported.id).is_err());
}

#[test]
fn webdav_rejects_embedded_credentials_insecure_urls_and_invalid_profiles() {
    for address in [
        "http://dav.example.test/waft",
        "https://me:secret@dav.example.test/",
        "https://dav.example.test/?secret=one",
        "https://dav.example.test/#secret",
    ] {
        assert!(dav::endpoint(address).is_err(), "{address}");
    }
    assert_eq!(
        dav::endpoint(" https://dav.example.test/My%20Mail ")
            .unwrap()
            .path(),
        "/My%20Mail/"
    );
    let mut profile = profile("fixture@example.test", "Example");
    profile.server.as_mut().unwrap().oauth_client_id = Some("must not cross device".into());
    assert!(initial(profile).validate().is_err());
}

#[test]
#[ignore = "requires an unlocked native credential store"]
fn webdav_native_vault_round_trips_credentials() {
    let connection = stored(Snapshot::default(), Profiles::new()).connection;
    let connection = Connection {
        vault_id: format!("qa-{}", Uuid::new_v4()),
        ..connection
    };
    secret()
        .save(&connection)
        .expect("save synthetic WebDAV credential");
    let blob = Secret::load(&connection);
    delete_webdav_secret(&connection.vault_id).expect("delete synthetic credential");
    let restored = blob.expect("read credential from a fresh entry");
    assert_eq!(*restored.key, *secret().key);
    assert_eq!(*restored.password, *secret().password);
    assert!(Secret::load(&connection).is_err());
}

#[tokio::test]
async fn webdav_two_devices_merge_restore_and_refuse_stale_or_unconditional_writes() {
    two_devices_merge_and_restore(false).await;
}

#[tokio::test]
async fn webdav_nutstore_etags_support_two_devices_without_lost_updates() {
    two_devices_merge_and_restore(true).await;
}

async fn two_devices_merge_and_restore(nutstore: bool) {
    let (url, fixture, task) = server_file("waftmail-accounts.v1.enc").await;
    let dav = if nutstore {
        fixture.lock().unwrap().nutstore = true;
        Dav::nutstore_fixture(url.clone(), Dav::new)
    } else {
        Dav::new(url.clone()).unwrap()
    };
    dav.check_folder("fixture", &secret().password)
        .await
        .unwrap();
    assert!(dav.read("fixture", "bad-password").await.is_err());

    let a = Database::open_in_memory().unwrap();
    let b = Database::open_in_memory().unwrap();
    let profile = profile("fixture@example.test", "Office");
    let identity = profile.identity();
    let account_a = profile.disconnected_account();
    a.insert_account(&account_a).unwrap();
    let mut prepared = prepare(&dav, &a, &url).await;
    assert!(prepared.remote.is_none());
    let upload = plan::build(
        None,
        &prepared.local,
        &prepared.snapshot.profiles,
        &Choices::new(),
    );
    assert!(upload.items[0].action == plan::Action::Upload);
    assert!(
        fixture.lock().unwrap().blob.is_none(),
        "preview must not write"
    );
    assert!(apply(&a, &dav, &prepared, upload.profiles)
        .await
        .unwrap()
        .is_some());
    assert!(fixture.lock().unwrap().blob.is_some());
    assert!(!dav
        .write("fixture", &secret().password, None, vec![0])
        .await
        .unwrap());
    assert!(fixture.lock().unwrap().uploads.is_empty());

    prepared = prepare(&dav, &b, &url).await;
    let restore = plan::build(
        None,
        &prepared.local,
        &prepared.snapshot.profiles,
        &Choices::new(),
    );
    assert!(restore.items[0].action == plan::Action::Import);
    assert!(apply(&b, &dav, &prepared, restore.profiles)
        .await
        .unwrap()
        .unwrap());
    let account_b = b.list_accounts().unwrap().remove(0);
    assert_ne!(account_b.id, account_a.id);
    assert!(account_b.needs_reauth);

    let second_account = Profile {
        email: "other@example.test".into(),
        server: Some(ServerConfig {
            pop3: Some(Pop3Config {
                host: "pop.example.test".into(),
                port: 995,
                security: crate::models::Pop3Security::Tls,
            }),
            ..profile.server.clone().unwrap()
        }),
        ..profile.clone()
    };
    a.insert_account(&second_account.disconnected_account())
        .unwrap();
    b.update_account_profile(&account_b.id, "From new device", &account_b.color, "")
        .unwrap();
    let b_prepared = prepare(&dav, &b, &url).await;
    let b_prev = b.account_sync_state().unwrap().unwrap();
    let b_plan = plan::build(
        Some(&b_prev),
        &b_prepared.local,
        &b_prepared.snapshot.profiles,
        &Choices::new(),
    );
    let a_prepared = prepare(&dav, &a, &url).await;
    let a_prev = a.account_sync_state().unwrap().unwrap();
    let a_plan = plan::build(
        Some(&a_prev),
        &a_prepared.local,
        &a_prepared.snapshot.profiles,
        &Choices::new(),
    );
    assert!(apply(&a, &dav, &a_prepared, a_plan.profiles)
        .await
        .unwrap()
        .is_some());
    assert!(apply(&b, &dav, &b_prepared, b_plan.profiles)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        b.account_sync_state().unwrap().unwrap().remote.revision,
        b_prev.remote.revision
    );

    let b_prepared = prepare(&dav, &b, &url).await;
    let b_plan = plan::build(
        Some(&b_prev),
        &b_prepared.local,
        &b_prepared.snapshot.profiles,
        &Choices::new(),
    );
    assert!(!b_plan.unresolved());
    assert_eq!(b_plan.profiles.len(), 2);
    assert!(apply(&b, &dav, &b_prepared, b_plan.profiles)
        .await
        .unwrap()
        .unwrap());
    assert_eq!(b.list_accounts().unwrap().len(), 2);

    a.update_account_profile(&account_a.id, "A different edit", &account_a.color, "")
        .unwrap();
    let a_prepared = prepare(&dav, &a, &url).await;
    let a_prev = a.account_sync_state().unwrap().unwrap();
    let conflict = plan::build(
        Some(&a_prev),
        &a_prepared.local,
        &a_prepared.snapshot.profiles,
        &Choices::new(),
    );
    assert!(conflict.unresolved());
    assert_eq!(conflict.items[0].email, profile.email);
    let choices = [(identity.clone(), plan::Choice::Cloud)]
        .into_iter()
        .collect();
    let resolved = plan::build(
        Some(&a_prev),
        &a_prepared.local,
        &a_prepared.snapshot.profiles,
        &choices,
    );
    assert!(!resolved.unresolved());
    assert_eq!(resolved.profiles[&identity].display_name, "From new device");
    let same_blob = fixture.lock().unwrap().blob.clone();
    assert!(apply(&a, &dav, &a_prepared, resolved.profiles)
        .await
        .unwrap()
        .unwrap());
    assert_eq!(
        fixture.lock().unwrap().blob,
        same_blob,
        "accepting remote-only data needs no PUT"
    );
    assert_eq!(
        a.get_account(&account_a.id).unwrap().unwrap().display_name,
        "From new device"
    );

    a.update_account_profile(
        &account_a.id,
        "Applied before disconnect",
        &account_a.color,
        "",
    )
    .unwrap();
    let a_prepared = prepare(&dav, &a, &url).await;
    let a_prev = a.account_sync_state().unwrap().unwrap();
    let pending = plan::build(
        Some(&a_prev),
        &a_prepared.local,
        &a_prepared.snapshot.profiles,
        &Choices::new(),
    );
    fixture.lock().unwrap().lose_next_ack = true;
    let result = apply(&a, &dav, &a_prepared, pending.profiles).await;
    assert!(!matches!(result, Ok(Some(_))));
    assert_eq!(
        a.account_sync_state().unwrap().unwrap().remote.revision,
        a_prev.remote.revision
    );
    let received = prepare(&dav, &a, &url).await;
    let retry = plan::build(
        Some(&a_prev),
        &received.local,
        &received.snapshot.profiles,
        &Choices::new(),
    );
    assert!(!retry.unresolved());
    let after_lost_ack = fixture.lock().unwrap().etag;
    assert!(!apply(&a, &dav, &received, retry.profiles)
        .await
        .unwrap()
        .unwrap());
    assert_eq!(
        fixture.lock().unwrap().etag,
        after_lost_ack,
        "an acknowledged retry needs no second write"
    );

    fixture.lock().unwrap().weak_etag = true;
    let weak = dav
        .read("fixture", &secret().password)
        .await
        .unwrap()
        .unwrap();
    assert!(weak.etag.is_none());
    assert!(read_snapshot(Some(&weak), &secret(), &[7; 16], None).is_err());
    task.abort();
}

#[tokio::test]
async fn webdav_connection_probe_verifies_conditions_and_removes_its_test_file() {
    let (url, fixture, server) = server_file("probe-only").await;
    let dav = Dav::new(url).unwrap();
    let password = &secret().password;
    fixture.lock().unwrap().bare_etag = true;
    dav.check_writes("fixture", password).await.unwrap();
    assert!(fixture.lock().unwrap().blob.is_none());
    fixture.lock().unwrap().ignore_conditions = true;
    assert!(dav.check_writes("fixture", password).await.is_err());
    assert!(fixture.lock().unwrap().blob.is_none());
    server.abort();
}

/// #113: a NAS or the proxy before it that refuses a write is reported with the step and the
/// status, and a condition that isn't kept with which one.
#[tokio::test]
async fn webdav_write_errors_name_the_step_and_what_the_server_answered() {
    let (url, fixture, server) = server_file("probe-only").await;
    let dav = Dav::new(url.clone()).unwrap();
    let password = &secret().password;
    let check = || async { dav.check_writes("fixture", password).await.unwrap_err() };

    fixture.lock().unwrap().refuse_put = Some((0, "405 Method Not Allowed"));
    assert_eq!(check().await, "无法保存 WebDAV 同步文件（新建测试文件时服务器返回 405）");
    // The first two (creating, and creating over it) pass; the update is refused.
    fixture.lock().unwrap().refuse_put = Some((2, "502 Bad Gateway"));
    assert_eq!(check().await, "无法保存 WebDAV 同步文件（更新测试文件时服务器返回 502）");
    assert!(fixture.lock().unwrap().blob.is_none(), "the test file is removed");
    fixture.lock().unwrap().refuse_put = None;

    fixture.lock().unwrap().weak_etag = true;
    assert_eq!(check().await, "WebDAV 服务器不支持安全的条件写入（服务器没有提供强 ETag）");
    {
        let mut fixture = fixture.lock().unwrap();
        fixture.weak_etag = false;
        fixture.blob = None;
        fixture.ignore_conditions = true;
    }
    assert_eq!(check().await, "WebDAV 服务器不支持安全的条件写入（新建时覆盖了已有文件）");

    // The two-step creation (Nutstore's) names its own steps.
    let nutstore = Dav::nutstore_fixture(url, Dav::new);
    {
        let mut fixture = fixture.lock().unwrap();
        fixture.ignore_conditions = false;
        fixture.nutstore = true;
        fixture.refuse_put = Some((0, "507 Insufficient Storage"));
    }
    assert_eq!(
        nutstore.check_writes("fixture", password).await.unwrap_err(),
        "无法保存 WebDAV 同步文件（上传临时文件时服务器返回 507）"
    );
    server.abort();
}

/// #113 follow-up: Apache-based WebDAV (Synology DSM) answers a weak ETag for a second after
/// a write. The probe waits that second out and succeeds instead of reporting that the server
/// offers no strong ETag.
#[tokio::test]
async fn webdav_probe_waits_out_the_second_apache_answers_a_weak_etag() {
    let (url, fixture, server) = server_file("probe-only").await;
    fixture.lock().unwrap().weak_after_write = true;
    let dav = Dav::new(url).unwrap();
    let password = &secret().password;

    dav.check_writes("fixture", password).await.unwrap();
    assert!(fixture.lock().unwrap().blob.is_none(), "the test file is removed");

    // A server that only ever answers a weak ETag still fails the probe with that reason.
    {
        let mut fixture = fixture.lock().unwrap();
        fixture.weak_after_write = false;
        fixture.weak_etag = true;
    }
    assert_eq!(
        dav.check_writes("fixture", password).await.unwrap_err(),
        "WebDAV 服务器不支持安全的条件写入（服务器没有提供强 ETag）"
    );
    server.abort();
}

/// The same one-second window while reading a file another device has just written: the read
/// waits it out so the sync gets the strong ETag it needs for `If-Match`.
#[tokio::test]
async fn webdav_read_waits_out_the_second_apache_answers_a_weak_etag() {
    let (url, fixture, server) = server_file("waftmail-accounts.v1.enc").await;
    {
        let mut fixture = fixture.lock().unwrap();
        fixture.blob = Some(vec![7, 8, 9]);
        fixture.weak_reads_left = 1;
    }
    let dav = Dav::new(url).unwrap();
    let file = dav
        .read("fixture", &secret().password)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(file.blob, vec![7, 8, 9]);
    assert_eq!(file.etag.as_deref(), Some("\"0\""));
    server.abort();
}

#[tokio::test]
async fn webdav_nutstore_connection_probe_checks_create_and_update_conditions() {
    let (url, fixture, server) = server_file("probe-only").await;
    fixture.lock().unwrap().nutstore = true;
    let dav = Dav::nutstore_fixture(url, Dav::new);
    let password = &secret().password;

    dav.check_writes("fixture", password).await.unwrap();
    assert!(fixture.lock().unwrap().blob.is_none());
    assert!(fixture.lock().unwrap().uploads.is_empty());

    fixture.lock().unwrap().ignore_overwrite = true;
    assert!(dav.check_writes("fixture", password).await.is_err());
    assert!(fixture.lock().unwrap().blob.is_none());
    assert!(fixture.lock().unwrap().uploads.is_empty());

    {
        let mut fixture = fixture.lock().unwrap();
        fixture.ignore_overwrite = false;
        fixture.ignore_conditions = true;
    }
    assert!(dav.check_writes("fixture", password).await.is_err());
    assert!(fixture.lock().unwrap().blob.is_none());
    assert!(fixture.lock().unwrap().uploads.is_empty());
    server.abort();
}

/// The same WebDAV fixture behind HTTPS with a certificate the "NAS" made itself.
async fn server_file_tls(
    filename: &'static str,
    certificate: &'static [u8],
    key: &'static [u8],
) -> (reqwest::Url, Arc<Mutex<Fixture>>, JoinHandle<()>) {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(certificate.to_vec())],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())),
    )
    .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://{}/files/", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    let fixture = Arc::new(Mutex::new(Fixture::default()));
    let peer = fixture.clone();
    let task = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let peer = peer.clone();
            tokio::spawn(async move {
                if let Ok(stream) = acceptor.accept(stream).await {
                    respond(stream, peer, filename).await;
                }
            });
        }
    });
    (url, fixture, task)
}

#[tokio::test]
async fn webdav_on_a_home_device_with_a_self_made_certificate_needs_trust_once() {
    let (url, fixture, server) = server_file_tls("probe-only", trust::fixtures::NAS_CERT, trust::fixtures::NAS_KEY).await;
    let password = &secret().password;

    // Before the person trusts it, the device is identified as needing trust, not as offline.
    let untrusted = Dav::new(url.clone()).unwrap();
    assert_eq!(untrusted.check_folder("fixture", password).await.err().as_deref(), Some(trust::UNTRUSTED));

    // The window shows this certificate; nothing but the TLS handshake reaches the device.
    let info = serde_json::to_value(trust::inspect(&url).await.unwrap()).unwrap();
    let nas = trust::fingerprint(trust::fixtures::NAS_CERT);
    assert_eq!(info["fingerprint"], nas.as_str());
    assert_eq!(info["name"], "DiskStation");
    assert!(info["expires"].as_i64().unwrap() > 0);

    // Trusted: the full set of conditional writes works over the pinned connection.
    let trusted = Dav::new(url.clone()).unwrap().pinned(Some(&nas)).unwrap();
    trusted.check_folder("fixture", password).await.unwrap();
    fixture.lock().unwrap().bare_etag = true;
    trusted.check_writes("fixture", password).await.unwrap();
    assert!(fixture.lock().unwrap().blob.is_none(), "the write check removes its own file");

    // Only that certificate: a device presenting another one is refused.
    let other = trust::fingerprint(trust::fixtures::OTHER_CERT);
    let wrong = Dav::new(url).unwrap().pinned(Some(&other)).unwrap();
    assert_eq!(wrong.check_folder("fixture", password).await.err().as_deref(), Some(trust::CHANGED));
    assert!(Dav::new(reqwest::Url::parse("https://127.0.0.1/").unwrap())
        .unwrap()
        .pinned(Some("not-a-fingerprint"))
        .is_err());
    server.abort();
}

#[tokio::test]
async fn webdav_stops_when_the_trusted_device_changes_its_certificate() {
    let (url, _fixture, server) = server_file_tls("probe-only", trust::fixtures::OTHER_CERT, trust::fixtures::OTHER_KEY).await;
    let password = &secret().password;
    let nas = trust::fingerprint(trust::fixtures::NAS_CERT);
    let dav = Dav::new(url.clone()).unwrap().pinned(Some(&nas)).unwrap();
    assert_eq!(dav.check_folder("fixture", password).await.err().as_deref(), Some(trust::CHANGED));
    let other = trust::fingerprint(trust::fixtures::OTHER_CERT);
    Dav::new(url).unwrap().pinned(Some(&other)).unwrap().check_folder("fixture", password).await.unwrap();
    server.abort();
}

#[test]
fn a_trusted_certificate_is_kept_with_the_connection_and_old_connections_still_load() {
    let mut connection = stored(Snapshot::default(), Profiles::new()).connection;
    let saved = serde_json::to_value(&connection).unwrap();
    assert!(saved.get("certificate").is_none(), "nothing extra is written for ordinary services");
    let old: Connection = serde_json::from_value(saved).unwrap();
    assert!(old.certificate.is_none());
    connection.certificate = Some(trust::fingerprint(trust::fixtures::NAS_CERT));
    let saved = serde_json::to_string(&connection).unwrap();
    let loaded: Connection = serde_json::from_str(&saved).unwrap();
    assert_eq!(loaded.certificate, connection.certificate);
}

async fn prepare(dav: &Dav, db: &Database, url: &reqwest::Url) -> Prepared {
    let mut connection = stored(Snapshot::default(), Profiles::new()).connection;
    connection.url = url.to_string();
    let secret = secret();
    let remote = dav
        .read(&connection.username, &secret.password)
        .await
        .unwrap();
    let salt = [7; 16];
    let previous = db.account_sync_state().unwrap();
    let snapshot = read_snapshot(remote.as_ref(), &secret, &salt, previous.as_ref()).unwrap();
    Prepared {
        token: Uuid::new_v4().to_string(),
        created: Instant::now(),
        connection,
        secret,
        salt,
        remote,
        snapshot,
        local: db.account_sync_local().unwrap(),
    }
}

#[derive(Default)]
pub(super) struct Fixture {
    /// Answers every PUT with this status, once this many have been let through.
    refuse_put: Option<(usize, &'static str)>,
    pub(super) blob: Option<Vec<u8>>,
    pub(super) uploads: BTreeMap<String, Vec<u8>>,
    etag: u64,
    pub(super) lose_next_ack: bool,
    pub(super) drop_next_write: bool,
    pub(super) drop_next_read: bool,
    weak_etag: bool,
    /// Like Apache's one-second window (#113): the next read after a write answers a weak
    /// ETag, later reads the strong one.
    weak_after_write: bool,
    weak_reads_left: usize,
    pub(super) bare_etag: bool,
    pub(super) nutstore: bool,
    ignore_conditions: bool,
    ignore_overwrite: bool,
}

pub(super) async fn server_file(
    filename: &'static str,
) -> (reqwest::Url, Arc<Mutex<Fixture>>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/files/", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    let fixture = Arc::new(Mutex::new(Fixture::default()));
    let peer = fixture.clone();
    let task = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(respond(stream, peer.clone(), filename));
        }
    });
    (url, fixture, task)
}

async fn respond<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    fixture: Arc<Mutex<Fixture>>,
    filename: &str,
) {
    let mut reader = BufReader::new(&mut stream);
    let mut request = String::new();
    reader.read_line(&mut request).await.unwrap();
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        if line.trim().is_empty() {
            break;
        }
        let (key, value) = line.split_once(':').unwrap();
        headers.insert(key.to_ascii_lowercase(), value.trim().to_owned());
    }
    let size = headers
        .get("content-length")
        .map_or(0, |value| value.parse().unwrap());
    let mut body = vec![0; size];
    reader.read_exact(&mut body).await.unwrap();
    let expected_auth = format!("Basic {}", STANDARD.encode("fixture:fixture-app-password"));
    let route = request.split_ascii_whitespace().nth(1).unwrap();
    let probe = |path: &str| {
        filename == "probe-only"
            && path
                .strip_prefix("/files/waftmail-check-")
                .and_then(|tail| tail.strip_suffix(".enc"))
                .is_some_and(|id| Uuid::parse_str(id).is_ok())
    };
    let is_target = |path: &str| probe(path) || path == format!("/files/{filename}");
    let upload = route
        .strip_prefix("/files/waftmail-upload-")
        .and_then(|tail| tail.strip_suffix(".enc"))
        .is_some_and(|id| Uuid::parse_str(id).is_ok());
    let move_upload = upload && request.starts_with("MOVE ");
    let (status, etag, reply) = {
        let mut fixture = fixture.lock().unwrap();
        let etag = if fixture.bare_etag || fixture.nutstore {
            format!("nutstore_{}", fixture.etag)
        } else {
            format!("\"{}\"", fixture.etag)
        };
        if headers.get("authorization") != Some(&expected_auth) {
            ("401 Unauthorized", String::new(), vec![])
        } else if request.starts_with("PROPFIND /files/ ") {
            assert_eq!(&headers["depth"], "0");
            ("207 Multi-Status", String::new(), vec![])
        } else if request.starts_with("GET ") && is_target(route) {
            if std::mem::take(&mut fixture.drop_next_read) {
                return;
            }
            match fixture.blob.as_ref().cloned() {
                Some(bytes) => {
                    let weak_once = std::mem::take(&mut fixture.weak_reads_left) > 0;
                    let tag = if fixture.weak_etag || weak_once {
                        format!("W/{etag}")
                    } else {
                        etag
                    };
                    ("200 OK", format!("ETag: {tag}\r\n"), bytes)
                }
                None => ("404 Not Found", String::new(), vec![]),
            }
        } else if request.starts_with("PUT ") && matches!(fixture.refuse_put, Some((0, _))) {
            (fixture.refuse_put.unwrap().1, String::new(), vec![])
        } else if upload && request.starts_with("PUT ") {
            assert!(fixture.nutstore);
            assert!(fixture.uploads.insert(route.to_owned(), body).is_none());
            ("201 Created", String::new(), vec![])
        } else if move_upload || (request.starts_with("PUT ") && is_target(route)) {
            let allowed = if move_upload {
                let origin = format!("http://{}", headers["host"]);
                assert!(is_target(headers["destination"].strip_prefix(&origin).unwrap()));
                assert_eq!(headers["overwrite"], "F");
                assert!(fixture.uploads.contains_key(route));
                fixture.blob.is_none() || fixture.ignore_overwrite
            } else if let Some(tag) = headers.get("if-match") {
                fixture.ignore_conditions || (fixture.blob.is_some() && tag == &etag)
            } else {
                assert_eq!(headers.get("if-none-match").map(String::as_str), Some("*"));
                fixture.ignore_conditions || fixture.nutstore || fixture.blob.is_none()
            };
            if let Some((left, _)) = fixture.refuse_put.as_mut() {
                *left -= 1;
            }
            if allowed {
                if std::mem::take(&mut fixture.drop_next_write) {
                    return;
                }
                fixture.etag += 1;
                fixture.blob = Some(if move_upload {
                    fixture.uploads.remove(route).unwrap()
                } else {
                    body
                });
                if fixture.weak_after_write {
                    fixture.weak_reads_left = 1;
                }
                if std::mem::take(&mut fixture.lose_next_ack) {
                    return;
                }
                ("201 Created", String::new(), vec![])
            } else if move_upload && filename != "probe-only" {
                ("409 Conflict", String::new(), vec![])
            } else {
                ("412 Precondition Failed", String::new(), vec![])
            }
        } else if upload && request.starts_with("DELETE ") {
            fixture.uploads.remove(route);
            ("204 No Content", String::new(), vec![])
        } else if probe(route) && request.starts_with("DELETE ") {
            fixture.blob = None;
            ("204 No Content", String::new(), vec![])
        } else {
            panic!("unexpected fixture request: {request}");
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\n{etag}Content-Length: {}\r\nConnection: close\r\n\r\n",
        reply.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(&reply).await.unwrap();
}
