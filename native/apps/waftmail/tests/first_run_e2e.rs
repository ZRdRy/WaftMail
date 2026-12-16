//! The first run end to end (src/app/tour/e2e.rs): on a new data directory the app shows the
//! welcome scene, then 添加邮箱账号, then — once a mailbox is added on this test's loopback
//! servers — the guided tour, which it steps through and finishes, replays from ⌘K and skips.
//! The app is then started again on the same directory, and shows neither. The motion setting
//! is the test's, not the machine's (`WAFT_REDUCE_MOTION`): the first run with motion, where a
//! key hurries the scene, and a second one on a new directory with reduced motion, where the
//! still scene has its button at once.
//!
//! A second test starts the app on new directories and looks only at where the first run is:
//! the welcome comes before any 添加邮箱账号, and with `--web-storage` (src/web_storage.rs) the
//! desktop app's memory of the first run, in a WebKit localStorage file made by this test, is
//! taken over, and without the welcome no 添加邮箱账号 opens by itself.
//!
//! Nothing leaves the machine: the servers listen on 127.0.0.1 with a certificate authority
//! made for this run, which only this test build trusts (`SSL_CERT_FILE`); the password stays in
//! memory. The window opens on the screen for the length of each run.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

/// One window at a time: the tests here take turns on the screen.
static SCREEN: Mutex<()> = Mutex::new(());

const PASSWORD: &str = "loopback-app-password";
const USER: &str = "first-run@example.test";

fn folders() -> Vec<ImapFolder> {
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 61),
        ImapFolder::new("Sent", r"\Sent", 62),
        ImapFolder::new("Drafts", r"\Drafts", 63),
        ImapFolder::new("Trash", r"\Trash", 64),
        ImapFolder::new("Archive", r"\Archive", 65),
    ];
    let date = chrono::Utc::now().to_rfc2822();
    folders[0].add(
        format!(
            "From: Welcome <hello@example.test>\r\nTo: {USER}\r\nSubject: welcome\r\nDate: {date}\r\nMessage-ID: <first-run-1@example.test>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello.\r\n"
        )
        .into_bytes(),
        &[],
    );
    folders
}

/// Runs the app until it prints a line starting with one of `ends`; returns its output.
/// `reduce_motion` is `WAFT_REDUCE_MOTION` ("0" or "1"); `web_storage` is `--web-storage`.
fn run(data: &Path, demo: &str, ca: &Path, reduce_motion: &str, web_storage: Option<&Path>, ends: &[&str]) -> Result<Vec<String>, String> {
    let mut command = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()));
    if let Some(web_storage) = web_storage {
        command.arg("--web-storage").arg(web_storage);
    }
    let mut child = command
        .arg("--data-dir")
        .arg(data)
        .args(["--lang", "zh-CN", "--demo", demo])
        .env("SSL_CERT_FILE", ca)
        .env("WAFT_REDUCE_MOTION", reduce_motion)
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let (tx, rx) = mpsc::channel::<String>();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            println!("{line}");
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut log = Vec::new();
    let outcome = loop {
        match rx.recv_timeout(Duration::from_secs(180)) {
            Ok(line) => {
                let end = ends.iter().any(|e| line.starts_with(e));
                log.push(line);
                if end {
                    break Ok(());
                }
            }
            Err(e) => break Err(format!("no word from the app: {e}")),
        }
    };
    // The app quits by itself after its last line; don't leave it behind if it doesn't.
    for _ in 0..100 {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    outcome.map(|()| log)
}

#[test]
fn the_first_run_shows_once() {
    let _screen = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("first-run-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    let servers = tokio::runtime::Runtime::new().unwrap();
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders()));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let demo = format!("first-run-e2e:{}:{}", imap.addr.port(), smtp.addr.port());
    let ends = ["[first-run-e2e] PASS", "[first-run-e2e] FAIL"];
    let welcome: &[&str] = &["welcome shown"];
    let rest = ["welcome done, 添加邮箱账号 open", "tour started", "tour finished", "replay skipped"];

    let data = root.join("data");
    let first = run(&data, &demo, &ca, "0", None, &ends).unwrap_or_else(|e| panic!("the first run: {e}"));
    assert_eq!(first.last().map(String::as_str), Some("[first-run-e2e] PASS"), "{first:#?}");
    for step in welcome.iter().chain(&rest) {
        assert!(first.iter().any(|l| l == &format!("[first-run-e2e] {step}")), "missing {step}: {first:#?}");
    }
    assert!(first.iter().any(|l| l.ends_with("s hurried")), "the scene wasn't hurried: {first:#?}");
    // The same directory again: the welcome and the tour are over for good.
    let again = run(&data, "first-run-check", &ca, "0", None, &["[first-run] "]).unwrap_or_else(|e| panic!("the second start: {e}"));
    assert_eq!(
        again.last().map(String::as_str),
        Some("[first-run] phase Done intro false tour false add-account false"),
        "{again:#?}"
    );

    // With reduced motion, on a new directory: the still scene, its button at once.
    let still = run(&root.join("reduced"), &demo, &ca, "1", None, &ends).unwrap_or_else(|e| panic!("the run with reduced motion: {e}"));
    assert_eq!(still.last().map(String::as_str), Some("[first-run-e2e] PASS"), "{still:#?}");
    for step in welcome.iter().chain(&["reduced motion: button at once"]).chain(&rest) {
        assert!(still.iter().any(|l| l == &format!("[first-run-e2e] {step}")), "missing {step}: {still:#?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A WebKit localStorage file where the desktop app's WebView keeps it (the older layout under
/// its data directory, `LocalStorage/tauri_localhost_0.localstorage`): UTF-16 values.
fn desktop_storage(root: &Path, items: &[(&str, &str)]) {
    let file = root.join("LocalStorage/tauri_localhost_0.localstorage");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let conn = rusqlite::Connection::open(&file).unwrap();
    conn.execute_batch("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL);")
        .unwrap();
    for (key, value) in items {
        let value: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
        conn.execute("INSERT INTO ItemTable (key, value) VALUES (?1, ?2)", rusqlite::params![key, value]).unwrap();
    }
}

#[test]
fn a_mailbox_is_asked_for_after_the_welcome_only() {
    let _screen = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("first-run-memory-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, TestTls::new().ca_pem).unwrap();
    let check = |name: &str, web_storage: Option<&Path>| {
        let log = run(&root.join(name), "first-run-check", &ca, "0", web_storage, &["[first-run] "])
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        log.last().cloned().unwrap_or_default()
    };

    // A new directory: the welcome, and no 添加邮箱账号 before it ends.
    assert_eq!(check("new", None), "[first-run] phase Intro intro true tour false add-account false");

    // The desktop app saw the welcome and the tour: neither comes back, and with no mailbox
    // nothing opens by itself, as in the app once its first run is over.
    let seen = root.join("desktop-seen");
    desktop_storage(&seen, &[("waftmail.firstRun.intro", "1"), ("waftmail.firstRun.tour", "1"), ("waftmail.theme", "dark")]);
    assert_eq!(check("from-desktop", Some(&seen)), "[first-run] phase Done intro false tour false add-account false");

    // It saw the welcome only: the tour waits for a mailbox, and nothing opens by itself.
    let welcomed = root.join("desktop-welcomed");
    desktop_storage(&welcomed, &[("waftmail.firstRun.intro", "1")]);
    assert_eq!(check("from-desktop-welcomed", Some(&welcomed)), "[first-run] phase Waiting intro false tour false add-account false");

    let _ = std::fs::remove_dir_all(&root);
}
