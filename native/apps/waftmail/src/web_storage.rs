//! What the desktop app kept in its WebView's `localStorage`, brought into the database once.
//!
//! The React interface keeps a few things of its own in `localStorage` rather than in the
//! database. The native client keeps the same things in `kv_settings` (`ui.<key>`, through
//! `Core::save_ui_value`), so someone moving from the desktop app to this one would lose them;
//! this reads them from the desktop app's WebView storage, once, and stores those the native
//! client hasn't got yet. Every key the React code uses (nothing else is in WebView storage:
//! no `sessionStorage`, IndexedDB or cookies):
//!
//! | localStorage key            | what it holds                                   | brought over |
//! |-----------------------------|-------------------------------------------------|--------------|
//! | `waftmail.firstRun.intro`   | the welcome scene was seen (`firstRun.ts`)      | yes          |
//! | `waftmail.firstRun.tour`    | the tour was seen or skipped                    | yes          |
//! | `waftmail.collapsedLabels`  | the folded label groups in the sidebar          | yes          |
//! | `waftmail.layout.v1`        | the list's width and the folded sidebar         | yes          |
//! | `waftmail.moveTargets.v1`   | the folders moved to lately (移到文件夹 picker) | yes          |
//! | `waftmail.snooze.last`      | the last 稍后提醒 choice, offered first          | yes          |
//! | `waftmail.aiReviewConsent`  | the AI services allowed to review mail          | yes          |
//! | `waftmail.theme`            | a copy of the theme setting, for the first frame | no: the database has it |
//! | `waftmail.ui-language`      | a copy of the language setting, likewise        | no: the database has it |
//!
//! Where the desktop app's WebView keeps them (its identifier `app.waftmail.desktop`, the page
//! at `tauri://localhost`, `http://tauri.localhost` on Windows):
//!
//! - macOS (WKWebView's default store): `~/Library/WebKit/app.waftmail.desktop/WebsiteData`,
//!   either `LocalStorage/tauri_localhost_0.localstorage` (older WebKit) or
//!   `Default/<hash>/<hash>/LocalStorage/localstorage.sqlite3` next to an `origin` file naming
//!   the page (WebKit since 2022). Both are SQLite: `ItemTable(key TEXT, value BLOB)`, the value
//!   in UTF-16.
//! - Linux (WebKitGTK): the same files under the app's data directory,
//!   `$XDG_DATA_HOME/app.waftmail.desktop` (`localstorage/…` or `storage/<hash>/<hash>/…`).
//! - Windows (WebView2): `%LOCALAPPDATA%\app.waftmail.desktop\EBWebView\Default\Local
//!   Storage\leveldb`, a LevelDB of Chromium's (Snappy-compressed tables and a write-ahead
//!   log), read with `rusty-leveldb`. An item's key is `_` + the page's origin
//!   (`http://tauri.localhost`, the desktop's: no `useHttpsScheme`; `https://` is taken too) +
//!   `\0` + the item's key; the key after the `\0` and the value each start with Chromium's
//!   format byte, `0` for UTF-16 (little-endian) and `1` for Latin-1 (`StorageFormat` in
//!   Blink's cached_storage_area.cc). `VERSION`, `META:…` and other pages' items are skipped.
//!
//! The store is copied (WebKit's to a scratch directory, WebView2's into memory) and read from
//! the copy, read-only: the desktop app may be running, and its files are only ever read
//! (LevelDB's `LOCK` is not). A store
//! that can't be copied (locked) or read (damaged) is an error: nothing is written and the
//! next start tries again. A test (or `--web-storage DIR`) names
//! the directory; the installed app's own is only looked at for the installed app's data
//! directory, which this build refuses to open.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Marks the import done (or found nothing): `ui.webStorage.imported`.
pub const IMPORTED_KEY: &str = "webStorage.imported";

/// localStorage key → the native client's `ui.` key, for what is brought over.
pub const KEYS: &[(&str, &str)] = &[
    ("waftmail.firstRun.intro", "firstRun.intro"),
    ("waftmail.firstRun.tour", "firstRun.tour"),
    ("waftmail.collapsedLabels", "collapsedLabels"),
    ("waftmail.layout.v1", "layout.v1"),
    ("waftmail.moveTargets.v1", "moveTargets.v1"),
    ("waftmail.snooze.last", "snooze.last"),
    ("waftmail.aiReviewConsent", "aiReviewConsent"),
];

/// The desktop app's WebView data directory on this system, for its `identifier`.
#[allow(dead_code)] // For the installed app's data directory, which this build doesn't open.
pub fn default_root(identifier: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        Some(home?.join("Library/WebKit").join(identifier).join("WebsiteData"))
    } else if cfg!(windows) {
        Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(identifier).join("EBWebView"))
    } else {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(home?.join(".local/share")))?;
        Some(data.join(identifier))
    }
}

/// The page's localStorage file under a WebKit data directory (macOS or Linux), if there is one.
fn find_webkit_store(root: &Path) -> Option<PathBuf> {
    // Older WebKit: one file per origin, named after it.
    for dir in ["LocalStorage", "localstorage"] {
        let legacy = root.join(dir).join("tauri_localhost_0.localstorage");
        if legacy.is_file() {
            return Some(legacy);
        }
    }
    // WebKit since 2022: <top origin hash>/<origin hash>/LocalStorage/localstorage.sqlite3, with
    // the origin written in a small `origin` file beside LocalStorage.
    for base in ["Default", "storage"] {
        let Ok(tops) = std::fs::read_dir(root.join(base)) else { continue };
        for top in tops.flatten() {
            let Ok(origins) = std::fs::read_dir(top.path()) else { continue };
            for origin in origins.flatten() {
                let store = origin.path().join("LocalStorage").join("localstorage.sqlite3");
                let named = std::fs::read(origin.path().join("origin")).unwrap_or_default();
                if store.is_file() && contains(&named, b"tauri") && contains(&named, b"localhost") {
                    return Some(store);
                }
            }
        }
    }
    None
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// A localStorage value as WebKit stores it: a blob of UTF-16 (little-endian) code units
/// (`SQLiteStatement::bindBlob` with a `String`, in both the old and the new layout). A blob
/// that can't be UTF-16 is taken as UTF-8. No guessing from the bytes: "稍后" in UTF-16 is
/// also valid UTF-8 ("\rz\u{e}T").
fn decode(bytes: &[u8]) -> Option<String> {
    if bytes.len() % 2 == 0 {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        if let Ok(text) = String::from_utf16(&units) {
            return Some(text);
        }
    }
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

/// WebView2's localStorage directory under its data directory (`EBWebView`), if there is one.
fn find_chromium_store(root: &Path) -> Option<PathBuf> {
    let dir = root.join("Default").join("Local Storage").join("leveldb");
    dir.join("CURRENT").is_file().then_some(dir)
}

/// The origins of the desktop's page, as Chromium starts the page's item keys with them.
const CHROMIUM_PREFIXES: &[&[u8]] = &[b"_http://tauri.localhost\x00", b"_https://tauri.localhost\x00"];

/// A key or value as Chromium's localStorage stores it: a format byte, then UTF-16 (`0`) or
/// Latin-1 (`1`).
fn chromium_string(bytes: &[u8]) -> Option<String> {
    match bytes.split_first()? {
        (0, rest) if rest.len() % 2 == 0 => {
            let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16(&units).ok()
        }
        (1, rest) => Some(rest.iter().map(|&b| char::from(b)).collect()),
        _ => None,
    }
}

/// The page's items in WebView2's LevelDB: its files (all but `LOCK`) are read into the reader's
/// in-memory env and the database is opened there, so nothing is written on disk at all.
fn read_chromium_store(store: &Path) -> anyhow::Result<HashMap<String, String>> {
    use rusty_leveldb::env::Env;
    use std::io::Write;
    let env = rusty_leveldb::MemEnv::new();
    let copy = Path::new("leveldb");
    for entry in std::fs::read_dir(store)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name() != "LOCK" {
            let bytes = std::fs::read(entry.path())?;
            let mut file = env.open_writable_file(&copy.join(entry.file_name())).map_err(|e| anyhow::anyhow!("{e}"))?;
            file.write_all(&bytes)?;
        }
    }
    // The reader opens the copy as a database of its own (it may write its recovery there, in
    // memory). A damaged file must not take the app down: a panic in it is an error too.
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || -> anyhow::Result<HashMap<String, String>> {
        let mut options = rusty_leveldb::Options::default();
        options.env = std::rc::Rc::new(Box::new(env));
        options.create_if_missing = false;
        let mut db = rusty_leveldb::DB::open(copy, options).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut items = HashMap::new();
        let mut iter = db.new_iter().map_err(|e| anyhow::anyhow!("{e}"))?;
        use rusty_leveldb::LdbIterator;
        while let Some((key, value)) = iter.next() {
            let Some(rest) = CHROMIUM_PREFIXES.iter().find_map(|p| key.strip_prefix(*p)) else { continue };
            if let (Some(key), Some(value)) = (chromium_string(rest), chromium_string(&value)) {
                items.insert(key, value);
            }
        }
        Ok(items)
    }));
    read.unwrap_or_else(|_| Err(anyhow::anyhow!("the LevelDB reader stopped on {}", store.display())))
}

/// The desktop app's localStorage items under `root` (its WebView data directory), read from a
/// copy made in `scratch`. `Ok(None)` when there is none to read on this system.
pub fn read_local_storage(root: &Path, scratch: &Path) -> anyhow::Result<Option<HashMap<String, String>>> {
    let Some(store) = find_webkit_store(root) else {
        let Some(store) = find_chromium_store(root) else { return Ok(None) };
        return read_chromium_store(&store).map(Some);
    };
    std::fs::create_dir_all(scratch)?;
    let copy = scratch.join("localstorage.sqlite3");
    std::fs::copy(&store, &copy)?;
    // What WebKit hasn't checkpointed yet is in its write-ahead log.
    for suffix in ["-wal", "-shm"] {
        let mut side = store.clone().into_os_string();
        side.push(suffix);
        let side = PathBuf::from(side);
        if side.is_file() {
            let mut to = copy.clone().into_os_string();
            to.push(suffix);
            std::fs::copy(&side, PathBuf::from(to))?;
        }
    }
    let conn = rusqlite::Connection::open(&copy)?;
    conn.execute_batch("PRAGMA query_only = ON;")?;
    let mut items = HashMap::new();
    let mut statement = conn.prepare("SELECT key, value FROM ItemTable")?;
    let rows = statement.query_map([], |row| {
        let key: String = row.get(0)?;
        let value = match row.get_ref(1)? {
            rusqlite::types::ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
            rusqlite::types::ValueRef::Blob(b) => decode(b),
            _ => None,
        };
        Ok((key, value))
    })?;
    for row in rows {
        if let (key, Some(value)) = row? {
            items.insert(key, value);
        }
    }
    Ok(Some(items))
}

/// What one import did.
#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    /// The `ui.` keys written.
    pub written: Vec<&'static str>,
    /// Keys the native client already had, left as they were.
    pub kept: Vec<&'static str>,
    /// Whether a store was found at all.
    pub found: bool,
}

/// Brings the desktop app's localStorage under `root` into `core`'s database, once: nothing is
/// read again after the first try (found or not), and a value the native client already has is
/// kept. Call it off the UI thread before the window reads these values (it waits for the
/// database's write connection).
pub fn import_once(core: &waftmail_core::Core, root: &Path) -> anyhow::Result<Option<Imported>> {
    if core.ui_value(IMPORTED_KEY)?.is_some() {
        return Ok(None);
    }
    let scratch = std::env::temp_dir().join(format!("waftmail-web-storage-{}", uuid::Uuid::new_v4()));
    let read = read_local_storage(root, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    let mut done = Imported::default();
    if let Some(items) = read? {
        done.found = true;
        for &(from, to) in KEYS {
            let Some(value) = items.get(from) else { continue };
            if core.ui_value(to)?.is_some() {
                done.kept.push(to);
            } else {
                core.set_ui_value(to, value)?;
                done.written.push(to);
            }
        }
    }
    let note = serde_json::json!({ "found": done.found, "written": done.written, "kept": done.kept }).to_string();
    core.set_ui_value(IMPORTED_KEY, &note)?;
    Ok(Some(done))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// A WebKit localStorage file as the desktop app's WebView leaves it.
    pub(crate) fn webkit_store(path: &Path, items: &[(&str, &str)]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL);",
        )
        .unwrap();
        for (key, value) in items {
            conn.execute("INSERT INTO ItemTable (key, value) VALUES (?1, ?2)", rusqlite::params![key, utf16(value)]).unwrap();
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("waftmail-web-storage-test-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A string as Chromium's localStorage stores it: the format byte, then Latin-1 (`1`) when
    /// every character fits, else UTF-16 (`0`), as Blink's `StringToUint8Vector` chooses.
    fn chromium(text: &str) -> Vec<u8> {
        if text.chars().all(|c| (c as u32) < 0x100) {
            std::iter::once(1u8).chain(text.chars().map(|c| c as u8)).collect()
        } else {
            std::iter::once(0u8).chain(utf16(text)).collect()
        }
    }

    /// A WebView2 localStorage LevelDB made here (synthetic, in the layout Chromium uses): some
    /// items compacted into a Snappy-compressed table, the rest left in the write-ahead log,
    /// one item deleted, and another page's items and Chromium's own records beside them.
    pub(crate) fn chromium_store(root: &Path, items: &[(&str, &str)]) {
        let dir = root.join("Default/Local Storage/leveldb");
        std::fs::create_dir_all(&dir).unwrap();
        // Made in the crate's in-memory env, then written out file by file.
        let env: std::rc::Rc<Box<dyn rusty_leveldb::env::Env>> = std::rc::Rc::new(Box::new(rusty_leveldb::MemEnv::new()));
        let mut options = rusty_leveldb::Options::default();
        options.env = env.clone();
        options.compressor = <rusty_leveldb::compressor::SnappyCompressor as rusty_leveldb::compressor::CompressorId>::ID;
        let mut db = rusty_leveldb::DB::open("leveldb", options).unwrap();
        let item = |origin: &str, key: &str| [format!("_{origin}\0").into_bytes(), chromium(key)].concat();
        db.put(b"VERSION", b"1").unwrap();
        db.put(b"META:http://tauri.localhost", b"\x08\x80\x80\x80\x80\x10\x10\x2a").unwrap();
        db.put(&item("https://example.test", "waftmail.snooze.last"), &chromium("wrong page")).unwrap();
        db.put(&item("http://tauri.localhost", "waftmail.moveTargets.v1"), &chromium("[\"deleted\"]")).unwrap();
        let (first, rest) = items.split_at(items.len() / 2);
        for (key, value) in first {
            db.put(&item("http://tauri.localhost", key), &chromium(value)).unwrap();
        }
        db.compact_range(b"\x00", b"\xff").unwrap();
        db.delete(&item("http://tauri.localhost", "waftmail.moveTargets.v1")).unwrap();
        for (key, value) in rest {
            db.put(&item("http://tauri.localhost", key), &chromium(value)).unwrap();
        }
        // Closed without compacting, as a WebView2 that quit leaves it: the last writes are in
        // the log only.
        db.close().unwrap();
        drop(db);
        for name in env.children(Path::new("leveldb")).unwrap() {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut env.open_sequential_file(&Path::new("leveldb").join(&name)).unwrap(), &mut bytes).unwrap();
            std::fs::write(dir.join(&name), bytes).unwrap();
        }
    }

    #[test]
    fn chromium_strings_read_in_both_formats() {
        assert_eq!(chromium_string(&chromium("waftmail.layout.v1")).as_deref(), Some("waftmail.layout.v1"));
        assert_eq!(chromium_string(&chromium("稍后 · 周末")).as_deref(), Some("稍后 · 周末"));
        assert_eq!(chromium_string(b"\x01caf\xe9").as_deref(), Some("café"));
        assert_eq!(chromium_string(b"\x00\x41\x00").as_deref(), Some("A"));
        // An odd UTF-16 length, an unknown format byte, nothing at all.
        assert_eq!(chromium_string(b"\x00\x41"), None);
        assert_eq!(chromium_string(b"\x02abc"), None);
        assert_eq!(chromium_string(b""), None);
    }

    #[test]
    fn webview2_s_store_is_read_from_a_copy() {
        let root = temp("webview2");
        let web = root.join("EBWebView");
        chromium_store(&web, &[
            ("waftmail.firstRun.intro", "1"),
            ("waftmail.layout.v1", "{\"listWidth\":420,\"sidebarCollapsed\":true}"),
            ("waftmail.snooze.last", "weekend"),
            ("waftmail.collapsedLabels", "[\"账户-1:标签\"]"),
        ]);
        let before: Vec<(String, u64)> = std::fs::read_dir(web.join("Default/Local Storage/leveldb"))
            .unwrap()
            .map(|e| e.unwrap())
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().unwrap().len()))
            .collect();
        assert!(before.iter().any(|(name, _)| name.ends_with(".ldb")), "a compacted table: {before:?}");
        assert!(before.iter().any(|(name, size)| name.ends_with(".log") && *size > 0), "items in the log: {before:?}");

        let items = read_local_storage(&web, &root.join("scratch")).unwrap().unwrap();
        assert_eq!(items.get("waftmail.firstRun.intro").map(String::as_str), Some("1"));
        assert_eq!(items.get("waftmail.layout.v1").map(String::as_str), Some("{\"listWidth\":420,\"sidebarCollapsed\":true}"));
        assert_eq!(items.get("waftmail.snooze.last").map(String::as_str), Some("weekend"));
        assert_eq!(items.get("waftmail.collapsedLabels").map(String::as_str), Some("[\"账户-1:标签\"]"));
        // Deleted, and another page's: not there. Chromium's own records are not items.
        assert_eq!(items.get("waftmail.moveTargets.v1"), None);
        assert_eq!(items.len(), 4, "{items:?}");

        // The store itself is as it was: read from the copy only.
        let after: Vec<(String, u64)> = std::fs::read_dir(web.join("Default/Local Storage/leveldb"))
            .unwrap()
            .map(|e| e.unwrap())
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().unwrap().len()))
            .collect();
        assert_eq!(after, before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_damaged_webview2_store_is_an_error_and_the_import_waits() {
        let root = temp("webview2-damaged");
        let web = root.join("EBWebView");
        chromium_store(&web, &[("waftmail.firstRun.intro", "1"), ("waftmail.firstRun.tour", "1")]);
        let dir = web.join("Default/Local Storage/leveldb");
        let manifest = std::fs::read_to_string(dir.join("CURRENT")).unwrap();
        std::fs::write(dir.join(manifest.trim()), b"not a manifest at all").unwrap();
        assert!(read_local_storage(&web, &root.join("scratch")).is_err());
        // Tables full of noise: an error too, never a panic.
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "ldb" || e == "log") {
                std::fs::write(&path, vec![0xa5u8; 4096]).unwrap();
            }
        }
        let _ = read_local_storage(&web, &root.join("scratch2"));

        // Nothing is marked done, so a later start tries again.
        let core = waftmail_core::Core::open(root.join("data")).unwrap();
        assert!(import_once(&core, &web).is_err());
        assert_eq!(core.ui_value(IMPORTED_KEY).unwrap(), None);
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_import_takes_webview2_s_items_too() {
        let root = temp("import-webview2");
        chromium_store(&root.join("EBWebView"), &[
            ("waftmail.firstRun.intro", "1"),
            ("waftmail.firstRun.tour", "1"),
            ("waftmail.aiReviewConsent", "[\"https://ai.example.test/v1\"]"),
            ("waftmail.theme", "dark"),
        ]);
        let core = waftmail_core::Core::open(root.join("data")).unwrap();
        let done = import_once(&core, &root.join("EBWebView")).unwrap().unwrap();
        assert!(done.found);
        assert_eq!(done.written, vec!["firstRun.intro", "firstRun.tour", "aiReviewConsent"]);
        assert_eq!(core.ui_value("aiReviewConsent").unwrap().as_deref(), Some("[\"https://ai.example.test/v1\"]"));
        assert_eq!(core.ui_value("theme").unwrap(), None);
        drop(core);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn values_read_as_webkit_wrote_them() {
        assert_eq!(decode(&utf16("[\"lbl-1\"]")).as_deref(), Some("[\"lbl-1\"]"));
        assert_eq!(decode(&utf16("稍后")).as_deref(), Some("稍后"));
        assert_eq!(decode(b"1").as_deref(), Some("1"));
        assert_eq!(decode("{\"a\":1}".as_bytes()).as_deref(), Some("{\"a\":1}"));
    }

    #[test]
    fn both_webkit_layouts_are_found_and_other_pages_are_not() {
        let legacy = temp("legacy");
        webkit_store(&legacy.join("LocalStorage/tauri_localhost_0.localstorage"), &[("waftmail.snooze.last", "tomorrow")]);
        let items = read_local_storage(&legacy, &legacy.join("scratch")).unwrap().unwrap();
        assert_eq!(items.get("waftmail.snooze.last").map(String::as_str), Some("tomorrow"));

        let current = temp("current");
        // Another page's store first, which must not be taken.
        let other = current.join("Default/aaa/bbb");
        webkit_store(&other.join("LocalStorage/localstorage.sqlite3"), &[("waftmail.snooze.last", "wrong")]);
        std::fs::write(other.join("origin"), b"\x05https\x0bexample.test").unwrap();
        let ours = current.join("Default/ccc/ddd");
        webkit_store(&ours.join("LocalStorage/localstorage.sqlite3"), &[("waftmail.snooze.last", "weekend")]);
        std::fs::write(ours.join("origin"), b"\x05tauri\x09localhost\x05tauri\x09localhost").unwrap();
        let items = read_local_storage(&current, &current.join("scratch")).unwrap().unwrap();
        assert_eq!(items.get("waftmail.snooze.last").map(String::as_str), Some("weekend"));

        // WebKitGTK's directory (Linux).
        let gtk = temp("gtk");
        let ours = gtk.join("storage/eee/fff");
        webkit_store(&ours.join("LocalStorage/localstorage.sqlite3"), &[("waftmail.firstRun.tour", "1")]);
        std::fs::write(ours.join("origin"), b"tauri localhost").unwrap();
        assert!(read_local_storage(&gtk, &gtk.join("scratch")).unwrap().unwrap().contains_key("waftmail.firstRun.tour"));

        assert!(read_local_storage(&temp("empty"), &temp("scratch")).unwrap().is_none());
        for dir in [legacy, current, gtk] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_import_happens_once_and_keeps_what_the_client_has() {
        let root = temp("import");
        webkit_store(
            &root.join("web/LocalStorage/tauri_localhost_0.localstorage"),
            &[
                ("waftmail.firstRun.intro", "1"),
                ("waftmail.firstRun.tour", "1"),
                ("waftmail.collapsedLabels", "[\"acc-1:labels\"]"),
                ("waftmail.layout.v1", "{\"listWidth\":420,\"sidebarCollapsed\":true}"),
                ("waftmail.snooze.last", "weekend"),
                ("waftmail.aiReviewConsent", "[\"https://ai.example.test/v1\"]"),
                ("waftmail.theme", "dark"),
                ("waftmail.ui-language", "en"),
            ],
        );
        let core = waftmail_core::Core::open(root.join("data")).unwrap();
        // The client chose its own snooze already: that stays.
        core.set_ui_value("snooze.last", "tomorrow").unwrap();

        let done = import_once(&core, &root.join("web")).unwrap().unwrap();
        assert!(done.found);
        assert_eq!(done.written, vec!["firstRun.intro", "firstRun.tour", "collapsedLabels", "layout.v1", "aiReviewConsent"]);
        assert_eq!(done.kept, vec!["snooze.last"]);
        assert_eq!(core.ui_value("firstRun.tour").unwrap().as_deref(), Some("1"));
        assert_eq!(core.ui_value("layout.v1").unwrap().as_deref(), Some("{\"listWidth\":420,\"sidebarCollapsed\":true}"));
        assert_eq!(core.ui_value("snooze.last").unwrap().as_deref(), Some("tomorrow"));
        // A service agreed to in the desktop app isn't asked about again (SecurityCard's consent).
        // (`ui.aiReviewConsent`, the JSON array app/security reads with `text::parse_consent`.)
        assert_eq!(core.ui_value("aiReviewConsent").unwrap().as_deref(), Some("[\"https://ai.example.test/v1\"]"));
        // The theme and the language are the database's settings: not taken from the cache.
        assert_eq!(core.ui_value("theme").unwrap(), None);

        // Once only: a later change in the WebView's storage is not read again.
        std::fs::remove_file(root.join("web/LocalStorage/tauri_localhost_0.localstorage")).unwrap();
        webkit_store(&root.join("web/LocalStorage/tauri_localhost_0.localstorage"), &[("waftmail.moveTargets.v1", "[]")]);
        assert_eq!(import_once(&core, &root.join("web")).unwrap(), None);
        assert_eq!(core.ui_value("moveTargets.v1").unwrap(), None);

        // Nothing to bring over is remembered too.
        let empty = waftmail_core::Core::open(root.join("data2")).unwrap();
        assert_eq!(import_once(&empty, &root.join("nowhere")).unwrap(), Some(Imported::default()));
        assert_eq!(import_once(&empty, &root.join("nowhere")).unwrap(), None);
        drop((core, empty));
        let _ = std::fs::remove_dir_all(root);
    }
}
