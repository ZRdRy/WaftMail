# 03 后端 IPC 与运行时清单（Tauri → `waftmail-core` + GPUI）

> 基线：分支 `codex/gpui-native-rewrite`，后端代码与 `main` 的 `1bdc883`（#89）一致，`src-tauri` 版本 0.4.7。
> 数字均由 `grep` 或脚本统计。行数是 `wc -l` 的结果，包含注释和内联测试。
> 本文只做盘点，不改任何代码。历史修复和回归测试见 `05-history-fixes-and-regression-matrix.md`。

---

## 0. 摘要

| 项目 | 数量 / 结论 |
| --- | --- |
| `#[tauri::command]` | **123** 个，定义与 `lib.rs` 的 `generate_handler!` 注册一一对应。`agent::get_agent_access` 和 `save_agent_access` 只在 macOS 注册 |
| 命令线程模型 | 16 个同步 `fn`，Tauri 在**主线程**执行（下表标「主」）。58 个 `#[tauri::command(async)]` 同步 `fn`，在阻塞线程池执行（标「池」）。49 个 `async fn`，在 Tauri 的 tokio 运行时执行（标「异」） |
| 前端调用方式 | 114 个经 `src/lib/tauri.ts` 的 `api.*` 调用。4 个更新命令在 `src/hooks/useDesktopUpdater.ts` 里直接 `invoke`。`ai_cancel` 经 `src/lib/aiStream.ts` 调用 |
| 前端没有调用的命令 | 4 个：`update_account_profile`（没有 `api` 包装）、`send_message`、`allow_image_sender`、`get_cached_security_analysis`（有包装，但没有调用方） |
| Rust → 前端事件 | 12 个事件名，47 处 `emit` / `emit_to`。另有 2 个前端窗口之间的事件，以及 1 条 `tauri::ipc::Channel` 流（AI 输出） |
| Rust 侧事件监听 | 2 处 `listen_any("waftmail://data-changed")`：`tray::track_unread`（Windows / Linux）和 `menu_bar::setup`（macOS） |
| `app.manage(...)` 的全局状态 | `ComposeWindows`、`MainWindow`、`StartupIssue`（仅在启动失败时）、`WebDavSync`、`AppState { db }`、`agent::Bridge`（macOS）、`menu_bar::MenuBar`（macOS）、`tray::TrayMenu`（Windows / Linux） |
| Tauri 插件 | `opener`、`notification`（全平台）；`single-instance`（Windows / Linux）；`updater` + `process`（macOS / Windows） |
| 窗口 | `main`（配置文件中定义）、`compose-<n>`（动态创建）。另有两个 ObjC 绘制的 `NSPanel`：刘海验证码面板 `sign_in_notch/notch.m` 和菜单栏气泡 `menu_bar/item.m`。它们不是 Tauri 窗口 |
| 后端源码 | `src-tauri/src` 下 `.rs` 共 53,327 行（含 5,372 行 `reliability_tests.rs` 等测试），另有 4 个 ObjC 文件共 868 行。Rust 测试 386 个，都不依赖 `tauri::test` / `MockRuntime` |
| 数据库 | SQLite `waftmail.sqlite`，`PRAGMA user_version` 当前为 **14**，3 个连接（写 / 读 / 快速读）。另有 `kv_settings` 中的规则集版本号（`security_ruleset_version` = 7，`otp_ruleset_version` = 2） |
| 最难解耦 | `mail/sync.rs` > `commands.rs` > `account_sync/{mod,vault/mod}.rs` > `main_window.rs` + `lib.rs::run` > `menu_bar.rs` / `tray.rs` / `sign_in_notch.rs` / `mail_notifications.rs` > `agent/mod.rs` > `desktop_update.rs`（见第 7 节） |

---

## 1. 启动流程现状（`src-tauri/src/lib.rs::run`）

原生版的 `main` 需要按同样的顺序重现这些步骤，否则会丢失已有的保证。

1. `tauri::generate_context!()`。在 macOS 上先执行 `agent::cli::run_if_requested(identifier)`：如果以 `Waft agent …` 启动，CLI 走 Unix socket 后直接 `exit`，不启动 UI。
2. 安装 rustls 的 `ring` 默认 provider。用 `tracing_subscriber` 初始化日志，默认过滤器 `waftmail=info`。
3. Windows：`mail_notifications::windows_sender::identify_process(identifier)`，设置进程的 AppUserModelID，通知归属于 Waft。
4. 注册插件：Windows / Linux 注册 `single-instance`（第二次启动时调用 `tray::show_main`，除非参数里有 `--minimized` / `--hidden`）；全平台注册 `opener`、`notification`；macOS / Windows 注册 `updater`、`process`。
5. `on_window_event`：主窗口的 `CloseRequested` 交给 `tray::hide_instead_of_closing`（「关闭到托盘」或 macOS 菜单栏模式下改为隐藏）。Windows 的 `ThemeChanged` 调用 `windows_appearance::apply`。
6. 改写窗口配置：Windows / Linux 关闭 `transparent`。以 `--minimized` 启动时主窗口 `create = false`，不建窗口。
7. `.manage(ComposeWindows)`，然后进入 `setup`：
   1. `app.manage(MainWindow::new)`。没有主窗口时调用 `main_window::start_released`。
   2. 打开 `app_data_dir()/waftmail.sqlite`，依次执行 `migrate_security_rules_v2_once`、`ensure_security_ruleset(SECURITY_RULESET_VERSION)`、`recover_deliveries`（恢复中断的发件）。任何一步失败都 `app.manage(StartupIssue)`，显示主窗口后返回，前端显示启动错误。
   3. Windows：从注册表 `HKCU\Software\app.waftmail.desktop\InstallerLanguage` 读出安装器选择的语言，写入 `initialize_ui_language`。
   4. `mail::files::set_staging_dir(data_dir/staged-attachments)`，`providers::domain_icon::set_cache_dir(data_dir/domain-icons)`。
   5. `commands::retire_demo_mailbox`（已有真实账号时移除示例邮箱）、`seed_demo_if_empty`、`ensure_demo_phishing_sample`。
   6. 启动后台任务（详见第 9 节）：附件 / 预览整理、发件循环、安全规则回填。
   7. 读取设置：`apply_window_theme`、`tray::create`；非 macOS 调用 `tray::track_unread`；macOS 调用 `menu_bar::setup` 和 `local_network::setup`。
   8. `launch_at_login` 为真时刷新自启项（`autostart::apply`）。
   9. 处理最小化启动：有回到窗口的途径（macOS 或托盘已就绪）时隐藏窗口并开始释放计时，否则最小化到任务栏。
   10. `main_window::prepare`：安装 macOS / Linux 右键菜单钩子，macOS 设置 `NSVisualEffectMaterial::Sidebar` 毛玻璃效果。
   11. 后台任务：`mail::sync::background_sync`、`todos::background_scan`、`account_sync::background`（之前先 `app.manage(WebDavSync)`）、8 秒后 `decision::schedule`。debug 版 macOS 另有 `sign_in_notch::deliver_test_letters`。
   12. `app.manage(AppState { db })`。macOS 上 `app.manage(agent::Bridge)` 并调用 `restore`，恢复 Agent socket。
8. `run` 事件循环：
   - `ExitRequested { code: None }`：如果主窗口是 Waft 自己释放的（`is_released`），调用 `prevent_exit`。
   - macOS `Reopen { has_visible_windows: false }`（点击 Dock 图标）：`tray::show_main`。
   - macOS `Exit`：`context_menu::remove()`，`agent::Bridge::stop()`。

---

## 2. Tauri 命令清单（123 个）

列说明：
- 「线程」：主 / 池 / 异，含义见第 0 节。
- 「参数」：前端用 camelCase 传参（Tauri 自动转换），这里写 Rust 参数名。`AppHandle`、`State<…>`、`WebviewWindow` 由 Tauri 注入，不列出。
- 「事件」：命令执行时发出的事件，`data-changed` 是 `waftmail://data-changed` 的简写，其余同理。
- 「门」：命令开头调用了 `desktop_update::begin_activity()`，正在安装更新时会被拒绝。

### 2.1 启动与窗口生命周期（8）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `get_startup_issue` | 主 | — → `Option<StartupIssue{stage, detail, databasePath}>` | 返回 setup 失败时存入的启动问题 | `main.tsx` |
| `release_main_window` | 异 | `view: Value, turn: u64` → `()` | 隐藏的主页面同意被释放。只接受 `main` 窗口。在主线程执行 `MainWindow::release(epoch, view)`：epoch 没有变化、窗口仍隐藏、也没有写信窗口时，保存 view、记录窗口位置，然后 `destroy()` | `App.tsx`（响应 `release-main-window`） |
| `keep_main_window` | 主 | `turn: u64, reasons: Vec<String>` → `()` | 页面拒绝释放，只写日志（最多 8 个原因，每个不超过 32 个 ASCII 字母数字） | `App.tsx` |
| `take_released_view` | 主 | — → `Option<Value>` | 重建的页面取回被释放页面交出的视图，只能取一次 | `main.tsx` |
| `take_missed_events` | 主 | — → `MissedEvents{deliveries, syncStatuses, composeRequested}` | 页面不在时缓存的发信结果（最多 50 条）、各账号最新的同步状态、菜单栏「写新邮件」请求。取走后标记为 `listening=true` | `App.tsx` |
| `open_compose_window` | 异 | `draft: Value, title: String` → `()` | 主窗口已释放时先以 `StayHidden` 方式重建。同一 `draftId` 已有窗口时把它提到前面；否则新建 `compose-<n>`（720×640，最小 520×420，相对主窗口居中，每个新窗口错开 26 px，macOS 用 Overlay 标题栏）。1.5 秒后仍未显示就强制显示。`Destroyed` 时清掉草稿映射，并通知 macOS 菜单栏模式重新判断 Dock 图标 | `store/useWaftmailStore.ts`；Rust 侧 `agent::dispatch` 也会调用 |
| `compose_window_draft` | 主 | — → `Option<Value>` | 写信窗口按自己的 label 取回打开时传入的草稿 | `ComposeWindow.tsx` |
| `menu_bar_icon_in_view` | 异 | — → `Option<bool>` | macOS 菜单栏模式：图标是否可见（被刘海挡住时返回 `Some(false)`）。其他平台或模式未开启时返回 `None` | `SettingsModal.tsx` |

### 2.2 系统权限与系统设置（4）

| 命令 | 线程 | 参数 → 返回 | 作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `notification_permission` | 异 | — → `Permission`（`notDetermined / denied / allowed / quiet / noBanners / noSound / unknown / unsupported`） | macOS 通过 `permission.m` 查询 `UNUserNotificationCenter`。Windows 读取 `ToastNotifier` 的设置。Linux 返回 `unsupported` | `NotificationPermissionRow.tsx` |
| `request_notification_permission` | 异 | — → `Permission` | macOS 申请授权。Windows 在首次查询时静默注册通知发送方 | 同上 |
| `open_notification_settings` | 主 | — → `()` | 用 opener 打开系统通知设置：macOS 13+ 为 `x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=<identifier>`，Windows 为 `ms-settings:notifications` | 同上 |
| `open_local_network_settings` | 主 | — → `()` | macOS 打开 `x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension` | `WebDavSettings.tsx` |

### 2.3 应用内更新（4，`desktop_update.rs`）

| 命令 | 线程 | 参数 → 返回 | 作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `desktop_update_target` | 主 | — → `Option<"darwin-aarch64" / "darwin-x86_64" / "windows-x86_64">` | 只有配置了 `plugins.updater.pubkey`（发布 CI 从 `WAFT_UPDATER_PUBLIC_KEY` 注入，仓库里是空串）时才返回目标平台 | `hooks/useDesktopUpdater.ts` |
| `reserve_desktop_update` | 主 | — → `bool` | `UPDATE_GATE.reserve()`：仍有「活动」（发信、账号操作、WebDAV 等）时返回 false，否则占用更新门 | 同上 |
| `release_desktop_update` | 主 | — → `()` | 释放更新门，并 `DELIVERY_CHANGED.notify_one()` 唤醒发件循环 | 同上 |
| `restart_after_update` | 主 | — → `()` | macOS：派生 `/bin/sh` 辅助脚本（`REOPEN_WHEN_GONE`），等当前进程退出后再 `open` 新版本，保证 Dock 上只有一个图标（v0.4.6）。然后 `app.exit(0)`。其他平台调用 `app.request_restart()` | 同上 |

前端同时使用 `@tauri-apps/plugin-updater` 的 `check / download / install / close` 和 `@tauri-apps/api/app` 的 `getVersion`。启动 5 秒后检查一次，之后每小时检查一次，这个计时器在 JS 里。

### 2.4 账号与服务商（18，`commands.rs`）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `list_provider_presets` | 主 | — → `Vec<ProviderPreset>` | 内置服务商预设（`providers/presets.rs`） | `store/useWaftmailStore.ts` |
| `discover_email_autoconfig` | 异 | `email` → `AutoconfigResult` | 自动发现服务器配置：autoconfig、MX 记录和实际探测（`providers/discovery.rs`） | `AddAccountModal.tsx` |
| `get_domain_icon` | 异 | `domain` → `Option<String>` | 自定义域名的网站图标（PNG data URL），缓存在 `domain-icons/` | `lib/domainIcon.ts` |
| `test_imap_connection` | 异 | `server_config, email, password, provider?` → `TestConnectionResult` | 补全默认邮箱配置后实际登录 IMAP / POP3 / SMTP | `AddAccountModal.tsx` |
| `add_password_account` | 异 | `req: AddPasswordAccountRequest` → `Account` | 门。先验证连接，再写库和凭据，移除示例邮箱，然后在后台同步。事件：`data-changed` | `AddAccountModal.tsx` |
| `start_oauth_account` | 异 | `provider, color?, reauthorize_id?` → `Account` | 门。PKCE OAuth：在 127.0.0.1 上监听回调，用 opener 打开系统浏览器，最多等 120 秒。Gmail 只允许重新授权 | `AddAccountModal.tsx`、`store` |
| `list_accounts` | 池 | — → `Vec<Account>` | 列出账号 | `store` |
| `update_account_profile` | 池 | `account_id, display_name, color, signature` → `()` | 门。旧接口，**前端未调用**，Rust 测试仍在用对应的 DB 函数 | — |
| `edit_account_profile` | 池 | `account_id, original, updated: AccountProfileFields` → `()` | 门。以 original 为基线逐字段做三方合并（`db/account_sync.rs`），保存显示名、签名、别名、分组；同一字段被别处改过时报错「邮箱资料已更新，请重新打开编辑」，避免覆盖 WebDAV 同步来的修改 | `SettingsModal.tsx` |
| `update_account_password` | 异 | `account_id, password` → `Account` | 门。新密码先在服务器上验证，通过后才保存，并清除 `needs_reauth`。事件：`data-changed` | `AccountPasswordForm.tsx` |
| `review_sync_ops` | 池 | — → `Vec<SyncReviewItem>` | 需要用户确认的、发往服务器的操作 | `SettingsModal.tsx` |
| `dismiss_review_op` | 池 | `op_id` → `()` | 放弃一条待确认的操作 | 同上 |
| `retry_review_flag` | 池 | `op_id` → `()` | 重试一条标记操作，并调用 `sync::schedule_follow_up` | 同上 |
| `account_removal_counts` | 池 | `account_id` → `[i64; 3]` | 删除账号前显示的数量统计 | 同上 |
| `local_storage_info` | 池 | `account_id` → `LocalStorageInfo` | 该账号附件和旧正文占用的本地空间，以及可回收的数据库空间 | 同上 |
| `clear_local_storage` | 异 | `account_id, older_bodies: bool` → `StorageCleanup` | 门。清除附件缓存和旧正文（`mail::cache::clear_storage`）。事件：`data-changed` | 同上 |
| `remove_account` | 异 | `account_id` → `()` | 门。依次拿 account / outgoing / attachment / auth 四把锁，在一个事务里删账号和凭据（提交失败会把凭据写回去），清理附件目录，最后回收数据库页 | 同上 |
| `sync_account` | 异 | `account_id?` → `usize` | 立即同步一个账号；不传时并发同步所有账号（`sync::refresh_account`） | `SettingsModal.tsx`、`store` |

### 2.5 文件夹与标签（5）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `list_folders` | 池 | `account_id?` → `Vec<Folder>` | 文件夹和标签列表 | `store` |
| `update_folder_meta` | 池 | `folder_id, color?, is_pinned?` → `()` | 本地颜色和置顶 | `Sidebar.tsx` |
| `rename_folder` | 异 | `folder_id, name` → `()` | 门，持 account 锁，90 秒超时。在服务器上改名后立即同步。事件：`data-changed`（附带 `SyncDataChange`） | 同上 |
| `delete_folder` | 异 | `folder_id` → `()` | 同上，在服务器上删除 | 同上 |
| `set_folder_hidden` | 池 | `folder_id, hidden` → `()` | 隐藏或显示标签。事件：`data-changed` | 同上 |

### 2.6 会话、阅读与正文（15）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `list_threads` | 池 | `account_id?, folder_role, folder_id?, only_unread, has_attachment, limit?(150), before?: ThreadCursor, triage?, thread_ids?` → `Vec<ThreadSummary>` | 用游标分页的会话列表，在只读连接 `read` 上执行 | `store` |
| `get_thread_detail` | 池 | `thread_id, spam?` → `Option<ThreadDetail>` | 会话详情，在快速连接 `quick` 上执行 | `FlowView.tsx`、`store` |
| `get_message_body` | 异 | `message_id, body_version` → `Option<MessageBody>` | 读正文。本地正文被「清理旧正文」移除后，持 account 锁从 IMAP 服务器按位置重新取回（`mail::cache::read_body`） | `lib/messageBody.ts` |
| `load_inline_images` | 异 | `message_id, body_version, attachment_ids` → `Vec<AttachmentInfo>` | 内联图片：使用磁盘缓存，不再存进 SQLite（v0.4.2） | `lib/messageBody.ts` |
| `mark_folder_read` | 池 | `account_id?, folder_role, folder_id?, has_attachment` → `FolderReadResult{threadCount, messageIds}` | 把当前视图里所有未读标为已读，不只是已加载的那一页，并推送到服务器。事件：`data-changed` | `store` |
| `restore_unread` | 池 | `message_ids` → `()` | 撤销 `mark_folder_read`。事件：`data-changed` | `store` |
| `mutate_threads` | 异 | `req: ThreadMutationRequest{threadIds, action, targetFolderId?, snoozeUntil?}, spam_scope?, expected_message_id?` → `()` | action 可以是 `archive / unarchive / trash / restore / spam / notSpam / read / unread / star / unstar / snooze / unsnooze / move`。先写本地并生成待推送操作，再 `schedule_follow_up`（350 ms 去抖）。事件：`data-changed` | `store` |
| `discard_drafts` | 异 | `thread_ids, message_id?` → `DiscardedDrafts` | 丢弃草稿，不影响被回复的原邮件（v0.4.5）。事件：`data-changed` | `store` |
| `restore_messages` | 异 | `ids` → `()` | 把邮件从废纸篓逐封移回原来的位置（依据 `trash_origins`）。事件：`data-changed` | `store` |
| `set_message_spam` | 池 | `message_id, spam` → `()` | 标记或取消垃圾邮件。标为垃圾时，等撤销窗口 `SPAM_UNDO_MS` 过去后才推送。事件：`data-changed` | `SecurityCard.tsx` |
| `undo_message_spam` | 池 | `message_id` → `bool` | 在撤销窗口内撤销 | 同上 |
| `search_messages` | 池 | `req: SearchRequest` → `Vec<SearchResultItem>` | FTS5 全文搜索（`message_search`） | `CommandPalette.tsx` |
| `get_message_raw_source` | 池 | `message_id` → `String` | 由本地数据重建 RFC 822 原文 | `ThreadReader.tsx` |
| `export_message_eml` | 池 | `message_id` → `String`（路径） | 把 `.eml` 写入「下载」目录 | 同上 |
| `unsubscribe_message` | 异 | `message_id` → `UnsubscribeOutcome` | 退订：先试 RFC 8058 一键退订，失败则返回要打开的网页，或要写的退订邮件 | 同上 |

### 2.7 写信、草稿与投递（8）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `save_draft` | 池 | `req: ComposeRequest, notify?` → `String`（draftId） | `persist_draft`。`notify` 不为 false 时发 `data-changed` | `ComposeWindow.tsx`、`store` |
| `stage_attachment` | 池 | `data_base64` → `StagedAttachment{stagedId, size}` | 把选中的文件写入 `staged-attachments/` 一次，之后用 stagedId 引用 | `ComposeWindow.tsx` |
| `queue_delivery` | 池 | `req, delay_seconds: u32` → `QueuedDelivery{deliveryId, sendAt}` | 门。校验收件人，写入发件队列（`draft_payloads.state='queued'`），唤醒发件循环（`DELIVERY_CHANGED`）。事件：`data-changed`。这是「撤销发送」窗口的基础 | `ComposeWindow.tsx` |
| `undo_scheduled_delivery` | 池 | `id` → `Option<ComposeRequest>` | 在 `send_at` 之前撤回，返回草稿内容。事件：`data-changed` | `store` |
| `edit_local_draft` | 异 | `id, confirm_uncertain` → `Option<ComposeRequest>` | 打开本地或服务器上的草稿继续编辑。发送结果不确定的草稿需要用户确认 | `ThreadReader.tsx` |
| `send_message` | 异 | `req` → `SendResponse` | 门。立即发送：占 `DELIVERY_SLOTS`，持 outgoing 锁。**前端未调用**，实际发信都走 `queue_delivery` 和发件循环 | — |
| `prepare_forward_attachments` | 异 | `message_id` → `Vec<ComposeAttachment>` | 转发时把原邮件的附件暂存好 | `store` |
| `suggest_contacts` | 池 | `query` → `Vec<ContactSuggestion>` | 收件人自动补全 | `RecipientField.tsx` |

### 2.8 附件与链接（4）

| 命令 | 线程 | 参数 → 返回 | 作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `open_attachment` | 异 | `attachment_id, confirmed` → `Option<String>` | 未确认时，对有风险的文件返回警告文本；确认后用 opener 的 `open_path` 打开（`resolve_attachment_file`：持 attachment_cache 锁；本地缓存不在时从服务器取回；没有文件名的转发邮件恢复成 `.eml`） | `lib/mailConfirmation.ts` |
| `save_attachment_to_downloads` | 异 | `attachment_id` → `SavedFile` | 写入「下载」目录，不覆盖同名文件（`files::write_new`）。之后前端用 `revealItemInDir` 在文件管理器里显示 | `lib/attachmentActions.ts` |
| `preview_mail_link` | 主 | `url` → `LinkPreview{host, site, via, unknownDestination}` | 悬停时预览链接的真实目的地，识别跳转链接 | `SandboxedEmailFrame.tsx`、`lib/mailConfirmation.ts` |
| `open_mail_link` | 池 | `message_id, url, display, confirmed` → `Option<String>` | 只允许 `http / https / mailto`。未确认时返回钓鱼警告（显示文本和实际地址不一致等）；确认后用 opener 的 `open_url` 打开 | `lib/mailConfirmation.ts` |

### 2.9 联系人（3）

| 命令 | 线程 | 参数 → 返回 | 作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `preview_contact_import` | 池 | `content`（CSV 文本） → `ContactImportSummary` | 导入前预览 | `ContactSettings.tsx` |
| `import_contacts_csv` | 池 | `content` → `ContactImportSummary` | 导入 | 同上 |
| `export_contacts_csv` | 池 | — → `SavedFile` | 写成「下载/Waft Contacts.csv」（找不到下载目录时用 `~/Downloads`） | 同上 |

### 2.10 设置、图片白名单与内存（7）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `get_settings` | 池 | — → `AppSettings` | `kv_settings['app_settings']` | `store` |
| `save_settings` | 池 | `settings, account_organization_patch?` → `AppSettings` | 自启设置有变化时调用 `autostart::apply`。待办设置有变化时 `todos::wake_auto_scan`。然后 `apply_window_theme`、`tray::relabel`，macOS 上 `menu_bar::apply`。**一个命令里同时改了 UI 壳层的多种状态** | `store` |
| `trim_memory` | 池 | — → `()` | 对 3 个连接执行 `PRAGMA shrink_memory`。页面隐藏 15 秒后由 `App.tsx` 调用 | `App.tsx` |
| `get_cache_stats` | 池 | — → `(i64, i64)` | 缓存统计 | `SettingsModal.tsx` |
| `allow_image_sender` | 池 | `sender_email` → `()` | 允许某个发件人显示远程图片。**前端未调用** | — |
| `revoke_image_sender` | 池 | `sender_email` → `()` | 撤销 | `SettingsModal.tsx` |
| `list_allowed_image_senders` | 池 | — → `Vec<String>` | 列出白名单 | 同上 |

### 2.11 邮件安全（3）

| 命令 | 线程 | 参数 → 返回 | 作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `get_cached_security_analysis` | 池 | `message_id` → `Option<SecurityAnalysis>` | 已缓存的分析结果。**前端未调用** | — |
| `analyze_email_security` | 异 | `message_id, force_refresh, use_ai?, language?` → `SecurityAnalysis` | 先取本地规则的结论（`local_verdict`）；`use_ai` 或 `force_refresh` 时再请 AI 复核 | `SecurityCard.tsx` |
| `verify_sender_domain` | 异 | `message_id` → `SenderDomainAuth` | 只对 Gmail / Outlook OAuth 账号有效：向服务商取原件的认证结果。如果期间邮件内容变了，返回「请重新核验」 | 同上 |

### 2.12 AI（7）

| 命令 | 线程 | 参数 → 返回 | 作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `get_ai_config` | 池 | — → `AiConfig` | 读配置（API key 只返回「是否已设置」） | `SettingsModal.tsx`、`store` |
| `save_ai_config` | 池 | `req: SaveAiConfigRequest` → `AiConfig` | 校验服务地址（必须 HTTPS，本机地址可以用 HTTP），把 key 存入系统凭据库。事件：`ai-config-changed`（所有窗口同步） | `AiQuickSetup.tsx`、`SettingsModal.tsx` |
| `test_ai_connection` | 异 | `req` → `AiTestResult` | 测试连接 | 同上 |
| `ai_generate_reply` | 异 | `req: AiReplyRequest, request_id, on_event: Channel<AiStreamEvent>` → `Result<AiReplyResponse, AiFailure>` | 流式生成回复。`Stoppable::new(request_id)` 注册在 `ai/stream.rs` 的 `RUNNING` 表里 | `AiDraftBar.tsx`、`AiReplyPopover.tsx`（经 `lib/aiStream.ts`） |
| `ai_polish_draft` | 异 | `req: AiPolishRequest, request_id, on_event` → `Result<AiPolishResponse, AiFailure>` | 流式润色草稿，输出 HTML | `ComposeWindow.tsx` |
| `ai_ask_mail_selection` | 异 | `text, question, context_message_id?, request_id, on_event` → `Result<String, AiFailure>` | 对选中的文字提问，流式回答 | `MailTextActions.tsx` |
| `ai_cancel` | 主 | `request_id` → `bool` | 停止正在输出的回答 | `lib/aiStream.ts` |

### 2.13 翻译（5）

| 命令 | 线程 | 参数 → 返回 | 作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `get_translation_config` | 池 | — → `TranslationConfig` | 读配置 | `SettingsModal.tsx`、`store` |
| `save_translation_config` | 池 | `req` → `TranslationConfig` | 校验 DeepL 或自定义地址，key 存入凭据库（`translate:<provider>`） | `SettingsModal.tsx` |
| `test_translation_config` | 异 | `req` → `TranslationTestResult` | 测试 | 同上 |
| `translate_segments` | 异 | `req: TranslateSegmentsRequest` → `TranslateSegmentsResponse` | 分段翻译，结果缓存在 `translations` 表 | `MailTextActions.tsx`、`SandboxedEmailFrame.tsx` |
| `clear_translation_cache` | 池 | — → `usize` | 清空缓存并回收数据库页 | `SettingsModal.tsx` |

### 2.14 决策模型与分拣（10）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `get_decision_config` | 池 | — → `DecisionConfig` | 读配置 | `store` |
| `save_decision_config` | 池 | `req` → `DecisionConfig` | 存配置和 key（`decision:<sha256>`），然后 `decision::config_changed`（清除旧错误并重新安排分拣）。事件：`data-changed`、`decision-status` | `DecisionSettings.tsx` |
| `decision_backfill` | 池 | `start?: bool` → `bool` | 开始或停止对已有邮件的分拣；返回是否正在进行 | 同上 |
| `test_decision_connection` | 异 | `req` → `AiTestResult` | 测试 | 同上 |
| `decision_check_draft` | 异 | `subject, text` → `Option<f64>` | 草稿提到了附件却没有附上的概率。模型关闭或超时返回 `None`，不会因此阻止发送 | `ComposeWindow.tsx` |
| `get_message_triage` | 池 | `message_id` → `Option<MessageTriage>` | 单封邮件的分拣结论和钓鱼信号 | `hooks/useDecisionPhishingHints.ts` |
| `get_decision_status` | 主 | — → `DecisionStatus` | 读进程内 `STATUS` | `DecisionSettings.tsx` |
| `decision_retry` | 主 | — → `()` | 立即重试 | 同上 |
| `set_thread_triage` | 池 | `change: ThreadTriageChange{threadIds, category?, needsReply?}` → `usize` | 用户手动归类，覆盖模型的结论 | `store` |
| `get_triage_counts` | 池 | `account_id?` → `TriageCounts` | 各分类的数量 | `TriageChips.tsx` |

### 2.15 待办（5，`todos.rs`）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `list_mail_todos` | 池 | `account_id?, message_id?` → `Vec<MailTodo>` | 列出待办 | `MailTodos.tsx` |
| `extract_mail_todos` | 异 | `account_id, message_id` → `ExtractionSummary{scanned, added}` | 让 AI 从一封邮件里提取待办。事件：`todos-changed` | `App.tsx` |
| `update_mail_todo` | 池 | `id, completed?` → `()` | 勾选或取消。事件：`todos-changed` | `MailTodos.tsx` |
| `add_mail_todo` | 池 | `title, account_id?, due_on?` → `String` | 手动添加；不指定账号时在所有邮箱里显示。事件：`todos-changed` | 同上 |
| `rename_mail_todo` | 池 | `id, title` → `()` | 改名。事件：`todos-changed` | 同上 |

### 2.16 WebDAV 账号同步（7，`account_sync/mod.rs`）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `webdav_status` | 池 | — → `Status{url, accountCount, lastSyncedAt, issue}` | 读状态 | `WebDavSettings.tsx` |
| `preview_webdav_sync` | 异 | `request: SetupRequest` → `Preview{token, items}` | 门。连接 WebDAV（可能触发 macOS 本地网络授权），预览合并计划，预览 600 秒后失效 | 同上 |
| `confirm_webdav_sync` | 异 | `token, choices: Choices` → `()` | 门。按用户的选择执行合并。事件：`account-sync-changed(changed)` | 同上 |
| `cancel_webdav_preview` | 池 | `token` → `()` | 丢弃预览 | 同上 |
| `inspect_webdav_certificate` | 异 | `url` → `CertificateInfo` | 显示局域网设备的证书，供用户决定是否信任（家用 NAS 自签证书） | 同上 |
| `sync_webdav_accounts` | 异 | — → `Option<Preview>` | 门。立即同步；有冲突时返回预览 | 同上 |
| `disconnect_webdav` | 异 | — → `()` | 门。断开连接。事件：`account-sync-changed(false)` | 同上 |

### 2.17 WebDAV 邮箱凭据保险库（8，`account_sync/vault/mod.rs`）

| 命令 | 线程 | 参数 → 返回 | 作用 / 副作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `webdav_credentials_status` | 池 | — → `Status` | 读状态 | `WebDavCredentialSettings.tsx` |
| `prepare_webdav_credentials` | 异 | `account_ids, recovery_key?` → `BackupPreview` | 门。准备加密备份（Argon2 + XChaCha20-Poly1305，`account_sync/crypto.rs`）；第一次会生成恢复码 | 同上 |
| `confirm_webdav_credentials` | 异 | `token` → `()` | 门。上传。事件：`mail-credential-sync-changed` | 同上 |
| `retry_webdav_credentials` | 异 | `recovery_key?` → `bool` | 门。重试上传。事件：同上 | 同上 |
| `preview_webdav_credential_restore` | 异 | `recovery_key` → `RestorePreview` | 门。预览可以恢复的凭据 | 同上 |
| `confirm_webdav_credential_restore` | 异 | `token` → `Vec<RestoreRow>` | 门。写入本机凭据库并安排同步。事件：`data-changed`、`mail-credential-sync-changed` | 同上 |
| `cancel_webdav_credential_preview` | 池 | `token` → `()` | 丢弃预览 | 同上 |
| `disable_webdav_credentials` | 异 | `recovery_key?` → `bool` | 门。关闭保险库并删除远端文件。事件：`mail-credential-sync-changed` | 同上 |

### 2.18 Agent 访问（2，仅 macOS，`agent/mod.rs`）

| 命令 | 线程 | 参数 → 返回 | 作用 | 前端调用方 |
| --- | --- | --- | --- | --- |
| `get_agent_access` | 池 | — → `AccessStatus{enabled, accountId, allowDrafts, listening, command}` | 读 `kv_settings['agent_access']`、socket 是否在监听，以及 CLI 命令前缀 | `AgentAccessSettings.tsx` |
| `save_agent_access` | 池 | `access: Access` → `AccessStatus` | 启停 `<app_data>/agent/sock` 的监听 | 同上 |

#### 原生版的 Agent 桥（2026-12-13 实现）

**编译方式。** `agent/mod.rs` 的全部条目（协议、`Server`、`bind_socket`、`serve`、`dispatch`、`Bridge`、两个设置命令）由 `build.rs` 整体抽取（`items: ["*"]`，只去掉 `use` 和子模块声明），`agent/mail.rs`、`agent/cli.rs`、`agent/tests.rs` 用 `include!` 原样编译（`native/crates/waftmail-core/src/shim/agent.rs`）。只替换了 Tauri 的两处：
- `WebviewWindow`：原生版没有 IPC，设置页在主窗口里，是这两个命令唯一的调用方，所以“必须从 main 窗口调用”的检查固定看到 `main`。
- `compose_window`：`ComposeWindows::is_editing` 改由原生写信窗口登记（`Core::editing_draft` 返回一个守卫，从请求打开窗口一直持有到窗口实体释放）；锁中毒时同桌面端一样当作“正在编辑”。`open_compose_window` 把草稿（存储的 `ComposeRequest` 加 `mode: "reply"`）交给主窗口打开，10 秒内没有回应或没有主窗口时返回错误，即桌面端的 `window_error`。

**socket 与命令行。** socket 是 `<数据目录>/agent/sock`，数据目录就是原生版的 `--data-dir`（main.rs 拒绝任何以 `app.waftmail` 开头的路径成分），所以不会碰到正式版的 socket。命令是 `waftmail-native --data-dir DIR agent …`，`agent` 之后的参数、帮助文本、JSON 和退出码都与 `Waft agent …` 相同：原生入口跑的就是桌面端 `cli.rs` 的 `parse`、`validate`、`call` 和 `HELP`，只是把数据目录（绝对路径）当作 `identifier` 传给 `call`（`Path::join` 遇到绝对路径会替换前缀）。不带 `--data-dir`，或数据目录经符号链接指向 `app.waftmail*`，都回答 `unavailable`。设置页“复制接入说明”里的命令前缀带上了当前数据目录。

**权限与安全。** 全部沿用桌面端，没有放宽：同一 uid 的对端才处理（`peer_cred`）；socket 目录必须是 0700 且不是符号链接；`lock` 文件 `flock` 防止两个进程同时监听；请求最大 256 KiB、响应最大 2 MiB、读写超时 4 秒；只读授权邮箱的收件箱和本地索引；读信不改已读状态；草稿必须另外打开“允许保存回复草稿”；`draft update` 要求 revision 一致，且没有写信窗口正在编辑；不能发送、不能指定其他账号。桌面端没有 Agent 请求的审计日志，原生版也不记录请求内容。

**窗口一侧（native/apps/waftmail/src/app/agent_bridge.rs）。** 启动时在后台按存储的授权 `Bridge::restore`，退出时 `stop`（删除 socket 文件；被 SIGKILL 时文件留下，下次启动由 `bind_socket` 回收，与桌面端相同）。Agent 存草稿后发出的 `waftmail://data-changed` 走原生的 `MailEvent::DataChanged`；种子示例邮箱不跑邮件代码，没有别的监听者，所以这里只在 socket 监听期间转给 `on_mail_event`，访问关闭时示例邮箱的行为不变。

**验证（2026-12-13 在本机运行）。** `cargo test -p waftmail-core --lib agent`：桌面端 agent/tests.rs 5 个加原生 4 个，全过。`--test agent_cli`：桌面端 `run_if_requested` 原样的客户端和原生命令行对同一个原生 socket 跑 19 组命令，标准输出和退出码逐字相同。`native/scripts/agent-e2e.py`：种子数据目录上的真实窗口，44 项全过（读、搜索、分页、草稿的存/改/冲突/打开、所有拒绝路径、撤销、退出后无 socket）。

**已知限制。** macOS 的 Unix socket 路径不能超过 104 字节（含结尾 NUL）。数据目录太深时开启会失败，设置页提示“暂时无法保存 Agent 设置。”（桌面端同样如此，它的路径在 `~/Library/Application Support/app.waftmail.desktop` 下，不会超长）。原生命令行用传入的绝对路径连接，不解析符号链接，避免 `/var` → `/private/var` 把路径变长。

**平台。** 桌面端的 Agent 只在 macOS 编译（`#[cfg(target_os = "macos")]`：模块、两个命令、CLI 入口；设置页只在 `USES_DOCK && isTauri()` 时出现），原生版保持一致。
- Linux：协议和服务端可以原样工作（Unix socket、`peer_cred`、`flock` 都有）。缺的是 `cli.rs` 的 `call` 写死了 `~/Library/Application Support`，需要换成 `$XDG_DATA_HOME/<identifier>`（与 Tauri 的 `app_data_dir` 一致），并且设置页要在 Linux 上显示。
- Windows：没有可用的 Unix socket 权限模型，需要改成命名管道 `\\.\pipe\<identifier>-agent-<用户 SID>`。要点：用只授予当前用户 SID 的 DACL 创建管道，并带 `FILE_FLAG_FIRST_PIPE_INSTANCE`，防止别的进程抢先创建同名管道；收到连接后用 `GetNamedPipeClientProcessId` 加 `OpenProcessToken` 核对对端用户 SID（对应 `peer_cred` 的 uid 检查）；客户端连接时用 `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`，防止服务端冒充；单实例锁可以用管道本身代替 `flock`。另外 `Waft.exe` 是 GUI 子系统程序，命令行模式下 stdout 默认不连到控制台，需要 `AttachConsole(ATTACH_PARENT_PROCESS)`，或者单独提供 `waft-agent.exe` 控制台程序。

### 2.19 原生版的处理建议

- 123 个命令在原生版里**都不再是 IPC**。业务部分改成 `waftmail-core` 的同名服务函数，签名是 `fn xxx(ctx: &CoreContext, …) -> Result<…>`，GPUI 层直接调用。窗口类命令（2.1 节）、更新命令（2.3 节）和 `menu_bar_icon_in_view` 在壳层重写。
- 「主」类命令目前在主线程执行。GPUI 的 UI 线程不能跑 SQLite 或网络：「池」和「主」类都放到 `cx.background_executor()` 或 core 自带的 tokio 运行时上执行，结果再通过 `cx.update` 回到 UI。
- 前端没调用的 4 个命令：`send_message` 是保留的同步直发路径（被 `DELIVERY_SLOTS` / `outgoing_lock` 约束），可以留作 core API，但 UI 不用。另外 3 个可以删掉，或只留 DB 层函数。
- serde 字段名（camelCase）在原生版不再用于 IPC，但**仍是持久化格式**：`kv_settings` 的 JSON、`draft_payloads.request`、`accounts.server_config_json`、WebDAV 同步文件和保险库格式、Agent socket 协议（`apiVersion: 1`）都依赖它们，不能改名。

---

## 3. 事件清单

### 3.1 Rust → 前端（12 个事件名，47 处发送）

| 事件 | 载荷 | 发送方 | 前端监听方 | Rust 侧监听 |
| --- | --- | --- | --- | --- |
| `waftmail://data-changed` | `null`，或 `SyncDataChange{accountId, accountChanged, foldersChanged, threadIds?}`（只有 `sync::emit_data_changes` 带载荷） | `commands.rs` 16 处；`mail/sync.rs`（同步提交、snooze 到期）；`lib.rs`（发件完成、安全规则回填，回填时每 1.5 秒最多一次）；`decision.rs`（每批分拣后）；`agent/mod.rs`（Agent 写入草稿）；`account_sync/vault/mod.rs`（恢复凭据） | `App.tsx`（攒 70 ms 后增量或全量 `refreshAll`）、`MailTodos.tsx` | `tray::track_unread`（切换托盘红点图标和提示文字）、`menu_bar::setup`（400 ms 合并后刷新未读数） |
| `waftmail://sync-status` | `SyncStatusPayload{accountId, state: idle/syncing/writing/retrying/error, detail, pendingOpsCount, progress?, needsReview, needsReauth}` | `mail/sync.rs::send_status`（写入进度每 250 ms 最多一次），同时 `main_window::remember_sync_status` | `App.tsx` | — |
| `waftmail://delivery` | `SendResponse{outcome: sent/uncertain/queued/failed, messageId?, detail}` | `main_window::announce_delivery`（页面不在时先缓存，最多 50 条） | `App.tsx`（弹提示） | — |
| `waftmail://release-main-window` | `u64`（epoch / turn），`emit_to("main")` | `main_window::MainWindow::hidden` 的循环：隐藏满 `RELEASE_AFTER` 后发送 | `App.tsx`（`whatHoldsPage` 判断后调用 `release_main_window` 或 `keep_main_window`） | — |
| `waftmail://compose-requested` | `()`，`emit_to("main")` | `main_window::request_compose`（macOS 菜单栏「写新邮件」） | `App.tsx`（经 `lib/composeWindow.ts`） | — |
| `waftmail://todos-changed` | `()` | `todos.rs` 5 处 | `MailTodos.tsx` | — |
| `waftmail://decision-status` | `DecisionStatus{working, error?, detail?, failedAt?, checkedAt?, decided}` | `decision::update_status`（只在状态变化时发） | `DecisionSettings.tsx` | — |
| `waftmail://decision-backfill` | `bool` | `decision::retry` / `schedule` | `DecisionSettings.tsx` | — |
| `waftmail://ai-config-changed` | `AiConfig` | `save_ai_config` | `App.tsx`、`ComposeWindow.tsx`（多窗口同步） | — |
| `waftmail://account-sync-changed` | `bool`（账号是否有变化） | `account_sync/mod.rs` 4 处 | `App.tsx`、`WebDavSettings.tsx` | — |
| `waftmail://mail-credential-sync-changed` | `()` | `account_sync/vault/mod.rs` 6 处 | `WebDavCredentialSettings.tsx` | — |
| `waftmail://local-network-waiting` | `bool` | `local_network.rs`（仅 macOS，经静态 `APP: OnceLock<AppHandle>`） | `WebDavSettings.tsx` | — |

### 3.2 前端窗口之间（`@tauri-apps/api/event` 的 `emitTo`）

| 事件 | 载荷 | 方向 | 用途 |
| --- | --- | --- | --- |
| `waftmail://compose-finished` | `ComposeFinished = {kind:"queued", deliveryId, sendAt, isReply, threadId} \| {kind:"saved"} \| {kind:"discarded", draftId}` | `compose-*` → `main` | 主窗口显示撤销发送提示，回复后自动归档，以及「草稿已丢弃 / 撤销」提示 |
| `waftmail://compose-open-settings` | `string`（设置页的 tab） | `compose-*` → `main` | 写信窗口请主窗口打开某个设置页，并 `unminimize` + `setFocus` |

### 3.3 IPC Channel（流）

- `tauri::ipc::Channel<AiStreamEvent{delta: String}>`：`ai_generate_reply`、`ai_polish_draft`、`ai_ask_mail_selection` 的 `on_event` 参数。在 `commands.rs::stream_to` 里适配成 `FnMut(&str)`，`ai.rs` 本身只依赖这个闭包。原生版直接传闭包即可，例如往 `async_channel` 里发送，UI 端收到后 `cx.notify()`。

### 3.4 窗口、托盘、菜单与运行事件（Rust 侧处理）

| 来源 | 事件 | 处理 |
| --- | --- | --- |
| 全局 `on_window_event` | `CloseRequested`（`main`） | `tray::hide_instead_of_closing`：「关闭到托盘」或 macOS 菜单栏模式下，记录窗口位置后隐藏，并开始释放计时。macOS 全屏窗口先退出全屏，800 ms 后再隐藏 |
| 全局 `on_window_event` | `ThemeChanged`（Windows） | `windows_appearance::apply`（DWM 标题栏配色） |
| `compose-*` 的 `on_window_event` | `Destroyed` | 清除 `ComposeWindows.drafts` 里的条目，调用 `menu_bar::window_hidden` |
| `RunEvent` | `ExitRequested{code: None}` | 主窗口被 Waft 释放时 `prevent_exit` |
| `RunEvent`（macOS） | `Reopen{has_visible_windows: false}` | `tray::show_main` |
| `RunEvent`（macOS） | `Exit` | `context_menu::remove()`、`agent::Bridge::stop()` |
| 托盘 `waft`（Windows / Linux） | 菜单 `tray-open` / `tray-quit`；左键单击（抬起）或双击 | `show_main` / `app.exit(0)` / `show_main` |
| 菜单栏项 `waft-menu-bar`（macOS） | `menubar-unread`（禁用，只显示未读数）、`menubar-open`、`menubar-compose`、`menubar-quit`（`CmdOrCtrl+Q`） | `show_main` / `main_window::request_compose` / `app.exit(0)`。ObjC 回调 `waft_menu_bar_item_moved` 发现图标被刘海挡住时恢复 Dock 图标 |
| `single-instance`（Windows / Linux） | 第二次启动 | 参数里没有 `--minimized` / `--hidden` 时 `show_main` |
| 前端 `ComposeWindow.tsx` | `onCloseRequested` | 拦截关闭，先保存草稿再 `destroy()` |

---

## 4. 插件、窗口、托盘、菜单与配置

### 4.1 插件与对应的原生替代

| 插件 | 平台 | Rust 用法 | 前端用法 | 原生版替代 |
| --- | --- | --- | --- | --- |
| `tauri-plugin-opener` | 全部 | `open_attachment`（`open_path`）、`open_mail_link`、OAuth 打开浏览器、通知和本地网络设置 URL（`open_url`） | `openUrl`（外部链接、发布页）、`revealItemInDir`（保存附件、导出联系人后） | `open` / `opener` crate，加上平台的「在文件管理器中显示」（macOS `NSWorkspace activateFileViewerSelectingURLs`，Windows `SHOpenFolderAndSelectItems`，Linux D-Bus `org.freedesktop.FileManager1`）。GPUI 的 `cx.open_url` / `cx.reveal_path` 可以覆盖一部分 |
| `tauri-plugin-notification` | 全部 | Linux 发新邮件通知；macOS 仅在 `tauri::is_dev()` 时使用；Windows 改用 `notify-rust` | 不使用（capabilities 也没有授权） | Linux 用 `notify-rust`；macOS 保留 `permission.m` 的 `waft_deliver_notification`（UNUserNotificationCenter，10.14 以下回退到 `NSUserNotification`） |
| `tauri-plugin-single-instance` | Windows / Linux | 见 3.4 | — | 自己实现单实例：Windows 用命名互斥量加 IPC，Linux 用 Unix socket 或 D-Bus。GPUI 不提供 |
| `tauri-plugin-updater` `=2.14.1` | macOS / Windows | 读取 `plugins.updater` 配置 | `check / download / install`，minisign 验签，Windows `installMode: passive` | **需要自己实现**：拉取 `latest.json`（包含 `history` 字段，v0.4.5 起），minisign 验签，macOS 替换 `.app` 后用 `REOPEN_WHEN_GONE` 重启，Windows 运行 NSIS `/P`。`UPDATE_GATE` 搬进 core。原生已实现：`native/crates/waftmail-core/src/updater.rs`（按插件 2.14.1 的做法），闸门和 `REOPEN_WHEN_GONE` 直接编译桌面端的 `desktop_update.rs` |
| `tauri-plugin-process` `=2.4.0` | macOS / Windows | 只有 `request_restart` 间接相关 | 未直接 import（capability 允许 `process:allow-restart`） | 不再需要 |

### 4.2 窗口

| 窗口 | 定义 | 关键属性 | 原生版要点 |
| --- | --- | --- | --- |
| `main` | `tauri.conf.json` | 1280×820，最小 740×560。`transparent: true`（Windows / Linux 运行时改为 false）。`titleBarStyle: Overlay`、`hiddenTitle`、`trafficLightPosition (16, 28)`。macOS 毛玻璃 `NSVisualEffectMaterial::Sidebar`（需要 `macOSPrivateApi: true`）。重建时按物理像素和缩放比例恢复位置和大小（macOS 用逻辑坐标），以及最大化状态 | GPUI `WindowOptions`：`titlebar.appears_transparent` + `traffic_light_position`，`window_background: Blurred`。窗口位置要持久保存 |
| `compose-<n>` | `compose_window.rs` 动态创建 | 见 2.1。隐藏创建，页面画完后才显示，避免白屏 | GPUI 多窗口。草稿映射放在 app 级 `Model` 里 |
| 刘海验证码面板 | `sign_in_notch/notch.m`（456 行） | 无边框、不抢焦点的 `NSPanel`，所有 Space 可见。「复制」按钮写剪贴板，并标记 `org.nspasteboard.ConcealedType`；链接只打开 https | 保留 ObjC FFI，或改用 objc2 重写。与 GPUI 无关 |
| 菜单栏气泡 | `menu_bar/item.m`（243 行） | 第一次隐藏 Dock 图标时，在菜单栏图标下显示一次（`kv_settings['menu_bar_bubble_shown']`） | 保留 FFI。但 `with_item` 依赖 Tauri 托盘的 `ns_status_item()`，原生版要自己持有 `NSStatusItem`（见第 7 节） |
| OAuth | 不开窗口 | 系统浏览器 + `127.0.0.1` 回调 | 不变 |

### 4.3 托盘与菜单

- **Windows / Linux 托盘**（`tray.rs`）：id 为 `waft`，菜单是「打开 Waft」、分隔线、「退出 Waft」，6 种语言。不在左键单击时弹菜单。只有**一个**托盘图标（v0.4.4 的保证）：有未读时在同一个图标上画红点（`unread_icon`：中心 (13, 13)/16，半径 3，周围 4 的透明间隙，4×4 超采样），提示文字改为「Waft — 有未读邮件」。Linux 缺少 indicator 库时 `catch_unwind`，`TRAY_READY = false`，此时关闭窗口直接退出，保证总有办法回到应用。
- **macOS 菜单栏模式**（`menu_bar.rs` + `item.m`）：只在 `settings.menu_bar_mode` 打开时创建。图标是 `icons/menubar@2x.png` 加未读数（`count_label`，超过 99 显示 `99+`）。窗口显示时 `ActivationPolicy::Regular`；最后一个窗口关闭 1200 ms 后改为 `Accessory`（隐藏 Dock 图标）。图标被刘海挡住时恢复 Dock 图标。
- **macOS 应用菜单**：`lib.rs` 没有调用 `.menu(...)`，用的是 Tauri 在 macOS 上的默认应用菜单（App / Edit / View / Window）。原生版必须自己定义 App 菜单（关于、隐藏、退出 ⌘Q）、Edit 菜单（撤销、重做、剪切、复制、粘贴、全选，GPUI 的文本输入依赖这些 action 绑定）和 Window 菜单。
- **右键菜单**（`context_menu.rs`，macOS / Linux）：在 WKWebView / webkit2gtk 层截获右键，转成 JS 调用 `window.__waftContextMenu(x, y)`，再由前端的 Radix ContextMenu 渲染。**这完全是 WebView 的需要**，原生版用 GPUI 的右键事件和自绘菜单替代，这个模块可以删掉。
- **深链接 / URL scheme**：**没有**。没有使用 deep-link 插件，`Info.plist` 也没有 `CFBundleURLTypes`，没有注册 `mailto:` 处理。

### 4.4 `tauri.conf.json` 要点

- `productName: "Waft"`，`mainBinaryName: "Waft"`，`identifier: "app.waftmail.desktop"`（**数据目录、Keychain 服务名、AUMID、LaunchAgent 名、注册表键都由它派生，原生版必须一样**），`version: "0.4.7"`。
- `app.macOSPrivateApi: true`（透明窗口和毛玻璃需要）。
- `app.security.csp` / `devCsp`：只约束 WebView（`img-src` 允许 `https:` 和 `http:`，`frame-src 'self' about: blob:`，`object-src 'none'`，`form-action 'none'`）。原生版没有 CSP，但邮件 HTML 渲染要提供同样的隔离：不执行脚本、默认屏蔽远程图片和跟踪器、不提交表单。
- `plugins.updater`：`endpoints = ["https://github.com/peng2132/WaftMail/releases/latest/download/latest.json"]`，`requireSignedVersion: true`，Windows `installMode: "passive"`，`pubkey` 在发布 CI 中注入（`.github/workflows/release.yml` 读 `WAFT_UPDATER_PUBLIC_KEY`）。
- `bundle`：图标集，包括 `icons/Waft.icon`（macOS 26 图标）；DMG 背景和布局；deb `depends: libssl3`、`recommends: fonts-noto-cjk`；NSIS 支持 6 种语言、显示语言选择器、`installer/windows/language-selector.nsh` 钩子，选择的语言存在 `HKCU\Software\app.waftmail.desktop\InstallerLanguage`（启动时读取，见第 1 节）。
- `src-tauri/Info.plist`：`NSLocalNetworkUsageDescription`（中英双语），原生版的 bundle 必须保留。
- `build.rs`：macOS 用 `cc` 编译 4 个 ObjC 文件（`permission.m`、`notch.m`、`item.m`、`probe.m`），链接 `QuartzCore`，弱链接 `Network` 和 `UserNotifications`，还要链接 `libclang_rt.osx.a`（`@available` 需要）。原生版的构建脚本要原样带上。

### 4.5 `capabilities/`

| 文件 | 适用窗口 | 权限 |
| --- | --- | --- |
| `default.json` | `main` | `core:default`；window 的 `start-dragging / set-title / minimize / toggle-maximize / close / destroy / set-focus / unminimize`；`opener:default` |
| `compose.json` | `compose-*` | `core:default`；window 的 `start-dragging / set-title / show / set-focus / minimize / toggle-maximize / close / destroy` |
| `desktop-updater.json` | `main`（仅 macOS / Windows） | `updater:allow-check / allow-download / allow-install`、`process:allow-restart` |

原生版没有 capability 机制。对应的约束是：写信窗口不能调用设置、账号之类的 core API（目前写信窗口理论上能 invoke 任何命令，capability 只限制了窗口和插件 API）。原生版可以按窗口类型只暴露需要的服务。

### 4.6 前端使用的其他 Tauri JS API（不是命令，但原生版要有等价实现）

- `getCurrentWindow()`：`label`、`setTitle`（写信窗口标题跟随主题）、`show`、`setFocus`、`unminimize`、`destroy`、`onCloseRequested`。`getAllWebviewWindows()`（`closeComposeWindows`：更新前逐个关闭写信窗口，每个先保存草稿，最多等 6 秒）。
- `data-tauri-drag-region`（`FlowView.tsx`、`MessageList.tsx`、`Sidebar.tsx`、`ComposeWindow.tsx`、`FirstRunTour.tsx`）：可拖动的标题栏区域。GPUI 用 `window.start_window_move()` 或平台标题栏实现。
- `isTauri()`、`getVersion()`、`Channel`。

---

## 5. Rust 模块盘点与解耦需求

图例：
- 【core】无 tauri 依赖，可以原样移入 `waftmail-core`。
- 【core*】主要是业务逻辑，但混有 tauri 依赖，需要解耦。
- 【壳】UI 或平台壳层，在 GPUI 中重写。
- 【平台】平台 FFI，原样保留，由壳层调用。

### 5.1 不依赖 tauri（可以直接迁移）

| 模块 | 行数 | 说明 |
| --- | --- | --- |
| `db/mod.rs` | 5349 | `Database`（3 个连接），绝大部分数据访问。【core】 |
| `db/schema.rs` | 760 | 建表和 v1–v14 迁移。【core】 |
| `db/seed.rs` | 768 | 示例邮箱和钓鱼样例。【core】 |
| `db/storage.rs` | 724 | 本地空间统计、清理、页回收。【core】 |
| `db/triage.rs` | 399 | 分拣数据。【core】 |
| `db/account_sync.rs` | 322 | WebDAV 同步状态（`kv_settings['webdav_account_sync_v1']`）。【core】 |
| `db/contacts.rs` / `folders.rs` / `todos.rs` / `agent.rs` | 252 / 157 / 200 / 103 | 【core】 |
| `models.rs` | 1008 | 共享类型（serde camelCase 是持久化格式）。【core】 |
| `security.rs` + `security/phrases.rs` | 2938 + 113 | 本地钓鱼和风险规则（`SECURITY_RULESET_VERSION = 7`）。有一个进程级 `DOMAIN_HEALTH_CACHE`。【core】 |
| `privacy.rs` | 581 | 跟踪器规则、验证码提取。【core】 |
| `sign_in.rs` | 297 | 识别登录验证码和登录链接。【core】 |
| `translate.rs` | 667 | 翻译服务。【core】 |
| `ai.rs` + `ai/{failure,quotes,stream}.rs` | 1270 + 218 + 274 + 266 | AI 调用和流式输出（`stream::RUNNING` 取消表）。`live_tests.rs`（257）是真实服务测试。【core】 |
| `http.rs` | 209 | 共享的 reqwest 客户端（本机服务不走代理）。【core】 |
| `credentials.rs` + `credentials/windows_store.rs` | 443 + 180 | keyring 和 DPAPI（见第 8 节）。【core】 |
| `providers/{discovery,domain_icon,presets}.rs` | 2027 + 527 + 372 | 服务器发现、域名图标、预设。`domain_icon::set_cache_dir` 由启动代码设置。【core】 |
| `mail/imap.rs` | 2401 | IMAP（async-imap）。【core】 |
| `mail/graph.rs` / `gmail.rs` | 1337 / 988 | Outlook Graph 和 Gmail API。【core】 |
| `mail/pop3.rs` + `pop3/tests.rs` | 525 + 748 | 【core】 |
| `mail/smtp.rs` / `mime.rs` / `unsubscribe.rs` / `authentication.rs` | 467 / 440 / 478 / 281 | 【core】 |
| `mail/files.rs` | 412 | 附件文件，原子写入（`.waft-part-*`），`STAGING_DIR`。【core】 |
| `mail/watch.rs` | 364 | IMAP IDLE。【core】 |
| `mail/tls.rs` + `tls/windows.rs` | 110 + 61 | rustls 加平台 TLS 回退（v0.4.5），Windows 用 `rustls-platform-verifier`。【core】 |
| `mail/folders.rs` / `mod.rs` | 67 / 56 | 【core】 |
| `account_sync/{crypto,dav,plan,trust}.rs` | 117 / 451 / 168 / 346 | WebDAV 客户端、合并计划、证书信任。**`dav.rs` 调用了 `local_network::recover`，后者在 macOS 上通过静态 `AppHandle` 发事件**，见 5.2 |
| `account_sync/vault/{backup,format}.rs` | 253 / 211 | 保险库格式和备份。【core】 |
| `agent/{cli,mail}.rs` | 217 / 412 | CLI 客户端和请求处理（`mail::handle` 接收一个 `is_editing` 闭包）。【core】 |

### 5.2 依赖 tauri 的模块（逐个说明需要解耦什么）

| 模块 | 行数 | 依赖的 tauri 能力 | 需要解耦的内容 | 归属 |
| --- | --- | --- | --- | --- |
| `mail/sync.rs` | 1014 | `AppHandle`（13 处）、`Emitter`、`Manager`（`app.path().app_data_dir()`）、`async_runtime::spawn` / `JoinHandle` | ① `send_status` / `emit_data_changes` 改为事件出口；② `sync_locked` 里每 1.5 秒调用 `sign_in_notch::present` 和 `mail_notifications::announce`，**同步引擎直接调了 UI / OS 层**，要改成「core 交出新邮件 / 验证码，壳层决定怎么展示」的回调；③ `main_window::remember_sync_status` 改由壳层订阅 `SyncStatus` 自己保存；④ 附件目录改用 `AppPaths`；⑤ `background_sync` / `schedule_follow_up` 改用 core 运行时的 `tokio::spawn`；⑥ 同步结束时调用 `decision::schedule` 和 `todos::wake_auto_scan`，这两个跟着一起解耦 | 【core*】 |
| `commands.rs` | 2365 | `AppHandle`（42）、`State`（75）、`Emitter`（17 处 emit）、`Manager`（7 处 `app.path()`）、`OpenerExt`（2）、`async_runtime`（7）、`ipc::Channel`（4） | ① 拆开：IPC 包装层丢弃，业务辅助函数（`persist_draft(_checked)`、`verify_password_connection`、`check_password_connection`、`store_account_password`、`retire_demo_mailbox`、`retire_demo_after_real_account`、`edit_folder`、`follow_up_moves`、`push_flag_changes`、`resolve_attachment_file`、`stage_message_files`、`open_warning`、`unsubscribe_plan`、`build_rfc822_eml`、`password_update_target`、`decision_config_from`）移进 `waftmail-core::service`；② `app.path()` 改为 `AppPaths{data, attachments, staged, domain_icons, downloads, home}`；③ opener 改为 `PlatformHooks`；④ `save_settings` 里的壳层副作用（主题、托盘文字、菜单栏、自启）改为：core 返回新设置，壳层自己应用；⑤ 测试里的 `crate::commands::*` 引用（`reliability_tests.rs` 约 18 处、`decision_tests.rs`）改成新路径 | 【core*】 |
| `account_sync/mod.rs` | 781 | `AppHandle`（9）、`State<WebDavSync>`（11）、`Manager::state()`（后台任务和预览过期计时器里取状态）、`Emitter`（4）、`async_runtime` | ① `WebDavSync` 不再由 `app.manage` 管理，作为 `CoreContext` 的字段（`Arc<WebDavSync>`）；② `stage()` 里的 600 秒过期计时器直接拿 `Arc`；③ `account-sync-changed` 改为事件出口；④ `background` 循环接收 ctx | 【core*】 |
| `account_sync/vault/mod.rs` | 1033 | `AppHandle`（11）、`State`（15）、`Emitter`（7）、`async_runtime`（2） | 同上，另外恢复凭据后会安排同步（经 `mail::sync`） | 【core*】 |
| `decision.rs` | 833 | `&tauri::AppHandle` 参数（5）、`Emitter`、`async_runtime::spawn` | `update_status` / `schedule` / `retry` / `backfill` / `config_changed` 改为接收事件出口。进程级静态变量 `STATUS / RUNNING / ASKED_AGAIN / BACKFILL / RETRY_BACKFILL / CONFIG_REVISION` 可以保留，但最好放进 ctx 方便测试 | 【core*】 |
| `todos.rs` | 311 | 5 个命令、`Emitter`（`todos-changed`） | 去掉命令包装；`background_scan(app, db)` 改为接收事件出口。`EXTRACTION`、`AUTO_SCAN_WAKE` 静态变量保留 | 【core*】 |
| `mail/oauth.rs` | 457 | `AppHandle`、`OpenerExt`（打开授权 URL） | 换成 `open_url` 回调。本地回调监听不变 | 【core*】 |
| `mail/cache.rs` | 795 | `tauri::async_runtime::spawn_blocking`（7 处） | 直接换成 `tokio::task::spawn_blocking` | 【core*】（改动很小） |
| `local_network.rs` + `probe.m` | 379 + 77 | macOS：静态 `APP: OnceLock<AppHandle>` 发 `local-network-waiting`；`OpenerExt` | 改成全局事件出口（或注入 `Fn(bool)`）。`open_local_network_settings` 移到壳层。纯函数 `is_local_ip`、`is_home_host` 等留在 core | 【core*】+【平台】 |
| `mail_notifications.rs` + `permission.rs` + `windows_sender.rs` + `permission.m` | 157 + 95 + 62 + 92 | `AppHandle`：`in_use` 检查所有 webview 窗口是否聚焦；`NotificationExt`；`run_on_main_thread`；`app.config().identifier` | 判断「该不该通知」的部分（`take_new_inbox_count`、设置开关、窗口是否在用）拆开：core 提供 `NewMailSignal`，壳层根据 GPUI 窗口状态决定，再调用平台通知 | 【壳】+【平台】 |
| `sign_in_notch.rs` + `notch.m` | 290 + 456 | `AppHandle`（7）、`run_on_main_thread`、`async_runtime`；debug 版用 `app.path()` | `present` 里取验证码邮件、挑最新、`announce_as_new_mail` 是 core 逻辑；`show` 和 `sender_auth`（OAuth 核验）在壳层组合 | 【core*】+【平台】 |
| `agent/mod.rs` | 391 | `AppHandle`、`State<AppState>`、`State<Bridge>`、`State<ComposeWindows>`、`WebviewWindow`（命令参数）、`app.path()`、`async_runtime`、`Emitter` | ① `Bridge` 改为 ctx 字段；② `dispatch` 里的 `compose_window::open_compose_window` 和 `is_editing` 换成 `PlatformHooks`；③ socket 路径用 `AppPaths.data/agent/sock`。**`Waft agent …` 这个 CLI 入口要在原生二进制里保留**（`agent::cli::run_if_requested` 必须在 GPUI 启动前执行） | 【core*】 |
| `desktop_update.rs` | 362 | `tauri::AppHandle`、`app.config()`、`tauri::process::current_binary`、`app.exit` / `request_restart` | `UpdateGate` 和 `begin_activity` 是纯逻辑，移进 core（很多 core 函数依赖它）。`REOPEN_WHEN_GONE` 脚本和 `app_bundle` 留在壳层的更新器里 | 【core】+【壳】 |
| `autostart.rs` | 279 | `AppHandle`：`app.path().home_dir()`、`app.config().identifier` | 改为传入 `identifier` 和 `home`。格式化函数（`macos_launch_agent_plist`、`linux_desktop_entry`、`windows_run_command`）留在 core 或平台模块 | 【平台】 |
| `main_window.rs` | 592 | `WebviewWindow`、`WebviewWindowBuilder`、`State<MainWindow>`、`emit_to`、`run_on_main_thread` | **为了释放 WebView 内存才有这套机制**（v0.4.3）。原生版要重新设计，不是移植：发信结果和同步状态的缓存（`Missed`）可以保留成 app 级 `Model`；窗口释放 / 重建和交出视图要看 GPUI 隐藏窗口的内存表现再定（见第 9 节） | 【壳】 |
| `compose_window.rs` | 178 | `WebviewWindowBuilder`、`State<ComposeWindows>`、`WindowEvent::Destroyed` | GPUI 多窗口重写。`window_for_draft`（同一草稿只开一个窗口）和级联位置逻辑保留 | 【壳】 |
| `tray.rs` | 429 | `tauri::tray`、`tauri::menu`、`tauri::image::Image`、`Listener`、`app.default_window_icon()` | GPUI 没有托盘 API，要换成 `tray-icon` crate 或平台实现。`unread_icon` 的像素算法改为处理普通 RGBA 缓冲区，它的 5 个测试可以保留 | 【壳】 |
| `menu_bar.rs` + `item.m` | 415 + 243 | `TrayIconBuilder`、`with_inner_tray_icon` / `ns_status_item()`、`ActivationPolicy`、`Listener` | 自己创建 `NSStatusItem`，并保证 `item.m` 拿到的仍是这个指针。`set_activation_policy` 改为 `NSApp.setActivationPolicy`。文字函数（`count_label`、`unread_line` 等）可以直接复用 | 【壳】+【平台】 |
| `context_menu.rs` | 142 | `WebviewWindow::with_webview`、WKWebView / webkit2gtk | 原生版**删除** | 【壳·删除】 |
| `windows_appearance.rs` | 47 | `WebviewWindow`、`tauri::window::Color` | 改为直接对 HWND 调用 DWM API | 【壳】 |
| `lib.rs` | 589 | 整个 Tauri Builder | `backfill_security`（有 perf 测试）、发件循环（`DELIVERY_SLOTS` / `DELIVERY_CHANGED`）、附件整理任务、`open_startup_database` 移进 core 的 `Core::start(paths, hooks)`。插件、窗口和运行事件归壳层 | 【core*】+【壳】 |
| `main.rs` | 5 | 调用 `waftmail_lib::run()` | — | 【壳】 |

### 5.3 `app.manage(...)` 及全局状态的迁移

| 现在的托管状态 / 静态变量 | 位置 | 原生版去向 |
| --- | --- | --- |
| `AppState { db: Database }` | `lib.rs` → `commands.rs` | `CoreContext.db`（`Database` 已经是 `Clone` + `Arc` 结构） |
| `WebDavSync{gate, pending, issue, last_etag, credentials: vault::Session}` | `account_sync/mod.rs` | `CoreContext.webdav: Arc<WebDavSync>` |
| `MainWindow{epoch, released, building, then, frame, view, missed, release_after}` | `main_window.rs` | 壳层的 app `Model`。`release_after` 读环境变量 `WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS` |
| `ComposeWindows{drafts, next}` | `compose_window.rs` | 壳层的 `Model` |
| `StartupIssue` | `lib.rs` | `Core::start` 返回 `Result<Core, StartupIssue>`，壳层显示错误窗口 |
| `agent::Bridge`（macOS） | `agent/mod.rs` | `CoreContext.agent` |
| `menu_bar::MenuBar{db, entries, unread, wake}`（macOS） | `menu_bar.rs` | 壳层 |
| `tray::TrayMenu{open, quit}` | `tray.rs` | 壳层 |
| `DELIVERY_SLOTS`（容量 3 的信号量）、`DELIVERY_CHANGED`（Notify） | `lib.rs` | core（进程级静态变量，可以保留） |
| `UPDATE_GATE` | `desktop_update.rs` | core |
| 账号、WebDAV、AI、决策、翻译的密钥缓存（`Zeroizing`） | `credentials.rs` | core（保留） |
| `mail/sync.rs` 的 4 张锁表（account / outgoing / attachment_cache / auth）和 `FOLLOW_UPS` | `mail/sync.rs` | core（保留） |
| `decision::{STATUS, RUNNING, ...}`、`todos::{EXTRACTION, AUTO_SCAN_WAKE}`、`ai::stream::RUNNING` | 各模块 | core（保留） |
| `tray::{TRAY_READY, UNREAD_MARKED}`、`menu_bar::{ON, DOCK_HIDDEN, DOCK_TURN, MOVE_TURN, APP}`、`local_network::APP` | 壳层 | 壳层或事件出口 |
| `STAGING_DIR`、`domain_icon::CACHE_DIR` | `mail/files.rs`、`providers/domain_icon.rs` | 由 `Core::start` 设置 |

---

## 6. 建议的 `waftmail-core` 边界（草案）

```text
waftmail-core
  Core::start(paths: AppPaths, hooks: Arc<dyn PlatformHooks>) -> Result<Core, StartupIssue>
    ├─ 自己持有 tokio 多线程运行时（GPUI 的执行器不是 tokio，reqwest / async-imap / lettre 需要 tokio）
    ├─ open_startup_database + 迁移 + recover_deliveries + 示例邮箱处理
    ├─ 启动后台任务（第 9 节，不包括壳层任务）
    └─ 提供 events(): broadcast::Receiver<CoreEvent>
  CoreEvent =
      DataChanged(Option<SyncDataChange>) | SyncStatus(SyncStatusPayload) | Delivery(SendResponse)
    | TodosChanged | DecisionStatus(DecisionStatus) | DecisionBackfill(bool)
    | AiConfigChanged(AiConfig) | AccountSyncChanged(bool) | MailCredentialSyncChanged
    | LocalNetworkWaiting(bool) | NewMail{count} | SignInMail(Vec<SignInMail>)
  PlatformHooks（由 GPUI 壳层实现）
      open_url / open_path / reveal_paths
      is_window_in_use() -> bool            // 替代 mail_notifications::in_use
      is_editing_draft(id) -> bool          // 替代 ComposeWindows::is_editing（agent）
      open_compose(draft)                   // 替代 agent 里的 open_compose_window
      has_compose_window() -> bool          // 附件整理任务需要判断
  service::*  —— 由 123 个命令的业务部分改写而来，签名为 fn(&Core, …)
```

- 事件用 `tokio::sync::broadcast`，壳层用一个后台任务把事件转进 GPUI（`cx.spawn` + `this.update(cx, …)`）。`DataChanged` 的 70 ms 合并（`App.tsx`）和托盘、菜单栏的 400 ms 合并放到壳层做。
- `AppPaths` 要和 Tauri 的路径完全一致（见第 8.3 节），否则升级后会「丢失」本地数据。
- 迁移顺序建议：先换掉 `mail/cache.rs` 的 `spawn_blocking`，抽出 `desktop_update::UpdateGate`，加上 `AppPaths` 和事件出口；再解耦 `decision.rs`、`todos.rs`、`mail/oauth.rs`；然后是 `mail/sync.rs`；然后 `account_sync`；然后拆 `commands.rs`；最后是 `agent`。每一步都可以先在 Tauri 版里落地，让 Tauri 壳也改为调用 core，用现有的 386 个 Rust 测试和 browser 测试保证行为不变，再接 GPUI。

---

## 7. 最难解耦的模块（按难度排序）

1. **`mail/sync.rs`（1014 行）**：同步和发信的中心，`AppHandle` 一路传到 `sync_locked`、`send_message_now`、`schedule_follow_up`、`background_sync`。它在同步循环里直接调用 UI / OS 层（`sign_in_notch::present`、`mail_notifications::announce`、`main_window::remember_sync_status`），并通过 `app.path()` 取附件目录。`commands.rs` 有 14 处、`lib.rs` 和 `vault` 各 1 处调用它的入口。
2. **`commands.rs`（2365 行）**：IPC 包装和大量业务逻辑混在一起（42 个 `AppHandle`、75 个 `State`、17 次 emit、7 次 `app.path()`、opener、`Channel`），`save_settings` 还直接修改壳层状态。可靠性测试直接引用了它的 9 个辅助函数。
3. **`account_sync/mod.rs` + `vault/mod.rs`（1814 行）**：依赖 `State<WebDavSync>`，后台任务和过期计时器通过 `app.state()` 回头取状态；15 个命令都要过更新门；通过 `dav.rs` 间接依赖 `local_network` 的 macOS 静态 `AppHandle`。
4. **`main_window.rs` + `lib.rs::run`（1181 行）**：启动顺序、页面释放和重建、页面不在时的事件缓存、退出拦截、`--minimized` 启动，都是围绕 WebView 设计的生命周期，要在 GPUI 里重新设计，同时保住历史上的行为保证（见文档 05）。
5. **`menu_bar.rs` / `tray.rs` / `sign_in_notch.rs` / `mail_notifications/*`（约 2,100 行，含 ObjC）**：GPUI 没有托盘和菜单栏 API；`item.m` 依赖 Tauri 托盘内部的 `NSStatusItem`；Dock 显示策略和通知授权都要直接调用平台 API。
6. **`agent/mod.rs`（391 行）**：依赖写信窗口状态和窗口创建；CLI 入口要在 GPUI 启动前处理。
7. **`desktop_update.rs`（362 行）+ 前端的 `useDesktopUpdater.ts`**：要自己实现整套更新器（latest.json、minisign、安装、重启、每小时检查、确认更新包没有被撤回或替换），`UpdateGate` 则要先移进 core，因为很多核心操作依赖它。

---

## 8. 数据库、磁盘布局与凭据

### 8.1 SQLite 结构（`db/schema.rs`）

- 文件：`<app_data_dir>/waftmail.sqlite`，另有 `-wal` 和 `-shm` 文件。
- 写连接的 PRAGMA：`auto_vacuum = INCREMENTAL`、`journal_mode = WAL`、`synchronous = NORMAL`、`foreign_keys = ON`、`busy_timeout = 5000`、`temp_store = MEMORY`、`cache_size = -32000`、`mmap_size = 256 MiB`。
- `Database` 有 3 个连接（`db/mod.rs::open`）：`conn` 负责写和同步；`read`（`query_only`）负责列表、侧栏计数、搜索；`quick`（`query_only`，`cache_size = -8000`）负责打开邮件时的短查询。`shrink_memory()` 对 3 个连接都执行 `PRAGMA shrink_memory`。内存数据库（测试用）3 个连接是同一个。

**表**（共 30 个，包括 FTS 虚表；`mail_todos_v14` 只是 v14 迁移里的中间表，不计入）：

| 分组 | 表 |
| --- | --- |
| 账号和同步 | `accounts`（`server_config_json`、`needs_reauth`、`decision_baseline_at` 等）、`sync_state`（每个账号每个范围的游标）、`pop3_downloads`（UIDL）、`pending_ops`（待推送的操作队列：`queue / kind / slot_key / state / attempt / next_attempt_at`）、`pending_body_refresh`、`removed_account_files` + 触发器 `forget_removed_account_files` |
| 邮件 | `folders`（`display_path_json`、隐藏、置顶、排序）、`threads`（会话汇总，包括 `triage_category`、`triage_reply`、`last_sent_date`、`otp_code`、`snooze_until`）、`messages`、`message_labels`、`message_references`、`message_bodies`（`html`、`text`、`search_text`、`content_bytes`、`accessed_at`、`body_version`、`shared_body_id`）、`gmail_message_bodies` + `gmail_body_sizes`（Gmail 共享正文去重，触发器 `release_deleted_gmail_body` / `release_updated_gmail_body`）、`attachments`（`local_path`、`preview_data_url`，旧的内联预览已迁到磁盘） |
| 搜索 | `message_search`（FTS5，`unicode61`，`prefix='2'`）、`search_keys` + 触发器 `remove_search_row` / `remove_thread_refs` |
| 写信和发件 | `draft_payloads`（`request` JSON、`state`、`send_at`，部分索引 `draft_delivery_due`）、`message_spam_undo`、`trash_origins`（废纸篓恢复位置，v0.4.5） |
| 联系人 | `contacts`、`address_book`（v11）、`account_sent_recipients` |
| 安全、AI、待办 | `security_analyses`、`message_triage`（v7）、`translations`、`mail_todos`（v14 重建）、`mail_todo_scans`、`allowed_image_senders` |
| 键值 | `kv_settings`：`app_settings`、`ai_config`、`translation_config`、`decision_config`、`decision_auto_since`、`agent_access`、`menu_bar_bubble_shown`、`webdav_account_sync_v1`、`webdav_mail_credential_sync_v1`、`webdav_mail_credential_backup_operation_v1`、`security_ruleset_version`、`migrated_security_rules_v2`、`otp_ruleset_version`、`perf_aux_tables_v1` |

**版本管理**：
- `PRAGMA user_version` 依次升级：v1（`search_keys` 和触发器）→ v2（`messages.reply_to_json`）→ v5（`upgrade_to_v5`：`body_version`、垃圾邮件索引等，v3 / v4 合在这一步里）→ v6（让之前暂停的「归档」操作重新执行）→ v7（`message_triage`，`threads` 加分拣列）→ v8（决策基线、`last_sent_date` 索引）→ v9（`folders` 新列）→ v10（Gmail 共享正文）→ v11（`address_book`）→ v12（`messages.is_answered / answered_here` 等）→ v13（`folders.display_path_json`）→ v14（重建 `mail_todos`）。每一步都在 `IMMEDIATE` 事务里重新检查版本号，可以重复执行。
- 不改版本号的幂等步骤：`ensure_perf_aux_schema`（`account_sent_recipients`、`gmail_body_sizes`、`trash_origins`、`idx_security_verdict`）、`revalidate_cached_otp`（`OTP_RULESET_VERSION = 2`）。
- 启动时还会执行 `migrate_security_rules_v2_once`、`ensure_security_ruleset(7)`（规则更新后由 `backfill_security` 重新判定整个邮箱）、`recover_deliveries`（发件中断后恢复，v0.4.7 之后的 #88）。
- **原生版必须继续用同一个数据库文件和同一套迁移**（`db/schema.rs` 原样移进 core），不能从零开始建库。

### 8.2 凭据存储（`credentials.rs`）

- keyring 服务名 `SERVICE_NAME = "app.waftmail.desktop"`。后端：macOS 是 Keychain（`apple-native`）；Linux 是 Secret Service（`sync-secret-service` + `crypto-rust`）；Windows 是凭据管理器（`windows-native`），但**账号密钥除外**，见下文。

| 条目（keyring 的 user / 文件） | 内容 |
| --- | --- |
| `<account_id>` | `AccountSecret{password, accessToken, refreshToken, expiresAt, clientId}` 的 JSON（macOS 和 Linux） |
| Windows 账号密钥 | `%LOCALAPPDATA%\app.waftmail.desktop\account-secrets\<sha256(account_id)>.bin`，用 DPAPI 加密（`CryptProtectData`，`CRYPTPROTECT_UI_FORBIDDEN`）。原因是 OAuth 令牌太长，超出凭据管理器的长度限制 |
| `ai:<sha256(provider\nbase)>` | AI 服务的 key |
| `decision:<sha256(provider\nbase)>` | 决策模型的 key，与 AI 的 key 分开存放 |
| `translate:<provider>` | 翻译服务的 key |
| `webdav:<id>` | WebDAV 的密码和保险库密钥（字节） |

- 进程内用 `Zeroizing` 缓存（`ACCOUNT_SECRET_CACHE` 等 5 个）。同步失败时调用 `invalidate_account_secret`。
- 原生版要保持 **identifier、entry 命名和 JSON 结构**不变，用户才不用重新登录。

### 8.3 磁盘布局（Tauri `app_data_dir()` = `<系统数据目录>/app.waftmail.desktop`）

| 平台 | `app_data_dir` | 其他位置 |
| --- | --- | --- |
| macOS | `~/Library/Application Support/app.waftmail.desktop/` | LaunchAgent：`~/Library/LaunchAgents/app.waftmail.desktop.plist`；WebView 数据：`~/Library/WebKit/app.waftmail.desktop/`、`~/Library/Caches/app.waftmail.desktop/`（原生版不再需要） |
| Windows | `%APPDATA%\app.waftmail.desktop\`（Roaming） | 账号密钥：`%LOCALAPPDATA%\app.waftmail.desktop\account-secrets\`；自启：`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 的 `Waft` 值（`"<exe>" [--minimized]`）；安装语言：`HKCU\Software\app.waftmail.desktop\InstallerLanguage`；WebView2：`%LOCALAPPDATA%\app.waftmail.desktop\EBWebView\`（原生版不再需要） |
| Linux | `$XDG_DATA_HOME/app.waftmail.desktop/`（默认 `~/.local/share/app.waftmail.desktop/`） | 自启：`$XDG_CONFIG_HOME/autostart/app.waftmail.desktop.desktop`（默认在 `~/.config` 下） |

`app_data_dir` 里的内容：

| 路径 | 内容 |
| --- | --- |
| `waftmail.sqlite`（+ `-wal` / `-shm`） | 主数据库 |
| `attachments/<cache_key(account)>/blobs/<hash[0..2]>/<sha256>/<文件名>` | 附件和内联图片的磁盘缓存，按内容去重，原子写入（`.waft-part-*`）。v0.4.2 起内联图片也存这里 |
| `staged-attachments/<uuid>` | 写信时暂存的附件（`stage_attachment`、转发） |
| `domain-icons/<CACHE_VERSION>/<domain>.png` / `.miss` | 自定义域名图标缓存 |
| `agent/sock`、`agent/lock`（macOS） | Agent CLI 用的 Unix socket，目录权限必须是私有的 |

另外，「下载」目录（`download_dir()`，找不到时用 `~/Downloads`）用于保存附件、导出 `.eml` 和联系人 CSV。

### 8.4 前端 `localStorage` 里的状态（WebView 专属，原生版需要搬到 Rust）

`waftmail.ui-language`、`waftmail.theme`、`waftmail.layout.v1`、`waftmail.collapsedLabels`、`waftmail.moveTargets.v1`、`waftmail.snooze.last`、`waftmail.firstRun.intro`、`waftmail.firstRun.tour`、`waftmail.aiReviewConsent`。语言和主题在 `app_settings` 里也有一份（以数据库为准）。其余几项（布局宽度、折叠的标签、最近的移动目标、上次选的稍后提醒时间、新手引导是否完成、AI 复核授权）原生版要改存进 `kv_settings` 或壳层的设置文件。**升级后 WebView 存储读不到，引导和布局会重置**，要在迁移说明里写明，或者首次启动时尝试从 WebView 存储导入。

---

## 9. 后台任务

| 任务 | 位置 | 启动时机 / 周期 | 做什么 | 依赖 tauri 的地方 | 原生版归属 |
| --- | --- | --- | --- | --- | --- |
| 附件和数据库整理 | `lib.rs::setup` | 启动后 8 秒：`migrate_all_previews_and_compact`（旧的 SQLite 内联预览迁到磁盘并去重，压缩空闲页）、`sweep_all_orphan_attachments`（清理超过 900 秒没人引用的附件）；再等 37 秒后每 **6 小时**：没有写信窗口时清理没人引用的暂存附件 | `async_runtime::spawn`；用 `webview_windows()` 判断有没有 `compose-*` 窗口 | core（窗口判断改为 `PlatformHooks::has_compose_window`） |
| 发件循环 | `lib.rs::setup` | 常驻：先拿 `DELIVERY_SLOTS`（最多 3 个并发）和 `begin_activity`（正在安装更新时等待），再 `claim_delivery`；每封信单独一个任务，持 `outgoing_lock`，执行 `send_message_now` → `finish_delivery` → `announce_delivery` + `data-changed`；队列空时等下一个 `send_at` 或 `DELIVERY_CHANGED` 通知，出错后等 3 秒重试 | `async_runtime`、`emit`、`main_window::announce_delivery` | core（`Delivery` 事件） |
| 安全规则回填 | `lib.rs::backfill_security` | 启动时在 `spawn_blocking` 里执行：每批 32 封，第一批后、之后每 1.5 秒最多一次、结束时再一次发 `data-changed`，最后 `shrink_memory` | `spawn_blocking`、`emit` | core |
| 账号同步调度 | `mail/sync.rs::background_sync` | 启动后 3 秒，之后每 **5 秒**：释放到期的稍后提醒（发 `data-changed`）；为每个可以后台同步的账号保持一个 worker | `async_runtime::spawn` / `JoinHandle` | core |
| └ 账号轮询 | `poll_account` | 间隔 **60 秒**，失败后指数退避（×2，最多 300 秒）。新邮件唤醒后等 1 秒合并再同步（`NEW_MAIL_SETTLE`）；同步进行中收到的唤醒会在结束后再同步一轮；退避期间不会被提前唤醒 | — | core |
| └ IMAP IDLE 监听 | `mail/watch.rs::watch_account` | 每个密码登录的 IMAP 账号一条额外连接。`RENEW` 4 分钟重新进入 IDLE，单步超时 `STEP` 30 秒；断线重连等待由 `reconnect_delay` 决定（连接维持超过 10 分钟的等 5 秒，否则 60 秒起翻倍，最多 300 秒）。服务器不支持 IDLE 就只靠轮询 | 无（纯 core） | core |
| └ 单轮同步 | `sync_locked` | 整轮最多 **3600 秒**；每 **1.5 秒**发一次 `data-changed`、`sign_in_notch::present`，必要时一次 `mail_notifications::announce`；结束后 `decision::schedule`，有新邮件时 `todos::wake_auto_scan` | `emit`、UI / OS 调用 | core（展示部分交给壳层） |
| 操作推送 | `mail/sync.rs::schedule_follow_up` | 用户操作后去抖 **350 ms**，同一账号的请求合并；IMAP 有移动操作时整轮同步，否则只推送 | `async_runtime::spawn` | core |
| 垃圾邮件延迟推送 | `commands::set_message_spam` | 等 `SPAM_UNDO_MS`（撤销窗口）后再 `schedule_follow_up` | `async_runtime::spawn` | core |
| 待办自动提取 | `todos::background_scan` | 每 **60 秒**一次，或被 `AUTO_SCAN_WAKE` 唤醒；失败后等 **300 秒**；有新增时发 `todos-changed` | `emit` | core |
| 决策模型分拣 | `decision::schedule` | 启动后 8 秒一次，之后每次同步结束、改设置、手动重试时触发；运行中再次触发会合并成「结束后再跑一轮」；发 `decision-status`、`decision-backfill`、`data-changed` | `async_runtime::spawn`、`emit` | core |
| WebDAV 账号同步 | `account_sync::background` | 启动后 12 秒，之后每 **300 秒**：没有待确认的预览且已连接时 `run_connected` + `vault::refresh`（都在 `begin_activity` 内） | `app.state::<WebDavSync>()`、`emit` | core |
| WebDAV 预览过期 | `WebDavSync::stage` | **600 秒**后清除预览 | `app.state()` | core |
| 隐藏窗口释放 | `main_window::MainWindow::hidden` | 隐藏满 **120 秒**（环境变量 `WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS` 可改，必须是正整数，否则用默认值）后发 `release-main-window`；有写信窗口时继续等；页面拒绝（`keep_main_window`）后下一轮再问；同意后 `destroy()`，再次打开时按原位置重建，并由新页面取回视图和错过的事件 | 全部是 WebView 窗口 API | 壳层，需要重新设计。GPUI 没有独立的渲染进程，内存主要在图片纹理、文本布局缓存和 `Database` 页缓存。建议保留「隐藏 N 秒后释放窗口视图树，只保留 app 级 Model」的思路，以及同一个环境变量，方便现有内存测试（`.github/scripts/check-released-window.mjs`）改写 |
| 页面隐藏后压缩内存 | `App.tsx` | 页面隐藏 **15 秒**后 `trimInactiveCaches()` + `trim_memory` | JS 计时器 | 壳层：窗口隐藏后清理视图缓存，并调用 `db.shrink_memory()` |
| 托盘未读标记 | `tray::track_unread`（Windows / Linux） | 订阅 `data-changed` → `has_unread_inbox()` → 只在状态变化时换图标和提示文字 | `listen_any`、托盘 API | 壳层 |
| 菜单栏未读数 / Dock | `menu_bar::setup`（macOS） | 订阅 `data-changed`，合并 400 ms 后刷新；Dock 隐藏延迟 1200 ms；图标移动后 500 ms 再检查一次 | 同上 + `ActivationPolicy` | 壳层 |
| 新邮件通知 | `mail_notifications::announce` | 在单轮同步里触发：有新的收件箱邮件（`take_new_inbox_count`）、设置 `new_mail_notifications` 打开、且没有 Waft 窗口「在用」（聚焦、可见、未最小化）时发一条。通知内容不含邮件和账号信息（锁屏隐私）：「你有新邮件。」，6 种语言；带系统默认提示音。macOS 用 UNUserNotificationCenter（10.14 以下用 `NSUserNotification` 并设置 delegate 强制显示）；Windows 用 `notify-rust`，`app_id = identifier`，声音 `Default`；Linux 用 notification 插件 | `AppHandle`、插件、`run_on_main_thread` | 「该不该发」放 core；「怎么发」放壳层或平台模块 |
| 刘海验证码 | `sign_in_notch::present` | 同上，在通知之前：开启 `sign_in_notch` 且 Waft 不在用时，从新的验证码邮件里挑最新的一封显示在刘海；登录链接要先核验发件人（`sender_auth`）。没显示的验证码按普通新邮件通知 | 同上 | core + 平台 |
| Agent socket | `agent::Bridge::restore`（macOS） | 启动时按 `agent_access` 恢复监听，每个连接一个任务，IO 超时 4 秒，请求最大 256 KiB | `async_runtime`、`app.path()` | core |
| 本地网络授权等待 | `local_network::request`（macOS 15+） | 用户手动发起连接时，首次最多等 40 秒，之后 3 秒，轮询间隔 150 ms；后台同步从不弹授权，只报错 | 静态 `AppHandle` 发事件 | core（事件出口）+ 平台（`probe.m`） |
| OAuth 回调 | `mail/oauth.rs` | 等浏览器回调，最多 120 秒 | opener | core |
| 写信窗口显示兜底 | `compose_window.rs` | 1.5 秒后还没显示就强制显示 | 窗口 API | 壳层 |
| 检查更新 | `useDesktopUpdater.ts`（JS） | 启动后 5 秒，之后每小时；需要重启时暂停；用户点「重启更新」前再检查一次，确认更新包没有被撤回或替换 | JS 计时器 | 壳层（自己实现的更新器） |
| 测试用验证码信件 | `sign_in_notch::deliver_test_letters` | 只在 debug 版 macOS 运行 | — | 壳层（测试） |

---

## 10. 测试资产对迁移的影响（摘要）

- `src-tauri/src` 共有 386 个 `#[test]` / `#[tokio::test]`，都不使用 Tauri 的 mock，可以直接 `cargo test`。主要集中在 `reliability_tests.rs`（102）、`providers/discovery.rs`（27）、`security.rs`（21）、`perf_tests.rs`（18）、`decision_tests.rs`（17）、`account_sync/tests.rs`（14）、`mail/imap.rs`（14）、`mail/pop3/tests.rs`（14）。
- 测试引用了 `crate::commands::{persist_draft, retire_demo_mailbox, open_warning, store_account_password, stage_message_files, unsubscribe_plan, password_update_target, decision_config_from, build_rfc822_eml}`、`crate::todos::{scan_automatic_todos, extract_todos, extraction_prompt}`、`crate::mail::sync::{drain_pending_ops, note_rejected_password, imap_password_accepted, restore_destination, problem_detail}`、`crate::backfill_security`。拆 `commands.rs` 时这些路径要同步改。
- 壳层模块里的测试（`tray.rs` 5、`main_window.rs` 4、`menu_bar.rs` 2、`compose_window.rs` 2、`desktop_update.rs` 6、`autostart.rs` 3、`sign_in_notch.rs` 2、`local_network.rs` 4、`mail_notifications.rs` 1）测的是纯逻辑，跟着被测代码一起迁移或改写。
- `tests/native/notification_desktop.rs` 依赖 `AppHandle`，由 `.github/scripts/prepare-notification-test.py` 注入；`tests/native/notification_inbox.rs` 由 `reliability_tests.rs` 通过 `#[path]` 引入。这两个都要改成基于 core 和 `PlatformHooks`。
- 哪些测试是 WebView 专属、原生版需要哪些新测试，见 `05-history-fixes-and-regression-matrix.md` 的回归矩阵。
