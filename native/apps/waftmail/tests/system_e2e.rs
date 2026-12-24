//! The app's system integration end to end (src/system): the release binary run with
//! `--demo system-…` (src/system/demo.rs) on a new data directory, checked by what it prints.
//! The main menu and its Edit items' state, the sign-in notch's layout and its buttons,
//! closing to the background and coming back, the hidden window let go and built again, one
//! instance per data directory, the window's place between runs, new-mail notifications and
//! the click on one, the permission row's buttons, the menu bar item, its menu and the Dock.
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
    Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
}

fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("waft-system-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Runs the app to the end (or kills it after `limit`) and returns its `system:` lines.
/// The sample mailbox's first conversation as `--seed` writes it (its id in the database is
/// the account's and the fixture's together; the bare `t01` names it only in sample mode).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SEEDED_T01: &str = "acct-personal:th:t01";

fn run(args: &[&str], envs: &[(&str, &Path)], limit: Duration) -> Vec<String> {
    let mut command = app();
    // The app's own log goes next to its data directory, for when a check fails.
    let log = args.iter().position(|a| *a == "--data-dir").and_then(|i| args.get(i + 1)).map(|dir| format!("{dir}.stderr"));
    let stderr = log.as_ref().and_then(|path| std::fs::File::create(path).ok()).map_or(Stdio::null(), Stdio::from);
    command.args(args).stdout(Stdio::piped()).stderr(stderr);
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
    eprintln!("{args:?} (log {log:?}):\n  {}", lines.join("\n  "));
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
/// variable) and builds it again when it is asked for. The window is closed and its view
/// dropped; the Dock, 打开 Waft in the menu bar item's menu and a click on a notification each
/// build it again in its place, showing what it showed (the mailbox, the conversation, the
/// list's and the letter's scroll, as releasedView.ts hands them over), looking as it did. An
/// open dialog and a compose window hold it; 写新邮件 builds it out of sight; shown again
/// within the wait, nothing is let go. 15 s after hiding the database is trimmed (App.tsx's
/// `trimMemory`), waited for as it happens.
#[cfg(target_os = "macos")]
#[test]
fn the_hidden_window_is_let_go_and_built_again_as_it_was() {
    let _serial = serial();
    let dir = data_dir("release");
    let shots = dir.with_extension("shots");
    let log = dir.with_extension("notify.jsonl");
    let _ = std::fs::remove_dir_all(&shots);
    let _ = std::fs::remove_file(&log);
    std::fs::create_dir_all(&shots).unwrap();
    let lines = run(
        &["--data-dir", dir.to_str().unwrap(), "--seed", "--lang", "zh-CN", "--demo", "system-release"],
        &[("WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS", Path::new("1")), ("WAFT_RELEASE_SHOTS", &shots), ("WAFT_NOTIFY_LOG", &log)],
        Duration::from_secs(240),
    );
    let before = line(&lines, "release before ")["release before ".len()..].to_owned();
    assert!(before.contains("account Some(") && before.contains("selected Some("), "the window was moved somewhere: {before}");
    assert_eq!(line(&lines, "release let go "), "release let go true windows 0 view alive Some(false)", "the window and its view are gone");
    assert_eq!(line(&lines, "release held view "), format!("release held view {before}"), "it handed over what it showed");
    assert_eq!(line(&lines, "release trimmed "), "release trimmed true 1", "the database is trimmed once, 15 s after hiding");
    assert_eq!(line(&lines, "release back by dock "), format!("release back by dock true shown true {before}"));
    assert_eq!(
        line(&lines, "release frame after ")["release frame after ".len()..],
        line(&lines, "release frame before ")["release frame before ".len()..],
        "built again where it was"
    );
    let mut active = [false; 2];
    let mut painted = 0;
    for (i, name) in ["before", "dock"].into_iter().enumerate() {
        let shot = line(&lines, &format!("release shot {name} "));
        active[i] = shot.ends_with(" active true");
        painted += usize::from(shot.contains(" painted true "));
        assert!(shot.contains(" painted true "), "the mail body must be visible in both shots: {shot}");
    }
    let changed = line(&lines, "release dock differs ")["release dock differs ".len()..].to_owned();
    let changed: f64 = changed.trim_end_matches('%').parse().unwrap_or_else(|_| panic!("no window shot to compare: {changed}"));
    let grid = lines.iter().find_map(|s| s.strip_prefix("release dock ")?.split_once(" changed pixels in 4x4 grid ")).expect("dock grid");
    let bins: [[usize; 4]; 4] = serde_json::from_str(grid.1).expect("4x4 pixel counts");
    use std::io::Write as _;
    let (width, height) = grid.0.split_once('x').expect("dock screenshot size");
    let (width, height) = (width.parse::<u32>().unwrap(), height.parse::<u32>().unwrap());
    let fraction = bins.iter().flatten().sum::<usize>() as f64 * 100.0 / (width as f64 * height as f64);
    assert_eq!(format!("{fraction:.2}"), format!("{changed:.2}"), "grid and full screenshot disagree");
    let _ = writeln!(
        std::io::stdout(),
        "[system-e2e] Dock {width}x{height} painted {painted}/2, active {active:?}, changed {changed:.2}%, 4x4 {bins:?}"
    );
    let geometry = ["before", "dock"].map(|name| {
        let prefix = format!("release geometry {name} ");
        let values: [i32; 6] = serde_json::from_str(&line(&lines, &prefix)[prefix.len()..]).expect("painted reader geometry");
        let _ = writeln!(std::io::stdout(), "[system-e2e] reader {name} {values:?}");
        values
    });
    // Both shots show the sample mailbox only. Kept where CI publishes screenshots, so a
    // difference seen on a runner alone (runs 50265716472 and 50479790974, 10.68% each) can
    // be looked at.
    if changed >= 2.0 {
        if let Some(kept) = std::env::var_os("WAFT_FAILED_SHOTS").map(PathBuf::from) {
            let _ = std::fs::create_dir_all(&kept);
            for name in ["before", "dock"] {
                let _ = std::fs::copy(shots.join(format!("{name}.png")), kept.join(format!("window-rebuild-{name}.png")));
            }
        }
    }
    assert!(changed < 2.0, "built again, the window looks as it did ({changed}% of pixels changed)");
    assert_eq!(geometry[0], geometry[1], "painted body origin, size, scroll and extent after Dock restore");
    assert_eq!(line(&lines, "release menu bar let go "), "release menu bar let go true chose open true");
    assert_eq!(line(&lines, "release back by menu bar "), format!("release back by menu bar true shown true {before}"));
    let notified = line(&lines, "release back by notification ");
    let wanted = &notified[notified.find("wanted ").unwrap() + 7..notified.find(" selected ").unwrap()];
    assert!(wanted.starts_with("Some("), "a notification named its conversation: {notified}");
    assert_eq!(notified, format!("release back by notification true true wanted {wanted} selected {wanted} shown true"));
    assert_eq!(line(&lines, "release held by "), "release held by [\"overlayOpen\"] window there true", "an open dialog holds it");
    assert_eq!(line(&lines, "release after the dialog let go "), "release after the dialog let go true");
    assert_eq!(line(&lines, "release chose compose "), "release chose compose true");
    let compose = line(&lines, "release compose ");
    assert!(compose.starts_with("release compose true built 4 ") && compose.ends_with(" main shown false"), "写新邮件 builds it out of sight: {compose}");
    assert_eq!(line(&lines, "release with compose "), "release with compose window there true holds [\"composing\"]");
    assert_eq!(line(&lines, "release after compose let go "), "release after compose let go true");
    assert_eq!(line(&lines, "release shown in time "), "release shown in time let go 0 shown true");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&shots);
    let _ = std::fs::remove_file(&log);
}

/// A message sent with 撤销发送's five seconds, the window let go before it went out: the
/// send goes out on time from the core, the server gets it once, and its result is shown once,
/// in the window built again, and not again after that.
#[cfg(target_os = "macos")]
#[test]
fn a_send_goes_out_while_the_window_is_away_and_is_told_once() {
    use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};
    const PASSWORD: &str = "loopback-app-password";
    let _serial = serial();
    let root = data_dir("release-send");
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    let servers = tokio::runtime::Runtime::new().unwrap();
    let mut inbox = ImapFolder::new("INBOX", "", 61);
    inbox.add(mail("first@example.test", "First", 30), &[]);
    let folders = vec![
        inbox,
        ImapFolder::new("Sent", r"\Sent", 62),
        ImapFolder::new("Drafts", r"\Drafts", 63),
        ImapFolder::new("Trash", r"\Trash", 64),
        ImapFolder::new("Junk", r"\Junk", 65),
        ImapFolder::new("Archive", r"\Archive", 66),
    ];
    let imap = servers.block_on(MockImap::start(&tls, "idle@example.test", PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, "idle@example.test", PASSWORD));
    let demo = format!("system-release-send:{}:{}", imap.addr.port(), smtp.addr.port());
    let data = root.join("data");
    let lines = run(
        &["--data-dir", data.to_str().unwrap(), "--lang", "zh-CN", "--demo", &demo],
        &[("WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS", Path::new("1")), ("SSL_CERT_FILE", &ca)],
        Duration::from_secs(150),
    );
    assert!(!lines.iter().any(|l| l.contains("failed")), "{lines:#?}");
    assert_eq!(line(&lines, "send queued "), "send queued true countdown true", "sent with the countdown showing");
    assert_eq!(line(&lines, "send let go "), "send let go true result kept true 1", "let go before it went out; the result kept");
    let back = line(&lines, "send back ");
    assert!(back.starts_with("send back kept 0 toasts ["), "{back}");
    let toasts: Vec<&str> = back["send back kept 0 toasts [".len()..].trim_end_matches(']').split(", ").filter(|t| !t.is_empty()).collect();
    assert_eq!(toasts.len(), 1, "the window built again tells how the send ended, once: {back}");
    assert_eq!(line(&lines, "send again "), "send again true toasts []", "and not again after it is let go and built once more");
    assert_eq!(smtp.state.lock().unwrap().messages.len(), 1, "the server got the message once");
    let _ = std::fs::remove_dir_all(&root);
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
fn a_busy_profile_without_a_listener_is_not_opened_again() {
    let _serial = serial();
    let dir = data_dir("busy");
    std::fs::create_dir(&dir).unwrap();
    // Model the first launch after it takes the lock but before the listener
    // can answer. Even an empty profile must not get a database on this path.
    let lock = std::fs::File::create(dir.join("native-instance.lock")).unwrap();
    lock.try_lock().unwrap();
    let child = app().arg("--data-dir").arg(&dir).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
    let mut running = Running(child);
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = running.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "a busy profile must reject the second launch");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.code(), Some(1));
    assert!(BufReader::new(running.0.stderr.take().unwrap()).lines().map_while(Result::ok)
        .any(|line| line.contains("another Waft process still owns the data directory")));
    assert!(!dir.join("waftmail.sqlite").exists());
    assert!(!dir.join("native-instance").exists());
    drop(lock);
    std::fs::remove_dir_all(dir).unwrap();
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

/// 启动时最小化到后台, as a restart finds it: with the setting saved, a launch with no flags
/// keeps the main window out of sight (it is let go after the wait, which only a window that
/// was never on screen is), and a second launch, as the Dock or the tray's 打开 Waft does,
/// builds it and shows it.
#[test]
fn starting_minimized_from_settings_keeps_the_window_away_until_asked() {
    let _serial = serial();
    let dir = data_dir("minimized");
    let d = dir.to_str().unwrap();
    // The first run makes the mailbox; then the setting is saved as Settings saves it.
    run(&["--data-dir", d, "--seed", "--demo", "system-frame"], &[], Duration::from_secs(60));
    let mut settings = waftmail_core::models::AppSettings::default();
    settings.start_minimized = true;
    let db = rusqlite::Connection::open(dir.join("waftmail.sqlite")).expect("open the test database");
    db.execute(
        "INSERT INTO kv_settings (key, value_json) VALUES ('app_settings', ?1) ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        rusqlite::params![serde_json::to_string(&settings).unwrap()],
    )
    .expect("store the settings");
    drop(db);
    // Past the welcome, which would hold the window (tourActive).
    set_ui_value(&dir, "firstRun.intro", "1");
    set_ui_value(&dir, "firstRun.tour", "1");
    let mut first = app()
        .args(["--data-dir", d])
        .env("WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS", "2")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = first.stderr.take().unwrap();
    let _first = Running(first);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let heard = |want: &str, within: Duration| {
        let started = Instant::now();
        while started.elapsed() < within {
            if let Ok(line) = rx.recv_timeout(Duration::from_millis(200)) {
                eprintln!("{line}");
                if line.contains(want) {
                    return true;
                }
            }
        }
        false
    };
    assert!(heard("main window released in the background", Duration::from_secs(45)), "the window started minimized was not let go: it was on screen, or held");
    let second = app().args(["--data-dir", d]).stdout(Stdio::null()).output().unwrap();
    assert!(second.status.success(), "{second:?}");
    assert!(heard("another launch on this data directory (show)", Duration::from_secs(10)));
    assert!(heard("main window built again", Duration::from_secs(20)), "a second launch did not bring the window");
    drop(_first);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Stores a `ui.` value as the app saves one, between runs (the app is not running): through
/// rusqlite, as tests/support/db.rs reads, so no sqlite3 program is needed (Windows has none).
fn set_ui_value(dir: &Path, key: &str, value: &str) {
    let db = rusqlite::Connection::open(dir.join("waftmail.sqlite")).expect("open the test database");
    db.execute(
        "INSERT INTO kv_settings (key, value_json) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        rusqlite::params![format!("ui.{key}"), serde_json::Value::String(value.to_owned()).to_string()],
    )
    .expect("store the ui value");
}

/// A `ui.` value as the app kept it (the app is not running).
fn ui_value(dir: &Path, key: &str) -> Option<String> {
    let db = rusqlite::Connection::open(dir.join("waftmail.sqlite")).expect("open the test database");
    let json: String = db
        .query_row("SELECT value_json FROM kv_settings WHERE key = ?1", rusqlite::params![format!("ui.{key}")], |row| row.get(0))
        .ok()?;
    serde_json::from_str(&json).ok()
}

#[test]
fn the_window_opens_where_it_was_on_a_screen_that_is_there() {
    let _serial = serial();
    let dir = data_dir("frame");
    let d = dir.to_str().unwrap();
    let first = run(&["--data-dir", d, "--seed", "--demo", "system-frame"], &[], Duration::from_secs(60));
    let centred = line(&first, "frame ").to_owned();
    assert!(centred.starts_with("frame windowed ") && centred.ends_with(" 1280 820"), "{centred}; {}", line(&first, "place "));
    // Kept, and opened there again.
    let again = run(&["--data-dir", d, "--demo", "system-frame"], &[], Duration::from_secs(60));
    assert_eq!(line(&again, "frame "), centred);
    // A place on this screen.
    set_ui_value(&dir, "native.window.main.frame", "windowed 100 200 1000 700");
    let moved = run(&["--data-dir", d, "--demo", "system-frame"], &[], Duration::from_secs(60));
    assert_eq!(line(&moved, "frame "), "frame windowed 100 200 1000 700");
    // A place between two pixels (kept from a 2x screen): on a 1x screen AppKit widens such a
    // window to whole pixels; it still comes back the size it was kept at.
    set_ui_value(&dir, "native.window.main.frame", "windowed 100.5 200.5 1000 700");
    let between = run(&["--data-dir", d, "--demo", "system-frame"], &[], Duration::from_secs(60));
    let got = line(&between, "frame ").to_owned();
    assert!(got.ends_with(" 1000 700"), "{got}; {}", line(&between, "place "));
    // A place on a screen that is gone: centred again.
    set_ui_value(&dir, "native.window.main.frame", "windowed 20000 200 1000 700");
    let gone = run(&["--data-dir", d, "--demo", "system-frame"], &[], Duration::from_secs(60));
    assert_eq!(line(&gone, "frame "), centred);
    // The screen is kept with the place (where the system names its screens), and a place on
    // that screen opens there.
    let kept = ui_value(&dir, "native.window.main.frame").expect("the place was kept");
    let screen = kept.split_whitespace().find(|p| p.starts_with("screen="));
    note(&format!("kept place: {}", if screen.is_some() { "with its screen" } else { "without a screen" }));
    if cfg!(target_os = "macos") {
        assert!(screen.is_some(), "the Mac names its screens: {kept}");
        assert_eq!(line(&gone, "frame-screen "), "frame-screen kept");
    }
    if let Some(screen) = screen {
        set_ui_value(&dir, "native.window.main.frame", &format!("windowed 100 200 1000 700 {screen}"));
        let there = run(&["--data-dir", d, "--demo", "system-frame"], &[], Duration::from_secs(60));
        assert_eq!(line(&there, "frame "), "frame windowed 100 200 1000 700", "{}", line(&there, "place "));
    }
    // A place on a screen that is not plugged in now: where a place without a screen goes
    // (this one is on the main screen).
    set_ui_value(&dir, "native.window.main.frame", "windowed 100 200 1000 700 screen=0000000000000000000000000000c0de");
    let unplugged = run(&["--data-dir", d, "--demo", "system-frame"], &[], Duration::from_secs(60));
    assert_eq!(line(&unplugged, "frame "), "frame windowed 100 200 1000 700", "{}", line(&unplugged, "place "));
    let _ = std::fs::remove_dir_all(&dir);
    // An odd size, whose centre falls between pixels (x 319.5 on a 1920-wide screen): opened
    // at a whole point, as tao centres the desktop window, it is the size asked for.
    let odd = data_dir("frame-odd");
    let lines = run(&["--data-dir", odd.to_str().unwrap(), "--seed", "--size", "1281x821", "--demo", "system-frame"], &[], Duration::from_secs(60));
    let got = line(&lines, "frame ").to_owned();
    assert!(got.ends_with(" 1281 821"), "{got}; {}", line(&lines, "place "));
    let _ = std::fs::remove_dir_all(&odd);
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
    // In 简体中文 whatever the machine's language (a new data directory saves the language it
    // opens in, the system's unless --lang says).
    let lines = run(&["--data-dir", dir.to_str().unwrap(), "--seed", "--lang", "zh-CN", "--demo", "system-notify"], &[("WAFT_NOTIFY_LOG", &log)], Duration::from_secs(60));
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
/// clipboard managers to skip, says 已复制 and folds the panel 2.1 s later, even with the
/// pointer over it; 打开链接 opens the link and folds it at once. The clipboard is put back as it was; the link (a loopback
/// address) is recorded rather than opened.
#[cfg(target_os = "macos")]
#[test]
fn the_notch_buttons_copy_the_code_and_open_the_link() {
    let _serial = serial();
    let lines = run(&["--demo", "system-notch-buttons"], &[], Duration::from_secs(60));
    assert_eq!(line(&lines, "notch code word "), "notch code word 复制");
    assert_eq!(line(&lines, "notch copy clicked "), "notch copy clicked true word 已复制 clipboard 482915 (concealed)");
    let folded: f64 = line(&lines, "notch folded after copy ")["notch folded after copy ".len()..].trim_end_matches('s').parse().unwrap();
    assert!((2.0..3.0).contains(&folded), "folded {folded}s after 复制 (notch.m: kCopiedFor 2.1 s, then the fold)");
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
    let lines = run(&["--data-dir", dir.to_str().unwrap(), "--seed", "--demo", "system-menu-bar"], &[], Duration::from_secs(60));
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
    // The unread line opens the newest unread conversation (#108).
    assert_eq!(line(&lines, "unread before "), "unread before true");
    assert_eq!(line(&lines, "chose unread "), "chose unread true");
    assert_eq!(line(&lines, "unread opened "), "unread opened true");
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

/// The process's CPU time so far, in seconds (`ps -o time`: [[h:]m:]s.ss). Windows has no
/// `ps`: there it is the process's TotalProcessorTime (until CI run 49243933301 the samples
/// read -1 there and the idle share was not measured).
#[cfg(windows)]
fn cpu_seconds(pid: u32) -> f64 {
    let script = format!("[string]::Format([cultureinfo]::InvariantCulture, '{{0}}', (Get-Process -Id {pid}).TotalProcessorTime.TotalSeconds)");
    let out = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().expect("the process's CPU time")
}

#[cfg(not(windows))]
fn cpu_seconds(pid: u32) -> f64 {
    let out = Command::new("ps").args(["-o", "time=", "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().split(':').fold(0., |total, part| total * 60. + part.trim().parse::<f64>().unwrap_or(0.))
}

/// `ps -o %cpu` (-1 on Windows, which has no `ps`: the share above is measured there all the
/// same).
fn cpu_percent(pid: u32) -> f64 {
    if cfg!(windows) {
        return -1.;
    }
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
        // Kept for the failure message below.
        .stderr(std::fs::File::create(root.join("stderr.log")).unwrap())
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
    let commands_before = imap.state.lock().unwrap().log.len();
    imap.deliver_to_inbox(mail("third@example.test", "Third", 0));
    let started = Instant::now();
    let text = loop {
        if let Ok(text) = std::fs::read_to_string(&log) {
            if !text.trim().is_empty() {
                break text;
            }
        }
        if started.elapsed() > Duration::from_secs(60) {
            // What the app said and asked the server after the delivery, to tell a sync that
            // never ran from a notification that was held back.
            let said: Vec<String> = rx.try_iter().collect();
            let asked: Vec<String> = imap.state.lock().unwrap().log[commands_before..].to_vec();
            let stderr = std::fs::read_to_string(root.join("stderr.log")).unwrap_or_default();
            panic!("new mail was not announced\nstdout since hidden: {said:#?}\nIMAP commands since the delivery: {asked:#?}\nstderr:\n{stderr}");
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    eprintln!("announced after {:.1}s: {}", started.elapsed().as_secs_f64(), text.trim());
    let notice: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(notice["title"], "Waft");
    assert_eq!(notice["body"], "你有新邮件。");
    assert!(notice["thread"].is_string());
    // 刘海验证码 (macOS): a sign-in code that comes in while Waft is in the background opens
    // the notch, which alone announces it, and folds after notch.m's kShownFor (15 s). With
    // the switch off (the demo turns it off as Settings saves it), the next code is
    // announced as new mail and the notch stays shut (sign_in_notch.rs `present`).
    #[cfg(target_os = "macos")]
    {
        let said = |want: &str, within: Duration| {
            let started = Instant::now();
            loop {
                let left = within.checked_sub(started.elapsed()).unwrap_or_else(|| panic!("no \"{want}\" within {within:?}"));
                let line = rx.recv_timeout(left).unwrap_or_else(|_| panic!("no \"{want}\" within {within:?}"));
                eprintln!("{line}");
                if line == want {
                    return started.elapsed();
                }
            }
        };
        let announced = || std::fs::read_to_string(&log).unwrap_or_default().lines().count();
        imap.deliver_to_inbox(code_mail("code-1@example.test", "482913"));
        let opened = said("system: background notch shown true", Duration::from_secs(60));
        assert_eq!(announced(), 1, "a code the notch shows is announced by the notch alone");
        let folded = said("system: background notch shown false", Duration::from_secs(60));
        eprintln!("notch opened {:.1}s after the code was delivered, folded {:.1}s later", opened.as_secs_f64(), folded.as_secs_f64());
        assert!(folded >= Duration::from_secs(14), "folded after {folded:?} (notch.m: kShownFor 15 s)");
        said("system: background notch switch off true", Duration::from_secs(10));
        imap.deliver_to_inbox(code_mail("code-2@example.test", "730164"));
        let started = Instant::now();
        while announced() < 2 {
            assert!(started.elapsed() < Duration::from_secs(60), "the code was not announced with the notch off");
            std::thread::sleep(Duration::from_millis(200));
        }
        let notice: serde_json::Value = serde_json::from_str(std::fs::read_to_string(&log).unwrap().lines().nth(1).unwrap()).unwrap();
        assert_eq!(notice["body"], "你有新邮件。");
        std::thread::sleep(Duration::from_secs(2));
        let later: Vec<String> = rx.try_iter().collect();
        assert!(!later.iter().any(|l| l == "system: background notch shown true"), "the notch opened with the switch off: {later:?}");
        eprintln!("with 刘海验证码 off the code was announced after {:.1}s and the notch stayed shut", started.elapsed().as_secs_f64());
        // On again, and 复制 clicked in the notch: that letter, and only it, is read here (the
        // Dock icon's count goes down) and on the server, with no window open (#138).
        said("system: background notch switch on true", Duration::from_secs(20));
        imap.deliver_to_inbox(code_mail("code-3@example.test", "615208"));
        said("system: background notch copied true, unread 5 then 4", Duration::from_secs(60));
        let seen = |id: &str| {
            let state = imap.state.lock().unwrap();
            let letter = state.folders[0].messages.iter().find(|m| String::from_utf8_lossy(&m.raw).contains(id)).unwrap();
            letter.flags.contains(r"\Seen")
        };
        let started = Instant::now();
        while !seen("code-3@example.test") {
            assert!(started.elapsed() < Duration::from_secs(60), "the copied code's letter was not marked read on the server");
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(!seen("code-1@example.test") && !seen("code-2@example.test"), "only the letter whose code was copied");
        assert_eq!(announced(), 2, "a code the notch shows is announced by the notch alone");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A sign-in letter with a one-time code, as privacy.rs `extract_otp_code` reads one.
#[cfg(target_os = "macos")]
fn code_mail(id: &str, code: &str) -> Vec<u8> {
    let date = chrono::Utc::now().to_rfc2822();
    format!(
        "From: Example <account@example.test>\r\nTo: idle@example.test\r\nSubject: Your sign-in verification code\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nYour one-time verification code is {code}.\r\n"
    )
    .into_bytes()
}
