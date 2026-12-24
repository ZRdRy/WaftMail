//! The app's write connection, for what the native client writes itself.
//!
//! Compiled as a child of the app's `db` module (see `mod app` in lib.rs), which is what lets it
//! reach `Database::conn` without changing `src-tauri/src/db/mod.rs`.
//!
//! Why: the app writes through one connection, behind one lock, and its transactions start
//! deferred (`unchecked_transaction`, `transaction`): they read, then write. With WAL, a second
//! connection that commits between that read and that write makes the write fail at once with
//! SQLITE_BUSY ("database is locked"), whatever the busy timeout. The app never has a second
//! writer, so it never hits this. The native client's own writes (interface state, settings)
//! used to open connections of their own, and a drop onto a folder right after switching
//! mailbox failed this way. Going through this lock instead, they queue behind the app's writes
//! like the app's own commands do.

use rusqlite::{Connection, OptionalExtension};

impl super::Database {
    /// The account and conversation of a message that is still unread and not junk.
    pub(crate) fn unread_message(&self, message_id: &str) -> Result<Option<(String, String)>, String> {
        self.with_writer(|conn| {
            conn.query_row(
                "SELECT account_id,thread_id FROM messages WHERE id=?1 AND is_unread=1 AND is_spam=0",
                [message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())
        })
    }

    /// Runs `write` on the connection the app writes with, holding its lock for the duration.
    /// Keep it short, and off the UI thread: a sync can hold this lock while it stores mail.
    pub(crate) fn with_writer<T>(&self, write: impl FnOnce(&mut Connection) -> Result<T, String>) -> Result<T, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        write(&mut conn)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Database;
    use std::sync::mpsc;
    use std::time::Duration;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("waftmail-core-writer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("waftmail.sqlite")
    }

    /// The app's transactions read, then write. Runs one on the app's write connection that
    /// waits between the two for `other` to write meanwhile, and returns how its write ended.
    fn app_transaction_with(path: &std::path::Path, other: impl FnOnce(&Database) -> Result<(), String>) -> (Result<(), String>, Result<(), String>) {
        let db = Database::open(path).unwrap();
        let (read_done, wait_read) = mpsc::channel();
        let app = {
            let db = db.clone();
            std::thread::spawn(move || {
                db.with_writer(|conn| {
                    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
                    let _: i64 = tx.query_row("SELECT COUNT(*) FROM kv_settings", [], |r| r.get(0)).map_err(|e| e.to_string())?;
                    read_done.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(300));
                    tx.execute("INSERT INTO kv_settings (key, value_json) VALUES ('app.write', '1')", [])
                        .map_err(|e| e.to_string())?;
                    tx.commit().map_err(|e| e.to_string())
                })
            })
        };
        wait_read.recv().unwrap();
        let other = other(&db);
        (app.join().unwrap(), other)
    }

    /// What used to happen: a second connection's write between the app's read and its write
    /// makes the app's write fail at once ("database is locked"), busy timeout or not.
    #[test]
    fn a_second_writer_breaks_the_apps_read_then_write_transaction() {
        let path = scratch("second");
        let (app, other) = app_transaction_with(&path, |_| {
            let conn = rusqlite::Connection::open(&path).map_err(|e| e.to_string())?;
            conn.busy_timeout(Duration::from_secs(5)).map_err(|e| e.to_string())?;
            conn.execute("INSERT INTO kv_settings (key, value_json) VALUES ('ui.x', '\"1\"')", [])
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
        assert!(other.is_ok(), "{other:?}");
        let error = app.expect_err("the app's write should have failed");
        assert!(error.contains("locked") || error.contains("busy"), "{error}");
    }

    /// Through the app's write connection the native write waits its turn, and both land.
    #[test]
    fn writes_through_the_apps_connection_wait_their_turn() {
        let path = scratch("shared");
        let (app, other) = app_transaction_with(&path, |db| {
            db.with_writer(|conn| {
                conn.execute("INSERT INTO kv_settings (key, value_json) VALUES ('ui.x', '\"1\"')", [])
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
        });
        assert_eq!(app, Ok(()));
        assert_eq!(other, Ok(()));
        let conn = rusqlite::Connection::open(&path).unwrap();
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM kv_settings WHERE key IN ('app.write', 'ui.x')", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 2);
    }
}
