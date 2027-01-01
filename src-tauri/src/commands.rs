use crate::ai;
use crate::credentials::{
    ai_endpoint, delete_ai_api_key, delete_secret, delete_translation_api_key, load_ai_api_key,
    load_secret, load_translation_api_key, local_ai, save_ai_api_key, save_secret,
    save_translation_api_key, AccountSecret,
};
use crate::db::{Database, UpsertMessageInput};
use crate::mail::{gmail, graph, imap, oauth, pop3, smtp, sync};
use crate::models::{
    Account, AddPasswordAccountRequest, AiConfig, AiPolishRequest, AiPolishResponse, AttachmentInfo,
    AiReplyRequest, AiReplyResponse, AiTestResult, AppSettings, AuthMethod, AutoconfigResult,
    ComposeRequest, ContactSuggestion, Folder, FolderReadResult, MessageBody, MessageDetail, Participant, ProviderKind,
    ProviderPreset, SaveAiConfigRequest, SaveTranslationConfigRequest, SearchRequest,
    SearchResultItem, SecurityAnalysis, SendResponse, ServerConfig, TestConnectionResult,
    ThreadCursor, ThreadDetail, ThreadMutationRequest, ThreadSummary, TranslateSegmentsRequest,
    TranslateSegmentsResponse, TranslationConfig, TranslationTestResult,
    effective_translation_target,
};
use crate::translate;
use crate::providers::discovery::discover_autoconfig;
use crate::providers::domain_icon;
use crate::providers::presets::{all_presets, capabilities_for};
use crate::security;
use chrono::Utc;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

pub struct AppState {
    pub db: Database,
}

#[tauri::command]
pub fn list_provider_presets() -> Vec<ProviderPreset> {
    all_presets()
}

#[tauri::command]
pub async fn discover_email_autoconfig(email: String, network: Option<String>) -> AutoconfigResult {
    discover_autoconfig(crate::net_proxy::Via::named(network.as_deref().unwrap_or_default()), &email).await
}

/// The website icon of a custom mail domain as a PNG data URL, or `None` when it has none.
#[tauri::command]
pub async fn get_domain_icon(domain: String) -> Option<String> {
    domain_icon::domain_icon(&domain).await
}

#[tauri::command]
pub async fn test_imap_connection(
    mut server_config: ServerConfig,
    email: String,
    password: String,
    provider: Option<ProviderKind>,
    // 网络连接 chosen for the mailbox before it is added: "direct" | "system".
    network: Option<String>,
) -> TestConnectionResult {
    let email = email.trim();
    server_config.resolve_mailbox_defaults(email);
    verify_password_connection(
        crate::net_proxy::Via::named(network.as_deref().unwrap_or_default()), &mut server_config, email, password.trim(), provider == Some(ProviderKind::Gmail),
    ).await
}

pub(crate) async fn check_password_connection(
    via: crate::net_proxy::Via,
    server_config: &ServerConfig,
    email: &str,
    password: &str,
) -> TestConnectionResult {
    verify_password_connection(via, &mut server_config.clone(), email, password, false).await
}

async fn verify_password_connection(
    via: crate::net_proxy::Via,
    server_config: &mut ServerConfig,
    email: &str,
    password: &str,
    allow_gmail_fallback: bool,
) -> TestConnectionResult {
    let configuration_error = if !server_config.receive_only
        && (server_config.smtp_host.trim().is_empty() || server_config.smtp_port == 0)
    {
        Some("请填写有效的 SMTP 发信服务器和端口")
    } else if server_config.pop3.is_none() && server_config.imap_port == 0 {
        Some("请填写有效的 IMAP 收信端口")
    } else if server_config.pop3.is_none()
        && server_config.imap_host.trim().eq_ignore_ascii_case("outlook.office365.com")
    {
        Some("这个 Outlook 服务器需要 Microsoft 浏览器授权，请选择 Outlook 账号连接")
    } else {
        None
    };
    if let Some(message) = configuration_error {
        return TestConnectionResult { ok: false, message: message.into(), capabilities: vec![] };
    }
    let (protocol, incoming) = if let Some(config) = &server_config.pop3 {
        let result = pop3::test_connection(via, config, server_config.login(email), password).await;
        (
            "POP3",
            match result {
                Ok(()) => TestConnectionResult {
                    ok: true,
                    message: "POP3 登录与 UIDL 验证通过".into(),
                    capabilities: vec!["UIDL".into()],
                },
                Err(message) => TestConnectionResult { ok: false, message, capabilities: vec![] },
            },
        )
    } else {
        ("IMAP", imap::test_imap_connection(via, server_config, email, password).await)
    };
    if server_config.receive_only {
        // Keep the stored profile unambiguous even if a preset supplied SMTP defaults.
        server_config.smtp_host.clear();
        server_config.smtp_port = 0;
        server_config.smtp_tls.clear();
        return incoming;
    }
    if !incoming.ok {
        return incoming;
    }
    let smtp = if allow_gmail_fallback {
        smtp::test_gmail_smtp_connection(via, server_config, email, password).await
    } else {
        smtp::test_smtp_connection(via, server_config, email, password).await
    };
    match smtp {
        Ok(smtp_msg) => TestConnectionResult {
            ok: true,
            message: format!("收发验证均通过（{} · {smtp_msg}）", incoming.message),
            capabilities: incoming.capabilities,
        },
        Err(smtp_err) => TestConnectionResult {
            ok: false,
            message: format!("{protocol} 已通过，但 {smtp_err}"),
            capabilities: incoming.capabilities,
        },
    }
}

#[tauri::command]
pub async fn add_password_account(
    app: AppHandle,
    state: State<'_, AppState>,
    mut req: AddPasswordAccountRequest,
    network: Option<String>,
) -> Result<Account, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let email = req.email.trim().to_string();
    let password = req.password.trim().to_string();
    req.server_config.resolve_mailbox_defaults(&email);
    let network = network.unwrap_or_default();
    let check = verify_password_connection(
        crate::net_proxy::Via::named(&network), &mut req.server_config, &email, &password, req.provider == ProviderKind::Gmail,
    ).await;
    if !check.ok {
        return Err(check.message);
    }

    let initial_display_name = req
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| email.split('@').next().unwrap_or(&email).to_string());

    let now = Utc::now().timestamp_millis();
    let account_id = format!("acc-{}", Uuid::new_v4());
    save_secret(
        &account_id,
        &AccountSecret {
            password: Some(password),
            access_token: None,
            refresh_token: None,
            expires_at: None,
            client_id: None,
        },
    )?;
    // Before the mailbox is there: nothing connects for it any other way.
    state.db.choose_new_account_network(&account_id, &network)?;

    let account = Account {
        id: account_id.clone(),
        email,
        display_name: initial_display_name,
        provider: req.provider.clone(),
        auth_method: AuthMethod::Password,
        color: req.color.unwrap_or_else(|| "#0090FF".into()),
        signature: String::new(),
        server_config: req.server_config,
        capabilities: capabilities_for(&req.provider),
        needs_reauth: false,
        last_synced_at: None,
        unread_count: 0,
        created_at: now,
    };

    state.db.insert_account(&account)?;
    state.db.ensure_default_folders(&account_id)?;
    retire_demo_after_real_account(&app, &state.db).await;

    // Trigger initial sync in background
    let db_clone = state.db.clone();
    let app_clone = app.clone();
    let acc_clone = account_id.clone();
    tauri::async_runtime::spawn(async move {
        let _ = sync::sync_account_now(&app_clone, &db_clone, &acc_clone).await;
    });

    Ok(account)
}

#[tauri::command]
pub async fn start_oauth_account(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: ProviderKind,
    color: Option<String>,
    reauthorize_id: Option<String>,
    network: Option<String>,
) -> Result<Account, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let account = oauth::start_pkce_oauth_login(&app, &state.db, provider, color, reauthorize_id, network.as_deref().unwrap_or_default()).await?;
    retire_demo_after_real_account(&app, &state.db).await;
    let db_clone = state.db.clone();
    let app_clone = app.clone();
    let acc_id = account.id.clone();
    tauri::async_runtime::spawn(async move {
        let _ = sync::sync_account_now(&app_clone, &db_clone, &acc_id).await;
    });
    Ok(account)
}

#[tauri::command(async)]
pub fn list_accounts(state: State<'_, AppState>) -> Result<Vec<Account>, String> {
    state.db.list_accounts()
}

#[tauri::command(async)]
pub fn update_account_profile(
    state: State<'_, AppState>,
    account_id: String,
    display_name: String,
    color: String,
    signature: String,
) -> Result<(), String> {
    let _activity = crate::desktop_update::begin_activity()?;
    state
        .db
        .update_account_profile(&account_id, &display_name, &color, &signature)
}

#[tauri::command(async)]
pub(crate) fn edit_account_profile(
    state: State<'_, AppState>,
    account_id: String,
    original: crate::models::AccountProfileFields,
    updated: crate::models::AccountProfileFields,
) -> Result<(), String> {
    let _activity = crate::desktop_update::begin_activity()?;
    state.db.edit_account_profile(&account_id, original, updated)
}

/// Saves a new password or authorization code for an account whose server refused the old
/// one. The new one is tried against the server first; nothing is stored if it fails.
#[tauri::command]
pub async fn update_account_password(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: String,
    password: String,
    // 登录用户名, when the form has the field: the name the servers sign the mailbox in by,
    // empty for the address. Absent, the name stays as it is.
    login_name: Option<String>,
) -> Result<Account, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let (account, password) = password_update_target(&state.db, &account_id, &password)?;
    let mut server_config = account.server_config.clone();
    if let Some(name) = login_name.as_deref() {
        server_config.set_login_name(name, &account.email);
    }
    let check = check_password_connection(crate::net_proxy::via(&account_id), &server_config, &account.email, &password).await;
    if !check.ok {
        return Err(check.message);
    }
    let _auth = sync::auth_lock(&account_id).await;
    require_unchanged_account(&state.db, &account)?;
    let mut account = store_account_password(&state.db, &account_id, password, save_secret)?;
    if server_config != account.server_config {
        // The password just saved goes with this name: the servers accepted the two together.
        state.db.set_account_servers(&account_id, &server_config)?;
        account.server_config = server_config;
    }
    let _ = app.emit("waftmail://data-changed", ());
    let (db, handle) = (state.db.clone(), app.clone());
    tauri::async_runtime::spawn(async move {
        let _ = sync::sync_account_now(&handle, &db, &account_id).await;
    });
    Ok(account)
}

/// The account is still the one its servers were asked about: not removed, nor changed from
/// another window or by account sync while they answered.
fn require_unchanged_account(db: &Database, account: &Account) -> Result<(), String> {
    let current = db.get_account(&account.id)?.ok_or("账号不存在")?;
    if current.email != account.email || current.provider != account.provider
        || current.auth_method != account.auth_method || current.server_config != account.server_config
    {
        return Err(crate::account_sync::LOCAL_CHANGED.into());
    }
    Ok(())
}

/// Turns sending on for an account, moves it to another SMTP server, or with no `outgoing`
/// leaves it receiving only. The saved password is tried against the SMTP server first and
/// nothing is stored if it is refused. The incoming server, the mail and the drafts stay as
/// they are, so turning sending off asks no server.
#[tauri::command]
pub async fn update_account_outgoing(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: String,
    outgoing: Option<crate::models::OutgoingServer>,
) -> Result<Account, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let mut account = state.db.get_account(&account_id)?.ok_or("账号不存在")?;
    if account.auth_method != AuthMethod::Password || account.provider == ProviderKind::Demo {
        return Err("这个邮箱不使用 SMTP 发信，无需设置发信服务器".into());
    }
    let mut server_config = account.server_config.clone();
    server_config.set_outgoing(outgoing);
    if !server_config.receive_only {
        if !server_config.valid_outgoing_server() {
            return Err("请填写有效的 SMTP 发信服务器和端口".into());
        }
        let mut secret = load_secret(&account_id)?;
        let password = zeroize::Zeroizing::new(secret.password.take().unwrap_or_default());
        zeroize::Zeroize::zeroize(&mut secret);
        if password.is_empty() {
            return Err("这个邮箱需要先更新密码，才能验证发信服务器".into());
        }
        let via = crate::net_proxy::via(&account_id);
        if account.provider == ProviderKind::Gmail {
            smtp::test_gmail_smtp_connection(via, &mut server_config, &account.email, &password).await?;
        } else {
            smtp::test_smtp_connection(via, &server_config, &account.email, &password).await?;
        }
    }
    let _auth = sync::auth_lock(&account_id).await;
    require_unchanged_account(&state.db, &account)?;
    state.db.set_account_servers(&account_id, &server_config)?;
    account.server_config = server_config;
    let _ = app.emit("waftmail://data-changed", ());
    Ok(account)
}

/// The account a new password is for, and the password as the server expects it.
pub(crate) fn password_update_target(
    db: &Database,
    account_id: &str,
    password: &str,
) -> Result<(Account, String), String> {
    let account = db.get_account(account_id)?.ok_or("账号不存在")?;
    if account.auth_method != AuthMethod::Password {
        return Err("这个邮箱通过浏览器授权登录，请使用「重新授权」".into());
    }
    // Google shows app passwords in groups of four; the spaces are not part of it.
    let password: String = if account.provider == ProviderKind::Gmail {
        password.chars().filter(|c| !c.is_whitespace()).collect()
    } else {
        password.trim().to_string()
    };
    if password.is_empty() {
        return Err("请输入密码或授权码".into());
    }
    Ok((account, password))
}

/// Stores the verified password where the account's credentials live and lets the account
/// sync again. `save` is the platform credential store.
pub(crate) fn store_account_password(
    db: &Database,
    account_id: &str,
    password: String,
    save: impl FnOnce(&str, &AccountSecret) -> Result<(), String>,
) -> Result<Account, String> {
    // Never leave a credential behind for an account removed while the server was checked.
    db.get_account(account_id)?.ok_or("账号不存在")?;
    let mut secret = AccountSecret {
        password: Some(password),
        access_token: None,
        refresh_token: None,
        expires_at: None,
        client_id: None,
    };
    let saved = save(account_id, &secret);
    if let Some(password) = secret.password.as_mut() {
        zeroize::Zeroize::zeroize(password);
    }
    saved?;
    sync::imap_password_accepted(db, account_id)?;
    db.get_account(account_id)?.ok_or_else(|| "账号不存在".into())
}

/// Once the first real account is in, the sample mailbox goes away so samples never sit next
/// to real mail. Failing to remove it must not fail adding the account.
async fn retire_demo_after_real_account(app: &AppHandle, db: &Database) {
    let Ok(dir) = app.path().app_data_dir() else {
        return;
    };
    let demo_ids = db.demo_account_ids().unwrap_or_default();
    // Hold every sample account still, as removing an account does.
    let mut locks = Vec::new();
    for id in &demo_ids {
        locks.push(sync::account_lock(id).await);
    }
    match retire_demo_mailbox(db, &dir.join("attachments")) {
        Ok(true) => {
            let _ = app.emit("waftmail://data-changed", ());
        }
        Ok(false) => {}
        Err(e) => tracing::error!("移除示例邮箱失败: {e}"),
    }
}

/// Removes the sample mailbox, its cached files included, if a real account exists. Returns
/// whether anything was removed.
pub(crate) fn retire_demo_mailbox(
    db: &Database,
    attachments_dir: &std::path::Path,
) -> Result<bool, String> {
    if !db.has_real_account()? {
        return Ok(false);
    }
    let ids = db.demo_account_ids()?;
    for id in &ids {
        if let Err(e) = remove_cached_files(db, attachments_dir, id) {
            tracing::warn!("示例邮箱的缓存文件未能全部删除: {e}");
        }
    }
    if !ids.is_empty() && !db.remove_demo_data()?.is_empty() {
        let _ = db.reclaim_database_pages();
        return Ok(true);
    }
    Ok(false)
}

/// Deletes the attachment files cached for one account. Only files inside `dir` are touched.
fn remove_cached_files(
    db: &Database,
    dir: &std::path::Path,
    account_id: &str,
) -> Result<(), String> {
    if !dir.is_dir() {
        return Ok(());
    }
    let root = dir.canonicalize().map_err(|e| e.to_string())?;
    for candidate in db.cached_files(account_id)? {
        let path = std::path::Path::new(&candidate);
        if path.is_file()
            && path
                .canonicalize()
                .map_err(|e| e.to_string())?
                .starts_with(&root)
        {
            std::fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    let owned = root.join(crate::mail::files::cache_key(account_id));
    if owned.is_dir() {
        std::fs::remove_dir_all(owned).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn review_sync_ops(
    state: State<'_, AppState>,
) -> Result<Vec<crate::models::SyncReviewItem>, String> {
    state.db.sync_review_items()
}

#[tauri::command(async)]
pub fn dismiss_review_op(state: State<'_, AppState>, op_id: String) -> Result<(), String> {
    state.db.dismiss_review_op(&op_id)
}

#[tauri::command(async)]
pub fn retry_review_flag(app: AppHandle, state: State<'_, AppState>, op_id: String) -> Result<(), String> {
    let (account, moved) = state.db.retry_review_op(&op_id)?.ok_or("此操作需要按服务器状态核对")?;
    sync::schedule_follow_up(&app, &state.db, &account, moved);
    Ok(())
}

#[tauri::command(async)]
pub fn account_removal_counts(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<[i64; 3], String> {
    state.db.removal_counts(&account_id)
}

#[tauri::command(async)]
pub fn local_storage_info(
    app: AppHandle, state: State<'_, AppState>, account_id: String,
) -> Result<crate::db::storage::LocalStorageInfo, String> {
    let root = app.path().app_data_dir().map_err(|e| e.to_string())?.join("attachments");
    crate::mail::cache::storage_info(&state.db, &account_id, &root)
}

#[tauri::command]
pub async fn clear_local_storage(
    app: AppHandle, state: State<'_, AppState>, account_id: String, older_bodies: bool,
) -> Result<crate::db::storage::StorageCleanup, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let root = app.path().app_data_dir().map_err(|e| e.to_string())?.join("attachments");
    let result = crate::mail::cache::clear_storage(&state.db, &account_id, &root, older_bodies).await?;
    let _ = app.emit("waftmail://data-changed", ());
    Ok(result)
}

#[tauri::command]
pub async fn remove_account(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: String,
) -> Result<(), String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _lock = sync::account_lock(&account_id).await;
    let _sending = sync::outgoing_lock(&account_id).await;
    let _files = sync::attachment_cache_lock(&account_id).await;
    let _auth = sync::auth_lock(&account_id).await;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("attachments");
    let db = state.db.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let mut removed = None;
        if let Err(error) = db.delete_account_checked(&account_id, || {
            let saved = load_secret(&account_id).ok().map(zeroize::Zeroizing::new);
            delete_secret(&account_id)?;
            removed = saved;
            Ok(())
        }) {
            // Only a COMMIT failure can happen after the credential was deleted.
            if let Some(saved) = removed {
                save_secret(&account_id, &saved).map_err(|e| format!("{error}，恢复邮箱凭据失败: {e}"))?;
            }
            return Err(error);
        }
        if let Err(error) = crate::mail::cache::cleanup_removed_account(&db, &dir, &account_id) {
            tracing::warn!("已移除账号的附件将在下次启动重试清理: {error}");
        }
        Ok(())
    }).await.map_err(|e| e.to_string())??;
    let db = state.db.clone();
    if let Err(error) = tauri::async_runtime::spawn_blocking(move || db.reclaim_database_pages())
        .await
        .map_err(|e| e.to_string())
        .and_then(|res| res)
    {
        tracing::warn!("删除账号后未能收缩数据库: {error}");
    }
    Ok(())
}

#[tauri::command(async)]
pub fn list_folders(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<Vec<Folder>, String> {
    state.db.list_folders(account_id.as_deref())
}

#[tauri::command(async)]
pub fn update_folder_meta(
    state: State<'_, AppState>,
    folder_id: String,
    color: Option<String>,
    is_pinned: Option<bool>,
) -> Result<(), String> {
    state
        .db
        .update_folder_meta(&folder_id, color.as_deref(), is_pinned)
}

#[tauri::command]
pub async fn create_folder(
    app: AppHandle, state: State<'_, AppState>, account_id: String, name: String, parent_id: Option<String>,
) -> Result<String, String> {
    let tracked = state.db.track_sync_changes(&account_id);
    change_folders(&app, &tracked, &account_id, crate::mail::folders::create_label(&tracked, &account_id, &name, parent_id.as_deref())).await
}

#[tauri::command]
pub async fn rename_folder(
    app: AppHandle, state: State<'_, AppState>, folder_id: String, name: String,
) -> Result<(), String> {
    edit_folder(&app, &state.db, &folder_id, Some(&name)).await
}

#[tauri::command]
pub async fn delete_folder(
    app: AppHandle, state: State<'_, AppState>, folder_id: String,
) -> Result<(), String> {
    edit_folder(&app, &state.db, &folder_id, None).await
}

async fn edit_folder(
    app: &AppHandle, db: &Database, folder_id: &str, name: Option<&str>,
) -> Result<(), String> {
    let account = db.label_target(folder_id)?.account_id;
    let tracked = db.track_sync_changes(&account);
    change_folders(app, &tracked, &account, crate::mail::folders::edit_label(&tracked, &account, folder_id, name)).await
}

/// Runs a change to an account's folders, announces what `db` recorded of it, and syncs.
async fn change_folders<T>(
    app: &AppHandle, db: &Database, account: &str, change: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _lock = sync::account_lock(account).await;
    let result = tokio::time::timeout(std::time::Duration::from_secs(90), change)
        .await.unwrap_or_else(|_| Err("邮箱服务器响应超时，请刷新后确认标签状态".into()));
    sync::emit_data_changes(app, db);
    if result.is_ok() {
        let app = app.clone();
        let account = account.to_owned();
        tauri::async_runtime::spawn(async move {
            let db = app.state::<AppState>().db.clone();
            let _ = sync::sync_account_now(&app, &db, &account).await;
        });
    }
    result
}

#[tauri::command(async)]
pub fn set_folder_hidden(
    app: AppHandle, state: State<'_, AppState>, folder_id: String, hidden: bool,
) -> Result<(), String> {
    let account = state.db.label_target(&folder_id)?.account_id;
    let tracked = state.db.track_sync_changes(&account);
    tracked.set_folder_hidden(&folder_id, hidden)?;
    sync::emit_data_changes(&app, &tracked);
    Ok(())
}

#[tauri::command(async)]
pub fn list_threads(
    state: State<'_, AppState>,
    account_id: Option<String>,
    folder_role: String,
    folder_id: Option<String>,
    only_unread: bool,
    has_attachment: bool,
    limit: Option<i64>,
    before: Option<ThreadCursor>,
    triage: Option<String>,
    thread_ids: Option<Vec<String>>,
) -> Result<Vec<ThreadSummary>, String> {
    let triage = crate::db::triage::TriageFilter::parse(triage.as_deref());
    state.db.list_thread_rows(
        account_id.as_deref(),
        &folder_role,
        folder_id.as_deref(),
        only_unread,
        has_attachment,
        limit.unwrap_or(150),
        before.as_ref(),
        triage.as_ref(),
        thread_ids.as_deref(),
    )
}

// ---- The optional decision model (see `decision.rs`) ----

#[tauri::command(async)]
pub fn get_decision_config(
    state: State<'_, AppState>,
) -> Result<crate::decision::DecisionConfig, String> {
    state.db.get_decision_config()
}

/// The settings as they would be saved: a known provider keeps its own address and wire
/// format, whatever the request says; only a custom service chooses them.
pub(crate) fn decision_config_from(
    req: &crate::decision::SaveDecisionConfigRequest,
) -> Result<crate::decision::DecisionConfig, String> {
    let known = crate::decision::PROVIDERS.iter().find(|p| p.id == req.provider);
    let (base_url, protocol) = match known {
        // Alibaba Cloud's address contains the user's workspace id. Anything that is not
        // one of its own hosts is refused. An entry not filled in yet is kept as it is:
        // without an address the service is simply not asked anything.
        Some(provider) if provider.id == "aliyun" => (
            match crate::decision::aliyun_endpoint(&req.base_url) {
                Some(address) => address,
                None if req.base_url.trim().is_empty() => String::new(),
                None => return Err("请填写阿里云百炼的 API Host 或业务空间 ID".into()),
            },
            provider.protocol.to_owned(),
        ),
        Some(provider) => (provider.base_url.to_owned(), provider.protocol.to_owned()),
        None if req.provider == "custom" => (
            req.base_url.trim().to_owned(),
            if req.protocol == "systemone" { "systemone" } else { "chat" }.to_owned(),
        ),
        None => return Err("未知的决策模型服务".into()),
    };
    if !base_url.is_empty() {
        ai_endpoint(&base_url).map_err(|_| "决策模型的服务地址无效，需使用 HTTPS（本机服务可用 HTTP）".to_string())?;
    }
    let model = match (req.model.trim(), known) {
        ("", Some(provider)) => provider.model.to_owned(),
        (model, _) => model.to_owned(),
    };
    Ok(crate::decision::DecisionConfig {
        enabled: req.enabled,
        provider: req.provider.clone(),
        base_url,
        model,
        protocol,
        reply: req.reply,
        categories: req.categories,
        send_check: req.send_check,
        phishing: req.phishing,
        has_api_key: false,
    })
}

#[tauri::command(async)]
pub fn save_decision_config(
    app: AppHandle,
    state: State<'_, AppState>,
    req: crate::decision::SaveDecisionConfigRequest,
) -> Result<crate::decision::DecisionConfig, String> {
    use crate::credentials::{delete_decision_api_key, load_decision_api_key, save_decision_api_key};
    let mut cfg = decision_config_from(&req)?;
    if let Some(key) = req.api_key.as_deref() {
        if !cfg.base_url.is_empty() {
            if key.trim().is_empty() {
                delete_decision_api_key(&cfg.provider, &cfg.base_url)?;
            } else {
                save_decision_api_key(&cfg.provider, &cfg.base_url, key.trim())?;
            }
        }
    }
    cfg.has_api_key = load_decision_api_key(&cfg.provider, &cfg.base_url).is_some();
    state.db.save_decision_config(&cfg)?;
    crate::decision::config_changed(&app, &state.db);
    let _ = app.emit("waftmail://data-changed", ());
    Ok(cfg)
}

#[tauri::command(async)]
pub fn decision_backfill(
    app: AppHandle, state: State<'_, AppState>, start: Option<bool>,
) -> Result<bool, String> {
    crate::decision::backfill(&app, &state.db, start)
}

#[tauri::command]
pub async fn test_decision_connection(
    req: crate::decision::SaveDecisionConfigRequest,
) -> AiTestResult {
    let cfg = match decision_config_from(&req) {
        Ok(cfg) => cfg,
        Err(message) => return AiTestResult { ok: false, message, detail: String::new(), latency_ms: 0 },
    };
    let key = match req.api_key {
        Some(key) if !key.trim().is_empty() => Some(key),
        _ => crate::credentials::load_decision_api_key(&cfg.provider, &cfg.base_url),
    };
    crate::decision::test_connection(&cfg, key.as_deref()).await
}

/// How likely the draft is to mention an attachment, or `None` when the decision model is
/// off, not asked to check drafts, or did not answer in time. Sending never fails on this.
#[tauri::command]
pub async fn decision_check_draft(
    state: State<'_, AppState>,
    subject: String,
    text: String,
) -> Result<Option<f64>, String> {
    let cfg = state.db.get_decision_config()?;
    if !cfg.usable() || !cfg.send_check || text.trim().is_empty() {
        return Ok(None);
    }
    let key = crate::credentials::load_decision_api_key(&cfg.provider, &cfg.base_url);
    Ok(crate::decision::draft_mentions_attachment(&cfg, key.as_deref(), &subject, &text)
        .await
        .ok())
}

/// How background sorting went last time.
#[tauri::command]
pub fn get_decision_status() -> crate::decision::DecisionStatus {
    crate::decision::status()
}

/// Tries a stopped sorting pass again now, instead of at the next sync.
#[tauri::command]
pub fn decision_retry(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    crate::decision::retry(&app, &state.db)
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadTriageChange {
    pub thread_ids: Vec<String>,
    /// One of the categories; `None` leaves the category as it is.
    #[serde(default)]
    pub category: Option<String>,
    /// `None` leaves "needs a reply" as it is.
    #[serde(default)]
    pub needs_reply: Option<bool>,
}

/// Files conversations the way the user says, over what the decision model concluded.
#[tauri::command(async)]
pub fn set_thread_triage(state: State<'_, AppState>, change: ThreadTriageChange) -> Result<usize, String> {
    let mut stored = 0;
    for id in &change.thread_ids {
        if state.db.set_thread_triage(id, change.category.as_deref(), change.needs_reply)? {
            stored += 1;
        }
    }
    Ok(stored)
}

#[tauri::command(async)]
pub fn get_message_triage(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<Option<crate::db::triage::MessageTriage>, String> {
    state.db.message_triage(&message_id)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageCounts {
    reply: i64,
    categories: std::collections::BTreeMap<String, i64>,
}

#[tauri::command(async)]
pub fn get_triage_counts(
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<TriageCounts, String> {
    let (reply, categories) = state.db.triage_counts(account_id.as_deref())?;
    Ok(TriageCounts { reply, categories: categories.into_iter().collect() })
}

#[tauri::command(async)]
pub fn get_thread_detail(
    state: State<'_, AppState>,
    thread_id: String,
    spam: Option<bool>,
) -> Result<Option<ThreadDetail>, String> {
    state.db.get_thread_view(&thread_id, spam.unwrap_or(false))
}

#[tauri::command]
pub async fn get_message_body(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
    body_version: i64,
) -> Result<Option<MessageBody>, String> {
    let root = app.path().app_data_dir().map_err(|e| e.to_string())?.join("attachments");
    crate::mail::cache::read_body(&state.db, &root, &message_id, body_version).await
}

#[tauri::command]
pub async fn load_inline_images(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
    body_version: i64,
    attachment_ids: Vec<String>,
) -> Result<Vec<AttachmentInfo>, String> {
    let root = attachment_dir(&app)?;
    crate::mail::cache::load_inline_images_for_message(
        &state.db,
        &root,
        &message_id,
        body_version,
        attachment_ids,
    )
    .await
}

#[tauri::command(async)]
pub fn set_message_spam(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
    spam: bool,
) -> Result<crate::db::RestoreReport, String> {
    let mut report = crate::db::RestoreReport::default();
    if let Some(op) = state.db.set_message_spam_with_report(&message_id, spam, &mut report)? {
        let (handle, db) = (app.clone(), state.db.clone());
        tauri::async_runtime::spawn(async move {
            if spam {
                tokio::time::sleep(std::time::Duration::from_millis(crate::db::SPAM_UNDO_MS as u64)).await;
            }
            sync::schedule_follow_up(&handle, &db, &op.account_id, true);
        });
    }
    let _ = app.emit("waftmail://data-changed", ());
    Ok(report)
}

#[tauri::command(async)]
pub fn undo_message_spam(app: AppHandle, state: State<'_, AppState>, message_id: String) -> Result<Option<crate::db::RestoreReport>, String> {
    let mut report = crate::db::RestoreReport::default();
    let restored = state.db.undo_message_spam_with_report(&message_id, &mut report)?;
    if restored {
        let _ = app.emit("waftmail://data-changed", ());
    }
    Ok(restored.then_some(report))
}

#[tauri::command(async)]
pub fn move_with_undo(
    app: AppHandle, state: State<'_, AppState>, req: ThreadMutationRequest, spam_scope: bool,
) -> Result<String, String> {
    let token = state.db.move_with_undo(&req, spam_scope)?;
    let _ = app.emit("waftmail://data-changed", ());
    let db = state.db.clone();
    let pending = token.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(crate::db::MOVE_UNDO_MS as u64)).await;
        follow_up_moves(&app, &db, db.finish_move(&pending));
    });
    Ok(token)
}

#[tauri::command(async)]
pub fn undo_moves(app: AppHandle, state: State<'_, AppState>, tokens: Vec<String>) -> Result<bool, String> {
    let Some(accounts) = state.db.undo_moves(&tokens)? else { return Ok(false) };
    let _ = app.emit("waftmail://data-changed", ());
    // Flags behind a cancelled move can now run. Only a requeued move
    // needs the folders read again to discover the new UIDs.
    for (account, moved) in accounts {
        sync::schedule_follow_up(&app, &state.db, &account, moved);
    }
    Ok(true)
}

#[tauri::command]
pub async fn mutate_threads(
    app: AppHandle,
    state: State<'_, AppState>,
    req: ThreadMutationRequest,
    spam_scope: Option<bool>,
    expected_message_id: Option<String>,
) -> Result<crate::db::RestoreReport, String> {
    let (ops, report) = state.db.mutate_with_report(
        &req, Some(spam_scope.unwrap_or(false)), expected_message_id.as_deref(),
    )?;
    let _ = app.emit("waftmail://data-changed", ());

    // Flag changes leave every message where it is; only moves need the folders read again.
    let moved_mail = !matches!(req.action.as_str(), "read" | "unread" | "star" | "unstar");
    for account_id in ops
        .into_iter()
        .map(|op| op.account_id)
        .collect::<std::collections::BTreeSet<_>>()
    {
        sync::schedule_follow_up(&app, &state.db, &account_id, moved_mail);
    }
    Ok(report)
}

/// Removes drafts and leaves the mail they answer alone; see `Database::discard_drafts`.
#[tauri::command]
pub async fn discard_drafts(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_ids: Vec<String>,
    message_id: Option<String>,
) -> Result<crate::db::DiscardedDrafts, String> {
    let mut done = state.db.discard_drafts(&thread_ids, message_id.as_deref())?;
    let _ = app.emit("waftmail://data-changed", ());
    follow_up_moves(&app, &state.db, std::mem::take(&mut done.ops));
    Ok(done)
}

/// Takes single messages back out of the Trash, each to where it was before.
#[tauri::command]
pub async fn restore_messages(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<(), String> {
    let ops = state.db.restore_messages(&ids)?;
    let _ = app.emit("waftmail://data-changed", ());
    follow_up_moves(&app, &state.db, ops);
    Ok(())
}

/// Sends queued moves to each account's server soon and reads the folders again.
fn follow_up_moves(app: &AppHandle, db: &Database, ops: Vec<crate::models::PendingOp>) {
    for account_id in ops
        .into_iter()
        .map(|op| op.account_id)
        .collect::<std::collections::BTreeSet<_>>()
    {
        sync::schedule_follow_up(app, db, &account_id, true);
    }
}

/// Sends queued read/unread changes to each account's server soon.
fn push_flag_changes(app: &AppHandle, db: &Database, ops: Vec<crate::models::PendingOp>) {
    for account_id in ops
        .into_iter()
        .map(|op| op.account_id)
        .collect::<std::collections::BTreeSet<_>>()
    {
        sync::schedule_follow_up(app, db, &account_id, false);
    }
}

/// Marks everything unread in the folder the list shows as read, not just the loaded page.
#[tauri::command(async)]
pub fn mark_folder_read(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: Option<String>,
    folder_role: String,
    folder_id: Option<String>,
    has_attachment: bool,
) -> Result<FolderReadResult, String> {
    let (ops, result) = state.db.mark_scope_read(
        account_id.as_deref(),
        &folder_role,
        folder_id.as_deref(),
        has_attachment,
    )?;
    if result.thread_count > 0 {
        let _ = app.emit("waftmail://data-changed", ());
    }
    push_flag_changes(&app, &state.db, ops);
    Ok(result)
}

/// Undo for `mark_folder_read`.
#[tauri::command(async)]
pub fn restore_unread(
    app: AppHandle,
    state: State<'_, AppState>,
    message_ids: Vec<String>,
) -> Result<(), String> {
    let ops = state.db.restore_unread(&message_ids)?;
    let _ = app.emit("waftmail://data-changed", ());
    push_flag_changes(&app, &state.db, ops);
    Ok(())
}

#[tauri::command]
pub async fn sync_account(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: Option<String>,
) -> Result<usize, String> {
    if let Some(id) = account_id {
        return sync::refresh_account(&app, &state.db, &id).await;
    }
    let accounts = state.db.list_accounts()?;
    let mut total = 0_usize;
    let mut errors = Vec::new();
    let results = futures::future::join_all(accounts.iter().map(|acc| sync::refresh_account(&app, &state.db, &acc.id))).await;
    for (acc, result) in accounts.into_iter().zip(results) {
        match result {
            Ok(cnt) => total += cnt,
            Err(e) => errors.push(format!("{}: {e}", acc.email)),
        }
    }
    if errors.is_empty() {
        Ok(total)
    } else {
        Err(errors.join("。"))
    }
}

#[tauri::command(async)]
pub fn search_messages(
    state: State<'_, AppState>,
    req: SearchRequest,
) -> Result<Vec<SearchResultItem>, String> {
    state.db.search_messages(&req)
}

#[tauri::command(async)]
pub fn suggest_contacts(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<ContactSuggestion>, String> {
    state.db.suggest_contacts(&query)
}

#[tauri::command(async)]
pub(crate) fn preview_contact_import(
    state: State<'_, AppState>, content: String,
) -> Result<crate::db::ContactImportSummary, String> {
    state.db.preview_contact_import(&content)
}

#[tauri::command(async)]
pub(crate) fn import_contacts_csv(
    state: State<'_, AppState>, content: String,
) -> Result<crate::db::ContactImportSummary, String> {
    state.db.import_contacts_csv(&content)
}

#[tauri::command(async)]
pub(crate) fn export_contacts_csv(app: AppHandle, state: State<'_, AppState>) -> Result<SavedFile, String> {
    let csv = state.db.export_contacts_csv()?;
    let downloads = app.path().download_dir()
        .or_else(|_| app.path().home_dir().map(|home| home.join("Downloads")))
        .map_err(|e| e.to_string())?;
    let dest = crate::mail::files::write_new(&downloads, "Waft Contacts.csv", csv.as_slice())
        .map_err(|e| e.to_string())?;
    Ok(SavedFile {
        name: dest.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
        path: dest.to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub async fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    req: ComposeRequest,
) -> Result<SendResponse, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    let _slot = crate::DELIVERY_SLOTS.acquire().await.map_err(|e| e.to_string())?;
    let _sending = sync::outgoing_lock(&req.account_id).await;
    state.db.check_immediate_draft(&req)?;
    let resp = sync::send_message_now(&app, &state.db, &req).await?;
    let _ = app.emit("waftmail://data-changed", ());
    Ok(resp)
}

#[tauri::command(async)]
pub fn allow_image_sender(state: State<'_, AppState>, sender_email: String) -> Result<(), String> {
    state.db.allow_image_sender(&sender_email)
}

#[tauri::command(async)]
pub fn revoke_image_sender(state: State<'_, AppState>, sender_email: String) -> Result<(), String> {
    state.db.revoke_image_sender(&sender_email)
}

#[tauri::command(async)]
pub fn list_allowed_image_senders(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    state.db.list_allowed_image_senders()
}

#[tauri::command(async)]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state.db.get_settings()
}

#[tauri::command(async)]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
    account_organization_patch: Option<std::collections::BTreeMap<String, Option<crate::models::AccountOrganization>>>,
) -> Result<AppSettings, String> {
    let previous = state.db.get_settings().ok();
    let autostart_changed = previous.as_ref().is_none_or(|saved| {
        saved.launch_at_login != settings.launch_at_login
            || (settings.launch_at_login && saved.start_minimized != settings.start_minimized)
    });
    if autostart_changed {
        crate::autostart::apply(&app, settings.launch_at_login, settings.start_minimized)?;
    }
    let settings = match account_organization_patch {
        Some(patch) => state.db.save_settings_with_organization_patch(settings, patch)?,
        None => {
            state.db.save_settings(&settings)?;
            settings
        }
    };
    if previous.is_none_or(|saved| {
        saved.auto_extract_todos != settings.auto_extract_todos
            || saved.todo_scan_hours != settings.todo_scan_hours
    }) {
        crate::todos::wake_auto_scan();
    }
    crate::net_proxy::apply(&settings);
    crate::apply_window_theme(&app, &settings.theme);
    crate::tray::relabel(&app, &settings.language);
    #[cfg(target_os = "macos")]
    crate::menu_bar::apply(&app, &settings);
    Ok(settings)
}

#[tauri::command(async)]
pub fn get_cache_stats(state: State<'_, AppState>) -> Result<(i64, i64), String> {
    state.db.get_cache_stats()
}

#[tauri::command(async)]
pub fn trim_memory(state: State<'_, AppState>) -> Result<(), String> {
    state.db.shrink_memory();
    Ok(())
}

#[tauri::command(async)]
pub fn get_cached_security_analysis(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<Option<SecurityAnalysis>, String> {
    state.db.get_security_analysis(&message_id)
}

#[tauri::command]
pub async fn verify_sender_domain(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<crate::models::SenderDomainAuth, String> {
    let msg = state
        .db
        .get_message_for_security(&message_id)?
        .ok_or("找不到原邮件")?;
    let account = state
        .db
        .get_account(&msg.account_id)?
        .ok_or("找不到所属账号")?;
    if account.auth_method != AuthMethod::Oauth
        || !matches!(
            account.provider,
            ProviderKind::Gmail | ProviderKind::Outlook
        )
    {
        return Ok(crate::models::SenderDomainAuth::Unknown);
    }
    let id = state
        .db
        .provider_message_id(&message_id)?
        .ok_or("这封邮件没有可核验的服务商原件")?;
    let mut secret = load_secret(&account.id)?;
    let token =
        oauth::ensure_fresh_access_token(&state.db, &account.id, &account.provider, &mut secret)
            .await?;
    let result =
        crate::mail::authentication::verify_remote(crate::net_proxy::via(&account.id), &account.provider, &id, &token, &msg.from.email)
            .await?;
    let current = state
        .db
        .get_message_for_security(&message_id)?
        .ok_or("原邮件已删除")?;
    if current.from.email != msg.from.email
        || current.html_body != msg.html_body
        || current.text_body != msg.text_body
        || current.subject != msg.subject
        || current.rfc_message_id != msg.rfc_message_id
    {
        return Err("原邮件已更新，请重新核验".into());
    }
    Ok(result)
}

#[tauri::command]
pub async fn analyze_email_security(
    state: State<'_, AppState>,
    message_id: String,
    force_refresh: bool,
    use_ai: Option<bool>,
    language: Option<String>,
) -> Result<SecurityAnalysis, String> {
    let verdict = state.db.local_verdict(&message_id)?;
    let use_ai = use_ai.unwrap_or(false);
    if !force_refresh && !use_ai {
        return Ok(verdict);
    }

    let msg = state
        .db
        .get_message_for_security(&message_id)?
        .ok_or_else(|| "未找到该邮件记录".to_string())?;

    if !use_ai {
        let health = security::lookup_sender_domain(&msg.from.email).await;
        return state.db.save_security_review(&msg, Some(health), None);
    }
    let cfg = state.db.get_ai_config()?;
    if !cfg.enabled || !(cfg.has_api_key || local_ai(&cfg.base_url)) {
        return Err("请先在设置 → AI 助手中启用并配置服务".into());
    }
    let settings = state.db.get_settings()?;
    let language = match language.as_deref().unwrap_or(&settings.language) {
        supported @ ("zh-CN" | "zh-Hant" | "en" | "ja" | "fr" | "es") => supported,
        _ => "zh-CN",
    };
    let cache_key = ai::security_review_key(&cfg, language);
    if !force_refresh && verdict.ai_review.as_ref().is_some_and(|r| r.cache_key == cache_key) {
        return Ok(verdict);
    }
    let review = ai::review_email_security(&cfg, &msg, &verdict, language).await?;
    let current = state.db.get_ai_config()?;
    if !current.enabled || ai::security_review_key(&current, language) != cache_key {
        return Err("AI 配置已变更，请重新复核".into());
    }
    state.db.save_security_review(&msg, None, Some(review))
}

#[tauri::command(async)]
pub fn get_ai_config(state: State<'_, AppState>) -> Result<AiConfig, String> {
    state.db.get_ai_config()
}

#[tauri::command(async)]
pub fn save_ai_config(
    app: AppHandle,
    state: State<'_, AppState>,
    req: SaveAiConfigRequest,
) -> Result<AiConfig, String> {
    crate::credentials::ai_endpoint(&req.base_url)?;
    let extra_body = ai::normalize_extra_body(req.extra_body.as_deref())?;
    if let Some(key) = req.api_key {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            delete_ai_api_key(&req.provider_preset, &req.base_url)?;
        } else {
            save_ai_api_key(&req.provider_preset, &req.base_url, trimmed)?;
        }
    }
    let has_api_key = load_ai_api_key(&req.provider_preset, &req.base_url).is_some();
    let cfg = AiConfig {
        enabled: req.enabled,
        provider_preset: req.provider_preset,
        base_url: req.base_url,
        model: req.model,
        auto_analyze_phishing: req.auto_analyze_phishing,
        has_api_key,
        extra_body,
        thinking_enabled: req.thinking_enabled.unwrap_or(false),
        provider_configs: Default::default(),
    };
    state.db.save_ai_config(&cfg)?;
    let cfg = state.db.get_ai_config()?;
    crate::todos::wake_auto_scan();
    // A compose window set up from its own AI button tells the main window, and the reverse.
    let _ = app.emit("waftmail://ai-config-changed", &cfg);
    Ok(cfg)
}

#[tauri::command]
pub async fn test_ai_connection(req: SaveAiConfigRequest) -> AiTestResult {
    let key = match req.api_key {
        Some(k) if !k.trim().is_empty() => Some(k),
        _ => load_ai_api_key(&req.provider_preset, &req.base_url),
    };
    ai::test_connection(
        &req.base_url,
        key.as_deref(),
        &req.model,
        req.extra_body.as_deref(),
        req.thinking_enabled.unwrap_or(false),
    )
    .await
}

/// Sends what the model writes to the window as it arrives. A window that has gone away
/// stops caring; the request still finishes.
fn stream_to(channel: &tauri::ipc::Channel<ai::stream::AiStreamEvent>) -> impl FnMut(&str) + Send + '_ {
    move |delta: &str| {
        let _ = channel.send(ai::stream::AiStreamEvent { delta: delta.to_owned() });
    }
}

#[tauri::command]
pub async fn ai_generate_reply(
    state: State<'_, AppState>,
    req: AiReplyRequest,
    request_id: String,
    on_event: tauri::ipc::Channel<ai::stream::AiStreamEvent>,
) -> Result<AiReplyResponse, ai::AiFailure> {
    let stoppable = ai::stream::Stoppable::new(&request_id);
    let cfg = state.db.get_ai_config().map_err(ai::AiFailure::internal)?;
    let thread = state
        .db
        .get_thread_detail(&req.thread_id)
        .map_err(ai::AiFailure::internal)?
        .ok_or_else(|| ai::AiFailure::internal("未找到该邮件会话"))?;
    let account = state.db.get_account(&thread.summary.account_id).map_err(ai::AiFailure::internal)?;
    let mut on_text = stream_to(&on_event);
    let live = ai::Live { on_text: &mut on_text, stop: &stoppable.stop };
    ai::generate_reply(&cfg, account.as_ref(), &thread, &req, Some(live)).await
}

#[tauri::command]
pub async fn ai_polish_draft(
    state: State<'_, AppState>,
    req: AiPolishRequest,
    request_id: String,
    on_event: tauri::ipc::Channel<ai::stream::AiStreamEvent>,
) -> Result<AiPolishResponse, ai::AiFailure> {
    let stoppable = ai::stream::Stoppable::new(&request_id);
    let cfg = state.db.get_ai_config().map_err(ai::AiFailure::internal)?;
    let language = state.db.get_settings().map_err(ai::AiFailure::internal)?.language;
    let mut on_text = stream_to(&on_event);
    let live = ai::Live { on_text: &mut on_text, stop: &stoppable.stop };
    ai::polish_draft(&cfg, &req, &language, Some(live)).await
}

#[tauri::command]
pub async fn ai_ask_mail_selection(
    state: State<'_, AppState>,
    text: String,
    question: String,
    context_message_id: Option<String>,
    request_id: String,
    on_event: tauri::ipc::Channel<ai::stream::AiStreamEvent>,
) -> Result<String, ai::AiFailure> {
    let stoppable = ai::stream::Stoppable::new(&request_id);
    let cfg = state.db.get_ai_config().map_err(ai::AiFailure::internal)?;
    let language = state.db.get_settings().map_err(ai::AiFailure::internal)?.language;
    let context = match context_message_id {
        Some(id) => Some(
            state
                .db
                .get_message_for_security(&id)
                .map_err(ai::AiFailure::internal)?
                .ok_or_else(|| ai::AiFailure::internal("找不到原邮件"))?,
        ),
        None => None,
    };
    let mut on_text = stream_to(&on_event);
    let live = ai::Live { on_text: &mut on_text, stop: &stoppable.stop };
    ai::ask_mail_selection(&cfg, &text, &question, context.as_ref(), &language, Some(live)).await
}

/// Stops an AI answer that is still being written.
#[tauri::command]
pub fn ai_cancel(request_id: String) -> bool {
    ai::stream::stop(&request_id)
}

#[tauri::command(async)]
pub fn get_translation_config(state: State<'_, AppState>) -> Result<TranslationConfig, String> {
    state.db.get_translation_config()
}

#[tauri::command(async)]
pub fn save_translation_config(
    state: State<'_, AppState>,
    req: SaveTranslationConfigRequest,
) -> Result<TranslationConfig, String> {
    if !req.deepl_endpoint.trim().is_empty() {
        ai_endpoint(&req.deepl_endpoint)?;
    }
    if !req.custom_base_url.trim().is_empty() {
        ai_endpoint(&req.custom_base_url)?;
    }

    if let Some(key) = req.api_key {
        let trimmed = key.trim();
        if matches!(req.provider.as_str(), "deepl" | "microsoft" | "custom_llm") {
            if trimmed.is_empty() {
                delete_translation_api_key(&req.provider)?;
            } else {
                save_translation_api_key(&req.provider, trimmed)?;
            }
        }
    }

    let has_api_key = match req.provider.as_str() {
        "google" | "bing" => true,
        "ai" => {
            let ai = state.db.get_ai_config().unwrap_or_default();
            ai.enabled && (ai.has_api_key || local_ai(&ai.base_url))
        }
        "custom_llm" => {
            load_translation_api_key("custom_llm").is_some()
                || (!req.custom_base_url.trim().is_empty() && local_ai(&req.custom_base_url))
        }
        other => load_translation_api_key(other).is_some(),
    };

    let cfg = TranslationConfig {
        provider: req.provider,
        target_language: req.target_language.trim().to_string(),
        auto_translate: req.auto_translate,
        deepl_endpoint: req.deepl_endpoint.trim().to_string(),
        microsoft_region: if req.microsoft_region.trim().is_empty() {
            "global".to_string()
        } else {
            req.microsoft_region.trim().to_string()
        },
        custom_base_url: req.custom_base_url.trim().to_string(),
        custom_model: req.custom_model.trim().to_string(),
        has_api_key,
    };
    state.db.save_translation_config(&cfg)?;
    Ok(cfg)
}

#[tauri::command]
pub async fn test_translation_config(
    state: State<'_, AppState>,
    req: SaveTranslationConfigRequest,
) -> Result<TranslationTestResult, String> {
    if !req.deepl_endpoint.trim().is_empty() {
        ai_endpoint(&req.deepl_endpoint)?;
    }
    if !req.custom_base_url.trim().is_empty() {
        ai_endpoint(&req.custom_base_url)?;
    }
    let ai_cfg = state.db.get_ai_config()?;
    let ui_language = state.db.get_settings().map(|s| s.language).unwrap_or_default();
    let cfg = TranslationConfig {
        provider: req.provider.clone(),
        target_language: effective_translation_target(&req.target_language, &ui_language),
        auto_translate: req.auto_translate,
        deepl_endpoint: req.deepl_endpoint.trim().to_string(),
        microsoft_region: req.microsoft_region.trim().to_string(),
        custom_base_url: req.custom_base_url.trim().to_string(),
        custom_model: req.custom_model.trim().to_string(),
        has_api_key: false,
    };
    Ok(translate::test_translation_engine(&cfg, &ai_cfg, req.api_key.as_deref()).await)
}

#[tauri::command]
pub async fn translate_segments(
    state: State<'_, AppState>,
    req: TranslateSegmentsRequest,
) -> Result<TranslateSegmentsResponse, String> {
    let cfg = state.db.get_translation_config()?;
    let ai_cfg = if cfg.provider == "ai" {
        state.db.get_ai_config()?
    } else {
        AiConfig::default()
    };
    translate::translate_batch(&cfg, &ai_cfg, &state.db, &req).await
}

#[tauri::command(async)]
pub fn clear_translation_cache(state: State<'_, AppState>) -> Result<usize, String> {
    let removed = state.db.clear_translation_cache()?;
    if removed > 0 {
        if let Err(error) = state.db.reclaim_database_pages() {
            tracing::warn!("清空翻译缓存后未能收缩数据库: {error}");
        }
    }
    Ok(removed)
}

#[tauri::command(async)]
pub fn save_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    req: ComposeRequest,
    notify: Option<bool>,
    autosave: Option<bool>,
) -> Result<String, String> {
    if autosave == Some(true) {
        return sync::autosave_draft(&app, &state.db, req);
    }
    let account = req.account_id.clone();
    let draft_id = persist_draft(&state.db, req, None)?;
    sync::schedule_follow_up(&app, &state.db, &account, false);
    if notify.unwrap_or(true) {
        let _ = app.emit("waftmail://data-changed", ());
    }
    Ok(draft_id)
}

/// Writes a picked file to disk once and returns the token the compose window uses for it
/// from then on (see `ComposeAttachment::staged_id`).
#[tauri::command(async)]
pub fn stage_attachment(data_base64: String) -> Result<crate::models::StagedAttachment, String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64.as_bytes())
        .map_err(|e| format!("附件内容无法解析: {e}"))?;
    Ok(crate::models::StagedAttachment {
        staged_id: crate::mail::files::stage(&bytes)?,
        size: bytes.len() as i64,
    })
}

#[tauri::command(async)]
pub fn queue_delivery(
    app: AppHandle,
    state: State<'_, AppState>,
    req: ComposeRequest,
    delay_seconds: u32,
) -> Result<QueuedDelivery, String> {
    let _activity = crate::desktop_update::begin_activity()?;
    req.validate_recipients()?;
    let send_at = Utc::now().timestamp_millis() + i64::from(delay_seconds) * 1000;
    let delivery_id = persist_draft(&state.db, req, Some(send_at))?;
    crate::DELIVERY_CHANGED.notify_one();
    let _ = app.emit("waftmail://data-changed", ());
    Ok(QueuedDelivery { delivery_id, send_at })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedDelivery {
    delivery_id: String,
    send_at: i64,
}

#[tauri::command(async)]
pub fn undo_scheduled_delivery(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<ComposeRequest>, String> {
    let draft = state.db.undo_scheduled_delivery(&id, Utc::now().timestamp_millis())?;
    if let Some(request) = &draft {
        sync::schedule_follow_up(&app, &state.db, &request.account_id, false);
        crate::DELIVERY_CHANGED.notify_one();
        let _ = app.emit("waftmail://data-changed", ());
    }
    Ok(draft)
}

#[tauri::command]
pub async fn edit_local_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    confirm_uncertain: bool,
) -> Result<Option<ComposeRequest>, String> {
    if let Some(req) = state.db.edit_draft(&id, confirm_uncertain)? {
        return Ok(Some(req));
    }
    let Some(msg) = state.db.get_message_for_security(&id)? else {
        return Ok(None);
    };
    if !msg.is_draft {
        return Ok(None);
    }
    let (edit_id, in_reply_to, references) = state.db.draft_edit_info(&msg.account_id, &id)?;
    let attachments = stage_message_files(&attachment_dir(&app)?, &state.db, &msg).await?;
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
        attachments,
    }))
}

pub(crate) fn persist_draft(
    db: &Database,
    req: ComposeRequest,
    send_at: Option<i64>,
) -> Result<String, String> {
    persist_draft_checked(db, req, send_at, crate::db::DraftWrite::Upsert)
}

pub(crate) fn persist_draft_checked(
    db: &Database,
    mut req: ComposeRequest,
    send_at: Option<i64>,
    write: crate::db::DraftWrite<'_>,
) -> Result<String, String> {
    let account = db.get_account(&req.account_id)?.ok_or("找不到发送账号")?;
    if send_at.is_some() {
        account.server_config.require_sending()?;
        if account.provider == ProviderKind::Outlook && account.auth_method == AuthMethod::Oauth {
            graph::validate_send_attachments(&req)?;
        }
    }
    let draft_id = match req.draft_id.as_deref() {
        Some(id) if id.starts_with("draft:") => id.to_owned(),
        Some(id)
            if id.contains(":draft:")
                && (db.draft_request(id)?.is_some()
                    || db.get_message_for_security(id)?.is_some_and(|message| {
                        message.is_draft
                            && id.starts_with(&format!("{}:draft:", message.account_id))
                    })) =>
        {
            id.to_owned()
        }
        _ => format!("draft:{}", Uuid::new_v4()),
    };
    req.draft_id = Some(draft_id.clone());
    let saved = req.clone();
    let now = Utc::now().timestamp_millis();
    let to_parts: Vec<Participant> = req
        .to
        .iter()
        .map(|e| Participant {
            name: e.clone(),
            email: e.clone(),
        })
        .collect();
    let cc_parts: Vec<Participant> = req
        .cc
        .iter()
        .map(|e| Participant {
            name: e.clone(),
            email: e.clone(),
        })
        .collect();
    let bcc_parts: Vec<Participant> = req
        .bcc
        .iter()
        .map(|e| Participant {
            name: e.clone(),
            email: e.clone(),
        })
        .collect();
    let snippet: String = req.text_body.trim().chars().take(140).collect();

    db.save_local_draft_checked(
        UpsertMessageInput {
            id: draft_id.clone(),
            account_id: account.id.clone(),
            folder_id: format!("{}:drafts", account.id),
            remote_uid: None,
            uid_validity: None,
            provider_msg_id: Some(draft_id.clone()),
            provider_thread_id: req.thread_id.clone(),
            rfc_message_id: format!("<{draft_id}@waftmail.local>"),
            in_reply_to: req.in_reply_to.unwrap_or_default(),
            reply_to: Vec::new(),
            references_header: req.references.unwrap_or_default(),
            subject: if req.subject.trim().is_empty() {
                "(无主题草稿)".into()
            } else {
                req.subject
            },
            snippet: if snippet.is_empty() {
                "(空白草稿)".into()
            } else {
                snippet
            },
            from: Participant {
                name: account.display_name,
                email: account.email,
            },
            to: to_parts,
            cc: cc_parts,
            bcc: bcc_parts,
            date: now,
            is_unread: false,
            is_starred: false,
            is_answered: false,
            is_draft: true,
            is_sent: false,
            is_trash: false,
            is_spam: false,
            in_inbox: false,
            html_body: req.html_body,
            text_body: req.text_body,
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            labels: vec![],
            attachments: saved.attachment_info(&draft_id),
            local_state: send_at.map(|_| "queued".into()),
        },
        &saved,
        send_at,
        write,
    )?;
    Ok(draft_id)
}

fn attachment_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join("attachments"))
        .map_err(|e| e.to_string())
}

async fn resolve_attachment_file(
    dir: &std::path::Path,
    db: &Database,
    attachment_id: &str,
) -> Result<(String, std::path::PathBuf), String> {
    let owner = db.attachment_account(attachment_id, None)?.ok_or("未找到该附件记录")?;
    let _cache = sync::attachment_cache_lock(&owner).await;
    let (att, account_id, provider_msg_id) = db
        .get_attachment_for_open(attachment_id)?
        .filter(|(_, account, _)| account == &owner)
        .ok_or("未找到该附件记录")?;
    let owned = dir.join(crate::mail::files::cache_key(&account_id));
    let declared_eml = att.mime_type.eq_ignore_ascii_case("message/rfc822");
    let unnamed_opaque = att.mime_type.eq_ignore_ascii_case("application/octet-stream")
        && matches!(att.filename.as_str(), "" | "attachment" | "attachment.bin");

    if let Some(p) = att
        .local_path
        .as_deref()
        .and_then(|s| std::path::Path::new(s).canonicalize().ok())
    {
        if p.is_file() && dir.canonicalize().is_ok_and(|root| p.starts_with(root)) {
            if declared_eml && !p.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("eml"))
                || unnamed_opaque
            {
                let original = att.filename.clone();
                let owned = owned.clone();
                let p = p.clone();
                let recovered = tokio::task::spawn_blocking(move || -> Result<Option<_>, String> {
                    use std::io::{Read, Seek};
                    let mut source = std::fs::File::open(p).map_err(|e| e.to_string())?;
                    let mut head = Vec::new();
                    if unnamed_opaque {
                        (&mut source).take(8192).read_to_end(&mut head).map_err(|e| e.to_string())?;
                        source.rewind().map_err(|e| e.to_string())?;
                    }
                    let detected = crate::mail::mime::forwarded_header(&head);
                    if !declared_eml && detected.is_none() {
                        return Ok(None);
                    }
                    let name = crate::mail::mime::eml_filename(detected.as_ref()
                        .and_then(|mail| mail.subject()).unwrap_or(&original));
                    let path = crate::mail::files::write_new(&owned, &name, source).map_err(|e| e.to_string())?;
                    Ok(Some((name, path)))
                }).await.map_err(|e| e.to_string())??;
                if let Some((name, path)) = recovered {
                    db.cache_eml_attachment(&att.id, &name, &path)?;
                    return Ok((name, path));
                }
            }
            return Ok((att.filename, p));
        }
    }
    if att.id.starts_with(&format!("{}:part:", att.message_id)) {
        use base64::Engine;
        let data = att
            .preview_data_url
            .as_deref()
            .and_then(|s| s.split_once(";base64,"))
            .ok_or("邮件未提供附件内容")?
            .1;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| e.to_string())?;
        let dest = {
            let owned = owned.clone();
            let filename = att.filename.clone();
            tokio::task::spawn_blocking(move || {
                crate::mail::files::write_new(&owned, &filename, bytes.as_slice())
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())??
        };
        db.update_attachment_local_path(&att.id, &dest.to_string_lossy())?;
        return Ok((att.filename, dest));
    }
    if let Some(req) = db.draft_request(&att.message_id)? {
        let idx = att
            .id
            .rsplit(':')
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or("附件索引无效")?;
        let a = req.attachments.get(idx).ok_or("找不到草稿附件")?;
        let bytes = crate::mail::files::attachment_bytes(a)?;
        let dest = {
            let owned = owned.clone();
            let filename = att.filename.clone();
            tokio::task::spawn_blocking(move || {
                crate::mail::files::write_new(&owned, &filename, bytes.as_slice())
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())??
        };
        db.update_attachment_local_path(&att.id, &dest.to_string_lossy())?;
        return Ok((att.filename, dest));
    }

    // Check if account is Gmail / Outlook OAuth to fetch bytes on demand
    let account = db
        .get_account(&account_id)?
        .ok_or_else(|| "找不到所属账号".to_string())?;
    if account.provider == ProviderKind::Demo {
        return Err("演示邮箱的示例附件仅包含元数据，连接真实邮箱后可打开或下载原文件".into());
    }
    if account.server_config.pop3.is_some() {
        return Err("POP3 附件的本地副本不可用".into());
    }

    let mut secret = load_secret(&account_id)?;
    let provider_attachment = att
        .id
        .strip_prefix(&format!("{}:att:", att.message_id))
        .unwrap_or(&att.id);
    enum DownloadedAttachment {
        Bytes(Vec<u8>),
        Streamed {
            file: crate::mail::files::StreamingNewFile,
            head: Vec<u8>,
        },
    }

    let via = crate::net_proxy::via(&account_id);
    let downloaded = match (&account.provider, &account.auth_method) {
        (ProviderKind::Gmail, AuthMethod::Oauth) => {
            let pmid = provider_msg_id.ok_or_else(|| "缺少 Gmail 消息 ID".to_string())?;
            let tok =
                oauth::ensure_fresh_access_token(db, &account_id, &account.provider, &mut secret)
                    .await?;
            DownloadedAttachment::Bytes(
                gmail::download_gmail_attachment(via, &tok, &pmid, provider_attachment).await?,
            )
        }
        (ProviderKind::Outlook, AuthMethod::Oauth) => {
            let pmid = provider_msg_id.ok_or_else(|| "缺少 Outlook 消息 ID".to_string())?;
            let tok =
                oauth::ensure_fresh_access_token(db, &account_id, &account.provider, &mut secret)
                    .await?;
            let (file, head) = graph::download_graph_attachment_streaming(
                via,
                &tok,
                &pmid,
                provider_attachment,
                &owned,
            )
            .await?;
            DownloadedAttachment::Streamed { file, head }
        }
        _ => {
            let (folder, epoch, uid) = db.imap_location(&att.message_id)?;
            let idx = att
                .id
                .rsplit(':')
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .ok_or("附件编号无效")?;
            let auth = account.auth_method == AuthMethod::Oauth;
            let cred = if auth {
                oauth::ensure_fresh_access_token(db, &account_id, &account.provider, &mut secret)
                    .await?
            } else {
                secret.password.ok_or("缺少账号凭据")?
            };
            DownloadedAttachment::Bytes(
                tokio::time::timeout(
                    std::time::Duration::from_secs(120),
                    imap::download_attachment(
                        via,
                        &account.server_config,
                        &account.email,
                        &cred,
                        auth,
                        &folder,
                        epoch,
                        uid,
                        idx,
                    ),
                )
                .await
                .map_err(|_| "下载附件超时")??,
            )
        }
    };
    let head = match &downloaded {
        DownloadedAttachment::Bytes(bytes) => bytes.as_slice(),
        DownloadedAttachment::Streamed { head, .. } => head.as_slice(),
    };
    let detected = unnamed_opaque
        .then(|| crate::mail::mime::forwarded_header(head))
        .flatten();
    let is_eml = declared_eml || detected.is_some();
    let name = if is_eml {
        crate::mail::mime::eml_filename(
            detected
                .as_ref()
                .and_then(|mail| mail.subject())
                .unwrap_or(&att.filename),
        )
    } else {
        att.filename
    };
    let dest = {
        let owned = owned.clone();
        let name = name.clone();
        tokio::task::spawn_blocking(move || match downloaded {
            DownloadedAttachment::Bytes(bytes) => {
                crate::mail::files::write_new(&owned, &name, bytes.as_slice())
                    .map_err(|e| e.to_string())
            }
            DownloadedAttachment::Streamed { file, .. } => {
                file.finalize(&name).map_err(|e| e.to_string())
            }
        })
        .await
        .map_err(|e| e.to_string())??
    };
    if is_eml {
        db.cache_eml_attachment(&att.id, &name, &dest)?;
    } else {
        db.update_attachment_local_path(&att.id, &dest.to_string_lossy())?;
    }
    Ok((name, dest))
}

pub(crate) async fn stage_message_files(
    dir: &std::path::Path,
    db: &Database,
    msg: &MessageDetail,
) -> Result<Vec<crate::models::ComposeAttachment>, String> {
    let mut attachments: Vec<crate::models::ComposeAttachment> = Vec::new();
    for att in &msg.attachments {
        let staged = async {
            let (_, path) = resolve_attachment_file(dir, db, &att.id).await?;
            tokio::task::spawn_blocking(move || {
                let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
                crate::mail::files::stage_reader(file)
            })
            .await
            .map_err(|e| e.to_string())?
        }
        .await;
        match staged {
            Ok(file) => attachments.push(crate::models::ComposeAttachment {
                filename: att.filename.clone(),
                mime_type: att.mime_type.clone(),
                data_base64: String::new(),
                staged_id: Some(file.staged_id),
                size: Some(file.size),
            }),
            Err(e) => {
                for a in attachments {
                    if let Some(id) = a.staged_id {
                        crate::mail::files::discard_staged(&id);
                    }
                }
                return Err(format!("未能取得原附件「{}」：{e}", att.filename));
            }
        }
    }
    Ok(attachments)
}

#[tauri::command]
pub async fn prepare_forward_attachments(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
) -> Result<Vec<crate::models::ComposeAttachment>, String> {
    let msg = state
        .db
        .get_message_for_security(&message_id)?
        .ok_or("找不到原邮件")?;
    stage_message_files(&attachment_dir(&app)?, &state.db, &msg).await
}

pub(crate) fn open_warning(
    db: &Database,
    message_id: &str,
    target_reason: Option<&str>,
) -> Result<Option<String>, String> {
    let verdict = db.local_verdict(message_id)?;
    let message_reason = (verdict.risk_level == "danger").then_some("这封邮件已被标记为高风险。");
    let reasons = message_reason
        .into_iter()
        .chain(target_reason)
        .collect::<Vec<_>>();
    Ok((!reasons.is_empty()).then(|| reasons.join(" ")))
}

#[tauri::command]
pub fn preview_mail_link(url: String) -> Result<security::LinkPreview, String> {
    let target = url::Url::parse(&url).map_err(|_| "链接地址无效")?;
    Ok(security::link_preview(&target))
}

#[tauri::command(async)]
pub fn open_mail_link(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
    url: String,
    display: String,
    confirmed: bool,
) -> Result<Option<String>, String> {
    let target = url::Url::parse(&url).map_err(|_| "链接地址无效")?;
    if !matches!(target.scheme(), "https" | "http" | "mailto") {
        return Err("不支持打开此类型的邮件链接".into());
    }
    if !confirmed {
        let sender = state.db.message_sender(&message_id)?;
        let reason = security::link_open_warning(&target, &display)
            .or_else(|| security::brand_action_warning(&target, &display, &sender));
        let warning = open_warning(&state.db, &message_id, reason)?;
        if warning.is_some() {
            return Ok(warning);
        }
    }
    app.opener()
        .open_url(target.as_str(), None::<&str>)
        .map_err(|e| e.to_string())?;
    Ok(None)
}

#[tauri::command]
pub async fn open_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    attachment_id: String,
    confirmed: bool,
) -> Result<Option<String>, String> {
    if !confirmed {
        let (att, _, _) = state
            .db
            .get_attachment_for_open(&attachment_id)?
            .ok_or("未找到该附件记录")?;
        let warning = open_warning(
            &state.db,
            &att.message_id,
            security::attachment_open_warning(&att.filename, &att.mime_type),
        )?;
        if warning.is_some() {
            return Ok(warning);
        }
    }
    let (filename, path) =
        resolve_attachment_file(&attachment_dir(&app)?, &state.db, &attachment_id).await?;
    if !confirmed {
        use std::io::Read;
        let mut prefix = Vec::with_capacity(4);
        std::fs::File::open(&path)
            .and_then(|file| file.take(4).read_to_end(&mut prefix))
            .map_err(|e| format!("无法检查附件内容：{e}"))?;
        if let Some(reason) = security::attachment_content_warning(&prefix) {
            return Ok(Some(reason.to_string()));
        }
    }
    app.opener()
        .open_path(path.to_string_lossy().as_ref(), None::<&str>)
        .map_err(|e| format!("无法打开附件 {filename}: {e}"))?;
    Ok(None)
}

/// A copy saved in the Downloads folder. `name` can differ from the attachment's file name
/// when a file of that name already exists.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFile {
    pub path: String,
    pub name: String,
}

#[tauri::command]
pub async fn save_attachment_to_downloads(
    app: AppHandle,
    state: State<'_, AppState>,
    attachment_id: String,
) -> Result<SavedFile, String> {
    let (filename, src) = resolve_attachment_file(&attachment_dir(&app)?, &state.db, &attachment_id).await?;
    let dl_dir = app
        .path()
        .download_dir()
        .map_err(|e| format!("无法定位下载目录: {e}"))?;
    let filename_for_write = filename.clone();
    let dest = tokio::task::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
        std::fs::create_dir_all(&dl_dir).map_err(|e| e.to_string())?;
        let source = std::fs::File::open(src).map_err(|e| e.to_string())?;
        crate::mail::files::write_new(&dl_dir, &filename_for_write, source)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(SavedFile {
        name: dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(filename),
        path: dest.to_string_lossy().into_owned(),
    })
}

/// What the reader does after the 退订 action.
#[derive(Debug, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum UnsubscribeOutcome {
    /// The sender accepted the one-click request.
    Unsubscribed,
    /// Open the sender's page through `open_mail_link`.
    OpenPage { url: String, one_click_failed: bool },
    /// Prefill a message from the receiving account to the list's address.
    ComposeMail { to: Vec<String>, subject: String, body: String },
}

pub(crate) fn unsubscribe_plan(
    db: &Database,
    message_id: &str,
) -> Result<crate::mail::unsubscribe::Plan, String> {
    let msg = db.get_message_for_security(message_id)?.ok_or("找不到原邮件")?;
    let verdict = db.local_verdict(message_id)?;
    crate::mail::unsubscribe::plan(&msg, &verdict.risk_level)
        .ok_or_else(|| "这封邮件没有可用的退订方式".into())
}

#[tauri::command]
pub async fn unsubscribe_message(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<UnsubscribeOutcome, String> {
    use crate::mail::unsubscribe::{send_one_click, Plan};
    Ok(match unsubscribe_plan(&state.db, &message_id)? {
        Plan::OneClick(url) => match send_one_click(&url).await {
            Ok(()) => UnsubscribeOutcome::Unsubscribed,
            Err(error) => {
                tracing::warn!("one-click unsubscribe did not complete: {error}");
                UnsubscribeOutcome::OpenPage { url: url.into(), one_click_failed: true }
            }
        },
        Plan::Page(url) => UnsubscribeOutcome::OpenPage { url: url.into(), one_click_failed: false },
        Plan::Mail(mail) => UnsubscribeOutcome::ComposeMail {
            to: mail.to,
            subject: mail.subject,
            body: mail.body,
        },
    })
}

fn sanitize_header_value(raw: &str) -> String {
    raw.replace(['\r', '\n'], " ").trim().to_string()
}

fn format_participant_header(p: &Participant) -> String {
    let email = sanitize_header_value(&p.email);
    let name = sanitize_header_value(&p.name);
    if name.is_empty() {
        email
    } else if email.is_empty() {
        name
    } else {
        format!("\"{}\" <{}>", name.replace('"', "\\\""), email)
    }
}

pub(crate) fn build_rfc822_eml(msg: &MessageDetail) -> String {
    let dt = chrono::DateTime::<Utc>::from_timestamp_millis(msg.date).unwrap_or_else(Utc::now);
    let date_header = dt.to_rfc2822();
    let msg_id = if msg.rfc_message_id.trim().is_empty() {
        format!("<{}@waftmail.local>", msg.id)
    } else {
        sanitize_header_value(&msg.rfc_message_id)
    };

    let mut headers = Vec::new();
    headers.push(format!("From: {}", format_participant_header(&msg.from)));
    if let Some(addresses) = msg.reply_to.as_ref().filter(|a| !a.is_empty()) {
        let line = addresses.iter().map(format_participant_header).collect::<Vec<_>>().join(", ");
        headers.push(format!("Reply-To: {line}"));
    }
    if !msg.to.is_empty() {
        let to_line = msg
            .to
            .iter()
            .map(format_participant_header)
            .collect::<Vec<_>>()
            .join(", ");
        headers.push(format!("To: {to_line}"));
    }
    if !msg.cc.is_empty() {
        let cc_line = msg
            .cc
            .iter()
            .map(format_participant_header)
            .collect::<Vec<_>>()
            .join(", ");
        headers.push(format!("Cc: {cc_line}"));
    }
    headers.push(format!("Subject: {}", sanitize_header_value(&msg.subject)));
    headers.push(format!("Date: {date_header}"));
    headers.push(format!("Message-ID: {msg_id}"));
    if let Some(ref unsub) = msg.list_unsubscribe {
        if !unsub.trim().is_empty() {
            headers.push(format!("List-Unsubscribe: {}", sanitize_header_value(unsub)));
        }
    }
    headers.push("MIME-Version: 1.0".into());

    let has_text = !msg.text_body.trim().is_empty();
    let has_html = !msg.html_body.trim().is_empty();

    if has_text && has_html {
        let boundary = format!("----=_WaftmailPart_{}", msg.id.replace('-', ""));
        headers.push(format!(
            "Content-Type: multipart/alternative; boundary=\"{boundary}\""
        ));
        format!(
            "{}\r\n\r\n--{boundary}\r\nContent-Type: text/plain; charset=\"UTF-8\"\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{}\r\n\r\n--{boundary}\r\nContent-Type: text/html; charset=\"UTF-8\"\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{}\r\n\r\n--{boundary}--\r\n",
            headers.join("\r\n"),
            msg.text_body,
            msg.html_body
        )
    } else if has_html {
        headers.push("Content-Type: text/html; charset=\"UTF-8\"".into());
        headers.push("Content-Transfer-Encoding: 8bit".into());
        format!("{}\r\n\r\n{}\r\n", headers.join("\r\n"), msg.html_body)
    } else {
        headers.push("Content-Type: text/plain; charset=\"UTF-8\"".into());
        headers.push("Content-Transfer-Encoding: 8bit".into());
        format!("{}\r\n\r\n{}\r\n", headers.join("\r\n"), msg.text_body)
    }
}

#[tauri::command(async)]
pub fn get_message_raw_source(
    state: State<'_, AppState>,
    message_id: String,
) -> Result<String, String> {
    let msg = state
        .db
        .get_message_for_security(&message_id)?
        .ok_or_else(|| "未找到该邮件记录".to_string())?;
    Ok(build_rfc822_eml(&msg))
}

#[tauri::command(async)]
pub fn export_message_eml(
    app: AppHandle,
    state: State<'_, AppState>,
    message_id: String,
) -> Result<String, String> {
    let msg = state
        .db
        .get_message_for_security(&message_id)?
        .ok_or_else(|| "未找到该邮件记录".to_string())?;
    let eml = build_rfc822_eml(&msg);
    let dl_dir = app
        .path()
        .download_dir()
        .map_err(|e| format!("无法定位下载目录: {e}"))?;
    std::fs::create_dir_all(&dl_dir).map_err(|e| e.to_string())?;

    let sanitized: String = msg
        .subject
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = sanitized.trim().trim_matches('.');
    let stem: String = if trimmed.is_empty() {
        let short: String = msg.id.chars().take(8).collect();
        format!("message_{short}")
    } else {
        trimmed.chars().take(64).collect()
    };

    let dest = crate::mail::files::write_new(&dl_dir, &format!("{stem}.eml"), eml.as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(format!("已下载邮件到下载文件夹：{}", dest.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn concurrent_attachment_opens_reuse_the_first_persisted_copy() {
        let root = crate::perf_tests::scratch();
        let db = Database::open_in_memory().unwrap();
        let a = crate::perf_tests::add_account(&db, "open-twice");
        let mut m = crate::perf_tests::mail(&a, &format!("{a}:inbox"), 1, String::new());
        let id = format!("{}:part:0", m.id);
        m.attachments.push(crate::models::AttachmentInfo {
            id: id.clone(), message_id: m.id.clone(), filename: "hello.txt".into(),
            mime_type: "text/plain".into(), size: 5, is_inline: false, local_path: None,
            content_id: None, preview_data_url: Some("data:text/plain;base64,aGVsbG8=".into()),
        });
        db.upsert_message(m).unwrap();
        let (left, right) = tokio::join!(
            resolve_attachment_file(&root, &db, &id),
            resolve_attachment_file(&root, &db, &id),
        );
        let (_, path) = left.unwrap();
        assert_eq!(path.canonicalize().unwrap(), right.unwrap().1.canonicalize().unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn account_validation_names_an_smtp_service_in_the_pop3_field() {
        use crate::models::{Pop3Config, Pop3Security};
        use std::time::Duration;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = ServerConfig {
            pop3: Some(Pop3Config { host: "127.0.0.1".into(), port, security: Pop3Security::StartTls }),
            smtp_host: "127.0.0.1".into(),
            smtp_port: port,
            smtp_tls: "starttls".into(),
            ..Default::default()
        };
        let fixture = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.write_all(b"220 fixture.example.test SMTP service ready\r\n").await.unwrap();
            let mut byte = [0; 1];
            assert_eq!(socket.read(&mut byte).await.unwrap(), 0);
            assert!(tokio::time::timeout(Duration::from_millis(100), listener.accept()).await.is_err());
        };
        let check = test_imap_connection(config, "fixture@example.invalid".into(), "fixture".into(), None, None);
        let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(check, fixture) })
            .await.unwrap();
        assert!(!result.ok);
        assert_eq!(result.message, "这个端口提供的是 SMTP 发信服务，请填写 POP3 收信端口。");
    }

    #[tokio::test]
    async fn password_connection_requires_a_smtp_configuration_before_any_network_request() {
        let cfg = ServerConfig {
            imap_host: "unused.invalid".into(),
            imap_port: 993,
            imap_tls: true,
            ..Default::default()
        };
        let result = check_password_connection(crate::net_proxy::Via::General, &cfg, "fixture@example.invalid", "fixture").await;
        assert!(!result.ok);
        assert!(result.message.contains("SMTP"));
    }

    #[test]
    fn unsubscribe_outcomes_keep_the_shape_the_reader_reads() {
        let json = |outcome| serde_json::to_value(outcome).unwrap();
        assert_eq!(json(UnsubscribeOutcome::Unsubscribed), serde_json::json!({"kind": "unsubscribed"}));
        assert_eq!(
            json(UnsubscribeOutcome::OpenPage { url: "https://lists.example.com/u".into(), one_click_failed: true }),
            serde_json::json!({"kind": "openPage", "url": "https://lists.example.com/u", "oneClickFailed": true})
        );
        assert_eq!(
            json(UnsubscribeOutcome::ComposeMail {
                to: vec!["leave@lists.example.com".into()],
                subject: "unsubscribe".into(),
                body: String::new(),
            }),
            serde_json::json!({"kind": "composeMail", "to": ["leave@lists.example.com"], "subject": "unsubscribe", "body": ""})
        );
    }

    #[test]
    fn build_rfc822_eml_includes_headers_and_multipart() {
        let msg = MessageDetail {
            reply_to: Some(vec![]),
            security_analysis: None,
            id: "msg-123".into(),
            thread_id: "thr-1".into(),
            account_id: "acc-1".into(),
            remote_uid: Some(42),
            rfc_message_id: "<abc@example.com>".into(),
            subject: "测试主题 Subject".into(),
            snippet: "Hello".into(),
            from: Participant {
                name: "Alice".into(),
                email: "alice@example.com".into(),
            },
            to: vec![Participant {
                name: "Bob".into(),
                email: "bob@example.com".into(),
            }],
            cc: vec![],
            bcc: vec![],
            date: 1_700_000_000_000,
            is_unread: false,
            is_starred: false,
            is_answered: false,
            is_sent: false,
            is_draft: false,
            is_spam: false,
            body_version: None,
            html_body: "<p>Hello HTML</p>".into(),
            text_body: "Hello Text".into(),
            tracker_count: 0,
            tracker_vendors: vec![],
            otp_code: None,
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            attachments: vec![],
            local_state: None,
        };
        let eml = build_rfc822_eml(&msg);
        assert!(eml.contains("From: \"Alice\" <alice@example.com>"));
        assert!(eml.contains("To: \"Bob\" <bob@example.com>"));
        assert!(eml.contains("Subject: 测试主题 Subject"));
        assert!(eml.contains("Message-ID: <abc@example.com>"));
        assert!(eml.contains("multipart/alternative"));
        assert!(eml.contains("Hello Text"));
        assert!(eml.contains("<p>Hello HTML</p>"));
    }
}
