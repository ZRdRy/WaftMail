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
//!   Storage\leveldb`, a LevelDB of Chromium's (keys `_http://tauri.localhost\0\x01<key>`,
//!   Snappy-compressed tables). Not read: the client has no LevelDB reader, so on Windows
//!   these are not brought over and the first run shows again (see the inventory).
//!
//! The store is copied to a scratch directory and read from the copy, read-only: the desktop
//! app may be running, and its files are never opened. A test (or `--web-storage DIR`) names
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

/// The desktop app's localStorage items under `root` (its WebView data directory), read from a
/// copy made in `scratch`. `Ok(None)` when there is none to read on this system.
pub fn read_local_storage(root: &Path, scratch: &Path) -> anyhow::Result<Option<HashMap<String, String>>> {
    let Some(store) = find_webkit_store(root) else { return Ok(None) };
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
