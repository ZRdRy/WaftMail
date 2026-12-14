//! The startup card (src/startup.rs, the app's `StartupGate`) for mail data that can't be
//! opened: a damaged database in a temporary data directory, and a data directory that can't
//! be created. The client opens the card's window, prints its texts once drawn
//! (`--demo startup-check`) and quits; the damaged file is left as it was, as the app leaves it
//! for the user to restore from a backup.
//!
//! The desktop writes nothing into its data directory before the database opens. The native
//! client writes its one-instance-per-data-directory lock there (`native-instance.lock` and
//! `native-instance`, src/system/single_instance.rs) before it opens anything: those two files,
//! and nothing else, may appear next to the damaged database.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn temp_root(name: &str) -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// Runs the client on `data_dir` in `lang` and returns what it printed, once it quit by itself.
fn run(data_dir: &std::path::Path, lang: &str) -> String {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(data_dir)
        .args(["--lang", lang, "--demo", "startup-check"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the app");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            panic!("the startup card did not show and quit within a minute");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    println!("{out}{err}");
    assert!(status.success(), "the client failed: {status}");
    out
}

#[test]
fn a_damaged_database_shows_the_startup_card_and_is_left_alone() {
    let root = temp_root("startup-damaged");
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let db = data.join("waftmail.sqlite");
    // Not an SQLite file: a header and pages of something else.
    let damaged: Vec<u8> = b"This was a mail database once.\n".iter().copied().cycle().take(8192).collect();
    std::fs::write(&db, &damaged).unwrap();
    let path = data.canonicalize().unwrap().join("waftmail.sqlite");

    let out = run(&data, "zh-CN");
    let expected = format!(
        "[startup] card: 本地邮件数据无法打开 | 打开邮件数据库失败。file is not a database | {} | 请完全退出 Waft，检查数据目录权限。如需从备份恢复，请先保留当前数据文件，再重新打开 Waft。",
        path.display()
    );
    assert!(out.lines().any(|l| l == expected), "expected {expected:?} in:\n{out}");
    let out = run(&data, "en");
    let expected = format!(
        "[startup] card: Could not open local mail data | Open the mail database failed. file is not a database | {} | Quit Waft and check permissions for the data directory. Before restoring a backup, keep a copy of the current data files, then reopen Waft.",
        path.display()
    );
    assert!(out.lines().any(|l| l == expected), "expected {expected:?} in:\n{out}");

    // The damaged file is as it was, and nothing was made next to it (no journal, WAL or a
    // fresh database to replace it) but the instance lock.
    assert_eq!(std::fs::read(&db).unwrap(), damaged);
    let mut left: Vec<String> = std::fs::read_dir(&data).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    println!("left in the data directory: {left:?}");
    let lock = ["native-instance", "native-instance.lock"];
    let others: Vec<&String> = left.iter().filter(|name| !lock.contains(&name.as_str())).collect();
    assert_eq!(others, ["waftmail.sqlite"], "{left:?}");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a_data_directory_that_cannot_be_made_shows_where_it_failed() {
    let root = temp_root("startup-locate");
    // The data directory would be inside a file.
    let file = root.join("not-a-directory");
    std::fs::write(&file, b"").unwrap();
    let out = run(&file.join("data"), "zh-CN");
    // What this system says (Unix "Not a directory (os error 20)", Windows os error 183).
    let why = std::fs::create_dir_all(file.join("data")).unwrap_err();
    let expected = format!(
        "[startup] card: 本地邮件数据无法打开 | 查找本地邮件数据失败。{why} | - | 请完全退出 Waft，检查数据目录权限。如需从备份恢复，请先保留当前数据文件，再重新打开 Waft。"
    );
    assert!(out.lines().any(|l| l == expected), "expected {expected:?} in:\n{out}");
    std::fs::remove_dir_all(&root).ok();
}

/// Runs the sample mailbox (no data directory) with `--demo <demo>` in `lang` and returns what
/// it printed, once it quit by itself.
fn run_demo(demo: &str, lang: &str) -> String {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--lang", lang, "--theme", "light", "--demo", demo])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the app");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            panic!("--demo {demo} did not finish within a minute");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    println!("{out}{err}");
    assert!(status.success(), "the client failed: {status}");
    format!("{out}{err}")
}

/// `AppErrorBoundary` (src/startup.rs `guard_render`): the mail window's drawing panics; the
/// window shows the card with the panic's message instead of going away, the panic is logged
/// as the app logs it ("Waft render error: …"), and 重新加载, clicked where it is drawn, draws
/// the window again.
#[test]
fn a_window_that_fails_to_draw_shows_the_error_card_and_reloads() {
    let message = "deliberate failure (--demo render-error-check)";
    for (lang, title, reload) in [("zh-CN", "界面渲染遇到异常", "重新加载"), ("en", "The interface encountered an error", "Reload")] {
        let out = run_demo("render-error-check", lang);
        let card = format!("[render-error] card: {title} | {message} | {reload}");
        assert!(out.lines().any(|l| l == card), "expected {card:?} in:\n{out}");
        assert!(out.lines().any(|l| l == format!("Waft render error: {message}")), "the failure was not logged:\n{out}");
        let again = format!("[render-error] after {reload}: the window draws itself again");
        assert!(out.lines().any(|l| l == again), "expected {again:?} in:\n{out}");
    }
}
