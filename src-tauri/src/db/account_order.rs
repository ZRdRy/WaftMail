//! The order the reader gave the mailboxes.
//!
//! It is a row of `kv_settings`, `{"<account id>": <place>}`. A mailbox that has no place yet, such
//! as a new one, comes after the others, the oldest first. The table of the mailboxes stays as it
//! is, so an older version can still open the database.

use super::Database;
use crate::models::Account;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;

const KEY: &str = "account_order";

pub(crate) type AccountPlaces = BTreeMap<String, i64>;

impl Database {
    /// Puts the mailboxes in this order. Those it doesn't name stay as they are, behind the others.
    pub fn reorder_accounts(&self, ids: &[String]) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let now: Vec<String> = Self::accounts_in_order(&tx)?.into_iter().map(|account| account.id).collect();
        let mut next: Vec<&String> = Vec::with_capacity(now.len());
        for id in ids.iter().chain(&now) {
            if now.contains(id) && !next.contains(&id) {
                next.push(id);
            }
        }
        if next.iter().copied().eq(&now) {
            return Ok(());
        }
        let places = next.into_iter().cloned().zip(0..).collect();
        Self::save_account_places_in(&tx, &places)?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub(super) fn accounts_in_order(conn: &Connection) -> Result<Vec<Account>, String> {
        let mut accounts = Self::read_accounts_in(conn, super::ACCOUNTS, None)?;
        let places = Self::account_places_in(conn)?;
        accounts.sort_by_key(|account| places.get(&account.id).copied().unwrap_or(i64::MAX));
        Ok(accounts)
    }

    /// What can't be read counts as no order.
    pub(crate) fn account_places_in(conn: &Connection) -> Result<AccountPlaces, String> {
        let stored: Option<String> = conn
            .query_row("SELECT value_json FROM kv_settings WHERE key=?1", [KEY], |row| row.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(stored.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
    }

    pub(crate) fn save_account_places_in(conn: &Connection, places: &AccountPlaces) -> Result<(), String> {
        let json = serde_json::to_string(places).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO kv_settings (key, value_json) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
            params![KEY, json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(super) fn forget_account_place(conn: &Connection, id: &str) -> Result<(), String> {
        let mut places = Self::account_places_in(conn)?;
        if places.remove(id).is_some() {
            Self::save_account_places_in(conn, &places)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mailboxes named a, b, c…, each added later than the one before.
    fn mailboxes(db: &Database, names: &str) {
        db.seed_demo_if_empty().unwrap();
        let sample = db.list_accounts().unwrap().into_iter().find(|account| account.id == "demo-waftmail");
        for name in names.chars() {
            let mut account = sample.clone().unwrap_or_else(|| db.list_accounts().unwrap().remove(0));
            account.id = name.into();
            account.email = format!("{name}@example.invalid");
            account.created_at = i64::from(u32::from(name));
            db.insert_account(&account).unwrap();
        }
        if sample.is_some() {
            db.delete_account("demo-waftmail").unwrap();
        }
    }

    fn order(db: &Database) -> String {
        db.list_accounts().unwrap().into_iter().map(|account| account.id).collect()
    }

    fn reorder(db: &Database, names: &str) {
        db.reorder_accounts(&names.chars().map(String::from).collect::<Vec<_>>()).unwrap();
    }

    fn stored(db: &Database) -> Option<String> {
        let conn = db.conn.lock().unwrap();
        conn.query_row("SELECT value_json FROM kv_settings WHERE key=?1", [KEY], |row| row.get(0)).optional().unwrap()
    }

    #[test]
    fn mailboxes_stay_in_the_order_the_reader_gave_them() {
        let dir = std::env::temp_dir().join(format!("waftmail-account-order-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("waftmail.sqlite");
        {
            let db = Database::open(&path).unwrap();
            mailboxes(&db, "abc");
            assert_eq!(order(&db), "abc");
            reorder(&db, "abc");
            assert_eq!(stored(&db), None, "nothing was changed");
            reorder(&db, "cab");
            assert_eq!(order(&db), "cab");
            // A new one is the last, until it is moved.
            mailboxes(&db, "ed");
            assert_eq!(order(&db), "cabde");
            reorder(&db, "ecabd");
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(order(&db), "ecabd");
        assert_eq!(db.get_account("a").unwrap().unwrap().email, "a@example.invalid");
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_order_from_an_older_list_loses_no_mailbox() {
        let db = Database::open_in_memory().unwrap();
        mailboxes(&db, "abcd");
        // It names one that is gone and one twice, and doesn't know of two others.
        reorder(&db, "dxda");
        assert_eq!(order(&db), "dabc");
        reorder(&db, "");
        assert_eq!(order(&db), "dabc");
    }

    #[test]
    fn a_removed_mailbox_leaves_no_place_behind() {
        let db = Database::open_in_memory().unwrap();
        mailboxes(&db, "abc");
        reorder(&db, "cba");
        db.delete_account("c").unwrap();
        assert_eq!(stored(&db).as_deref(), Some(r#"{"a":2,"b":1}"#));
        assert_eq!(order(&db), "ba");
    }

    #[test]
    fn an_order_that_cannot_be_read_is_none() {
        let db = Database::open_in_memory().unwrap();
        mailboxes(&db, "abc");
        for broken in ["", "{", "[2,1,0]", "null", r#"{"c":"first"}"#, r#"{"c":0,"c":1,"a":null}"#] {
            db.conn.lock().unwrap()
                .execute("INSERT OR REPLACE INTO kv_settings (key, value_json) VALUES (?1, ?2)", [KEY, broken])
                .unwrap();
            assert_eq!(order(&db), "abc", "{broken}");
        }
        reorder(&db, "bca");
        assert_eq!(order(&db), "bca");
    }
}
