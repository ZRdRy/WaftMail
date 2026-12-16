//! The production identity's takeover of a desktop mailbox, end to end (src/identity.rs,
//! waftmail_core::identity): the app, started with no `--data-dir` as the shipped app is,
//! opens the desktop app's data directory, takes over its WebView `localStorage`, and leaves
//! everything the desktop wrote for the desktop to open again.
//!
//! Nothing of the user's is reached: this test build reads `WAFT_TEST_PRODUCTION_HOME`, a
//! folder made here that stands in for the home folder (the build refuses any of the real
//! per-user folders), and keeps account secrets in memory. A shipped build has no such
//! variable (scripts/ci/check-release-binary.sh). The desktop's data directory is made by the
//! desktop's own launch code (`identity::testing::desktop_launch`, compiled from src-tauri):
//! its demo mailbox, a changed setting and an attachment file.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use waftmail_core::identity::testing;

/// A WebKit localStorage file where the desktop app's WebView keeps it (the older layout):
/// UTF-16 values.
fn desktop_storage(root: &Path, items: &[(&str, &str)]) {
    let file = root.join("LocalStorage/tauri_localhost_0.localstorage");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let conn = rusqlite::Connection::open(&file).unwrap();
    conn.execute_batch("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL);")
        .unwrap();
    for (key, value) in items {
        let value: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
        conn.execute("INSERT INTO ItemTable (key, value) VALUES (?1, ?2)", rusqlite::params![key, value]).unwrap();
    }
}

/// WebView2's localStorage (Windows): a LevelDB made here with the items as Chromium keys and
/// encodes them (`_<origin>\0`, then the format byte: `1` Latin-1).
fn webview2_storage(root: &Path, items: &[(&str, &str)]) {
    use rusty_leveldb::env::Env;
    let dir = root.join("Default/Local Storage/leveldb");
    std::fs::create_dir_all(&dir).unwrap();
    // Made in the crate's in-memory env, then written out file by file.
    let env: std::rc::Rc<Box<dyn Env>> = std::rc::Rc::new(Box::new(rusty_leveldb::MemEnv::new()));
    let mut options = rusty_leveldb::Options::default();
    options.env = env.clone();
    let mut db = rusty_leveldb::DB::open("leveldb", options).unwrap();
    db.put(b"VERSION", b"1").unwrap();
    for (key, value) in items {
        let key = [b"_http://tauri.localhost\0\x01".as_slice(), key.as_bytes()].concat();
        let value = [b"\x01".as_slice(), value.as_bytes()].concat();
        db.put(&key, &value).unwrap();
    }
    db.close().unwrap();
    drop(db);
    for name in env.children(Path::new("leveldb")).unwrap() {
        let mut bytes = Vec::new();
        env.open_sequential_file(&Path::new("leveldb").join(&name)).unwrap().read_to_end(&mut bytes).unwrap();
        std::fs::write(dir.join(&name), bytes).unwrap();
    }
}

/// Runs the app with no `--data-dir` and `home` standing in for the user's, until it prints its
/// first-run state (`--demo first-run-check`). Returns that line and what it wrote to stderr.
fn run(home: &Path) -> (String, String) {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--lang", "zh-CN", "--demo", "first-run-check"])
        .env("WAFT_TEST_PRODUCTION_HOME", home)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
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
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let state = loop {
        match rx.recv_timeout(Duration::from_secs(180)) {
            Ok(line) if line.starts_with("[first-run] ") => break Ok(line),
            Ok(_) => {}
            Err(e) => break Err(format!("no word from the app: {e}")),
        }
    };
    for _ in 0..100 {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    let errors = errors.join().unwrap_or_default();
    eprintln!("{errors}");
    (state.unwrap_or_else(|e| panic!("{e}")), errors)
}

#[test]
fn the_production_identity_opens_the_desktop_mailbox_and_leaves_it_for_the_desktop() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("takeover-e2e-{}", uuid::Uuid::new_v4()));
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let data = testing::desktop_data_dir_under(&home);

    // The desktop app, run twice: its demo mailbox, a setting, a file of its own.
    testing::desktop_launch(&data).unwrap();
    // The desktop's window saves the language it first opened in (`adoptSettings`,
    // src/store/useWaftmailStore.ts), so a desktop mailbox has one; then a setting changed by
    // hand. (With no language saved, the native client adopts one as the desktop's window
    // would: the only row this test would then see changed.)
    testing::desktop_change_settings(&data, |s| {
        s.language = "zh-CN".into();
        s.theme = "dark".into();
    })
    .unwrap();
    std::fs::create_dir_all(data.join("attachments/demo")).unwrap();
    std::fs::write(data.join("attachments/demo/kept.txt"), "synthetic").unwrap();
    testing::desktop_launch(&data).unwrap();
    // Its WebView saw the welcome and the tour.
    if cfg!(target_os = "windows") {
        webview2_storage(&home.join("AppData/Local/app.waftmail.desktop/EBWebView"), &[
            ("waftmail.firstRun.intro", "1"),
            ("waftmail.firstRun.tour", "1"),
        ]);
    } else if cfg!(target_os = "macos") {
        desktop_storage(&home.join("Library/WebKit/app.waftmail.desktop/WebsiteData"), &[
            ("waftmail.firstRun.intro", "1"),
            ("waftmail.firstRun.tour", "1"),
        ]);
    } else if cfg!(target_os = "linux") {
        desktop_storage(&home.join(".local/share/app.waftmail.desktop"), &[
            ("waftmail.firstRun.intro", "1"),
            ("waftmail.firstRun.tour", "1"),
        ]);
    }
    let desktop = testing::snapshot(&data).unwrap();

    // The native client with the desktop's identity.
    let (state, errors) = run(&home);
    let opened = errors
        .lines()
        .find_map(|l| l.strip_prefix("[identity] app.waftmail.desktop: "))
        .unwrap_or_else(|| panic!("the app did not take the desktop's identity:\n{errors}"));
    assert_eq!(Path::new(opened).canonicalize().unwrap(), data.canonicalize().unwrap());
    assert!(errors.lines().any(|l| l == "account secrets: Memory"), "secrets must stay in memory here:\n{errors}");
    assert!(data.join("native-instance.lock").is_file(), "one Waft per data directory, on the desktop's");
    // The WebView's memory of the first run came over.
    assert!(state.contains("intro false tour false"), "{state}");

    // Nothing of the desktop's is gone or changed; the native client only added its own.
    let native = testing::snapshot(&data).unwrap();
    assert_eq!(native.user_version, desktop.user_version);
    assert_eq!(testing::missing(&desktop, &native), Vec::<String>::new());
    // What it added: its own `ui.*` values (the desktop never reads them), and the security
    // checks of the messages its window showed, which the desktop's own code (db/mod.rs, shared)
    // stores as the desktop's window does when it shows them. Nothing else.
    let added = testing::added(&desktop, &native);
    assert!(
        added.iter().all(|row| row.starts_with("kv_settings: \"ui.") || row.starts_with("security_analyses: ")),
        "{added:#?}"
    );
    assert!(added.iter().any(|row| row.starts_with("kv_settings: \"ui.webStorage.imported\"")), "{added:#?}");

    // The user goes back to the desktop app: it launches on the same directory and keeps it all.
    testing::desktop_launch(&data).unwrap();
    let back = testing::snapshot(&data).unwrap();
    assert_eq!(back.user_version, desktop.user_version);
    assert_eq!(testing::missing(&native, &back), Vec::<String>::new());

    let _ = std::fs::remove_dir_all(&root);
}
