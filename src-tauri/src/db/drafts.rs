use super::*;

// A queued send owns its draft until delivery finishes. Location changes
// other than discard must never turn an unsaved edit into a remote delete.
pub(super) const DUE: &str = "FROM draft_uploads u
    LEFT JOIN messages m ON m.account_id=u.account_id AND m.id=u.message_id
    LEFT JOIN draft_payloads d ON d.message_id=m.id
    LEFT JOIN draft_sync_state s ON s.account_id=u.account_id AND s.kind='upload' AND s.target=u.message_id
    WHERE u.account_id=?1 AND s.dismissed IS NOT 1 AND (m.id IS NULL OR (d.state IN ('draft','failed') AND
        (m.is_trash=1 OR (m.is_draft=1 AND m.is_spam=0
            AND NOT EXISTS(SELECT 1 FROM draft_quiet q WHERE q.message_id=u.message_id)))))";

/// Gmail changes message IDs on edit. Graph changes the ETag instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum DraftRemote {
    Imap {
        folder: String,
        epoch: i64,
        uid: u32,
    },
    Gmail {
        id: String,
    },
    Graph {
        id: String,
        etag: String,
    },
}

pub(crate) struct DraftJob {
    pub account: String,
    pub id: String,
    pub token: String,
    pub retry: bool,
    pub appended: bool,
    pub failures: i64,
    pub digest: Option<Vec<u8>>,
    pub request: Option<ComposeRequest>,
    pub previous: Option<DraftRemote>,
    original: bool,
}

/// A version the server no longer needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OldDraft {
    pub remote: DraftRemote,
    /// Begun elsewhere. It goes to the trash, the versions Waft stored itself are erased.
    pub original: bool,
}

/// What a failed attempt means for the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DraftFailure {
    /// The server holds another text under this name. Only the user can settle that.
    Conflict,
    /// The server said no. It is asked again, but not for ever.
    Refused,
    /// The connection broke or the answer is missing. Nothing is wrong with the draft itself.
    Lost,
}

fn encode(remote: &DraftRemote) -> Result<String, String> {
    serde_json::to_string(remote).map_err(|e| e.to_string())
}

fn identity(conn: &Connection, account: &str, id: &str) -> Result<Option<String>, String> {
    let version = conn.query_row(
        "SELECT f.remote_name,m.uid_validity,m.remote_uid,m.provider_msg_id,a.provider,v.etag
        FROM messages m JOIN accounts a ON a.id=m.account_id
        JOIN folders f ON f.id=m.folder_id AND f.account_id=a.id AND f.role='drafts'
        LEFT JOIN graph_draft_versions v ON v.message_id=m.id
        WHERE m.account_id=?1 AND m.id=?2 AND m.is_draft=1 AND m.is_trash=0 AND m.is_spam=0
        AND ((m.remote_uid>0 AND m.uid_validity>0) OR (a.auth_method='oauth' AND m.provider_msg_id<>m.id AND m.provider_msg_id<>''))",
        params![account, id], |r| {
            if let Some(uid) = r.get::<_, Option<u32>>(2)? {
                Ok(DraftRemote::Imap { folder: r.get(0)?, epoch: r.get(1)?, uid })
            } else if r.get::<_, String>(4)? == "gmail" {
                Ok(DraftRemote::Gmail { id: r.get(3)? })
            } else {
                Ok(DraftRemote::Graph { id: r.get(3)?, etag: r.get::<_,Option<String>>(5)?.unwrap_or_default() })
            }
        },
    ).optional().map_err(|e| e.to_string())?;
    version.as_ref().map(encode).transpose()
}

fn remove_row(conn: &Connection, id: &str) -> Result<(), String> {
    if let Some(thread) = conn
        .query_row(
            "DELETE FROM messages WHERE id=?1 AND is_draft=1 RETURNING thread_id",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    {
        recompute_thread_aggregates(conn, &thread, &[])?;
    }
    Ok(())
}

pub(super) fn matches_saved(
    conn: &Connection,
    account: &str,
    id: &str,
    payload: &str,
) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM draft_payloads d JOIN messages m ON m.id=d.message_id
         WHERE m.id=?1 AND m.account_id=?2 AND m.is_draft=1 AND m.is_trash=0 AND m.is_spam=0
           AND d.state='draft' AND d.request=?3)",
        params![id, account, payload],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

pub(super) fn edit_source(
    conn: &Connection,
    id: &str,
) -> Result<Option<(String, String, String)>, String> {
    let edit = conn
        .query_row(
            "SELECT e.source_id,m.account_id,e.remote FROM draft_edits e JOIN messages m ON m.id=e.source_id WHERE e.edit_id=?1",
            [id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((source, owner, version)) = edit {
        if identity(conn, &owner, &source)?.as_ref() == Some(&version) {
            check_source(conn, &owner, &source, &version)?;
            return Ok(Some((source, owner, version)));
        }
    }
    Ok(None)
}

pub(super) fn resume_edited(
    conn: &Connection,
    account: &str,
    id: &str,
    already_saved: bool,
) -> Result<(), String> {
    // The editor may already have saved the new content locally. In that
    // case, compare its revision to the failed attempt before releasing it.
    let changed = conn
        .execute(
            "UPDATE draft_uploads SET attempt=NULL,appended=0 WHERE account_id=?1 AND message_id=?2
         AND (?3=0 OR attempt IS NOT revision) AND EXISTS(SELECT 1 FROM draft_sync_state
             WHERE account_id=?1 AND kind='upload' AND target=?2 AND review_id IS NOT NULL)",
            params![account, id, already_saved],
        )
        .map_err(|e| e.to_string())?;
    if changed > 0 {
        conn.execute(
            "DELETE FROM draft_sync_state WHERE account_id=?1 AND kind='upload' AND target=?2",
            params![account, id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Detach before upsert so a server deletion cannot cascade into an unsaved edit.
pub(super) fn queue(conn: &Connection, account: &str, id: &str) -> Result<(), String> {
    let (owner, mut previous, original) = if let Some((source, owner, version)) = edit_source(conn, id)? {
        // In the trash it is a letter of its own, not an older part of this conversation.
        conn.execute(
            "DELETE FROM message_references WHERE account_id=?1
             AND reference_id=(SELECT trim(rfc_message_id,'<>') FROM messages WHERE id=?2)",
            params![owner, source],
        )
        .map_err(|e| e.to_string())?;
        remove_row(conn, &source)?;
        (owner, Some(version), true)
    } else {
        let owner = conn
            .query_row(
                "SELECT account_id FROM messages WHERE id=?1 AND is_draft=1",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or_else(|| account.into());
        let version = identity(conn, &owner, id)?;
        if let Some(version) = &version {
            check_source(conn, &owner, id, version)?;
        }
        (owner, version, false)
    };
    conn.execute("DELETE FROM draft_sync_state WHERE account_id=?1 AND kind='upload' AND target=?2 AND digest IS NULL AND review_id IS NULL",
        params![account,id]).map_err(|e|e.to_string())?;
    // A change of sender starts a fresh version chain. The previous UID or API
    // identifier is meaningful only under the original account's credentials.
    if owner != account {
        if let Some(remote) = previous.take() {
            discard_version(conn, &owner, &remote, original)?;
        }
    }
    conn.execute(
        "UPDATE messages SET remote_uid=NULL,uid_validity=NULL WHERE id=?1 AND account_id=?2 AND is_draft=1",
        params![id, owner],
    ).map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM graph_draft_versions WHERE message_id=?1", [id])
        .map_err(|e| e.to_string())?;
    conn.execute(
        &format!(
            "INSERT INTO draft_uploads(account_id,message_id,revision,previous,original)
        SELECT a.id,?2,?3,?4,?5 FROM accounts a WHERE a.id=?1 AND NOT {LOCAL_ONLY_ACCOUNT}
        ON CONFLICT(account_id,message_id) DO UPDATE SET revision=excluded.revision"
        ),
        params![account, id, Uuid::new_v4().to_string(), previous, original],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The next round takes this version off the server.
fn discard_version(conn: &Connection, account: &str, remote: &str, original: bool) -> Result<(), String> {
    conn.execute(
        "INSERT OR IGNORE INTO draft_cleanup(account_id,remote,original) VALUES (?1,?2,?3)",
        params![account, remote, original],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn graph_version(conn: &Connection, id: &str, etag: &str) -> Result<(), String> {
    conn.execute(
        "INSERT OR REPLACE INTO graph_draft_versions VALUES (?1,?2)",
        params![id, etag],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// A queued send detaches its previous identity so that removing the remote
// row cannot cascade into the outbox. Match that exact version on re-pull.
fn reserved_version(
    conn: &Connection,
    account: &str,
    version: &str,
    rfc_id: &str,
) -> Result<Option<String>, String> {
    conn.query_row("SELECT COALESCE(m.thread_id,'') FROM draft_uploads u
         LEFT JOIN messages m ON m.id=u.message_id AND m.account_id=u.account_id
         LEFT JOIN draft_payloads d ON d.message_id=m.id
         WHERE u.account_id=?1 AND (u.previous=?2 OR (d.state IN ('queued','sending','uncertain')
             AND ?3='<draft-'||u.attempt||'@waftmail.local>'))
         UNION ALL SELECT '' FROM draft_cleanup c WHERE c.account_id=?1 AND c.remote=?2
             AND NOT EXISTS(SELECT 1 FROM draft_sync_state s WHERE s.account_id=?1 AND s.kind='cleanup'
                 AND s.target=?2 AND s.review_id IS NOT NULL) LIMIT 1",
        params![account,version,rfc_id],|r|r.get(0)).optional().map_err(|e|e.to_string())
}

// Also cover copies that an older build already imported, including an
// editor opened before a send was queued in a different window.
fn check_source(
    conn: &Connection,
    account: &str,
    source: &str,
    version: &str,
) -> Result<(), String> {
    let rfc_id: String = conn
        .query_row(
            "SELECT rfc_message_id FROM messages WHERE id=?1",
            [source],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if reserved_version(conn, account, version, &rfc_id)?.is_some() {
        return Err("邮件已进入发送流程，请先查看发送状态".into());
    }
    Ok(())
}

/// Preserve staged files and compose state on an echo. A new Outlook ETag
/// supersedes the stored compose payload. An editor still holding the old local
/// ID can then save a separate version without overwriting the web edit.
pub(super) fn echo_thread(
    conn: &Connection,
    input: &UpsertMessageInput,
    etag: Option<&str>,
) -> Result<Option<String>, String> {
    if !input.is_trash && !input.is_spam {
        let folder = conn.query_row("SELECT f.remote_name,a.provider FROM folders f JOIN accounts a ON a.id=f.account_id
            WHERE f.account_id=?1 AND f.id=?2 AND f.role='drafts'",params![input.account_id,input.folder_id],
            |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().map_err(|e|e.to_string())?;
        if let Some((folder, provider)) = folder {
            let remote = match (input.remote_uid, input.uid_validity, &input.provider_msg_id) {
                (Some(uid), Some(epoch), _)
                    if (1..=i64::from(u32::MAX)).contains(&uid) && epoch > 0 =>
                {
                    Some(DraftRemote::Imap {
                        folder,
                        epoch,
                        uid: uid as u32,
                    })
                }
                (None, _, Some(id)) if provider == "gmail" => {
                    Some(DraftRemote::Gmail { id: id.clone() })
                }
                (None, _, Some(id)) if provider == "outlook" => Some(DraftRemote::Graph {
                    id: id.clone(),
                    etag: etag.unwrap_or_default().into(),
                }),
                _ => None,
            };
            if let Some(remote) = remote {
                let reserved = reserved_version(
                    conn,
                    &input.account_id,
                    &encode(&remote)?,
                    &input.rfc_message_id,
                )?;
                if reserved.is_some() {
                    return Ok(reserved);
                }
            }
        }
    }
    let local = conn.query_row(
        "SELECT m.id, v.etag, m.folder_id, m.thread_id FROM messages m JOIN draft_payloads d ON d.message_id=m.id
         LEFT JOIN graph_draft_versions v ON v.message_id=m.id
         WHERE m.account_id=?1 AND m.is_draft=1 AND (
            (?2 IS NOT NULL AND m.remote_uid=?2 AND m.uid_validity=?3 AND m.folder_id=?4)
            OR (?2 IS NULL AND m.provider_msg_id=?5 AND m.provider_msg_id<>m.id))",
        params![input.account_id,input.remote_uid,input.uid_validity,input.folder_id,input.provider_msg_id],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))
    ).optional().map_err(|e|e.to_string())?;
    let Some((id, previous, folder, thread)) = local else {
        return Ok(None);
    };
    if previous.as_deref() == etag && folder == input.folder_id && !input.is_trash && !input.is_spam
    {
        return Ok(Some(thread));
    }
    if previous.is_some() && previous.as_deref() != etag && folder == input.folder_id {
        remove_row(conn, &id)?;
    }
    Ok(None)
}

pub(super) const UPLOAD_ISSUE: &str =
    "草稿同步已暂停。请核对网页端草稿，修改并保存本机草稿后可重新同步。";
pub(super) const CLEANUP_ISSUE: &str = "旧草稿未能安全清理，请在网页邮箱核对。";

impl Database {
    pub(crate) fn check_immediate_draft(&self, request: &ComposeRequest) -> Result<(), String> {
        let Some(id) = request.draft_id.as_deref() else {
            return Ok(());
        };
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let locked: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM draft_payloads WHERE message_id=?1 AND state IN ('queued','sending','uncertain'))",
            [id], |r|r.get(0),
        ).map_err(|e|e.to_string())?;
        if locked {
            return Err("邮件已进入发送流程，请先查看发送状态".into());
        }
        edit_source(&conn, id)?;
        if let Some(version) = identity(&conn, &request.account_id, id)? {
            check_source(&conn, &request.account_id, id, &version)?;
        }
        Ok(())
    }

    pub(crate) fn begin_draft_write(&self, job: &DraftJob, digest: &[u8]) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let changed=conn.execute("INSERT INTO draft_sync_state(account_id,kind,target,digest)
            SELECT account_id,'upload',message_id,?4 FROM draft_uploads WHERE account_id=?1 AND message_id=?2 AND attempt=?3 AND revision=?3
            ON CONFLICT(account_id,kind,target) DO UPDATE SET digest=excluded.digest",
            params![job.account,job.id,job.token,digest]).map_err(|e|e.to_string())?;
        if changed == 0 {
            return Err("草稿已变更，请刷新后重试".into());
        }
        Ok(())
    }

    pub(crate) fn draft_failure(
        &self,
        account: &str,
        id: &str,
        remote: Option<&DraftRemote>,
        failure: DraftFailure,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let (kind, target) = match remote {
            Some(remote) => ("cleanup", encode(remote)?),
            None => ("upload", id.to_owned()),
        };
        let now = Utc::now().timestamp_millis();
        let conflict = failure == DraftFailure::Conflict;
        // The next round tries at once, later ones leave the server more and more rest. Each
        // try can carry all attachments again, so even broken connections end it some day.
        tx.execute("INSERT INTO draft_sync_state(account_id,kind,target,failures,refused,review_id)
            VALUES(?1,?2,?3,1,?7,CASE WHEN ?4 THEN ?5 END)
            ON CONFLICT(account_id,kind,target) DO UPDATE SET failures=failures+1,refused=refused+excluded.refused,
            retry_at=?6+CASE failures WHEN 0 THEN 0 WHEN 1 THEN 60000 WHEN 2 THEN 300000 ELSE 1800000 END,
            review_id=CASE WHEN ?4 OR refused+excluded.refused>=3 OR failures>=7 THEN ?5 END",
            params![account,kind,target,conflict,Uuid::new_v4().to_string(),now,failure == DraftFailure::Refused])
            .map_err(|e|e.to_string())?;
        // A newer edit may have arrived while the previous upload was in flight.
        // Never retry an unverified write from an autosave timer.
        if remote.is_none() {
            let released=tx.execute("UPDATE draft_uploads SET attempt=NULL,appended=0 WHERE account_id=?1 AND message_id=?2
                AND attempt<>revision AND NOT EXISTS(SELECT 1 FROM draft_quiet WHERE message_id=?2)
                AND EXISTS(SELECT 1 FROM draft_sync_state WHERE account_id=?1 AND kind='upload'
                    AND target=?2 AND (review_id IS NOT NULL OR digest IS NULL AND draft_uploads.appended=0))",
                params![account,id]).map_err(|e|e.to_string())?;
            if released > 0 {
                tx.execute("DELETE FROM draft_sync_state WHERE account_id=?1 AND kind='upload' AND target=?2",params![account,id]).map_err(|e|e.to_string())?;
            } else if !conflict {
                // MIME validation failed before the durable write marker. A corrected
                // address must not trigger recovery of a non-existent upload.
                tx.execute("UPDATE draft_uploads SET attempt=NULL WHERE account_id=?1 AND message_id=?2 AND appended=0
                    AND EXISTS(SELECT 1 FROM draft_sync_state WHERE account_id=?1 AND kind='upload' AND target=?2 AND digest IS NULL)",
                    params![account,id]).map_err(|e|e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// Immediate delivery bypasses the scheduled outbox. A concurrent edit
    /// belongs to the next message and must survive this acknowledgement.
    pub(crate) fn finish_immediate_draft(&self, request: &ComposeRequest) -> Result<bool, String> {
        let Some(id) = request.draft_id.as_deref() else {
            return Ok(false);
        };
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let payload = serde_json::to_string(request).map_err(|e| e.to_string())?;
        let same = matches_saved(&tx, &request.account_id, id, &payload)?
            || edit_source(&tx, id)?.is_some_and(|(_, owner, _)| owner == request.account_id);
        if same {
            tx.execute("DELETE FROM draft_quiet WHERE message_id=?1", [id])
                .map_err(|e| e.to_string())?;
            resume_edited(&tx, &request.account_id, id, false)?;
            queue(&tx, &request.account_id, id)?;
            remove_row(&tx, id)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(same)
    }

    pub(crate) fn draft_edit_info(
        &self,
        account: &str,
        source: &str,
    ) -> Result<(String, Option<String>, Option<String>), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let (reply, references) = conn.query_row(
            "SELECT NULLIF(in_reply_to,''),NULLIF(references_header,'') FROM messages WHERE id=?1 AND account_id=?2 AND is_draft=1",
            params![source,account], |r| Ok((r.get(0)?,r.get(1)?)),
        ).map_err(|e|e.to_string())?;
        let mut id = format!("draft:{}", Uuid::new_v4());
        if let Some(remote) = identity(&conn, account, source)? {
            check_source(&conn, account, source, &remote)?;
            if let Some(existing) = conn
                .query_row(
                    "SELECT edit_id FROM draft_edits WHERE source_id=?1 AND remote=?2",
                    params![source, remote],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
            {
                return Ok((existing, reply, references));
            }
            conn.execute(
                "INSERT INTO draft_edits VALUES (?1,?2,?3)",
                params![id, source, remote],
            )
            .map_err(|e| e.to_string())?;
        } else if source.contains(":draft:") {
            id = source.into();
        }
        Ok((id, reply, references))
    }

    pub(crate) fn release_autosave(&self, id: &str, token: Uuid) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM draft_quiet WHERE message_id=?1 AND token=?2",
            params![id, token.to_string()],
        )
        .map(|removed| removed > 0)
        .map_err(|e| e.to_string())
    }

    pub(crate) fn draft_upload_ids(&self, account: &str) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        // Include local drafts saved by releases predating the upload queue.
        conn.execute(&format!("INSERT OR IGNORE INTO draft_uploads(account_id,message_id,revision)
            SELECT a.id,m.id,lower(hex(randomblob(16))) FROM accounts a JOIN draft_payloads d JOIN messages m ON m.id=d.message_id AND m.account_id=a.id
            WHERE a.id=?1 AND NOT {LOCAL_ONLY_ACCOUNT} AND d.state='draft' AND m.is_draft=1
            AND m.is_trash=0 AND m.is_spam=0 AND m.remote_uid IS NULL AND (m.provider_msg_id=m.id OR m.provider_msg_id IS NULL)
            AND (m.id LIKE 'draft:%' OR instr(m.id,m.account_id||':draft:')=1)"),[account]).map_err(|e|e.to_string())?;
        // Nothing was ever uploaded for a new message sent before autosave.
        conn.execute("DELETE FROM draft_uploads WHERE account_id=?1 AND previous IS NULL AND attempt IS NULL
            AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.id=draft_uploads.message_id AND m.account_id=?1
                AND m.is_trash=0)", [account]).map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT u.message_id {DUE} AND s.review_id IS NULL AND COALESCE(s.retry_at,0)<=?2
                ORDER BY COALESCE(s.failures,0),u.rowid"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![account, Utc::now().timestamp_millis()], |r| {
                r.get(0)
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }

    pub(crate) fn claim_draft(&self, account: &str, id: &str) -> Result<Option<DraftJob>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let row = tx
            .query_row(
                &format!(
                    "SELECT u.revision,u.attempt,u.previous,u.appended,
                CASE WHEN m.is_trash=0 THEN d.request END,s.digest,COALESCE(s.failures,0),u.original
                {DUE} AND u.message_id=?2 AND s.review_id IS NULL"
                ),
                params![account, id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, bool>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<Vec<u8>>>(5)?,
                        r.get::<_, i64>(6)?,
                        r.get::<_, bool>(7)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((revision, attempt, previous, appended, request, digest, failures, original)) = row else {
            return Ok(None);
        };
        let retry = attempt.is_some();
        let token = attempt.unwrap_or_else(|| revision.clone());
        let request = request
            .filter(|_| token == revision)
            .map(|v| serde_json::from_str(&v))
            .transpose()
            .map_err(|e| e.to_string())?;
        let previous = previous
            .map(|v| serde_json::from_str(&v))
            .transpose()
            .map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE draft_uploads SET attempt=?3 WHERE account_id=?1 AND message_id=?2",
            params![account, id, token],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Some(DraftJob {
            account: account.into(),
            id: id.into(),
            token,
            retry,
            appended,
            failures,
            digest,
            request,
            previous,
            original,
        }))
    }

    pub(crate) fn confirm_imap_append(&self, job: &DraftJob) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE draft_uploads SET appended=1 WHERE account_id=?1 AND message_id=?2 AND attempt=?3",
            params![job.account, job.id, job.token],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// A late acknowledgement must only advance the base version of a newer edit.
    pub(crate) fn accept_draft(
        &self,
        job: &DraftJob,
        new: Option<&DraftRemote>,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let (current, active) = tx
            .query_row(
                "SELECT revision=?3,EXISTS(
            SELECT 1 FROM messages m JOIN draft_payloads d ON d.message_id=m.id
            WHERE m.account_id=?1 AND m.id=?2 AND m.is_trash=0)
            FROM draft_uploads WHERE account_id=?1 AND message_id=?2 AND attempt=?3",
                params![job.account, job.id, job.token],
                |r| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?)),
            )
            .map_err(|e| e.to_string())?;
        if (new.is_some() || (current && !active)) && job.previous.as_ref() != new {
            if let Some(old) = &job.previous {
                discard_version(&tx, &job.account, &encode(old)?, job.original)?;
            }
        }
        if !current || (active && new.is_none()) {
            tx.execute(
                "DELETE FROM draft_sync_state WHERE account_id=?1 AND kind='upload' AND target=?2",
                params![job.account, job.id],
            )
            .map_err(|e| e.to_string())?;
            let previous = new.or(job.previous.as_ref()).map(encode).transpose()?;
            tx.execute(
                "UPDATE draft_uploads SET previous=?3,original=?4,attempt=NULL,appended=0 WHERE account_id=?1 AND message_id=?2",
                params![job.account, job.id, previous, job.original && new.is_none()],
            ).map_err(|e| e.to_string())?;
        } else {
            if let Some(remote) = new {
                if active {
                    bind(&tx, job, remote)?;
                } else {
                    discard_version(&tx, &job.account, &encode(remote)?, false)?;
                }
            }
            tx.execute(
                "DELETE FROM draft_uploads WHERE account_id=?1 AND message_id=?2",
                params![job.account, job.id],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub(crate) fn draft_cleanup(&self, account: &str) -> Result<Vec<OldDraft>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT c.remote,c.original FROM draft_cleanup c LEFT JOIN draft_sync_state s
                ON s.account_id=c.account_id AND s.kind='cleanup' AND s.target=c.remote
                WHERE c.account_id=?1 AND s.review_id IS NULL AND COALESCE(s.retry_at,0)<=?2
                ORDER BY COALESCE(s.failures,0),c.rowid",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![account, Utc::now().timestamp_millis()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let mut due = Vec::new();
        for row in rows {
            let (remote, original) = row.map_err(|e| e.to_string())?;
            match serde_json::from_str(&remote) {
                Ok(remote) => due.push(OldDraft { remote, original }),
                Err(_) => {
                    conn.execute(
                        "INSERT OR IGNORE INTO draft_sync_state(account_id,kind,target,review_id)
                        VALUES(?1,'cleanup',?2,?3)",
                        params![account, remote, Uuid::new_v4().to_string()],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(due)
    }

    /// A second copy of a version Waft uploaded, after a lost answer.
    pub(crate) fn discard_draft_copy(&self, account: &str, remote: &DraftRemote) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        discard_version(&conn, account, &encode(remote)?, false)
    }

    /// The server offers no folder that is clearly the one for drafts. They live on this
    /// computer then, and nothing waits for the server.
    pub(crate) fn keep_drafts_here(&self, account: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM draft_uploads WHERE account_id=?1 AND previous IS NULL AND attempt IS NULL",
            [account],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Only server drafts: locally composed copies have their own upload and conflict handling.
    pub(crate) fn imap_draft_headers(
        &self, folder: &str, epoch: i64,
    ) -> Result<HashMap<u32, (String, String, i64)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare(
            "SELECT remote_uid, trim(rfc_message_id,'<>'), subject, date FROM messages m
             WHERE folder_id=?1 AND uid_validity=?2 AND remote_uid IS NOT NULL
             AND is_draft=1 AND is_trash=0 AND is_spam=0
             AND NOT EXISTS (SELECT 1 FROM draft_payloads WHERE message_id=m.id)",
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![folder, epoch], |r| {
            Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))
        }).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())
    }

    /// Messages in a folder for drafts that a round must leave alone: their text is here, in a
    /// letter that waits to go out or to be stored again, or they are about to be removed.
    pub(crate) fn held_drafts(&self, account: &str, folder: &str, epoch: i64) -> Result<std::collections::HashSet<u32>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT previous FROM draft_uploads WHERE account_id=?1 AND previous IS NOT NULL
                 UNION ALL SELECT c.remote FROM draft_cleanup c WHERE c.account_id=?1
                     AND NOT EXISTS(SELECT 1 FROM draft_sync_state s WHERE s.account_id=?1 AND s.kind='cleanup'
                         AND s.target=c.remote AND s.review_id IS NOT NULL)",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([account], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        let mut held = std::collections::HashSet::new();
        for row in rows {
            if let Ok(DraftRemote::Imap { folder: name, epoch: of, uid }) =
                serde_json::from_str(&row.map_err(|e| e.to_string())?)
            {
                if name == folder && of == epoch {
                    held.insert(uid);
                }
            }
        }
        Ok(held)
    }

    pub(crate) fn cleaned_draft(&self, account: &str, remote: &DraftRemote) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM draft_cleanup WHERE account_id=?1 AND remote=?2",
            params![account, encode(remote)?],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn bind(tx: &Connection, job: &DraftJob, remote: &DraftRemote) -> Result<(), String> {
    let mut folder_id = format!("{}:drafts", job.account);
    let mut uid = None;
    let mut epoch = None;
    let provider = match remote {
        DraftRemote::Imap {
            folder,
            epoch: validity,
            uid: number,
        } => {
            folder_id=tx.query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_name=?2 AND role='drafts'",params![job.account,folder],|r|r.get(0)).map_err(|e|e.to_string())?;
            uid = Some(*number);
            epoch = Some(*validity);
            format!("{folder_id}:{validity}:{number}")
        }
        DraftRemote::Gmail { id } => id.clone(),
        DraftRemote::Graph { id, etag } => {
            graph_version(tx, &job.id, etag)?;
            id.clone()
        }
    };
    // A pull following a lost acknowledgement may already have inserted the echo.
    // Never replace a different cached Graph version, even when the web client
    // kept both the immutable ID and Message-ID.
    let echo=tx.query_row("SELECT id FROM messages WHERE account_id=?1 AND id<>?2 AND is_draft=1
        AND ((?3 IS NOT NULL AND remote_uid=?3 AND uid_validity=?4 AND folder_id=?5) OR (?3 IS NULL AND provider_msg_id=?6))",
        params![job.account,job.id,uid,epoch,folder_id,provider],|r|r.get::<_,String>(0)).optional().map_err(|e|e.to_string())?;
    if let Some(echo) = echo {
        if identity(tx, &job.account, &echo)? != Some(encode(remote)?) {
            return Err("草稿已变更，请刷新后重试".into());
        }
        remove_row(tx, &echo)?;
    }
    tx.execute("UPDATE messages SET folder_id=?3,remote_uid=?4,uid_validity=?5,provider_msg_id=?6,rfc_message_id=?7 WHERE account_id=?1 AND id=?2",
        params![job.account,job.id,folder_id,uid,epoch,provider,format!("<draft-{}@waftmail.local>",job.token)]).map_err(|e|e.to_string())?;
    Ok(())
}
