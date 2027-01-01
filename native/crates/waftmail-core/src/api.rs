//! The calls the native client makes. Each one is the database half of the desktop app's
//! Tauri command of the same name (`src-tauri/src/commands.rs`, called from `src/lib/tauri.ts`)
//! and runs the same `Database` method. The mail-server half (sync, sending, accounts) is in
//! `service.rs` and runs once [`Core::start_mail`] was called; each method here says what it
//! leaves to it.
//!
//! Every call is blocking SQLite work, as it is on the app's command threads: call them from a
//! background executor, not the UI thread. `Core` is cheap to clone and can be shared between
//! threads; the database keeps separate connections for writes, lists and opening a message.

use std::fmt;
use std::path::{Path, PathBuf};
use tauri::Manager;

use crate::db::triage::TriageFilter;
use crate::db::Database;
use crate::models::{
    Participant,
    Account, Folder, MessageBody, PendingOp, ThreadCursor, ThreadDetail, ThreadMutationRequest,
    ThreadSummary,
};
use crate::models::{ComposeRequest, ContactSuggestion, StagedAttachment};

pub use crate::db::DiscardedDrafts;

/// The database file inside the app's data directory (`src-tauri/src/lib.rs`).
pub const DATABASE_FILE: &str = "waftmail.sqlite";

/// What went wrong, as the app's database code reports it (mostly in Chinese, as shown to
/// users of the current app).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl Error {
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why the mail data could not be opened at startup: the desktop's `StartupIssue`
/// (`src-tauri/src/lib.rs`), which its startup screen shows (`StartupGate` in `src/main.tsx`).
/// `stage` is one of the app's stage names (打开邮件数据库, 升级邮件安全规则, 恢复发件箱,
/// 查找本地邮件数据), `detail` the error as the database code wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupIssue {
    pub stage: &'static str,
    pub detail: String,
    pub database_path: Option<String>,
}

impl fmt::Display for StartupIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.database_path {
            Some(path) => write!(f, "{}（{path}）: {}", self.stage, self.detail),
            None => write!(f, "{}: {}", self.stage, self.detail),
        }
    }
}

impl std::error::Error for StartupIssue {}

/// One open mail database.
#[derive(Clone)]
pub struct Core {
    db: Database,
    data_dir: PathBuf,
    /// What the desktop's mail code knows as Tauri's `AppHandle`: the data directory, the
    /// shared state its commands read (`AppState`), and where its events go (see events.rs).
    app: tauri::AppHandle,
    /// Interface values waiting to be written (see [`Core::save_ui_value`]).
    ui: std::sync::Arc<UiWrites>,
}

/// Interface values saved in the background, written in the order they were set.
#[derive(Default)]
struct UiWrites {
    /// Set and not written yet: what [`Core::ui_value`] reads first.
    pending: std::sync::Mutex<std::collections::BTreeMap<String, String>>,
    /// Held while values are written, so that writes land in the order they were made.
    writing: std::sync::Mutex<()>,
}

impl Core {
    /// Opens `<data_dir>/waftmail.sqlite`, creating the directory and the database if needed,
    /// the way the app does at startup (`open_startup_database` in `src-tauri/src/lib.rs`):
    /// the schema and its migrations, dropping security verdicts of an older rule set, and
    /// marking a send that was cut off by a quit as "uncertain".
    ///
    /// The rest of the app's startup (the outbox, the security backfill, sync, removing the
    /// sample mailbox) runs with [`Core::start_mail`]. Sample-mailbox seeding and the
    /// attachment-cache sweeps are not run. Do not open a data directory the desktop app is
    /// using at the same moment: like the app, this assumes no send is in flight when it
    /// starts.
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self> {
        Self::open_at_startup(data_dir).map_err(|issue| Error(issue.to_string()))
    }

    /// [`Core::open`], with what failed kept apart for the startup screen, as the app's
    /// `open_startup_database` reports it.
    pub fn open_at_startup(data_dir: impl AsRef<Path>) -> Result<Self, StartupIssue> {
        let data_dir = data_dir.as_ref().to_path_buf();
        let path = data_dir.join(DATABASE_FILE);
        let failure = |stage: &'static str, detail: String| StartupIssue {
            stage,
            detail,
            database_path: Some(path.to_string_lossy().into_owned()),
        };
        let db = if crate::identity::is_production_data_dir(&data_dir) {
            crate::identity::open_desktop_database(&data_dir)
        } else {
            Database::open(&path)
        }
        .map_err(|e| failure("打开邮件数据库", e))?;
        db.migrate_security_rules_v2_once()
            .and_then(|_| db.ensure_security_ruleset(crate::security::SECURITY_RULESET_VERSION))
            .map_err(|e| failure("升级邮件安全规则", e))?;
        db.recover_deliveries().map_err(|e| failure("恢复发件箱", e))?;
        // Where picked compose attachments are kept (the app's `staged-attachments`). Set once
        // per process, as the app does at startup.
        crate::mail::files::set_staging_dir(data_dir.join("staged-attachments"));
        // Where website icons are kept (the app's `domain-icons`), also set once per process.
        crate::providers::domain_icon::set_cache_dir(data_dir.join("domain-icons"));
        // The proxy the settings name, before the first connection.
        crate::net_proxy::apply(&db.get_settings().unwrap_or_default());
        let app = tauri::AppHandle::new(data_dir.clone());
        tauri::Manager::manage(&app, crate::commands::AppState { db: db.clone() });
        tauri::Manager::manage(&app, crate::main_window::SyncStatuses::default());
        tauri::Manager::manage(&app, crate::mail_notifications::WindowInUse::default());
        Ok(Self { db, data_dir, app, ui: Default::default() })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join(DATABASE_FILE)
    }

    /// A value the interface keeps between runs, where the WebView kept it in `localStorage`
    /// (the last snooze choice, `waftmail.snooze.last`, …): `kv_settings` row `ui.<key>`, its
    /// `value_json` a JSON string. The app's own settings rows are not touched. A value saved
    /// with [`Self::save_ui_value`] reads back at once, before it is written.
    pub fn ui_value(&self, key: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        if let Some(value) = self.ui.pending.lock().map_err(|e| Error(e.to_string()))?.get(key) {
            return Ok(Some(value.clone()));
        }
        // A read-only connection of its own: reading never races the app's writes, and does
        // not wait behind a sync that holds the write connection.
        let conn = self.settings_connection()?;
        let json: Option<String> = conn
            .query_row("SELECT value_json FROM kv_settings WHERE key = ?1", [format!("ui.{key}")], |r| r.get(0))
            .optional()
            .map_err(|e| Error(e.to_string()))?;
        Ok(json.and_then(|j| serde_json::from_str::<String>(&j).ok()))
    }

    /// Saves what [`Self::ui_value`] reads, now: returns once it is written. This waits for
    /// the app's write connection (a sync can hold it while it stores mail), so call it off
    /// the UI thread, or use [`Self::save_ui_value`].
    pub fn set_ui_value(&self, key: &str, value: &str) -> Result<()> {
        let _order = self.ui.writing.lock().map_err(|e| Error(e.to_string()))?;
        // An older value still waiting for the same key must not land after this one.
        self.ui.pending.lock().map_err(|e| Error(e.to_string()))?.remove(key);
        self.write_ui_values(&[(key.to_owned(), value.to_owned())])
    }

    /// Saves what [`Self::ui_value`] reads, as `localStorage.setItem` does: it reads back at
    /// once, and is written on another thread, after anything saved before it. Never blocks.
    pub fn save_ui_value(&self, key: &str, value: &str) {
        if let Ok(mut pending) = self.ui.pending.lock() {
            pending.insert(key.to_owned(), value.to_owned());
        }
        let core = self.clone();
        std::thread::spawn(move || {
            if let Err(e) = core.flush_ui_values() {
                eprintln!("[waftmail-core] could not save interface state: {e}");
            }
        });
    }

    /// Writes what [`Self::save_ui_value`] left waiting, and returns once it is written
    /// (before quitting, or in tests).
    pub fn flush_ui_values(&self) -> Result<()> {
        let _order = self.ui.writing.lock().map_err(|e| Error(e.to_string()))?;
        let batch: Vec<(String, String)> = {
            let pending = self.ui.pending.lock().map_err(|e| Error(e.to_string()))?;
            pending.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        };
        if batch.is_empty() {
            return Ok(());
        }
        self.write_ui_values(&batch)?;
        // Kept in `pending` until written, so reads never see the older stored value; what was
        // set again meanwhile stays for the next write.
        let mut pending = self.ui.pending.lock().map_err(|e| Error(e.to_string()))?;
        for (key, value) in &batch {
            if pending.get(key) == Some(value) {
                pending.remove(key);
            }
        }
        Ok(())
    }

    /// Writes through the app's own write connection, never a second one: see db_writer.rs.
    fn write_ui_values(&self, values: &[(String, String)]) -> Result<()> {
        self.db.with_writer(|conn| {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            for (key, value) in values {
                let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
                tx.execute(
                    "INSERT INTO kv_settings (key, value_json) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                    rusqlite::params![format!("ui.{key}"), json],
                )
                .map_err(|e| e.to_string())?;
            }
            tx.commit().map_err(|e| e.to_string())
        })?;
        Ok(())
    }

    /// `get_settings`: the app's settings (`kv_settings` row `app_settings`), with the
    /// defaults for what was never saved, as the app reads them.
    pub fn settings(&self) -> Result<crate::models::AppSettings> {
        Ok(self.db.get_settings()?)
    }

    /// `save_settings`: replaces the app's settings, as the app's `updateSettings` does once
    /// it has applied a change to what it read. A change to automatic to-do extraction or its
    /// range wakes the scan, as the app's command does.
    pub fn save_settings(&self, settings: &crate::models::AppSettings) -> Result<()> {
        let previous = self.db.get_settings().ok();
        self.db.save_settings(settings)?;
        if previous.is_none_or(|saved| {
            saved.auto_extract_todos != settings.auto_extract_todos || saved.todo_scan_hours != settings.todo_scan_hours
        }) {
            crate::todos::wake_auto_scan();
        }
        crate::net_proxy::apply(settings);
        Ok(())
    }

    /// `list_accounts`: every account in the reader's order, new ones last, with its unread inbox
    /// count.
    pub fn list_accounts(&self) -> Result<Vec<Account>> {
        Ok(self.db.list_accounts()?)
    }

    /// Puts the mailboxes in this order, here and, with iCloud sync, on the reader's other devices.
    /// Accounts that aren't named stay behind the others.
    pub fn reorder_accounts(&self, account_ids: &[String]) -> Result<()> {
        Ok(self.db.reorder_accounts(account_ids)?)
    }

    /// Verified primary addresses for the account picker only. Never use as credentials.
    pub fn outlook_addresses(&self) -> Result<std::collections::HashMap<String, String>> {
        Ok(self.db.outlook_addresses()?)
    }

    /// `list_folders`: the folders of one account, or of all with `None`, in display order,
    /// each with its unread and total conversation counts.
    pub fn list_folders(&self, account_id: Option<&str>) -> Result<Vec<Folder>> {
        Ok(self.db.list_folders(account_id)?)
    }

    /// `update_folder_meta`: a folder's colour and/or pinned flag (`None` leaves it as it is).
    /// Local only, as in the app: neither is sent to the mail server.
    pub fn update_folder_meta(&self, folder_id: &str, color: Option<&str>, is_pinned: Option<bool>) -> Result<()> {
        Ok(self.db.update_folder_meta(folder_id, color, is_pinned)?)
    }

    /// `set_folder_hidden`: hides a system label from the sidebar or shows it again (only
    /// system labels can be). Local only, as in the app. Not done here: the app's event that
    /// tells the window its folders changed.
    pub fn set_folder_hidden(&self, folder_id: &str, hidden: bool) -> Result<()> {
        self.db.label_target(folder_id)?;
        Ok(self.db.set_folder_hidden(folder_id, hidden)?)
    }

    /// `list_threads`: one page of conversations, newest first. Continue with
    /// [`ThreadQuery::after`] and the last conversation of the page.
    pub fn list_threads(&self, query: &ThreadQuery) -> Result<Vec<ThreadSummary>> {
        // Timing for WAFT_PERF_TRACE (apps/waftmail/src/perf_trace.rs); nothing without it.
        let _span = tracing::trace_span!(target: "waft_perf", "waft:list-query", folder = %query.folder_role, limit = query.limit).entered();
        let triage = TriageFilter::parse(query.triage.as_deref());
        let before = query
            .before
            .as_ref()
            .map(|cursor| ThreadCursor { last_date: cursor.last_date, id: cursor.id.clone() });
        Ok(self.db.list_thread_rows(
            query.account_id.as_deref(),
            &query.folder_role,
            query.folder_id.as_deref(),
            query.only_unread,
            query.has_attachment,
            query.limit,
            before.as_ref(),
            triage.as_ref(),
            query.thread_ids.as_deref(),
        )?)
    }

    /// `get_thread_detail`: a conversation with its messages (sender, recipients, flags,
    /// attachment metadata, the stored security verdict), oldest first. `spam` is whether it is
    /// opened from the spam folder, where only its spam messages are shown. Message bodies are
    /// left empty here: read each with [`Core::get_message_body`] and its `body_version`.
    pub fn get_thread_detail(&self, thread_id: &str, spam: bool) -> Result<Option<ThreadDetail>> {
        let _span = tracing::trace_span!(target: "waft_perf", "waft:thread-detail").entered();
        Ok(self.db.get_thread_view(thread_id, spam)?)
    }

    /// `get_message_body`: the stored HTML and plain text of a message, and the image previews
    /// kept in the database. `body_version` is the one in the message detail; `None` means the
    /// body changed since, or the message is gone.
    ///
    /// A body removed by storage cleanup (see [`Core::is_body_evicted`]) is not downloaded
    /// again here, and previews cached as files in the attachments directory are not added:
    /// [`Core::load_message_body`] does both, as the app does.
    pub fn get_message_body(&self, message_id: &str, body_version: i64) -> Result<Option<MessageBody>> {
        let _span = tracing::trace_span!(target: "waft_perf", "waft:body-read").entered();
        Ok(self.db.get_message_body(message_id, body_version)?)
    }

    /// Whether this body was removed by storage cleanup and is only on the mail server now.
    pub fn is_body_evicted(&self, message_id: &str, body_version: i64) -> Result<bool> {
        Ok(self.db.evicted_body_location(message_id, body_version)?.is_some())
    }

    /// `mutate_threads` with a flag action: marks whole conversations read, unread, starred
    /// or unstarred, with the same database changes as the app. `spam_scope` is whether the
    /// conversations are acted on from the spam folder; `expected_message_id` makes the change
    /// fail if that message is no longer in the (single) conversation, as for marking a search
    /// result read.
    ///
    /// The returned operations are what goes to the mail server. They are stored in the
    /// database's queue (`pending_ops`); once [`Core::start_mail`] ran, they are sent soon,
    /// as the app does (quick successive changes share one connection). Before that they
    /// wait for the next sync.
    pub fn set_flag(
        &self,
        thread_ids: &[String],
        flag: ThreadFlag,
        spam_scope: bool,
        expected_message_id: Option<&str>,
    ) -> Result<Vec<PendingOp>> {
        let request = ThreadMutationRequest {
            thread_ids: thread_ids.to_vec(),
            action: flag.action().to_owned(),
            target_folder_id: None,
            snooze_until: None,
        };
        let ops = self.db.mutate_thread_scope_checked(&request, Some(spam_scope), expected_message_id)?;
        self.push_to_server(&ops, false);
        Ok(ops)
    }

    /// Marks conversations read or unread; see [`Core::set_flag`].
    pub fn set_read(&self, thread_ids: &[String], read: bool) -> Result<Vec<PendingOp>> {
        let flag = if read { ThreadFlag::Read } else { ThreadFlag::Unread };
        self.set_flag(thread_ids, flag, false, None)
    }

    /// Stars or unstars conversations; see [`Core::set_flag`].
    pub fn set_starred(&self, thread_ids: &[String], starred: bool) -> Result<Vec<PendingOp>> {
        let flag = if starred { ThreadFlag::Star } else { ThreadFlag::Unstar };
        self.set_flag(thread_ids, flag, false, None)
    }

    /// `mutate_threads`: any conversation action, with the same database changes as the app
    /// (moves remember where trashed mail came from, archive and spam clear a snooze, and so
    /// on). `spam_scope` is whether the conversations are acted on from the spam folder, as
    /// the app passes `activeFolderRole === "spam"`.
    ///
    /// The returned operations are queued for the mail server (`pending_ops`) and sent as
    /// with [`Core::set_flag`]; after a move the folders are read again. Snooze and unsnooze
    /// stay local, as in the app.
    pub fn mutate_threads(&self, thread_ids: &[String], change: ThreadChange, spam_scope: bool) -> Result<Vec<PendingOp>> {
        self.mutate_threads_with_report(thread_ids, change, spam_scope).map(|(ops, _)| ops)
    }

    pub fn mutate_threads_with_report(&self, thread_ids: &[String], change: ThreadChange, spam_scope: bool) -> Result<(Vec<PendingOp>, crate::RestoreReport)> {
        let request = change.request(thread_ids);
        let (ops, report) = self.db.mutate_with_report(&request, Some(spam_scope), None)?;
        let moved_mail = !matches!(request.action.as_str(), "read" | "unread" | "star" | "unstar");
        self.push_to_server(&ops, moved_mail);
        if matches!(request.action.as_str(), "snooze" | "unsnooze") {
            crate::icloud::touched(self.host());
        }
        Ok((ops, report))
    }

    /// Move locally and keep the server operation cancellable during the undo toast.
    pub fn move_with_undo(&self, ids: &[String], change: ThreadChange, spam: bool) -> Result<String> {
        let app = self.host().clone();
        Ok(crate::commands::move_with_undo(app.clone(), app.state::<crate::commands::AppState>(), change.request(ids), spam)?)
    }

    pub fn undo_moves(&self, tokens: Vec<String>) -> Result<bool> {
        let app = self.host().clone();
        Ok(crate::commands::undo_moves(app.clone(), app.state::<crate::commands::AppState>(), tokens)?)
    }

    /// `open_mail_link` before the user confirms: the reason to ask before opening `url`,
    /// shown as `display`, from message `message_id` (a link whose text names another site, a
    /// brand's action sent from elsewhere, or a message marked dangerous), or `None` to open it.
    /// Only `https`, `http` and `mailto` links may be opened at all.
    pub fn link_warning(&self, message_id: &str, url: &str, display: &str) -> Result<Option<String>> {
        let target = parse_mail_link(url)?;
        let sender = self.db.message_sender(message_id)?;
        let reason = crate::security::link_open_warning(&target, display)
            .or_else(|| crate::security::brand_action_warning(&target, display, &sender));
        Ok(crate::commands::open_warning(&self.db, message_id, reason)?)
    }

    /// Operations waiting for the mail server, for one account or all.
    pub fn count_pending_ops(&self, account_id: Option<&str>) -> Result<i64> {
        Ok(self.db.count_pending_ops(account_id)?)
    }

    /// `save_draft`: stores the compose window's draft (the app's `persist_draft`, as it is) and
    /// returns its id. The app then tells its windows the data changed; the caller does that.
    pub fn save_draft(&self, req: ComposeRequest) -> Result<String> {
        let account = req.account_id.clone();
        let id = crate::commands::persist_draft(&self.db, req, None)?;
        if self.mail_started() {
            crate::mail::sync::schedule_follow_up(self.host(), &self.db, &account, false);
        }
        Ok(id)
    }

    /// Save locally during composition and coalesce background uploads.
    pub fn autosave_draft(&self, req: ComposeRequest) -> Result<String> {
        if self.mail_started() {
            Ok(crate::mail::sync::autosave_draft(self.host(), &self.db, req)?)
        } else {
            self.save_draft(req)
        }
    }

    /// The draft request stored for a message, if it was written in Waft.
    pub fn draft_request(&self, id: &str) -> Result<Option<ComposeRequest>> {
        Ok(self.db.draft_request(id)?)
    }

    /// `edit_local_draft`: the stored request of a draft written in Waft, back in the draft
    /// state. For a draft that came from the mail server the app builds the request from the
    /// message and copies its attachment files into staging; here that request is built the
    /// same way but without the attachments.
    ///
    /// A send whose outcome is unknown (see [`Core::queue_delivery`]) is refused unless
    /// `confirm_uncertain` says the user checked that it did not go out.
    pub fn edit_local_draft(&self, id: &str, confirm_uncertain: bool) -> Result<Option<ComposeRequest>> {
        if let Some(req) = self.db.edit_draft(id, confirm_uncertain)? {
            return Ok(Some(req));
        }
        let Some(msg) = self.db.get_message_for_security(id)? else { return Ok(None) };
        if !msg.is_draft {
            return Ok(None);
        }
        let (edit_id, in_reply_to, references) = self.db.draft_edit_info(&msg.account_id, id)?;
        let addresses = |p: Vec<Participant>| p.into_iter().map(|p| p.email).collect();
        Ok(Some(ComposeRequest {
            account_id: msg.account_id,
            to: addresses(msg.to),
            cc: addresses(msg.cc),
            bcc: addresses(msg.bcc),
            subject: msg.subject,
            html_body: msg.html_body,
            text_body: msg.text_body,
            in_reply_to,
            references,
            thread_id: Some(msg.thread_id),
            draft_id: Some(edit_id),
            attachments: Vec::new(),
        }))
    }

    /// `discard_drafts`: removes drafts and leaves the mail they answer alone. The moves to the
    /// server's Trash it queues are sent as with [`Core::set_flag`].
    pub fn discard_drafts(&self, thread_ids: &[String], message_id: Option<&str>) -> Result<DiscardedDrafts> {
        let done = self.db.discard_drafts(thread_ids, message_id)?;
        self.push_to_server(&done.ops, true);
        Ok(done)
    }

    pub fn trash_items(&self, threads: &[String], message: Option<&str>) -> Result<Vec<crate::TrashItem>> {
        Ok(self.db.trash_items(threads, message)?)
    }

    /// `restore_messages`: brings messages back out of the Trash (a discarded server draft's
    /// undo). The moves it queues are sent as with [`Core::set_flag`].
    pub fn restore_messages(&self, ids: &[String]) -> Result<Vec<PendingOp>> {
        let ops = self.db.restore_messages(ids)?;
        self.push_to_server(&ops, true);
        Ok(ops)
    }

    /// `suggest_contacts`: address-book and correspondent matches for a recipient field.
    pub fn suggest_contacts(&self, query: &str) -> Result<Vec<ContactSuggestion>> {
        Ok(self.db.suggest_contacts(query)?)
    }

    /// `search_messages`: the full-text search the ⌘K palette runs (SQLite FTS5), with the
    /// matches in the snippet between U+0001 and U+0002.
    pub fn search_messages(&self, req: &crate::models::SearchRequest) -> Result<Vec<crate::models::SearchResultItem>> {
        Ok(self.db.search_messages(req)?)
    }

    /// `stage_attachment`: writes a picked file under the data directory once and returns the
    /// token a draft keeps for it.
    pub fn stage_attachment(&self, bytes: &[u8]) -> Result<StagedAttachment> {
        let staged_id = crate::mail::files::stage(bytes)?;
        Ok(StagedAttachment { staged_id, size: bytes.len() as i64 })
    }

    /// Test builds only (feature `test-support`): stores `account` as a sign-in would have,
    /// with its default folders, without asking any server and without credentials. For tests
    /// that need an account of some shape, such as an OAuth mailbox waiting for 重新授权.
    #[cfg(feature = "test-support")]
    pub fn insert_account_for_test(&self, account: &Account) -> Result<()> {
        self.db.insert_account(account)?;
        self.db.ensure_default_folders(&account.id)?;
        Ok(())
    }

    /// Test builds only (feature `test-support`): fills an empty database with the desktop's
    /// sample mailbox (`seed_demo_if_empty`, the `demo` accounts and their mail a new install of
    /// the desktop starts with), for tests of what happens once a real mailbox is added.
    #[cfg(feature = "test-support")]
    pub fn seed_desktop_samples_for_test(&self) -> Result<bool> {
        Ok(self.db.seed_demo_if_empty()?)
    }

    /// Test builds only (feature `test-support`): stores the password of a password account as
    /// 更新密码 does once the servers have accepted it (`commands::store_account_password` with
    /// the app's `save_secret`), without asking any server. It lands where the app keeps it on
    /// this system: the credential store on macOS and Linux, the desktop's DPAPI files on
    /// Windows (under crates/waftmail-dirs' directory). For tests of what reads it back, such
    /// as the WebDAV mail credential backup.
    #[cfg(feature = "test-support")]
    pub fn store_account_password_for_test(&self, account_id: &str, password: &str) -> Result<()> {
        crate::commands::store_account_password(&self.db, account_id, password.to_owned(), crate::credentials::save_secret)?;
        Ok(())
    }

    /// `trim_memory`: SQLite gives back the memory its connections can spare (`PRAGMA
    /// shrink_memory` on each), as the desktop asks 15 s after its window was hidden. Waits for
    /// a connection in use, so call it off the UI thread.
    pub fn trim_memory(&self) {
        self.db.shrink_memory();
    }

    /// The database layer itself, for code in this crate (the sample seeding).
    pub(crate) fn database(&self) -> &Database {
        &self.db
    }

    /// The stand-in for Tauri's `AppHandle` the desktop's mail code is given.
    pub(crate) fn host(&self) -> &tauri::AppHandle {
        &self.app
    }
}

/// The actions of `mutate_threads` (`ThreadMutationRequest.action`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ThreadChange {
    Archive,
    Unarchive,
    MoveToInbox,
    Trash,
    /// Out of the Trash (or spam), back to where each message was.
    Restore,
    Spam,
    NotSpam,
    Read,
    Unread,
    Star,
    Unstar,
    /// Until a time in milliseconds since the epoch.
    Snooze { until: i64 },
    Unsnooze,
    /// To another folder of the same account.
    Move { folder_id: String },
}

impl ThreadChange {
    fn request(self, ids: &[String]) -> ThreadMutationRequest {
        ThreadMutationRequest {
            thread_ids: ids.to_vec(),
            action: self.action().to_owned(),
            snooze_until: if let Self::Snooze { until } = self { Some(until) } else { None },
            target_folder_id: if let Self::Move { folder_id } = self { Some(folder_id) } else { None },
        }
    }

    /// The action name the app's `ThreadMutationRequest` uses.
    pub fn action(&self) -> &'static str {
        match self {
            Self::Archive => "archive",
            Self::Unarchive => "unarchive",
            Self::MoveToInbox => "moveToInbox",
            Self::Trash => "trash",
            Self::Restore => "restore",
            Self::Spam => "spam",
            Self::NotSpam => "notSpam",
            Self::Read => "read",
            Self::Unread => "unread",
            Self::Star => "star",
            Self::Unstar => "unstar",
            Self::Snooze { .. } => "snooze",
            Self::Unsnooze => "unsnooze",
            Self::Move { .. } => "move",
        }
    }
}

/// The flag actions of `mutate_threads`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThreadFlag {
    Read,
    Unread,
    Star,
    Unstar,
}

impl ThreadFlag {
    /// The action name the app's `ThreadMutationRequest` uses.
    pub fn action(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Unread => "unread",
            Self::Star => "star",
            Self::Unstar => "unstar",
        }
    }
}

/// The arguments of `list_threads` (`listThreads` in `src/lib/tauri.ts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadQuery {
    /// One account, or `None` for all of them.
    pub account_id: Option<String>,
    /// `inbox`, `starred`, `snoozed`, `sent`, `drafts`, `archive`, `spam`, `trash`, `flow`,
    /// or `label` (any other role) together with `folder_id`.
    pub folder_role: String,
    /// The folder, needed for labels and user folders.
    pub folder_id: Option<String>,
    pub only_unread: bool,
    pub has_attachment: bool,
    /// Page size; the app asks for 150.
    pub limit: i64,
    /// Start after this conversation (the last one of the previous page).
    pub before: Option<PageCursor>,
    /// `"reply"` or a category id: what the decision model concluded. Anything else is ignored.
    pub triage: Option<String>,
    /// Only these conversations (to refresh rows that changed).
    pub thread_ids: Option<Vec<String>>,
}

impl ThreadQuery {
    /// The page size the app uses.
    pub const DEFAULT_LIMIT: i64 = 150;

    /// A folder role across all accounts, e.g. the unified inbox.
    pub fn role(folder_role: impl Into<String>) -> Self {
        Self {
            account_id: None,
            folder_role: folder_role.into(),
            folder_id: None,
            only_unread: false,
            has_attachment: false,
            limit: Self::DEFAULT_LIMIT,
            before: None,
            triage: None,
            thread_ids: None,
        }
    }

    /// One folder of one account, as returned by [`Core::list_folders`].
    pub fn folder(folder: &Folder) -> Self {
        Self {
            account_id: Some(folder.account_id.clone()),
            folder_id: Some(folder.id.clone()),
            ..Self::role(folder.role.clone())
        }
    }

    pub fn account(mut self, account_id: impl Into<String>) -> Self {
        self.account_id = Some(account_id.into());
        self
    }

    pub fn only_unread(mut self, only_unread: bool) -> Self {
        self.only_unread = only_unread;
        self
    }

    pub fn has_attachment(mut self, has_attachment: bool) -> Self {
        self.has_attachment = has_attachment;
        self
    }

    pub fn limit(mut self, limit: i64) -> Self {
        self.limit = limit;
        self
    }

    /// The next page: conversations after `last`, the last row of the current page.
    pub fn after(mut self, last: &ThreadSummary) -> Self {
        self.before = Some(PageCursor::after(last));
        self
    }
}

/// Where a page of conversations ends (`ThreadCursor` in the app).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageCursor {
    pub last_date: i64,
    pub id: String,
}

impl PageCursor {
    /// As `cursorFor` in `src/store/useWaftmailStore.ts`.
    pub fn after(last: &ThreadSummary) -> Self {
        Self { last_date: last.last_date, id: last.id.clone() }
    }
}

/// `preview_mail_link`: the site a link leads to (through a known redirector, the final one).
pub fn link_preview(url: &str) -> Result<crate::LinkPreview> {
    let target = url::Url::parse(url).map_err(|_| Error::from("链接地址无效"))?;
    Ok(crate::security::link_preview(&target))
}

/// The link checks of [`Core::link_warning`] for a message that isn't in a database (the
/// native client's sample mode): the same rules with the sender given, without the stored
/// verdict.
pub fn link_warning_for_sender(url: &str, display: &str, sender: &Participant) -> Result<Option<String>> {
    let target = parse_mail_link(url)?;
    Ok(crate::security::link_open_warning(&target, display)
        .or_else(|| crate::security::brand_action_warning(&target, display, sender))
        .map(str::to_owned))
}

fn parse_mail_link(url: &str) -> Result<url::Url> {
    let target = url::Url::parse(url).map_err(|_| Error::from("链接地址无效"))?;
    if !matches!(target.scheme(), "https" | "http" | "mailto") {
        return Err(Error::from("不支持打开此类型的邮件链接"));
    }
    Ok(target)
}

// ---------------------------------------------------------------- Settings: 联系人, Agent 访问
// (ContactSettings.tsx and AgentAccessSettings.tsx, the native client's settings window).

/// What importing a contacts CSV adds or would add (`ContactImportSummary`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContactImport {
    pub added: usize,
    pub duplicates: usize,
    pub invalid: usize,
}

impl From<crate::db::ContactImportSummary> for ContactImport {
    fn from(s: crate::db::ContactImportSummary) -> Self {
        Self { added: s.added, duplicates: s.duplicates, invalid: s.invalid }
    }
}

/// Mailboxes the local agent may read, shared with the desktop settings and bridge.
pub use crate::agent::Access as AgentAccess;

impl Core {
    /// `preview_contact_import`: what importing this CSV text would add, without adding it.
    pub fn preview_contact_import(&self, content: &str) -> Result<ContactImport> {
        Ok(self.db.preview_contact_import(content)?.into())
    }

    /// `import_contacts_csv`: adds the CSV's new contacts.
    pub fn import_contacts_csv(&self, content: &str) -> Result<ContactImport> {
        Ok(self.db.import_contacts_csv(content)?.into())
    }

    /// `export_contacts_csv` without the file: the CSV (with a UTF-8 BOM) of imported and
    /// corresponded-with contacts. The app saves it to the Downloads folder.
    pub fn export_contacts_csv(&self) -> Result<Vec<u8>> {
        Ok(self.db.export_contacts_csv()?)
    }

    /// `get_agent_access` without the listener's state.
    pub fn agent_access(&self) -> Result<AgentAccess> {
        Ok(self.db.agent_access()?)
    }

    /// Store the selection without starting or stopping the listener.
    pub fn save_agent_access(&self, access: &AgentAccess) -> Result<()> {
        Ok(self.db.save_agent_access(access)?)
    }
}
