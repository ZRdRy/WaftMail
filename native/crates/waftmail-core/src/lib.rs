//! The desktop app's data layer for the native client: the same SQLite database (schema,
//! migrations, queries) and the same models, compiled from `src-tauri/src` without Tauri.
//!
//! Use [`Core`]: open a data directory, then read accounts, folders, conversations and message
//! bodies, and change read/star flags, exactly as the app's commands of the same names do.
//! [`Core::start_mail`] turns on the app's mail protocols (IMAP, POP3, SMTP, Gmail, Graph):
//! adding and removing accounts, sync, IDLE, the outbox and server-side changes. See README.md.

// The app's own source files, compiled as they are. The directory path keeps their nested
// modules (`security/phrases.rs`, `db/*.rs`) where they are in the app.
#[path = "../../../../src-tauri/src"]
// `deprecated`: rustls marks the ring provider the app's mail TLS uses (`mail/tls.rs`); the
// app's own build reports that.
#[allow(dead_code, unused_imports, deprecated, clippy::all)]
mod app {
    pub mod credentials;
    // `db/mod.rs` as it is, plus three child modules of ours: the app's write connection for the
    // native client's own writes (see db_writer.rs), what only the iPhone app asks for (see
    // db_phone.rs), and what iCloud sync reads and writes (see db_icloud.rs). Its `mod schema;`
    // and the rest still load from `src-tauri/src/db/`.
    pub mod db {
        include!("../../../../src-tauri/src/db/mod.rs");
        #[path = "../../../native/crates/waftmail-core/src/db_writer.rs"]
        pub(crate) mod native_writer;
        #[path = "../../../native/crates/waftmail-core/src/db_phone.rs"]
        pub mod phone;
        #[path = "../../../native/crates/waftmail-core/src/db_icloud.rs"]
        pub(crate) mod icloud;
    }
    pub mod http;
    // Which connections go through a proxy, and how (`src/network.rs` for the settings page).
    pub mod net_proxy;
    // The AI assistant and mail translation, whole (src/translation.rs, src/assistant.rs).
    pub mod ai;
    pub mod translate;
    pub mod mail;
    pub mod models;
    pub mod privacy;
    pub mod security;
    pub mod sign_in;
    pub mod providers {
        pub mod discovery;
        pub mod presets;
        // Website icons for accounts on their own domain (`get_domain_icon`).
        pub mod domain_icon;

        pub(crate) fn new_gmail_oauth_enabled() -> bool {
            crate::GMAIL_OAUTH_APPROVED
                && crate::mail::oauth::configured_client_id(&crate::models::ProviderKind::Gmail).is_some()
        }
    }
}

// The desktop's mail code opens OAuth sign-in pages with `tauri_plugin_opener::OpenerExt`; the
// stand-in for `tauri` (crates/waftmail-host) provides it too, opening the default browser.
extern crate tauri as tauri_plugin_opener;

// What the shared files reach as `crate::…` but cannot be compiled here as a whole.
#[allow(dead_code, unused_imports, clippy::all)]
mod shim;

// The paths the shared files use (`crate::db`, `crate::models`, `crate::mail::imap`, …).
use shim::agent;
#[cfg(test)]
use shim::outbox::open_startup_database;
#[cfg(test)]
use shim::perf_tests;
use shim::outbox::{DELIVERY_CHANGED, DELIVERY_SLOTS};
use shim::{
    commands, decision, desktop_update, mail_notifications, main_window, sign_in_notch, todos,
};
// `src-tauri/src/account_sync/` is `crate::account_sync` itself, not a shim re-export: its tests
// name it in `pub(in crate::account_sync)` (shim/account_sync.rs).
// `deprecated`: trust.rs pins NAS certificates with `rustls::crypto::ring::default_provider`,
// as the mail code here does (see shim/mod.rs).
#[allow(dead_code, unused_imports, deprecated, clippy::all)]
#[path = "shim/account_sync.rs"]
mod account_sync;
// `crate::local_network`, which WebDAV account sync uses (shim/local_network.rs).
use shim::local_network;
// `crate::reliability_tests`, whose scratch directories the credential vault's tests use.
#[cfg(test)]
use shim::reliability_tests;
#[cfg(test)]
mod upgrade_store;
// `crate::tray`, which the menu bar's tests use (shim/shell.rs).
#[cfg(test)]
use shim::shell::tray;
// The decision model's own tests (`src-tauri/src/decision_tests.rs`), against a stand-in
// service on localhost, as the desktop runs them.
#[cfg(test)]
#[allow(dead_code, unused_imports, clippy::all)]
#[path = "../../../../src-tauri/src/decision_tests.rs"]
mod decision_tests;
use app::{credentials, db, mail, net_proxy, privacy, providers, security, sign_in};
use app::{ai, translate};
// `http.rs` as it is, with a test-only route for the translation services (see shim/mod.rs).
use shim::http;

pub use app::models;
pub use app::db::{RestoreReport, TrashItem};
pub use app::db::phone::{FindRequest, FoundAttachment};
pub use app::security::LinkPreview;

/// Keep new Gmail sign-ins off until Google approves the requested scopes.
/// Existing OAuth accounts still need their client ID for reauthorization.
pub const GMAIL_OAUTH_APPROVED: bool = false;

mod api;
// 应用锁: the password the window asks for before it shows mail (app_lock.rs).
pub mod app_lock;
mod events;
pub mod sample;
// A fictional mailbox without a server, for the iPhone app's Debug builds (sample_mail.rs).
#[cfg(feature = "sample-mail")]
pub mod sample_mail;
mod service;
// The reader's attachment, export and unsubscribe actions (reader_files.rs).
mod reader_files;
pub use reader_files::{attachment_open_warning, message_eml, unsubscribe_way, FileOpener, SavedFile, UnsubscribeOutcome, UnsubscribeWay};
// 网络代理: the computer's proxy, and trying one before it is used (network.rs).
mod network;
pub use app::net_proxy::SystemProxy;
pub use network::{system_proxy, typed_proxy, ProxyCheck};
mod settings;
// Mail translation and the AI assistant (translate.rs, ai.rs).
pub mod assistant;
// The reader's security card: sender checks, phishing hints, single-message Junk moves.
pub mod mail_security;
mod translation;
pub use translation::provider_display_name;
// WebDAV account sync and the mail credential backup (webdav.rs).
pub mod webdav;
// Mailboxes, settings and to-dos on the reader's Mac, iPhone and iPad through iCloud (icloud/).
pub mod icloud;
// The tray, menu bar, notch and autostart words and rules, for the native app's (system.rs).
pub mod system;
// The decision model (待回复, categories, 发送前检查附件) and to-dos (decision_model.rs,
// todo_list.rs).
pub mod decision_model;
pub mod todo_list;
// The in-app updater: the desktop's latest.json, signatures and install steps (updater.rs).
pub mod updater;
// Which Waft this build is: the desktop's identity (`production-identity`) or its own (identity.rs).
pub mod identity;

pub use settings::{AccountProfile, MailboxProfile};
pub use api::{AgentAccess, ContactImport};
// The local Agent bridge and `waftmail-native --data-dir DIR agent …` (src-tauri/src/agent).
mod agent_bridge;
pub use agent::agent_command_prefix;
pub use agent_bridge::{desktop_agent_cli_if_requested, AgentDraftOpen};
pub use agent_bridge::{run_agent_cli_if_requested, AgentStatus, EditingDraft};

pub use api::{
    link_preview, link_warning_for_sender, Core, DiscardedDrafts, Error, PageCursor, Result, ThreadChange, ThreadFlag, ThreadQuery,
    DATABASE_FILE,
};
pub use api::StartupIssue;
pub use events::{DataChange, Events, MailEvent, NewMail, NewMailDetails, Subscription, DATA_CHANGED, DELIVERY, NEW_MAIL, SYNC_STATUS};
pub use service::{
    CredentialStore, LocalStorageInfo, MailOptions, QueuedDelivery, StorageCleanup, DESKTOP_SERVICE, NATIVE_DEV_SERVICE,
};
pub use models::{
    Account, AttachmentInfo, AuthMethod, Folder, MessageBody, MessageDetail, Participant, PendingOp,
    ProviderKind, ThreadDetail, ThreadSummary,
};
