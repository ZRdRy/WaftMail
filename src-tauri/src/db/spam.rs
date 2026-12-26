use super::{
    add_remote_target, folder_for_role, queue_mutation, recompute_thread_aggregates, remote_target,
    MutationOpPayload, PendingOp, REMOTE_TARGET,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;

impl super::Database {
    // A fast round trip can put mail back under a new UID before the queued
    // notSpam finds it in Junk. Only a complete pull can confirm that outcome.
    pub(crate) fn reconcile_spam_returns(&self, account: &str, listed: &[&str]) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let candidates = {
            let mut stmt = tx.prepare_cached(
                "SELECT op_id,payload_json FROM pending_ops WHERE account_id=?1 AND queue='mutation'
                 AND state='failed' AND last_error=?2 AND json_extract(payload_json,'$.action')='notSpam'",
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map(params![account, crate::mail::imap::SPAM_NOT_FOUND], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }).map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
        };
        for (op_id, json) in candidates {
            let payload: MutationOpPayload = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            if confirmed_return(&tx, account, &payload, listed)? {
                tx.execute("DELETE FROM pending_ops WHERE op_id=?1", [op_id]).map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }
}

fn confirmed_return(
    conn: &Connection,
    account: &str,
    payload: &MutationOpPayload,
    listed: &[&str],
) -> Result<bool, String> {
    if payload.remote_uids.is_empty() || payload.remote_uids.len() != payload.rfc_message_ids.len() {
        return Ok(false);
    }
    // Use physical folder membership, not the optimistic is_spam/in_inbox flags.
    // A copy still in Junk, an older duplicate or an epoch change is ambiguous.
    let mut check = conn.prepare_cached(
        "SELECT COUNT(*)=1 AND COUNT(*) FILTER (WHERE f.remote_name=?3 AND f.uid_validity=?4
             AND m.uid_validity=?4 AND m.remote_uid>?5 AND h.message_id IS NULL
             AND (f.id=?6 OR (?6 IS NULL AND f.role='inbox')))=1
         FROM folders f JOIN messages m ON m.folder_id=f.id AND m.account_id=f.account_id
         LEFT JOIN imap_folder_moves h ON h.message_id=m.id
         WHERE f.account_id=?1 AND m.rfc_message_id=?2 AND m.remote_uid IS NOT NULL
           AND (f.role='spam' OR f.remote_name=?3)",
    ).map_err(|e| e.to_string())?;
    let mut seen = std::collections::HashSet::new();
    for ((folder, uid), id) in payload.remote_uids.iter().zip(&payload.rfc_message_ids) {
        let Some(&epoch) = payload.uid_validities.get(folder) else { return Ok(false) };
        if epoch <= 0 || *uid <= 0 || !listed.contains(&folder.as_str()) || id.trim().is_empty() || !seen.insert(id) {
            return Ok(false);
        }
        let confirmed: bool = check.query_row(
            params![account, id, folder, epoch, uid, payload.target_folder_id], |r| r.get(0),
        ).map_err(|e| e.to_string())?;
        if !confirmed {
            return Ok(false);
        }
    }
    Ok(true)
}

// A message's physical folder still names the old UID until the next IMAP pull.
// Prefer local Trash/Archive decisions over that stale folder. Starred and Snoozed
// are views, so keep the underlying folder and the reminder separately.
pub(super) fn remember(conn: &Connection, thread: &str, only: Option<&str>) -> Result<(), String> {
    let now = Utc::now().timestamp_millis();
    conn.execute(
        "DELETE FROM spam_origins WHERE moved_at < ?1",
        [now - 180 * 86_400_000_i64],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO spam_origins
         (account_id,message_id,thread_id,rfc_message_id,folder_id,role,was_draft,was_sent,snooze_until,moved_at)
         SELECT m.account_id,m.id,m.thread_id,m.rfc_message_id,COALESCE(moved.id,m.folder_id),
            CASE WHEN m.is_trash THEN 'trash'
                 WHEN m.is_draft THEN 'drafts'
                 WHEN moved.id IS NOT NULL THEN 'label'
                 WHEN m.is_sent AND NOT m.in_inbox THEN 'sent'
                 WHEN m.in_inbox THEN 'inbox'
                 WHEN t.is_archived OR f.role IN ('archive','all','inbox') THEN 'archive'
                 WHEN f.role='label' THEN 'label'
                 ELSE 'inbox' END,
            m.is_draft,m.is_sent,t.snooze_until,?3
         FROM messages m JOIN threads t ON t.id=m.thread_id LEFT JOIN folders f ON f.id=m.folder_id
         LEFT JOIN folders moved ON moved.id=t.folder_id AND moved.role='label' AND moved.account_id=m.account_id
            AND NOT EXISTS(SELECT 1 FROM messages other WHERE other.thread_id=t.id AND other.folder_id=moved.id)
         WHERE m.thread_id=?1 AND m.is_spam=0 AND ((?2 IS NULL AND m.is_trash=t.is_trash) OR m.id=?2)",
        params![thread, only, now],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

struct Origin {
    id: String,
    role: String,
    folder: Option<String>,
    draft: bool,
    sent: bool,
    snooze: Option<i64>,
}

// Consume one note per copy, preferring the original row. After a server MOVE
// the Message-ID may be the only identifier that survived the change of UID.
fn take_origin(
    conn: &Connection,
    account: &str,
    id: &str,
    rfc: &str,
) -> Result<Option<Origin>, String> {
    let origin = conn
        .query_row(
            "SELECT o.message_id,o.role,f.id,o.was_draft,o.was_sent,o.snooze_until
         FROM spam_origins o LEFT JOIN folders f ON f.id=o.folder_id AND f.account_id=o.account_id
              AND f.is_present=1 AND f.role=o.role
         WHERE o.account_id=?1 AND (o.message_id=?2 OR (o.rfc_message_id=?3 AND trim(?3)<>''
             AND NOT EXISTS(SELECT 1 FROM messages other WHERE other.id=o.message_id)))
         ORDER BY o.message_id=?2 DESC, o.moved_at DESC, o.role='inbox' DESC, o.message_id LIMIT 1",
            params![account, id, rfc],
            |r| {
                Ok(Origin {
                    id: r.get(0)?,
                    role: r.get(1)?,
                    folder: r.get(2)?,
                    draft: r.get(3)?,
                    sent: r.get(4)?,
                    snooze: r.get(5)?,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(note) = &origin {
        conn.execute(
            "DELETE FROM spam_origins WHERE account_id=?1 AND message_id=?2",
            params![account, note.id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(origin)
}

// The selection can still name the old conversation when a pull replaces the
// source UID. Only act on an unambiguous replacement, never its new neighbours.
pub(super) fn restore_relocated(conn: &Connection, thread: &str) -> Result<Vec<PendingOp>, String> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT o.account_id,m.thread_id,m.id FROM spam_origins o
         JOIN messages m ON m.account_id=o.account_id AND m.rfc_message_id=o.rfc_message_id
         WHERE o.thread_id=?1 AND trim(o.rfc_message_id)<>'' AND m.is_spam=1 AND m.is_trash=0
           AND NOT EXISTS(SELECT 1 FROM messages old WHERE old.id=o.message_id)
           AND NOT EXISTS(SELECT 1 FROM spam_origins other WHERE other.account_id=o.account_id
               AND other.rfc_message_id=o.rfc_message_id AND other.message_id<>o.message_id)
         GROUP BY o.account_id,o.message_id HAVING count(*)=1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([thread], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let copies = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    let mut ops = Vec::new();
    for (account, current, id) in copies {
        ops.extend(restore(conn, &account, &current, false, Some(&id))?);
    }
    Ok(ops)
}

pub(super) fn restore(
    conn: &Connection,
    account: &str,
    thread: &str,
    local_only: bool,
    only: Option<&str>,
) -> Result<Vec<PendingOp>, String> {
    let mut stmt = conn.prepare_cached(
        "SELECT id,rfc_message_id,is_draft,is_sent FROM messages
         WHERE thread_id=?1 AND is_spam=1 AND is_trash=0 AND (?2 IS NULL OR id=?2) ORDER BY date,rowid",
    ).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![thread, only], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, bool>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let messages = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    if messages.is_empty() {
        return Ok(Vec::new());
    }

    let now = Utc::now().timestamp_millis();
    let mut groups = BTreeMap::new();
    let mut archived = false;
    let mut snooze = None;
    let mut last_folder = None;
    let mut last_id = None;
    let mut target = conn
        .prepare_cached(&format!("{REMOTE_TARGET} WHERE m.id=?1"))
        .map_err(|e| e.to_string())?;
    for (id, rfc, draft, sent) in messages {
        let mut origin = take_origin(conn, account, &id, &rfc)?.unwrap_or_else(|| Origin {
            id: id.clone(),
            role: if draft {
                "drafts"
            } else if sent {
                "sent"
            } else {
                "inbox"
            }
            .into(),
            folder: None,
            draft,
            sent,
            snooze: None,
        });
        // A deleted user folder cannot receive mail. Avoid ever recreating it here.
        if origin.role == "label" && origin.folder.is_none() {
            origin.role = "inbox".into();
        }
        let inbox = origin.role == "inbox";
        let trash = origin.role == "trash";
        let folder = match origin.folder {
            Some(folder) => Some(folder),
            None => folder_for_role(conn, account, &origin.role)?,
        };
        // A single-message move can still be waiting out its undo period.
        let cancelled = conn.execute(
            "DELETE FROM pending_ops WHERE op_id=(SELECT op_id FROM message_spam_undo WHERE message_id=?1)
             AND account_id=?2 AND state='pending' AND attempt=0 AND next_attempt_at>?3",
            params![id,account,now],
        ).map_err(|e| e.to_string())?;
        if !local_only && cancelled == 0 {
            let remote = target
                .query_row([&id], remote_target)
                .map_err(|e| e.to_string())?;
            if remote.1.is_some() || remote.2.is_some() {
                let destination = if inbox {
                    None
                } else {
                    Some(folder.clone().ok_or("找不到原邮件文件夹")?)
                };
                let payload =
                    groups
                        .entry(destination.clone())
                        .or_insert_with(|| MutationOpPayload {
                            thread_id: thread.to_owned(),
                            action: "notSpam".into(),
                            target_folder_id: destination,
                            message_id: only.map(str::to_owned),
                            ..Default::default()
                        });
                add_remote_target(payload, remote, true);
            }
        }
        conn.execute(
            "UPDATE messages SET is_spam=0,in_inbox=?2,is_trash=?3,is_draft=?4,is_sent=?5 WHERE id=?1",
            params![id, inbox, trash, origin.draft, origin.sent],
        ).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM message_spam_undo WHERE message_id=?1", [&id])
            .map_err(|e| e.to_string())?;
        archived |= origin.role == "archive";
        snooze = snooze.max(origin.snooze.filter(|until| *until > now));
        last_folder = folder;
        last_id = Some(id);
    }
    recompute_thread_aggregates(conn, thread, &[])?;
    conn.execute(
        "UPDATE threads SET folder_id=CASE WHEN ?5=(SELECT id FROM messages WHERE thread_id=?1
              AND is_spam=0 ORDER BY date DESC,rowid DESC LIMIT 1) THEN COALESCE(?2,folder_id) ELSE folder_id END,
            is_archived=CASE WHEN in_inbox OR is_trash THEN 0 ELSE is_archived OR ?3 END,
            snooze_until=COALESCE(?4,snooze_until) WHERE id=?1",
        params![thread, last_folder, archived, snooze,last_id],
    ).map_err(|e| e.to_string())?;
    groups
        .into_values()
        .map(|p| queue_mutation(conn, account, p))
        .collect()
}
