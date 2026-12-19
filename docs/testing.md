# WaftMail 测试要求

[文档索引](README.md) · [桌面发版手册](releasing.md)

## 合并检查

`verify` 分两档运行，测试内容和通过标准相同，区别只在跑哪些平台。

| 何时运行 | 范围 | 用时 |
| --- | --- | --- |
| PR | Linux 上的 GPUI 构建、单元测试和窗口测试。Apple 芯片 Mac、Windows 和 Linux 各自打包、安装并启动应用。三个系统的浏览器和 Rust 回归 | 约半小时 |
| 推送到 `main`，或在任意分支手动运行 `CI` | 以上全部，加上 Apple 芯片 Mac、Intel Mac 和 Windows 的 GPUI 单元测试与窗口测试、Intel Mac 的安装包和回归、邮件阅读与 WebKit 的排版对照 | 约一个半小时 |

发版只认 `main` 上由推送触发的那次完整运行，PR 的结果不能放行发版。改动涉及 Mac 或 Windows 特有的行为时，合并前在该分支手动运行一次 `CI`。

安装矩阵覆盖两份 DMG、NSIS、DEB 和 AppImage。测试包与生产身份检查包分开，核对已安装程序启动、数据复开和移除。合成测试不能取代[旧版升级验收](automatic-updates.md#实施与验收)。

本机常用检查从仓库根目录运行。首次准备环境见 [README](../README.zh-CN.md)。

```sh
pnpm install --frozen-lockfile
pnpm test:i18n
pnpm test:unit
pnpm build
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

`pnpm test:browser` 在真实的 WebKit 和 Chromium 里核对邮件正文的清洗、深色模式和时间显示。它使用本机已有的 Playwright 浏览器（`~/Library/Caches/ms-playwright`），找不到时跳过并说明。改到这些部分时在本机运行。

## 按改动范围验收

| 触及的功能 | 必须测试的场景 |
| --- | --- |
| 界面或快捷键 | 从实际入口走一遍新增和修改后的操作。核对默认窗口和最窄支持尺寸下的可达性。改到颜色或焦点时检查相关主题和键盘导航。跨平台快捷键分别用 macOS 的 Command 和 Windows、Linux 的 Ctrl 验证。 |
| 界面语言 | 运行 `pnpm test:i18n` 检查语言包和占位符。断网切换全部语言并重启，核对设置、列表、阅读、写信和添加邮箱在默认及最小窗口下的布局。 |
| 账号、OAuth 或密钥 | 验证正确与错误凭据、保存后重启、过期刷新、重新授权及删除。Windows 核对较长的 OAuth 数据能保存、更换和读取。使用隔离账号，核对数据库与日志中的凭据脱敏。 |
| 邮箱同步、查找或文件夹 | 验证首次同步、增量、重复运行和重启后恢复。覆盖服务端删除、移动、断线重试，以及多个账号间的隔离。涉及搜索时核对结果顺序和文件夹范围。 |
| 写信、回复、转发或附件 | 核对实际发件账号、最终收件人、抄送与密送、转发附件字节和草稿恢复。验证取消、发送失败、结果未知和重试，检查重复发信。默认使用测试夹具。真实收发使用已授权的测试账号和测试收件人。 |
| 邮件内容或链接安全 | 验证高风险内容被正确限制，普通邮件还能显示。测试外部图片、附件、被拦截地址和对应的用户提示。使用合成邮件与本地测试夹具。 |
| SQLite、索引或数据迁移 | 验证空库安装和旧版样本升级。核对邮件、草稿、附件索引和账号关联。测试失败中断后再次启动，确认原数据及可恢复路径。 |
| 同步、查询或渲染的速度 | 结果必须与改动前一致：用较慢但直接的做法算出同一份结果来对照（见 `src-tauri/src/perf_tests.rs` 和 `tests/unit/`），并核对列表查询的执行计划。改动前后各运行一次 `cargo test --release --manifest-path src-tauri/Cargo.toml perf_tests::bench -- --ignored --nocapture --test-threads=1`，记录存一封邮件和 20 万封邮箱下各列表的耗时。 |
| 托盘、后台运行或开机自启 | 主窗口隐藏一段时间后会释放界面，只留主进程，再次打开时重建窗口并回到原来的位置。用 `WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS=5` 缩短等待，分别验证：以 `--minimized` 启动时没有界面进程；关到托盘后界面进程退出而应用仍在运行；从托盘、Dock 或再次启动打开时，窗口位置、文件夹、筛选、选中的邮件和滚动位置不变；写信窗口未关、弹窗打开、有输入未提交或更新待处理时不释放；释放状态下收到新邮件仍有通知，托盘退出正常；Windows 和 Linux 的托盘里始终只有 Waft 一个图标，收件箱有未读时图标右下角带红点，读完后消失。界面一侧运行 `node --test tests/browser/released-view.test.mjs`。 |
| 打包、版本或发版工作流 | 验证标签、版本、必过 CI、平台产物和校验文件。执行下面的发布候选验收。 |
| macOS 或 Windows 应用内更新 | 使用签过名的两个测试版本，验证侧栏提示、版本说明、重启安装、失败恢复及数据保留。按照[自动更新验收](automatic-updates.md#实施与验收)分别记录两平台结果。 |
| 图标或安装器品牌素材 | 用打包产物核对 macOS Finder 列表和图标视图、Dock、应用启动器和「关于」页。macOS 26 及以上使用 `Waft.icon` 编译的原生图标，旧系统使用 1024 像素画布上居中的 824 像素 ICNS 图标。两份资源都要入包。Windows 检查资源管理器、开始菜单、任务栏、窗口及安装器，覆盖 100%、125%、150% 和 200% 缩放。确认应用和 NSIS 的 ICO 包含各缩放档位。 |

只涉及文档或模板时，验收受影响的命令示例、链接与配置格式。真正修改行为时，增加能复现该回归的测试，或在已有测试中补上对应场景。

## Windows 安装包测试

在干净的 Windows x64 测试用户中运行。PowerShell 脚本使用临时安装目录，并检查该用户生成的应用数据库和主窗口。

```powershell
pnpm tauri build --debug --target x86_64-pc-windows-msvc --bundles nsis --ci --no-sign -- --locked
pwsh -NoProfile -File .github/scripts/smoke-windows-installer.ps1 -BundleDirectory src-tauri/target/x86_64-pc-windows-msvc/debug/bundle/nsis
```

Windows CI 为脚本传入 `-VisualDirectory`，从已安装应用的原生标题栏截图取色，并与 WebView 工具栏底色比对。它在浅色、深色和窄窗口中检查工具栏布局、逐封处理的按键与操作文字对比度、邮件正文主题、Ctrl+K 搜索和返回列表，并上传合成邮箱的截图。

Windows GitHub 虚拟机会在英文桌面实际选择简体中文、完成安装并核对首启欢迎页与已保存的应用语言。macOS 虚拟机安装 DMG 后核对英文欢迎页，再在应用设置中切换简体中文并验证重启后的界面。

在交互式测试中，检查语言下拉菜单列出应用支持的六种语言。分别选择简体中文和 English，确认欢迎页、路径页、完成页的文案、品牌图和控件显示完整。

## 发布候选验收

1. 确认标签指向的提交在三个平台的 CI 都通过。下载安装包，并按 [发版流程](releasing.md) 比较 SHA-256。
2. 分别在 Apple 芯片和 Intel 芯片 Mac 打开对应的正式 DMG，检查品牌背景、双语提示和拖拽位置，完成安装和首次启动，并核对架构、签名、公证票据和应用版本。Windows 11 x64 验证 NSIS 交互安装、启动和卸载。Linux 验证 DEB 安装和卸载，以及 AppImage 启动。
3. 有已发布上一版时，用其创建测试邮箱、草稿和缓存后覆盖安装，核对数据与凭据仍可使用。首发验证空库情形。只使用独立测试用户和测试数据。
4. 若官方包预设 Gmail 或 Outlook OAuth，用对应的测试账号验证首次登录、重启、同步和重新授权。用测试邮箱验证账号、收件人、附件和投递结果。记录使用的平台、版本及未覆盖的场景。
5. 在发布说明或验收记录里写出版本、提交、平台、命令或步骤及实际结果。分别记录原生 CI、安装后升级、桌面交互和真实邮箱收发，标明未覆盖的实际环境。
