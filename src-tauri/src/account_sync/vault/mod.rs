mod backup;
mod format;
pub(crate) use backup::BackupOperation;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
    time::{Duration, Instant},
};

use chrono::Utc;
use futures::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    commands::{check_password_connection, store_account_password, AppState},
    net_proxy::Via,
    credentials::{
        account_has_secret, delete_webdav_secret, load_secret, load_webdav_secret, save_secret,
        save_webdav_secret,
    },
    db::Database,
    mail::sync::{account_lock, auth_lock},
    models::Account,
};

use self::{
    backup::{Phase, UNFINISHED},
    format::{Anchor, Binding, Entries, Entry, Password, Snapshot},
};
use super::{
    crypto::{self, Key},
    dav::{self, Dav, RemoteFile},
    Connection, Secret, WebDavSync, INVALID_DATA, LOCAL_CHANGED, NO_CONNECTION,
};

const NO_FILE: &str = "未找到邮箱凭据备份";
const CHANGED: &str = "网盘上的邮箱凭据已更新，请重新预览";
const EXPIRED: &str = "邮箱凭据预览已过期，请重新预览";
const STORAGE: &str = "无法访问系统凭据存储，请解锁后重试";
const WRONG_PUBLISHER: &str = "另一台设备正在更新此备份";
const MISSING_CREDENTIAL: &str = "所选邮箱需要先登录，再开启凭据同步";
const TTL: Duration = Duration::from_secs(180);
const RESTORE_TIMEOUT: Duration = Duration::from_secs(45);
const EVENT: &str = "waftmail://mail-credential-sync-changed";

#[derive(Serialize, Deserialize)]
pub(crate) struct Preferences {
    pub(crate) connection_id: String,
    selected: BTreeMap<String, [u8; 32]>,
    scope_id: Option<String>,
    anchor: Anchor,
}

impl Preferences {
    fn enabled(&self) -> bool {
        !self.selected.is_empty()
    }

    fn key_slot(&self) -> String {
        key_slot(&self.connection_id, &self.anchor.id)
    }

    fn can_refresh(&self, snapshot: &Snapshot) -> Result<(), String> {
        if snapshot.publisher.as_deref() != Some(&self.connection_id) {
            return Err(WRONG_PUBLISHER.into());
        }
        // A scope change may have reached WebDAV before its acknowledgement or before
        // SQLite could commit. Older preferences must never re-share a removed account.
        if self.scope_id.as_deref() != Some(&snapshot.scope_id) {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

fn key_slot(connection_id: &str, vault_id: &str) -> String {
    format!("{connection_id}:credentials:{vault_id}")
}

async fn native<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|_| STORAGE)?
}

async fn read_key(slot: String) -> Result<Key, String> {
    native(move || {
        let data = load_webdav_secret(&slot)?;
        Ok(Zeroizing::new(
            data.as_slice().try_into().map_err(|_| STORAGE)?,
        ))
    })
    .await
}

struct Service {
    connection: Connection,
    dav: Dav,
    password: Zeroizing<String>,
}

impl Service {
    async fn open(db: &Database) -> Result<Self, String> {
        let connection = db.account_sync_state()?.ok_or(NO_CONNECTION)?.connection;
        let dav = Dav::credentials(dav::endpoint(&connection.url)?)?
            .pinned(connection.certificate.as_deref())?;
        let cfg = connection.clone();
        let password = native(move || Ok(Secret::load(&cfg)?.password)).await?;
        Ok(Self {
            connection,
            dav,
            password,
        })
    }

    async fn read(&self) -> Result<Option<RemoteFile>, String> {
        self.dav
            .read(&self.connection.username, &self.password)
            .await
    }

    async fn write(
        &self,
        before: Option<&RemoteFile>,
        snapshot: &Snapshot,
        key: &Key,
    ) -> Result<Anchor, String> {
        let (bytes, anchor) = format::seal(snapshot, key)?;
        self.write_bytes(before, bytes).await?;
        Ok(anchor)
    }

    async fn write_bytes(&self, before: Option<&RemoteFile>, bytes: Vec<u8>) -> Result<(), String> {
        if !self.connection.verified_writes {
            self.dav
                .check_writes(&self.connection.username, &self.password)
                .await?;
        }
        if !self
            .dav
            .write(&self.connection.username, &self.password, before, bytes)
            .await?
        {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    async fn verify_write(&self, bytes: &[u8]) -> Result<(), String> {
        self.dav
            .verify_write(&self.connection.username, &self.password, bytes)
            .await
            .map(|_| ())
    }

    async fn write_verified(
        &self,
        before: Option<&RemoteFile>,
        snapshot: &Snapshot,
        key: &Key,
    ) -> Result<Anchor, String> {
        let (bytes, anchor) = format::seal(snapshot, key)?;
        self.write_bytes(before, bytes.clone()).await?;
        self.verify_write(&bytes).await?;
        Ok(anchor)
    }
}

#[derive(Default)]
pub(super) struct Session {
    pending: Mutex<Option<Pending>>,
    issue: Mutex<Option<String>>,
    restoring: tokio::sync::Mutex<()>,
}

struct Pending {
    token: String,
    created: Instant,
    connection_id: String,
    remote: Option<RemoteFile>,
    action: Action,
}

enum Action {
    Backup {
        selected: Vec<(String, Binding)>,
        key: Key,
        id: String,
        revision: u64,
    },
    Restore {
        targets: Vec<Target>,
        skipped: Vec<RestoreRow>,
        anchor: Anchor,
    },
}

impl Session {
    fn stage(
        &self,
        app: &AppHandle,
        connection_id: String,
        remote: Option<RemoteFile>,
        action: Action,
    ) -> String {
        let token = Uuid::new_v4().to_string();
        *self.pending.lock().unwrap_or_else(|err| err.into_inner()) = Some(Pending {
            token: token.clone(),
            created: Instant::now(),
            connection_id,
            remote,
            action,
        });
        let handle = app.clone();
        let cleanup = token.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(TTL).await;
            handle
                .state::<WebDavSync>()
                .credentials
                .clear(Some(&cleanup));
        });
        token
    }

    fn take(&self, token: &str) -> Result<Pending, String> {
        let mut pending = self.pending.lock().unwrap_or_else(|err| err.into_inner());
        if pending
            .as_ref()
            .is_some_and(|p| p.token == token && p.created.elapsed() < TTL)
        {
            pending.take().ok_or_else(|| EXPIRED.into())
        } else {
            Err(EXPIRED.into())
        }
    }

    pub(super) fn clear(&self, token: Option<&str>) {
        let mut pending = self.pending.lock().unwrap_or_else(|err| err.into_inner());
        if token.is_none()
            || pending
                .as_ref()
                .is_some_and(|p| Some(p.token.as_str()) == token)
        {
            *pending = None;
        }
    }

    fn set_issue(&self, app: &AppHandle, issue: Option<String>) {
        let mut current = self.issue.lock().unwrap_or_else(|err| err.into_inner());
        if *current != issue {
            *current = issue;
            let _ = app.emit(EVENT, ());
        }
    }

    pub(super) fn reset_issue(&self, app: &AppHandle) {
        self.set_issue(app, None);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    enabled: bool,
    selected_ids: Vec<String>,
    issue: Option<String>,
    operation: Option<Phase>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BackupPreview {
    token: Option<String>,
    recovery_key: Option<String>,
    replaces_other_device: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Outcome {
    Ready,
    Restored,
    AlreadyConnected,
    MissingAccount,
    ServerChanged,
    LoginFailed,
    Unavailable,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RestoreRow {
    id: String,
    email: String,
    outcome: Outcome,
}

struct Target {
    row: RestoreRow,
    account_id: String,
    entry: Entry,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RestorePreview {
    token: Option<String>,
    updated_at: i64,
    rows: Vec<RestoreRow>,
}

fn preferences(db: &Database, connection: &Connection) -> Result<Option<Preferences>, String> {
    Ok(db
        .mail_credential_sync()?
        .filter(|prefs| prefs.connection_id == connection.vault_id))
}

fn selection(db: &Database, ids: &[String]) -> Result<Vec<(String, Binding)>, String> {
    if ids.is_empty() || ids.len() > 250 {
        return Err("请选择要同步登录凭据的邮箱".into());
    }
    let mut identities = BTreeSet::new();
    let mut selected = Vec::with_capacity(ids.len());
    for id in ids {
        let account = db
            .get_account(id)?
            .filter(|account| !account.needs_reauth)
            .ok_or(MISSING_CREDENTIAL)?;
        let binding = Binding::from_account(&account).ok_or(MISSING_CREDENTIAL)?;
        if !identities.insert(binding.identity()) {
            return Err("有重复的邮箱账号，请先在设置中处理后再同步".into());
        }
        selected.push((id.clone(), binding));
    }
    Ok(selected)
}

fn read_password(id: &str) -> Result<Password, String> {
    let mut secret = load_secret(id).map_err(|_| MISSING_CREDENTIAL)?;
    let password = secret
        .password
        .take()
        .map(Password)
        .ok_or(MISSING_CREDENTIAL)?;
    if password.0.is_empty() || secret.access_token.is_some() || secret.refresh_token.is_some() {
        return Err(MISSING_CREDENTIAL.into());
    }
    Ok(password)
}

fn read_entry(id: &str, binding: Binding) -> Result<Entry, String> {
    Ok(Entry {
        binding,
        password: read_password(id)?,
    })
}

fn read_approved_entries(
    db: &Database,
    approved: &BTreeMap<String, [u8; 32]>,
) -> Result<Entries, String> {
    let ids: Vec<_> = approved.keys().cloned().collect();
    let mut entries = Entries::new();
    for (id, binding) in selection(db, &ids)? {
        if approved.get(&id) != Some(&binding.fingerprint()?) {
            return Err(LOCAL_CHANGED.into());
        }
        entries.insert(binding.identity(), read_entry(&id, binding)?);
    }
    Ok(entries)
}

fn next_revision(revision: u64) -> Result<u64, String> {
    revision.checked_add(1).ok_or_else(|| INVALID_DATA.into())
}

fn open_remote(
    file: &RemoteFile,
    key: &Key,
    old: Option<&Preferences>,
) -> Result<(Snapshot, Anchor), String> {
    if file.etag.is_none() {
        return Err("WebDAV 服务器未提供支持安全更新的 ETag".into());
    }
    format::open(&file.blob, key, old.map(|prefs| &prefs.anchor))
}

#[tauri::command(async)]
pub(crate) fn webdav_credentials_status(
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
) -> Result<Status, String> {
    let (selected_ids, operation) = if let Some(stored) = state.db.account_sync_state()? {
        let operation = state
            .db
            .mail_credential_backup(&stored.connection.vault_id)?
            .map(|backup| {
                if backup.phase() == Phase::Backup {
                    Phase::Backup
                } else {
                    Phase::Withdraw
                }
            });
        let selected = preferences(&state.db, &stored.connection)?
            .map(|prefs| prefs.selected.into_keys().collect())
            .unwrap_or_default();
        (selected, operation)
    } else {
        (Vec::new(), None)
    };
    Ok(Status {
        enabled: !selected_ids.is_empty(),
        selected_ids,
        operation,
        issue: sync
            .credentials
            .issue
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone(),
    })
}

#[tauri::command]
pub(crate) async fn prepare_webdav_credentials(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
    account_ids: Vec<String>,
    recovery_key: Option<String>,
) -> Result<BackupPreview, String> {
    let key = recovery_key.map(format::parse_recovery_code).transpose()?;
    let _activity = crate::desktop_update::begin_activity()?;
    let _gate = sync.gate.lock().await;
    sync.credentials.clear(None);
    let selected = selection(&state.db, &account_ids)?;
    let service = Service::open(&state.db).await?;
    let connection = &service.connection;
    if state
        .db
        .mail_credential_backup(&connection.vault_id)?
        .is_some()
    {
        return Err(UNFINISHED.into());
    }
    let previous = preferences(&state.db, connection)?;
    let remote = service.read().await?;
    let mut requires_key = false;
    let (key, id, revision, replaces_other_device, output_key) = if let Some(file) = &remote {
        let supplied = key.is_some();
        let key = if let Some(key) = key {
            Some(key)
        } else if let Some(prefs) = previous.as_ref().filter(|p| p.enabled()) {
            read_key(prefs.key_slot()).await.ok()
        } else {
            None
        };
        let Some(key) = key else {
            return Ok(BackupPreview {
                token: None,
                recovery_key: None,
                replaces_other_device: false,
            });
        };
        let (snapshot, _) = open_remote(file, &key, previous.as_ref())?;
        let replaces = snapshot
            .publisher
            .as_deref()
            .is_some_and(|id| id != connection.vault_id);
        requires_key = replaces && !supplied;
        (
            key,
            snapshot.id,
            next_revision(snapshot.revision)?,
            replaces,
            None,
        )
    } else {
        if previous.is_some() {
            return Err(NO_FILE.into());
        }
        let key = Zeroizing::new(crypto::random()?);
        let output = format::recovery_code(&key);
        (key, Uuid::new_v4().to_string(), 1, false, Some(output))
    };
    if requires_key {
        return Ok(BackupPreview {
            token: None,
            recovery_key: None,
            replaces_other_device,
        });
    }
    let token = sync.credentials.stage(
        &app,
        connection.vault_id.clone(),
        remote,
        Action::Backup {
            selected,
            key,
            id,
            revision,
        },
    );
    Ok(BackupPreview {
        token: Some(token),
        recovery_key: output_key,
        replaces_other_device,
    })
}

#[tauri::command]
pub(crate) async fn confirm_webdav_credentials(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
    token: String,
) -> Result<(), String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _gate = sync.gate.lock().await;
    let pending = sync.credentials.take(&token)?;
    let Action::Backup {
        selected,
        key,
        id,
        revision,
    } = pending.action
    else {
        return Err(EXPIRED.into());
    };
    let service = Service::open(&state.db).await?;
    if pending.connection_id != service.connection.vault_id {
        return Err(EXPIRED.into());
    }
    if state
        .db
        .mail_credential_backup(&service.connection.vault_id)?
        .is_some()
    {
        return Err(UNFINISHED.into());
    }
    let account_ids: Vec<_> = selected.iter().map(|(id, _)| id.clone()).collect();
    if selection(&state.db, &account_ids)? != selected {
        return Err(LOCAL_CHANGED.into());
    }
    let approved: BTreeMap<_, _> = selected
        .iter()
        .map(|(id, binding)| binding.fingerprint().map(|hash| (id.clone(), hash)))
        .collect::<Result<_, _>>()?;
    let database = state.db.clone();
    let approved_for_read = approved.clone();
    let entries = native(move || read_approved_entries(&database, &approved_for_read)).await?;
    let previous = preferences(&state.db, &service.connection)?;
    let snapshot = Snapshot {
        id,
        revision,
        publisher: Some(service.connection.vault_id.clone()),
        scope_id: Uuid::new_v4().to_string(),
        updated_at: Utc::now().timestamp_millis(),
        entries,
    };
    let operation = BackupOperation::approved(
        &service.connection,
        approved,
        pending.remote.as_ref(),
        &snapshot,
        &key,
    )?;
    let slot = operation.key_slot();
    let to_save = slot.clone();
    let key = native(move || {
        save_webdav_secret(&to_save, &*key)?;
        Ok(key)
    })
    .await?;
    if let Err(error) = state.db.save_mail_credential_backup(&operation) {
        if !previous
            .as_ref()
            .is_some_and(|prefs| prefs.enabled() && prefs.key_slot() == slot)
        {
            let _ = native(move || delete_webdav_secret(&slot)).await;
        }
        return Err(error);
    }
    let _ = app.emit(EVENT, ());
    operation
        .publish(&state.db, &service, &key, read_approved_entries)
        .await?;
    sync.credentials.set_issue(&app, None);
    let _ = app.emit(EVENT, ());
    Ok(())
}

#[tauri::command]
pub(crate) async fn retry_webdav_credentials(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
    recovery_key: Option<String>,
) -> Result<bool, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _gate = sync.gate.lock().await;
    let service = Service::open(&state.db).await?;
    if let Some(operation) = state
        .db
        .mail_credential_backup(&service.connection.vault_id)?
    {
        if operation.phase() != Phase::Backup {
            return Err(UNFINISHED.into());
        }
        let supplied = recovery_key.is_some();
        let Some(key) = operation.read_or_recover_key(recovery_key).await? else {
            return Ok(false);
        };
        let key = if supplied {
            let slot = operation.key_slot();
            native(move || {
                save_webdav_secret(&slot, &*key)?;
                Ok(key)
            })
            .await?
        } else {
            key
        };
        operation
            .publish(&state.db, &service, &key, read_approved_entries)
            .await?;
    }
    sync.credentials.set_issue(&app, None);
    let _ = app.emit(EVENT, ());
    Ok(true)
}

fn plan_restore(entries: Entries, accounts: &[Account]) -> (Vec<Target>, Vec<RestoreRow>) {
    let eligible: Vec<_> = accounts
        .iter()
        .filter_map(|account| {
            Binding::from_account(account).map(|binding| (account, binding.identity(), binding))
        })
        .collect();
    let mut ready = Vec::new();
    let mut skipped = Vec::new();
    for (id, entry) in entries {
        let mut row = RestoreRow {
            id: id.clone(),
            email: entry.binding.email.clone(),
            outcome: Outcome::MissingAccount,
        };
        let mut matches = eligible.iter().filter(|(_, key, _)| *key == id);
        if let Some((account, _, binding)) = matches.next() {
            if matches.next().is_some() || *binding != entry.binding {
                row.outcome = Outcome::ServerChanged;
            } else if !account.needs_reauth {
                row.outcome = Outcome::AlreadyConnected;
            } else {
                row.outcome = Outcome::Ready;
                ready.push(Target {
                    row,
                    account_id: account.id.clone(),
                    entry,
                });
                continue;
            }
        }
        skipped.push(row);
    }
    (ready, skipped)
}

#[tauri::command]
pub(crate) async fn preview_webdav_credential_restore(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
    recovery_key: String,
) -> Result<RestorePreview, String> {
    let key = format::parse_recovery_code(recovery_key)?;
    let _activity = crate::desktop_update::begin_activity()?;
    let _gate = sync.gate.lock().await;
    sync.credentials.clear(None);
    let service = Service::open(&state.db).await?;
    let previous = preferences(&state.db, &service.connection)?;
    let remote = service.read().await?.ok_or(NO_FILE)?;
    let (snapshot, anchor) = open_remote(&remote, &key, previous.as_ref())?;
    let (targets, skipped) = plan_restore(snapshot.entries, &state.db.list_accounts()?);
    let mut rows: Vec<_> = targets
        .iter()
        .map(|target| target.row.clone())
        .chain(skipped.iter().cloned())
        .collect();
    rows.sort_by(|a, b| a.email.cmp(&b.email));
    let token = (!targets.is_empty()).then(|| {
        sync.credentials.stage(
            &app,
            service.connection.vault_id,
            Some(remote),
            Action::Restore {
                targets,
                skipped,
                anchor,
            },
        )
    });
    Ok(RestorePreview {
        token,
        updated_at: snapshot.updated_at,
        rows,
    })
}

fn check_target(db: &Database, id: &str, binding: &Binding) -> Result<(), Outcome> {
    let account = db
        .get_account(id)
        .map_err(|_| Outcome::Unavailable)?
        .ok_or(Outcome::MissingAccount)?;
    if Binding::from_account(&account).as_ref() != Some(binding) {
        return Err(Outcome::ServerChanged);
    }
    if !account.needs_reauth {
        return Err(Outcome::AlreadyConnected);
    }
    Ok(())
}

fn check_connection(db: &Database, expected: &str) -> Result<(), Outcome> {
    if db
        .account_sync_state()
        .map_err(|_| Outcome::Unavailable)?
        .is_some_and(|stored| stored.connection.vault_id == expected)
    {
        Ok(())
    } else {
        Err(Outcome::Unavailable)
    }
}

async fn restore_target(
    db: &Database,
    sync: &WebDavSync,
    connection_id: &str,
    target: &mut Target,
    authenticate: impl AsyncFn(Via, &Binding, &str) -> bool,
) -> Result<(), Outcome> {
    let id = &target.account_id;
    let binding = &target.entry.binding;
    let _account = tokio::time::timeout(Duration::from_secs(12), account_lock(id))
        .await
        .map_err(|_| Outcome::Unavailable)?;
    let _auth = tokio::time::timeout(Duration::from_secs(12), auth_lock(id))
        .await
        .map_err(|_| Outcome::Unavailable)?;
    check_target(db, id, binding)?;
    check_connection(db, connection_id)?;
    let slot = id.clone();
    let existing = native(move || {
        if account_has_secret(&slot)? {
            Ok(Some(read_password(&slot)?))
        } else {
            Ok(None)
        }
    })
    .await
    .map_err(|_| Outcome::Unavailable)?;
    if existing
        .as_ref()
        .is_some_and(|password| *password != target.entry.password)
    {
        return Err(Outcome::AlreadyConnected);
    }
    let already_saved = existing.is_some();
    drop(existing);
    if !tokio::time::timeout(
        RESTORE_TIMEOUT,
        authenticate(crate::net_proxy::via(id), binding, &target.entry.password.0),
    )
    .await
    .map_err(|_| Outcome::LoginFailed)?
    {
        return Err(Outcome::LoginFailed);
    }
    // A settings edit, account removal or disconnection must not leave a newly stored
    // credential on the wrong local account. Do not hold the WebDAV gate during mail I/O.
    let _gate = sync.gate.lock().await;
    check_connection(db, connection_id)?;
    check_target(db, id, binding)?;
    if already_saved {
        // Recover from an interruption after the vault write and before the DB update.
        return crate::mail::sync::imap_password_accepted(db, id).map_err(|_| Outcome::Unavailable);
    }
    let account_id = id.clone();
    let db = db.clone();
    let mut password = Password(std::mem::take(&mut target.entry.password.0));
    native(move || {
        let password = std::mem::take(&mut password.0);
        store_account_password(&db, &account_id, password, save_secret).map(|_| ())
    })
    .await
    .map_err(|_| Outcome::Unavailable)
}

async fn validate_login(via: Via, binding: &Binding, password: &str) -> bool {
    check_password_connection(via, &binding.server, &binding.email, password)
        .await
        .ok
}

#[tauri::command]
pub(crate) async fn confirm_webdav_credential_restore(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
    token: String,
) -> Result<Vec<RestoreRow>, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _restore = sync
        .credentials
        .restoring
        .try_lock()
        .map_err(|_| "邮箱凭据正在恢复")?;
    let gate = sync.gate.lock().await;
    let pending = sync.credentials.take(&token)?;
    let Action::Restore {
        targets,
        skipped,
        anchor,
    } = pending.action
    else {
        return Err(EXPIRED.into());
    };
    let service = Service::open(&state.db).await?;
    let id = service.connection.vault_id.clone();
    if id != pending.connection_id {
        return Err(EXPIRED.into());
    }
    if service.read().await? != pending.remote {
        return Err(CHANGED.into());
    }
    let previous = preferences(&state.db, &service.connection)?;
    anchor.check_against(previous.as_ref().map(|prefs| &prefs.anchor))?;
    let mut prefs = previous.unwrap_or_else(|| Preferences {
        connection_id: id.clone(),
        selected: BTreeMap::new(),
        scope_id: None,
        anchor: anchor.clone(),
    });
    prefs.anchor = anchor;
    state.db.save_mail_credential_sync(&prefs)?;
    drop(gate);
    let mut results: Vec<_> = stream::iter(targets)
        .map(|mut target| {
            let id = &id;
            let db = &state.db;
            let sync = &sync;
            async move {
                target.row.outcome =
                    match restore_target(db, sync, id, &mut target, validate_login).await {
                        Ok(()) => Outcome::Restored,
                        Err(outcome) => outcome,
                    };
                (target.account_id, target.row)
            }
        })
        .buffer_unordered(3)
        .collect()
        .await;
    let restored: Vec<_> = results
        .iter()
        .filter(|(_, row)| row.outcome == Outcome::Restored)
        .map(|(id, _)| id.clone())
        .collect();
    if !restored.is_empty() {
        let _ = app.emit("waftmail://data-changed", ());
        let db = state.db.clone();
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            for id in restored {
                let _ = crate::mail::sync::sync_account_now(&handle, &db, &id).await;
            }
        });
    }
    let mut rows: Vec<_> = results
        .drain(..)
        .map(|(_, row)| row)
        .chain(skipped)
        .collect();
    rows.sort_by(|a, b| a.email.cmp(&b.email));
    Ok(rows)
}

#[tauri::command(async)]
pub(crate) fn cancel_webdav_credential_preview(sync: State<'_, WebDavSync>, token: String) {
    sync.credentials.clear(Some(&token));
}

#[tauri::command]
pub(crate) async fn disable_webdav_credentials(
    app: AppHandle,
    state: State<'_, AppState>,
    sync: State<'_, WebDavSync>,
    recovery_key: Option<String>,
) -> Result<bool, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _gate = sync.gate.lock().await;
    sync.credentials.clear(None);
    let service = Service::open(&state.db).await?;
    let mut operation = match state
        .db
        .mail_credential_backup(&service.connection.vault_id)?
    {
        Some(operation) => operation,
        None => {
            let Some(prefs) =
                preferences(&state.db, &service.connection)?.filter(Preferences::enabled)
            else {
                return Ok(true);
            };
            BackupOperation::begin_withdrawal(prefs)
        }
    };
    if operation.phase().has_remote_work() {
        let supplied = recovery_key.is_some();
        let Some(key) = operation.read_or_recover_key(recovery_key).await? else {
            return Ok(false);
        };
        operation.withdraw();
        state.db.save_mail_credential_backup(&operation)?;
        let _ = app.emit(EVENT, ());
        operation
            .clear_remote(&state.db, &service, &key, supplied)
            .await?;
    }
    operation.cleanup(&state.db).await?;
    sync.credentials.set_issue(&app, None);
    let _ = app.emit(EVENT, ());
    Ok(true)
}

pub(super) async fn disconnect(db: &Database, connection: &Connection) -> Result<(), String> {
    let operation = db.mail_credential_backup(&connection.vault_id)?;
    let prefs = preferences(db, connection)?;
    let mut slots = BTreeSet::new();
    if let Some(operation) = &operation {
        slots.insert(operation.key_slot());
    }
    if let Some(prefs) = prefs.as_ref().filter(|prefs| prefs.enabled()) {
        slots.insert(prefs.key_slot());
    }
    if !slots.is_empty() {
        native(move || {
            slots
                .into_iter()
                .try_for_each(|slot| delete_webdav_secret(&slot))
        })
        .await?;
    }
    if operation.is_some() || prefs.is_some() {
        db.clear_mail_credential_sync()?;
    }
    Ok(())
}

pub(super) async fn refresh(app: &AppHandle, db: &Database, session: &Session) {
    if session
        .pending
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .is_some()
    {
        return;
    }
    let result = async {
        let stored = db.account_sync_state()?.ok_or(NO_CONNECTION)?;
        if db
            .mail_credential_backup(&stored.connection.vault_id)?
            .is_some()
        {
            return Ok(());
        }
        let Some(mut prefs) = preferences(db, &stored.connection)?.filter(Preferences::enabled)
        else {
            return Ok(());
        };
        let service = Service::open(db).await?;
        let key = read_key(prefs.key_slot()).await?;
        let remote = service.read().await?.ok_or(NO_FILE)?;
        let (snapshot, anchor) = open_remote(&remote, &key, Some(&prefs))?;
        prefs.can_refresh(&snapshot)?;
        let database = db.clone();
        let ids = prefs.selected.clone();
        let entries = native(move || {
            let mut entries = Entries::new();
            for (id, approved) in ids {
                let Some(account) = database
                    .get_account(&id)?
                    .filter(|account| !account.needs_reauth)
                else {
                    continue;
                };
                let binding = Binding::from_account(&account).ok_or(MISSING_CREDENTIAL)?;
                let identity = binding.identity();
                // The selection authorized this device to refresh these verified destinations.
                if binding.fingerprint()? != approved {
                    return Err(LOCAL_CHANGED.into());
                }
                entries.insert(identity, read_entry(&id, binding)?);
            }
            Ok(entries)
        })
        .await?;
        let mut snapshot = snapshot;
        if entries == snapshot.entries && prefs.anchor == anchor {
            return Ok(());
        }
        prefs.anchor = if entries == snapshot.entries {
            anchor
        } else {
            snapshot.entries = entries;
            snapshot.revision = next_revision(snapshot.revision)?;
            snapshot.updated_at = Utc::now().timestamp_millis();
            service.write(Some(&remote), &snapshot, &key).await?
        };
        db.save_mail_credential_sync(&prefs)
    }
    .await;
    session.set_issue(app, result.err());
}
