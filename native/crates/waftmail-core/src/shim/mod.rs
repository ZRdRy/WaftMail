//! What the shared files (`src-tauri/src/{db,mail,credentials,…}`) reach through `crate::…`
//! that lives in app files this crate cannot compile as a whole, because those files also
//! hold the window, tray, notch, updater, AI or WebDAV code.
//!
//! Wherever possible the definitions are the app's own: `build.rs` takes the named items out
//! of the original files and they are `include!`d here, so a change there applies here too.
//! What is written here instead is listed in README.md ("Written here, not taken from the
//! app"): the native ends of app-shell features (notifications, the sign-in notch, the
//! remembered sync status, the updater's activity guard).

macro_rules! shared {
    ($file:literal) => {
        include!(concat!(env!("OUT_DIR"), "/shared/", $file));
    };
}

/// `src-tauri/src/commands.rs`: the account, folder, sync, send, draft and attachment
/// commands, as the window calls them, and their tests.
pub(crate) mod commands {
    use crate::credentials::{ai_endpoint, delete_secret, load_secret, save_secret, AccountSecret};
    use crate::db::{Database, UpsertMessageInput};
    use crate::mail::{gmail, graph, imap, oauth, pop3, smtp, sync};
    use crate::models::{
        Account, AddPasswordAccountRequest, AiTestResult, AttachmentInfo, AuthMethod, AutoconfigResult,
        ComposeRequest, Folder, FolderReadResult, MessageBody, MessageDetail, Participant, ProviderKind,
        ProviderPreset, SendResponse, ServerConfig, TestConnectionResult, ThreadMutationRequest,
    };
    use crate::providers::discovery::discover_autoconfig;
    use crate::providers::domain_icon;
    use crate::providers::presets::{all_presets, capabilities_for};
    use crate::security;
    use chrono::Utc;
    use tauri::{AppHandle, Emitter, Manager, State};
    // `app.opener().open_path(…)` in `open_attachment`.
    use tauri_plugin_opener::OpenerExt;
    use uuid::Uuid;
    shared!("commands.rs");

    impl QueuedDelivery {
        /// The fields the window reads from the command's JSON answer.
        pub(crate) fn parts(&self) -> (String, i64) {
            (self.delivery_id.clone(), self.send_at)
        }
    }
}

/// `src-tauri/src/lib.rs`: the outbox (`DELIVERY_SLOTS`, `DELIVERY_CHANGED` and the delivery
/// loop the app spawns at startup, here `deliver_queued`), the security backfill run at
/// startup, and the startup database check the app's tests call.
pub(crate) mod outbox {
    use crate::db::Database;
    use crate::{desktop_update, mail, main_window, models, security};
    use std::path::Path;
    use tauri::{Emitter, Manager};
    shared!("lib.rs");
}

/// `src-tauri/src/main_window.rs`, the parts the mail code calls. The desktop keeps what a
/// window that was not open yet missed; here the latest sync status of each account is kept
/// for [`crate::Core::sync_statuses`], and a finished send is announced as the same event.
pub(crate) mod main_window {
    use serde::Serialize;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use tauri::{AppHandle, Emitter, Manager};
    shared!("main_window.rs");

    /// `waftmail://delivery`, the event a finished queued send is announced with.
    pub(crate) const DELIVERY_EVENT: &str = DELIVERY;

    /// The latest `waftmail://sync-status` payload of each account.
    #[derive(Default)]
    pub(crate) struct SyncStatuses(pub(crate) Mutex<HashMap<String, serde_json::Value>>);

    pub fn remember_sync_status(app: &AppHandle, account_id: &str, status: &impl Serialize) {
        let Some(state) = app.try_state::<SyncStatuses>() else { return };
        let Ok(status) = serde_json::to_value(status) else { return };
        if let Ok(mut statuses) = state.0.lock() {
            statuses.insert(account_id.to_string(), status);
        };
    }

    pub fn announce_delivery(app: &AppHandle, result: &crate::models::SendResponse) {
        let _ = app.emit(DELIVERY, result);
    }
}

/// `src-tauri/src/mail_notifications.rs`. The desktop shows an OS notification; here the same
/// decision is made (only new unread inbox mail, only with notifications on, not while a
/// window is in use) and the notification is handed to the UI as `waftmail://new-mail`, with
/// the app's own words for it.
pub(crate) mod mail_notifications {
    use crate::db::Database;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tauri::{AppHandle, Emitter, Manager};
    shared!("mail_notifications.rs");

    pub(crate) const NEW_MAIL_EVENT: &str = "waftmail://new-mail";

    /// Whether the reader is looking at a Waft window; set by the UI.
    #[derive(Default)]
    pub(crate) struct WindowInUse(pub(crate) AtomicBool);

    #[derive(Clone, serde::Serialize)]
    pub(crate) struct NewMail {
        pub count: usize,
        pub text: &'static str,
        /// The conversation the notification is about.
        pub thread: Option<String>,
        /// The words with 显示新邮件详情 on (new_mail_details.rs).
        pub details: Option<crate::events::NewMailDetails>,
    }

    pub(crate) fn in_use(app: &AppHandle) -> bool {
        app.try_state::<WindowInUse>().is_some_and(|state| state.0.load(Ordering::SeqCst))
    }

    /// Returns whether this sync round has handed off its notification.
    pub(crate) fn announce(app: &AppHandle, db: &Database) -> bool {
        let pending = db.take_new_inbox();
        let count = pending.count;
        if count == 0 {
            return false;
        }
        let Ok(settings) = db.get_settings() else {
            return false;
        };
        if !settings.new_mail_notifications || in_use(app) {
            return false;
        }
        let letter = db.new_inbox_letter(&pending).unwrap_or_else(|_| {
            tracing::warn!("could not read what a new-mail notification is about");
            None
        });
        let thread = letter.as_ref().map(|letter| letter.thread_id.clone());
        let details = letter
            .filter(|letter| settings.show_notification_details && letter.describable)
            .map(|letter| super::new_mail_details::words(&settings.language, count, &letter));
        let _ = app.emit(NEW_MAIL_EVENT, NewMail { count, text: message(&settings.language), thread, details });
        true
    }
}

mod new_mail_details;

/// `src-tauri/src/sign_in_notch.rs`, compiled in place: which sign-in letter the notch shows,
/// the sender check for a link, and the notch's words. The panel itself is the native app's
/// (it shows `waftmail://sign-in-notch`); see shim/sign_in_notch.rs.
pub(crate) mod sign_in_notch;

/// `src-tauri/src/{tray,menu_bar,autostart}.rs`: the words of the tray and menu bar menus, the
/// tray's unread mark, the menu bar bubble and the autostart entries; see shim/shell.rs.
pub(crate) mod shell;

/// `src-tauri/src/desktop_update.rs`, compiled in place but for its four Tauri commands: an
/// update must not be installed in the middle of a send or an account change
/// (`begin_activity`, which the shared mail and account-sync code calls, and the gate it
/// counts on), and the helper that reopens the installed app after it. The native ends of
/// the commands are below and in src/updater.rs.
pub(crate) mod desktop_update {
    shared!("desktop_update.rs");

    /// `reserve_desktop_update` once the caller has checked that updates are supported: false
    /// while a send or an account change runs, or while another install holds the gate.
    pub(crate) fn reserve() -> bool {
        UPDATE_GATE.reserve()
    }

    /// `release_desktop_update`: the gate opens again and the outbox looks for mail that
    /// waited.
    pub(crate) fn release() {
        UPDATE_GATE.release();
        crate::DELIVERY_CHANGED.notify_one();
    }

    /// Whether a send, an account change or a sync holds the gate now (read only; the
    /// desktop has no such command).
    pub(crate) fn activity_running() -> bool {
        UPDATE_GATE.0.lock().is_ok_and(|state| state.active != 0)
    }

    /// The `.app` an executable runs from (`app_bundle`).
    pub(crate) fn bundle_of(executable: &std::path::Path) -> Option<&std::path::Path> {
        app_bundle(executable)
    }

    /// The helper `restart_after_update` starts: it opens `bundle` with `opener` once the
    /// process `pid` has ended.
    #[cfg(target_os = "macos")]
    pub(crate) fn reopen_helper(pid: u32, bundle: &std::path::Path, opener: &str) -> std::process::Command {
        reopen_when_gone(pid, bundle, opener, REOPEN_PATIENCE)
    }
}

/// `src-tauri/src/todos.rs`, whole: the to-do commands, the AI extraction and the automatic
/// scan that sync and the settings wake (`wake_auto_scan`), run by src/todo_list.rs.
pub(crate) mod todos {
    shared!("todos.rs");

    /// How many batches one [`scan_recent`] asks about at most.
    const RECENT_BATCHES: usize = 5;

    /// The next batch of mail for [`scan_recent`]: what the automatic scan would take, opened
    /// mail too.
    pub(crate) fn recent_sources(db: &Database, account_id: Option<&str>) -> Result<Vec<TodoSource>, String> {
        let hours = i64::from(db.get_settings()?.todo_scan_hours.clamp(24, 168));
        db.recent_todo_sources(account_id, chrono::Utc::now().timestamp_millis() - hours * 3_600_000)
    }

    /// The automatic scan because the user asks for it (the iPhone app's to-do page): it takes
    /// opened mail too, does not need 自动提取待办事项, and goes on until nothing is left.
    /// `on_added` hears of each batch that brought to-dos.
    pub(crate) async fn scan_recent(
        db: &Database,
        account_id: Option<&str>,
        on_added: impl Fn() + Send + Sync,
    ) -> Result<ExtractionSummary, String> {
        let _running = EXTRACTION.try_lock().map_err(|_| "正在提取待办，请稍候")?;
        scan_batches(db, account_id, on_added).await
    }

    pub(crate) async fn scan_batches(
        db: &Database,
        account_id: Option<&str>,
        on_added: impl Fn() + Send + Sync,
    ) -> Result<ExtractionSummary, String> {
        let cfg = db.read_ai_config()?;
        let key = load_ai_api_key(&cfg.provider_preset, &cfg.base_url);
        if !cfg.enabled || (key.is_none() && !local_ai(&cfg.base_url)) {
            return Err("请先在设置 → AI 助手中启用并配置 API Key".into());
        }
        let settings = db.get_settings()?;
        let mut total = ExtractionSummary::default();
        for _ in 0..RECENT_BATCHES {
            let sources = recent_sources(db, account_id)?;
            if sources.is_empty() {
                break;
            }
            let batch =
                extract_sources(db, &cfg, key.as_deref(), &settings.language, &settings.todo_rules, sources).await?;
            total.scanned += batch.scanned;
            total.added += batch.added;
            if batch.added > 0 {
                on_added();
            }
        }
        Ok(total)
    }
}

/// `src-tauri/src/http.rs` (compiled whole as `crate::app::http`), with one test hook: in this
/// crate's own unit tests, the translation services the desktop names by fixed address
/// (`translate.googleapis.com`, `api.cognitive.microsofttranslator.com`, DeepL's default
/// `api(-free).deepl.com`) can be resolved to a stand-in server on this computer that presents
/// a certificate from a test authority (`src/translation.rs`). The URLs, requests and parsing
/// stay the desktop's; outside `cfg(test)` this is the desktop's client, unchanged.
pub(crate) mod http {
    pub(crate) use crate::app::http::*;

    /// `http::following` (the translation services' client).
    pub(crate) fn following() -> Result<&'static reqwest::Client, String> {
        #[cfg(test)]
        if let Some(client) = test_routes::CLIENT.get() {
            return Ok(client);
        }
        crate::app::http::following()
    }

    #[cfg(test)]
    pub(crate) mod test_routes {
        /// Set once per test process by the translation tests.
        pub(crate) static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    }
}

/// `src-tauri/src/commands.rs`: the translation commands (`get_translation_config`,
/// `save_translation_config`, `test_translation_config`, `translate_segments`,
/// `clear_translation_cache`), run by `src/translation.rs`.
pub(crate) mod translation_commands {
    use crate::commands::AppState;
    use crate::credentials::{
        ai_endpoint, delete_translation_api_key, load_translation_api_key, local_ai, save_translation_api_key,
    };
    use crate::models::{
        effective_translation_target, AiConfig, SaveTranslationConfigRequest, TranslateSegmentsRequest,
        TranslateSegmentsResponse, TranslationConfig, TranslationTestResult,
    };
    use crate::translate;
    use tauri::State;
    shared!("translation_commands.rs");
}

/// `src-tauri/src/commands.rs`: the AI assistant's commands (settings, the connection test,
/// replies, polishing, questions about a selection, stopping an answer, the AI security
/// review), run by `src/assistant.rs`. Answers stream through `tauri::ipc::Channel`, which the
/// host stand-in hands to a function.
pub(crate) mod ai_commands {
    use crate::ai;
    use crate::commands::AppState;
    use crate::credentials::{delete_ai_api_key, load_ai_api_key, local_ai, save_ai_api_key};
    use crate::models::{
        AiConfig, AiPolishRequest, AiPolishResponse, AiReplyRequest, AiReplyResponse, AiTestResult,
        SaveAiConfigRequest, SecurityAnalysis,
    };
    use crate::security;
    use tauri::{AppHandle, Emitter, State};
    shared!("ai_commands.rs");
}

/// `src-tauri/src/decision.rs`, whole: the decision model's settings, the requests to the
/// service, and the background pass sync starts over new inbox mail (`schedule`), which
/// announces `waftmail://decision-status`, `decision-backfill` and `data-changed`. Run by
/// src/decision_model.rs.
pub(crate) mod decision {
    shared!("decision.rs");
}

/// `src-tauri/src/agent/`: the local Agent bridge (the socket server, its requests, the
/// `Waft agent …` command line and their tests), compiled in place; see shim/agent.rs.
pub(crate) mod agent;

// `src-tauri/src/account_sync/` (WebDAV account sync and the mail credential vault) is
// declared in lib.rs as `crate::account_sync`, from account_sync.rs here.

/// `src-tauri/src/local_network.rs`: reaching a NAS on the person's network (see
/// local_network.rs).
pub(crate) mod local_network;

/// `src-tauri/src/perf_tests.rs`: the helpers the app's own unit tests use.
#[cfg(test)]
pub(crate) mod perf_tests {
    use crate::db::{Database, UpsertMessageInput};
    use crate::models::*;
    use std::path::PathBuf;
    shared!("perf_tests.rs");
}

/// `src-tauri/src/reliability_tests.rs`: the app's regression suite for storage, sync and
/// sending, run against the code compiled here (see build.rs for the two tests left out).
#[cfg(test)]
pub(crate) mod reliability_tests {
    shared!("reliability_tests.rs");
}
