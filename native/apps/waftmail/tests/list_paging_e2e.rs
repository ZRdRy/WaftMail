//! The native list end to end on a large synthetic mailbox (`--seed-large`, three mailboxes,
//! labels, every folder): `--demo list-e2e` (src/app/list_e2e.rs) pages past 150 by scrolling
//! and by J, opens each mailbox, filter, folder and label, refreshes with pages loaded, drops
//! stale reads and follows a search hit, checking each against `list_threads` read whole. The
//! window opens on the screen for the length of the run; the data directory is new and holds
//! only synthetic mail.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn the_list_pages_scopes_filters_and_refreshes_like_the_app() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("list-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_waftmail-native"))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--seed-large", "2000", "--lang", "zh-CN", "--demo", "list-e2e"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader = {
        let (stdout, lines) = (child.stdout.take().unwrap(), lines.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                lines.lock().unwrap().push(line);
            }
        })
    };
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(180) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the app did not finish: {:?}", lines.lock().unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    reader.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    assert!(status.success() && lines.iter().any(|l| l == "[list-e2e] PASS"), "{status}: {lines:#?}");
    // Paging went past the first page by scrolling and by J.
    assert!(lines.iter().any(|l| l.starts_with("[list-e2e] after scrolling to the end: 300 of")), "{lines:#?}");
    assert!(lines.iter().any(|l| l.starts_with("[list-e2e] after J at the end: 450 of")), "{lines:#?}");
    let _ = std::fs::remove_dir_all(&root);
}
