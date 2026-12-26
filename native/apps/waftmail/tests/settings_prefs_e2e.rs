//! 界面语言, 文字大小 and 快捷键方案 in the native window (`--demo settings-prefs-e2e`,
//! src/app/settings/prefs_e2e.rs), on a new data directory seeded with the synthetic sample
//! mailbox (mail sync and sending stay off):
//!
//! 1. Started with `--lang ja`, the first run saves ja (`adoptSettings`). Waft 现代: ↓ moves to
//!    the next conversation; Gmail 经典 chosen on 快捷键: ↓ does nothing, J moves, ⇧I marks the
//!    open conversation unread, A answers all (checked in the key bindings, so no compose
//!    window opens). 文字大小 125%: the preview is between the two sizes 50 ms later and at
//!    16.9px after. 界面语言 set to each of the six languages: saved, shown at once, and on the
//!    Mac the menu bar item's menu (轻量模式, turned on for this) in that language.
//! 2. Started again without `--lang`: it opens in the last language (fr) and scheme (gmail).
//! 3. A new data directory without `--lang`: the system's language is saved and shown.
//!
//! The windows open on the screen for the runs.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn run(args: &[&str]) -> Vec<String> {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(args)
        // The preview's transition, whatever this machine's Reduce Motion.
        .env("WAFT_REDUCE_MOTION", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let started = Instant::now();
    let mut lines = Vec::new();
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) if line.starts_with("[settings-prefs-e2e]") => {
                let done = line.ends_with(" PASS") || line.ends_with(" FAIL");
                lines.push(line);
                if done {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) if started.elapsed() > Duration::from_secs(90) => {
                lines.push("timed out".to_owned());
                break;
            }
            Err(_) => {}
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    lines
}

fn passed(lines: &[String], steps: &[&str]) {
    assert_eq!(lines.last().map(String::as_str), Some("[settings-prefs-e2e] PASS"), "{lines:#?}");
    for step in steps {
        assert!(lines.iter().any(|l| l.starts_with(&format!("[settings-prefs-e2e] {step}: ok"))), "{step} not checked: {lines:#?}");
    }
}

#[test]
fn language_text_size_and_shortcut_scheme_work_and_stay() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("settings-prefs-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let data = root.join("data");
    let data = data.to_str().unwrap();

    let lines = run(&["--data-dir", data, "--seed", "--lang", "ja", "--demo", "settings-prefs-e2e"]);
    passed(
        &lines,
        &[
            "adopted",
            "modern keys",
            "modern down",
            "gmail keys",
            "gmail down and j",
            "gmail shift-i",
            "pointer select",
            "field paste",
            "field copy",
            "field cut",
            "field paste at caret",
            "update password",
            "server host",
            "account alias",
            "alias limit",
            "WebDAV username",
            "WebDAV limit",
            "AI model",
            "AI key",
            "quick reply name",
            "quick reply prompt",
            "tone name",
            "tone prompt",
            "reply guidance",
            "todo rules",
            "mail search",
            "folder filter",
            "preview size",
            "notification details",
            "language en",
            "language zh-Hant",
            "language es",
            "language zh-CN",
            "language ja",
            "language fr",
        ],
    );

    let lines = run(&["--data-dir", data, "--demo", "settings-prefs-e2e-check:fr:gmail"]);
    passed(&lines, &["reopened language", "reopened scheme"]);

    let fresh = root.join("fresh");
    let lines = run(&["--data-dir", fresh.to_str().unwrap(), "--seed", "--demo", "settings-prefs-e2e-check:system:modern"]);
    passed(&lines, &["reopened language", "reopened scheme"]);

    let _ = std::fs::remove_dir_all(&root);
}
