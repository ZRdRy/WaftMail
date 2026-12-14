//! Bodies kept for reopening, in the native window (`--demo thread-body-cache-e2e`,
//! src/app/thread_reader/body_cache_e2e.rs), on the synthetic sample mailbox: 100 mails read
//! one after another, then the one before the last opened again, which must show its bodies at
//! once without making any again; no more than the cap kept; and the trim done 15 s after the
//! window was hidden keeping only the open conversation's. The demo prints the resident memory
//! before and after the reads and after the trim.
//!
//! Sample mode: no data directory and no account, so nothing is written or sent anywhere. The
//! window opens on the screen for the run.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn bodies_read_lately_are_shown_again_at_once_and_stay_bounded() {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--lang", "zh-CN", "--select", "t01", "--demo", "thread-body-cache-e2e:100"])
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
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut result = None;
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                println!("{line}");
                if line.starts_with("[body-cache-e2e] PASS") || line.starts_with("[body-cache-e2e] FAIL") {
                    result = Some(line);
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let result = result.expect("the demo didn't finish within 240 s");
    assert!(result.ends_with("PASS"), "{result}");
}
