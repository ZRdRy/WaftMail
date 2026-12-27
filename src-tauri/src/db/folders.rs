use super::{Database, MutationOpPayload};
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;

pub(crate) struct FolderTarget {
    pub account_id: String,
    pub remote_name: String,
    pub is_system: bool,
    pub path: Vec<String>,
}

impl Database {
    pub(crate) fn label_target(&self, id: &str) -> Result<FolderTarget, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT account_id,remote_name,is_system,display_path_json,name FROM folders
             WHERE id=?1 AND role='label' AND is_present=1",
            [id],
            |row| Ok(FolderTarget {
                account_id: row.get(0)?,
                remote_name: row.get(1)?,
                is_system: row.get(2)?,
                path: match row.get::<_, Option<String>>(3)?.and_then(|json| serde_json::from_str(&json).ok()) {
                    Some(path) => path,
                    None => vec![row.get(4)?],
                },
            }),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "该标签已不存在，请刷新".into())
    }

    pub(crate) fn set_folder_hidden(&self, id: &str, hidden: bool) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let changed = conn.execute(
            "UPDATE folders SET is_hidden=?2 WHERE id=?1 AND is_present=1
             AND role='label' AND is_system=1",
            params![id, hidden],
        ).map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err("只有系统标签可以隐藏或恢复".into());
        }
        self.record_sync_change(|changes| changes.folders_changed = true);
        Ok(())
    }

    /// Stores a folder that was just made on the server, below the account's others.
    pub(crate) fn add_label(
        &self, account: &str, name: &str, remote: &str, path: Option<&[String]>,
    ) -> Result<String, String> {
        let order = self.read.lock().map_err(|e| e.to_string())?.query_row(
            "SELECT COALESCE(MAX(sort_order),0)+1 FROM folders WHERE account_id=?1",
            [account],
            |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        self.upsert_catalog_folder(account, name, remote, "label", None, order, Some(false), path)
    }

    pub(crate) fn update_catalog_label(
        &self, account: &str, remote: &str, name: Option<&str>,
    ) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let changed = tx.execute(
            "UPDATE folders SET name=COALESCE(?3,name),is_present=(?3 IS NOT NULL)
             WHERE account_id=?1 AND remote_name=?2 AND role='label' AND is_present=1",
            params![account, remote, name],
        ).map_err(|e| e.to_string())?;
        if let Some(name) = name.filter(|_| changed > 0) {
            let old = tx.query_row(
                "SELECT display_path_json FROM folders WHERE account_id=?1 AND remote_name=?2",
                params![account, remote],
                |row| row.get::<_, Option<String>>(0),
            ).map_err(|e| e.to_string())?;
            if let Some(old) = old.and_then(|value| serde_json::from_str::<Vec<String>>(&value).ok())
                .filter(|path| !path.is_empty()) {
                let mut stmt = tx.prepare(
                    "SELECT id, display_path_json FROM folders WHERE account_id=?1
                     AND is_present=1 AND display_path_json IS NOT NULL",
                ).map_err(|e| e.to_string())?;
                let paths = stmt.query_map([account], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                }).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
                for (id, value) in paths {
                    let Ok(mut path) = serde_json::from_str::<Vec<String>>(&value) else { continue };
                    if path.starts_with(&old) {
                        path[old.len() - 1] = name.to_owned();
                        let path = serde_json::to_string(&path).map_err(|e| e.to_string())?;
                        tx.execute("UPDATE folders SET display_path_json=?2 WHERE id=?1", params![id, path])
                            .map_err(|e| e.to_string())?;
                    }
                }
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        if changed > 0 {
            self.record_sync_change(|changes| changes.folders_changed = true);
        }
        Ok(())
    }

    pub(crate) fn reconcile_imap_folders(&self, account: &str, listed: &[&str]) -> Result<(), String> {
        let listed = serde_json::to_string(listed).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        // Keep the mailbox IDs and cached mail for offline reading and recovery.
        let changed = conn.execute(
            "UPDATE folders SET is_present=0 WHERE account_id=?1 AND role='label' AND is_present=1
             AND remote_name NOT IN (SELECT value FROM json_each(?2))",
            params![account, listed],
        ).map_err(|e| e.to_string())?;
        if changed > 0 {
            self.record_sync_change(|changes| changes.folders_changed = true);
        }
        Ok(())
    }

    pub(crate) fn rename_imap_folders(
        &self, account: &str, renames: &[(String, String, String, Vec<String>)],
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut moved = HashMap::new();
        for (old, new, display, path) in renames {
            let path = serde_json::to_string(path).map_err(|e| e.to_string())?;
            // Reusing a previously deleted name can have a different UID epoch and cached mail.
            // Let the next listing reconcile that name against the server.
            let changed = tx.execute(
                "UPDATE folders SET remote_name=?3,name=?4,display_path_json=?5
                 WHERE account_id=?1 AND remote_name=?2 AND is_present=1
                   AND NOT EXISTS (SELECT 1 FROM folders WHERE account_id=?1 AND remote_name=?3)",
                params![account, old, new, display, path],
            ).map_err(|e| e.to_string())?;
            if changed > 0 {
                moved.insert(old.as_str(), new.as_str());
            } else {
                tx.execute(
                    "UPDATE folders SET is_present=0 WHERE account_id=?1 AND remote_name=?2",
                    params![account, old],
                ).map_err(|e| e.to_string())?;
            }
        }
        if !moved.is_empty() {
            let mut stmt = tx.prepare(
                "SELECT op_id,payload_json FROM pending_ops WHERE account_id=?1 AND state='pending'",
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map([account], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?;
            for row in rows {
                let (id, raw) = row.map_err(|e| e.to_string())?;
                let Ok(mut payload) = serde_json::from_str::<MutationOpPayload>(&raw) else { continue };
                let mut changed = false;
                for (folder, _) in &mut payload.remote_uids {
                    if let Some(&name) = moved.get(folder.as_str()) {
                        if let Some(epoch) = payload.uid_validities.get(folder).copied() {
                            payload.uid_validities.insert(name.to_owned(), epoch);
                        }
                        *folder = name.to_owned();
                        changed = true;
                    }
                }
                if changed {
                    payload.uid_validities.retain(|name, _| !moved.contains_key(name.as_str()));
                    let payload = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
                    tx.execute("UPDATE pending_ops SET payload_json=?2 WHERE op_id=?1", params![id, payload])
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.record_sync_change(|changes| changes.folders_changed = true);
        Ok(())
    }
}
