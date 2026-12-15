//! The custom snooze time's calendar (src/datetime_popover.rs) clicked as a person clicks it,
//! on the sample mailbox: `--demo custom-snooze-calendar-e2e` (src/app/custom_snooze/calendar_e2e.rs)
//! opens it from the field, chooses a day, a day before the limit, follows the field's ↑ and
//! closes when the focus leaves the field. macOS only: elsewhere there is no calendar. The
//! window opens on the screen for the run; nothing is written anywhere.
#![cfg(target_os = "macos")]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn the_calendar_chooses_days_within_the_limit_and_follows_the_field() {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--lang", "zh-CN", "--select", "t01", "--demo", "custom-snooze-calendar-e2e"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let (tx, rx) = mpsc::channel::<String>();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            println!("{line}");
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut log = Vec::new();
    let outcome = loop {
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok(line) if line == "[calendar-e2e] PASS" => break Ok(()),
            Ok(line) if line.starts_with("[calendar-e2e] FAIL") => break Err(line),
            Ok(line) => log.push(line),
            Err(e) => break Err(format!("no word from the app: {e}")),
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    if let Err(e) = outcome {
        panic!("{e}\n{log:#?}");
    }
    for step in ["22nd chosen", "8th gives the limit", "follows the field", "closed with the focus"] {
        assert!(log.iter().any(|l| l == &format!("[calendar-e2e] {step}")), "missing {step}: {log:#?}");
    }
    // Publish only date order and counters, including when libtest captures passing output.
    let order = log.iter().find_map(|s| s.strip_prefix("[calendar-e2e] date order ")).expect("date order");
    assert!(order.len() == 3 && ['Y', 'M', 'D'].iter().all(|ch| order.contains(*ch)));
    let clicks: Vec<_> = log.iter().filter(|s| s.starts_with("[calendar-e2e] click on ")).collect();
    assert_eq!(clicks.len(), 2);
    let count = |field: &str| clicks.iter().filter(|s| s.contains(field)).count();
    let (parent, window, picker, actions) = (count("parent key 1"), count("window down 1"), count("picker down 1"), count("action 1"));
    assert_eq!((window, picker, actions), (2, 2, 2));
    let _ = writeln!(
        std::io::stdout(),
        "[calendar-e2e] date order {order}, parent key {parent}/2, window down {window}/2, picker down {picker}/2, action {actions}/2"
    );
    let _ = writeln!(std::io::stdout(), "[calendar-e2e] 2 picker presses and actions, 22nd chosen, 8th clamped, year advanced, closed on Tab");
}
