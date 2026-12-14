//! The first run end to end (src/app/tour/e2e.rs): on a new data directory the app shows the
//! welcome scene, then 添加邮箱账号, then — once a mailbox is added on this test's loopback
//! servers — the guided tour, which it steps through and finishes, replays from ⌘K and skips.
//! The app is then started again on the same directory, and shows neither. The motion setting
//! is the test's, not the machine's (`WAFT_REDUCE_MOTION`): the first run with motion, where a
//! key hurries the scene, and on macOS a second one on a new directory with reduced motion, where
//! the still scene has its button at once.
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
use std::sync::mpsc;
use std::time::Duration;

use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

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
/// `reduce_motion` is `WAFT_REDUCE_MOTION` ("0" or "1").
fn run(data: &Path, demo: &str, ca: &Path, reduce_motion: &str, ends: &[&str]) -> Result<Vec<String>, String> {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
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
    // The welcome scene is drawn on macOS only; elsewhere the mailbox is reached at once.
    let welcome: &[&str] = if cfg!(target_os = "macos") { &["welcome shown"] } else { &[] };
    let rest = ["welcome done, 添加邮箱账号 open", "tour started", "tour finished", "replay skipped"];

    let data = root.join("data");
    let first = run(&data, &demo, &ca, "0", &ends).unwrap_or_else(|e| panic!("the first run: {e}"));
    assert_eq!(first.last().map(String::as_str), Some("[first-run-e2e] PASS"), "{first:#?}");
    for step in welcome.iter().chain(&rest) {
        assert!(first.iter().any(|l| l == &format!("[first-run-e2e] {step}")), "missing {step}: {first:#?}");
    }
    if cfg!(target_os = "macos") {
        assert!(first.iter().any(|l| l.ends_with("s hurried")), "the scene wasn't hurried: {first:#?}");
    }
    // The same directory again: the welcome and the tour are over for good.
    let again = run(&data, "first-run-check", &ca, "0", &["[first-run] "]).unwrap_or_else(|e| panic!("the second start: {e}"));
    assert_eq!(
        again.last().map(String::as_str),
        Some("[first-run] phase Done intro false tour false add-account false"),
        "{again:#?}"
    );

    // With reduced motion, on a new directory: the still scene, its button at once.
    if cfg!(target_os = "macos") {
        let still = run(&root.join("reduced"), &demo, &ca, "1", &ends).unwrap_or_else(|e| panic!("the run with reduced motion: {e}"));
        assert_eq!(still.last().map(String::as_str), Some("[first-run-e2e] PASS"), "{still:#?}");
        for step in welcome.iter().chain(&["reduced motion: button at once"]).chain(&rest) {
            assert!(still.iter().any(|l| l == &format!("[first-run-e2e] {step}")), "missing {step}: {still:#?}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}
