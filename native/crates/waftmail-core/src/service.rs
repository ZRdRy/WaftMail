//! Talking to mail servers: adding and removing accounts, sync, IDLE, sending and the outbox,
//! server-side folder changes, OAuth sign-in.
//!
//! Every method here runs the desktop app's own command of the same name
//! (`src-tauri/src/commands.rs`, compiled unchanged with the rest of `src-tauri/src/mail`,
//! see README.md) with the same database, the same locks, and the same retry and
//! duplicate-send rules. Nothing here reimplements protocol or outbox logic.
//!
//! Start the mail code once per process with [`Core::start_mail`]; until then the methods
//! that reach a server or the credential store return an error, and the existing local
//! methods ([`Core::set_flag`], [`Core::mutate_threads`], …) only change the database.
//!
//! The async methods run on the mail runtime (a tokio runtime owned by this crate) and
//! return a future that can be awaited on any executor, GPUI's included. The work starts
//! when the method is called and runs to the end even if the future is dropped, as a
//! desktop command does once the window has invoked it: a send is never cut off halfway.

use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tauri::Manager;

use crate::api::{Core, Error, Result};
use crate::commands::{self, AppState};
use crate::mail_notifications::WindowInUse;
use crate::main_window::SyncStatuses;
use crate::models::{
    Account, AddPasswordAccountRequest, AutoconfigResult, ComposeAttachment, ComposeRequest, FolderReadResult,
    MessageBody, OutgoingServer, PendingOp, ProviderKind, ProviderPreset, SendResponse, ServerConfig, SyncReviewItem,
    SyncStatusPayload, TestConnectionResult,
};

pub use ::keyring::{CredentialStore, DESKTOP_SERVICE, NATIVE_DEV_SERVICE};

/// How [`Core::start_mail`] runs the mail code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailOptions {
    /// Where account passwords and OAuth tokens are kept (the desktop keeps them in the
    /// system keychain, service `app.waftmail.desktop`).
    ///
    /// The default, [`CredentialStore::Memory`], keeps them in this process only: accounts
    /// added in one run cannot sync in the next. During development use
    /// [`CredentialStore::native_dev_keychain`] (service `app.waftmail.native-dev`), which
    /// never touches the desktop app's entries. Pointing the shipping native app at the
    /// desktop's service, so it can sync the desktop's accounts, is a later, deliberate step.
    pub credentials: CredentialStore,
    /// Sync every account in the background as the desktop does: a first sync 3 s after the
    /// start, then every 60 s (longer after failures), at once when IDLE reports new inbox
    /// mail, and the server-side changes waiting in `pending_ops` with each round. With it run
    /// the automatic to-do scan and the decision model's passes over new inbox mail.
    pub background_sync: bool,
    /// Send what [`Core::queue_delivery`] queued when it is due (the desktop's outbox loop).
    pub deliver_outbox: bool,
}

impl Default for MailOptions {
    fn default() -> Self {
        Self { credentials: CredentialStore::Memory, background_sync: true, deliver_outbox: true }
    }
}

/// A send waiting in the outbox ([`Core::queue_delivery`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedDelivery {
    /// The draft that holds the message; undo with [`Core::undo_scheduled_delivery`].
    pub delivery_id: String,
    /// When it goes out, in milliseconds since the epoch.
    pub send_at: i64,
}

/// What one account keeps on this computer that its server also has (`local_storage_info`,
/// Settings › 账号 › 本地存储 in the desktop).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LocalStorageInfo {
    /// The account's mail can be read from its server again (IMAP accounts).
    pub can_clear: bool,
    /// Attachment files and image previews cached for the account.
    pub attachment_bytes: u64,
    /// Bodies of mail older than the sync range (Settings › 同步范围), and their size.
    pub older_bodies: usize,
    pub older_body_bytes: u64,
    /// Free pages the database file can give back.
    pub reclaimable_db_bytes: u64,
}

/// What [`Core::clear_local_storage`] removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StorageCleanup {
    pub attachments: usize,
    pub bodies: usize,
    pub reclaimed_bytes: u64,
}

/// Marks a `Core` whose mail code runs.
struct MailRunning;

/// The data directory whose mail code runs in this process. The desktop's mail code keeps
/// process-wide state (the send budget, per-account locks, credential caches, the staging
/// directory), so one process runs it for one data directory.
static RUNNING_FOR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Runs `task` on the mail runtime and returns its result, on whatever executor awaits it.
fn on_mail_runtime<T: Send + 'static>(
    task: impl Future<Output = std::result::Result<T, String>> + Send + 'static,
) -> impl Future<Output = Result<T>> + Send + 'static {
    let task = tauri::async_runtime::spawn(task);
    async move { task.await.map_err(|e| Error::from(e.to_string()))?.map_err(Error::from) }
}

/// [`on_mail_runtime`] after `ready`, which says whether the mail code may run at all.
fn when_ready<T: Send + 'static, F>(
    ready: Result<()>,
    task: impl FnOnce() -> F,
) -> impl Future<Output = Result<T>> + Send + 'static
where
    F: Future<Output = std::result::Result<T, String>> + Send + 'static,
{
    let running = ready.map(|()| on_mail_runtime(task()));
    async move { running?.await }
}

impl Core {
    /// Starts the desktop app's mail code for this data directory, as the app does at
    /// launch (`run()` in `src-tauri/src/lib.rs`):
    ///
    /// - credentials are kept where `options.credentials` says;
    /// - the sample mailbox is removed if a real account exists (`retire_demo_mailbox`);
    /// - mail stored without a security verdict gets one, in the background;
    /// - the outbox loop and the background sync start (see [`MailOptions`]).
    ///
    /// Calling it again for the same data directory does nothing. A process can run the mail
    /// code for one data directory only; starting it for another is an error. The credential
    /// store can be chosen once per process.
    ///
    /// On Windows the desktop keeps account secrets in encrypted files of its own
    /// (`src-tauri/src/credentials/windows_store.rs`); here they go where the credential store
    /// says, never into the desktop app's directory (crates/waftmail-dirs).
    pub fn start_mail(&self, options: MailOptions) -> Result<()> {
        let mut running = RUNNING_FOR.lock().unwrap_or_else(|e| e.into_inner());
        match running.as_ref() {
            Some(dir) if dir == self.data_dir() && self.mail_started() => return Ok(()),
            Some(dir) => {
                return Err(Error::from(format!("本进程已为 {} 启动邮件同步", dir.display())));
            }
            None => {}
        }
        ::keyring::configure(options.credentials.clone())?;
        // The desktop installs this at launch; the mail TLS settings (`mail/tls.rs`) use ring.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        *running = Some(self.data_dir().to_path_buf());
        let (app, db) = (self.host().clone(), self.database().clone());
        app.manage(MailRunning);

        if let Err(e) = commands::retire_demo_mailbox(&db, &self.data_dir().join("attachments")) {
            tracing::error!("移除示例邮箱失败: {e}");
        }
        let (security_db, security_app) = (db.clone(), app.clone());
        tauri::async_runtime::spawn_blocking(move || {
            crate::shim::outbox::backfill_security(&security_db, std::time::Duration::from_millis(1500), || {
                let _ = tauri::Emitter::emit(&security_app, crate::events::DATA_CHANGED, ());
            });
        });
        if options.deliver_outbox {
            tauri::async_runtime::spawn(crate::shim::outbox::deliver_queued(app.clone(), db.clone()));
        }
        // WebDAV account sync, which `run()` starts next to the mail sync (webdav.rs): its
        // automatic sync runs with the background sync.
        crate::webdav::start(&app, &db, options.background_sync);
        if options.background_sync {
            // The automatic to-do scan and, 8 s after the start, the decision model's first
            // pass, which `run()` starts next to the sync (decision_model.rs).
            crate::decision_model::start_background(&app, &db);
            // iCloud sync, where there is iCloud.
            crate::icloud::start(self);
            tauri::async_runtime::spawn(crate::mail::sync::background_sync(app, db));
        }
        Ok(())
    }

    /// Removes files nothing refers to any more, as the desktop does after its start: cached
    /// attachments of mail that is gone, and files picked for a message nobody kept (once they
    /// are a day old). For an app with no other process on this data directory and no message
    /// being written, so soon after the start (the iPhone app).
    pub fn sweep_files(&self) -> impl Future<Output = Result<()>> + Send + 'static {
        let (db, attachments) = (self.database().clone(), self.data_dir().join("attachments"));
        on_mail_runtime(async move {
            crate::mail::cache::sweep_all_orphan_attachments(&db, &attachments, std::time::Duration::from_secs(900)).await?;
            let staged = tauri::async_runtime::spawn_blocking(move || {
                crate::mail::files::sweep_staged(&db.referenced_staged_ids()?);
                Ok(())
            });
            staged.await.map_err(|e| e.to_string())?
        })
    }

    /// Whether [`Core::start_mail`] ran for this data directory.
    pub fn mail_started(&self) -> bool {
        self.host().try_state::<MailRunning>().is_some()
    }

    fn mail_ready(&self) -> Result<()> {
        #[cfg(feature = "sample-mail")]
        if self.has_sample_mail() {
            return Ok(());
        }
        if self.mail_started() {
            Ok(())
        } else {
            Err(Error::from("邮件同步尚未启动（Core::start_mail）"))
        }
    }

    /// Who opens web pages for OAuth sign-in. By default the system's default browser
    /// (`open` on macOS, `xdg-open`, `rundll32 url.dll` on Windows); never a webview. Only
    /// `https`, `http` and `mailto` URLs are handed over.
    pub fn set_url_opener(&self, opener: Option<Arc<dyn Fn(&str) -> std::io::Result<()> + Send + Sync>>) {
        tauri_plugin_opener::OpenerExt::opener(self.host()).set_handler(opener);
    }

    /// Tells the mail code whether a Waft window is in use (focused and visible). While it
    /// is, new mail is not announced with [`crate::MailEvent::NewMail`], as the desktop shows
    /// no notification for mail the reader can already see.
    pub fn set_window_in_use(&self, in_use: bool) {
        if let Some(state) = self.host().try_state::<WindowInUse>() {
            state.0.store(in_use, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Lets everything rest that looks for mail or changes by itself (the background sync with its
    /// IDLE connections, the automatic to-do scan, account sync), or ends that rest: for a phone
    /// whose app is not on the screen, where the system calls for mail from time to time. What
    /// runs already is finished, and [`Core::sync_account`], the outbox and the user's own changes
    /// go on as always. After a rest the caller looks for new mail first.
    pub fn set_resting(&self, rests: bool) {
        crate::mail::sync::RESTING.set(rests);
    }

    /// The latest sync status of each account, for a window opened after it was sent.
    pub fn sync_statuses(&self) -> Vec<SyncStatusPayload> {
        let Some(state) = self.host().try_state::<SyncStatuses>() else { return Vec::new() };
        let statuses = state.0.lock().unwrap_or_else(|e| e.into_inner());
        statuses.values().filter_map(|status| serde_json::from_value(status.clone()).ok()).collect()
    }

    // Accounts

    /// `list_provider_presets`: the sign-in options (Gmail, Outlook, QQ, 163, iCloud, …) with
    /// their servers.
    pub fn provider_presets() -> Vec<ProviderPreset> {
        commands::list_provider_presets()
    }

    /// `discover_email_autoconfig`: the servers of an address's domain (built-in list,
    /// autoconfig, DNS SRV/MX, probing). Reaches the network; no account is created. `network`:
    /// how the servers are tried, as in [`Core::test_connection_over`].
    pub fn discover_autoconfig(&self, network: &str, email: &str) -> impl Future<Output = Result<AutoconfigResult>> + Send + 'static {
        let (email, network) = (email.to_owned(), network.to_owned());
        on_mail_runtime(async move { Ok(commands::discover_email_autoconfig(email, Some(network)).await) })
    }

    /// `get_domain_icon`: the website icon of a custom mail domain, as the app shows it for an
    /// account on its own domain: read from the domain's own site (no icon service), fitted
    /// into a 64px PNG and kept in `domain-icons/v1/` under the data directory (an icon for 30
    /// days, a site without one for 3). Reaches the network unless the cache answers; `None`
    /// when there is no icon (the app then draws the domain's initial). Returns the PNG.
    pub fn domain_icon(&self, domain: &str) -> impl Future<Output = Option<Vec<u8>>> + Send + 'static {
        let domain = domain.to_owned();
        let task = on_mail_runtime(async move { Ok(commands::get_domain_icon(domain).await) });
        async move {
            let url = task.await.ok().flatten()?;
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.decode(url.strip_prefix("data:image/png;base64,")?).ok()
        }
    }

    /// `test_imap_connection`: signs in to the incoming server (IMAP, or POP3 when
    /// `server_config.pop3` is set) and the SMTP server with these settings, as the
    /// account dialog's test button does. Nothing is stored.
    pub fn test_connection(
        &self,
        server_config: ServerConfig,
        email: &str,
        password: &str,
        provider: Option<ProviderKind>,
    ) -> impl Future<Output = Result<TestConnectionResult>> + Send + 'static {
        self.test_connection_over("", server_config, email, password, provider)
    }

    /// [`Core::test_connection`] the way `network` says ("direct" | "system"), whatever the
    /// choice for all mail; empty for that one.
    pub fn test_connection_over(
        &self,
        network: &str,
        server_config: ServerConfig,
        email: &str,
        password: &str,
        provider: Option<ProviderKind>,
    ) -> impl Future<Output = Result<TestConnectionResult>> + Send + 'static {
        let (network, email, password) = (network.to_owned(), email.to_owned(), password.to_owned());
        on_mail_runtime(async move {
            Ok(commands::test_imap_connection(server_config, email, password, provider, Some(network)).await)
        })
    }

    /// `add_password_account`: checks the incoming and outgoing servers, stores the password
    /// in the credential store and the account in the database, removes the sample mailbox,
    /// and starts the first sync in the background (watch [`crate::MailEvent::SyncStatus`]).
    pub fn add_password_account(
        &self,
        req: AddPasswordAccountRequest,
    ) -> impl Future<Output = Result<Account>> + Send + 'static {
        self.add_password_account_over("", req)
    }

    /// [`Core::add_password_account`] with a way of its own to be reached, from its first
    /// check on ("direct" | "system"); empty for the choice for all mail.
    pub fn add_password_account_over(
        &self,
        network: &str,
        req: AddPasswordAccountRequest,
    ) -> impl Future<Output = Result<Account>> + Send + 'static {
        let app = self.host().clone();
        let network = network.to_owned();
        when_ready(self.mail_ready(), move || async move {
            commands::add_password_account(app.clone(), app.state::<AppState>(), req, Some(network)).await
        })
    }

    /// `start_oauth_account`: Outlook sign-in or existing Gmail reauthorization in the
    /// default browser with PKCE and a loopback callback on 127.0.0.1, waiting up to two
    /// minutes. A new account is added and synced; with `reauthorize_id`, that account gets
    /// fresh tokens. The client ids are the desktop's (`WAFT_GMAIL_CLIENT_ID` /
    /// `WAFT_OUTLOOK_CLIENT_ID` at build time, or the one saved with the account); without
    /// one, sign-in is reported as not available, as in the desktop. `network`: as in
    /// [`Core::add_password_account_over`], for a new account (the browser goes its own way).
    pub fn start_oauth_account(
        &self,
        provider: ProviderKind,
        color: Option<String>,
        reauthorize_id: Option<String>,
        network: &str,
    ) -> impl Future<Output = Result<Account>> + Send + 'static {
        let app = self.host().clone();
        let network = network.to_owned();
        when_ready(self.mail_ready(), move || async move {
            let account =
                commands::start_oauth_account(app.clone(), app.state::<AppState>(), provider, color, reauthorize_id, Some(network)).await;
            crate::icloud::touched(&app);
            account
        })
    }

    /// `update_account_password`: checks a new password against the servers and stores it;
    /// the account syncs again. `login_name` is 登录用户名 where the form has it (empty for
    /// the address): it is checked with the password and saved with it.
    pub fn update_account_password(
        &self,
        account_id: &str,
        password: &str,
        login_name: Option<&str>,
    ) -> impl Future<Output = Result<Account>> + Send + 'static {
        let app = self.host().clone();
        let (account_id, password, login_name) = (account_id.to_owned(), password.to_owned(), login_name.map(str::to_owned));
        when_ready(self.mail_ready(), move || async move {
            let account = commands::update_account_password(app.clone(), app.state::<AppState>(), account_id, password, login_name).await;
            crate::icloud::touched(&app);
            account
        })
    }

    /// `update_account_outgoing`: turns sending on through `outgoing` once that server takes
    /// the saved password, or off with `None` (仅收信). The mail and the drafts stay.
    pub fn update_account_outgoing(
        &self,
        account_id: &str,
        outgoing: Option<OutgoingServer>,
    ) -> impl Future<Output = Result<Account>> + Send + 'static {
        let app = self.host().clone();
        let account_id = account_id.to_owned();
        when_ready(self.mail_ready(), move || async move {
            let account = commands::update_account_outgoing(app.clone(), app.state::<AppState>(), account_id, outgoing).await;
            crate::icloud::touched(&app);
            account
        })
    }

    /// `account_removal_counts`: what removing an account would discard locally, as the
    /// confirmation shows it: `[unsent drafts and queued sends, changes not yet on the
    /// server, conversations]`.
    pub fn account_removal_counts(&self, account_id: &str) -> Result<[i64; 3]> {
        Ok(commands::account_removal_counts(self.host().state::<AppState>(), account_id.to_owned())?)
    }

    /// `local_storage_info`: what the account keeps on this computer that can be read from its
    /// server again.
    pub fn local_storage_info(&self, account_id: &str) -> Result<LocalStorageInfo> {
        let app = self.host().clone();
        let info = commands::local_storage_info(app.clone(), app.state::<AppState>(), account_id.to_owned())?;
        Ok(LocalStorageInfo {
            can_clear: info.can_clear,
            attachment_bytes: info.attachment_bytes,
            older_bodies: info.older_bodies,
            older_body_bytes: info.older_body_bytes,
            reclaimable_db_bytes: info.reclaimable_db_bytes,
        })
    }

    /// `clear_local_storage`: removes the account's cached attachment files and, with
    /// `older_bodies`, the stored bodies of mail older than the sync range, once the server is
    /// checked to still have each of those messages. A removed body is downloaded again when
    /// it is read ([`Core::load_message_body`]). Announces `DataChanged`.
    pub fn clear_local_storage(
        &self,
        account_id: &str,
        older_bodies: bool,
    ) -> impl Future<Output = Result<StorageCleanup>> + Send + 'static {
        let app = self.host().clone();
        let account_id = account_id.to_owned();
        when_ready(self.mail_ready(), move || async move {
            let done = commands::clear_local_storage(app.clone(), app.state::<AppState>(), account_id, older_bodies).await?;
            Ok(StorageCleanup { attachments: done.attachments, bodies: done.bodies, reclaimed_bytes: done.reclaimed_bytes })
        })
    }

    /// `remove_account`: waits for the account's sync, sends and downloads to stop, deletes
    /// it with its mail and its stored credentials (put back if the database change fails),
    /// and removes its cached files. Nothing is changed on the server.
    pub fn remove_account(&self, account_id: &str) -> impl Future<Output = Result<()>> + Send + 'static {
        let app = self.host().clone();
        let account_id = account_id.to_owned();
        when_ready(self.mail_ready(), move || async move {
            commands::remove_account(app.clone(), app.state::<AppState>(), account_id).await
        })
    }

    // Sync

    /// `sync_account`: syncs one account now, or every account with `None`, after sending the
    /// changes waiting for its server; returns the number of new messages. Failed read/star
    /// changes are given another try first, as the desktop's refresh button does.
    pub fn sync_account(&self, account_id: Option<&str>) -> impl Future<Output = Result<usize>> + Send + 'static {
        let app = self.host().clone();
        let account_id = account_id.map(str::to_owned);
        // Timing for WAFT_PERF_TRACE: from the ask until the sync answered.
        let span = tracing::trace_span!(target: "waft_perf", "waft:sync", all = account_id.is_none());
        tracing::Instrument::instrument(
            when_ready(self.mail_ready(), move || async move {
                commands::sync_account(app.clone(), app.state::<AppState>(), account_id).await
            }),
            span,
        )
    }

    /// `create_folder`: makes a folder (or Gmail label) that is in no other one, on the server,
    /// then locally, then syncs the account. Returns its id.
    pub fn create_folder(&self, account_id: &str, name: &str) -> impl Future<Output = Result<String>> + Send + 'static {
        let app = self.host().clone();
        let (account_id, name) = (account_id.to_owned(), name.to_owned());
        when_ready(self.mail_ready(), move || async move {
            commands::create_folder(app.clone(), app.state::<AppState>(), account_id, name, None).await
        })
    }

    pub fn create_folder_under(
        &self, account: &str, parent_id: Option<&str>, name: &str,
    ) -> impl Future<Output = Result<()>> + Send + 'static {
        let app = self.host().clone();
        let (account, name) = (account.to_owned(), name.to_owned());
        let parent_id = parent_id.map(str::to_owned);
        when_ready(self.mail_ready(), move || async move {
            commands::create_folder(app.clone(), app.state::<AppState>(), account, name, parent_id).await.map(|_| ())
        })
    }

    pub fn purge_trash(&self, items: Vec<crate::TrashItem>) -> impl Future<Output = Result<()>> + Send + 'static {
        let app = self.host().clone();
        let db = self.database().clone();
        let ready = if items.iter().all(|item| item.local) { Ok(()) } else { self.mail_ready() };
        when_ready(ready, move || async move {
            let _activity = crate::desktop_update::begin_activity()?;
            for item in items {
                let _lock = crate::mail::sync::account_lock(&item.account).await;
                if !item.local {
                    db.check_trash_item(&item)?;
                    tokio::time::timeout(std::time::Duration::from_secs(90), crate::mail::folders::purge_remote(&db, &item))
                        .await.map_err(|_| "邮件内容已更新，请刷新后重试")??;
                }
                db.purge_trash_item(&item)?;
                let _ = tauri::Emitter::emit(&app, crate::events::DATA_CHANGED, ());
            }
            Ok(())
        })
    }

    /// `rename_folder`: renames a folder (or Gmail label) on the server, then locally, then
    /// syncs the account. Fails, changing nothing locally, if the server refuses.
    pub fn rename_folder(&self, folder_id: &str, name: &str) -> impl Future<Output = Result<()>> + Send + 'static {
        let app = self.host().clone();
        let (folder_id, name) = (folder_id.to_owned(), name.to_owned());
        when_ready(self.mail_ready(), move || async move {
            commands::rename_folder(app.clone(), app.state::<AppState>(), folder_id, name).await
        })
    }

    /// `delete_folder`: deletes a folder (or Gmail label) on the server, then locally, then
    /// syncs the account.
    pub fn delete_folder(&self, folder_id: &str) -> impl Future<Output = Result<()>> + Send + 'static {
        let app = self.host().clone();
        let folder_id = folder_id.to_owned();
        when_ready(self.mail_ready(), move || async move {
            commands::delete_folder(app.clone(), app.state::<AppState>(), folder_id).await
        })
    }

    /// `review_sync_ops`: server changes that stopped and need the user (a move whose
    /// outcome is unknown, a flag change that failed repeatedly, …).
    pub fn review_sync_ops(&self) -> Result<Vec<SyncReviewItem>> {
        Ok(commands::review_sync_ops(self.host().state::<AppState>())?)
    }

    /// `dismiss_review_op`: drops one of [`Core::review_sync_ops`].
    pub fn dismiss_review_op(&self, op_id: &str) -> Result<()> {
        Ok(commands::dismiss_review_op(self.host().state::<AppState>(), op_id.to_owned())?)
    }

    /// Retry a recoverable operation selected in account settings.
    pub fn retry_review_flag(&self, op_id: &str) -> Result<()> {
        self.mail_ready()?;
        let app = self.host().clone();
        Ok(commands::retry_review_flag(app.clone(), app.state::<AppState>(), op_id.to_owned())?)
    }

    /// `get_message_body` as the desktop window calls it: like [`Core::get_message_body`], but
    /// a body removed by storage cleanup is downloaded from the server again, and image
    /// previews cached as files are included.
    pub fn load_message_body(
        &self,
        message_id: &str,
        body_version: i64,
    ) -> impl Future<Output = Result<Option<MessageBody>>> + Send + 'static {
        let app = self.host().clone();
        let message_id = message_id.to_owned();
        when_ready(self.mail_ready(), move || async move {
            commands::get_message_body(app.clone(), app.state::<AppState>(), message_id, body_version).await
        })
    }

    /// `load_inline_images`: previews of a message's inline pictures that its body didn't come
    /// with (at most 8, 4 MB together), read from the attachments directory or downloaded from
    /// the server, as the reader asks for them (`useMessageBody`). Each has its
    /// `preview_data_url`; the others are left out.
    pub fn load_inline_images(
        &self,
        message_id: &str,
        body_version: i64,
        attachment_ids: Vec<String>,
    ) -> impl Future<Output = Result<Vec<crate::models::AttachmentInfo>>> + Send + 'static {
        let app = self.host().clone();
        let message_id = message_id.to_owned();
        when_ready(self.mail_ready(), move || async move {
            commands::load_inline_images(app.clone(), app.state::<AppState>(), message_id, body_version, attachment_ids).await
        })
    }

    /// `mark_folder_read`: marks everything unread in a list read (not just the loaded page)
    /// and sends the change to the servers; undo with [`Core::restore_unread`].
    pub fn mark_folder_read(
        &self,
        account_id: Option<&str>,
        folder_role: &str,
        folder_id: Option<&str>,
        has_attachment: bool,
    ) -> Result<FolderReadResult> {
        let app = self.host().clone();
        if !self.mail_started() {
            // Without the mail code (a seeded or sample database) the change is written and
            // waits in `pending_ops` for the next sync, as `mutate_threads` leaves it.
            let (_ops, result) = app.state::<AppState>().db.mark_scope_read(account_id, folder_role, folder_id, has_attachment)?;
            return Ok(result);
        }
        Ok(commands::mark_folder_read(app.clone(),
            app.state::<AppState>(),
            account_id.map(str::to_owned),
            folder_role.to_owned(),
            folder_id.map(str::to_owned),
            has_attachment,
        )?)
    }

    /// `restore_unread`: the undo of [`Core::mark_folder_read`].
    pub fn restore_unread(&self, message_ids: &[String]) -> Result<()> {
        let app = self.host().clone();
        if !self.mail_started() {
            app.state::<AppState>().db.restore_unread(message_ids)?;
            return Ok(());
        }
        Ok(commands::restore_unread(app.clone(), app.state::<AppState>(), message_ids.to_vec())?)
    }

    /// Sends the changes behind `ops` (from [`Core::set_flag`], [`Core::mutate_threads`], …) to
    /// each account's server soon, folding quick successive changes into one connection, as
    /// the desktop's `mutate_threads` does. `moved_mail`: the change moved mail between
    /// folders, so the folders are read again afterwards. Does nothing before
    /// [`Core::start_mail`]: the changes wait in `pending_ops` for the next sync.
    pub(crate) fn push_to_server(&self, ops: &[PendingOp], moved_mail: bool) {
        if !self.mail_started() {
            return;
        }
        let accounts: std::collections::BTreeSet<&str> = ops.iter().map(|op| op.account_id.as_str()).collect();
        for account_id in accounts {
            crate::mail::sync::schedule_follow_up(self.host(), self.database(), account_id, moved_mail);
        }
    }

    // Sending

    /// `send_message`: sends now and waits for the outcome, as the desktop's immediate send:
    /// SMTP for password accounts, the Gmail or Graph API for OAuth accounts. Bcc is only
    /// in the envelope. On `Sent` the draft (`req.draft_id`) is removed and the message is
    /// stored as sent; on an IMAP account a copy goes to the server's Sent folder (checked by
    /// Message-ID first, so it is never stored twice).
    ///
    /// The result is `Sent`, `Failed` (nothing was delivered) or `Uncertain`: the connection
    /// broke after the message was handed over, so it may have been delivered. An uncertain
    /// message is never sent again by itself; prefer [`Core::queue_delivery`], which records
    /// that outcome on the draft so it cannot be sent twice by mistake.
    pub fn send_message(&self, req: ComposeRequest) -> impl Future<Output = Result<SendResponse>> + Send + 'static {
        let app = self.host().clone();
        when_ready(self.mail_ready(), move || async move {
            commands::send_message(app.clone(), app.state::<AppState>(), req).await
        })
    }

    /// `queue_delivery`: puts the message in the outbox to go out after `delay_seconds` (the
    /// undo-send window, or a scheduled send), and returns at once. The outbox loop (see
    /// [`MailOptions::deliver_outbox`]) sends it and reports a
    /// [`crate::MailEvent::Delivery`].
    ///
    /// Duplicate sends are prevented as in the desktop: a message is claimed (`sending`)
    /// before it goes out; `Failed` puts it back as a draft; `Uncertain` (the server may have
    /// it) and a send cut off by a quit (found at the next [`Core::open`]) leave it marked
    /// uncertain, never retried automatically. Saving or queueing it again is refused, and
    /// [`Core::edit_local_draft`] refuses it until called with `confirm_uncertain` (after the
    /// user checked Sent).
    pub fn queue_delivery(&self, req: ComposeRequest, delay_seconds: u32) -> Result<QueuedDelivery> {
        self.mail_ready()?;
        let app = self.host().clone();
        let queued = commands::queue_delivery(app.clone(), app.state::<AppState>(), req, delay_seconds)?;
        let (delivery_id, send_at) = queued.parts();
        Ok(QueuedDelivery { delivery_id, send_at })
    }

    /// `undo_scheduled_delivery`: takes a queued message back out of the outbox while it has
    /// not started going out, as a draft, and returns its request; `None` if too late.
    pub fn undo_scheduled_delivery(&self, delivery_id: &str) -> Result<Option<ComposeRequest>> {
        let app = self.host().clone();
        Ok(commands::undo_scheduled_delivery(app.clone(), app.state::<AppState>(), delivery_id.to_owned())?)
    }

    /// `prepare_forward_attachments`: the attachments of a message to forward, downloaded
    /// if needed and staged, ready for a [`ComposeRequest`].
    pub fn prepare_forward_attachments(
        &self,
        message_id: &str,
    ) -> impl Future<Output = Result<Vec<ComposeAttachment>>> + Send + 'static {
        let app = self.host().clone();
        let message_id = message_id.to_owned();
        when_ready(self.mail_ready(), move || async move {
            commands::prepare_forward_attachments(app.clone(), app.state::<AppState>(), message_id).await
        })
    }

    /// `edit_local_draft` as the desktop runs it: [`Core::edit_local_draft`], and for a draft
    /// that came from the mail server its attachment files staged again (read from the
    /// server if they aren't kept here), so the reopened draft keeps them.
    pub fn edit_draft_with_attachments(
        &self,
        id: &str,
        confirm_uncertain: bool,
    ) -> impl Future<Output = Result<Option<ComposeRequest>>> + Send + 'static {
        let app = self.host().clone();
        let id = id.to_owned();
        when_ready(self.mail_ready(), move || async move {
            commands::edit_local_draft(app.clone(), app.state::<AppState>(), id, confirm_uncertain).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AuthMethod;
    use std::io::{Read, Write};

    #[test]
    fn core_can_be_shared_between_threads() {
        fn shared<T: Send + Sync + 'static>() {}
        fn cloned<T: Clone>() {}
        shared::<Core>();
        cloned::<Core>();
        shared::<crate::Subscription>();
    }

    #[tokio::test]
    async fn gmail_blocks_new_oauth_but_keeps_existing_reauthorization_pending_approval() {
        use crate::mail::oauth::start_pkce_oauth_login;
        use tauri_plugin_opener::OpenerExt;

        let db = crate::db::Database::open_in_memory().unwrap();
        let app = tauri::AppHandle::new(PathBuf::new());
        let (sent, opened) = std::sync::mpsc::channel();
        // Stop at the browser boundary. No browser, token exchange or credential store.
        app.opener().set_handler(Some(Arc::new(move |url| {
            let url = url::Url::parse(url).unwrap();
            let client = url.query_pairs().find(|(k, _)| k == "client_id").unwrap().1.into_owned();
            sent.send((url.host_str().unwrap().to_owned(), client)).unwrap();
            Err(std::io::Error::other("fixture stopped before browser launch"))
        })));
        let result = start_pkce_oauth_login(&app, &db, ProviderKind::Gmail, None, None, "").await;
        assert_eq!(result.unwrap_err(), "当前版本未启用 Google 登录。");
        assert!(opened.try_recv().is_err());
        assert!(db.list_accounts().unwrap().is_empty());

        let account = Account {
            id: "saved-gmail".into(),
            email: "saved@example.test".into(),
            display_name: "Saved".into(),
            provider: ProviderKind::Gmail,
            auth_method: AuthMethod::Oauth,
            color: "#0090FF".into(),
            signature: String::new(),
            server_config: ServerConfig { oauth_client_id: Some("saved-client".into()), ..Default::default() },
            capabilities: crate::providers::presets::capabilities_for(&ProviderKind::Gmail),
            needs_reauth: true,
            last_synced_at: None,
            unread_count: 0,
            created_at: 0,
        };
        db.insert_account(&account).unwrap();
        let result = start_pkce_oauth_login(&app, &db, ProviderKind::Gmail, None, Some(account.id.clone()), "").await;
        assert!(result.unwrap_err().contains("fixture stopped before browser launch"));
        assert_eq!(opened.try_recv().unwrap(), ("accounts.google.com".to_owned(), "saved-client".to_owned()));
        assert!(db.get_account(&account.id).unwrap().unwrap().needs_reauth);
    }

    /// OAuth sign-in as the desktop runs it, without a network: the sign-in page goes to the
    /// URL opener (here the test instead of the default browser), and the loopback callback
    /// is answered as a browser would after the user declined.
    #[test]
    fn oauth_sign_in_opens_the_page_and_reads_the_loopback_callback() {
        let dir = std::env::temp_dir().join(format!("waftmail-core-oauth-{}", uuid::Uuid::new_v4()));
        let core = Core::open(&dir).unwrap();
        assert!(futures::executor::block_on(core.start_oauth_account(ProviderKind::Outlook, None, None, "")).is_err());
        // Only what OAuth needs: no outbox, no background sync in this shared test process.
        core.start_mail(MailOptions { background_sync: false, deliver_outbox: false, ..Default::default() }).unwrap();
        let account = Account {
            id: "acc-oauth-fixture".into(),
            email: "owner@example.test".into(),
            display_name: "Owner".into(),
            provider: ProviderKind::Outlook,
            auth_method: AuthMethod::Oauth,
            color: "#0090FF".into(),
            signature: String::new(),
            server_config: ServerConfig { oauth_client_id: Some("fixture-client".into()), ..Default::default() },
            capabilities: crate::providers::presets::capabilities_for(&ProviderKind::Outlook),
            needs_reauth: true,
            last_synced_at: None,
            unread_count: 0,
            created_at: 0,
        };
        core.database().insert_account(&account).unwrap();
        let (pages, opened) = std::sync::mpsc::channel::<String>();
        core.set_url_opener(Some(Arc::new(move |url: &str| {
            pages.send(url.to_owned()).unwrap();
            Ok(())
        })));

        let answer = |provider: ProviderKind, path: String| {
            let page = opened.recv_timeout(std::time::Duration::from_secs(10)).expect("sign-in page opened");
            let page = url::Url::parse(&page).unwrap();
            let query: std::collections::HashMap<_, _> = page.query_pairs().into_owned().collect();
            if provider == ProviderKind::Gmail {
                assert_eq!(page.host_str(), Some("accounts.google.com"));
                assert_eq!(page.path(), "/o/oauth2/v2/auth");
                assert!(!query["client_id"].is_empty());
                assert_eq!(query["access_type"], "offline");
                assert!(query["scope"].contains("https://www.googleapis.com/auth/gmail.modify"));
                assert!(!query.contains_key("login_hint"));
            } else {
                assert_eq!(page.host_str(), Some("login.microsoftonline.com"));
                assert_eq!(query["client_id"], "fixture-client");
                assert_eq!(query["login_hint"], "owner@example.test");
            }
            assert_eq!(query["code_challenge_method"], "S256");
            assert!(!query["code_challenge"].is_empty());
            let callback = url::Url::parse(&query["redirect_uri"]).unwrap();
            assert_eq!(callback.host_str(), Some("127.0.0.1"));
            let state = query["state"].clone();
            let mut browser = std::net::TcpStream::connect(("127.0.0.1", callback.port().unwrap())).unwrap();
            let request = format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", path.replace("{state}", &state));
            browser.write_all(request.as_bytes()).unwrap();
            let mut reply = String::new();
            let _ = browser.read_to_string(&mut reply);
            reply
        };

        // The user declined in the browser.
        let signing_in = core.start_oauth_account(ProviderKind::Outlook, None, Some(account.id.clone()), "");
        let reply = answer(ProviderKind::Outlook, "/oauth/callback?error=access_denied&state={state}".into());
        assert!(reply.starts_with("HTTP/1.1 400"), "{reply}");
        let error = futures::executor::block_on(signing_in).unwrap_err();
        assert!(error.message().contains("授权未完成"), "{error}");

        // A callback that does not carry this sign-in's state is refused.
        let signing_in = core.start_oauth_account(ProviderKind::Outlook, None, Some(account.id.clone()), "");
        answer(ProviderKind::Outlook, "/oauth/callback?code=stolen&state=someone-else".into());
        let error = futures::executor::block_on(signing_in).unwrap_err();
        assert!(error.message().contains("state"), "{error}");

        let gmail = Core::provider_presets().into_iter().find(|p| p.id == ProviderKind::Gmail).unwrap();
        assert_eq!(gmail.auth_method, AuthMethod::Password);
        assert_eq!(gmail.oauth_configured, crate::GMAIL_OAUTH_APPROVED
            && option_env!("WAFT_GMAIL_CLIENT_ID").is_some_and(|id| !id.trim().is_empty()));
        let signing_in = core.start_oauth_account(ProviderKind::Gmail, None, None, "");
        if gmail.oauth_configured {
            let reply = answer(ProviderKind::Gmail, "/oauth/callback?error=access_denied&state={state}".into());
            assert!(reply.starts_with("HTTP/1.1 400"), "{reply}");
            let error = futures::executor::block_on(signing_in).unwrap_err();
            assert!(error.message().contains("授权未完成"), "{error}");
        } else {
            let error = futures::executor::block_on(signing_in).unwrap_err();
            assert!(error.message().contains("Google"), "{error}");
            assert!(opened.try_recv().is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
