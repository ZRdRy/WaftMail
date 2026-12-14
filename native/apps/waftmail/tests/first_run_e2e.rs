//! The first run end to end (src/app/tour/e2e.rs): on a new data directory the app shows the
//! welcome scene, then 添加邮箱账号, then — once a mailbox is added on this test's loopback
//! servers — the guided tour, which it steps through and finishes, replays from ⌘K and skips.
//! The app is then started again on the same directory, and shows neither.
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
fn run(data: &Path, demo: &str, ca: &Path, ends: &[&str]) -> Result<Vec<String>, String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_waftmail-native"))
        .arg("--data-dir")
        .arg(data)
        .args(["--lang", "zh-CN", "--demo", demo])
        .env("SSL_CERT_FILE", ca)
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
    let data = root.join("data");

    let first = run(&data, &format!("first-run-e2e:{}:{}", imap.addr.port(), smtp.addr.port()), &ca, &["[first-run-e2e] PASS", "[first-run-e2e] FAIL"]);
    let first = first.unwrap_or_else(|e| panic!("the first run: {e}"));
    assert_eq!(first.last().map(String::as_str), Some("[first-run-e2e] PASS"), "{first:#?}");
    // The welcome scene is drawn on macOS only; elsewhere the mailbox is reached at once.
    let welcome: &[&str] = if cfg!(target_os = "macos") { &["welcome shown"] } else { &[] };
    for step in welcome.iter().chain(&["welcome done, 添加邮箱账号 open", "tour started", "tour finished", "replay skipped"]) {
        assert!(first.iter().any(|l| l == &format!("[first-run-e2e] {step}")), "missing {step}: {first:#?}");
    }

    // The same directory again: the welcome and the tour are over for good.
    let again = run(&data, "first-run-check", &ca, &["[first-run] "]).unwrap_or_else(|e| panic!("the second start: {e}"));
    assert_eq!(
        again.last().map(String::as_str),
        Some("[first-run] phase Done intro false tour false add-account false"),
        "{again:#?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
