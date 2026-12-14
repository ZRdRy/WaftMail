//! Ticking conversations and the narrow window end to end on a large synthetic mailbox
//! (`--seed-large`): `--demo multiselect-e2e` (src/app/multiselect_e2e.rs) ticks rows with
//! ⌘-click, Shift-click, the avatar and Shift+↑/↓, runs the batch bar's 标为已读, 归档 and
//! 移至废纸篓 and undoes each from its toast, reading the database after every step, moves the
//! keyboard focus between rows, then resizes the window through 1280 → 963 → 740 → 600 → 1280
//! and checks the layout at each width. The window opens on the screen for the length of the
//! run; the data directory is new and holds only synthetic mail.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn ticking_the_batch_bar_and_narrow_windows_work_like_the_app() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("multiselect-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--seed-large", "400", "--lang", "zh-CN", "--size", "1280x820", "--demo", "multiselect-e2e"])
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
    assert!(status.success() && lines.iter().any(|l| l == "[multiselect-e2e] PASS"), "{status}: {lines:#?}");
    // Every step ran and said so.
    for step in [
        "[multiselect-e2e] ticked with the mouse: 7 conversations",
        "[multiselect-e2e] undone: stored as before",
        "[multiselect-e2e] undone: back in the Inbox",
        "[multiselect-e2e] undone: restored",
        "[multiselect-e2e] row focus: click, Tab, Shift+Tab, Enter, Space",
        "[multiselect-e2e] 963: back to the list",
        "[multiselect-e2e] at 1280px:",
        "[multiselect-e2e] at 963px:",
        "[multiselect-e2e] at 740px:",
        "[multiselect-e2e] at 600px:",
    ] {
        assert!(lines.iter().any(|l| l.starts_with(step)), "missing {step:?}: {lines:#?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
