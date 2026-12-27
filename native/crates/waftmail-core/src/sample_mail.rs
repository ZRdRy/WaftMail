//! What a fictional mailbox without a server needs (feature `sample-mail`, for the Debug builds
//! of the iPhone app, `mobile/ios/Bridge`): accounts and mail stored as sync stores them, a
//! letter arriving, and what the app keeps once a server, DNS or an AI service has answered.
//!
//! The mail itself and the answers live with the app that shows them. Threading, counts,
//! one-time codes, security verdicts, new-mail notices and the outbox are the app's own code;
//! only the steps that would reach the network are left out here. The desktop's own sample is
//! sample.rs.

use std::time::Duration;

use tauri::{Emitter, Manager};

use crate::api::{Core, Error, Result};
use crate::db::todos::ProposedTodo;
use crate::db::triage::TriageResult;
use crate::decision_model::{decision_config_preview, DecisionConfig, SaveDecisionConfigRequest};
use crate::events::DATA_CHANGED;
use crate::mail::folders::{check_leaf_name, NAME_TAKEN};
use crate::models::{
    Account, AddPasswordAccountRequest, AiSecurityReview, AuthMethod, ComposeRequest, DomainHealth, OutgoingServer,
    Participant, SecurityAnalysis, SendOutcome, SendResponse, SyncStatusPayload,
};

/// Marks a process whose mailbox has no server ([`Core::start_sample_mail`]).
struct SampleMail;

/// One message, as sync hands it to the database.
pub use crate::db::UpsertMessageInput as SampleMessage;

impl Core {
    /// Stores an account with its system folders.
    pub fn insert_sample_account(&self, account: &Account) -> Result<()> {
        self.database().insert_account(account)?;
        self.database().ensure_default_folders(&account.id)?;
        Ok(())
    }

    /// Stores a label with its colour and returns its id. Messages name it by `remote_name`.
    pub fn insert_sample_label(&self, account_id: &str, name: &str, remote_name: &str, color: &str, order: i64) -> Result<String> {
        let id = self.database().upsert_folder(account_id, name, remote_name, "label", None, order)?;
        self.database().update_folder_meta(&id, Some(color), None)?;
        Ok(id)
    }

    /// Stores a message that was already there, and returns its conversation's id.
    pub fn insert_sample_message(&self, message: SampleMessage) -> Result<String> {
        Ok(self.database().upsert_message(message)?)
    }

    /// Files inbox mail that is in no category yet where `place` says (the category and how
    /// likely it needs a reply, by message id), as the decision model would.
    pub fn sort_sample_inbox(&self, place: impl Fn(&str) -> Option<(String, f64)>) -> Result<()> {
        for source in self.database().triage_candidates(500, None)? {
            let Some((category, reply)) = place(&source.message_id) else { continue };
            let result = TriageResult {
                source: "model",
                category: Some(category),
                category_p: Some(0.96),
                reply_p: Some(reply),
                phishing: None,
            };
            self.database().store_triage(&source, &result)?;
        }
        Ok(())
    }

    /// Stores to-dos (title, due date) as if they had been extracted from a message; how many
    /// were new.
    pub fn insert_sample_todos(&self, message_id: &str, todos: Vec<(String, Option<String>)>) -> Result<usize> {
        let todos = todos.into_iter().map(|(title, due_on)| ProposedTodo { title, due_on }).collect();
        Ok(self.database().save_todo_scans([(message_id.to_owned(), todos)])?)
    }

    /// The ids of the letters [`Core::scan_recent_todos`] would ask about next.
    pub fn sample_todo_sources(&self, account_id: Option<&str>) -> Result<Vec<String>> {
        let sources = crate::todos::recent_sources(self.database(), account_id)?;
        Ok(sources.into_iter().map(|source| source.id).collect())
    }

    /// Stores a message that arrives now, with what follows a sync: the sign-in notch or the
    /// new-mail notice, and `waftmail://data-changed`.
    pub fn receive_sample_message(&self, message: SampleMessage) -> Result<()> {
        let app = self.host();
        let now = chrono::Utc::now().timestamp_millis();
        let account_id = message.account_id.clone();
        let db = self.database().track_sync_changes(&account_id).track_inbox_notifications(&account_id, Some(now));
        db.upsert_received_message(message, Some(now))?;
        crate::sign_in_notch::present(app, &db);
        crate::mail_notifications::announce(app, &db);
        self.announce_sample_changes(&db);
        Ok(())
    }

    /// Tells the app what was changed through `db`, as a sync does.
    fn announce_sample_changes(&self, db: &crate::db::Database) {
        if let Some(change) = db.take_sync_changes() {
            self.announce_sample(DATA_CHANGED, change);
        }
    }

    /// Emits an event, as the code that talks to a server or a service does when it is done.
    pub fn announce_sample(&self, event: &str, payload: impl serde::Serialize + Clone) {
        let _ = self.host().emit(event, payload);
    }

    /// Reports an account's sync state, which [`Core::sync_statuses`] then remembers.
    pub fn report_sample_sync(&self, account_id: &str, state: &str, detail: &str) -> Result<()> {
        let needs_reauth = self.database().account_needs_reauth(account_id)?;
        let status = SyncStatusPayload {
            account_id: account_id.to_owned(),
            state: state.to_owned(),
            detail: detail.to_owned(),
            pending_ops_count: 0,
            progress: None,
            needs_review: false,
            needs_reauth,
        };
        crate::main_window::remember_sync_status(self.host(), account_id, &status);
        self.announce_sample(crate::events::SYNC_STATUS, status);
        Ok(())
    }

    /// An account's sync has ended, now, without new mail.
    pub fn finish_sample_sync(&self, account_id: &str) -> Result<()> {
        let db = self.database().track_sync_changes(account_id);
        db.mark_account_synced(account_id)?;
        self.announce_sample_changes(&db);
        self.report_sample_sync(account_id, "idle", "")
    }

    /// The server took every change made so far: nothing waits to be sent.
    pub fn accept_sample_changes(&self) -> Result<()> {
        for account in self.list_accounts()? {
            for op in self.database().list_due_pending_ops(&account.id)? {
                self.database().complete_pending_op(&op.op_id)?;
            }
        }
        Ok(())
    }

    /// The servers took a new mailbox's password: `add_password_account` without its check.
    /// Without a password the mailbox waits for its sign-in, as one from another device does.
    pub fn accept_sample_account(&self, req: AddPasswordAccountRequest) -> Result<Account> {
        let email = req.email.trim().to_owned();
        let mut server_config = req.server_config;
        server_config.resolve_mailbox_defaults(&email);
        let name = req.display_name.as_deref().map(str::trim).filter(|name| !name.is_empty());
        let account = Account {
            id: format!("acc-{}", uuid::Uuid::new_v4()),
            display_name: name.or_else(|| email.split('@').next()).unwrap_or(&email).to_owned(),
            email,
            capabilities: crate::app::providers::presets::capabilities_for(&req.provider),
            provider: req.provider,
            auth_method: AuthMethod::Password,
            color: req.color.unwrap_or_else(|| "#0090FF".into()),
            signature: String::new(),
            server_config,
            needs_reauth: req.password.is_empty(),
            last_synced_at: None,
            unread_count: 0,
            created_at: chrono::Utc::now().timestamp_millis(),
        };
        self.insert_sample_account(&account)?;
        if account.needs_reauth {
            return Ok(account);
        }
        self.accept_sample_password(&account.id, &req.password, None)
    }

    /// The servers took a new password (and login name): `update_account_password` without its
    /// check.
    pub fn accept_sample_password(&self, account_id: &str, password: &str, login_name: Option<&str>) -> Result<Account> {
        let db = self.database();
        let (account, password) = crate::commands::password_update_target(db, account_id, password)?;
        let mut servers = account.server_config;
        if let Some(name) = login_name {
            servers.set_login_name(name, &account.email);
        }
        crate::commands::store_account_password(db, account_id, password, crate::credentials::save_secret)?;
        self.store_sample_servers(account_id, &servers)
    }

    /// The outgoing server took the saved password, or sending was turned off:
    /// `update_account_outgoing` without its check.
    pub fn accept_sample_outgoing(&self, account_id: &str, outgoing: Option<OutgoingServer>) -> Result<Account> {
        let account = self.database().get_account(account_id)?.ok_or("账号不存在")?;
        if account.auth_method != AuthMethod::Password {
            return Err("这个邮箱不使用 SMTP 发信，无需设置发信服务器".into());
        }
        let mut servers = account.server_config;
        servers.set_outgoing(outgoing);
        if !servers.valid_outgoing_server() {
            return Err("请填写有效的 SMTP 发信服务器和端口".into());
        }
        self.store_sample_servers(account_id, &servers)
    }

    fn store_sample_servers(&self, account_id: &str, servers: &crate::models::ServerConfig) -> Result<Account> {
        self.database().set_account_servers(account_id, servers)?;
        self.announce_sample(DATA_CHANGED, ());
        Ok(self.database().get_account(account_id)?.ok_or("账号不存在")?)
    }

    /// Keeps a label the server made, and returns its id.
    pub fn accept_new_sample_label(&self, account_id: &str, name: &str) -> Result<String> {
        let name = name.trim();
        check_leaf_name(name, Some("/"))?;
        let db = self.database().track_sync_changes(account_id);
        if db.list_folders(Some(account_id))?.iter().any(|folder| folder.name == name) {
            return Err(NAME_TAKEN.into());
        }
        let id = db.add_label(account_id, name, &uuid::Uuid::new_v4().to_string(), None)?;
        self.announce_sample_changes(&db);
        Ok(id)
    }

    /// The server renamed a label, or deleted it when there is no `name`.
    pub fn accept_sample_label(&self, label_id: &str, name: Option<&str>) -> Result<()> {
        let label = self.database().label_target(label_id)?;
        if label.is_system {
            return Err("系统标签只能隐藏".into());
        }
        let name = name.map(str::trim);
        name.map_or(Ok(()), |name| check_leaf_name(name, None))?;
        let db = self.database().track_sync_changes(&label.account_id);
        db.update_catalog_label(&label.account_id, &label.remote_name, name)?;
        self.announce_sample_changes(&db);
        Ok(())
    }

    /// Whether a single request leaves the message's mailing list; everything else about
    /// leaving one needs no server.
    pub fn sample_list_is_left_at_once(&self, message_id: &str) -> Result<bool> {
        let plan = crate::commands::unsubscribe_plan(self.database(), message_id)?;
        Ok(matches!(plan, crate::mail::unsubscribe::Plan::OneClick(_)))
    }

    /// Keeps what DNS says about a message's sender with its security verdict.
    pub fn save_sample_domain_health(&self, message_id: &str, health: DomainHealth) -> Result<SecurityAnalysis> {
        let db = self.database();
        let message = db.get_message_for_security(message_id)?.ok_or("未找到该邮件记录")?;
        Ok(db.save_security_review(&message, Some(health), None)?)
    }

    /// Keeps an AI note with a message's security verdict, as the review of the configured
    /// service would be kept.
    pub fn save_sample_security_note(&self, message_id: &str, note: &str, language: &str) -> Result<SecurityAnalysis> {
        let db = self.database();
        let message = db.get_message_for_security(message_id)?.ok_or("未找到该邮件记录")?;
        let review = AiSecurityReview {
            cache_key: crate::ai::security_review_key(&db.get_ai_config()?, language),
            note: note.to_owned(),
            language: language.to_owned(),
        };
        Ok(db.save_security_review(&message, None, Some(review))?)
    }

    /// Stores the sorting model's settings: `save_decision_config` without the pass over the
    /// inbox it starts.
    pub fn save_sample_decision_config(&self, req: SaveDecisionConfigRequest) -> Result<DecisionConfig> {
        use crate::credentials::{delete_decision_api_key, load_decision_api_key, save_decision_api_key};
        let mut config = decision_config_preview(&req)?;
        match req.api_key.as_deref().map(str::trim) {
            Some("") => delete_decision_api_key(&config.provider, &config.base_url)?,
            Some(key) => save_decision_api_key(&config.provider, &config.base_url, key)?,
            None => {}
        }
        config.has_api_key = load_decision_api_key(&config.provider, &config.base_url).is_some();
        self.database().save_decision_config(&config)?;
        self.announce_sample(DATA_CHANGED, ());
        Ok(config)
    }

    /// Stores a draft written at `date` and returns its id. `failed` is why sending it did not
    /// work.
    pub fn insert_sample_draft(&self, req: ComposeRequest, to: Vec<Participant>, date: i64, failed: Option<&str>) -> Result<String> {
        let id = format!("draft:{}", uuid::Uuid::new_v4());
        let req = ComposeRequest { draft_id: Some(id.clone()), ..req };
        let mut message = self.sample_outgoing(&req, &id, date)?;
        message.folder_id = format!("{}:drafts", req.account_id);
        (message.is_draft, message.is_sent, message.to) = (true, false, to);
        self.database().save_local_draft(message, &req, None)?;
        if let Some(detail) = failed {
            let response = SendResponse { outcome: SendOutcome::Failed, message_id: None, detail: detail.to_owned() };
            self.database().finish_delivery(&id, &response)?;
        }
        Ok(id)
    }

    /// Files a message under 已发送 as sent, and marks what it answers as answered.
    pub fn send_sample_message(&self, req: &ComposeRequest) -> Result<SendResponse> {
        req.validate_recipients()?;
        let id = format!("{}:local-sent:{}", req.account_id, uuid::Uuid::new_v4());
        let sent = self.sample_outgoing(req, &id, chrono::Utc::now().timestamp_millis())?;
        self.database().save_local_draft(sent, req, None)?;
        self.database().record_confirmed_reply(req, false)?;
        Ok(SendResponse { outcome: SendOutcome::Sent, message_id: Some(id), detail: "已发送".into() })
    }

    /// What the compose window wrote, as a message in 已发送.
    fn sample_outgoing(&self, req: &ComposeRequest, id: &str, date: i64) -> Result<SampleMessage> {
        let account = self.database().get_account(&req.account_id)?.ok_or("找不到发送账号")?;
        let participants = |addresses: &[String]| -> Vec<Participant> {
            addresses.iter().map(|email| Participant { name: email.clone(), email: email.clone() }).collect()
        };
        Ok(SampleMessage {
            id: id.to_owned(),
            account_id: account.id.clone(),
            folder_id: format!("{}:sent", account.id),
            remote_uid: None,
            uid_validity: None,
            provider_msg_id: Some(id.to_owned()),
            provider_thread_id: req.thread_id.clone(),
            rfc_message_id: format!("<{id}@example.test>"),
            in_reply_to: req.in_reply_to.clone().unwrap_or_default(),
            references_header: req.references.clone().unwrap_or_default(),
            subject: req.subject.clone(),
            snippet: req.text_body.trim().chars().take(140).collect(),
            from: Participant { name: account.display_name, email: account.email },
            reply_to: Vec::new(),
            to: participants(&req.to),
            cc: participants(&req.cc),
            bcc: participants(&req.bcc),
            date,
            is_unread: false,
            is_starred: false,
            is_answered: false,
            is_draft: false,
            is_sent: true,
            is_trash: false,
            is_spam: false,
            in_inbox: false,
            html_body: req.html_body.clone(),
            text_body: req.text_body.clone(),
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            labels: Vec::new(),
            attachments: req.attachment_info(id),
            local_state: None,
        })
    }

    /// Whether the mailbox is a fictional one: what only needs this device then works without
    /// [`Core::start_mail`].
    pub(crate) fn has_sample_mail(&self) -> bool {
        self.host().try_state::<SampleMail>().is_some()
    }

    /// Starts what stands in for the servers, for the rest of the process.
    pub fn start_sample_mail(&self) {
        self.host().manage(SampleMail);
        tauri::async_runtime::spawn(self.clone().run_sample_outbox());
    }

    /// The outbox: each queued message is filed as sent when it is due, and announced as
    /// `waftmail://delivery`.
    async fn run_sample_outbox(self) {
        loop {
            let now = chrono::Utc::now().timestamp_millis();
            match self.deliver_next_sample(now) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(error) => tracing::error!("sample outbox: {error}"),
            }
            let wait = match self.database().next_delivery_at() {
                Ok(Some(due)) => (due - now).max(0) as u64,
                _ => 3_600_000,
            };
            let _ = tokio::time::timeout(Duration::from_millis(wait), crate::DELIVERY_CHANGED.notified()).await;
        }
    }

    fn deliver_next_sample(&self, now: i64) -> Result<bool> {
        let Some((id, req)) = self.database().claim_delivery(now)? else { return Ok(false) };
        let response = self.send_sample_message(&req).unwrap_or_else(|error: Error| SendResponse {
            outcome: SendOutcome::Failed,
            message_id: None,
            detail: error.to_string(),
        });
        self.database().finish_delivery(&id, &response)?;
        crate::main_window::announce_delivery(self.host(), &response);
        self.announce_sample(DATA_CHANGED, ());
        Ok(true)
    }
}
