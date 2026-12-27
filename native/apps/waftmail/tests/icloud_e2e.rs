//! iCloud sync used end to end in the native window (`--demo settings-icloud-e2e`,
//! src/app/settings/icloud/e2e.rs), with a folder in the place of iCloud
//! (`WAFT_TEST_ICLOUD_DIR`, the core's `test-icloud`; the real iCloud is never asked). This
//! process is the reader's iPhone: a data directory of its own with two mailboxes, sharing the
//! same folder. On a Mac without a mailbox 添加邮箱账号 says that it waits for the key to what is
//! in iCloud, and once that is there offers the two mailboxes, which one click brings with their
//! passwords; the card then shows both devices, a template saved on the iPhone arrives, sync is
//! stopped and turned on again, a lost key is given up for a new start, and at last everything is
//! deleted, which stops the iPhone too.
//!
//! In the second test sync is turned on in the card before the key has come: the mailboxes then
//! show by themselves.
//!
//! No server is asked either (the mailboxes' are on a closed port of this computer), the passwords
//! stay in the memory of the two processes, and the app starts hidden. On Windows it starts in
//! sight: a window gets its size there only once it is shown, and until then what is to be clicked
//! may lie outside of it.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use waftmail_core::models::{Account, AuthMethod, ProviderKind, ServerConfig};
use waftmail_core::Core;

const LINE: &str = "settings-icloud-e2e: ";
const MAILBOXES: [&str; 2] = ["alex@lumen.example.test", "mara@example.test"];
const PASSWORD: &str = "app-password-of-the-e2e-7f31";
const TEMPLATES: &str = "composeTemplates.v1";

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).collect()
}

/// The iPhone, on which both mailboxes were added and iCloud sync was turned on.
fn iphone(root: &Path, icloud: &Path) -> Core {
    let core = Core::open(root.join("iphone")).unwrap();
    let custom = Core::provider_presets().into_iter().find(|p| p.id == ProviderKind::CustomImap).unwrap();
    for email in MAILBOXES {
        let account = Account {
            id: format!("acc-{email}"),
            email: email.into(),
            display_name: email.split('@').next().unwrap().into(),
            provider: ProviderKind::CustomImap,
            auth_method: AuthMethod::Password,
            color: "#0090FF".into(),
            signature: "<p>Sent with a signature</p>".into(),
            // Nobody answers there.
            server_config: ServerConfig {
                imap_host: "127.0.0.1".into(),
                imap_port: 9,
                imap_tls: true,
                smtp_host: "127.0.0.1".into(),
                smtp_port: 9,
                smtp_tls: "tls".into(),
                ..Default::default()
            },
            capabilities: custom.capabilities.clone(),
            needs_reauth: false,
            last_synced_at: None,
            unread_count: 0,
            created_at: 0,
        };
        core.insert_account_for_test(&account).unwrap();
        core.store_account_password_for_test(&account.id, PASSWORD).unwrap();
    }
    core.set_icloud_device("Alex’s iPhone", "iphone");
    core.start_icloud_in(icloud).unwrap();
    let status = futures::executor::block_on(core.turn_on_icloud()).unwrap();
    assert!(status.on && status.issue.is_none() && status.mailboxes.len() == 2, "{status:?}");
    core
}

struct App {
    child: Child,
    lines: Receiver<String>,
    seen: Vec<String>,
}

impl App {
    /// A Mac on a data directory of its own that knows no mailbox yet.
    fn start(root: &Path, icloud: &Path, demo: &str) -> Self {
        let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
            .arg("--data-dir")
            .arg(root.join("mac"))
            .args(if cfg!(windows) { None } else { Some("--hidden") })
            .args(["--lang", "zh-CN", "--size", "1280x820", "--demo", demo])
            .env("WAFT_TEST_ICLOUD_DIR", icloud)
            .env("WAFT_REDUCE_MOTION", "1")
            .stdout(Stdio::piped())
            .spawn()
            .expect("start the app");
        let stdout = child.stdout.take().unwrap();
        let (tell, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                if let Some(line) = line.strip_prefix(LINE) {
                    let _ = tell.send(line.to_owned());
                }
            }
        });
        Self { child, lines, seen: Vec::new() }
    }

    /// What the app showed after `step`.
    fn after(&mut self, step: &str) -> String {
        let prefix = format!("{step}: ");
        loop {
            let line = self.lines.recv_timeout(Duration::from_secs(120)).unwrap_or_else(|_| panic!("no {step:?}: {:#?}", self.seen));
            self.seen.push(line.clone());
            assert!(!line.starts_with("FAIL"), "{:#?}", self.seen);
            if let Some(shown) = line.strip_prefix(&prefix) {
                return shown.to_owned();
            }
        }
    }

    fn done(mut self) {
        let last = self.lines.recv_timeout(Duration::from_secs(60)).unwrap_or_default();
        assert_eq!(last, "done", "{:#?}", self.seen);
        let status = self.child.wait().unwrap();
        assert!(status.success(), "{status}");
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The key to what is in iCloud, on its way to the Mac.
struct Key {
    icloud: PathBuf,
    away: PathBuf,
}

impl Key {
    fn take(root: &Path, icloud: &Path) -> Self {
        let away = root.join(format!("key-{}", uuid::Uuid::new_v4()));
        // Windows moves no folder while a file in it is being read.
        wait_for("the key stays in use", || std::fs::rename(icloud.join("keys"), &away).is_ok());
        std::fs::create_dir(icloud.join("keys")).unwrap();
        Self { icloud: icloud.to_owned(), away }
    }

    fn arrives(self) {
        for key in files(&self.away) {
            std::fs::rename(&key, self.icloud.join("keys").join(key.file_name().unwrap())).unwrap();
        }
    }
}

fn root() -> (PathBuf, PathBuf) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("icloud-e2e-{}", uuid::Uuid::new_v4()));
    let icloud = root.join("icloud");
    std::fs::create_dir_all(&icloud).unwrap();
    (root, icloud)
}

#[track_caller]
fn shows(line: &str, what: &[&str]) {
    for one in what {
        assert!(line.contains(one), "{one:?} is not in {line:?}");
    }
}

#[test]
fn a_new_mac_brings_the_mailboxes_and_stays_in_step() {
    let (root, icloud) = root();
    let phone = iphone(&root, &icloud);
    let both = format!("mailboxes={}", MAILBOXES.join(","));
    let key = Key::take(&root, &icloud);
    let mut mac = App::start(&root, &icloud, "settings-icloud-e2e");

    shows(&mac.after("the key is missing"), &["on=false shared=0", "hold=Some(Key) error=None issue=None", "mailboxes= ", "adding=true"]);
    key.arrives();
    shows(&mac.after("offered"), &["on=false shared=2", "hold=None", "mailboxes= ", "adding=true"]);
    shows(&mac.after("brought"), &["on=true shared=2 synced=true hold=None error=None issue=None", &both, "adding=false"]);
    shows(&mac.after("the card"), &["on=true", "mac (this)", "iphone", "templates= "]);
    wait_for("the iPhone never heard of the Mac", || phone.icloud_status().devices.len() == 2);

    phone.set_ui_value(TEMPLATES, r#"[{"id":"t1","name":"Thanks","html":"<p>Thank you!</p>"}]"#).unwrap();
    shows(&mac.after("a template came"), &["templates=Thanks"]);

    shows(&mac.after("asked to stop"), &["on=true", "asking=Some(TurnOff)"]);
    shows(&mac.after("kept"), &["on=true", "asking=None"]);
    // The mailboxes stay here, and the iPhone goes on.
    shows(&mac.after("stopped"), &["on=false", &both, "templates=Thanks"]);
    assert!(phone.icloud_status().on);
    shows(&mac.after("on again"), &["on=true shared=2", "error=None issue=None", &both]);

    let _lost = Key::take(&root, &icloud);
    shows(&mac.after("the key is lost"), &["on=true", "hold=Some(Key) error=None issue=None", &both]);
    shows(&mac.after("asked to start over"), &["asking=Some(StartOver)"]);
    shows(&mac.after("started over"), &["on=true shared=2", "hold=None error=None issue=None", &both]);
    // With the new key the iPhone goes on as well.
    assert_eq!(files(&icloud.join("keys")).len(), 1);
    shows(&mac.after("the iPhone came along"), &["mac (this)", "iphone", "templates=Thanks "]);
    phone.set_ui_value(TEMPLATES, r#"[{"id":"t1","name":"Thanks again","html":"<p>Thank you!</p>"}]"#).unwrap();
    shows(&mac.after("renamed"), &["templates=Thanks again"]);

    shows(&mac.after("asked to delete"), &["asking=Some(Erase)"]);
    shows(&mac.after("deleted"), &["on=false", "error=None", &both]);
    mac.done();
    wait_for("the iPhone still syncs", || !phone.icloud_status().on);
    assert_eq!(phone.list_accounts().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_mac_turned_on_before_its_key_comes_shows_the_mailboxes_by_itself() {
    let (root, icloud) = root();
    let _phone = iphone(&root, &icloud);
    let key = Key::take(&root, &icloud);
    let mut mac = App::start(&root, &icloud, "settings-icloud-e2e-key");
    shows(&mac.after("on without the key"), &["on=true", "hold=Some(Key) error=None issue=None", "mailboxes= "]);
    shows(&mac.after("the key is missing"), &["on=true", "hold=Some(Key)", "adding=true"]);
    key.arrives();
    shows(&mac.after("brought"), &["on=true shared=2", "hold=None", &format!("mailboxes={}", MAILBOXES.join(",")), "adding=false"]);
    mac.done();
    let _ = std::fs::remove_dir_all(root);
}
