//! What iCloud sync (src/icloud) reads and writes in the mail database: mailboxes, settings,
//! snoozed conversations and to-dos. Mail itself never goes through iCloud; every device has it
//! from the mail server. A letter is therefore named by its mailbox and its Message-ID here, not
//! by the ids this database gives it.
//!
//! Compiled as a child of the app's `db` module, like db_writer.rs, which is what lets it use the
//! app's own queries. Everything runs on the write connection, in the transaction of one round.

use rusqlite::hooks::Action;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::account_order::AccountPlaces;
use super::Database;
use crate::models::{Account, AppSettings};

const SETTINGS: &str = "app_settings";
const REAL_ACCOUNTS: &str = "SELECT id, email, display_name, provider, auth_method, color,
    signature, server_config_json, needs_reauth, last_synced_at, created_at, 0
    FROM accounts WHERE provider <> 'demo' AND (?1 IS NULL OR id = ?1) ORDER BY created_at, id";

/// A to-do of a letter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct MailTodo {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    #[serde(default)]
    pub done: bool,
}

/// A to-do the reader wrote.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct OwnTodo {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    #[serde(default)]
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<i64>,
}

/// A letter found by its Message-ID.
pub(crate) struct Letter {
    pub id: String,
    pub thread_id: String,
}

/// A conversation put off until later.
pub(crate) struct Snoozed {
    pub account_id: String,
    pub thread_id: String,
    pub until: i64,
    /// Of its newest letter; `None` if none has one.
    pub message_id: Option<String>,
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn rows<T>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, String> {
    let mut statement = conn.prepare_cached(sql).map_err(text)?;
    let found = statement.query_map(params, read).map_err(text)?;
    found.collect::<rusqlite::Result<_>>().map_err(text)
}

impl Database {
    /// Runs `run` in one transaction on the write connection. Nothing is written if it fails.
    pub(crate) fn in_transaction<T>(&self, run: impl FnOnce(&Transaction<'_>) -> Result<T, String>) -> Result<T, String> {
        self.with_writer(|conn| {
            let tx = conn.transaction().map_err(text)?;
            let result = run(&tx)?;
            tx.commit().map_err(text)?;
            Ok(result)
        })
    }

    /// Calls `changed` after something that iCloud sync carries may have changed, whoever changed
    /// it: a setting or template, a to-do, a sender whose pictures are allowed, a new or removed
    /// mailbox. It runs while the database is locked, so it must only take a note.
    pub(crate) fn watch_synced_tables(&self, changed: impl Fn() + Send + 'static) -> Result<(), String> {
        self.with_writer(|conn| {
            let watch = move |action: Action, _: &str, table: &str, _: i64| {
                let ours = match table {
                    "kv_settings" | "mail_todos" | "allowed_image_senders" => true,
                    // Every mail check writes to a mailbox's row.
                    "accounts" => action != Action::SQLITE_UPDATE,
                    _ => false,
                };
                if ours {
                    changed();
                }
            };
            conn.update_hook(Some(watch)).map_err(text)
        })
    }

    pub(crate) fn real_accounts(&self) -> Result<Vec<Account>, String> {
        let conn = self.quick.lock().map_err(text)?;
        real_accounts(&conn)
    }

    pub(crate) fn stored_json(&self, key: &str) -> Result<Option<Value>, String> {
        let conn = self.quick.lock().map_err(text)?;
        stored_json(&conn, key)
    }
}

/// Every mailbox but the sample one, the oldest first.
pub(crate) fn real_accounts(conn: &Connection) -> Result<Vec<Account>, String> {
    Database::read_accounts_in(conn, REAL_ACCOUNTS, None)
}

pub(crate) fn add_account(conn: &Connection, account: &Account) -> Result<(), String> {
    Database::insert_account_in(conn, account)?;
    Database::ensure_default_folders_in(conn, &account.id)
}

pub(crate) fn set_account_names(conn: &Connection, account: &Account) -> Result<(), String> {
    conn.execute(
        "UPDATE accounts SET display_name = ?2, color = ?3, signature = ?4 WHERE id = ?1",
        params![account.id, account.display_name, account.color, account.signature],
    )
    .map_err(text)?;
    Ok(())
}

/// The order of the mailboxes, by account id: see `account_order.rs`.
pub(crate) fn account_places(conn: &Connection) -> Result<AccountPlaces, String> {
    Database::account_places_in(conn)
}

pub(crate) fn set_account_places(conn: &Connection, changed: Vec<(String, i64)>) -> Result<(), String> {
    if changed.is_empty() {
        return Ok(());
    }
    let mut places = account_places(conn)?;
    places.extend(changed);
    Database::save_account_places_in(conn, &places)
}

pub(crate) fn stored_json(conn: &Connection, key: &str) -> Result<Option<Value>, String> {
    let json: Option<String> = conn
        .query_row("SELECT value_json FROM kv_settings WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .map_err(text)?;
    Ok(json.and_then(|json| serde_json::from_str(&json).ok()))
}

pub(crate) fn store_json(conn: &Connection, key: &str, value: &Value) -> Result<(), String> {
    conn.execute(
        "INSERT INTO kv_settings (key, value_json) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        params![key, value.to_string()],
    )
    .map_err(text)?;
    Ok(())
}

pub(crate) fn settings(conn: &Connection) -> Result<AppSettings, String> {
    Database::get_settings_in(conn)
}

/// Changes the settings and keeps the fields this version doesn't know, as
/// [`crate::Core::update_settings`] does.
pub(crate) fn change_settings(conn: &Connection, change: impl FnOnce(&mut AppSettings)) -> Result<(), String> {
    let mut settings = settings(conn)?;
    let before = serde_json::to_value(&settings).map_err(text)?;
    change(&mut settings);
    let after = serde_json::to_value(&settings).map_err(text)?;
    if after == before {
        return Ok(());
    }
    let stored = stored_json(conn, SETTINGS)?;
    store_json(conn, SETTINGS, &crate::settings::merge_known_fields(stored, &before, &after))
}

/// The senders whose pictures are always loaded, the newest permission first.
pub(crate) fn image_senders(conn: &Connection, limit: usize) -> Result<Vec<String>, String> {
    rows(
        conn,
        "SELECT sender_email FROM allowed_image_senders ORDER BY created_at DESC, sender_email LIMIT ?1",
        [limit as i64],
        |r| r.get(0),
    )
}

pub(crate) fn is_image_sender(conn: &Connection, email: &str) -> Result<bool, String> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM allowed_image_senders WHERE sender_email = ?1)", [email], |r| r.get(0))
        .map_err(text)
}

pub(crate) fn set_image_sender(conn: &Connection, email: &str, allowed: bool, now: i64) -> Result<(), String> {
    if allowed {
        conn.execute("INSERT OR IGNORE INTO allowed_image_senders (sender_email, created_at) VALUES (?1, ?2)", params![email, now])
    } else {
        conn.execute("DELETE FROM allowed_image_senders WHERE sender_email = ?1", [email])
    }
    .map_err(text)?;
    Ok(())
}

/// The letters with this Message-ID in a mailbox (a copy in another folder has the same), the one
/// that has to-dos or is in the inbox first.
pub(crate) fn letters(conn: &Connection, account_id: &str, message_id: &str) -> Result<Vec<Letter>, String> {
    rows(
        conn,
        "SELECT m.id, m.thread_id FROM messages m
         WHERE m.thread_id = (SELECT thread_id FROM message_references WHERE account_id = ?1 AND reference_id = ?2)
           AND m.account_id = ?1 AND trim(m.rfc_message_id, '<> ') = ?2
         ORDER BY EXISTS(SELECT 1 FROM mail_todos t WHERE t.message_id = m.id) DESC,
                  m.in_inbox DESC, m.is_draft, m.rowid",
        [account_id, message_id],
        |r| Ok(Letter { id: r.get(0)?, thread_id: r.get(1)? }),
    )
}

pub(crate) fn snoozed(conn: &Connection) -> Result<Vec<Snoozed>, String> {
    rows(
        conn,
        "SELECT t.account_id, t.id, t.snooze_until,
                (SELECT trim(m.rfc_message_id, '<> ') FROM messages m
                 WHERE m.thread_id = t.id AND m.is_draft = 0 AND trim(m.rfc_message_id, '<> ') <> ''
                 ORDER BY m.date DESC, m.rowid DESC LIMIT 1)
         FROM threads t WHERE t.snooze_until IS NOT NULL AND t.is_trash = 0",
        [],
        |r| Ok(Snoozed { account_id: r.get(0)?, thread_id: r.get(1)?, until: r.get(2)?, message_id: r.get(3)? }),
    )
}

/// Puts a conversation off, as 稍后 does, if it is in the inbox (or already put off).
pub(crate) fn snooze(conn: &Connection, thread_id: &str, until: i64) -> Result<(), String> {
    conn.execute(
        "UPDATE threads SET snooze_until = ?2, in_inbox = 0
         WHERE id = ?1 AND is_trash = 0 AND is_spam = 0 AND (in_inbox = 1 OR snooze_until IS NOT NULL)",
        params![thread_id, until],
    )
    .map_err(text)?;
    Ok(())
}

/// Takes that back. A conversation that has left the inbox meanwhile does not come back to it.
pub(crate) fn unsnooze(conn: &Connection, thread_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE threads SET snooze_until = NULL,
                in_inbox = EXISTS(SELECT 1 FROM messages m WHERE m.thread_id = threads.id AND m.in_inbox = 1)
         WHERE id = ?1 AND snooze_until IS NOT NULL",
        [thread_id],
    )
    .map_err(text)?;
    Ok(())
}

/// The to-dos of letters, with the mailbox and the Message-ID of each.
pub(crate) fn mail_todos(conn: &Connection) -> Result<Vec<(String, String, MailTodo)>, String> {
    rows(
        conn,
        "SELECT m.account_id, trim(m.rfc_message_id, '<> '), t.id, t.title, t.due_on, t.completed
         FROM mail_todos t JOIN messages m ON m.id = t.message_id
         WHERE trim(m.rfc_message_id, '<> ') <> '' ORDER BY t.rowid",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, MailTodo { id: r.get(2)?, title: r.get(3)?, due: r.get(4)?, done: r.get(5)? })),
    )
}

/// Whether this device has looked for to-dos in a letter. Then, if it has none, the reader took
/// them away; a letter that was moved is a new one here and has not been looked through.
pub(crate) fn looked_through(conn: &Connection, copies: &[Letter]) -> Result<bool, String> {
    for copy in copies {
        let sql = "SELECT EXISTS(SELECT 1 FROM mail_todo_scans WHERE message_id = ?1)";
        if conn.query_row(sql, [&copy.id], |r| r.get(0)).map_err(text)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Replaces the to-dos of a letter, given all its copies. It counts as looked through, so that
/// this device doesn't ask the AI service about it again.
pub(crate) fn set_mail_todos(conn: &Connection, copies: &[Letter], todos: &[MailTodo]) -> Result<(), String> {
    let Some(letter) = copies.first() else { return Ok(()) };
    for copy in copies {
        conn.execute("DELETE FROM mail_todos WHERE message_id = ?1", [&copy.id]).map_err(text)?;
    }
    conn.execute("INSERT OR IGNORE INTO mail_todo_scans (message_id) VALUES (?1)", [&letter.id]).map_err(text)?;
    for todo in todos {
        conn.execute(
            "INSERT OR REPLACE INTO mail_todos (id, message_id, title, due_on, completed) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![todo.id, letter.id, todo.title, todo.due, todo.done],
        )
        .map_err(text)?;
    }
    Ok(())
}

/// The reader's own to-dos: the id, the mailbox (`None`: all) and the rest.
pub(crate) fn own_todos(conn: &Connection) -> Result<Vec<(String, Option<String>, OwnTodo)>, String> {
    rows(
        conn,
        "SELECT id, account_id, title, due_on, completed, created_at FROM mail_todos WHERE message_id IS NULL",
        [],
        |r| {
            let todo = OwnTodo { title: r.get(2)?, due: r.get(3)?, done: r.get(4)?, created: r.get(5)? };
            Ok((r.get(0)?, r.get(1)?, todo))
        },
    )
}

pub(crate) fn set_own_todo(conn: &Connection, id: &str, account_id: Option<&str>, todo: Option<&OwnTodo>) -> Result<(), String> {
    match todo {
        Some(todo) => conn.execute(
            "INSERT INTO mail_todos (id, message_id, account_id, title, due_on, completed, created_at)
             VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET account_id = excluded.account_id, title = excluded.title,
                due_on = excluded.due_on, completed = excluded.completed",
            params![id, account_id, todo.title, todo.due, todo.done, todo.created],
        ),
        None => conn.execute("DELETE FROM mail_todos WHERE id = ?1 AND message_id IS NULL", [id]),
    }
    .map_err(text)?;
    Ok(())
}
