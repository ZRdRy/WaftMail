//! What the reader's security card (SecurityCard.tsx) asks of the mail core besides
//! [`Core::analyze_email_security`] (assistant.rs) and the decision model's verdict on a
//! message ([`Core::message_triage`], decision_model.rs): the sender-domain check of one
//! message and moving a single message to or out of Junk with the undo window. Each runs the
//! desktop's command or `Database` method of the same name.

use std::future::Future;

use tauri::Manager;

use crate::api::{Core, Error, Result};
use crate::commands::AppState;
use crate::models::{DomainHealth, MessageDetail, SecurityAnalysis, SenderDomainAuth};

use crate::decision_model::{DecisionConfig, PhishingSignals};
/// How long a single message moved to Junk can still be put back (`SPAM_UNDO_MS`): its move
/// on the mail server waits this long.
pub use crate::db::SPAM_UNDO_MS;

/// The local rules' verdict on a message as it is given, with the sender domain's records
/// given (`security::analyze_deterministic`): no database, no network. The reader's screenshot
/// fixtures are made with it, so they say what the rules say.
pub fn local_rules_verdict(msg: &MessageDetail, domain_health: DomainHealth) -> SecurityAnalysis {
    crate::security::analyze_deterministic(msg, domain_health)
}

impl Core {
    /// `verify_sender_domain`: reads the original of the message from Gmail or Outlook (OAuth
    /// accounts only; any other account answers `Unknown` without asking anything), verifies
    /// its ARC seal or the sender's aligned DKIM signature on this computer, with the signing
    /// keys looked up over encrypted DNS, and refuses the answer if the message changed
    /// meanwhile. Runs on the shared runtime; await it on any executor.
    pub fn verify_sender_domain(&self, message_id: &str) -> impl Future<Output = Result<SenderDomainAuth>> + Send + 'static {
        let app = self.host().clone();
        let message_id = message_id.to_owned();
        let task = tauri::async_runtime::spawn(async move {
            crate::commands::verify_sender_domain(app.state::<AppState>(), message_id).await.map_err(Error::from)
        });
        async move { task.await.map_err(|e| Error::from(e.to_string()))? }
    }

    /// `set_message_spam`: moves one message to Junk (`spam`) or back to the Inbox. A move to
    /// Junk reaches the mail server only after [`SPAM_UNDO_MS`], so
    /// [`Core::undo_message_spam`] can still put it back; moving it back goes at once. Once
    /// the mail code runs ([`Core::start_mail`]) this is the desktop's command as it is,
    /// which also announces the change (`waftmail://data-changed`); before that only the
    /// database changes, and the move waits for the next sync.
    pub fn set_message_spam(&self, message_id: &str, spam: bool) -> Result<()> {
        self.set_message_spam_with_report(message_id, spam).map(|_| ())
    }

    pub fn set_message_spam_with_report(&self, message_id: &str, spam: bool) -> Result<crate::RestoreReport> {
        if self.mail_started() {
            let app = self.host().clone();
            return Ok(crate::commands::set_message_spam(app.clone(), app.state::<AppState>(), message_id.to_owned(), spam)?);
        }
        let mut report = crate::RestoreReport::default();
        self.database().set_message_spam_with_report(message_id, spam, &mut report)?;
        Ok(report)
    }

    /// `undo_message_spam`: puts a message moved to Junk back where it was, if the undo window
    /// is still open. Whether it was put back.
    pub fn undo_message_spam(&self, message_id: &str) -> Result<bool> {
        Ok(self.undo_message_spam_with_report(message_id)?.is_some())
    }

    pub fn undo_message_spam_with_report(&self, message_id: &str) -> Result<Option<crate::RestoreReport>> {
        let app = self.host().clone();
        Ok(crate::commands::undo_message_spam(app.clone(), app.state::<AppState>(), message_id.to_owned())?)
    }

    /// End-to-end runs only: stores the decision model's settings without a key and without
    /// starting a pass over the mail (as [`Core::save_decision_config`] would), so a test
    /// decides what the model concluded. Refused unless built for tests (feature
    /// `test-support`, which only `cargo test` turns on).
    pub fn save_decision_config_for_test(&self, cfg: &DecisionConfig) -> Result<()> {
        if !cfg!(feature = "test-support") {
            return Err(Error::from("test builds only"));
        }
        Ok(self.database().save_decision_config(cfg)?)
    }

    /// End-to-end runs only (see above): whether the message is in Junk, as stored.
    pub fn message_in_junk_for_test(&self, message_id: &str) -> Result<Option<bool>> {
        if !cfg!(feature = "test-support") {
            return Err(Error::from("test builds only"));
        }
        Ok(self.database().get_message_for_security(message_id)?.map(|m| m.is_spam))
    }

    /// End-to-end runs only (see above): stores what the decision model would have concluded
    /// about a message's phishing traits, for this version of its body (the reader's
    /// `bodyVersion`; nothing is stored for another one).
    pub fn store_phishing_signals_for_test(&self, message_id: &str, body_version: i64, signals: PhishingSignals) -> Result<bool> {
        if !cfg!(feature = "test-support") {
            return Err(Error::from("test builds only"));
        }
        let detail = self.database().get_message_for_security(message_id)?.ok_or("找不到原邮件")?;
        let source = crate::db::triage::TriageSource {
            message_id: detail.id.clone(),
            thread_id: detail.thread_id.clone(),
            from_name: detail.from.name.clone(),
            from_email: detail.from.email.clone(),
            subject: detail.subject.clone(),
            snippet: detail.snippet.clone(),
            text: String::new(),
            html: String::new(),
            otp_code: None,
            list_unsubscribe: None,
            body_version,
            known_correspondent: false,
        };
        let result = crate::db::triage::TriageResult { source: "model", phishing: Some(signals), ..Default::default() };
        Ok(self.database().store_triage(&source, &result)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Account, AuthMethod, ProviderKind, ServerConfig};

    fn scratch() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("waftmail-mail-security-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn account(id: &str, provider: ProviderKind, auth: AuthMethod) -> Account {
        let capabilities = crate::providers::presets::capabilities_for(&provider);
        Account {
            id: id.into(),
            email: format!("{id}@example.test"),
            display_name: id.into(),
            provider,
            auth_method: auth,
            color: "#0090FF".into(),
            signature: String::new(),
            server_config: ServerConfig::default(),
            capabilities,
            needs_reauth: false,
            last_synced_at: None,
            unread_count: 0,
            created_at: 0,
        }
    }

    /// A received message in the account's Inbox, as sync stores one.
    fn insert_message(db: &crate::db::Database, account: &str, id: &str, from: &str) -> String {
        let folder_id = db.list_folders(Some(account)).unwrap().into_iter().find(|f| f.role == "inbox").unwrap().id;
        db.upsert_message(crate::db::UpsertMessageInput {
            id: id.into(),
            account_id: account.into(),
            folder_id,
            remote_uid: Some(1),
            uid_validity: Some(1),
            provider_msg_id: Some(format!("provider-{id}")),
            provider_thread_id: None,
            rfc_message_id: format!("<{id}@example.test>"),
            in_reply_to: String::new(),
            references_header: String::new(),
            subject: "Verify your account".into(),
            snippet: "Sign in now".into(),
            from: crate::models::Participant { name: "PayPal".into(), email: from.into() },
            reply_to: Vec::new(),
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            date: 0,
            is_unread: true,
            is_starred: false,
            is_answered: false,
            is_draft: false,
            is_sent: false,
            is_trash: false,
            is_spam: false,
            in_inbox: true,
            html_body: "<p>Sign in now</p>".into(),
            text_body: "Sign in now".into(),
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            labels: Vec::new(),
            attachments: Vec::new(),
            local_state: None,
        })
        .unwrap();
        id.to_owned()
    }

    fn block_on<T>(f: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    /// Only an OAuth Gmail or Outlook mailbox can have its sender checked; a message that is
    /// not there is refused before anything is asked.
    #[test]
    fn sender_checks_need_an_existing_message() {
        let dir = scratch();
        let core = Core::open(&dir).unwrap();
        let missing = block_on(core.verify_sender_domain("no-such-message")).unwrap_err();
        assert_eq!(missing.message(), "找不到原邮件");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The decision model is off in a fresh database, and has concluded nothing.
    #[test]
    fn a_fresh_database_has_no_decision_and_no_hints() {
        let dir = scratch();
        let core = Core::open(&dir).unwrap();
        let cfg = core.decision_config().unwrap();
        assert!(!cfg.enabled && cfg.phishing);
        let _: Option<&DecisionConfig> = Some(&cfg);
        assert_eq!(core.message_triage("no-such-message").unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A message of a password (IMAP) mailbox, and of an OAuth mailbox that is not Gmail or
    /// Outlook, answers `Unknown` without reading any credential or asking any server.
    #[test]
    fn only_oauth_gmail_and_outlook_mail_is_verified() {
        let dir = scratch();
        let core = Core::open(&dir).unwrap();
        let db = core.database();
        for (id, provider, auth) in [
            ("imap", ProviderKind::Gmail, AuthMethod::Password),
            ("yahoo", ProviderKind::Yahoo, AuthMethod::Oauth),
        ] {
            db.insert_account(&account(id, provider, auth)).unwrap();
            db.ensure_default_folders(id).unwrap();
            let message = insert_message(db, id, &format!("{id}-message"), "spoof@paypa1.example");
            assert_eq!(block_on(core.verify_sender_domain(&message)).unwrap(), SenderDomainAuth::Unknown, "{id}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
