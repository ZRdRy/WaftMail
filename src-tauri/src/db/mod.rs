pub mod schema;
mod account_order;
mod account_sync;
mod contacts;
mod drafts;
pub(crate) use drafts::{DraftFailure, DraftJob, DraftRemote, OldDraft};
pub(crate) use contacts::ContactImportSummary;
mod folders;
mod mailbox_returns;
mod move_undo;
mod spam;
pub(crate) use folders::FolderTarget;
pub(crate) mod todos;
pub mod seed;
pub mod triage;
pub(crate) mod storage;
mod search_snippet;
mod agent;

use crate::credentials::{load_ai_api_key, load_translation_api_key, local_ai};
use crate::models::{
    Account, AiConfig, AppSettings, AttachmentInfo, AuthMethod, ComposeRequest,
    Folder, FolderReadResult, MessageBody, MessageDetail, Participant, PendingOp, ProviderKind, SearchRequest, SearchResultItem,
    SecurityAnalysis, SendOutcome, SendResponse, ServerConfig, ThreadCursor, ThreadDetail,
    ThreadMutationRequest, ThreadSummary, TranslationConfig,
};
use crate::privacy::{build_fts_query, extract_otp_code, tokenize_for_fts};
use crate::providers::presets::capabilities_for;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Exact identity captured before confirmation. A later sync can move or replace a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashItem {
    pub(crate) account: String,
    thread: String,
    id: String,
    pub(crate) local: bool,
    pub(crate) folder: Option<String>,
    pub(crate) uid: Option<i64>,
    pub(crate) validity: Option<i64>,
    pub(crate) provider_id: Option<String>,
    date: i64,
}

impl TrashItem {
    pub fn is_local(&self) -> bool {
        self.local
    }
}

pub const SPAM_UNDO_MS: i64 = 8000;

/// Resolved in the same transaction as the move. System folders use their
/// role for translation, user folders use their account-specific ID.
#[derive(Default, Debug, Serialize)]
pub struct RestoreReport {
    pub restored: BTreeSet<String>,
    pub fallback: BTreeSet<String>,
}

impl RestoreReport {
    fn record(&mut self, role: &str, folder: Option<&str>, fallback: bool) {
        let key = if role == "label" { folder.unwrap_or(role) } else { role };
        let destinations = if fallback { &mut self.fallback } else { &mut self.restored };
        destinations.insert(key.to_owned());
    }
}
pub(crate) const MOVE_UNDO_MS: i64 = 8000;
const LOCAL_ONLY_ACCOUNT: &str = "(a.provider = 'demo' OR CASE WHEN json_valid(a.server_config_json)
    THEN json_type(a.server_config_json, '$.pop3') IS 'object' ELSE 0 END)";
pub(crate) const SAVE_SENT_COPY: &str = "saveSentCopy";
pub(crate) const GMAIL_IMAP_PREFIX: &str = "gmail-imap:";
// A Gmail message can have a UID in several folders. Keep each copy for IMAP operations
// and show one stable representative in a conversation or search.
const DISPLAY_GMAIL_COPY: &str = "(NOT COALESCE(m.provider_msg_id GLOB 'gmail-imap:*',0)
    OR NOT EXISTS (
        SELECT 1 FROM messages copy
        WHERE copy.account_id=m.account_id AND copy.provider_msg_id=m.provider_msg_id
          AND copy.thread_id=m.thread_id AND copy.is_spam=m.is_spam AND copy.is_trash=m.is_trash
          AND (copy.in_inbox,copy.is_sent,-copy.rowid) > (m.in_inbox,m.is_sent,-m.rowid)
    ))";

#[derive(Debug, Clone)]
pub struct UpsertMessageInput {
    pub id: String,
    pub account_id: String,
    pub folder_id: String,
    pub remote_uid: Option<i64>,
    pub uid_validity: Option<i64>,
    pub provider_msg_id: Option<String>,
    pub provider_thread_id: Option<String>,
    pub rfc_message_id: String,
    pub in_reply_to: String,
    pub references_header: String,
    pub subject: String,
    pub snippet: String,
    pub from: Participant,
    pub reply_to: Vec<Participant>,
    pub to: Vec<Participant>,
    pub cc: Vec<Participant>,
    pub bcc: Vec<Participant>,
    pub date: i64,
    pub is_unread: bool,
    pub is_starred: bool,
    pub is_answered: bool,
    pub is_draft: bool,
    pub is_sent: bool,
    pub is_trash: bool,
    pub is_spam: bool,
    pub in_inbox: bool,
    pub html_body: String,
    pub text_body: String,
    pub list_unsubscribe: Option<String>,
    pub list_unsubscribe_post: Option<String>,
    pub labels: Vec<String>,
    pub attachments: Vec<AttachmentInfo>,
    pub local_state: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MutationOpPayload {
    pub thread_id: String,
    pub action: String,
    pub target_folder_id: Option<String>,
    pub snooze_until: Option<i64>,
    #[serde(default)]
    pub uid_validities: HashMap<String, i64>,
    pub remote_uids: Vec<(String, i64)>, // (folder_remote_name, uid)
    pub provider_msg_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    /// Message-IDs for spam and return operations. An IMAP server
    /// gives mail a new number when it moves; until the next sync has read it in the Trash or
    /// the archive, this is how it is found there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rfc_message_ids: Vec<String>,
    /// Target mailbox, UIDVALIDITY and UIDNEXT before an IMAP move. A
    /// subsequent pull advances the checkpoint, even for a failed write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_boundary: Option<(String, i64, i64)>,
    /// Index in remote_uids -> (new UID, UIDVALIDITY). A folder has one
    /// shared version, so switch all siblings together after a round trip.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub rebound_uids: HashMap<usize, (i64, i64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_snooze: Option<i64>,
    /// Return history consumed by an explicit filing, indexed by remote_uids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filing_history: Option<serde_json::Value>,
}

// Share the eligibility check between the settings list and the atomic retry.
// A folder lookup failed before MOVE. Never replay an uncertain write or
// override a newer location choice, even if the settings page is stale.
const RETRYABLE_REVIEW: &str = "
    json_extract(p.payload_json,'$.action')='saveSentCopy'
    OR (
        ((json_extract(p.payload_json,'$.action') IN ('read','unread','star','unstar','answered') AND instr(p.last_error,?1)=1)
         OR (json_extract(p.payload_json,'$.action')='archive' AND p.last_error IN (?2,?3)
             AND NOT EXISTS (SELECT 1 FROM pending_ops n WHERE n.account_id=p.account_id
                 AND n.slot_key=p.slot_key AND n.seq>p.seq AND n.state!='settled'
                 AND json_extract(n.payload_json,'$.action') IN ('move','archive','unarchive','spam','notSpam','trash','restore'))
             AND json_array_length(p.payload_json,'$.remote_uids')>0))
        AND NOT EXISTS (SELECT 1 FROM json_each(p.payload_json,'$.remote_uids') r WHERE NOT EXISTS (
            SELECT 1 FROM folders f JOIN messages m ON m.folder_id=f.id
            JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=f.remote_name AND v.value=m.uid_validity
            WHERE f.account_id=p.account_id AND f.remote_name=json_extract(r.value,'$[0]')
              AND m.remote_uid=json_extract(r.value,'$[1]') AND m.thread_id=json_extract(p.payload_json,'$.thread_id')
              AND NOT EXISTS(SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id AND h.ambiguous=1)
        )))";

// QQ can hide all custom folders from IMAP, including its Archive folder.
// Local default folders exist even before a sync and have no UIDVALIDITY.
fn qq_system_folders_only(conn: &Connection, account: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND provider='qq')
            AND EXISTS(SELECT 1 FROM folders WHERE account_id=?1 AND is_present=1
                       AND role='inbox' AND uid_validity>0)
            AND NOT EXISTS(SELECT 1 FROM folders WHERE account_id=?1 AND is_present=1
                           AND role IN ('archive','label') AND uid_validity>0)",
        [account], |r| r.get(0),
    )
}

fn review_reason(conn: &Connection, account: &str, reason: String, retryable: bool) -> rusqlite::Result<String> {
    use crate::mail::imap::{ARCHIVE_CREATE_FAILED, ARCHIVE_UNCONFIRMED, QQ_ARCHIVE_HINT};
    Ok(match reason.as_str() {
        ARCHIVE_CREATE_FAILED | ARCHIVE_UNCONFIRMED if retryable && qq_system_folders_only(conn, account)? => QQ_ARCHIVE_HINT.into(),
        ARCHIVE_CREATE_FAILED | ARCHIVE_UNCONFIRMED if retryable => ARCHIVE_UNCONFIRMED.into(),
        ARCHIVE_CREATE_FAILED | ARCHIVE_UNCONFIRMED => "此前归档时未能确认文件夹。请核对服务器上的邮件位置。".into(),
        _ => reason,
    })
}

/// What discarding drafts did, with what is needed to take it back.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardedDrafts {
    /// Drafts written in Waft, now deleted. Saving one again brings it back as it was.
    pub requests: Vec<ComposeRequest>,
    /// Drafts kept on the mail server, moved to its Trash on their own.
    pub trashed_messages: Vec<String>,
    /// Conversations that held nothing but drafts, moved to the Trash whole.
    pub trashed_threads: Vec<String>,
    #[serde(skip)]
    pub ops: Vec<PendingOp>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncDataChange {
    pub account_id: String,
    pub account_changed: bool,
    pub folders_changed: bool,
    // None invalidates an entire account when too many threads changed to send individually.
    pub thread_ids: Option<BTreeSet<String>>,
}

impl SyncDataChange {
    fn new(account_id: String) -> Self {
        Self {
            account_id,
            account_changed: false,
            folders_changed: false,
            thread_ids: Some(BTreeSet::new()),
        }
    }
}

pub(crate) const ACCOUNTS: &str = r#"
                SELECT a.id, a.email, a.display_name, a.provider, a.auth_method, a.color,
                       a.signature, a.server_config_json, a.needs_reauth, a.last_synced_at,
                       a.created_at,
                       (SELECT COUNT(*) FROM threads t
                        WHERE t.account_id = a.id AND t.in_inbox = 1
                          AND t.is_trash = 0 AND t.is_spam = 0 AND t.is_unread = 1) AS unread_count
                FROM accounts a
                WHERE ?1 IS NULL OR a.id = ?1
                ORDER BY a.created_at ASC
                "#;

/// Only mail that arrived on or after `since_ms` is downloaded: the last `days` days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncWindow {
    pub days: u32,
    pub since_ms: i64,
}

impl SyncWindow {
    pub fn new(days: u32, now_ms: i64) -> Option<Self> {
        (days > 0).then(|| Self {
            days,
            since_ms: now_ms.saturating_sub(i64::from(days) * 86_400_000),
        })
    }

    /// Whether mail with this arrival time is downloaded. Mail without a known arrival
    /// time is, so nothing is silently left out.
    pub fn includes(&self, arrived_ms: Option<i64>) -> bool {
        arrived_ms.is_none_or(|ms| ms >= self.since_ms)
    }
}


#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    // Only live undo buttons need snapshots. The delayed operations themselves survive restart.
    move_undos: Arc<Mutex<HashMap<String, move_undo::MoveUndo>>>,
    /// A second connection that only serves what the window asks for (lists, a thread,
    /// search). WAL lets it read while `conn` is busy storing mail, so scrolling and opening
    /// messages no longer queue behind a running sync. In-memory databases cannot be shared
    /// between connections, so there it is the same connection as `conn`.
    read: Arc<Mutex<Connection>>,
    /// A third connection for the short lookups behind opening a message: the thread, its
    /// body, the settings they are shown with, an attachment's location. Lists, sidebar
    /// counts and search stay on `read`, where one of them can take a while on a large
    /// mailbox; an open message no longer waits behind them, nor behind a sync on `conn`.
    quick: Arc<Mutex<Connection>>,
    // Only the clone used by one sync records its committed changes.
    sync_changes: Option<Arc<Mutex<SyncDataChange>>>,
    new_inbox: Option<Arc<NewInbox>>,
}

const INBOX_NOTIFICATION_CURSOR: &str = "inbox_notification_round";

struct NewInbox {
    since: Option<i64>,
    started_at: i64,
    pending: Mutex<PendingInbox>,
    /// New sign-in letters, for the notch. A letter with a code is not in `pending` unless
    /// the notch hands it back; a letter with a link is in both.
    sign_in: Mutex<Vec<crate::sign_in::SignInMail>>,
}

/// New inbox mail since the last notification: how much, and which letter it is about.
#[derive(Default)]
pub(crate) struct PendingInbox {
    pub count: usize,
    /// The newest letter that is not sign-in mail, by when the provider received it.
    ordinary: Option<(i64, String)>,
    /// The newest sign-in letter: its code or link never goes into a notification.
    sign_in: Option<(i64, String)>,
}

impl PendingInbox {
    fn add(&mut self, date: i64, id: String, sign_in: bool) {
        self.count += 1;
        let newest = if sign_in { &mut self.sign_in } else { &mut self.ordinary };
        if newest.as_ref().is_none_or(|(last, _)| date >= *last) {
            *newest = Some((date, id));
        }
    }
}

/// The letter a new-mail notification is about.
pub(crate) struct NewInboxLetter {
    /// The conversation a click opens.
    pub thread_id: String,
    pub account_name: String,
    pub account_email: String,
    /// Whether there are other mailboxes it could have come to.
    pub several_accounts: bool,
    pub from: Participant,
    pub subject: String,
    pub snippet: String,
    /// Whether it may be described: still unread in the inbox, and not sign-in mail.
    pub describable: bool,
}

/// Enough for any burst of sign-in mail. Codes beyond it are announced as ordinary mail.
const MAX_NEW_SIGN_IN_MAIL: usize = 8;

pub(crate) enum DraftWrite<'a> {
    Upsert,
    Autosave(Uuid),
    SentCopy,
    /// SMTP files its own Sent copy. Reconcile by Message-ID without queuing IMAP APPEND.
    ServerFiledSent,
    Create,
    Update(&'a str),
}

pub(crate) struct SentCopy {
    pub request: ComposeRequest,
    pub sender: Participant,
    pub rfc_message_id: String,
    pub date: i64,
}

pub(crate) fn sent_copy_uuid(message_id: &str) -> Option<Uuid> {
    Uuid::parse_str(message_id.strip_prefix('<')?.strip_suffix("@waftmail.local>")?).ok()
}

pub(crate) struct PreparedMessageWrite {
    input: UpsertMessageInput,
    submission: Option<Uuid>,
    otp_code: Option<String>,
    /// Set for a received inbox letter with a sign-in code or link.
    sign_in: Option<crate::sign_in::SignInMail>,
    to_json: String,
    cc_json: String,
    bcc_json: String,
    reply_to_json: String,
    truncated_body: String,
    fts_subject: String,
    fts_sender: String,
    fts_recipients: String,
    fts_snippet: String,
    fts_body: String,
}

impl PreparedMessageWrite {
    pub(crate) fn new(input: UpsertMessageInput) -> Result<Self, String> {
        let otp_code = if input.is_draft {
            None
        } else {
            extract_otp_code(&input.subject, &input.text_body)
        };
        let to_json = serde_json::to_string(&input.to).map_err(|e| e.to_string())?;
        let cc_json = serde_json::to_string(&input.cc).map_err(|e| e.to_string())?;
        let bcc_json = serde_json::to_string(&input.bcc).map_err(|e| e.to_string())?;
        let reply_to_json = serde_json::to_string(&input.reply_to).map_err(|e| e.to_string())?;
        let plain_for_search = if input.text_body.trim().is_empty() {
            strip_html_tags(&input.html_body)
        } else {
            input.text_body.clone()
        };
        let truncated_body: String = plain_for_search.chars().take(20_000).collect();
        let sender_str = format!("{} {}", input.from.name, input.from.email);
        let recipients_str = input
            .to
            .iter()
            .chain(input.cc.iter())
            .map(|p| format!("{} {}", p.name, p.email))
            .collect::<Vec<_>>()
            .join(" ");
        let fts_subject = tokenize_for_fts(&input.subject);
        let fts_sender = tokenize_for_fts(&sender_str);
        let fts_recipients = tokenize_for_fts(&recipients_str);
        let fts_snippet = tokenize_for_fts(&input.snippet);
        let fts_body = tokenize_for_fts(&truncated_body);
        let received = input.in_inbox
            && !(input.is_draft || input.is_sent || input.is_spam || input.is_trash);
        let sign_in = received
            .then(|| {
                crate::sign_in::sign_in_mail(
                    &input.id,
                    &input.account_id,
                    &input.from.name,
                    &input.from.email,
                    &input.subject,
                    &input.text_body,
                    &input.html_body,
                    &truncated_body,
                    otp_code.as_deref(),
                )
            })
            .flatten();
        Ok(Self {
            input,
            submission: None,
            otp_code,
            sign_in,
            to_json,
            cc_json,
            bcc_json,
            reply_to_json,
            truncated_body,
            fts_subject,
            fts_sender,
            fts_recipients,
            fts_snippet,
            fts_body,
        })
    }
}

impl Database {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        if let Some(parent) = path.as_ref().parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(&path).map_err(|e| e.to_string())?;
        Self::open_from_connection(path.as_ref(), conn)
    }

    // The native upgrade path validates the existing writer before any schema creation.
    // Reuse that exact connection so a missing file cannot turn into a fresh mailbox.
    pub(crate) fn open_from_connection(path: &Path, conn: Connection) -> Result<Self, String> {
        schema::init_schema(&conn).map_err(|e| e.to_string())?;
        let flags = rusqlite::OpenFlags::default() & !rusqlite::OpenFlags::SQLITE_OPEN_CREATE;
        let read = Connection::open_with_flags(path, flags).map_err(|e| e.to_string())?;
        read.execute_batch(
            "PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -32000;
             PRAGMA mmap_size = 268435456;
             PRAGMA query_only = ON;",
        )
        .map_err(|e| e.to_string())?;
        let quick = Connection::open_with_flags(path, flags).map_err(|e| e.to_string())?;
        quick
            .execute_batch(
                "PRAGMA busy_timeout = 5000;
                 PRAGMA temp_store = MEMORY;
                 PRAGMA cache_size = -8000;
                 PRAGMA mmap_size = 268435456;
                 PRAGMA query_only = ON;",
            )
            .map_err(|e| e.to_string())?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            move_undos: Default::default(),
            read: Arc::new(Mutex::new(read)),
            quick: Arc::new(Mutex::new(quick)),
            sync_changes: None,
            new_inbox: None,
        })
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        schema::init_schema(&conn).map_err(|e| e.to_string())?;
        let conn = Arc::new(Mutex::new(conn));
        Ok(Self {
            read: conn.clone(),
            quick: conn.clone(),
            conn,
            move_undos: Default::default(),
            sync_changes: None,
            new_inbox: None,
        })
    }

    /// Releases unused SQLite page cache and temporary scratch memory across all three
    /// connection pools back to the operating system after idle/background transitions.
    pub fn shrink_memory(&self) {
        for mutex in [&self.conn, &self.read, &self.quick] {
            if let Ok(conn) = mutex.lock() {
                let _ = conn.execute_batch("PRAGMA shrink_memory;");
            }
        }
    }

    pub(crate) fn track_sync_changes(&self, account_id: &str) -> Self {
        Self {
            sync_changes: Some(Arc::new(Mutex::new(SyncDataChange::new(account_id.into())))),
            ..self.clone()
        }
    }

    pub(crate) fn track_inbox_notifications(mut self, account_id: &str, last_synced_at: Option<i64>) -> Self {
        let since = self.get_sync_cursor(account_id, INBOX_NOTIFICATION_CURSOR).and_then(|saved| {
            match (saved, last_synced_at) {
                (Some(value), _) => Ok(value.parse().ok()),
                // Accounts upgraded from a version without an inbox checkpoint.
                (None, Some(time)) => Ok(Some(time.saturating_sub(60_000))),
                // An account can finish a folder list which did not include its inbox.
                // Remember that its first actual inbox import must still be silent.
                (None, None) => self.set_sync_cursor(account_id, INBOX_NOTIFICATION_CURSOR, "initial").map(|_| None),
            }
        });
        self.new_inbox = match since {
            Ok(since) => {
                // IMAP INTERNALDATE has one-second precision. Only first inserts count across the overlap.
                let started_at = Utc::now().timestamp_millis().saturating_sub(1_000);
                Some(Arc::new(NewInbox { since, started_at, pending: Mutex::default(), sign_in: Mutex::default() }))
            }
            Err(error) => {
                tracing::warn!(%error, "could not read inbox notification checkpoint");
                None
            }
        };
        self
    }

    pub(crate) fn finish_inbox_notifications(&self, account_id: &str) {
        if let Some(round) = &self.new_inbox {
            if let Err(error) = self.set_sync_cursor(account_id, INBOX_NOTIFICATION_CURSOR, &round.started_at.to_string()) {
                tracing::warn!(%error, "could not store inbox notification checkpoint");
            }
        }
    }

    pub(crate) fn take_new_inbox_count(&self) -> usize {
        self.take_new_inbox().count
    }

    pub(crate) fn take_new_inbox(&self) -> PendingInbox {
        self.new_inbox.as_ref().map_or_else(PendingInbox::default, |inbox| {
            std::mem::take(&mut *inbox.pending.lock().unwrap_or_else(|e| e.into_inner()))
        })
    }

    /// What a notification for `pending` is about: its newest letter, sign-in mail only when
    /// there is nothing else. None once that letter is gone.
    pub(crate) fn new_inbox_letter(&self, pending: &PendingInbox) -> Result<Option<NewInboxLetter>, String> {
        let Some((_, id)) = pending.ordinary.as_ref().or(pending.sign_in.as_ref()) else {
            return Ok(None);
        };
        let ordinary = pending.ordinary.is_some();
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT m.thread_id, a.display_name, a.email, (SELECT COUNT(*) FROM accounts) > 1,
                    m.from_name, m.from_email, m.subject, m.snippet,
                    m.in_inbox=1 AND m.is_unread=1 AND m.is_spam=0 AND m.is_trash=0 AND m.otp_code IS NULL
             FROM messages m JOIN accounts a ON a.id=m.account_id
             WHERE m.id=?1",
            [id],
            |row| {
                Ok(NewInboxLetter {
                    thread_id: row.get(0)?,
                    account_name: row.get(1)?,
                    account_email: row.get(2)?,
                    several_accounts: row.get(3)?,
                    from: Participant { name: row.get(4)?, email: row.get(5)? },
                    subject: row.get(6)?,
                    snippet: row.get(7)?,
                    describable: ordinary && row.get::<_, bool>(8)?,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    /// Sign-in letters that arrived since the last look, for the notch.
    pub(crate) fn take_new_sign_in_mail(&self) -> Vec<crate::sign_in::SignInMail> {
        self.new_inbox.as_ref().map_or_else(Vec::new, |inbox| {
            std::mem::take(&mut *inbox.sign_in.lock().unwrap_or_else(|e| e.into_inner()))
        })
    }

    /// A letter the notch did not show is announced like any other new mail.
    pub(crate) fn announce_as_new_mail(&self, letter: &crate::sign_in::SignInMail) {
        if let Some(inbox) = &self.new_inbox {
            let mut pending = inbox.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.add(letter.received_at, letter.message_id.clone(), true);
        }
    }

    /// `arrival`: when the letter came and its id, for a letter that counts as new inbox mail.
    fn record_new_inbox(&self, arrival: Option<(i64, String)>, sign_in: Option<crate::sign_in::SignInMail>) {
        if let (Some(inbox), Some((date, id))) = (&self.new_inbox, arrival) {
            if inbox.since.is_some_and(|since| date >= since) {
                let mut announced = true;
                let private = sign_in.is_some();
                if let Some(mut mail) = sign_in {
                    let mut waiting = inbox.sign_in.lock().unwrap_or_else(|e| e.into_inner());
                    if waiting.len() < MAX_NEW_SIGN_IN_MAIL {
                        // A code is announced by the notch alone.
                        announced = mail.code.is_none();
                        mail.received_at = date;
                        waiting.push(mail);
                    }
                }
                if announced {
                    inbox.pending.lock().unwrap_or_else(|e| e.into_inner()).add(date, id, private);
                }
            }
        }
    }

    pub(crate) fn take_sync_changes(&self) -> Option<SyncDataChange> {
        let mut changes = self.sync_changes.as_ref()?.lock().unwrap_or_else(|e| e.into_inner());
        if !changes.account_changed && !changes.folders_changed
            && changes.thread_ids.as_ref().is_some_and(BTreeSet::is_empty)
        {
            return None;
        }
        let next = SyncDataChange::new(changes.account_id.clone());
        Some(std::mem::replace(&mut *changes, next))
    }

    fn record_sync_change(&self, record: impl FnOnce(&mut SyncDataChange)) {
        if let Some(changes) = &self.sync_changes {
            record(&mut changes.lock().unwrap_or_else(|e| e.into_inner()));
        }
    }

    fn record_sync_threads<'a>(&self, threads: impl IntoIterator<Item = &'a String>) {
        self.record_sync_change(|changes| {
            if let Some(ids) = &mut changes.thread_ids {
                for id in threads {
                    ids.insert(id.clone());
                    if ids.len() > 256 {
                        changes.thread_ids = None;
                        break;
                    }
                }
            }
        });
    }

    pub fn seed_demo_if_empty(&self) -> Result<bool, String> {
        let count: i64 = {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            conn.query_row("SELECT COUNT(*) FROM accounts", [], |row| row.get(0))
                .map_err(|e| e.to_string())?
        };
        if count == 0 {
            seed::populate_demo(self)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn ensure_demo_phishing_sample(&self) -> Result<(), String> {
        let should_insert = {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            let has_demo_account: bool = conn
                .query_row(
                    "SELECT 1 FROM accounts WHERE id = 'demo-waftmail'",
                    [],
                    |_| Ok(true),
                )
                .optional()
                .map_err(|e| e.to_string())?
                .unwrap_or(false);
            let has_phishing_msg: bool = conn
                .query_row(
                    "SELECT 1 FROM messages WHERE id = 'demo-msg-phishing'",
                    [],
                    |_| Ok(true),
                )
                .optional()
                .map_err(|e| e.to_string())?
                .unwrap_or(false);
            // Samples never join a mailbox that already holds real mail.
            has_demo_account && !has_phishing_msg && !has_real_account(&conn)?
        };
        if should_insert {
            seed::insert_demo_phishing_message(self)?;
        }
        Ok(())
    }

    /// Whether the user has connected a mailbox of their own.
    pub fn has_real_account(&self) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        has_real_account(&conn)
    }

    #[cfg(any(not(target_os = "macos"), test))]
    pub(crate) fn has_unread_inbox(&self) -> Result<bool, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts a JOIN threads t ON t.account_id=a.id
             WHERE a.provider!='demo' AND t.in_inbox=1 AND t.is_unread=1
               AND t.is_trash=0 AND t.is_spam=0 AND t.snooze_until IS NULL)",
            [],
            |row| row.get(0),
        ).map_err(|err| err.to_string())
    }

    /// True the first time only: whether to show the bubble that points at the menu bar item.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn take_first_menu_bar_bubble(&self) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR IGNORE INTO kv_settings(key, value_json) VALUES('menu_bar_bubble_shown', 'true')",
            [],
        )
        .map(|inserted| inserted == 1)
        .map_err(|err| err.to_string())
    }

    /// Unread conversations in the inboxes of the user's own mailboxes (not the sample one),
    /// the same mail `has_unread_inbox` looks for.
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android", test))]
    pub(crate) fn unread_inbox_count(&self) -> Result<u64, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT COUNT(*) FROM accounts a JOIN threads t ON t.account_id=a.id
             WHERE a.provider!='demo' AND t.in_inbox=1 AND t.is_unread=1
               AND t.is_trash=0 AND t.is_spam=0 AND t.snooze_until IS NULL",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map(|count| count.max(0) as u64)
        .map_err(|err| err.to_string())
    }

    pub fn demo_account_ids(&self) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        demo_account_ids(&conn)
    }

    /// Deletes the sample mailbox with everything stored for it (folders, threads, messages,
    /// bodies, attachment records, drafts and outbox, queued operations, sync cursors, risk
    /// results, search entries, translations and the contacts only it introduced), but only
    /// once a real account exists. Real accounts and their mail are left as they are.
    /// Returns the ids of the removed sample accounts.
    pub fn remove_demo_data(&self) -> Result<Vec<String>, String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        if !has_real_account(&tx)? {
            return Ok(Vec::new());
        }
        let ids = demo_account_ids(&tx)?;
        let mut contacts = BTreeSet::new();
        for id in &ids {
            let mut stmt = tx
                .prepare(
                    "SELECT lower(from_email) FROM messages WHERE account_id=?1 AND is_sent=0
                     UNION SELECT lower(j.value->>'email') FROM messages m, json_each(m.to_json) j
                     WHERE m.account_id=?1 AND m.is_sent=1",
                )
                .map_err(|e| e.to_string())?;
            let emails = stmt
                .query_map([id], |r| r.get::<_, Option<String>>(0))
                .map_err(|e| e.to_string())?;
            for email in emails {
                contacts.extend(email.map_err(|e| e.to_string())?);
            }
            // Neither table has a foreign key to the account; everything else cascades.
            tx.execute(
                "DELETE FROM translations WHERE message_id IN (SELECT id FROM messages WHERE account_id=?1)",
                [id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM message_references WHERE account_id=?1", [id])
                .map_err(|e| e.to_string())?;
            Self::forget_agent_account(&tx, id)?;
            tx.execute("DELETE FROM accounts WHERE id=?1", [id])
                .map_err(|e| e.to_string())?;
        }
        // Contacts the samples introduced are rebuilt from the mail that remains, so an
        // address that only appeared in a sample leaves the suggestions.
        for email in &contacts {
            tx.execute("DELETE FROM contacts WHERE email=?1", [email])
                .map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO contacts(email,name,sent_count,received_count,last_used_at)
                 SELECT email,MAX(name),SUM(sent),SUM(received),MAX(date) FROM (
                    SELECT lower(from_email) email,from_name name,0 sent,1 received,date FROM messages WHERE is_sent=0
                    UNION ALL SELECT lower(j.value->>'email'),j.value->>'name',1,0,m.date FROM messages m,json_each(m.to_json) j WHERE m.is_sent=1
                 ) WHERE email=?1 GROUP BY email",
                [email],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(ids)
    }

    pub fn insert_account(&self, account: &Account) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        Self::insert_account_in(&conn, account)
    }

    fn insert_account_in(conn: &Connection, account: &Account) -> Result<(), String> {
        let cfg_json = serde_json::to_string(&account.server_config).map_err(|e| e.to_string())?;
        conn.execute(
            r#"
            INSERT INTO accounts (
                id, email, display_name, provider, auth_method, color, signature,
                server_config_json, needs_reauth, last_synced_at, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(id) DO UPDATE SET
                email = excluded.email,
                display_name = excluded.display_name,
                color = excluded.color,
                signature = excluded.signature,
                server_config_json = excluded.server_config_json,
                needs_reauth = excluded.needs_reauth,
                last_synced_at = excluded.last_synced_at
            "#,
            params![
                account.id,
                account.email,
                account.display_name,
                account.provider.as_str(),
                account.auth_method.as_str(),
                account.color,
                account.signature,
                cfg_json,
                account.needs_reauth as i64,
                account.last_synced_at,
                account.created_at,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn ensure_default_folders(&self, account_id: &str) -> Result<Vec<Folder>, String> {
        {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            Self::ensure_default_folders_in(&conn, account_id)?;
        }
        self.list_folders(Some(account_id))
    }

    fn ensure_default_folders_in(conn: &Connection, account_id: &str) -> Result<(), String> {
        let defaults = [
            ("inbox", "收件箱", "INBOX", "inbox", 1, 1),
            ("starred", "星标邮件", "STARRED", "starred", 1, 2),
            ("snoozed", "稍后处理", "SNOOZED", "snoozed", 1, 3),
            ("sent", "已发送", "SENT", "sent", 1, 4),
            ("drafts", "草稿箱", "DRAFTS", "drafts", 1, 5),
            ("archive", "归档", "ARCHIVE", "archive", 1, 6),
            ("spam", "垃圾邮件", "SPAM", "spam", 0, 7),
            ("trash", "废纸篓", "TRASH", "trash", 0, 8),
        ];
        for (suffix, name, remote, role, pinned, order) in defaults {
            let fid = format!("{account_id}:{suffix}");
            conn.execute(
                r#"
                INSERT OR IGNORE INTO folders (
                    id, account_id, name, remote_name, role, is_pinned, sort_order, is_system
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)
                "#,
                params![fid, account_id, name, remote, role, pinned, order],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn upsert_folder(
        &self,
        account_id: &str,
        name: &str,
        remote_name: &str,
        role: &str,
        color: Option<&str>,
        sort_order: i64,
    ) -> Result<String, String> {
        self.upsert_catalog_folder(account_id, name, remote_name, role, color, sort_order, Some(role != "label"), None)
    }

    pub(crate) fn upsert_catalog_folder(
        &self,
        account_id: &str,
        name: &str,
        remote_name: &str,
        role: &str,
        color: Option<&str>,
        sort_order: i64,
        is_system: Option<bool>,
        display_path: Option<&[String]>,
    ) -> Result<String, String> {
        let path = display_path.map(serde_json::to_string).transpose().map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let existing: Option<(String, String)> = conn
            .query_row(
                "SELECT id,role FROM folders WHERE account_id = ?1 AND remote_name = ?2",
                params![account_id, remote_name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        if let Some((id, old_role)) = existing {
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            let updated = tx.execute(
                "UPDATE folders SET name=?1, role=?2, color=COALESCE(?3,color), is_system=COALESCE(?5,is_system),
                 is_hidden=CASE WHEN ?5=0 THEN 0 ELSE is_hidden END, is_present=1, display_path_json=?6 WHERE id=?4
                 AND (name IS NOT ?1 OR role IS NOT ?2 OR (?3 IS NOT NULL AND color IS NOT ?3)
                   OR (?5 IS NOT NULL AND is_system IS NOT ?5) OR is_present=0 OR display_path_json IS NOT ?6)",
                params![name, role, color, id, is_system, path],
            )
            .map_err(|e| e.to_string())?;
            // An unchanged IMAP snapshot may skip every FETCH after LIST identifies
            // an old custom folder as Archive. Update its cached conversations too.
            let archive_changed = matches!((old_role.as_str(), role), ("label", "archive") | ("archive", "label"));
            if archive_changed {
                tx.execute(
                    "UPDATE threads SET is_archived=?2 WHERE folder_id=?1 AND in_inbox=0 AND is_spam=0 AND is_trash=0
                     AND EXISTS(SELECT 1 FROM messages m WHERE m.thread_id=threads.id AND m.folder_id=?1
                        AND m.remote_uid IS NOT NULL AND NOT EXISTS(SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id))
                     AND NOT EXISTS(SELECT 1 FROM pending_ops p WHERE p.account_id=threads.account_id
                        AND p.slot_key='thread:'||threads.id AND p.state!='settled'
                        AND json_extract(p.payload_json,'$.action') IN ('move','restore','notSpam','archive','unarchive','spam','trash'))",
                    params![id, role == "archive"],
                ).map_err(|e| e.to_string())?;
            }
            if old_role != role && [old_role.as_str(), role].contains(&"drafts") {
                // What is in it counts as a draft now, or no longer: have the whole folder read again.
                tx.execute(
                    "DELETE FROM sync_state WHERE account_id=?1 AND scope=?2",
                    params![account_id, format!("imap_snapshot:{id}")],
                ).map_err(|e| e.to_string())?;
            }
            tx.commit().map_err(|e| e.to_string())?;
            if updated > 0 {
                self.record_sync_change(|changes| {
                    changes.folders_changed = true;
                    if archive_changed {
                        changes.thread_ids = None;
                    }
                });
            }
            return Ok(id);
        }

        let id = format!("{account_id}:{}", Uuid::new_v4());
        let is_pinned = if matches!(
            role,
            "inbox" | "starred" | "snoozed" | "sent" | "drafts" | "archive" | "label"
        ) {
            1
        } else {
            0
        };
        conn.execute(
            r#"
            INSERT INTO folders (id, account_id, name, remote_name, role, color, is_pinned, sort_order, is_system, display_path_json)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, COALESCE(?9,0), ?10)
            "#,
            params![id, account_id, name, remote_name, role, color, is_pinned, sort_order, is_system, path],
        )
        .map_err(|e| e.to_string())?;
        self.record_sync_change(|changes| changes.folders_changed = true);
        Ok(id)
    }

    pub fn reconcile_provider_folders(
        &self,
        account: &str,
        visible: &[String],
        provider: ProviderKind,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let visible = serde_json::to_string(visible).map_err(|e| e.to_string())?;
        let stale: Vec<(String, String)> = {
            let mut stmt = tx
                .prepare(
                    "SELECT id,remote_name FROM folders WHERE account_id=?1 AND role='label'
                AND id NOT IN (SELECT value FROM json_each(?2))",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![account, visible], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<_>>()
                .map_err(|e| e.to_string())?
        };
        let mut affected_threads = BTreeSet::new();
        for (id, remote) in &stale {
            if provider == ProviderKind::Outlook {
                let mut stmt=tx.prepare("DELETE FROM messages WHERE account_id=?1 AND folder_id=?2 AND instr(id,account_id||':graph:')=1
                    RETURNING thread_id").map_err(|e|e.to_string())?;
                let threads = stmt
                    .query_map(params![account, id], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?
                    .collect::<rusqlite::Result<BTreeSet<_>>>()
                    .map_err(|e| e.to_string())?;
                for t in &threads {
                    recompute_thread_aggregates(&tx, t, &[])?;
                }
                affected_threads.extend(threads);
                tx.execute(
                    "DELETE FROM sync_state WHERE account_id=?1 AND scope=?2",
                    params![account, format!("graph_delta:{remote}")],
                )
                .map_err(|e| e.to_string())?;
            } else if provider == ProviderKind::Gmail {
                let mut stmt = tx.prepare(
                    "UPDATE threads SET labels_json=(SELECT json_group_array(value)
                       FROM json_each(threads.labels_json) WHERE value<>?2)
                     WHERE account_id=?1 AND id IN (
                       SELECT m.thread_id FROM message_labels l JOIN messages m ON m.id=l.message_id
                       WHERE l.label=?2 AND m.account_id=?1)
                     RETURNING id",
                ).map_err(|e| e.to_string())?;
                let threads = stmt.query_map(params![account, remote], |row| row.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                affected_threads.extend(threads.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?);
                tx.execute(
                    "DELETE FROM message_labels WHERE label=?2 AND message_id IN (
                       SELECT m.id FROM message_labels l JOIN messages m ON m.id=l.message_id
                       WHERE l.label=?2 AND m.account_id=?1)",
                    params![account, remote],
                ).map_err(|e| e.to_string())?;
            }
            tx.execute(
                "DELETE FROM folders WHERE account_id=?1 AND id=?2",
                params![account, id],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        if !stale.is_empty() {
            self.record_sync_change(|changes| changes.folders_changed = true);
            self.record_sync_threads(&affected_threads);
        }
        Ok(())
    }

    /// In the order the reader gave them (account_order.rs).
    pub fn list_accounts(&self) -> Result<Vec<Account>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        Self::accounts_in_order(&conn)
    }

    fn read_accounts_in(conn: &Connection, sql: &str, only: Option<&str>) -> Result<Vec<Account>, String> {
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([only], |row| {
                let prov_str: String = row.get(3)?;
                let auth_str: String = row.get(4)?;
                let cfg_json: String = row.get(7)?;
                let provider = ProviderKind::from_str(&prov_str);
                let auth_method = AuthMethod::from_str(&auth_str);
                let email: String = row.get(1)?;
                let mut server_config: ServerConfig =
                    serde_json::from_str(&cfg_json).unwrap_or_default();
                server_config.resolve_mailbox_defaults(&email);
                let capabilities = capabilities_for(&provider);
                Ok(Account {
                    id: row.get(0)?,
                    email,
                    display_name: row.get(2)?,
                    provider,
                    auth_method,
                    color: row.get(5)?,
                    signature: row.get(6)?,
                    server_config,
                    capabilities,
                    needs_reauth: row.get::<_, i64>(8)? != 0,
                    last_synced_at: row.get(9)?,
                    created_at: row.get(10)?,
                    unread_count: row.get(11)?,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut result = Vec::new();
        for item in rows {
            result.push(item.map_err(|e| e.to_string())?);
        }
        Ok(result)
    }

    /// Just this one. Sync, sending and each draft save look up a single account; they no longer
    /// pay for the unread counts of all the others.
    pub fn get_account(&self, account_id: &str) -> Result<Option<Account>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        Ok(Self::read_accounts_in(&conn, ACCOUNTS, Some(account_id))?.pop())
    }

    // Local UI metadata only. Changing accounts.email or server_config_json would
    // change the identity used for reauthorization and encrypted account sync.
    pub(crate) fn remember_outlook_address(&self, account: &Account, primary: Option<&str>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let key = format!("outlook_primary:{}", account.id);
        if let Some(address) = primary.filter(|v| !v.eq_ignore_ascii_case(&account.email)) {
            conn.execute(
                "INSERT OR REPLACE INTO kv_settings(key,value_json)
                 SELECT ?1,json_array(email,?2) FROM accounts WHERE id=?3 AND email=?4
                 AND provider='outlook' AND auth_method='oauth'",
                params![key, address, account.id, account.email],
            ).map_err(|e| e.to_string())?;
        } else {
            conn.execute("DELETE FROM kv_settings WHERE key=?1", [key]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn outlook_addresses(&self) -> Result<HashMap<String, String>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare(
            "SELECT a.id,a.email,k.value_json FROM accounts a
             JOIN kv_settings k ON k.key='outlook_primary:'||a.id
             WHERE a.provider='outlook' AND a.auth_method='oauth'",
        ).map_err(|e| e.to_string())?;
        let mut labels = HashMap::new();
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let value: String = row.get(2).map_err(|e| e.to_string())?;
            let Ok([login, address]) = serde_json::from_str::<[String; 2]>(&value) else { continue };
            if login == row.get::<_, String>(1).map_err(|e| e.to_string())?
                && address.len() <= 320 && address.parse::<lettre::Address>().is_ok()
            {
                labels.insert(row.get(0).map_err(|e| e.to_string())?, address);
            }
        }
        Ok(labels)
    }

    pub(crate) fn sync_account_ids(&self) -> Result<Vec<String>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare("SELECT id FROM accounts WHERE provider!='demo' AND needs_reauth=0")
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |row| row.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())
    }

    pub(crate) fn account_needs_reauth(&self, id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND needs_reauth!=0)",
            [id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())
    }

    pub(crate) fn can_sync_in_background(&self, id: &str) -> Result<bool, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND needs_reauth=0)",
            [id], |row| row.get(0)).map_err(|e| e.to_string())
    }

    pub fn update_account_profile(
        &self,
        account_id: &str,
        display_name: &str,
        color: &str,
        signature: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE accounts SET display_name = ?1, color = ?2, signature = ?3 WHERE id = ?4",
            params![display_name, color, signature, account_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_account_display_name_if_default(
        &self,
        account_id: &str,
        candidate_name: &str,
    ) -> Result<bool, String> {
        let clean = candidate_name.trim().trim_matches('"').trim();
        if clean.is_empty() || clean.contains('@') {
            return Ok(false);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT email, display_name FROM accounts WHERE id = ?1",
                params![account_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((email, current)) = row else {
            return Ok(false);
        };
        let local_part = email.split('@').next().unwrap_or(&email);
        let cur_trim = current.trim();
        let is_default = cur_trim.is_empty()
            || cur_trim.eq_ignore_ascii_case(&email)
            || cur_trim.eq_ignore_ascii_case(local_part);
        if !is_default || cur_trim == clean {
            return Ok(false);
        }
        conn.execute(
            "UPDATE accounts SET display_name = ?1 WHERE id = ?2",
            params![clean, account_id],
        )
        .map_err(|e| e.to_string())?;
        self.record_sync_change(|changes| changes.account_changed = true);
        Ok(true)
    }

    pub fn mark_account_synced(&self, account_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        let updated = conn.execute(
            "UPDATE accounts SET last_synced_at=?1, needs_reauth=0,
                 decision_baseline_at=COALESCE(decision_baseline_at,?1) WHERE id=?2",
            params![now, account_id],
        )
        .map_err(|e| e.to_string())?;
        if updated > 0 {
            self.record_sync_change(|changes| changes.account_changed = true);
        }
        Ok(())
    }

    /// The account's servers and the name they sign it in by, changed after they accepted
    /// them (`update_account_password`, `update_account_outgoing`). An account with mail still
    /// waiting to go out keeps its SMTP server.
    pub(crate) fn set_account_servers(&self, account_id: &str, config: &ServerConfig) -> Result<(), String> {
        let json = serde_json::to_string(config).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if config.receive_only {
            let waiting: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM draft_payloads d JOIN messages m ON m.id=d.message_id
                     WHERE m.account_id=?1 AND d.state IN ('queued','sending'))",
                    [account_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if waiting {
                return Err("这个邮箱还有邮件正在等待发送，请等它发出或撤销发送后再关闭发信".into());
            }
        }
        let updated = conn
            .execute(
                "UPDATE accounts SET server_config_json = ?1 WHERE id = ?2 AND server_config_json IS NOT ?1",
                params![json, account_id],
            )
            .map_err(|e| e.to_string())?;
        if updated > 0 {
            self.record_sync_change(|changes| changes.account_changed = true);
        }
        Ok(())
    }

    pub fn set_account_reauth(&self, account_id: &str, needs: bool) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let updated = conn.execute(
            "UPDATE accounts SET needs_reauth = ?1 WHERE id = ?2 AND needs_reauth IS NOT ?1",
            params![needs as i64, account_id],
        )
        .map_err(|e| e.to_string())?;
        if updated > 0 {
            self.record_sync_change(|changes| changes.account_changed = true);
        }
        Ok(())
    }

    pub fn remote_folder(&self, account: &str, id: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT remote_name FROM folders WHERE account_id=?1 AND id=?2 AND is_present=1",
            params![account, id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub(crate) fn attachment_account(&self, id: &str, inline_version: Option<i64>) -> Result<Option<String>, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT m.account_id FROM attachments a JOIN messages m ON m.id=a.message_id
             WHERE a.id=?1 AND (?2 IS NULL OR (a.is_inline=1 AND EXISTS (
                 SELECT 1 FROM message_bodies b WHERE b.message_id=m.id AND b.body_version=?2)))",
            params![id, inline_version], |row| row.get(0)
        ).optional().map_err(|e| e.to_string())
    }

    pub fn get_attachment_for_open(
        &self,
        attachment_id: &str,
    ) -> Result<Option<(AttachmentInfo, String, Option<String>)>, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            r#"
            SELECT a.id, a.message_id, a.filename, a.mime_type, a.size, a.is_inline,
                   a.content_id, a.local_path, a.preview_data_url, m.account_id, m.provider_msg_id
            FROM attachments a
            JOIN messages m ON m.id = a.message_id
            WHERE a.id = ?1
            "#,
            params![attachment_id],
            |row| {
                Ok((
                    AttachmentInfo {
                        id: row.get(0)?,
                        message_id: row.get(1)?,
                        filename: row.get(2)?,
                        mime_type: row.get(3)?,
                        size: row.get(4)?,
                        is_inline: row.get::<_, i64>(5)? != 0,
                        content_id: row.get(6)?,
                        local_path: row.get(7)?,
                        preview_data_url: row.get(8)?,
                    },
                    row.get::<_, String>(9)?,
                    row.get::<_, Option<String>>(10)?,
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn imap_location(&self, id: &str) -> Result<(String, i64, u32), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT f.remote_name,m.uid_validity,m.remote_uid FROM messages m JOIN folders f ON f.id=m.folder_id
            WHERE m.id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(|e|e.to_string())
    }

    pub fn removal_counts(&self, account: &str) -> Result<[i64; 3], String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT
          (SELECT count(*) FROM messages m LEFT JOIN draft_payloads d ON d.message_id=m.id
             WHERE m.account_id=?1 AND m.is_draft=1 AND COALESCE(d.state,'draft')='draft'),
          (SELECT count(*) FROM draft_payloads d JOIN messages m ON m.id=d.message_id
             WHERE m.account_id=?1 AND d.state IN ('queued','sending','uncertain','failed')),
          (SELECT count(*) FROM pending_ops WHERE account_id=?1 AND state!='settled')",
            [account],
            |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]),
        )
        .map_err(|e| e.to_string())
    }

    pub fn cached_files(&self, account: &str) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT a.local_path FROM attachments a JOIN messages m ON m.id=a.message_id
            WHERE m.account_id=?1 AND a.local_path IS NOT NULL",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([account], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }

    pub fn update_attachment_local_path(
        &self,
        attachment_id: &str,
        local_path: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE attachments SET local_path = ?1 WHERE id = ?2",
            params![local_path, attachment_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn cache_inline_preview(&self, image: &AttachmentInfo, version: i64) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE attachments
                SET content_id = COALESCE(?3, content_id),
                    local_path = COALESCE(?4, local_path),
                    preview_data_url = ?5
              WHERE id=?1 AND message_id=?2 AND is_inline=1 AND EXISTS (
                 SELECT 1 FROM message_bodies b WHERE b.message_id=?2 AND b.body_version=?6
              )",
            params![
                image.id,
                image.message_id,
                image.content_id,
                image.local_path,
                image.preview_data_url,
                version
            ],
        )
        .map(|count| count == 1)
        .map_err(|e| e.to_string())
    }

    pub fn cache_eml_attachment(&self, id: &str, name: &str, path: &Path) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE attachments SET filename=?2,mime_type='message/rfc822',local_path=?3 WHERE id=?1",
            params![id, name, path.to_string_lossy()],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(test)]
    pub fn delete_account(&self, account_id: &str) -> Result<(), String> {
        self.delete_account_checked(account_id, || Ok(()))
    }

    pub(crate) fn delete_account_checked(
        &self, account_id: &str, remove_secret: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM translations WHERE message_id IN (SELECT id FROM messages WHERE account_id=?1)",
            [account_id],
        )
        .map_err(|e| e.to_string())?;
        // Persist the cleanup intent in the same transaction as the cascade. A crash
        // after COMMIT must leave a retryable list, never a live mailbox missing files.
        tx.execute(
            "INSERT OR REPLACE INTO removed_account_files(account_id,paths)
             SELECT ?1,json_group_array(DISTINCT a.local_path) FROM attachments a
             JOIN messages m ON m.id=a.message_id WHERE m.account_id=?1 AND a.local_path IS NOT NULL
             HAVING EXISTS(SELECT 1 FROM accounts WHERE id=?1)",
            [account_id],
        ).map_err(|e| e.to_string())?;
        Self::forget_agent_account(&tx, account_id)?;
        tx.execute("DELETE FROM accounts WHERE id=?1", [account_id])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM kv_settings WHERE key='outlook_primary:'||?1", [account_id])
            .map_err(|e| e.to_string())?;
        Self::forget_account_place(&tx, account_id)?;
        // Settings that can't be read are left as they are; the mailbox goes all the same.
        if let Ok(mut settings) = Self::get_settings_in(&tx) {
            if settings.account_network.remove(account_id).is_some() {
                Self::save_settings_in(&tx, &settings)?;
            }
        }
        tx.execute(
            "DELETE FROM message_references WHERE account_id=?1",
            [account_id],
        )
        .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM contacts", [])
            .map_err(|e| e.to_string())?;
        tx.execute("INSERT INTO contacts(email,name,sent_count,received_count,last_used_at)
            SELECT email,MAX(name),SUM(sent),SUM(received),MAX(date) FROM (
                SELECT lower(from_email) email,from_name name,0 sent,1 received,date FROM messages WHERE is_sent=0
                UNION ALL SELECT lower(j.value->>'email'),j.value->>'name',1,0,m.date FROM messages m,json_each(m.to_json) j WHERE m.is_sent=1
            ) WHERE email IS NOT NULL AND email!='' GROUP BY email",[]).map_err(|e|e.to_string())?;
        remove_secret()?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn list_folders(&self, account_id: Option<&str>) -> Result<Vec<Folder>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let sql = if account_id.is_some() {
            "SELECT id, account_id, name, remote_name, role, color, is_pinned, sort_order, is_system, is_hidden, display_path_json
             FROM folders WHERE account_id = ?1 AND is_present=1 ORDER BY sort_order ASC, name ASC"
        } else {
            "SELECT id, account_id, name, remote_name, role, color, is_pinned, sort_order, is_system, is_hidden, display_path_json
             FROM folders WHERE is_present=1 ORDER BY sort_order ASC, name ASC"
        };

        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let map_row = |row: &rusqlite::Row| -> rusqlite::Result<Folder> {
            let remote_name: String = row.get(3)?;
            let is_system: bool = row.get(8)?;
            let imap_path = (!is_system && remote_name.contains('/'))
                .then(|| crate::mail::imap::decode_mutf7(&remote_name));
            Ok(Folder {
                id: row.get(0)?,
                account_id: row.get(1)?,
                name: row.get(2)?,
                remote_name,
                imap_path,
                path_segments: row.get::<_, Option<String>>(10)?.and_then(|value| serde_json::from_str(&value).ok()),
                role: row.get(4)?,
                color: row.get(5)?,
                unread_count: 0,
                total_count: 0,
                is_pinned: row.get::<_, i64>(6)? != 0,
                sort_order: row.get(7)?,
                is_system,
                is_hidden: row.get(9)?,
            })
        };

        let mut folders = Vec::new();
        if let Some(acc) = account_id {
            let rows = stmt.query_map(params![acc], map_row).map_err(|e| e.to_string())?;
            for f in rows {
                folders.push(f.map_err(|e| e.to_string())?);
            }
        } else {
            let rows = stmt.query_map([], map_row).map_err(|e| e.to_string())?;
            for f in rows {
                folders.push(f.map_err(|e| e.to_string())?);
            }
        }

        let counts = folder_counts(&conn, account_id).map_err(|e| e.to_string())?;
        for folder in &mut folders {
            let key = if matches!(
                folder.role.as_str(),
                "inbox" | "starred" | "snoozed" | "sent" | "drafts" | "archive" | "spam" | "trash"
            ) {
                &folder.role
            } else {
                &folder.id
            };
            if let Some(&(unread, total)) = counts.get(&(folder.account_id.clone(), key.clone())) {
                folder.unread_count = unread;
                folder.total_count = total;
            }
        }
        Ok(folders)
    }

    pub fn update_folder_meta(
        &self,
        folder_id: &str,
        color: Option<&str>,
        is_pinned: Option<bool>,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if let Some(c) = color {
            conn.execute(
                "UPDATE folders SET color = NULLIF(?1,'') WHERE id = ?2",
                params![c, folder_id],
            )
            .map_err(|e| e.to_string())?;
        }
        if let Some(p) = is_pinned {
            conn.execute(
                "UPDATE folders SET is_pinned = ?1 WHERE id = ?2",
                params![p as i64, folder_id],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn get_folder_sync_info(
        &self,
        account_id: &str,
        remote_name: &str,
    ) -> Result<(i64, i64), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let res: Option<(i64, i64)> = conn
            .query_row(
                "SELECT uid_validity, uid_next FROM folders WHERE account_id = ?1 AND remote_name = ?2",
                params![account_id, remote_name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(res.unwrap_or((0, 0)))
    }

    pub(crate) fn folder_name_for_role(&self, account: &str, role: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let Some(id) = folder_for_role(&conn, account, role)? else { return Ok(None) };
        conn.query_row("SELECT remote_name FROM folders WHERE id=?1", [id], |row| row.get(0))
            .optional().map_err(|e| e.to_string())
    }

    /// Whether a folder can list a message before it is moved there, as Gmail's do.
    pub(crate) fn lists_moved_mail_already(&self, account: &str, name: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let role: Option<String> = conn
            .prepare_cached("SELECT role FROM folders WHERE account_id=?1 AND remote_name=?2")
            .and_then(|mut stmt| stmt.query_row(params![account, name], |row| row.get(0)).optional())
            .map_err(|e| e.to_string())?;
        keeps_moved_mail_listed(&conn, account, role.as_deref().unwrap_or("label"))
    }

    pub(crate) fn imap_search_boundary(&self, account: &str, name: &str) -> Result<(i64, i64), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        Ok(imap_move_boundary(&conn, account, Some(name), None, None)?
            .map(|(_, epoch, floor)| (epoch, floor)).unwrap_or_default())
    }

    pub fn set_folder_sync_info(
        &self,
        account_id: &str,
        remote_name: &str,
        uid_validity: i64,
        uid_next: i64,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE folders SET uid_validity = ?1, uid_next = ?2 WHERE account_id = ?3 AND remote_name = ?4",
            params![uid_validity, uid_next, account_id, remote_name],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn upsert_message(&self, input: UpsertMessageInput) -> Result<String, String> {
        self.upsert_received_message(input, None)
    }

    pub(crate) fn upsert_received_message(
        &self, input: UpsertMessageInput, received_at: Option<i64>,
    ) -> Result<String, String> {
        let mut prepared = PreparedMessageWrite::new(input)?;
        let sign_in = prepared.sign_in.take();
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let conn = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        if prepared.input.is_draft {
            if let Some(thread) = drafts::echo_thread(&conn, &prepared.input, None)? {
                return Ok(thread);
            }
        }
        let (thread, previous_thread, arrival) = Self::write_message_prepared(&conn, prepared)?;
        conn.commit().map_err(|e| e.to_string())?;
        self.record_new_inbox(arrival.map(|(date, id)| (received_at.unwrap_or(date), id)), sign_in);
        self.record_sync_threads(std::iter::once(&thread).chain(previous_thread.as_ref()));
        Ok(thread)
    }

    pub(crate) fn upsert_received_messages_batch(
        &self,
        batch: Vec<(UpsertMessageInput, Option<i64>)>,
    ) -> Result<usize, String> {
        self.upsert_received_with_submissions(batch.into_iter().map(|(input, date)| (input, date, None)))
    }

    pub(crate) fn upsert_received_with_submissions(
        &self,
        batch: impl ExactSizeIterator<Item = (UpsertMessageInput, Option<i64>, Option<Uuid>)>,
    ) -> Result<usize, String> {
        self.upsert_versioned_batch(batch.map(|(input, date, submission)| (input, date, submission, None)))
    }

    pub(crate) fn upsert_versioned_batch(
        &self,
        batch: impl ExactSizeIterator<Item = (UpsertMessageInput, Option<i64>, Option<Uuid>, Option<String>)>,
    ) -> Result<usize, String> {
        if batch.len() == 0 {
            return Ok(0);
        }
        let mut prepared = Vec::with_capacity(batch.len());
        for (input, received_at, submission, version) in batch {
            let mut item = PreparedMessageWrite::new(input)?;
            item.submission = submission;
            prepared.push((item, received_at, version));
        }
        let count = prepared.len();
        let mut arrivals = Vec::new();
        let mut changed_threads = Vec::with_capacity(count);
        {
            let guard = self.conn.lock().map_err(|e| e.to_string())?;
            let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
            let mut incoming = BTreeSet::new();
            for (mut item, received_at, version) in prepared {
                if item.input.is_draft && drafts::echo_thread(&tx, &item.input, version.as_deref())?.is_some() {
                    continue;
                }
                let graph_draft = version.filter(|_| item.input.is_draft).map(|etag| {
                    (item.input.account_id.clone(), item.input.provider_msg_id.clone(), etag)
                });
                let sign_in = item.sign_in.take();
                let (thread, previous_thread, arrival) =
                    Self::write_message_in_batch(&tx, item, Some(&mut incoming))?;
                if let Some((account, Some(provider_id), etag)) = graph_draft {
                    tx.execute(
                        "INSERT OR REPLACE INTO graph_draft_versions(message_id,etag)
                         SELECT id,?3 FROM messages WHERE account_id=?1 AND provider_msg_id=?2 AND is_draft=1",
                        params![account, provider_id, etag],
                    ).map_err(|e| e.to_string())?;
                }
                if let Some((date, id)) = arrival {
                    arrivals.push(((received_at.unwrap_or(date), id), sign_in));
                }
                changed_threads.push(thread);
                if let Some(prev) = previous_thread {
                    changed_threads.push(prev);
                }
            }
            for thread in incoming {
                recompute_thread_aggregates(&tx, &thread, &[])?;
                triage::refresh_thread_triage(&tx, &thread)?;
            }
            tx.commit().map_err(|e| e.to_string())?;
        }
        for (arrival, sign_in) in arrivals {
            self.record_new_inbox(Some(arrival), sign_in);
        }
        self.record_sync_threads(changed_threads.iter());
        Ok(count)
    }

    // Probe only the current server listing, in bounded groups. Historical UIDLs
    // for messages no longer on the server never need to enter memory.
    pub(crate) fn filter_pop3_listing(&self, account: &str, ids: &mut HashMap<u32, String>) -> Result<(), String> {
        let numbers = ids.keys().copied().collect::<Vec<_>>();
        for batch in numbers.chunks(512) {
            let values: Vec<_> = batch.iter().map(|n| &ids[n]).collect();
            let json = serde_json::to_string(&values).map_err(|e| e.to_string())?;
            let conn = self.read.lock().map_err(|e| e.to_string())?;
            let mut stmt = conn.prepare_cached(
                "SELECT j.key FROM json_each(?2) j WHERE EXISTS
                 (SELECT 1 FROM pop3_downloads d WHERE d.account_id=?1 AND d.uidl=j.value)"
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map(params![account, json], |r| r.get::<_, u32>(0)).map_err(|e| e.to_string())?;
            for row in rows {
                ids.remove(&batch[row.map_err(|e| e.to_string())? as usize]);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn downloaded_pop3_uids(&self, account_id: &str) -> Result<HashSet<String>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare_cached("SELECT uidl FROM pop3_downloads WHERE account_id=?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([account_id], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    pub(crate) fn store_pop3_message(&self, uidl: &str, input: UpsertMessageInput) -> Result<bool, String> {
        let mut prepared = PreparedMessageWrite::new(input)?;
        let sign_in = prepared.sign_in.take();
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        // The receipt survives local deletion, and rolls back if storing the message fails.
        if tx.execute(
            "INSERT INTO pop3_downloads (account_id, uidl) VALUES (?1, ?2)
             ON CONFLICT(account_id, uidl) DO NOTHING",
            params![prepared.input.account_id, uidl],
        ).map_err(|e| e.to_string())? == 0 {
            return Ok(false);
        }
        let (thread, previous_thread, arrival) = Self::write_message_prepared(&tx, prepared)?;
        tx.commit().map_err(|e| e.to_string())?;
        self.record_new_inbox(arrival.map(|(_, id)| (Utc::now().timestamp_millis(), id)), sign_in);
        self.record_sync_threads(std::iter::once(&thread).chain(previous_thread.as_ref()));
        Ok(true)
    }

    fn write_message(
        conn: &Connection,
        input: UpsertMessageInput,
    ) -> Result<(String, Option<String>, Option<(i64, String)>), String> {
        Self::write_message_prepared(conn, PreparedMessageWrite::new(input)?)
    }

    fn write_message_prepared(
        conn: &Connection,
        prepared: PreparedMessageWrite,
    ) -> Result<(String, Option<String>, Option<(i64, String)>), String> {
        Self::write_message_in_batch(conn, prepared, None)
    }

    fn write_message_in_batch(
        conn: &Connection,
        prepared: PreparedMessageWrite,
        incoming: Option<&mut BTreeSet<String>>,
    ) -> Result<(String, Option<String>, Option<(i64, String)>), String> {
        let PreparedMessageWrite {
            mut input,
            submission,
            otp_code,
            sign_in: _,
            to_json,
            cc_json,
            bcc_json,
            reply_to_json,
            truncated_body,
            fts_subject,
            fts_sender,
            fts_recipients,
            fts_snippet,
            fts_body,
        } = prepared;
        let now = Utc::now().timestamp_millis();
        let previous: Option<(String, String)> = if let Some(uid) = input.remote_uid {
            conn.query_row(
                "SELECT id,thread_id FROM messages WHERE account_id=?1 AND folder_id=?2
                 AND uid_validity IS ?3 AND remote_uid=?4",
                params![input.account_id,input.folder_id,input.uid_validity,uid],
                |r| Ok((r.get(0)?,r.get(1)?)),
            )
        } else {
            // Two indexed probes. A single `id=? OR provider_msg_id=?` made SQLite walk every
            // message of the account on each Gmail/Outlook upsert and each draft save.
            match conn.query_row(
                "SELECT id,thread_id FROM messages WHERE id=?1 AND account_id=?2",
                params![input.id,input.account_id],
                |r| Ok((r.get(0)?,r.get(1)?)),
            ) {
                Err(rusqlite::Error::QueryReturnedNoRows) => conn.query_row(
                    "SELECT id,thread_id FROM messages WHERE account_id=?1 AND provider_msg_id=?2",
                    params![input.account_id,input.provider_msg_id],
                    |r| Ok((r.get(0)?,r.get(1)?)),
                ),
                found => found,
            }
        }.optional().map_err(|e| e.to_string())?;
        let previous = if previous.is_none()
            && input.is_draft
            && (input.id.starts_with("draft:") || input.id.contains(":draft:"))
        {
            conn.query_row("SELECT id,thread_id FROM messages WHERE id=?1 AND is_draft=1 AND remote_uid IS NULL",
                [&input.id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(|e|e.to_string())?
        } else {
            previous
        };
        // A copy fetched from the server takes over the locally visible Sent row.
        let previous = if previous.is_none() && input.remote_uid.is_some()
            && input.is_sent && !input.is_trash && !input.is_spam && !input.is_draft
        {
            let original = sent_copy_uuid(&input.rfc_message_id);
            if let Some(uuid) = original.or(submission) {
                let local_id = format!("{}:local-sent:{uuid}", input.account_id);
                let existing = conn.query_row(
                    "SELECT thread_id, account_id=?2 AND rfc_message_id=?3 AND remote_uid IS NULL
                         AND is_sent=1 AND is_trash=0 AND is_spam=0 AND is_draft=0
                     FROM messages WHERE id=?1",
                    params![local_id, input.account_id, format!("<{uuid}@waftmail.local>")],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)),
                ).optional().map_err(|e| e.to_string())?;
                match existing {
                    Some((thread, true)) => Some((local_id, thread)),
                    None if original.is_none() => {
                        // IMAP won the race with the SMTP acknowledgement. The later
                        // local save can recognize this row even with a rewritten ID.
                        input.id = local_id;
                        None
                    }
                    _ => None,
                }
            } else {
                None
            }
        } else {
            previous
        };
        let message_id = previous
            .as_ref()
            .map(|p| p.0.clone())
            .unwrap_or_else(|| input.id.clone());
        if input.is_draft {
            input.in_inbox = false;
            // A web edit can replace an IMAP draft without changing its UID. An editor
            // opened on the old version must save separately instead of deleting the new one.
            if previous.is_some() && input.remote_uid.is_some() {
                conn.execute(
                    "DELETE FROM draft_edits WHERE source_id=?1 AND EXISTS (
                        SELECT 1 FROM messages WHERE id=?1 AND (rfc_message_id<>?2 OR subject<>?3 OR date<>?4))",
                    params![message_id, input.rfc_message_id, input.subject, input.date],
                ).map_err(|e| e.to_string())?;
            }
        }
        if input.is_trash {
            input.is_spam = false;
        }
        let moved = if previous.is_none() && input.remote_uid.is_some() {
            move_undo::matching_source(conn, &input, incoming.is_some())?
        } else {
            None
        };
        // A FETCH of an intermediate folder can arrive while the next move
        // is queued. Rebind it and preserve the newer local flags atomically.
        if let Some((id, _)) = previous.as_ref().or(moved.as_ref()) {
            let held = match (&moved, input.remote_uid, input.uid_validity) {
                (Some(_), Some(uid), Some(epoch)) => move_undo::retarget_pending(
                    conn, id, &input.id, &input.folder_id, &input.rfc_message_id, uid, epoch,
                )?,
                (Some(_), _, _) => QueuedFlags::default(),
                _ => queued_message_flags(conn, id)?,
            };
            if held != QueuedFlags::default() {
                let (unread, starred, inbox, spam, trash, sent, draft): (bool, bool, bool, bool, bool, bool, bool) = conn.query_row(
                    "SELECT is_unread,is_starred,in_inbox,is_spam,is_trash,is_sent,is_draft FROM messages WHERE id=?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
                ).map_err(|e| e.to_string())?;
                if held.location {
                    input.in_inbox = inbox;
                    input.is_spam = spam;
                    input.is_trash = trash;
                    input.is_sent = sent;
                    input.is_draft = draft;
                }
                if held.unread {
                    input.is_unread = unread;
                }
                if held.starred {
                    input.is_starred = starred;
                }
            }
        }
        let gmail_thread = if let Some(key) = input.provider_msg_id.as_deref().filter(|key| key.starts_with(GMAIL_IMAP_PREFIX)) {
            conn.query_row(
                "SELECT thread_id FROM messages WHERE account_id=?1 AND provider_msg_id=?2 ORDER BY rowid LIMIT 1",
                params![input.account_id, key],
                |row| row.get::<_, String>(0),
            ).optional().map_err(|e| e.to_string())?
        } else {
            None
        };
        let arrival = (previous.is_none() && gmail_thread.is_none() && input.in_inbox
            && input.is_unread && !input.is_spam && !input.is_trash && !input.is_sent && !input.is_draft)
            .then(|| (input.date, message_id.clone()));
        let thread_id = match moved.as_ref().map(|(_, thread)| thread.clone()).or(gmail_thread) {
            Some(thread) => thread,
            None => resolve_thread_id(
                conn,
                &input.account_id,
                input.provider_thread_id.as_deref(),
                &input.rfc_message_id,
                &input.in_reply_to,
                &input.references_header,
                &message_id,
            )?,
        };

        // Saving a reply again (or syncing its server copy) must not bring a
        // conversation that was just deleted back out of the Trash.
        let thread_id = if input.is_draft && !input.is_trash && !input.is_spam && conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM threads WHERE id=?1 AND is_trash=1)",
            [&thread_id], |row| row.get::<_, bool>(0),
        ).map_err(|e| e.to_string())? {
            reply_drafts_thread(&thread_id)
        } else {
            thread_id
        };

        // Ensure thread row exists before inserting message (FK constraint)
        let thread_exists: bool = conn
            .query_row(
                "SELECT 1 FROM threads WHERE id = ?1",
                params![thread_id],
                |_| Ok(true),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or(false);

        if !thread_exists {
            let p_json = serde_json::to_string(&vec![&input.from]).map_err(|e| e.to_string())?;
            let l_json = serde_json::to_string(&input.labels).map_err(|e| e.to_string())?;
            conn.execute(
                r#"
                INSERT INTO threads (
                    id, account_id, subject, snippet, participants_json, last_date,
                    message_count, is_unread, is_starred, in_inbox, is_trash, is_spam,
                    is_sent, is_draft, labels_json, folder_id
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                "#,
                params![
                    thread_id,
                    input.account_id,
                    input.subject,
                    input.snippet,
                    p_json,
                    input.date,
                    input.is_unread as i64,
                    input.is_starred as i64,
                    input.in_inbox as i64,
                    input.is_trash as i64,
                    input.is_spam as i64,
                    input.is_sent as i64,
                    input.is_draft as i64,
                    l_json,
                    input.folder_id,
                ],
            )
            .map_err(|e| e.to_string())?;
        }

        // Reuse a security verdict across flag-only syncs, but never across changed content.
        conn.execute(
            "DELETE FROM security_analyses WHERE message_id=?1 AND EXISTS (
            SELECT 1 FROM messages m LEFT JOIN message_bodies b ON b.message_id=m.id
            LEFT JOIN gmail_message_bodies g ON g.id=b.shared_body_id WHERE m.id=?1
            AND (m.from_name!=?2 OR m.from_email!=?3 OR m.subject!=?4 OR m.rfc_message_id!=?5
                 OR COALESCE(g.html,b.html) IS NOT ?6 OR COALESCE(g.text,b.text) IS NOT ?7 OR m.list_unsubscribe IS NOT ?8 OR m.reply_to_json IS NOT ?9))",
            params![
                message_id,
                input.from.name,
                input.from.email,
                input.subject,
                input.rfc_message_id,
                input.html_body,
                input.text_body,
                input.list_unsubscribe,
                reply_to_json
            ],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            r#"
            INSERT INTO messages (
                id, thread_id, account_id, folder_id, remote_uid, uid_validity,
                provider_msg_id, rfc_message_id, in_reply_to, references_header,
                subject, snippet, from_name, from_email, to_json, cc_json, bcc_json,
                date, is_unread, is_starred, is_draft, is_sent, is_trash, is_spam,
                in_inbox, list_unsubscribe, list_unsubscribe_post, otp_code,
                local_state, reply_to_json, is_answered
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10,
                ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                ?18, ?19, ?20, ?21, ?22, ?23, ?24,
                ?25, ?26, ?27, ?28,
                ?29, ?30, ?31
            )
            ON CONFLICT(id) DO UPDATE SET
                account_id=excluded.account_id,
                thread_id = excluded.thread_id,
                folder_id = excluded.folder_id,
                remote_uid = COALESCE(excluded.remote_uid, messages.remote_uid),
                uid_validity = COALESCE(excluded.uid_validity, messages.uid_validity),
                provider_msg_id = excluded.provider_msg_id,
                rfc_message_id = excluded.rfc_message_id,
                in_reply_to = excluded.in_reply_to,
                references_header = excluded.references_header,
                from_name = excluded.from_name, from_email = excluded.from_email,
                to_json = excluded.to_json, cc_json = excluded.cc_json,
                bcc_json = CASE WHEN excluded.bcc_json='[]' AND excluded.is_sent=1
                    AND instr(messages.id, messages.account_id||':local-sent:')=1
                    THEN messages.bcc_json ELSE excluded.bcc_json END,
                date = excluded.date, list_unsubscribe = excluded.list_unsubscribe,
                list_unsubscribe_post = excluded.list_unsubscribe_post, otp_code = excluded.otp_code,
                subject = excluded.subject,
                snippet = excluded.snippet,
                is_unread = excluded.is_unread,
                is_starred = excluded.is_starred,
                is_draft = excluded.is_draft,
                is_sent = excluded.is_sent,
                is_trash = excluded.is_trash,
                is_spam = excluded.is_spam,
                in_inbox = excluded.in_inbox,
                local_state = excluded.local_state, reply_to_json = excluded.reply_to_json,
                is_answered = excluded.is_answered
            "#,
            params![
                message_id,
                thread_id,
                input.account_id,
                input.folder_id,
                input.remote_uid,
                input.uid_validity,
                input.provider_msg_id,
                input.rfc_message_id,
                input.in_reply_to,
                input.references_header,
                input.subject,
                input.snippet,
                input.from.name,
                input.from.email,
                to_json,
                cc_json,
                bcc_json,
                input.date,
                input.is_unread as i64,
                input.is_starred as i64,
                input.is_draft as i64,
                input.is_sent as i64,
                input.is_trash as i64,
                input.is_spam as i64,
                input.in_inbox as i64,
                input.list_unsubscribe,
                input.list_unsubscribe_post,
                otp_code,
                input.local_state,
                reply_to_json,
                input.is_answered,
            ],
        )
        .map_err(|e| e.to_string())?;

        if previous.is_some() {
            conn.execute(
                "DELETE FROM account_sent_recipients WHERE message_id=?1",
                [&message_id],
            )
            .map_err(|e| e.to_string())?;
        }
        if input.is_sent && !input.is_draft {
            let mut insert_rec = conn
                .prepare_cached(
                    "INSERT OR IGNORE INTO account_sent_recipients(account_id, email, message_id)
                     VALUES (?1, ?2, ?3)",
                )
                .map_err(|e| e.to_string())?;
            for r in &input.to {
                let email = r.email.trim().to_lowercase();
                if !email.is_empty() {
                    insert_rec
                        .execute(params![input.account_id, email, message_id])
                        .map_err(|e| e.to_string())?;
                }
            }
        }

        let content_bytes = (input.html_body.len() + input.text_body.len()) as i64;
        let shared = storage::shared_gmail_body(conn, &input.account_id, input.provider_msg_id.as_deref(),
            input.is_draft, &input.html_body, &input.text_body)?;
        let (html, text, bytes) = if shared.is_some() { ("", "", 0) }
            else { (input.html_body.as_str(), input.text_body.as_str(), content_bytes) };

        conn.execute(
            r#"
            INSERT INTO message_bodies (message_id, html, text, search_text, content_bytes, accessed_at, shared_body_id)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(message_id) DO UPDATE SET
                body_version = body_version + (html IS NOT excluded.html OR text IS NOT excluded.text
                    OR shared_body_id IS NOT excluded.shared_body_id OR evicted<>0),
                html = excluded.html,
                text = excluded.text,
                search_text = excluded.search_text,
                content_bytes = excluded.content_bytes,
                accessed_at = excluded.accessed_at,
                shared_body_id = excluded.shared_body_id,
                evicted = 0
            "#,
            params![
                message_id,
                html,
                text,
                truncated_body,
                bytes,
                now,
                shared,
            ],
        )
        .map_err(|e| e.to_string())?;

        let graph_attachments = message_id.starts_with(&format!("{}:graph:", input.account_id));
        let cached = {
            let mut stmt = conn
                .prepare_cached("SELECT id,filename,mime_type,local_path,size,is_inline,
                    CASE WHEN is_inline=1 AND ?2 THEN content_id END
                    FROM attachments WHERE message_id=?1")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![message_id, graph_attachments], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        (
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, i64>(4)?,
                            r.get::<_, bool>(5)?,
                            r.get::<_, Option<String>>(6)?,
                        ),
                    ))
                })
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<HashMap<_, _>>>()
                .map_err(|e| e.to_string())?
        };
        let previous_attachment = |att: &AttachmentInfo| cached.get(&att.id).filter(|entry| {
            entry.0 == att.filename && entry.1 == att.mime_type
                && entry.3 == att.size && entry.4 == att.is_inline
        });
        let attachments_changed = cached.len() != input.attachments.len()
            || input.attachments.iter().any(|att| previous_attachment(att).is_none());
        if attachments_changed {
            conn.execute(
                "DELETE FROM security_analyses WHERE message_id=?1",
                [&message_id],
            )
            .map_err(|e| e.to_string())?;
            conn.execute(
                "UPDATE message_bodies SET body_version=body_version+1 WHERE message_id=?1",
                [&message_id],
            )
            .map_err(|e| e.to_string())?;
        }

        // A Graph flag refresh can return the same attachment metadata. Keep its cached
        // previews in place so reading mail does not rewrite megabytes of image data.
        let keep_graph_attachments = graph_attachments && !attachments_changed
            && input.attachments.iter().all(|att| {
                att.preview_data_url.is_none() && att.local_path.is_none()
                    && att.content_id.as_ref().is_none_or(|cid| {
                        previous_attachment(att).and_then(|entry| entry.5.as_ref()) == Some(cid)
                    })
            });
        if !keep_graph_attachments && (!cached.is_empty() || !input.attachments.is_empty()) {
            let mut cached_previews = HashMap::<String, String>::new();
            if graph_attachments && cached.values().any(|entry| entry.4) {
                let mut stmt = conn.prepare_cached(
                    "SELECT id,preview_data_url FROM attachments
                     WHERE message_id=?1 AND is_inline=1 AND preview_data_url IS NOT NULL",
                ).map_err(|e| e.to_string())?;
                let rows = stmt.query_map([&message_id], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map_err(|e| e.to_string())?;
                cached_previews = rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?;
            }
            conn.execute(
                "DELETE FROM attachments WHERE message_id = ?1",
                [&message_id],
            ).map_err(|e| e.to_string())?;
            for att in &input.attachments {
                let previous = previous_attachment(att);
                let previous_inline = previous.filter(|entry| {
                    att.content_id.as_ref().is_none_or(|cid| entry.5.as_ref() == Some(cid))
                });
                conn.execute(
                    r#"
                    INSERT INTO attachments (
                        id, message_id, filename, mime_type, size, is_inline,
                        content_id, local_path, preview_data_url
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                    "#,
                    params![
                        att.id,
                        message_id,
                        att.filename,
                        att.mime_type,
                        att.size,
                        att.is_inline as i64,
                        att.content_id.as_ref().or_else(|| previous_inline.and_then(|entry| entry.5.as_ref())),
                        att.local_path.as_ref().or_else(|| previous.and_then(|entry| entry.2.as_ref())),
                        att.preview_data_url.as_ref().or_else(|| previous_inline.and_then(|_| cached_previews.get(&att.id))),
                    ],
                ).map_err(|e| e.to_string())?;
            }
        }

        conn.execute(
            "INSERT OR IGNORE INTO search_keys(message_id) VALUES (?1)",
            [&message_id],
        )
        .map_err(|e| e.to_string())?;

        conn.execute(
            r#"
            INSERT OR REPLACE INTO message_search (
                rowid, message_id, thread_id, account_id, subject, sender, recipients, snippet, body
            ) SELECT k.id, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8
              FROM search_keys k WHERE k.message_id=?1 AND NOT EXISTS (
                SELECT 1 FROM message_search s WHERE s.rowid=k.id AND s.message_id IS ?1
                  AND s.thread_id IS ?2 AND s.account_id IS ?3 AND s.subject IS ?4
                  AND s.sender IS ?5 AND s.recipients IS ?6 AND s.snippet IS ?7 AND s.body IS ?8
              )
            "#,
            params![
                message_id,
                thread_id,
                input.account_id,
                fts_subject,
                fts_sender,
                fts_recipients,
                fts_snippet,
                fts_body,
            ],
        )
        .map_err(|e| e.to_string())?;

        // Replace exactly one moved UID in the same transaction as the new copy.
        // Readers see one message throughout, even across multiple FETCH batches.
        if let Some((source, _)) = &moved {
            retire_moved_source(conn, source, &message_id, &thread_id)?;
        }

        // Update contacts table for autocomplete
        if previous.is_none() && moved.is_none() && !input.from.email.is_empty() && !input.is_sent {
            conn.execute(
                r#"
                INSERT INTO contacts (email, name, received_count, last_used_at)
                VALUES (?1, ?2, 1, ?3)
                ON CONFLICT(email) DO UPDATE SET
                    name = CASE WHEN excluded.name != '' THEN excluded.name ELSE contacts.name END,
                    received_count = contacts.received_count + 1,
                    last_used_at = MAX(contacts.last_used_at, excluded.last_used_at)
                "#,
                params![input.from.email.to_lowercase(), input.from.name, input.date],
            )
            .map_err(|e| e.to_string())?;
        }
        if previous.is_none() && moved.is_none() && input.is_sent {
            for r in &input.to {
                if !r.email.is_empty() {
                    conn.execute(
                        r#"
                        INSERT INTO contacts (email, name, sent_count, last_used_at)
                        VALUES (?1, ?2, 1, ?3)
                        ON CONFLICT(email) DO UPDATE SET
                            name = CASE WHEN excluded.name != '' THEN excluded.name ELSE contacts.name END,
                            sent_count = contacts.sent_count + 1,
                            last_used_at = MAX(contacts.last_used_at, excluded.last_used_at)
                        "#,
                        params![r.email.to_lowercase(), r.name, input.date],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }

        // Record RFC references
        record_references(
            &conn,
            &input.account_id,
            &thread_id,
            &input.rfc_message_id,
            &input.in_reply_to,
            &input.references_header,
        )?;

        if input
            .id
            .starts_with(&format!("{}:gmail:", input.account_id))
        {
            conn.execute(
                "DELETE FROM message_labels WHERE message_id=?1",
                [&message_id],
            )
            .map_err(|e| e.to_string())?;
            for label in &input.labels {
                conn.execute(
                    "INSERT OR IGNORE INTO message_labels(message_id,label) VALUES (?1,?2)",
                    params![message_id, label],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        conn.execute("DELETE FROM pending_body_refresh WHERE message_id=?1", [&message_id])
            .map_err(|e| e.to_string())?;
        if !input.is_draft {
            let assessed: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM security_analyses WHERE message_id=?1)",
                [&message_id],
                |r| r.get(0),
            ).map_err(|e| e.to_string())?;
            if !assessed {
                let known_correspondent =
                    is_known_correspondent(conn, &input.account_id, &input.from.email)?;
                let msg_detail = MessageDetail {
                    id: message_id.clone(),
                    thread_id: thread_id.clone(),
                    account_id: input.account_id.clone(),
                    remote_uid: input.remote_uid,
                    rfc_message_id: input.rfc_message_id.clone(),
                    subject: input.subject.clone(),
                    snippet: input.snippet.clone(),
                    from: input.from.clone(),
                    to: input.to.clone(),
                    cc: input.cc.clone(),
                    bcc: input.bcc.clone(),
                    reply_to: Some(input.reply_to.clone()),
                    date: input.date,
                    is_unread: input.is_unread,
                    is_starred: input.is_starred,
                    is_answered: input.is_answered,
                    is_sent: input.is_sent,
                    is_draft: input.is_draft,
                    is_spam: input.is_spam,
                    body_version: Some(1),
                    html_body: input.html_body.clone(),
                    text_body: input.text_body.clone(),
                    tracker_count: 0,
                    tracker_vendors: Vec::new(),
                    otp_code,
                    list_unsubscribe: input.list_unsubscribe.clone(),
                    list_unsubscribe_post: input.list_unsubscribe_post.clone(),
                    attachments: input
                        .attachments
                        .iter()
                        .map(|att| AttachmentInfo {
                            id: att.id.clone(),
                            message_id: message_id.clone(),
                            filename: att.filename.clone(),
                            mime_type: att.mime_type.clone(),
                            size: att.size,
                            is_inline: att.is_inline,
                            content_id: att.content_id.clone(),
                            local_path: None,
                            preview_data_url: None,
                        })
                        .collect(),
                    local_state: input.local_state.clone(),
                    security_analysis: None,
                };
                let (verdict, trackers) = crate::security::analyze_and_scan_trackers(
                    &msg_detail,
                    Default::default(),
                    crate::security::AnalysisContext {
                        known_correspondent,
                    },
                );
                if previous.is_some() || trackers.count != 0 || !trackers.vendors.is_empty() {
                    conn.execute(
                        "UPDATE messages SET tracker_count=?2,tracker_vendors_json=?3 WHERE id=?1",
                        params![
                            message_id,
                            trackers.count,
                            serde_json::to_string(&trackers.vendors).map_err(|e| e.to_string())?
                        ],
                    )
                    .map_err(|e| e.to_string())?;
                }
                store_analysis(conn, &verdict)?;
            }
        }
        // Fresh, unlabelled inbox additions only contribute to the final aggregate.
        // Keep updates, moves and label/archival transitions on the immediate path.
        if let Some(threads) = incoming {
            if previous.is_none() && input.in_inbox && input.labels.is_empty()
                && !input.is_trash && !input.is_spam && !input.is_sent && !input.is_draft
            {
                threads.insert(thread_id.clone());
                return Ok((thread_id, None, arrival));
            }
            threads.remove(&thread_id);
        }
        recompute_thread_aggregates(conn, &thread_id, &input.labels)?;
        // A new message changes what the decision model's conclusion about the conversation
        // refers to (and a reply of the user's own settles "needs a reply").
        triage::refresh_thread_triage(conn, &thread_id)?;

        let previous_thread = previous.map(|(_, old)| old).filter(|old| old != &thread_id);
        if let Some(old) = &previous_thread {
            recompute_thread_aggregates(conn, old, &[])?;
            triage::refresh_thread_triage(conn, old)?;
        }
        Ok((thread_id, previous_thread, arrival))
    }

    pub fn save_local_draft(
        &self,
        input: UpsertMessageInput,
        request: &ComposeRequest,
        send_at: Option<i64>,
    ) -> Result<(), String> {
        self.save_local_draft_checked(input, request, send_at, DraftWrite::Upsert)
    }

    pub(crate) fn save_local_draft_checked(
        &self,
        input: UpsertMessageInput,
        request: &ComposeRequest,
        send_at: Option<i64>,
        write: DraftWrite<'_>,
    ) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        let id = input.id.clone();
        let valid = match write {
            DraftWrite::Upsert | DraftWrite::Autosave(_) | DraftWrite::SentCopy | DraftWrite::ServerFiledSent => true,
            DraftWrite::Create => !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1)",
                [&id],
                |row| row.get::<_, bool>(0),
            ).map_err(|e| e.to_string())?,
            DraftWrite::Update(expected) => tx.query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM draft_payloads d JOIN messages m ON m.id=d.message_id
                    WHERE m.id=?1 AND m.account_id=?2 AND m.is_draft=1 AND m.is_trash=0
                      AND d.state='draft' AND d.request=?3
                 )",
                params![id, input.account_id, expected],
                |row| row.get::<_, bool>(0),
            ).map_err(|e| e.to_string())?,
        };
        if !valid {
            return Err("草稿已变更，请刷新后重试".into());
        }
        let state = if !input.is_draft {
            "sent"
        } else if send_at.is_some() {
            "queued"
        } else {
            "draft"
        };
        let locked:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM draft_payloads WHERE message_id=?1 AND state IN ('sending','queued','uncertain'))",
            [&id],|r|r.get(0)).map_err(|e|e.to_string())?;
        if locked {
            return Err("邮件已进入发送流程，请先查看发送状态".into());
        }
        if matches!(write, DraftWrite::SentCopy | DraftWrite::ServerFiledSent) && tx.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM message_references r JOIN messages m ON m.thread_id=r.thread_id
                WHERE r.account_id=?1 AND r.reference_id=?2 AND m.account_id=?1 AND m.rfc_message_id=?3
                  AND m.remote_uid IS NOT NULL AND m.is_sent=1 AND m.is_trash=0
                UNION ALL SELECT 1 FROM messages WHERE id=?4 AND account_id=?1 AND remote_uid IS NOT NULL
             )",
            params![input.account_id, input.rfc_message_id.trim_matches(['<', '>']), input.rfc_message_id, id],
            |row| row.get::<_, bool>(0),
        ).map_err(|err| err.to_string())? {
            // A server-filed SMTP copy can arrive first, without envelope-only Bcc.
            if !input.bcc.is_empty() {
                tx.execute(
                    "UPDATE messages SET bcc_json=?1 WHERE id=?2 AND account_id=?3
                     AND remote_uid IS NOT NULL AND is_sent=1 AND bcc_json='[]'",
                    params![serde_json::to_string(&input.bcc).map_err(|e| e.to_string())?, id, input.account_id],
                ).map_err(|e| e.to_string())?;
            }
            return tx.commit().map_err(|e| e.to_string());
        }
        let payload = serde_json::to_string(request).map_err(|e| e.to_string())?;
        if input.is_draft {
            let unchanged = state == "draft" && drafts::matches_saved(&tx, &input.account_id, &id, &payload)?;
            // A manual save or close must release an identical autosave too.
            if let DraftWrite::Autosave(token) = write {
                tx.execute("INSERT OR REPLACE INTO draft_quiet(message_id,token) VALUES(?1,?2)",
                    params![id, token.to_string()]).map_err(|e| e.to_string())?;
            } else {
                tx.execute("DELETE FROM draft_quiet WHERE message_id=?1", [&id]).map_err(|e| e.to_string())?;
                drafts::resume_edited(&tx, &input.account_id, &id, unchanged)?;
            }
            if unchanged {
                return tx.commit().map_err(|e| e.to_string());
            }
            drafts::queue(&tx, &input.account_id, &id)?;
        }
        let (thread, _, _) = Self::write_message(&tx, input)?;
        tx.execute("INSERT INTO draft_payloads(message_id,request,state,send_at) VALUES (?1,?2,?3,?4)
            ON CONFLICT(message_id) DO UPDATE SET request=excluded.request,state=excluded.state,send_at=excluded.send_at,error=NULL",
            params![id, payload, state, send_at]).map_err(|e| e.to_string())?;
        if matches!(write, DraftWrite::SentCopy) {
            enqueue_mutation(&tx, &request.account_id, MutationOpPayload {
                thread_id: thread,
                action: SAVE_SENT_COPY.into(),
                message_id: Some(id),
                ..Default::default()
            })?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub(crate) fn sent_copy(&self, account_id: &str, id: &str) -> Result<Option<SentCopy>, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        let row: Option<(String, String, String, String, i64)> = conn.query_row(
            "SELECT d.request,m.from_name,m.from_email,m.rfc_message_id,m.date
             FROM draft_payloads d JOIN messages m ON m.id=d.message_id
             WHERE m.id=?1 AND m.account_id=?2 AND d.state='sent'
               AND m.is_sent=1 AND m.is_trash=0 AND m.remote_uid IS NULL",
            params![id, account_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        ).optional().map_err(|e| e.to_string())?;
        row.map(|(request, name, email, rfc_message_id, date)| {
            Ok(SentCopy {
                request: serde_json::from_str(&request).map_err(|e| e.to_string())?,
                sender: Participant { name, email },
                rfc_message_id,
                date,
            })
        }).transpose()
    }

    pub fn draft_request(&self, id: &str) -> Result<Option<ComposeRequest>, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        let stored: Option<String> = conn
            .query_row(
                "SELECT request FROM draft_payloads WHERE message_id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        stored
            .map(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
            .transpose()
    }

    pub fn edit_draft(
        &self,
        id: &str,
        confirm_uncertain: bool,
    ) -> Result<Option<ComposeRequest>, String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT state,request FROM draft_payloads WHERE message_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((state, json)) = row else {
            return Ok(None);
        };
        if state == "sending" || state == "uncertain" && !confirm_uncertain {
            return Err("请先在已发送中核对这封邮件".into());
        }
        tx.execute(
            "UPDATE draft_payloads SET state='draft',send_at=NULL,error=NULL WHERE message_id=?1",
            [id],
        )
        .map_err(|e| e.to_string())?;
        tx.execute("UPDATE messages SET local_state=NULL WHERE id=?1", [id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        serde_json::from_str(&json)
            .map(Some)
            .map_err(|e| e.to_string())
    }

    pub fn next_delivery_at(&self) -> Result<Option<i64>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT MIN(send_at) FROM draft_payloads WHERE state='queued'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())
    }

    pub fn undo_scheduled_delivery(
        &self,
        id: &str,
        now: i64,
    ) -> Result<Option<ComposeRequest>, String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        let request: Option<String> = tx
            .query_row(
                "UPDATE draft_payloads SET state='draft',send_at=NULL,error=NULL
                 WHERE message_id=?1 AND state='queued' AND send_at>?2 RETURNING request",
                params![id, now],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some(request) = request else {
            return Ok(None);
        };
        let draft = serde_json::from_str(&request).map_err(|e| e.to_string())?;
        tx.execute("UPDATE messages SET local_state=NULL WHERE id=?1", [id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Some(draft))
    }

    pub fn claim_delivery(&self, now: i64) -> Result<Option<(String, ComposeRequest)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let row:Option<(String,String)>=conn.query_row("UPDATE draft_payloads SET state='sending' WHERE message_id=(
            SELECT message_id FROM draft_payloads WHERE state='queued' AND send_at<=?1 ORDER BY send_at LIMIT 1)
            RETURNING message_id,request",[now],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(|e|e.to_string())?;
        row.map(|(id, json)| {
            serde_json::from_str(&json)
                .map(|req| (id, req))
                .map_err(|e| e.to_string())
        })
        .transpose()
    }

    pub fn recover_deliveries(&self) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute("UPDATE messages SET local_state='uncertain' WHERE id IN (SELECT message_id FROM draft_payloads WHERE state='sending')",[]).map_err(|e|e.to_string())?;
        tx.execute(
            "UPDATE draft_payloads SET state='uncertain' WHERE state='sending'",
            [],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn finish_delivery(&self, id: &str, resp: &SendResponse) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        if resp.outcome == SendOutcome::Sent {
            let thread: String = tx
                .query_row(
                    "DELETE FROM messages WHERE id=?1 AND is_draft=1 RETURNING thread_id",
                    [id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            recompute_thread_aggregates(&tx, &thread, &[])?;
        } else {
            let state = if resp.outcome == SendOutcome::Uncertain {
                "uncertain"
            } else {
                "failed"
            };
            tx.execute(
                "UPDATE draft_payloads SET state=?2,error=?3 WHERE message_id=?1",
                params![id, state, resp.detail],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "UPDATE messages SET local_state=?2 WHERE id=?1",
                params![id, state],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn legacy_imap_uids(&self, folder: &str, epoch: i64) -> Result<BTreeSet<u32>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt=conn.prepare("SELECT remote_uid FROM messages WHERE folder_id=?1 AND uid_validity=?2
          AND remote_uid IS NOT NULL AND (reply_to_json IS NULL OR id IN (SELECT message_id FROM pending_body_refresh)
              OR (NOT COALESCE(provider_msg_id GLOB 'gmail-imap:*',0)
                  AND provider_msg_id IS NOT (folder_id||':'||uid_validity||':'||remote_uid)))").map_err(|e|e.to_string())?;
        let rows = stmt
            .query_map(params![folder, epoch], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }

    pub fn pending_gmail_bodies(&self, account: &str) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        // CROSS JOIN fixes the order: start from the short list of waiting bodies. Left to
        // itself SQLite walked every message of the account to look each one up in a list
        // that is normally empty, on every sync.
        let mut query = conn.prepare("SELECT m.provider_msg_id FROM pending_body_refresh p
            CROSS JOIN messages m ON m.id=p.message_id WHERE m.account_id=?1
              AND instr(m.id,m.account_id||':gmail:')=1 AND m.provider_msg_id IS NOT NULL
            ORDER BY m.date DESC LIMIT 32").map_err(|e| e.to_string())?;
        let rows = query.query_map([account], |row| row.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())
    }

    pub fn imap_message_count(&self, folder: &str, epoch: i64) -> Result<usize, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare_cached(
                "SELECT COUNT(*) FROM messages
                 WHERE folder_id=?1 AND uid_validity=?2 AND remote_uid IS NOT NULL",
            )
            .map_err(|e| e.to_string())?;
        let count: i64 = stmt
            .query_row(params![folder, epoch], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        Ok(count.max(0) as usize)
    }

    pub fn imap_flags(
        &self,
        folder: &str,
        epoch: i64,
    ) -> Result<HashMap<u32, (bool, bool, bool, bool)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare_cached(
                "SELECT remote_uid,is_unread,is_starred,is_draft,is_answered FROM messages
            WHERE folder_id=?1 AND uid_validity=?2 AND remote_uid IS NOT NULL",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![folder, epoch], |r| {
                Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }

    pub fn imap_gmail_ids(&self, folder: &str, epoch: i64) -> Result<HashMap<u32, String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare(
            "SELECT remote_uid,provider_msg_id FROM messages
             WHERE folder_id=?1 AND uid_validity=?2 AND remote_uid IS NOT NULL
               AND provider_msg_id GLOB 'gmail-imap:*'",
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![folder, epoch], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())
    }

    pub fn finish_imap_folder(
        &self,
        folder: &str,
        epoch: i64,
        next: i64,
        vanished: &[u32],
        flags: &[(u32, (bool, bool, bool, bool))],
        gmail_ids: &[(u32, String)],
    ) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut threads = BTreeSet::new();
        // A reset invalidates source UIDs, but a receipt belongs to the
        // destination's epoch. Keep the source until FETCH binds that copy.
        tx.execute(
            "UPDATE imap_folder_moves SET source_gone=1
             WHERE message_id IN (SELECT id FROM messages WHERE folder_id=?1 AND uid_validity IS NOT ?2)
               AND ((target_folder_id=?1 AND target_epoch=?2)
                 OR (target_folder_id<>?1 AND target_uid>0 AND target_epoch>0))",
            params![folder, epoch],
        ).map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare(
                    "DELETE FROM messages WHERE folder_id=?1 AND remote_uid IS NOT NULL
                AND uid_validity IS NOT ?2 AND NOT EXISTS (
                    SELECT 1 FROM imap_folder_moves h WHERE h.message_id=messages.id
                    AND h.source_gone=1 AND (h.target_folder_id<>?1 OR h.target_epoch=?2))
                RETURNING thread_id",
                )
                .map_err(|e| e.to_string())?;
            for t in stmt
                .query_map(params![folder, epoch], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?
            {
                threads.insert(t.map_err(|e| e.to_string())?);
            }
        }
        // A pull started after MOVE but before its inverse sees neither the old
        // UID nor the returning one. Keep only the exact copies still in flight.
        let returning = if vanished.is_empty() {
            HashSet::new()
        } else {
            let mut stmt = tx.prepare_cached(
                "SELECT json_extract(r.value,'$[1]') FROM folders f
                 JOIN pending_ops p ON p.account_id=f.account_id AND p.state='pending'
                 JOIN json_each(p.payload_json,'$.remote_uids') r ON json_extract(r.value,'$[0]')=f.remote_name
                 JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=f.remote_name AND v.value=?2
                 WHERE f.id=?1 AND json_extract(p.payload_json,'$.action') IN ('notSpam','restore','unarchive','move')"
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map(params![folder, epoch], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<HashSet<_>>>().map_err(|e| e.to_string())?
        };
        // Ordinary outbound moves can be rediscovered under a new thread ID.
        // Retain a placeholder when its local data or a follow-up still needs it.
        let mut hold_move = tx.prepare_cached(
            "UPDATE imap_folder_moves SET source_gone=1 WHERE message_id=(
                SELECT id FROM messages WHERE folder_id=?1 AND uid_validity=?2 AND remote_uid=?3)
             AND (target_uid>0 OR EXISTS(SELECT 1 FROM folders WHERE id=target_folder_id AND role NOT IN ('archive','trash'))
               OR EXISTS(SELECT 1 FROM folders WHERE id=?1 AND role IN ('archive','label'))
               OR EXISTS(SELECT 1 FROM mail_todo_scans s WHERE s.message_id=imap_folder_moves.message_id)
               OR EXISTS(SELECT 1 FROM mailbox_returns h WHERE h.message_id=imap_folder_moves.message_id)
               OR EXISTS(SELECT 1 FROM messages m JOIN pending_ops p ON p.account_id=m.account_id
                    AND p.slot_key='thread:'||m.thread_id WHERE m.id=imap_folder_moves.message_id
                    AND (p.state IN ('pending','failed') OR (p.state='review' AND
                         (instr(p.last_error,?4)=1 OR p.last_error IN (?5,?6))))))"
        ).map_err(|e| e.to_string())?;
        let mut checkpoint = next;
        for uid in vanished {
            if hold_move.execute(params![folder, epoch, uid, crate::mail::sync::FLAG_RETRIES_EXHAUSTED,
                crate::mail::imap::MOVED_UID_MISSING, crate::mail::imap::ARCHIVED_NOT_FOUND]).map_err(|e| e.to_string())? != 0 {
                continue;
            }
            if returning.contains(&i64::from(*uid)) {
                // Force the next pull to reconcile even a windowed folder.
                checkpoint = 0;
                continue;
            }
            if let Some(t)=tx.query_row("DELETE FROM messages WHERE folder_id=?1 AND uid_validity=?2 AND remote_uid=?3 RETURNING thread_id",
                params![folder,epoch,uid],|r|r.get::<_,String>(0)).optional().map_err(|e|e.to_string())? {threads.insert(t);}
        }
        drop(hold_move);
        // Flags changed here but not yet sent keep their local value: the server's is older.
        let queued = if flags.is_empty() { HashMap::new() } else { queued_imap_flags(&tx, folder, epoch)? };
        for (uid, (unread, starred, draft, answered)) in flags {
            let held = queued.get(&i64::from(*uid)).copied().unwrap_or_default();
            if let Some(t) = tx
                .query_row(
                    "UPDATE messages SET is_unread=CASE WHEN ?8 THEN is_unread ELSE ?4 END,
                    is_starred=CASE WHEN ?9 THEN is_starred ELSE ?5 END,is_draft=?6,is_answered=?7
                WHERE folder_id=?1 AND uid_validity=?2 AND remote_uid=?3 RETURNING thread_id",
                    params![folder, epoch, uid, unread, starred, draft, answered, held.unread, held.starred],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
            {
                threads.insert(t);
            }
        }
        if !gmail_ids.is_empty() {
            let mut update = tx.prepare(
                "UPDATE messages SET provider_msg_id=?4
                 WHERE folder_id=?1 AND uid_validity=?2 AND remote_uid=?3
                   AND provider_msg_id IS NOT ?4 RETURNING thread_id",
            ).map_err(|e| e.to_string())?;
            for (uid, key) in gmail_ids {
                if let Some(thread) = update.query_row(params![folder, epoch, uid, key], |r| r.get(0))
                    .optional().map_err(|e| e.to_string())? {
                    threads.insert(thread);
                }
            }
        }
        tx.execute(
            "UPDATE folders SET uid_validity=?1,uid_next=?2 WHERE id=?3",
            params![epoch, checkpoint, folder],
        )
        .map_err(|e| e.to_string())?;
        let settled: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pending_ops p JOIN folders f ON f.account_id=p.account_id
                WHERE f.id=?1 AND p.state='settled'
                  AND (p.last_error=?2 OR EXISTS (SELECT 1 FROM json_each(p.payload_json,'$.await_checkpoint') WHERE key=f.id)))",
            params![folder, crate::mail::imap::MOVE_OUTCOME_UNKNOWN], |r| r.get(0),
        ).map_err(|e| e.to_string())?;
        if settled {
            threads.extend(restore_review_sources(&tx, None, Some(folder))?);
            tx.execute(
                "UPDATE pending_ops AS p SET payload_json=json_set(payload_json,'$.await_checkpoint',
                    (SELECT json_group_object(key,value) FROM json_each(p.payload_json,'$.await_checkpoint') WHERE key<>?1))
                 WHERE state='settled' AND EXISTS (SELECT 1 FROM json_each(p.payload_json,'$.await_checkpoint') WHERE key=?1)",
                [folder],
            ).map_err(|e| e.to_string())?;
            // Keep the complete source set until reconciliation has also
            // seen the destination. Either folder can be pulled first.
        }
        for t in &threads {
            recompute_thread_aggregates(&tx, t, &[])?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.record_sync_threads(&threads);
        Ok(())
    }

    pub fn remote_ids(
        &self,
        account: &str,
        folder: Option<&str>,
        kind: &str,
    ) -> Result<std::collections::HashSet<String>, String> {
        self.remote_ids_since(account, folder, kind, None)
    }

    /// `remote_ids`, limited to mail dated `since` (milliseconds) or later when given: what a
    /// listing limited to a download range is expected to contain.
    pub fn remote_ids_since(
        &self,
        account: &str,
        folder: Option<&str>,
        kind: &str,
        since: Option<i64>,
    ) -> Result<std::collections::HashSet<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt=conn.prepare("SELECT provider_msg_id FROM messages WHERE account_id=?1 AND (?2 IS NULL OR folder_id=?2)
            AND (instr(id,account_id || ':' || ?3 || ':')=1 OR
                 ((id LIKE 'draft:%' OR instr(id,account_id||':draft:')=1) AND provider_msg_id<>id AND remote_uid IS NULL)) AND provider_msg_id IS NOT NULL
            AND (?4 IS NULL OR date>=?4)").map_err(|e|e.to_string())?;
        let rows = stmt
            .query_map(params![account, folder, kind, since], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }

    pub fn remove_remote_message(
        &self,
        account: &str,
        provider_id: &str,
        folder: Option<&str>,
    ) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        let thread: Option<String> = tx
            .query_row(
                "DELETE FROM messages WHERE account_id=?1 AND provider_msg_id=?2
             AND (?3 IS NULL OR folder_id=?3) RETURNING thread_id",
                params![account, provider_id, folder],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(thread) = &thread {
            recompute_thread_aggregates(&tx, thread, &[])?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.record_sync_threads(thread.as_ref());
        Ok(())
    }

    pub fn list_threads(
        &self,
        account_id: Option<&str>,
        folder_role: &str,
        folder_id: Option<&str>,
        only_unread: bool,
        has_attachment: bool,
        limit: i64,
        before: Option<&ThreadCursor>,
    ) -> Result<Vec<ThreadSummary>, String> {
        self.list_threads_triaged(
            account_id, folder_role, folder_id, only_unread, has_attachment, limit, before, None,
        )
    }

    /// `list_threads`, optionally narrowed to conversations that need a reply or belong to
    /// one category (what the decision model concluded; see `db::triage`).
    #[allow(clippy::too_many_arguments)]
    pub fn list_threads_triaged(
        &self,
        account_id: Option<&str>,
        folder_role: &str,
        folder_id: Option<&str>,
        only_unread: bool,
        has_attachment: bool,
        limit: i64,
        before: Option<&ThreadCursor>,
        triage: Option<&triage::TriageFilter>,
    ) -> Result<Vec<ThreadSummary>, String> {
        self.list_thread_rows(account_id, folder_role, folder_id, only_unread, has_attachment, limit, before, triage, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn list_thread_rows(
        &self, account_id: Option<&str>, folder_role: &str, folder_id: Option<&str>,
        only_unread: bool, has_attachment: bool, limit: i64, before: Option<&ThreadCursor>,
        triage: Option<&triage::TriageFilter>, ids: Option<&[String]>,
    ) -> Result<Vec<ThreadSummary>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let (sql, bind_values) = thread_list_query_triaged(
            account_id, folder_role, folder_id, only_unread, has_attachment, limit, before, triage, ids,
        );
        let only_spam = i64::from(folder_role == "spam");

        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let params_refs: Vec<&dyn rusqlite::ToSql> =
            bind_values.iter().map(|v| v as &dyn rusqlite::ToSql).collect();

        let rows = stmt
            .query_map(params_refs.as_slice(), map_thread_row)
            .map_err(|e| e.to_string())?;

        let mut out = Vec::new();
        for r in rows {
            let mut summary = r.map_err(|e| e.to_string())?;
            if only_spam == 1 {
                summary.is_spam = true;
            }
            out.push(summary);
        }
        Ok(out)
    }

    /// The plan SQLite chose for a statement on the connection the window reads from.
    #[cfg(test)]
    pub(crate) fn query_plan(&self, sql: &str, values: &[rusqlite::types::Value]) -> Vec<String> {
        let conn = self.read.lock().unwrap();
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let params: Vec<&dyn rusqlite::ToSql> = values.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
        let rows = stmt.query_map(params.as_slice(), |r| r.get::<_, String>(3)).unwrap();
        rows.collect::<rusqlite::Result<_>>().unwrap()
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn thread_list_plan(
        &self,
        account_id: Option<&str>,
        folder_role: &str,
        folder_id: Option<&str>,
        only_unread: bool,
    ) -> Vec<String> {
        let (sql, values) = thread_list_query(account_id, folder_role, folder_id, only_unread, false, 151, None);
        self.query_plan(&sql, &values)
    }
}

/// The statement behind a thread list and the values it is run with.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn thread_list_query(
    account_id: Option<&str>,
    folder_role: &str,
    folder_id: Option<&str>,
    only_unread: bool,
    has_attachment: bool,
    limit: i64,
    before: Option<&ThreadCursor>,
) -> (String, Vec<rusqlite::types::Value>) {
    thread_list_query_triaged(
        account_id, folder_role, folder_id, only_unread, has_attachment, limit, before, None, None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn thread_list_query_triaged(
    account_id: Option<&str>,
    folder_role: &str,
    folder_id: Option<&str>,
    only_unread: bool,
    has_attachment: bool,
    limit: i64,
    before: Option<&ThreadCursor>,
    triage: Option<&triage::TriageFilter>,
    ids: Option<&[String]>,
) -> (String, Vec<rusqlite::types::Value>) {
        let sent = folder_role == "sent";
        let (mut conditions, mut bind_values) =
            thread_scope_filter(account_id, folder_role, folder_id, only_unread, has_attachment);
        match triage {
            Some(triage::TriageFilter::NeedsReply) => {
                conditions.push("t.triage_reply >= ?".to_string());
                bind_values.push(triage::REPLY_THRESHOLD.into());
            }
            Some(triage::TriageFilter::Category(category)) => {
                conditions.push("t.triage_category = ?".to_string());
                bind_values.push(category.clone().into());
            }
            None => {}
        }

        let only_spam = i64::from(folder_role == "spam");
        let archived = if folder_role == "archive" { "1" } else { "t.is_archived" };
        let (subject, snippet, people, date, count, unread, message_join) = if only_spam == 1 {
            (
                "ms.subject", "ms.snippet",
                "json_array(json_object('name',ms.from_name,'email',ms.from_email))",
                "ms.date",
                "(SELECT count(*) FROM messages m WHERE m.thread_id=t.id AND m.is_spam=1 AND m.is_trash=0)",
                "EXISTS(SELECT 1 FROM messages m WHERE m.thread_id=t.id AND m.is_spam=1 AND m.is_trash=0 AND m.is_unread=1)",
                "JOIN messages ms ON ms.id=(
                    SELECT id FROM messages m WHERE m.thread_id=t.id AND m.is_spam=1 AND m.is_trash=0
                    ORDER BY date DESC,rowid DESC LIMIT 1
                )",
            )
        } else if sent {
            (
                "ms.subject", "ms.snippet",
                "CASE WHEN ms.to_json!='[]' THEN ms.to_json WHEN ms.cc_json!='[]' THEN ms.cc_json
                      WHEN ms.bcc_json!='[]' THEN ms.bcc_json
                      ELSE json_array(json_object('name',ms.from_name,'email',ms.from_email)) END",
                "t.last_sent_date", "t.message_count", "t.is_unread",
                "JOIN messages ms ON ms.id=t.last_sent_message_id",
            )
        } else {
            ("t.subject", "t.snippet", "t.participants_json", "t.last_date",
             "t.message_count", "t.is_unread", "")
        };
        if let Some(ids) = ids {
            conditions.push("t.id IN (SELECT value FROM json_each(?))".into());
            bind_values.push(serde_json::to_string(ids).expect("string array").into());
        }
        if let Some(cursor) = before {
            conditions.push(format!("({date}, t.id) < (?, ?)"));
            bind_values.push(cursor.last_date.into());
            bind_values.push(cursor.id.clone().into());
        }
        let where_clause = if conditions.is_empty() { "1=1".to_owned() } else { conditions.join(" AND ") };
        let sql = format!(
            r#"
            SELECT t.id, t.account_id, a.color, a.email, {subject}, {snippet},
                   {people}, {date} AS display_date, {count}, {unread},
                   t.is_starred, t.is_important, t.in_inbox, {archived}, t.is_trash,
                   (t.is_spam OR {only_spam}), t.is_sent, t.is_draft, t.snooze_until, t.has_attachments,
                   t.tracker_count, t.otp_code, t.labels_json, t.folder_id,
                   (SELECT sa.risk_level FROM security_analyses sa
                    JOIN messages m2 ON m2.id = sa.message_id
                    WHERE m2.thread_id = t.id AND m2.is_spam = {only_spam}
                    ORDER BY CASE sa.risk_level WHEN 'danger' THEN 2 WHEN 'caution' THEN 1 ELSE 0 END DESC, sa.score DESC LIMIT 1) AS security_risk, t.is_answered, t.triage_reply, t.triage_category
            FROM threads t
            JOIN accounts a ON a.id = t.account_id
            {message_join}
            WHERE {where_clause}
            ORDER BY display_date DESC, t.id DESC
            LIMIT ?
            "#
        );
        bind_values.push(limit.into());
        (sql, bind_values)
}

impl Database {
    pub fn get_thread_detail(&self, thread_id: &str) -> Result<Option<ThreadDetail>, String> {
        self.read_thread_detail(thread_id, None, false)
    }

    pub fn get_thread_view(&self, thread_id: &str, spam: bool) -> Result<Option<ThreadDetail>, String> {
        self.read_thread_detail(thread_id, Some(spam), true)
    }

    fn read_thread_detail(
        &self,
        thread_id: &str,
        spam: Option<bool>,
        overview: bool,
    ) -> Result<Option<ThreadDetail>, String> {
        let guard = self.quick.lock().map_err(|e| e.to_string())?;
        // One snapshot for the summary, the messages and their attachments, even while a
        // sync commits in between.
        let conn = guard.unchecked_transaction().map_err(|e| e.to_string())?;

        let summary: Option<ThreadSummary> = conn
            .query_row(
                r#"
                SELECT t.id, t.account_id, a.color, a.email, t.subject, t.snippet,
                       t.participants_json, t.last_date, t.message_count, t.is_unread,
                       t.is_starred, t.is_important, t.in_inbox, t.is_archived, t.is_trash,
                       t.is_spam, t.is_sent, t.is_draft, t.snooze_until, t.has_attachments,
                       t.tracker_count, t.otp_code, t.labels_json, t.folder_id,
                       (SELECT sa.risk_level FROM security_analyses sa
                        JOIN messages m2 ON m2.id = sa.message_id
                        WHERE m2.thread_id = t.id AND (?2 IS NULL OR m2.is_spam=?2)
                        ORDER BY CASE sa.risk_level WHEN 'danger' THEN 2 WHEN 'caution' THEN 1 ELSE 0 END DESC, sa.score DESC LIMIT 1) AS security_risk, t.is_answered, t.triage_reply, t.triage_category
                FROM threads t
                JOIN accounts a ON a.id = t.account_id
                WHERE t.id = ?1
                "#,
                params![thread_id, spam],
                map_thread_row,
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let Some(mut summary) = summary else {
            return Ok(None);
        };

        let mut msg_stmt = conn.prepare_cached(&format!(
            "{MESSAGE_SELECT} WHERE m.thread_id = ?1 AND (?2 IS NULL OR (m.is_spam=?2 AND (?2=0 OR m.is_trash=0)))
             AND NOT (m.is_draft=1 AND m.is_trash=1 AND (SELECT is_trash FROM threads WHERE id=?1)=0)
             AND {DISPLAY_GMAIL_COPY}
             ORDER BY m.date ASC, m.rowid ASC"
        )).map_err(|e| e.to_string())?;
        let msg_rows = msg_stmt.query_map(params![thread_id, spam, overview], map_message)
            .map_err(|e| e.to_string())?;

        let mut messages = msg_rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        if spam.is_some() && messages.is_empty() {
            return Ok(None);
        }
        if spam == Some(true) {
            summary.is_spam = true;
            summary.message_count = messages.len() as i64;
            summary.is_unread = messages.iter().any(|m| m.is_unread);
            summary.is_starred = messages.iter().any(|m| m.is_starred);
            if let Some(last) = messages.last() {
                summary.subject.clone_from(&last.subject);
                summary.snippet.clone_from(&last.snippet);
                summary.last_date = last.date;
            }
        }
        // Reading a thread stays read-only. It used to stamp `accessed_at` on every open, a
        // write nothing ever consumed, which made each open (and each refresh) a write transaction.
        let mut by_message = HashMap::<String, Vec<AttachmentInfo>>::new();
        let mut stmt=conn.prepare_cached("SELECT a.id,a.message_id,a.filename,a.mime_type,a.size,a.is_inline,a.content_id,a.local_path,
            CASE WHEN ?3 THEN NULL ELSE a.preview_data_url END
            FROM attachments a JOIN messages m ON m.id=a.message_id WHERE m.thread_id=?1
            AND (?2 IS NULL OR (m.is_spam=?2 AND (?2=0 OR m.is_trash=0))) ORDER BY a.rowid").map_err(|e|e.to_string())?;
        let attachments = stmt
            .query_map(params![thread_id, spam, overview], map_attachment)
            .map_err(|e| e.to_string())?;
        for att in attachments {
            let att = att.map_err(|e| e.to_string())?;
            by_message
                .entry(att.message_id.clone())
                .or_default()
                .push(att);
        }
        for msg in &mut messages {
            msg.attachments = by_message.remove(&msg.id).unwrap_or_default();
        }

        Ok(Some(ThreadDetail {
            summary,
            messages,
        }))
    }

    pub fn get_message_body(&self, id: &str, version: i64) -> Result<Option<MessageBody>, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let body = tx.query_row(
            "SELECT COALESCE(g.html,b.html,''),COALESCE(g.text,b.text,'') FROM messages m
             LEFT JOIN message_bodies b ON b.message_id=m.id
             LEFT JOIN gmail_message_bodies g ON g.id=b.shared_body_id
             WHERE m.id=?1 AND COALESCE(b.body_version,0)=?2 AND COALESCE(b.evicted,0)=0",
            params![id, version],
            |row| Ok(MessageBody {
                html_body: row.get(0)?,
                text_body: row.get(1)?,
                inline_previews: HashMap::new(),
            }),
        ).optional().map_err(|e| e.to_string())?;
        let Some(mut body) = body else { return Ok(None) };
        let mut stmt = tx.prepare_cached(
            "SELECT id,preview_data_url FROM attachments WHERE message_id=?1 AND preview_data_url IS NOT NULL",
        ).map_err(|e| e.to_string())?;
        let previews = stmt.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| e.to_string())?;
        body.inline_previews = previews.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?;
        Ok(Some(body))
    }

    pub fn mutate_threads(&self, req: &ThreadMutationRequest) -> Result<Vec<PendingOp>, String> {
        self.mutate_thread_scope(req, None)
    }

    pub fn mutate_thread_scope(&self, req: &ThreadMutationRequest, spam: Option<bool>) -> Result<Vec<PendingOp>, String> {
        self.mutate_thread_scope_checked(req, spam, None)
    }

    pub(crate) fn mutate_thread_scope_checked(
        &self, req: &ThreadMutationRequest, spam: Option<bool>, expected: Option<&str>,
    ) -> Result<Vec<PendingOp>, String> {
        self.mutate_with_report(req, spam, expected).map(|(ops, _)| ops)
    }

    pub(crate) fn mutate_with_report(
        &self, req: &ThreadMutationRequest, spam: Option<bool>, expected: Option<&str>,
    ) -> Result<(Vec<PendingOp>, RestoreReport), String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let conn = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        // Sync may move or delete a search hit between rendering and automatic read.
        if let Some(id) = expected {
            if req.thread_ids.len() != 1 || !conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1 AND thread_id=?2 AND is_spam=?3)",
                params![id, req.thread_ids[0], spam], |r| r.get::<_, bool>(0)
            ).map_err(|e| e.to_string())? {
                return Err("找不到原邮件".into());
            }
        }
        let mut report = RestoreReport::default();
        let (created_ops, _) = self.apply_with_held_moves(&conn, req, spam, &mut report)?;
        conn.commit().map_err(|e| e.to_string())?;
        Ok((created_ops, report))
    }

    /// Marks every unread conversation of one folder view read, beyond the loaded page. Each
    /// conversation goes through the same queue as a single "read", so the server gets it too.
    pub fn mark_scope_read(
        &self,
        account_id: Option<&str>,
        folder_role: &str,
        folder_id: Option<&str>,
        has_attachment: bool,
    ) -> Result<(Vec<PendingOp>, FolderReadResult), String> {
        let system_role = matches!(
            folder_role,
            "inbox" | "starred" | "snoozed" | "sent" | "drafts" | "archive" | "spam" | "trash" | "flow"
        );
        // Without a folder the filter would cover every conversation of the account.
        if !system_role && folder_id.is_none() {
            return Err("找不到要标为已读的文件夹".into());
        }
        let spam = folder_role == "spam";
        let (conditions, binds) =
            thread_scope_filter(account_id, folder_role, folder_id, true, has_attachment);
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        let thread_ids: Vec<String> = {
            let mut stmt = tx
                .prepare(&format!(
                    "SELECT t.id FROM threads t WHERE {} ORDER BY t.last_date DESC, t.id DESC",
                    conditions.join(" AND ")
                ))
                .map_err(|e| e.to_string())?;
            let refs: Vec<&dyn rusqlite::ToSql> =
                binds.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
            let rows = stmt
                .query_map(refs.as_slice(), |r| r.get(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?
        };
        // Exactly the messages the "read" below changes, so undo touches nothing else.
        let mut message_ids = Vec::new();
        {
            let mut stmt = tx
                .prepare(
                    "SELECT id FROM messages WHERE thread_id=?1 AND is_unread=1 AND is_spam=?2
                     ORDER BY date, rowid",
                )
                .map_err(|e| e.to_string())?;
            for tid in &thread_ids {
                let rows = stmt
                    .query_map(params![tid, spam], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                for id in rows {
                    message_ids.push(id.map_err(|e| e.to_string())?);
                }
            }
        }
        let thread_count = thread_ids.len();
        let ops = mutate_threads_in(
            &tx,
            &ThreadMutationRequest {
                thread_ids,
                action: "read".into(),
                target_folder_id: None,
                snooze_until: None,
            },
            Some(spam),
            &mut RestoreReport::default(),
        )?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok((ops, FolderReadResult { thread_count, message_ids }))
    }

    /// Undo for `mark_scope_read`: makes these messages unread again, and only them, so
    /// conversations that were partly read stay that way on the server as well.
    pub fn restore_unread(&self, message_ids: &[String]) -> Result<Vec<PendingOp>, String> {
        let guard = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = guard.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut ops = Vec::new();
        let mut threads = BTreeSet::new();
        let lookup = format!(
            "SELECT m.thread_id, m.account_id, {LOCAL_ONLY_ACCOUNT} FROM messages m
             JOIN accounts a ON a.id=m.account_id WHERE m.id=?1 AND m.is_unread=0"
        );
        for id in message_ids {
            let found: Option<(String, String, bool)> = tx
                .prepare_cached(&lookup).map_err(|e| e.to_string())?
                .query_row(
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((thread_id, account_id, local_only)) = found else {
                continue;
            };
            tx.prepare_cached("UPDATE messages SET is_unread=1 WHERE id=?1")
                .map_err(|e| e.to_string())?.execute([id])
                .map_err(|e| e.to_string())?;
            if !local_only {
                ops.push(enqueue_mutation(
                    &tx,
                    &account_id,
                    MutationOpPayload {
                        thread_id: thread_id.clone(),
                        action: "unread".into(),
                        message_id: Some(id.clone()),
                        ..Default::default()
                    },
                )?);
            }
            threads.insert(thread_id);
        }
        for thread in &threads {
            // Same rule as the thread totals: spam copies count only in all-spam threads.
            tx.prepare_cached(
                "UPDATE threads SET is_unread = EXISTS(SELECT 1 FROM messages m
                   WHERE m.thread_id=threads.id AND m.is_unread=1 AND (m.is_spam=0 OR NOT EXISTS(
                     SELECT 1 FROM messages n WHERE n.thread_id=threads.id AND n.is_spam=0)))
                 WHERE id=?1",
            ).map_err(|e| e.to_string())?.execute([thread])
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(ops)
    }

    /// Removes drafts without touching the mail they answer. With `message_id` only that
    /// draft goes; otherwise every draft of the given conversations.
    ///
    /// A draft written here is deleted (its stored request is returned so it can be saved
    /// again). A draft kept on the mail server moves to the server's Trash on its own. A
    /// conversation that is nothing but drafts goes to the Trash whole, as before.
    pub fn discard_drafts(&self, thread_ids: &[String], message_id: Option<&str>) -> Result<DiscardedDrafts, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        let mut done = DiscardedDrafts::default();
        let source = message_id.map(|id| drafts::edit_source(&tx, id)).transpose()?.flatten();
        let message_id = source.as_ref().map(|(id, _, _)| id.as_str()).or(message_id);
        let threads: Vec<String> = match message_id {
            Some(id) => tx.query_row(
                "SELECT thread_id FROM messages WHERE id=?1 AND is_draft=1 AND is_trash=0",
                [id], |row| row.get(0),
            ).optional().map_err(|e| e.to_string())?.into_iter().collect(),
            None => thread_ids.to_vec(),
        };
        for tid in &threads {
            let Some((account_id, local_only)) = tx.query_row(
                &format!("SELECT t.account_id, {LOCAL_ONLY_ACCOUNT} FROM threads t
                    JOIN accounts a ON a.id=t.account_id WHERE t.id=?1"),
                [tid], |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
            ).optional().map_err(|e| e.to_string())? else { continue };
            let drafts: Vec<(String, bool, Option<String>, Option<String>)> = {
                let mut stmt = tx.prepare_cached(
                    "SELECT m.id, m.remote_uid IS NULL AND (m.id LIKE 'draft:%' OR instr(m.id,m.account_id||':draft:')=1) AND (m.provider_msg_id IS m.id OR (m.provider_msg_id IS NULL AND d.message_id IS NOT NULL)), d.state, d.request
                     FROM messages m LEFT JOIN draft_payloads d ON d.message_id=m.id
                     WHERE m.thread_id=?1 AND m.is_draft=1 AND m.is_trash=0
                       AND ((?2 IS NULL AND m.is_spam=0) OR m.id=?2)
                     ORDER BY m.date, m.rowid",
                ).map_err(|e| e.to_string())?;
                let rows = stmt.query_map(params![tid, message_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                }).map_err(|e| e.to_string())?;
                rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?
            };
            if drafts.is_empty() {
                continue;
            }
            if drafts.iter().any(|(_, _, state, _)| matches!(state.as_deref(), Some("queued" | "sending" | "uncertain"))) {
                return Err("邮件已进入发送流程，请先查看发送状态".into());
            }
            let remaining: i64 = tx.query_row(
                "SELECT count(*) FROM messages WHERE thread_id=?1 AND id NOT IN (
                    SELECT id FROM messages WHERE thread_id=?1 AND is_draft=1 AND is_trash=0
                      AND ((?2 IS NULL AND is_spam=0) OR id=?2))",
                params![tid, message_id], |row| row.get(0),
            ).map_err(|e| e.to_string())?;
            if remaining == 0 {
                done.ops.extend(mutate_threads_in(&tx, &ThreadMutationRequest {
                    thread_ids: vec![tid.clone()],
                    action: "trash".into(),
                    target_folder_id: None,
                    snooze_until: None,
                }, None, &mut RestoreReport::default())?);
                recompute_thread_aggregates(&tx, tid, &[])?;
                done.trashed_threads.push(tid.clone());
                continue;
            }
            for (id, local, _, request) in drafts {
                if local {
                    tx.execute("DELETE FROM messages WHERE id=?1 AND is_draft=1", [&id])
                        .map_err(|e| e.to_string())?;
                    if let Some(request) = request.and_then(|stored| serde_json::from_str(&stored).ok()) {
                        done.requests.push(request);
                    }
                    continue;
                }
                remember_trash_origins(&tx, &one_letter(&id), now)?;
                if !local_only {
                    done.ops.push(enqueue_mutation(&tx, &account_id, MutationOpPayload {
                        thread_id: tid.clone(),
                        action: "trash".into(),
                        message_id: Some(id.clone()),
                        ..Default::default()
                    })?);
                }
                tx.execute("UPDATE messages SET is_trash=1, in_inbox=0 WHERE id=?1", [&id])
                    .map_err(|e| e.to_string())?;
                done.trashed_messages.push(id);
            }
            recompute_thread_aggregates(&tx, tid, &[])?;
            triage::refresh_thread_triage(&tx, tid)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(done)
    }

    pub fn trash_items(&self, threads: &[String], message: Option<&str>) -> Result<Vec<TrashItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut items = Vec::new();
        for thread in threads {
            items.extend(trash_selection(&conn, thread, message)?);
        }
        Ok(items)
    }

    pub(crate) fn check_trash_item(&self, item: &TrashItem) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        check_trash_item(&conn, item)
    }

    pub(crate) fn purge_trash_item(&self, item: &TrashItem) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        check_trash_item(&tx, item)?;
        mailbox_returns::clear(&tx, &item.thread, Some(&one_letter(&item.id)))?;
        tx.execute("DELETE FROM trash_origins WHERE account_id=?1 AND thread_id=?2
            AND rfc_message_id=(SELECT rfc_message_id FROM messages WHERE id=?3)",
            params![item.account, item.thread, item.id]).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM messages WHERE id=?1 AND is_trash=1", [&item.id]).map_err(|e| e.to_string())?;
        recompute_thread_aggregates(&tx, &item.thread, &[])?;
        triage::refresh_thread_triage(&tx, &item.thread)?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// Takes single messages back out of the Trash, each to where it was.
    pub fn restore_messages(&self, ids: &[String]) -> Result<Vec<PendingOp>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut ops = Vec::new();
        for id in ids {
            let Some((thread_id, account_id, local_only)) = tx.query_row(
                &format!("SELECT m.thread_id, m.account_id, {LOCAL_ONLY_ACCOUNT} FROM messages m
                    JOIN accounts a ON a.id=m.account_id WHERE m.id=?1 AND m.is_trash=1"),
                [id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, bool>(2)?)),
            ).optional().map_err(|e| e.to_string())? else { continue };
            ops.extend(restore_from_trash(&tx, &thread_id, &account_id, local_only, std::slice::from_ref(id), &mut RestoreReport::default())?);
            triage::refresh_thread_triage(&tx, &thread_id)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(ops)
    }

    /// The server name and role of the folder a restore puts mail back into, if it still exists.
    pub fn restore_target(&self, account: &str, id: &str) -> Result<Option<(String, String)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT remote_name, role FROM folders WHERE account_id=?1 AND id=?2 AND is_present IS NOT 0",
            params![account, id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    /// Change only the selected message and enqueue only its provider identifier.
    pub fn set_message_spam(&self, id: &str, spam: bool) -> Result<Option<PendingOp>, String> {
        self.set_message_spam_with_report(id, spam, &mut RestoreReport::default())
    }

    pub(crate) fn set_message_spam_with_report(&self, id: &str, spam: bool, report: &mut RestoreReport) -> Result<Option<PendingOp>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let (thread_id, account_id, local_only, current, was_inbox): (String, String, bool, bool, bool) = tx.query_row(
            &format!("SELECT m.thread_id, m.account_id, {LOCAL_ONLY_ACCOUNT}, m.is_spam, m.in_inbox FROM messages m
             JOIN accounts a ON a.id=m.account_id
             WHERE m.id=?1 AND (m.is_draft=0 OR (?2=0 AND m.is_spam=1))"),
            params![id, spam],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        ).optional().map_err(|e| e.to_string())?.ok_or("这封邮件已不可操作")?;
        if current == spam {
            return Ok(None);
        }
        if !spam && tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM message_spam_undo u JOIN pending_ops p ON p.op_id=u.op_id
             WHERE u.message_id=?1 AND p.state IN ('pending','failed','review')
               AND NOT (p.state='pending' AND p.attempt=0 AND p.next_attempt_at>?2))",
            params![id, Utc::now().timestamp_millis()], |row| row.get::<_, bool>(0),
        ).map_err(|e| e.to_string())? {
            return Err("此邮件正在同步。撤销期内可使用原提示中的撤销按钮。".into());
        }
        if !spam {
            let op = spam::restore(&tx, &account_id, &thread_id, local_only, Some(id), report)?.pop();
            tx.commit().map_err(|e| e.to_string())?;
            return Ok(op);
        }
        spam::remember(&tx, &one_letter(id))?;
        tx.execute("UPDATE messages SET is_spam=1,is_trash=0,in_inbox=0 WHERE id=?1", [id])
            .map_err(|e| e.to_string())?;
        recompute_thread_aggregates(&tx, &thread_id, &[])?;
        let op = if local_only {
            None
        } else {
            Some(enqueue_mutation(
                &tx, &account_id,
                MutationOpPayload {
                    thread_id,
                    action: "spam".into(),
                    message_id: Some(id.to_string()),
                    ..Default::default()
                },
            )?)
        };
        let until = Utc::now().timestamp_millis() + SPAM_UNDO_MS;
        let op_id = op.as_ref().map(|record| &record.op_id);
        if let Some(op_id) = op_id {
            tx.execute("UPDATE pending_ops SET next_attempt_at=?2 WHERE op_id=?1",
                params![op_id, until]).map_err(|e| e.to_string())?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO message_spam_undo(message_id,op_id,was_inbox,until) VALUES (?1,?2,?3,?4)",
            params![id, op_id, was_inbox, until],
        ).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(op)
    }

    pub fn undo_message_spam(&self, id: &str) -> Result<bool, String> {
        self.undo_message_spam_with_report(id, &mut RestoreReport::default())
    }

    pub(crate) fn undo_message_spam_with_report(&self, id: &str, report: &mut RestoreReport) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        let target: Option<(String, Option<String>, bool)> = tx.query_row(
            "SELECT m.thread_id,u.op_id,u.was_inbox FROM message_spam_undo u JOIN messages m ON m.id=u.message_id
             WHERE u.message_id=?1 AND u.until>?2 AND m.is_spam=1 AND m.is_trash=0",
            params![id, now], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).optional().map_err(|e| e.to_string())?;
        let Some((thread, op, was_inbox)) = target else { return Ok(false) };
        if let Some(op) = op {
            let removed = tx.execute(
                "DELETE FROM pending_ops WHERE op_id=?1 AND state='pending' AND attempt=0 AND next_attempt_at>?2",
                params![op, now],
            ).map_err(|e| e.to_string())?;
            if removed != 1 {
                return Ok(false);
            }
        }
        let account: Option<String> = tx.query_row(
            "SELECT account_id FROM spam_origins WHERE message_id=?1
             UNION SELECT account_id FROM mailbox_returns WHERE message_id=?1 AND destination='spam'",
            [id], |r| r.get(0),
        ).optional().map_err(|e| e.to_string())?;
        if let Some(account) = account {
            spam::restore(&tx, &account, &thread, true, Some(id), report)?;
        } else {
            // Undo entries saved by older versions only recorded Inbox membership.
            if was_inbox {
                report.record("inbox", None, false);
            }
            tx.execute("UPDATE messages SET is_spam=0,in_inbox=?2 WHERE id=?1", params![id, was_inbox])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM message_spam_undo WHERE message_id=?1", [id]).map_err(|e| e.to_string())?;
            recompute_thread_aggregates(&tx, &thread, &[])?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(true)
    }

    pub fn release_due_snoozes(&self) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        // The reminder promised the Inbox. Mail that was put off in the archive or in a folder
        // stays there on the server, so the conversation keeps a mark of its own.
        let changed = conn
            .execute(
                &format!("UPDATE threads SET snooze_until=NULL, in_inbox=NOT (is_trash OR is_spam), is_archived=0,
                    reminded=(reminded OR NOT {IN_INBOX}) WHERE snooze_until IS NOT NULL AND snooze_until <= ?1"),
                params![now],
            )
            .map_err(|e| e.to_string())?;
        Ok(changed)
    }

    pub fn list_due_pending_ops(&self, account_id: &str) -> Result<Vec<PendingOp>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        // Up to five due operations can check their slots directly. The indexed probe for
        // a sixth lets larger batches share the earliest blocker per slot, while a nearly
        // idle account avoids grouping its entire retry backlog.
        let mut stmt = conn
            .prepare_cached(
                r#"
                WITH due AS NOT MATERIALIZED (
                    SELECT * FROM pending_ops
                    WHERE account_id = ?1 AND state IN ('pending', 'failed') AND next_attempt_at <= ?2
                ), blockers AS NOT MATERIALIZED (
                    SELECT slot_key, seq FROM pending_ops
                    WHERE account_id = ?1 AND (
                        (state IN ('pending', 'failed') AND next_attempt_at > ?2)
                        OR state = 'settled'
                        OR (state='review' AND last_error IN (?7,?8,?9,?10,?11,?12)
                            AND EXISTS (SELECT 1 FROM json_each(pending_ops.payload_json,'$.remote_uids') r
                                WHERE NOT EXISTS (SELECT 1 FROM folders f JOIN messages m ON m.folder_id=f.id
                                    JOIN json_each(pending_ops.payload_json,'$.uid_validities') v ON v.key=f.remote_name
                                    WHERE f.account_id=?1 AND f.remote_name=json_extract(r.value,'$[0]')
                                      AND m.remote_uid=json_extract(r.value,'$[1]') AND m.uid_validity=v.value)))
                        OR (state = 'review' AND (last_error IN (?3, ?5, ?6) OR instr(last_error, ?4) = 1))
                    )
                    -- After a partial FETCH a dependent still owns its old slot.
                    -- Order actions on the rebound copies behind it as well.
                    UNION ALL
                    SELECT 'thread:'||m.thread_id, p.seq FROM pending_ops settled
                    JOIN pending_ops p ON p.account_id=settled.account_id AND p.slot_key=settled.slot_key
                        AND p.seq>settled.seq AND p.state!='settled'
                    JOIN json_each(p.payload_json,'$.remote_uids') r
                    JOIN folders f ON f.account_id=p.account_id AND f.remote_name=json_extract(r.value,'$[0]')
                    JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=f.remote_name
                    JOIN messages m ON m.folder_id=f.id AND m.uid_validity=v.value AND m.remote_uid=json_extract(r.value,'$[1]')
                    WHERE settled.account_id=?1 AND settled.state='settled' AND p.slot_key<>'thread:'||m.thread_id
                    -- FETCH is visible even when another folder aborts the sync before
                    -- reconciliation. Reserve the candidate slot without authorizing a write.
                    UNION ALL
                    SELECT 'thread:'||m.thread_id, p.seq FROM pending_ops settled
                    JOIN json_each(settled.payload_json,'$.remote_uids') source
                    JOIN json_each(settled.payload_json,'$.rfc_message_ids') rid ON rid.key=source.key
                    JOIN folders f ON f.account_id=settled.account_id
                        AND f.remote_name=json_extract(settled.payload_json,'$.move_boundary[0]')
                    JOIN messages m ON m.folder_id=f.id AND m.rfc_message_id=rid.value
                        AND m.uid_validity>0 AND m.remote_uid>=json_extract(settled.payload_json,'$.move_boundary[2]')
                        AND json_extract(settled.payload_json,'$.move_boundary[1]') IN (0,m.uid_validity)
                    JOIN pending_ops p ON p.account_id=settled.account_id AND p.slot_key=settled.slot_key
                        AND p.seq>settled.seq AND p.state!='settled'
                    JOIN json_each(p.payload_json,'$.remote_uids') r ON r.value=source.value
                    JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=json_extract(r.value,'$[0]')
                    JOIN json_each(settled.payload_json,'$.uid_validities') old ON old.key=v.key AND old.value=v.value
                    WHERE settled.account_id=?1 AND settled.state='settled' AND trim(rid.value)<>''
                        AND p.slot_key<>'thread:'||m.thread_id
                ), first_blockers AS MATERIALIZED (
                    SELECT slot_key, MIN(seq) AS seq FROM blockers GROUP BY slot_key
                )
                SELECT op_id, account_id, queue, kind, slot_key, payload_json,
                       seq, state, attempt, last_error, created_at
                FROM due AS current
                WHERE CASE WHEN EXISTS (SELECT 1 FROM due LIMIT 1 OFFSET 5)
                    THEN NOT EXISTS (
                        SELECT 1 FROM first_blockers AS b WHERE b.slot_key = current.slot_key AND b.seq < current.seq
                    )
                    ELSE NOT EXISTS (
                        SELECT 1 FROM blockers AS b WHERE b.slot_key = current.slot_key AND b.seq < current.seq
                    )
                END
                ORDER BY seq ASC
                LIMIT 100
                "#,
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![account_id, now, crate::mail::imap::MOVE_OUTCOME_UNKNOWN,
                crate::mail::sync::FLAG_RETRIES_EXHAUSTED, crate::mail::imap::MOVED_UID_MISSING,
                crate::mail::imap::ARCHIVED_NOT_FOUND, crate::mail::imap::CHANGED_FOLDER,
                crate::mail::imap::ARCHIVE_CREATE_FAILED, crate::mail::imap::ARCHIVE_UNCONFIRMED,
                crate::mail::imap::MOVE_TARGET_UNCLEAR, crate::mail::imap::MOVE_UNSUPPORTED,
                crate::mail::sync::MISSING_TARGET], pending_op_row)
            .map_err(|e| e.to_string())?;
        let mut ops = Vec::new();
        for item in rows {
            ops.push(item.map_err(|e| e.to_string())?);
        }
        Ok(ops)
    }

    pub(crate) fn pending_imap_folders(&self, account: &str) -> Result<HashSet<String>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare(
            "SELECT json_extract(location.value,'$[0]') FROM pending_ops p, json_each(p.payload_json,'$.remote_uids') location
               WHERE p.account_id=?1
             UNION SELECT f.remote_name FROM pending_ops p JOIN folders f ON f.id=json_extract(p.payload_json,'$.target_folder_id')
               WHERE p.account_id=?1
             UNION SELECT f.remote_name FROM imap_folder_moves h JOIN messages m ON m.id=h.message_id
               JOIN folders f ON f.id IN (h.target_folder_id,m.folder_id) WHERE f.account_id=?1",
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([account], |row| row.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())
    }

    pub fn count_pending_ops(&self, account_id: Option<&str>) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if let Some(acc) = account_id {
            conn.query_row(
                "SELECT COUNT(*) FROM pending_ops WHERE account_id = ?1 AND state != 'settled'",
                params![acc],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
        } else {
            conn.query_row(
                "SELECT COUNT(*) FROM pending_ops WHERE state != 'settled'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
        }
    }

    pub fn complete_pending_op(&self, op_id: &str) -> Result<(), String> {
        self.complete_with_receipt(op_id, &Default::default())
    }

    pub(crate) fn complete_with_receipt(&self, op_id: &str, receipt: &crate::mail::imap::MoveReceipt) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        move_undo::remember_confirmed_move(&tx, op_id, receipt)?;
        tx.execute("DELETE FROM pending_ops WHERE op_id = ?1", params![op_id])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM message_spam_undo WHERE op_id=?1", [op_id]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub(crate) fn queued_payload(&self, op_id: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT payload_json FROM pending_ops WHERE op_id=?1", [op_id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn mark_op_for_review(&self, id: &str, reason: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let changed = conn.execute(
            "UPDATE pending_ops SET state='review',last_error=?2 WHERE op_id=?1",
            params![id, reason],
        )
        .map_err(|e| e.to_string())?;
        Ok(changed > 0)
    }

    /// How many of the account's operations wait for the user, and why the oldest one stopped.
    pub fn review_summary(&self, account_id: &str) -> Result<Option<(i64, String)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let draft:Option<(i64,String)>=conn.query_row("SELECT COUNT(*) OVER (),kind FROM draft_sync_state
            WHERE account_id=?1 AND review_id IS NOT NULL AND dismissed=0 ORDER BY rowid LIMIT 1",[account_id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(|e|e.to_string())?;
        let other:Option<(i64,String)>=conn.query_row(
            &format!("SELECT COUNT(*) OVER (), COALESCE(p.last_error,''), ({RETRYABLE_REVIEW})
             FROM pending_ops p WHERE p.account_id=?4 AND p.state='review' ORDER BY p.seq LIMIT 1"),
            [crate::mail::sync::FLAG_RETRIES_EXHAUSTED, crate::mail::imap::ARCHIVE_CREATE_FAILED,
                crate::mail::imap::ARCHIVE_UNCONFIRMED, account_id],
            |r| {
                let retryable = r.get::<_, Option<bool>>(2)?.unwrap_or_default();
                Ok((r.get(0)?, review_reason(&conn, account_id, r.get(1)?, retryable)?))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?;
        Ok(match (other,draft) {
            (Some((count,reason)),Some((extra,_)))=>Some((count+extra,reason)),
            (None,Some((count,kind)))=>Some((count,if kind=="upload" {drafts::UPLOAD_ISSUE}else{drafts::CLEANUP_ISSUE}.into())),
            (other,None)=>other,
        })
    }

    pub(crate) fn imap_archive_names(&self, account: &str) -> Result<HashSet<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare_cached(
            "SELECT remote_name FROM folders WHERE account_id=?1 AND role='archive'
             AND is_present=1 AND id!=?1||':archive'"
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([account], |row| row.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())
    }

    // Keep the exact LIST result for the handoff to FETCH. Only change the
    // serialized payload when claiming the first write: until then an immediate
    // unarchive can still cancel the untouched original operation by its payload.
    pub(crate) fn claim_imap_move(
        &self, account: &str, op: &str, destination: &str, receipt: &crate::mail::imap::MoveReceipt,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let (epoch, floor) = if receipt.epoch > 0 {
            (i64::from(receipt.epoch), i64::from(receipt.next))
        } else {
            imap_move_boundary(&conn, account, Some(destination), None, None)?
                .map(|(_, epoch, floor)| (epoch, floor)).unwrap_or_default()
        };
        let claimed = conn.execute(
            "UPDATE pending_ops SET state='review',last_error=?4,
                payload_json=COALESCE((SELECT json_set(pending_ops.payload_json,'$.target_folder_id',f.id,
                    '$.move_boundary',json_array(f.remote_name,?5,?6),
                    '$.rfc_message_ids',json((SELECT json_group_array(COALESCE(m.rfc_message_id,'') ORDER BY r.key)
                        FROM json_each(pending_ops.payload_json,'$.remote_uids') r
                        LEFT JOIN folders s ON s.account_id=?1 AND s.remote_name=json_extract(r.value,'$[0]')
                        LEFT JOIN json_each(pending_ops.payload_json,'$.uid_validities') v ON v.key=s.remote_name
                        LEFT JOIN messages m ON m.folder_id=s.id AND m.uid_validity=v.value
                          AND m.remote_uid=json_extract(r.value,'$[1]'))))
                    FROM folders f WHERE f.account_id=?1 AND f.remote_name=?3),payload_json)
             WHERE account_id=?1 AND op_id=?2 AND state IN ('pending','failed')",
            params![account, op, destination, crate::mail::imap::MOVE_OUTCOME_UNKNOWN, epoch, floor],
        ).map_err(|e| e.to_string())?;
        Ok(claimed > 0)
    }

    pub(crate) fn waiting_for_archive(&self, account: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pending_ops WHERE account_id=?1 AND state='failed' AND last_error=?2)",
            params![account, crate::mail::imap::ARCHIVE_PENDING], |r| r.get(0),
        ).map_err(|e| e.to_string())
    }

    pub(crate) fn waiting_for_qq_folders(&self, account: &str) -> Result<bool, String> {
        if !self.waiting_for_archive(account)? {
            return Ok(false);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        qq_system_folders_only(&conn, account).map_err(|e| e.to_string())
    }

    pub(crate) fn resume_waiting_archives(&self, account: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE pending_ops SET next_attempt_at=0 WHERE account_id=?1 AND state='failed'
             AND last_error=?2 AND json_extract(payload_json,'$.action')='archive'",
            params![account, crate::mail::imap::ARCHIVE_PENDING],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn sync_review_items(&self) -> Result<Vec<crate::models::SyncReviewItem>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare(&format!(
            "SELECT p.op_id,p.account_id,COALESCE(t.subject,'原邮件已变更'),
             json_extract(p.payload_json,'$.action'),COALESCE(p.last_error,''),
             ({RETRYABLE_REVIEW}) FROM pending_ops p
             LEFT JOIN threads t ON t.id=json_extract(p.payload_json,'$.thread_id') AND t.account_id=p.account_id
             WHERE p.state='review' ORDER BY p.seq"
        )).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([crate::mail::sync::FLAG_RETRIES_EXHAUSTED, crate::mail::imap::ARCHIVE_CREATE_FAILED,
                crate::mail::imap::ARCHIVE_UNCONFIRMED], |r| {
                let retryable = r.get::<_, Option<bool>>(5)?.unwrap_or_default();
                let account_id: String = r.get(1)?;
                let reason = review_reason(&conn, &account_id, r.get(4)?, retryable)?;
                Ok(crate::models::SyncReviewItem {
                    id: r.get(0)?,
                    account_id,
                    subject: r.get(2)?,
                    action: r.get(3)?,
                    reason,
                    retryable,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut items = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e|e.to_string())?;
        let mut drafts=conn.prepare("SELECT s.review_id,s.account_id,COALESCE(m.subject,''),s.kind
            FROM draft_sync_state s LEFT JOIN messages m ON m.account_id=s.account_id AND m.id=s.target AND s.kind='upload'
            WHERE s.review_id IS NOT NULL AND s.dismissed=0 ORDER BY s.rowid").map_err(|e|e.to_string())?;
        let reviews=drafts.query_map([],|r| {
            let upload=r.get::<_,String>(3)?=="upload";
            Ok(crate::models::SyncReviewItem{
                id:r.get(0)?,account_id:r.get(1)?,subject:r.get(2)?,action:"draftSync".into(),
                reason:if upload {drafts::UPLOAD_ISSUE} else {drafts::CLEANUP_ISSUE}.into(),retryable:false,
            })
        }).map_err(|e|e.to_string())?;
        for review in reviews {items.push(review.map_err(|e|e.to_string())?);}
        Ok(items)
    }

    pub fn dismiss_review_op(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        if tx.execute("UPDATE draft_sync_state SET dismissed=1 WHERE review_id=?1",[id]).map_err(|e|e.to_string())? > 0 {
            tx.execute("DELETE FROM draft_cleanup WHERE (account_id,remote) IN (
                SELECT account_id,target FROM draft_sync_state WHERE review_id=?1 AND kind='cleanup')",[id]).map_err(|e|e.to_string())?;
            return tx.commit().map_err(|e|e.to_string());
        }
        // If the source belongs to an unfinished epoch, only the completed
        // folder listing can establish whether this exact UID is still present.
        tx.execute(
            "UPDATE pending_ops AS p SET payload_json=json_set(payload_json,'$.await_checkpoint',json((
                 SELECT json_group_object(f.id,1) FROM json_each(p.payload_json,'$.remote_uids') r
                 JOIN folders f ON f.account_id=p.account_id AND f.remote_name=json_extract(r.value,'$[0]')
                 JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=f.remote_name
                 JOIN messages m ON m.folder_id=f.id AND m.remote_uid=json_extract(r.value,'$[1]') AND m.uid_validity=v.value
                 WHERE f.uid_validity>0 AND v.value>0 AND f.uid_validity<>v.value)))
             WHERE op_id=?1 AND state='review' AND last_error IN (?2,?3,?4,?5,?6,?7)",
            params![id, crate::mail::imap::ARCHIVE_CREATE_FAILED, crate::mail::imap::ARCHIVE_UNCONFIRMED,
                crate::mail::imap::MOVE_TARGET_UNCLEAR, crate::mail::imap::MOVE_UNSUPPORTED,
                crate::mail::imap::CHANGED_FOLDER, crate::mail::sync::MISSING_TARGET],
        ).map_err(|e| e.to_string())?;
        mailbox_returns::pass_rollback(&tx, id)?;
        for thread in restore_review_sources(&tx, Some(id), None)? {
            recompute_thread_aggregates(&tx, &thread, &[])?;
        }
        // The dismissed change exists only locally. Forget the "folder unchanged" snapshots so
        // the next sync compares every flag with the server again and puts things right.
        tx.execute(
            "DELETE FROM sync_state WHERE scope LIKE 'imap_snapshot:%' AND account_id IN
               (SELECT account_id FROM pending_ops WHERE op_id=?1 AND state='review')",
            [id],
        )
        .map_err(|e| e.to_string())?;
        // Dismissing a MOVE does not validate the UID used by later commands.
        // Keep their place in the queue until a full pull checks their sources.
        tx.execute(
            "UPDATE pending_ops AS p SET state='settled',attempt=0 WHERE op_id=?1 AND state='review'
             AND (last_error=?2 OR EXISTS (SELECT 1 FROM json_each(payload_json,'$.await_checkpoint'))
                  OR EXISTS (SELECT 1 FROM pending_ops n WHERE n.account_id=p.account_id
                  AND n.slot_key=p.slot_key AND n.seq>p.seq AND n.state!='settled'))
             AND json_extract(payload_json,'$.action') IN ('archive','spam','trash','unarchive','notSpam','restore','move')
             AND json_array_length(payload_json,'$.remote_uids')>0",
            params![id, crate::mail::imap::MOVE_OUTCOME_UNKNOWN],
        ).map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM pending_ops WHERE op_id=?1 AND state='review'",
            [id],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn retry_review_op(&self, id: &str) -> Result<Option<(String, bool)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            &format!("UPDATE pending_ops AS p SET state='pending',attempt=0,next_attempt_at=?5,last_error=NULL,updated_at=?5
                WHERE p.op_id=?4 AND p.state='review' AND ({RETRYABLE_REVIEW})
                RETURNING account_id,json_extract(payload_json,'$.action')='archive'"),
            params![crate::mail::sync::FLAG_RETRIES_EXHAUSTED, crate::mail::imap::ARCHIVE_CREATE_FAILED,
                crate::mail::imap::ARCHIVE_UNCONFIRMED, id, Utc::now().timestamp_millis()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional().map_err(|e| e.to_string())
    }

    pub(crate) fn nudge_failed_flags(&self, account: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE pending_ops SET next_attempt_at=?2 WHERE account_id=?1 AND state='failed'
              AND next_attempt_at>?2 AND json_extract(payload_json,'$.action') IN ('read','unread','star','unstar','answered','saveSentCopy')
              AND lower(COALESCE(last_error,'')) NOT LIKE '%limit%'
              AND lower(COALESCE(last_error,'')) NOT LIKE '%too many%'
              AND lower(COALESCE(last_error,'')) NOT LIKE '%throttl%'",
            params![account, Utc::now().timestamp_millis()],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Position of the newest stored message. Rows added later get a higher number, which
    /// marks "stored since this point" without relying on the clock.
    pub fn message_high_water(&self) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT COALESCE(MAX(rowid),0) FROM messages", [], |r| {
            r.get(0)
        })
        .map_err(|e| e.to_string())
    }

    /// Provider ids of messages stored after `mark` (see `message_high_water`). Used to
    /// resume an interrupted first sync without downloading the same mail twice.
    pub fn remote_ids_stored_after(
        &self,
        account: &str,
        kind: &str,
        mark: i64,
    ) -> Result<std::collections::HashSet<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT provider_msg_id FROM messages
                 WHERE account_id=?1 AND instr(id,account_id || ':' || ?2 || ':')=1
                   AND provider_msg_id IS NOT NULL AND reply_to_json IS NOT NULL AND rowid>?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![account, kind, mark], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }

    pub fn clear_sync_cursor(&self, account_id: &str, scope: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM sync_state WHERE account_id=?1 AND scope=?2",
            params![account_id, scope],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Tokens of staged attachment files that some draft, queued or sent message still uses.
    pub fn referenced_staged_ids(&self) -> Result<std::collections::HashSet<String>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        // The LIKE keeps old payloads with inline attachments from being parsed at all.
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT json_extract(a.value,'$.stagedId')
                 FROM draft_payloads d, json_each(d.request,'$.attachments') a
                 WHERE d.request LIKE '%\"stagedId\"%' AND json_extract(a.value,'$.stagedId') IS NOT NULL",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }

    pub fn fail_pending_op(&self, op_id: &str, err: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        conn.execute(
            r#"
            UPDATE pending_ops
            SET state = 'failed',
                attempt = attempt + 1,
                next_attempt_at = ?1 + ((attempt + 1) * 15000),
                last_error = ?2,
                updated_at = ?1
            WHERE op_id = ?3
            "#,
            params![now, err, op_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn search_messages(&self, req: &SearchRequest) -> Result<Vec<SearchResultItem>, String> {
        self.search_messages_scoped(req, None)
    }

    pub(crate) fn search_messages_scoped(
        &self,
        req: &SearchRequest,
        accounts: Option<&[String]>,
    ) -> Result<Vec<SearchResultItem>, String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let fts_query = build_fts_query(&req.query);
        let limit = req.limit.unwrap_or(40);

        if fts_query.is_empty() {
            return Ok(Vec::new());
        }

        let mut filters = vec!["message_search MATCH ?".to_string(), DISPLAY_GMAIL_COPY.to_owned()];
        let mut binds: Vec<rusqlite::types::Value> = vec![fts_query.clone().into()];

        if let Some(ids) = accounts {
            filters.push("m.account_id IN (SELECT value FROM json_each(?))".to_string());
            binds.push(serde_json::to_string(ids).map_err(|e| e.to_string())?.into());
        }
        if let Some(ref acc) = req.account_id {
            filters.push("m.account_id = ?".to_string());
            binds.push(acc.clone().into());
        }
        if req.only_unread {
            filters.push("m.is_unread = 1".to_string());
        }
        if req.has_attachment {
            filters.push("t.has_attachments = 1".to_string());
        }
        binds.push(limit.into());

        // The hits and their order; their snippets come after (search_snippet.rs), for these
        // rows only, cut from the original text rather than the indexed one.
        let sql = format!(
            r#"
            SELECT m.thread_id, m.id, m.account_id, a.color, m.subject,
                   m.from_name, m.from_email, message_search.rowid,
                   m.date, m.is_unread, t.has_attachments, m.is_spam, m.snippet
            FROM message_search
            JOIN messages m ON m.id = message_search.message_id
            JOIN threads t ON t.id = m.thread_id
            JOIN accounts a ON a.id = m.account_id
            WHERE {}
            ORDER BY bm25(message_search, 0.0, 0.0, 0.0, 6.0, 4.0, 2.0, 2.0, 1.0), m.date DESC
            LIMIT ?
            "#,
            filters.join(" AND ")
        );

        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let param_refs: Vec<&dyn rusqlite::ToSql> =
            binds.iter().map(|v| v as &dyn rusqlite::ToSql).collect();

        let rows = stmt
            .query_map(param_refs.as_slice(), |r| {
                Ok((
                    SearchResultItem {
                        thread_id: r.get(0)?,
                        message_id: r.get(1)?,
                        account_id: r.get(2)?,
                        account_color: r.get(3)?,
                        subject: r.get(4)?,
                        from_name: r.get(5)?,
                        from_email: r.get(6)?,
                        highlighted_snippet: String::new(),
                        is_spam: r.get(11)?,
                        date: r.get(8)?,
                        is_unread: r.get::<_, i64>(9)? != 0,
                        has_attachments: r.get::<_, i64>(10)? != 0,
                    },
                    (r.get::<_, i64>(7)?, r.get::<_, String>(12)?),
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut results = Vec::new();
        let mut rows_found = Vec::new();
        for item in rows {
            let (result, row) = item.map_err(|e| e.to_string())?;
            results.push(result);
            rows_found.push(row);
        }
        for (result, snippet) in results.iter_mut().zip(search_snippet::snippets(&conn, &fts_query, rows_found)?) {
            result.highlighted_snippet = snippet;
        }
        Ok(results)
    }

    pub fn allow_image_sender(&self, sender_email: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        conn.execute(
            "INSERT OR IGNORE INTO allowed_image_senders (sender_email, created_at) VALUES (?1, ?2)",
            params![sender_email.to_lowercase(), now],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn revoke_image_sender(&self, sender_email: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM allowed_image_senders WHERE sender_email = ?1",
            params![sender_email.to_lowercase()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_allowed_image_senders(&self) -> Result<Vec<String>, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT sender_email FROM allowed_image_senders ORDER BY created_at DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn get_settings(&self) -> Result<AppSettings, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        Self::get_settings_in(&conn)
    }

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn initialize_ui_language(&self, language: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut settings = Self::get_settings_in(&conn)?;
        if settings.language.is_empty() {
            settings.language = language.into();
            Self::save_settings_in(&conn, &settings)?;
        }
        Ok(())
    }

    fn get_settings_in(conn: &Connection) -> Result<AppSettings, String> {
        let json: Option<String> = conn
            .query_row(
                "SELECT value_json FROM kv_settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(j) = json {
            if let Ok(parsed) = serde_json::from_str::<AppSettings>(&j) {
                return Ok(parsed);
            }
        }
        Ok(AppSettings::default())
    }

    /// The range of mail to download, from the saved settings. `None` downloads all mail.
    pub fn sync_window(&self) -> Result<Option<SyncWindow>, String> {
        Ok(self.get_settings()?.sync_window_days.and_then(|days| {
            SyncWindow::new(days, Utc::now().timestamp_millis())
        }))
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        Self::save_settings_in(&conn, settings)
    }

    /// Another way of reaching one mailbox than the choice for all mail (`AppSettings::
    /// account_network`); an unnamed one takes its own choice back. Returns the settings saved.
    pub(crate) fn set_account_network(&self, account_id: &str, network: &str) -> Result<AppSettings, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut settings = Self::get_settings_in(&conn)?;
        settings.choose_account_network(account_id, network);
        Self::save_settings_in(&conn, &settings)?;
        Ok(settings)
    }

    /// The same for a mailbox about to be added, used from then on. Most have none.
    pub(crate) fn choose_new_account_network(&self, account_id: &str, network: &str) -> Result<(), String> {
        if !network.is_empty() {
            crate::net_proxy::apply(&self.set_account_network(account_id, network)?);
        }
        Ok(())
    }

    fn save_settings_in(conn: &Connection, settings: &AppSettings) -> Result<(), String> {
        let json = serde_json::to_string(settings).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO kv_settings (key, value_json) VALUES ('app_settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn migrate_security_rules_v2_once(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let already: Option<String> = conn
            .query_row(
                "SELECT value_json FROM kv_settings WHERE key = 'migrated_security_rules_v2'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if already.is_some() {
            return Ok(());
        }
        conn.execute("DELETE FROM security_analyses", [])
            .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO kv_settings (key, value_json) VALUES ('migrated_security_rules_v2', '1')
             ON CONFLICT(key) DO NOTHING",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_sync_cursor(&self, account_id: &str, scope: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT cursor FROM sync_state WHERE account_id = ?1 AND scope = ?2",
            params![account_id, scope],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn set_sync_cursor(&self, account_id: &str, scope: &str, cursor: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        conn.execute(
            r#"
            INSERT INTO sync_state (account_id, scope, cursor, last_synced_at)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(account_id, scope) DO UPDATE SET
                cursor = excluded.cursor,
                last_synced_at = excluded.last_synced_at
            "#,
            params![account_id, scope, cursor, now],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_cache_stats(&self) -> Result<(i64, i64), String> {
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let msg_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
            .unwrap_or(0);
        let body_bytes: i64 = conn
            .query_row(
                "SELECT COALESCE((SELECT SUM(content_bytes) FROM message_bodies),0)
                      + COALESCE((SELECT SUM(body_bytes) FROM gmail_body_sizes),0)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        Ok((msg_count, body_bytes))
    }

    pub fn get_message_for_security(
        &self,
        message_id: &str,
    ) -> Result<Option<MessageDetail>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        security_message(&conn, message_id)
    }

    pub fn message_sender(&self, id: &str) -> Result<Participant, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT from_name,from_email FROM messages WHERE id=?1", [id],
            |r| Ok(Participant { name: r.get(0)?, email: r.get(1)? })).map_err(|e| e.to_string())
    }

    pub fn provider_message_id(&self, id: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row("SELECT provider_msg_id FROM messages WHERE id=?1 AND is_draft=0", [id],
            |row| row.get::<_, Option<String>>(0)).optional().map(Option::flatten).map_err(|e| e.to_string())
    }

    pub fn backfill_security_batch(&self, after: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let ids = {
            let mut stmt = tx
                .prepare_cached(
                    "SELECT m.id FROM messages m LEFT JOIN security_analyses s ON s.message_id=m.id
                WHERE m.id>?1 AND s.message_id IS NULL ORDER BY m.id LIMIT 32",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([after], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<String>>>()
                .map_err(|e| e.to_string())?
        };
        for id in &ids {
            analyze_local(&tx, id, true)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(ids.last().cloned())
    }

    /// Record only confirmed replies, scoped to the source message in the sending account.
    pub(crate) fn record_confirmed_reply(
        &self, req: &ComposeRequest, use_imap: bool,
    ) -> Result<bool, String> {
        let (Some(thread), Some(original)) = (&req.thread_id, &req.in_reply_to) else {
            return Ok(false);
        };
        if original.trim().is_empty() {
            return Ok(false);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let originals = {
            let mut stmt = tx.prepare(
                "UPDATE messages SET answered_here=1 WHERE account_id=?1 AND thread_id=?2
                   AND rfc_message_id=?3 AND is_sent=0 AND is_draft=0 AND answered_here=0
                 RETURNING id, remote_uid IS NOT NULL AND is_answered=0"
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map(params![req.account_id, thread, original], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
            }).map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
        };
        if !originals.is_empty() {
            recompute_thread_aggregates(&tx, thread, &[])?;
        }
        let mut queued = false;
        for (id, needs_remote_flag) in originals {
            if use_imap && needs_remote_flag {
                enqueue_mutation(&tx, &req.account_id, MutationOpPayload {
                    thread_id: thread.clone(),
                    action: "answered".into(),
                    message_id: Some(id),
                    ..Default::default()
                })?;
                queued = true;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(queued)
    }

    pub(crate) fn reply_provider_message(
        &self, req: &ComposeRequest, provider: &str,
    ) -> Result<Option<String>, String> {
        let (Some(thread), Some(original)) = (&req.thread_id, &req.in_reply_to) else {
            return Ok(None);
        };
        let conn = self.read.lock().map_err(|e| e.to_string())?;
        let row: Option<(String, String)> = conn.query_row(
            "SELECT provider_msg_id, subject FROM messages WHERE thread_id=?1 AND account_id=?2
             AND rfc_message_id=?3 AND instr(id, account_id || ':' || ?4 || ':')=1
             AND provider_msg_id IS NOT NULL AND is_draft=0 ORDER BY rowid DESC LIMIT 1",
            params![thread, req.account_id, original, provider], |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional().map_err(|e| e.to_string())?;
        let strip_reply = |subject: &str| {
            let subject = subject.trim().to_lowercase();
            subject.strip_prefix("re:").unwrap_or(&subject).trim().to_string()
        };
        Ok(row.filter(|(_, subject)| strip_reply(subject) == strip_reply(&req.subject)).map(|(id, _)| id))
    }

    pub fn local_verdict(&self, id: &str) -> Result<SecurityAnalysis, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let json: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM security_analyses WHERE message_id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(verdict) = json.and_then(|s| serde_json::from_str(&s).ok()) {
            return Ok(verdict);
        }
        analyze_cached_mail(&conn, id)
    }

    /// Whether the user has ever sent mail to this address (tracked in `contacts`).
    pub fn has_sent_to(&self, email: &str) -> Result<bool, String> {
        let email = email.trim().to_lowercase();
        if email.is_empty() {
            return Ok(false);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let sent: Option<i64> = conn
            .query_row(
                "SELECT sent_count FROM contacts WHERE email = ?1",
                params![email],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(sent.unwrap_or(0) > 0)
    }

    /// Drop cached verdicts produced by an older security ruleset so they are recomputed.
    pub fn ensure_security_ruleset(&self, version: u32) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let stored: Option<String> = conn
            .query_row(
                "SELECT value_json FROM kv_settings WHERE key = 'security_ruleset_version'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let current = version.to_string();
        if stored.as_deref() == Some(current.as_str()) {
            return Ok(());
        }
        conn.execute("DELETE FROM security_analyses", [])
            .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO kv_settings (key, value_json) VALUES ('security_ruleset_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            params![current],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_security_analysis(
        &self,
        message_id: &str,
    ) -> Result<Option<SecurityAnalysis>, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        let json: Option<String> = conn
            .query_row(
                "SELECT payload_json FROM security_analyses WHERE message_id = ?1",
                params![message_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(payload) = json {
            if let Ok(parsed) = serde_json::from_str::<SecurityAnalysis>(&payload) {
                return Ok(Some(parsed));
            }
        }
        Ok(None)
    }

    pub fn save_security_review(
        &self,
        source: &MessageDetail,
        domain_health: Option<crate::models::DomainHealth>,
        ai_review: Option<crate::models::AiSecurityReview>,
    ) -> Result<SecurityAnalysis, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let current = security_message(&conn, &source.id)?.ok_or("原邮件已删除")?;
        // A live DNS/AI review can finish after sync has replaced the message.
        if current.rfc_message_id != source.rfc_message_id
            || current.subject != source.subject
            || current.from.email != source.from.email
            || current.from.name != source.from.name
            || current.html_body != source.html_body
            || current.text_body != source.text_body
            || current.list_unsubscribe != source.list_unsubscribe
            || !current.reply_to.iter().flatten().map(|p| &p.email)
                .eq(source.reply_to.iter().flatten().map(|p| &p.email))
            || !current
                .attachments
                .iter()
                .map(|a| (&a.id, &a.filename, &a.mime_type))
                .eq(source
                    .attachments
                    .iter()
                    .map(|a| (&a.id, &a.filename, &a.mime_type)))
        {
            return Err("原邮件已更新，请重新检查风险".into());
        }
        let mut verdict = match current.security_analysis {
            Some(verdict) => verdict,
            None => analyze_cached_mail(&conn, &source.id)?,
        };
        if let Some(health) = domain_health {
            verdict.domain_verdict = crate::security::describe_domain_health(&health);
            verdict.domain_health = health;
        }
        if let Some(review) = ai_review {
            verdict.ai_review = Some(review);
        }
        store_analysis(&conn, &verdict)?;
        Ok(verdict)
    }

    pub fn get_ai_config(&self) -> Result<AiConfig, String> {
        // Release the database before asking the Keychain: that call can block on a system
        // prompt, and every other query would wait behind it.
        let mut cfg = self.read_ai_config()?;
        cfg.has_api_key = load_ai_api_key(&cfg.provider_preset, &cfg.base_url).is_some();
        Ok(cfg)
    }

    pub(crate) fn read_ai_config(&self) -> Result<AiConfig, String> {
        let conn = self.quick.lock().map_err(|e| e.to_string())?;
        let json: Option<String> = conn
            .query_row(
                "SELECT value_json FROM kv_settings WHERE key = 'ai_config'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let mut cfg: AiConfig = json
            .and_then(|stored| serde_json::from_str(&stored).ok())
            .unwrap_or_default();
        cfg.model = crate::ai::current_model(&cfg.base_url, &cfg.model).to_string();
        for profile in cfg.provider_configs.values_mut() {
            profile.model = crate::ai::current_model(&profile.base_url, &profile.model).to_string();
        }
        Ok(cfg)
    }

    pub fn save_ai_config(&self, config: &AiConfig) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let previous: Option<String> = tx
            .query_row("SELECT value_json FROM kv_settings WHERE key = 'ai_config'", [], |row| row.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        // Only the active provider is shared between devices. Keep the other local
        // profiles in this transaction, including the first switch from a legacy record.
        let mut saved = config.clone();
        saved.provider_configs.clear();
        if let Some(mut previous) = previous.and_then(|raw| serde_json::from_str::<AiConfig>(&raw).ok()) {
            if previous.provider_preset != saved.provider_preset {
                let profile = previous.provider_config();
                previous.provider_configs.insert(previous.provider_preset, profile);
            }
            previous.provider_configs.remove(&saved.provider_preset);
            saved.provider_configs = previous.provider_configs;
        }
        let json = serde_json::to_string(&saved).map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO kv_settings (key, value_json) VALUES ('ai_config', ?1)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn get_translation_config(&self) -> Result<TranslationConfig, String> {
        let json: Option<String> = {
            let conn = self.quick.lock().map_err(|e| e.to_string())?;
            conn.query_row(
                "SELECT value_json FROM kv_settings WHERE key = 'translation_config'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
        };
        let mut cfg = if let Some(j) = json {
            serde_json::from_str::<TranslationConfig>(&j).unwrap_or_default()
        } else {
            TranslationConfig::default()
        };
        cfg.custom_model = crate::ai::current_model(&cfg.custom_base_url, &cfg.custom_model).to_string();
        cfg.has_api_key = match cfg.provider.as_str() {
            "google" | "bing" => true,
            "ai" => {
                let ai = self.get_ai_config().unwrap_or_default();
                ai.enabled && (ai.has_api_key || local_ai(&ai.base_url))
            }
            "custom_llm" => {
                load_translation_api_key("custom_llm").is_some()
                    || (!cfg.custom_base_url.trim().is_empty() && local_ai(&cfg.custom_base_url))
            }
            other => load_translation_api_key(other).is_some(),
        };
        Ok(cfg)
    }

    pub fn save_translation_config(&self, config: &TranslationConfig) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let json = serde_json::to_string(config).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO kv_settings (key, value_json) VALUES ('translation_config', ?1)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            params![json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_translation_cache(
        &self,
        cache_key: &str,
    ) -> Result<Option<(Vec<Option<String>>, Option<String>)>, String> {
        const TTL_MS: i64 = 2_592_000_000; // 30 days
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let row: Option<(String, Option<String>, i64)> = conn
            .query_row(
                "SELECT translated_segments_json, source_lang, created_at
                 FROM translations WHERE cache_key = ?1",
                params![cache_key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let Some((seg_json, source_lang, created_at)) = row else {
            return Ok(None);
        };
        if Utc::now().timestamp_millis() - created_at > TTL_MS {
            let _ = conn.execute(
                "DELETE FROM translations WHERE cache_key = ?1",
                params![cache_key],
            );
            return Ok(None);
        }
        let Ok(segments) = serde_json::from_str::<Vec<Option<String>>>(&seg_json) else {
            return Ok(None);
        };
        Ok(Some((segments, source_lang)))
    }

    pub fn put_translation_cache(
        &self,
        cache_key: &str,
        message_id: &str,
        target_lang: &str,
        provider: &str,
        source_lang: Option<&str>,
        translations: &[Option<String>],
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = Utc::now().timestamp_millis();
        let seg_json = serde_json::to_string(translations).map_err(|e| e.to_string())?;
        conn.execute(
            r#"
            INSERT INTO translations (
                cache_key, message_id, target_lang, provider, source_lang, translated_segments_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(cache_key) DO UPDATE SET
                source_lang = COALESCE(excluded.source_lang, translations.source_lang),
                translated_segments_json = excluded.translated_segments_json,
                created_at = excluded.created_at
            "#,
            params![
                cache_key,
                message_id,
                target_lang,
                provider,
                source_lang,
                seg_json,
                now,
            ],
        )
        .map_err(|e| e.to_string())?;

        // Filo cache capacity guard: 30-day prune + max 10,000 entries (evict oldest 2,000)
        let _ = conn.execute(
            "DELETE FROM translations WHERE created_at < ?1",
            params![now - 2_592_000_000],
        );
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM translations", [], |r| r.get(0))
            .unwrap_or(0);
        if total > 10_000 {
            let _ = conn.execute(
                "DELETE FROM translations WHERE cache_key IN (
                    SELECT cache_key FROM translations ORDER BY created_at ASC LIMIT 2000
                )",
                [],
            );
        }
        Ok(())
    }

    pub fn clear_translation_cache(&self) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let removed = conn
            .execute("DELETE FROM translations", [])
            .map_err(|e| e.to_string())?;
        Ok(removed)
    }
}

const MESSAGE_SELECT: &str = "SELECT m.id,m.thread_id,m.account_id,m.remote_uid,m.rfc_message_id,
    m.subject,m.snippet,m.from_name,m.from_email,m.to_json,m.cc_json,m.bcc_json,m.date,
    m.is_unread,m.is_starred,m.is_draft,
    CASE WHEN ?3 THEN '' ELSE COALESCE(g.html,b.html,'') END,
    CASE WHEN ?3 THEN '' ELSE COALESCE(g.text,b.text,'') END,m.tracker_count,
    m.tracker_vendors_json,m.otp_code,m.list_unsubscribe,m.list_unsubscribe_post,m.local_state,
    m.reply_to_json,s.payload_json,m.is_spam,CASE WHEN ?3 THEN COALESCE(b.body_version,0) END,
    (m.is_answered OR m.answered_here),m.is_sent
    FROM messages m LEFT JOIN message_bodies b ON b.message_id=m.id
    LEFT JOIN gmail_message_bodies g ON g.id=b.shared_body_id
    LEFT JOIN security_analyses s ON s.message_id=m.id";

fn has_real_account(conn: &Connection) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE provider!='demo')",
        [],
        |row| row.get(0),
    )
    .map_err(|e| e.to_string())
}

fn demo_account_ids(conn: &Connection) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT id FROM accounts WHERE provider='demo'")
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())
}

fn map_message(row: &rusqlite::Row) -> rusqlite::Result<MessageDetail> {
    let to_json: String = row.get(9)?;
    let cc_json: String = row.get(10)?;
    let bcc_json: String = row.get(11)?;
    let vendors_json: String = row.get(19)?;
    Ok(MessageDetail {
        id: row.get(0)?,
        thread_id: row.get(1)?,
        account_id: row.get(2)?,
        remote_uid: row.get(3)?,
        rfc_message_id: row.get(4)?,
        subject: row.get(5)?,
        snippet: row.get(6)?,
        from: Participant {
            name: row.get(7)?,
            email: row.get(8)?,
        },
        to: serde_json::from_str(&to_json).unwrap_or_default(),
        cc: serde_json::from_str(&cc_json).unwrap_or_default(),
        bcc: serde_json::from_str(&bcc_json).unwrap_or_default(),
        date: row.get(12)?,
        is_unread: row.get::<_, i64>(13)? != 0,
        is_starred: row.get::<_, i64>(14)? != 0,
        is_draft: row.get::<_, i64>(15)? != 0,
        is_spam: row.get(26)?,
        body_version: row.get(27)?,
        is_answered: row.get(28)?,
        is_sent: row.get(29)?,
        html_body: row.get(16)?,
        text_body: row.get(17)?,
        tracker_count: row.get(18)?,
        tracker_vendors: serde_json::from_str(&vendors_json).unwrap_or_default(),
        otp_code: row.get(20)?,
        list_unsubscribe: row.get(21)?,
        list_unsubscribe_post: row.get(22)?,
        attachments: Vec::new(),
        local_state: row.get(23)?,
        reply_to: row
            .get::<_, Option<String>>(24)?
            .and_then(|s| serde_json::from_str(&s).ok()),
        security_analysis: row
            .get::<_, Option<String>>(25)?
            .and_then(|s| serde_json::from_str(&s).ok()),
    })
}

fn map_attachment(ar: &rusqlite::Row) -> rusqlite::Result<AttachmentInfo> {
    Ok(AttachmentInfo {
        id: ar.get(0)?,
        message_id: ar.get(1)?,
        filename: ar.get(2)?,
        mime_type: ar.get(3)?,
        size: ar.get(4)?,
        is_inline: ar.get::<_, i64>(5)? != 0,
        content_id: ar.get(6)?,
        local_path: ar.get(7)?,
        preview_data_url: ar.get(8)?,
    })
}

fn security_message(conn: &Connection, id: &str) -> Result<Option<MessageDetail>, String> {
    let msg = conn
        .query_row(
            &format!("{MESSAGE_SELECT} WHERE m.id=?1"),
            params![id, None::<bool>, false],
            map_message,
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(mut msg) = msg else { return Ok(None) };
    // Checking and forwarding only need metadata. Read the actual file on explicit request.
    let mut stmt = conn
        .prepare_cached(
            "SELECT id,message_id,filename,mime_type,size,is_inline,content_id,NULL,NULL
        FROM attachments WHERE message_id=?1 ORDER BY rowid",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([id], map_attachment)
        .map_err(|e| e.to_string())?;
    msg.attachments = rows
        .collect::<rusqlite::Result<_>>()
        .map_err(|e| e.to_string())?;
    Ok(Some(msg))
}

fn analyze_cached_mail(conn: &Connection, id: &str) -> Result<SecurityAnalysis, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let verdict = analyze_local(&tx, id, true)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(verdict)
}

fn is_known_correspondent(
    conn: &Connection,
    account_id: &str,
    from_email: &str,
) -> Result<bool, String> {
    let email = from_email.trim().to_lowercase();
    if email.is_empty() {
        return Ok(false);
    }
    let mut stmt = conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM account_sent_recipients WHERE account_id=?1 AND email=?2)",
        )
        .map_err(|e| e.to_string())?;
    stmt.query_row(params![account_id, email], |row| row.get(0))
        .map_err(|e| e.to_string())
}

fn analyze_local(conn: &Connection, id: &str, refresh_cached_otp: bool) -> Result<SecurityAnalysis, String> {
    let msg = security_message(conn, id)?.ok_or("未找到该邮件记录")?;
    // Imported mail already has its OTP field set. The historical rules backfill can
    // now recover codes that older language rules never marked.
    if refresh_cached_otp && msg.otp_code.is_none() {
        if let Some(code) = extract_otp_code(&msg.subject, &msg.text_body) {
            conn.execute("UPDATE messages SET otp_code=?2 WHERE id=?1", params![id, code])
                .map_err(|e| e.to_string())?;
            conn.execute(
                &format!("UPDATE threads AS t SET otp_code = {} WHERE t.id=?1", schema::LATEST_THREAD_OTP),
                [&msg.thread_id],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    let known_correspondent = is_known_correspondent(conn, &msg.account_id, &msg.from.email)?;
    let (verdict, trackers) = crate::security::analyze_and_scan_trackers(
        &msg,
        Default::default(),
        crate::security::AnalysisContext {
            known_correspondent,
        },
    );
    if msg.tracker_count != trackers.count || msg.tracker_vendors != trackers.vendors {
        conn.execute("UPDATE messages SET tracker_count=?2,tracker_vendors_json=?3 WHERE id=?1",
            params![id, trackers.count, serde_json::to_string(&trackers.vendors).map_err(|e| e.to_string())?])
            .map_err(|e| e.to_string())?;
        conn.execute("UPDATE threads SET tracker_count=(SELECT COALESCE(SUM(tracker_count),0)
            FROM messages WHERE thread_id=?1 AND is_spam=(SELECT MIN(is_spam) FROM messages WHERE thread_id=?1))
            WHERE id=?1", [&msg.thread_id])
            .map_err(|e| e.to_string())?;
    }
    store_analysis(conn, &verdict)?;
    Ok(verdict)
}

fn store_analysis(conn: &Connection, analysis: &SecurityAnalysis) -> Result<(), String> {
    let json = serde_json::to_string(analysis).map_err(|e| e.to_string())?;
    conn.execute(
        r#"
            INSERT INTO security_analyses (message_id, risk_level, score, payload_json, analyzed_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(message_id) DO UPDATE SET
                risk_level = excluded.risk_level,
                score = excluded.score,
                payload_json = excluded.payload_json,
                analyzed_at = excluded.analyzed_at
            "#,
        params![
            analysis.message_id,
            analysis.risk_level,
            analysis.score,
            json,
            analysis.analyzed_at,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn trash_selection(conn: &Connection, thread: &str, message: Option<&str>) -> Result<Vec<TrashItem>, String> {
    // IMAP can take over a local Sent row without changing its ID. Only the
    // original SMTP copy still has its own ID as provider ID and no server UID.
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT m.account_id, m.id, {LOCAL_ONLY_ACCOUNT} OR (m.remote_uid IS NULL AND (
                ((m.id LIKE 'draft:%' OR instr(m.id,m.account_id||':draft:')=1) AND (m.provider_msg_id IS m.id OR (m.provider_msg_id IS NULL AND d.message_id IS NOT NULL))) OR (m.is_sent=1 AND d.state IS 'sent' AND m.provider_msg_id IS m.id
                    AND instr(m.id, m.account_id || ':local-sent:')=1))),
                f.remote_name, m.remote_uid, m.uid_validity, m.provider_msg_id, m.date, m.is_trash, d.state
         FROM messages m JOIN threads t ON t.id=m.thread_id JOIN accounts a ON a.id=m.account_id
         LEFT JOIN folders f ON f.id=m.folder_id AND f.account_id=a.id AND f.role='trash' AND f.is_present=1
         LEFT JOIN draft_payloads d ON d.message_id=m.id
         WHERE t.id=?1 AND t.is_trash=1 AND (?2 IS NULL OR m.id=?2) ORDER BY m.id"
    )).map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![thread, message], |row| {
        let item = TrashItem {
            account: row.get(0)?, thread: thread.to_owned(), id: row.get(1)?, local: row.get(2)?,
            folder: row.get(3)?, uid: row.get(4)?, validity: row.get(5)?, provider_id: row.get(6)?, date: row.get(7)?,
        };
        Ok((item, row.get::<_, bool>(8)?, row.get::<_, Option<String>>(9)?))
    }).map_err(|e| e.to_string())?;
    let mut items = Vec::new();
    for row in rows {
        let (item, trashed, state) = row.map_err(|e| e.to_string())?;
        if !trashed || matches!(state.as_deref(), Some("queued" | "sending" | "uncertain")) {
            return Err("邮件内容已更新，请刷新后重试".into());
        }
        items.push(item);
    }
    if items.is_empty() {
        return Err("邮件内容已更新，请刷新后重试".into());
    }
    Ok(items)
}

fn check_trash_item(conn: &Connection, item: &TrashItem) -> Result<(), String> {
    if trash_selection(conn, &item.thread, Some(&item.id))?.first() != Some(item) {
        return Err("邮件内容已更新，请刷新后重试".into());
    }
    Ok(())
}

// The Trash and Drafts need independent conversation rows so opening or
// permanently removing a trashed conversation cannot also act on its replies.
fn reply_drafts_thread(thread: &str) -> String {
    format!("reply-drafts:{thread}")
}

fn separate_reply_drafts(conn: &Connection, thread: &str) -> Result<(), String> {
    let drafts = reply_drafts_thread(thread);
    let inserted = conn.execute(
        "INSERT INTO threads(id,account_id,last_date,in_inbox,is_draft)
         SELECT ?2,account_id,last_date,0,1 FROM threads WHERE id=?1 AND is_draft=1
           AND EXISTS(SELECT 1 FROM messages WHERE thread_id=?1 AND is_draft=0 AND is_spam=0 AND is_trash=0)
           AND EXISTS(SELECT 1 FROM messages WHERE thread_id=?1 AND is_draft=1 AND is_spam=0 AND is_trash=0)
         ON CONFLICT(id) DO UPDATE SET last_date=excluded.last_date
           WHERE threads.account_id=excluded.account_id AND threads.is_trash=0 AND threads.is_spam=0",
        params![thread, drafts],
    ).map_err(|e| e.to_string())?;
    if inserted == 0 {
        return Ok(());
    }
    conn.execute(
        "UPDATE messages SET thread_id=?2 WHERE thread_id=?1 AND is_draft=1 AND is_spam=0 AND is_trash=0",
        params![thread, drafts],
    ).map_err(|e| e.to_string())?;
    recompute_thread_aggregates(conn, &drafts, &[])
}

// FLAGS alone cannot undo optimistic folder membership. For a rejected MOVE
// the original UID is still authoritative. For an uncertain write wait for
// the next pull to verify that UID in the same mailbox version.
fn restore_review_sources(
    conn: &Connection, op: Option<&str>, pulled: Option<&str>,
) -> Result<BTreeSet<String>, String> {
    use crate::mail::imap;
    let restored = {
        let mut stmt = conn.prepare_cached(
            "SELECT m.id,m.thread_id,COALESCE(dest.role,f.role),json_extract(p.payload_json,'$.action'),
                    json_extract(p.payload_json,'$.target_folder_id'),json_extract(p.payload_json,'$.prior_snooze'),
                    json_extract(p.payload_json,'$.filing_history.'||r.key)
             FROM pending_ops p JOIN json_each(p.payload_json,'$.remote_uids') r
             JOIN folders f ON f.account_id=p.account_id AND f.remote_name=json_extract(r.value,'$[0]')
             JOIN json_each(p.payload_json,'$.uid_validities') v ON v.key=f.remote_name
             JOIN threads t ON t.id=json_extract(p.payload_json,'$.thread_id') AND t.account_id=p.account_id
             JOIN messages m ON m.folder_id=f.id AND m.thread_id=t.id AND m.remote_uid=json_extract(r.value,'$[1]')
             LEFT JOIN imap_folder_moves h ON h.message_id=m.id
             LEFT JOIN folders dest ON dest.id=h.target_folder_id AND dest.account_id=p.account_id
                AND h.target_uid>0 AND h.target_epoch>0 AND dest.uid_validity IN (0,h.target_epoch)
             WHERE ((p.op_id=?1 AND p.state='review' AND p.last_error IN (?3,?4,?5,?6,?7,?9))
                 OR (p.state='settled' AND f.id=?2 AND (p.last_error=?8 OR EXISTS (
                     SELECT 1 FROM json_each(p.payload_json,'$.await_checkpoint') WHERE key=f.id))))
               AND p.queue='mutation' AND json_extract(p.payload_json,'$.action') IN
                   ('archive','spam','trash','move','unarchive','notSpam','restore')
               AND m.uid_validity=v.value AND v.value>0 AND f.is_present=1
               AND (f.uid_validity=v.value OR (f.uid_validity=0 AND NOT EXISTS (
                   SELECT 1 FROM messages other WHERE other.folder_id=f.id AND other.remote_uid>0
                     AND other.uid_validity IS NOT v.value)))
               AND (h.message_id IS NULL OR (dest.id IS NOT NULL AND p.last_error<>?8))
               AND NOT EXISTS (SELECT 1 FROM pending_ops n
                   JOIN json_each(n.payload_json,'$.remote_uids') later ON later.value=r.value
                   JOIN json_each(n.payload_json,'$.uid_validities') nv ON nv.key=v.key AND nv.value=v.value
                   WHERE n.account_id=p.account_id AND n.slot_key=p.slot_key AND n.seq>p.seq AND n.state!='settled'
                   AND json_extract(n.payload_json,'$.action') IN ('move','archive','unarchive','spam','notSpam','trash','restore'))
             ORDER BY p.seq DESC"
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![op, pulled, imap::ARCHIVE_CREATE_FAILED, imap::ARCHIVE_UNCONFIRMED,
            imap::MOVE_TARGET_UNCLEAR, imap::MOVE_UNSUPPORTED, imap::CHANGED_FOLDER, imap::MOVE_OUTCOME_UNKNOWN,
            crate::mail::sync::MISSING_TARGET],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
                r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<String>>(6)?))).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
    };
    let mut threads = BTreeSet::new();
    let mut seen = HashSet::new();
    let now = Utc::now().timestamp_millis();
    for (message, thread, role, action, target, snooze, history) in restored {
        if !seen.insert(message.clone()) { continue; }
        if let Some(history) = history {
            mailbox_returns::restore_filing(conn, &message, &history)?;
        }
        // Optimistic returns consumed the top step. Restore it only for
        // the exact source UID that the server still reports in that role.
        if matches!((action.as_str(), role.as_str()),
            ("unarchive", "archive") | ("notSpam", "spam") | ("restore", "trash")) {
            conn.execute(
                "INSERT INTO mailbox_returns(account_id,message_id,rfc_message_id,thread_id,source,source_folder,destination,snooze_until)
                 SELECT m.account_id,m.id,NULLIF(m.rfc_message_id,''),m.thread_id,d.role,d.id,?3,t.snooze_until
                 FROM messages m JOIN threads t ON t.id=m.thread_id JOIN folders d ON d.account_id=m.account_id
                 WHERE m.id=?1 AND d.id=?2 AND d.is_present IS NOT 0 AND d.role<>?3
                   AND NOT EXISTS (SELECT 1 FROM mailbox_returns WHERE message_id=m.id AND destination=?3
                       AND source_folder=d.id AND seq=(SELECT MAX(seq) FROM mailbox_returns WHERE message_id=m.id))",
                params![message, target, role],
            ).map_err(|e| e.to_string())?;
        }
        conn.execute("UPDATE messages SET in_inbox=?2='inbox',is_spam=?2='spam',is_trash=?2='trash',
            is_sent=CASE WHEN ?2='sent' THEN 1 WHEN ?3='move' THEN 0 ELSE is_sent END WHERE id=?1",
            params![message, role, action]).map_err(|e| e.to_string())?;
        let nested = conn.execute("DELETE FROM mailbox_returns WHERE seq=(SELECT MAX(seq) FROM mailbox_returns WHERE message_id=?1)
            AND destination=?2", params![message, action]).map_err(|e| e.to_string())?;
        if nested == 0 && matches!(action.as_str(), "spam" | "trash" | "archive") {
            let cleanup = match action.as_str() {
                "spam" => "DELETE FROM spam_origins WHERE message_id=?1",
                "trash" => "DELETE FROM trash_origins WHERE (account_id,folder_id,rfc_message_id,thread_id) IN
                    (SELECT account_id,folder_id,rfc_message_id,thread_id FROM messages WHERE id=?1)",
                _ => "DELETE FROM archive_origins WHERE (folder_id,remote_uid,uid_validity,thread_id) IN
                    (SELECT folder_id,remote_uid,uid_validity,thread_id FROM messages WHERE id=?1)",
            };
            conn.execute(cleanup, [&message]).map_err(|e| e.to_string())?;
        }
        if action == "trash" { rejoin_reply_drafts(conn, &thread)?; }
        conn.execute("UPDATE threads SET is_archived=?2='archive',
            snooze_until=COALESCE(snooze_until, CASE WHEN ?3>?4 THEN ?3 END) WHERE id=?1",
            params![thread, role, snooze, now])
            .map_err(|e| e.to_string())?;
        threads.insert(thread);
    }
    Ok(threads)
}

fn rejoin_reply_drafts(conn: &Connection, thread: &str) -> Result<(), String> {
    let drafts = reply_drafts_thread(thread);
    let moved = conn.execute(
        "UPDATE messages SET thread_id=?1 WHERE thread_id=?2 AND is_draft=1 AND is_spam=0 AND is_trash=0",
        params![thread, drafts],
    ).map_err(|e| e.to_string())?;
    if moved > 0 {
        recompute_thread_aggregates(conn, &drafts, &[])?;
    }
    Ok(())
}

/// Whether mail of the conversation lies in the Inbox. Snoozing hides the conversation and
/// leaves its mail where it is.
const IN_INBOX: &str = "EXISTS(SELECT 1 FROM messages
    WHERE thread_id=threads.id AND in_inbox=1 AND is_spam=0 AND is_trash=0 AND is_draft=0)";

/// Applies one thread action inside the caller's transaction and queues it for the server.
fn mutate_threads_in(
    conn: &Connection,
    req: &ThreadMutationRequest,
    spam: Option<bool>,
    report: &mut RestoreReport,
) -> Result<Vec<PendingOp>, String> {
    let now = Utc::now().timestamp_millis();
    let mut created_ops = Vec::new();
    let lookup = format!(
        "SELECT t.account_id, {LOCAL_ONLY_ACCOUNT}, t.is_trash FROM threads t JOIN accounts a ON a.id = t.account_id WHERE t.id = ?1
         AND EXISTS(SELECT 1 FROM messages m WHERE m.thread_id=t.id AND (?2 IS NULL OR m.is_spam=?2))"
    );

    let mut lookup = conn.prepare_cached(&lookup).map_err(|e| e.to_string())?;
    let mut thread_account = |thread: &str| {
        lookup.query_row(params![thread, spam], |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?, row.get::<_, bool>(2)?)))
            .optional().map_err(|e| e.to_string())
    };
    if req.action == "restore" {
        for (thread, messages) in trash_restore_targets(conn, &req.thread_ids)? {
            if let Some((account, local_only, _)) = thread_account(&thread)? {
                created_ops.extend(restore_from_trash(conn, &thread, &account, local_only, &messages, report)?);
            }
        }
        return Ok(created_ops);
    }
    let thread_ids = &req.thread_ids;
    // A pull can replace a selected conversation between rendering and clicking.
    let mut lost = 0;
    for tid in thread_ids {
        let Some((account_id, local_only, in_trash)) = thread_account(tid)? else {
            // An IMAP server that has moved the archived mail gives it a new number, and the
            // conversation a new identifier with it; the note taken then leads to the mail.
            if req.action == "unarchive" {
                let ops = undo_sent_archive(conn, tid, report)?;
                lost += usize::from(ops.is_empty());
                created_ops.extend(ops);
            } else if req.action == "notSpam" {
                let ops = spam::restore_relocated(conn, tid, report)?;
                lost += usize::from(ops.is_empty());
                created_ops.extend(ops);
            }
            continue;
        };

        // Mobile clients use unarchive for an explicit move from Trash to Inbox.
        let action = match req.action.as_str() {
            "unarchive" if in_trash => "moveToInbox",
            action => action,
        };
        if action == "trash" && spam != Some(true) {
            // Separate before collecting server targets or recording trash origins.
            separate_reply_drafts(conn, tid)?;
        }

        if action == "notSpam" {
            created_ops.extend(spam::restore(conn, &account_id, tid, local_only, None, report)?);
            continue;
        }
        let letters = letters_to_change(conn, tid, action, spam)?;
        if action == "spam" {
            if spam == Some(true) { continue; }
            spam::remember(conn, &letters)?;
        }

        if action == "archive" {
            remember_archive_origins(conn, &letters, now)?;
        }
        if action == "unarchive" {
            if let Some(ops) = mailbox_returns::unarchive(conn, tid, &account_id, local_only, report)? {
                created_ops.extend(ops);
                continue;
            }
            if let Some(ops) = restore_archive_positions(conn, tid, &account_id, report, &[])? {
                created_ops.extend(ops);
                created_ops.extend(undo_sent_archive(conn, tid, report)?);
                continue;
            }
            if local_only {
                mailbox_returns::unarchive_without_origin(conn, tid, &account_id, true, report, &[])?;
                continue;
            }
        }

        if !local_only && !matches!(action, "snooze" | "unsnooze") {
            let mut payload = mutation_targets(
                conn,
                MutationOpPayload {
                    thread_id: tid.clone(),
                    action: if action == "moveToInbox" { "unarchive".into() } else { action.into() },
                    target_folder_id: req.target_folder_id.clone(),
                    snooze_until: req.snooze_until,
                    ..Default::default()
                },
                &letters,
            )?;
            if !payload.remote_uids.is_empty() {
                if matches!(action, "archive" | "spam" | "trash" | "move") {
                    payload.prior_snooze = conn.query_row("SELECT snooze_until FROM threads WHERE id=?1", [tid],
                        |row| row.get(0)).map_err(|e| e.to_string())?;
                }
                if matches!(action, "move" | "moveToInbox") {
                    payload.filing_history = mailbox_returns::capture_filing(conn, &payload)?;
                }
            }
            let canceled = action == "unarchive" && cancel_unsent_inbox_archive(conn, &account_id, &payload, &letters)?;
            if action == "unarchive" && !canceled {
                let ops = undo_sent_archive(conn, tid, report)?;
                if !ops.is_empty() {
                    created_ops.extend(ops);
                    continue;
                }
                // A previous restore can still be displaying a vanished UID until
                // FETCH arrives. A second click must not move it to the Inbox.
                if conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages m JOIN imap_folder_moves h ON h.message_id=m.id
                     JOIN threads t ON t.id=m.thread_id WHERE m.thread_id=?1 AND t.is_archived=0 AND h.source_gone=1
                       AND NOT EXISTS(SELECT 1 FROM folders dest JOIN folders src ON src.account_id=dest.account_id
                         WHERE dest.id=h.target_folder_id AND dest.role='label' AND src.id=m.folder_id AND src.role='inbox'))",
                    [tid], |row| row.get::<_, bool>(0),
                ).map_err(|e| e.to_string())? {
                    lost += 1;
                    continue;
                }
            }
            if canceled {
                forget_archive_origins(conn, tid)?;
                report.record("inbox", None, false);
            } else if action == "unarchive" {
                created_ops.extend(mailbox_returns::unarchive_without_origin(conn, tid, &account_id, false, report, &[])?);
                continue;
            }
            let local_move = matches!(action, "spam" | "trash" | "archive" | "move" | "moveToInbox")
                && payload.remote_uids.is_empty() && payload.provider_msg_ids.is_empty();
            if !canceled && !local_move {
                created_ops.push(queue_mutation(conn, &account_id, payload)?);
            }
        }

        if matches!(action, "move" | "moveToInbox") {
            forget_archive_origins(conn, tid)?;
            mailbox_returns::clear(conn, tid, Some(&letters))?;
        }
        let update_messages = |assignment: &str| -> Result<(), String> {
            conn.prepare_cached(&format!("UPDATE messages SET {assignment} WHERE id IN (SELECT value FROM json_each(?1))"))
                .and_then(|mut stmt| stmt.execute([&letters])).map(|_| ()).map_err(|e| e.to_string())
        };
        // A later local reminder choice supersedes every outstanding rollback.
        if matches!(action, "snooze" | "unsnooze") {
            conn.execute(
                "UPDATE pending_ops SET payload_json=json_remove(payload_json,'$.prior_snooze')
                 WHERE account_id=?1 AND slot_key='thread:'||?2 AND json_extract(payload_json,'$.prior_snooze') IS NOT NULL",
                params![account_id, tid],
            ).map_err(|e| e.to_string())?;
        }
        match action {
            "archive" => {
                conn.execute(
                    "UPDATE threads SET in_inbox = 0, is_archived = 1, snooze_until = NULL, reminded = 0 WHERE id = ?1",
                    params![tid],
                )
                .map_err(|e| e.to_string())?;
                update_messages("in_inbox = 0, is_trash = 0, is_spam = 0")?;
            }
            "unarchive" | "moveToInbox" => {
                conn.execute(
                    "UPDATE threads SET in_inbox = 1, is_archived = 0, is_trash = 0, is_spam = 0 WHERE id = ?1",
                    params![tid],
                )
                .map_err(|e| e.to_string())?;
                if action == "moveToInbox" {
                    // Asked for the Inbox now, so nothing is left to remind of.
                    conn.execute("UPDATE threads SET snooze_until = NULL, reminded = 0 WHERE id = ?1", params![tid])
                        .map_err(|e| e.to_string())?;
                    update_messages("in_inbox = NOT is_draft, is_trash = 0, is_spam = 0")?;
                } else {
                    update_messages("in_inbox = NOT (is_draft OR is_sent), is_trash = 0, is_spam = 0")?;
                }
            }
            "trash" => {
                remember_trash_origins(conn, &letters, now)?;
                conn.execute(
                    "UPDATE threads SET is_trash = 1, in_inbox = 0, is_archived = 0, snooze_until = NULL WHERE id = ?1",
                    params![tid],
                )
                .map_err(|e| e.to_string())?;
                update_messages("is_trash = 1, in_inbox = 0, is_spam = 0")?;
            }
            "spam" => {
                conn.execute(
                    "UPDATE threads SET is_spam = 1, in_inbox = 0, is_archived = 0, snooze_until = NULL WHERE id = ?1",
                    params![tid],
                )
                .map_err(|e| e.to_string())?;
                update_messages("is_spam = 1, is_trash = 0, in_inbox = 0")?;
            }
            "read" => {
                conn.prepare_cached("UPDATE threads SET is_unread = 0 WHERE id = ?1")
                    .and_then(|mut stmt| stmt.execute([tid])).map_err(|e| e.to_string())?;
                update_messages("is_unread = 0")?;
            }
            "unread" => {
                conn.prepare_cached("UPDATE threads SET is_unread = 1 WHERE id = ?1")
                    .and_then(|mut stmt| stmt.execute([tid])).map_err(|e| e.to_string())?;
                update_messages("is_unread = 1")?;
            }
            "star" => {
                conn.execute(
                    "UPDATE threads SET is_starred = 1 WHERE id = ?1",
                    params![tid],
                )
                .map_err(|e| e.to_string())?;
                update_messages("is_starred = 1")?;
            }
            "unstar" => {
                conn.execute(
                    "UPDATE threads SET is_starred = 0 WHERE id = ?1",
                    params![tid],
                )
                .map_err(|e| e.to_string())?;
                update_messages("is_starred = 0")?;
            }
            "snooze" => {
                let until = req.snooze_until.unwrap_or(now + 3_600_000);
                conn.execute(
                    "UPDATE threads SET snooze_until = ?1, in_inbox = 0 WHERE id = ?2",
                    params![until, tid],
                )
                .map_err(|e| e.to_string())?;
            }
            "unsnooze" => {
                conn.execute(
                    &format!("UPDATE threads SET snooze_until=NULL, in_inbox=(reminded OR {IN_INBOX}) WHERE id=?1"),
                    params![tid],
                )
                .map_err(|e| e.to_string())?;
            }
            "move" => {
                if let Some(ref target_fid) = req.target_folder_id {
                    let (role, gmail_api): (String, bool) = conn.query_row(
                        "SELECT f.role, a.provider='gmail' AND a.auth_method='oauth'
                         FROM folders f JOIN accounts a ON a.id=f.account_id
                         WHERE f.id=?1 AND f.account_id=?2 AND f.is_present=1",
                        params![target_fid, account_id], |r| Ok((r.get(0)?, r.get(1)?)),
                    ).optional().map_err(|e| e.to_string())?.ok_or("找不到目标文件夹")?;
                    if role == "sent" {
                        if gmail_api {
                            return Err("Gmail 不允许手动添加已发送标签".into());
                        }
                        if conn.query_row(
                            "SELECT EXISTS(SELECT 1 FROM messages WHERE is_draft=1 AND id IN (SELECT value FROM json_each(?1)))",
                            [&letters], |r| r.get::<_, bool>(0),
                        ).map_err(|e| e.to_string())? {
                            return Err("草稿不能移至已发送".into());
                        }
                        update_messages("is_sent = 1")?;
                    }
                    conn.execute(
                        "UPDATE messages SET folder_id = ?1 WHERE id IN (SELECT value FROM json_each(?2)) AND remote_uid IS NULL",
                        params![target_fid, letters],
                    )
                    .map_err(|e| e.to_string())?;
                    update_messages("in_inbox = 0, is_trash = 0, is_spam = 0")?;
                    conn.execute("UPDATE threads SET reminded = 0 WHERE id = ?1", params![tid]).map_err(|e| e.to_string())?;
                    recompute_thread_aggregates(conn, tid, &[])?;
                    conn.execute(
                        "UPDATE threads SET folder_id=?1, is_archived=0, snooze_until=NULL WHERE id=?2",
                        params![target_fid, tid],
                    ).map_err(|e| e.to_string())?;
                }
            }
            _ => {}
        }

        // The regular view contains every message contributing to the unread
        // total. Changing that flag alone cannot alter the other aggregates.
        let regular_read = spam == Some(false) && matches!(action, "read" | "unread");
        if matches!(action, "spam" | "archive" | "unarchive" | "moveToInbox" | "trash")
            || (spam.is_some() && !regular_read && !matches!(action, "snooze" | "unsnooze" | "move")) {
            recompute_thread_aggregates(conn, tid, &[])?;
        }
    }
    // An undo that would do nothing says so instead of seeming to have worked.
    if lost > 0 && lost == thread_ids.len() {
        return Err("找不到原邮件".into());
    }

    Ok(created_ops)
}

/// Keep each origin until the move is reversed or superseded. A user may open
/// Archive long after the short undo window has expired.
fn remember_archive_origins(conn: &Connection, letters: &str, now: i64) -> Result<(), String> {
    mailbox_returns::push(conn, letters, "archive")?;
    conn.execute(
        "INSERT OR IGNORE INTO archive_positions(message_id,folder_id,was_sent,was_draft)
         SELECT m.id,m.folder_id,m.is_sent,m.is_draft
         FROM messages m JOIN folders f ON f.id=m.folder_id
         WHERE m.id IN (SELECT value FROM json_each(?1)) AND m.remote_uid IS NULL
           AND NOT m.is_spam AND NOT m.is_trash AND f.account_id=m.account_id AND f.role<>'archive' AND f.is_present IS NOT 0",
        [letters],
    ).map_err(|e| e.to_string())?;
    conn.prepare_cached(
        "INSERT OR REPLACE INTO archive_origins
            (thread_id, folder_id, remote_uid, uid_validity, account_id, rfc_message_id, archived_at)
         SELECT m.thread_id, m.folder_id, m.remote_uid, m.uid_validity, m.account_id, m.rfc_message_id, ?2
         FROM messages m JOIN folders f ON f.id=m.folder_id JOIN accounts a ON a.id=m.account_id
         WHERE m.id IN (SELECT value FROM json_each(?1)) AND f.role<>'archive' AND f.is_present IS NOT 0
           AND NOT m.is_spam AND NOT m.is_trash
           AND NOT EXISTS(SELECT 1 FROM mailbox_returns h WHERE h.message_id=m.id AND h.destination='archive')
           AND m.remote_uid IS NOT NULL AND COALESCE(m.uid_validity,0)>0 AND trim(m.rfc_message_id)<>''
           AND NOT (a.provider IN ('gmail','outlook') AND a.auth_method='oauth')",
    )
    .and_then(|mut stmt| stmt.execute(params![letters, now]))
    .map(|_| ())
    .map_err(|e| e.to_string())
}

// Undo can name the original conversation or the new one created by an IMAP
// pull. Follow a changed ID only for an unambiguous copy in the same account.
const ARCHIVE_ORIGIN_SCOPE: &str = "o.thread_id=?1 OR ((o.account_id,o.rfc_message_id) IN (
    SELECT m.account_id,m.rfc_message_id FROM messages m JOIN folders f ON f.id=m.folder_id
    JOIN threads t ON t.id=m.thread_id
    WHERE m.thread_id=?1 AND (f.role='archive' OR (t.is_archived AND f.role IN ('spam','trash')))
      AND m.is_spam=0 AND m.is_trash=0
      AND m.remote_uid IS NOT NULL AND COALESCE(m.uid_validity,0)>0
    GROUP BY m.account_id,m.rfc_message_id HAVING COUNT(*)=1
) AND (SELECT COUNT(*) FROM archive_origins other WHERE other.account_id=o.account_id
       AND other.rfc_message_id=o.rfc_message_id)=1)";

fn forget_archive_origins(conn: &Connection, thread_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM archive_positions WHERE message_id IN (SELECT id FROM messages WHERE thread_id=?1)",
        [thread_id]).map_err(|e| e.to_string())?;
    conn.prepare_cached(&format!("DELETE FROM archive_origins AS o WHERE {ARCHIVE_ORIGIN_SCOPE}"))
        .and_then(|mut stmt| stmt.execute([thread_id]))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// API messages keep their IDs. Local drafts, SMTP copies and POP mail use the
/// same positions but have no provider operation to send.
fn restore_archive_positions(
    conn: &Connection, thread: &str, account: &str, report: &mut RestoreReport, handled: &[String],
) -> Result<Option<Vec<PendingOp>>, String> {
    let mut stmt = conn.prepare_cached(
        "SELECT m.id,f.id,f.role,p.was_sent,p.was_draft,
                a.auth_method='oauth' AND a.provider IN ('gmail','outlook') AND m.provider_msg_id<>m.id
         FROM messages m JOIN archive_positions p ON p.message_id=m.id
         JOIN folders f ON f.id=p.folder_id AND f.account_id=m.account_id AND f.is_present IS NOT 0
         JOIN accounts a ON a.id=m.account_id WHERE m.thread_id=?1 AND m.account_id=?2",
    ).map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![thread, account], |r| Ok((
        r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
        r.get::<_, bool>(3)?, r.get::<_, bool>(4)?, r.get::<_, bool>(5)?,
    ))).map_err(|e| e.to_string())?;
    let mut positions = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?;
    positions.retain(|(id, ..)| !handled.contains(id));
    if positions.is_empty() {
        return Ok(None);
    }
    let mut groups = BTreeMap::<String, Vec<String>>::new();
    for (id, folder, role, sent, draft, remote) in positions {
        conn.execute("DELETE FROM archive_positions WHERE message_id=?1", [&id]).map_err(|e| e.to_string())?;
        report.record(&role, Some(&folder), false);
        conn.execute(
            "UPDATE messages SET folder_id=?2, in_inbox=?3, is_spam=?4, is_trash=?5, is_sent=?6, is_draft=?7 WHERE id=?1",
            params![id, folder, role == "inbox", role == "spam", role == "trash", sent, draft],
        ).map_err(|e| e.to_string())?;
        if remote {
            groups.entry(folder).or_default().push(id);
        }
    }
    let mut ops = Vec::new();
    for (folder, ids) in groups {
        ops.extend(enqueue_restore(conn, account, MutationOpPayload {
            thread_id: thread.to_owned(), action: "unarchive".into(), target_folder_id: Some(folder),
            ..Default::default()
        }, &ids)?);
    }
    conn.execute("UPDATE threads SET is_archived=0 WHERE id=?1", [thread]).map_err(|e| e.to_string())?;
    recompute_thread_aggregates(conn, thread, &[])?;
    Ok(Some(ops))
}

/// Takes a conversation back out of the archive once its move is on the way to the server or
/// done: every message to the folder it was in. Mail the last sync has read in the archive is
/// moved by its number there. For the rest the server is asked by Message-ID, since its number
/// in the archive is not known here yet. Nothing is queued without a note from the archiving.
fn undo_sent_archive(conn: &Connection, thread_id: &str, report: &mut RestoreReport) -> Result<Vec<PendingOp>, String> {
    undo_sent_archive_except(conn, thread_id, report, &[])
}

fn undo_sent_archive_except(
    conn: &Connection, thread_id: &str, report: &mut RestoreReport, handled: &[String],
) -> Result<Vec<PendingOp>, String> {
    struct Origin {
        bound: bool,
        copy: Option<String>,
        account: String,
        folder: String,
        remote_name: String,
        role: String,
        uid: i64,
        epoch: i64,
        message_id: String,
        original_thread: String,
    }
    let origins: Vec<Origin> = {
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT o.account_id, o.folder_id, f.remote_name, f.role, o.remote_uid, o.uid_validity, o.rfc_message_id, o.thread_id,
                    o.target_folder_id IS NOT NULL,
                    CASE WHEN o.target_folder_id IS NOT NULL THEN (
                        SELECT m.id FROM messages m WHERE m.account_id=o.account_id AND m.rfc_message_id=o.rfc_message_id
                          AND (m.thread_id=?1 OR o.thread_id=?1) AND {copy}
                        ORDER BY EXISTS(SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id) LIMIT 1) END
             FROM archive_origins o JOIN folders f ON f.id=o.folder_id AND f.account_id=o.account_id
             WHERE f.is_present IS NOT 0 AND ({ARCHIVE_ORIGIN_SCOPE})
             ORDER BY f.role='inbox' DESC, o.folder_id, o.remote_uid",
            copy = return_copy(),
        )).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([thread_id], |row| Ok(Origin {
            account: row.get(0)?, folder: row.get(1)?, remote_name: row.get(2)?, role: row.get(3)?,
            uid: row.get(4)?, epoch: row.get(5)?, message_id: row.get(6)?, original_thread: row.get(7)?,
            bound: row.get(8)?, copy: row.get(9)?,
        })).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?
    };

    if origins.iter().any(|o| o.bound && o.copy.is_none()) {
        return Err(crate::mail::imap::MOVED_UID_PENDING.into());
    }
    let excluded = mailbox_returns::excluded_copies(conn, thread_id, "archive")?;
    // Consume the same scope before restoring spam/trash flags changes it.
    if handled.is_empty() {
        forget_archive_origins(conn, thread_id)?;
    }
    // One operation per folder the mail goes back to, the Inbox first.
    let mut ops: Vec<(String, MutationOpPayload)> = Vec::new();
    let mut threads = BTreeSet::new();
    let mut taken = handled.to_vec();
    for origin in &origins {
        // Still listed where it was, or read there again under another number.
        let mut here: Option<(String, String, i64, i64)> = None;
        if origin.original_thread == thread_id {
            let mut stmt = conn.prepare_cached(
                "SELECT id, thread_id, remote_uid, uid_validity FROM messages
                 WHERE account_id=?1 AND folder_id=?2 AND rfc_message_id=?3
                   AND remote_uid IS NOT NULL AND COALESCE(uid_validity,0)>0
                 ORDER BY remote_uid=?4 AND uid_validity=?5 DESC, remote_uid DESC",
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map(params![origin.account, origin.folder, origin.message_id, origin.uid, origin.epoch], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            }).map_err(|e| e.to_string())?;
            for row in rows {
                let row: (String, String, i64, i64) = row.map_err(|e| e.to_string())?;
                if !taken.contains(&row.0) && origin.copy.as_ref().is_none_or(|id| id == &row.0) {
                    here = Some(row);
                    break;
                }
            }
        }
        let mut archived: Option<(String, String, String, i64, i64)> = None;
        if here.is_none() {
            let mut stmt = conn.prepare_cached(
                "SELECT m.id, m.thread_id, f.remote_name, m.remote_uid, m.uid_validity
                 FROM messages m JOIN folders f ON f.id=m.folder_id JOIN threads t ON t.id=m.thread_id
                 WHERE m.account_id=?1 AND m.rfc_message_id=?2 AND f.is_present IS NOT 0
                   AND (f.role='archive' OR (m.thread_id=?3 AND t.is_archived=1 AND f.role IN ('spam','trash')))
                   AND m.remote_uid IS NOT NULL AND COALESCE(m.uid_validity,0)>0 AND m.is_trash=0 AND m.is_spam=0
                   AND (m.thread_id=?3 OR ?3=?4)
                 ORDER BY m.thread_id=?3 DESC, f.role='archive' DESC, m.remote_uid DESC",
            ).map_err(|e| e.to_string())?;
            let rows = stmt.query_map(params![origin.account, origin.message_id, thread_id, origin.original_thread], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            }).map_err(|e| e.to_string())?;
            for row in rows {
                let row: (String, String, String, i64, i64) = row.map_err(|e| e.to_string())?;
                if !taken.contains(&row.0) && origin.copy.as_ref().is_none_or(|id| id == &row.0) {
                    archived = Some(row);
                    break;
                }
            }
        }
        if !handled.is_empty() {
            if !here.as_ref().is_some_and(|row| row.1 == thread_id)
                && !archived.as_ref().is_some_and(|row| row.1 == thread_id) {
                continue;
            }
            conn.execute("DELETE FROM archive_origins WHERE thread_id=?1 AND folder_id=?2 AND remote_uid=?3 AND uid_validity=?4",
                params![origin.original_thread, origin.folder, origin.uid, origin.epoch]).map_err(|e| e.to_string())?;
        }
        report.record(&origin.role, Some(&origin.folder), false);
        let position = match ops.iter().position(|(folder, _)| *folder == origin.folder) {
            Some(position) => position,
            None => {
                ops.push((origin.folder.clone(), MutationOpPayload {
                    // The archive's own slot, so that this waits for a move still under way.
                    thread_id: thread_id.to_owned(),
                    action: "unarchive".into(),
                    target_folder_id: Some(origin.folder.clone()),
                    ..Default::default()
                }));
                ops.len() - 1
            }
        };
        let payload = &mut ops[position].1;
        payload.rfc_message_ids.push(origin.message_id.clone());
        if let Some((_, _, folder, uid, epoch)) = &archived {
            payload.uid_validities.insert(folder.clone(), *epoch);
            payload.remote_uids.push((folder.clone(), *uid));
        } else {
            let (uid, epoch) = here.as_ref().map_or((origin.uid, origin.epoch), |(_, _, uid, epoch)| (*uid, *epoch));
            payload.uid_validities.insert(origin.remote_name.clone(), epoch);
            payload.remote_uids.push((origin.remote_name.clone(), uid));
        }
        let visible = here.map(|(id, thread, ..)| (id, thread)).or(archived.map(|(id, thread, ..)| (id, thread)));
        if let Some((id, thread)) = visible {
            conn.execute(
                "UPDATE messages SET in_inbox=?2, is_sent=?3, is_draft=?4, is_spam=?5, is_trash=?6 WHERE id=?1",
                params![id, origin.role == "inbox", origin.role == "sent", origin.role == "drafts",
                        origin.role == "spam", origin.role == "trash"],
            ).map_err(|e| e.to_string())?;
            taken.push(id);
            threads.insert(thread);
        }
    }
    let mut created = Vec::with_capacity(ops.len());
    for (_, payload) in ops {
        created.push(queue_mutation(conn, &origins[0].account, payload)?);
    }
    // A sibling may have lost its origin (e.g. a folder removed on another
    // device). Only apply fallback to still-archived, unhandled copies.
    if !taken.is_empty() {
        if let Some(account) = conn.query_row("SELECT account_id FROM threads WHERE id=?1", [thread_id],
            |row| row.get::<_, String>(0)).optional().map_err(|e| e.to_string())? {
            taken.extend(excluded);
            created.extend(mailbox_returns::unarchive_without_origin(conn, thread_id, &account, false, report, &taken)?);
        }
    }
    for thread in threads {
        conn.execute("UPDATE threads SET is_archived=0 WHERE id=?1", [&thread]).map_err(|e| e.to_string())?;
        recompute_thread_aggregates(conn, &thread, &[])?;
    }
    Ok(created)
}

/// Record the visible location, even when a draft or an IMAP UID still names
/// the folder it belonged to before the last Archive or Junk action.
fn remember_trash_origins(conn: &Connection, letters: &str, now: i64) -> Result<(), String> {
    const KEPT_FOR: i64 = 180 * 24 * 3_600_000;
    mailbox_returns::push(conn, letters, "trash")?;
    conn.execute("DELETE FROM trash_origins WHERE trashed_at < ?1", [now - KEPT_FOR])
        .map_err(|e| e.to_string())?;
    // The same mail can sit in several folders: a message sent to oneself is in Sent and in
    // the Inbox, and Gmail over IMAP keeps a copy under each label. Each copy has its own note.
    conn.execute(
        &format!("INSERT OR REPLACE INTO trash_origins
            (account_id, rfc_message_id, thread_id, folder_id, in_inbox, was_archived, trashed_at)
         SELECT m.account_id, m.rfc_message_id, m.thread_id, m.folder_id, m.in_inbox, 0, ?2
         FROM messages m JOIN threads t ON t.id=m.thread_id
         WHERE m.id IN (SELECT value FROM json_each(?1)) AND m.is_trash=0 AND m.is_spam=0
           AND (NOT t.is_archived OR {LABELLED_COPY})
           AND NOT EXISTS(SELECT 1 FROM mailbox_returns h WHERE h.message_id=m.id AND h.destination='trash')
           AND m.folder_id IS NOT NULL AND trim(m.rfc_message_id)<>''"),
        params![letters, now],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

/// A Gmail message under one of the user's labels. Its conversation counts as archived, since
/// All Mail lists everything, yet this row has a folder of its own to go back to. Only while
/// an archiving waits to take the label away it does not.
const LABELLED_COPY: &str = "(instr(COALESCE(m.provider_msg_id,''),'gmail-imap:')=1
    AND EXISTS(SELECT 1 FROM folders own WHERE own.id=m.folder_id AND own.role='label')
    AND NOT EXISTS(SELECT 1 FROM archive_origins leaving WHERE leaving.account_id=m.account_id
        AND leaving.folder_id=m.folder_id AND leaving.remote_uid=m.remote_uid AND leaving.uid_validity=m.uid_validity))";

/// A row of All Mail whose message is listed under a label or in the Inbox too. That other row
/// says where the message is.
const LISTED_ELSEWHERE: &str = "(instr(COALESCE(m.provider_msg_id,''),'gmail-imap:')=1
    AND EXISTS(SELECT 1 FROM folders own WHERE own.id=m.folder_id AND own.role='archive')
    AND EXISTS(SELECT 1 FROM messages other JOIN folders place ON place.id=other.folder_id
        WHERE other.thread_id=m.thread_id AND other.provider_msg_id=m.provider_msg_id AND place.role<>'archive'
          AND NOT other.is_spam AND NOT other.is_trash))";

// Keep COPYUID and the pre-MOVE boundary beyond the lifetime of the source
// placeholder. Without an exact UID the eligible copy must also be unique.
const RECEIVED_COPY: &str = "(m.folder_id=o.target_folder_id AND m.uid_validity=o.target_epoch AND m.remote_uid>=o.min_uid
     AND (m.remote_uid=o.target_uid OR (o.target_uid=0 AND NOT EXISTS (
         SELECT 1 FROM messages sibling WHERE sibling.folder_id=m.folder_id AND sibling.uid_validity=m.uid_validity
           AND sibling.remote_uid>=o.min_uid AND sibling.rfc_message_id=m.rfc_message_id AND sibling.id<>m.id))))";

fn return_copy() -> String {
    format!("(o.target_folder_id IS NULL OR {RECEIVED_COPY} OR
    EXISTS(SELECT 1 FROM imap_folder_moves moved WHERE moved.message_id=m.id
        AND moved.target_folder_id=o.target_folder_id AND moved.target_epoch=o.target_epoch
        AND moved.target_uid=o.target_uid AND moved.min_uid=o.min_uid))")
}

fn trash_restore_targets(conn: &Connection, thread_ids: &[String]) -> Result<BTreeMap<String, Vec<String>>, String> {
    // Resolving an old thread to a new one must never widen the selection
    // to every message in the new conversation.
    let mut stmt = conn.prepare_cached(&format!(
        "WITH direct AS (SELECT thread_id,id FROM messages m WHERE thread_id=?1 AND is_trash=1
             -- A server can keep old versions of a draft there, which nobody threw away.
             AND (NOT is_draft OR NOT EXISTS(SELECT 1 FROM messages other WHERE other.thread_id=m.thread_id
                      AND other.is_trash=1 AND NOT other.is_draft)
                  OR EXISTS(SELECT 1 FROM trash_origins o WHERE o.account_id=m.account_id AND o.thread_id=m.thread_id
                      AND o.rfc_message_id=m.rfc_message_id)
                  OR EXISTS(SELECT 1 FROM mailbox_returns h WHERE h.message_id=m.id AND h.destination='trash'))),
         scoped AS (SELECT 1 FROM trash_origins WHERE thread_id=?1 AND target_folder_id IS NOT NULL
                    UNION ALL SELECT 1 FROM mailbox_returns WHERE thread_id=?1 AND destination='trash' AND target_folder_id IS NOT NULL
                    UNION ALL SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM direct))
         SELECT thread_id,id FROM direct WHERE NOT EXISTS (SELECT 1 FROM scoped)
         UNION SELECT m.thread_id,m.id FROM trash_origins o
           JOIN messages m ON m.account_id=o.account_id AND m.rfc_message_id=o.rfc_message_id
           WHERE o.thread_id=?1 AND m.is_trash=1 AND EXISTS (SELECT 1 FROM scoped) AND {copy}
             AND (o.target_folder_id IS NOT NULL OR m.folder_id=o.folder_id OR NOT EXISTS (
                 SELECT 1 FROM messages other WHERE other.account_id=m.account_id AND other.is_trash=1
                    AND other.rfc_message_id=m.rfc_message_id AND other.id<>m.id))
         UNION SELECT m.thread_id,m.id FROM mailbox_returns h JOIN messages m ON {history}
           WHERE h.thread_id=?1 AND h.destination='trash' AND m.is_trash=1 AND EXISTS (SELECT 1 FROM scoped)",
        copy = return_copy(),
        history = mailbox_returns::match_sql(),
    )).map_err(|e| e.to_string())?;
    let mut targets = BTreeMap::<String, Vec<String>>::new();
    for tid in thread_ids {
        let rows = stmt.query_map([tid], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (thread, id) = row.map_err(|e| e.to_string())?;
            targets.entry(thread).or_default().push(id);
        }
    }
    Ok(targets)
}

/// Puts the trashed messages of a conversation back where they were before they went to the
/// Trash and queues the same for the server. `only` limits it to those messages. Mail whose
/// earlier place is not known (deleted on another device, or long ago) goes to the Inbox;
/// the user's own sent mail and drafts go back to Sent and Drafts.
fn restore_from_trash(
    conn: &Connection,
    thread_id: &str,
    account_id: &str,
    local_only: bool,
    only: &[String],
    report: &mut RestoreReport,
) -> Result<Vec<PendingOp>, String> {
    let trashed: Vec<(String, String, bool, bool, Option<String>, bool)> = {
        let mut stmt = conn.prepare_cached(
            "SELECT id, rfc_message_id, is_draft, is_sent, folder_id, instr(COALESCE(provider_msg_id,''),?2)=1 FROM messages
             WHERE thread_id=?1 AND is_trash=1 ORDER BY date, rowid",
        ).map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![thread_id, GMAIL_IMAP_PREFIX],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())?
            .into_iter()
            .filter(|(id, ..)| only.contains(id))
            .collect()
    };
    if trashed.is_empty() {
        return Ok(Vec::new());
    }
    let role_folder = |role: &str| folder_for_role(conn, account_id, role);

    // One queued operation per destination; most conversations have a single one.
    let mut groups: Vec<(Option<String>, bool, Vec<String>)> = Vec::new();
    let mut was_archived = false;
    let mut last_folder = None;
    // The notes already given to a copy of the same message in this conversation.
    let mut taken: Vec<(&str, String)> = Vec::new();
    let mut consumed = BTreeSet::new();
    let mut snooze = None;
    for (id, rfc_message_id, is_draft, is_sent, own_folder, gmail) in &trashed {
        // The Inbox first, then a folder of the user's, then the archive.
        let noted: Vec<(String, bool, bool, String)> = {
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT o.folder_id, o.in_inbox, o.was_archived, f.role FROM trash_origins o
                 JOIN folders f ON f.id=o.folder_id AND f.account_id=o.account_id
                 JOIN messages m ON m.id=?3 AND m.account_id=o.account_id
                 WHERE o.account_id=?1 AND o.rfc_message_id=?2 AND trim(?2)<>'' AND {copy}
                   AND f.is_present IS NOT 0 AND f.role <> 'trash'
                 ORDER BY o.target_folder_id IS NOT NULL DESC, o.in_inbox DESC, f.role NOT IN ('archive','all') DESC, o.folder_id",
                copy = return_copy(),
            )).map_err(|e| e.to_string())?;
            let rows = stmt.query_map(params![account_id, rfc_message_id, id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?
        };
        let free = |folder: &String| !taken.iter().any(|(message, used)| *message == rfc_message_id.as_str() && used == folder);
        // A copy that has not been read again since it was trashed still names the folder it
        // was in. After a MOVE, only a matching receipt can claim a bound origin.
        // Gmail's one copy in the Trash stands for the label the message had and for All Mail,
        // which lists everything. The label says more.
        let labelled = *gmail && noted.iter().any(|(folder, .., role)| role == "label" && free(folder))
            && trashed.iter().filter(|(_, rfc, ..)| rfc == rfc_message_id).count() == 1;
        let step = mailbox_returns::pop(conn, id, "trash")?.filter(|step| !labelled || step.role != "archive");
        let origin = if let Some(step) = step {
            snooze = snooze.max(step.snooze);
            (!step.fallback).then_some((step.folder, step.role == "inbox", step.role == "archive", step.role))
        } else {
            consumed.insert((rfc_message_id, id));
            noted.iter()
                .find(|(folder, ..)| own_folder.as_ref() == Some(folder) && free(folder))
                .or_else(|| noted.iter().find(|(folder, ..)| free(folder)))
                .cloned()
        };
        if let Some((folder, ..)) = &origin {
            taken.push((rfc_message_id.as_str(), folder.clone()));
        }
        let fallback = origin.is_none();
        let (folder, in_inbox, archived, role) = match origin {
            Some((folder, in_inbox, archived, role)) => (Some(folder), in_inbox, archived, role),
            None if *is_draft => (role_folder("drafts")?, false, false, "drafts".into()),
            None if *is_sent => (role_folder("sent")?, false, false, "sent".into()),
            None => (role_folder("inbox")?, true, false, "inbox".into()),
        };
        report.record(if archived { "archive" } else { &role }, folder.as_deref(), fallback);
        conn.execute(
            "UPDATE messages SET is_trash=0, in_inbox=?2, is_spam=?3,
                 is_sent=is_sent OR ?4, is_draft=is_draft OR ?5,
                 folder_id=CASE WHEN remote_uid IS NULL THEN COALESCE(?6,folder_id) ELSE folder_id END WHERE id=?1",
            params![id, in_inbox, role == "spam", role == "sent", role == "drafts", folder],
        ).map_err(|e| e.to_string())?;
        was_archived |= archived;
        last_folder.clone_from(&folder);
        match groups.iter_mut().find(|(target, ..)| *target == folder) {
            Some((.., ids)) => ids.push(id.clone()),
            None => groups.push((folder, in_inbox, vec![id.clone()])),
        }
    }
    for (rfc_message_id, id) in consumed {
        conn.execute(
            &format!("DELETE FROM trash_origins AS o WHERE account_id=?1 AND rfc_message_id=?2
                AND EXISTS (SELECT 1 FROM messages m WHERE m.id=?3 AND {copy})", copy = return_copy()),
            params![account_id, rfc_message_id, id],
        ).map_err(|e| e.to_string())?;
    }
    // The Inbox goes first: where the server keeps one message for several copies, the first
    // move decides where it ends up.
    groups.sort_by_key(|(_, in_inbox, _)| !in_inbox);

    let mut ops = Vec::new();
    if !local_only {
        for (target, _, ids) in &groups {
            ops.extend(enqueue_restore(
                conn, account_id,
                MutationOpPayload {
                    thread_id: thread_id.to_owned(),
                    action: "restore".into(),
                    target_folder_id: target.clone(),
                    ..Default::default()
                },
                ids,
            )?);
        }
    }
    if trashed.iter().any(|(_, _, draft, ..)| !draft) {
        rejoin_reply_drafts(conn, thread_id)?;
    }
    recompute_thread_aggregates(conn, thread_id, &[])?;
    // Until the next sync has read the mail in its old place, its rows still name the
    // Trash as their folder. The conversation is listed in the old place right away.
    conn.execute(
        "UPDATE threads SET
            folder_id = CASE WHEN is_trash=0 AND ?2 IS NOT NULL THEN ?2 ELSE folder_id END,
            snooze_until = COALESCE(?4,snooze_until),
            is_archived = CASE WHEN in_inbox=1 OR is_trash=1 THEN is_archived
                WHEN ?3 OR EXISTS(SELECT 1 FROM folders f WHERE f.id=?2 AND f.role='archive') THEN 1
                ELSE is_archived END
         WHERE id=?1",
        params![thread_id, last_folder, was_archived, snooze.filter(|until| *until > Utc::now().timestamp_millis())],
    ).map_err(|e| e.to_string())?;
    Ok(ops)
}

// A thread's folder follows its newest message. Other IMAP copies and Gmail labels
// can put the same thread in additional folders. Count each extra pair only once.
// During MOVE the old UID remains usable for reconciliation, not for display.
// CROSS JOIN keeps the small folder set first, including when there are no
// confirmed moves. Otherwise counting the sidebar can scan the entire mailbox.
fn additional_folder_threads(scope: &str) -> String {
    format!("WITH selected AS (SELECT id,account_id,remote_name FROM folders WHERE {scope}),
      imap AS (
        SELECT f.id AS folder_id,m.id,m.account_id,m.thread_id FROM selected f
        CROSS JOIN messages m ON m.folder_id=f.id AND m.account_id=f.account_id
        WHERE m.remote_uid IS NOT NULL AND m.in_inbox=0 AND m.is_spam=0 AND m.is_trash=0
          AND NOT EXISTS (SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id)
        UNION ALL
        SELECT f.id,m.id,m.account_id,m.thread_id FROM selected f
        CROSS JOIN imap_folder_moves h ON h.target_folder_id=f.id
        CROSS JOIN messages m ON m.id=h.message_id AND m.account_id=f.account_id
        WHERE m.in_inbox=0 AND m.is_spam=0 AND m.is_trash=0
      ), members AS (
        SELECT f.id AS folder_id,m.thread_id FROM selected f
        CROSS JOIN message_labels l ON l.label=f.remote_name
        JOIN messages m ON m.id=l.message_id AND m.account_id=f.account_id
        WHERE m.is_spam=0 AND m.is_trash=0
        UNION
        SELECT m.folder_id,m.thread_id FROM imap m
        CROSS JOIN threads t ON t.id=m.thread_id
        WHERE (t.folder_id IS NOT m.folder_id OR (t.is_archived=1 AND EXISTS (
              SELECT 1 FROM messages sibling JOIN folders f ON f.id=sibling.folder_id
              WHERE sibling.thread_id=t.id AND f.role='archive' AND sibling.is_trash=0 AND sibling.is_spam=0)))
          AND NOT EXISTS (SELECT 1 FROM pending_ops p WHERE p.account_id=m.account_id
            AND p.slot_key='thread:'||m.thread_id AND p.state!='settled' AND (p.state IN ('pending','failed')
              OR (p.state='review' AND p.last_error=?))
            AND json_extract(p.payload_json,'$.action') IN ('move','restore','notSpam','archive','unarchive','spam','trash')
            AND COALESCE(json_extract(p.payload_json,'$.message_id'),m.id)=m.id)
      ) SELECT t.account_id,m.folder_id,t.id AS thread_id,t.is_unread FROM members m
        CROSS JOIN threads t ON t.id=m.thread_id WHERE t.is_trash=0 AND t.is_spam=0
        AND (t.folder_id IS NOT m.folder_id OR t.is_archived=1)")
}

// A newer reply can put the conversation in Inbox while an earlier message
// is still in Archive. Gmail's All Mail also includes unarchived messages.
const EXTRA_ARCHIVE_THREADS: &str = "
    SELECT DISTINCT t.account_id,t.id AS thread_id,t.is_unread
    FROM folders f CROSS JOIN messages m ON m.folder_id=f.id AND m.account_id=f.account_id
    JOIN threads t ON t.id=m.thread_id
    WHERE f.role='archive' AND f.is_present=1 AND (? IS NULL OR f.account_id=?)
      AND t.is_archived=0 AND t.is_trash=0 AND t.is_spam=0
      AND m.remote_uid IS NOT NULL AND m.in_inbox=0 AND m.is_spam=0 AND m.is_trash=0
      AND COALESCE(m.provider_msg_id,'') NOT LIKE 'gmail-imap:%'
      AND NOT EXISTS (SELECT 1 FROM imap_folder_moves h WHERE h.message_id=m.id)
      AND NOT EXISTS (SELECT 1 FROM pending_ops p WHERE p.account_id=m.account_id
          AND p.slot_key='thread:'||m.thread_id AND (p.state IN ('pending','failed')
            OR (p.state='review' AND p.last_error=?))
          AND json_extract(p.payload_json,'$.action') IN ('move','restore','notSpam','archive','unarchive','spam','trash')
          AND COALESCE(json_extract(p.payload_json,'$.message_id'),m.id)=m.id)";

/// Conditions on `threads t` that select one folder view with its filters. The list and
/// folder-wide actions share them, so "everything in this folder" means exactly the mail shown.
fn thread_scope_filter(
    account_id: Option<&str>,
    folder_role: &str,
    folder_id: Option<&str>,
    only_unread: bool,
    has_attachment: bool,
) -> (Vec<String>, Vec<rusqlite::types::Value>) {
    let mut conditions = Vec::new();
    let mut bind_values: Vec<rusqlite::types::Value> = Vec::new();

    if let Some(acc) = account_id {
        // In the spam folder the conversations come from the short list of spam messages.
        // The leading `+` only keeps SQLite from starting at the account's index instead,
        // which would visit every conversation of the account; the comparison is the same.
        conditions.push(if folder_role == "spam" { "+t.account_id = ?" } else { "t.account_id = ?" }.to_string());
        bind_values.push(acc.to_string().into());
    }

    match folder_role {
        "inbox" => {
            conditions.push("t.in_inbox = 1 AND t.is_trash = 0 AND t.is_spam = 0 AND t.snooze_until IS NULL".to_string());
        }
        "starred" => {
            conditions.push("t.is_starred = 1 AND t.is_trash = 0 AND t.is_spam = 0".to_string());
        }
        "snoozed" => {
            conditions.push("t.snooze_until IS NOT NULL AND t.is_trash = 0 AND t.is_spam = 0".to_string());
        }
        // An answer stays in Sent, and one still being written in Drafts, when the conversation
        // is archived. In Gmail nearly every conversation counts as archived.
        "sent" => {
            conditions.push("t.is_sent = 1 AND t.is_trash = 0 AND t.is_spam = 0".to_string());
        }
        "drafts" => {
            conditions.push("t.is_draft = 1 AND t.is_trash = 0 AND t.is_spam = 0".to_string());
        }
        "archive" => {
            conditions.push(format!("(t.is_archived=1 OR t.id IN (SELECT thread_id FROM ({EXTRA_ARCHIVE_THREADS})))
                AND t.is_trash=0 AND t.is_spam=0"));
            bind_values.extend([account_id.map(str::to_owned).into(), account_id.map(str::to_owned).into(),
                crate::mail::imap::MOVE_OUTCOME_UNKNOWN.to_owned().into()]);
        }
        "spam" => {
            // The spam threads are read once from the small index kept for them
            // (idx_messages_spam). The earlier per-thread EXISTS made every conversation of
            // the mailbox look for a spam message of its own.
            conditions.push("t.id IN (SELECT m.thread_id FROM messages m WHERE m.is_spam=1 AND m.is_trash=0)".to_string());
        }
        "trash" => {
            conditions.push("t.is_trash = 1".to_string());
        }
        "flow" => {
            conditions.push("t.in_inbox = 1 AND t.is_trash = 0 AND t.is_spam = 0 AND t.snooze_until IS NULL".to_string());
        }
        _ => {
            if let Some(fid) = folder_id {
                let extra = additional_folder_threads("id=?");
                conditions.push(format!("((t.folder_id=? AND t.is_archived=0) OR t.id IN
                    (SELECT thread_id FROM ({extra}))) AND t.is_trash=0 AND t.is_spam=0"));
                bind_values.push(fid.to_string().into());
                bind_values.push(fid.to_string().into());
                bind_values.push(crate::mail::imap::MOVE_OUTCOME_UNKNOWN.to_string().into());
            }
        }
    }

    if only_unread {
        conditions.push(if folder_role == "spam" {
            "EXISTS(SELECT 1 FROM messages m WHERE m.thread_id=t.id AND m.is_spam=1 AND m.is_trash=0 AND m.is_unread=1)"
        } else {
            "t.is_unread = 1"
        }.to_string());
    }
    if has_attachment {
        conditions.push("t.has_attachments = 1".to_string());
    }

    (conditions, bind_values)
}

/// Which of a message's flags have a change queued that has not reached the server yet. A sync
/// must not write the server's value over those: it was read before the change was sent. The
/// change counts while it waits (`pending`) or will be tried again (`failed`); once it is sent
/// (and removed), held for review or dismissed, the server's flags apply again. (A reply sent
/// here is kept in `answered_here`, which no sync writes, so `is_answered` follows the server.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct QueuedFlags {
    unread: bool,
    starred: bool,
    location: bool,
}

impl QueuedFlags {
    fn add(&mut self, action: &str) {
        match action {
            "read" | "unread" => self.unread = true,
            "star" | "unstar" => self.starred = true,
            "archive" | "unarchive" | "spam" | "notSpam" | "trash" | "restore" | "move" => self.location = true,
            _ => {}
        }
    }
}

/// The account's (`?1`) operations that change a flag and are still to be sent.
const QUEUED_FLAG_OPS: &str = "p.account_id=?1 AND (p.state IN ('pending','failed')
      OR (p.state='review' AND instr(p.last_error,?4)=1))
      AND json_extract(p.payload_json,'$.action') IN ('read','unread','star','unstar')";

/// [`QueuedFlags`] by UID for one IMAP folder (`folder`, its id) at UIDVALIDITY `epoch`. An
/// operation names a message by the folder's name on the server and its UID, and records the
/// UIDVALIDITY it was taken at.
fn queued_imap_flags(conn: &Connection, folder: &str, epoch: i64) -> Result<HashMap<i64, QueuedFlags>, String> {
    let Some((account, remote_name)) = conn
        .query_row("SELECT account_id,COALESCE(remote_name,'INBOX') FROM folders WHERE id=?1", [folder], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .optional()
        .map_err(|e| e.to_string())?
    else {
        return Ok(HashMap::new());
    };
    let mut stmt = conn
        .prepare_cached(&format!(
            "SELECT COALESCE(json_extract(b.value,'$[0]'),json_extract(r.value,'$[1]')),json_extract(p.payload_json,'$.action')
             FROM pending_ops p JOIN json_each(p.payload_json,'$.remote_uids') r ON json_extract(r.value,'$[0]')=?2
             LEFT JOIN json_each(p.payload_json,'$.rebound_uids') b ON b.key=CAST(r.key AS TEXT)
             WHERE {QUEUED_FLAG_OPS}
               AND CASE WHEN b.key IS NOT NULL THEN json_extract(b.value,'$[1]')=?3 ELSE NOT EXISTS(
                  SELECT 1 FROM json_each(p.payload_json,'$.uid_validities') v WHERE v.key=?2 AND v.value IS NOT ?3) END"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![account, remote_name, epoch, crate::mail::sync::FLAG_RETRIES_EXHAUSTED],
            |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    let mut held: HashMap<i64, QueuedFlags> = HashMap::new();
    for row in rows {
        let (uid, action) = row.map_err(|e| e.to_string())?;
        if let Some(uid) = uid {
            held.entry(uid).or_default().add(&action);
        }
    }
    Ok(held)
}

// The old message owns its scan and tasks through cascading foreign keys.
// Transfer them before retiring the obsolete UID.
fn retire_moved_source(conn: &Connection, source: &str, message: &str, thread: &str) -> Result<(), String> {
    conn.execute("INSERT OR IGNORE INTO mail_todo_scans(message_id)
                  SELECT ?2 FROM mail_todo_scans WHERE message_id=?1", params![source, message])
        .map_err(|e| e.to_string())?;
    conn.execute("UPDATE mail_todos SET message_id=?2 WHERE message_id=?1", params![source, message])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM messages WHERE id=?1 AND thread_id=?2", params![source, thread])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// [`QueuedFlags`] for one stored message. An operation names it by folder and UID (IMAP, at
/// the UIDVALIDITY it recorded) or by its provider id (Gmail, Outlook).
fn queued_message_flags(conn: &Connection, message_id: &str) -> Result<QueuedFlags, String> {
    let Some(account) = conn
        .query_row("SELECT account_id FROM messages WHERE id=?1", [message_id], |r| r.get::<_, String>(0))
        .optional()
        .map_err(|e| e.to_string())?
    else {
        return Ok(QueuedFlags::default());
    };
    let mut stmt = conn
        .prepare_cached(
            "SELECT 'move' FROM imap_folder_moves WHERE message_id=?2
             UNION SELECT json_extract(p.payload_json,'$.action') FROM pending_ops p
             WHERE p.account_id=?1 AND p.queue='mutation' AND (p.state IN ('pending','failed')
               OR (p.state='review' AND (instr(p.last_error,?4)=1 OR
                    (json_extract(p.payload_json,'$.action')='move' AND p.last_error=?3))))
               AND EXISTS(SELECT 1 FROM messages m LEFT JOIN folders f ON f.id=m.folder_id WHERE m.id=?2 AND (
                 (m.remote_uid IS NOT NULL
                  AND EXISTS(SELECT 1 FROM json_each(p.payload_json,'$.remote_uids') r
                      LEFT JOIN json_each(p.payload_json,'$.rebound_uids') b ON b.key=CAST(r.key AS TEXT)
                      WHERE json_extract(r.value,'$[0]')=COALESCE(f.remote_name,'INBOX')
                        AND COALESCE(json_extract(b.value,'$[0]'),json_extract(r.value,'$[1]'))=m.remote_uid
                        AND CASE WHEN b.key IS NOT NULL THEN json_extract(b.value,'$[1]')=m.uid_validity ELSE NOT EXISTS(
                            SELECT 1 FROM json_each(p.payload_json,'$.uid_validities') v
                            WHERE v.key=COALESCE(f.remote_name,'INBOX') AND v.value IS NOT m.uid_validity) END))
                 OR (m.remote_uid IS NULL AND m.provider_msg_id IS NOT NULL
                  AND EXISTS(SELECT 1 FROM json_each(p.payload_json,'$.provider_msg_ids') i WHERE i.value=m.provider_msg_id))))"
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![account, message_id, crate::mail::imap::MOVE_OUTCOME_UNKNOWN,
            crate::mail::sync::FLAG_RETRIES_EXHAUSTED], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut held = QueuedFlags::default();
    for action in rows {
        held.add(&action.map_err(|e| e.to_string())?);
    }
    Ok(held)
}

/// Queues a change to the one letter that `payload.message_id` names.
fn enqueue_mutation(
    conn: &Connection,
    account_id: &str,
    payload: MutationOpPayload,
) -> Result<PendingOp, String> {
    let letter = one_letter(payload.message_id.as_deref().unwrap_or_default());
    queue_mutation(conn, account_id, mutation_targets(conn, payload, &letter)?)
}

/// Lists of letters go into the queries below as JSON arrays of message ids.
fn one_letter(id: &str) -> String {
    serde_json::json!([id]).to_string()
}

/// The letters that a change to a whole conversation is about, for this computer and for the
/// server alike.
///
/// A reply that is still being written stays in Drafts, and what was thrown away before stays in
/// the Trash: neither comes along when the rest is put somewhere else. Only junk takes its
/// drafts with it, and a conversation of nothing but drafts goes as a whole. A draft is not
/// marked without need either, since every mark makes another version of it on some servers.
fn letters_to_change(
    conn: &Connection, thread: &str, action: &str, spam: Option<bool>,
) -> Result<String, String> {
    let marks = matches!(action, "read" | "unread" | "star" | "unstar");
    let draft = match action {
        "read" => "m.is_unread",
        "unstar" => "m.is_starred",
        // Before mail is deleted, `separate_reply_drafts` takes out those that stay.
        "trash" | "spam" => "1",
        _ => "0",
    };
    conn.prepare_cached(&format!(
        "SELECT json_group_array(m.id) FROM messages m JOIN threads t ON t.id=m.thread_id
         WHERE m.thread_id=?1 AND (?2 IS NULL OR m.is_spam=?2)
           AND (?3 OR m.is_trash=t.is_trash) AND NOT (?4 AND m.is_spam)
           AND (NOT m.is_draft OR {draft} OR NOT EXISTS(SELECT 1 FROM messages other
               WHERE other.thread_id=m.thread_id AND NOT other.is_draft
                 AND other.is_trash=m.is_trash AND other.is_spam=m.is_spam)) {scope}",
        scope = flag_copy_scope(action),
    ))
    .and_then(|mut stmt| stmt.query_row(params![thread, spam, marks, action == "spam"], |row| row.get(0)))
    .map_err(|e| e.to_string())
}

// A thread can already contain an older copy of a just-filed message.
// While the new UID is in flight, keep that sibling out of both the local
// flag change and its IMAP payload. An explicit per-message action wins.
fn flag_copy_scope(action: &str) -> &'static str {
    if !matches!(action, "read" | "unread" | "star" | "unstar") { return ""; }
    "AND NOT EXISTS (SELECT 1 FROM messages src JOIN imap_folder_moves h ON h.message_id=src.id
        WHERE src.thread_id=m.thread_id AND src.id<>m.id AND h.target_folder_id=m.folder_id
          AND src.rfc_message_id=m.rfc_message_id AND trim(m.rfc_message_id)<>''
          AND m.remote_uid IS NOT NULL AND NOT EXISTS(SELECT 1 FROM imap_folder_moves own WHERE own.message_id=m.id))"
}

fn mutation_targets(
    conn: &Connection,
    mut payload: MutationOpPayload,
    letters: &str,
) -> Result<MutationOpPayload, String> {
    let mut stmt = conn.prepare_cached(&format!(
        "{REMOTE_TARGET} WHERE m.id IN (SELECT value FROM json_each(?1)) ORDER BY m.rowid"
    )).map_err(|e| e.to_string())?;
    let rows = stmt.query_map([letters], remote_target)
        .map_err(|e| e.to_string())?;
    let keep_identity = payload.action == "spam";
    for row in rows {
        add_remote_target(&mut payload, row.map_err(|e| e.to_string())?, keep_identity);
    }
    Ok(payload)
}

/// A quick undo still sees the original INBOX UIDs. Once MOVE changes them, an
/// INBOX-to-INBOX undo cannot move the messages back. Cancel only an exact,
/// unclaimed inverse in this transaction. A worker that already read the queue
/// must still claim the operation with mark_op_for_review before issuing MOVE.
fn cancel_unsent_inbox_archive(
    conn: &Connection,
    account_id: &str,
    undo: &MutationOpPayload,
    letters: &str,
) -> Result<bool, String> {
    let Some((folder, _)) = undo.remote_uids.first() else { return Ok(false) };
    let Some(&epoch) = undo.uid_validities.get(folder) else { return Ok(false) };
    if !folder.eq_ignore_ascii_case("INBOX") || epoch <= 0 || undo.uid_validities.len() != 1
        || undo.remote_uids.iter().any(|(name, uid)| name != folder || *uid <= 0)
        || undo.target_folder_id.is_some() || undo.snooze_until.is_some()
    {
        return Ok(false);
    }
    // One folder makes the serialized UIDVALIDITY map unambiguous. Require the
    // entire original snapshot (including provider IDs) and no intervening action.
    let archive = MutationOpPayload { action: "archive".into(), ..undo.clone() };
    let expected = serde_json::to_string(&archive).map_err(|e| e.to_string())?;
    let removed = conn.execute(
        "DELETE FROM pending_ops
         WHERE op_id=(SELECT op_id FROM pending_ops WHERE account_id=?1 AND slot_key=?2
                      AND state!='settled' ORDER BY seq DESC LIMIT 1)
           AND queue='mutation' AND kind='action' AND state='pending' AND attempt=0 AND last_error IS NULL
           AND json_remove(payload_json,'$.move_boundary','$.prior_snooze')=?3
           AND NOT EXISTS (
             SELECT 1 FROM pending_ops prior
             WHERE prior.account_id=?1 AND prior.slot_key=?2 AND prior.state!='settled' AND prior.seq<pending_ops.seq
               AND (prior.state='review' OR CASE WHEN json_valid(prior.payload_json)
                 THEN COALESCE(json_extract(prior.payload_json,'$.action'),'') ELSE '' END
                 NOT IN ('read','unread','star','unstar','answered')))
           AND EXISTS (SELECT 1 FROM accounts WHERE id=?1 AND NOT (provider IN ('gmail','outlook') AND auth_method='oauth'))
           AND NOT EXISTS (
             SELECT 1 FROM messages m LEFT JOIN folders f ON f.id=m.folder_id
             WHERE m.id IN (SELECT value FROM json_each(?4))
               AND (m.account_id IS NOT ?1 OR f.account_id IS NOT ?1 OR f.is_present IS NOT 1
                 OR f.remote_name IS NOT ?5 OR f.uid_validity IS NOT ?6
                 OR m.uid_validity IS NOT ?6 OR m.remote_uid IS NULL
                 OR m.is_spam<>0 OR m.is_trash<>0))",
        params![account_id, format!("thread:{}", undo.thread_id), expected, letters, folder, epoch],
    ).map_err(|e| e.to_string())?;
    Ok(removed == 1)
}

fn folder_for_role(conn: &Connection, account_id: &str, role: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT id FROM folders WHERE account_id=?1 AND role=?2 AND is_present IS NOT 0
         ORDER BY COALESCE(uid_validity,0)>0 DESC, id=?1||':'||?2, sort_order, id LIMIT 1",
        params![account_id, role], |row| row.get(0),
    ).optional().map_err(|e| e.to_string())
}

/// Queues a restore for exactly the given messages of one conversation.
fn enqueue_restore(
    conn: &Connection,
    account_id: &str,
    mut payload: MutationOpPayload,
    message_ids: &[String],
) -> Result<Option<PendingOp>, String> {
    let mut stmt = conn.prepare(&format!("{REMOTE_TARGET} WHERE m.id=?1")).map_err(|e| e.to_string())?;
    for id in message_ids {
        if let Some(target) = stmt.query_row([id], remote_target).optional().map_err(|e| e.to_string())? {
            add_remote_target(&mut payload, target, true);
        }
    }
    // An empty restore would pin a local draft to this destination even after
    // the next local move, when the thread aggregates consult the queue.
    if payload.remote_uids.is_empty() && payload.provider_msg_ids.is_empty() {
        return Ok(None);
    }
    queue_mutation(conn, account_id, payload).map(Some)
}

// A draft written here exists on no server: its identifier would be refused there, and the
// refusal would hold back the change for the rest of the conversation.
const REMOTE_TARGET: &str = "SELECT COALESCE(f.remote_name, 'INBOX'),
       CASE WHEN f.is_present IS NOT 0 THEN m.remote_uid END,
       CASE WHEN (m.id LIKE 'draft:%' OR instr(m.id,m.account_id||':draft:')=1) AND m.remote_uid IS NULL AND m.provider_msg_id IS m.id THEN NULL ELSE m.provider_msg_id END,
       CASE WHEN f.is_present IS NOT 0 THEN m.uid_validity END,
       m.rfc_message_id
     FROM messages m LEFT JOIN folders f ON f.id=m.folder_id";

type RemoteTarget = (String, Option<i64>, Option<String>, Option<i64>, String);

fn remote_target(row: &rusqlite::Row<'_>) -> rusqlite::Result<RemoteTarget> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
}

fn add_remote_target(payload: &mut MutationOpPayload, target: RemoteTarget, with_message_id: bool) {
    let (folder, uid, provider_id, epoch, rfc_message_id) = target;
    if let Some(epoch) = epoch {
        payload.uid_validities.insert(folder.clone(), epoch);
    }
    if let Some(uid) = uid {
        payload.remote_uids.push((folder, uid));
        if with_message_id && !rfc_message_id.trim().is_empty() {
            payload.rfc_message_ids.push(rfc_message_id);
        }
    }
    if let Some(provider_id) = provider_id {
        payload.provider_msg_ids.push(provider_id);
    }
}

fn pending_op_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PendingOp> {
    Ok(PendingOp {
        op_id: r.get(0)?,
        account_id: r.get(1)?,
        queue: r.get(2)?,
        kind: r.get(3)?,
        slot_key: r.get(4)?,
        payload_json: r.get(5)?,
        seq: r.get(6)?,
        state: r.get(7)?,
        attempt: r.get(8)?,
        last_error: r.get(9)?,
        created_at: r.get(10)?,
    })
}

// FETCH batches can commit before the folder checkpoint. Include those
// UIDs when excluding historical copies, without advancing the sync cursor.
fn imap_move_boundary(
    conn: &Connection, account: &str, name: Option<&str>, id: Option<&str>, role: Option<&str>,
) -> Result<Option<(String, i64, i64)>, String> {
    conn.prepare_cached(
        "WITH target AS (
            SELECT f.id,f.remote_name,f.uid_validity,f.uid_next,f.role FROM folders f
            WHERE f.account_id=?1 AND CASE WHEN ?2 IS NOT NULL THEN f.remote_name=?2
                WHEN ?3 IS NOT NULL THEN f.id=?3 ELSE f.role=?4 AND f.is_present IS NOT 0 END
              AND (f.uid_validity>0 OR EXISTS (SELECT 1 FROM messages m WHERE m.folder_id=f.id AND m.remote_uid>0))
            GROUP BY f.account_id HAVING COUNT(*)=1
         ), versioned AS (
            SELECT f.*,COALESCE(NULLIF(f.uid_validity,0),(
                SELECT CASE WHEN MIN(m.uid_validity)=MAX(m.uid_validity) THEN MAX(m.uid_validity) ELSE -1 END
                FROM messages m WHERE m.folder_id=f.id AND m.remote_uid>0)) AS epoch FROM target f
         )
         SELECT f.remote_name,f.epoch,MAX(f.uid_next,COALESCE((SELECT MAX(m.remote_uid)+1
             FROM messages m WHERE m.folder_id=f.id AND m.uid_validity=f.epoch),0)),f.role FROM versioned f",
    ).and_then(|mut stmt| stmt.query_row(params![account, name, id, role],
        |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)?, row.get::<_, String>(3)?))).optional())
        .map_err(|e| e.to_string())?
        .map(|(name, epoch, floor, role)| {
            let floor = if keeps_moved_mail_listed(conn, account, &role)? { floor.min(1) } else { floor };
            Ok((name, epoch, floor))
        })
        .transpose()
}

/// Gmail stores a message once and lists it under each of its labels and in All Mail. A move
/// can therefore end at a listing that was there before, under the number it always had, and
/// a higher number never appears. Only Spam and the Trash list nothing that is elsewhere too.
fn keeps_moved_mail_listed(conn: &Connection, account: &str, role: &str) -> Result<bool, String> {
    if matches!(role, "spam" | "trash") {
        return Ok(false);
    }
    let config: Option<String> = conn
        .prepare_cached("SELECT server_config_json FROM accounts WHERE id=?1")
        .and_then(|mut stmt| stmt.query_row([account], |row| row.get(0)).optional())
        .map_err(|e| e.to_string())?;
    Ok(config
        .and_then(|json| serde_json::from_str(&json).ok())
        .is_some_and(|config| crate::mail::imap::is_gmail_host(&config)))
}

fn queue_mutation(
    conn: &Connection,
    account_id: &str,
    mut payload: MutationOpPayload,
) -> Result<PendingOp, String> {
    let target_role = match payload.action.as_str() {
        "archive" | "spam" => Some(payload.action.as_str()),
        "unarchive" | "notSpam" | "restore" => Some("inbox"),
        _ => None,
    };
    if target_role.is_some() && !payload.remote_uids.is_empty() {
        payload.move_boundary = imap_move_boundary(conn, account_id, None, payload.target_folder_id.as_deref(), target_role)?;
    }
    // A delayed FETCH can make a paused return runnable just before the user
    // repeats it. Reuse the original queue position even if flags followed.
    if matches!(payload.action.as_str(), "unarchive" | "notSpam" | "restore") && !payload.remote_uids.is_empty() {
        let prior = conn.query_row(
            "SELECT op_id,account_id,queue,kind,slot_key,payload_json,seq,state,attempt,last_error,created_at
             FROM pending_ops WHERE account_id=?1 AND slot_key='thread:'||?2 AND state='pending'
               AND attempt=0 AND next_attempt_at=0 AND json_extract(payload_json,'$.action')=?3
               AND COALESCE(json_extract(payload_json,'$.target_folder_id'),?1||':inbox')=COALESCE(?4,?1||':inbox')
               AND seq=(SELECT MAX(seq) FROM pending_ops WHERE account_id=?1 AND slot_key='thread:'||?2
                   AND json_extract(payload_json,'$.action') NOT IN ('read','unread','star','unstar','answered'))",
            params![account_id, payload.thread_id, payload.action, payload.target_folder_id], pending_op_row,
        ).optional().map_err(|e| e.to_string())?;
        if let Some(prior) = prior {
            let mut previous: MutationOpPayload = serde_json::from_str(&prior.payload_json).map_err(|e| e.to_string())?;
            let mut current = payload.remote_uids.clone();
            current.sort_unstable();
            previous.remote_uids.sort_unstable();
            if current == previous.remote_uids && payload.uid_validities == previous.uid_validities {
                return Ok(prior);
            }
        }
    }
    let now = Utc::now().timestamp_millis();
    let op = PendingOp {
        op_id: Uuid::new_v4().to_string(),
        account_id: account_id.to_string(),
        queue: "mutation".into(),
        kind: "action".into(),
        slot_key: if payload.action == SAVE_SENT_COPY {
            format!("sent-copy:{}", payload.message_id.as_deref().ok_or("缺少发件副本 ID")?)
        } else {
            format!("thread:{}", payload.thread_id)
        },
        payload_json: serde_json::to_string(&payload).map_err(|e| e.to_string())?,
        seq: conn.prepare_cached("SELECT COALESCE(MAX(seq), 0) + 1 FROM pending_ops")
            .and_then(|mut stmt| stmt.query_row([], |r| r.get(0)))
            .map_err(|e| e.to_string())?,
        state: "pending".into(),
        attempt: 0,
        last_error: None,
        created_at: now,
    };
    conn.prepare_cached(
        "INSERT INTO pending_ops (
            op_id, account_id, queue, kind, slot_key, payload_json, seq, state,
            attempt, next_attempt_at, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9, ?9, ?9)",
    ).map_err(|e| e.to_string())?.execute(
        params![op.op_id, op.account_id, op.queue, op.kind, op.slot_key, op.payload_json,
            op.seq, op.state, now],
    ).map_err(|e| e.to_string())?;
    Ok(op)
}

// Both statements read only columns of idx_threads_counts, so SQLite answers them from that
// index without visiting the conversations themselves.
pub(crate) const COUNTS_BY_ROLE: &str = "SELECT account_id,
          count(*) FILTER (WHERE in_inbox = 1 AND is_trash = 0 AND is_spam = 0 AND snooze_until IS NULL AND is_unread=1), count(*) FILTER (WHERE in_inbox = 1 AND is_trash = 0 AND is_spam = 0 AND snooze_until IS NULL),
          count(*) FILTER (WHERE is_starred = 1 AND is_trash = 0 AND is_spam = 0 AND is_unread=1), count(*) FILTER (WHERE is_starred = 1 AND is_trash = 0 AND is_spam = 0),
          count(*) FILTER (WHERE snooze_until IS NOT NULL AND is_trash = 0 AND is_spam = 0 AND is_unread=1), count(*) FILTER (WHERE snooze_until IS NOT NULL AND is_trash = 0 AND is_spam = 0),
          count(*) FILTER (WHERE is_sent = 1 AND is_trash = 0 AND is_spam = 0 AND is_unread=1), count(*) FILTER (WHERE is_sent = 1 AND is_trash = 0 AND is_spam = 0),
          count(*) FILTER (WHERE is_draft = 1 AND is_trash = 0 AND is_spam = 0 AND is_unread=1), count(*) FILTER (WHERE is_draft = 1 AND is_trash = 0 AND is_spam = 0),
          count(*) FILTER (WHERE is_archived = 1 AND is_trash = 0 AND is_spam = 0 AND is_unread=1), count(*) FILTER (WHERE is_archived = 1 AND is_trash = 0 AND is_spam = 0),
          count(*) FILTER (WHERE is_spam = 1 AND is_trash = 0 AND is_unread=1), count(*) FILTER (WHERE is_spam = 1 AND is_trash = 0),
          count(*) FILTER (WHERE is_trash = 1 AND is_unread=1), count(*) FILTER (WHERE is_trash = 1)
        FROM threads WHERE (?1 IS NULL OR account_id=?1) GROUP BY account_id";
pub(crate) const COUNTS_BY_FOLDER: &str = "SELECT account_id,folder_id,SUM(is_unread),COUNT(*) FROM threads
      WHERE is_trash=0 AND is_spam=0 AND is_archived=0 AND (?1 IS NULL OR account_id=?1) GROUP BY account_id,folder_id";

fn folder_counts(
    conn: &Connection,
    account: Option<&str>,
) -> rusqlite::Result<HashMap<(String, String), (i64, i64)>> {
    let mut result = HashMap::new();
    let mut stmt = conn.prepare_cached(COUNTS_BY_ROLE)?;
    let mut rows = stmt.query([account])?;
    while let Some(row) = rows.next()? {
        let account: String = row.get(0)?;
        for (i, role) in [
            "inbox", "starred", "snoozed", "sent", "drafts", "archive", "spam", "trash",
        ]
        .iter()
        .enumerate()
        {
            result.insert(
                (account.clone(), role.to_string()),
                (row.get(i * 2 + 1)?, row.get(i * 2 + 2)?),
            );
        }
    }
    let mut stmt = conn.prepare_cached(
        "SELECT account_id, SUM(unread), COUNT(*) FROM (
          SELECT account_id,thread_id,MAX(is_unread) AS unread FROM messages
          WHERE is_spam=1 AND is_trash=0 AND (?1 IS NULL OR account_id=?1)
          GROUP BY account_id,thread_id
        ) GROUP BY account_id",
    )?;
    let mut rows = stmt.query([account])?;
    while let Some(row) = rows.next()? {
        result.insert((row.get(0)?, "spam".into()), (row.get(1)?, row.get(2)?));
    }
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT account_id,SUM(is_unread),COUNT(*) FROM ({EXTRA_ARCHIVE_THREADS}) GROUP BY account_id"
    ))?;
    let mut rows = stmt.query(params![account, account, crate::mail::imap::MOVE_OUTCOME_UNKNOWN])?;
    while let Some(row) = rows.next()? {
        let counts = result.entry((row.get(0)?, "archive".into())).or_default();
        counts.0 += row.get::<_, i64>(1)?;
        counts.1 += row.get::<_, i64>(2)?;
    }
    let mut stmt = conn.prepare_cached(COUNTS_BY_FOLDER)?;
    let mut rows = stmt.query([account])?;
    while let Some(r) = rows.next()? {
        result.insert((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?));
    }
    let extra = additional_folder_threads("role='label' AND (?1 IS NULL OR account_id=?1)");
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT account_id,folder_id,SUM(is_unread),COUNT(*) FROM ({extra}) GROUP BY account_id,folder_id"
    ))?;
    let mut rows = stmt.query(params![account, crate::mail::imap::MOVE_OUTCOME_UNKNOWN])?;
    while let Some(r) = rows.next()? {
        let counts = result.entry((r.get(0)?, r.get(1)?)).or_default();
        counts.0 += r.get::<_, i64>(2)?;
        counts.1 += r.get::<_, i64>(3)?;
    }
    Ok(result)
}

fn map_thread_row(row: &rusqlite::Row) -> rusqlite::Result<ThreadSummary> {
    let p_json: String = row.get(6)?;
    let l_json: String = row.get(22)?;
    Ok(ThreadSummary {
        id: row.get(0)?,
        account_id: row.get(1)?,
        account_color: row.get(2)?,
        account_email: row.get(3)?,
        subject: row.get(4)?,
        snippet: row.get(5)?,
        participants: serde_json::from_str(&p_json).unwrap_or_default(),
        last_date: row.get(7)?,
        message_count: row.get(8)?,
        is_unread: row.get::<_, i64>(9)? != 0,
        is_starred: row.get::<_, i64>(10)? != 0,
        is_important: row.get::<_, i64>(11)? != 0,
        in_inbox: row.get::<_, i64>(12)? != 0,
        is_archived: row.get::<_, i64>(13)? != 0,
        is_trash: row.get::<_, i64>(14)? != 0,
        is_spam: row.get::<_, i64>(15)? != 0,
        is_sent: row.get::<_, i64>(16)? != 0,
        is_draft: row.get::<_, i64>(17)? != 0,
        snooze_until: row.get(18)?,
        has_attachments: row.get::<_, i64>(19)? != 0,
        tracker_count: row.get(20)?,
        otp_code: row.get(21)?,
        labels: serde_json::from_str(&l_json).unwrap_or_default(),
        folder_id: row.get(23)?,
        security_risk: row.get(24).ok().flatten(),
        is_answered: row.get(25)?,
        needs_reply: row
            .get::<_, Option<f64>>(26)
            .ok()
            .flatten()
            .is_some_and(|p| p >= triage::REPLY_THRESHOLD),
        triage_category: row.get(27).ok().flatten(),
    })
}

fn resolve_thread_id(
    conn: &Connection,
    account_id: &str,
    provider_thread_id: Option<&str>,
    rfc_message_id: &str,
    in_reply_to: &str,
    references_header: &str,
    fallback_msg_id: &str,
) -> Result<String, String> {
    if let Some(pt) = provider_thread_id {
        if !pt.trim().is_empty() {
            if (pt.starts_with(&format!("{account_id}:th:")) || pt.starts_with("reply-drafts:"))
                && conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM threads WHERE account_id=?1 AND id=?2)",
                        params![account_id, pt],
                        |r| r.get::<_, bool>(0),
                    )
                    .map_err(|e| e.to_string())?
            {
                return Ok(pt.to_owned());
            }
            return Ok(format!("{account_id}:th:{pt}"));
        }
    }

    let mut candidates = Vec::new();
    for token in references_header
        .split_whitespace()
        .chain(in_reply_to.split_whitespace())
        .chain(std::iter::once(rfc_message_id))
    {
        let clean = token.trim().trim_matches(|c| c == '<' || c == '>');
        if !clean.is_empty() {
            candidates.push(clean.to_string());
        }
    }

    for ref_id in &candidates {
        let found: Option<String> = conn
            .query_row(
                "SELECT thread_id FROM message_references WHERE account_id = ?1 AND reference_id = ?2",
                params![account_id, ref_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(tid) = found {
            return Ok(tid);
        }
    }

    Ok(format!("{account_id}:th:{fallback_msg_id}"))
}

fn record_references(
    conn: &Connection,
    account_id: &str,
    thread_id: &str,
    rfc_message_id: &str,
    in_reply_to: &str,
    references_header: &str,
) -> Result<(), String> {
    for token in references_header
        .split_whitespace()
        .chain(in_reply_to.split_whitespace())
        .chain(std::iter::once(rfc_message_id))
    {
        let clean = token.trim().trim_matches(|c| c == '<' || c == '>');
        if !clean.is_empty() {
            conn.execute(
                "INSERT OR IGNORE INTO message_references (account_id, reference_id, thread_id) VALUES (?1, ?2, ?3)",
                params![account_id, clean, thread_id],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn recompute_thread_aggregates(
    conn: &Connection,
    thread_id: &str,
    extra_labels: &[String],
) -> Result<(), String> {
    let mut stmt = conn
        .prepare_cached(
            r#"
            SELECT subject, snippet, from_name, from_email, date,
                   is_unread, is_starred, is_draft, is_sent, is_trash, is_spam,
                   in_inbox, tracker_count, otp_code,
                   COALESCE((SELECT target_folder_id FROM imap_folder_moves WHERE message_id=messages.id), folder_id),
                   id, provider_msg_id,
                   (is_answered OR answered_here)
            FROM messages
            WHERE thread_id = ?1
            ORDER BY date ASC, rowid ASC
            "#,
        )
        .map_err(|e| e.to_string())?;

    struct MsgRow {
        subject: String,
        snippet: String,
        from_name: String,
        from_email: String,
        date: i64,
        is_unread: bool,
        is_starred: bool,
        is_draft: bool,
        is_sent: bool,
        is_trash: bool,
        is_spam: bool,
        in_inbox: bool,
        tracker_count: i64,
        otp_code: Option<String>,
        folder_id: String,
        id: String,
        provider_msg_id: Option<String>,
        is_answered: bool,
    }

    let rows = stmt
        .query_map(params![thread_id], |r| {
            Ok(MsgRow {
                subject: r.get(0)?,
                snippet: r.get(1)?,
                from_name: r.get(2)?,
                from_email: r.get(3)?,
                date: r.get(4)?,
                is_unread: r.get::<_, i64>(5)? != 0,
                is_starred: r.get::<_, i64>(6)? != 0,
                is_draft: r.get::<_, i64>(7)? != 0,
                is_sent: r.get::<_, i64>(8)? != 0,
                is_trash: r.get::<_, i64>(9)? != 0,
                is_spam: r.get::<_, i64>(10)? != 0,
                in_inbox: r.get::<_, i64>(11)? != 0,
                tracker_count: r.get(12)?,
                otp_code: r.get(13)?,
                folder_id: r.get(14)?,
                id: r.get(15)?,
                provider_msg_id: r.get(16)?,
                is_answered: r.get(17)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut msgs = Vec::new();
    for m in rows {
        msgs.push(m.map_err(|e| e.to_string())?);
    }
    if msgs.is_empty() {
        conn.execute("DELETE FROM threads WHERE id=?1", [thread_id])
            .map_err(|e| e.to_string())?;
        return Ok(());
    }

    let all_trash = msgs.iter().all(|m| m.is_trash);
    let all_spam = !all_trash && msgs.iter().all(|m| m.is_spam || m.is_trash);
    if all_spam {
        msgs.retain(|m| m.is_spam);
    } else {
        msgs.retain(|m| !m.is_spam);
    }
    let first = &msgs[0];
    let last = &msgs[msgs.len() - 1];
    // A reply in Drafts and a letter that was thrown away do not take the conversation with them.
    let placed = msgs.iter().rev().find(|m| !m.is_draft && m.is_trash == all_trash).unwrap_or(last);
    let mut participants = Vec::new();
    let mut seen_emails = HashMap::<String, usize>::new();
    let mut any_unread = false;
    let mut any_starred = false;
    let mut any_draft = false;
    let last_sent = msgs.iter().rev().find(|m| m.is_sent && !m.is_spam && !m.is_trash && !m.is_draft);
    let last_received = msgs.iter().rev()
        .find(|m| !m.is_sent && !m.is_draft && !m.is_trash && !m.is_spam);
    let is_answered = last_received.is_some_and(|m| m.is_answered);
    // IMAP can remove the Inbox UID before reading the new Archive UID. If a reply
    // recreated the thread in that gap, its Sent/Drafts folder hides the original's
    // location. Recover the archive flag when the original arrives, unless in Inbox.
    let replied_folder = if placed.is_sent || last.is_draft {
        last_received.map(|m| m.folder_id.as_str())
    } else {
        None
    };
    let mut any_inbox = false;
    let mut total_trackers = 0_i64;
    let mut latest_otp: Option<String> = None;
    let mut message_count = 0_i64;
    let mut gmail_ids = HashSet::new();

    for m in &msgs {
        any_unread |= m.is_unread;
        any_starred |= m.is_starred;
        // A draft that went to the Trash on its own leaves the rest of the conversation
        // out of Drafts.
        any_draft |= m.is_draft && (all_trash || !m.is_trash);
        any_inbox |= m.in_inbox && !m.is_draft;
        let gmail_key = m.provider_msg_id.as_deref().filter(|id| id.starts_with(GMAIL_IMAP_PREFIX));
        if gmail_key.is_none_or(|id| gmail_ids.insert((id, m.is_spam, m.is_trash))) {
            message_count += 1;
            total_trackers += m.tracker_count;
        }
        if m.otp_code.is_some() {
            latest_otp = m.otp_code.clone();
        }
        let key = m.from_email.to_lowercase();
        if !key.is_empty() && !seen_emails.contains_key(&key) {
            seen_emails.insert(key, participants.len());
            participants.push(Participant {
                name: if m.from_name.is_empty() {
                    m.from_email.clone()
                } else {
                    m.from_name.clone()
                },
                email: m.from_email.clone(),
            });
        }
    }

    let has_attachments: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM messages m JOIN attachments a ON a.message_id=m.id
        WHERE m.thread_id=?1 AND a.is_inline=0)",
            [thread_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    let existing_labels_json: String = conn
        .query_row(
            "SELECT labels_json FROM threads WHERE id = ?1",
            params![thread_id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| "[]".into());
    let mut label_set: BTreeSet<String> =
        serde_json::from_str::<Vec<String>>(&existing_labels_json)
            .unwrap_or_default()
            .into_iter()
            .collect();
    for l in extra_labels {
        if !l.is_empty() {
            label_set.insert(l.clone());
        }
    }

    let participants_json = serde_json::to_string(&participants).map_err(|e| e.to_string())?;
    let has_gmail:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE thread_id=?1 AND instr(id,account_id||':gmail:')=1)",
        [thread_id],|r|r.get(0)).map_err(|e|e.to_string())?;
    if has_gmail {
        let mut labels=conn.prepare_cached("SELECT DISTINCT label FROM message_labels l JOIN messages m ON m.id=l.message_id WHERE m.thread_id=?1").map_err(|e|e.to_string())?;
        label_set = labels
            .query_map([thread_id], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())?;
    }
    let labels_vec: Vec<String> = label_set.into_iter().collect();
    let labels_json = serde_json::to_string(&labels_vec).map_err(|e| e.to_string())?;

    // IMAP UIDs stay paired with the physical source until the server moves them.
    // Recomputing a star or read flag must not put the row back in that folder.
    // The Inbox flag can return before FETCH replaces the UID in a custom folder.
    let pending_folder: Option<String> = if placed.in_inbox && !all_spam && !all_trash {
        conn.prepare_cached(
            "SELECT f.id FROM folders old JOIN folders f ON f.account_id=old.account_id
             WHERE old.id=?1 AND old.role='label' AND f.role='inbox' AND f.is_present=1
               AND EXISTS(SELECT 1 FROM messages m JOIN folders src ON src.id=m.folder_id
                    JOIN pending_ops p ON p.account_id=m.account_id AND p.slot_key='thread:'||m.thread_id
                    JOIN json_each(p.payload_json,'$.remote_uids') r ON json_extract(r.value,'$[0]')=src.remote_name
                    AND json_extract(r.value,'$[1]')=m.remote_uid
                    WHERE m.id=?2 AND p.state IN ('pending','failed')
                      AND json_extract(p.payload_json,'$.action') IN ('unarchive','restore','notSpam')
                      AND json_extract(p.payload_json,'$.target_folder_id') IS NULL)"
        ).and_then(|mut stmt| stmt.query_row(params![placed.folder_id, placed.id], |r| r.get(0)).optional())
            .map_err(|e| e.to_string())?
    } else if any_inbox || all_spam || all_trash {
        None
    } else {
        conn.prepare_cached(
            "SELECT json_extract(p.payload_json,'$.target_folder_id') FROM threads t
             JOIN pending_ops p ON p.account_id=t.account_id AND p.slot_key='thread:'||t.id
             WHERE t.id=?1 AND p.state!='settled' AND (p.state IN ('pending','failed')
               OR (p.state='review' AND p.last_error=?2))
               AND json_extract(p.payload_json,'$.action') IN ('move','restore','notSpam','archive','unarchive','spam','trash')
             ORDER BY p.seq DESC LIMIT 1"
        ).and_then(|mut stmt| stmt.query_row(params![thread_id, crate::mail::imap::MOVE_OUTCOME_UNKNOWN], |r| r.get(0)).optional())
            .map_err(|e| e.to_string())?.flatten()
    };
    conn.execute(
        r#"
        UPDATE threads SET
            subject = ?1,
            snippet = ?2,
            participants_json = ?3,
            last_date = ?4,
            message_count = ?5,
            is_unread = ?6,
            is_starred = ?7,
            in_inbox = ?8 OR (reminded AND NOT ?9 AND NOT ?10),
            is_trash = ?9,
            is_spam = ?10,
            is_sent = ?11,
            is_draft = ?12,
            has_attachments = ?13,
            tracker_count = ?14,
            otp_code = ?15,
            labels_json = ?16,
            folder_id = ?17,
            is_archived = CASE WHEN ?8 OR ?9 OR ?10 OR reminded THEN 0
                WHEN EXISTS(SELECT 1 FROM folders f WHERE f.id=?17 AND f.role='archive') THEN 1
                WHEN ?23 THEN 0
                WHEN ?22 IS NOT NULL AND EXISTS(SELECT 1 FROM folders f WHERE f.id=?22 AND f.role='archive') THEN 1
                ELSE is_archived END,
            last_sent_message_id = ?19,
            last_sent_date = ?20,
            is_answered = ?21
        WHERE id = ?18
        "#,
        params![
            first.subject,
            last.snippet,
            participants_json,
            last.date,
            message_count,
            any_unread as i64,
            any_starred as i64,
            any_inbox as i64,
            all_trash as i64,
            all_spam as i64,
            last_sent.is_some() as i64,
            any_draft as i64,
            has_attachments as i64,
            total_trackers,
            latest_otp,
            labels_json,
            pending_folder.as_ref().unwrap_or(&placed.folder_id),
            thread_id,
            last_sent.map(|m| m.id.as_str()),
            last_sent.map(|m| m.date),
            is_answered,
            replied_folder,
            pending_folder.is_some(),
        ],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::presets::all_presets;

    #[test]
    fn sqlite_wal_and_bilingual_fts5_search() {
        let db = Database::open_in_memory().expect("open db");
        let seeded = db.seed_demo_if_empty().expect("seed demo");
        assert!(seeded);

        // Chinese CJK bigram search
        let res_cn = db
            .search_messages(&SearchRequest {
                query: "财务".into(),
                account_id: None,
                only_unread: false,
                has_attachment: false,
                limit: Some(20),
            })
            .expect("search cn");
        assert!(!res_cn.is_empty(), "expected Chinese query '财务' to match");

        let res_roadmap = db
            .search_messages(&SearchRequest {
                query: "路线图".into(),
                account_id: None,
                only_unread: false,
                has_attachment: false,
                limit: Some(20),
            })
            .expect("search roadmap");
        assert!(!res_roadmap.is_empty(), "expected '路线图' to match");

        // English prefix search
        let res_en = db
            .search_messages(&SearchRequest {
                query: "Stripe".into(),
                account_id: None,
                only_unread: false,
                has_attachment: false,
                limit: Some(20),
            })
            .expect("search en");
        assert!(!res_en.is_empty(), "expected English query 'Stripe' to match");
    }

    /// Opening a message uses a connection of its own. While a sync holds the write
    /// connection and a slow list or count holds the list connection, the thread, its body,
    /// the settings and an attachment's location must still come back at once, and they
    /// must show what was just saved.
    #[test]
    fn opening_a_message_waits_neither_for_sync_nor_for_the_lists() {
        let dir = crate::perf_tests::scratch();
        let db = Database::open(dir.join("quick.sqlite")).unwrap();
        let account = crate::perf_tests::add_account(&db, "quick");
        let folder = format!("{account}:inbox");
        let mut mail = crate::perf_tests::mail(&account, &folder, 1, "<p>first body</p>".into());
        mail.attachments.push(AttachmentInfo {
            id: "quick-attachment".into(),
            message_id: mail.id.clone(),
            filename: "notes.txt".into(),
            mime_type: "text/plain".into(),
            size: 5,
            is_inline: false,
            content_id: None,
            local_path: Some("/synthetic/notes.txt".into()),
            preview_data_url: None,
        });
        let message_id = mail.id.clone();
        let thread = db.upsert_message(mail).unwrap();
        let mut settings = db.get_settings().unwrap();
        settings.block_remote_images = !settings.block_remote_images;
        db.save_settings(&settings).unwrap();

        let busy_sync = db.conn.lock().unwrap();
        let busy_lists = db.read.lock().unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        let reader = {
            let (db, thread, message_id) = (db.clone(), thread.clone(), message_id.clone());
            std::thread::spawn(move || {
                let view = db.get_thread_view(&thread, false).unwrap().unwrap();
                let version = view.messages[0].body_version.unwrap();
                let body = db.get_message_body(&message_id, version).unwrap().unwrap();
                let saved = db.get_settings().unwrap();
                let sender = db.message_sender(&message_id).unwrap();
                let attachment = db.get_attachment_for_open("quick-attachment").unwrap().unwrap();
                let verdict = db.get_security_analysis(&message_id).unwrap();
                let images = db.list_allowed_image_senders().unwrap();
                done.send((view, body, saved, sender, attachment, verdict, images)).unwrap();
            })
        };
        let (view, body, saved, sender, attachment, verdict, images) = finished
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("opening a message waited for a busy connection");
        reader.join().unwrap();
        drop((busy_sync, busy_lists));

        assert_eq!(view.messages.len(), 1);
        assert_eq!(view.messages[0].attachments.len(), 1);
        assert_eq!(body.html_body, "<p>first body</p>");
        assert_eq!(saved.block_remote_images, settings.block_remote_images);
        assert_eq!(sender.email, "news1@example.invalid");
        assert_eq!(attachment.0.local_path.as_deref(), Some("/synthetic/notes.txt"));
        assert!(verdict.is_some());
        assert!(images.is_empty());

        // A change made by sync is visible to the very next open.
        let mut changed = crate::perf_tests::mail(&account, &folder, 1, "<p>second body</p>".into());
        changed.attachments.clear();
        db.upsert_message(changed).unwrap();
        let view = db.get_thread_view(&thread, false).unwrap().unwrap();
        let version = view.messages[0].body_version.unwrap();
        assert_eq!(db.get_message_body(&message_id, version).unwrap().unwrap().html_body, "<p>second body</p>");
        assert!(view.messages[0].attachments.is_empty());
        db.allow_image_sender("news1@example.invalid").unwrap();
        assert_eq!(db.list_allowed_image_senders().unwrap(), ["news1@example.invalid"]);
        db.shrink_memory();
        let view_after_shrink = db.get_thread_view(&thread, false).unwrap().unwrap();
        assert_eq!(view_after_shrink.messages.len(), 1);
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn provider_presets_cover_all_fog_and_filo_providers() {
        let presets = all_presets();
        let ids: Vec<ProviderKind> = presets.into_iter().map(|p| p.id).collect();
        for required in [
            ProviderKind::Gmail,
            ProviderKind::Outlook,
            ProviderKind::Icloud,
            ProviderKind::Qq,
            ProviderKind::Netease163,
            ProviderKind::Netease126,
            ProviderKind::Fastmail,
            ProviderKind::Yahoo,
            ProviderKind::Zoho,
            ProviderKind::ExmailQq,
            ProviderKind::AliyunQiye,
            ProviderKind::Feishu,
            ProviderKind::CustomImap,
        ] {
            assert!(ids.contains(&required), "missing provider {:?}", required);
        }
    }
}
