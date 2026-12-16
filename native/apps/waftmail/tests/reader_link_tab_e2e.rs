//! Tab through the open mail's links in the native window (`--demo reader-link-tab-e2e`,
//! src/app/link_focus_e2e.rs), on the synthetic sample mailbox: from the body, Tab stops at each
//! link in document order with its focus ring and its target in the corner, then leaves the
//! page; Shift+Tab comes back the same way; Enter opens the link through the link checks
//! (recorded, not opened); a press in the body takes the focus off the link. As the WebView
//! reader's link buttons do (SandboxedEmailFrame.tsx).
//!
//! Sample mode: no data directory, no account, and nothing is opened. The window opens on the
//! screen for the run.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn tab_goes_through_the_bodys_links_and_enter_opens_one() {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--lang", "zh-CN", "--select", "t01", "--demo", "reader-link-tab-e2e"])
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
            Ok(line) if line.starts_with("[reader-link-tab-e2e]") => {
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
    assert_eq!(verdict, "[reader-link-tab-e2e] PASS", "{lines:#?}");
}
