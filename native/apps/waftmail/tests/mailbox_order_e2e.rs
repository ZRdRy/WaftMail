//! The mailboxes put in another order with real presses and drags (`--demo mailbox-order-e2e`,
//! src/app/mailbox_order_e2e.rs) on a synthetic mailbox of three accounts (`--seed-large`): in the
//! account popover, alone and in groups, in Settings › 账号 by the grip and by the name, and with
//! 上移 and 下移 from a row's right-click menu. Each has its opposite: Esc, a click that trembles and
//! a press on a button move nothing. A second run on the same data directory, with more mailboxes
//! in it, opens on the order the first one left, and goes back to it when the database can't take
//! a new one. The data directory is new and holds only synthetic mail.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Runs the app with `demo` on `data` and returns what it printed, once it has passed. When the
/// run asks for it, the database is locked against writing until the app is done.
fn run(data: &Path, demo: &str) -> Vec<String> {
    let (asks, locked) = (data.with_extension("asks"), data.with_extension("locked"));
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(data)
        // As low as a window gets, for the lists of mailboxes to scroll.
        .args(["--seed-large", "20", "--lang", "zh-CN", "--size", "1280x560", "--demo", demo])
        .env("WAFT_ORDER_E2E_ASKS", &asks)
        .env("WAFT_ORDER_E2E_LOCKED", &locked)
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
    let mut lock: Option<rusqlite::Connection> = None;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if lock.is_none() && asks.exists() {
            let conn = rusqlite::Connection::open(database(data)).unwrap();
            conn.busy_timeout(Duration::from_secs(5)).unwrap();
            conn.execute_batch("BEGIN IMMEDIATE").unwrap();
            std::fs::write(&locked, "").unwrap();
            lock = Some(conn);
        }
        if started.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the app did not finish: {:?}", lines.lock().unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    reader.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    assert!(status.success() && lines.iter().any(|l| l == "[mailbox-order-e2e] PASS"), "{status}: {lines:#?}");
    lines
}

/// The mail database in `data`.
fn database(data: &Path) -> std::path::PathBuf {
    std::fs::read_dir(data)
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| path.extension().is_some_and(|ext| ext == "sqlite" || ext == "db"))
        .unwrap_or_else(|| panic!("no database in {}", data.display()))
}

/// Adds `count` mailboxes to those in `data`.
fn add_mailboxes(data: &Path, count: usize) {
    let conn = rusqlite::Connection::open(database(data)).unwrap();
    for n in 1..=count {
        conn.execute_batch(&format!(
            "CREATE TEMP TABLE one AS SELECT * FROM accounts LIMIT 1;
             UPDATE one SET id='acct-more-{n}', email='more-{n}@example.test';
             INSERT INTO accounts SELECT * FROM one;
             DROP TABLE one;"
        ))
        .unwrap();
    }
}

#[test]
fn mailboxes_are_put_in_order_by_hand_and_stay_so() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mailbox-order-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let data = root.join("data");
    let order = |lines: &[String], of: &str| {
        let line = lines.iter().find_map(|l| l.strip_prefix(&format!("[mailbox-order-e2e] {of}: ")));
        line.unwrap_or_else(|| panic!("no {of}: {lines:#?}")).to_owned()
    };
    let left = order(&run(&data, "mailbox-order-e2e"), "left");
    add_mailboxes(&data, 8);
    let reopened = order(&run(&data, "mailbox-order-e2e-restart"), "reopened");
    assert!(reopened.starts_with(&format!("{left} acct-more-")), "{left}, then {reopened}");
    let _ = std::fs::remove_dir_all(&root);
}
