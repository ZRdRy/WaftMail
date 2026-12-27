mod account_sync;
pub mod ai;
mod agent;
mod autostart;
pub mod commands;
mod compose_window;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod context_menu;
pub mod credentials;
pub mod db;
pub mod decision;
mod desktop_update;
mod http;
pub mod mail;
pub mod models;
#[cfg(test)]
mod perf_tests;
#[cfg(test)]
mod decision_tests;
pub mod privacy;
pub mod providers;
#[cfg(test)]
mod reliability_tests;
pub mod security;
pub mod translate;
mod tray;
mod menu_bar;
mod local_network;
mod net_proxy;
mod todos;
mod mail_notifications;
mod sign_in;
mod sign_in_notch;
mod main_window;
#[cfg(target_os = "windows")]
mod windows_appearance;

use commands::AppState;
use db::Database;
use std::path::Path;
use tauri::{Emitter, Manager};

// Budget MIME construction across interactive and scheduled sends. Acquire before
// claiming a draft so waiting for capacity never looks like an interrupted delivery.
pub(crate) static DELIVERY_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
pub(crate) static DELIVERY_CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Gives every stored message that has no risk verdict yet its verdict (after an update
/// changed the rules, that is the whole mailbox), 32 messages at a time.
///
/// `announce` makes the window read everything again. It used to run after every batch,
/// which on a large mailbox meant hundreds of full refreshes in a row. It now runs after
/// the first batch, then at most once per `pause`, and once more when the work is done, so
/// the window ends up showing exactly the same verdicts.
pub(crate) fn backfill_security(db: &Database, pause: std::time::Duration, mut announce: impl FnMut()) {
    let mut cursor = String::new();
    let mut announced_at: Option<std::time::Instant> = None;
    let mut unannounced = false;
    loop {
        match db.backfill_security_batch(&cursor) {
            Ok(Some(last)) => cursor = last,
            Ok(None) => break,
            Err(e) => {
                tracing::error!("本地邮件风险检查失败: {e}");
                break;
            }
        }
        if announced_at.is_none_or(|at| at.elapsed() >= pause) {
            announce();
            announced_at = Some(std::time::Instant::now());
            unannounced = false;
        } else {
            unannounced = true;
        }
        std::thread::yield_now();
    }
    if unannounced {
        announce();
    }
    db.shrink_memory();
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupIssue {
    stage: &'static str,
    detail: String,
    database_path: Option<String>,
}

fn open_startup_database(path: &Path) -> Result<Database, StartupIssue> {
    let failure = |stage, detail| StartupIssue {
        stage,
        detail,
        database_path: Some(path.to_string_lossy().into_owned()),
    };
    let db = Database::open(path).map_err(|e| failure("打开邮件数据库", e))?;
    db.migrate_security_rules_v2_once()
        .and_then(|_| db.ensure_security_ruleset(security::SECURITY_RULESET_VERSION))
        .map_err(|e| failure("升级邮件安全规则", e))?;
    db.recover_deliveries()
        .map_err(|e| failure("恢复发件箱", e))?;
    Ok(db)
}

#[tauri::command]
fn get_startup_issue(app: tauri::AppHandle) -> Option<StartupIssue> {
    app.try_state::<StartupIssue>().map(|issue| issue.inner().clone())
}

pub fn apply_window_theme(app: &tauri::AppHandle, theme: &str) {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let native_theme = match theme {
            "light" => Some(tauri::Theme::Light),
            "dark" => Some(tauri::Theme::Dark),
            _ => None,
        };
        for window in app.webview_windows().values() {
            let _ = window.set_theme(native_theme);
            #[cfg(target_os = "windows")]
            windows_appearance::apply(
                window,
                native_theme.unwrap_or_else(|| window.theme().unwrap_or(tauri::Theme::Light)),
            );
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = (app, theme);
}

#[cfg(target_os = "windows")]
fn windows_installer_language(bundle_id: &str) -> Option<&'static str> {
    let key = windows_registry::CURRENT_USER.open(format!("Software\\{bundle_id}")).ok()?;
    // NSIS stores the Windows language ID for the selected language.
    match key.get_u32("InstallerLanguage").ok()? {
        2052 => Some("zh-CN"),
        1028 => Some("zh-Hant"),
        1033 => Some("en"),
        1041 => Some("ja"),
        1036 => Some("fr"),
        1034 => Some("es"),
        _ => None,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = tauri::generate_context!();
    if let Some(code) = agent::cli::run_if_requested(&context.config().identifier) {
        std::process::exit(code);
    }

    let _ = rustls::crypto::ring::default_provider().install_default();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "waftmail=info".into()),
        )
        .init();

    #[cfg(target_os = "windows")]
    mail_notifications::windows_sender::identify_process(&context.config().identifier);
    let builder = tauri::Builder::default();
    // A second launch (say from the Start menu while Waft sits in the tray) brings back the
    // running window instead of opening the same mailbox twice. macOS does this itself.
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        if !autostart::args_request_minimized(&args) {
            tray::show_main(app);
        }
    }));
    let builder = builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init());
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());

    let builder = builder.on_window_event(|window, event| match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            if tray::hide_instead_of_closing(window) {
                api.prevent_close();
            }
        }
        #[cfg(target_os = "windows")]
        tauri::WindowEvent::ThemeChanged(theme) => {
            if let Some(window) = window.get_webview_window(window.label()) {
                windows_appearance::apply(&window, *theme);
            }
        }
        _ => {}
    });

    let cli_minimized = autostart::launched_minimized_from_args();
    let context = {
        let mut context = context;
        for window in &mut context.config_mut().app.windows {
            #[cfg(any(target_os = "windows", target_os = "linux"))]
            {
                window.transparent = false;
            }
            // A background start builds no window until someone asks for it (see `setup`).
            if cli_minimized && window.label == tray::MAIN_WINDOW {
                window.create = false;
            }
        }
        context
    };

    builder
        .manage(compose_window::ComposeWindows::default())
        .setup(move |app| {
            app.manage(main_window::MainWindow::new(app.handle()));
            // A background start built no window; the first request for one does.
            if app.get_webview_window(tray::MAIN_WINDOW).is_none() {
                main_window::start_released(app.handle());
            }
            #[cfg(target_os = "windows")]
            apply_window_theme(app.handle(), "system");
            let storage = app.path().app_data_dir()
                .map_err(|e| StartupIssue {
                    stage: "查找本地邮件数据",
                    detail: e.to_string(),
                    database_path: None,
                })
                .and_then(|dir| open_startup_database(&dir.join("waftmail.sqlite")).map(|db| (dir, db)));
            let (data_dir, db) = match storage {
                Ok(storage) => storage,
                Err(issue) => {
                    tracing::error!(stage = issue.stage, detail = %issue.detail, "无法启动邮件数据库");
                    app.manage(issue);
                    tray::show_main(app.handle());
                    return Ok(());
                }
            };
            #[cfg(target_os = "windows")]
            if let Some(language) = windows_installer_language(&app.config().identifier) {
                if let Err(error) = db.initialize_ui_language(language) {
                    tracing::warn!(%error, "Could not initialize the interface language");
                }
            }
            mail::files::set_staging_dir(data_dir.join("staged-attachments"));
            providers::domain_icon::set_cache_dir(data_dir.join("domain-icons"));
            // Sample mail is only for a mailbox with no real account. Once one exists, the
            // samples go (also for those who added an account before this rule) and never
            // come back; a brand-new install still starts with them.
            if let Err(e) = commands::retire_demo_mailbox(&db, &data_dir.join("attachments")) {
                tracing::error!("移除示例邮箱失败: {e}");
            }
            let _ = db.seed_demo_if_empty();
            let _ = db.ensure_demo_phishing_sample();
            // Some time after launch, drop staged attachment files nothing refers to any more,
            // migrate any legacy SQLite inline image previews to deduplicated disk files, and
            // compact free pages / stale attachment files without blocking app startup.
            let sweep_app = app.handle().clone();
            let sweep_db = db.clone();
            let sweep_attachments_dir = data_dir.join("attachments");
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                if let Err(error) = mail::cache::migrate_all_previews_and_compact(
                    &sweep_db,
                    &sweep_attachments_dir,
                )
                .await
                {
                    tracing::warn!("后台整理本地附件预览与数据库空间失败: {error}");
                }
                if let Err(error) = mail::cache::sweep_all_orphan_attachments(
                    &sweep_db,
                    &sweep_attachments_dir,
                    std::time::Duration::from_secs(900),
                )
                .await
                {
                    tracing::warn!("清理过期孤立附件缓存失败: {error}");
                }
                tokio::time::sleep(std::time::Duration::from_secs(37)).await;
                loop {
                    // Never age out an attachment of a compose window left open overnight.
                    if !sweep_app.webview_windows().keys().any(|label| label.starts_with(compose_window::LABEL_PREFIX)) {
                        let db = sweep_db.clone();
                        let _ = tauri::async_runtime::spawn_blocking(move || {
                            if let Ok(referenced) = db.referenced_staged_ids() {
                                mail::files::sweep_staged(&referenced);
                            }
                        }).await;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(6 * 3600)).await;
                }
            });
            let delivery_db = db.clone();
            let delivery_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let Ok(slot) = DELIVERY_SLOTS.acquire().await else { break };
                    let activity = match desktop_update::begin_activity() {
                        Ok(activity) => activity,
                        Err(_) => {
                            drop(slot);
                            DELIVERY_CHANGED.notified().await;
                            continue;
                        }
                    };
                    match delivery_db.claim_delivery(chrono::Utc::now().timestamp_millis()) {
                        Ok(Some((id, req))) => {
                            // Each message goes out on its own task: one slow server no
                            // longer holds back mail queued for other accounts.
                            let db = delivery_db.clone();
                            let app = delivery_app.clone();
                            tauri::async_runtime::spawn(async move {
                                let _activity = activity;
                                let _slot = slot;
                                let _sending = mail::sync::outgoing_lock(&req.account_id).await;
                                let result = mail::sync::send_message_now(&app, &db, &req)
                                    .await
                                    .unwrap_or_else(|detail| models::SendResponse {
                                        outcome: models::SendOutcome::Failed,
                                        message_id: None,
                                        detail,
                                    });
                                if let Err(e) = db.finish_delivery(&id, &result) {
                                    tracing::error!("保存投递状态失败: {e}");
                                } else if result.outcome != models::SendOutcome::Uncertain {
                                    mail::sync::schedule_follow_up(&app, &db, &req.account_id, false);
                                }
                                main_window::announce_delivery(&app, &result);
                                let _ = app.emit("waftmail://data-changed", ());
                            });
                        }
                        Ok(None) => {
                            drop(activity);
                            drop(slot);
                            match delivery_db.next_delivery_at() {
                                Ok(Some(due)) => {
                                    let delay = due
                                        .saturating_sub(chrono::Utc::now().timestamp_millis())
                                        .max(0) as u64;
                                    let _ = tokio::time::timeout(
                                        std::time::Duration::from_millis(delay),
                                        DELIVERY_CHANGED.notified(),
                                    )
                                    .await;
                                }
                                Ok(None) => DELIVERY_CHANGED.notified().await,
                                Err(e) => {
                                    tracing::error!("读取下次投递时间失败: {e}");
                                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                                }
                            }
                        }
                        Err(e) => {
                            drop(activity);
                            drop(slot);
                            tracing::error!("读取发件箱失败: {e}");
                            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                        }
                    }
                }
            });
            let security_db = db.clone();
            let security_app = app.handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                backfill_security(&security_db, std::time::Duration::from_millis(1500), || {
                    let _ = security_app.emit("waftmail://data-changed", ());
                });
            });

            let saved_settings = db.get_settings().unwrap_or_default();
            net_proxy::apply(&saved_settings);
            apply_window_theme(app.handle(), &saved_settings.theme);
            tray::create(app.handle(), &saved_settings.language);
            #[cfg(not(target_os = "macos"))]
            tray::track_unread(app.handle(), &db);
            #[cfg(target_os = "macos")]
            menu_bar::setup(app.handle(), &db, &saved_settings);
            #[cfg(target_os = "macos")]
            local_network::setup(app.handle());

            if saved_settings.launch_at_login {
                if let Err(err) = autostart::apply(app.handle(), true, saved_settings.start_minimized) {
                    tracing::warn!(%err, "刷新开机自启项失败");
                }
            }
            if cli_minimized || saved_settings.start_minimized {
                // Out of sight where there is a way back (the Dock, the tray icon);
                // otherwise minimized in the taskbar.
                let way_back = cfg!(target_os = "macos") || tray::is_ready();
                match app.get_webview_window(tray::MAIN_WINDOW) {
                    Some(window) if way_back => {
                        main_window::remember_frame(app.handle());
                        let _ = window.hide();
                        main_window::hidden(app.handle());
                        #[cfg(target_os = "macos")]
                        menu_bar::window_hidden(app.handle());
                    }
                    Some(window) => {
                        let _ = window.show();
                        let _ = window.minimize();
                    }
                    None if way_back => {
                        #[cfg(target_os = "macos")]
                        menu_bar::window_hidden(app.handle());
                    }
                    None => {
                        let _ = main_window::open(app.handle(), main_window::Then::Minimize);
                    }
                }
            }

            if let Some(window) = app.get_webview_window(tray::MAIN_WINDOW) {
                main_window::prepare(&window);
            }

            tauri::async_runtime::spawn(mail::sync::background_sync(app.handle().clone(), db.clone()));
            #[cfg(all(debug_assertions, target_os = "macos"))]
            sign_in_notch::deliver_test_letters(app.handle().clone(), db.clone());
            tauri::async_runtime::spawn(todos::background_scan(app.handle().clone(), db.clone()));
            app.manage(account_sync::WebDavSync::default());
            tauri::async_runtime::spawn(account_sync::background(app.handle().clone(), db.clone()));
            // Mail that arrived while the decision model was off or unreachable is caught up
            // on shortly after launch.
            let (decision_app, decision_db) = (app.handle().clone(), db.clone());
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(8)).await;
                decision::schedule(&decision_app, &decision_db);
            });

            app.manage(AppState { db });
            app.manage(agent::Bridge::default());
            if let Err(error) = app.state::<agent::Bridge>().restore(app.handle(), &app.state::<AppState>().db) {
                tracing::warn!(%error, "Could not restore Agent access");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            mail_notifications::permission::notification_permission,
            mail_notifications::permission::request_notification_permission,
            mail_notifications::permission::open_notification_settings,
            get_startup_issue,
            main_window::release_main_window,
            main_window::keep_main_window,
            main_window::take_released_view,
            main_window::take_missed_events,
            account_sync::webdav_status,
            account_sync::preview_webdav_sync,
            account_sync::confirm_webdav_sync,
            account_sync::cancel_webdav_preview,
            account_sync::inspect_webdav_certificate,
            local_network::open_local_network_settings,
            account_sync::sync_webdav_accounts,
            account_sync::disconnect_webdav,
            account_sync::vault::webdav_credentials_status,
            account_sync::vault::prepare_webdav_credentials,
            account_sync::vault::confirm_webdav_credentials,
            account_sync::vault::retry_webdav_credentials,
            account_sync::vault::preview_webdav_credential_restore,
            account_sync::vault::confirm_webdav_credential_restore,
            account_sync::vault::cancel_webdav_credential_preview,
            account_sync::vault::disable_webdav_credentials,
            agent::get_agent_access,
            agent::save_agent_access,
            compose_window::open_compose_window,
            compose_window::compose_window_draft,
            desktop_update::desktop_update_target,
            desktop_update::reserve_desktop_update,
            desktop_update::release_desktop_update,
            desktop_update::restart_after_update,
            commands::get_decision_config,
            commands::save_decision_config,
            commands::decision_backfill,
            commands::test_decision_connection,
            commands::decision_check_draft,
            commands::get_message_triage,
            commands::get_decision_status,
            commands::decision_retry,
            commands::set_thread_triage,
            commands::get_triage_counts,
            commands::list_provider_presets,
            commands::discover_email_autoconfig,
            commands::get_domain_icon,
            commands::test_imap_connection,
            commands::add_password_account,
            commands::start_oauth_account,
            commands::list_accounts,
            commands::update_account_profile,
            commands::edit_account_profile,
            commands::update_account_password,
            commands::update_account_outgoing,
            commands::review_sync_ops,
            commands::dismiss_review_op,
            commands::retry_review_flag,
            commands::account_removal_counts,
            commands::local_storage_info,
            commands::clear_local_storage,
            commands::remove_account,
            commands::list_folders,
            commands::update_folder_meta,
            commands::create_folder,
            commands::rename_folder,
            commands::delete_folder,
            commands::set_folder_hidden,
            commands::list_threads,
            commands::get_thread_detail,
            commands::get_message_body,
            commands::load_inline_images,
            commands::set_message_spam,
            commands::undo_message_spam,
            commands::mutate_threads,
            commands::move_with_undo,
            commands::undo_moves,
            commands::discard_drafts,
            commands::restore_messages,
            commands::mark_folder_read,
            commands::restore_unread,
            commands::sync_account,
            commands::search_messages,
            commands::suggest_contacts,
            commands::preview_contact_import,
            commands::import_contacts_csv,
            commands::export_contacts_csv,
            commands::send_message,
            commands::allow_image_sender,
            commands::revoke_image_sender,
            commands::list_allowed_image_senders,
            commands::get_settings,
            commands::save_settings,
            commands::trim_memory,
            commands::get_cache_stats,
            commands::get_cached_security_analysis,
            commands::analyze_email_security,
            commands::verify_sender_domain,
            commands::get_ai_config,
            todos::list_mail_todos,
            todos::extract_mail_todos,
            todos::update_mail_todo,
            todos::add_mail_todo,
            todos::rename_mail_todo,
            commands::save_ai_config,
            commands::test_ai_connection,
            commands::ai_generate_reply,
            commands::ai_ask_mail_selection,
            commands::ai_polish_draft,
            commands::ai_cancel,
            commands::get_translation_config,
            commands::save_translation_config,
            commands::test_translation_config,
            commands::translate_segments,
            commands::clear_translation_cache,
            commands::save_draft,
            commands::stage_attachment,
            commands::queue_delivery,
            commands::undo_scheduled_delivery,
            commands::edit_local_draft,
            commands::open_attachment,
            commands::open_mail_link,
            commands::preview_mail_link,
            commands::prepare_forward_attachments,
            commands::save_attachment_to_downloads,
            commands::unsubscribe_message,
            commands::export_message_eml,
            commands::get_message_raw_source,
            menu_bar::menu_bar_icon_in_view,
        ])
        .build(context)
        .expect("error while running Waft")
        .run(|app, event| {
            // The last window going away asks the app to quit (`code` is only set when
            // something called for an exit). Not when Waft released that window itself.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = &event {
                if main_window::is_released(app) {
                    api.prevent_exit();
                }
            }
            // macOS: clicking the Dock icon while the window is hidden brings it back.
            match event {
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { has_visible_windows: false, .. } => tray::show_main(app),
                tauri::RunEvent::Exit => {
                    #[cfg(target_os = "macos")]
                    context_menu::remove();
                    if let Some(bridge) = app.try_state::<agent::Bridge>() {
                        bridge.stop();
                    }
                }
                _ => {}
            }
        });
}
