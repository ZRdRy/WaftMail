//! WebDAV account sync end to end through `Core`, against a WebDAV folder on 127.0.0.1
//! (tests/support/mock_webdav.rs) served as a NAS at home serves it: HTTPS with a certificate
//! the device made for itself, which the person trusts once (信任并连接).
//!
//! Two (or three) data directories play two computers sharing one folder: the first uploads
//! its mailboxes, the second, empty, downloads them; edits travel both ways; a conflict is
//! shown and decided either way; a wrong WebDAV password, a wrong 同步密码 and server errors in
//! the middle of a sync leave both sides as they were and are retried; nothing is ever
//! duplicated; the automatic sync picks up a change by itself; the mail credential backup
//! seals a password the other computer can see with its recovery key. Throughout, the WebDAV
//! password, the 同步密码 and the mail password never reach a log line, an event, a message,
//! a file of the data directory, or the server in a readable form.
//!
//! Nothing leaves the machine: the server listens on 127.0.0.1 and credentials are kept in
//! memory (`CredentialStore::Memory`). 坚果云's create-by-MOVE needs the host name
//! `dav.jianguoyun.com`, so it is tested by the desktop's own tests compiled into core
//! (`account_sync::tests::webdav_nutstore_*`).

#[path = "support/mock_webdav.rs"]
mod mock_webdav;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures::executor::block_on;
use mock_webdav::{Fault, MockWebDav};
use waftmail_core::webdav::{
    WebDavAction, WebDavChoice, WebDavCredentialOutcome, WebDavPreview, WebDavSetup, ACCOUNT_SYNC_CHANGED,
    MAIL_CREDENTIAL_SYNC_CHANGED,
};
use waftmail_core::{Core, CredentialStore, MailEvent, MailboxProfile, Subscription};

const DAV_USER: &str = "waft-nas-user";
const DAV_PASSWORD: &str = "nas-app-password-7Qx";
const PASSPHRASE: &str = "correct horse battery staple";
const MAIL_PASSWORD: &str = "lumen-mail-password-K2v";
const WORK: &str = "customImap/password/alex@lumen.example";
const PERSONAL: &str = "gmail/oauth/alex.chen@example.test";
const WAIT: Duration = Duration::from_secs(40);

// ---- What the process logs, for the leak checks ----------------------------------------------

/// Every `log` record and `tracing` event of the process, at every level.
fn captured() -> &'static Mutex<String> {
    static LINES: OnceLock<Mutex<String>> = OnceLock::new();
    LINES.get_or_init(|| {
        struct Logger;
        impl log::Log for Logger {
            fn enabled(&self, _: &log::Metadata) -> bool {
                true
            }
            fn log(&self, record: &log::Record) {
                let line = format!("{} {}: {}\n", record.level(), record.target(), record.args());
                captured().lock().unwrap().push_str(&line);
            }
            fn flush(&self) {}
        }
        log::set_boxed_logger(Box::new(Logger)).unwrap();
        log::set_max_level(log::LevelFilter::Trace);

        struct Recorder;
        struct Fields(String);
        impl tracing::field::Visit for Fields {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.push_str(&format!(" {}={value:?}", field.name()));
            }
        }
        impl tracing::Subscriber for Recorder {
            fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
                true
            }
            fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
                let mut fields = Fields(String::new());
                span.record(&mut fields);
                captured().lock().unwrap().push_str(&format!("span {}{}\n", span.metadata().name(), fields.0));
                tracing::span::Id::from_u64(1)
            }
            fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
                let mut fields = Fields(String::new());
                values.record(&mut fields);
                captured().lock().unwrap().push_str(&format!("record{}\n", fields.0));
            }
            fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
            fn event(&self, event: &tracing::Event<'_>) {
                let mut fields = Fields(String::new());
                event.record(&mut fields);
                captured().lock().unwrap().push_str(&format!("{} {}:{}\n", event.metadata().level(), event.metadata().target(), fields.0));
            }
            fn enter(&self, _: &tracing::span::Id) {}
            fn exit(&self, _: &tracing::span::Id) {}
        }
        tracing::subscriber::set_global_default(Recorder).unwrap();
        Mutex::new(String::new())
    })
}

// ---- Two computers --------------------------------------------------------------------------

struct Device {
    core: Core,
    dir: PathBuf,
    events: Arc<Mutex<Vec<(String, serde_json::Value)>>>,
    _subscription: Subscription,
}

fn device(name: &str, seeded: bool, background: bool) -> Device {
    captured();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("webdav-e2e-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let core = Core::open(&dir).unwrap();
    if seeded {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (fixture, mail) = waftmail_core::sample::fixture_paths(&root);
        waftmail_core::sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
    }
    assert!(!core.account_sync_started());
    core.start_account_sync(CredentialStore::Memory, background).unwrap();
    assert!(core.account_sync_started());
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    let subscription = core.subscribe(move |event| {
        if let MailEvent::Other { name, payload } = event {
            seen.lock().unwrap().push((name.clone(), payload.clone()));
        }
    });
    Device { core, dir, events, _subscription: subscription }
}

impl Device {
    fn setup(&self, server: &MockWebDav, password: &str, passphrase: &str, certificate: Option<&str>) -> WebDavSetup {
        WebDavSetup {
            url: server.url.clone(),
            username: DAV_USER.into(),
            password: password.into(),
            passphrase: passphrase.into(),
            certificate: certificate.map(str::to_owned),
        }
    }

    /// 连接并预览 as the person does it: the device's own certificate is refused, shown, trusted.
    fn preview(&self, server: &MockWebDav, passphrase: &str) -> WebDavPreview {
        let refused = block_on(self.core.preview_webdav_sync(self.setup(server, DAV_PASSWORD, passphrase, None))).unwrap_err();
        assert_eq!(refused.message(), "这台设备使用自己签发的证书，需要确认后才能连接");
        let certificate = block_on(self.core.inspect_webdav_certificate(&server.url)).unwrap();
        assert_eq!(certificate.host, "127.0.0.1");
        assert_eq!(certificate.fingerprint, server.fingerprint);
        assert_eq!(certificate.name.as_deref(), Some("Waft Test NAS"));
        assert!(certificate.expires.is_some_and(|ms| ms > chrono::Utc::now().timestamp_millis()));
        block_on(self.core.preview_webdav_sync(self.setup(server, DAV_PASSWORD, passphrase, Some(&server.fingerprint)))).unwrap()
    }

    fn connect(&self, server: &MockWebDav) -> WebDavPreview {
        let preview = self.preview(server, PASSPHRASE);
        block_on(self.core.confirm_webdav_sync(&preview.token, BTreeMap::new())).unwrap();
        preview
    }

    fn sync(&self) -> Option<WebDavPreview> {
        block_on(self.core.sync_webdav_accounts()).unwrap()
    }

    fn account(&self, email: &str) -> waftmail_core::Account {
        self.core.list_accounts().unwrap().into_iter().find(|a| a.email == email).unwrap()
    }

    fn profile(&self, email: &str) -> MailboxProfile {
        let account = self.account(email);
        let organization = self.core.settings().unwrap().account_organization.remove(&account.id).unwrap_or_default();
        MailboxProfile {
            display_name: account.display_name,
            signature: account.signature,
            alias: organization.alias,
            group: organization.group,
        }
    }

    fn edit(&self, email: &str, change: impl FnOnce(&mut MailboxProfile)) {
        let original = self.profile(email);
        let mut updated = original.clone();
        change(&mut updated);
        self.core.edit_mailbox_profile(&self.account(email).id, &original, &updated).unwrap();
    }

    fn emails(&self) -> Vec<String> {
        let mut emails: Vec<_> = self.core.list_accounts().unwrap().into_iter().map(|a| a.email).collect();
        emails.sort();
        emails
    }

    fn take_events(&self, name: &str) -> Vec<serde_json::Value> {
        let mut events = self.events.lock().unwrap();
        let (taken, kept) = events.drain(..).partition(|(n, _)| n == name);
        *events = kept;
        taken.into_iter().map(|(_, payload)| payload).collect()
    }

    /// Every byte of every file in the data directory (the database, its WAL, …).
    fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if let Ok(bytes) = std::fs::read(&path) {
                    out.push((path, bytes));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.dir, &mut out);
        out
    }
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// None of `secrets` in the process's logs, the devices' events and files, or anything the
/// server was sent except the Authorization header.
fn assert_no_leaks(devices: &[&Device], server: &MockWebDav, secrets: &[&str]) {
    let logs = captured().lock().unwrap().clone();
    // The capture works: the TLS and HTTP crates log every connection at trace level.
    assert!(logs.lines().count() > 100, "{} lines of log", logs.lines().count());
    for secret in secrets {
        assert!(!logs.contains(secret), "a log line has a secret");
        for device in devices {
            let events = format!("{:?}", device.events.lock().unwrap());
            assert!(!events.contains(secret), "an event has a secret");
            let status = format!("{:?}", device.core.webdav_status().unwrap());
            assert!(!status.contains(secret));
            for (path, bytes) in device.files() {
                assert!(!contains(&bytes, secret), "{} has a secret", path.display());
            }
        }
        for request in &server.state().log {
            assert!(!contains(&request.body, secret), "{} {} sent a secret", request.method, request.path);
            assert!(!request.head.contains(secret), "{} {} has a secret in a header", request.method, request.path);
        }
        for (path, (bytes, _)) in &server.state().files {
            assert!(!contains(bytes, secret), "{path} on WebDAV has a secret");
        }
    }
    // The setup form is printed without its passwords.
    let form = WebDavSetup { password: DAV_PASSWORD.into(), passphrase: PASSPHRASE.into(), ..Default::default() };
    let printed = format!("{form:?}");
    assert!(!printed.contains(DAV_PASSWORD) && !printed.contains(PASSPHRASE), "{printed}");
}

fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(started.elapsed() < WAIT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn servers() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Runtime::new().unwrap())
}

// ---- The tests ----------------------------------------------------------------------------------

#[test]
fn two_computers_share_their_mailboxes_through_one_folder() {
    let server = servers().block_on(MockWebDav::start(DAV_USER, DAV_PASSWORD));
    let a = device("a", true, false);
    let b = device("b", false, false);
    let emails = vec!["alex.chen@example.test".to_string(), "alex@lumen.example".to_string()];
    assert_eq!(a.emails(), emails);
    assert!(b.emails().is_empty());

    // Not set up: no connection, nothing to report.
    let status = a.core.webdav_status().unwrap();
    assert_eq!((status.url, status.account_count, status.last_synced_at, status.issue), (None, 0, None, None));
    assert_eq!(block_on(a.core.sync_webdav_accounts()).unwrap_err().message(), "尚未连接 WebDAV");

    // The form's own checks, then a wrong WebDAV password: nothing is written anywhere.
    let short = block_on(a.core.preview_webdav_sync(a.setup(&server, DAV_PASSWORD, "too short", Some(&server.fingerprint))));
    assert_eq!(short.unwrap_err().message(), "同步密码至少 12 个字符，并且须与 WebDAV 登录密码不同");
    let same = block_on(a.core.preview_webdav_sync(a.setup(&server, DAV_PASSWORD, DAV_PASSWORD, Some(&server.fingerprint))));
    assert_eq!(same.unwrap_err().message(), "同步密码至少 12 个字符，并且须与 WebDAV 登录密码不同");
    let http = WebDavSetup { url: server.url.replace("https://", "http://"), ..a.setup(&server, DAV_PASSWORD, PASSPHRASE, None) };
    assert_eq!(
        block_on(a.core.preview_webdav_sync(http)).unwrap_err().message(),
        "请输入 HTTPS WebDAV 文件夹地址，用户名和密码单独填写"
    );
    let wrong = block_on(a.core.preview_webdav_sync(a.setup(&server, "not-the-password", PASSPHRASE, Some(&server.fingerprint))));
    assert_eq!(wrong.unwrap_err().message(), "WebDAV 登录失败或没有文件夹权限");
    assert_eq!(server.state().log.last().map(|r| r.status), Some(401));
    assert!(server.state().files.is_empty());
    assert_eq!(a.core.webdav_status().unwrap().url, None);

    // ---- First upload: computer A previews, then confirms.
    let preview = a.preview(&server, PASSPHRASE);
    let mut items: Vec<_> = preview.items.iter().map(|i| (i.id.as_str(), i.action)).collect();
    items.sort_by_key(|(id, _)| *id);
    assert_eq!(items, vec![(WORK, WebDavAction::Upload), (PERSONAL, WebDavAction::Upload)]);
    assert!(server.state().files.is_empty(), "a preview writes nothing");
    block_on(a.core.confirm_webdav_sync(&preview.token, BTreeMap::new())).unwrap();
    // A preview is used once.
    let again = block_on(a.core.confirm_webdav_sync(&preview.token, BTreeMap::new())).unwrap_err();
    assert_eq!(again.message(), "WebDAV 预览已过期，请重新预览");
    let status = a.core.webdav_status().unwrap();
    assert_eq!(status.url.as_deref(), Some(server.url.as_str()));
    assert_eq!(status.account_count, 2);
    assert!(status.last_synced_at.is_some() && status.issue.is_none());
    assert!(!a.take_events(ACCOUNT_SYNC_CHANGED).is_empty());
    {
        let state = server.state();
        // One file, the desktop's name and magic; the write probe cleaned up after itself.
        assert_eq!(state.files.keys().collect::<Vec<_>>(), vec!["/dav/Waft/waftmail-accounts.v1.enc"]);
        let file = state.file("waftmail-accounts.v1.enc").unwrap();
        assert!(file.starts_with(b"WAFTDAV1"));
        for plain in ["alex@lumen.example", "alex.chen@example.test", "imap.example.test", "Lumen"] {
            assert!(!contains(file, plain), "{plain} is readable on WebDAV");
        }
        let probes = state.log.iter().filter(|r| r.path.contains("waftmail-check-")).count();
        assert!(probes >= 6, "the conditional writes were checked ({probes} requests)");
    }

    // ---- Download on the second, empty computer: a wrong 同步密码 first.
    let refused = block_on(b.core.preview_webdav_sync(b.setup(&server, DAV_PASSWORD, "another long passphrase", Some(&server.fingerprint))));
    assert_eq!(refused.unwrap_err().message(), "同步密码错误或 WebDAV 文件已损坏");
    let preview = b.connect(&server);
    let mut items: Vec<_> = preview.items.iter().map(|i| (i.id.as_str(), i.action)).collect();
    items.sort_by_key(|(id, _)| *id);
    assert_eq!(items, vec![(WORK, WebDavAction::Import), (PERSONAL, WebDavAction::Import)]);
    assert_eq!(b.emails(), emails);
    let work = b.account("alex@lumen.example");
    assert!(work.needs_reauth, "an imported mailbox waits for its sign-in (待登录)");
    assert_eq!(work.display_name, a.account("alex@lumen.example").display_name);
    assert_eq!(work.server_config.imap_host, "imap.example.test");
    assert!(b.take_events(ACCOUNT_SYNC_CHANGED).contains(&serde_json::json!(true)));
    assert_eq!(b.core.webdav_status().unwrap().account_count, 2);

    // ---- No duplicates: syncing again, both ways, and reconnecting, change nothing.
    assert!(b.sync().is_none());
    assert!(a.sync().is_none());
    assert!(b.sync().is_none());
    assert_eq!((a.emails(), b.emails()), (emails.clone(), emails.clone()));
    block_on(b.core.disconnect_webdav()).unwrap();
    assert_eq!(b.core.webdav_status().unwrap().url, None);
    assert_eq!(b.emails(), emails, "disconnecting keeps the mailboxes");
    let preview = b.connect(&server);
    assert!(preview.items.is_empty(), "邮箱配置已一致: {:?}", preview.items);
    assert_eq!(b.emails(), emails);

    // ---- An edit travels: A's alias reaches B.
    a.edit("alex@lumen.example", |p| p.alias = "工作".into());
    assert!(a.sync().is_none());
    b.take_events(ACCOUNT_SYNC_CHANGED);
    assert!(b.sync().is_none());
    assert_eq!(b.profile("alex@lumen.example").alias, "工作");
    assert!(b.take_events(ACCOUNT_SYNC_CHANGED).contains(&serde_json::json!(true)));

    // ---- A conflict, kept from the cloud.
    a.edit("alex@lumen.example", |p| p.display_name = "Lumen Office".into());
    b.edit("alex@lumen.example", |p| p.display_name = "Lumen HQ".into());
    assert!(a.sync().is_none());
    let conflict = b.sync().expect("a conflict to decide");
    assert_eq!(conflict.items.len(), 1);
    let item = &conflict.items[0];
    assert_eq!((item.id.as_str(), item.action), (WORK, WebDavAction::Conflict));
    assert_eq!(item.local.as_ref().unwrap().display_name, "Lumen HQ");
    assert_eq!(item.cloud.as_ref().unwrap().display_name, "Lumen Office");
    assert_eq!(b.core.webdav_status().unwrap().issue.as_deref(), Some("WebDAV 有待确认的账号配置冲突"));
    let undecided = block_on(b.core.confirm_webdav_sync(&conflict.token, BTreeMap::new())).unwrap_err();
    assert_eq!(undecided.message(), "WebDAV 有待确认的账号配置冲突");
    let conflict = b.sync().unwrap();
    block_on(b.core.confirm_webdav_sync(&conflict.token, BTreeMap::from([(WORK.to_string(), WebDavChoice::Cloud)]))).unwrap();
    assert_eq!(b.account("alex@lumen.example").display_name, "Lumen Office");
    assert_eq!(b.core.webdav_status().unwrap().issue, None);

    // ---- A conflict, kept from this computer: it wins on the other one too.
    a.edit("alex@lumen.example", |p| p.signature = "A".into());
    b.edit("alex@lumen.example", |p| p.signature = "B".into());
    assert!(a.sync().is_none());
    let conflict = b.sync().unwrap();
    block_on(b.core.confirm_webdav_sync(&conflict.token, BTreeMap::from([(WORK.to_string(), WebDavChoice::Local)]))).unwrap();
    assert!(a.sync().is_none());
    assert_eq!((a.profile("alex@lumen.example").signature, b.profile("alex@lumen.example").signature), ("B".into(), "B".into()));
    assert_eq!((a.emails(), b.emails()), (emails.clone(), emails.clone()));

    // ---- A server error in the middle of a sync: the read works, the write fails.
    let before = server.state().file("waftmail-accounts.v1.enc").cloned();
    a.edit("alex@lumen.example", |p| p.group = "公司".into());
    server.state().faults.push(Fault { method: "PUT", file: "waftmail-accounts.v1.enc", skip: 0, times: 1, status: 500 });
    assert_eq!(block_on(a.core.sync_webdav_accounts()).unwrap_err().message(), "无法保存 WebDAV 同步文件（更新同步文件时服务器返回 500）");
    assert_eq!(a.core.webdav_status().unwrap().issue.as_deref(), Some("无法保存 WebDAV 同步文件（更新同步文件时服务器返回 500）"));
    assert_eq!(server.state().file("waftmail-accounts.v1.enc").cloned(), before, "nothing half-written");
    assert_eq!(a.profile("alex@lumen.example").group, "公司", "the local edit is kept");
    // A read that fails, then a retry that goes through.
    server.state().faults.push(Fault { method: "GET", file: "waftmail-accounts.v1.enc", skip: 0, times: 1, status: 503 });
    assert_eq!(block_on(a.core.sync_webdav_accounts()).unwrap_err().message(), "无法读取 WebDAV 同步文件（服务器返回 503）");
    assert!(a.sync().is_none());
    assert_eq!(a.core.webdav_status().unwrap().issue, None);
    assert!(b.sync().is_none());
    assert_eq!(b.profile("alex@lumen.example").group, "公司");

    // ---- The WebDAV password changed on the server: refused, reported, and fine once it is back.
    server.state().password = "changed-on-the-nas".into();
    assert_eq!(block_on(a.core.sync_webdav_accounts()).unwrap_err().message(), "WebDAV 登录失败或没有文件夹权限");
    assert_eq!(a.core.webdav_status().unwrap().issue.as_deref(), Some("WebDAV 登录失败或没有文件夹权限"));
    server.state().password = DAV_PASSWORD.into();
    assert!(a.sync().is_none());

    // ---- Another computer's change between preview and confirm is caught.
    let c = device("c", false, false);
    let stale = c.preview(&server, PASSPHRASE);
    a.edit("alex@lumen.example", |p| p.alias = "工作邮箱".into());
    assert!(a.sync().is_none());
    let refused = block_on(c.core.confirm_webdav_sync(&stale.token, BTreeMap::new())).unwrap_err();
    assert_eq!(refused.message(), "WebDAV 上的配置已更新，请重新预览");
    assert!(c.emails().is_empty() && c.core.webdav_status().unwrap().url.is_none());
    c.core.cancel_webdav_preview(&stale.token);

    // ---- Disconnecting A keeps its mailboxes and the file.
    block_on(a.core.disconnect_webdav()).unwrap();
    assert_eq!(a.core.webdav_status().unwrap().url, None);
    assert_eq!(a.emails(), emails);
    assert!(server.state().file("waftmail-accounts.v1.enc").is_some());

    assert_no_leaks(&[&a, &b, &c], &server, &[DAV_PASSWORD, PASSPHRASE, "changed-on-the-nas"]);
}

#[test]
fn the_automatic_sync_picks_up_a_change_by_itself() {
    let server = servers().block_on(MockWebDav::start(DAV_USER, DAV_PASSWORD));
    let a = device("auto-a", true, false);
    a.connect(&server);
    // The second computer runs the desktop's schedule: 12 s after the start, then every 5 min.
    let started = Instant::now();
    let b = device("auto-b", false, true);
    b.connect(&server);
    assert_eq!(b.emails().len(), 2);
    b.take_events(ACCOUNT_SYNC_CHANGED);
    a.edit("alex@lumen.example", |p| p.alias = "自动".into());
    assert!(a.sync().is_none());
    // The server answers slowly now; the status stays at hand meanwhile.
    server.state().delay = Duration::from_millis(1500);
    wait_for("the automatic sync", || {
        let begun = Instant::now();
        let _ = b.core.webdav_status().unwrap();
        assert!(begun.elapsed() < Duration::from_millis(500), "the status waited for the sync");
        b.take_events(ACCOUNT_SYNC_CHANGED).contains(&serde_json::json!(true)).then_some(())
    });
    assert!(started.elapsed() >= Duration::from_secs(11), "it waited for the first 12 s");
    assert_eq!(b.profile("alex@lumen.example").alias, "自动");
    assert_eq!(b.emails().len(), 2);
    assert_eq!(b.core.webdav_status().unwrap().issue, None);
    assert_no_leaks(&[&a, &b], &server, &[DAV_PASSWORD, PASSPHRASE]);
}

#[test]
fn a_mail_password_backup_opens_on_the_other_computer_with_its_recovery_key() {
    let server = servers().block_on(MockWebDav::start(DAV_USER, DAV_PASSWORD));
    let a = device("vault-a", true, false);
    // The seeded work mailbox's password, stored as 更新密码 stores it once the servers accept
    // it, where the app keeps it on this system: the credential store (this process's memory)
    // on macOS and Linux, the desktop's DPAPI files (in this process's temporary directory) on
    // Windows.
    assert_eq!(keyring::current(), CredentialStore::Memory);
    a.core.store_account_password_for_test("acct-work", MAIL_PASSWORD).unwrap();

    // The backup needs the account sync connection.
    let status = a.core.webdav_credentials_status().unwrap();
    assert!(!status.enabled && status.selected_ids.is_empty() && status.issue.is_none());
    a.connect(&server);

    // 加密同步邮箱登录凭据: the new backup comes with its recovery key, shown once.
    let backup = block_on(a.core.prepare_webdav_credentials(vec!["acct-work".into()], None)).unwrap();
    let recovery_key = backup.recovery_key.clone().unwrap();
    assert!(recovery_key.starts_with("wv1-") && recovery_key.len() == 47, "{backup:?}");
    assert!(!format!("{backup:?}").contains(&recovery_key), "the recovery key is printed");
    assert!(!backup.replaces_other_device);
    block_on(a.core.confirm_webdav_credentials(backup.token.as_deref().unwrap())).unwrap();
    let status = a.core.webdav_credentials_status().unwrap();
    assert!(status.enabled && status.operation.is_none() && status.issue.is_none());
    assert_eq!(status.selected_ids, vec!["acct-work".to_string()]);
    assert!(!a.take_events(MAIL_CREDENTIAL_SYNC_CHANGED).is_empty());
    {
        let state = server.state();
        let file = state.file("waftmail-credentials.v1.enc").expect("the backup on WebDAV");
        assert!(file.starts_with(b"WAFTCRD1"));
        assert!(!contains(file, MAIL_PASSWORD) && !contains(file, "alex@lumen.example"));
    }

    // The other computer: accounts first, then 恢复邮箱登录 with the key.
    let b = device("vault-b", false, false);
    b.connect(&server);
    let malformed = block_on(b.core.preview_webdav_credential_restore("wv1-short".into())).unwrap_err();
    assert_eq!(malformed.message(), "恢复密钥格式无效");
    let wrong = format!("wv1-{}", "A".repeat(43));
    let refused = block_on(b.core.preview_webdav_credential_restore(wrong)).unwrap_err();
    assert_eq!(refused.message(), "恢复密钥错误或邮箱凭据文件损坏");
    let restore = block_on(b.core.preview_webdav_credential_restore(recovery_key.clone())).unwrap();
    assert_eq!(restore.rows.len(), 1);
    assert_eq!(restore.rows[0].email, "alex@lumen.example");
    assert_eq!(restore.rows[0].outcome, WebDavCredentialOutcome::Ready);
    assert!(restore.updated_at > 0);
    // Restoring signs in to the mailbox's real servers, which this test never contacts.
    b.core.cancel_webdav_credential_preview(restore.token.as_deref().unwrap());

    // 关闭凭据同步 on A withdraws its passwords: the file stays (it anchors later versions) but
    // has nothing left to restore.
    assert!(block_on(a.core.disable_webdav_credentials(None)).unwrap());
    let status = a.core.webdav_credentials_status().unwrap();
    assert!(!status.enabled && status.operation.is_none());
    let after = block_on(b.core.preview_webdav_credential_restore(recovery_key.clone())).unwrap();
    assert!(after.rows.is_empty() && after.token.is_none(), "{after:?}");
    assert!(server.state().file("waftmail-credentials.v1.enc").is_some());

    assert_no_leaks(&[&a, &b], &server, &[DAV_PASSWORD, PASSPHRASE, MAIL_PASSWORD, &recovery_key]);
}
