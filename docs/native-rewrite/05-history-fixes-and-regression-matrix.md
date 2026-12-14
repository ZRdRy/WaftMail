# 05 历史修复与回归矩阵

本文整理 WaftMail 从首个版本到 `main` 最新提交（`069e1be`，v0.4.8）为止，所有用户能感知到的修复和行为保证。每条都写明来源版本或提交、原生版（Rust + GPUI）必须保留的行为、目前守护它的测试，以及这条测试能否直接沿用到原生版。最后附回归矩阵，作为原生版的验收清单。

## 1. 概述

### 1.1 范围与来源

- `git log main` 的全部 112 个提交（`54970ba` Initial commit … `069e1be` #92）。PR 合并提交的正文（v0.4.x 的 #76、#78、#79、#82、#86、#88、#89、#90、#92 等）逐条读过。
- `docs/releases/v0.1.1.md` … `v0.4.8.md` 共 43 份版本说明，以及 `docs/releases/README.md`、`downloads.md`。`#88`（`7795b53`）和 `#89`（`1bdc883`）合入 `main` 时还没有版本说明，H-139 … H-143 依据提交正文整理；它们随 #90、#92 一起在 v0.4.8（#91 `22363b9`）发布。
- 守护测试来自：
  - `src-tauri/src/reliability_tests.rs`（103 个）、`perf_tests.rs`（18 个，其中 4 个 `bench_*` 带 `#[ignore]`）、`decision_tests.rs`（17 个），各模块的 `tests.rs` / `*_tests.rs` 和内联 `#[cfg(test)]`。Rust 测试约 389 个。
  - `tests/unit/*.test.mjs`（19 个文件）、`tests/ui-localization.test.mjs`、`tests/browser/*.test.mjs`（16 个文件，在真实 WebKit / Chromium 里运行，CI 只跑 `^Chromium:`）。
  - `tests/native/notification_inbox.rs`（由 `reliability_tests.rs` 以 `#[path]` 引入）、`tests/native/notification_desktop.rs`（由 `.github/scripts/prepare-notification-test.py` 注入，依赖 `AppHandle`）。
  - `.github/scripts/*` 安装包冒烟与界面脚本，由 `.github/workflows/ci.yml`、`release.yml`、`notification-desktop.yml`（仅手动触发）调用。
- 测试名都用 `grep` 在仓库里核对过。没有专门测试的写「无」。

### 1.2 计数口径

- 共 **148 条历史条目（H-001 … H-148）**，按版本分组。同一版本里互相独立、需要单独回归的行为拆成多条。后续版本推翻了的行为（如 v0.4.0 的「独立信封托盘图标」被 v0.4.4 取消）并入最终行为那一条，不单列。
- 不计入：依赖升级（#1、#3、#4、#6、#56、#58、#59、#60）、只改 CI 或测试的提交（`74290c5`、`0a50b9d`、`6eebe73`、`61b076b`、`c0129d3`、`369ac00`、`3f6f201` 等通知验收脚本系列）、README 和社区链接，以及官网 `web/` 的改动（`bb9a3ad`、`1010740`、`98f9c58`、v0.3.13 的「官网下载入口回退到 GitHub」，守护测试是 `tests/unit/websiteDownloads.test.mjs`，与桌面客户端无关，原生重写不受影响）。
- 第 4 节列出 8 条跨版本的通用保证（X-01 … X-08）。第 5 节回归矩阵共 91 行。

### 1.3 守护类型图例

| 标记 | 含义 | 原生版处置 |
| --- | --- | --- |
| 【R】 | `src-tauri` 中业务逻辑的 Rust 测试 | **可直接复用**：随代码迁入 `waftmail-core` crate，测试名和断言不变 |
| 【R壳】 | Rust 测试，但被测代码在 Tauri 壳层模块（`tray.rs`、`main_window.rs`、`menu_bar.rs`、`compose_window.rs`、`sign_in_notch.rs`、`desktop_update.rs`、`autostart.rs`、`mail_notifications.rs`、`commands.rs`） | 断言的是纯逻辑，可以保留，但被测代码要随 GPUI 壳层重写，测试要跟着改写（例如 `tray.rs` 的测试直接构造 `tauri::image::Image`） |
| 【U】 | `tests/unit` 的纯 JS 逻辑测试 | **逻辑需移植为 Rust 测试**：对应的 `src/lib/*.ts` 逻辑要在原生版用 Rust 重写，测试用例按原样翻译 |
| 【W】 | `tests/browser/*`，以及通过 CDP（WebView2）或 WebKitWebDriver（WebKitGTK）对已安装应用执行 `evaluate` 的脚本 | **WebView 专属，需原生等价测试**：改用 GPUI 的 `TestAppContext` / `VisualTestContext`，或对已安装应用走无障碍树（macOS AX / Windows UIA / Linux AT-SPI）或专用测试控制通道 |
| 【P】 | 平台级脚本：安装包冒烟、通知与系统音频、托盘/图标 PowerShell、Dock 与窗口计数（`verify-macos-installer.sh`、`smoke-windows-installer.ps1`、`smoke-linux-installers.sh`、`check-windows-icons.ps1`、`macos-app-window.js`、`notification-*.ps1`、`observe-notification.py`） | **可部分复用**：安装、进程、注册表、窗口句柄、像素采样这些部分保留；凡是借 WebView 读取页面状态或计数 WebView 进程的地方，改为驱动原生窗口 |
| 【无】 | 没有自动化守护 | 原生版需要补测试 |

### 1.4 对原生版测试基础设施的前提

1. 现有安装包脚本靠 `window.__TAURI_INTERNALS__`、WebView2 远程调试端口（`check-windows-window.mjs`、`check-windows-ai.mjs`、`check-released-window.mjs`）和 WebKitWebDriver（`check-linux-window.mjs`）读取和操作界面。原生版需要一个只在测试构建或指定环境变量下打开的**测试控制通道**（例如本地 socket，命令包括 `state()`、`select(id)`、`click(selector-id)`），或者统一改走系统无障碍树。不建好这一层，所有【W】和一半【P】都没法迁移。
2. 邮件正文是 HTML。GPUI 没有 HTML 引擎，原生版要么只在正文区域嵌入系统 WebView（wry），要么用原生 HTML 布局引擎。阅读区的保证（H-029、H-052、H-093、H-094、H-108、H-143）**行为不变，但测试要针对选定的渲染方案重写**。如果正文区仍用 WebView，`reader-details.test.mjs` 的大部分正文用例可以改成驱动这个嵌入 WebView 继续用。
3. `WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS`、`--minimized` / `--hidden`、`WAFT_REQUIRE_BROWSER`、`WAFT_QA_SCREENSHOT_DIR` 这些测试开关原生版要保留，或给出等价开关，让 CI 脚本少改。

## 2. 按版本分组的历史修复条目

格式：**H-编号 标题**（版本，提交）
- 保证：原生版必须保留的用户可见行为
- 守护：现有测试
- 处置：守护类型与原生版要做的事

### v0.1.1

**H-001 首启欢迎场景与新手引导**（v0.1.1 `d6157c3`；v0.2.0 `c2d60ef`、v0.2.1 `c3058d5` 修正）
- 保证：第一次启动先播放欢迎场景，然后提供添加邮箱，之后进入六步引导（侧栏、列表、阅读区、逐封处理、快捷键）。用户拒绝添加邮箱时，引导仍在示例邮件上开始。欢迎和引导都只出现一次，命令面板搜「新手引导」可以重看。场景和引导期间的按键不会传给后面的邮箱。本地存储不可用时两者都不显示。
- 守护：`tests/unit/firstRun.test.mjs` 的 "first launch: welcome, the offer to add a mailbox, then the tour even if it is declined"、"the tour is shown once: adding a mailbox afterwards does not bring it back"、"a later launch still shows the tour to someone who has only seen the welcome"、"without working storage neither the welcome nor the tour is shown"。按键拦截【无】。
- 处置：【U】把 `src/lib/firstRun.ts` 的状态机移植成 Rust 并照搬用例；另加一个 GPUI 测试：覆盖层打开时键盘事件不会到达列表。

**H-002 六种界面语言**（v0.1.1 `f0a9c26`、`d6157c3`）
- 保证：简体中文、繁體中文、English、日本語、Français、Español。每种语言用本族语名称显示。首次运行跟随系统，保存后不再变。邮件操作的确认和错误文案跟随界面语言。界面上每段文字都有翻译条目。
- 守护：`tests/ui-localization.test.mjs` 的 "interface language choices use the requested native names and a valid local default"、"a first run follows the system"、"literal interface strings have a catalog entry"；`reliability_tests.rs` 的 `interface_language_defaults_for_legacy_settings_and_round_trips`、`first_run_leaves_the_interface_language_to_the_system_and_keeps_it_once_saved`。
- 处置：Rust 部分【R】。JS 部分【U】：原生版若继续用 `src/i18n/messages/*.json`，改写成 Rust 测试，检查目录完整、占位符一致，并扫描 GPUI 视图源码里没走翻译的字面量。

**H-003 安装器提供同样六种语言**（v0.1.1 `f0a9c26`）
- 保证：Windows NSIS 安装器可选六种语言。macOS DMG 窗口标出拖到「应用程序」的位置，有双语提示。
- 守护：`tests/ui-localization.test.mjs` 的 "Windows setup offers the same six languages as the application"；`verify-macos-installer.sh`（检查 DMG 品牌布局、背景和 Applications 链接）。
- 处置：【U】【P】。安装器不受 GPUI 影响，换打包工具（不再用 `tauri bundle`）时要保留这两项检查。

### v0.1.2

**H-004 应用内更新与版本号一致**（v0.1.2 `1010c0f`）
- 保证：Apple 芯片 Mac 和 Windows（v0.3.8 起加上 Intel Mac）能检查、后台下载并安装签过名的更新；侧栏提示有「重启更新」和「稍后」；「设置 → 关于」能手动检查，显示的版本就是实际运行的版本。更新清单 `latest.json` 和签名由发布流程生成。
- 守护：`tests/unit/updateNotes.test.mjs`；`tests/browser/update-notes.test.mjs`；`release.yml` 的 `preflight` 任务（Verify tag and project versions）；`.github/scripts/prepare-desktop-release.py`。
- 处置：【U】【W】【P】。原生版不再有 `tauri-plugin-updater`，要自己实现 minisign 验签、下载和替换。**`latest.json` 的格式必须保持兼容**，最后一个 Tauri 版本要能从这个清单升级到第一个原生版本。

**H-005 重启更新前保存草稿，等发送和账号变更结束**（v0.1.2 `1010c0f`；v0.2.0）
- 保证：点「重启更新」前，打开着的草稿先保存（包括独立写信窗口里的草稿）。如果有邮件正在发送或账号正在变更，等它们结束再重启，失败可以重试。
- 守护：`desktop_update.rs` 的 `restart_waits_for_mail_and_account_activity_and_allows_retry`；`reliability_tests.rs` 的 `draft_reopen_undo_and_crash_recovery_preserve_addresses_and_attachments`。
- 处置：【R壳】+【R】。草稿和崩溃恢复部分直接复用；等待发送的门闩随更新模块重写。

**H-006 没有归档文件夹的 IMAP 也能归档**（v0.1.2 `c2d7701`）
- 保证：QQ 邮箱这类没有归档文件夹的服务器，第一次归档时建「Archive」文件夹，记住服务器实际放置的路径（例如「其他文件夹/Archive」），之后一直用它。服务器拒绝建文件夹时暂停并说明原因，不移动任何邮件。升级后，以前因此卡住的归档会再执行一次。
- 守护：`reliability_tests.rs` 的 `archiving_without_a_server_archive_folder_creates_one_and_keeps_using_it`、`archive_folder_created_at_the_top_level_is_recognised_by_its_name`、`archive_folder_creation_refused_pauses_for_the_user_without_moving_mail`、`upgrading_retries_archives_paused_before_any_mail_moved`。
- 处置：【R】直接复用。

**H-007 操作暂停时说明原因并提供「去处理」**（v0.1.2 `c2d7701`）
- 保证：邮件操作需要用户处理时，列表底部写明有几项、为什么，按钮是「去处理」（打开「设置 → 账号」），不是无效的「重试」。原因文案有六种语言。
- 守护：`perf_tests.rs` 的 `due_queue_preserves_blocking_reasons_accounts_and_the_batch_boundary`；界面部分是 `tests/browser/sync-storage.test.mjs`（"sync queue progress and account storage in a narrow window"）。
- 处置：队列逻辑【R】；底栏【W】，需要一个原生 GPUI 视图测试。

**H-008 应用图标**（v0.1.2 `1010c0f`；v0.3.0 `03cd516`）
- 保证：macOS 26 及以上用 `Waft.icon` 编译的系统图标，旧系统回退到 ICNS。Windows 在 100%、125%、150%、200% 缩放下都清晰，图案至少占画布 92%，圆角处透明。
- 守护：`verify-macos-installer.sh`（"Waft.app must include the system app icon and the legacy ICNS fallback"）；`check-windows-icons.ps1`。
- 处置：【P】可以直接复用，只需把路径改到新的打包产物。

### v0.1.3

**H-009 通过实际连接服务器来探测邮箱配置**（v0.1.3 `22be2c3`）
- 保证：证据有先后：Autoconfig、ISPDB、SRV、约 30 家托管服务的 MX 映射、域名自己的主机名、Autodiscover、SPF。每个候选都要真的连上：以对应协议、通过 TLS 打招呼，证书对该名称有效才算数。发信服务器和收信服务器取自同一家服务。失败时说明原因（只有 POP3、证书不可信、加密方式过时、该服务不提供 IMAP）。Microsoft 365 和 Google Workspace 提示改用浏览器登录。网易和腾讯开启 IMAP ID。DNS 同时问系统、Cloudflare 和阿里 DNS，TXT 结果必须包含 SPF。
- 守护：`providers/discovery.rs` 的 24 个常规测试，例如 `failed_handshakes_are_classified`、`certificate_names_lead_to_the_real_server`、`the_outgoing_server_comes_from_the_same_service`、`the_outgoing_server_never_comes_from_an_unrelated_hint`、`known_servers_name_their_sign_in_option`、`a_pop3_only_autoconfig_offers_no_imap_server`、`coremail_cloud_customers_use_their_own_names_and_ignore_hints`、`discovery_keeps_pop3_and_smtp_endpoints_separate`；需要联网的 `probes_a_live_server`、`discovers_a_live_domain`、`survey_domains` 带 `#[ignore]`。
- 处置：【R】直接复用。

**H-010 自定义域名账号的网站图标**（v0.1.3 `22be2c3`）
- 保证：从域名网站读取图标，裁边后按内置 logo 的可见比例重绘，缓存在本机；没有图标时显示域名首字母；QQ 和 Waft 的 logo 显示得一样大。
- 守护：`providers/domain_icon.rs` 的 `icons_of_any_size_and_margin_fill_the_same_box`、`opaque_tiles_get_rounded_corners_and_keep_their_colour`、`wide_logos_keep_their_proportions`、`blank_or_unknown_images_are_rejected`、`page_icons_are_ranked_and_resolved_against_the_final_page`、`domains_are_validated_before_touching_the_cache`（`fetches_a_live_icon` 带 `#[ignore]`）。
- 处置：生成部分【R】。显示（`ProviderIcon.tsx`）【无】，原生版要加 GPUI 视图测试：有图标显示图片，没图标显示首字母。

### v0.2.0

**H-011 写信、回复、转发在独立窗口中进行**（v0.2.0 `c2d60ef`）
- 保证：每个草稿一个窗口。再次打开同一个草稿时聚焦已有窗口，不新开。没有 ID 的空白草稿从不匹配已有窗口。关闭窗口时自动保存草稿。主窗口负责撤销发送、回复后归档和设置。
- 守护：`compose_window.rs` 的 `finds_the_window_already_editing_a_draft`、`blank_draft_ids_never_match`；`reliability_tests.rs` 的 `draft_reopen_undo_and_crash_recovery_preserve_addresses_and_attachments`。
- 处置：【R壳】+【R】。原生版要加 GPUI 多窗口测试：打开同一草稿两次只有一个窗口；关闭窗口后草稿落盘。

**H-012 发送前只在确有原因时确认，并合并到一个对话框**（v0.2.0 `c2d60ef`；v0.2.6 `53ccd81`）
- 保证：普通回复点「发送」后直接进入撤销倒计时。下列情况合并成一个确认框：回复地址被改到别处、发件账号换了、新收件人像是打错的地址、正文提到附件却没有附件、主题为空。v0.2.6 起，这个确认框还列出发件账号和最终投递地址（包括抄送和密送）。
- 守护：`tests/browser/mail-interactions.test.mjs` 的 "address entry, send confirmation, account validation and custom snooze"；`reliability_tests.rs` 的 `validate_final_recipients_including_cc_and_bcc_before_queueing`。
- 处置：最终收件人校验【R】。触发规则在 `src/lib/sendChecks.ts`、`mailConfirmation.ts`，【W】：先移植成 Rust 并补单元测试，再加 GPUI 对话框测试。

**H-013 凭据失效时就地「更新密码 / 重新授权」**（v0.2.0 `c2d60ef`）
- 保证：密码或授权失效时，列表底部直接给出「更新密码」或「重新授权」，不用删账号重加。新密码先对照账号校验，再去连服务器；密码保存成功后才恢复同步。
- 守护：`reliability_tests.rs` 的 `a_new_password_is_checked_against_the_account_before_any_server_is_contacted`、`saving_a_new_password_resumes_sync_only_once_it_is_stored`；`mail/oauth.rs` 的 `oauth_reauthorization_preserves_the_saved_client`。界面入口【无】。
- 处置：【R】。界面入口要补 GPUI 测试。

**H-014 示例邮件不与真实邮件混在一起**（v0.2.0 `c2d60ef`）
- 保证：没有真实账号时才放示例邮件。添加第一个真实账号后，示例邮件的痕迹全部清除，其他数据不动。启动时清掉残留的示例邮件。之后任何连接都不再显示示例。
- 守护：`reliability_tests.rs` 的 `adding_a_real_account_removes_every_trace_of_the_samples_and_nothing_else`、`startup_clears_leftover_samples_and_never_seeds_them_beside_real_mail`、`samples_are_seeded_only_while_no_real_account_exists`；`perf_tests.rs` 的 `once_a_real_mailbox_is_added_no_connection_shows_a_sample_any_more`。
- 处置：【R】直接复用。

**H-015 翻译目标语言跟随界面语言**（v0.2.0 `c2d60ef`）
- 保证：用户没选翻译目标语言时，跟随界面语言。外语邮件可以设为「总是翻译」。手动翻译过一封后，后面的外语邮件自动翻译。
- 守护：`reliability_tests.rs` 的 `translation_follows_the_interface_language_until_a_target_is_chosen`。
- 处置：【R】。

**H-016 列表多选与整个文件夹标为已读**（v0.2.0 `c2d60ef`）
- 保证：支持 Shift 连选、⌘/Ctrl+A 全选、X 勾选，右键菜单作用于所有已选。「全部已读」覆盖整个文件夹（包括还没加载进列表的邮件），撤销时只恢复原本未读的那些。
- 守护：`reliability_tests.rs` 的 `marking_a_folder_read_covers_unloaded_mail_and_undo_restores_only_what_was_unread`；`tests/unit/threadSelection.test.mjs`；`tests/browser/batch-trash.test.mjs` 的 "bulk actions, drag and undo keep the selected conversations"。
- 处置：【R】+【U】+【W】。原生版要加 GPUI 列表测试：Shift/⌘ 选择、对选区右键、撤销。

**H-017 移到文件夹（V）与拖到侧栏**（v0.2.0 `c2d60ef`）
- 保证：按 V 打开的选择器可以输入筛选，最近用过的排在前面，操作可撤销。邮件可以拖到侧栏的文件夹上。菜单、拖动和垃圾邮件确认都按列表顺序保留所有匹配的行。
- 守护：`tests/unit/threadSelection.test.mjs` 的 "menu, drag and spam confirmation keep every matching row in list order"；`tests/browser/batch-trash.test.mjs`。
- 处置：【U】+【W】。原生版要测 GPUI 拖放（drag 到侧栏 drop target）。

**H-018 附件：一键打开、全部保存、在访达中显示**（v0.2.0 `c2d60ef`；#88 `7795b53` 加固）
- 保证：点附件直接打开，危险文件类型先确认。可以「全部保存」，可以在访达或资源管理器中显示。同名文件不覆盖。同一附件被并发打开时，复用第一份落盘的副本。
- 守护：`commands.rs` 的 `concurrent_attachment_opens_reuse_the_first_persisted_copy`；`reliability_tests.rs` 的 `recipient_encodings_and_download_collision`；`mail/files.rs` 的 `streaming_new_file_handles_collisions_and_cleans_up_on_drop`。
- 处置：【R】。`commands.rs` 的测试要随这段逻辑一起从命令层搬进 core。

**H-019 RFC 8058 一键退订**（v0.2.0 `c2d60ef`）
- 保证：只有安全的普通列表邮件才自动一键退订。请求只发往公网 HTTPS 地址，重定向后和解析出的地址也必须是公网 HTTPS，请求体只含 RFC 8058 规定的表单。退订后归档，可以撤销。
- 守护：`mail/unsubscribe.rs` 的 `list_unsubscribe_values_are_read_like_mail_clients_do`、`one_click_is_only_sent_to_public_https_sites`、`only_ordinary_mail_that_asks_for_one_click_gets_it`、`one_click_request_carries_only_the_rfc_8058_form`、`redirects_and_resolved_addresses_stay_public_and_https`；`reliability_tests.rs` 的 `unsubscribe_uses_one_click_only_for_stored_ordinary_list_mail`；`commands.rs` 的 `unsubscribe_outcomes_keep_the_shape_the_reader_reads`。
- 处置：【R】。

**H-020 可疑邮件自动核验发件域；AI 复核的隐私确认每个服务只问一次**（v0.2.0 `c2d60ef`）
- 保证：DNS 查不到记录算「未知」，不算「缺失」。只发信、没有 MX 的域名不算危险。只解析 DMARC 的 `p` 标签。发给 AI 复核的摘录要先脱敏。
- 守护：`security.rs` 的 `failed_lookups_are_unknown_not_missing`、`send_only_domain_without_mx_is_not_dangerous`、`parses_dmarc_policy_tag_only`、`passes_legitimate_enterprise_with_published_dns`；`ai.rs` 的 `security_review_accepts_notes_and_masks_sensitive_excerpt`。隐私确认只问一次的界面【无】。
- 处置：【R】。确认框只出现一次要补测试。

**H-021 命令面板（⌘K）**（v0.2.0 `c2d60ef`）
- 保证：能搜命令（切换账号、打开设置某一页、移到文件夹、新手引导）。当前账号搜不到时，可以一键改搜全部账号。
- 守护：`tests/browser/released-view.test.mjs` 会通过真实命令面板点击搜索结果，只覆盖了一部分。
- 处置：【W】。原生版要加 GPUI 命令面板测试：输入、选择、跨账号搜索。

**H-022 稍后处理（L）与自定义时间**（v0.2.0 `c2d60ef`；v0.2.6 `53ccd81`）
- 保证：回车沿用上次的选择，数字键直接选，选项显示实际时间。v0.2.6 起可以指定本地日期和时间，设置后显示邮件回到收件箱的时间。界面释放后（H-114），稍后提醒仍由后台进程处理。
- 守护：`tests/browser/mail-interactions.test.mjs` 的 "address entry, send confirmation, account validation and custom snooze"。
- 处置：【W】。时间计算在 `src/lib/snooze.ts`，要移植成 Rust 并补单元测试（跨日、时区）。

**H-023 Gmail 用应用专用密码连接**（v0.2.0 `4f57c8d`）
- 保证：新加的 Gmail 账号用应用专用密码登录，添加界面有开启两步验证和创建应用专用密码的入口。从 WebDAV 恢复的旧 Gmail OAuth 公共注册可以重新授权。
- 守护：`account_sync/tests.rs` 的 `webdav_restores_public_legacy_gmail_registration_for_fresh_authorization`；`db/mod.rs` 的 `provider_presets_cover_all_fog_and_filo_providers`。
- 处置：【R】。

**H-024 AI 回复设置（快捷回复、语气、偏好）**（v0.2.0 `c2d60ef`）
- 保证：快捷回复和语气可增删改，偏好（如落款）每次回复都会遵守，上次用的语气成为默认。这些设置都是可选的，保存后不丢。
- 守护：`reliability_tests.rs` 的 `ai_reply_choices_are_optional_and_survive_a_save`。
- 处置：【R】。

### v0.2.1

**H-025 IMAP IDLE 新邮件即时同步**（v0.2.1 `c3058d5`）
- 保证：每个用密码登录的 IMAP 账号保持一条只读 IDLE 连接，收件箱增长时立刻触发普通同步。不支持 IDLE 的服务器（网易 163/126）按每分钟检查。声称支持 IDLE 却拒绝的服务器之后不再尝试。连接不稳时重试频率不高于每分钟同步。同步进行中到达的邮件会在本轮结束后再同步一次。新邮件不会缩短退避时间。一个慢账号不阻塞其他账号。
- 守护：`mail/watch.rs` 的 `only_a_growing_inbox_asks_for_a_sync`、`a_server_without_idle_is_left_to_the_minute_schedule`、`a_server_that_lists_idle_but_refuses_it_is_not_asked_again`、`a_quiet_wait_is_renewed_and_mail_that_arrived_in_between_is_noticed`、`an_unreliable_connection_is_retried_no_more_often_than_the_minute_sync`；`mail/sync.rs` 的 `slow_account_does_not_block_repeated_polls_for_another_account`、`new_mail_starts_the_next_sync_at_once_but_never_shortens_a_backoff`、`mail_announced_during_a_sync_is_fetched_by_one_more_sync_right_after`。
- 处置：【R】直接复用。同步循环要先从 `tauri::async_runtime` / `AppHandle` 解耦，详见 `03-backend-ipc-inventory.md`。

**H-026 HTTP 连接池与 gzip**（v0.2.1 `c3058d5`）
- 保证：Gmail、Outlook、翻译和 AI 共用带 gzip 的连接池；发信和刷新令牌用各自独立的客户端；直连客户端不跟随重定向。
- 守护：`http.rs` 的 `one_client_reuses_its_connection_where_a_client_per_call_reconnects`、`compressed_answers_arrive_as_the_same_json`、`the_direct_client_does_not_follow_a_redirect`。
- 处置：【R】。

**H-027 Outlook 先同步收件箱，附件列表并行查询**（v0.2.1 `c3058d5`）
- 保证：Outlook 先同步收件箱，再同步其他文件夹，每个文件夹保持列出时的位置。一页里的附件列表三个一组并行查询，按页内顺序入库。
- 守护：`perf_tests.rs` 的 `outlook_reads_the_inbox_first_and_keeps_each_folder_where_it_was_listed`、`outlook_looks_up_a_page_side_by_side_and_stores_it_in_page_order`。
- 处置：【R】。

**H-028 侧栏计数与垃圾邮件文件夹走索引**（v0.2.1 `c3058d5`）
- 保证：侧栏未读数走专门的索引，结果和逐个文件夹查询一致。垃圾邮件文件夹走垃圾索引；把它标为已读时只影响列出的那些。按账号单独查询的结果和账号列表里的条目一致。风险回填覆盖每一封，但很少打扰用户。列表查询的执行计划保持不变。
- 守护：`perf_tests.rs` 的 `an_existing_mailbox_gains_the_counts_index_and_keeps_its_counts`、`the_spam_folder_shows_the_same_rows_as_the_per_conversation_check`、`marking_the_spam_folder_read_touches_only_the_spam_that_was_listed`、`looking_up_one_account_gives_the_entry_of_the_account_list`、`the_risk_backfill_reaches_every_message_and_announces_sparingly`、`lists_and_counts_keep_the_plans_they_were_measured_with`；`reliability_tests.rs` 的 `folder_counts_match_independent_per_folder_queries`。
- 处置：【R】。

**H-029 正文处理结果按内容缓存，快路径与慢路径结果一致**（v0.2.1 `c3058d5`）
- 保证：清洗和深色化后的正文按内容缓存，再次打开不重新处理。每帧最多测量一次。所有性能快路径的结果都和直接算法逐字节一致，包括列表时间格式、JSON 比较、祖先背景查找和深色格式化。
- 守护：`tests/unit/sanitizeCache.test.mjs`、`frameCoalescer.test.mjs`、`ancestorMemo.test.mjs`、`jsonEqual.test.mjs`、`lru.test.mjs`、`listTime.test.mjs`、`perf.test.mjs`；`tests/browser/equivalence.test.mjs` 的 "fast paths give the same results as the plain ones"（在 WebKit 和 Chromium 中各跑一遍）。
- 处置：【U】+【W】。原生版的清洗器（例如基于 `ammonia`）和深色化器要用同一份语料（`tests/browser/corpus.ts`）做「快路径与直接算法结果相同」的 Rust 测试。`ancestorMemo`、`frameCoalescer` 是 DOM 专用的优化，原生版没有对应物，不用移植。

**H-030 打开未读邮件不会重复跑风险检查**（v0.2.1 `c3058d5`）
- 保证：标为已读不会让风险检查再跑一遍。开启 AI 复核时不重复请求。风险结果属于每一封邮件，在阅读之前就已确定，刷新后不丢。
- 守护：`reliability_tests.rs` 的 `risk_belongs_to_each_message_before_reading_and_survives_refresh`；`ai.rs` 的 `multilingual_security_reviews_target_each_locale_and_use_separate_cache_keys`。
- 处置：【R】。

**H-031 新手引导不再缺失；所有密码框都有显示切换**（v0.2.1 `c3058d5`）
- 保证：回到邮箱界面就开始引导，示例邮件上也一样，只出现一次。添加邮箱时，每个服务商的密码框都有眼睛图标。
- 守护：`tests/unit/firstRun.test.mjs` 的 "the tour starts over the sample mail, without waiting for a mailbox of one"、"the tour waits for the mailbox to be in front of the newcomer"。眼睛图标【无】。
- 处置：【U】。眼睛图标要补 GPUI 测试。

**H-032 打开邮件不等同步，也不等列表**（v0.2.1 `c3058d5`）
- 保证：打开邮件走第三条只读连接，不被同步和列表查询阻塞。
- 守护：`db/mod.rs` 的 `opening_a_message_waits_neither_for_sync_nor_for_the_lists`。
- 处置：【R】。

### v0.2.2

**H-033 可选的决策模型**（v0.2.2 `4018de5`）
- 保证：默认关闭，开关、服务和密钥都独立于 AI 模型。开启后有「待回复」筛选、七类分类、发送前检查遗漏附件和钓鱼提示。风险等级仍由本地规则决定，模型不能把邮件标为安全。只发送脱敏后的摘录，范围是收件箱最新的 300 个会话；本地规则能判断的不发送。服务出错或超时就跳过，不影响收发。
- 守护：`decision_tests.rs` 全部 17 个，例如 `the_decision_model_is_off_until_set_up_and_its_settings_survive_a_restart`、`a_message_is_shown_to_the_service_masked_and_asked_only_what_is_still_open`、`local_rules_file_what_they_can_and_leave_the_rest_to_the_model`、`a_service_that_fails_or_stalls_is_reported_not_hidden`、`a_draft_is_checked_for_a_forgotten_attachment_within_a_short_limit`、`only_known_filters_reach_the_list`、`a_mailbox_from_the_previous_version_gains_the_triage_tables_and_keeps_its_mail`；`tests/unit/triage.test.mjs`。
- 处置：【R】+【U】。`src/lib/triage.ts` 的就绪判断、筛选和特征排序要移植成 Rust。

**H-034 设置里直达各服务密钥页的链接**（v0.2.2 `4018de5`）
- 保证：每个托管服务都有密钥页链接，且是该服务的纯 https 地址。未知服务（包括借用 `Object` 属性名的情况）不显示链接。服务名有翻译。
- 守护：`tests/unit/keyPages.test.mjs`。
- 处置：【U】。

**H-035 更新卡片与每小时检查**（v0.2.2 `4018de5`）
- 保证：侧栏更新卡片保持简洁，更新内容在对话框里看。应用开着时每小时检查一次更新。界面释放期间暂停检查（见 H-117）。
- 守护：`tests/browser/update-notes.test.mjs`。检查频率【无】。
- 处置：【W】。原生版要补一个测试，用可注入时钟验证更新检查的调度频率。

**H-036 macOS 重启更新后回到前台**（v0.2.2 `4018de5`；v0.4.6 `33886e6` 重做）
- 保证：更新后应用自动重新打开并处于前台。具体机制见 H-124。
- 守护：同 H-124。
- 处置：【R壳】。

### v0.2.3

**H-037 Windows 窗口底色一致**（v0.2.3 `d6156e6`）
- 保证：侧栏不透出桌面壁纸。浅色和深色主题下，工具栏和三栏是同一种实色。Windows 11 原生标题栏（DWM caption）与工具栏同色。窗口不是 layered 窗口。
- 守护：`smoke-windows-installer.ps1`（对原生标题栏的三个点取样，与 WebView 工具栏颜色比较，并断言 "The installed window is still layered" 不成立）；`check-windows-window.mjs`（`actual.colors.every((color) => color === surface)`）。
- 处置：【P】+【W】。像素取样可以保留；"WebView 工具栏颜色" 改为 GPUI 主题里的颜色常量。

**H-038 窄窗布局、深色正文和快捷键对比度**（v0.2.3 `d6156e6`）
- 保证：窄窗口里阅读工具栏按钮不重叠，列表标题不被挤压。深色模式下正文不会出现白底浅字。逐封处理底栏的快捷键与操作文字对比度至少 4.5:1。Windows 上的快捷键提示显示 Ctrl。
- 守护：`check-windows-window.mjs`（`clippedTitle` 和 "Unreadable shortcut or action label" 的 4.5 对比度检查）；`check-linux-window.mjs`（`toolbarFits`、`subjectClipped`）；`tests/browser/reader-details.test.mjs` 的 "a mail with its own dark scheme keeps readable colors and corrects dark ink"。
- 处置：【W】+【P】。原生版要在 GPUI 布局测试里断言最窄宽度下各元素包围盒互不重叠，并用主题颜色计算对比度。

**H-039 六种语言的验证码识别**（v0.2.3 `d6156e6`）
- 保证：门牌号、电话号码、时区偏移、金额不被当成验证码。规则升级后，已下载的邮件会重新检查，消息和会话摘要一起原子更新。
- 守护：`privacy.rs` 的 `extracts_english_and_chinese_otp`、`otp_ignores_addresses_phone_numbers_timestamps_and_amounts`、`otp_keeps_explicit_and_separately_formatted_codes`、`multilingual_otp_accepts_codes_and_ignores_notification_numbers`；`reliability_tests.rs` 的 `cached_otp_migration_updates_messages_and_thread_summaries_atomically`、`multilingual_otp_reappears_in_already_downloaded_mail_after_a_rules_upgrade`。
- 处置：【R】。

**H-040 六种语言的反钓鱼检测与提示**（v0.2.3 `d6156e6`）
- 保证：能识别索要密码或验证码、可疑登录或付款链接、收款账户变更（回复域名与发件域不同）。合法邮件语料保持安全，钓鱼语料保持被标记。AI 复核说明跟随界面语言。
- 守护：`security.rs` 的全部 21 个测试，例如 `multilingual_phishing_checks_credential_forms_and_sensitive_links`、`multilingual_payment_changes_with_a_different_reply_domain_raise_a_warning`、`phishing_corpus_stays_flagged`、`legit_mail_corpus_stays_safe`、`detects_cyrillic_homoglyph_and_brand_spoofing`；`tests/browser/security-localization.test.mjs` 的 "protects and explains mail in all six interface languages"。
- 处置：检测部分【R】。界面说明【W】：原生版要加 GPUI 测试，六种语言下安全卡片都能渲染出对应文案。

### v0.2.4

**H-041 Windows 侧栏顶部没有空行**（v0.2.4 `39f75e9`）
- 保证：邮箱账号和收起按钮并排在第一行。收起侧栏后，展开按钮在顶部，邮箱图标紧随其下。
- 守护：`check-windows-window.mjs`（"Keep the sidebar toggle in the first toolbar row"、"Place the account beside the toggle, or immediately below it in the rail"）。
- 处置：【W】/【P】。改为 GPUI 布局断言。

### v0.2.5 – v0.2.7

**H-042 完整收件人名单；阅读页不显示账号标签**（v0.2.5 `4161285`；v0.2.7 `1f0ae93`）
- 保证：点收件人一行，能按收件人、抄送、密送看完整名单，长名单可滚动，地址可选中复制。阅读页标题旁不再显示邮箱账号标签。
- 守护：`tests/browser/reader-details.test.mjs` 的 "reader and flow expose recipients, security details and on-demand translation"。
- 处置：【W】。

**H-043 去掉翻译提醒条，改为按需翻译**（v0.2.5 `4161285`）
- 保证：外语邮件正文上方不再显示提醒条。手动模式下，翻译按钮或 T 键只翻译当前会话。已开启的自动翻译继续生效。
- 守护：同 H-042 的浏览器测试；翻译引擎由 `translate.rs` 的 `parses_google_nested_and_flat_arrays`、`maps_deepl_and_microsoft_language_codes`、`sqlite_translation_cache_roundtrip_and_clear` 守护。
- 处置：翻译引擎【R】；界面【W】。

**H-044 决策模型的可疑提示进入安全入口**（v0.2.5 `4161285`）
- 保证：安全入口给出简短提示，点开能看到原因和本地风险评分。高风险邮件仍直接显示警告。
- 守护：`tests/unit/triage.test.mjs` 的 "only traits the model is confident about are mentioned, most likely first"；`tests/browser/security-localization.test.mjs`。
- 处置：【U】+【W】。

### v0.2.6

**H-045 收件人输入框：联系人联想、批量粘贴、键盘操作**（v0.2.6 `53ccd81`）
- 保证：收件人、抄送、密送都能从本机联系人中选，用方向键和回车选人。一次粘贴多个地址（中文分号、大小写重复的地址也能处理）。已选地址可以用键盘删除。
- 守护：`tests/browser/mail-interactions.test.mjs` 的 "address entry, send confirmation, account validation and custom snooze"（`run("paste", field("密送"), …)`）。
- 处置：【W】。`src/lib/recipientAddresses.ts` 要移植成 Rust 并补单元测试；原生版要写 GPUI 输入组件测试。

**H-046 添加邮箱时就地提示填错的地址或端口**（v0.2.6 `53ccd81`）
- 保证：地址或端口有误时，提示显示在对应的输入框旁边。
- 守护：同 H-045 的浏览器测试（account validation 部分）。
- 处置：【W】。

### v0.2.8

**H-047 POP3 收信**（v0.2.8 `43db865`；v0.2.10 加同步范围）
- 保证：用 UIDL 识别没收过的邮件，服务器上的副本保留，标已读、归档、删除只在本机生效。重启后能续传，本地删掉的邮件不会回到收件箱。存不下的邮件会回滚它的 UIDL。超大邮件不阻塞其他邮件。STLS 被拒时不发送凭据。已知 2 万封时只需一次 LIST。服务器不支持 TOP 时退回整封下载。给已有 IMAP 账号建 UIDL 表时不动它的邮件。
- 守护：`mail/pop3/tests.rs` 的 `resumes_after_restart_and_keeps_deleted_mail_out_of_the_inbox`、`rolls_back_uidl_when_the_message_cannot_be_stored`、`oversized_mail_does_not_hold_up_other_mail`、`sends_no_credentials_if_stls_is_rejected`、`authenticates_and_checks_uidl_over_implicit_tls_and_stls`、`twenty_thousand_known_messages_need_only_one_listing`、`a_server_without_top_downloads_everything_as_before`、`creating_the_uidl_table_keeps_an_existing_imap_account_and_mail`。
- 处置：【R】。

**H-048 收信和发信分别验证**（v0.2.8 `43db865`）
- 保证：把 SMTP 端口填进 POP3 设置时，提示检查收信配置。在 POP3 写出任何命令之前就识别并拒绝 SMTP 问候。没有 SMTP 配置时不发起任何网络请求。同一主机的不同端口可以分别认证。
- 守护：`mail/pop3/tests.rs` 的 `smtp_greeting_is_rejected_before_pop3_can_write_any_command`、`smtp_connection_test_rejects_a_pop3_port_before_any_command`、`pop3_and_smtp_can_authenticate_on_separate_ports_of_the_same_host`、`implicit_tls_does_not_fall_back_when_the_port_speaks_plain_smtp`、`smtp_diagnostics_need_more_than_a_number_or_host_name`；`commands.rs` 的 `account_validation_names_an_smtp_service_in_the_pop3_field`、`password_connection_requires_a_smtp_configuration_before_any_network_request`。
- 处置：【R】。`commands.rs` 的两个测试要随校验逻辑搬进 core。

### v0.2.9

**H-049 IMAP 首次同步显示进度，读不到正文的邮件单独重试**（v0.2.9 `12f1281`）
- 保证：显示当前文件夹的同步进度。读不到正文的邮件单独重试，不产生重复行，其他文件夹照常可用。分批流式同步时 UID 不冲突。待刷新正文按账号从新到旧处理。
- 守护：`mail/imap.rs` 的 `a_missing_body_keeps_other_folders_usable_and_is_retried_without_duplicate_rows`、`syncs_all_folders_and_streams_a_second_batch_without_uid_collisions`；`perf_tests.rs` 的 `bodies_waiting_for_a_refresh_are_found_newest_first_per_account`；进度显示由 `tests/browser/sync-storage.test.mjs` 守护。
- 处置：同步逻辑【R】；进度条【W】。

**H-050 Gmail 同一封邮件在多个标签下合并显示**（v0.2.9 `12f1281`）
- 保证：同一封邮件的多个 IMAP 副本共享一行显示，但各文件夹的 UID 都保留。
- 守护：`reliability_tests.rs` 的 `gmail_imap_copies_share_a_display_row_without_losing_folder_uids`。
- 处置：【R】。

**H-051 「已发送」按最后一封发出的邮件排序**（v0.2.9 `12f1281`）
- 保证：显示最后一封发出邮件的收件人、摘要和时间，打开后仍是完整会话。旧库（v7）里的已发送行和转发附件保留。
- 守护：`reliability_tests.rs` 的 `sent_rows_follow_the_last_outgoing_message_and_keep_the_conversation`、`a_version_seven_mailbox_keeps_older_sent_rows_and_forwarded_attachments`。
- 处置：【R】。

**H-052 深色模式修正难辨的文字，读信时可切回浅色**（v0.2.9 `12f1281`）
- 保证：自带深色方案的邮件保持可读，深色文字会被校正。单封邮件可以切回浅色显示。
- 守护：`tests/browser/reader-details.test.mjs` 的 "a mail with its own dark scheme keeps readable colors and corrects dark ink"；`tests/browser/equivalence.test.mjs`。
- 处置：【W】。逻辑在 `src/lib/darkFormatter.ts`。原生版无论用哪种渲染方案，都要用同一份语料测「暗底上的文字对比度达标」。

**H-053 附件在正文上方；无名转发邮件可作为 `.eml` 打开**（v0.2.9 `12f1281`）
- 保证：收起的邮件也能看到附件，不用先加载正文。没有文件名的转发邮件被识别出来，字节不变，可以作为 `.eml` 打开。
- 守护：`tests/browser/reader-details.test.mjs` 的 "attachments are visible on collapsed messages and reachable before the body"；`mail/mime.rs` 的 `unnamed_forwarded_attachments_are_recognized_and_keep_their_bytes`；`commands.rs` 的 `build_rfc822_eml_includes_headers_and_multipart`。
- 处置：MIME 部分【R】；界面【W】。

**H-054 Linux 侧栏用实色背景；DEB 推荐中日韩字体**（v0.2.9 `12f1281`）
- 保证：透明窗口在部分桌面环境下会出现重影，所以侧栏用实色。DEB 包推荐安装 CJK 字体。
- 守护：`check-linux-window.mjs`（`view.sidebar?.startsWith("rgb(")`，在 WebKitGTK 中布局）。字体依赖【无】，只在 `tauri.conf.json` 的 deb 配置里。
- 处置：【W】/【P】。GPUI 在 Linux 上的窗口透明度和字体回退要重新验证：给 `smoke-linux-installers.sh` 加原生窗口截图。

**H-055 Outlook 内嵌图片在正文之后加载；翻译跳过历史引用**（v0.2.9 `12f1281`）
- 保证：内嵌预览图不拖慢正文显示。快速切换邮件时，排队中的预览被丢弃，当前邮件优先。翻译跳过 Outlook 的历史引用块。内嵌图片只按校验过的附件元数据加载。
- 守护：`tests/browser/reader-details.test.mjs` 的 "an inline preview arrives without delaying the message body"、"rapidly leaving mail drops queued previews and prioritizes the current reader"、"a history block is excluded from translation"；`reliability_tests.rs` 的 `graph_inline_images_are_loaded_from_validated_attachment_metadata`。
- 处置：【W】+【R】。取消和优先级调度要在原生版的异步任务层重写，并补 Rust 测试。

**H-056 决策模型：测试密钥成功即保存，开关打开后才自动分拣**（v0.2.9 `12f1281`）
- 保证：测试密钥不会打开分拣。只有打开开关后才分拣新邮件，而且要等首次同步结束、晚于开启时间。历史邮件要单独操作才补分拣，可以停止。
- 守护：`tests/browser/mail-interactions.test.mjs` 的子测试 "testing a model key leaves sorting off and history requires its own action"；`reliability_tests.rs` 的 `automatic_decisions_start_after_initial_sync_and_also_respect_the_enable_time`；`decision_tests.rs` 的 `new_inbox_mail_is_decided_once_and_the_list_can_be_narrowed_by_it`。
- 处置：【R】+【W】。

### v0.2.10

**H-057 往年邮件显示年份**（v0.2.10 `001464d`）
- 保证：列表里往年的邮件显示完整日期（如 2025/12/31），今年的只显示月日。阅读页和逐封处理同理。各语言、各时区的结果与直接调用 `Intl` 一致。系统时区变化后跟着变。
- 守护：`tests/unit/listTime.test.mjs` 的 "mail from another year shows the year; mail from this year does not"、"reader dates gain the year only for mail from another year"、"…and in every time zone"、"kept formatters follow a change of the system time zone, as a new formatter does"。
- 处置：【U】。原生版用 ICU4X 或 `chrono` 重写，要用同样的六语 × 多时区表格做对照测试。

**H-058 列表滚动条常显**（v0.2.10 `001464d`）
- 保证：滚动条一直显示，10px 宽整条都能拖，鼠标悬停时加深。
- 守护：【无】。
- 处置：原生版要补 GPUI 测试：内容溢出时滚动条可见，拖动滚动条能滚到底。

**H-059 同步范围**（v0.2.10 `001464d`）
- 保证：可选最近 30 天、3 个月、1 年或全部。放宽范围会补下载更早的邮件，缩短范围保留已下载的。IMAP 按服务器收信时间过滤，Gmail 和 Outlook 由服务端按日期列出，POP3 从新到旧读信头，遇到旧邮件就停。
- 守护：`mail/imap.rs` 的 `download_range_skips_older_mail_and_a_longer_range_fetches_it`；`reliability_tests.rs` 的 `gmail_download_range_lists_recent_mail_and_a_longer_range_lists_again`、`outlook_download_range_filters_the_delta_and_a_longer_range_starts_a_new_one`；`mail/pop3/tests.rs` 的 `download_range_reads_headers_newest_first_and_stops_at_old_mail`。
- 处置：【R】。

**H-060 关闭窗口后在后台继续收信；单实例**（v0.2.10 `001464d`）
- 保证：Windows 和 Linux 点关闭后缩到托盘（Linux 默认不开），macOS 留在程序坞。没有托盘图标的环境下，关闭就是退出。再次启动会唤回已在运行的窗口，不会留下第二个进程。
- 守护：`tray.rs` 的 `closing_quits_by_default_only_where_no_tray_icon_may_be_shown`；`smoke-windows-installer.ps1`（"Closing the window hid it and kept Waft running in the tray"、"Launching Waft again showed the running window; no second copy stayed open"）；`smoke-linux-installers.sh`（"A second launch did not hand over to the running Waft"）。
- 处置：【R壳】+【P】。Windows 脚本通过 Win32 API 查窗口句柄，基本可以沿用；单实例要换一种实现（例如命名管道或 Unix socket 加文件锁）。

### v0.2.11

**H-061 macOS 内置 Agent CLI**（v0.2.11 `4429a70`）
- 保证：在「设置 → Agent 访问」授权后，本机 Agent 能查找和读取邮件，读取不改变未读状态，只能在授权的邮箱范围内。可以按授权保存回复草稿，重试和修订遵循桌面端的发送流程。拒绝改写发件账号和无效输入。socket 是私有的，只回收已失效的监听。
- 守护：`agent/tests.rs` 的 `reads_stay_in_scope_and_keep_unread_state`、`inbox_cursor_returns_distinct_messages_in_the_authorized_mailbox`、`draft_retries_and_revisions_preserve_the_desktop_send_flow`、`rejects_sending_account_overrides_and_invalid_input`、`socket_is_private_and_only_reclaims_a_stale_listener`；`verify-macos-installer.sh`（"The Waft app in the disk image must include the Agent CLI"）。
- 处置：【R】+【P】。

**H-062 侧栏标签管理**（v0.2.11 `4429a70`）
- 保证：右键可以重命名、删除自定义标签，隐藏和恢复系统标签。刷新时同步网页端的改名和删除。删除 Gmail 标签不删邮件。系统文件夹按服务器 ID 识别，不能被改。重命名后缓存里子文件夹的路径跟着更新，文件夹 ID 不变。隐藏的标签在升级和重启后仍隐藏。
- 守护：`reliability_tests.rs` 的 `gmail_labels_use_stable_ids_and_refresh_removes_the_label_without_mail`、`graph_folder_edits_check_the_server_ids_of_system_folders`、`graph_folder_rename_updates_cached_child_paths_without_changing_folder_ids`、`upgrading_folders_preserves_mail_and_hidden_labels_survive_restart`；`mail/imap.rs` 的 `imap_folder_edit_preserves_hierarchy_and_refuses_system_folders`、`folder_refresh_reconciles_web_changes_only_after_tagged_list_ok`；`tests/browser/label-management.test.mjs` 的 "sidebar label edits, hiding and server refresh"；已安装应用的 `desktop-label-fixture.mjs` 与 `seed-labels.py`。
- 处置：【R】+【W】+【P】。

**H-063 临时登录失败不误报密码失效**（v0.2.11 `4429a70`）
- 保证：Gmail 等 IMAP 偶发登录失败时不提示「密码或授权码失效」。只有密码确实被拒时才停止同步并要求新密码。令牌刷新只在终止性错误时要求重新授权。
- 守护：`reliability_tests.rs` 的 `imap_login_distinguishes_transient_refusals_from_rejected_credentials`、`only_a_refused_password_stops_sync_and_asks_for_a_new_one`；`mail/oauth.rs` 的 `refresh_errors_only_request_reauthorization_for_terminal_credentials`。
- 处置：【R】。

**H-064 部分语言下「添加邮箱」按钮不换行**（v0.2.11 `4429a70`）
- 保证：侧栏底部的按钮在六种语言下都只占一行。
- 守护：【无】，只在安装包截图里人工复核。
- 处置：原生版要补 GPUI 测试：六种语言下按钮高度等于单行高度。

### v0.2.12

**H-065 批量标记合并提交，剩余操作实时显示**（v0.2.12 `2ed3041`）
- 保证：批量已读、未读、星标合并提交。同一邮箱剩余的操作数实时更新，反复失败的标记可以在设置里处理。99 封 Gmail 已读跨标签合并提交，之后的未读操作保持顺序。相关操作按顺序执行，其他邮件照常可用。连续的标记改动每个文件夹只 SELECT 一次，移动操作总是 SELECT。改名后的 IMAP 文件夹，排队中的标记改动不丢。
- 守护：`reliability_tests.rs` 的 `ninety_nine_gmail_reads_batch_across_labels_and_keep_later_unread_ordered`、`queue_orders_related_operations_and_keeps_other_mail_usable`、`renamed_imap_folder_keeps_the_mail_and_queued_flag_change`；`perf_tests.rs` 的 `a_run_of_flag_changes_selects_each_folder_once_and_moves_always_select`；`tests/browser/sync-storage.test.mjs`。
- 处置：【R】+【W】。

**H-066 Gmail 临时登录失败自动重试，重新登录后恢复账号状态**（v0.2.12 `2ed3041`）
- 保证：同 H-063；另外，原授权重新登录成功后，账号状态及时恢复。
- 守护：`reliability_tests.rs` 的 `saving_a_new_password_resumes_sync_only_once_it_is_stored`；`mail/oauth.rs` 的 `oauth_reauthorization_preserves_the_saved_client`。
- 处置：【R】。

**H-067 增量标记同步；跨标签复用正文**（v0.2.12 `2ed3041`）
- 保证：服务器支持 CONDSTORE 时，没变化的文件夹跳过 FLAGS 列表。同步变更只取出一次，包括文件夹和 UID 的删除。Gmail 多标签下的同一封邮件复用已有正文。
- 守护：`mail/imap.rs` 的 `unchanged_folders_skip_the_flag_listing_until_the_server_reports_a_change`；`reliability_tests.rs` 的 `sync_changes_are_drained_once_and_include_folder_and_uid_removals`。
- 处置：【R】。

**H-068 本地存储清理**（v0.2.12 `2ed3041`）
- 保证：可以清理 IMAP 附件缓存和同步范围外的旧正文。清理前向服务器核实 UID，草稿和有待处理操作的会话保留。之后再打开时重新下载。
- 守护：`reliability_tests.rs` 的 `local_cleanup_rechecks_uid_and_preserves_drafts_and_pending_threads`；`tests/browser/sync-storage.test.mjs`。
- 处置：【R】+【W】。

### v0.2.13

**H-069 后台新邮件系统通知**（v0.2.13 `0f081c7`）
- 保证：Waft 在后台收到新邮件时发系统通知，只计新的、未读的收件箱邮件。「设置 → 通用」可以关闭。旧版设置升级后默认开启。
- 守护：`reliability_tests.rs` 的 `incoming_notification_counts_only_new_unread_inbox_mail`；默认值的断言在 `new_settings_send_immediately_while_saved_undo_delays_are_retained` 里（检查 `new_mail_notifications` 字段）。
- 处置：【R】。通知投递部分见 H-091、H-097。

**H-070 新安装默认立即发送**（v0.2.13 `0f081c7`）
- 保证：新安装的撤销发送延迟为 0；之前保存过的撤销时间继续生效。
- 守护：`reliability_tests.rs` 的 `new_settings_send_immediately_while_saved_undo_delays_are_retained`。
- 处置：【R】。

**H-071 联系人 CSV 导入导出**（v0.2.13 `0f081c7`）
- 保证：导入前先预览，并去重。导出到「下载」文件夹。联系人独立于邮件保存，写信时用于地址联想。
- 守护：`reliability_tests.rs` 的 `contacts_csv_is_previewed_deduplicated_and_preserved_independently_of_mail`；已安装应用的 `desktop-contacts-fixture.mjs`。
- 处置：【R】+【P】/【W】。

**H-072 在未读列表中阅读，邮件不会消失**（v0.2.13 `0f081c7`）
- 保证：在「未读」筛选下打开一封邮件，它自动标为已读后，阅读区仍显示这封邮件，可以继续读和切换。
- 守护：`tests/browser/unread-reader.test.mjs` 的 "reading unread mail keeps the selected conversation"。
- 处置：【W】。原生版要加 GPUI 测试：筛选变化后选中项仍然保留。

### v0.2.14

**H-073 名称含反斜杠或双引号的 IMAP 文件夹**（v0.2.14 `6d2857c` #31）
- 保证：按 IMAP LIST 的格式解码带引号的名称和分隔符，literal 名称照服务器原文使用，每个名称只加一次引号。旧标签按目录对账规则处理，保留已有缓存和文件夹 ID。中文的修改版 UTF-7 能解码。
- 守护：`mail/imap.rs` 的 `unescapes_only_valid_imap_quoted_sequences_and_detects_quoted_list_entries`、`imap_folder_edits_quote_each_name_once`、`quoted_imap_labels_sync_incrementally_without_rebinding_old_folders`、`decodes_chinese_imap_modified_utf7_folders`；`reliability_tests.rs` 的 `folder_path_upgrade_preserves_v12_messages_drafts_and_folder_identity`。
- 处置：【R】。

**H-074 macOS 顶栏可拖动；收起侧栏时给红绿灯留位**（v0.2.14 `9dcf745` #36）
- 保证：标题和工具栏的空隙可以拖动窗口，顶栏按钮仍能点击。侧栏收起后，三颗窗口按钮都在侧栏内，开关居中放在它们下面。
- 守护：`tests/browser/main-titlebar.test.mjs` 的子测试 "title text drags and Flow still opens"、"collapsed rail reserves space for native controls"。
- 处置：【W】。GPUI 要设置 `titlebar` 的 `appears_transparent`、`traffic_light_position`，并划出拖动区域；需要 macOS 原生测试，可以用 AX 取红绿灯的位置，或用 CGEvent 拖动后比较窗口位置。

### v0.3.0

**H-075 Windows 应用和托盘图标不偏小**（v0.3.0 `03cd516`）
- 保证：同 H-008 的 Windows 部分，托盘各缩放档位也包括在内。
- 守护：`check-windows-icons.ps1`。
- 处置：【P】。

**H-076 同步状态栏出现或收起时，空收件箱提示不跳动**（v0.3.0 `03cd516`）
- 保证：底部同步状态栏出现或收起时，「收件箱已清空」的标题和图标位置偏移不超过 0.5px。
- 守护：`check-windows-window.mjs`（比较 empty-idle 与同步中两种状态下 `title` 和 `icon` 的位置）。
- 处置：【W】。改为 GPUI 布局测试。

### v0.3.1 – v0.3.2

**H-077 待办事项**（v0.3.1 `2d58439`）
- 保证：用用户配置的 AI 从邮件中提取任务，可以从清单打开来源邮件。重复提取不产生重复项，按账号隔离，本地状态（勾选等）保留。失败的请求可以重试。旧版本的待办升级后保持顺序。来源都必须存在。不可能的日期不会成为截止日期。
- 守护：`reliability_tests.rs` 的 `todo_extractions_are_scoped_and_idempotent_and_keep_local_state`、`mail_todos_use_the_configured_model_and_can_retry_a_failed_request`、`todos_from_the_previous_version_survive_the_upgrade_in_order`；`todos.rs` 的 `requires_every_source_and_preserves_order`、`impossible_dates_do_not_become_deadlines`；`tests/browser/community-feedback.test.mjs`。
- 处置：【R】+【W】。

**H-078 邮箱别名、分组与 Gmail 子标签层级**（v0.3.1 `2d58439`；v0.3.7 `2a50bec` 按账号分组）
- 保证：别名和分组不改变原账号对象。Gmail 的父标签（包括只在路径里出现的隐式父级）可以展开和折叠，文件夹 ID 和账号边界保持。多个邮箱的文件夹和标签按账号分组，原有层级保留。
- 守护：`tests/unit/mailboxOrganization.test.mjs` 的 "mailbox aliases and grouping preserve the original account objects"、"Gmail makes real and implicit parents, preserving folder ids and account boundaries"；`tests/browser/account-sync.test.mjs`（grouped folders）。
- 处置：【U】+【W】。

**H-079 写信时直接粘贴图片**（v0.3.1 `2d58439`）
- 保证：粘贴截图会加入附件区；粘贴普通文本仍是文本。
- 守护：`tests/browser/community-feedback.test.mjs`（`pastePlain`、`pasteScreenshot`）。
- 处置：【W】。原生版的剪贴板图片读取（GPUI `ClipboardItem` 的图片格式）要在三个平台上分别测试。

**H-080 待办三栏布局与自动提取**（v0.3.2 `dbe31fb`）
- 保证：点中间栏的任务，右栏直接展开原邮件。自动提取需要用户开启，扫描最近 24 小时、48 小时或 7 天的未读来信，每封未扫描的邮件最多重试一次。
- 守护：`reliability_tests.rs` 的 `automatic_todos_respect_opt_in_lookback_and_retry_once_per_unscanned_mail`；`tests/browser/community-feedback.test.mjs`。
- 处置：【R】+【W】。

### v0.3.3 – v0.3.4

**H-081 划选正文后，右键复制、翻译或问 AI**（v0.3.3 `4068eb0`；v0.3.4 `628d5fd`）
- 保证：选中文字本身不弹菜单，要右键或 Control 点按才出现 Waft 菜单，WebKit 的系统菜单不会盖住它。侧栏普通项目不会出现「重新加载」菜单。默认只发送选中的文字，可以选择附上整封邮件。卡片支持失败重试、复制反馈和关闭；切换会话时卡片收起；关闭后焦点回到阅读区，搜索快捷键可用。
- 守护：`tests/browser/mail-text-actions.test.mjs` 的 "selected mail text actions require a context click"；`check-macos-context-menu.swift`（"Selecting text opened the context menu before a click"、"A WebKit menu covered the Waft menu"、"The ordinary sidebar entry opened WebKit's fallback context menu"、"Copy did not put the selected greeting on the clipboard"）；已安装应用的 `desktop-text-selection-fixture.mjs`；`ai.rs` 的 `mail_selection_prompt_omits_context_by_default_and_rejects_invalid_input`。
- 处置：提示词部分【R】；其余【W】+【P】。原生版正文能否选中文字取决于渲染方案（见 1.4）。`check-macos-context-menu.swift` 用 CGEvent 加 Vision OCR，这一套可以保留，只需改「WebKit 回退菜单」相关的断言。

**H-082 撤销发送倒计时与实际投递时间一致**（v0.3.4 `628d5fd`）
- 保证：倒计时按保存的截止时间走，撤销后打开原来那份草稿。
- 守护：`tests/browser/mail-text-actions.test.mjs` 的子测试 "send undo follows the saved deadline and reopens the exact draft"；`reliability_tests.rs` 的 `draft_reopen_undo_and_crash_recovery_preserve_addresses_and_attachments`。
- 处置：【W】+【R】。

**H-083 同步状态的配色**（v0.3.4 `628d5fd`）
- 保证：普通同步状态用中性色，只有确定需要更新密码或重新授权时才用红色。
- 守护：【无】。
- 处置：原生版要补 GPUI 视图测试。

### v0.3.5

**H-084 Windows 用系统信任校验邮件服务器证书**（v0.3.5 `211bfa3`）
- 保证：Windows 上 IMAP、POP3、SMTP 认可系统已信任的证书，保留探测出的证书域名候选。校验失败时提示明确，连接测试可以重试。
- 守护：`mail/tls/tests.rs` 的 `mail_tls_trust_policy`（`#[ignore]`，CI 中由 `test-windows-mail-tls.ps1` 导入测试根证书后运行）；`tests/browser/mail-interactions.test.mjs` 的 "certificate errors stay readable and the connection test can be retried"。
- 处置：【R】+【P】（Windows 脚本可直接复用）；错误提示界面【W】。

### v0.3.6

**H-085 托盘未读只计真实收件箱会话**（v0.3.6 `36e5d37`；行为最终版见 H-118）
- 保证：未读标记只统计真实收件箱会话（不含示例邮件、垃圾邮件等）。窗口最小化时也会更新。
- 守护：`reliability_tests.rs` 的 `tray_unread_uses_only_real_inbox_threads`。
- 处置：【R】。

**H-086 cPanel 的已发送副本**（v0.3.6 `36e5d37`）
- 保证：通过 IMAP 发送的新邮件会出现在网页端「已发送」。APPEND 的确认丢失时也不会产生重复副本。
- 守护：`reliability_tests.rs` 的 `cpanel_sent_copy_survives_lost_append_confirmation_without_duplicates`。
- 处置：【R】。

**H-087 回复后原邮件显示回复标记**（v0.3.6 `36e5d37`）
- 保证：回复确认成功后，原邮件在列表和阅读页显示回复标记，并同步 IMAP `\Answered`。升级后缓存邮件和 UID 游标保持不变。
- 守护：`reliability_tests.rs` 的 `confirmed_reply_marks_the_original_and_syncs_its_imap_flag`、`replied_flag_upgrade_keeps_cached_messages_and_imap_uid_cursors`；已安装应用的 `desktop-reader-fixture.mjs`（`inspectReplyBadge`："Show the reply indicator in the installed narrow reader"）。
- 处置：【R】+【W】。

### v0.3.7

**H-088 WebDAV 加密账号备份与跨设备恢复**（v0.3.7 `2a50bec`）
- 保证：密文对格式、口令和每个字节都做认证，拒绝回滚。两台设备的改动会合并，陈旧写入和无条件写入被拒绝。恢复不碰在线服务器，也不丢已有邮件。远端删掉的账号不会在本地被删。凭据库有独立的密钥，按邮箱选择是否备份密码，默认关闭；OAuth 账号和未验证的账号不能备份。登录前先核对凭据与账号的绑定。批量恢复只恢复已验证、且本地缺失的密码。写入丢失或本地提交失败时，备份要么恢复要么撤回。URL 中不得嵌入凭据，也不接受不安全的 URL。连接探测要验证条件写入，并删除它自己写的测试文件。
- 守护：`account_sync/tests.rs` 的 `webdav_ciphertext_authenticates_format_passphrase_and_every_byte`、`webdav_rejects_rollback_and_does_not_remove_remote_deleted_accounts_locally`、`webdav_two_devices_merge_restore_and_refuse_stale_or_unconditional_writes`、`webdav_applies_profile_without_touching_live_servers_or_losing_existing_mail`、`webdav_rejects_embedded_credentials_insecure_urls_and_invalid_profiles`、`webdav_local_profile_edit_preserves_other_fields_and_refuses_a_same_field_conflict`、`webdav_connection_probe_verifies_conditions_and_removes_its_test_file`；`account_sync/vault/tests.rs` 全部 7 个；`#[ignore]` 的 `webdav_native_vault_round_trips_credentials`、`webdav_native_credentials_batch_restores_only_verified_missing_passwords`（CI 在三个平台上用 `webdav_native_ -- --ignored` 运行）；`tests/browser/account-sync.test.mjs`；已安装应用的 `desktop-account-sync-fixture.mjs`。
- 处置：【R】（`webdav_native_*` 依赖系统钥匙串，凭据服务名不能改）+【W】+【P】。

**H-089 移到废纸篓前的确认对所有入口生效**（v0.3.7 `2a50bec`）
- 保证：开启「移至废纸篓前显示确认」后，所有删除入口都会先确认，不再有遗漏。
- 守护：`tests/browser/account-sync.test.mjs` 的 "trash confirmation, grouped folders and WebDAV account sync"。
- 处置：【W】。原生版要把删除入口集中到一个命令上（逻辑对应 `src/lib/deleteEntry.ts`），并测试每个入口。

**H-090 多邮箱的文件夹按账号分组**（v0.3.7 `2a50bec`）
- 保证：见 H-078，这里单列是为了回归矩阵里有对应的一行。
- 守护：同 H-078。
- 处置：【U】+【W】。

**H-091 最小化后的新邮件通知遵循系统设置**（v0.3.7 `2a50bec`；v0.3.10 系列提交）
- 保证：Windows 和 macOS 窗口最小化后仍能收到新邮件通知，横幅和提示音遵循系统通知设置。macOS 用系统默认提示音。Windows 注册通知发送方时不产生横幅和声音。安装时注册通知身份，卸载时移除。
- 守护：`mail_notifications.rs` 的 `new_mail_uses_the_macos_default_sound`；`mail_notifications/windows_sender.rs` 的 `permission_registration_has_no_banner_or_sound`；`smoke-windows-installer.ps1`（"The installed app is missing its Windows notification identity"、"The uninstaller left its notification identity registered"）；`notification-desktop.yml`（仅手动触发）+ `tests/native/notification_desktop.rs` + `observe-notification.py` + `notification-windows-audio.ps1` / `notification-windows-session.ps1` / `notification-windows-control.ps1`。
- 处置：【R壳】+【P】。`tests/native/notification_desktop.rs` 直接依赖 `AppHandle`，要改写；观察脚本（系统日志、音频采样、OCR 横幅）可以保留。

### v0.3.8 – v0.3.9

**H-092 Intel Mac 原生安装包与应用内更新**（v0.3.8 `e3df9a0`）
- 保证：提供 x86_64 DMG，Intel Mac 也能应用内更新。
- 守护：`ci.yml` 的 `intel-installer` 任务 + `verify-macos-installer.sh … x86_64 --ci-install`。
- 处置：【P】。

**H-093 超宽邮件不截断，可横向滚动**（v0.2.9 起步；v0.3.8 `e3df9a0` 完善）
- 保证：正文宽度跟随阅读区。固定宽度的模板缩放到可用宽度。放不下的表格可以通过正文上方的横向滑块滚到最后一列。居中的宽表格首列可达。从右到左排版的宽表格能滚到左边缘。展开后的宽引用可以滚动。响应式的宽图片和有意的纵向裁剪保持原布局。
- 守护：`tests/browser/reader-details.test.mjs` 的子测试 "wide mail can scroll to its final column"、"a fixed-width template fits the available width in both reading views"、"a clipped table is readable at desktop width and scrollable in a narrow reader"、"a responsive wide picture and intentional vertical cropping retain their layout"、"a wide quoted reply can scroll after it is expanded"、"a centered wide table keeps its first column reachable"、"a wide right-to-left table scrolls to its left edge"；已安装应用的 `check-windows-window.mjs` / `check-linux-window.mjs`（经由 `desktop-reader-fixture.mjs` 的 `wideMailIsReadable` 和 `seed-wide-reader.py`："Read the last column and dark text of a wide message"）。
- 处置：【W】+【P】。这是迁移风险最高的一组，原生版要按所选的正文渲染方案重写全部 7 个场景。

**H-094 窗口缩放时，宽邮件滑块不用过期的范围**（v0.3.8 之后 `88c1b40` #49，随 v0.3.9 发布）
- 保证：宽度变化后，滑块的最大值立刻跟上实际可滚动的宽度，不会停在旧值，导致最后一列滚不到。
- 守护：`tests/browser/reader-details.test.mjs` 的 "a clipped table is readable at desktop width and scrollable in a narrow reader"（"Expected a stale slider range" 那一段）。
- 处置：【W】。原生版要测：resize 事件之后，同一帧内滚动范围就已更新。

**H-095 坚果云 WebDAV**（v0.3.9 `4084cc4`，Fixes #50）
- 保证：兼容坚果云的条件写入（ETag），初次连接和备份都能用。首次备份仍然保护其他设备已经创建的文件。连接探测检查创建和更新两种条件。
- 守护：`account_sync/tests.rs` 的 `webdav_nutstore_etags_support_two_devices_without_lost_updates`、`webdav_nutstore_connection_probe_checks_create_and_update_conditions`。
- 处置：【R】。

### v0.3.10 – v0.3.11

**H-096 首次使用就能开启通知，设置里可查看权限**（v0.3.10 `8ff5e6d`，含 `05dac5d`、`16ac5bd`、`412e2d8`、`588ef14`、`6b65a14`、`bdc65f0` 等）
- 保证：首次使用时引导卡片提供「允许通知」。「设置 → 通用」显示当前通知权限，可打开系统设置调整；从系统设置返回后状态会刷新。Windows 在首次查询时静默注册通知。macOS 统一使用新的授权和投递接口，同时兼容旧系统。
- 守护：`tests/browser/community-feedback.test.mjs`（"允许通知"、`community.notificationActions`）；`permission_registration_has_no_banner_or_sound`；`notification-desktop.yml` 中权限被拒、从系统设置返回、系统内关闭通知这几个场景（`observe-notification.py`）。
- 处置：【W】+【R壳】+【P】。

**H-097 最小化后不漏提醒，首次导入保持静默**（v0.3.10 `05dac5d`、`698cdbe`、`8ff5e6d`）
- 保证：只要收件箱同步成功就提醒，即使同一轮其他文件夹出错。首次导入历史邮件和重复同步不提醒。通知检查点在重启和重试之间保留。Graph 只在读完收件箱最后一页后才推进检查点。
- 守护：`reliability_tests.rs` 的 `inbox_notification_checkpoint_survives_folder_errors_restarts_and_retries`（使用 `tests/native/notification_inbox.rs` 的 IMAP 假服务器）、`graph_only_advances_notification_checkpoint_after_the_last_inbox_page`、`incoming_notification_counts_only_new_unread_inbox_mail`；`notification-desktop.yml`（真实来信经完整账号同步入口后，检查横幅和系统音频）。
- 处置：【R】（`notification_inbox.rs` 不依赖 Tauri）+【P】。

**H-098 离线队列积压和大批量选择时仍然流畅**（v0.3.10 `9ea7c77`）
- 保证：待处理队列很长时，读取依旧快。大量会话被选中时，打开命令面板、拖动和批量操作响应及时。重复的 ID 按选择顺序保留，取第一个匹配的行。
- 守护：`perf_tests.rs` 的 `due_queue_preserves_blocking_reasons_accounts_and_the_batch_boundary`、`growing_attachment_and_write_queues_keep_indexed_lookups`、`bench_due_pending_ops`（`#[ignore]`）；`tests/unit/threadSelection.test.mjs` 的 "palette targets retain repeated IDs in selection order and use their first matching row"；`tests/browser/batch-trash.test.mjs`。
- 处置：【R】+【U】+【W】。

**H-099 macOS 正式版的通知模块正确链接**（v0.3.10 `d60f28b` #53）
- 保证：按发布配置构建的 macOS 应用（两种架构）能投递通知（`build.rs` 链接系统通知框架）。
- 守护：`ci.yml` 中 Apple 芯片 Mac 和 Intel 的发布配置构建，加上 `verify-macos-installer.sh`。
- 处置：【P】。原生版的通知如果换成 objc2 或 `UNUserNotificationCenter` 绑定，要在发布配置下实际投递一次来验收。

**H-100 Windows 安装时选的语言成为首启语言**（v0.3.11 `28495dd`）
- 保证：安装器里选了简体中文，欢迎页和界面就是简体中文，不跟随系统语言。已有的应用设置不被覆盖。卸载时清除注册的首启语言。macOS 在应用设置里切换语言后重启，仍是新语言。
- 守护：`reliability_tests.rs` 的 `installer_language_initializes_settings_once`；`install-windows-in-chinese.ps1` + `smoke-windows-installer.ps1`（"The uninstaller left its initial language registered"）+ `check-windows-window.mjs` 的 `check-first-run`；`verify-macos-installer.sh`（"The language selected in Settings was not saved"，以及 `check-macos-context-menu.swift --after-language-change`）。
- 处置：【R】+【P】+【W】（`check-first-run` 通过 CDP 读取欢迎页，需要改写）。

### v0.3.12 – v0.3.15

**H-101 Gmail SMTP 回退到 465**（v0.3.12 `905994b`；v0.3.13 `864e5ec`）
- 保证：连不上 587，或 587 在认证前中断 SMTP 回复时，自动验证加密端口 465，验证通过才保存。
- 守护：`mail/smtp.rs` 的 `incomplete_smtp_greeting_qualifies_for_implicit_tls_retry`、`distinguishes_tcp_refusal_from_smtp_rejection`；`tests/browser/mail-interactions.test.mjs`（465 相关断言）。
- 处置：【R】+【W】。

**H-102 MIME 标注错误的内联图片也能显示**（v0.3.12 `905994b`）
- 保证：发件方把内联位图的 MIME 类型标错时，只要字节能识别就生成预览。打开旧邮件时，能从已下载的附件恢复预览，不用重新下载。附带的 HTML 和没有名字的内联部分归在原邮件里。
- 守护：`mail/mime.rs` 的 `mislabeled_cid_images_generate_a_preview_only_for_recognized_bytes`；`reliability_tests.rs` 的 `previously_cached_mislabeled_cid_images_display_without_downloading`；`mail/gmail.rs` 的 `attached_html_and_nameless_inline_parts_stay_with_the_original_mail`。
- 处置：【R】。

**H-103 回复自动带签名，重新打开草稿保留编辑**（v0.3.13 `864e5ec`）
- 保证：回复和回复全部自动带上发件账号的签名，而且只带一份。重新打开回复草稿时，保留编辑过的正文。
- 守护：`tests/browser/unread-reader.test.mjs`（宽度 1250 时检查 `reply` / `replyAll` 的签名出现一次，并检查 `reopenReply`）。
- 处置：【W】。逻辑在 `src/lib/reply.ts`，要移植成 Rust 并补单元测试。

**H-104 本机模型直连，不走系统代理**（v0.3.13 `864e5ec`）
- 保证：AI 助手和决策模型连接本机（回环）服务时不走系统代理，也不跟随重定向。设置页给出本机 HTTP 示例，并注明局域网和远程服务需要 HTTPS。
- 守护：没有专门的测试（`http::model` 新增时没有带测试）；`http.rs` 的 `the_direct_client_does_not_follow_a_redirect` 只覆盖直连客户端。
- 处置：【R】部分覆盖。原生版要补一个 Rust 测试：设置了 `HTTP_PROXY` 时，回环地址仍然直连。

**H-105 阅读页「更多」菜单不透出正文，子菜单文字对比度足够**（v0.3.14 `4d27658` #67）
- 保证：菜单和子菜单的底色不透明；「移到」子菜单展开时，文字在浅色和深色主题下都看得清。
- 守护：`tests/browser/community-feedback.test.mjs`（"Check both Radix states together…"）。
- 处置：【W】。透明叠加是 WebView 层级的问题，原生版换实现后仍要测：弹出菜单不透明，文字对比度至少 4.5:1。

**H-106 SMTP 认证只认加密会话中的 AUTH 235**（v0.3.15 `24cdb29` #69）
- 保证：判断认证成功只看加密会话里 AUTH 返回的 235。NOOP 被拒、QUIT 异常都不影响添加账号。证书校验和 Gmail 的回退条件保持不变。
- 守护：`mail/smtp.rs` 的 `smtp_auth_requires_explicit_success`（用回环 TCP 模拟各种 AUTH 回复）。
- 处置：【R】。

### v0.4.0

**H-107 开机自启与最小化启动**（v0.4.0 `3e96748`）
- 保证：可以设置开机自启，并在启动时最小化到后台。`--minimized` 或 `--hidden` 静默启动：冷启动时不显示窗口，进程留在托盘。重复用 `--minimized` 启动会交给已运行的实例，且不弹出窗口；普通启动会唤出这个后台实例。Windows 的 Run 注册表项是 `"<exe>" --minimized`，关闭自启时删除。
- 守护：`autostart.rs` 的 `cli_flag_detection_ignores_argv0_and_recognizes_minimized_flags`、`platform_autostart_formatters_quote_paths_and_include_minimized_flag`、`file_writer_creates_and_cleans_up_autostart_entries`；`smoke-windows-installer.ps1`（检查 Run 注册表项、"Cold --minimized launch opened a visible main window"、"A duplicate --minimized launch unhid the background window"、"Normal launch did not reveal the --minimized background instance"）；`verify-macos-installer.sh`（"Verified cold --minimized launch on macOS stayed hidden"）；`smoke-linux-installers.sh`。
- 处置：【R壳】+【P】。Windows 脚本是通过 WebView 的 CDP 来开关 `launchAtLogin` 的，要改为原生测试通道。

**H-108 邮件正文高度自适应**（v0.2.1 每帧只测量一次；v0.4.0 `3e96748` 修复加载后的缩放竞态；#89 `1bdc883` 保持不变）
- 保证：长邮件的高度随迟到的图片和文字增长，也会收缩，两种阅读视图都是这样。窗口隐藏时测量也不会停（退回到定时器）。正文加载完成和窗口缩放同时发生时，最终高度仍然正确。
- 守护：`tests/browser/reader-details.test.mjs` 的 "long mail expands and contracts with late images and text in both views"；`tests/unit/frameCoalescer.test.mjs` 的 "frameOrTimeout falls back to the timer when no frame comes (a hidden window)"、"measurements in a hidden window still happen, one per fallback tick"。
- 处置：【W】+【U】。这是 iframe 特有的问题。如果原生版用嵌入式 WebView 显示正文，这个问题原样存在，测试要迁过去；如果用原生布局，要改测「内容变化后外层滚动区域的高度跟着变」。

**H-109 大邮箱下的同步、列表和安全检测性能**（v0.4.0 `3e96748`；#88 `7795b53`）
- 保证：结果与改动前一致，列表查询的执行计划不退化。20 万封邮件规模的基准有记录。批量聚合写入与逐条写入结果一致。流式生成摘要与旧实现结果一致。
- 守护：`perf_tests.rs` 的 `lists_and_counts_keep_the_plans_they_were_measured_with`、`batched_inbox_aggregation_matches_individual_writes`、`bench_large_mailbox`、`bench_store_mail`（`#[ignore]`）；`mail/mime.rs` 的 `streaming_snippet_matches_legacy_across_edge_cases`；`tests/unit/perf.test.mjs`；`tests/browser/equivalence.test.mjs`。
- 处置：【R】。前端部分【U】/【W】：原生版要给 GPUI 虚拟列表补帧时间基准。

**H-110 后台时降低内存；Outlook 大附件流式落盘**（v0.4.0 `3e96748`）
- 保证：窗口退到后台后，回收历史邮件缓存和数据库的空闲内存，正在打开的会话的正文保留。Outlook 大附件流式写入磁盘，出错时清理残留文件，遇到 404 有回退。
- 守护：`tests/unit/bodyCache.test.mjs` 的 "trim keeps open thread messages and frees inactive entries accurately"、"trim handles empty keep set without underflowing bytes"；`mail/graph.rs` 的 `streaming_download_writes_chunks_cleans_up_errors_and_falls_back_on_404`；`mail/files.rs` 的 `streaming_new_file_handles_collisions_and_cleans_up_on_drop`。
- 处置：【U】+【R】。原生版的正文缓存要移植 LRU 和修剪逻辑（`src/lib/bodyCache.ts`、`lru.ts`），并补 Rust 测试。

### v0.4.1 – v0.4.2

**H-111 回复时引用原文默认折叠**（v0.4.1 `490b2ee` #73）
- 保证：回复、回复全部和 AI 回复的底部都有默认折叠的引用（`···`），可以展开预览、一键移除，或移入正文逐段编辑。引用里的远程追踪图片被拦截。引用不会触发「遗漏附件」误报，不干扰 AI 润色。保存草稿再打开，引用照原样还原。
- 守护：`tests/unit/replyQuote.test.mjs`；`tests/browser/mail-interactions.test.mjs` 的 "reply quote collapses by default, strips remote images, avoids false attachment warnings, and round-trips saved drafts"。
- 处置：【U】+【W】。富文本编辑器从 TipTap 换掉之后，引用块是风险最高的一块。

**H-112 SQLite 空间回收**（v0.4.2 `b0ba648` #74）
- 保证：增量回收会释放全部空闲页，不再只释放一页；同时整理 FTS 索引并截断 WAL。没有新增旧正文时也能单独回收。旧库会自动升级为增量 auto_vacuum。Windows 上先在所有连接上解除内存映射，再截断文件。删除账号时连同翻译一起回收空间。
- 守护：`reliability_tests.rs` 的 `incremental_vacuum_drains_all_freelist_pages_and_shrinks_db_without_new_older_bodies`、`legacy_autovacuum_none_database_upgrades_to_incremental_and_reclaims_fts_pages`、`delete_account_removes_translations_and_reclaims_pages`。
- 处置：【R】。

**H-113 内联图片改存磁盘缓存**（v0.4.2 `b0ba648`；#88 加固）
- 保证：不再往 SQLite 写 Base64 预览图。已有的内联图片迁移为按内容去重的本地文件。清理附件缓存时一并清掉孤立文件。清理后再打开邮件，按需从服务器重新拉取 `cid:` 图片。迁移时保留替换项，能处理损坏的 blob 和格式错误的分段。Outlook 的内联预览在刷新标记后保留，并随附件一起做版本控制。
- 守护：`reliability_tests.rs` 的 `inline_images_store_no_sqlite_base64_deduplicate_blobs_migrate_legacy_rows_and_refetch_cid_after_clear`、`preview_migration_preserves_replacements_corrupt_blobs_and_malformed_parts`、`outlook_inline_preview_survives_a_flag_refresh_but_is_versioned_with_the_attachment`。
- 处置：【R】。

### v0.4.3

**H-114 窗口隐藏一段时间后释放界面**（v0.4.3 `c42e402` #76）
- 保证：主窗口不可见约 2 分钟后，释放窗口和页面，只留后台进程。后台进程照常同步、通知、更新托盘、处理稍后提醒和延迟发送。`WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS` 只接受正整数秒。以 `--minimized` 启动时不建窗口，第一次要窗口时才建。正在建的窗口，最终可见性满足所有请求方中最高的要求。
- 守护：`main_window.rs` 的 `the_wait_before_release_can_only_be_set_to_whole_positive_seconds`、`a_window_being_built_ends_up_as_visible_as_anyone_asked`；`verify-macos-installer.sh`（借助 `macos-app-window.js` 计窗口数："The hidden Waft window was not released within 60 seconds"）；`smoke-windows-installer.ps1`（"$left WebView2 process(es) stayed after the window was released."）；`smoke-linux-installers.sh`（"page process(es) stayed after the window was released"）。
- 处置：【R壳】+【P】。原生版没有单独的 WebView 进程，所谓「释放」变成：关闭 GPUI 窗口、丢弃视图树和渲染缓存，进程常驻内存回落到基线。检查「WebView 进程数为 0」的断言要换成「窗口数为 0，且常驻内存低于阈值」。

**H-115 重建窗口时回到原来的位置和视图**（v0.4.3 `c42e402`）
- 保证：窗口按原来的位置和大小重建，并恢复所在文件夹、筛选、打开的邮件、列表和正文的滚动位置。滚动位置只恢复一次；先打开了别的邮件，就放弃旧的位置记录。页面不存在期间完成的发送结果和同步状态，交给下一个页面显示；期间请求的新邮件窗口只打开一次。
- 守护：`tests/unit/releasedView.test.mjs` 的 "a handed-over view survives the trip through the backend unchanged"、"the list and the reader each get their place back once"、"opening another letter first drops the remembered place in the old one"；`tests/browser/released-view.test.mjs` 的 "a page released in the background comes back where it was"；`main_window.rs` 的 `send_results_wait_for_a_page_that_is_listening`、`a_new_message_asked_for_with_no_page_waits_for_the_next_one_and_is_started_once`；`check-released-window.mjs` + `smoke-windows-installer.ps1`（"The rebuilt window is at $rebuiltFrame; it was released at $frame."、"The rebuilt window did not return to conversation …"）。
- 处置：【U】+【W】+【R壳】+【P】。原生版视图状态就在 Rust 里，"经后端 JSON 往返"这一步可以去掉；但窗口几何、选中项和滚动位置的恢复仍要测。

**H-116 有内容会丢时不释放界面**（v0.4.3 `c42e402`）
- 保证：以下情况不释放：写信窗口开着、有对话框或菜单打开、输入框里有没提交的文字、多选了邮件、新手引导进行中、登录还没完成、有更新等待安装。只读字段和宽邮件下的滑块不算「输入」。
- 守护：`tests/unit/releasedView.test.mjs` 的 "only a page at rest may be released"；`tests/browser/released-view.test.mjs`（对话框打开时、输入框有文字时）。
- 处置：【U】+【W】。逻辑在 `src/lib/pageAtRest.ts`，要移植成 Rust 并补单元测试。

**H-117 界面释放期间暂停更新检查；不可见时清理深色缓存**（v0.4.3 `c42e402`）
- 保证：界面释放后暂停检查更新，打开窗口后恢复。窗口不可见时，清掉深色模式的显示缓存。
- 守护：【无】。
- 处置：原生版要补 Rust 测试。

### v0.4.4

**H-118 托盘只有一个图标，未读时右下角显示红点**（v0.4.4 `786dc4b` #78，修复 #77；v0.4.0 的独立信封图标同时移除）
- 保证：Windows 和 Linux 的托盘里只有一个 Waft 图标。收件箱有未读时，图标右下角显示红点，红点与图案之间留有切口，读完后红点消失。红点在每个托盘尺寸下边缘都清晰，16px 图标上红点的边缘落在像素之间，圆角图标的透明角保留。Windows 鼠标悬停时提示有未读邮件。托盘菜单和提示有六种语言。
- 守护：`tray.rs` 的 `unread_mark_is_a_crisp_dot_in_the_bottom_right_corner_at_every_tray_size`、`unread_mark_edges_fall_between_pixels_of_the_sixteen_pixel_icon`、`unread_mark_keeps_the_transparent_corners_of_a_rounded_icon`、`tray_menu_and_unread_tooltip_cover_every_interface_language`；`reliability_tests.rs` 的 `tray_unread_uses_only_real_inbox_threads`。「托盘里只有一个图标」**没有自动化检查**，`docs/testing.md` 只列为手工验收。
- 处置：【R壳】（红点合成是纯像素运算，改成 `image` crate 的 RGBA 缓冲后可以原样保留）。原生版要新增平台测试：Windows 用 `Shell_NotifyIconGetRect` 或 UIA 枚举通知区域，确认只有一个 Waft 图标；Linux 检查 StatusNotifierItem 只注册了一个。

### v0.4.5

**H-119 单独舍弃草稿**（v0.4.5 `230528f`、`dd1792c`、`a3b427b` #79）
- 保证：在会话里、写信窗口里、草稿箱的每个删除入口都能单独舍弃草稿。本地草稿可以撤销；保存在服务器上的草稿只把它自己移进服务器的废纸篓。被回复的原邮件不动。进了废纸篓的草稿不再出现在仍然有效的会话里，也不再把会话标为草稿。只有草稿的会话进废纸篓后能恢复。在草稿箱里删除时，只有含草稿的会话才执行舍弃；没有草稿、但在草稿箱视图里打开着的邮件照常删除；撤销永远不会变成舍弃。窄阅读栏中，两个草稿操作换行到发件人下方。草稿不显示回复和转发按钮。
- 守护：`reliability_tests.rs` 的 `discarding_a_reply_draft_leaves_the_mail_it_answers`、`a_conversation_of_only_drafts_goes_to_the_trash_and_comes_back`、`a_draft_kept_on_the_server_moves_to_its_trash_alone`；`tests/unit/draftDiscard.test.mjs` 的 "deleting in Drafts discards drafts only when every conversation holds one"、"outside Drafts a conversation with a draft is deleted whole"；`tests/browser/drafts-trash.test.mjs` 的 "a draft goes on its own and trashed mail returns to where it was"。
- 处置：【R】+【U】+【W】。

**H-120 舍弃草稿的通知停留更久**（v0.4.5 `2a960a7`）
- 保证：舍弃草稿的通知（带「撤销」）停留 8 秒，是其他通知的两倍。通知消失后，本地草稿就彻底删除了。
- 守护：`tests/browser/drafts-trash.test.mjs` 会点击「撤销」，但**没有断言停留时长**。
- 处置：【W】。原生版要补 GPUI 测试，用可控时钟检查：7.9 秒时通知还在，8.1 秒时已消失。

**H-121 从废纸篓恢复到原来的位置**（v0.4.5 `230528f`、`dd1792c`）
- 保证：删除时按账号和 Message-ID 记下原位置（移动会改变邮件的身份）。恢复时：IMAP 移回原文件夹；Gmail 去掉 TRASH，只有原来在收件箱时才加回 INBOX；Outlook 移回原文件夹。原位置未知时回到收件箱。删除后撤销，也回到原位置。同时存在两个文件夹的邮件（例如写给自己的信）回到两处，收件箱优先。IMAP 按 Message-ID 只移动请求数量的副本，取最近进废纸篓的那些，更早删除的副本留在废纸篓。收件箱名称不论怎么写都能识别。恢复通知不提供撤销。
- 守护：`reliability_tests.rs` 的 `restoring_puts_mail_back_where_it_was_before_the_trash`、`imap_restore_finds_mail_the_server_moved_before_it_was_read_again`、`a_message_kept_in_two_folders_goes_back_to_both`、`imap_restore_leaves_an_older_copy_in_the_trash`、`imap_restore_after_a_sync_moves_the_trashed_copy_to_its_old_folder`、`each_kind_of_mailbox_is_told_where_restored_mail_goes`；`tests/browser/drafts-trash.test.mjs`；`tests/browser/batch-trash.test.mjs`。
- 处置：【R】+【W】。

**H-122 更新前先看到错过的全部更新说明**（v0.4.5 `230528f`）
- 保证：版本说明按「新增 / 改进 / 修复」分组，以 `history` 写入 `latest.json`。点更新入口先打开说明，列出当前版本之后每个版本的内容，新版在前，看完从对话框里安装。「稍后」会在侧栏留一个小入口。`notes` 字段保持为纯列表，供不读 `history` 的旧版本使用。说明跟随界面语言，缺某种语言时用另一种。
- 守护：`tests/unit/updateNotes.test.mjs`（10 个，例如 "an update across several versions lists every missed version by kind, newest first"、"a manifest without usable history falls back to the plain notes"）；`tests/browser/update-notes.test.mjs` 的 "the update lists every missed version before it restarts"；`.github/scripts/release_notes.py --check-all docs/releases`（CI）；`prepare-desktop-release.py`。
- 处置：【U】+【W】+【P】（发布脚本可直接复用）。

**H-123 旧式加密套件的服务器改用平台 TLS 重连**（v0.4.5 `26a33e0`、`e80f8f6` #75）
- 保证：rustls 报告没有共同的加密套件或协议版本时（例如新浪只提供 TLS 1.2 的 DHE-RSA），改用 native-tls（SChannel / Security.framework / OpenSSL）重新握手一次。证书错误一律不回退。Linux 构建依赖 `libssl-dev`，DEB 依赖 `libssl3`。
- 守护：`mail/tls/tests.rs` 的 `cipher_mismatch_retries_with_platform_tls`；`platform_tls_reaches_a_server_rustls_shares_no_suite_with`（`#[ignore]`，需要联网）；`smoke-linux-installers.sh`（检查 DEB 能装上）。
- 处置：【R】+【P】。

### v0.4.6

**H-124 macOS 应用内更新后，Dock 里只有一个 Waft**（v0.4.6 `33886e6` #82，修复 #80）
- 保证：不再用 `open -n`，改由一个助手进程等当前副本退出，再用普通方式打开新安装的应用，并置于前台。如果当前副本 10 秒后还没退出，仍以新副本启动，保证更新后 Waft 不会是关着的。打开后检查应用确实在运行，没起来就再打开，最多 5 次，最后以新副本启动。重启动作由被替换的旧版本执行。
- 守护：`desktop_update.rs` 的 `the_installed_app_is_found_from_the_running_executable`、`the_installed_app_is_opened_only_after_the_running_copy_has_quit`、`the_app_is_opened_again_when_the_first_time_started_nothing`、`an_app_that_never_comes_up_is_finally_started_as_a_new_copy`、`a_copy_that_will_not_quit_still_gets_the_installed_app_started`。
- 处置：【R壳】（助手逻辑本身不依赖 Tauri，可以搬进壳层的 updater 模块）。**迁移要点**：从 Tauri 版升到第一个原生版时，执行重启的是旧的 Tauri 版本，所以新 bundle 的路径和 bundle id 必须不变。

### v0.4.7

**H-125 刘海处弹出登录验证码（macOS）**（v0.4.7 `51f962f` #86）
- 保证：同步中发现新的登录验证码或可信的登录链接时，从屏幕顶部的刘海弹出小面板。验证码分组显示，复制时按原样。只有服务商核实过、或者发件人自己签名的链接才能直接打开；没有标注、不安全、指向别处、不带令牌的链接都不提供；同一封里有两个不同的登录链接时视为不确定；安全通知和重置密码邮件不算登录链接。只显示最新、仍然有效的验证码。设置里可以关闭。新验证码交给刘海面板显示，登录链接另外再发一条通知。
- 守护：`sign_in.rs` 全部 9 个，例如 `only_a_provider_or_the_senders_own_signature_opens_a_link`、`the_newest_fresh_code_is_shown_and_older_or_stale_ones_are_left`、`security_notices_and_password_resets_are_not_sign_in_links`；`sign_in_notch.rs` 的 `a_code_is_shown_in_groups_and_copied_as_typed`、`a_link_shows_the_site_it_opens`；`reliability_tests.rs` 的 `a_new_sign_in_code_is_left_to_the_notch_and_a_sign_in_link_is_also_announced`；`mail/authentication_tests.rs`（DKIM / ARC 校验，例如 `signed_results_require_the_right_provider_author_and_unchanged_original`）。面板本身的显示【无】。
- 处置：【R】+【R壳】。原生版要用 GPUI 的 PopUp 窗口或 NSPanel 实现，并新增 macOS 测试：面板出现在刘海附近，「复制」写入剪贴板，关闭设置后不再弹出。

**H-126 AI 输出边写边显示，可以停止**（v0.4.7 `51f962f`）
- 保证：AI 回复、润色、问 AI 都逐字显示，随时可停，停止时保留已经写出的部分。不支持流式的服务也能显示答案。流中途出错会给出说明。停止只作用于指定的那一次请求，之后即被清理。分片跨读取边界的事件能正确拼回。
- 守护：`ai/stream.rs` 的 5 个测试（`events_split_across_reads_are_put_back_together`、`a_stop_reaches_only_the_request_it_names_and_is_forgotten_after` 等）；`ai/live_tests.rs` 的 `a_reply_is_shown_as_it_is_written_and_kept_whole`、`stop_ends_an_answer_still_being_written`、`a_service_that_does_not_stream_still_shows_its_answer`、`an_error_in_the_middle_of_an_answer_is_reported`；`tests/browser/mail-text-actions.test.mjs` 的子测试 "an AI reply shows as it is written, can be stopped, and opens whole"；`tests/browser/mail-interactions.test.mjs` 的 "AI polish is set up in the drawer, shows its writing, stops, and keeps links and bold"；已安装应用的 `desktop-ai-fixture.mjs` + `desktop-ai-service.mjs` + `check-windows-ai.mjs`。
- 处置：【R】+【W】+【P】。流式数据现在靠 Tauri 事件推给前端；原生版改用 channel 直接驱动 GPUI 实体。

**H-127 就地设置 AI，出错时说人话**（v0.4.7 `51f962f`）
- 保证：还没配置 AI 时，在点开 AI 功能的地方就能设置。出错时用平常的话说明原因，并给出下一步按钮（例如更新密钥、重试），缺少模型时点名是哪个模型。服务被拒的 JSON 格式会去掉格式要求再问一次。预设里有 Claude 和 Gemini。DeepSeek 的旧模型只在 DeepSeek 上自动换成当前模型。每个服务只收到它支持的参数。AI 设置页一个功能占一行。
- 守护：`ai/failure.rs` 的 `provider_errors_become_what_the_reader_can_do`、`the_message_names_the_missing_model_and_keeps_the_providers_words_as_detail`、`an_error_inside_a_stream_is_never_left_unexplained`；`ai/live_tests.rs` 的 `refusals_are_explained_and_a_refused_json_format_is_asked_again_without_it`、`an_unreachable_service_and_missing_setup_say_what_to_check`、`retired_deepseek_models_move_to_the_current_one_only_on_deepseek`、`settings_saved_with_a_retired_deepseek_model_open_on_the_current_one`、`each_service_gets_the_options_it_takes`；`tests/browser/community-feedback.test.mjs`（AI 设置一行一个功能，焦点顺序）。
- 处置：【R】+【W】。

**H-128 润色后保留格式、链接和图片**（v0.4.7 `51f962f`）
- 保证：润色结果保留原来的格式、链接和图片；无法保留时退回纯文本。
- 守护：`ai/live_tests.rs` 的 `a_polished_draft_keeps_its_links_and_falls_back_to_text`；同 H-126 的 AI polish 浏览器用例。
- 处置：【R】+【W】。

**H-129 AI 回复所有人；写信窗口里换一版、更短或更长**（v0.4.7 `51f962f`）
- 保证：多人会话中，AI 回复照顾到所有人，写信窗口带上全部收件人和抄送。写回复前先去掉引用的往来历史，支持中英文回复头和 Outlook 头块，转发邮件保留。可以让 AI 换一版、写短或写长，之前的版本能来回切换，停止时草稿保持不变。
- 守护：`ai.rs` 的 `the_reply_prompt_leaves_quoted_history_out`、`the_reply_prompt_names_everyone_and_the_version_to_redo`、`resolves_standard_incoming_mail`、`resolves_multiturn_when_last_message_was_sent_by_me`、`resolves_privacy_relay_mail_ignoring_draft`；`ai/quotes.rs` 全部 9 个；`tests/browser/ai-sorting-todos.test.mjs` 的子测试 "an AI reply can answer everyone in the conversation"；`tests/browser/mail-interactions.test.mjs` 的 "an AI reply is written again in the compose window and earlier versions stay at hand"。
- 处置：【R】+【W】。

**H-130 分拣状态可见，可以手动更正**（v0.4.7 `51f962f`）
- 保证：自动分拣暂停时，设置里说明原因并可重试。列表标出「待回复」，可以右键手动标记。会话的分类可以在阅读栏或右键菜单里修改。基于旧内容做出的判断不保存。
- 守护：`decision_tests.rs` 的 `a_stopped_pass_is_explained_in_words_the_user_can_act_on`、`the_list_shows_what_was_decided_and_the_user_can_correct_it`、`a_decision_made_for_older_content_is_not_stored`；`tests/browser/mail-interactions.test.mjs` 的 "a stopped sorting pass is explained in settings and can be retried"；`tests/browser/ai-sorting-todos.test.mjs` 的子测试 "the list marks mail waiting for an answer, and the mark can be set by hand"、"a conversation's category is changed from the reader"。
- 处置：【R】+【W】。

**H-131 待办可编辑，可写自己的提取规则**（v0.4.7 `51f962f`）
- 保证：待办可以重新提取、改名、手动添加，按邮箱分开保存。用户的规则排在内置规则之后，不会替换输出格式。同一封邮件再提取一次不会重复添加。
- 守护：`todos.rs` 的 `the_users_rules_follow_the_built_in_ones_and_never_replace_the_format`；`reliability_tests.rs` 的 `todos_can_be_written_by_hand_renamed_and_kept_per_mailbox`；`tests/browser/ai-sorting-todos.test.mjs` 的 "to-dos can be added and renamed in place"；`desktop-ai-fixture.mjs`。
- 处置：【R】+【W】+【P】。

**H-132 长邮件分批并行翻译**（v0.4.7 `51f962f`）
- 保证：用 AI 翻译长邮件时分几批同时翻译，结果按原顺序拼接。
- 守护：【无】。
- 处置：原生版要补 Rust 测试：并发翻译后，段落顺序与原文一致。

**H-133 固定域名的邮箱只填 @ 前的部分**（v0.4.7 `51f962f`，#84）
- 保证：QQ、网易 163/126、iCloud、Gmail、Yahoo 只需填写 @ 前面的部分，后缀固定，可以在下拉菜单里换成同一服务商的其他后缀。粘贴完整地址时会自动拆开；离开输入框后，属于该服务商域名的地址也会拆开。其他域名照原样保留。
- 守护：`tests/unit/providerDomains.test.mjs`；`tests/browser/mail-interactions.test.mjs`（address entry 用例）；已安装应用的 `desktop-ai-fixture.mjs`（"#84: a QQ mailbox takes only the name"）。
- 处置：【U】+【W】+【P】。

**H-134 macOS 菜单栏（轻量）模式**（v0.4.7 `51f962f`，#83）
- 保证：可选在菜单栏显示 Waft 图标和未读数，未读数只统计未读邮件，宽度保持紧凑。此模式下关闭窗口后程序坞不留图标。菜单栏图标被挤得看不见时，保留 Dock 图标，弹一次气泡说明 Waft 去了哪里（气泡一生只出现一次），设置里也写明。气泡大小按实际测得的文字计算，换行也不溢出。菜单有六种语言。
- 守护：`menu_bar.rs` 的 `the_count_beside_the_glyph_shows_unread_mail_only_and_stays_narrow`、`the_menu_reads_in_every_interface_language`；`reliability_tests.rs` 的 `the_menu_bar_bubble_is_shown_once_ever`。气泡显示和 Dock 图标切换【无】。
- 处置：【R壳】+【R】。原生版要新增 macOS 测试：切换 `NSApplication.activationPolicy` 后 Dock 图标确实出现或消失，`NSStatusItem` 不可见时走回退路径。

**H-135 通过 WebDAV 连接家里的 NAS**（v0.4.7 `51f962f`，#85）
- 保证：局域网或本机设备使用自签证书时，第一次连接显示证书名称、有效期和指纹，并且在用户确认前不向 NAS 发送任何数据。信任后只接受这一张证书；证书变了就暂停同步并说明原因。互联网地址仍要求有效证书。信任的证书随连接配置保存，旧的连接配置仍能读取。macOS 15 及以上只在用户从 WebDAV 设置里连接或同步局域网设备时才请求「本地网络」权限，后台同步从不请求；请求期间设置页会说明，批准后继续；被拒时说明原因，并打开「隐私与安全性」。
- 守护：`account_sync/tests.rs` 的 `webdav_on_a_home_device_with_a_self_made_certificate_needs_trust_once`、`webdav_stops_when_the_trusted_device_changes_its_certificate`、`a_trusted_certificate_is_kept_with_the_connection_and_old_connections_still_load`；`account_sync/trust.rs` 的 `describes_a_self_made_nas_certificate`、`reads_both_time_formats`；`local_network.rs` 的 `home_network_addresses_count_as_local`、`literal_hosts_need_no_lookup`、`waits_for_the_person_and_continues_once_allowed`、`a_refusal_or_an_unrelated_failure_ends_the_wait`；`tests/browser/account-sync.test.mjs`；已安装应用的 `desktop-webdav-nas.mjs` + `desktop-account-sync-fixture.mjs`（Windows 和 Linux）。
- 处置：【R】+【W】+【P】。`local_network.rs` 有少量 Tauri 引用，需要先解耦。`Info.plist` 里的 `NSLocalNetworkUsageDescription` 必须保留。

**H-136 服务器、用户名等字段不自动大写、不自动纠错**（v0.4.7 `51f962f`）
- 保证：服务器地址、用户名、模型名称和显示中的密码，macOS 不会自动大写首字母，也不会自动纠错（例如 nas 被改成 Nas，导致登录失败）。
- 守护：`tests/browser/account-sync.test.mjs`（"macOS capitalizes and corrects as you type unless a field opts out"）。
- 处置：【W】。原生版的 GPUI 输入框要显式关闭 NSTextInputClient 的自动更正。需要一个 macOS 测试：输入 "nas" 后字段值仍是 "nas"。

**H-137 「服务器高级设置」折行后左对齐**（v0.4.7 `51f962f`）
- 保证：这一行文字折行后左对齐，不居中。
- 守护：【无】。
- 处置：原生版要补 GPUI 布局测试。

**H-138 启动过程中窗口被调整大小，布局也能跟上**（v0.4.7 `51f962f`）
- 保证：Linux 窗口管理器在页面启动期间调整窗口大小时，界面不会停在窄窗的单栏布局。
- 守护：`check-linux-window.mjs`（等待布局满足 `view.list === (width === 1280)`）。
- 处置：【W】/【P】。原生版布局直接由窗口尺寸驱动，这类问题应该不存在，但仍要在 Linux 上验证：启动后立刻改窗口尺寸，界面出现双栏。

### v0.4.8（#88、#89、#90、#92）

**H-139 修改已读状态前核对确切的邮件；搜索保持垃圾邮件范围**（`7795b53` #88）
- 保证：过时的搜索结果不能把另一半会话标为已读。搜索结果保持垃圾邮件文件夹的范围，并拒绝过时的读取。
- 守护：`reliability_tests.rs` 的 `search_hits_keep_spam_scope_and_reject_stale_reads`；`tests/browser/released-view.test.mjs`（"A stale hit must not read the other half of a thread"）。
- 处置：【R】+【W】。

**H-140 区分「投递结果不明」和「被拒」，防止重复发信**（`7795b53` #88，延续 v0.3.6 的 cPanel 修复）
- 保证：SMTP 确认丢失时标为结果不明，与被拒、提前断开区分开，不会自动重发；已经接受的会话正常 QUIT。一次会话投递三个信封，私有头不写进 DATA。OAuth 发送保留「只有密送」的投递方式和「结果不明」状态。Graph 回复只在确认的地址与远端草稿一致后才发送。已发送暂存区只有在确认的副本逐字节一致后才释放。
- 守护：`reliability_tests.rs` 的 `smtp_distinguishes_lost_confirmation_from_a_rejection_or_early_disconnect`、`smtp_session_delivers_three_envelopes_and_private_headers_stay_out_of_data`、`oauth_send_requests_preserve_blind_only_delivery_and_unknown_outcomes`、`graph_reply_sends_only_after_confirmed_addresses_match_the_remote_draft`、`sent_staging_is_released_only_after_the_confirmed_copy_matches_byte_for_byte`、`cpanel_sent_copy_survives_lost_append_confirmation_without_duplicates`。
- 处置：【R】。这是数据安全的核心，原生版必须原样通过。

**H-141 删除账号失败时不丢数据**（`7795b53` #88）
- 保证：删除账号失败时原数据保留；已经提交的清理在重启后继续完成。
- 守护：`reliability_tests.rs` 的 `failed_account_removal_keeps_originals_and_committed_cleanup_resumes_after_restart`。
- 处置：【R】。

**H-142 附件迁移保护、并发限制、减少重复扫描**（`7795b53` #88）
- 保证：附件迁移能处理替换项、损坏的 blob 和格式错误的分段。同一附件并发打开时复用第一份副本。并发工作量有上限。大收件箱的写入批量聚合，结果与逐条写入一致。队列增长后查找仍走索引。
- 守护：`reliability_tests.rs` 的 `preview_migration_preserves_replacements_corrupt_blobs_and_malformed_parts`；`commands.rs` 的 `concurrent_attachment_opens_reuse_the_first_persisted_copy`；`perf_tests.rs` 的 `batched_inbox_aggregation_matches_individual_writes`、`growing_attachment_and_write_queues_keep_indexed_lookups`、`bench_attachment_paths`（`#[ignore]`）。
- 处置：【R】。

**H-143 降低 WebKit 阅读器的内存，自适应布局不变**（`1bdc883` #89）
- 保证：每封邮件在分离的文档里清洗，丢弃的 DOM 引用会释放。当前正文始终可用；后台迟到的读取（历史、预取）不会把已修剪的缓存重新填满。正文高度自适应（H-108）不受影响。
- 守护：`tests/browser/reader-details.test.mjs` 的 "background trim keeps the current body and drops late history and prefetch results"、"long mail expands and contracts with late images and text in both views"（两种浏览器引擎）；`tests/unit/bodyCache.test.mjs`。
- 处置：【W】+【U】。原生版没有 DOM，但「迟到的读取不能回填已修剪的缓存」这条要在 Rust 缓存层用代际计数或取消令牌实现并测试；正文用嵌入式 WebView 时，内存基准要重测。

**H-144 仅收信账号（不配置 SMTP）**（v0.4.8 `4477bfe` #90，Closes #87）
- 保证：用密码或授权码添加邮箱时可以勾选「仅收信，不配置 SMTP」。勾选后不显示 SMTP 设置，测试按钮变为「测试收信连接」，只验证 IMAP 或 POP3；保存的配置 `receiveOnly` 为真、SMTP 主机为空、端口为 0。重启后仍是仅收信；可以存草稿，但不会进入投递队列。设置 › 账号的服务器一行写成「仅收信 · 收件服务器」，更新密码表单标出「仅收信」。写信窗口里，仅收信的发件账号旁显示琥珀色「仅收信」，发件人列表里这类账号带「· 仅收信」且不能选，发送按钮禁用，按 ⌘/Ctrl+Enter 时提示「此账号仅收信，请选择其他发件账号」，不投递。发件人不再在找不到账号时退回第一个账号。账号同步跳过发件服务器，同步保险库的绑定不要求 SMTP。
- 守护：`reliability_tests.rs` 的 `receive_only_survives_reopen_and_allows_drafts_but_never_queues_mail`；`account_sync/tests.rs` 的 `receive_only_profiles_skip_only_the_outgoing_server`；`account_sync/vault/tests.rs` 的 `receive_only_vault_bindings_do_not_require_smtp`；`mail/tls/tests.rs`（IMAP、POP3 在 `receive_only` 下单独验证）；`tests/browser/mail-interactions.test.mjs`（仅收信账号写信时发送被禁、⌘/Ctrl+Enter 只提示；IMAP、POP3 两种仅收信账号的添加与提交的配置）。
- 处置：【R】+【W】。后端随 `waftmail-core` 直接运行。原生版的添加账号、设置 › 账号与更新密码表单由账号界面移植，写信窗口的发件人与发送限制见第 5 节同名一行。

**H-145 已发送的邮件「再次编辑」**（v0.4.8 `4477bfe` #90）
- 保证：阅读器里自己发出的邮件（`isSent`）在发件人旁显示「再次编辑」，与草稿的「继续编辑草稿」位置相同。点击后用同一账号新建一封草稿：收件人、抄送、密送、主题、正文（按回复引用的同一套清洗）和原附件都带过来，不带 In-Reply-To、References、会话和引用；原邮件不变。每点一次都是一份新草稿。准备原附件时提示「正在准备原附件…」。
- 守护：`tests/browser/unread-reader.test.mjs`（`data-edit-as-new` 只出现在已发送的邮件上，草稿字段逐项核对，再点一次得到新的草稿 id）；`tests/browser/mail-interactions.test.mjs`（从已发送的副本再次编辑后发出，收件人、附件和主题不变）。
- 处置：【W】。`is_sent` 由后端 `models.rs` 给出，随 core 迁入；按钮、字段组装和附件准备要在原生版重写并测试。

**H-146 文档粘贴或拖到正文即添加为附件**（v0.4.8 `4477bfe` #90）
- 保证：写信时把任何文件（不只是图片）粘贴或拖到正文，都添加为附件，一次可以添加多个；没有文件名时叫 `attachment`（图片仍叫 `image.<扩展名>`）。文件复制时剪贴板里附带的本地路径文字不插入正文；只有全是图片且带文字或 HTML 时才保留粘贴的富文本。附件区最多占窗口高度的 25%，超出时滚动，长文件名截断并在悬停时显示全名。
- 守护：`tests/browser/community-feedback.test.mjs`（粘贴和拖放各两个文档，正文不变，暂存的字节一致，520×420 截图）；`.github/scripts/check-windows-ai.mjs`（已安装的 Windows 版在 WebView2 里用 Ctrl+V 和拖放各添加文档，正文不变，两份附件内容都保存）。
- 处置：【W】。原生版编辑器不是 WebView，粘贴和拖放的入口要分别接到附件暂存，并在三个平台上各验一次系统剪贴板里的文件。

**H-147 复制验证码后刘海立即收起**（v0.4.8 `4477bfe` #90）
- 保证：在刘海面板里点「复制」后立即隐藏数字，收起为「已复制」，约 2.1 秒后隐藏；鼠标停在面板上也不会延长。
- 守护：`tests/macos/sign-in-notch.m`（编译 `notch.m`，鼠标停在面板上时复制，按时收起，剪贴板内容正确）。
- 处置：【P】。原生版直接编译桌面端的 `notch.m`，行为随合并进入；`tests/system_e2e.rs` 的收起时间区间要按 2.1 秒和收起动画调整，并加上鼠标停留的情形。

**H-148 决策模型设置初始化时不覆盖新选择和正在输入的内容**（v0.4.8 `069e1be` #92）
- 保证：刚打开「决策模型」设置时，迟到的配置读取不会覆盖用户刚选的服务，也不会覆盖还没提交的模型名称。
- 守护：`tests/browser/mail-interactions.test.mjs` 的子测试 "a late initial read preserves the selected decision service and pending edits"。
- 处置：【W】。原生版在显示设置页时同步读取配置，没有迟到的首次读取；仍需测试：选服务后保存的回答不覆盖期间输入的模型名，未提交的输入不被保存或清掉。

## 3. 历史条目统计

| 守护情况 | 条目数（约） | 说明 |
| --- | --- | --- |
| 只有【R】 | 46 | 迁入 `waftmail-core` 后直接运行 |
| 含【R壳】 | 16 | 托盘、主窗口释放、菜单栏、写信窗口、刘海、更新重启、自启、通知 |
| 含【U】 | 27 | `tests/unit` 的 19 个文件都要移植 |
| 含【W】 | 74 | 所有 `tests/browser` 用例和 CDP / WebDriver 安装包脚本 |
| 含【P】 | 31 | 安装包、托盘、通知、图标、Dock、刘海 |
| 【无】 | 13 | H-013（界面入口）、H-021（部分）、H-031（眼睛图标）、H-058、H-064、H-083、H-104、H-117、H-118（单图标计数）、H-120（时长）、H-125（面板）、H-132、H-137 |

一个条目可能同时有多种守护，所以各行之和大于 148。

## 4. 跨版本通用保证

**X-01 数据库升级不丢数据**
- 保证：原生版必须打开同一路径下的同一个 SQLite 文件，沿用同样的 schema 版本和迁移链。迁移失败或数据库损坏时，原数据保持可恢复。
- 守护：`reliability_tests.rs` 的 `damaged_database_and_failed_migration_leave_the_original_data_available_for_recovery`、`migrating_old_mail_rebuilds_references_and_search_without_losing_drafts`、`previous_imports_refresh_bodies_and_recount_message_and_thread_pixels`、`upgrading_mailboxes_restores_automatic_images_after_the_old_blocking_migration`、`imap_folders_epochs_and_failed_upsert_keep_independent_messages`，以及 H-051、H-062、H-073、H-077、H-087、H-112 里列出的各个升级测试；`decision_tests.rs` 的 `a_mailbox_from_the_previous_version_gains_the_triage_tables_and_keeps_its_mail`；`db/mod.rs` 的 `sqlite_wal_and_bilingual_fts5_search`。
- 处置：【R】。原生版还要新增一个测试：拿最后一个 Tauri 版本生成的数据库样本，用原生版打开后，邮件、草稿、附件索引、设置和 WebDAV 信任证书全部可用。

**X-02 凭据存储**
- 保证：钥匙串、Windows 凭据管理器、Secret Service 里的服务名和账户名保持不变，升级后不用重新登录。密钥缓存会更新和淘汰，释放时清零。Windows 上较长的 OAuth 数据会分段加密保存。
- 守护：`credentials.rs` 的 `account_secret_cache_updates_and_evicts_and_zeroizes`、`linux_account_store_round_trips_credentials`（`#[ignore]`，CI 在隔离的 D-Bus 会话中运行）；`credentials/windows_store.rs` 的 `windows_account_store_encrypts_and_replaces_long_credentials`、`windows_credential_manager_persists_keys_between_entries`。
- 处置：【R】。

**X-03 发信的字节正确性**
- 保证：转发时复制原邮件的字节，经过草稿队列和 MIME 组装后保持不变。暂存的附件不写进草稿，发送时才加载。Outlook 超大附件的邮件留在草稿。同一份邮件语料在 Gmail、Outlook、IMAP 三种后端的处理结果一致。
- 守护：`reliability_tests.rs` 的 `forward_copies_original_bytes_through_draft_queue_and_mime`、`staged_attachments_stay_out_of_the_draft_and_load_for_sending`、`outlook_oversize_attachment_stays_a_draft`、`same_mail_corpus_across_gmail_outlook_and_imap`、`recipient_encodings_and_download_collision`。
- 处置：【R】。

**X-04 各服务商的同步正确性**
- 保证：Gmail 的 history 游标和 Graph 的 delta 能从已提交的位置续传，游标过期后能恢复，不会重复下载。IMAP 移动遵守服务器能力，COPY 失败就停止。SPECIAL-USE 优先于文件夹名判断角色。会话游标在日期相同时仍保持顺序。往来记录归属收信的账号。
- 守护：`reliability_tests.rs` 的 `gmail_pages_retry_from_committed_history_and_delete`、`gmail_incremental_history_keeps_all_46_additions_and_recovers_an_expired_cursor`、`gmail_first_sync_resumes_without_downloading_stored_mail_again`、`graph_consumes_nextlink_attachments_tombstones_and_failure`、`graph_discovers_paged_and_nested_folders_and_resets_expired_delta`、`thread_cursor_preserves_order_and_filters_across_equal_dates`、`reading_overview_omits_body_and_versions_only_content_changes`、`correspondence_history_belongs_to_the_receiving_account`、`older_mail_keeps_unknown_reply_headers_until_synced_again`、`moves_only_the_selected_incoming_message_to_spam`；`mail/imap.rs` 的 `imap_move_obeys_capabilities_and_stops_if_copy_fails`、`special_use_wins_and_ambiguous_names_stay_custom`、`user_folders_with_system_words_keep_their_own_role`；`mail/gmail.rs` 的 `mixed_mail_preserves_display_order_and_decodes_declared_charset`。
- 处置：【R】。

**X-05 邮件内容的隐私与安全**
- 保证：普通的远程图片默认加载，用户保存过的屏蔽设置被尊重。能识别多家追踪像素，普通图片和追踪链接不算像素。点击链接的预览和确认针对实际可见的目标地址。普通邮件里的每个打开目标也都会检查。
- 守护：`reliability_tests.rs` 的 `normal_remote_images_are_enabled_by_default_and_saved_blocking_is_respected`、`individual_open_targets_are_checked_even_in_ordinary_mail`；`privacy.rs` 的 `ordinary_images_and_tracking_links_do_not_count_as_pixels`、`detects_multiple_tracker_vendors`；`security.rs` 的 `click_preview_and_confirmation_follow_the_visible_destination`、`newsletter_click_tracking_is_tolerated_but_signin_lures_are_not`、`routine_svg_keeps_an_attachment_warning_without_flagging_the_mail`。
- 处置：【R】。HTML 清洗本身原来在前端（`src/lib/emailSanitizer.ts` 加 DOMPurify），原生版要在 Rust 里重做清洗，并用 `tests/browser/corpus.ts` 的语料补测试，属于【W】→ 新的 Rust 测试。

**X-06 界面文字全部有翻译**
- 保证：界面上每段文字都有翻译条目。托盘菜单、菜单栏菜单和通知的文字覆盖六种语言。
- 守护：`tests/ui-localization.test.mjs`；`tray.rs` 的 `tray_menu_and_unread_tooltip_cover_every_interface_language`；`menu_bar.rs` 的 `the_menu_reads_in_every_interface_language`。
- 处置：【U】+【R壳】。

**X-07 发布与版本**
- 保证：标签、各处的版本号、必须通过的 CI、各平台产物、`latest.json`（`notes` 加 `history`）和签名一致。版本说明格式符合 `docs/releases/README.md` 的规定。
- 守护：`release.yml` 的 `preflight` 和 `main-ci`；`.github/scripts/release_notes.py --check-all`；`prepare-desktop-release.py`；`main-ci-state.sh`。
- 处置：【P】可以复用。版本号来源要从 `tauri.conf.json` 加 `package.json` 改为 Cargo workspace，`preflight` 里核对的文件列表跟着改。

**X-08 OAuth 授权**
- 保证：重新授权时保留已保存的 client 设置。只有终止性错误才要求重新授权。
- 守护：`mail/oauth.rs` 的 `oauth_reauthorization_preserves_the_saved_client`、`refresh_errors_only_request_reauthorization_for_terminal_credentials`。
- 处置：【R】。浏览器回调（深链接或回环端口）的实现要在壳层重写，需要补端到端测试。

## 5. 回归矩阵

平台标记：全 = macOS、Windows、Linux 都要验；mac / win / linux 分别指单一平台。「原生版需要的新测试」一列为空时写「沿用」，表示随 `waftmail-core` 迁移后直接运行。

| 行为 | 现有测试 | 原生版需要的新测试 | 平台 |
| --- | --- | --- | --- |
| 首启欢迎与引导只出现一次，期间按键不传给后面（H-001、H-031） | `tests/unit/firstRun.test.mjs` | 把 `firstRun` 状态机移植成 Rust 单元测试；GPUI 测试：覆盖层打开时，键盘事件到不了列表 | 全 |
| 六种界面语言，首次跟随系统，文字都有翻译（H-002、X-06） | `ui-localization.test.mjs`；`interface_language_defaults_for_legacy_settings_and_round_trips`；`first_run_leaves_the_interface_language_to_the_system_and_keeps_it_once_saved` | Rust 测试：扫描 GPUI 源码中未翻译的字面量，并核对各语言目录的占位符一致 | 全 |
| 安装器语言成为首启语言，卸载时清除（H-003、H-100） | `installer_language_initializes_settings_once`；`install-windows-in-chinese.ps1`；`smoke-windows-installer.ps1`；`check-windows-window.mjs check-first-run` | 把 `check-first-run` 改为通过测试控制通道或 UIA 读取欢迎页 | win、mac |
| 应用内更新，`latest.json` 保持兼容（H-004、H-122） | `updateNotes.test.mjs`；`update-notes.test.mjs`；`release_notes.py`；`prepare-desktop-release.py` | Rust 测试：解析 `history` 和 `notes`；端到端测试：从最后一个 Tauri 版本升级到原生版；验签失败时拒绝安装 | mac、win |
| 重启更新前保存草稿，并等待发送结束（H-005） | `restart_waits_for_mail_and_account_activity_and_allows_retry`；`draft_reopen_undo_and_crash_recovery_preserve_addresses_and_attachments` | 原生 updater 模块的门闩测试；GPUI 多窗口下，草稿在重启前写入磁盘 | mac、win |
| macOS 更新后 Dock 只有一个图标并回到前台（H-036、H-124） | `desktop_update.rs` 的 5 个测试 | 搬到原生壳层后照原样运行；在托管 Mac 上做一次真实更新，统计 Dock 中 Waft 的数量 | mac |
| 没有归档文件夹的 IMAP 也能归档（H-006） | `archiving_without_a_server_archive_folder_creates_one_and_keeps_using_it` 等 4 个 | 沿用 | 全 |
| 暂停的操作说明原因并提供「去处理」（H-007） | `due_queue_preserves_blocking_reasons_accounts_and_the_batch_boundary`；`sync-storage.test.mjs` | GPUI 测试：列表底栏的文字和按钮能打开「设置 → 账号」 | 全 |
| 应用和托盘图标尺寸与透明度（H-008、H-075） | `verify-macos-installer.sh`；`check-windows-icons.ps1` | 沿用，只改产物路径 | mac、win |
| 服务器探测与 TLS 证书名校验（H-009） | `providers/discovery.rs` 的 24 个测试 | 沿用 | 全 |
| 域名图标的生成与显示（H-010） | `providers/domain_icon.rs` 的 6 个测试 | GPUI 测试：有图标时显示图片，没有时显示首字母 | 全 |
| 每个草稿一个写信窗口，关窗即保存（H-011） | `finds_the_window_already_editing_a_draft`；`blank_draft_ids_never_match`；`draft_reopen_undo_and_crash_recovery_preserve_addresses_and_attachments` | GPUI 多窗口测试：同一草稿只开一个窗口；关闭窗口后草稿落盘 | 全 |
| 发送确认的触发条件与最终收件人（H-012） | `validate_final_recipients_including_cc_and_bcc_before_queueing`；`mail-interactions.test.mjs` | 把 `sendChecks` 和 `mailConfirmation` 移植成 Rust 单元测试；GPUI 测试：确认对话框列出发件账号和投递地址 | 全 |
| 凭据失效后就地更新（H-013、H-063、H-066、X-08） | `a_new_password_is_checked_against_the_account_before_any_server_is_contacted`、`imap_login_distinguishes_transient_refusals_from_rejected_credentials`、`refresh_errors_only_request_reauthorization_for_terminal_credentials` 等 | GPUI 测试：列表底栏的「更新密码 / 重新授权」入口；OAuth 回调的端到端测试 | 全 |
| 示例邮件不与真实邮件共存（H-014） | `adding_a_real_account_removes_every_trace_of_the_samples_and_nothing_else` 等 4 个 | 沿用 | 全 |
| 多选、全部已读可撤销、移动与拖放（H-016、H-017、H-098） | `marking_a_folder_read_covers_unloaded_mail_and_undo_restores_only_what_was_unread`；`threadSelection.test.mjs`；`batch-trash.test.mjs` | 把 `threadSelection` 移植成 Rust；GPUI 测试：Shift/⌘ 选择、右键作用于选区、拖到侧栏、撤销；选中 5000 个会话时的帧时间基准 | 全 |
| 附件打开、保存与并发打开（H-018、H-142） | `concurrent_attachment_opens_reuse_the_first_persisted_copy`；`recipient_encodings_and_download_collision`；`streaming_new_file_handles_collisions_and_cleans_up_on_drop` | 把 `commands.rs` 的测试搬进 core；三个平台各测一次「在访达 / 资源管理器中显示」 | 全 |
| 一键退订的安全边界（H-019） | `unsubscribe.rs` 的 5 个；`unsubscribe_uses_one_click_only_for_stored_ordinary_list_mail` | 沿用 | 全 |
| 发件域核验与 AI 复核脱敏（H-020、H-030） | `security.rs` 的 DNS 相关测试；`security_review_accepts_notes_and_masks_sensitive_excerpt`；`risk_belongs_to_each_message_before_reading_and_survives_refresh` | GPUI 测试：每个服务的隐私确认只问一次 | 全 |
| 命令面板与跨账号搜索（H-021、H-139） | `released-view.test.mjs`（部分覆盖）；`search_hits_keep_spam_scope_and_reject_stale_reads` | GPUI 测试：⌘K 输入、选择、跨账号搜索；过时的结果不改已读状态 | 全 |
| 稍后处理与自定义时间（H-022） | `mail-interactions.test.mjs` | 把 `snooze.ts` 移植成 Rust，覆盖跨日和时区；GPUI 测试 L 键菜单；界面释放状态下稍后提醒按时触发 | 全 |
| IMAP IDLE 与同步调度（H-025） | `mail/watch.rs` 的 5 个；`mail/sync.rs` 的 3 个 | 沿用（同步循环先从 `tauri::async_runtime` 解耦） | 全 |
| HTTP 连接池；本机模型不走代理（H-026、H-104） | `http.rs` 的 3 个 | Rust 测试：设置了 `HTTP_PROXY` 时，回环模型地址仍然直连 | 全 |
| Outlook 同步顺序与附件并行（H-027） | `outlook_reads_the_inbox_first_and_keeps_each_folder_where_it_was_listed`、`outlook_looks_up_a_page_side_by_side_and_stores_it_in_page_order` | 沿用 | 全 |
| 侧栏计数、垃圾邮件索引与查询计划（H-028、H-109） | `perf_tests.rs`；`folder_counts_match_independent_per_folder_queries` | 沿用；GPUI 虚拟列表滚动的帧时间基准 | 全 |
| 正文清洗与深色化：结果一致、带缓存（H-029、H-052、X-05） | `sanitizeCache.test.mjs`、`lru.test.mjs`、`jsonEqual.test.mjs`；`equivalence.test.mjs` | Rust 清洗器和深色化器用 `tests/browser/corpus.ts` 语料做对照；缓存键测试；暗底文字对比度测试 | 全 |
| 打开邮件不等同步（H-032） | `opening_a_message_waits_neither_for_sync_nor_for_the_lists` | 沿用；GPUI 测试：同步进行中打开邮件，界面不阻塞 | 全 |
| 决策模型、分拣与手动更正（H-033、H-044、H-056、H-130） | `decision_tests.rs` 的 17 个；`triage.test.mjs`；`automatic_decisions_start_after_initial_sync_and_also_respect_the_enable_time`；`mail-interactions.test.mjs`、`ai-sorting-todos.test.mjs` | 把 `triage.ts` 移植成 Rust；GPUI 测试：待回复标记、右键改分类、设置里显示暂停原因 | 全 |
| 密钥页链接（H-034） | `keyPages.test.mjs` | 移植成 Rust 单元测试 | 全 |
| 每小时检查更新，界面释放时暂停（H-035、H-117） | 无 | 用可注入时钟测试调度：每小时一次，释放期间暂停，恢复后继续 | mac、win |
| Windows 标题栏与工作区同色，窗口不是 layered（H-037） | `smoke-windows-installer.ps1` 的像素取样；`check-windows-window.mjs` | 保留像素取样，期望颜色改为 GPUI 主题常量；去掉通过 CDP 取色的部分 | win |
| 窄窗下工具栏不重叠，快捷键对比度达标（H-038、H-041、H-076） | `check-windows-window.mjs`；`check-linux-window.mjs` | GPUI 布局测试：最窄宽度下各元素包围盒不相交，对比度至少 4.5，空收件箱提示位移不超过 0.5px，侧栏第一行布局正确 | 全 |
| 六种语言的验证码与反钓鱼（H-039、H-040） | `privacy.rs`、`security.rs` 的测试；`multilingual_otp_reappears_in_already_downloaded_mail_after_a_rules_upgrade`；`security-localization.test.mjs` | GPUI 测试：六种语言下安全卡片的文案都能渲染 | 全 |
| 收件人名单与按需翻译（H-042、H-043、H-055） | `reader-details.test.mjs`；`translate.rs` 的 3 个；`graph_inline_images_are_loaded_from_validated_attachment_metadata` | GPUI 阅读器测试：完整名单、按 T 翻译、跳过历史引用；切换邮件时取消排队中的预览 | 全 |
| 收件人输入框（H-045、H-046） | `mail-interactions.test.mjs` | 把 `recipientAddresses` 移植成 Rust；GPUI 测试：联想、批量粘贴、键盘删除、字段旁的错误提示 | 全 |
| POP3 与收发分别验证（H-047、H-048） | `mail/pop3/tests.rs` 的 14 个；`commands.rs` 的 2 个 | 把 `commands.rs` 的测试搬进 core | 全 |
| IMAP 首次同步进度与正文重试（H-049） | `a_missing_body_keeps_other_folders_usable_and_is_retried_without_duplicate_rows` 等 | GPUI 测试：进度条 | 全 |
| Gmail 副本合并、已发送排序、回复标记（H-050、H-051、H-087） | `gmail_imap_copies_share_a_display_row_without_losing_folder_uids`；`sent_rows_follow_the_last_outgoing_message_and_keep_the_conversation`；`confirmed_reply_marks_the_original_and_syncs_its_imap_flag` | GPUI 测试：窄阅读栏里显示回复标记（替代 `inspectReplyBadge`） | 全 |
| 附件在正文上方；无名转发可作为 `.eml` 打开（H-053） | `reader-details.test.mjs`；`unnamed_forwarded_attachments_are_recognized_and_keep_their_bytes`；`build_rfc822_eml_includes_headers_and_multipart` | GPUI 测试：收起的消息上显示附件条 | 全 |
| Linux 实色侧栏与 CJK 字体（H-054） | `check-linux-window.mjs` | 原生窗口截图取色；验证 DEB 依赖和字体回退 | linux |
| 往年邮件显示年份，时间格式一致（H-057） | `listTime.test.mjs` | 用 Rust（ICU4X 或 chrono）在六语 × 多时区表格上做对照测试 | 全 |
| 列表滚动条常显（H-058） | 无 | GPUI 测试：滚动条可见，拖动能滚到底 | 全 |
| 同步范围（H-059） | 4 个 `download_range` 测试 | 沿用 | 全 |
| 关窗到托盘与单实例（H-060） | `closing_quits_by_default_only_where_no_tray_icon_may_be_shown`；`smoke-windows-installer.ps1`；`smoke-linux-installers.sh` | 测试新的单实例实现（第二个进程把参数交给第一个后退出）；脚本改为统计原生窗口数 | win、linux、mac |
| Agent CLI（H-061） | `agent/tests.rs` 的 5 个；`verify-macos-installer.sh` | 沿用 | mac |
| 标签管理（H-062、H-073） | 8 个 Rust 测试；`label-management.test.mjs`；`desktop-label-fixture.mjs` | GPUI 测试：侧栏右键改名、删除、隐藏；已安装应用的标签流程改走测试控制通道 | 全 |
| 侧栏按钮在各语言下不换行（H-064、H-137） | 无 | GPUI 测试：六种语言下按钮高度等于单行高度；高级设置那一行左对齐 | 全 |
| 批量标记与离线队列（H-065、H-067、H-098） | `ninety_nine_gmail_reads_batch_across_labels_and_keep_later_unread_ordered` 等；`sync-storage.test.mjs` | GPUI 测试：剩余操作数实时更新 | 全 |
| 本地存储清理与 SQLite 回收（H-068、H-112、H-113） | `local_cleanup_rechecks_uid_and_preserves_drafts_and_pending_threads`；3 个 vacuum 测试；`inline_images_store_no_sqlite_base64_deduplicate_blobs_migrate_legacy_rows_and_refetch_cid_after_clear` | 沿用；Windows 上原生进程持有数据库连接时截断成功 | 全 |
| 新邮件通知：计数、检查点、静默导入（H-069、H-097） | `incoming_notification_counts_only_new_unread_inbox_mail`；`inbox_notification_checkpoint_survives_folder_errors_restarts_and_retries`；`graph_only_advances_notification_checkpoint_after_the_last_inbox_page` | 沿用 | 全 |
| 通知投递、权限与声音（H-091、H-096、H-099） | `new_mail_uses_the_macos_default_sound`；`permission_registration_has_no_banner_or_sound`；`notification-desktop.yml` + `observe-notification.py`；`community-feedback.test.mjs` | 把 `tests/native/notification_desktop.rs` 改写为不依赖 `AppHandle`；在发布配置下实际投递一次；GPUI 测试设置页的权限行 | mac、win |
| 默认立即发送，撤销倒计时与投递一致（H-070、H-082） | `new_settings_send_immediately_while_saved_undo_delays_are_retained`；`mail-text-actions.test.mjs` | GPUI 测试：撤销倒计时与投递时间一致，撤销后打开原草稿 | 全 |
| 联系人 CSV（H-071） | `contacts_csv_is_previewed_deduplicated_and_preserved_independently_of_mail`；`desktop-contacts-fixture.mjs` | 已安装应用的检查改走测试控制通道 | 全 |
| 未读筛选下阅读邮件不消失（H-072） | `unread-reader.test.mjs` | GPUI 测试：筛选结果变化后选中项保留 | 全 |
| macOS 顶栏拖动与红绿灯位置（H-074） | `main-titlebar.test.mjs` | macOS 原生测试：CGEvent 拖动后窗口移动了，顶栏按钮仍可点；侧栏收起时红绿灯在侧栏内 | mac |
| 待办提取、编辑与规则（H-077、H-080、H-131） | `todo_extractions_are_scoped_and_idempotent_and_keep_local_state` 等；`todos.rs` 的 3 个；`ai-sorting-todos.test.mjs`；`community-feedback.test.mjs` | GPUI 测试：三栏待办、就地改名和新增 | 全 |
| 别名、分组与 Gmail 标签层级（H-078、H-090） | `mailboxOrganization.test.mjs`；`account-sync.test.mjs` | 把 `mailboxOrganization` 移植成 Rust；GPUI 测试：侧栏按账号分组、展开和折叠 | 全 |
| 粘贴图片作为附件（H-079） | `community-feedback.test.mjs` | 三个平台各测一次：剪贴板里的图片进入附件区 | 全 |
| 划选正文后右键操作（H-081） | `mail-text-actions.test.mjs`；`check-macos-context-menu.swift`；`desktop-text-selection-fixture.mjs`；`mail_selection_prompt_omits_context_by_default_and_rejects_invalid_input` | 选定正文渲染方案后：选中文字不弹菜单，右键或 Control 点按才弹，不出现系统回退菜单；Swift 的 OCR 脚本保留，去掉 WebKit 相关断言 | 全（mac 重点） |
| 同步状态配色（H-083） | 无 | GPUI 测试：普通状态用中性色，需要重新认证时用红色 | 全 |
| Windows 系统证书信任与错误提示（H-084） | `mail_tls_trust_policy` + `test-windows-mail-tls.ps1`；`mail-interactions.test.mjs` | 沿用；GPUI 测试：错误文案和重试 | win |
| 已发送副本不重复，投递结果不明不重发（H-086、H-140） | `cpanel_sent_copy_survives_lost_append_confirmation_without_duplicates`；`smtp_distinguishes_lost_confirmation_from_a_rejection_or_early_disconnect` 等 6 个 | 沿用（必须全部通过） | 全 |
| WebDAV 加密备份、坚果云与 NAS（H-088、H-095、H-135） | `account_sync/tests.rs` 的 14 个；`vault/tests.rs` 的 7 个；`trust.rs`、`local_network.rs`；`account-sync.test.mjs`；`desktop-webdav-nas.mjs` | 沿用 Rust 部分；已安装应用的 NAS 流程改走测试控制通道；macOS 本地网络权限只在用户操作时请求 | 全 |
| 移到废纸篓前确认对所有入口生效（H-089） | `account-sync.test.mjs` | Rust 测试：所有删除入口都经过同一个命令；GPUI 测试每个入口 | 全 |
| 超宽邮件横向滚动，缩放后滑块范围正确（H-093、H-094） | `reader-details.test.mjs` 的 7 个宽邮件子测试；`desktop-reader-fixture.mjs` + `seed-wide-reader.py` | 针对所选正文渲染方案重写 7 个场景，以及缩放当帧滚动范围就更新的检查；已安装应用验证能看到最后一列 | 全 |
| 正文高度自适应，阅读器内存（H-108、H-143） | `reader-details.test.mjs` 的 "long mail expands and contracts …" 和 "background trim keeps …"；`frameCoalescer.test.mjs`；`bodyCache.test.mjs` | 渲染方案下的增高和收缩测试；Rust 缓存层测试「迟到的读取不回填」；内存基准 | 全 |
| Gmail SMTP 回退到 465，SMTP 只认 AUTH 235（H-101、H-106） | `incomplete_smtp_greeting_qualifies_for_implicit_tls_retry`；`distinguishes_tcp_refusal_from_smtp_rejection`；`smtp_auth_requires_explicit_success` | 沿用 | 全 |
| 错标的内联图片（H-102） | `mislabeled_cid_images_generate_a_preview_only_for_recognized_bytes`；`previously_cached_mislabeled_cid_images_display_without_downloading` | 沿用 | 全 |
| 回复签名只带一份，草稿往返不丢编辑（H-103） | `unread-reader.test.mjs` | 把 `reply.ts` 移植成 Rust 单元测试 | 全 |
| 弹出菜单不透明，文字对比度足够（H-105） | `community-feedback.test.mjs` | GPUI 测试：菜单层不透明，子菜单文字对比度至少 4.5 | 全 |
| 开机自启与 `--minimized` 启动（H-107） | `autostart.rs` 的 3 个；三个平台的安装包冒烟脚本 | 原生壳层下照原样运行；Windows 脚本改用测试控制通道开关 `launchAtLogin` | 全 |
| 回复时折叠引用原文（H-111） | `replyQuote.test.mjs`；`mail-interactions.test.mjs` | 把 `replyQuote` 移植成 Rust；用原生富文本编辑器测试引用块的折叠、移除、移入正文和保存往返 | 全 |
| 界面释放与按原样重建（H-114、H-115、H-116） | `main_window.rs` 的 4 个；`releasedView.test.mjs`；`released-view.test.mjs`；三个平台的冒烟脚本和 `check-released-window.mjs` | Rust 测试：`pageAtRest` 判断与视图快照；冒烟脚本改为检查窗口数为 0、常驻内存低于阈值；重建后位置和选中项不变 | 全 |
| 托盘只有一个图标，未读时显示红点（H-085、H-118） | `tray.rs` 的 4 个；`tray_unread_uses_only_real_inbox_threads` | 把红点合成从 `tauri::image::Image` 改为 RGBA 缓冲；**新增**平台测试统计托盘图标数量（Windows 枚举通知区域，Linux 查 SNI 注册） | win、linux |
| 单独舍弃草稿，通知停留 8 秒（H-119、H-120） | 3 个 Rust 测试；`draftDiscard.test.mjs`；`drafts-trash.test.mjs` | 把 `draftDiscard` 移植成 Rust；GPUI 测试：各舍弃入口；用可控时钟检查 8 秒停留和撤销 | 全 |
| 从废纸篓恢复到原位置（H-121） | 6 个 Rust 恢复测试；`drafts-trash.test.mjs`；`batch-trash.test.mjs` | GPUI 测试：恢复按钮和右键菜单项，恢复通知没有撤销 | 全 |
| 平台 TLS 回退（H-123） | `cipher_mismatch_retries_with_platform_tls`；`platform_tls_reaches_a_server_rustls_shares_no_suite_with` | 沿用；检查原生打包后仍链接 native-tls（Linux 依赖 libssl3） | 全 |
| 刘海处的登录验证码（H-125） | `sign_in.rs` 的 9 个；`sign_in_notch.rs` 的 2 个；`a_new_sign_in_code_is_left_to_the_notch_and_a_sign_in_link_is_also_announced` | macOS 测试：面板位置、「复制」写入剪贴板、设置关闭后不再弹出 | mac |
| AI 流式输出、停止与出错说明（H-126、H-127、H-128、H-129） | `ai/stream.rs`、`ai/live_tests.rs`、`ai/failure.rs`、`ai/quotes.rs`、`ai.rs`；`mail-text-actions.test.mjs`、`mail-interactions.test.mjs`、`ai-sorting-todos.test.mjs`；`desktop-ai-fixture.mjs`、`check-windows-ai.mjs` | GPUI 测试：流式文本逐段出现、「停止」保留已写内容、就地设置卡片、多个版本来回切换；已安装应用的 AI 流程改走测试控制通道 | 全 |
| 长邮件分批并行翻译（H-132） | 无 | Rust 测试：并发翻译后段落顺序不变 | 全 |
| 固定域名后缀（H-133） | `providerDomains.test.mjs`；`mail-interactions.test.mjs`；`desktop-ai-fixture.mjs` | 把 `providerDomains` 移植成 Rust；GPUI 测试：地址输入框拆分与下拉换后缀 | 全 |
| macOS 菜单栏模式（H-134） | `menu_bar.rs` 的 2 个；`the_menu_bar_bubble_is_shown_once_ever` | macOS 测试：Dock 图标随模式出现或消失；状态栏图标不可见时，回退并弹一次气泡 | mac |
| 输入框不自动大写、不自动纠错（H-136） | `account-sync.test.mjs` | macOS 测试：在 GPUI 输入框里输入 "nas"，值保持不变 | mac |
| 启动期间调整窗口大小，布局正确（H-138） | `check-linux-window.mjs` | Linux 测试：启动后立刻改窗口尺寸，界面出现双栏 | linux |
| 删除账号失败可恢复（H-141） | `failed_account_removal_keeps_originals_and_committed_cleanup_resumes_after_restart` | 沿用 | 全 |
| 仅收信账号：只验证收信，存草稿但不投递，写信时不能从它发出（H-144） | `receive_only_survives_reopen_and_allows_drafts_but_never_queues_mail`；`receive_only_profiles_skip_only_the_outgoing_server`；`receive_only_vault_bindings_do_not_require_smtp`；`mail/tls/tests.rs`；`mail-interactions.test.mjs` | Rust 测试沿用。已加：`tests/compose_e2e.rs` 第 9 步 `receive-only`（发送按钮禁用，发送和 ⌘↩ 只提示，发件人列表跳过仅收信账号，模拟 SMTP 什么也没收到）；`compose/window.rs` 的 `the_picker_passes_receive_only_accounts_by`；添加账号与设置 › 账号见 `tests/accounts_app_e2e.rs` 的 `receive_only_is_stored_and_tagged` | 全 |
| 已发送的邮件再次编辑为新草稿（H-145） | `unread-reader.test.mjs`；`mail-interactions.test.mjs` | 已加：`compose/reply.rs` 的 `edit_as_new_tests`（字段、正文清洗、主题不加前缀）；`tests/edit_as_new_e2e.rs`（只有已发送的邮件有「再次编辑」，新草稿的字段与附件，每点一次一份新草稿，发出后原邮件不变） | 全 |
| 文档粘贴或拖到正文成为附件，路径文字不进正文（H-146） | `community-feedback.test.mjs`；`check-windows-ai.mjs`（WebView2） | 已加：`tests/compose_e2e.rs` 第 10 步 `documents`（粘贴一份、拖入两份，正文不变，模拟 SMTP 收到的字节一致）；`crates/rich-text` 的 `a_paste_hands_every_file_over_and_keeps_text_only_beside_images`。**仍需**：Windows、Linux 上从系统剪贴板粘贴文件 | 全 |
| 复制验证码后刘海按时收起，鼠标停留不延长（H-147） | `tests/macos/sign-in-notch.m` | `tests/system_e2e.rs` 的 `the_notch_buttons_copy_the_code_and_open_the_link`：复制时鼠标移入、移出再移入，2.0–3.0 s 内收起 | mac |
| 决策模型设置初始化不覆盖新选择和输入（H-148） | `mail-interactions.test.mjs` 的 "a late initial read preserves the selected decision service and pending edits" | 已加：`tests/triage_e2e.rs`（`settings/decision/e2e.rs` 的 `pending_edits_survive`）：未提交的模型名保留且不保存；选服务后保存的回答不覆盖期间输入的模型名 | 全 |
| 用最后一个 Tauri 版本的数据库和凭据启动原生版（X-01、X-02） | 各升级测试；凭据存储测试 | **新增**：用 Tauri 版生成的样本库和钥匙串条目启动原生版，邮件、草稿、设置、信任证书、凭据全部可用 | 全 |
