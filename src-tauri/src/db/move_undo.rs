use super::{
    mutate_threads_in, recompute_thread_aggregates, Database, PendingOp, ThreadMutationRequest,
    MOVE_UNDO_MS,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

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
    messages: Vec<MessagePosition>,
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
}

impl Position {
    fn read(conn: &Connection, thread: &str) -> rusqlite::Result<Self> {
        let mut stmt = conn.prepare_cached(
            "SELECT id,folder_id,remote_uid,uid_validity,in_inbox,is_spam,is_trash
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
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        conn.prepare_cached(
            "SELECT folder_id,in_inbox,is_archived,snooze_until FROM threads WHERE id=?1",
        )?
        .query_row([thread], |r| {
            Ok(Self {
                thread: thread.to_owned(),
                folder: r.get(0)?,
                inbox: r.get(1)?,
                archived: r.get(2)?,
                snooze: r.get(3)?,
                messages,
            })
        })
    }

    fn restore(&self, conn: &Connection) -> Result<(), String> {
        // Leave changes such as marking read or adding a star alone.
        let mut update = conn.prepare_cached(
            "UPDATE messages SET folder_id=?2,in_inbox=?3,is_spam=?4,is_trash=?5 WHERE id=?1 AND thread_id=?6",
        ).map_err(|e| e.to_string())?;
        for m in &self.messages {
            update
                .execute(params![
                    m.id,
                    m.folder,
                    m.inbox,
                    m.spam,
                    m.trash,
                    self.thread
                ])
                .map_err(|e| e.to_string())?;
        }
        recompute_thread_aggregates(conn, &self.thread, &[])?;
        // A pending folder move updates the conversation before its individual IMAP copies.
        conn.execute("UPDATE threads SET folder_id=?2,in_inbox=?3,is_archived=?4,snooze_until=?5 WHERE id=?1",
            params![self.thread, self.folder, self.inbox, self.archived, self.snooze]).map_err(|e| e.to_string())?;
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
        if self.action == "trash" {
            super::rejoin_reply_drafts(conn, &before.thread)?;
            conn.execute(
                "DELETE FROM trash_origins WHERE thread_id=?1 AND trashed_at>=?2",
                params![before.thread, self.started],
            )
            .map_err(|e| e.to_string())?;
        } else if self.action == "archive" {
            super::forget_archive_origins(conn, &before.thread)?;
        } else if self.action == "spam" {
            for (old, new) in before.messages.iter().zip(&after.messages) {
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
pub(super) fn remember_confirmed_move(conn: &Connection, op_id: &str) -> Result<(), String> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO imap_folder_moves(message_id,target_folder_id)
         SELECT m.id,d.id FROM pending_ops p
         JOIN folders d ON d.id=json_extract(p.payload_json,'$.target_folder_id') AND d.account_id=p.account_id
         JOIN json_each(p.payload_json,'$.remote_uids') r
         JOIN folders s ON s.account_id=p.account_id AND s.remote_name=json_extract(r.value,'$[0]')
         JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=s.remote_name
         JOIN messages m ON m.folder_id=s.id AND m.uid_validity=v.value AND m.remote_uid=json_extract(r.value,'$[1]')
         WHERE p.op_id=?1 AND p.queue='mutation' AND m.account_id=p.account_id
           AND ((json_extract(p.payload_json,'$.action')='move' AND d.role='label' AND d.id!=s.id)
             OR (json_extract(p.payload_json,'$.action')='unarchive' AND (
                 (s.role='archive' AND d.id!=s.id)
                 -- Before the first pull the queued UID still names the original folder.
                 -- Only a claimed MOVE by Message-ID actually replaced that UID.
                 OR (d.id=s.id AND p.state='review' AND json_array_length(p.payload_json,'$.rfc_message_ids')>0))))",
    )
    .and_then(|mut stmt| stmt.execute([op_id]))
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn matching_source(
    conn: &Connection,
    input: &super::UpsertMessageInput,
) -> Result<Option<(String, String)>, String> {
    let gmail_id = input.provider_msg_id.as_deref().filter(|id| id.starts_with(super::GMAIL_IMAP_PREFIX));
    // MIME supplies a UID-derived Message-ID when the header is absent. Only
    // match two such placeholders when the envelope and cached bodies agree.
    if gmail_id.is_none() && input.rfc_message_id == format!("<{}@waftmail.local>", input.id) {
        return conn.prepare_cached(
            "SELECT m.id,m.thread_id FROM imap_folder_moves h JOIN messages m ON m.id=h.message_id
             JOIN message_bodies b ON b.message_id=m.id
             WHERE h.target_folder_id=?1 AND m.account_id=?2 AND m.rfc_message_id='<'||m.id||'@waftmail.local>'
               AND m.date=?3 AND m.from_email=?4 AND m.subject=?5 AND b.evicted=0 AND b.text=?6 AND b.html=?7
             ORDER BY h.rowid LIMIT 1",
        )
        .and_then(|mut stmt| {
            stmt.query_row(params![input.folder_id, input.account_id, input.date, input.from.email,
                input.subject, input.text_body, input.html_body], |r| Ok((r.get(0)?, r.get(1)?))).optional()
        })
        .map_err(|e| e.to_string());
    }
    conn.prepare_cached(
        "SELECT m.id,m.thread_id FROM imap_folder_moves h JOIN messages m ON m.id=h.message_id
         WHERE h.target_folder_id=?1 AND m.account_id=?2 AND (
           (?3 IS NOT NULL AND m.provider_msg_id=?3) OR
           (?3 IS NULL AND ?4!='' AND m.rfc_message_id=?4))
         ORDER BY h.rowid LIMIT 1",
    )
    .and_then(|mut stmt| {
        stmt.query_row(params![input.folder_id, input.account_id, gmail_id, input.rfc_message_id],
            |r| Ok((r.get(0)?, r.get(1)?))).optional()
    })
    .map_err(|e| e.to_string())
}

impl Database {
    // A message may have been deleted elsewhere or lack a usable Message-ID.
    // Only retire an unmatched source after its UID vanished and two complete
    // destination listings missed it. Failed and partial pulls never count.
    pub(crate) fn finish_folder_moves(&self, target: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut threads = std::collections::BTreeSet::new();
        {
            let mut stmt = tx.prepare_cached(
                "DELETE FROM messages WHERE id IN (SELECT message_id FROM imap_folder_moves
                 WHERE target_folder_id=?1 AND source_gone=1 AND missed_pulls>0) RETURNING thread_id",
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map([target], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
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
    ) -> Result<(Vec<PendingOp>, Vec<PendingOp>), String> {
        let mut replay = Vec::new();
        if !matches!(
            req.action.as_str(),
            "restore" | "unarchive" | "moveToInbox" | "notSpam" | "move"
        ) {
            return Ok((mutate_threads_in(conn, req, spam)?, replay));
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
                        spam != Some(true) && !before.messages.iter().any(|m| m.trash || m.spam)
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
                let current = Position::read(conn, tid)
                    .optional()
                    .map_err(|e| e.to_string())?;
                if current.is_some_and(|p| p == *after || p == *before)
                    && cancel_held_op(conn, op, now)?
                {
                    undo.restore_position(conn, before, after)?;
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
        Ok((mutate_threads_in(conn, &rest, spam)?, replay))
    }

    /// An intentional undo delay isn't a failed sync. Include retries and review
    /// items even when they aren't due, but skip writes queued behind a held move.
    pub(crate) fn sync_pending_count(&self, account: &str) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "WITH held AS (
                 SELECT slot_key, MIN(seq) AS first_seq FROM pending_ops
                 WHERE account_id=?1 AND state='pending' AND attempt=0 AND next_attempt_at>?2
                   AND json_extract(payload_json,'$.action') IN ('move','trash','archive','spam') GROUP BY slot_key
             )
             SELECT COUNT(*) FROM pending_ops p LEFT JOIN held h ON p.slot_key=h.slot_key AND p.seq>=h.first_seq
             WHERE p.account_id=?1 AND p.state!='settled' AND (h.first_seq IS NULL OR p.state!='pending' OR p.attempt>0)",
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
                .map(|id| Position::read(&tx, id))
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
        let (ops, replay) = self.apply_with_held_moves(&tx, req, Some(spam))?;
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
                let Some(current) = Position::read(&tx, &after.thread)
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
