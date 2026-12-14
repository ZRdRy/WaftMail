//! The mail body's keys in the native window (`--demo reader-keys-e2e`,
//! src/app/reader/keys_e2e.rs), on the synthetic sample mailbox: ⌘A selects the body; then, on a
//! word in view (double-clicked), Shift+F10 and the ContextMenu key open the selection menu with
//! the focus ring on its first item, a right click opens it without the ring, and `t` opens the
//! selection's translation panel. The desktop
//! code means all of them; WebKit's frame kept the ContextMenu key and Shift+F10 from it (an
//! approved fix over the desktop app, see docs/native-rewrite/01-ui-and-feature-inventory.md).
//!
//! Sample mode: no data directory, no account, and the translation is the local stand-in, so
//! nothing is written or sent anywhere. The window opens on the screen for the run.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn the_bodys_keys_open_its_menu_and_translate_the_selection() {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--lang", "zh-CN", "--select", "t01", "--demo", "reader-keys-e2e"])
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
            Ok(line) if line.starts_with("[reader-keys-e2e]") => {
                let done = line.ends_with("PASS") || line.contains("FAIL");
                lines.push(line.clone());
                if done {
                    break line;
                }
            }
            Ok(_) => {}
            Err(_) if started.elapsed() > Duration::from_secs(90) => break "timed out".to_owned(),
            Err(_) => {}
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(verdict, "[reader-keys-e2e] PASS", "{lines:#?}");
    for step in ["select all", "double click", "shift-f10", "down", "escape", "context menu key", "right click", "t in the body", "the panel's translation"] {
        assert!(lines.iter().any(|l| l.starts_with(&format!("[reader-keys-e2e] {step}: ok"))), "{step} not checked: {lines:#?}");
    }
}
