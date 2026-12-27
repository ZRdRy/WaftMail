//! Which Waft a build is: the desktop app's own identity, so that it opens the same data, or a
//! development identity of its own that never reaches it.
//!
//! - **Production** (feature `production-identity`, set only by the packaging build): the
//!   desktop's identifier `app.waftmail.desktop`. With no `--data-dir` the client opens the
//!   desktop's data directory (Tauri's `app_data_dir()`), its keychain service and its WebView
//!   storage, and `Waft agent …` reaches it as the desktop's command does. This is how an
//!   update from the Tauri app to the native one keeps the mailbox.
//! - **Development** (every other build: `cargo run`, `cargo test`, CI, the packaged test
//!   flavour): `app.waft.native`, and any path through an `app.waftmail…` directory is refused
//!   (apps/waftmail/src/main.rs), as before.
//!
//! A production build cannot have any test feature: those let a test point the updater, TLS
//! trust or accounts at its own servers, which must never ship with the real identity. The
//! guard is below and in each crate with test features (remote-images, the app).
//!
//! Test builds (`test-support`) can run the production code path against a stand-in:
//! `WAFT_TEST_PRODUCTION_HOME=<temp dir>` makes [`production`] true and puts the data
//! directory and WebView storage under that folder, with account secrets in memory. It is read
//! only in test builds, and only for a folder that is none of the real per-user ones.

use std::path::PathBuf;

/// The desktop app's identifier (tauri.conf.json `identifier`).
pub const DESKTOP_IDENTIFIER: &str = "app.waftmail.desktop";

/// The identifier of every other build (window `app_id`, autostart label, notifications).
pub const DEVELOPMENT_IDENTIFIER: &str = "app.waft.native";

#[cfg(all(feature = "production-identity", any(feature = "test-updater", feature = "test-tls-roots", feature = "test-support", feature = "test-icloud")))]
compile_error!(
    "waftmail-core: `production-identity` cannot be built with a test feature (test-updater, test-tls-roots, test-support, test-icloud)"
);

/// Whether this build was made with the desktop's identity (`production-identity`).
pub const PRODUCTION_BUILD: bool = cfg!(feature = "production-identity");

/// The identifier compiled into this build.
pub const IDENTIFIER: &str = if PRODUCTION_BUILD { DESKTOP_IDENTIFIER } else { DEVELOPMENT_IDENTIFIER };

/// Test builds only: the variable naming the stand-in for the user's folders.
#[cfg(feature = "test-support")]
pub const STAND_IN_VARIABLE: &str = "WAFT_TEST_PRODUCTION_HOME";

/// Whether this run uses the desktop's identity: a production build, or a test build given a
/// stand-in home ([`stand_in_home`]).
pub fn production() -> bool {
    PRODUCTION_BUILD || stand_in_home().is_some()
}

/// `dirs::data_dir()`, where Tauri's `app_data_dir()` is: `~/Library/Application Support` on
/// the Mac, `%APPDATA%` on Windows, `$XDG_DATA_HOME` (absolute) or `~/.local/share` on Linux.
/// Under a stand-in home, the same folder inside it.
pub fn platform_data_dir() -> Option<PathBuf> {
    if let Some(home) = stand_in_home() {
        return Some(data_dir_under(&home));
    }
    platform_data_dir_real()
}

#[cfg(target_os = "windows")]
fn platform_data_dir_real() -> Option<PathBuf> {
    dirs::roaming_data_dir()
}

#[cfg(not(target_os = "windows"))]
fn platform_data_dir_real() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return Some(home?.join("Library/Application Support"));
    }
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(home?.join(".local/share")))
}

/// The platform data folder laid out under a stand-in home, as under the real one.
fn data_dir_under(home: &std::path::Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else if cfg!(target_os = "windows") {
        home.join("AppData/Roaming")
    } else {
        home.join(".local/share")
    }
}

/// The desktop app's data directory (`app_data_dir()`, holding `waftmail.sqlite`), when this
/// run uses the desktop's identity; `None` otherwise.
pub fn production_data_dir() -> Option<PathBuf> {
    production().then(platform_data_dir).flatten().map(|dir| dir.join(DESKTOP_IDENTIFIER))
}

/// Whether `dir` is [`production_data_dir`] (links resolved on both sides).
pub fn is_production_data_dir(dir: &std::path::Path) -> bool {
    let Some(production) = production_data_dir() else { return false };
    let resolve = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    resolve(dir) == resolve(&production)
}

// SQLite normally creates a missing database and the desktop's schema creates missing
// tables. During an upgrade those defaults can hide a broken restore behind the welcome
// screen and even reuse the old mailbox's WAL. Check before opening any writer with CREATE.
pub(crate) fn open_desktop_database(dir: &std::path::Path) -> Result<crate::db::Database, String> {
    use crate::{api::DATABASE_FILE, db::Database};
    use rusqlite::{Connection, OpenFlags};

    let path = dir.join(DATABASE_FILE);
    let incomplete = "原邮件数据库缺失或不完整，已停止打开。请保留整个数据目录，恢复完整备份后重试。";
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            for name in ["waftmail.sqlite-wal", "waftmail.sqlite-shm", "waftmail.sqlite-journal", "attachments", "staged-attachments"] {
                if dir.join(name).try_exists().map_err(|e| e.to_string())? {
                    return Err(incomplete.into());
                }
            }
            // Only the production profile's first launch gets the desktop's
            // offline welcome mail. Never seed a test profile or an existing
            // database, even when a restore left no accounts in that database.
            let db = Database::open(path)?;
            if db.seed_demo_if_empty()? {
                // An old Tauri profile can also contain just the built-in mailbox.
                // Record its origin only here, where we know the database was absent.
                db.with_writer(|conn| {
                    conn.execute(
                        r#"INSERT INTO kv_settings(key,value_json) VALUES ('ui.firstRun.freshDesktop','"1"')"#,
                        [],
                    ).map(|_| ()).map_err(|e| e.to_string())
                })?;
            }
            return Ok(db);
        }
        Err(e) => return Err(e.to_string()),
        Ok(info) if info.is_file() && info.len() == 0 => return Err(incomplete.into()),
        Ok(_) => {}
    }
    let flags = OpenFlags::default() & !OpenFlags::SQLITE_OPEN_CREATE;
    let conn = Connection::open_with_flags(&path, flags).map_err(|e| e.to_string())?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0)).map_err(|e| e.to_string())?;
    if version > SUPPORTED_DESKTOP_SCHEMA {
        return Err("原邮件数据库来自更新版本，请使用相同或更新的 Waft 打开。".into());
    }
    let tables: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('accounts','messages','threads')",
        [],
        |row| row.get(0),
    ).map_err(|e| e.to_string())?;
    if tables != 3 {
        return Err(incomplete.into());
    }
    Database::open_from_connection(&path, conn)
}

// Pinned to the desktop schema by takeover_keeps_accounts_and_drafts_across_reopens.
const SUPPORTED_DESKTOP_SCHEMA: i64 = 14;

/// Test builds only: the folder that stands in for the user's own, from
/// `WAFT_TEST_PRODUCTION_HOME`. `None` in any other build, or when it is unset. A folder that
/// is (or is inside) one of the real per-user folders is refused: the process stops, so a
/// mistyped variable can't open real data.
pub fn stand_in_home() -> Option<PathBuf> {
    #[cfg(feature = "test-support")]
    {
        let home = PathBuf::from(std::env::var_os(STAND_IN_VARIABLE).filter(|v| !v.is_empty())?);
        match check_stand_in(&home) {
            Ok(home) => Some(home),
            Err(e) => {
                eprintln!("{STAND_IN_VARIABLE}: {e}");
                std::process::exit(2);
            }
        }
    }
    #[cfg(not(feature = "test-support"))]
    None
}

/// The stand-in home made absolute with links resolved, if it is a folder of its own: not the
/// home folder, and not inside any folder the real app data lives in.
#[cfg(any(feature = "test-support", test))]
fn check_stand_in(home: &std::path::Path) -> Result<PathBuf, String> {
    let resolved = home.canonicalize().map_err(|e| format!("{}: {e}", home.display()))?;
    let user = |var: &str| std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut real: Vec<PathBuf> = Vec::new();
    if let Some(h) = user("HOME").or_else(|| user("USERPROFILE")) {
        real.extend([h.join("Library"), h.join(".local/share"), h.join(".config"), h.join("AppData")]);
        if resolved == h || h.canonicalize().is_ok_and(|c| c == resolved) {
            return Err(format!("{} is the home folder", resolved.display()));
        }
    }
    real.extend(["APPDATA", "LOCALAPPDATA", "XDG_DATA_HOME", "XDG_CONFIG_HOME"].iter().filter_map(|v| user(v)));
    for dir in real {
        let dir = dir.canonicalize().unwrap_or(dir);
        if resolved.starts_with(&dir) {
            return Err(format!("{} is inside {}, where real app data is kept", resolved.display(), dir.display()));
        }
    }
    if resolved.components().any(|c| c.as_os_str().to_string_lossy().starts_with("app.waftmail")) {
        return Err(format!("{} goes through an app.waftmail… folder", resolved.display()));
    }
    Ok(resolved)
}

/// Test builds only: the desktop app's own launch on a data directory, and a picture of what
/// the directory holds, for the tests that move a desktop mailbox to the native client and back.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use std::collections::BTreeMap;
    use std::path::Path;

    /// What src-tauri/src/lib.rs `setup` does to the data directory before its window opens:
    /// `open_startup_database` (the schema's migrations, the security rules, the outbox), then
    /// `retire_demo_mailbox`, `seed_demo_if_empty` and `ensure_demo_phishing_sample`. The
    /// desktop's code, compiled from src-tauri.
    pub fn desktop_launch(data_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let db = crate::db::Database::open(data_dir.join(crate::api::DATABASE_FILE))?;
        db.migrate_security_rules_v2_once()
            .and_then(|_| db.ensure_security_ruleset(crate::security::SECURITY_RULESET_VERSION))?;
        db.recover_deliveries()?;
        crate::commands::retire_demo_mailbox(&db, &data_dir.join("attachments"))?;
        db.seed_demo_if_empty()?;
        db.ensure_demo_phishing_sample()?;
        Ok(())
    }

    /// The desktop's data directory as a run with `WAFT_TEST_PRODUCTION_HOME=home` finds it.
    pub fn desktop_data_dir_under(home: &Path) -> std::path::PathBuf {
        super::data_dir_under(home).join(super::DESKTOP_IDENTIFIER)
    }

    /// The desktop's settings, changed and saved as its settings page saves them.
    pub fn desktop_change_settings(data_dir: &Path, change: impl FnOnce(&mut crate::models::AppSettings)) -> Result<(), String> {
        let db = crate::db::Database::open(data_dir.join(crate::api::DATABASE_FILE))?;
        let mut settings = db.get_settings()?;
        change(&mut settings);
        db.save_settings(&settings)
    }

    /// Every table's rows (as text), the schema version, and the files under the directory.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Snapshot {
        pub user_version: i64,
        pub tables: BTreeMap<String, Vec<String>>,
        pub files: Vec<String>,
    }

    pub fn snapshot(data_dir: &Path) -> Result<Snapshot, String> {
        use rusqlite::types::ValueRef;
        let conn = rusqlite::Connection::open_with_flags(
            data_dir.join(crate::api::DATABASE_FILE),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| e.to_string())?;
        let user_version = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| e.to_string())?;
        let names: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
            .map_err(|e| e.to_string())?;
        let mut tables = BTreeMap::new();
        for name in names {
            let mut stmt = conn.prepare(&format!("SELECT * FROM \"{name}\"")).map_err(|e| e.to_string())?;
            let columns = stmt.column_count();
            let mut rows: Vec<String> = stmt
                .query_map([], |row| {
                    let cells: Vec<String> = (0..columns)
                        .map(|i| match row.get_ref(i) {
                            Ok(ValueRef::Null) => "NULL".to_owned(),
                            Ok(ValueRef::Integer(v)) => v.to_string(),
                            Ok(ValueRef::Real(v)) => v.to_string(),
                            Ok(ValueRef::Text(v)) => format!("{:?}", String::from_utf8_lossy(v)),
                            Ok(ValueRef::Blob(v)) => format!("blob:{}", v.len()),
                            Err(e) => format!("error:{e}"),
                        })
                        .collect();
                    Ok(cells.join("|"))
                })
                .and_then(|rows| rows.collect())
                .map_err(|e| e.to_string())?;
            rows.sort();
            tables.insert(name, rows);
        }
        let mut files = Vec::new();
        let mut stack = vec![data_dir.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if let Ok(rel) = path.strip_prefix(data_dir) {
                    files.push(rel.to_string_lossy().into_owned());
                }
            }
        }
        files.sort();
        Ok(Snapshot { user_version, tables, files })
    }

    /// What `after` lost of `before`: rows (`table: row`) and files no longer there.
    pub fn missing(before: &Snapshot, after: &Snapshot) -> Vec<String> {
        let mut gone = Vec::new();
        for (table, rows) in &before.tables {
            let now = after.tables.get(table);
            for row in rows {
                if !now.is_some_and(|now| now.binary_search(row).is_ok()) {
                    gone.push(format!("{table}: {row}"));
                }
            }
        }
        // SQLite's own side files come and go with connections.
        let transient = |f: &str| f.ends_with("-wal") || f.ends_with("-shm") || f.ends_with("-journal");
        gone.extend(before.files.iter().filter(|f| !transient(f) && !after.files.contains(f)).map(|f| format!("file {f}")));
        gone
    }

    /// What `after` has that `before` hadn't: rows (`table: row`).
    pub fn added(before: &Snapshot, after: &Snapshot) -> Vec<String> {
        let empty = Vec::new();
        let mut new = Vec::new();
        for (table, rows) in &after.tables {
            let then = before.tables.get(table).unwrap_or(&empty);
            new.extend(rows.iter().filter(|row| then.binary_search(row).is_err()).map(|row| format!("{table}: {row}")));
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn takeover_dir() -> PathBuf {
        let base = std::env::var_os("SSD_DEV_TMP_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let dir = base.join(format!("takeover-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn new_desktop_profile_gets_the_builtin_mailbox_once() {
        let dir = takeover_dir();
        drop(open_desktop_database(&dir).unwrap());
        let first = testing::snapshot(&dir).unwrap();
        assert_eq!(first.tables["accounts"].len(), 1);
        assert!(first.tables["accounts"][0].contains("demo-waftmail"));
        assert!(first.tables["messages"].len() >= 6);
        assert!(first.tables["messages"].iter().any(|row| row.contains("demo-msg-phishing")));
        assert!(first.tables["kv_settings"].iter().any(|row| row.contains("ui.firstRun.freshDesktop")));
        drop(open_desktop_database(&dir).unwrap());
        let reopened = testing::snapshot(&dir).unwrap();
        for table in ["accounts", "messages", "threads", "message_bodies", "attachments", "kv_settings"] {
            assert_eq!(reopened.tables[table], first.tables[table]);
        }
        let old = dir.join("released");
        testing::desktop_launch(&old).unwrap();
        drop(open_desktop_database(&old).unwrap());
        let imported = testing::snapshot(&old).unwrap();
        assert!(!imported.tables["kv_settings"].iter().any(|row| row.contains("ui.firstRun.freshDesktop")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn takeover_refuses_partial_restores_and_allows_retry() {
        use crate::api::DATABASE_FILE;

        let dir = takeover_dir();
        let path = dir.join(DATABASE_FILE);
        for name in ["waftmail.sqlite-wal", "waftmail.sqlite-shm", "waftmail.sqlite-journal", "attachments", "staged-attachments"] {
            let remnant = dir.join(name);
            std::fs::write(&remnant, b"preserve").unwrap();
            assert!(open_desktop_database(&dir).is_err());
            assert!(!path.exists());
            assert_eq!(std::fs::read(&remnant).unwrap(), b"preserve");
            std::fs::remove_file(remnant).unwrap();
        }
        // Clean install, then an interrupted restore with a placeholder main file.
        drop(open_desktop_database(&dir).unwrap());
        testing::desktop_launch(&dir).unwrap();
        let before = testing::snapshot(&dir).unwrap();
        std::fs::rename(&path, dir.join("backup")).unwrap();
        std::fs::write(&path, b"").unwrap();
        assert!(open_desktop_database(&dir).is_err());
        assert_eq!(path.metadata().unwrap().len(), 0);
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(dir.join("backup"), &path).unwrap();
        drop(open_desktop_database(&dir).unwrap());
        assert!(testing::missing(&before, &testing::snapshot(&dir).unwrap()).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn takeover_rejects_unknown_and_future_databases() {
        let dir = takeover_dir();
        let path = dir.join(crate::api::DATABASE_FILE);
        rusqlite::Connection::open(&path).unwrap().execute_batch("CREATE TABLE unrelated(value TEXT)").unwrap();
        assert!(open_desktop_database(&dir).is_err());
        assert_eq!(testing::snapshot(&dir).unwrap().tables.len(), 1);
        std::fs::remove_file(&path).unwrap();
        testing::desktop_launch(&dir).unwrap();
        rusqlite::Connection::open(&path).unwrap().pragma_update(None, "user_version", SUPPORTED_DESKTOP_SCHEMA + 1).unwrap();
        let before = testing::snapshot(&dir).unwrap();
        assert!(open_desktop_database(&dir).is_err());
        let after = testing::snapshot(&dir).unwrap();
        assert_eq!(after.user_version, before.user_version);
        assert_eq!(after.tables, before.tables);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn takeover_keeps_accounts_and_drafts_across_reopens() {
        use crate::models::{AuthMethod, ComposeAttachment, ComposeRequest, ProviderKind};

        let dir = takeover_dir();
        testing::desktop_launch(&dir).unwrap();
        let db = crate::db::Database::open(dir.join(crate::api::DATABASE_FILE)).unwrap();
        let mut account = db.list_accounts().unwrap().remove(0);
        for (id, provider, auth) in [
            ("old-imap", ProviderKind::Fastmail, AuthMethod::Password),
            ("old-oauth", ProviderKind::Outlook, AuthMethod::Oauth),
        ] {
            account.id = id.into();
            account.email = format!("{id}@example.invalid");
            account.provider = provider;
            account.auth_method = auth;
            account.signature = format!("signature {id}");
            account.needs_reauth = false;
            db.insert_account(&account).unwrap();
            db.ensure_default_folders(id).unwrap();
        }
        crate::commands::retire_demo_mailbox(&db, &dir.join("attachments")).unwrap();
        let request = ComposeRequest {
            account_id: "old-imap".into(),
            to: vec!["recipient@example.invalid".into()],
            cc: vec![],
            bcc: vec!["hidden@example.invalid".into()],
            subject: "未发送草稿".into(),
            html_body: "<p>未发送</p>".into(),
            text_body: "未发送".into(),
            in_reply_to: None,
            references: None,
            thread_id: None,
            draft_id: None,
            attachments: vec![ComposeAttachment {
                filename: "草稿.txt".into(),
                mime_type: "text/plain".into(),
                data_base64: "dGVzdA==".into(),
                staged_id: None,
                size: Some(4),
            }],
        };
        let id = crate::commands::persist_draft(&db, request, None).unwrap();
        let saved = serde_json::to_value(db.draft_request(&id).unwrap().unwrap()).unwrap();
        drop(db);
        testing::desktop_launch(&dir).unwrap();
        let before = testing::snapshot(&dir).unwrap();
        assert_eq!(before.user_version, SUPPORTED_DESKTOP_SCHEMA);
        assert_eq!(before.tables["accounts"].len(), 2);
        assert_eq!(before.tables["draft_payloads"].len(), 1);
        for _ in 0..2 {
            let db = open_desktop_database(&dir).unwrap();
            assert_eq!(db.list_accounts().unwrap().len(), 2);
            assert_eq!(serde_json::to_value(db.draft_request(&id).unwrap().unwrap()).unwrap(), saved);
        }
        testing::desktop_launch(&dir).unwrap();
        assert!(testing::missing(&before, &testing::snapshot(&dir).unwrap()).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A desktop mailbox opened by the native client, then by the desktop again (the user going
    /// back): the same schema version, nothing of the desktop's removed or changed, the only
    /// additions the native client's own `ui.*` values (which the desktop never reads), and the
    /// desktop's launch still succeeds on it. Synthetic: the desktop's demo mailbox in a
    /// temporary directory laid out as the real one.
    #[test]
    fn a_desktop_mailbox_survives_the_native_client_and_opens_in_the_desktop_again() {
        let root = std::env::temp_dir().join(format!("identity-takeover-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        let data = data_dir_under(&root).join(DESKTOP_IDENTIFIER);
        testing::desktop_launch(&data).unwrap();
        testing::desktop_change_settings(&data, |s| s.theme = "dark".into()).unwrap();
        std::fs::create_dir_all(data.join("attachments/demo")).unwrap();
        std::fs::write(data.join("attachments/demo/kept.txt"), "synthetic").unwrap();
        // A second launch: the desktop's steady state, which its own launches leave as it is.
        testing::desktop_launch(&data).unwrap();
        let desktop = testing::snapshot(&data).unwrap();
        assert!(desktop.user_version > 0);
        assert!(!desktop.tables["accounts"].is_empty(), "the desktop's demo mailbox: {:?}", desktop.tables.keys());
        testing::desktop_launch(&data).unwrap();
        assert_eq!(testing::snapshot(&data).unwrap(), desktop, "the desktop's own launch changed its data");

        // The native client: its startup open, and the values it keeps of its own.
        let core = crate::Core::open_at_startup(&data).unwrap();
        assert_eq!(core.list_accounts().unwrap().len(), desktop.tables["accounts"].len());
        core.save_ui_value("webStorage.imported", "\"1\"");
        core.save_ui_value("layout.v1", "{\"listWidth\":360}");
        core.flush_ui_values().unwrap();
        drop(core);
        let native = testing::snapshot(&data).unwrap();
        assert_eq!(native.user_version, desktop.user_version);
        assert_eq!(testing::missing(&desktop, &native), Vec::<String>::new());
        let added = testing::added(&desktop, &native);
        assert!(!added.is_empty());
        assert!(added.iter().all(|row| row.starts_with("kv_settings: \"ui.")), "{added:#?}");

        // Back to the desktop: it launches, and keeps what both wrote.
        testing::desktop_launch(&data).unwrap();
        let back = testing::snapshot(&data).unwrap();
        assert_eq!(back.user_version, desktop.user_version);
        assert_eq!(testing::missing(&native, &back), Vec::<String>::new());
        let settings = crate::db::Database::open(data.join(crate::api::DATABASE_FILE)).unwrap().get_settings().unwrap();
        assert_eq!(settings.theme, "dark");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_development_build_has_its_own_identifier() {
        assert!(!PRODUCTION_BUILD);
        assert_eq!(IDENTIFIER, DEVELOPMENT_IDENTIFIER);
        assert!(!IDENTIFIER.starts_with("app.waftmail"));
    }

    #[test]
    fn the_desktop_identifier_is_tauri_s() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../../../src-tauri/tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"].as_str(), Some(DESKTOP_IDENTIFIER));
    }

    #[test]
    fn a_stand_in_inside_the_real_folders_is_refused() {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return };
        assert!(check_stand_in(&home).is_err());
        let library = home.join("Library");
        if library.is_dir() {
            assert!(check_stand_in(&library).is_err());
        }
        // Windows keeps its temporary folder in %LOCALAPPDATA%\Temp, which the rule refuses
        // (CI run 49288665433), so there the folder of its own sits beside the test binary.
        #[cfg(windows)]
        let parent = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
        #[cfg(not(windows))]
        let parent = std::env::temp_dir();
        let own = parent.join(format!("identity-stand-in-{}", std::process::id()));
        std::fs::create_dir_all(own.join("app.waftmail.desktop")).unwrap();
        assert!(check_stand_in(&own).is_ok(), "{:?}", check_stand_in(&own));
        assert!(check_stand_in(&own.join("app.waftmail.desktop")).is_err());
        std::fs::remove_dir_all(&own).unwrap();
    }

    #[test]
    fn a_development_run_has_no_production_data_dir() {
        // No WAFT_TEST_PRODUCTION_HOME in a unit test run.
        if stand_in_home().is_none() {
            assert!(!production());
            assert_eq!(production_data_dir(), None);
        }
    }

    #[test]
    fn the_stand_in_data_dir_is_laid_out_as_the_real_one() {
        let home = std::path::Path::new("/stand-in");
        let dir = data_dir_under(home).join(DESKTOP_IDENTIFIER);
        assert!(dir.starts_with(home));
        if cfg!(target_os = "macos") {
            assert_eq!(dir, home.join("Library/Application Support/app.waftmail.desktop"));
        }
    }
}
