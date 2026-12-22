//! The columns and the sidebar's moving parts end to end on a synthetic mailbox
//! (`--seed-large`): `--demo layout-e2e` (src/app/columns_e2e.rs) presses the headers' drag
//! regions and their buttons, folds and unfolds the sidebar, drags and double-clicks the
//! divider between the list and the reader, drags the list's and the letter's scrollbars,
//! cycles 切换主题, opens 设置 from the gear, moves the
//! folder pill, presses keys in the account popover and points at a label menu's colour,
//! reading the saved layout (`ui.layout.v1`) after each change. It leaves the list 400px wide
//! and the sidebar folded; a second run on the same data directory (`--demo
//! layout-e2e-restart`) checks the window opens on both. The window opens on the screen for
//! the length of each run; the data directory is new and holds only synthetic mail.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Runs the app with `demo` on `data` and returns what it printed, once it has passed.
fn run(data: &Path, demo: &str) -> Vec<String> {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(data)
        .args(["--seed-large", "600", "--lang", "zh-CN", "--size", "1280x820", "--demo", demo])
        // The system's Reduce motion setting is left alone; the run asks for full motion.
        .env("WAFT_REDUCE_MOTION", "0")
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
    assert!(status.success() && lines.iter().any(|l| l == "[layout-e2e] PASS"), "{status}: {lines:#?}");
    lines
}

#[test]
fn the_columns_and_the_sidebar_move_and_are_kept_like_the_app() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("layout-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let data = root.join("data");
    let lines = run(&data, "layout-e2e");
    for step in [
        "[layout-e2e] drag regions:",
        "[layout-e2e] sidebar: folded through",
        "[layout-e2e] divider: 368 → 428 →",
        "[layout-e2e] scrollbars:",
        "[layout-e2e] footer:",
        "[layout-e2e] pill:",
        "[layout-e2e] popover:",
        "[layout-e2e] label menu:",
        "[layout-e2e] left: list 400px, sidebar folded",
    ] {
        assert!(lines.iter().any(|l| l.starts_with(step)), "missing {step:?}: {lines:#?}");
    }
    let lines = run(&data, "layout-e2e-restart");
    assert!(lines.iter().any(|l| l.starts_with("[layout-e2e] reopened: list 400px, sidebar folded")), "{lines:#?}");
    let _ = std::fs::remove_dir_all(&root);
}
