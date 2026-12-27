//! WebDAV account sync (设置 › 账号 › WebDAV 同步) and the encrypted backup of mail passwords
//! (加密同步邮箱登录凭据), as the desktop's `WebDavSettings.tsx` and
//! `WebDavCredentialSettings.tsx` use them.
//!
//! Every method runs the desktop app's command of the same name, compiled from
//! `src-tauri/src/account_sync/` in place (see `shim/account_sync.rs`): the encrypted files on
//! WebDAV (`waftmail-accounts.v1.enc`, `waftmail-credentials.v1.enc`), the conditional writes and
//! the write probe, 坚果云's create-by-MOVE, the trusted NAS certificate, macOS's local network
//! prompt, the merge plan and its conflicts, the review lifetimes and every message are the
//! desktop's, so both apps read and write each other's files. What a command returns reaches
//! the native client as the window receives it, through its JSON (the types below are
//! `src/types/mail.ts`'s).
//!
//! The WebDAV password and the sync key (32 bytes derived from the 同步密码), and the recovery
//! key of the credential backup, go to the credential store the process uses: in memory, or
//! the system keychain under `app.waftmail.native-dev` (see [`crate::CredentialStore`]); never
//! the desktop's entries.
//!
//! [`Core::start_mail`] starts account sync with the mail code, as the desktop does at launch:
//! with `background_sync`, the desktop's loop runs too (12 s after the start, then every five
//! minutes, never while a preview waits for the person, and never asking macOS for local
//! network access). [`Core::start_account_sync`] starts it on its own. Until one of them ran,
//! the methods that reach WebDAV or the credential store return an error.
//!
//! The commands tell the interface what changed with events ([`crate::MailEvent::Other`]):
//! [`ACCOUNT_SYNC_CHANGED`] (`true` when accounts or their settings changed: read them again),
//! [`MAIL_CREDENTIAL_SYNC_CHANGED`] and, on macOS and iOS, [`LOCAL_NETWORK_WAITING`].

use std::collections::BTreeMap;
use std::future::Future;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tauri::Manager;

use crate::account_sync::native as sync;
use crate::account_sync::vault::native as vault;
use crate::api::{Core, Error, Result};
use crate::commands::AppState;
use ::keyring::CredentialStore;

/// `waftmail://account-sync-changed`: the WebDAV status changed; with `true`, the accounts or
/// their 别名/分组 changed too (App.tsx reads them again).
pub const ACCOUNT_SYNC_CHANGED: &str = sync::ACCOUNT_SYNC_EVENT;
/// `waftmail://mail-credential-sync-changed`: the credential backup's status changed.
pub const MAIL_CREDENTIAL_SYNC_CHANGED: &str = vault::MAIL_CREDENTIAL_SYNC_EVENT;
/// `waftmail://local-network-waiting`: `true` while macOS's local network prompt waits for the
/// person (a connection started from settings to a device at home), then `false`.
pub const LOCAL_NETWORK_WAITING: &str = crate::local_network::LOCAL_NETWORK_WAITING_EVENT;
/// What 打开隐私与安全性 opens (`open_local_network_settings`): Privacy & Security, where the
/// Local Network list is. macOS only.
pub const LOCAL_NETWORK_SETTINGS_URL: &str = crate::local_network::PRIVACY_SETTINGS;

/// The setup form (`WebDavSetup`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct WebDavSetup {
    /// The HTTPS folder (`WebDAV 文件夹地址`).
    pub url: String,
    pub username: String,
    /// The WebDAV (app) password.
    pub password: String,
    /// 同步密码: at least 12 characters, not the WebDAV password.
    pub passphrase: String,
    /// The SHA-256 of a self-made certificate the person trusted for a device at home.
    pub certificate: Option<String>,
}

impl std::fmt::Debug for WebDavSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebDavSetup")
            .field("url", &self.url)
            .field("username", &self.username)
            .field("certificate", &self.certificate)
            .finish_non_exhaustive()
    }
}

/// `WebDavStatus`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavStatus {
    /// The folder, once connected.
    pub url: Option<String>,
    /// The mailboxes in the synced configuration.
    pub account_count: usize,
    /// Milliseconds since the epoch.
    pub last_synced_at: Option<i64>,
    /// The last automatic or manual sync's problem, in the desktop's words.
    pub issue: Option<String>,
}

/// `WebDavCertificate`: a device's self-made certificate, shown before the person trusts it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavCertificate {
    pub host: String,
    /// SHA-256, lowercase hexadecimal.
    pub fingerprint: String,
    pub name: Option<String>,
    /// Milliseconds since the epoch.
    pub expires: Option<i64>,
}

/// 保留本机 or 保留网盘 for a conflict (`WebDavChoice`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WebDavChoice {
    Local,
    Cloud,
}

/// What a preview item does (`WebDavPreview["items"][number]["action"]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebDavAction {
    /// 上传配置
    Upload,
    /// 添加 · 待登录
    Import,
    /// 更新资料
    Update,
    /// 停止共享
    StopSharing,
    /// 选择保留的版本
    Conflict,
}

/// One side of a conflict (`WebDavVersion`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavVersion {
    pub display_name: String,
    pub alias: String,
    pub group: String,
    pub color: String,
    pub signature: String,
    /// `host:port` of the incoming server, for password mailboxes.
    pub incoming: Option<String>,
    pub outgoing: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavPreviewItem {
    /// The mailbox's identity across devices (`provider/method/address`).
    pub id: String,
    pub email: String,
    pub action: WebDavAction,
    /// 保留本机收发服务器
    pub keep_local_server: bool,
    /// The two versions, for a conflict.
    pub local: Option<WebDavVersion>,
    pub cloud: Option<WebDavVersion>,
}

/// `WebDavPreview`: what 开始同步 / 应用同步 would do. It stays valid for ten minutes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavPreview {
    pub token: String,
    pub items: Vec<WebDavPreviewItem>,
}

/// A credential backup step left unfinished (`WebDavCredentialStatus["operation"]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebDavCredentialOperation {
    /// 备份结果待确认
    Backup,
    /// 撤回备份待完成
    Withdraw,
}

/// `WebDavCredentialStatus`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavCredentialStatus {
    pub enabled: bool,
    pub selected_ids: Vec<String>,
    pub issue: Option<String>,
    pub operation: Option<WebDavCredentialOperation>,
}

/// `WebDavCredentialBackup`: without a token, the backup on WebDAV needs its recovery key.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavCredentialBackup {
    pub token: Option<String>,
    /// The new backup's recovery key (`wv1-…`), shown once.
    pub recovery_key: Option<String>,
    pub replaces_other_device: bool,
}

impl std::fmt::Debug for WebDavCredentialBackup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebDavCredentialBackup")
            .field("token", &self.token)
            .field("recovery_key", &self.recovery_key.as_ref().map(|_| "…"))
            .field("replaces_other_device", &self.replaces_other_device)
            .finish()
    }
}

/// What restoring a mailbox's login did or would do (`WebDavCredentialRow["outcome"]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebDavCredentialOutcome {
    /// 可恢复
    Ready,
    /// 已登录
    Restored,
    /// 保留本机凭据
    AlreadyConnected,
    /// 请先同步账号配置
    MissingAccount,
    /// 服务器不同 · 请手动登录
    ServerChanged,
    /// 验证失败 · 待登录
    LoginFailed,
    /// 暂未恢复，请重试
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavCredentialRow {
    pub id: String,
    pub email: String,
    pub outcome: WebDavCredentialOutcome,
}

/// `WebDavCredentialRestore`: the backup's mailboxes; a token when any can be restored.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavCredentialRestore {
    pub token: Option<String>,
    pub updated_at: i64,
    pub rows: Vec<WebDavCredentialRow>,
}

/// Marks a `Core` whose account sync was started.
struct AccountSyncRunning;

/// What a command answered, as the window receives it (its JSON).
fn as_window_sees<T: Serialize, U: DeserializeOwned>(value: T) -> std::result::Result<U, String> {
    serde_json::to_value(value).and_then(serde_json::from_value).map_err(|e| e.to_string())
}

/// Runs `task` on the shared runtime; the work runs to its end even if the future is dropped,
/// as a desktop command does once the window has invoked it.
fn on_runtime<T: Send + 'static>(
    task: impl Future<Output = std::result::Result<T, String>> + Send + 'static,
) -> impl Future<Output = Result<T>> + Send + 'static {
    let task = tauri::async_runtime::spawn(task);
    async move { task.await.map_err(|e| Error::from(e.to_string()))?.map_err(Error::from) }
}

/// [`on_runtime`] once account sync runs.
fn when_started<T: Send + 'static, F>(started: Result<()>, task: impl FnOnce() -> F) -> impl Future<Output = Result<T>> + Send + 'static
where
    F: Future<Output = std::result::Result<T, String>> + Send + 'static,
{
    let running = started.map(|()| on_runtime(task()));
    async move { running?.await }
}

/// What the desktop's `run()` sets up for account sync: the state its commands share, the
/// window's link for the local network prompt and, with `background`, the automatic sync.
/// Called once per data directory, by [`Core::start_mail`] or [`Core::start_account_sync`].
pub(crate) fn start(app: &tauri::AppHandle, db: &crate::db::Database, background: bool) {
    if !app.manage(AccountSyncRunning) {
        return;
    }
    app.manage(sync::WebDavSync::default());
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    crate::local_network::setup(app);
    if background {
        tauri::async_runtime::spawn(sync::background(app.clone(), db.clone()));
    }
}

impl Core {
    /// Starts WebDAV account sync for this data directory without the mail code: credentials
    /// are kept where `credentials` says (the store can be chosen once per process, see
    /// [`Core::start_mail`], which starts account sync itself), and with `background` the
    /// desktop's automatic sync runs. Calling it again does nothing.
    pub fn start_account_sync(&self, credentials: CredentialStore, background: bool) -> Result<()> {
        ::keyring::configure(credentials)?;
        // The pinned NAS connections build their TLS settings with ring, as the desktop does.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        start(self.host(), self.database(), background);
        Ok(())
    }

    /// Whether account sync was started ([`Core::start_mail`] or [`Core::start_account_sync`]).
    pub fn account_sync_started(&self) -> bool {
        self.host().try_state::<AccountSyncRunning>().is_some()
    }

    fn account_sync_ready(&self) -> Result<()> {
        if self.account_sync_started() {
            Ok(())
        } else {
            Err(Error::from("WebDAV 同步尚未启动（Core::start_mail）"))
        }
    }

    /// `webdav_status`: the connection, its last sync and its problem. Before account sync is
    /// started: not connected, or connected as stored, without a problem.
    pub fn webdav_status(&self) -> Result<WebDavStatus> {
        let app = self.host();
        // The commands' shared state (`app.manage(WebDavSync)` at launch); without it yet,
        // there is no live problem to report.
        app.manage(sync::WebDavSync::default());
        let status = sync::webdav_status(app.state::<AppState>(), app.state::<sync::WebDavSync>())?;
        Ok(as_window_sees(status)?)
    }

    /// `preview_webdav_sync`: checks the form, the folder, the conditional writes and the
    /// file on WebDAV (decrypting it with a key derived from the 同步密码), and returns what
    /// connecting would do. Nothing is written yet; see [`Core::confirm_webdav_sync`].
    ///
    /// A device at home with a self-made certificate answers `这台设备使用自己签发的证书，
    /// 需要确认后才能连接`: show [`Core::inspect_webdav_certificate`], and on 信任并连接 try
    /// again with its fingerprint in `setup.certificate`.
    pub fn preview_webdav_sync(&self, setup: WebDavSetup) -> impl Future<Output = Result<WebDavPreview>> + Send + 'static {
        let app = self.host().clone();
        when_started(self.account_sync_ready(), move || async move {
            let request = sync::setup_request(setup.url, setup.username, setup.password, setup.passphrase, setup.certificate);
            let preview =
                sync::preview_webdav_sync(app.clone(), app.state::<AppState>(), app.state::<sync::WebDavSync>(), request).await?;
            as_window_sees(preview)
        })
    }

    /// `confirm_webdav_sync`: applies the preview `token` with the conflicts decided in
    /// `choices` (by item id): uploads, imports (new mailboxes wait for their sign-in) and
    /// updates. On the first confirmation the connection is saved. Announces
    /// [`ACCOUNT_SYNC_CHANGED`].
    pub fn confirm_webdav_sync(
        &self,
        token: &str,
        choices: BTreeMap<String, WebDavChoice>,
    ) -> impl Future<Output = Result<()>> + Send + 'static {
        let app = self.host().clone();
        let token = token.to_owned();
        when_started(self.account_sync_ready(), move || async move {
            let choices: sync::Choices =
                choices.into_iter().map(|(id, choice)| (id, sync::choice(choice == WebDavChoice::Local))).collect();
            sync::confirm_webdav_sync(app.clone(), app.state::<AppState>(), app.state::<sync::WebDavSync>(), token, choices).await
        })
    }

    /// `cancel_webdav_preview`: forgets the preview `token`.
    pub fn cancel_webdav_preview(&self, token: &str) {
        if let Some(state) = self.host().try_state::<sync::WebDavSync>() {
            sync::cancel_webdav_preview(state, token.to_owned());
        }
    }

    /// `inspect_webdav_certificate`: the certificate a device at home presents (only the TLS
    /// handshake reaches it).
    pub fn inspect_webdav_certificate(&self, url: &str) -> impl Future<Output = Result<WebDavCertificate>> + Send + 'static {
        let url = url.to_owned();
        when_started(self.account_sync_ready(), move || async move {
            let info = sync::inspect_webdav_certificate(url).await?;
            as_window_sees(info)
        })
    }

    /// `sync_webdav_accounts` (立即同步): syncs now; a conflict comes back as a preview to
    /// decide (see [`Core::confirm_webdav_sync`]). Then refreshes the credential backup.
    pub fn sync_webdav_accounts(&self) -> impl Future<Output = Result<Option<WebDavPreview>>> + Send + 'static {
        let app = self.host().clone();
        when_started(self.account_sync_ready(), move || async move {
            let preview = sync::sync_webdav_accounts(app.clone(), app.state::<AppState>(), app.state::<sync::WebDavSync>()).await?;
            preview.map(as_window_sees).transpose()
        })
    }

    /// `disconnect_webdav`: stops syncing and forgets the connection and its credentials
    /// (withdrawing this computer's credential backup keys); the mailboxes on this computer and
    /// the files on WebDAV stay.
    pub fn disconnect_webdav(&self) -> impl Future<Output = Result<()>> + Send + 'static {
        let app = self.host().clone();
        when_started(self.account_sync_ready(), move || async move {
            sync::disconnect_webdav(app.clone(), app.state::<AppState>(), app.state::<sync::WebDavSync>()).await
        })
    }

    /// `webdav_credentials_status`.
    pub fn webdav_credentials_status(&self) -> Result<WebDavCredentialStatus> {
        self.account_sync_ready()?;
        let app = self.host();
        let status = vault::webdav_credentials_status(app.state::<AppState>(), app.state::<sync::WebDavSync>())?;
        Ok(as_window_sees(status)?)
    }

    /// `prepare_webdav_credentials`: the backup of `account_ids`' passwords, to confirm; a new
    /// backup comes with its recovery key. Without a token, the backup on WebDAV belongs to
    /// another computer and needs its recovery key (`recovery_key`).
    pub fn prepare_webdav_credentials(
        &self,
        account_ids: Vec<String>,
        recovery_key: Option<String>,
    ) -> impl Future<Output = Result<WebDavCredentialBackup>> + Send + 'static {
        let app = self.host().clone();
        when_started(self.account_sync_ready(), move || async move {
            let preview = vault::prepare_webdav_credentials(
                app.clone(),
                app.state::<AppState>(),
                app.state::<sync::WebDavSync>(),
                account_ids,
                recovery_key,
            )
            .await?;
            as_window_sees(preview)
        })
    }

    /// `confirm_webdav_credentials` (同步所选凭据).
    pub fn confirm_webdav_credentials(&self, token: &str) -> impl Future<Output = Result<()>> + Send + 'static {
        let app = self.host().clone();
        let token = token.to_owned();
        when_started(self.account_sync_ready(), move || async move {
            vault::confirm_webdav_credentials(app.clone(), app.state::<AppState>(), app.state::<sync::WebDavSync>(), token).await
        })
    }

    /// `retry_webdav_credentials` (重试备份): `false` when the recovery key is needed.
    pub fn retry_webdav_credentials(&self, recovery_key: Option<String>) -> impl Future<Output = Result<bool>> + Send + 'static {
        let app = self.host().clone();
        when_started(self.account_sync_ready(), move || async move {
            vault::retry_webdav_credentials(app.clone(), app.state::<AppState>(), app.state::<sync::WebDavSync>(), recovery_key)
                .await
        })
    }

    /// `preview_webdav_credential_restore`: what 恢复邮箱登录 with this recovery key would do.
    pub fn preview_webdav_credential_restore(
        &self,
        recovery_key: String,
    ) -> impl Future<Output = Result<WebDavCredentialRestore>> + Send + 'static {
        let app = self.host().clone();
        when_started(self.account_sync_ready(), move || async move {
            let preview = vault::preview_webdav_credential_restore(
                app.clone(),
                app.state::<AppState>(),
                app.state::<sync::WebDavSync>(),
                recovery_key,
            )
            .await?;
            as_window_sees(preview)
        })
    }

    /// `confirm_webdav_credential_restore`: signs in to each mailbox with its backed-up
    /// password, keeps those that work, and syncs them.
    pub fn confirm_webdav_credential_restore(
        &self,
        token: &str,
    ) -> impl Future<Output = Result<Vec<WebDavCredentialRow>>> + Send + 'static {
        let app = self.host().clone();
        let token = token.to_owned();
        when_started(self.account_sync_ready(), move || async move {
            let rows = vault::confirm_webdav_credential_restore(
                app.clone(),
                app.state::<AppState>(),
                app.state::<sync::WebDavSync>(),
                token,
            )
            .await?;
            as_window_sees(rows)
        })
    }

    /// `cancel_webdav_credential_preview`.
    pub fn cancel_webdav_credential_preview(&self, token: &str) {
        if let Some(state) = self.host().try_state::<sync::WebDavSync>() {
            vault::cancel_webdav_credential_preview(state, token.to_owned());
        }
    }

    /// `disable_webdav_credentials` (关闭凭据同步 / 撤回备份): `false` when the recovery key
    /// is needed.
    pub fn disable_webdav_credentials(&self, recovery_key: Option<String>) -> impl Future<Output = Result<bool>> + Send + 'static {
        let app = self.host().clone();
        when_started(self.account_sync_ready(), move || async move {
            vault::disable_webdav_credentials(app.clone(), app.state::<AppState>(), app.state::<sync::WebDavSync>(), recovery_key)
                .await
        })
    }
}
