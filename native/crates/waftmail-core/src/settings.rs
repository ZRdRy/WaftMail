//! What the Settings dialog reads and writes besides the plain `get_settings`/`save_settings`
//! of `api.rs`: a change to the app's settings that keeps whatever else is stored (fields this
//! build doesn't know, written by a newer desktop app), the AI service's "review on open"
//! switch, the account profile (sender name and signature), the cache statistics and the
//! legacy image-sender permissions. Each is the database half of the desktop app's command of
//! the same name (`src-tauri/src/commands.rs`).

use rusqlite::OptionalExtension;
use serde_json::{Map, Value};

use crate::api::{Core, Error, Result};
use crate::models::{AccountOrganization, AccountProfileFields, AiConfig, AppSettings};

/// The `kv_settings` rows these write.
const APP_SETTINGS_KEY: &str = "app_settings";
const AI_CONFIG_KEY: &str = "ai_config";

/// An account's name and signature as the Settings dialog edits them (`AccountProfileFields`
/// without the mailbox alias and group, which the compose page leaves as they are).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AccountProfile {
    pub display_name: String,
    pub signature: String,
}

/// A mailbox's profile as Settings › 账号 edits it (`AccountProfileFields`): the sender name,
/// the signature, and the mailbox's alias and group (`accountOrganization`), which are kept
/// with the app's settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MailboxProfile {
    pub display_name: String,
    pub signature: String,
    pub alias: String,
    pub group: String,
}

fn err(e: impl std::fmt::Display) -> Error {
    Error::from(e.to_string())
}

/// `stored` with every field `before` and `after` know set from `after`: a field `after` no
/// longer writes (an empty map, a `None` skipped by serde) is removed, and anything else in
/// `stored` (a field of a newer app) stays as it was. Not an object: replaced by `after`.
pub fn merge_known_fields(stored: Option<Value>, before: &Value, after: &Value) -> Value {
    let (Some(Value::Object(mut stored)), Value::Object(after)) = (stored, after) else {
        return after.clone();
    };
    if let Value::Object(before) = before {
        for key in before.keys() {
            if !after.contains_key(key) {
                stored.remove(key);
            }
        }
    }
    for (key, value) in after {
        stored.insert(key.clone(), value.clone());
    }
    Value::Object(stored)
}

impl Core {
    /// `updateSettings`: applies `change` to the settings as stored now and saves them, in one
    /// transaction. Unlike [`Core::save_settings`] (the app's `save_settings`, which writes
    /// the whole struct) the stored JSON keeps the fields this build doesn't know. Returns the
    /// settings saved.
    ///
    /// The app's command also applies some settings to the system (start at login, the
    /// window theme, the tray and menu bar); that is the caller's to do, or not.
    pub fn update_settings(&self, change: impl FnOnce(&mut AppSettings)) -> Result<AppSettings> {
        // On the app's own write connection (see db_writer.rs): a second connection writing
        // here could make the app's next read-then-write transaction fail as "locked".
        let saved = self.database().with_writer(|conn| {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            let stored: Option<Value> = read_json(&tx, APP_SETTINGS_KEY).map_err(|e| e.to_string())?;
            // As the app reads them: what doesn't parse as settings reads as the defaults.
            let current = stored
                .clone()
                .and_then(|v| serde_json::from_value::<AppSettings>(v).ok())
                .unwrap_or_default();
            let before = serde_json::to_value(&current).map_err(|e| e.to_string())?;
            let mut next = current;
            change(&mut next);
            let after = serde_json::to_value(&next).map_err(|e| e.to_string())?;
            write_json(&tx, APP_SETTINGS_KEY, &merge_known_fields(stored, &before, &after)).map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            // As the desktop's `save_settings`: a change to automatic to-do extraction or its
            // range wakes the scan (todo_list.rs).
            if before.get("autoExtractTodos") != after.get("autoExtractTodos")
                || before.get("todoScanHours") != after.get("todoScanHours")
            {
                crate::todos::wake_auto_scan();
            }
            Ok(next)
        })?;
        crate::net_proxy::apply(&saved);
        Ok(saved)
    }

    /// `aiConfig.autoAnalyzePhishing` (打开邮件时自动获取 AI 复核意见), as stored; off when the
    /// AI service was never set up.
    pub fn ai_auto_analyze_phishing(&self) -> Result<bool> {
        let conn = self.settings_connection()?;
        Ok(read_json(&conn, AI_CONFIG_KEY)?
            .and_then(|v| v.get("autoAnalyzePhishing").and_then(Value::as_bool))
            .unwrap_or(false))
    }

    /// `save_ai_config` with only `autoAnalyzePhishing` changed, as the reading page's switch
    /// saves it (no key given, so the Keychain is not touched). The rest of the stored AI
    /// configuration stays as it is; without one, the defaults are saved with the change.
    pub fn set_ai_auto_analyze_phishing(&self, on: bool) -> Result<()> {
        Ok(self.database().with_writer(|conn| {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            let mut stored = match read_json(&tx, AI_CONFIG_KEY).map_err(|e| e.to_string())? {
                Some(Value::Object(map)) => map,
                _ => match serde_json::to_value(AiConfig::default()).map_err(|e| e.to_string())? {
                    Value::Object(map) => map,
                    _ => Map::new(),
                },
            };
            stored.insert("autoAnalyzePhishing".into(), Value::Bool(on));
            write_json(&tx, AI_CONFIG_KEY, &Value::Object(stored)).map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())
        })?)
    }

    /// `edit_account_profile` from the compose page (默认签名账号): the sender name and
    /// signature change from `original` to `updated`, unless the account changed since
    /// `original` was read (then the app's message, 邮箱资料已更新，请重新打开编辑). The mailbox
    /// alias and group are left alone.
    pub fn edit_account_profile(&self, account_id: &str, original: &AccountProfile, updated: &AccountProfile) -> Result<()> {
        let fields = |p: &AccountProfile| AccountProfileFields {
            display_name: p.display_name.clone(),
            signature: p.signature.clone(),
            organization: AccountOrganization::default(),
        };
        self.database().edit_account_profile(account_id, fields(original), fields(updated))?;
        crate::icloud::touched(self.host());
        Ok(())
    }

    /// `edit_account_profile` from Settings › 账号 (编辑邮箱): each of the sender name,
    /// signature, alias and group changes from `original` to `updated`, unless it changed
    /// since `original` was read (then the app's message, 邮箱资料已更新，请重新打开编辑, and
    /// nothing is saved). Goes through the app's write connection.
    pub fn edit_mailbox_profile(&self, account_id: &str, original: &MailboxProfile, updated: &MailboxProfile) -> Result<()> {
        let fields = |p: &MailboxProfile| AccountProfileFields {
            display_name: p.display_name.clone(),
            signature: p.signature.clone(),
            organization: AccountOrganization { alias: p.alias.clone(), group: p.group.clone() },
        };
        self.database().edit_account_profile(account_id, fields(original), fields(updated))?;
        crate::icloud::touched(self.host());
        Ok(())
    }

    /// `get_cache_stats`: the messages kept locally and the bytes of their stored bodies.
    pub fn cache_stats(&self) -> Result<(i64, i64)> {
        Ok(self.database().get_cache_stats()?)
    }

    /// `list_allowed_image_senders`: senders whose pictures an older version always loaded.
    pub fn allowed_image_senders(&self) -> Result<Vec<String>> {
        Ok(self.database().list_allowed_image_senders()?)
    }

    /// `allow_image_sender`: always loads this sender's pictures.
    pub fn allow_image_sender(&self, email: &str) -> Result<()> {
        Ok(self.database().allow_image_sender(email)?)
    }

    /// `revoke_image_sender`.
    pub fn revoke_image_sender(&self, email: &str) -> Result<()> {
        Ok(self.database().revoke_image_sender(email)?)
    }

    /// For reading only (`query_only`): writes go through the app's write connection.
    pub(crate) fn settings_connection(&self) -> Result<rusqlite::Connection> {
        // Reading UI state during takeover must never recreate a missing mailbox.
        let conn = rusqlite::Connection::open_with_flags(self.database_path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(err)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA query_only = ON;").map_err(err)?;
        Ok(conn)
    }
}

fn read_json(conn: &rusqlite::Connection, key: &str) -> Result<Option<Value>> {
    let json: Option<String> = conn
        .query_row("SELECT value_json FROM kv_settings WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .map_err(err)?;
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
}

fn write_json(conn: &rusqlite::Connection, key: &str, value: &Value) -> Result<()> {
    conn.execute(
        "INSERT INTO kv_settings (key, value_json) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        rusqlite::params![key, value.to_string()],
    )
    .map_err(err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::merge_known_fields;
    use serde_json::json;

    #[test]
    fn merging_keeps_unknown_fields_and_drops_cleared_ones() {
        let stored = json!({ "theme": "light", "futureOption": { "a": 1 }, "accountOrganization": { "x": {} } });
        let before = json!({ "theme": "light", "accountOrganization": { "x": {} } });
        let after = json!({ "theme": "dark" });
        assert_eq!(
            merge_known_fields(Some(stored), &before, &after),
            json!({ "theme": "dark", "futureOption": { "a": 1 } })
        );
    }

    #[test]
    fn what_is_not_an_object_is_replaced() {
        let after = json!({ "theme": "dark" });
        assert_eq!(merge_known_fields(Some(json!("garbage")), &json!({}), &after), after);
        assert_eq!(merge_known_fields(None, &json!({}), &after), after);
    }
}
