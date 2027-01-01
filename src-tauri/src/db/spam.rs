use super::{
    add_remote_target, folder_for_role, queue_mutation, recompute_thread_aggregates, remote_target,
    MutationOpPayload, PendingOp, REMOTE_TARGET,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;

impl super::Database {
    // A fast round trip can put mail back under a new UID before the queued
    // return operation finds it. Only a complete pull can confirm that outcome.
    pub(crate) fn reconcile_imap_returns(&self, account: &str, listed: &[&str], roles: &[&str]) -> Result<(), String> {
        use crate::mail::imap;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut changed = std::collections::BTreeSet::new();
        reconcile_dismissed_moves(&tx, account, listed, roles, &mut changed)?;
        let candidates = {
            let mut stmt = tx.prepare_cached(
                "SELECT op_id,payload_json,seq FROM pending_ops WHERE account_id=?1 AND queue='mutation'
                 AND ((state='failed' AND last_error IN (?2,?3)
                        AND json_extract(payload_json,'$.action') IN ('notSpam','unarchive','restore')) OR
                      (state='review' AND last_error=?4 AND json_extract(payload_json,'$.action')='unarchive') OR
                      (state='review' AND last_error=?7 AND json_extract(payload_json,'$.action') IN ('notSpam','restore')) OR
                      (state='review' AND last_error IN (?5,?6) AND json_extract(payload_json,'$.action')='archive') OR
                      (state='review' AND last_error=?8 AND json_extract(payload_json,'$.action') IN
                         ('archive','spam','unarchive','notSpam','restore'))) ORDER BY seq",
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map(params![account, imap::SPAM_NOT_FOUND, imap::MOVED_UID_PENDING, imap::ARCHIVED_NOT_FOUND,
                imap::ARCHIVE_CREATE_FAILED, imap::ARCHIVE_UNCONFIRMED, imap::MOVED_UID_MISSING, imap::CHANGED_FOLDER], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            }).map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
        };
        for (op_id, json, seq) in candidates {
            let payload: MutationOpPayload = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            // Legacy reviews may predate move_boundary. A unique Message-ID
            // alone cannot authorize a later write to a different UID.
            if payload.move_boundary.is_none() && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pending_ops p JOIN pending_ops n
                   ON n.account_id=p.account_id AND n.slot_key=p.slot_key AND n.seq>p.seq
                 JOIN json_each(p.payload_json,'$.remote_uids') original
                 JOIN json_each(n.payload_json,'$.remote_uids') later ON later.value=original.value
                 WHERE p.op_id=?1 AND n.state!='settled')",
                [&op_id], |r| r.get::<_, bool>(0),
            ).map_err(|e| e.to_string())? {
                continue;
            }
            if matches!(payload.action.as_str(), "archive" | "spam") {
                let mut targets = listed.iter().zip(roles).filter(|(_, role)| **role == payload.action);
                if let (Some((target, _)), None) = (targets.next(), targets.next()) {
                    let moved = confirmed_move(&tx, account, &payload, listed, target, seq, &mut changed)?;
                    if moved {
                        super::move_undo::clear_superseded_reviews(&tx, account, &op_id)?;
                    }
                    if moved || (payload.action == "spam" && superseded_spam(&tx, account, &op_id, &payload, listed)?) {
                        tx.execute("DELETE FROM pending_ops WHERE op_id=?1", [op_id]).map_err(|e| e.to_string())?;
                    }
                }
                continue;
            }
            let role = match payload.action.as_str() {
                "notSpam" => "spam",
                "unarchive" => "archive",
                "restore" => "trash",
                _ => continue,
            };
            if !roles.contains(&role) || !confirmed_return(&tx, account, &payload, listed, role)? {
                continue;
            }
            super::move_undo::clear_superseded_reviews(&tx, account, &op_id)?;
            tx.execute("DELETE FROM pending_ops WHERE op_id=?1", [op_id]).map_err(|e| e.to_string())?;
            // A vanished source may still be held for later actions. Bind
            // those to the confirmed copy before dropping the placeholder.
            for ((folder, uid), id) in payload.remote_uids.iter().zip(&payload.rfc_message_ids) {
                let epoch = payload.uid_validities[folder];
                let pair = tx.query_row(
                    "SELECT old.id,old.thread_id,m.id,m.folder_id,m.remote_uid FROM folders f
                     JOIN messages old ON old.folder_id=f.id JOIN imap_folder_moves h ON h.message_id=old.id
                     JOIN messages m ON m.folder_id=f.id AND m.rfc_message_id=old.rfc_message_id
                     WHERE f.account_id=?1 AND f.remote_name=?2 AND old.uid_validity=?3 AND old.remote_uid=?4
                       AND old.rfc_message_id=?5 AND h.source_gone=1 AND m.uid_validity=?3 AND m.remote_uid>?4",
                    params![account, folder, epoch, uid, id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?)),
                ).optional().map_err(|e| e.to_string())?;
                if let Some((old, thread, new, destination, new_uid)) = pair {
                    super::move_undo::bind_fetched_copy(&tx, &old, &thread, &new, &destination, id, new_uid, epoch)?;
                    changed.insert(thread);
                }
            }
        }
        for thread in &changed {
            recompute_thread_aggregates(&tx, thread, &[])?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.record_sync_threads(&changed);
        Ok(())
    }
}

// Accepting server state dismisses the MOVE, not commands queued behind it.
// Resolve every source after a complete pull, before releasing the slot. A
// dropped tagged response is never permission to repeat the original write.
fn reconcile_dismissed_moves(
    conn: &Connection, account: &str, listed: &[&str], roles: &[&str], changed: &mut std::collections::BTreeSet<String>,
) -> Result<(), String> {
    use super::move_undo::{rebind_ops, ImapLocation};
    use crate::mail::imap;
    let mut stmt = conn.prepare_cached(
        "SELECT op_id,seq,payload_json,attempt,last_error=?2 FROM pending_ops
         WHERE account_id=?1 AND state='settled' AND NOT EXISTS (
             SELECT 1 FROM json_each(payload_json,'$.await_checkpoint') c JOIN folders f ON f.id=c.key
             WHERE f.is_present IS NOT 0) ORDER BY seq",
    ).map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![account, imap::MOVE_OUTCOME_UNKNOWN], |r| Ok((
        r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, bool>(4)?,
    ))).map_err(|e| e.to_string())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?;
    for (op, seq, json, attempts, claimed) in rows {
        let payload: MutationOpPayload = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        // Before a write is claimed, the exact source Message-ID can still be
        // in the origin table. Apply the same checks as an open review.
        if !claimed && matches!(payload.action.as_str(), "archive" | "spam") && payload.move_boundary.is_some() {
            let mut targets = listed.iter().zip(roles).filter(|(_, role)| **role == payload.action);
            if let (Some((target, _)), None) = (targets.next(), targets.next()) {
                confirmed_move(conn, account, &payload, listed, target, seq, changed)?;
            }
        }
        let mut unresolved = false;
        for (index, (folder, uid)) in payload.remote_uids.iter().enumerate() {
            let epoch = payload.uid_validities.get(folder).copied().unwrap_or_default();
            let pending_sources = || -> Result<Vec<String>, String> {
                let mut query = conn.prepare_cached(
                    "SELECT DISTINCT p.op_id FROM pending_ops p JOIN json_each(p.payload_json,'$.remote_uids') r
                     LEFT JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=?4
                     WHERE p.account_id=?1 AND p.slot_key='thread:'||?2 AND p.seq>?3 AND p.state!='settled'
                       AND COALESCE(v.value,0)=?6
                       AND json_extract(r.value,'$[0]')=?4 AND json_extract(r.value,'$[1]')=?5",
                ).map_err(|e| e.to_string())?;
                let ids = query.query_map(params![account, payload.thread_id, seq, folder, uid, epoch], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                ids.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
            };
            let mut dependents = pending_sources()?;
            if dependents.is_empty() { continue; }
            let source_present = epoch > 0 && listed.contains(&folder.as_str()) && conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM folders f JOIN messages m ON m.folder_id=f.id
                 WHERE f.account_id=?1 AND f.remote_name=?2 AND f.uid_validity=?3 AND m.uid_validity=?3
                   AND m.remote_uid=?4 AND m.thread_id=?5 AND NOT EXISTS (
                       SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id))",
                params![account, folder, epoch, uid, payload.thread_id], |r| r.get::<_, bool>(0),
            ).map_err(|e| e.to_string())?;
            if source_present { continue; }
            if let (Some((target, version, floor)), Some(rfc)) = (&payload.move_boundary, payload.rfc_message_ids.get(index)) {
                if claimed && epoch > 0 && listed.contains(&folder.as_str()) && listed.contains(&target.as_str()) && !rfc.trim().is_empty()
                    && payload.rfc_message_ids.iter().filter(|id| *id == rfc).count() == 1 {
                    // A second MOVE can finish before FETCH of the first. Only the
                    // exact vanished source of that chain may be ignored as a duplicate.
                    let placeholder = conn.query_row(
                        "SELECT m.id,d.remote_name FROM messages m JOIN folders s ON s.id=m.folder_id
                         JOIN imap_folder_moves h ON h.message_id=m.id JOIN folders d ON d.id=h.target_folder_id
                         WHERE m.account_id=?1 AND m.thread_id=?2 AND m.rfc_message_id=?3 AND s.remote_name=?4
                           AND m.uid_validity=?5 AND m.remote_uid=?6 AND h.source_gone=1 AND h.ambiguous=0
                           AND h.target_uid>0 AND h.target_epoch=d.uid_validity AND d.remote_name<>?7",
                        params![account, payload.thread_id, rfc, folder, epoch, uid, target],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                    ).optional().map_err(|e| e.to_string())?
                        .filter(|(_, intermediate)| listed.contains(&intermediate.as_str()))
                        .map(|(id, _)| id);
                    let copy = conn.query_row(
                        "SELECT m.id,m.thread_id,m.remote_uid,m.uid_validity FROM messages m JOIN folders f ON f.id=m.folder_id
                         WHERE m.account_id=?1 AND m.rfc_message_id=?2 AND m.remote_uid>0 AND m.id IS NOT ?8
                         GROUP BY m.rfc_message_id HAVING COUNT(*)=1 AND f.remote_name=?3 AND m.remote_uid>=?4
                           AND m.uid_validity=f.uid_validity AND f.uid_validity>0 AND ?5 IN (0,f.uid_validity)
                           AND EXISTS(SELECT 1 FROM folders s WHERE s.account_id=?1 AND s.remote_name=?6 AND s.uid_validity=?7)
                           AND NOT EXISTS(SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id)",
                        params![account, rfc, target, floor, version, folder, epoch, placeholder],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?)),
                    ).optional().map_err(|e| e.to_string())?;
                    if let Some((id, thread, new_uid, new_epoch)) = copy {
                        rebind_ops(conn, account, seq,
                            ImapLocation { thread: &payload.thread_id, folder, uid: *uid, epoch },
                            ImapLocation { thread: &thread, folder: target, uid: new_uid, epoch: new_epoch }, &id)?;
                        changed.insert(thread);
                        dependents = pending_sources()?;
                        if let Some(source) = placeholder.filter(|_| dependents.is_empty()) {
                            conn.execute("UPDATE mailbox_returns SET message_id=?2 WHERE message_id=?1", params![source, id])
                                .map_err(|e| e.to_string())?;
                            super::retire_moved_source(conn, &source, &id, &payload.thread_id)?;
                            changed.insert(payload.thread_id.clone());
                        }
                        if dependents.is_empty() { continue; }
                    }
                }
            }
            unresolved = true;
            if attempts > 0 {
                for id in dependents {
                    conn.execute("UPDATE pending_ops SET state='review',last_error=?2 WHERE op_id=?1 AND state IN ('pending','failed')",
                        params![id, imap::MOVED_UID_MISSING]).map_err(|e| e.to_string())?;
                }
            }
        }
        if unresolved {
            conn.execute("UPDATE pending_ops SET attempt=attempt+1 WHERE op_id=?1", [op]).map_err(|e| e.to_string())?;
        } else {
            conn.execute("DELETE FROM pending_ops WHERE op_id=?1", [op]).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// A later trip through Junk can replace both the UID and the conversation.
// Only retire a pre-write review when the later origin and the sole live
// copy agree. Never use this evidence to issue a MOVE.
fn superseded_spam(
    conn: &Connection,
    account: &str,
    op_id: &str,
    payload: &MutationOpPayload,
    listed: &[&str],
) -> Result<bool, String> {
    let [(folder, uid)] = payload.remote_uids.as_slice() else { return Ok(false) };
    let Some(&epoch) = payload.uid_validities.get(folder) else { return Ok(false) };
    if *uid <= 0 || epoch <= 0 || !listed.contains(&folder.as_str()) || payload.uid_validities.len() != 1 {
        return Ok(false);
    }
    let evidence = conn.prepare_cached(
        "SELECT f.id,o.message_id,o.rfc_message_id,m.remote_uid FROM pending_ops p
         JOIN spam_origins o ON o.account_id=p.account_id AND o.thread_id=?3
         JOIN folders f ON f.id=o.folder_id AND f.account_id=p.account_id
         JOIN messages m ON m.account_id=p.account_id AND m.rfc_message_id=o.rfc_message_id
         WHERE p.op_id=?1 AND p.account_id=?2 AND p.state='review' AND p.last_error=?7 AND o.moved_at>p.created_at
           AND o.role='inbox' AND f.role='inbox' AND f.remote_name=?4 AND f.uid_validity=?5
           AND trim(o.rfc_message_id)<>'' AND m.folder_id=f.id AND m.uid_validity=?5 AND m.remote_uid>?6
           AND NOT EXISTS (SELECT 1 FROM threads WHERE id=?3 AND account_id=?2)
           AND NOT EXISTS (SELECT 1 FROM messages WHERE folder_id=f.id AND uid_validity=?5 AND remote_uid=?6)
           AND NOT EXISTS (SELECT 1 FROM imap_folder_moves WHERE message_id=m.id)
           AND NOT EXISTS (SELECT 1 FROM messages other WHERE other.account_id=?2
               AND other.rfc_message_id=o.rfc_message_id AND other.id<>m.id)
           AND NOT EXISTS (SELECT 1 FROM spam_origins other WHERE other.account_id=?2
               AND other.thread_id=?3 AND other.message_id<>o.message_id)
           AND NOT EXISTS (SELECT 1 FROM pending_ops other WHERE other.account_id=?2 AND other.op_id<>?1
               AND other.slot_key IN (p.slot_key,'thread:'||m.thread_id) AND other.state!='settled')",
    ).and_then(|mut stmt| stmt.query_row(params![op_id, account, payload.thread_id, folder, epoch, uid,
        crate::mail::imap::CHANGED_FOLDER], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, i64>(3)?))
    }).optional()).map_err(|e| e.to_string())?;
    let Some((folder_id, later, rfc, current)) = evidence else { return Ok(false) };
    let prefix = format!("{folder_id}:imap:{epoch}:");
    let parse_uid = |id: &str| id.strip_prefix(&prefix)?.parse::<u32>().ok().map(i64::from);
    if !parse_uid(&later).is_some_and(|n| *uid < n && n < current) {
        return Ok(false);
    }
    if !payload.rfc_message_ids.is_empty() {
        return Ok(payload.rfc_message_ids == [rfc]);
    }
    // Legacy requests lack a Message-ID. Require an independent, earlier
    // note for the same message on the same conversation and mailbox epoch.
    if payload.message_id.is_some() { return Ok(false); }
    let earlier = conn.query_row(
        "SELECT MIN(message_id) FROM mailbox_returns WHERE account_id=?1 AND thread_id=?2
         AND destination='spam' HAVING COUNT(*)=1 AND MIN(rfc_message_id)=?3",
        params![account, payload.thread_id, rfc], |row| row.get::<_, String>(0),
    ).optional().map_err(|e| e.to_string())?;
    Ok(earlier.as_deref().and_then(parse_uid).is_some_and(|n| n > 0 && n < *uid))
}

// Recover the Message-ID from the exact source copy even after it vanished.
// For spam the IMAP row ID encodes the folder, UIDVALIDITY and UID.
fn confirmed_move(
    conn: &Connection,
    account: &str,
    payload: &MutationOpPayload,
    listed: &[&str],
    target: &str,
    seq: i64,
    changed: &mut std::collections::BTreeSet<String>,
) -> Result<bool, String> {
    let mut check = conn.prepare_cached(
        "WITH origins AS (
           SELECT account_id,folder_id,rfc_message_id FROM archive_origins
           WHERE ?7='archive' AND account_id=?1 AND thread_id=?2 AND remote_uid=?4 AND uid_validity=?5
           UNION ALL
           SELECT account_id,folder_id,rfc_message_id FROM spam_origins
           WHERE ?7='spam' AND account_id=?1 AND thread_id=?2 AND message_id=folder_id||':imap:'||?5||':'||?4
         )
         SELECT o.rfc_message_id,m.id,m.thread_id,m.remote_uid,m.uid_validity FROM origins o
         JOIN folders src ON src.id=o.folder_id AND src.account_id=o.account_id
         JOIN messages m ON m.account_id=o.account_id AND m.rfc_message_id=o.rfc_message_id
         JOIN folders dst ON dst.id=m.folder_id AND dst.account_id=m.account_id
         WHERE src.remote_name=?3 AND src.uid_validity=?5 AND trim(o.rfc_message_id)<>''
           AND m.remote_uid>0 AND NOT EXISTS (SELECT 1 FROM messages original
              WHERE original.folder_id=src.id AND original.uid_validity=?5 AND original.remote_uid=?4)
         GROUP BY o.rfc_message_id HAVING COUNT(*)=1 AND COUNT(*) FILTER (
           WHERE dst.remote_name=?6 AND dst.role=?7 AND dst.uid_validity=m.uid_validity
             AND m.uid_validity>0 AND NOT EXISTS (SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id))=1"
    ).map_err(|e| e.to_string())?;
    let mut seen = std::collections::HashSet::new();
    let mut copies = Vec::new();
    for (folder, uid) in &payload.remote_uids {
        let Some(&epoch) = payload.uid_validities.get(folder) else { return Ok(false) };
        if *uid <= 0 || epoch <= 0 || !listed.contains(&folder.as_str()) || folder == target {
            return Ok(false);
        }
        let row = check.query_row(params![account, payload.thread_id, folder, uid, epoch, target, payload.action],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?, r.get::<_, i64>(4)?))).optional().map_err(|e| e.to_string())?;
        let Some((rfc, id, thread, new_uid, new_epoch)) = row else { return Ok(false) };
        if let Some((name, version, floor)) = &payload.move_boundary {
            if name != target || *version != new_epoch || new_uid < *floor {
                return Ok(false);
            }
        }
        if !seen.insert(rfc) { return Ok(false); }
        copies.push((folder, *uid, epoch, id, thread, new_uid, new_epoch));
    }
    // Only rebind after every UID in this operation has been accounted for.
    for (folder, uid, epoch, id, thread, new_uid, new_epoch) in copies {
        use super::move_undo::{rebind_ops, ImapLocation};
        rebind_ops(
            conn, account, seq,
            ImapLocation { thread: &payload.thread_id, folder, uid, epoch },
            ImapLocation { thread: &thread, folder: target, uid: new_uid, epoch: new_epoch }, &id,
        )?;
        changed.insert(thread);
    }
    Ok(!seen.is_empty())
}

fn confirmed_return(
    conn: &Connection,
    account: &str,
    payload: &MutationOpPayload,
    listed: &[&str],
    role: &str,
) -> Result<bool, String> {
    if payload.remote_uids.is_empty() || payload.remote_uids.len() != payload.rfc_message_ids.len() {
        return Ok(false);
    }
    // Use physical folder membership, not the optimistic is_spam/in_inbox flags.
    // Ignore only the exact vanished UID retained for the waiting action.
    let mut check = conn.prepare_cached(
        "SELECT COUNT(*)=1 AND COUNT(*) FILTER (WHERE f.remote_name=?3 AND f.uid_validity=?4
             AND m.uid_validity=?4 AND m.remote_uid>?5 AND m.remote_uid>=?8 AND h.message_id IS NULL
             AND (f.id=?6 OR (?6 IS NULL AND f.role='inbox')))=1
         FROM folders f JOIN messages m ON m.folder_id=f.id AND m.account_id=f.account_id
         LEFT JOIN imap_folder_moves h ON h.message_id=m.id
         WHERE f.account_id=?1 AND m.rfc_message_id=?2 AND m.remote_uid IS NOT NULL
           AND (f.role=?7 OR f.remote_name=?3)
           AND NOT (COALESCE(h.source_gone,0)=1 AND f.remote_name=?3 AND m.uid_validity=?4 AND m.remote_uid=?5)",
    ).map_err(|e| e.to_string())?;
    let mut seen = std::collections::HashSet::new();
    for ((folder, uid), id) in payload.remote_uids.iter().zip(&payload.rfc_message_ids) {
        let Some(&epoch) = payload.uid_validities.get(folder) else { return Ok(false) };
        if epoch <= 0 || *uid <= 0 || !listed.contains(&folder.as_str()) || id.trim().is_empty() || !seen.insert(id) {
            return Ok(false);
        }
        let floor = match &payload.move_boundary {
            Some((name, version, floor)) if name == folder && *version == epoch => *floor,
            Some(_) => return Ok(false),
            None => 0,
        };
        let confirmed: bool = check.query_row(
            params![account, id, folder, epoch, uid, payload.target_folder_id, role, floor], |r| r.get(0),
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
    super::mailbox_returns::push(conn, thread, only, None, "spam")?;
    let now = Utc::now().timestamp_millis();
    conn.execute(
        "DELETE FROM spam_origins WHERE moved_at < ?1",
        [now - 180 * 86_400_000_i64],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        &format!("INSERT OR REPLACE INTO spam_origins
         (account_id,message_id,thread_id,rfc_message_id,folder_id,role,was_draft,was_sent,snooze_until,moved_at)
         SELECT m.account_id,m.id,m.thread_id,m.rfc_message_id,m.folder_id,
            CASE WHEN m.is_draft THEN 'drafts'
                 WHEN m.is_sent AND NOT m.in_inbox THEN 'sent'
                 WHEN m.in_inbox THEN 'inbox'
                 WHEN f.role IN ('archive','all','inbox') THEN 'archive'
                 WHEN f.role='label' THEN 'label'
                 ELSE 'inbox' END,
            m.is_draft,m.is_sent,t.snooze_until,?3
         FROM messages m JOIN threads t ON t.id=m.thread_id LEFT JOIN folders f ON f.id=m.folder_id
         WHERE m.thread_id=?1 AND m.is_spam=0 AND NOT m.is_trash AND (NOT t.is_archived OR {labelled})
           AND NOT EXISTS(SELECT 1 FROM mailbox_returns h WHERE h.message_id=m.id AND h.destination='spam')
           AND ((?2 IS NULL AND m.is_trash=t.is_trash) OR m.id=?2)", labelled = super::LABELLED_COPY),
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
    draft: bool,
    sent: bool,
) -> Result<Option<Origin>, String> {
    if let Some(step) = super::mailbox_returns::pop(conn, id, "spam")? {
        if step.fallback {
            return Ok(None);
        }
        return Ok(Some(Origin {
            id: id.to_owned(), sent: sent || step.role == "sent", role: step.role, folder: Some(step.folder), draft, snooze: step.snooze,
        }));
    }
    let origin = conn
        .query_row(
            &format!("SELECT o.message_id,o.role,f.id,o.was_draft,o.was_sent,o.snooze_until
         FROM spam_origins o JOIN messages m ON m.id=?2 LEFT JOIN folders f ON f.id=o.folder_id AND f.account_id=o.account_id
              AND f.is_present=1 AND f.role=o.role
         WHERE o.account_id=?1 AND {copy} AND (o.message_id=?2 OR (o.rfc_message_id=?3 AND trim(?3)<>''
             AND NOT EXISTS(SELECT 1 FROM messages other WHERE other.id=o.message_id)))
         ORDER BY o.message_id=?2 DESC, o.moved_at DESC, o.role='inbox' DESC, o.message_id LIMIT 1", copy = super::return_copy()),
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
pub(super) fn restore_relocated(conn: &Connection, thread: &str, report: &mut super::RestoreReport) -> Result<Vec<PendingOp>, String> {
    let mut stmt = conn
        .prepare_cached(&format!(
            "SELECT o.account_id,m.thread_id,m.id FROM spam_origins o
         JOIN messages m ON m.account_id=o.account_id AND m.rfc_message_id=o.rfc_message_id
         WHERE o.thread_id=?1 AND {copy} AND trim(o.rfc_message_id)<>'' AND m.is_spam=1 AND m.is_trash=0
           AND NOT EXISTS(SELECT 1 FROM messages old WHERE old.id=o.message_id)
           AND NOT EXISTS(SELECT 1 FROM spam_origins other WHERE other.account_id=o.account_id
               AND other.rfc_message_id=o.rfc_message_id AND other.message_id<>o.message_id)
         GROUP BY o.account_id,o.message_id HAVING count(*)=1
         UNION SELECT h.account_id,m.thread_id,m.id FROM mailbox_returns h JOIN messages m
           ON {history}
         WHERE h.thread_id=?1 AND h.destination='spam' AND m.is_spam=1 AND m.is_trash=0
         GROUP BY h.seq HAVING count(*)=1",
            copy = super::return_copy(), history = super::mailbox_returns::match_sql(),
        ))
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
        ops.extend(restore(conn, &account, &current, false, Some(&id), report)?);
    }
    Ok(ops)
}

pub(super) fn restore(
    conn: &Connection,
    account: &str,
    thread: &str,
    local_only: bool,
    only: Option<&str>,
    report: &mut super::RestoreReport,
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
    let mut messages = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    if only.is_none() {
        let excluded = super::mailbox_returns::excluded_copies(conn, thread, "spam")?;
        messages.retain(|(id, ..)| !excluded.contains(id));
    }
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
        let saved = take_origin(conn, account, &id, &rfc, draft, sent)?;
        let mut fallback = saved.is_none();
        let mut origin = saved.unwrap_or_else(|| Origin {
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
            origin.role = if origin.draft { "drafts" } else if origin.sent { "sent" } else { "inbox" }.into();
            fallback = true;
        }
        report.record(&origin.role, origin.folder.as_deref(), fallback);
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
            "UPDATE messages SET is_spam=0,in_inbox=?2,is_trash=?3,is_draft=?4,is_sent=?5,
                folder_id=CASE WHEN remote_uid IS NULL THEN COALESCE(?6,folder_id) ELSE folder_id END WHERE id=?1",
            params![id, inbox, trash, origin.draft, origin.sent, folder],
        ).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM message_spam_undo WHERE message_id=?1", [&id])
            .map_err(|e| e.to_string())?;
        archived |= origin.role == "archive";
        snooze = snooze.max(origin.snooze.filter(|until| *until > now));
        last_folder = folder;
        last_id = Some(id);
    }
    // Let aggregation see this return before it consults an older confirmed
    // Archive move whose destination UID has not arrived yet.
    let ops = groups
        .into_values()
        .map(|p| queue_mutation(conn, account, p))
        .collect::<Result<Vec<_>, _>>()?;
    recompute_thread_aggregates(conn, thread, &[])?;
    conn.execute(
        "UPDATE threads SET folder_id=CASE WHEN ?5=(SELECT id FROM messages WHERE thread_id=?1
              AND is_spam=0 ORDER BY date DESC,rowid DESC LIMIT 1) THEN COALESCE(?2,folder_id) ELSE folder_id END,
            is_archived=CASE WHEN in_inbox OR is_trash THEN 0 ELSE is_archived OR ?3 END,
            snooze_until=COALESCE(?4,snooze_until) WHERE id=?1",
        params![thread, last_folder, archived, snooze,last_id],
    ).map_err(|e| e.to_string())?;
    Ok(ops)
}
