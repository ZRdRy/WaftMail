//! The ⌘K palette end to end (`--demo palette-check`, src/app/palette/e2e.rs) on a new data
//! directory seeded with the synthetic sample mailbox (`--seed`): opening and closing it, its
//! commands and their key hints, cmdk's keys, the commands that switch mailbox, start the flow
//! and the tour, mail searched in one mailbox and then in all, and hits opened from the flow,
//! from 待办事项 and in another mailbox at the message found. The window opens on the screen
//! for the length of the run; nothing leaves the machine.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn the_palette_opens_finds_and_runs_like_the_app() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("palette-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--seed", "--lang", "zh-CN", "--demo", "palette-check"])
        // The entrance's scale is checked as it plays, whatever this Mac's 减弱动态效果 says.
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
    assert!(status.success() && lines.iter().any(|l| l == "[palette-check] PASS"), "{status}: {lines:#?}");
    let has = |prefix: &str| lines.iter().any(|l| l.starts_with(prefix));
    assert!(has("[palette-check] search click: hold 60ms, inside true"), "{lines:#?}");
    assert!(has("[palette-check] search click: hold 600ms, inside true"), "{lines:#?}");
    assert!(has("[palette-check] search click: hold 60ms, inside false"), "{lines:#?}");
    assert!(has("[palette-check] Esc: open false, still drawn true"), "{lines:#?}");
    assert!(has("[palette-check] a hit from the flow: opened "), "{lines:#?}");
    assert!(has("[palette-check] a hit in another mailbox: opened "), "{lines:#?}");
    assert!(has("[palette-check] a hit on an older message, from 待办事项: opened "), "{lines:#?}");
    let _ = std::fs::remove_dir_all(&root);
}
