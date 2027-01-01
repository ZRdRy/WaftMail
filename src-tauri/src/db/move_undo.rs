use super::{
    mutate_threads_in, recompute_thread_aggregates, Database, PendingOp, ThreadMutationRequest,
    MOVE_UNDO_MS,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

type MovedSources = HashMap<(String, i64), (String, crate::mail::imap::MovedCopy)>;

// A MOVE changes the source UID, and sometimes the conversation id too. Keep the
// original operation out of every sync worker until the toast has had time to close.
pub(super) struct MoveUndo {
    until: i64,
    ops: Vec<PendingOp>,
    // If the user undoes a return to the original folder, requeue the first
    // move, which was cancelled before it reached the server.
    replay: Vec<PendingOp>,
    before: Vec<Position>,
    after: Vec<Position>,
    action: String,
    started: i64,
}

#[derive(PartialEq)]
struct Position {
    thread: String,
    folder: Option<String>,
    inbox: bool,
    archived: bool,
    snooze: Option<i64>,
    reminded: bool,
    messages: Vec<MessagePosition>,
    history: Option<MoveHistory>,
}

// Explicit filing replaces all three kinds of return notes. Keep the exact
// rows in the short-lived undo token, including notes whose IMAP UID changed.
#[derive(PartialEq)]
struct MoveHistory {
    origins: Vec<Vec<rusqlite::types::Value>>,
    positions: Vec<Vec<rusqlite::types::Value>>,
    returns: Vec<Vec<rusqlite::types::Value>>,
}

impl MoveHistory {
    fn read(conn: &Connection, thread: &str) -> rusqlite::Result<Self> {
        let rows = |sql: &str| -> rusqlite::Result<Vec<Vec<rusqlite::types::Value>>> {
            let mut stmt = conn.prepare_cached(sql)?;
            let columns = stmt.column_count();
            let rows = stmt.query_map([thread], |row| (0..columns).map(|i| row.get(i)).collect())?;
            rows.collect()
        };
        Ok(Self {
            origins: rows(&format!("SELECT thread_id,folder_id,remote_uid,uid_validity,account_id,rfc_message_id,archived_at,
                target_folder_id,target_epoch,target_uid,min_uid FROM archive_origins o WHERE {} ORDER BY thread_id,folder_id,remote_uid", super::ARCHIVE_ORIGIN_SCOPE))?,
            positions: rows("SELECT message_id,folder_id,was_sent,was_draft FROM archive_positions
                WHERE message_id IN (SELECT id FROM messages WHERE thread_id=?1) ORDER BY message_id")?,
            returns: rows(&format!("SELECT h.account_id,h.message_id,h.rfc_message_id,h.thread_id,h.source,
                h.source_folder,h.destination,h.snooze_until,h.target_folder_id,h.target_epoch,h.target_uid,h.min_uid
                FROM messages m JOIN mailbox_returns h ON {}
                WHERE m.thread_id=?1 ORDER BY h.seq", super::mailbox_returns::match_sql()))?,
        })
    }

    fn restore(&self, conn: &Connection, thread: &str) -> Result<(), String> {
        super::forget_archive_origins(conn, thread)?;
        super::mailbox_returns::clear(conn, thread, None)?;
        // Reinsert in stack order. Another conversation may now own a freed seq.
        for (rows, sql) in [
            (&self.origins, "INSERT INTO archive_origins(thread_id,folder_id,remote_uid,uid_validity,account_id,rfc_message_id,archived_at,
                target_folder_id,target_epoch,target_uid,min_uid) VALUES (?,?,?,?,?,?,?,?,?,?,?)"),
            (&self.positions, "INSERT INTO archive_positions(message_id,folder_id,was_sent,was_draft) VALUES (?,?,?,?)"),
            (&self.returns, "INSERT INTO mailbox_returns(account_id,message_id,rfc_message_id,thread_id,source,source_folder,destination,snooze_until,
                target_folder_id,target_epoch,target_uid,min_uid) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)"),
        ] {
            for row in rows {
                conn.execute(sql, rusqlite::params_from_iter(row)).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

#[derive(PartialEq)]
struct MessagePosition {
    id: String,
    folder: String,
    uid: Option<i64>,
    epoch: Option<i64>,
    inbox: bool,
    spam: bool,
    trash: bool,
    sent: bool,
    draft: bool,
}

impl Position {
    fn read(conn: &Connection, thread: &str, filing: bool) -> rusqlite::Result<Self> {
        let mut stmt = conn.prepare_cached(
            "SELECT id,folder_id,remote_uid,uid_validity,in_inbox,is_spam,is_trash,is_sent,is_draft
             FROM messages WHERE thread_id=?1 ORDER BY id",
        )?;
        let messages = stmt
            .query_map([thread], |r| {
                Ok(MessagePosition {
                    id: r.get(0)?,
                    folder: r.get(1)?,
                    uid: r.get(2)?,
                    epoch: r.get(3)?,
                    inbox: r.get(4)?,
                    spam: r.get(5)?,
                    trash: r.get(6)?,
                    sent: r.get(7)?,
                    draft: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        conn.prepare_cached(
            "SELECT folder_id,in_inbox,is_archived,snooze_until,reminded FROM threads WHERE id=?1",
        )?
        .query_row([thread], |r| {
            Ok(Self {
                thread: thread.to_owned(),
                folder: r.get(0)?,
                inbox: r.get(1)?,
                archived: r.get(2)?,
                snooze: r.get(3)?,
                reminded: r.get(4)?,
                messages,
                history: filing.then(|| MoveHistory::read(conn, thread)).transpose()?,
            })
        })
    }

    fn report_destinations(&self, after: &Position, report: &mut super::RestoreReport) {
        for (old, new) in self.messages.iter().zip(&after.messages) {
            if old == new && self.archived == after.archived { continue; }
            let role = if old.spam { "spam" } else if old.trash { "trash" } else if self.archived { "archive" }
                else if old.inbox { "inbox" } else if old.draft { "drafts" } else if old.sent { "sent" } else { "label" };
            report.record(role, self.folder.as_deref().or(Some(&old.folder)), false);
        }
    }

    fn restore(&self, conn: &Connection) -> Result<(), String> {
        // Leave changes such as marking read or adding a star alone.
        let mut update = conn.prepare_cached(
            "UPDATE messages SET folder_id=?2,in_inbox=?3,is_spam=?4,is_trash=?5,is_sent=?7 WHERE id=?1 AND thread_id=?6",
        ).map_err(|e| e.to_string())?;
        for m in &self.messages {
            update
                .execute(params![
                    m.id,
                    m.folder,
                    m.inbox,
                    m.spam,
                    m.trash,
                    self.thread,
                    m.sent
                ])
                .map_err(|e| e.to_string())?;
        }
        recompute_thread_aggregates(conn, &self.thread, &[])?;
        // A pending folder move updates the conversation before its individual IMAP copies.
        conn.execute("UPDATE threads SET folder_id=?2,in_inbox=?3,is_archived=?4,snooze_until=?5,reminded=?6 WHERE id=?1",
            params![self.thread, self.folder, self.inbox, self.archived, self.snooze, self.reminded]).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn cancel_held_op(conn: &Connection, op: &PendingOp, now: i64) -> Result<bool, String> {
    let removed = conn.execute(
        "DELETE FROM pending_ops WHERE op_id=?1 AND state='pending' AND attempt=0 AND next_attempt_at>?2
         AND NOT EXISTS (SELECT 1 FROM pending_ops newer WHERE newer.account_id=pending_ops.account_id
             AND newer.slot_key=pending_ops.slot_key AND newer.state!='settled'
             AND newer.seq>pending_ops.seq AND json_extract(newer.payload_json,'$.action')
             NOT IN ('read','unread','star','unstar','answered'))",
        params![op.op_id, now],
    ).map_err(|e| e.to_string())?;
    Ok(removed == 1)
}

impl MoveUndo {
    fn restore_position(
        &self,
        conn: &Connection,
        before: &Position,
        after: &Position,
    ) -> Result<(), String> {
        if let Some(history) = &before.history {
            history.restore(conn, &before.thread)?;
            return before.restore(conn);
        }
        let mut nested = false;
        // Trashing a thread detaches reply drafts, so the two sorted lists
        // need not have the same length or the same offsets.
        let pairs = before.messages.iter().filter_map(|old| {
            let index = after.messages.binary_search_by(|new| new.id.cmp(&old.id)).ok()?;
            Some((old, &after.messages[index]))
        });
        for (old, new) in pairs.clone() {
            if old.spam != new.spam || old.trash != new.trash || before.archived != after.archived {
                nested |= super::mailbox_returns::pop(conn, &old.id, &self.action)?.is_some();
            }
        }
        if self.action == "trash" {
            super::rejoin_reply_drafts(conn, &before.thread)?;
        }
        if nested {
            return before.restore(conn);
        }
        if self.action == "trash" {
            conn.execute(
                "DELETE FROM trash_origins WHERE thread_id=?1 AND trashed_at>=?2",
                params![before.thread, self.started],
            )
            .map_err(|e| e.to_string())?;
        } else if self.action == "archive" {
            super::forget_archive_origins(conn, &before.thread)?;
        } else if self.action == "spam" {
            for (old, new) in pairs {
                if !old.spam && new.spam {
                    conn.execute("DELETE FROM spam_origins WHERE account_id=(SELECT account_id FROM messages WHERE id=?1)
                                  AND message_id=?1 AND moved_at>=?2",
                        params![old.id, self.started]).map_err(|e| e.to_string())?;
                }
            }
        }
        before.restore(conn)
    }
}

// Acknowledging a MOVE must remove it from the outbound queue immediately.
// Keep its exact source copies visible until FETCH supplies the destination UIDs.
pub(super) fn remember_confirmed_move(
    conn: &Connection, op_id: &str, receipt: &crate::mail::imap::MoveReceipt,
) -> Result<(), String> {
    let Some((account, action, target)) = conn.prepare_cached(
        "SELECT account_id,json_extract(payload_json,'$.action'),json_extract(payload_json,'$.target_folder_id')
         FROM pending_ops WHERE op_id=?1 AND queue='mutation' AND json_array_length(payload_json,'$.remote_uids')>0",
    ).and_then(|mut stmt| stmt.query_row([op_id], |r| Ok((
        r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?,
    ))).optional()).map_err(|e| e.to_string())? else { return Ok(()) };
    let destination = match action.as_str() {
        "archive" | "spam" | "trash" if target.is_some() => target,
        "archive" | "spam" | "trash" => super::folder_for_role(conn, &account, &action)?,
        "unarchive" | "notSpam" | "restore" if target.is_none() => super::folder_for_role(conn, &account, "inbox")?,
        "move" | "unarchive" | "notSpam" | "restore" => target,
        _ => return Ok(()),
    };
    // Gmail's All Mail goes on listing a message that got another label, so its row there
    // stays true and has nothing to wait for.
    let stays_listed = match &destination {
        Some(id) => {
            let role: Option<String> = conn.prepare_cached("SELECT role FROM folders WHERE id=?1")
                .and_then(|mut stmt| stmt.query_row([id], |r| r.get(0)).optional()).map_err(|e| e.to_string())?;
            super::keeps_moved_mail_listed(conn, &account, role.as_deref().unwrap_or("label"))?
        }
        None => false,
    };
    // Nothing waits for a new number of theirs.
    let unmoved = serde_json::to_string(&receipt.in_place.union(&receipt.gone).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    // Capture the pre-move UID boundary once. The next pull advances the
    // folder checkpoint, even if the moved copy is not searchable yet.
    conn.prepare_cached(
        "INSERT OR REPLACE INTO imap_folder_moves(message_id,target_folder_id,target_epoch,min_uid)
         SELECT m.id,d.id,COALESCE(NULLIF(?3,0),d.uid_validity),
             CASE WHEN ?3>0 THEN ?4 ELSE MAX(d.uid_next,COALESCE((
                 SELECT MAX(old.remote_uid)+1 FROM messages old WHERE old.folder_id=d.id
                   AND (d.uid_validity=0 OR old.uid_validity=d.uid_validity)),0)) END FROM pending_ops p
         JOIN folders d ON d.id=?2 AND d.account_id=p.account_id
         JOIN json_each(p.payload_json,'$.remote_uids') r
         JOIN folders s ON s.account_id=p.account_id AND s.remote_name=json_extract(r.value,'$[0]')
         JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=s.remote_name
         JOIN messages m ON m.folder_id=s.id AND m.uid_validity=v.value AND m.remote_uid=json_extract(r.value,'$[1]')
         WHERE p.op_id=?1 AND p.queue='mutation' AND m.account_id=p.account_id
           AND (d.id!=s.id OR EXISTS(SELECT 1 FROM imap_folder_moves h
                    WHERE h.message_id=m.id AND h.target_folder_id!=d.id)
                OR (p.state='review' AND json_extract(p.payload_json,'$.action') IN ('notSpam','restore','unarchive')))
           AND NOT (?5 AND s.role='archive')
           AND NOT EXISTS(SELECT 1 FROM json_each(?6) k WHERE json_extract(k.value,'$[0]')=s.remote_name
               AND json_extract(k.value,'$[1]')=m.remote_uid)
           AND NOT EXISTS(SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id AND h.target_folder_id=d.id)",
    )
    .and_then(|mut stmt| stmt.execute(params![op_id, destination, receipt.epoch, receipt.next, stays_listed, unmoved]))
    .map_err(|e| e.to_string())?;
    for ((source, uid), (epoch, target_uid)) in &receipt.mapped {
        // A UID below the pre-MOVE boundary cannot be the new copy in that
        // mailbox version. Keep the boundary and require an exact header
        // match under the STATUS version before accepting a replacement.
        if *target_uid < receipt.next {
            continue;
        }
        // If COPYUID disagrees with STATUS, keep both the boundary and the
        // candidate number. Only a FETCH matching the identity and both
        // constraints may rebind the next action to this copy.
        let conflict = receipt.epoch != 0 && receipt.epoch != *epoch;
        conn.prepare_cached(
            "UPDATE imap_folder_moves SET target_epoch=CASE WHEN ?7 THEN target_epoch ELSE ?1 END,
                target_uid=?2,min_uid=CASE WHEN ?7 THEN min_uid ELSE 0 END
             WHERE target_folder_id=?3 AND message_id IN (
               SELECT m.id FROM messages m JOIN folders f ON m.folder_id=f.id
               JOIN pending_ops p ON p.account_id=m.account_id AND p.op_id=?4
               JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=f.remote_name AND v.value=m.uid_validity
               WHERE f.remote_name=?5 AND m.remote_uid=?6)"
        ).and_then(|mut stmt| stmt.execute(params![epoch, target_uid, destination, op_id, source, uid, conflict]))
         .map_err(|e| e.to_string())?;
    }
    // The source message (and its handoff) can disappear before a later
    // restore. Keep the server's identity with the long-lived origin too.
    // Each nested trip gives the same mail another UID. Advance already
    // bound notes only from their own received copy. For actions queued
    // before FETCH, the original source row still identifies the trip.
    for (table, role, source) in [
        ("archive_origins", "archive", "o.folder_id=m.folder_id AND o.remote_uid=m.remote_uid AND o.uid_validity=m.uid_validity"),
        ("spam_origins", "spam", "o.message_id=m.id"),
        ("trash_origins", "trash", "o.folder_id=m.folder_id"),
        ("mailbox_returns", "", "o.message_id=m.id AND (o.target_folder_id IS NOT NULL OR o.destination=json_extract(p.payload_json,'$.action'))"),
    ] {
        conn.prepare_cached(&format!(
            "UPDATE {table} AS o SET target_folder_id=h.target_folder_id,
                target_epoch=h.target_epoch,target_uid=h.target_uid,min_uid=h.min_uid
             FROM imap_folder_moves h JOIN messages m ON m.id=h.message_id
             JOIN folders f ON f.id=m.folder_id JOIN pending_ops p ON p.op_id=?1 AND p.account_id=m.account_id
             JOIN json_each(p.payload_json,'$.remote_uids') r ON json_extract(r.value,'$[0]')=f.remote_name
             JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=f.remote_name AND v.value=m.uid_validity
             WHERE h.target_folder_id=?2 AND h.target_epoch>0 AND (h.target_uid>0 OR h.min_uid>0)
               AND m.remote_uid=json_extract(r.value,'$[1]') AND o.account_id=m.account_id
               AND o.rfc_message_id=m.rfc_message_id AND ({received} OR (
                   o.thread_id=m.thread_id AND ({source}) AND (o.target_folder_id IS NOT NULL
                      OR ?3='' OR ?3=json_extract(p.payload_json,'$.action'))))",
            received = super::RECEIVED_COPY,
        )).and_then(|mut stmt| stmt.execute(params![op_id, destination, role])).map_err(|e| e.to_string())?;
    }
    leave_out_gone(conn, op_id, &receipt.gone)?;
    clear_superseded_reviews(conn, &account, op_id)
}

/// Takes letters that another program took away out of the changes that wait behind this one.
/// Looking for them would hold up the rest of the conversation.
fn leave_out_gone(conn: &Connection, op_id: &str, gone: &HashSet<(String, i64)>) -> Result<(), String> {
    if gone.is_empty() {
        return Ok(());
    }
    let mut stmt = conn.prepare_cached(
        "SELECT later.op_id,later.payload_json,done.payload_json FROM pending_ops done
         JOIN pending_ops later ON later.account_id=done.account_id AND later.slot_key=done.slot_key AND later.seq>done.seq
         WHERE done.op_id=?1 AND later.queue='mutation' AND later.state IN ('pending','failed')",
    ).map_err(|e| e.to_string())?;
    let rows = stmt.query_map([op_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
        .map_err(|e| e.to_string())?;
    for (id, json, done) in rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())? {
        let mut later: super::MutationOpPayload = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        let done: super::MutationOpPayload = serde_json::from_str(&done).map_err(|e| e.to_string())?;
        let keep: Vec<_> = later.remote_uids.iter().enumerate().filter_map(|(i, letter)| {
            let same_version = later.uid_validities.get(&letter.0) == done.uid_validities.get(&letter.0);
            (!same_version || !gone.contains(letter)).then_some(i)
        }).collect();
        if keep.len() < later.remote_uids.len() {
            narrow(&mut later, &keep);
            let updated = serde_json::to_string(&later).map_err(|e| e.to_string())?;
            conn.execute("UPDATE pending_ops SET payload_json=?2 WHERE op_id=?1", params![id, updated])
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Leaves only the letters at these places in a queued change.
fn narrow(payload: &mut super::MutationOpPayload, keep: &[usize]) {
    // Every per-copy field must keep the same index as its UID after a restart.
    let count = payload.remote_uids.len();
    payload.remote_uids = keep.iter().map(|&i| payload.remote_uids[i].clone()).collect();
    payload.uid_validities.retain(|folder, _| payload.remote_uids.iter().any(|(name, _)| name == folder));
    for values in [&mut payload.rfc_message_ids, &mut payload.provider_msg_ids] {
        if values.len() == count {
            *values = keep.iter().map(|&i| values[i].clone()).collect();
        } else {
            values.clear();
        }
    }
    payload.rebound_uids = keep.iter().enumerate().filter_map(|(new, i)| {
        payload.rebound_uids.get(i).map(|&uid| (new, uid))
    }).collect();
    if let Some(serde_json::Value::Object(history)) = &mut payload.filing_history {
        *history = keep.iter().enumerate().filter_map(|(new, i)| {
            history.remove(&i.to_string()).map(|value| (new.to_string(), value))
        }).collect();
    }
}

pub(super) fn clear_superseded_reviews(conn: &Connection, account: &str, op_id: &str) -> Result<(), String> {
    // A conversation can be superseded by several single-message moves.
    // Narrow only known pre-write failures, leaving uncertain MOVEs intact.
    let mut stmt = conn.prepare_cached(
        "SELECT old.op_id,old.payload_json,done.payload_json FROM pending_ops old
         JOIN pending_ops done ON done.op_id=?2 AND done.account_id=old.account_id
           AND done.slot_key=old.slot_key AND done.seq>old.seq
         WHERE old.account_id=?1 AND old.state='review' AND old.queue='mutation' AND (
             (old.last_error IN (?3,?4) AND json_extract(old.payload_json,'$.action')='archive') OR
             (old.last_error IN (?5,?6,?7,?8) AND json_extract(old.payload_json,'$.action') IN
                ('archive','unarchive','spam','notSpam','trash','restore','move')))
           AND json_array_length(old.payload_json,'$.remote_uids')>0"
    ).map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![account, op_id, crate::mail::imap::ARCHIVE_CREATE_FAILED,
        crate::mail::imap::ARCHIVE_UNCONFIRMED, crate::mail::imap::CHANGED_FOLDER,
        crate::mail::imap::MOVE_TARGET_UNCLEAR, crate::mail::imap::MOVE_UNSUPPORTED,
        crate::mail::sync::MISSING_TARGET], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
        .map_err(|e| e.to_string())?;
    let reviews = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?;
    for (id, json, done) in reviews {
        let mut old: super::MutationOpPayload = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        let done: super::MutationOpPayload = serde_json::from_str(&done).map_err(|e| e.to_string())?;
        let covered: HashSet<_> = done.remote_uids.iter().filter(|(folder, _)| {
            done.uid_validities.get(folder).is_some_and(|epoch| *epoch > 0 && old.uid_validities.get(folder) == Some(epoch))
        }).collect();
        let keep: Vec<_> = old.remote_uids.iter().enumerate()
            .filter_map(|(i, uid)| (!covered.contains(uid)).then_some(i)).collect();
        if keep.len() == old.remote_uids.len() { continue; }
        if keep.is_empty() {
            conn.execute("DELETE FROM pending_ops WHERE op_id=?1", [id]).map_err(|e| e.to_string())?;
            continue;
        }
        narrow(&mut old, &keep);
        let updated = serde_json::to_string(&old).map_err(|e| e.to_string())?;
        conn.execute("UPDATE pending_ops SET payload_json=?2 WHERE op_id=?1", params![id, updated])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

// Keep the slot, retry state and undo token. Only this copy's physical
// identifier changed. Never rewrite a command which has already been claimed.
pub(super) fn retarget_pending(
    conn: &Connection,
    source: &str,
    id: &str,
    folder: &str,
    rfc_message_id: &str,
    uid: i64,
    epoch: i64,
) -> Result<super::QueuedFlags, String> {
    let (account, thread, from, old_uid, old_epoch, to) = conn.query_row(
        "SELECT m.account_id,m.thread_id,s.remote_name,m.remote_uid,m.uid_validity,d.remote_name
         FROM messages m JOIN folders s ON s.id=m.folder_id
         JOIN folders d ON d.id=?2 AND d.account_id=m.account_id WHERE m.id=?1",
        params![source, folder], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?, r.get::<_, i64>(4)?, r.get::<_, String>(5)?)),
    ).map_err(|e| e.to_string())?;
    let held = rebind_ops(
        conn, &account, 0,
        ImapLocation { thread: &thread, folder: &from, uid: old_uid, epoch: old_epoch },
        ImapLocation { thread: &thread, folder: &to, uid, epoch }, id,
    )?;
    conn.execute("UPDATE mailbox_returns SET message_id=?2,rfc_message_id=?3 WHERE message_id=?1",
        params![source, id, rfc_message_id]).map_err(|e| e.to_string())?;
    Ok(held)
}

pub(super) struct ImapLocation<'a> {
    pub thread: &'a str,
    pub folder: &'a str,
    pub uid: i64,
    pub epoch: i64,
}

pub(super) fn rebind_ops(
    conn: &Connection, account: &str, after_seq: i64, old: ImapLocation<'_>, new: ImapLocation<'_>, id: &str,
) -> Result<super::QueuedFlags, String> {
    use crate::mail::{imap, sync};
    let ImapLocation { thread, folder: from, uid: old_uid, epoch: old_epoch } = old;
    let ImapLocation { thread: new_thread, folder: to, uid, epoch } = new;
    let mut held = super::QueuedFlags::default();
    let mut stmt = conn.prepare_cached(
        "SELECT p.op_id,p.payload_json,p.state='review' AND p.last_error IN (?5,?6)
         FROM pending_ops p WHERE p.account_id=?1 AND p.slot_key='thread:'||?2 AND p.seq>?3
           AND p.queue='mutation' AND (p.state IN ('pending','failed')
            OR (p.state='review' AND instr(p.last_error,?4)=1
                AND json_extract(p.payload_json,'$.action') IN ('read','unread','star','unstar','answered'))
            OR (p.state='review' AND p.last_error IN (?5,?6)
                AND json_extract(p.payload_json,'$.action') IN ('archive','spam','trash','move','unarchive','notSpam','restore',
                    'read','unread','star','unstar','answered')))
         ORDER BY p.seq",
    ).map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![account, thread, after_seq, sync::FLAG_RETRIES_EXHAUSTED,
        imap::MOVED_UID_MISSING, imap::ARCHIVED_NOT_FOUND], |row| Ok((
        row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, bool>(2)?,
    ))).map_err(|e| e.to_string())?;
    let pending = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?;
    for (op, json, resume) in pending {
        let mut payload: super::MutationOpPayload = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        let Some(index) = payload.remote_uids.iter().position(|(name, n)| name == from && *n == old_uid) else { continue };
        if payload.uid_validities.get(from) != Some(&old_epoch) { continue; }
        // Never attach the new folder version to a sibling's old UID. A
        // partial FETCH can commit, or the app can restart between copies.
        if from == to && old_epoch != epoch && payload.remote_uids.len() > 1 {
            payload.rebound_uids.insert(index, (uid, epoch));
            let siblings = payload.remote_uids.iter().enumerate()
                .filter_map(|(i, (name, _))| (name == from).then_some(i)).collect::<Vec<_>>();
            if !siblings.iter().all(|i| payload.rebound_uids.get(i).is_some_and(|(_, v)| *v == epoch)) {
                let updated = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
                conn.execute("UPDATE pending_ops SET payload_json=?2 WHERE op_id=?1", params![op, updated])
                    .map_err(|e| e.to_string())?;
                held.add(&payload.action);
                continue;
            }
            for i in siblings {
                payload.remote_uids[i].1 = payload.rebound_uids[&i].0;
                payload.rebound_uids.remove(&i);
            }
            payload.uid_validities.insert(to.to_owned(), epoch);
        }
        if !payload.remote_uids.iter().enumerate().any(|(i, (name, _))| i != index && name == from) {
            payload.uid_validities.remove(from);
        }
        if payload.uid_validities.get(to).is_some_and(|other| *other != epoch) {
            continue;
        }
        payload.remote_uids[index] = (to.to_owned(), uid);
        payload.uid_validities.insert(to.to_owned(), epoch);
        // The current copy may still be in FETCH. Check the other copies
        // against the destination conversation before transferring the slot.
        let mut ready = payload.rebound_uids.is_empty();
        if ready && (resume || thread != new_thread) && payload.remote_uids.len() > 1 {
            let updated = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
            ready = conn.query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM json_each(?1,'$.remote_uids') r WHERE r.key<>?2
                    AND NOT EXISTS (SELECT 1 FROM folders f JOIN messages m ON m.folder_id=f.id
                      JOIN json_each(?1,'$.uid_validities') v ON v.key=f.remote_name AND v.value=m.uid_validity
                      WHERE f.account_id=?3 AND f.remote_name=json_extract(r.value,'$[0]') AND m.thread_id=?4
                        AND m.remote_uid=json_extract(r.value,'$[1]') AND m.uid_validity>0
                        AND NOT EXISTS (SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id)))",
                params![updated, index as i64, account, new_thread], |r| r.get(0),
            ).map_err(|e| e.to_string())?;
        }
        let resume = resume && ready;
        if ready {
            payload.thread_id = new_thread.to_owned();
        }
        if payload.remote_uids.len() == 1 && payload.message_id.is_some() {
            payload.message_id = Some(id.to_owned());
        }
        if after_seq > 0 {
            // The original row was already removed by the source pull.
            conn.execute("UPDATE messages SET
                is_starred=CASE ?2 WHEN 'star' THEN 1 WHEN 'unstar' THEN 0 ELSE is_starred END,
                is_unread=CASE ?2 WHEN 'read' THEN 0 WHEN 'unread' THEN 1 ELSE is_unread END
                WHERE id=?1 AND NOT EXISTS (
                    SELECT 1 FROM pending_ops later JOIN json_each(later.payload_json,'$.remote_uids') r
                    JOIN json_each(later.payload_json,'$.uid_validities') v ON v.key=?5 AND v.value=?6
                    WHERE later.account_id=?3 AND later.seq>(SELECT seq FROM pending_ops WHERE op_id=?4)
                      AND later.state!='settled' AND json_extract(r.value,'$[0]')=?5 AND json_extract(r.value,'$[1]')=?7
                      AND ((?2 IN ('star','unstar') AND json_extract(later.payload_json,'$.action') IN ('star','unstar'))
                        OR (?2 IN ('read','unread') AND json_extract(later.payload_json,'$.action') IN ('read','unread'))))",
                params![id, payload.action, account, op, to, epoch, uid]).map_err(|e| e.to_string())?;
        }
        held.add(&payload.action);
        let updated = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        // A FETCH supplied the UID this operation was waiting for. Leave
        // unrelated retry deadlines and the user's undo window intact.
        conn.execute(
            "UPDATE pending_ops SET payload_json=?2,slot_key='thread:'||?5,
             state=CASE WHEN ?4 THEN 'pending' ELSE state END,
             attempt=CASE WHEN ?4 THEN 0 ELSE attempt END,
             last_error=CASE WHEN ?4 THEN NULL ELSE last_error END,
             next_attempt_at=CASE WHEN ?4 OR (state='failed' AND last_error=?3) THEN 0 ELSE next_attempt_at END
             WHERE op_id=?1",
            params![op, updated, imap::MOVED_UID_PENDING, resume, payload.thread_id],
        ).map_err(|e| e.to_string())?;
    }
    Ok(held)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn bind_fetched_copy(
    conn: &Connection, old: &str, thread: &str, new: &str, destination: &str, id: &str, new_uid: i64, epoch: i64,
) -> Result<(), String> {
    let held = retarget_pending(conn, old, new, destination, id, new_uid, epoch)?;
    if held != super::QueuedFlags::default() {
        conn.execute("UPDATE messages AS m SET is_unread=CASE WHEN ?3 THEN s.is_unread ELSE m.is_unread END,
            is_starred=CASE WHEN ?4 THEN s.is_starred ELSE m.is_starred END,
            in_inbox=CASE WHEN ?5 THEN s.in_inbox ELSE m.in_inbox END,
            is_spam=CASE WHEN ?5 THEN s.is_spam ELSE m.is_spam END,
            is_trash=CASE WHEN ?5 THEN s.is_trash ELSE m.is_trash END,
            is_sent=CASE WHEN ?5 THEN s.is_sent ELSE m.is_sent END,
            is_draft=CASE WHEN ?5 THEN s.is_draft ELSE m.is_draft END
            FROM messages s WHERE m.id=?1 AND s.id=?2",
            params![new, old, held.unread, held.starred, held.location]).map_err(|e| e.to_string())?;
    }
    super::retire_moved_source(conn, old, new, thread)
}

pub(super) fn matching_source(
    conn: &Connection,
    input: &super::UpsertMessageInput,
    batch: bool,
) -> Result<Option<(String, String)>, String> {
    let gmail_id = input.provider_msg_id.as_deref().filter(|id| id.starts_with(super::GMAIL_IMAP_PREFIX));
    // MIME supplies a UID-derived Message-ID when the header is absent. Only
    // match two such placeholders when the envelope and cached bodies agree.
    if gmail_id.is_none() && input.rfc_message_id == format!("<{}@waftmail.local>", input.id) {
        return conn.prepare_cached(
            "SELECT MIN(m.id),MIN(m.thread_id) FROM imap_folder_moves h JOIN messages m ON m.id=h.message_id
             JOIN message_bodies b ON b.message_id=m.id
             WHERE h.target_folder_id=?1 AND m.account_id=?2 AND h.ambiguous=0 AND m.rfc_message_id='<'||m.id||'@waftmail.local>'
               AND (h.target_uid>0 OR (NOT ?10 AND NOT EXISTS (
                   SELECT 1 FROM pending_ops p WHERE p.account_id=m.account_id AND p.slot_key='thread:'||m.thread_id)))
               AND m.date=?3 AND m.from_email=?4 AND m.subject=?5 AND b.evicted=0 AND b.text=?6 AND b.html=?7
               AND h.target_epoch IN (0,?8) AND ?9>=h.min_uid AND h.target_uid IN (0,?9)
             HAVING COUNT(*)=1",
        )
        .and_then(|mut stmt| {
            stmt.query_row(params![input.folder_id, input.account_id, input.date, input.from.email,
                input.subject, input.text_body, input.html_body, input.uid_validity, input.remote_uid, batch],
                |r| Ok((r.get(0)?, r.get(1)?))).optional()
        })
        .map_err(|e| e.to_string());
    }
    conn.prepare_cached(
        "SELECT MIN(m.id),MIN(m.thread_id) FROM imap_folder_moves h JOIN messages m ON m.id=h.message_id
         WHERE h.target_folder_id=?1 AND m.account_id=?2 AND h.target_epoch IN (0,?5)
           AND ?6>=h.min_uid AND h.target_uid IN (0,?6)
           AND (?3 IS NOT NULL OR h.target_uid>0 OR (NOT ?7 AND (h.min_uid=0 OR NOT EXISTS (
               SELECT 1 FROM pending_ops p WHERE p.account_id=m.account_id AND p.slot_key='thread:'||m.thread_id
                 AND p.state!='settled')))) AND (
           (?3 IS NOT NULL AND m.provider_msg_id=?3) OR
           (?3 IS NULL AND ?4!='' AND h.ambiguous=0 AND m.rfc_message_id=?4))
         HAVING COUNT(*)=1",
    )
    .and_then(|mut stmt| {
        stmt.query_row(params![input.folder_id, input.account_id, gmail_id, input.rfc_message_id,
            input.uid_validity, input.remote_uid, batch],
            |r| Ok((r.get(0)?, r.get(1)?))).optional()
    })
    .map_err(|e| e.to_string())
}

impl Database {
    // The first FETCH after an ambiguous SEARCH must not win by arrival order.
    // Remember this across restarts, scoped to the exact outstanding move.
    pub(crate) fn mark_ambiguous_move(&self, message: &str, target: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE imap_folder_moves SET ambiguous=1 WHERE message_id=?1 AND target_folder_id=?2 AND target_uid=0",
            params![message, target],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }

    // A second operation queued before FETCH still names the original UID.
    // An acknowledged MOVE identifies the only folder to search for its new UID.
    pub(crate) fn moved_imap_sources(
        &self, account: &str, payload: &super::MutationOpPayload,
    ) -> Result<MovedSources, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare_cached(
            "SELECT d.remote_name,m.rfc_message_id,h.target_epoch,h.min_uid,h.target_uid,m.id,d.id,h.ambiguous FROM folders s
             JOIN messages m ON m.folder_id=s.id AND m.account_id=s.account_id
             JOIN imap_folder_moves h ON h.message_id=m.id
             JOIN folders d ON d.id=h.target_folder_id AND d.account_id=m.account_id
             WHERE s.account_id=?1 AND s.remote_name=?2 AND m.uid_validity=?3 AND m.remote_uid=?4",
        ).map_err(|e| e.to_string())?;
        let shared = super::keeps_moved_mail_listed(&conn, account, "label")?;
        // A flag write may combine several queue entries into a single batch.
        let mut moved = MovedSources::new();
        for (folder, uid) in &payload.remote_uids {
            let Some(epoch) = payload.uid_validities.get(folder).filter(|epoch| **epoch > 0) else { continue };
            let target = stmt.query_row(params![account, folder, epoch, uid], |r| Ok((r.get(0)?, crate::mail::imap::MovedCopy {
                id: r.get(1)?, epoch: r.get(2)?, min_uid: r.get(3)?, uid: r.get(4)?,
                handoff: Some((r.get(5)?, r.get(6)?)), ambiguous: r.get(7)?, shared,
            })))
                .optional().map_err(|e| e.to_string())?;
            if let Some(target) = target {
                moved.insert((folder.clone(), *uid), target);
            }
        }
        Ok(moved)
    }

    // A message may have been deleted elsewhere or lack a usable Message-ID.
    // Only retire an unmatched source after its UID vanished and two complete
    // destination listings missed it. Failed and partial pulls never count.
    pub(crate) fn finish_folder_moves(&self, target: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut threads = std::collections::BTreeSet::new();
        // Without COPYUID, uniqueness is a property of the whole folder, not
        // of the first FETCH (or even the first batch) that returned a hit.
        let candidates = {
            let mut stmt = tx.prepare_cached(
                "WITH candidates AS (
                    SELECT h.message_id AS source,m.id AS copy,0 AS synthetic
                    FROM imap_folder_moves h JOIN messages s ON s.id=h.message_id
                    JOIN messages m ON m.account_id=s.account_id AND m.rfc_message_id=s.rfc_message_id
                    WHERE h.target_folder_id=?1 AND m.folder_id=?1 AND trim(s.rfc_message_id)<>''
                      AND s.rfc_message_id<>'<'||s.id||'@waftmail.local>'
                    UNION ALL
                    SELECT h.message_id,m.id,1
                    FROM imap_folder_moves h JOIN messages s ON s.id=h.message_id
                    JOIN message_bodies b ON b.message_id=s.id AND b.evicted=0
                    JOIN messages m ON m.account_id=s.account_id AND m.folder_id=?1
                      AND m.date=s.date AND m.from_email=s.from_email AND m.subject=s.subject
                    JOIN message_bodies body ON body.message_id=m.id AND body.evicted=0
                      AND body.text=b.text AND body.html=b.html
                    WHERE h.target_folder_id=?1 AND s.rfc_message_id='<'||s.id||'@waftmail.local>'
                      AND m.rfc_message_id='<'||m.id||'@waftmail.local>'
                 )
                 SELECT s.id,s.thread_id,m.id,m.rfc_message_id,m.remote_uid,m.uid_validity,
                        h.ambiguous=0 AND (m.thread_id=s.thread_id OR (c.synthetic AND NOT EXISTS (
                            SELECT 1 FROM messages sibling WHERE sibling.thread_id=m.thread_id AND sibling.id<>m.id)
                            AND NOT EXISTS (SELECT 1 FROM pending_ops p WHERE p.account_id=m.account_id
                                AND p.slot_key='thread:'||m.thread_id))),
                        COUNT(*) OVER (PARTITION BY s.id),COUNT(*) OVER (PARTITION BY m.id)
                 FROM candidates c JOIN imap_folder_moves h ON h.message_id=c.source JOIN messages s ON s.id=h.message_id
                 JOIN folders f ON f.id=h.target_folder_id AND f.account_id=s.account_id
                 JOIN messages m ON m.id=c.copy AND m.id<>s.id AND m.uid_validity=f.uid_validity
                 WHERE h.target_folder_id=?1 AND h.target_uid=0 AND h.target_epoch IN (0,f.uid_validity)
                   AND f.uid_validity>0 AND m.remote_uid>=h.min_uid AND m.remote_uid>0
                   AND trim(s.rfc_message_id)<>'' AND NOT EXISTS (
                       SELECT 1 FROM imap_folder_moves other WHERE other.message_id=m.id)"
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map([target], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?,
                r.get::<_, bool>(6)?, r.get::<_, i64>(7)?, r.get::<_, i64>(8)?))).map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
        };
        for (old, thread, new, rfc, uid, epoch, can_bind, destinations, sources) in candidates {
            if destinations != 1 || sources != 1 {
                tx.execute("UPDATE imap_folder_moves SET ambiguous=1 WHERE message_id=?1", [&old])
                    .map_err(|e| e.to_string())?;
                continue;
            }
            if can_bind {
                // A generated Message-ID changes with the UID, so a unique
                // synthetic copy may have created its own temporary thread.
                let previous: String = tx.query_row("SELECT thread_id FROM messages WHERE id=?1", [&new], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                if previous != thread {
                    tx.execute("UPDATE messages SET thread_id=?2 WHERE id=?1", params![new, thread])
                        .map_err(|e| e.to_string())?;
                    threads.insert(previous);
                }
                bind_fetched_copy(&tx, &old, &thread, &new, target, &rfc, uid, epoch)?;
                threads.insert(thread);
            }
        }
        {
            let mut stmt = tx.prepare_cached(
                "DELETE FROM messages WHERE id IN (SELECT message_id FROM imap_folder_moves
                 WHERE target_folder_id=?1 AND source_gone=1 AND missed_pulls>0
                 AND NOT EXISTS (SELECT 1 FROM messages m JOIN pending_ops p
                    ON p.account_id=m.account_id AND p.slot_key='thread:'||m.thread_id
                    WHERE m.id=imap_folder_moves.message_id AND (p.state IN ('pending','failed') OR
                        (p.state='review' AND (instr(p.last_error,?2)=1 OR p.last_error IN (?3,?4)))))) RETURNING thread_id",
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map([target, crate::mail::sync::FLAG_RETRIES_EXHAUSTED,
                crate::mail::imap::MOVED_UID_MISSING, crate::mail::imap::ARCHIVED_NOT_FOUND],
                |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
            for row in rows {
                threads.insert(row.map_err(|e| e.to_string())?);
            }
        }
        tx.execute(
            "UPDATE imap_folder_moves SET missed_pulls=1 WHERE target_folder_id=?1 AND source_gone=1",
            [target],
        ).map_err(|e| e.to_string())?;
        for thread in &threads {
            recompute_thread_aggregates(&tx, thread, &[])?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.record_sync_threads(&threads);
        Ok(())
    }

    /// A destination's return action can cancel just one row of a multi-selection.
    /// Only collapse exact inverses. Mixed conversations may need several destinations.
    pub(super) fn apply_with_held_moves(
        &self,
        conn: &Connection,
        req: &ThreadMutationRequest,
        spam: Option<bool>,
        report: &mut super::RestoreReport,
    ) -> Result<(Vec<PendingOp>, Vec<PendingOp>), String> {
        let mut replay = Vec::new();
        if !matches!(
            req.action.as_str(),
            "restore" | "unarchive" | "moveToInbox" | "notSpam" | "move"
        ) {
            return Ok((mutate_threads_in(conn, req, spam, report)?, replay));
        }
        let undos = self.move_undos.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        let mut remaining: HashSet<_> = req.thread_ids.iter().collect();
        for undo in undos.values().filter(|u| u.until > now) {
            let ops: HashMap<_, _> = undo
                .ops
                .iter()
                .map(|op| (op.slot_key.as_str(), op))
                .collect();
            for (before, after) in undo.before.iter().zip(&undo.after) {
                let tid = &before.thread;
                if !remaining.contains(tid) {
                    continue;
                }
                let Some(op) = ops.get(format!("thread:{tid}").as_str()) else {
                    continue;
                };
                let inverse = match (undo.action.as_str(), req.action.as_str()) {
                    ("spam", "notSpam") => {
                        spam != Some(false) && !before.messages.iter().any(|m| m.spam)
                    }
                    ("trash", "restore") => {
                        spam != Some(true)
                            && before.messages.iter().all(|m| !m.trash)
                            && before.messages.windows(2).all(|pair| pair[0].spam == pair[1].spam)
                    }
                    ("archive", "unarchive") => spam != Some(true) && !before.archived,
                    ("move", "unarchive") | ("move" | "archive", "moveToInbox") => spam != Some(true) && before.inbox,
                    ("move", "move") => {
                        spam != Some(true)
                            && before.folder.is_some()
                            && before.folder == req.target_folder_id
                            && !before.inbox
                            && !before.archived
                            && before.messages.iter().all(|m| !m.spam && !m.trash)
                    }
                    _ => false,
                };
                if !inverse {
                    continue;
                }
                let current = Position::read(conn, tid, before.history.is_some())
                    .optional()
                    .map_err(|e| e.to_string())?;
                if current.is_some_and(|p| p == *after || p == *before)
                    && cancel_held_op(conn, op, now)?
                {
                    undo.restore_position(conn, before, after)?;
                    if matches!(req.action.as_str(), "unarchive" | "notSpam" | "restore") {
                        before.report_destinations(after, report);
                    }
                    if req.action == "move" {
                        replay.push((*op).clone());
                    }
                    remaining.remove(tid);
                }
            }
        }
        drop(undos);
        if remaining.is_empty() {
            return Ok((Vec::new(), replay));
        }
        let mut rest = req.clone();
        rest.thread_ids.retain(|tid| remaining.contains(tid));
        Ok((mutate_threads_in(conn, &rest, spam, report)?, replay))
    }

    /// An intentional undo delay isn't a failed sync. Include retries and review
    /// items even when they aren't due, but skip writes queued behind a held move.
    pub(crate) fn sync_pending_count(&self, account: &str) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            &format!("WITH held AS (
                 SELECT slot_key, MIN(seq) AS first_seq FROM pending_ops
                 WHERE account_id=?1 AND state='pending' AND attempt=0 AND next_attempt_at>?2
                   AND json_extract(payload_json,'$.action') IN ('move','trash','archive','spam') GROUP BY slot_key
             )
             SELECT COUNT(*) + (SELECT COUNT(*) FROM draft_cleanup WHERE account_id=?1)
                + (SELECT COUNT(*) {})
             FROM pending_ops p LEFT JOIN held h ON p.slot_key=h.slot_key AND p.seq>=h.first_seq
             WHERE p.account_id=?1 AND p.state!='settled' AND (h.first_seq IS NULL OR p.state!='pending' OR p.attempt>0)", super::drafts::DUE),
            params![account, Utc::now().timestamp_millis()], |r| r.get(0),
        ).map_err(|e| e.to_string())
    }

    pub(crate) fn move_with_undo(
        &self,
        req: &ThreadMutationRequest,
        spam: bool,
    ) -> Result<String, String> {
        if !matches!(req.action.as_str(), "trash" | "move" | "archive" | "spam")
            || req.thread_ids.is_empty()
        {
            return Err("不支持的操作".into());
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let positions = || {
            req.thread_ids
                .iter()
                .map(|id| Position::read(&tx, id, req.action == "move"))
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())
        };
        let before = positions()?;
        if before
            .iter()
            .any(|p| !p.messages.iter().any(|m| m.spam == spam))
        {
            return Err("找不到原邮件".into());
        }
        let started = Utc::now().timestamp_millis();
        let (ops, replay) = self.apply_with_held_moves(&tx, req, Some(spam), &mut super::RestoreReport::default())?;
        let after = positions()?;
        let until = Utc::now().timestamp_millis() + MOVE_UNDO_MS;
        for op in &ops {
            tx.prepare_cached("UPDATE pending_ops SET next_attempt_at=?2 WHERE op_id=?1")
                .and_then(|mut stmt| stmt.execute(params![op.op_id, until]))
                .map_err(|e| e.to_string())?;
        }
        let token = Uuid::new_v4().to_string();
        let mut undos = self.move_undos.lock().map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        undos.insert(
            token.clone(),
            MoveUndo {
                until,
                ops,
                replay,
                before,
                after,
                started,
                action: req.action.clone(),
            },
        );
        Ok(token)
    }

    pub(crate) fn finish_move(&self, token: &str) -> Vec<PendingOp> {
        self.move_undos
            .lock()
            .ok()
            .and_then(|mut undos| undos.remove(token))
            .map(|undo| undo.ops)
            .unwrap_or_default()
    }

    /// A multi-account drop has one operation group per target folder. Cancel all or none.
    pub(crate) fn undo_moves(
        &self,
        tokens: &[String],
    ) -> Result<Option<BTreeMap<String, bool>>, String> {
        if tokens.is_empty() {
            return Ok(None);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut undos = self.move_undos.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        let mut accounts = BTreeMap::new();
        for token in tokens {
            let Some(undo) = undos.get(token).filter(|u| u.until > now) else {
                return Ok(None);
            };
            for op in &undo.ops {
                if !cancel_held_op(&tx, op, now)? {
                    return Ok(None);
                }
                accounts.entry(op.account_id.clone()).or_insert(false);
            }
            for (before, after) in undo.before.iter().zip(&undo.after) {
                // Permanent discard can remove the conversation before the undo toast expires.
                let Some(current) = Position::read(&tx, &after.thread, before.history.is_some())
                    .optional()
                    .map_err(|e| e.to_string())?
                else {
                    return Ok(None);
                };
                // A concurrent pull can already have re-applied the server's
                // original location. The held operation still needs cancelling.
                if current != *after && (current != *before || !undo.replay.is_empty()) {
                    return Ok(None);
                }
                undo.restore_position(&tx, before, after)?;
            }
            for op in &undo.replay {
                let changed = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM pending_ops WHERE account_id=?1 AND slot_key=?2 AND state!='settled'
                       AND seq>=?3 AND json_extract(payload_json,'$.action') NOT IN ('read','unread','star','unstar','answered'))",
                    params![op.account_id, op.slot_key, op.seq], |row| row.get::<_, bool>(0),
                ).map_err(|e| e.to_string())?;
                if changed {
                    return Ok(None);
                }
                let payload = serde_json::from_str(&op.payload_json).map_err(|e| e.to_string())?;
                super::queue_mutation(&tx, &op.account_id, payload)?;
                accounts.insert(op.account_id.clone(), true);
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        for token in tokens {
            undos.remove(token);
        }
        Ok(Some(accounts))
    }
}
