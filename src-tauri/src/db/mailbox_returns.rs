//! The first move records the exact folder, UID or provider-specific labels in
//! the normal origin tables. While in Archive, Junk or Trash another move must
//! leave that information intact. Consume these intervening visits newest first.
use super::{
    enqueue_restore, folder_for_role, recompute_thread_aggregates, MutationOpPayload, PendingOp,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;

pub(super) fn push(conn: &Connection, letters: &str, destination: &str) -> Result<(), String> {
    conn.execute(
        &format!("INSERT INTO mailbox_returns(account_id,message_id,rfc_message_id,thread_id,source,source_folder,destination,snooze_until)
         SELECT m.account_id,m.id,CASE WHEN m.remote_uid IS NOT NULL THEN NULLIF(m.rfc_message_id,'') END,
                m.thread_id,CASE WHEN m.is_spam THEN 'spam' WHEN m.is_trash THEN 'trash'
                                 WHEN t.is_archived THEN 'archive' ELSE moved.role END,
                moved.id,?2,t.snooze_until
         FROM messages m JOIN threads t ON t.id=m.thread_id
         -- A sibling can already be in the target. Follow only this UID's
         -- newest queued choice, then its acknowledged MOVE awaiting FETCH.
         LEFT JOIN imap_folder_moves h ON h.message_id=m.id
         LEFT JOIN folders moved ON moved.account_id=m.account_id AND moved.role IN ('label','sent','inbox')
             AND (moved.role<>'inbox' OR moved.id<>m.folder_id)
             AND NOT (m.is_spam OR m.is_trash OR t.is_archived) AND m.remote_uid IS NOT NULL
             AND moved.id=COALESCE((
                 SELECT COALESCE(json_extract(p.payload_json,'$.target_folder_id'),
                     (SELECT id FROM folders WHERE account_id=p.account_id AND role='inbox' AND is_present IS NOT 0))
                 FROM pending_ops p
                 JOIN folders s ON s.id=m.folder_id AND s.account_id=p.account_id
                 JOIN json_each(p.payload_json,'$.remote_uids') r ON json_extract(r.value,'$[0]')=s.remote_name
                 JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=s.remote_name AND v.value=m.uid_validity
                 WHERE p.account_id=m.account_id AND p.slot_key='thread:'||m.thread_id
                   AND p.state IN ('pending','failed') AND json_extract(r.value,'$[1]')=m.remote_uid
                   AND json_extract(p.payload_json,'$.action') IN ('move','restore','unarchive','notSpam')
                 ORDER BY p.seq DESC LIMIT 1), h.target_folder_id)
         WHERE m.id IN (SELECT value FROM json_each(?1))
           AND (m.is_spam OR m.is_trash OR (t.is_archived AND NOT {labelled}) OR moved.id IS NOT NULL)
           AND CASE ?2 WHEN 'spam' THEN NOT m.is_spam
                        WHEN 'trash' THEN NOT m.is_trash
                        WHEN 'archive' THEN m.is_spam OR m.is_trash OR moved.id IS NOT NULL END", labelled = super::LABELLED_COPY),
        params![letters, destination],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

// Local and API rows keep their IDs. For IMAP follow a vanished UID only
// within its account, and never borrow a live sibling copy's history.
pub(super) fn match_sql() -> String {
    format!("h.account_id=m.account_id AND (h.message_id=m.id OR
        (m.remote_uid IS NOT NULL AND h.rfc_message_id=m.rfc_message_id
         AND NOT EXISTS(SELECT 1 FROM messages old WHERE old.id=h.message_id)
         AND ((h.target_folder_id IS NOT NULL AND EXISTS (
                SELECT 1 FROM mailbox_returns o WHERE o.seq=h.seq AND {copy}))
           OR (h.target_folder_id IS NULL AND NOT EXISTS(SELECT 1 FROM messages other
                WHERE other.account_id=m.account_id AND other.rfc_message_id=m.rfc_message_id
                  AND other.id<>m.id AND other.remote_uid IS NOT NULL)))))", copy = super::return_copy())
}

// When the original thread still exists it can contain a historical copy
// alongside a pending handoff. Exclude it before popping or clearing notes.
pub(super) fn excluded_copies(conn: &Connection, thread: &str, role: &str) -> Result<Vec<String>, String> {
    let table = match role {
        "spam" => "spam_origins",
        "archive" => "archive_origins",
        _ => "trash_origins",
    };
    let mut stmt = conn.prepare_cached(&format!(
        "WITH receipts AS (
            SELECT account_id,rfc_message_id,target_folder_id,target_epoch,target_uid,min_uid
            FROM {table} WHERE thread_id=?1 AND target_folder_id IS NOT NULL
            UNION ALL SELECT account_id,rfc_message_id,target_folder_id,target_epoch,target_uid,min_uid
            FROM mailbox_returns WHERE thread_id=?1 AND destination=?2 AND target_folder_id IS NOT NULL
         )
         SELECT m.id FROM messages m JOIN receipts o ON o.account_id=m.account_id AND o.rfc_message_id=m.rfc_message_id
         WHERE m.thread_id=?1 AND m.remote_uid IS NOT NULL
         GROUP BY m.id HAVING MAX({copy})=0", copy = super::return_copy(),
    )).map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![thread, role], |r| r.get(0)).map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())
}

pub(super) struct Return {
    pub role: String,
    pub folder: String,
    pub snooze: Option<i64>,
    pub fallback: bool,
}

pub(super) fn pop(
    conn: &Connection,
    id: &str,
    destination: &str,
) -> Result<Option<Return>, String> {
    let row = conn.prepare_cached(&format!(
        "SELECT h.seq,h.account_id,h.source,h.destination,h.snooze_until,f.id,
                CASE WHEN m.is_draft THEN 'drafts' WHEN m.is_sent THEN 'sent' ELSE 'inbox' END
         FROM messages m JOIN mailbox_returns h ON {history}
         LEFT JOIN folders f ON f.id=h.source_folder AND f.account_id=h.account_id AND f.is_present IS NOT 0
         WHERE m.id=?1 ORDER BY h.seq DESC LIMIT 1", history=match_sql()
    )).and_then(|mut stmt| stmt.query_row([id], |r| Ok((
        r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
        r.get::<_, String>(3)?, r.get::<_, Option<i64>>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, String>(6)?,
    ))).optional()).map_err(|e| e.to_string())?;
    let Some((seq, account, mut role, target, snooze, label, default_role)) = row else {
        return Ok(None);
    };
    if target != destination {
        return Ok(None);
    }
    let fallback = role == "label" && label.is_none();
    if fallback {
        if super::qq_system_folders_only(conn, &account).map_err(|e| e.to_string())? {
            return Err(crate::mail::imap::QQ_ARCHIVE_HINT.into());
        }
        role = default_role;
    }
    let folder = match role.as_str() {
        "label" | "sent" if label.is_some() => label,
        _ => folder_for_role(conn, &account, &role)?,
    }
    .ok_or("找不到原邮件文件夹")?;
    conn.execute("DELETE FROM mailbox_returns WHERE seq=?1", [seq])
        .map_err(|e| e.to_string())?;
    Ok(Some(Return {
        role,
        folder,
        snooze,
        fallback,
    }))
}

// An explicit filing clears both stacks immediately. Keep only the affected
// IMAP rows with the queued operation, so a restart or UID rebind is harmless.
pub(super) fn capture_filing(
    conn: &Connection, payload: &MutationOpPayload,
) -> Result<Option<serde_json::Value>, String> {
    let targets = serde_json::to_string(payload).map_err(|e| e.to_string())?;
    let sql = format!(
        "WITH selected AS (
            SELECT r.key,m.id,m.account_id,m.rfc_message_id,m.remote_uid,m.folder_id,m.uid_validity FROM json_each(?2,'$.remote_uids') r
            JOIN folders f ON f.remote_name=json_extract(r.value,'$[0]')
            JOIN json_each(?2,'$.uid_validities') v ON v.key=f.remote_name
            JOIN messages m ON m.folder_id=f.id AND m.uid_validity=v.value AND m.remote_uid=json_extract(r.value,'$[1]')
            WHERE m.thread_id=?1
         ), history AS (
            SELECT m.key,
             (SELECT json_group_array(json_object('thread',o.thread_id,'folder',o.folder_id,'uid',o.remote_uid,
                        'epoch',o.uid_validity,'at',o.archived_at,'target',o.target_folder_id,
                        'version',o.target_epoch,'copy',o.target_uid,'floor',o.min_uid)) FROM archive_origins o
              WHERE o.account_id=m.account_id AND o.rfc_message_id=m.rfc_message_id
                AND ({scope})) AS origins,
             (SELECT json_group_array(json_object('source',h.source,'folder',h.source_folder,
                        'destination',h.destination,'snooze',h.snooze_until,'target',h.target_folder_id,
                        'version',h.target_epoch,'copy',h.target_uid,'floor',h.min_uid) ORDER BY h.seq)
              FROM mailbox_returns h WHERE {history}) AS steps
            FROM selected m
         ) SELECT json_group_object(key,json_object('origins',json(origins),'steps',json(steps)))
           FROM history WHERE origins<>'[]' OR steps<>'[]'",
        scope = super::ARCHIVE_ORIGIN_SCOPE, history = match_sql(),
    );
    let json: String = conn.prepare_cached(&sql)
        .and_then(|mut stmt| stmt.query_row(params![payload.thread_id, targets], |row| row.get(0)))
        .map_err(|e| e.to_string())?;
    if json == "{}" { return Ok(None); }
    serde_json::from_str(&json).map_err(|e| e.to_string())
}

// Dismissing an earlier failed MOVE must not discard the last confirmed
// position of a UID still covered by a newer location choice. Hand it to
// the next owner in sequence, even if the two operations order UIDs differently.
pub(super) fn pass_rollback(conn: &Connection, op: &str) -> Result<(), String> {
    use crate::mail::imap;
    conn.execute(
        "WITH successors AS (
            SELECT n.op_id,later.key AS idx,json_extract(p.payload_json,'$.filing_history.'||r.key) AS history,
                json_extract(p.payload_json,'$.prior_snooze') AS snooze,
                ROW_NUMBER() OVER (PARTITION BY r.key ORDER BY n.seq) AS priority
            FROM pending_ops p JOIN json_each(p.payload_json,'$.remote_uids') r
            JOIN pending_ops n ON n.account_id=p.account_id AND n.slot_key=p.slot_key AND n.seq>p.seq
            JOIN json_each(n.payload_json,'$.remote_uids') later ON later.value=r.value
            JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=json_extract(r.value,'$[0]')
            JOIN json_each(n.payload_json,'$.uid_validities') nv ON nv.key=v.key AND nv.value=v.value
            WHERE p.op_id=?1 AND p.state='review' AND p.last_error IN (?2,?3,?4,?5,?6,?7)
              AND n.state!='settled' AND json_extract(n.payload_json,'$.action') IN
                  ('move','archive','unarchive','spam','notSpam','trash','restore')
         ), inherited AS (
            SELECT op_id,MAX(snooze) AS snooze,
                json_group_object(idx,json(history)) FILTER (WHERE history IS NOT NULL) AS history
            FROM successors WHERE priority=1 AND (history IS NOT NULL OR snooze IS NOT NULL) GROUP BY op_id
         )
         UPDATE pending_ops AS next SET payload_json=json_set(next.payload_json,
             '$.prior_snooze',COALESCE(json_extract(next.payload_json,'$.prior_snooze'),i.snooze),
             '$.filing_history',json_patch(COALESCE(json_extract(next.payload_json,'$.filing_history'),'{}'),i.history))
         FROM inherited i WHERE i.op_id=next.op_id",
        params![op, imap::ARCHIVE_CREATE_FAILED, imap::ARCHIVE_UNCONFIRMED, imap::MOVE_TARGET_UNCLEAR,
            imap::MOVE_UNSUPPORTED, imap::CHANGED_FOLDER, crate::mail::sync::MISSING_TARGET],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn restore_filing(conn: &Connection, message: &str, history: &str) -> Result<(), String> {
    conn.execute(
        "INSERT OR IGNORE INTO archive_origins(thread_id,folder_id,remote_uid,uid_validity,account_id,rfc_message_id,archived_at,
             target_folder_id,target_epoch,target_uid,min_uid)
         SELECT o.value->>'thread',f.id,o.value->>'uid',o.value->>'epoch',m.account_id,m.rfc_message_id,o.value->>'at',
                o.value->>'target',o.value->>'version',o.value->>'copy',o.value->>'floor'
         FROM messages m JOIN json_each(?2,'$.origins') o
         JOIN folders f ON f.account_id=m.account_id AND f.id=o.value->>'folder' WHERE m.id=?1",
        params![message, history],
    ).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO mailbox_returns(account_id,message_id,rfc_message_id,thread_id,source,source_folder,destination,snooze_until,
             target_folder_id,target_epoch,target_uid,min_uid)
         SELECT m.account_id,m.id,m.rfc_message_id,m.thread_id,h.value->>'source',h.value->>'folder',
                h.value->>'destination',h.value->>'snooze',h.value->>'target',h.value->>'version',h.value->>'copy',h.value->>'floor'
         FROM messages m JOIN json_each(?2,'$.steps') h WHERE m.id=?1
           AND NOT EXISTS (SELECT 1 FROM mailbox_returns current WHERE current.message_id=m.id)
         ORDER BY h.key",
        params![message, history],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn clear(conn: &Connection, thread: &str, letters: Option<&str>) -> Result<(), String> {
    conn.prepare_cached(&format!(
        "DELETE FROM mailbox_returns WHERE seq IN (SELECT h.seq FROM messages m
         JOIN mailbox_returns h ON {history} WHERE m.thread_id=?1
         AND (?2 IS NULL OR m.id IN (SELECT value FROM json_each(?2))))", history=match_sql()
    ))
    .and_then(|mut stmt| stmt.execute(params![thread, letters]))
    .map_err(|e| e.to_string())?;
    Ok(())
}

// Archive of the Junk or Trash scope has its own return step. Leave the
// original archive notes alone until the user unwinds all the way back.
pub(super) fn unarchive(
    conn: &Connection,
    thread: &str,
    account: &str,
    local_only: bool,
    report: &mut super::RestoreReport,
) -> Result<Option<Vec<PendingOp>>, String> {
    let mut stmt = conn
        .prepare_cached("SELECT id FROM messages WHERE thread_id=?1 AND is_spam=0 AND is_trash=0")
        .map_err(|e| e.to_string())?;
    let ids = stmt
        .query_map([thread], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    let mut groups = BTreeMap::<String, Vec<String>>::new();
    let mut handled = excluded_copies(conn, thread, "archive")?;
    for id in ids {
        if handled.contains(&id) { continue; }
        let Some(step) = pop(conn, &id, "archive")? else {
            continue;
        };
        report.record(&step.role, Some(&step.folder), step.fallback);
        conn.execute(
            "UPDATE messages SET is_spam=?2,is_trash=?3,in_inbox=?6,is_sent=is_sent OR ?5,
             folder_id=CASE WHEN remote_uid IS NULL THEN ?4 ELSE folder_id END WHERE id=?1",
            params![id, step.role == "spam", step.role == "trash", step.folder, step.role == "sent", step.role == "inbox"],
        )
        .map_err(|e| e.to_string())?;
        groups.entry(step.folder).or_default().push(id);
    }
    if groups.is_empty() {
        return Ok(None);
    }
    // Siblings can have ordinary archive origins even when this message
    // returned to an intermediate folder. Preserve its deeper history.
    handled.extend(groups.values().flatten().cloned());
    let mut ops = super::restore_archive_positions(conn, thread, account, report, &handled)?.unwrap_or_default();
    ops.extend(super::undo_sent_archive_except(conn, thread, report, &handled)?);
    if !local_only {
        for (folder, ids) in groups {
            ops.extend(enqueue_restore(
                conn,
                account,
                MutationOpPayload {
                    thread_id: thread.to_owned(),
                    action: "unarchive".into(),
                    target_folder_id: Some(folder),
                    ..Default::default()
                },
                &ids,
            )?);
        }
    }
    recompute_thread_aggregates(conn, thread, &[])?;
    Ok(Some(ops))
}

/// Whether the server has this letter in the folder already and nothing is about to move it.
fn in_place(conn: &Connection, id: &str, folder: &str) -> Result<bool, String> {
    conn.prepare_cached(
        "SELECT m.folder_id=?2 AND NOT EXISTS(SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id)
             AND NOT EXISTS(SELECT 1 FROM pending_ops p WHERE p.account_id=m.account_id
                 AND p.slot_key='thread:'||m.thread_id AND p.state!='settled'
                 AND json_extract(p.payload_json,'$.action') IN
                     ('move','archive','unarchive','spam','notSpam','trash','restore'))
         FROM messages m WHERE m.id=?1",
    )
    .and_then(|mut stmt| stmt.query_row(params![id, folder], |row| row.get(0)))
    .map_err(|e| e.to_string())
}

// Legacy archives and mail archived on another device have no return note.
// Resolve each copy separately so a reply and its received parent can split.
pub(super) fn unarchive_without_origin(
    conn: &Connection,
    thread: &str,
    account: &str,
    local_only: bool,
    report: &mut super::RestoreReport,
    handled: &[String],
) -> Result<Vec<PendingOp>, String> {
    let mut stmt = conn.prepare_cached(&format!(
        "WITH archived AS (
            SELECT m.id FROM messages m JOIN folders f ON f.id=m.folder_id
            WHERE m.thread_id=?1 AND m.remote_uid IS NOT NULL AND f.role='archive'
              AND NOT m.in_inbox AND NOT m.is_spam AND NOT m.is_trash
              AND NOT EXISTS(SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id)
              AND NOT {elsewhere}
         )
         SELECT id, CASE WHEN is_draft THEN 'drafts' WHEN is_sent THEN 'sent' ELSE 'inbox' END
         FROM messages WHERE thread_id=?1 AND NOT is_spam AND NOT is_trash
           AND ((?2 AND NOT EXISTS(SELECT 1 FROM archived)) OR id IN (SELECT id FROM archived))",
        elsewhere = super::LISTED_ELSEWHERE,
    )).map_err(|e| e.to_string())?;
    let mut groups = BTreeMap::<String, Vec<String>>::new();
    let excluded = excluded_copies(conn, thread, "archive")?;
    let rows = stmt.query_map(params![thread, handled.is_empty()], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (id, role) = row.map_err(|e| e.to_string())?;
        if handled.contains(&id) || excluded.contains(&id) {
            continue;
        }
        groups.entry(role).or_default().push(id);
    }
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let mut ops = Vec::new();
    for (role, ids) in groups {
        let folder = folder_for_role(conn, account, &role)?.ok_or("找不到目标文件夹")?;
        report.record(&role, Some(&folder), true);
        for id in &ids {
            conn.execute("UPDATE messages SET in_inbox=?2,folder_id=CASE WHEN remote_uid IS NULL THEN ?3 ELSE folder_id END WHERE id=?1",
                params![id, role == "inbox", folder]).map_err(|e| e.to_string())?;
        }
        if !local_only {
            let mut away = Vec::new();
            for id in ids {
                if role == "inbox" || !in_place(conn, &id, &folder)? {
                    away.push(id);
                }
            }
            ops.extend(enqueue_restore(conn, account, MutationOpPayload {
                thread_id: thread.to_owned(), action: "unarchive".into(),
                target_folder_id: (role != "inbox").then_some(folder),
                ..Default::default()
            }, &away)?);
        }
    }
    conn.execute("UPDATE threads SET is_archived=0 WHERE id=?1", [thread]).map_err(|e| e.to_string())?;
    recompute_thread_aggregates(conn, thread, &[])?;
    Ok(ops)
}
