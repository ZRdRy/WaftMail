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

/// Runs `--demo <demo>` on a new `--seed-large 2000` data directory and returns what it printed.
fn run_demo(demo: &str, extra: &[&str]) -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("list-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--seed-large", "2000", "--lang", "zh-CN", "--demo", demo])
        .args(extra)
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
    assert!(status.success() && lines.iter().any(|l| l == "[list-e2e] PASS"), "{demo}: {status}: {lines:#?}");
    let _ = std::fs::remove_dir_all(&root);
    lines
}

#[test]
fn the_list_pages_scopes_filters_and_refreshes_like_the_app() {
    let lines = run_demo("list-e2e", &[]);
    let has = |prefix: &str| lines.iter().any(|l| l.starts_with(prefix));
    // A failed automatic page is retried with the button. J and a normal scroll
    // still page on their own, including after changing the mailbox.
    assert!(has("[list-e2e] after retrying the second page with the button: 300 of"), "{lines:#?}");
    assert!(has("[list-e2e] after J at the end: 450 of"), "{lines:#?}");
    assert!(has("[list-e2e] acct-team Inbox, two pages: 300 of"), "{lines:#?}");
    // Wide, the first conversation opens as the list loads and after each switch; a filter
    // keeps the open one while it lists it. Narrow, nothing opens by itself.
    assert!(has("[list-e2e] unified Inbox at start: opened acct-"), "{lines:#?}");
    assert!(has("[list-e2e] all mailboxes, archive: opened acct-"), "{lines:#?}");
    assert!(has("[list-e2e] acct-team 未读: opened acct-team"), "{lines:#?}");
    assert!(has("[list-e2e] narrow: acct-team Inbox: opened nothing"), "{lines:#?}");
    assert!(has("[list-e2e] narrow: acct-team 未读: opened nothing"), "{lines:#?}");
    assert!(has("[list-e2e] narrow: acct-team 全部: opened acct-team"), "{lines:#?}");
    // Opened narrow, nothing opens as the list first loads.
    let lines = run_demo("list-e2e-narrow", &["--size", "900x820"]);
    assert!(lines.iter().any(|l| l == "[list-e2e] narrow start: unified Inbox: opened nothing"), "{lines:#?}");
    assert!(lines.iter().any(|l| l == "[list-e2e] narrow start: acct-work Inbox: opened nothing"), "{lines:#?}");
}
