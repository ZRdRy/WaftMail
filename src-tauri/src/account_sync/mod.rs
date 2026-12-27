mod crypto;
mod dav;
mod plan;
mod trust;
#[cfg(test)]
mod tests;
pub(crate) mod vault;

use std::{
    collections::BTreeMap,
    sync::Mutex as SyncMutex,
    time::{Duration, Instant},
};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;
use uuid::Uuid;
use zeroize::Zeroizing;

use self::{
    crypto::{Key, Salt},
    dav::{Dav, RemoteFile},
    plan::{Choices, Plan},
};
use crate::{
    commands::AppState,
    credentials::{delete_webdav_secret, load_webdav_secret, save_webdav_secret},
    db::Database,
    models::{Account, AccountOrganization, AuthMethod, ProviderKind, ServerConfig},
    providers::presets::capabilities_for,
};

const INVALID_DATA: &str = "WebDAV 同步文件格式无效";
const IMPORT_REVIEW: &str = "WebDAV 有待确认的账号配置冲突";
pub(crate) const LOCAL_CHANGED: &str = "本机邮箱配置已更改，请重新预览";
const NO_CONNECTION: &str = "尚未连接 WebDAV";
const EXPIRED: &str = "WebDAV 预览已过期，请重新预览";
const REVIEW_LIFETIME: Duration = Duration::from_secs(600);
const INTERVAL: Duration = Duration::from_secs(300);
const EVENT: &str = "waftmail://account-sync-changed";

pub(crate) type Profiles = BTreeMap<String, Profile>;
pub(crate) type Local = BTreeMap<String, LocalAccount>;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LocalAccount {
    pub id: String,
    pub profile: Profile,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Profile {
    pub email: String,
    provider: ProviderKind,
    auth_method: AuthMethod,
    pub display_name: String,
    pub color: String,
    pub signature: String,
    pub organization: AccountOrganization,
    server: Option<ServerConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gmail_client_id: Option<String>,
}

fn is_google_client_id(id: &str) -> bool {
    id.len() <= 255
        && id
            .strip_suffix(".apps.googleusercontent.com")
            .is_some_and(|prefix| {
                !prefix.is_empty()
                    && prefix
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
}

impl Profile {
    pub(crate) fn from_account(
        account: &Account,
        organization: AccountOrganization,
    ) -> Option<Self> {
        if account.provider == ProviderKind::Demo || account.auth_method == AuthMethod::Demo {
            return None;
        }
        let server = (account.auth_method == AuthMethod::Password).then(|| ServerConfig {
            oauth_client_id: None,
            ..account.server_config.clone()
        });
        // Older installations can reauthorize an existing Gmail account with its public
        // registration ID even when the current build has no default Google registration.
        let gmail_client_id = account
            .server_config
            .oauth_client_id
            .as_deref()
            .filter(|id| {
                account.provider == ProviderKind::Gmail
                    && account.auth_method == AuthMethod::Oauth
                    && is_google_client_id(id)
            })
            .map(str::to_owned);
        Some(Self {
            email: account.email.clone(),
            provider: account.provider.clone(),
            auth_method: account.auth_method.clone(),
            display_name: account.display_name.clone(),
            color: account.color.clone(),
            signature: account.signature.clone(),
            organization,
            server,
            gmail_client_id,
        })
    }

    pub(crate) fn identity(&self) -> String {
        let method = if self.server.as_ref().is_some_and(|s| s.pop3.is_some()) {
            "pop3"
        } else {
            self.auth_method.as_str()
        };
        format!(
            "{}/{method}/{}",
            self.provider.as_str(),
            self.email.to_ascii_lowercase()
        )
    }

    pub(crate) fn on_device(&self, existing: Option<&LocalAccount>) -> Self {
        let mut result = self.clone();
        if let Some(existing) = existing {
            result.email = existing.profile.email.clone();
            result.server = existing.profile.server.clone();
            result.gmail_client_id = existing.profile.gmail_client_id.clone();
        }
        result
    }

    pub(crate) fn disconnected_account(&self) -> Account {
        Account {
            id: format!("acc-{}", Uuid::new_v4()),
            email: self.email.clone(),
            display_name: self.display_name.clone(),
            provider: self.provider.clone(),
            auth_method: self.auth_method.clone(),
            color: self.color.clone(),
            signature: self.signature.clone(),
            server_config: self.server.clone().unwrap_or_else(|| ServerConfig {
                oauth_client_id: self.gmail_client_id.clone(),
                ..Default::default()
            }),
            capabilities: capabilities_for(&self.provider),
            needs_reauth: true,
            last_synced_at: None,
            unread_count: 0,
            created_at: Utc::now().timestamp_millis(),
        }
    }

    fn validate(&self) -> bool {
        fn valid_host(host: &str) -> bool {
            !host.is_empty() && host.len() <= 255 && url::Host::parse(host).is_ok()
        }
        self.email.len() <= 320
            && self
                .email
                .rsplit_once('@')
                .is_some_and(|(user, host)| !user.is_empty() && valid_host(host))
            && !self
                .email
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
            && self.provider != ProviderKind::Demo
            && self.gmail_client_id.as_deref().is_none_or(|id| {
                self.provider == ProviderKind::Gmail
                    && self.auth_method == AuthMethod::Oauth
                    && is_google_client_id(id)
            })
            && match (&self.auth_method, &self.server) {
                (AuthMethod::Oauth, None) => {
                    matches!(self.provider, ProviderKind::Gmail | ProviderKind::Outlook)
                }
                (AuthMethod::Password, Some(server)) => {
                    server.oauth_client_id.is_none()
                        && server.valid_outgoing_server()
                        && match &server.pop3 {
                            Some(pop3) => valid_host(&pop3.host) && pop3.port != 0,
                            None => valid_host(&server.imap_host) && server.imap_port != 0,
                        }
                }
                _ => false,
            }
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub revision: u64,
    pub profiles: Profiles,
}

impl Snapshot {
    fn validate(&self) -> Result<(), String> {
        if self.revision == 0
            || self.profiles.len() > 250
            || self
                .profiles
                .iter()
                .any(|(id, profile)| *id != profile.identity() || !profile.validate())
        {
            return Err(INVALID_DATA.into());
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Connection {
    url: String,
    username: String,
    vault_id: String,
    #[serde(default)]
    verified_writes: bool,
    /// Fingerprint of the self-made certificate the person trusted for a device on their network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    certificate: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Stored {
    connection: Connection,
    salt: Salt,
    pub remote: Snapshot,
    pub local: Profiles,
    last_synced_at: i64,
}

#[derive(Deserialize)]
pub(crate) struct SetupRequest {
    url: String,
    username: String,
    password: String,
    passphrase: String,
    /// Set once the person trusted the certificate of a device on their own network.
    #[serde(default)]
    certificate: Option<String>,
}

struct Secret {
    password: Zeroizing<String>,
    key: Key,
}

impl Secret {
    fn load(connection: &Connection) -> Result<Self, String> {
        let bytes = load_webdav_secret(&connection.vault_id)?;
        let (key, password) = bytes
            .split_at_checked(32)
            .ok_or("WebDAV 本机凭据已损坏，请重新连接")?;
        Ok(Self {
            key: Zeroizing::new(key.try_into().map_err(|_| INVALID_DATA)?),
            password: Zeroizing::new(
                std::str::from_utf8(password)
                    .map_err(|_| "WebDAV 本机凭据已损坏，请重新连接")?
                    .into(),
            ),
        })
    }

    fn save(&self, connection: &Connection) -> Result<(), String> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(self.key.len() + self.password.len()));
        bytes.extend_from_slice(&*self.key);
        bytes.extend_from_slice(self.password.as_bytes());
        save_webdav_secret(&connection.vault_id, &bytes)
    }
}

struct Prepared {
    token: String,
    created: Instant,
    connection: Connection,
    secret: Secret,
    salt: Salt,
    remote: Option<RemoteFile>,
    snapshot: Snapshot,
    local: Local,
}

#[derive(Default)]
pub(crate) struct WebDavSync {
    gate: Mutex<()>,
    pending: SyncMutex<Option<Prepared>>,
    issue: SyncMutex<Option<String>>,
    last_etag: SyncMutex<Option<(String, String)>>,
    credentials: vault::Session,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    token: String,
    items: Vec<plan::Item>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    url: Option<String>,
    account_count: usize,
    last_synced_at: Option<i64>,
    issue: Option<String>,
}

impl WebDavSync {
    fn set_issue(&self, app: &AppHandle, issue: Option<String>) {
        let mut current = self.issue.lock().unwrap_or_else(|err| err.into_inner());
        if *current != issue {
            *current = issue;
            let _ = app.emit(EVENT, false);
        }
    }

    fn clear_preview(&self, token: Option<&str>) {
        let mut pending = self.pending.lock().unwrap_or_else(|err| err.into_inner());
        if token.is_none()
            || pending
                .as_ref()
                .is_some_and(|p| Some(p.token.as_str()) == token)
        {
            *pending = None;
        }
    }

    fn stage(&self, app: &AppHandle, prepared: Prepared, plan: Plan) -> Preview {
        let token = prepared.token.clone();
        *self.pending.lock().unwrap_or_else(|err| err.into_inner()) = Some(prepared);
        let expiration_token = token.clone();
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(REVIEW_LIFETIME).await;
            handle
                .state::<WebDavSync>()
                .clear_preview(Some(&expiration_token));
        });
        Preview {
            token,
            items: plan.items,
        }
    }

    fn take_preview(&self, token: &str) -> Result<Prepared, String> {
        let mut pending = self.pending.lock().unwrap_or_else(|err| err.into_inner());
        if pending
            .as_ref()
            .is_some_and(|p| p.token == token && p.created.elapsed() < REVIEW_LIFETIME)
        {
            pending.take().ok_or_else(|| EXPIRED.into())
        } else {
            Err(EXPIRED.into())
        }
    }
}

fn read_snapshot(
    file: Option<&RemoteFile>,
    secret: &Secret,
    salt: &Salt,
    previous: Option<&Stored>,
) -> Result<Snapshot, String> {
    let snapshot = match file {
        Some(file) => {
            if file.etag.is_none() {
                return Err("WebDAV 服务器未提供支持安全更新的 ETag".into());
            }
            crypto::open(&file.blob, &secret.key, salt)?
        }
        None if previous.is_some() => return Err("WebDAV 同步文件已丢失，请检查网盘".into()),
        None => Snapshot::default(),
    };
    if let Some(previous) = previous {
        if snapshot.revision < previous.remote.revision
            || snapshot.revision == previous.remote.revision && snapshot != previous.remote
        {
            return Err("WebDAV 同步文件版本倒退，请检查网盘".into());
        }
    }
    Ok(snapshot)
}

async fn apply(
    db: &Database,
    dav: &Dav,
    prepared: &Prepared,
    profiles: Profiles,
) -> Result<Option<bool>, String> {
    // A network request can overlap an edit or account removal. The transaction checks
    // again after the write. A stale device never overwrites its newer local edits.
    if db.account_sync_local()? != prepared.local {
        return Err(LOCAL_CHANGED.into());
    }
    let mut snapshot = prepared.snapshot.clone();
    if snapshot.revision == 0 || snapshot.profiles != profiles {
        snapshot.revision = snapshot.revision.checked_add(1).ok_or(INVALID_DATA)?;
        snapshot.profiles = profiles;
        snapshot.validate()?;
        let blob = crypto::seal(&snapshot, &prepared.secret.key, &prepared.salt)?;
        let initial = (snapshot.revision == 1).then(|| blob.clone());
        if !dav
            .write(
                &prepared.connection.username,
                &prepared.secret.password,
                prepared.remote.as_ref(),
                blob,
            )
            .await?
        {
            return Ok(None);
        }
        if let Some(initial) = initial {
            dav.verify_write(
                &prepared.connection.username,
                &prepared.secret.password,
                &initial,
            )
            .await?;
        }
    }
    let mut next = Stored {
        connection: prepared.connection.clone(),
        salt: prepared.salt,
        remote: snapshot,
        local: Profiles::new(),
        last_synced_at: Utc::now().timestamp_millis(),
    };
    db.apply_account_sync(&prepared.local, &mut next).map(Some)
}

async fn run_connected(
    app: &AppHandle,
    db: &Database,
    sync: &WebDavSync,
    review: bool,
) -> Result<Option<Preview>, String> {
    let previous = db.account_sync_state()?.ok_or(NO_CONNECTION)?;
    let mut connection = previous.connection.clone();
    let mut dav =
        Dav::new(dav::endpoint(&connection.url)?)?.pinned(connection.certificate.as_deref())?;
    if review {
        dav = dav.asking();
    }
    // Credential stores on some platforms use blocking system IPC.
    let config = connection.clone();
    let mut secret = tokio::task::spawn_blocking(move || Secret::load(&config))
        .await
        .map_err(|_| NO_CONNECTION)??;
    if !connection.verified_writes {
        dav.check_writes(&connection.username, &secret.password)
            .await?;
        connection.verified_writes = true;
    }
    for _ in 0..2 {
        let local = db.account_sync_local()?;
        let cached_etag = (!review).then(|| {
            sync.last_etag
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .as_ref()
                .filter(|(url, _)| url == &connection.url)
                .map(|(_, tag)| tag.clone())
        }).flatten();
        let (remote, snapshot) = match cached_etag {
            Some(ref tag) => match dav
                .read_if_changed(&connection.username, &secret.password, tag)
                .await?
            {
                dav::ConditionalRead::NotModified => {
                    let local_profiles: Profiles = local
                        .iter()
                        .map(|(k, v)| (k.clone(), v.profile.clone()))
                        .collect();
                    if local_profiles == previous.local {
                        (None, previous.remote.clone())
                    } else {
                        let remote = dav.read(&connection.username, &secret.password).await?;
                        if let Some(etag) = remote.as_ref().and_then(|f| f.etag.clone()) {
                            *sync.last_etag.lock().unwrap_or_else(|err| err.into_inner()) =
                                Some((connection.url.clone(), etag));
                        }
                        let snapshot = read_snapshot(remote.as_ref(), &secret, &previous.salt, Some(&previous))?;
                        (remote, snapshot)
                    }
                }
                dav::ConditionalRead::Fresh(remote) => {
                    if let Some(etag) = remote.as_ref().and_then(|f| f.etag.clone()) {
                        *sync.last_etag.lock().unwrap_or_else(|err| err.into_inner()) =
                            Some((connection.url.clone(), etag));
                    }
                    let snapshot = read_snapshot(remote.as_ref(), &secret, &previous.salt, Some(&previous))?;
                    (remote, snapshot)
                }
            },
            None => {
                let remote = dav.read(&connection.username, &secret.password).await?;
                if let Some(etag) = remote.as_ref().and_then(|f| f.etag.clone()) {
                    *sync.last_etag.lock().unwrap_or_else(|err| err.into_inner()) =
                        Some((connection.url.clone(), etag));
                }
                let snapshot = read_snapshot(remote.as_ref(), &secret, &previous.salt, Some(&previous))?;
                (remote, snapshot)
            }
        };
        let plan = plan::build(Some(&previous), &local, &snapshot.profiles, &Choices::new());
        let prepared = Prepared {
            token: Uuid::new_v4().to_string(),
            created: Instant::now(),
            connection: connection.clone(),
            secret,
            salt: previous.salt,
            remote,
            snapshot,
            local,
        };
        if plan.unresolved() {
            return if review {
                Ok(Some(sync.stage(app, prepared, plan)))
            } else {
                Err(IMPORT_REVIEW.into())
            };
        }
        if let Some(changed) = apply(db, &dav, &prepared, plan.profiles).await? {
            let _ = app.emit(EVENT, changed);
            return Ok(None);
        }
        *sync.last_etag.lock().unwrap_or_else(|err| err.into_inner()) = None;
        secret = prepared.secret;
    }
    Err(dav::REMOTE_CHANGED.into())
}

#[tauri::command(async)]
pub(crate) fn webdav_status(
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
) -> Result<Status, String> {
    let stored = state.db.account_sync_state()?;
    Ok(Status {
        url: stored.as_ref().map(|value| value.connection.url.clone()),
        account_count: stored
            .as_ref()
            .map_or(0, |value| value.remote.profiles.len()),
        last_synced_at: stored.map(|value| value.last_synced_at),
        issue: sync
            .issue
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone(),
    })
}

#[tauri::command]
pub(crate) async fn preview_webdav_sync(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
    request: SetupRequest,
) -> Result<Preview, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _gate = sync.gate.lock().await;
    let password = Zeroizing::new(request.password);
    let passphrase = Zeroizing::new(request.passphrase);
    if state.db.account_sync_state()?.is_some() {
        return Err("请先断开当前 WebDAV 连接".into());
    }
    sync.clear_preview(None);
    if !(12..=1024).contains(&passphrase.len())
        || passphrase.trim().chars().count() < 12
        || *password == *passphrase
    {
        return Err("同步密码至少 12 个字符，并且须与 WebDAV 登录密码不同".into());
    }
    let collection = dav::endpoint(&request.url)?;
    let username = request.username.trim().to_owned();
    if username.is_empty()
        || username.len() > 256
        || username.contains(':')
        || username.chars().any(char::is_control)
        || password.is_empty()
        || password.len() > 1024
    {
        return Err("请输入有效的 WebDAV 用户名和应用密码".into());
    }
    if let Some(certificate) = request.certificate.as_deref() {
        if !trust::is_fingerprint(certificate) || !trust::home_device(&collection).await {
            return Err(trust::NOT_HOME.into());
        }
    }
    let connection = Connection {
        url: collection.to_string(),
        username,
        vault_id: Uuid::new_v4().to_string(),
        verified_writes: false,
        certificate: request.certificate.clone(),
    };
    let dav = Dav::new(collection)?
        .pinned(connection.certificate.as_deref())?
        .asking();
    dav.check_folder(&connection.username, &password).await?;
    let remote = dav.read(&connection.username, &password).await?;
    let salt = match remote.as_ref() {
        Some(file) => crypto::salt(&file.blob)?,
        None => crypto::random()?,
    };
    let key = tokio::task::spawn_blocking(move || crypto::derive(&passphrase, &salt))
        .await
        .map_err(|_| "无法生成 WebDAV 加密密钥")??;
    let secret = Secret { password, key };
    let snapshot = read_snapshot(remote.as_ref(), &secret, &salt, None)?;
    let local = state.db.account_sync_local()?;
    let plan = plan::build(None, &local, &snapshot.profiles, &Choices::new());
    let prepared = Prepared {
        token: Uuid::new_v4().to_string(),
        created: Instant::now(),
        connection,
        secret,
        salt,
        remote,
        snapshot,
        local,
    };
    Ok(sync.stage(&app, prepared, plan))
}

#[tauri::command]
pub(crate) async fn confirm_webdav_sync(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
    token: String,
    choices: Choices,
) -> Result<(), String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _gate = sync.gate.lock().await;
    let mut prepared = sync.take_preview(&token)?;
    let previous = state.db.account_sync_state()?;
    if previous
        .as_ref()
        .is_some_and(|state| state.connection.vault_id != prepared.connection.vault_id)
    {
        return Err(EXPIRED.into());
    }
    let dav = Dav::new(dav::endpoint(&prepared.connection.url)?)?
        .pinned(prepared.connection.certificate.as_deref())?
        .asking();
    let plan = plan::build(
        previous.as_ref(),
        &prepared.local,
        &prepared.snapshot.profiles,
        &choices,
    );
    if plan.unresolved() {
        return Err(IMPORT_REVIEW.into());
    }
    let is_setup = previous.is_none();
    if !prepared.connection.verified_writes {
        dav.check_writes(&prepared.connection.username, &prepared.secret.password)
            .await?;
        prepared.connection.verified_writes = true;
    }
    let latest = dav
        .read(&prepared.connection.username, &prepared.secret.password)
        .await?;
    if latest != prepared.remote {
        return Err(dav::REMOTE_CHANGED.into());
    }
    let result = if is_setup {
        let connection = prepared.connection.clone();
        let (prepared, saved) = tokio::task::spawn_blocking(move || {
            let saved = prepared.secret.save(&connection);
            (prepared, saved)
        })
        .await
        .map_err(|_| "无法访问系统凭据存储，请解锁后重试")?;
        saved?;
        let result = apply(&state.db, &dav, &prepared, plan.profiles).await;
        if !matches!(result, Ok(Some(_))) {
            let _ = tokio::task::spawn_blocking(move || {
                delete_webdav_secret(&prepared.connection.vault_id)
            })
            .await;
        }
        result
    } else {
        apply(&state.db, &dav, &prepared, plan.profiles).await
    };
    let changed = result?.ok_or(dav::REMOTE_CHANGED)?;
    sync.set_issue(&app, None);
    let _ = app.emit(EVENT, changed);
    Ok(())
}

/// Shows the certificate of a device on the person's network before they decide to trust it.
#[tauri::command]
pub(crate) async fn inspect_webdav_certificate(url: String) -> Result<trust::CertificateInfo, String> {
    trust::inspect(&dav::endpoint(&url)?).await
}

#[tauri::command(async)]
pub(crate) fn cancel_webdav_preview(sync: State<'_, WebDavSync>, token: String) {
    sync.clear_preview(Some(&token));
}

#[tauri::command]
pub(crate) async fn sync_webdav_accounts(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
) -> Result<Option<Preview>, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _gate = sync.gate.lock().await;
    sync.clear_preview(None);
    let result = run_connected(&app, &state.db, &sync, true).await;
    let issue = match &result {
        Ok(Some(_)) => Some(IMPORT_REVIEW.into()),
        Ok(None) => None,
        Err(error) => Some(error.clone()),
    };
    sync.set_issue(&app, issue);
    if matches!(result, Ok(None)) {
        vault::refresh(&app, &state.db, &sync.credentials).await;
    }
    result
}

#[tauri::command]
pub(crate) async fn disconnect_webdav(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
) -> Result<(), String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _gate = sync.gate.lock().await;
    sync.clear_preview(None);
    sync.credentials.clear(None);
    if let Some(stored) = state.db.account_sync_state()? {
        vault::disconnect(&state.db, &stored.connection).await?;
        tokio::task::spawn_blocking(move || delete_webdav_secret(&stored.connection.vault_id))
            .await
            .map_err(|_| "无法访问系统凭据存储，请解锁后重试")??;
        state.db.clear_account_sync_state()?;
    }
    sync.set_issue(&app, None);
    sync.credentials.reset_issue(&app);
    let _ = app.emit(EVENT, false);
    Ok(())
}

pub(crate) async fn background(app: AppHandle, db: Database) {
    tokio::time::sleep(Duration::from_secs(12)).await;
    loop {
        crate::mail::sync::RESTING.until(false).await;
        let sync = app.state::<WebDavSync>();
        if let Ok(_gate) = sync.gate.try_lock() {
            let has_preview = sync
                .pending
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .is_some();
            if !has_preview && matches!(db.account_sync_state(), Ok(Some(_))) {
                if let Ok(_activity) = crate::desktop_update::begin_activity() {
                    let error = run_connected(&app, &db, &sync, false).await.err();
                    sync.set_issue(&app, error);
                    vault::refresh(&app, &db, &sync.credentials).await;
                }
            }
        }
        tokio::time::sleep(INTERVAL).await;
    }
}
