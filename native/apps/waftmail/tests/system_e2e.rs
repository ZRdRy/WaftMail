//! The app's system integration end to end (src/system): the release binary run with
//! `--demo system-…` (src/system/demo.rs) on a new data directory, checked by what it prints.
//! The main menu and its Edit items' state, the sign-in notch's layout and its buttons,
//! closing to the background and coming back, one instance per data directory, the window's
//! place between runs, new-mail notifications and the click on one, the permission row's
//! buttons, the menu bar item, its menu and the Dock.
//!
//! Nothing is registered on the machine: notifications go to a file (`WAFT_NOTIFY_LOG`), the
//! login item to the data directory (src/system/autostart.rs), and the menu bar item and the
//! windows go when each run quits. The windows open on the screen for the length of a run, one
//! run at a time.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

/// One app on screen at a time: the checks depend on which window is in front.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn app() -> Command {
    Command::new(env!("CARGO_BIN_EXE_waftmail-native"))
}

fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("waft-system-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Runs the app to the end (or kills it after `limit`) and returns its `system:` lines.
/// The sample mailbox's first conversation as `--seed` writes it (its id in the database is
/// the account's and the fixture's together; the bare `t01` names it only in sample mode).
const SEEDED_T01: &str = "acct-personal:th:t01";

fn run(args: &[&str], envs: &[(&str, &Path)], limit: Duration) -> Vec<String> {
    let mut command = app();
    command.args(args).stdout(Stdio::piped()).stderr(Stdio::null());
    for (key, value) in envs {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("start the app");
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let started = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the app did not finish within {limit:?}: {args:?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(100));
    let lines: Vec<String> = rx.try_iter().filter_map(|l| l.strip_prefix("system: ").map(str::to_owned)).collect();
    eprintln!("{args:?}:\n  {}", lines.join("\n  "));
    lines
}

fn line<'a>(lines: &'a [String], prefix: &str) -> &'a str {
    lines.iter().find(|l| l.starts_with(prefix)).unwrap_or_else(|| panic!("no `{prefix}` in {lines:#?}"))
}

#[cfg(target_os = "macos")]
#[test]
fn the_main_menu_is_the_shipping_apps() {
    let _serial = serial();
    let lines = run(&["--demo", "system-menu"], &[], Duration::from_secs(30));
    // Tauri 2's default menu (muda's predefined items): title, modifiers, key, AppKit action.
    // AppKit adds its own entries (AutoFill, Dictation, Emoji & Symbols, alternates, the
    // window list) as it does to the shipping app's menu; only the menu's own are checked.
    let expected = [
        "# Waft",
        "About Waft|||showAbout:",
        "---",
        "Services|||submenuAction:",
        "---",
        "Hide Waft|⌘|H|hide:",
        "Hide Others|⌥⌘|H|hideOtherApplications:",
        "---",
        "Quit Waft|⌘|Q|handleGPUIMenuItem:",
        "# File",
        "Close Window|⌘|W|performClose:",
        "# Edit",
        "Undo|⌘|Z|handleGPUIMenuItem:",
        "Redo|⇧⌘|Z|handleGPUIMenuItem:",
        "---",
        "Cut|⌘|X|cut:",
        "Copy|⌘|C|copy:",
        "Paste|⌘|V|paste:",
        "Select All|⌘|A|selectAll:",
        "# View",
        "Toggle Full Screen|⌃⌘|F|toggleFullScreen:",
        "# Window (window)",
        "Minimize|⌘|M|performMiniaturize:",
        "Zoom|||performZoom:",
        "---",
        "Close Window|⌘|W|performClose:",
        "# Help (help)",
    ];
    let menu: Vec<&str> = lines.iter().filter_map(|l| l.strip_prefix("menu ")).collect();
    let mut at = 0;
    for want in expected {
        match menu[at..].iter().position(|l| *l == want) {
            Some(found) => at += found + 1,
            None => panic!("`{want}` missing or out of order in {menu:#?}"),
        }
    }
}

/// ⌘Q right after typing in a compose window (opened by the menu bar item's 写新邮件), before
/// the window's own autosave: the compose window closes as its close button closes it, its
/// draft is stored, and the app quits. A later launch finds the draft.
#[cfg(target_os = "macos")]
#[test]
fn quitting_keeps_what_was_just_typed_in_a_compose_window() {
    let _serial = serial();
    let dir = data_dir("quit-drafts");
    let lines = run(&["--data-dir", dir.to_str().unwrap(), "--seed", "--demo", "system-quit-keeps-drafts"], &[], Duration::from_secs(60));
    let id = line(&lines, "quit draft ")["quit draft ".len()..].to_owned();
    assert!(!id.is_empty(), "the compose window has a draft id: {lines:#?}");
    let lines = run(&["--data-dir", dir.to_str().unwrap(), "--demo", &format!("system-draft:{id}")], &[], Duration::from_secs(60));
    assert_eq!(line(&lines, "draft stored "), "draft stored Some(\"Kept on quit\")");
    let _ = std::fs::remove_dir_all(&dir);
}

/// main_window.rs lets the hidden window go 120 s after it was hidden (1 s here, by the same
/// variable). Here its GPU surfaces go and the view stays, so it comes back as it was: by
/// show_main and by GPUI's own activate, the drawable is window-sized again and the window
/// looks as it did before it was hidden. Shown again within the wait, nothing is let go. 15 s
/// after hiding, the database is trimmed (App.tsx's `trimMemory`).
#[cfg(target_os = "macos")]
#[test]
fn the_hidden_window_lets_its_surfaces_go_and_comes_back_whole() {
    let _serial = serial();
    let dir = data_dir("slim");
    let shots = dir.with_extension("shots");
    let _ = std::fs::remove_dir_all(&shots);
    std::fs::create_dir_all(&shots).unwrap();
    let lines = run(
        &["--data-dir", dir.to_str().unwrap(), "--seed", "--select", SEEDED_T01, "--demo", "system-slim"],
        &[("WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS", Path::new("1")), ("WAFT_SLIM_SHOTS", &shots)],
        Duration::from_secs(90),
    );
    let shown = line(&lines, "slim shown drawable ")["slim shown drawable ".len()..].to_owned();
    assert!(shown != "1x1" && shown != "none", "the shown window draws into a window-sized drawable: {shown}");
    let hidden: Vec<&String> = lines.iter().filter(|l| l.starts_with("slim hidden ")).collect();
    assert_eq!(hidden.len(), 2, "{lines:#?}");
    for line in hidden {
        assert_eq!(line, "slim hidden slim true drawable 1x1", "after the wait the hidden window has let go");
    }
    for way in ["show", "activate"] {
        let back = line(&lines, &format!("slim back by {way} "));
        let start = format!("slim back by {way} slim false drawable {shown} differs ");
        assert!(back.starts_with(&start), "back by {way}, sized as before: {back}");
        let changed: f64 = back[start.len()..].trim_end_matches('%').parse().unwrap_or_else(|_| panic!("no window shot to compare: {back}"));
        assert!(changed < 2.0, "back by {way}, the window looks as it did before it was hidden ({changed}% of pixels changed)");
    }
    assert_eq!(line(&lines, "slim shown in time "), format!("slim shown in time slim false drawable {shown}"));
    // The earlier hidings were shown again within 15 s; this one wasn't.
    assert_eq!(line(&lines, "slim trimmed after 15s "), "slim trimmed after 15s 1", "the database is trimmed once, 15 s after hiding");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&shots);
}

/// The Edit menu as AppKit validates it, the way WebKit enables the shipping app's: Select
/// All only with nothing selected; Copy with a mail body's selection; Paste in a field; Cut,
/// Copy and Paste with text selected in it; Undo after typing in the compose body and Redo
/// after ⌘Z. The window is named to the app, so this holds whoever has the focus.
#[cfg(target_os = "macos")]
#[test]
fn the_edit_menu_is_enabled_as_webkit_enables_it() {
    let _serial = serial();
    let dir = data_dir("edit-menu");
    let lines = run(&["--data-dir", dir.to_str().unwrap(), "--seed", "--select", SEEDED_T01, "--demo", "system-edit-menu"], &[], Duration::from_secs(60));
    assert_eq!(line(&lines, "edit nothing "), "edit nothing Undo=0 Redo=0 Cut=0 Copy=0 Paste=0 Select All=1");
    assert_eq!(line(&lines, "edit body selection "), "edit body selection true Undo=0 Redo=0 Cut=0 Copy=1 Paste=0 Select All=1");
    assert_eq!(line(&lines, "edit field "), "edit field Undo=0 Redo=0 Cut=0 Copy=0 Paste=1 Select All=1");
    assert_eq!(line(&lines, "edit field selection "), "edit field selection Undo=0 Redo=0 Cut=1 Copy=1 Paste=1 Select All=1");
    assert_eq!(line(&lines, "edit body typed "), "edit body typed Undo=1 Redo=0 Cut=0 Copy=0 Paste=1 Select All=1");
    assert_eq!(line(&lines, "edit body undone "), "edit body undone Undo=0 Redo=1 Cut=0 Copy=0 Paste=1 Select All=1");
    let _ = std::fs::remove_dir_all(&dir);
}

/// notch.m's numbers: a 24 point margin, 68 points below the housing, at least 372 wide,
/// 12 point ears; without a housing a band as high as the menu bar (24 to 30 points). The
/// button is a 30 point capsule at least 84 wide, 20 points in from the right.
#[cfg(target_os = "macos")]
#[test]
fn the_sign_in_notch_is_laid_out_as_notch_m_lays_it_out() {
    let _serial = serial();
    let none = PathBuf::from("0");
    let lines = run(&["--demo", "system-notch-preview"], &[("WAFT_DEMO_STEP", &none)], Duration::from_secs(60));
    let nums = |text: &str, key: &str| -> Vec<f64> {
        let rest = &text[text.find(key).unwrap() + key.len()..];
        let list = &rest[rest.find('[').unwrap() + 1..rest.find(']').unwrap()];
        list.split(',').map(|n| n.trim().trim_matches('"').parse().unwrap()).collect()
    };
    let mut seen = 0;
    for l in lines.iter().filter(|l| l.starts_with("notch notch ") || l.starts_with("notch no-notch ")) {
        let notch = l.starts_with("notch notch ");
        let (screen_w, screen_h, notch_w, band) = if notch { (1512., 982., 185., 32.) } else { (1920., 1080., 0., 24.) };
        let width = f64::max(372., notch_w + 64.);
        let height = band + 68.;
        let panel = nums(l, "panel ");
        assert_eq!(panel, [screen_w / 2. - width / 2. - 36., screen_h - height - 24., width + 72., height + 24.], "{l}");
        assert_eq!(nums(l, "shape "), [width + 24., height], "{l}");
        let button = nums(l, "button ");
        assert!(button[2] >= 84. && button[3] == 30., "{l}");
        assert_eq!(button[0] + button[2], panel[2] / 2. + width / 2. - 20., "{l}");
        // Centred on the content's middle line: the top, less the band, half the content and 4.
        assert_eq!(button[1], panel[3] - band - 34. + 4. - 15., "{l}");
        seen += 1;
    }
    // Two layouts, a code and a link, six languages.
    assert_eq!(seen, 24);
    // Every language has its own words for the notch.
    for kind in ["code", "link"] {
        let words: std::collections::HashSet<&str> = lines
            .iter()
            .filter(|l| l.starts_with(&format!("notch notch {kind} ")))
            .map(|l| &l[l.find("words").unwrap()..])
            .collect();
        assert!(words.len() >= 5, "{kind}: {words:#?}");
    }
    // Each layout was put on screen for its screenshot.
    assert_eq!(lines.iter().filter(|l| l.starts_with("notch pinned ")).count(), 8);
}

#[test]
fn closing_the_window_keeps_waft_running_and_the_dock_brings_it_back() {
    let _serial = serial();
    let dir = data_dir("close");
    let lines = run(&["--data-dir", dir.to_str().unwrap(), "--seed", "--demo", "system-close"], &[], Duration::from_secs(60));
    // 关闭窗口后继续在后台收信 is on by default on the Mac and Windows.
    if cfg!(target_os = "linux") {
        return;
    }
    assert_eq!(line(&lines, "close "), "close lets the window close false shown false");
    assert_eq!(line(&lines, "reopened "), "reopened shown true");
    let _ = std::fs::remove_dir_all(&dir);
}

fn wait_for(path: &Path, limit: Duration) {
    let started = Instant::now();
    while !path.exists() {
        assert!(started.elapsed() < limit, "{} never appeared", path.display());
        std::thread::sleep(Duration::from_millis(100));
    }
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_second_launch_on_the_same_data_directory_hands_over_to_the_first() {
    let _serial = serial();
    let dir = data_dir("single");
    let mut first = app().args(["--data-dir", dir.to_str().unwrap(), "--seed"]).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
    let stderr = first.stderr.take().unwrap();
    let first = Running(first);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    wait_for(&dir.join("native-instance"), Duration::from_secs(30));
    let heard = |wish: &str| {
        let want = format!("another launch on this data directory ({wish})");
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if let Ok(line) = rx.recv_timeout(Duration::from_millis(200)) {
                if line.contains(&want) {
                    return true;
                }
            }
        }
        false
    };
    for (extra, wish) in [(None, "show"), (Some("--minimized"), "background")] {
        let mut args = vec!["--data-dir", dir.to_str().unwrap()];
        args.extend(extra);
        let started = Instant::now();
        let second = app().args(&args).stdout(Stdio::null()).output().unwrap();
        assert!(second.status.success(), "{second:?}");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(String::from_utf8_lossy(&second.stderr).contains("already running on this data directory"), "{second:?}");
        assert!(heard(wish), "the first instance did not hear the {wish} launch");
    }
    drop(first);
    let _ = std::fs::remove_dir_all(&dir);
}

fn set_ui_value(dir: &Path, key: &str, value: &str) {
    let sql = format!(
        "INSERT INTO kv_settings (key, value_json) VALUES ('ui.{key}', '\"{value}\"') ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json;"
    );
    let done = Command::new("sqlite3").arg(dir.join("waftmail.sqlite")).arg(sql).output().expect("sqlite3");
    assert!(done.status.success(), "{done:?}");
}

#[test]
fn the_window_opens_where_it_was_on_a_screen_that_is_there() {
    let _serial = serial();
    let dir = data_dir("frame");
    let d = dir.to_str().unwrap();
    let first = run(&["--data-dir", d, "--seed", "--demo", "system-frame"], &[], Duration::from_secs(60));
    let centred = line(&first, "frame ").to_owned();
    assert!(centred.starts_with("frame windowed ") && centred.ends_with(" 1280 820"), "{centred}");
    // Kept, and opened there again.
    let again = run(&["--data-dir", d, "--demo", "system-frame"], &[], Duration::from_secs(60));
    assert_eq!(line(&again, "frame "), centred);
    // A place on this screen.
    set_ui_value(&dir, "native.window.main.frame", "windowed 100 200 1000 700");
    let moved = run(&["--data-dir", d, "--demo", "system-frame"], &[], Duration::from_secs(60));
    assert_eq!(line(&moved, "frame "), "frame windowed 100 200 1000 700");
    // A place on a screen that is gone: centred again.
    set_ui_value(&dir, "native.window.main.frame", "windowed 20000 200 1000 700");
    let gone = run(&["--data-dir", d, "--demo", "system-frame"], &[], Duration::from_secs(60));
    assert_eq!(line(&gone, "frame "), centred);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Says something on the test's own output even when the test passes (libtest keeps only
/// `print!` output of passing tests to itself).
fn note(text: &str) {
    use std::io::Write as _;
    let _ = writeln!(std::io::stderr(), "note: {text}");
}

/// The rule with "a Waft window is in front" told to the app (so it holds whoever has the
/// focus): in front, nothing; hidden, one notification; a click opens its conversation. Then
/// the rule once more with the window really in front, when macOS lets it come forward;
/// when another app keeps the focus, that is said on the test's output.
#[test]
fn new_mail_is_announced_only_in_the_background_and_a_click_opens_it() {
    let _serial = serial();
    let dir = data_dir("notify");
    let log = dir.with_extension("notify.jsonl");
    let _ = std::fs::remove_file(&log);
    let lines = run(&["--data-dir", dir.to_str().unwrap(), "--seed", "--demo", "system-notify"], &[("WAFT_NOTIFY_LOG", &log)], Duration::from_secs(60));
    assert_eq!(line(&lines, "notify in front "), "notify in front 0");
    assert_eq!(line(&lines, "notify hidden "), "notify hidden 1");
    let body = line(&lines, "notify body ");
    assert!(body.starts_with("notify body Some(String(\"你有新邮件。\")) thread Some("), "{body}");
    let thread = body[body.find("thread Some(\"").unwrap() + 13..].trim_end_matches("\")").to_owned();
    assert_eq!(line(&lines, "notify opened "), format!("notify opened Some(\"{thread}\") shown true"));
    let really = line(&lines, "notify really in front ");
    if really.starts_with("notify really in front active true") {
        assert_eq!(really, "notify really in front active true shown 0");
    } else {
        assert!(really.starts_with("notify really in front active false frontmost "), "{really}");
        note(&format!(
            "new_mail_is_announced_only_in_the_background_and_a_click_opens_it: the check with the window really in front did not run; macOS kept {} in front",
            &really["notify really in front active false frontmost ".len()..]
        ));
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&log);
}

/// NotificationPermissionRow's buttons, clicked where they are drawn, against the recording
/// notifier: 允许通知 asks the system once, the row turns to 系统已允许 and the button goes;
/// 打开系统通知设置 opens the settings. No system prompt and no System Settings.
#[test]
fn the_permission_rows_buttons_ask_and_open_the_settings() {
    let _serial = serial();
    let dir = data_dir("permission");
    let log = dir.with_extension("permission.jsonl");
    let _ = std::fs::remove_file(&log);
    let undecided = PathBuf::from("notDetermined");
    let lines = run(
        &["--data-dir", dir.to_str().unwrap(), "--seed", "--demo", "system-permission-row"],
        &[("WAFT_NOTIFY_LOG", &log), ("WAFT_NOTIFY_PERMISSION", &undecided)],
        Duration::from_secs(60),
    );
    assert_eq!(line(&lines, "permission row "), "permission row Some(NotDetermined) allow true open true");
    assert_eq!(line(&lines, "permission after allow "), "permission after allow Some(Allowed) pending false allow false open true");
    assert_eq!(line(&lines, "permission open failed "), "permission open failed false");
    assert_eq!(line(&lines, "permission asked "), r#"permission asked {"asked":"permission"} {"asked":"open_settings"}"#);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&log);
}

/// The live notch panel's button, clicked: 复制 puts the code on the clipboard, marked for
/// clipboard managers to skip, says 已复制 and folds the panel 1.1 s later; 打开链接 opens
/// the link and folds it at once. The clipboard is put back as it was; the link (a loopback
/// address) is recorded rather than opened.
#[cfg(target_os = "macos")]
#[test]
fn the_notch_buttons_copy_the_code_and_open_the_link() {
    let _serial = serial();
    let lines = run(&["--demo", "system-notch-buttons"], &[], Duration::from_secs(60));
    assert_eq!(line(&lines, "notch code word "), "notch code word 复制");
    assert_eq!(line(&lines, "notch copy clicked "), "notch copy clicked true word 已复制 clipboard 482915 (concealed)");
    let folded: f64 = line(&lines, "notch folded after copy ")["notch folded after copy ".len()..].trim_end_matches('s').parse().unwrap();
    assert!((0.9..2.5).contains(&folded), "folded {folded}s after 复制 (notch.m: 1.1 s)");
    assert_eq!(line(&lines, "notch link word "), "notch link word Open Link");
    assert_eq!(line(&lines, "notch open clicked "), "notch open clicked true");
    let folded: f64 = line(&lines, "notch folded after open ")["notch folded after open ".len()..].trim_end_matches('s').parse().unwrap();
    assert!(folded < 1.5, "folded {folded}s after 打开链接 (notch.m: at once, then the fold animation)");
    assert_eq!(line(&lines, "notch opened "), "notch opened https://127.0.0.1:9/waft-notch-test");
}

#[cfg(target_os = "macos")]
#[test]
fn the_menu_bar_item_shows_the_unread_count_and_the_dock_icon_follows_the_window() {
    let _serial = serial();
    let dir = data_dir("menu-bar");
    let on = PathBuf::from("1");
    let lines = run(
        &["--data-dir", dir.to_str().unwrap(), "--seed", "--demo", "system-menu-bar"],
        &[("WAFT_DOCK_BADGE", &on)],
        Duration::from_secs(60),
    );
    let item = line(&lines, "menu bar item ");
    assert!(item.starts_with("menu bar item true unread "), "{item}");
    let unread: u64 = item["menu bar item true unread ".len()..].split(' ').next().unwrap().parse().unwrap();
    assert!(unread > 0, "the sample mailbox has unread mail: {item}");
    assert_eq!(line(&lines, "dock badge "), format!("dock badge \"{unread}\""));
    assert_eq!(line(&lines, "bubble "), "bubble true");
    // With the item in view the Dock icon goes once the window is closed; a full menu bar
    // keeps it.
    let in_view = item.ends_with("in view Some(true)");
    assert_eq!(line(&lines, "after close "), format!("after close dock hidden {in_view}"));
    // 打开 Waft and 写新邮件, chosen in the item's menu as a click chooses them.
    assert_eq!(line(&lines, "chose open "), "chose open true");
    assert_eq!(line(&lines, "after show "), "after show dock hidden false window shown true");
    assert_eq!(line(&lines, "chose compose "), "chose compose true");
    assert_eq!(line(&lines, "compose windows "), "compose windows 1");
    let _ = std::fs::remove_dir_all(&dir);
}

fn mail(id: &str, subject: &str, minutes_ago: i64) -> Vec<u8> {
    let date = (chrono::Utc::now() - chrono::Duration::minutes(minutes_ago)).to_rfc2822();
    format!(
        "From: Sender <sender@example.test>\r\nTo: idle@example.test\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nAbout {subject}.\r\n"
    )
    .into_bytes()
}

/// The process's CPU time so far, in seconds (`ps -o time`: [[h:]m:]s.ss).
fn cpu_seconds(pid: u32) -> f64 {
    let out = Command::new("ps").args(["-o", "time=", "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().split(':').fold(0., |total, part| total * 60. + part.trim().parse::<f64>().unwrap_or(0.))
}

fn cpu_percent(pid: u32) -> f64 {
    let out = Command::new("ps").args(["-o", "%cpu=", "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(-1.)
}

/// Closed to the background with an account on a loopback IMAP server: the app keeps its
/// IDLE open and keeps syncing (new mail arrives and is announced), and otherwise does
/// nearly nothing. `WAFT_IDLE_SECS` sets how long the idle stretch is measured (30 s by
/// default; the report's figure is from 300).
#[test]
fn mail_keeps_syncing_in_the_background_and_the_app_idles() {
    use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};
    const PASSWORD: &str = "loopback-app-password";
    let _serial = serial();
    let root = data_dir("background");
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    let servers = tokio::runtime::Runtime::new().unwrap();
    let mut inbox = ImapFolder::new("INBOX", "", 51);
    inbox.add(mail("first@example.test", "First", 30), &[]);
    inbox.add(mail("second@example.test", "Second", 20), &[r"\Seen"]);
    let folders = vec![
        inbox,
        ImapFolder::new("Sent", r"\Sent", 52),
        ImapFolder::new("Drafts", r"\Drafts", 53),
        ImapFolder::new("Trash", r"\Trash", 54),
        ImapFolder::new("Junk", r"\Junk", 55),
        ImapFolder::new("Archive", r"\Archive", 56),
    ];
    let imap = servers.block_on(MockImap::start(&tls, "idle@example.test", PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, "idle@example.test", PASSWORD));
    let log = root.join("notify.jsonl");
    let demo = format!("system-background:{}:{}", imap.addr.port(), smtp.addr.port());
    let mut child = app()
        .args(["--data-dir", root.join("data").to_str().unwrap(), "--lang", "zh-CN", "--demo", &demo])
        .env("SSL_CERT_FILE", &ca)
        .env("WAFT_NOTIFY_LOG", &log)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let pid = child.id();
    let _running = Running(child);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let started = Instant::now();
    loop {
        let line = rx.recv_timeout(Duration::from_secs(90)).expect("the demo stopped talking");
        eprintln!("{line}");
        assert!(!line.contains("failed"), "{line}");
        if line == "system: background hidden true" {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(90));
    }
    // Hidden, and still waiting on the server for new mail.
    let started = Instant::now();
    while imap.idling.load(std::sync::atomic::Ordering::SeqCst) == 0 {
        assert!(started.elapsed() < Duration::from_secs(60), "the app never went into IDLE");
        std::thread::sleep(Duration::from_millis(200));
    }
    let secs: u64 = std::env::var("WAFT_IDLE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
    let before = cpu_seconds(pid);
    let mut samples = Vec::new();
    let measured = Instant::now();
    while measured.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_secs(5));
        samples.push(cpu_percent(pid));
    }
    let used = cpu_seconds(pid) - before;
    let share = 100. * used / measured.elapsed().as_secs_f64();
    let peak = samples.iter().cloned().fold(0., f64::max);
    eprintln!("idle in the background: {:.0}s, {used:.2}s of CPU ({share:.2}% of one core), ps %cpu samples every 5s peak {peak:.1}: {samples:?}", measured.elapsed().as_secs_f64());
    assert!(share < 1.0, "{share:.2}% of a core while idle in the background");
    // New mail while hidden: synced through IDLE and announced.
    assert!(!log.exists(), "nothing was announced before new mail came");
    imap.deliver_to_inbox(mail("third@example.test", "Third", 0));
    let started = Instant::now();
    let text = loop {
        if let Ok(text) = std::fs::read_to_string(&log) {
            if !text.trim().is_empty() {
                break text;
            }
        }
        assert!(started.elapsed() < Duration::from_secs(60), "new mail was not announced");
        std::thread::sleep(Duration::from_millis(200));
    };
    eprintln!("announced after {:.1}s: {}", started.elapsed().as_secs_f64(), text.trim());
    let notice: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(notice["title"], "Waft");
    assert_eq!(notice["body"], "你有新邮件。");
    assert!(notice["thread"].is_string());
    let _ = std::fs::remove_dir_all(&root);
}
