//! The optional decision model (`src-tauri/src/decision.rs`, compiled whole): its settings, the
//! connection test, the background pass that sorts new inbox mail (待回复 and the categories),
//! the pass over earlier mail (补分拣), its status, the user's own filing of conversations, the
//! counts per category, the verdict on one message, and the check of a draft for a forgotten
//! attachment.
//!
//! Every method runs the desktop app's command of the same name (`src-tauri/src/commands.rs`,
//! taken by build.rs), so the requests to the service, the local rules, what is stored and the
//! error texts are the desktop's. The service's key goes through the credential store the
//! process uses (`decision:<sha256(provider\nbase)>`, as the desktop keeps it).
//!
//! The background pass runs on the shared runtime and announces itself with the desktop's
//! events: [`DECISION_STATUS`] (a [`DecisionStatus`] whenever it changes), [`DECISION_BACKFILL`]
//! (whether 补分拣 runs) and `waftmail://data-changed` after each batch it stored. Sync starts
//! a pass when it finishes (`decision::schedule`); [`Core::start_mail`] starts one 8 seconds
//! after launch, as the desktop does.

use std::future::Future;

use serde::Deserialize;
use tauri::Manager;

use crate::api::{Core, Error, Result};
use crate::commands::AppState;
use crate::models::AiTestResult;
use crate::shim::commands;

pub use crate::db::triage::{MessageTriage, PhishingSignals, CATEGORIES as TRIAGE_CATEGORIES, REPLY_THRESHOLD, TRIAGE_WINDOW};
pub use crate::decision::{DecisionConfig, DecisionStatus, SaveDecisionConfigRequest, ATTACHMENT_THRESHOLD};

/// `waftmail://decision-status`: how the background pass is going ([`DecisionStatus`]); sent
/// only when it changes.
pub const DECISION_STATUS: &str = "waftmail://decision-status";
/// `waftmail://decision-backfill`: `true` while 补分拣 runs, `false` once it ended.
pub const DECISION_BACKFILL: &str = "waftmail://decision-backfill";

/// A known service: its id, address, model and interface (`PROVIDERS`); `custom` is not one.
pub fn decision_provider(id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    crate::decision::PROVIDERS.iter().find(|p| p.id == id).map(|p| (p.base_url, p.model, p.protocol))
}

/// `aliyun_endpoint`: Alibaba Cloud's System One address for what was typed (the workspace's
/// API Host or its id), or `None` for anything that is not one of its own hosts.
pub fn aliyun_endpoint(entered: &str) -> Option<String> {
    crate::decision::aliyun_endpoint(entered)
}

/// `decision_config_from`: what a save would store for this request (the address a known
/// service uses, the model it falls back to, the interface), or the error a save gives — with
/// no key looked up (`has_api_key` false). For a window without a mail database.
pub fn decision_config_preview(req: &SaveDecisionConfigRequest) -> std::result::Result<DecisionConfig, String> {
    commands::decision_config_from(req)
}

/// `explain_failure`: why a pass stopped, in words the user can act on.
pub fn explain_decision_failure(error: &str) -> String {
    crate::decision::explain_failure(error)
}

/// `get_triage_counts`: how many conversations need a reply, and how many are filed under each
/// category, among the newest inbox conversations.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct TriageCounts {
    pub reply: i64,
    pub categories: std::collections::BTreeMap<String, i64>,
}

/// `set_thread_triage`'s request: the conversations, and what the user says about them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TriageChange {
    pub thread_ids: Vec<String>,
    /// One of [`TRIAGE_CATEGORIES`]; `None` leaves the category as it is.
    pub category: Option<String>,
    /// `None` leaves 待回复 as it is.
    pub needs_reply: Option<bool>,
}

/// Runs `task` on the shared runtime and returns its result on whatever executor awaits it; the
/// work runs to its end even if the future is dropped, as a desktop command does.
fn on_runtime<T: Send + 'static>(
    task: impl Future<Output = std::result::Result<T, String>> + Send + 'static,
) -> impl Future<Output = Result<T>> + Send + 'static {
    let task = tauri::async_runtime::spawn(task);
    async move { task.await.map_err(|e| Error::from(e.to_string()))?.map_err(Error::from) }
}

impl Core {
    /// `get_decision_config`: the settings, with whether a key is saved for the service.
    pub fn decision_config(&self) -> Result<DecisionConfig> {
        Ok(commands::get_decision_config(self.host().state::<AppState>())?)
    }

    /// `save_decision_config`: a known service keeps its own address and interface; the key is
    /// saved, or with an empty `api_key` removed, when one is given. Clears the last failure,
    /// stops 补分拣 and starts a pass with the new settings (`decision::config_changed`).
    /// Announced as `waftmail://data-changed` (the inbox filters may change).
    pub fn save_decision_config(&self, req: SaveDecisionConfigRequest) -> Result<DecisionConfig> {
        let app = self.host().clone();
        Ok(commands::save_decision_config(app.clone(), app.state::<AppState>(), req)?)
    }

    /// `decision_backfill`: `Some(true)` starts the pass over the newest 300 inbox
    /// conversations' undecided mail, `Some(false)` stops it; either way, whether it runs.
    pub fn decision_backfill(&self, start: Option<bool>) -> Result<bool> {
        let app = self.host().clone();
        Ok(commands::decision_backfill(app.clone(), app.state::<AppState>(), start)?)
    }

    /// `test_decision_connection`: asks the service one closed question with the settings
    /// given (and the typed key, else the saved one), saving nothing.
    pub fn test_decision_connection(
        &self,
        req: SaveDecisionConfigRequest,
    ) -> impl Future<Output = Result<AiTestResult>> + Send + 'static {
        on_runtime(async move { Ok(commands::test_decision_connection(req).await) })
    }

    /// `decision_check_draft`: how likely the decision model finds it that the draft speaks of
    /// an attachment, or `None` when the model is off, 发送前检查附件 is off, the text is empty,
    /// or the service did not answer within 2.5 seconds. Sending never fails on this; a draft
    /// is held back from [`ATTACHMENT_THRESHOLD`] up (`modelFlagsMissingAttachment`).
    pub fn decision_check_draft(&self, subject: String, text: String) -> impl Future<Output = Result<Option<f64>>> + Send + 'static {
        let app = self.host().clone();
        on_runtime(async move { commands::decision_check_draft(app.state::<AppState>(), subject, text).await })
    }

    /// `get_decision_status`: how the background pass went last (kept in memory).
    pub fn decision_status(&self) -> DecisionStatus {
        commands::get_decision_status()
    }

    /// `decision_retry`: tries a stopped pass again now (补分拣 if that is what failed).
    pub fn decision_retry(&self) -> Result<()> {
        let app = self.host().clone();
        Ok(commands::decision_retry(app.clone(), app.state::<AppState>())?)
    }

    /// `set_thread_triage`: files the conversations as the user says, over what the model
    /// concluded; how many changed.
    pub fn set_thread_triage(&self, change: TriageChange) -> Result<usize> {
        let change = commands::ThreadTriageChange {
            thread_ids: change.thread_ids,
            category: change.category,
            needs_reply: change.needs_reply,
        };
        Ok(commands::set_thread_triage(self.host().state::<AppState>(), change)?)
    }

    /// `get_message_triage`: what was concluded about one message (and its phishing signals).
    pub fn message_triage(&self, message_id: &str) -> Result<Option<MessageTriage>> {
        Ok(commands::get_message_triage(self.host().state::<AppState>(), message_id.to_owned())?)
    }

    /// `get_triage_counts`, for one account or (`None`) all.
    pub fn triage_counts(&self, account_id: Option<&str>) -> Result<TriageCounts> {
        let counts = commands::get_triage_counts(self.host().state::<AppState>(), account_id.map(str::to_owned))?;
        let json = serde_json::to_value(counts).map_err(|e| Error::from(e.to_string()))?;
        serde_json::from_value(json).map_err(|e| Error::from(e.to_string()))
    }
}

/// The two background tasks the desktop's `run()` starts next to sync: the automatic to-do
/// scan (`todos::background_scan`) and, 8 seconds after launch, a decision pass over mail
/// that arrived while the model was off or unreachable.
pub(crate) fn start_background(app: &tauri::AppHandle, db: &crate::db::Database) {
    tauri::async_runtime::spawn(crate::todos::background_scan(app.clone(), db.clone()));
    let (app, db) = (app.clone(), db.clone());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        crate::decision::schedule(&app, &db);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("waftmail-core-decision-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn request(provider: &str, base: &str) -> SaveDecisionConfigRequest {
        SaveDecisionConfigRequest {
            enabled: true,
            provider: provider.into(),
            base_url: base.into(),
            model: String::new(),
            protocol: "chat".into(),
            reply: true,
            categories: true,
            send_check: true,
            phishing: false,
            api_key: None,
        }
    }

    #[test]
    fn the_settings_round_trip_through_the_desktops_command() {
        let dir = scratch();
        let core = Core::open(&dir).unwrap();
        let fresh = core.decision_config().unwrap();
        assert!(!fresh.enabled);
        assert_eq!(fresh.provider, "jev");
        // A local custom service: no key needed, the protocol and model kept as typed.
        let mut req = request("custom", "http://127.0.0.1:9/v1");
        req.model = "mini".into();
        let saved = core.save_decision_config(req).unwrap();
        assert_eq!((saved.provider.as_str(), saved.base_url.as_str(), saved.protocol.as_str()), ("custom", "http://127.0.0.1:9/v1", "chat"));
        assert!(saved.usable());
        assert_eq!(core.decision_config().unwrap(), saved);
        // A known service keeps its own address whatever is sent.
        let jev = core.save_decision_config(request("jev", "https://evil.example/v1")).unwrap();
        assert_eq!(jev.base_url, "https://api.typesafe.ai/v1/systemone");
        assert_eq!(jev.model, "jev-latest");
        // Remote addresses must be HTTPS.
        assert!(core.save_decision_config(request("custom", "http://example.test/v1")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn counts_and_filing_go_through_the_database() {
        let dir = scratch();
        let core = Core::open(&dir).unwrap();
        assert_eq!(core.triage_counts(None).unwrap(), TriageCounts::default());
        // Nothing to file: no conversation of that id.
        assert_eq!(
            core.set_thread_triage(TriageChange { thread_ids: vec!["missing".into()], category: Some("people".into()), needs_reply: None })
                .unwrap(),
            0
        );
        assert!(core.message_triage("missing").unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
