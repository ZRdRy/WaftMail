//! Find in the open mail (⌘F) in the native window (`--demo reader-find-e2e`,
//! src/app/reader/find_e2e.rs), on a conversation of two messages made from the synthetic
//! sample mailbox's first mail: typing finds matches in both cards (the older one folded),
//! Enter, Shift+Enter and ⌘G step through them with each scrolled into view, a match in the
//! folded card opens it, the translation changes what is found, and Escape clears it all. A
//! user-approved new feature (docs/native-rewrite/01-ui-and-feature-inventory.md).
//!
//! Sample mode: no data directory, no account, and the translation is the local stand-in, so
//! nothing is written or sent anywhere. The window opens on the screen for the run.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn find_in_the_mail_steps_through_every_card() {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--lang", "zh-CN", "--select", "t01", "--demo", "reader-find-e2e"])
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
    let verdict = loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) if line.starts_with("[reader-find-e2e]") => {
                let done = line.ends_with("PASS") || line.contains("FAIL");
                lines.push(line.clone());
                if done {
                    break line;
                }
            }
            Ok(_) => {}
            // Above the demo's own limits (10 s a step on a slow runner), so a failing step
            // reports what it saw rather than timing out here.
            Err(_) if started.elapsed() > Duration::from_secs(240) => break "timed out".to_owned(),
            // Its first step waits at most 31.5 s: nothing by now means the demo never started
            // (a binary without `--demo reader-find-e2e`).
            Err(_) if lines.is_empty() && started.elapsed() > Duration::from_secs(90) => {
                break "no step reported in 90 s: the binary did not run --demo reader-find-e2e".to_owned()
            }
            Err(_) => {}
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(verdict, "[reader-find-e2e] PASS", "{lines:#?}");
    for step in ["conversation", "cmd-f", "typing", "enter through the open card", "enter opens the folded card", "shift-enter", "cmd-g", "translation", "escape"] {
        assert!(lines.iter().any(|l| l.starts_with(&format!("[reader-find-e2e] {step}: ok"))), "{step} not checked: {lines:#?}");
    }
}
