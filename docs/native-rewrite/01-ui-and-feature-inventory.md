# 01 · WaftMail 现有 UI 与功能清单（GPUI 原生迁移基线）

> 目的：给 Tauri + React → Rust + GPUI 的“像素与行为一致”迁移提供一份**从代码推导**的清单。
> 依据：分支 `codex/gpui-native-rewrite`（基于 `1bdc883`）里的 `src/**`、`index.html`，以及为了确认原生界面而查阅的 `src-tauri/src/*.rs`、`src-tauri/tauri.conf.json`、`tests/**`。
> 写法约定：
> - 路径默认相对仓库根目录；`File.tsx:123` 表示行号（以当前工作树为准，后续改动会漂移）。
> - 文案写的是 `uiText()` 的**中文源串**（它就是 i18n key，见第 5 节）。
> - “推断”“不确定”的地方都明确标出，需要实测确认；没有标注的内容都能在代码里找到。
> - 只读调研：除本文件外没有改动任何文件，没有执行构建或安装。

---

## 原生迁移进度（自动核对）

核对日期：2026-12-14。第 4 节功能表共 280 行：

| 状态 | 行数 |
|---|---|
| 原生已完成 | 230 |
| 原生部分完成 | 19 |
| 原生已实现，未验证 | 31 |
| 未开始 | 0 |

各行按代码、单测、窗口操作和截图证据分别判定。行数只反映清单覆盖，跨平台验收和内存目标另计。见 [12 月 14 日 GPUI 对照与回归记录](08-gpui-polish.md)。

---

## 0. 计数汇总

| 项目 | 数量 | 口径 / 说明 |
|---|---|---|
| `.tsx` 文件 | 48 | `src/components/` 46 个，加 `src/App.tsx`、`src/main.tsx` |
| React 组件 | 约 88 个 | 83 个大写命名的 `function X(`，加 5 个 `memo` 常量（`MessageList`、`ThreadRow`、`ThreadReader`、`MessageBodyBlock`、`SandboxedEmailFrame`），另有 1 个 class 组件 `AppErrorBoundary`（`main.tsx`） |
| 前端窗口 | 2 种 | 主窗口 `main`；写信窗口 `compose-*`，可同时开多个 |
| 原生（非 `src/`）界面 | 5 种 | 托盘图标与菜单（Win/Linux）、macOS 菜单栏项与菜单（轻量模式）、macOS 刘海验证码面板、系统通知、首次隐藏 Dock 时的气泡提示 |
| 主界面视图模式 | 3 | `inbox`（列表 + 阅读器）、`flow`（逐封处理）、`todos`（待办） |
| 对话框 / 模态 | 12 | 设置、添加账号、命令面板、移到文件夹、重命名标签、安全详情、更新说明、附件图片预览、导出正文预览、自定义提醒时间、`MailConfirmation`、`window.confirm`（编辑投递结果未知的草稿）。另有 2 个全屏覆盖层（启动动画、新手引导），2 个全页状态（启动失败卡片、渲染异常边界） |
| `MailConfirmation` 确认框变体 | 9 | 打开链接、打开附件、AI 复核同意、单封移入垃圾、会话移入垃圾、移至废纸篓、舍弃草稿、删除标签/文件夹（Gmail 与普通文件夹各一套文案）、写信发送前检查 |
| 行内确认 / 流程面板 | 11 | 全部在设置窗口内（见 2.19） |
| 菜单 | 右键 4；下拉 4（含子菜单 3）；弹层 6；原生菜单 2 | 右键：会话行、标签/文件夹、正文链接、正文选区。下拉：阅读器“更多”、TriageChips 分类、TriageTag 分类、添加账号的域名后缀。子菜单：“移到”、“稍后提醒”、“分类”。弹层：账号切换、SnoozePopover、AiReplyPopover、MessageRecipients、写信“发件人”、选区面板。原生：托盘菜单、菜单栏菜单 |
| 原生 `<select>` 实例 | 23 | 设置窗口 16、AiQuickSetup 1、添加账号 5、选区翻译面板 1 |
| 全局快捷键 | 28 个键位 | 全部在 `useHotkeys.ts`：6 个修饰键组合、1 条 Escape 链、21 个单键（列表与 Flow 两套上下文共用）。设置里的“快捷键”页按方案各展示 15 行（`modern` / `gmail`） |
| 组件内局部按键处理 | 约 20 组 | 见 3.2 |
| 设置项 | 设置窗口内 74 个控件，另有 AiQuickSetup 4 个 | 持久化字段：`AppSettings` 24、`AiConfig` 6、`DecisionConfig` 10、`TranslationConfig` 8、`AgentAccess` 3 |
| 设置分页 | 10 个，另有 AI 子页 2 个 | 其中“Agent 访问”只在 macOS 出现 |
| 后端命令 | 115 个不重复命令 | `src/lib/tauri.ts` 中 110 个，其余 5 个直接 `invoke`：`desktop_update_target`、`reserve_desktop_update`、`restart_after_update`、`release_desktop_update`、`ai_cancel` |
| 后端 / 跨窗口事件 | 14 个 `waftmail://…` | 后端发出 11 个，写信窗口与主窗口之间 3 个 |
| 页面内事件 | 4 个 | `waftmail:toggle-translate`、`waftmail:ai-reply`、`waftmail:open-snooze`、`waftmail:mail-text-action` |
| toast 调用点 | 170 处 | `grep toast(...)` 统计，没有去重文案 |
| localStorage 键 | 9 个 | 见 6.1 |
| `WAFT_*` 环境变量 | 15 个 | 影响产品行为的 3 个（`WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS`、`WAFT_OUTLOOK_CLIENT_ID`、`WAFT_GMAIL_CLIENT_ID`），调试构建用 1 个，其余只在测试中使用（见 6.3） |
| UI 语言 | 6 种 | zh-CN（源语言）、zh-Hant、en、ja、fr、es；各 1429 条译文 |
| 功能表行数 | 280 行 | 第 4 节 |

---

## 1. 技术栈与全局框架

### 1.1 依赖（`package.json`，版本 0.4.7）
- React 19、Tailwind 4（`@tailwindcss/vite`）、zustand 5、motion 14（`MotionConfig reducedMotion="user"`，`App.tsx:368`）。
- Radix：`context-menu`、`dialog`、`dropdown-menu`、`popover`、`switch`、`tooltip`。
- `cmdk`（命令面板）、`sonner` 2（toast）、`@tanstack/react-virtual`（列表虚拟化）。
- tiptap 3.35.1：starter-kit、color、link、placeholder、text-align、text-style、underline。
- HeroUI 3.2.8：**只有** `RecipientField.tsx:2-6` 在用（ComboBox、Input、ListBox、Tag、TagGroup）。HeroUI 的样式表没有被引入，外观全靠 Tailwind 类，HeroUI 只提供 react-aria 的行为。
- DOMPurify（邮件清洗）、lucide-react（图标）。
- Tauri 插件：`plugin-opener`（`openUrl`、`revealItemInDir`）、`plugin-process`、`plugin-updater` 2.14.1、`plugin-notification`、`plugin-single-instance`（`src-tauri/src/lib.rs:170-181`）。

### 1.2 入口
- `index.html`：`<html lang="zh-CN">`、`<title>Waft</title>`、`#root`、入口 `/src/main.tsx`。运行时由 i18n 改写 `document.documentElement.lang`。
- `src/main.tsx`（140 行）：
  - `applyWindowsAppearance()`（`main.tsx:15`）。Windows 上设置 `data-window-platform="windows"` 和两个 CSS 变量；Linux 上设置 `data-window-platform=linux`（`main.tsx:17`）。
  - 窗口 label 以 `compose-` 开头时，只渲染 `ComposeWindowRoot`。
  - `AppErrorBoundary`：渲染异常时整页显示“界面渲染遇到异常”和按钮“重新加载”。
  - `StartupGate`：并行执行 `get_startup_issue`、`take_released_view`（只取一次）和 `loadSettings`。
    - 有启动问题时，显示整页卡片“本地邮件数据无法打开”。
    - 没有问题且 firstRun 的 phase 为 `intro` 时，调用 `startLaunchIntro` 播放启动动画。
  - 仅 `import.meta.env.DEV` 时调用 `installIntroDevTools`（`main.tsx:126`），挂出 `window.__waftIntro`。

### 1.3 主窗口参数（`src-tauri/tauri.conf.json`）
- 1280×820，最小 740×560。
- `transparent: true`、`titleBarStyle: "Overlay"`、`hiddenTitle: true`，红绿灯位置 `{x:16, y:28}`，`macOSPrivateApi: true`。
- macOS 侧栏底层材质为 `apply_vibrancy(NSVisualEffectMaterial::Sidebar)`（`src-tauri/src/main_window.rs:393-394`）。
- CSP 已定义；updater 的 `pubkey` 为 `""`（`tauri.conf.json:37`），endpoint 为 `https://github.com/peng2132/WaftMail/releases/latest/download/latest.json`；Windows 的 `installMode` 为 `passive`。
- NSIS 安装器语言：英、简中、繁中、日、法、西。

### 1.4 App 外壳（`src/App.tsx`，503 行）
- **懒加载并在首次打开后常驻**：`MailTodos`、`CommandPalette`、`MovePicker`、`AddAccountModal`、`FirstRunTour`、`SettingsModal`（`App.tsx:19-28, 74, 114, 479-481`）。
- **事件订阅**（bootstrap 时）：
  - `waftmail://delivery`、`ai-config-changed`、`sync-status`、`compose-requested`，订阅完成后调用 `take_missed_events` 补发主窗口释放期间漏掉的事件。
  - `waftmail://compose-finished` → `finishCompose`。
  - `waftmail://compose-open-settings` → 打开设置到指定 tab，再 `unminimize()` 和 `setFocus()`（`App.tsx:178-185`）。
  - `waftmail://account-sync-changed`。
  - `waftmail://data-changed`：70ms 防抖，合并后批量 `refreshAll(changes)`。
- **窗口尺寸**：resize 时用 rAF 调 `setViewportWidth`。宽度 ≤740 时侧栏强制折叠，这个状态不持久化（`useWaftmailStore.ts:1242-1248`）。
- **隐藏后瘦身**：`visibilitychange` 变为 hidden 15 秒后，执行 `trimInactiveCaches` 并调用 `trim_memory`。
- **主窗口释放协议**：见 2.29。
- **列宽分隔条**（`App.tsx:446-466`）：
  - 命中区 8px；hover 时显示 2×32 的 `border-strong` 细条，拖动时变为 2×56 的 accent 色。
  - 拖动中每帧 rAF 直接写 DOM，`mouseup` 才写入 store。
  - 双击恢复 368px，带 200ms 宽度过渡。
  - `role=separator`；title“拖拽调整列宽，双击恢复默认宽度”，aria-label“调整邮件列表宽度”。
  - 拖动时 `body.waftmail-resizing iframe { pointer-events:none }`，防止邮件 iframe 吃掉鼠标事件。
- **布局切换**：inbox 与 flow 互切时 opacity 0→1、y 4→0，退出 y -4，160ms，`EASE_APPLE`。窄屏（`viewportWidth < 964`）只显示列表或阅读器其一：阅读器 x 20→0 用 180ms，列表 x -12→0 用 160ms（`App.tsx:399-425`）。
- **安装更新时**根节点设 `inert`，整页不可交互。
- **Toaster**（`App.tsx:486-496`）：sonner，位置 `bottom-right`，开启 `richColors` 和 `closeButton`，圆角 12px，字号 12.5px。默认时长代码里没有设置（推断为 sonner 默认约 4s）。
- **全局挂载**：一个 `MailConfirmation`（`App.tsx:485`）；`installDesktopContextMenu()`（`App.tsx:111`）；`useHotkeys(updater.installing)`；`useDesktopUpdater(closeComposeWindows)`。
- **提取待办** `extractMessageTodos`（`App.tsx:80-94`）：AI 未启用时打开设置的 `ai` 页。否则显示 `toast.loading("正在提取…")` 并调用 `extract_mail_todos`，结果三种：“这封邮件没有可提取的内容” / “没有发现新的待办” / “新增 {0} 项待办”。

### 1.5 布局常量（`useWaftmailStore.ts`）
| 常量 | 值 |
|---|---|
| `SIDEBAR_WIDTH` | 220 |
| 侧栏折叠宽度 | macOS 92（给红绿灯让位）；其它平台 64 |
| `MIN_LIST_WIDTH` | 304 |
| `DEFAULT_LIST_WIDTH` | 368 |
| `MIN_DETAIL_WIDTH` | 440 |
| `NARROW_BREAKPOINT` | 964（220 + 304 + 440） |
| `THREAD_PAGE_SIZE` | 150 |
| 强制折叠侧栏 | 视口宽 ≤ 740 |

### 1.6 z-index 层级（迁移时要保持同样的覆盖顺序）
| 层 | z | 例子 |
|---|---|---|
| 收件人弹层 | 150 | `MessageRecipients` |
| 重命名对话框 | 210 | Sidebar 重命名 |
| 设置 / 命令面板 / AI 回复弹层 / 链接预览气泡 | 220 | — |
| 添加账号 / 更新说明 / MovePicker | 225 | — |
| tooltip、下拉菜单、右键菜单、安全详情、附件预览 | 230 | — |
| 选区操作面板 | 235 | `MailTextActions` |
| 子菜单、添加账号域名下拉 | 240 | — |
| 写信窗口内弹层 | 250 | — |
| 新手引导 | 300 | `FirstRunTour` |
| 启动动画 | 2147483646 | `launchIntro` |

---

## 2. 窗口与界面清单

> 每节写：组件文件、显示内容、各状态（空、加载、错误、禁用、选中、hover、focus）、用到的后端命令和事件。命令名就是 `invoke` 的字符串。

### 2.1 启动与外壳状态
| 界面 | 文件 | 内容与状态 | 后端 |
|---|---|---|---|
| 启动失败卡片 | `main.tsx`（`StartupGate`） | 标题“本地邮件数据无法打开”，加问题详情 | `get_startup_issue` |
| 渲染异常页 | `main.tsx`（`AppErrorBoundary`） | “界面渲染遇到异常”，加“重新加载”按钮 | — |
| 启动动画 | `lib/launchIntro/index.ts`、`scene.ts` | Canvas 2D 场景，日间与夜间两套配色。时间轴：2.8s 出现按钮，3.4s 完全静止；点击后以 `HURRY_RATE=3.4` 倍速快进（`index.ts:12`），0.85s 退出。减少动态效果时走 `REDUCED_FADE=0.28` 的淡出分支（`index.ts:13`）。z 2147483646 | — |
| 首次运行状态机 | `lib/firstRun.ts` | phase 依次为 `intro` → `waiting` → `tour` → `done`。localStorage 键 `waftmail.firstRun.intro`、`waftmail.firstRun.tour`；判定函数 `shouldStartTour`（`:18`），重置函数 `forgetFirstRun`（`:101`） | — |
| 新手引导 | `FirstRunTour.tsx`（522 行） | 6 步：`sidebar`、`list`、`reader`、`flow`、`keys`、`account`（`:61-121`）。用 200vmax 阴影做聚光灯，卡片宽 336，锚点为 `data-tour="…"`。sidebar 那一步嵌入 `NotificationPermissionRow onboarding`（`:302`）。最后一步按状态分三种分支。键盘在捕获阶段吞键：Esc、←、→、Tab、Enter（`:382-399`） | 通知权限相关命令 |

### 2.2 主窗口布局与标题栏
- 结构：`Sidebar`（常驻）| `MessageList` 或 `MailTodos` | 分隔条 | `ThreadReader`。`viewMode==="flow"` 时，右侧整块换成 `FlowView`（`App.tsx:358-474`）。
- **标题栏**：没有独立的标题栏组件。macOS 使用 Overlay 标题栏，各列顶部 52px 的头部带 `data-tauri-drag-region="deep"`，整块可拖动窗口，交互控件除外。侧栏头部按平台使用不同的 grid 布局，给红绿灯让出位置。对应测试 `tests/browser/main-titlebar.*`。
- **Windows**：DWM 标题栏的颜色由 `src-tauri/src/windows_appearance.rs:22` 读取 `src/lib/windowsPalette.json` 设置（surface 248,249,251 / 23,24,28；text 24,24,28 / 236,238,242；frame 222,225,232 / 52,54,63）。
- **Retina（2x）对比**：本机显示器是 1x，`native/scripts/compare-ui-2x.sh` 让 WebKit 以设备缩放 2 排版绘制（`--hidpi`），原生主窗口则用 `ui-snapshot` 构建在屏幕外经 Metal 以缩放 2 绘制，做法见 `native/vendor/WAFTMAIL-PATCHES.md` 的 Retina 一段；`--scale 1 --onscreen` 证明这条路径只差红绿灯和窗口圆角。t01 在 2x 下与 React 的差异像素：浅色中文 0.08%、深色中文 0.06%、浅色英文 0.12%（修复前 0.64% / 0.58% / 0.69%）；同一棵树 1x 为 0.10% / 0.11% / 0.20%。阅读器 81 个样本用 `native/scripts/compare-2x.sh`：2x 合计 19.22（修复前 43.61），1x 合计 5.42。对比图：`screenshots/*-2x.webkit-vs-gpui.png`（WebKit、修复前、修复后）。界面的 `font-feature-settings: "cv02", "cv03", "cv04", "cv11"`（`src/styles/index.css` 的 `html, body, #root`，菜单、对话框和表单控件都继承）现在是所有界面字体的默认特性（`gpui::set_default_font_features`，见 WAFTMAIL-PATCHES.md「Interface font features」）：开口的「4」和另一种「:」「J」「+」，13px 的「4」宽 7.79px 而不是 8.29px。邮件正文的 iframe 不继承它，原生正文也不带。写信编辑器也不带：TipTap 注入的 `.ProseMirror { font-feature-settings: "liga" 0 }` 把继承来的四个特性整个替换掉了，所以 `crates/rich-text` 的字体把它们显式设为 0（单测 `the_interface_features_are_off_in_the_editor` 按 index.css 核对）。同一棵树前后对比，2x 为 0.06% / 0.06% / 0.10% → 0.04% / 0.04% / 0.08%（列表区 0.10% / 0.09% / 0.19% → 0.03% / 0.02% / 0.11%）；1x 屏幕截图（compare-ui.sh）为 0.14% / 0.10% / 0.19% → 0.11% / 0.08% / 0.16%；阅读器 82 个样本在 1x 和 2x 下都逐字节相同。对比图：`screenshots/main-list-time-features-light-zh-CN-2x.webkit-vs-gpui.png`（WebKit、修复前、修复后）。
- **对比要在同一个色彩空间里做**：屏幕截图（`screencapture`、`webkit-window-capture`）的 PNG 嵌着本机显示器的描述文件（25G3ZM），存的是显示器色彩空间的值；WebKit 参考图（takeSnapshot）和无头渲染是 sRGB。`ui-compare`、`ui-scan`、`ui-bbox`、`ui-region`、`intro-diff` 都先按各自的描述文件把两张图转到 sRGB 再比，所以结果不受影响。`WAFT_REF_SPACE=display` 让 `ui-compare`、`ui-scan`、`ui-bbox` 改在显示器色彩空间里比。在同一批 1x 截图上两种空间各区域相差不超过 0.03 个百分点（最大是英文 reader-head 0.18% → 0.21%）。默认仍是 sRGB，因为它不随显示器变，CI 上也能比。直接读截图存储的字节、再用 sRGB 色值归一（Python PIL、自写探针）会把显示器的色调曲线混进来，量颜色或墨量时两张图必须先转到同一空间。早先“GPUI 字形浅色多 9%、深色少 13% 墨量”的数字就是混了两个空间得到的，作废。在同一空间（都转成 sRGB）重量的结果（2026-12-14，1x，本机显示器）：
  - WebKit 在屏幕上和 takeSnapshot 里的文字并不一样。层种类测试页上浅色少 4%、深色多 17%，列表一行字浅色少 6.6%、深色多 5%。纯文字、滚动容器、opacity、transform、transform 加背景几种层之间相差不到 0.2%。
  - 原因：WebKit 在屏幕上先把颜色换到显示器色彩空间，再在那里做抗锯齿混合。在显示器空间里量，它的覆盖率与 takeSnapshot 相差不到 0.6%。takeSnapshot 和 GPUI 则在 sRGB 里混合，原生窗口在屏幕上与 takeSnapshot 一致（同一行字浅色 −0.4%、深色 −2%）。“虚拟滚动与自动加载”一行里记的滑块等半透明填充的差别也是这个原因。
  - 差多少取决于显示器的色调曲线。用 CG 按两种空间混合来模拟：在 Display P3（Retina）上灰色文字完全相同（0 级）；饱和色文字边缘最多差 4–7 级（#2563eb −3.6%、#dc2626 −6.7%）；在这台显示器上灰色文字差 4–7 级。原生没有跟着改，参考图仍用 takeSnapshot。
- **20px 以上的中文字和行内背景（2026-12-14 修复）**：系统界面字体缺的中文字，WebKit 按界面字体的级联表取 `.AppleSimplifiedChineseFont`，任何字号都是苹方界面 Text 字面；CoreText 自己排一行时从 20pt 起改用 Display 字面，字窄 3.3%（20px 粗体“您”0.958em 对 0.991em），流程卡片 20px 标题短 3.5px，后面的拉丁字跟着左移。原生改为在两者不同时用级联表的字体（gpui_platform_apple “CJK characters in the cascade font”，测试 `system_font_cjk_display_sizes`：112 个宽度修前 60 个不同，修后全部一致）。无头对比 flow-mid reader-head 1.34% → 0.00%（2x）、1.42% → 0.00%（1x），flow-done reader-body 0.20% → 0.02%，t01/t03/t16 不变。阅读器里只含 inline-block 的行内元素背景原来铺满整行行框、且不画背景图；现在按 WebKit 只画该字体内容区高的一条、并画背景图（blitz-dom/blitz-paint，测试 `crates/mail-html/tests/inline_backgrounds.rs`）：82 个样本合计 3.85 → 2.77（1x）、3.58 → 2.50（2x），16 个变好、没有变差，with-has-6 0.51% → 0.06%。对照图：`screenshots/flow-mid-cjk-subject-light-zh-CN-2x.webkit-vs-gpui.png`、`screenshots/reader-has6-inline-backgrounds-light-2x.webkit-vs-gpui.png`（每对左 WebKit、右原生；flow 图上为修前、下为修后，has6 图左两栏修前、右两栏修后；has6 修前一栏是 14:50 的构建）。

### 2.3 侧栏 `Sidebar.tsx`（801 行）
- **外框**：宽 220。折叠后 macOS 为 92、其它平台为 64，宽度变化用 spring 过渡，状态持久化到 `waftmail.layout.v1`。背景：macOS 为 vibrancy 加 `--waftmail-sidebar` 半透明色；Windows、Linux 为不透明色。
- **头部**（`:435-584`）：
  - 账号切换 popover（`:449-583`）：
    - 第一项“全部邮箱”，显示总未读数。
    - 按分组（`accountOrganization.group`）列出账号，显示别名或显示名；需要重新授权的账号有圆点，同步中的账号有同步点，当前账号打勾。
    - 末项“添加邮箱账号…”。
  - 折叠/展开按钮。
- **导航**（`:587-706`）：
  - 侧栏折叠时显示“写邮件”按钮（`:588`）。
  - 系统文件夹 8 个（`SYSTEM_FOLDERS`，`:54-63`）：收件箱（计数为未读数）、星标邮件、稍后处理、已发送（与上一组之间有分隔）、草稿箱（计数为总数）、归档邮件、垃圾邮件、废纸篓。
  - 加上“待办事项”入口（`:607`），共 9 项。
  - 选中项背景是共享元素 `layoutId="waftmail-folder-pill"`，spring 520/38/0.9。
  - 拖放目标：`DROP_ROLES = inbox | archive | trash`（`:66`）以及所有标签。拖入时高亮为 accent-soft 背景加 accent 色 ring（`:67-68`）。
- **标签树**（`:280-425, 672-705`）：
  - 缩进 `10 + 14·depth`，最多 5 级；chevron 展开/收起，状态持久化到 `waftmail.collapsedLabels`。
  - 统一视图下，按账号分组放在 `<details>` 里，默认关闭，不持久化。
  - 已隐藏的标签放在单独的折叠区。
- **标签右键菜单**（Radix ContextMenu）：
  - 6 种颜色（`LABEL_COLORS`，`:70`）→ `update_folder_meta`，toast“标签颜色已更新”。
  - 隐藏 / 恢复显示（仅 `isSystem` 标签）→ `set_folder_hidden`。
  - 重命名 → 重命名对话框（`ModalDialog`，`:767-798`，z 210）。Gmail 标签只取路径最后一段；错误内联显示；Enter 提交，Esc 关闭（忙时不关）。→ `rename_folder`。
  - 删除 → `MailConfirmation`（`:226-252`），Gmail 与普通文件夹各一套文案 → `delete_folder`。
  - demo 账号和 POP3 账号的标签不能编辑。
- **底栏**：
  - “添加邮箱”。
  - 主题循环按钮：system → light → dark，图标旋转 → `save_settings`。
  - 设置齿轮（`:744-761`），tooltip“设置”加 `⌘,`。
  - `DesktopUpdateCard`（`:708`），见 2.23。
- **状态**：未读计数用 `AnimatedNumber` 显示；账号同步状态来自 `waftmail://sync-status`。
- **后端**：`list_accounts`、`list_folders`、`update_folder_meta`（API 还支持 `isPinned`，但 UI 没有置顶入口）、`rename_folder`、`delete_folder`、`set_folder_hidden`、`get_domain_icon`、`save_settings`、`start_oauth_account`（重新授权）。

### 2.4 邮件列表 `MessageList.tsx`（1523 行）
根节点 `section[data-tour=list]`，`@container/message-list`。从上到下分为：头部 → 筛选条（含批量栏）→ OTP 卡 → 列表或状态 → 同步底栏。

- **头部**（`:951-1013`）：
  - 标题：系统文件夹名或自定义文件夹名。
  - 已加载会话数，用 `AnimatedNumber` 显示（popLayout，±6px，160ms），最多是 150 的整数倍。
  - “逐封处理”按钮：只在收件箱根目录出现，容器宽 ≥216px 时显示文字。
  - 同步按钮 `RefreshCw`：同步中禁用并旋转 → `sync_account`。
  - 密度切换：`card`（行高 84）/ `list`（行高 54）→ `save_settings`。
- **筛选条**（`:1016-1082`）：
  - 筛选 chip：全部 / 未读 / 有附件，切换文件夹后仍然保留。
  - `TriageChips`（只在收件箱且决策模型可用时显示）。
  - “全部已读”按钮（条件 `canMarkAllRead`，窄时只显示图标）→ `mark_folder_read`；toast 带撤销，撤销调用 `restore_unread`。
- **批量栏**（`:1085-1196`）：选中会话时以高度动画展开。按钮包括归档、稍后、已读/未读、星标、移动、删除/恢复、清除选择。是否可用按 any/all 规则判断。
- **OTP 卡**（`:1200-1263`）：条件是收件箱、未读且有 `otpCode`。复制后 600ms 静默标为已读 → `mutate_threads(read)`。
- **状态**（`:1266-1398`）：
  - 加载：`ListSkeleton` 9 行骨架，pulse 动画，每行错开 70ms。
  - 错误：`MailListError.tsx`，居中或内联两种布局，带重试。
  - 空态：按文件夹和筛选条件有 8 种文案，另有兜底文案；有筛选时提供“清除筛选”。
  - 日期分组：今天 / 昨天 / 本周（7 天内）/ 更早，跨天时自动刷新（`useMinuteClock`）。
- **虚拟列表**：`useVirtualizer`，行高估计值为分组头 26、list 行 54、card 行 84；overscan 8；滚到最后 6 行内自动加载下一页（`list_threads` 带 `before`，`limit 151`）。底部按钮“加载更早的邮件”。
- **`ThreadRow`**（`:188-468`）：
  - 内容：未读点、头像（`avatarPalette`：31 进制哈希、7 种色调、亮暗两套）、风险盾、已回复图标、消息数、星标、附件、时间（`listTime`）、主题、摘要、`ReplyBadge`。
  - hover（`:421-464`）：时间区淡出，快捷胶囊滑入（140ms），包含归档、已读切换、删除/恢复。
  - 选中态背景 `--waftmail-row-active-bg`，带阴影。
  - focus-visible 显示焦点环；Enter / Space 打开（`:248`）。
- **交互**：
  - 单击：先清空多选，再 `selectThread`。`markReadOnOpen` 开启时乐观标记已读。
  - ⌘/Ctrl 点击或点头像：切换多选。Shift 点击：按锚点和 `rangeBase` 选择范围（`lib/threadSelection.ts`）。
  - 宽布局下切换文件夹会自动选中第一封（不标已读），窄布局不会。
- **会话右键菜单**（`ThreadMenuItems`，`:470-660`）：
  - 回复、全部回复、转发、已读/未读、星标。
  - “稍后提醒”子菜单：5 个预设加“自定义…”。
  - “分类”子菜单：待回复（CheckboxItem）加 7 个分类。
  - 移动…、移入垃圾邮件（每次都确认）、删除（快捷键提示 `⌫` 是写死的）。
  - 作用对象：右键的行在多选范围内时作用于整个多选，否则只作用于该行。
- **同步底栏**（`:1405-1520`）：
  - 四种文案：writing / progress / retrying / error。
  - needsReauth 时：OAuth 账号显示“重新授权”→ `start_oauth_account`；密码账号展开内联 `AccountPasswordForm` → `update_account_password`。
  - needsReview 时：“去处理”→ 打开设置的 `accounts` 页（`:1508`）。
- **后端**：`list_threads`、`get_thread_detail`、`mutate_threads`、`discard_drafts`、`mark_folder_read`、`restore_unread`、`sync_account`、`get_triage_counts`、`set_thread_triage`、`save_settings`；事件 `waftmail://sync-status`、`data-changed`。

### 2.5 阅读器 `ThreadReader.tsx`（1867 行）
- **挂载**：宽屏放在列表右侧（`App.tsx:468`）；窄屏以 overlay 形式挂载（`App.tsx:410`），带返回按钮。
- **空态与加载**（`:978-1023`）：
  - 顶栏 52px，可拖动窗口：overlay 时有返回按钮；写邮件按钮（C）；搜索胶囊。
  - 选中但详情未到时显示 `ReaderSkeleton`（`:598-619`）。
  - 空态：44px 图标块，文案“选择一封邮件开始阅读”，待办视图下为“选择一项待办查看原邮件”。副提示“↑ / ↓ 切换 · E 归档 · L 稍后 · {0} 搜索”（待办视图下不显示）。
- **工具栏**（`:1258-1651`）：
  - 高 52；正文滚动超过 16px 时切换为 `waftmail-glass`（`blur 22px saturate 165%`）并加底边。
  - 左组：写邮件；liquid pill 三段（归档 E、`SnoozePopover` L、删除位）；搜索胶囊。删除位由 `deleteEntry` 三态决定：恢复 / 舍弃草稿 / 移至废纸篓。
  - 搜索胶囊按容器宽度变化：<560 只有图标；≥560 显示“搜索”；≥600 再显示 `⌘K`。
  - 右组：回复 R（回复最新的非草稿邮件）、星标 S（关键帧 `scale [1,1.28,0.94,1]`）、AI 回复 I（`AiReplyPopover compact`）、翻译 T（`TranslateToggleIcon`，翻译中 pulse）、更多。
- **“更多操作”下拉**（Radix DropdownMenu，`:1412-1649`，z 230，`min-w 228`，带 `data-ignore-keyboard`）：
  1. 全部回复
  2. 转发（F）
  3. 提取待办（有候选邮件时才出现）
  4. “移到”子菜单：最近使用排序、文件夹颜色、所属邮箱名，末项“查找文件夹…”（V）
  5. 标为已读 / 未读（U）
  6. 移入垃圾邮件 / 不是垃圾邮件
  7. 恢复 / 移至废纸篓 / 舍弃草稿（红色）
  8. 下载邮件正文 (.eml) → `export_message_eml`
  9. 查看导出正文 → `get_message_raw_source`
  10. 导出为 PDF / 打印
  11. 拷贝邮件信息
  12. 深色模式下调暗邮件（勾选项）
  13. 打开退订页面（仅当 `List-Unsubscribe` 含 https）
- **正文列**（`:1654-1724`）：`max-w 780`，内容有 `[data-mail-wide]` 时 CSS `:has` 取消宽度上限。多封邮件时显示会话头（主题 19px、标签 chip、`TriageTag`）。只有一封邮件用 flat 版式，多封用卡片版式。默认只展开源邮件或最后一封。
- **`MessageBodyBlock`**（`:201-595`）：
  - 头像 36px（flat）或 28px（卡片）。
  - 发件人邮箱按钮（视口 ≥640 才显示）：点击复制，toast“已复制 {0}”。
  - 退订 → `unsubscribe_message`，有三个分支（一键退订后归档并可撤销、打开退订页、写退订邮件）。0.5.7 起原生版把它从发件人旁的 chip 移到“更多”菜单末尾，一键退订先弹确认（#123）。
  - 草稿：“继续编辑草稿”→ `edit_local_draft`（投递结果未知时先弹 `window.confirm`）；“舍弃”→ `discard_drafts`，无确认，8s 内可撤销。
  - 投递状态：queued“等待投递” / failed“投递失败，草稿已保留” / uncertain“投递结果待确认”。
  - 已回复图标。卡片模式下 hover 时出现三个按钮：回复、全部回复、转发这封邮件。
  - 卡片模式有折叠箭头（`SPRING_SNAPPY`）。
  - OTP 条：复制后变为“已复制”1.4s。
  - 远程图片屏蔽条：“已屏蔽 {0} 张远程图片”加“显示这封邮件的图片”，只对当前 `bodyVersion` 生效，不持久化。
  - `AttachmentList`、`SandboxedEmailFrame`。
- **附件列表**（`:107-199`）：
  - 多于 1 个附件时有标题行和“全部保存”。
  - 卡片宽 232；文件名按 28 字符中间省略并保留扩展名；hover 时出现保存按钮；忙碌态按附件分别记录。
  - 点击：可预览的栅格图打开预览模态，否则 `open_attachment`（有风险原因时先确认）。
  - 保存 `save_attachment_to_downloads`；toast 的 action 按平台显示“在访达中显示 / 在资源管理器中显示 / 在文件夹中显示”，调用 `revealItemInDir`。
- **自建模态**（motion div，没有 Esc，没有焦点陷阱）：
  - 附件图片预览（`:1728-1795`）。
  - 导出正文预览（`:1798-1864`）：复制源码、下载 .eml、关闭。
- **打印**（`:1164-1238`）：只打印最后一封；重新清洗且不加载远程图；写入隐藏 iframe（`sandbox="allow-same-origin allow-modals"`），120ms 后调用 `print()`，1200ms 后移除 iframe。
- **翻译**（`:689-949`）：
  - 主题单独翻译，整封分批翻译。
  - 自动翻译条件：`autoTranslate=always`、非垃圾邮件、至少 18 个字符且不是目标语言。
  - 失败时 toast.error，action“翻译设置”，并自动恢复原文。
- **切换会话与恢复**：切换会话时重置滚动和状态。从待办或搜索进入时，把源邮件滚到距顶部 8px。主窗口释放后恢复：`takeRestoredReader`，每 100ms 轮询，最多 5s，用户一操作就停止（`:758-811`）。
- **后端**：`get_thread_detail`、`get_message_body`、`load_inline_images`、`mutate_threads`、`discard_drafts`、`edit_local_draft`、`unsubscribe_message`、`export_message_eml`、`get_message_raw_source`、`open_attachment`、`save_attachment_to_downloads`、`prepare_forward_attachments`、`open_compose_window`、`translate_segments`、`extract_mail_todos`。

### 2.6 邮件正文 `SandboxedEmailFrame.tsx`（719 行）——风险最集中
- **iframe**：`sandbox="allow-same-origin"`（不允许脚本），用 srcDoc 加载。CSP 为 `default-src 'none'; style-src 'unsafe-inline'; img-src data: blob: [https:]; font-src data:; …`，并设置 `referrer no-referrer`、`<base target=_blank>`。
- **内置样式**：字号 `14.5 × textZoom`，`line-height 1.7`；文字色深色 `#eceef2`、浅色 `#18181c`；链接色深色 `#7cb3ff`、浅色 `#1d4ed8`；选区色。深色模式下关闭“调暗邮件”时，正文显示为白纸卡片（`#fff`，padding 18/20）。
- **高度自适应**：`max(40, ceil(max(rect, scrollHeight×scale))+16)`，初始 140，变化 ≥2px 才更新；进入 settled 后高度变化有 150ms 动画。
- **宽邮件适配**：
  - 内容溢出时先加 `data-mail-wide`，放宽阅读列。
  - 仍然溢出时计算 `fit`：`fit ≥ 0.55` 用 CSS `zoom` 缩小；否则保持 1:1，显示 range 横向滚动条（支持 RTL）。
  - `keepWideTablesReachable` 会修正祖先元素的 `overflow` 和 `justify-content`。
- **链接**：WebKit 会阻止禁用脚本的 iframe 中的回调，所以在 iframe 上方覆盖透明 `button[role=link]` 来接管链接（`:72-88, 584-700`）。
  - 鼠标点击时先用 `elementFromPoint` 做命中校验；中键也能打开。
  - hover 或聚焦时调用 `preview_mail_link`，在右下角固定位置显示预览气泡。
  - 右键菜单：“打开链接” / “复制链接地址”。
  - 打开链接 → `open_mail_link`，需要时先确认。
- **引用折叠**：显示“··· 展开历史引用” / “收起引用内容”，只切换 class，不重建文档。
- **整封翻译**（`:338-447`）：按段落拆分；`ai` / `custom_llm` 引擎每批 12 段、3 路并发，其它引擎每批 30 段、串行。
- **cid 内联图**：`load_inline_images`，最多 8 张，全局并发上限 2。
- **iframe 内部事件**：右键和 ContextMenu 键 / Shift+F10 派发选区菜单；按 T 派发选区翻译（检查 `isComposing`）。
- **清洗与深色**（`lib/emailSanitizer.ts`、`darkFormatter.ts`、`trackerRules.json`）：
  - DOMPurify **只取 body**，`<head>` 里的 `<style>` 会丢失。
  - 识别 33 家追踪器 vendor，加上微像素规则。
  - 远程图片替换为占位 SVG。
  - 深色模式两层处理：第 1 层写入前改写内联样式；第 2 层对 iframe 中前 4000 个元素读取 `getComputedStyle` 后回写。

### 2.7 安全卡片 `SecurityCard.tsx`（714 行）与 `useDecisionPhishingHints`
- **自动检查**：
  - 展开且没有预存结果时，调用 `analyze_email_security(id,false,false)`。
  - AI 已启用且开启自动复核时，再调用一次并带上 AI。
  - 可疑邮件额外检查：OAuth 的 Gmail / Outlook 账号静默调用 `verify_sender_domain`；DNS 记录未实时查询过时静默补查。
- **5 种外观**：
  1. 核验中（pulse）
  2. 不可用但有追踪器拦截
  3. 纯文本“本封邮件的风险检查暂不可用”
  4. 安全胶囊（`ShieldCheck` / `ShieldAlert`）
  5. caution / danger 警示条：“高危钓鱼风险” / “需谨慎核实”，按钮有“查看详情”“AI 复核”“这封移入垃圾”
- **详情模态**（`ModalDialog`，z 230）：
  - 头部有风险分徽章。
  - 正文依次为：决策模型提示、发件域名探测、认证说明（4 种）、MX / SPF / DMARC 三格、追踪拦截、发现列表、建议、AI 辅助意见。
  - 页脚：查询域名记录、配置 AI、AI 深度复核、移入垃圾邮件。
- **AI 复核同意**：首次复核前需要同意，同意记录在 `localStorage["waftmail.aiReviewConsent"]`（按服务地址）。
- **单封移入垃圾**：先确认，调用 `set_message_spam`；toast 7s 内可撤销 → `undo_message_spam`。
- **决策模型提示**：`get_message_triage`，没拿到结果时 4s 后再试一次；置信阈值 0.75；提示有三类。

### 2.8 选区操作 `MailTextActions.tsx` 与收件人 `MessageRecipients.tsx`
- **选区操作**：
  - 事件协议：在 iframe 元素上派发 `waftmail:mail-text-action`，`action` 为 `menu` 或 `translate`。
  - 菜单（`role=menu`）：复制 / 翻译 / 问 AI。
  - 面板宽 332，分两种：
    - 翻译面板：17 种目标语言，可重试 → `translate_segments`。
    - 问 AI 面板：两个预设问题、自定义问题（2000 字）、“附上邮件正文”勾选、流式输出、停止 → `ai_ask_mail_selection`、`ai_cancel`。AI 未配置时嵌入 `AiQuickSetup`。
  - 每 120ms 轮询一次选区（WebKit 不上报 iframe 的 `selectionchange`）。
  - 滚动、resize、在外部右键时关闭面板。
  - 键盘：↑/↓/Home/End 移动，Esc 关闭。
- **收件人**：摘要行加 popover（z 150，`w-80`），列出各组的名字和邮箱；文本可选中，带 `data-ignore-keyboard`。

### 2.9 Flow 逐封处理 `FlowView.tsx`（640 行）
- **入口**：列表头部的“逐封处理”、命令面板、新手引导。普通界面上没有返回按钮，靠视图切换退出。
- **头部**：剩余数、已处理数、进度线（spring）。
- **卡片**：头像、日期（非今年时加年份）、主题、收件人、`SecurityCard`、OTP（复制后**不**标已读）、图片屏蔽条、正文。
- **退出动画**：`flowCardVariants`，按动作分三种方向。
- **底部操作条**（`:526-637`）：
  - 完成 E：静默归档，已处理数 +1。
  - 稍后 L：toast 可撤销，+1。
  - AI I、翻译 T、回复 R、星标 S。
  - 删除：toast 可撤销，**不**计入已处理。
- **空态**：“待处理已清空”。另有加载态和错误态（`:279-324`）。
- `flowHandledToday` 只保存在内存中，不会按日期重置。

### 2.10 分拣 `TriageChips.tsx` / `TriageTag.tsx` / `lib/triage.ts`
- **分类**（`TRIAGE_CATEGORIES`，`triage.ts:17-25`）：往来邮件、通知、订阅、账单与订单、验证码、推广、其他。
- **`TriageChips`**：
  - “待回复”筛选。
  - “分类”下拉：打开时调用 `get_triage_counts` 读计数；再次选择同一项即取消筛选。
- **`TriageTag`**：显示在阅读器主题旁的下拉，可勾选“待回复”和改分类 → `set_thread_triage`。
- **`ReplyBadge`**：在列表行和阅读器里显示，带进出动画。

### 2.11 稍后提醒 `SnoozePopover.tsx` / `CustomSnoozeDialog.tsx` / `lib/snooze.ts`
- **预设**（`snooze.ts:59-85`）：
  - 1 小时后
  - 今晚 / 明晚 20:00
  - 今天 / 明天 09:00
  - 本周六 / 下周六 10:00
  - 下周一 09:00
  - 自定义…
- **`SnoozePopover`**：
  - 打开时聚焦上次选择的预设（`waftmail.snooze.last`）。
  - 按键：1–5 直选；↑/↓/Home/End 移动；Esc 只关闭弹层，不清空多选（`:109-110`）。
  - 带 `data-ignore-keyboard`。
- **L 键协议**：派发 `waftmail:open-snooze`，由屏幕上可见的按钮认领；如果没有按钮认领，请求挂起 1.5s。
- **`CustomSnoozeDialog`**：
  - 原生 `<dialog>` 加 `datetime-local`，默认值为 +1 小时。
  - 校验必须是将来的本地时间。
  - 所有按键 `stopPropagation`（`:38`）。
- **提交**：`mutate_threads(snooze)`，toast“将于 {0} 回到收件箱”，可撤销。

### 2.12 移到文件夹 `MovePicker.tsx`（256 行）/ `lib/moveTargets.ts`
- **入口**：V 键、右键菜单、批量栏、阅读器的“查找文件夹…”。
- **外观**：遮罩 z 225，`data-ignore-keyboard`（`:172`）；搜索框加列表（combobox）。
- **候选**：最近使用的 5 项；按打分（`matchScore`）排序；多账号时同路径的文件夹会合并。最近 12 个目标保存在 `waftmail.moveTargets.v1`。
- **键盘**：↑/↓ 移动、Enter 确认，带 IME 守卫（`:207-214`）。
- **执行**：`moveThreads` 按账号分组调用 `mutate_threads(move/archive/unarchive)`；toast“已移到「{0}」”，撤销时用 `undoMove` 的 `returnTrip` 移回。

### 2.13 待办 `MailTodos.tsx`（397 行）
- **布局**：头部 52px，标题“待办事项”、计数、范围名。两个 tab：“待处理” / “已完成”。
- **添加行**：placeholder“添加待办”，最长 160 字；Enter 提交 → `add_mail_todo`；Esc 清空。
- **待办行**：
  - 勾选完成：先显示勾，延迟 280ms 后提交 → `update_mail_todo(id,true)`。
  - 双击或铅笔图标进入重命名 → `rename_mail_todo`。
  - X 移除：无确认，无撤销。
  - 点击来自邮件的待办，会在阅读器中定位到源邮件。
- **空态**：“正在加载…” / “暂无待办” / “还没有已完成的待办”。缺少配置时显示“配置自动提取”，跳到设置的 `aiTodos` 页。
- **事件**：`waftmail://todos-changed`、`waftmail://data-changed`。

### 2.14 AI 相关界面
| 组件 | 文件 | 内容与状态 | 后端 |
|---|---|---|---|
| AI 回复弹层 | `AiReplyPopover.tsx`（400 行） | 阅读器中为 compact 形态（34px `Sparkles`），Flow 中带文字和 `KeyCap I`。也可由 `waftmail:ai-reply` 事件打开。z 220，`w-80`。内容：“回复给 {0}”，以及“回复全部”开关（`role=switch`）。就绪时有语气按钮（选中后持久化为 `aiReply.defaultTone`）、快捷回复两列网格、自定义要点输入。生成中流式显示文本，提供“停止”。失败显示 `AiFailureNotice`。未配置时嵌入 `AiQuickSetup`，配置成功后自动重试。成功后调用 `openCompose({aiReply})`，toast“AI 已生成回复草稿，可继续微调或润色” | `ai_generate_reply`（Channel 流式）、`ai_cancel`、`get_message_body` |
| AI 快速配置 | `AiQuickSetup.tsx`（209 行） | 服务 select（8 个预设）、密钥框（粘贴即连）、“连接”、可折叠的“地址与模型”、`KeyPageLink`。用在三处：AI 回复、问 AI、写信窗口 | `test_ai_connection`、`save_ai_config` |
| AI 失败提示 | `AiFailureNotice.tsx` | `kind` 为 `setup/key/quota/model/region` 时提供“更新密钥 / 修改 AI 设置”；为 `rate_limited/timeout/network/server/rejected/output/app` 时提供“重试”；`too_long`、`refused` 两者都不提供；`cancelled` 不渲染 | — |
| AI 草稿版本条 | `AiDraftBar.tsx`（310 行） | 写信窗口中，对 AI 生成的回复提供“换一版 / 更短 / 更长”，并可在版本间切换 | `ai_generate_reply` |
| AI 润色抽屉 | `ComposeWindow.tsx`（`AI_POLISH_ACTIONS` `:64-73`，调用 `:391`） | 9 个 chip：润色优化、整理结构、更简洁、更详尽、更专业、更友好、纠错排版、译英文、译中文；另可输入自定义指令。流式生成后预览，可选“替换 / 追加 / 再来一版”。正文为空时 toast“请先输入几句想法…” | `ai_polish_draft`、`ai_cancel` |
| 提取待办 | 阅读器“更多”菜单 → `App.tsx:80-94` | 见 1.4 | `extract_mail_todos` |
| 流式基础 | `lib/aiStream.ts` | 通过 Channel 接收 `{delta}`，结束时用完整结果覆盖；失败分类为 `AiFailure{kind}` | `ai_cancel` |

### 2.15 翻译 UI 汇总
- **入口**：阅读器工具栏和 T 键（整封或选区）、选区菜单“翻译”、Flow 的 T、自动翻译。
- **整封翻译**：`SandboxedEmailFrame` 负责 DOM 分段和回填；主题单独翻译；失败 toast 带 action“翻译设置”。
- **图标动画**：`TranslateToggleIcon` 把汉字组和 A 组两组 path 互换位置，420ms，`[.65,0,.35,1]`，中途反向时平滑回退。
- **设置**：见 2.19 的“翻译”分页。
- **后端**：`translate_segments`、`get_translation_config`、`save_translation_config`、`test_translation_config`、`clear_translation_cache`。

### 2.16 写信窗口 `ComposeWindow.tsx`（1229 行）、`RecipientField.tsx`、`lib/composeWindow.ts`
- **窗口**（由后端 `src-tauri/src/compose_window.rs` 创建）：
  - 720×640，最小 520×420；新窗口层叠偏移 26px；同一草稿不会重复开窗。
  - 1.5s 兜底显示（防止白屏期间窗口一直不出现）。
  - macOS 使用 Overlay 标题栏，红绿灯在 (16,20)。
  - 窗口标题跟随主题，250ms 防抖（`:374`）。
  - **原生版要求**：以后如果加从应用外打开写信窗口的入口（mailto 链接、打开 URL、通知上的操作等），必须先激活应用（`cx.activate(true)`）再开窗。原因：应用不在前台时，新开的窗口会排在前台应用的窗口后面；被完全遮住的窗口，GPUI 会停掉它的 display link，一帧都不画，直到露出来为止（见 `perf-report.md` 的 “Compose windows that took seconds to appear” 一节）。目前原生版没有这类入口：写信都由应用内的按键或菜单打开，此时应用本来就在前台。
- **布局**：
  - 标题条 52px，macOS 左侧让出 84px 给红绿灯。
  - “发件人”Popover（`:697-748`，`w-72`）。
  - 收件人 / 抄送 / 密送（抄送、密送可切换显示）。
  - 主题。
  - tiptap 编辑区：placeholder“输入正文内容…（支持 {0} 发送）”（`:202`）；工具栏只有 B、I、U、无序列表、有序列表。
  - 附件条。
  - 底栏：存草稿、舍弃、发送“发送 ({0})”（`:1223`）。
  - 模型名或“未配置”：点击调用 `requestSettings("ai")`（`:941`），发出 `waftmail://compose-open-settings`；或嵌入 `AiQuickSetup`（`:949`）。
- **`RecipientField`**（HeroUI ComboBox + TagGroup）：
  - 联系人建议 80ms 防抖 → `suggest_contacts`。
  - 分隔符：`,`、`;`、`，`、`；` 或 Enter 提交；输入框为空时 Backspace 删除最后一个收件人；有 IME 守卫（`:87-100`）。
  - 粘贴时按分隔符拆分为多个收件人。
- **附件**：
  - 来源：文件选择、粘贴图片（转成附件）。拖入附件**未实现**。
  - 单个上限 20MB，超出时 toast“附件 {0} 超过 20 MB 限制”（`:462-463`）。
  - 串行调用 `stage_attachment`。
- **自动保存**：防抖 350ms，附件内容超过 100 万字符时改为 1500ms（`:305-307`）；比较内容指纹，没有变化不保存 → `save_draft`。
- **关闭窗口**（`onCloseRequested`，`:337`）：静默保存草稿；附件仍在读取时 toast“附件正在读取，请稍后关闭窗口”。没有 Esc 关闭。
- **发送前检查**（`lib/sendChecks.ts`）：
  - 本地检查：replyNotice、accountChanged、lookalike（形似地址）、missingAttachment、emptySubject。
  - 决策模型：`decision_check_draft`，概率阈值 0.7（`:540`）。
  - 有问题时弹 `confirmMailAction`（`:573`），列出发件账号、收件人、抄送、密送。
  - 地址校验 toast：“请核对收件地址「{0}」”、“请至少填写一位收件人”（`:498-502`）。
- **投递**：
  - `queue_delivery`（`:588`）后，主窗口显示撤销 toast（id `delivery:<id>`，每秒刷新倒计时）→ `undo_scheduled_delivery`。
  - 主窗口通过 `waftmail://delivery` 事件跟进投递状态。
  - `archiveAfterReply` 开启时，回复后归档会话。
- **舍弃**：没有确认框；主窗口 toast 8s 内可撤销。
- **跨窗口协议**（`lib/composeWindow.ts`）：
  - `waftmail://compose-finished` → 主窗口 `finishCompose`。
  - `waftmail://compose-open-settings`（payload 为 tab 名）。
  - `waftmail://compose-requested`。
  - `closeComposeWindows`：更新安装前通知所有写信窗口自行保存并关闭，最多等 6s（`composeWindow.ts:57-68`）。
  - 写信窗口自己也挂了一个 `MailConfirmation`（`ComposeWindow.tsx:141`），并监听 `waftmail://ai-config-changed`（`:112`）。
- **回复字段**（`lib/reply.ts`、`replyQuote.ts`）：
  - 主题加 `Re:` / `Fwd:` 前缀，已有时不重复。
  - 引用采用 gmail_quote 结构，署名“在 {0}，{1} 写道：”。
  - 转发正文**没有**转发头。
  - 签名颜色 `#6e6e73`，13px。
  - Reply-To 与发件人不同、或回复地址尚未同步时，显示提示文案。
- **后端**：`open_compose_window`、`compose_window_draft`、`save_draft`、`stage_attachment`、`queue_delivery`、`undo_scheduled_delivery`、`suggest_contacts`、`decision_check_draft`、`ai_polish_draft`、`ai_generate_reply`、`get_settings`、`get_ai_config`。

### 2.17 草稿相关流程（分散在多个组件）
| 流程 | 位置 | 要点 |
|---|---|---|
| 自动保存 | 写信窗口 | 350ms / 1500ms 防抖，比较指纹 |
| 关窗保存 | 写信窗口 `:337` | 静默执行 `save_draft` |
| 继续编辑 | 阅读器 chip | 投递结果 uncertain 时先 `window.confirm` 确认，再调用 `edit_local_draft` |
| 舍弃（阅读器 chip / 草稿箱删除 / 写信窗口舍弃） | `store.discardDraft`、`deleteEntry` | `discard_drafts`；8s 内可撤销，撤销时调用 `save_draft` + `restore_messages`（`lib/draftDiscard.ts`） |
| 草稿箱中删除 | `deleteEntry` | 等同舍弃草稿；`confirmBeforeTrash` 开启时弹确认框 |
| 投递状态 | `MessageBodyBlock` | queued / failed / uncertain 三种标签 |

### 2.18 添加账号与 OAuth `AddAccountModal.tsx`（1141 行）
- **外观**：`ModalDialog`（`:571-575`），z 225，遮罩 `black/35`。分两步，切换方向由 `stepDir` 控制。
- **第一步：提供商画廊**：
  - 精选 Gmail（副标题“应用专用密码”）和 Outlook（OAuth 2.0）。
  - 网格 10 个提供商，加“自定义”（`:38-46` 起）。
- **第二步：表单**：
  - 邮箱输入，固定后缀的提供商有域名后缀下拉（Radix DropdownMenu z 240，`:834`，`lib/providerDomains.ts`）。
  - Outlook OAuth：`handleOAuth`（`:554-560`）需要 `oauthConfigured`（取决于编译期 `WAFT_OUTLOOK_CLIENT_ID`）；未配置时禁用并给出提示（`:739-750`）。成功 toast“OAuth2 授权成功：{0}”。前端只对 Outlook 开放 OAuth，Gmail 走应用专用密码。
  - Zoho：服务器 select，选项为 standard / organization / custom（`:166, 295-296, 766-774`）。
  - 自动发现：`discover_email_autoconfig`，按结果显示提示（`:494` 等）。
  - 密码框：Gmail 下 label 为“应用专用密码”，其它为“密码 / 授权码 / App 专用密码”（`:921`）；Enter 添加（`:929-930`）。
  - “服务器高级设置（IMAP / POP3 … · SMTP …）”（`:973`）。
  - “仅收信，不配置 SMTP”复选框（#90，密码框下方，Gmail 也有）：勾选后不显示 SMTP 字段，摘要只写收件服务器，测试按钮为“测试收信连接”，保存时 `receiveOnly: true`、SMTP 主机/端口/加密为空。
  - 测试连接 → `test_imap_connection`（`:512`）；添加 → `add_password_account`（`:532`）。
  - Gmail 应用专用密码指引（`:55-76`）；“查看官方授权码获取入口” / “查看 Zoho 官方服务器配置”（`:730`）。
  - `SyncRangeField`：同步范围 30 / 90 / 365 / 全部（`:120, 744, 1100`）。
  - 自定义域名图标 → `get_domain_icon`。
- **状态**：提交中所有控件禁用；错误内联显示；5 个原生 select。
- **后端**：`list_provider_presets`、`discover_email_autoconfig`、`get_domain_icon`、`test_imap_connection`、`add_password_account`、`start_oauth_account`。

### 2.19 设置窗口 `SettingsModal.tsx`（2310 行）及子组件
- **打开入口**：
  - 侧栏齿轮；⌘/Ctrl+,（切换）。
  - 命令面板：“打开 waftmail 设置”，以及 8 个分页直达项（没有联系人和 Agent）。
  - 写信窗口 `requestSettings("ai")`。
  - 提取待办时 AI 未启用 → `ai`；AiReplyPopover → `ai` / `aiReply`；SecurityCard → `ai`；翻译失败 toast → `translation`；MailTodos → `aiTodos`；列表底栏或同步失败 toast“去处理”→ `accounts`。
- **`normalizeTab`**（`:247-264`）：`privacy` 归到 `reading`；`aiReply` / `aiTodos` 进入 AI 子页；未知值回到 `general`。Agent 页没有深链。
- **外观**：
  - 遮罩 z 220，`black/32` 加 `backdrop-blur-xs`。
  - 面板 820×590，最大高 86vh，圆角 18；左栏 196px；导航 pill `layoutId="settings-nav-pill"`（spring 520/38）；栏底文字“Waft · {0} 个账号”。
  - 标题栏 48px，带关闭按钮。
  - 内容区切换动画：opacity .92→1、y 4→0，0.14s。
- **关闭**：X、Esc、点击遮罩、⌘,。焦点由 Radix FocusScope 管理，关闭后归还给打开者（`ModalDialog.tsx:34-42`）。
- **10 个分页**（`:1113-1126`）：

| # | id | 图标 | 主要内容 |
|---|---|---|---|
| 1 | general“通用” | Sliders | 界面语言、外观主题、列表密度、打开即已读、新邮件通知、`NotificationPermissionRow`、刘海验证码（仅 mac）、程序坞未读角标（仅 mac，原生新增）、回复后归档、移至废纸篓前确认、关闭窗口后继续在后台收信、轻量模式（仅 mac）、开机自启、启动最小化 |
| 2 | accounts“账号” | User | 账号行（重新授权 / 更新密码 / 服务器与网络 / 立即同步 / 编辑资料 / 移除，移除前行内确认）、待核对同步操作（12 种动作标签）、添加邮箱账号、同步邮件范围、本地存储面板、WebDAV 卡片 |
| 3 | contacts“联系人” | Users | CSV 导入（5MB 上限、按 BOM 判断编码、严格解码、先预览）和导出 |
| 4 | reading“阅读” | Eye | 阻止远程图片、阻止跟踪器、AI 复核意见、深色调暗、文字大小（0.9 / 1 / 1.1 / 1.25，以及自定义值）及预览、旧版图片许可记录 |
| 5 | compose“撰写与签名” | PenLine | 撤销发送缓冲 0 / 5 / 10 秒；签名编辑器（按账号） |
| 6 | ai“AI 与安全” | Sparkles | SlidingTabs 切换“AI 模型 / 决策模型”。AI 模型：启用、复核意见、8 个服务商预设、地址、模型、密钥（粘贴、失焦、Enter 时自动测试）、测试、“仍然保存”、清除密钥；“AI 功能”导航到子页“AI 回复”和“待办提取”。决策模型：启用、补分拣、4 个服务卡片、接口类型、地址、模型、密钥、状态行（6 种 tone）、失败横幅加重试、4 个功能开关 |
| 7 | translation“翻译” | Languages | 默认目标语言（17 种或跟随界面）、自动翻译策略、5 个引擎（google / ai / deepl / microsoft / custom_llm）及各自字段、测试翻译、清除缓存 |
| 8 | shortcuts“快捷键” | Keyboard | 快捷键方案 select（modern / gmail），每个方案 15 行只读清单 |
| 9 | agent“Agent 访问” | Terminal | 仅当 macOS 且在 Tauri 中运行（`USES_DOCK=/^Mac/i`，`:202`）。授权邮箱、允许本机 Agent 访问、允许保存回复草稿、“复制接入说明” |
| 10 | about“关于” | Info | 版本号、“检查更新”（仅 `updater.supported` 时出现）、本地已索引邮件数、正文缓存大小、隐私声明 |

- **行内确认 / 流程面板（11 个）**：
  1. 清理本地存储确认
  2. 移除账号确认
  3. WebDAV 断开确认
  4. 自签证书审查 `CertificateReview`
  5. WebDAV 同步预览（冲突时两张 radio 卡片选择）
  6. 联系人导入预览
  7. 凭据同步：选择邮箱
  8. 凭据同步：备份（展示恢复密钥，须勾选“我已保存”）
  9. 凭据同步：解锁
  10. 凭据同步：恢复预览 / 结果
  11. 凭据同步：关闭
- **子组件**：
  - `SettingsRows.tsx`：Card、ToggleRow（Radix Switch 38×22，选中色 `#007AFF`）、SelectRow（原生 select，高 28）、NavRow。
  - `AccountPasswordForm.tsx`、`AiReplySettings.tsx`、`AiTodoSettings.tsx`、`DecisionSettings.tsx`、`ContactSettings.tsx`、`WebDavSettings.tsx`、`WebDavCredentialSettings.tsx`、`AgentAccessSettings.tsx`、`NotificationPermissionRow.tsx`、`KeyPageLink.tsx`、`motion/SlidingTabs.tsx`。
- **AI 子页**：左右方向滑动，进入 0.24s、退出 0.12s；用 `event.detail===0` 区分键盘与鼠标，分别恢复焦点；`PageArrival` 恢复滚动位置。
- **保存语义**：
  - 设置：即时保存，`updateSettings` 串行写队列，失败回滚并 toast“无法保存设置，请稍后重试”（`useWaftmailStore.ts:1830-1854`）。
  - AI 配置：即时保存。
  - 决策配置：串行队列。
  - 翻译配置：串行 `enqueue`，组件卸载时提交未确认的输入。
  - AI 回复设置、待办规则：400ms 防抖，卸载时提交。
- **`save_settings` 的后端副作用**（`src-tauri/src/commands.rs:1047-1078`）：应用开机自启、唤醒待办扫描、`apply_window_theme`、`tray::relabel`，macOS 上还有 `menu_bar::apply`。
- **后端**（只列设置独有的）：
  - 设置与图片许可：`get_settings`、`save_settings`、`list_allowed_image_senders`、`revoke_image_sender`、`get_cache_stats`。
  - AI 与决策：`get_ai_config`、`save_ai_config`、`test_ai_connection`、`get_decision_config`、`save_decision_config`、`test_decision_connection`、`decision_backfill`、`get_decision_status`、`decision_retry`。
  - 翻译：`get_translation_config`、`save_translation_config`、`test_translation_config`、`clear_translation_cache`。
  - 账号：`edit_account_profile`、`update_account_password`、`review_sync_ops`、`dismiss_review_op`、`retry_review_flag`、`account_removal_counts`、`remove_account`、`local_storage_info`、`clear_local_storage`、`sync_account`。
  - WebDAV：`webdav_*` 全部 16 个命令、`inspect_webdav_certificate`、`open_local_network_settings`。
  - 联系人：`preview_contact_import`、`import_contacts_csv`、`export_contacts_csv`。
  - Agent：`get_agent_access`、`save_agent_access`。
  - 通知与菜单栏：`notification_permission`、`request_notification_permission`、`open_notification_settings`、`menu_bar_icon_in_view`。
  - 事件：`waftmail://decision-backfill`、`decision-status`、`account-sync-changed`、`mail-credential-sync-changed`、`local-network-waiting`。

### 2.20 联系人、WebDAV、Agent 授权（都在设置窗口内）
- **联系人**（`ContactSettings.tsx`）：
  - 用隐藏的 `<input type=file accept=.csv>` 选择文件。
  - 预览文案“将导入 {0} 位，重复 {1} 位，无效 {2} 项”，再确认导入。
  - 导出后 toast“已保存到下载文件夹：{0}”，action“在文件夹中显示”。
- **WebDAV**（`WebDavSettings.tsx`）：
  - 常用服务 `<details>`：坚果云、Koofr、Nextcloud、群晖。
  - 表单使用 HTML 原生校验：url、required，同步密码 `minLength=12`。
  - 自签证书：靠**比对中文错误原文**触发，`WebDavSettings.tsx:14-15`。
  - macOS 本地网络权限等待：`waftmail://local-network-waiting`，按钮“打开隐私与安全性”。
  - 同步预览有 5 种动作，冲突时选择保留哪一版。
  - 断开连接。
- **凭据同步**（`WebDavCredentialSettings.tsx`）：步骤 select / backup / unlock / preview / result / disable。恢复密钥复制失败时，改为显示明文并全选。
- **Agent 访问**（`AgentAccessSettings.tsx`）：读取失败、未监听、就绪三种状态；复制的接入说明是一段多行 CLI 用法。

### 2.21 命令面板 / 搜索 `CommandPalette.tsx`（737 行）
- **外观**：自绘 overlay（不是 Radix Dialog），z 220，`max-w 580`，glass，遮罩 `black/30`，带 `data-ignore-keyboard`（`:522`）。使用 cmdk。
- **固定命令**（`:274-480`）：

| id | 文案 | 提示键 |
|---|---|---|
| compose | 撰写新邮件 | C |
| archive | 归档当前会话（有选中会话时） | E |
| star | 星标当前会话 / 取消星标 | S |
| move | 移动到… | — |
| snooze | 稍后处理… | L |
| flow | 进入逐封处理 | — |
| sync | 立即同步邮箱 | — |
| go-inbox / go-snoozed / go-sent | 收件箱 / 稍后处理 / 已发送 | — |
| tour | 新手引导 | — |
| account-all / account-{id} | 切换到 {0} | — |
| account-add | 添加新邮箱账号 | — |
| settings | 打开 waftmail 设置 | ⌘, |
| settings-{tab} ×8 | 设置：{0}（general、accounts、reading、compose、ai、translation、shortcuts、about） | — |
| move 子页：move-inbox / move-archive / move-{folderId} | 收件箱 / 归档邮件 / 文件夹路径 | — |

- **检索词**：每个命令带中英文和拼音首字母（例如 `szkjj`，`:160-167`）。匹配打分 4/3/2/1。
- **邮件搜索**：输入 120ms 防抖（`:242`），请求串行化 → `search_messages`，`limit 20`（`:224-229`）。另有“在全部账号中搜索”。搜索结果未返回前按 Enter 会记为 `pendingEnter`，结果到达后执行。
- **按键**：输入框有 IME 守卫（`:543`）；子页中输入为空时按 Backspace 返回根页（`:544`）；cmdk 内置 ↑/↓/Enter。
- **状态**：搜索中、无结果、已选中、子页。
- **风险**：没有焦点陷阱；cmdk 默认的 `vimBindings`（Ctrl+N/P/J/K 导航）在 Windows/Linux 上可能与全局 Ctrl+N（写信）冲突（推断，需实测）。

### 2.22 首次运行
见 2.1 的启动动画、首次运行状态机和新手引导。另外：
- 语言：首次运行时采用系统语言并写回设置（store 的 `adoptSettings`，`useWaftmailStore.ts:274-285`）。
- 示例数据：清除示例邮件时 toast“示例邮件已移除”（`forgetAccounts`）。demo 账号的 id 以 `demo` 开头，很多功能会跳过 demo 账号。

### 2.23 更新 UI：`useDesktopUpdater.ts` 与 `DesktopUpdateCard.tsx`
- **是否支持**：`desktop_update_target` 返回 `darwin-aarch64 | darwin-x86_64 | windows-x86_64 | null`，并且 updater 的 `pubkey` 必须非空。当前仓库的 pubkey 为空，所以本地构建不支持更新；正式发布构建由 `.github/workflows/release.yml` 的“Configure the signed updater artifacts”一步从仓库变量 `WAFT_UPDATER_PUBLIC_KEY` 写入 pubkey（变量为空时构建失败），并用 `TAURI_SIGNING_PRIVATE_KEY` 签名 `.app.tar.gz` / `-setup.exe`。原生版的 build.rs 读同一个 `tauri.conf.json`，并接受构建环境里的 `WAFT_UPDATER_PUBLIC_KEY`，做法相同。原生版的版本号跟桌面端一致（`apps/waftmail/Cargo.toml` = `tauri.conf.json` 的 `version`，由 `native/scripts/ci/check-version.sh` 和单元测试检查），所以不会把旧的 Tauri 版本当成更新；打包时用 `production-identity` 功能构建的版本沿用桌面端的标识、数据目录和钥匙串服务（见 `06-platform-ci.md` 第 9 节）。
- **检查**：启动 5s 后检查一次，之后每 60 分钟一次。check 超时 20s，download 超时 5min，没有进度回调。
- **toast**：“Waft 已是最新版本”、“更新已下载，可在侧栏重启更新”、“无法检查更新，请稍后重试”、“更新已安装，请在侧栏重启 Waft”。
- **重启更新**：
  1. 再 check 一次，确认服务端仍提供同一个包。
  2. `closeComposeWindows`（最多等 6s）。
  3. `reserve_desktop_update`（有活动进行中时返回 false）。
  4. `install()`。
  5. macOS 调用 `restart_after_update`。
  6. finally 中 `release_desktop_update`。
  - 安装期间根节点 `inert`。
- **侧栏卡片**：
  - 完整卡显示“发现新版 Waft {0}”、主按钮（重启更新 / 正在下载 / 重新下载 / 正在重启）、次按钮“稍后”或“前往下载”。
  - 点“稍后”后改为折叠形态：28px 图标按钮。
- **说明对话框**：`ModalDialog`，z 225。内容三选一：按 history 分组（新功能 / 改进 / 修复）、纯文本要点、发布页链接。

### 2.24 通知与 toast
- **系统通知**（原生，`src-tauri/src/mail_notifications.rs`）：
  - 只显示一句“你有新邮件。”（有 6 种语言），不含邮件或账号细节，因为可能出现在锁屏上。
  - 有 Waft 窗口处于焦点时不发（`in_use`）。
  - Windows 使用单独的发送器 `windows_sender.rs`。
  - 权限状态见 `NotificationPermissionRow`（7 种状态）。
- **toast**（sonner）：170 个调用点。主要类别：
  - 会话操作：`ACTION_LABELS` 共 13 种文案，加兜底“操作已完成”；`UNDO_ACTION` 中的动作提供“撤销”（`useWaftmailStore.ts:317-342`）。
  - 失败：“操作未完成：{0}” / “操作已保存，刷新邮箱失败”。
  - 舍弃草稿：8000ms，可撤销。
  - 移动：可撤销。全部已读：可撤销。
  - 同步：成功、失败（带“去处理”）。
  - 投递倒计时：`delivery:<id>`，每秒更新。
  - `toast.loading`：提取待办、保存多个附件。
  - 带 action 的：撤销、去处理、翻译设置、在访达/资源管理器/文件夹中显示。
- **有一个隐含契约**：只要页面上还有 loading 类型的 toast，主窗口就不会被释放（`pageAtRest.ts`，`[data-sonner-toast][data-type=loading]`）。

### 2.25 对话框与模态总表
| # | 名称 | 实现 | z | Esc | 焦点陷阱 | 触发 |
|---|---|---|---|---|---|---|
| 1 | 设置 | `ModalDialog`（Radix Dialog） | 220 | 有 | 有，并归还焦点 | 见 2.19 |
| 2 | 添加账号 | `ModalDialog` | 225 | 有 | 有 | 侧栏、命令面板、设置 |
| 3 | 重命名标签 | `ModalDialog` | 210 | 有（忙时不关） | 有 | 标签右键 |
| 4 | 安全详情 | `ModalDialog` | 230 | 有 | 有 | SecurityCard |
| 5 | 更新说明 | `ModalDialog` | 225 | 有 | 有 | 侧栏更新卡片 |
| 6 | 命令面板 | 自绘 overlay + cmdk | 220 | 有（`useHotkeys` Escape 链） | **无** | ⌘K、阅读器搜索胶囊 |
| 7 | 移到文件夹 | 自绘 overlay + combobox | 225 | 有 | 无（推断） | V 等 |
| 8 | 附件图片预览 | motion div | 230 | **无** | 无 | 点击可预览的附件 |
| 9 | 导出正文预览 | motion div | （与 8 同层） | **无** | 无 | “更多”→查看导出正文 |
| 10 | 自定义提醒时间 | 原生 `<dialog>` | top-layer | 有（cancel） | 原生 | 稍后 → 自定义 |
| 11 | `MailConfirmation` | 原生 `<dialog>.showModal()`，单例 | top-layer | 有 | 原生；默认聚焦取消按钮 | 9 种变体 |
| 12 | `window.confirm` | 浏览器原生 | — | — | — | 编辑投递结果未知的草稿 |
| — | 新手引导 | 自绘聚光灯 | 300 | 有 | 有（捕获阶段吞键） | 首次运行、命令面板 |
| — | 启动动画 | Canvas | 2147483646 | — | — | 首次运行 |

- `ModalDialog.tsx`（59 行）有 5 个调用方（1–5）。开场动画为 opacity 加 `scale .96 / y 8` 的 `SPRING_GENTLE`。**是否有退场动画不确定**：Radix Presence 可能立即卸载，需要实测。

### 2.26 菜单与弹层总表
| 类型 | 名称 | 文件 | 项 |
|---|---|---|---|
| 右键 | 会话行 | `MessageList.tsx:470-660` | 10 项，加子菜单“稍后提醒”“分类” |
| 右键 | 标签 / 文件夹 | `Sidebar.tsx` | 6 色、隐藏/恢复、重命名、删除 |
| 右键 | 正文链接 | `SandboxedEmailFrame.tsx` | 打开链接、复制链接地址 |
| 右键 | 正文选区 | `MailTextActions.tsx`（Popover，`role=menu`） | 复制、翻译、问 AI |
| 下拉 | 阅读器“更多” | `ThreadReader.tsx:1412-1649` | 13 项，加子菜单“移到” |
| 下拉 | 分类筛选 | `TriageChips.tsx` | 7 个分类，带计数 |
| 下拉 | 分类修正 | `TriageTag.tsx` | 待回复加 7 个分类 |
| 下拉 | 域名后缀 | `AddAccountModal.tsx:834` | 提供商的固定后缀 |
| 弹层 | 账号切换 | `Sidebar.tsx:449-583` | 全部邮箱、分组账号、添加 |
| 弹层 | 稍后提醒 | `SnoozePopover.tsx` | 5 个预设加自定义 |
| 弹层 | AI 回复 | `AiReplyPopover.tsx` | 见 2.14 |
| 弹层 | 收件人详情 | `MessageRecipients.tsx` | 分组列表 |
| 弹层 | 发件人 | `ComposeWindow.tsx:697-748` | 账号与别名 |
| 弹层 | 选区面板 | `MailTextActions.tsx` | 翻译 / 问 AI |
| 原生 | 托盘菜单（Win/Linux） | `src-tauri/src/tray.rs:150-163` | 打开 Waft、分隔线、退出 Waft |
| 原生 | 菜单栏菜单（mac 轻量模式） | `src-tauri/src/menu_bar.rs:234-268` | 未读数行、打开 Waft、写新邮件、退出 Waft |
| 原生 | macOS 应用菜单 | 代码中未自定义，即 Tauri 默认菜单（`tauri` 2 的 `Menu::default`，muda 预定义项，只有英文） | Waft（About Waft、Services、Hide Waft、Hide Others、Quit Waft）、File（Close Window）、Edit（Undo、Redo、Cut、Copy、Paste、Select All）、View（Toggle Full Screen）、Window（Minimize、Zoom、Close Window）、Help。原生按同样的菜单、标题和快捷键重建，编辑项把系统快捷键送进当前输入框和正文（native/apps/waftmail/src/system/menu.rs，`--demo system-menu`，tests/system_e2e.rs the_main_menu_is_the_shipping_apps）。编辑项按 WebKit 的规则启用：没有选中时只有“Select All”；正文有选中时可 Copy；输入框里可 Paste，选中文字后 Cut/Copy/Paste；写信正文输入后可 Undo，撤销后可 Redo（AppKit 菜单 `update` 经 gpui 补丁 `set_menu_validator`，tests/system_e2e.rs the_edit_menu_is_enabled_as_webkit_enables_it，本机 6 步全部一致）。⌘Q 先像关闭按钮一样关闭每个写信窗口、保存草稿，再退出（tests/system_e2e.rs quitting_keeps_what_was_just_typed_in_a_compose_window） |

- **Radix 菜单的通用行为**：方向键、Enter、Esc、→/← 进出子菜单、字母 typeahead、碰撞翻转。打开 160ms，关闭 110ms，`scale .95 / translateY -2`，背景 `blur 28 saturate 185%`。

### 2.27 Tooltip
- **Radix Tooltip**：延迟 380ms，`sideOffset 6`，弹出 140ms，z 230。很多 tooltip 会附带快捷键 kbd（`KeyCap`：Mac 显示 ⌘、⌫，其它平台显示 Ctrl+、Del）。
- **原生 `title`**：链接 href、AI 测试详情、分组 chip、WebDAV URL、颜色点、签名、更新图标、“设为默认语气”、“删除”、附件全名、追踪器 vendor 列表、分隔条说明等。
- **链接预览气泡**：不是 tooltip，固定在右下角，z 220。

### 2.28 原生实现的界面（不在 `src/`，在 `src-tauri/src/`）
| 界面 | 文件 | 现状要点 |
|---|---|---|
| 托盘图标（Win/Linux） | `tray.rs` | 菜单两项，文案有 6 种语言（`:47-57`）。tooltip 为“Waft”，有未读时为“Waft — 有未读邮件”（`:60-80`）。未读时在图标右下角画一个清晰的圆点（`unread_icon` `:240`，有像素级单测）。`show_main` 在主窗口页面已释放时会重建窗口（`:82-95`）。`closeToTray` 打开且存在返回途径时，关闭窗口改为隐藏（`hide_instead_of_closing` `:106`）；Linux 默认不开启 |
| 菜单栏模式 / 轻量模式（mac） | `menu_bar.rs`、`menu_bar/item.m` | 状态栏项显示 glyph 和未读数（0 不显示，超过 99 显示“99+”，`:14-20`）。菜单：未读数行、打开 Waft、写新邮件、退出。最后一个窗口关闭一段时间后才隐藏 Dock 图标；状态栏项被刘海挡住时保留 Dock 图标（`settle_dock` `:321`）。第一次隐藏 Dock 时在状态栏项下方弹气泡（`bubble_text` `:38-47`）。前端通过 `menu_bar_icon_in_view` 查询状态栏项是否可见 |
| 刘海验证码面板（mac） | `sign_in_notch.rs`、`sign_in_notch/notch.m`、`sign_in.rs` | 无边框、不激活应用的 NSPanel，从刘海处以 spring 动画长出黑色形状（没有刘海的屏幕从顶边长出）。内容高 68，耳角 12，底角 24；指针不在面板上时显示 15s。内容：发件人（11.5pt，60% 白），验证码（等宽数字 24pt，分组显示）或链接域名（16pt），胶囊按钮“复制 / 已复制”或“打开链接”。复制时使用 concealed 剪贴板类型，避免进入剪贴板管理器的历史。登录链接只在服务商 DMARC 或 DKIM 能为发件人担保时才提供“打开链接”。显示条件：`signInNotch` 开启，且没有 Waft 窗口在前台；否则按普通新邮件通知处理。调试用 `WAFT_QA_SIGN_IN_DIR` |
| 系统通知 | `mail_notifications.rs`、`mail_notifications/permission.{rs,m}`、`windows_sender.rs` | 见 2.24 |
| 右键路由 | `context_menu.rs` | macOS：NSEvent 本地监视器拦截右键和 Ctrl+点击，再用 `evaluateJavaScript("window.__waftContextMenu(x,y)")` 交给前端（`:9-104`）。Linux：WebKitGTK 的 `context-menu` 信号（`:109-`）。Windows：没有路由 |
| 主窗口释放 | `main_window.rs` | 隐藏 120s 后释放页面，时间可用 `WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS`（`:28`）覆盖。重新显示时重建窗口；设置 vibrancy |
| 写信窗口 | `compose_window.rs` | 见 2.16 |
| 开机自启 | `autostart.rs` | 由 `launchAtLogin` 驱动 |
| 单实例 | `lib.rs:170` | `tauri_plugin_single_instance`。第二次启动时推断为显示已有主窗口（回调细节没有逐行核对） |
| Windows 标题栏配色 | `windows_appearance.rs` | 与前端共用 `windowsPalette.json` |

### 2.29 主窗口释放与视图恢复
- **触发**：后端在主窗口隐藏 120s 后发出 `waftmail://release-main-window`。
- **前端判断**（`App.tsx:262`）：调用 `whatHoldsPage()`（`lib/releasedView.ts:117`）。以下 8 种情况会阻止释放：
  1. `listLoading`
  2. `overlayOpen`：DOM 中存在 dialog、menu、listbox、popper 或 `.fixed.inset-0`（`pageAtRest.ts:6-13`）
  3. `tourActive`
  4. `signingIn`
  5. `selectionCount`
  6. `working`：有 loading toast 或写操作进行中
  7. `updatePending`
  8. `typedText`：任何文本框或 contentEditable 里有未保存的文字
- **结果**：有阻止原因时调用 `keep_main_window(turn, reasons)`；否则调用 `release_main_window(view, turn)`，`view` 为 `ReleasedView` v1。
- **`ReleasedView` 字段**：viewMode、activeAccountId、activeFolderRole、activeFolderId、onlyUnread、hasAttachment、triageFilter、listLimit、selectedThreadId、todoSelection、searchMessageId、detachedSelection、flowIndex、flowHandledToday、showCompletedTodos、listScrollTop、readerScrollTop、translationTarget。
- **恢复**：启动时 `take_released_view` 取一次视图；`take_missed_events` 补发释放期间的事件。后端最多保留 50 条未送达的投递结果，超出时丢弃最旧的（`MISSED_LIMIT`，`main_window.rs:89`）；写信请求单独挂起。列表滚动位置只恢复一次；阅读器按 2.5 的轮询方式恢复。对应测试 `tests/browser/released-view.*`。
- **迁移决策点**：原生应用的内存占用远低于 WebView，可能不再需要“释放页面”。但“隐藏后瘦身”和“重新显示时保持原样”这两个用户可见的行为仍需保留，具体要在设计文档中定。
- **原生现状**：按桌面端做（用户决定）：隐藏 120s 后问主窗口有没有阻止原因（8 种，加“有写信窗口”），没有就交出 ReleasedView、关闭窗口、丢掉整个视图；Dock、托盘/菜单栏“打开 Waft”、第二次启动、点通知、写新邮件、Agent `draft open` 任一请求都会在原位置重建窗口，像冷启动一样读邮箱，再按 ReleasedView 恢复（列表滚动只恢复一次，阅读器位置和翻译按 2.5 恢复）。释放期间投递结果最多留 50 条，交给重建的窗口（同一条事件流，不丢不重）。见第 4 节“主窗口释放”行。

---

## 3. 键盘、焦点与交互细节

### 3.1 全局快捷键（`src/hooks/useHotkeys.ts`，270 行，在 window 上监听 keydown）
**守卫顺序**：
1. `MailConfirmation` 打开时，全部快捷键暂停（`:21`）。
2. 修饰键组合（命令面板、设置、添加账号打开时也有效）。
3. Escape 链。
4. 以下情况屏蔽单键：命令面板、设置、添加账号或 MovePicker 打开；焦点位于可编辑元素内（input、textarea、select、contentEditable、`role=textbox/combobox`）或 `[data-ignore-keyboard]` 内。
5. 仅在 `inList` 时有效：⌘A、Shift+↑/↓。
6. 带修饰键时直接 return。
7. C。
8. 待办视图下到此为止。
9. Flow 或列表分支。

| # | 键 | 方案 | 作用 | 上下文 |
|---|---|---|---|---|
| 1 | ⌘/Ctrl+K | 两套 | 切换命令面板 | 全局 |
| 2 | ⌘/Ctrl+N | 两套 | 写新邮件 | 全局 |
| 3 | ⌘/Ctrl+, | 两套 | 切换设置 | 全局 |
| 4 | ⌘/Ctrl+= 或 + | 两套 | `textZoom` +0.1（上限 1.4） | 全局 |
| 5 | ⌘/Ctrl+- | 两套 | `textZoom` −0.1（下限 0.8） | 全局 |
| 6 | ⌘/Ctrl+0 | 两套 | `textZoom` 复位为 1.0 | 全局 |
| 7 | Esc | 两套 | 依次关闭 MovePicker → 命令面板 → 添加账号 → 设置 → 清空多选 | 全局 |
| 8 | ⌘/Ctrl+A | 两套 | 全选已加载会话 | 列表 |
| 9 | Shift+↓ | 两套 | 向下扩展选区 | 列表 |
| 10 | Shift+↑ | 两套 | 向上扩展选区 | 列表 |
| 11 | ↓ / J | modern 两者都可；gmail 只认 J | 下一封 | 列表 |
| 12 | ↑ / K | modern 两者都可；gmail 只认 K | 上一封 | 列表 |
| 13 | X | 两套 | 勾选 / 取消当前会话 | 列表 |
| 14 | E | 两套 | 归档（Flow 中为 `stepFlow` 完成） | 列表、Flow |
| 15 | ⌫ / Delete | 两套 | 移至废纸篓、舍弃草稿或恢复 | 列表、Flow |
| 16 | S | 两套 | 星标切换 | 列表、Flow |
| 17 | U | modern | 已读 / 未读切换 | 列表、Flow |
| 18 | Shift+I | gmail | 标为未读 | 列表、Flow |
| 19 | T | 两套 | 派发 `waftmail:toggle-translate` | 列表、Flow |
| 20 | I | 两套 | 派发 `waftmail:ai-reply`（要求阅读器当前显示的就是选中会话） | 列表、Flow |
| 21 | L | 两套 | 稍后处理（`requestSnoozeChoices`，挂起 1.5s 等待按钮认领） | 列表、Flow |
| 22 | B | 两套 | 同 L | 列表、Flow |
| 23 | V | 两套 | 打开 MovePicker | 列表、Flow |
| 24 | R | 两套 | 回复 | 列表、Flow |
| 25 | F | 两套 | 转发 | 列表、Flow |
| 26 | Shift+R | 两套 | 全部回复 | 列表、Flow |
| 27 | A | gmail | 全部回复 | 列表、Flow |
| 28 | C | 两套 | 写新邮件（待办视图下也有效） | 列表、Flow、待办 |

- 设置的“快捷键”页展示的 15 行清单（`SettingsModal.tsx:1139-1174`）与上表一致。键名按平台显示：`PRIMARY_MODIFIER` 为 ⌘ 或 `Ctrl+`；`DELETE_KEY` 为 ⌫ 或 Del（`KeyCap.tsx:4-10`）。
- 待确认：Radix 在捕获阶段处理 Esc。关闭设置、菜单或弹层的同一次 Esc 可能继续冒泡，触发“清空多选”。`SnoozePopover` 专门 `stopPropagation` 了（`:109-110`），其它组件没有。

### 3.2 组件局部按键
| 位置 | 按键 | 行为 | IME 守卫 |
|---|---|---|---|
| 会话行 `MessageList.tsx:248` | Enter / Space | 打开会话 | — |
| `SnoozePopover.tsx:111-128` | 1–5、↑/↓、Home/End、Esc | 直选、移动、关闭（不清空多选） | — |
| `CustomSnoozeDialog.tsx:38` | Enter / Esc | 提交 / 取消；所有按键 stopPropagation | — |
| `MovePicker.tsx:207-214` | ↑/↓、Enter | 移动、确认 | 有 |
| 重命名对话框 `Sidebar.tsx:767-798` | Enter / Esc | 提交 / 关闭 | 无 |
| 拖放中 `lib/threadDrag.ts` | Esc | 取消拖动 | — |
| `CommandPalette.tsx:542-549, 597` | Backspace（空输入）、Enter、↑/↓（cmdk） | 返回根页、执行或 pendingEnter | 有 |
| `FirstRunTour.tsx:382-399` | Esc、→、←、Tab、Enter | 跳过、下一步、上一步、焦点循环、确认 | — |
| `ComposeWindow.tsx:671-672` | ⌘/Ctrl+Enter | 发送 | 有（`isComposing` 和 `keyCode 229`） |
| `RecipientField.tsx:87-100` | Enter、`,` `;` `，` `；`、Backspace | 提交地址、删除最后一个地址 | 有 |
| tiptap 编辑器 | ⌘B/I/U、⌘Z / ⇧⌘Z、列表快捷键等 | StarterKit 与扩展的默认键位（**推断**，代码中没有显式配置） | tiptap 自带 |
| `AddAccountModal.tsx:929-930` | Enter | 添加账号 | 无 |
| `AccountPasswordForm.tsx:112-118` | Esc、表单 Enter | 取消（Radix 可能同时关闭设置窗，见第 9 节）、提交 | 无 |
| 设置：AI 密钥、决策地址 / 模型 / 密钥、翻译字段 | Enter | 测试或提交 | **无** |
| `MailTodos` 添加行 | Enter / Esc | 添加 / 清空并失焦 | 无 |
| `MailTodos` 重命名 | Enter / Esc / 失焦 | 保存 / 取消 / 保存 | **无**（存在 IME 风险） |
| `MailTextActions` | ↑/↓、Home/End、Esc | 菜单移动、关闭并把焦点交回阅读器 | — |
| iframe 文档内（`SandboxedEmailFrame.tsx:473-486`） | ContextMenu 键、Shift+F10、T | 选区菜单、选区翻译 | 有 |
| 链接覆盖层 | Tab、Enter / Space | 聚焦链接、打开链接（`detail===0`） | — |
| `MailConfirmation` | Esc | 取消 | — |
| Radix 组件（Dialog、Dropdown、ContextMenu、Popover） | 方向键、Enter、Esc、typeahead | 默认行为 | — |
| 分隔条 | 双击 | 恢复默认列宽 | — |

### 3.3 焦点管理
- **store 焦点栈**：`setCommandOpen`、`setSettingsOpen`、`setAddAccountOpen` 打开时 `pushFocus`，关闭时 `popFocus`（`useWaftmailStore.ts:1682-1690`）。
- **`ModalDialog`**：记住打开前的焦点元素，关闭时归还（`:34-42`）。Radix FocusScope 负责焦点陷阱。
- **`MailConfirmation`**：默认聚焦取消按钮。
- **阅读器“更多”菜单**：`onCloseAutoFocus` 中，如果 MovePicker 已打开就不把焦点还给触发按钮，让 MovePicker 的搜索框保持焦点。
- **`SnoozePopover`**：用键盘打开时，关闭后焦点回到原处。
- **`MailTextActions`**：打开面板时聚焦面板；`closeAndFocus` 把焦点交回阅读器 section（`tabIndex=-1`）。
- **AI 子页**：键盘进入时聚焦 `[data-settings-back]`；返回时聚焦 `[data-ai-feature]`；焦点丢失时聚焦 `[data-ai-page]`。
- **进入 AI 设置页**：没有密钥时，下一帧聚焦密钥输入框（`SettingsModal.tsx:1106-1111`）。
- **输入框保焦**：`AccountPasswordForm`、待办添加行等在提交期间设为 `readOnly` 而不是 `disabled`，这样焦点不会丢失。
- **iframe 焦点问题**：焦点进入正文 iframe 后，按键不会冒泡到父窗口，全局单键快捷键很可能失效（推断）。
- **翻译按钮**：`onMouseDown` 时 `preventDefault`，以保留 iframe 中的选区。
- **安装更新时**：根节点设 `inert`，整页无法获得焦点。

### 3.4 拖放
- **会话拖到侧栏**（`lib/threadDrag.ts`）：
  - 用 pointer 事件模拟，移动超过 5px 才开始拖动。
  - ghost 预览跟随指针，偏移 (+14, +12)。
  - 命中规则：收件箱、归档、废纸篓和标签可以放入；高亮样式见 `Sidebar.tsx:67-68`。
  - Esc 取消；拖动结束后 350ms 内抑制点击事件。
  - 执行时调用 `mutate_threads`。
- **列宽分隔条**：mousedown 后拖动，见 1.4。
- **没有**的拖放：写信窗口拖入附件（只有粘贴图片）、把附件拖出到系统、外部文件拖入。

### 3.5 剪贴板
| 位置 | 内容 | 失败处理 |
|---|---|---|
| 发件人邮箱按钮 | email | toast |
| OTP 条、列表 OTP 卡、Flow OTP | 验证码（列表复制后 600ms 标为已读） | — |
| 拷贝邮件信息 | `"{主题}\n发件人: {name <email>}"` | — |
| 导出正文预览“复制源码” | 原始正文 | — |
| 链接右键“复制链接地址” | href | toast.error |
| 选区“复制”、AI 结果“复制结果” | 文本 | — |
| WebDAV 恢复密钥 | 密钥 | 改为显示明文并全选 |
| Agent 接入说明 | 多行文本 | toast“无法复制接入说明。” |
| 设置中的密钥框粘贴 | AI 和决策页拦截 `onPaste` 并立即测试；翻译页不拦截，`setTimeout` 后读取输入框 | — |
| 写信窗口粘贴 | 图片转为附件；收件人按分隔符拆分 | — |
| 刘海面板（原生） | 验证码，使用 concealed 类型 | — |

### 3.6 撤销
| 动作 | 时长 | 撤销实现 |
|---|---|---|
| archive、trash、read/unread、star/unstar、snooze | sonner 默认时长 | 反向执行 `mutate_threads(…, {silent:true})`（`UNDO_ACTION`，`useWaftmailStore.ts:333-342`） |
| 移动 | 默认 | `undoMove` 的 `returnTrip` |
| 全部已读 | 默认 | `restore_unread(messageIds)` |
| 舍弃草稿 | 8000ms | `save_draft` + `restore_messages` |
| 单封移入垃圾 | 7000ms | `undo_message_spam`；后端撤销期已过时提示“撤销期已结束…” |
| 一键退订后归档 | 默认 | `mutate_threads(unarchive)` |
| 定时投递 | `sendDelaySeconds`（0 / 5 / 10） | `undo_scheduled_delivery` |
| 设置：删除快捷回复或语气、恢复默认、清空待办规则 | 默认 | 写回原值 |
| 没有撤销的操作 | — | 移除待办、移除账号（只有事前确认）、断开 WebDAV、删除标签（只有事前确认） |
| 文本编辑撤销 | — | tiptap 自带的 history；原生 input 依赖 WebView |

### 3.7 IME
- **有守卫**（检查 `isComposing` 或 `keyCode===229`）：写信发送、`RecipientField`、`CommandPalette`、`MovePicker`、iframe 内按键。
- **没有守卫**：设置中所有 Enter 提交或测试的输入框、待办重命名和添加、标签重命名、添加账号的 Enter、`AccountPasswordForm`。用中文输入法按 Enter 选词时，可能会误触提交。
- **迁移建议**：GPUI 原生输入框统一提供 marked text 状态，所有 Enter 提交都检查该状态。是否修正上面的“没有守卫”需要产品确认。

### 3.8 滚动与滚动恢复
- **阅读器**：切换会话时 `scrollTop=0`；从待办或搜索进入时，源邮件滚到距顶部 8px；主窗口释放后按 2.5、2.29 恢复。
- **列表**：
  - 选中项跟随滚动，`scrollToIndex(align:auto)`，`scrollPadding` 6/14。
  - Shift 扩选时光标跟随（`MessageList.tsx:839-866`）。
  - 释放后恢复 `listScrollTop`，只恢复一次（`:851-857`）。
- **设置 AI 子页**：`PageArrival` 进入子页时滚到 0，返回时恢复之前的位置。
- **WebDAV 表单**：出现时 `scrollIntoView({block:"nearest"})`。
- **AI 流式输出框**：自动滚到底部。
- **滚动条**：`.waftmail-scroll` 宽 10px，thumb 用 3px 透明边框，hover 时变为 2px，最小高 32px。原生由 `native/apps/waftmail/src/scrollbar.rs` 绘制，所有面板共用：按住 thumb 拖动，点 thumb 上下的空白处翻 87.5% 屏（#126，`tests/layout_e2e.rs` 在邮件列表、正文和设置页各拖一次）。

### 3.9 列表虚拟化
- **只有 `MessageList` 做了虚拟化**（`@tanstack/react-virtual`）：
  - 行高不统一：分组头 26、list 行 54、card 行 84。
  - overscan 8；滚到最后 6 行内自动加载；分页 150 条（请求 151 条，用于判断是否还有更多）。
- **没有虚拟化**：阅读器（会话中的所有邮件都渲染，但折叠的卡片不加载正文）、MailTodos、Sidebar 标签树、命令面板（cmdk）、MovePicker。
- **迁移建议**：GPUI 的 `uniform_list` 不支持不等行高，应使用 `list()` 或自己实现。

---

## 4. 功能总表

> 状态列记录原生版的迁移进度（取值和统计见文首“原生迁移进度”一节）。“验证方式”优先引用现有测试：`tests/browser/*.test.mjs`（下文简写为 browser:名称）、`tests/unit/*.test.mjs`（unit:名称）、`tests/native/*.rs`。其余写手动步骤或截图对比。
> “—”表示不涉及后端。

### 4.1 外壳、启动、窗口

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 启动检查 | `main.tsx` `StartupGate` | 并行获取启动问题、释放视图、设置 | `get_startup_issue`、`take_released_view`、`get_settings` | 启动顺序；有问题时显示整页卡片 | 原生已完成 | 损坏数据库后启动；已验证：`Core::open_at_startup` 打不开数据目录或数据库时不进主窗口，显示同一张整页卡片（native/apps/waftmail/src/startup.rs）：标题、“{0}失败。{1}”（阶段与系统错误）、数据库路径（break-all，可选中复制，复制出的文字不带断行）、建议；文案 6 种语言与 React 同源，语言和主题按界面设置。tests/startup_e2e.rs：8192 字节垃圾数据库 → 中英文卡片和真实路径，数据库逐字节不变，目录里除 `waftmail.sqlite` 外只有原生单实例锁 `native-instance`、`native-instance.lock`（原生客户端会在数据目录里留下这两个文件，桌面版没有）；数据目录建不出来 → “查找本地邮件数据”阶段的卡片。截图对比（--demo startup-failure / startup-locate；WebKit 参考 native/ui-reference/startup.tsx 跑真实的 main.tsx）：浅色 zh-CN、zh-Hant、en、ja、fr、es 与深色 zh-CN、en 共 16 张 0.03–0.08% |
| 渲染异常兜底 | `AppErrorBoundary` | 整页提示加“重新加载” | — | GPUI 中对应 panic 或错误视图 | 原生已完成 | `startup.rs` `guard_render`：主窗口或写信窗口绘制时 panic，整个窗口换成同一张卡片（标题“界面渲染遇到异常”、等宽字体的错误信息、“重新加载”按钮），点“重新加载”重建视图。操作和 React 一样只有这一个。tests/startup_e2e.rs `a_window_that_fails_to_draw_shows_the_error_card_and_reloads`（`--demo render-error-check`，中英文；点按钮后窗口恢复绘制）通过。截图对比 scripts/compare-render-error.sh（WebKit 渲染 ui-reference/startup.tsx 的 render-error）：卡片在浅色中文、深色中文、浅色英文、深色英文下均为 0.00%；整窗依次为 0.08%、0.05%、0.08%、0.05%。另外 6 种语言的整窗对比（--demo render-error，--seed --select t01 --backdrop）：浅色 zh-CN、zh-Hant、en、ja、fr、es 与深色 zh-CN、en 共 8 张 0.03–0.08%，错误信息的断行与 WebKit 相同（break-all 只在字母、数字之间断开） |
| 主窗口外观 | `tauri.conf.json`、`main_window.rs` | 1280×820、最小 740×560、Overlay 标题栏、红绿灯 (16,28)、vibrancy Sidebar | — | GPUI 的 `WindowOptions`、`titlebar`、`traffic_light_position`，透明背景加 vibrancy | 原生已实现，未验证 | 截图对比；browser:main-titlebar；截图对比 main-window-*.webkit-vs-gpui.png 未覆盖红绿灯位置与 vibrancy |
| 窗口拖动区 | 各列 52px 头部 `data-tauri-drag-region="deep"` | 整块可拖，交互控件除外 | — | GPUI 拖动区域，排除按钮 | 原生已完成 | 手动拖动；已实现：`app/columns.rs` `drag_window`（按下移动窗口，双击按标题栏缩放）和 `keep_press`（拖动区里的按钮留住自己的按下）：侧栏头部（折叠按钮也排除了）、列表头部（同步邮箱、密度按钮也排除了；逐封处理原先已排除）；阅读器、待办、逐封处理的头部原先已排除按钮。已验证：tests/layout_e2e.rs（`--demo layout-e2e`，app/columns_e2e.rs，--seed-large 200 的隔离数据目录，点击、拖动和按键经窗口自己的事件分发与命中测试；2026-12-14 本机跑 1 次通过） 按列表标题和侧栏头部空白处各计一次窗口拖动，按同步邮箱、密度按钮、侧栏折叠按钮都不计、按钮照常生效。端到端的按下是合成的，只计数不真的移动窗口 |
| Windows 外观 | `windowsAppearance.ts`、`windows_appearance.rs` | CSS 变量加 DWM 标题栏颜色，两端共用 JSON | — | 继续共用 `windowsPalette.json` | 原生已完成 | 已实现：(1) `system/windows_appearance.rs`：按主题设置 DWM 的标题栏底色（属性 35）、标题文字（36）、边框（34）和深色标题栏（20），颜色读自 `windowsPalette.json`；主窗口和写信窗口每换一次主题设置一次。(2) 窗口不透明；整窗、侧栏、列表、正文用同一个底色（`theme.rs` `for_platform`），选中行 #EAF0FC / #22242C。(3) 阅读器工具栏不再半透明（`reader.rs`）。(4) 侧栏头部的账号按钮和折叠按钮在同一行，高 52px（`sidebar.rs`）。(5) 搜索胶囊的快捷键显示 Ctrl+K。验证：单元测试 `the_palette_is_the_desktops`、`colours_go_to_dwm_as_colorrefs` 通过；DWM 代码用 1.100.1 的 x86_64-pc-windows-msvc 标准库单独做过类型检查。整个 crate 无法在本机交叉检查，因为 ring 需要 Windows 的 C 头文件。CI 截图核对（run 49266508162，windows-2025 runner，smoke-windows.ps1 的 main-window 和 dark-en 两张 .screen.png，逐像素取色）：标题栏底色浅色 (248,249,251)、深色 (23,24,28)，标题文字最深/最浅像素 (24,24,28) / (236,238,242)，1px 窗口边框 (222,225,232) / (52,54,63)，均与 `windowsPalette.json` 完全一致；侧栏、列表、正文底色都等于标题栏底色；选中行 (234,240,252) / (34,36,44)，即 #EAF0FC / #22242C；侧栏头部账号按钮与折叠按钮同一行。写信窗口（text-menu-rich）的标题栏也随深色主题变深。DWM 的 Mica 等背景材质桌面端没有用，原生同样不用 |
| Linux 外观 | `data-window-platform=linux` | 侧栏不透明；`closeToTray` 默认关闭 | — | cfg 分支 | 原生已完成 | 侧栏不透明（#EFF1F5 / #1D1F24），窗口底色取列表底色（`theme.rs` `for_platform`）。用系统标题栏。侧栏头部是与 Windows 相同的一行布局。`closeToTray` 的默认值由共用的 `models.rs` 决定，Linux 为关闭。CI 截图核对（run 49266508162，ubuntu runner 的 Xvfb + Openbox，smoke-linux.sh 的 main-window 和 dark-en，逐像素取色）：侧栏 (239,241,245) / (29,31,36)，列表 (246,247,249) / (18,19,22)，正文 (255,255,255) / (23,24,28)，与 index.css 的 `--waftmail-sidebar`、`--waftmail-list-bg`、`--waftmail-paper` 一致；标题栏是窗口管理器自己的；侧栏头部为一行；搜索胶囊显示 Ctrl+K |
| 布局三栏与分隔条 | `App.tsx:446-466` | 304–(100%−440)，默认 368，双击复位，持久化到 `waftmail.layout.v1` | — | 可拖动的 splitter，并迁移已存的宽度 | 原生已完成 | 拖动、双击、重启后检查；已实现：`app/columns.rs` 分隔条（8px 宽盖在接缝上，2×32 线 border-strong，悬停显示，拖动时 56px 高、强调色，150ms 过渡；光标 ew-resize；title 用应用的 tooltip 画），拖动时列表宽度跟随指针（304 到给阅读器留 440 为止，取整），松开写入 `ui.layout.v1` 的 `listWidth`（保留其它键，`layout_memory.rs` `save_list_width`）；双击回到 368 并在 200ms 内缓动过去；启动时读回（桌面版的 `waftmail.layout.v1` 由 web_storage.rs 迁移）。已验证：单测 `columns::tests`、`layout_memory::tests`；tests/layout_e2e.rs（`--demo layout-e2e`，app/columns_e2e.rs，--seed-large 200 的隔离数据目录，点击、拖动和按键经窗口自己的事件分发与命中测试；2026-12-14 本机跑 1 次通过）：拖 60px 得 428 且线变长变色并保存，拖过头得 620，双击中途 413.5、最终 368 并保存；留下 400 后第二次启动同一数据目录，列表 400 |
| 窄屏单栏 | `App.tsx:399-425` | <964 时列表或阅读器二选一，带滑入动画 | — | 响应式布局 | 原生已完成 | 把窗口缩窄；已验证：`app/layout.rs`（`Viewport`、`Presence`、`render_inbox`）窗口宽度小于 964 时只显示列表或阅读器，没有打开的会话时显示列表。e2e `tests/multiselect_e2e.rs` 把窗口依次缩到 1280→963→740→600：963 为单栏、列表 743px；740 时侧栏折叠、列表 648px；600 时列表 508px；回到 1280 恢复双栏、列表 368px（2026-12-14 本机构建通道连续 3 次通过，每次约 7s）。截图对比（`scripts/compare-multiselect.sh`，WebKit 参考与原生窗口，每个宽度分打开 t01 和不打开两种，浅色/深色 × 中文/英文）：1280 全图 0.10–0.20%；963 全图 0.11–0.20%（8 组中的 7 组；打开 t01 的浅色中文那张截到阅读器向下滚动了约 200px，为 10.43%，只出现过一次：那张图上覆盖式滚动条可见，说明截图前刚有过真实滚动；复查时屏幕上连续 20 次（WAFT_MOTION_TRACE 记录阅读区滚动位置和滚轮事件）和无窗口 20 次都是滚动位置 0、没有滚轮事件、阅读区差异 0.06%，判断为共享屏幕上的外部输入，不是原生的问题）；800 全图 0.12–0.23%（顶栏 ≤0.75%，差异主要在搜索图标颜色）；740 全图 0.15–0.27%，侧栏 0.12–0.23%；640 全图 0.17–0.31%，侧栏 0.12–0.23%。原来 963 截出来是 964 宽（窗口居中在半个点上，1x 屏幕上 AppKit 多给一像素，越过断点），已改为整数点居中（main.rs）。并排图：screenshots/narrow-*.png。窄屏打开会话时阅读器首帧慢（屏幕上从 render 到首帧画完 114–132ms）：`sample`（1ms，3 次）显示正文首帧绘制的 57–58 个样本里 46–49 个在 mail-view `FontMap::resolve_uncached` → GPUI `TextSystem::resolve_font` → CoreText 按名称找字体族（含与 fontd 的 XPC 往返），WAFT_NATIVE_FONT_DEBUG 显示 t01 首帧要解析 7 个字体（PingFang SC ×2、Helvetica Neue、System Font ×2、STIX Two Math、Menlo），Blitz 生成场景只要 0.2ms，下一帧不到 1ms。已加后台预加载这些字体族（`app/layout.rs` `warm_reader_fonts`，另一位助手在继续改进），屏幕上实测首帧绘制从 81–84ms 降到 65–71ms，但从 render 算起的总时间没有缩短（127–134ms 对 114–132ms）；剩下的时间在每个字体的变体创建和度量探测上，需要在 mail-view 里把字体映射提前到后台做 |
| 侧栏自动折叠 | `setViewportWidth` | ≤740 强制折叠，不持久化 | — | — | 原生已完成 | 缩窄到 740；已验证：`layout.rs` `note_viewport` 与 `setViewportWidth` 相同：宽度变到 ≤740 时强制折叠，不写入设置；变宽后保持当时的折叠状态；以 ≤740 的宽度启动时不折叠（单元测试 `the_sidebar_folds_when_the_window_is_made_740_or_narrower_but_not_when_it_starts_so`）。e2e 在 740、600 时折叠，回到 1280 仍折叠。macOS 折叠后的侧栏头部改为 index.css 的 52px 空行、32px 切换按钮、8px 间距（`sidebar.rs`；之前切换按钮压在红绿灯上，740/640 截图侧栏区域差异 1.99–2.14%，改后 0.12–0.23%），账号弹层也相应从 124px 处展开（单元测试） |
| 视图模式切换动画 | `App.tsx` | inbox / flow 切换 160ms y±4 | — | 交叉淡入淡出 | 原生已完成 | 录屏；已验证：`flow.rs` `render_panes`（逐封处理助手实现）：旧视图 160ms 淡出并上移 4px，然后新视图从下方 4px 淡入 160ms。逐帧记录对比（ui-reference `motion-list` 的 flow-in / flow-out 与原生 `--demo motion-list`，`WAFT_MOTION_TRACE`）：两段各 160ms，曲线一致，原生约早一帧；WebKit 里 y 比透明度晚约一帧开始（透明度走 WAAPI，y 走 JS），原生两者同步，所以退出段 y 最多差约 2.6px。减少动态效果时 y 直接到位，透明度照常淡入淡出（WebKit 同样如此） |
| 减少动态效果 | `MotionConfig reducedMotion="user"` | 所有 motion 遵从系统设置 | — | 读取系统 reduce motion | 原生已完成 | 打开系统设置后录屏；已验证：`motion.rs` `reduced_motion()` 读取 macOS「减少动态效果」（`NSWorkspace accessibilityDisplayShouldReduceMotion`，启动时和窗口回到前台时重新读取），测试用 `WAFT_REDUCE_MOTION=0/1` 注入，不改系统设置。和 framer-motion `reducedMotion="user"` 相同：位置、尺寸、缩放（motion 的 `positionalKeys`，含 height）直接到终值，透明度、margin 仍然动画（单元测试 `reduce_motion_puts_positions_at_once_and_lets_opacity_move` 等）。逐帧对比 WebKit（ui-reference `motion-list-reduced`，`matchMedia` 报告减少动态效果）：批量栏高度一帧到 36px、margin 和透明度走 160ms；头像缩放直接到位、透明度照常；窄屏面板 x 直接到位、透明度照常；视图切换 y 直接到位——与 WebKit 一致。系统一侧三个平台都已读取：macOS 如上；Windows 读 `SPI_GETCLIENTAREAANIMATION`（WebView2 的 `prefers-reduced-motion` 也读它）；Linux 读 GNOME `enable-animations`（motion.rs `system_reduce_motion`，Win/Linux 用 check-cross 做过类型检查，未在 Win/Linux 上运行）。原生缺（不在系统模块）：app 里 25 个文件约 50 处 `Animation::new`，24 个文件都引用了 motion 的减少动态效果判断，唯一完全没引用的是 app/reader.rs 工具栏玻璃淡入淡出（React 下 CSS 过渡 0.01ms，应直接到终值），交给阅读器助手。全应用排查（2026-12-14）：原生共 65 处动画，逐处对照 React（framer `positionalKeys` 跳到终值、透明度和颜色照常；index.css 的 `prefers-reduced-motion` 规则让所有 CSS 动画和 transition 立即结束，转圈和脉冲停在原样；sonner 关闭过渡），19 处原本一致，46 处不一致，已全部改正：加载转圈（`spinner()` 及各处 loader）静止；脉冲、骨架、光标、闪光文字静止；菜单、弹层、模态的位移和缩放直接到位、透明度照常（`Spring::fading()`）；`Reveal` 高度直接到位；逐封处理卡片进出场、计数数字、待办行、分类徽章、设置页切换、引导按钮和导览光圈的位移直接到位；toast 进出不过渡；复制按钮“复制”缩放直接到位。新增单元测试 `under_reduce_motion_the_values_fade_without_moving`（计数数字）、安全详情与更新说明的 `under_reduce_motion_the_panel_fades_in_without_rising`、头像按下在减少动态时直接到位（`a_held_avatar_eases_to_95_percent_and_back_over_150ms`），测试通道全部通过。原生缺：上述 46 处修改只按代码对照和单元测试确认，没有逐一录屏 |
| 文字缩放 | ⌘= / ⌘- / ⌘0 | 0.8–1.4，步长 0.1，影响正文字号 | `save_settings` | 全局 action | 原生已实现，未验证 | 快捷键加设置页显示；已验证：--demo settings-e2e 端到端（sqlite3 核对，未知字段保留）按下 ⌘= ⌘- ⌘0 ⌘= 依次得到 1.4、1.3、1、1.1 并写入；单测 text_size_keys_step_a_tenth_within_bounds。未验证：正文字号变化没有截图对比 |
| 主题 | 侧栏循环按钮、设置 | system / light / dark；`waftmail.theme` 缓存首帧主题，防止闪烁 | `save_settings`（`apply_window_theme`） | 跟随系统外观 | 原生已完成 | 切换系统外观；已验证：--demo settings-e2e 端到端（sqlite3 核对，未知字段保留）设置页改为深色后写入 theme=dark 并立即变暗；不带 --theme 重启后按存储的主题打开（截图） |
| 数据变更刷新 | `App.tsx` | `waftmail://data-changed` 70ms 防抖，批量刷新 | `waftmail://data-changed` | 后端变成进程内通道 | 原生已完成 | 同步时观察；已验证：--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录）中列表只靠 data-changed 填充，发出的回复、标签改名和删除随后出现在列表和侧栏；--demo list-e2e（tests/list_paging_e2e.rs，--seed-large 2000 的隔离数据目录，每一步与 core.list_threads 按同样条件整读的前 N 个逐条比对）：已加载 3 页（450 封）时，只涉及一封会话的变更只重读那一行（refreshThreads 的 canPatch），整个账号的变更按 listLimit 整读（读 limit+1 判断还有没有更多），两种情况下已加载的页数、打开的会话和滚动位置（logical_scroll_top）都保持；别处归档的会话随刷新消失；未读筛选下刚打开、刷新后不再符合的会话保持打开（detachedSelection）。已实现（app/list.rs）：70ms 防抖；按 refreshAll 只刷新受影响的部分（账号、文件夹计数、列表），列表读取在后台线程，作用域或版本已变的结果丢弃；打开的会话有变化时重新载入；当前标签消失时回到收件箱，当前账号消失时回到统一视图（这两条没有端到端） |
| 隐藏后瘦身 | `visibilitychange` | 隐藏 15s 后清理缓存并 `trim_memory` | `trim_memory` | 隐藏 15s 后在后台线程调用 `Core::trim_memory`（桌面端 `trim_memory` 的 `PRAGMA shrink_memory`），重新显示则取消（src/system/release.rs）；120s 后整个主窗口释放（见“主窗口释放”），视图里的缓存随之全部放掉 | 原生部分完成 | 内存曲线；已验证（原生）：隐藏 15s 后裁剪一次，测试等裁剪真的发生（最多 60s），不按固定时间判断（tests/system_e2e.rs the_hidden_window_is_let_go_and_built_again_as_it_was）；15s 瘦身时数据库裁剪后再把分配器的空闲页还给系统（src/system/memory.rs `give_back_free_pages`，单测 free_pages_go_back_and_the_heap_still_works）；120s 释放后另清深色 HTML 缓存、GPUI 图片与字形缓存并归还空闲页（见“主窗口释放”行）。本机内存（footprint，`--demo system-release-probe`，12-14 18:27，打开过 20 封 / 1 封）：显示 127 / 84 MB，隐藏 125 / 82，释放后 106 / 70，重建 121 / 86（显示时的基线比上一轮 102 / 82 高，来自其他改动）。目标“不高于桌面端 65 MB”没有达到。按分配栈（MallocStackLogging=lite + malloc_history）看释放后剩下的堆：没有大的应用级缓存，主要是 CoreText 字体对象（释放后仍有 3,101 个 NSCTFont、1,999 个 TFPFont，约 15 MB，来自 vendored gpui_platform_apple 文字系统与 mail-html 的字体模板，不在本模块）、惰性编译的正则约 5 MB、Dock 图标约 4 MB 和 GPUI / Metal 的固定开销。2026-12-14 已补齐 15 秒时的前端清理。只保留正在看的会话详情和正文，释放其他已排版邮件、深色 HTML，取消预读，阻止清理前发出的详情读取重新填充缓存。list_paging_e2e 覆盖读取期间清理和恢复，system_e2e 覆盖隐藏、释放、重建。上文的 65 MB 目标仍待单独验收。 |
| Toaster | `App.tsx:486-496` | 右下角、richColors、关闭按钮、圆角 12、字号 12.5 | — | 自建 toast 栈（堆叠、action、loading、可更新的 id） | 原生已完成 | 截图；已验证：颜色与缓动单测（app/toast.rs）；按 id 原地更新（撤销发送倒计时，--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录） 核对）；loading 状态（sonner 的 12 根转动条，1.2 s 一圈，逐根延迟 0.1 s 渐隐到 0.15）：相位单测，0.3 s 时刻与 React 截图对比 toast 区 0.29%（转动条小区域 9.0%：WebKit 把每根条落在整像素列上，原生按亚像素抗锯齿）。转发准备原附件、提取待办用 loading；计时暂停（2026-12-14）：同 sonner 2.0.8，鼠标在栈上或窗口不可见时暂停（`visibilitychange`，即 `document.hidden`），恢复后按暂停前剩下的时间继续（`remainingTime`），暂停中弹出的 toast 等到恢复才开始计时；窗口不可见取 GPUI 的 `WindowVisibility`（macOS 最小化、隐藏或被完全遮住，Windows 最小化或隐藏，与 WKWebView / WebView2 的 hidden 一致）；单测 src/deadline.rs `a_countdown_keeps_what_was_left_through_a_pause`、`a_countdown_begun_in_a_pause_waits_with_all_its_time`；按下 toast 栈（sonner 的 `interacting`：在栈上 pointerdown 置位，只有在栈上 pointerup 才清除；按住时移出不收起）也暂停；最后一个 toast 离开时清掉悬停 / 按下状态（sonner 剩一个或没有 toast 时重置 `expanded`）；写信窗口的 React 也是同一个 sonner `<Toaster>`（ComposeWindow.tsx:142），原生写信窗口的 toast 现在同样在悬停、按下、窗口不可见时暂停，悬停时同主窗口一样展开（每个间隔 14px，同一条 400ms 缓动，后面的 toast 内容和关闭按钮随展开淡入）；暂停的这些交互没有端到端测试 |
| 全局确认框 | `MailConfirmation` | 原生 dialog，单例，打开时快捷键暂停，替换 bidi 和零宽字符 | — | 原生模态，并保留字符替换逻辑 | 原生已完成 | browser:security-localization；已验证：垃圾邮件确认框截图对比（`scripts/compare-security.sh … security-danger-spam`：0.14–0.30%，确认按钮的文字按 <button> 垂直居中，修正前原生的“移入垃圾邮件”比 React 高 1px）；--demo drafts-trash 端到端出现舍弃草稿/移至废纸篓确认 |
| 右键宿主桥 | `desktopContextMenu.ts`、`context_menu.rs` | 屏蔽原生右键菜单；macOS 合成 contextmenu 事件 | `window.__waftContextMenu` | GPUI 原生右键事件，不再需要桥 | 原生已完成 | `text_menu.rs` 和 `text_menu.m`：在输入框（`TextInput`）、设置页输入框（`Field`）或写信正文（富文本编辑器）里右键，会弹出 WebKit 的编辑菜单。菜单项、启用状态和勾选状态逐项对照 WKWebView 的实测结果（`willOpenMenu:withEvent:`），包括查询、翻译、用搜索引擎搜索、剪切、拷贝、粘贴、拼写和语法、替换、变换、字体、语音、段落方向、选择方向、共享。字体菜单里的粗体、斜体、下划线只在正文里可用，并按选区勾选。右键前先选中 WebKit 会选中的内容：一个单词（中文按 ICU 词典分词，如“你好”“世界”）、一串空格或一个标点。点在已有选区内则保留选区；点在文字之后时，输入框选中最后一个词，正文只放光标；密码框全选。验证：单元测试 `text_menu::tests` 通过；crates/rich-text/tests/text_menu.rs 通过（正文大小写变换后各段格式和选区保留）；tests/text_menu_e2e.rs 在命令面板输入框和写信正文上逐步右键，核对菜单与 WebKit 一致，核对变换、剪切、粘贴、粗体之后的文字和选区，并确认“共享…”能打开系统共享面板。Windows 和 Linux 的菜单见下一行“Windows 和 Linux 文本菜单”；拼写和替换见“拼写检查与替换”。“自动填充”和“服务”两项由 AppKit 在显示菜单时追加（`willOpenMenu` 和 `NSMenuDidBeginTracking` 时的菜单对象里都没有，只在显示出来的菜单里有）：`text_menu_services.m` 和 `text_menu/services.rs` 给 GPUI 的视图类补上 `validRequestorForSendType:returnType:`、`writeSelectionToPasteboard:types:`、`readSelectionFromPasteboard:`，并注册纯文本服务类型；菜单打开期间把选中文字交给“服务”（密码框和没有选区时不提供，与 WebKit 相同），服务返回的文字替换选区（这一条未实测）。“自动填充”由 AppKit 按输入焦点自行追加，不需要代码。验证：`WAFT_TEXT_MENU_DUMP=3` 让菜单停留 3 秒，截下实际显示的菜单。命令面板输入框选中“world”、写信正文选中“hello”时，原生菜单末尾都是“共享…”、分隔线、“自动填充 ▸”、“服务 ▸”，与 WKWebView 在 `<input>` 和 `<textarea>` 上选中文字时的截图逐项一致。WKWebView 的密码框和空输入框只有“自动填充”，没有“服务”（原生这两种情形未截图）。“服务”子菜单的内容未逐项对照 |
| Windows 和 Linux 文本菜单 | `desktopContextMenu.ts` 对可编辑目标不拦截右键，由 WebView2 / WebKitGTK 显示自带菜单 | WebView2（Chromium `RenderViewContextMenu`）：表情符号 Win+.、撤消、重做、剪切、复制、粘贴、粘贴为纯文本、全选；WebKitGTK（`ContextMenuController`）：剪切、复制、粘贴、[富文本：粘贴为纯文本]、删除、全选、插入表情符号、[富文本：字体 ▸ 粗体/斜体/下划线/边框]、插入 Unicode 控制字符 ▸ 10 项（密码框无后两组） | — | 各平台原生弹出菜单 | 原生部分完成 | `text_menu.rs` `webview2_entries` / `gtk_entries`：菜单项、顺序、助记符、快捷键（Chromium `GetAcceleratorForCommandId`）、中英文文案（Chromium generated_resources/ui_strings 的 zh-CN xtb，WebKitGTK zh_CN.po）和启用规则逐项照引擎源码；右键只移动光标（点在选区内则保留选区），不像 macOS 那样选词。Windows 用 Win32 `TrackPopupMenuEx`（`text_menu/win32.rs`，表情符号项发送 Win+. 打开系统面板）；Linux 用 GTK 3 `GtkMenu` 挂在 X11 窗口上（`text_menu/gtk_menu.rs`）。TextInput、设置 Field、写信正文都接上了。验证：单元测试 `webview2s_menu_for_a_text_field`、`webkitgtks_menu_for_a_text_field_and_rich_text`、`titles_lose_their_marks_and_paths_find_items`、`a_secondary_press_elsewhere_moves_the_caret` 通过；tests/text_menu_engine_e2e.rs 在 macOS 上用 `WAFT_TEXT_MENU_ENGINE=webview2` / `gtk` 生成两种菜单并逐项选择，核对文字和选区（Windows、Linux CI 上用系统自身的引擎）；Windows 模块在本机临时改 cfg 做类型检查，GTK 模块对 x86_64-unknown-linux-gnu 做了 cargo check。CI 截图 `text-menu`、`text-menu-rich`（smoke-linux.sh / smoke-windows.ps1，看 .screen.png）在 run 49266508162 中与下面的描述逐项一致：命令面板输入框里 “hello world” 全选，其上弹出系统菜单——Windows：表情符号 Win+.、分隔线、撤消 Ctrl+Z（灰）、重做 Ctrl+Shift+Z（灰）、分隔线、剪切 Ctrl+X、复制 Ctrl+C、粘贴 Ctrl+V、粘贴为纯文本 Ctrl+Shift+V、全选 Ctrl+A（英文系统为英文）；Linux：Cut、Copy、Paste、Delete、分隔线、Select All、Insert Emoji、分隔线、Insert Unicode Control Character ▸；rich 版是写信正文里加粗的 “hello world”，Linux 多出 Paste As Plain Text 和 Font ▸。同一次 run 里 tests/text_menu_engine_e2e.rs 在 Windows 和 Linux runner 上用系统自身的引擎通过（两个结果文件的失败列表里没有它）。缺：Wayland 下不弹菜单；Linux 的插入表情符号无动作（GTK 3 的表情选择器不公开）；WebView2 的拼写子菜单和波浪线未做；Edge 闭源，WebView2 的文案按 Chromium，未在真机核对；TextInput 和 Field 没有撤销历史，撤消/重做在那里始终灰；只有中文和英文文案 |
| 拼写检查与替换 | WKWebView 的连续拼写检查；React 只给机器文本类字段设 `spellCheck={false}`（`MACHINE_TEXT`、密钥、收件人、密码等），写信正文和主题保持开启 | WebKit 默认不开“键入时检查拼写”；开启后离开一个词才检查并画红点；右键错词时菜单顶部是候选词、忽略拼写、学习拼写；智能引号、破折号、文本替换按系统键盘设置在输入时替换；不自动更正 | — | NSSpellChecker | 原生部分完成 | `spelling.rs`：TextInput、设置 Field、写信正文按 WebKit 的规则检查（同样的字段开启、密码框不检查）；红点的大小、间距、个数、居中和纵向位置按 WebKit 的 TextBoxPainter 公式，颜色浅色红 75%、深色粉 85%（单元测试按 WebKit 实测数值核对）；菜单里的候选词、忽略拼写、学习拼写、拼写和语法、替换的勾选都起作用，并像 WebKit 一样存在应用自己的偏好里。验证：单元测试 `spelling::tests` 8 项通过；tests/spelling_e2e.rs（--demo spelling-e2e）逐字输入：主题 `say "hi" -- it's x--y wrold ` 变为弯引号和破折号，wrold 加红点；右键菜单首项含 world，接着是忽略拼写、学习拼写；忽略后红点消失；正文同样替换和标记；从菜单关闭“键入时检查拼写”后红点全部消失、新输入不再标记，重新打开后离开词时才标记。红点几何按 CSS 像素计算，与屏幕倍数无关：WebKit 1 倍屏截图里 12.5、13、14、15、20px 的点距为 2.81、2.96、3.17、3.42、4.59px，与公式（字号 × 0.22704）的 2.84、2.95、3.18、3.41、4.54 一致；原生 1 倍屏 13px 主题下 12 个点、点距 3.00（2026-12-14 窗口截图实测）。缺：智能链接、智能拷贝粘贴；拼写面板的“更改”“查找下一个”；语法检查（绿色标记）；关闭连续检查时“立即检查文稿”的标记；Windows 和 Linux 不做拼写检查（WebView2 有自己的检查，WebKitGTK 默认关闭） |
| 单实例 | `lib.rs:170` | 第二次启动时唤起已有窗口（推断） | — | 原生单实例锁 | 原生已完成 | 连续启动两次；已验证（原生）：按数据目录加锁（`native-instance.lock`）、回环端口加口令交接，第二次启动把前一个窗口唤到前台后退出，前一个在后台时也能唤回；拒绝 `app.waftmail*` 目录，不会和正式版互相唤起（src/system/single_instance.rs 单测 2 个，tests/system_e2e.rs a_second_launch_on_the_same_data_directory_hands_over_to_the_first） |
| 主窗口大小与位置 | `main_window.rs`（`Frame`） | 桌面端只在运行期间记住（释放后重建时放回原处），重启后回到 1280×820 居中 | — | 原生改进（用户认可，不算差距）：跨启动记住大小与位置（`ui.native.window.main.frame`），所在屏幕已不在或窗口越出屏幕时放回可见屏幕，屏幕不在时居中 | 原生已完成 | 重启应用、拔掉外接屏；已验证（原生）：src/system/window.rs 单测 5 个（读回、留在原屏、部分越界移回、过大缩小、屏幕不在时居中），tests/system_e2e.rs the_window_opens_where_it_was_on_a_screen_that_is_there（含保存在两个像素之间的位置：1x 屏幕上 AppKit 会把这样的窗口向外扩到整像素，多出 1pt，打开后按记住的大小放回，见 `keep_asked_size`；本机用一个不显示的 NSWindow 按 gpui_platform_macos 的方式核对过：1x 屏幕上 (100.5, 200.5) 1000×700 建出来是 1001×701，setContentSize 后回到 1000×700。本机经 scripts/e2e.sh 跑过：保存 (100.5, 200.5) 1000×700，打开后为 100 201 1000 700；`--size 1281x821` 居中（中心落在半点上）打开为 320 145 1281 821，大小与要的一致）；CI 的 macOS（Intel 和 Apple silicon）第一次居中打开得到 1280×821：原因是居中位置落在半点上（运行器可见区域高度为奇数，HEAD 里没有取整），AppKit 在 1x 屏幕上向外扩一个像素；由 main.rs 的整点居中（与 tao 居中桌面端窗口相同）和 `keep_asked_size` 两处修正。Linux（X11）：vendored gpui_platform_linux 写入 USPosition/USSize，Openbox 等窗口管理器不再自己摆放窗口，且不再每次右移 2px（WAFTMAIL 补丁，check-cross 类型检查通过，未在 Linux 上运行）；演示现在打印要的和实际得到的位置及屏幕（`place` 行），CI 再出错时会带上 |

### 4.2 侧栏

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 侧栏折叠 / 展开 | Sidebar 头部 | 220 ↔ 92/64，spring，持久化 | — | 宽度 spring，对齐红绿灯 | 原生已完成 | browser:main-titlebar；已实现：宽度 SPRING_GENTLE 在 220 与折叠宽度间移动（`app/columns.rs`，从当前位置出发，减少动态效果时直接到位），列表和阅读器随之让位；折叠宽度 macOS 92、其它平台 64（原来都是 92）；展开时账号名和地址从左 6px 淡入 140ms；折叠按钮带“收起侧栏 / 展开侧栏”tooltip；折叠状态写入 `ui.layout.v1`（`layout_memory.rs`）；窗口缩到 740 以下自动折叠同样走 spring，不写入。已验证：tests/layout_e2e.rs（`--demo layout-e2e`，app/columns_e2e.rs，--seed-large 200 的隔离数据目录，点击、拖动和按键经窗口自己的事件分发与命中测试；2026-12-14 本机跑 1 次通过） 点折叠按钮 60ms 时宽 173.7px，静止于 92，展开回 220，每次都写入；第二次启动打开即为折叠、不动画。截图对比 `scripts/compare-multiselect.sh widths`（WAFT_WIDTHS="1280 740"，打开 t01 和不打开，浅色/深色 × 中文/英文，2026-12-14）：740 宽折叠后侧栏区 0.00–0.11%（之前记录 0.12–0.23%，折叠时齿轮改为 16px），全图 0.09–0.22%。tests/multiselect_e2e.rs 的 resize 改为等侧栏静止后再量（未重跑该测试） |
| 账号切换 popover | `Sidebar.tsx:449-583` | 统一视图、分组、别名、重新授权点、同步点、勾选 | `list_accounts`；`waftmail://sync-status` | popover 定位和滚动 | 原生已完成 | unit:mailboxOrganization；已验证：app/sidebar.rs 单测 mailbox_groups_put_the_ungrouped_first_and_keep_their_order；截图对比 --demo sidebar-accounts / sidebar-accounts-scoped（弹层区浅色 0.25% / 0.20%、深色 0.15% / 0.12%，侧栏 ≤0.12%）；--demo sidebar-e2e 端到端（隔离数据目录，sqlite3 核对）切换账号后列表、计数和标签区跟着变，当前账号写入 kv_settings ui.activeAccountId，重启后恢复（截图）；命令面板的账号命令也走这里；列表按账号查询数据库：--demo list-e2e（tests/list_paging_e2e.rs，--seed-large 2000 的隔离数据目录，每一步与 core.list_threads 按同样条件整读的前 N 个逐条比对） acct-team 收件箱 150/416 封、只含该账号，滚到底读第二页。键盘：打开时焦点在第一个按钮（Radix 自动聚焦，鼠标打开不显示焦点环），Enter / 空格按下焦点所在的按钮，Tab / Shift+Tab 让焦点离开页面、弹层仍开着（与 multiselect 一致，按 WebKit 关闭全键盘访问时的行为：按钮不是 Tab 停靠点，弹层是页面最后的内容），Esc 关闭；弹层的 key context 加了 `Menu`，列表的 Enter/Tab 绑定不再抢走按键；tests/layout_e2e.rs（`--demo layout-e2e`，2026-12-14 本机 1 次通过） 打开后 Enter 选中“全部邮箱”并关闭，再打开按 Tab 后 Enter 无反应，Esc 关闭。同步点由 app/mail.rs 提供，未验证；当前邮箱不跨启动记住，与 React 一致（React 只在重建被释放的窗口时恢复，`releasedView.ts`）；界面状态改为经正式版写连接按顺序保存（`db_writer.rs`，单测 2 个 + `ui_values` 2 个，sidebar-e2e 连跑 5 次无“database is locked”） |
| 添加邮箱入口 | popover 末项、底栏 | 打开 AddAccountModal | — | — | 原生已完成 | 手动；已验证：--demo mail-accounts-e2e（tests/accounts_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录；按钮用真实点击、按键经窗口自己的事件分发与命中测试）：新数据目录没有邮箱时自动打开；侧栏底栏“添加邮箱”、账号弹层末项“添加邮箱账号…”、命令面板（⌘K 输入 tjzh 回车选中“添加新邮箱账号”）、设置 › 账号“添加邮箱账号”（先关闭设置）各打开一次添加邮箱窗口，Esc 关闭 |
| 折叠态写邮件 | `Sidebar.tsx:588` | 仅在折叠时显示 | — | — | 原生已实现，未验证 | 手动；折叠时显示，点击打开写信窗口；未截图对比 |
| 系统文件夹导航 | `SYSTEM_FOLDERS` | 8 个文件夹加待办；收件箱显示未读数，草稿箱显示总数 | `list_folders`、`list_threads` | 共享元素 pill 动画 | 原生已完成 | 录屏；已验证：main-window 截图对比；单个账号时的计数见 --demo sidebar-accounts-scoped 截图对比（侧栏浅色 0.12%、深色 0.04%）；每个文件夹按条件查询数据库并分页：--demo list-e2e（tests/list_paging_e2e.rs，--seed-large 2000 的隔离数据目录，每一步与 core.list_threads 按同样条件整读的前 N 个逐条比对）在统一视图依次打开 8 个文件夹和 7 个标签，超过一页的（收件箱 1325、已发送 466、归档 285）先显示 150 封并带“加载更早的邮件”；选中背景的共享元素动画已实现（app/sidebar.rs `FolderPill`，`layoutId="waftmail-folder-pill"`）：换文件夹、标签或待办时背景从原来那一行以 SPRING_SNAPPY 移过去（左、上、宽三个 spring，减少动态效果时直接到位），系统文件夹 7px 圆角带内高光、标签 8px；tests/layout_e2e.rs（`--demo layout-e2e`，2026-12-14 本机 1 次通过） 从收件箱点归档邮件，背景出发时在上方 61.4px，随后静止在归档邮件，再回收件箱。计数用与列表标题同一个 AnimatedNumber（app/animated_number.rs），侧栏里的滚动没有单独录屏。背景改为行内的子元素后静止时的样子：截图对比 `scripts/compare-multiselect.sh widths`（WAFT_WIDTHS="1280 740"，打开 t01 和不打开，浅色/深色 × 中文/英文，2026-12-14） 1280 宽侧栏区 0.00–0.07%；启动时文件夹和计数在列表之后读取（2026-12-14）：与 React 的 bootstrap 一样先读会话列表和账号，`list_folders` 在后台读，回来后再填侧栏计数（React 三个命令依次拿数据库读锁，列表先到；侧栏在计数到达前显示固定的系统文件夹、没有角标，到达时直接出现、不播放动画）。45k 会话的离屏启动（各 5 次，负载约 20–29）首个列表帧 546–763 ms → 322–446 ms；--demo list-e2e 检查开窗后各文件夹计数与 core.list_folders 一致 |
| 待办入口 | `Sidebar.tsx:607` | 切到待办视图 | — | — | 原生已完成 | browser:ai-sorting-todos；已验证：点击后切到待办视图（app/todos.rs），tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库） view 步骤；截图 todos-* 见“待办列表” |
| 标签树 | labelRows | 缩进 10+14·depth，最多 5 级；收起状态存 `waftmail.collapsedLabels` | `list_folders` | 树视图 | 原生已完成 | browser:label-management；已验证：app/sidebar.rs 单测（labelRows 的 Gmail 斜杠嵌套、缺父级时只用来折叠的行、IMAP 名称、系统标签与重名、folderPath）；截图对比 --demo sidebar-tree / sidebar-tree-collapsed / sidebar-account（侧栏浅色 0.07%、深色 0.01%）；收起状态写入 kv_settings ui.collapsedLabels，重启后恢复（截图） |
| 统一视图的账号分组 | `<details>` | 默认关闭，不持久化 | — | disclosure 组件 | 原生已完成 | 多账号；已验证：截图对比 --demo sidebar-folders（侧栏浅色 0.08%、深色 0.03%）；默认关闭、不保存，在单账号与统一视图之间切换时重建 |
| 标签颜色 | 标签右键 | 6 色，成功 toast | `update_folder_meta` | 颜色网格菜单项 | 原生已完成 | browser:label-management；已验证：截图对比 --demo sidebar-label-menu（菜单区浅色 0.08%、深色 0.07%）；--demo sidebar-e2e 端到端 folders.color 由 #2f9e44 改为 #16A34A（sqlite3）；色块悬停在 150ms 内放大到 110%（`transition-transform`，画在不动的 16px 位置上），tests/layout_e2e.rs（`--demo layout-e2e`，app/columns_e2e.rs，--seed-large 200 的隔离数据目录，点击、拖动和按键经窗口自己的事件分发与命中测试；2026-12-14 本机跑 1 次通过） 指针移上第一个色块 60ms 时 1.070、随后 1.1，移开回到 1 |
| 隐藏 / 恢复标签 | 标签右键、已隐藏区 | 仅 `isSystem` 标签 | `set_folder_hidden` | — | 原生已完成 | browser:label-management；已验证：--demo sidebar-e2e 端到端隐藏再恢复一个系统标签（重新读库得到 is_hidden 1，再回到 0）；“已隐藏的标签”区截图对比 --demo sidebar-tree |
| 重命名标签 / 文件夹 | ModalDialog z 210 | Gmail 取最后一段；错误内联 | `rename_folder` | 模态与焦点 | 原生已实现，未验证 | browser:label-management；已验证：截图对比 --demo sidebar-rename（面板标题区浅色 0.39%、深色 0.17%，按钮区 0.09% / 0.04%；输入框只差焦点色，因为参考页没有焦点；遮罩模糊参考工具画不出）；core 层已验证：tests/mail_e2e.rs 在本机回环 IMAP 服务器上改名文件夹并同步回本地（cargo test 通过）；对话框经 core.rename_folder 调用，邮件引擎没运行时提示“原生版暂未接入这项功能”。未验证：从对话框到服务器的整条路径、Gmail 标签改名、内联错误，没有真实账号 |
| 删除标签 / 文件夹 | MailConfirmation | Gmail 与普通文件夹两套文案 | `delete_folder` | — | 原生已实现，未验证 | browser:label-management；已验证：截图对比 --demo sidebar-delete（对话框区浅色 0.37%、深色 0.29%），Gmail 与文件夹两套文案；core 层已验证：tests/mail_e2e.rs 在本机回环 IMAP 服务器上删除文件夹并同步回本地（cargo test 通过）；确认后经 core.delete_folder 调用，邮件引擎没运行时提示“原生版暂未接入这项功能”。未验证：从确认框到服务器的整条路径、Gmail 标签删除，没有真实账号 |
| 拖放目标高亮 | `DROP_HIGHLIGHT` | 收件箱、归档、废纸篓、标签 | `mutate_threads` | 拖放 hover 状态 | 原生已实现，未验证 | browser:batch-trash；已验证：截图对比 --demo sidebar-drag-label / sidebar-drag-archive（侧栏浅色 0.08%、深色 ≤0.02%）；单测 drops_are_taken_only_where_something_would_move；--demo sidebar-e2e 经同一套悬停、松开处理：拖到标签、归档邮件、废纸篓被接受，拖到收件箱（已在其中）被拒绝。未验证：真实鼠标拖动（本机不允许用脚本合成鼠标输入） |
| 主题循环按钮 | 底栏 | 图标旋转 | `save_settings` | — | 原生已完成 | 手动；已实现：system → light → dark 写入设置；图标按 `AnimatePresence mode="wait"`：旧图标 140ms 转到 25°、缩到 75%、淡出，新图标从 -25°、75% 140ms 进来（EASE_APPLE；减少动态效果时只淡入淡出）；悬停图标变 ink，tooltip“切换主题”。已验证：tests/layout_e2e.rs（`--demo layout-e2e`，app/columns_e2e.rs，--seed-large 200 的隔离数据目录，点击、拖动和按键经窗口自己的事件分发与命中测试；2026-12-14 本机跑 1 次通过） 点击后主题切到下一个且图标在转，转完静止，再点两次回到原主题 |
| 设置入口 | 底栏齿轮 | tooltip 带 ⌘, | — | — | 原生已实现，未验证 | 手动；已验证：⌘, 关闭设置（端到端按键）；tests/layout_e2e.rs（`--demo layout-e2e`，app/columns_e2e.rs，--seed-large 200 的隔离数据目录，点击、拖动和按键经窗口自己的事件分发与命中测试；2026-12-14 本机跑 1 次通过） 点齿轮打开设置、Esc 关闭。已实现未验证：齿轮 tooltip“设置”带 ⌘,（其它平台 Ctrl+,，与 PressButton 相同的 kbd 样式，380ms），折叠时齿轮 16px（原为 14px）；tooltip 没有截图 |
| 域名图标 | `DomainIcon`、`lib/domainIcon.ts` | 每个会话期间每个域名只请求一次；失败用首字母兜底 | `get_domain_icon` | 图片缓存 | 原生已完成 | `domain_icon.rs` 通过 waftmail-core 调用桌面端的同一份 `get_domain_icon`（`providers/domain_icon.rs`）。取图标的方式：只访问该域名自己的网站；先 https 后 http；也试 `www.` 和主域名；先读 `<link rel=icon>`，再试 `/favicon.ico`；缩成 64px PNG。缓存在数据目录的 `domain-icons/v1/` 下，有图标保留 30 天，无图标的记录保留 3 天。桌面端没有隐私开关，原生也没有。每个域名每次运行只请求一次；没有图标或还没答复时显示首字母方块，颜色和字母规则与 `DomainIcon` 相同。只用于自定义 IMAP 账号，出现在账号切换弹层、侧栏、写信的“发件人”和添加账号对话框的头部。示例邮箱（没有数据目录）不联网。验证：单元测试 `domain_icon::tests` 和核心库 `providers::domain_icon::tests` 通过；tests/domain_icon_e2e.rs 用本机回环 HTTP 代理（不连外网），核对图标或首字母、缓存文件、每个站点的请求次数和 User-Agent，以及第二次运行改走缓存。截图对比 `sidebar-accounts`（账号切换弹层，示例数据中的自定义 IMAP 账号显示首字母方块）：首字母方块在浅色中文、深色中文、浅色英文、深色英文下均为 0.00%；整个弹层依次为 0.13%、0.10%、0.13%、0.10% |
| 提供商图标 | `ProviderIcon.tsx` | 14 种资源，有缩放规则 | — | SVG 渲染 | 原生已完成 | 截图；React 的 `customImap`（以及未知提供商）是 monochrome，画的是 lucide Mail（1.75 线宽，ink-2），imap.svg 从不显示；原生 `add_account.rs` `provider_icon` / `compose::mailbox_icon` 同样画 `mail-w1_75`。12 个 SVG 和 Waft PNG 及缩放（QQ 20/24、Waft 20/24 ÷ 112/128）见 `compose/window.rs` `provider_image`，自有域名账号走 DomainIcon。用于写信窗口发件人处、侧栏账号按钮、账号弹层、设置账号页、添加邮箱画廊；画廊截图对比见“提供商画廊”行（他人记录） |
| 同步状态点 | 账号行 | 来自 sync-status | `waftmail://sync-status` | — | 原生已实现，未验证 | browser:account-sync；已实现：账号切换 popover 的账号行在该账号同步中显示 6px 强调色圆点，2s 呼吸；未验证：没有截图，端到端只核对了同步状态 |

### 4.3 邮件列表

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 列表标题与已加载数 | `MessageList.tsx:951-963` | AnimatedNumber | — | 数字滚动动画 | 原生已完成 | 截图；已验证：数字是已加载的会话数，--demo list-e2e（tests/list_paging_e2e.rs，--seed-large 2000 的隔离数据目录，每一步与 core.list_threads 按同样条件整读的前 N 个逐条比对）中依次为 150、300、450；数字变化时与 AnimatedNumber 相同（popLayout：新数从下方 6px 移入并淡入、旧数向上 6px 移出并淡出，0.16s EASE_APPLE），位置和透明度随时间的取值由单测 app/animated_number.rs 两项核对；静止画面见 t01 截图对比（列表区浅色中文 0.44%、深色中文 0.35%、浅色英文 0.69%）。未做：动画过程的录屏对比。标题与数字的基线（2026-12-14 修正）：gpui 不把文字基线交给 taffy，`items_baseline` 实际对齐的是两个行框的底边，数字（11px，行高 16.5px）因此比 React（`items-baseline`）低 1px，2x 时低 3 个设备像素；现在每帧用界面字体排出标题和数字，按 gpui 绘制基线的算法（(行高 − ascent − descent) / 2 + ascent）求两者基线之差，把数字下移这么多（app/list_view.rs `note_title_baseline`）。已验证（测试通道离屏截图：WebKit ui-snapshot --hidpi 对应用自己的 --snapshot，t01，浅色中文、深色中文、浅色英文）：数字墨迹 1x 为 y 24–31，2x 为 y 47–62，三种都与 WebKit 相同（修正前 25–32 和 50–65），标题位置不变；同一组截图的列表区差异 1x 为 0.01% / 0.00% / 0.12%，2x 为 0.03% / 0.02% / 0.11%；屏幕截图（compare-ui t01，1x）里数字同样是 y 24–31，与 WebKit 相同，列表区 0.01% / 0.00% / 0.12% |
| 逐封处理入口 | 列表头部 | 仅收件箱根目录；≥216px 时显示文字 | — | 容器宽度阈值 | 原生已完成 | 改变宽度截图；已验证：只在收件箱显示，打开标签时不显示（与 React 的 activeFolderRole === "inbox" && !activeFolderId 相同）；--demo list-empty-archive 与 WebKit 截图对比列表头部浅色、深色中文都是 0.09%（之前归档里多出这个按钮时 1.15%）。列表工具区宽度 ≥216px 时显示“逐封处理”文字，否则只剩 32px 圆形图标（`layout.rs` `flow_button_text`，单元测试 `container_queries`；e2e 1280 宽时显示文字）；悬停提示“逐封处理”；点击进入逐封处理（`enter_flow`，切换动画见“视图模式切换动画”） |
| 手动同步 | 列表头部 | 同步中禁用并旋转；请求去重 | `sync_account`；`waftmail://sync-status` | 防重入 | 原生已实现，未验证 | 断网与正常各一次；已验证：--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录）发出列表头按钮和命令面板“立即同步”共用的同步动作，同步成功，星标与已发送副本推到模拟 IMAP（\Flagged、Sent 里 1 份）；已实现：同步中按钮禁用并旋转，请求去重，“已同步 {0} 封新邮件”/“邮箱已是最新状态”/失败 toast（需要处理时带“去处理”）；未验证：断网情形，按钮旋转没有截图 |
| 列表密度 | 列表头部、设置 | card 84 / list 54 | `save_settings` | 虚拟列表重新测量行高 | 原生已完成 | 两种密度截图；已验证：list（54）密度截图对比列表区 0.55%（card 为 0.65%）；收件箱 list 密度（scripts/compare-triage.sh triage-compact，浅/深 × zh-CN/en）列表区 0.02–0.08%，--demo list-compact 改设置后列表立即按新行高重排，写入 listDensity=list（sqlite3 核对）。layout_e2e 在列表头部点两次，核对密度切换及恢复。 |
| 全部 / 未读 / 有附件筛选 | 筛选条 | 筛选在切换文件夹后保留 | `list_threads` | — | 原生已完成 | 切换文件夹后检查；已验证：--demo list-e2e（tests/list_paging_e2e.rs，--seed-large 2000 的隔离数据目录，每一步与 core.list_threads 按同样条件整读的前 N 个逐条比对）在 acct-team 收件箱依次打开未读、未读+有附件、有附件、全部（105、7、24、300/416 封），列表与按同样条件查询的结果一致，筛选不改变 listLimit；开着未读切到归档邮件，筛选保留（25 封）；读取中改筛选，旧结果丢弃（两次过期读取都故意最后返回，300ms 对 30ms：先读的范围被后选的范围取代、读下一页时改筛选；测试等旧结果被丢弃后再核对列表没有变化，ids、hasMore、底部按钮、listLimit 都不变。CI run 6 在两台 Mac 上的“stale page: dropped 10 → 10”是测试在旧结果回来前就读了计数，应用本身一直会丢弃；2026-12-14 修正后本机连跑 3 次通过，每次两个旧结果都在列表显示后才回来并被丢弃，日志 native/target/list-e2e/final/list-paging-1..3.log）。未读和有附件是两个独立开关，“全部”清除两者，开启时用强调色（与 React 一致）。开启状态与 WebKit 截图对比（--demo list-filter-unread、list-filter-attachment、list-filter-both，scripts/compare-list-states.sh，浅色/深色 × 中文/英文）：列表头部中文 0.19–0.51%、英文 1.21–1.87%（英文差异落在所有英文文字上，t01 基线同样是 1.68%），列表区 0.01–0.39%；有附件一项整体 4.1–4.3% 来自阅读器里 t08 发票邮件的正文（HTML 渲染，不是列表）。未验证：端到端直接调用 set_filters，没有点击筛选条 |
| 待回复与分类筛选 | `TriageChips` | 仅收件箱且决策模型可用；打开下拉时读计数 | `list_threads`(triage)、`get_triage_counts` | 下拉毛玻璃效果 | 原生已完成 | browser:ai-sorting-todos、unit:triage；已验证：只在收件箱且决策模型可用时显示，下拉打开时才读计数；tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） 的 reply filter / dropdown / category filter / cleared 步骤（列表与计数与数据库一致）；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-chips 列表 0.09–0.23%（4 种外观），triage-reply 0.05–0.20%（4 种外观），triage-category 0.09–0.27%（4 种外观），下拉 0.01–0.18%（4 种外观）（docs/native-rewrite/screenshots/triage-chips-*.png、triage-dropdown-*.png）；下拉用共享菜单的 Dropdown 样式（毛玻璃 28px） |
| 全部已读 | 筛选条右侧 | 乐观清除未读点；窄时只显示图标；可撤销 | `mark_folder_read`、`restore_unread` | 测量文字是否放得下 | 原生已完成 | 未加载的页也被标记，撤销后恢复；已验证：--demo mark-read-e2e（tests/mark_read_e2e.rs，两个账号各连一台回环模拟 IMAP/SMTP，隔离数据目录）依次在账号 A 的收件箱、撤销、A 的标签 Projects、统一收件箱、再按一次，每一步等 pending_ops 清空后由测试逐封核对两台服务器上的 \Seen：只有该范围内的邮件被标记（A 收件箱 3 封、Projects 2 封、统一收件箱 6 封；归档和另一账号不受影响），撤销后 A 收件箱的 3 封恢复未读、原本已读的仍为已读（UID STORE -FLAGS），没有未读时提示“没有未读邮件”且不再发 UID STORE；toast 依次为“已将 3 个会话标为已读”“已将 2 个会话标为已读”“已将 6 个会话标为已读”，按下时未读点立即清除。范围与 React 相同（threadListQuery：账号、文件夹或标签、有附件，不含未读筛选），显示条件同 canMarkAllRead（列表有未读，或未开有附件时文件夹未读数大于 0）。邮件引擎没运行时（示例数据目录）写库后留在 pending_ops。窄时只显示图标：每帧按界面字体量出筛选胶囊和按钮文字的宽度，按 useTooNarrow 的规则（胶囊 + 6px + 带文字的按钮宽于列表减右边框和 px-3）只留图标；已验证：英文 t01 窗口宽 964（列表 304px）时 React 和原生都只显示图标，宽 1000 时都显示“Mark all read”，图标位置相同（x 489–502、y 60–67，最佳纵向偏移 0）；单测 app/list_view.rs mark_all_read_keeps_only_its_icon_when_its_words_do_not_fit。悬停提示“把这个文件夹里的未读邮件全部标为已读，包括还没加载的”（六种语言），用应用自己的提示框样式（PressButton 的 tooltip，380ms），React 这里是 title 属性，WebKit 显示系统提示框，外观和延迟不同。**已批准的修复（桌面版与原生版同一处，2026-12-14）**：同步中途标的已读会被同步改回未读（CI run 49167095008 的 mark_read_e2e 在 Linux 上“timed out waiting for the unified Inbox read again”）。原因：`sync_locked` 先推送 pending_ops，再逐个文件夹同步；这期间本地标为已读，新排的操作要等同步放开账号锁才推送，而 `sync_folder` 读到的服务器标志（仍未读）和库里的不同，由 `finish_imap_folder` 写回库里，盖掉了本地的已读；随后推送把服务器设成 \Seen，但没有再读回来，要等下一轮 60 秒轮询才变回已读。修复在 `src-tauri/src/db/mod.rs`（`queued_imap_flags`、`queued_message_flags`）：还没推送完的操作（pending_ops 状态 pending 或 failed，动作 read / unread / star / unstar）覆盖的邮件，同步时保留本地的那个标志：已读类操作只保留 \Seen，星标类只保留 \Flagged；IMAP 只对操作里同文件夹、同 UIDVALIDITY 的 UID 生效，Gmail 和 Outlook（`write_message_in_batch`）按 provider 邮件 id 或 UID 匹配；其他标志、其他邮件照常采用服务器状态。操作推送完成（删除）、转入待核对（review）或被放弃（dismiss）后，服务器状态照常生效，待核对的行为不变。POP3 没有远端操作，也不改已有邮件，不受影响；已回复标记不保留，本地回复记在 answered_here，同步不写它。没有 schema 改动。证据：桌面版新测试 `mail::imap::tests::a_sync_keeps_read_and_star_changes_that_still_wait_to_be_sent`（脚本化 IMAP，同步 EXAMINE 时标已读：保留；failed 时仍保留；review、dismiss、推送完成后采用服务器；星标只保留 \Flagged、只对所覆盖的 UID；没有待推送操作的邮件跟随服务器）和 `reliability_tests::gmail_and_outlook_syncs_keep_read_and_star_changes_that_still_wait_to_be_sent`；去掉保留逻辑时两个测试都失败；CI run 49219641218（提交 44b191c）里两个新测试在三个桌面测试任务（Windows、Linux、macOS Apple silicon，完整 `cargo test --locked` 全部通过）和四个原生任务（经 waftmail-core 的 shim）中都通过；本机 `cargo test --release -p waftmail-core` 通过（lib 418 通过、12 忽略，含两个新测试）；本机复现（native/target/race-repro，回环模拟 IMAP，同步停在 LIST 之后、收件箱 EXAMINE 之前时把收件箱 3 封标为已读）：修复前推送后服务器为 0 封未读、本地又变回 3 封，要再同步一次才对；修复后推送后本地和服务器都是 0；原生 mark_read_e2e 在本机通过 3 次（2026-12-14：一次在 waftmail-native 与 waftmail-core 的完整测试里，两次单独运行，测试本身 3.2s、3.3s），CI run 49219641218 里 macOS Intel、macOS Apple silicon、Windows 和 Linux 上都通过（此前 run 49167095008 在 Linux 上超时）；2026-12-14 复核：范围、乐观清除、撤销、窄时只留图标、显示条件都已核对，状态改为已完成；与 React 仍不同的只有悬停提示（React 用 title 属性，由 WebKit 显示系统提示框，原生用应用自己的提示框） |
| 批量操作栏 | `:1085-1196` | 高度动画；any/all 规则 | `mutate_threads`、`discard_drafts` | height:auto 动画 | 原生已完成 | browser:batch-trash；已验证：`app/batch_bar.rs`：高度 0→36、marginTop 0→6、透明度，160ms EASE_APPLE，中途反向从当前位置走完整时长（单元测试 3 个）。按钮规则与 `checkedThreads` 相同：任一未读显示“标为已读”，全部星标显示“取消星标”，全部在废纸篓显示“恢复”，草稿箱里显示“舍弃草稿”（单元测试 `the_buttons_follow_any_unread_all_starred_and_all_in_the_trash`）；操作走 `mutate_threads` / `discard_drafts`，撤销 toast 与 React 相同（撤销已读 = 全部标为未读，同 `UNDO_ACTION`）。e2e `multiselect_e2e`：批量标为已读、归档、移入废纸篓，每步之后和撤销之后只读核对数据库（2026-12-14 本机构建通道连续 3 次通过，每次约 7s）。截图对比批量栏区域 0.00%（浅色/深色 × 中文/英文，见 screenshots/multiselect-bar-*.png）。逐帧对比 WebKit：曲线一致，原生约早一帧（最大高度差约 2.5px，出现在第 20ms） |
| 列表 OTP 卡 | `:1200-1263` | 复制后 600ms 静默标为已读 | `mutate_threads`(read) | 剪贴板 | 原生已完成 | 发一封验证码邮件；2026-12-14 补上（app.rs 列表 OTP 卡、app/list/otp.rs `copy_list_otp`）：卡片只在收件箱显示（`activeFolderRole === "inbox"`）；点“复制”写剪贴板、提示“验证码 {0} 已复制”、按钮变为绿色对勾加“已复制”，600ms 后变回“复制”，并静默把该会话标为已读（`apply_quietly`，同 `mutateThreads(…, "read", { silent: true })`）。补齐 180ms 高度、透明度及复制状态过渡，跟随系统减少动态效果设置，换码后旧按钮失效。三项状态单测通过，1× 参考图的验证码区域像素差为浅色中文 0.05%、深色中文 0.00%、浅色英文 0.14%。未对真实邮箱发信。 |
| 骨架屏 | `ListSkeleton` | 9 行，pulse 交错 70ms | — | pulse 动画 | 原生已完成 | 冷启动截图；已验证：一个范围第一次读取还没返回时显示（app/list_view.rs）；--demo list-loading 与 WebKit 截图对比（scripts/compare-list-states.sh，两边 pulse 都定格）：列表区 0.00%（浅色/深色 × 中文/英文），整体 0.27–0.38%；每行透明度 1−0.09·i，以 2s cubic-bezier(0.4,0,0.6,1) 降到一半再回来，逐行错开 70ms，单测 app/list_view.rs skeleton_rows_pulse_from_their_own_opacity_to_half_and_back。未做：pulse 过程的录屏对比 |
| 空态 | `:1272-1292` | 8 种文案加兜底；“清除筛选” | — | i18n 文案 | 原生已完成 | 逐个文件夹清空；已验证：文案与 React 的 EMPTY_COPY 相同，6 种语言齐全（单测 app/list_view.rs the_list_states_have_their_words_in_every_language）；--demo list-empty-archive（空的归档）和 --demo list-filter-both（筛选后为空，带“清除筛选”）与 WebKit 截图对比：列表区 0.00–0.02%，整体 0.27–0.38%（浅色/深色 × 中文/英文）。其余文件夹的空态只核对了文案，没有逐个截图 |
| 列表加载错误 | `MailListError` | 居中或内联；重试 | `list_threads` | — | 原生已完成 | 模拟命令失败；已验证：第一次读取失败时居中显示、已有行时刷新失败显示在行上方（app/list_view.rs，单测 app/list.rs a_failed_first_read_of_a_scope_empties_the_list）；--demo list-error 与 WebKit 截图对比列表区 0.03–0.13%、整体 0.30–0.39%，--demo list-error-inline 列表区 0.39–0.51%、整体 0.23–0.37%（浅色/深色 × 中文/英文）。“重试”调用 refreshThreads（refresh_threads），没有测试点击它 |
| 日期分组 | sectionBucket | 今天 / 昨天 / 本周 / 更早，跨天刷新 | — | 按本地时区 | 原生已完成 | 构造跨日数据；已验证：main-window 截图对比；分组标题补上 React 的 `tracking-wide`（0.025em，10.5px 时 0.26px，2026-12-14）：此前英文“Today”比 WebKit 窄 2px（1x 墨迹 x 241–269 对 241–271）、2x 窄 3 个设备像素；现在离屏截图（--snapshot 对 WebKit ui-snapshot --hidpi，t01）1x 为 241–271、2x 为 481–543，与 WebKit 相同，中文“今天”不变；浅色英文列表区离屏差异 1x 0.12% → 0.05%、2x 0.11% → 0.05%；跨天刷新（2026-12-14）：与 React 的 `useMinuteClock` 一样每 60 秒取一次当前时间（定时器，不看窗口焦点），日期变了才重新分组，同一天只刷新行上的时间（app/list.rs `start_list_clock`、`clock_tick`）；示例模式与 ui-reference 一样固定时钟、不走时。单测 `the_day_headings_move_on_when_the_minute_clock_crosses_midnight`：时钟从本地 23:58 每次走 60 秒，第 2 次跨过零点时分组从“今天 / 昨天 / 本周”变为“昨天 / 本周”，其余几次只刷新时间，已通过（app::list 18 个单测全部通过） |
| 会话行 | `ThreadRow` | 未读点、头像、风险盾、已回复、消息数、星标、附件、时间、主题、摘要、待回复徽章 | — | 字号、颜色、截断 | 原生部分完成 | 像素对比（亮暗 × 两种密度）；已验证：main-window 截图对比（亮暗，card 密度）；风险盾见下方“风险盾（列表）”行（已完成）；待回复徽章已补（scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en，triage-chips 列表 0.09–0.23%（4 种外观））；已回复图标 2026-12-14 补上：列表行带上 `isAnswered`（model.rs `Thread::answered`，来自 core 的 ThreadSummary），发件人后显示 lucide Reply（14px，ink-3），位置在风险盾之后、消息数之前，同 ThreadRow；示例数据和 ui-reference 的列表里没有已回复的会话，所以截图对比不受影响，reader_link_tab_e2e 已核对列表与邮件头的系统提示，图标本身尚未截图核对；list 密度（54px 单行，主题 — 摘要）已在 app.rs 实现（`compact_row_line`）；已验证：scripts/compare-triage.sh triage-compact（收件箱 list 密度，对照 WebKit，浅/深 × zh-CN/en）列表区 0.02–0.08%（之前 2.54–2.89%：第二行比 WebKit 低 1px，去掉 compact_row_line 里多余的 top 1px 后每行墨迹行与 WebKit 一致；截图 screenshots/triage-compact-*.png） |
| 列表时间格式 | `lib/listTime.ts` | 刚刚 / N 分钟前 / HH:mm / 昨天 / 月日 / 年月日，6 种语言 | — | 与 ICU 输出对齐 | 原生已完成 | 每分钟刷新。以原版 formatListTime 和六语翻译为准，list_time_matches_the_desktop_in_all_ui_languages 核对 48 个输出，覆盖分钟边界、午夜、昨天和跨年。法语分钟数与单位之间保留不换行空格。 |
| 头像配色 | `lib/avatarPalette.ts` | 31 进制哈希，7 色，亮暗两套 | — | 按 UTF-16 码元、int32 回绕计算 | 原生已完成 | 同一邮箱对比颜色；已验证：main-window 亮暗截图对比 |
| hover 快捷操作 | `ThreadRow :421-464` | 归档、已读切换、删除或恢复 | `mutate_threads` | 按行跟踪 hover | 原生已完成 | 截图；已验证：只跟随指针，与 React 相同（MessageList 只有 `group-hover`，没有 focus-within / focus-visible 显示）：键盘聚焦的行不显示快捷胶囊、照常显示时间；指针在行上时按键不会隐藏胶囊（gpui 自带的 hover 在按键后失效，WebKit 的 :hover 不会，改用 `on_hover` 加 `HoverListenerMode::InputModalityIndependent`）。四部分各按 React 的过渡：行底色和星标 / 附件 / 时间淡出 120ms、分隔线 150ms（Tailwind 默认曲线 cubic-bezier(0.4,0,0.2,1)），胶囊 140ms cubic-bezier(0.22,1,0.36,1) 淡入并从右 4px 滑入；中途离开从当前样子按已走的比例退回（与 CSS 反向过渡相同），指针只在一行上（行被移走时也会退回），减少动态效果时立即切换（app/list/row_hover.rs，单测 5 个）。截图对比（2026-12-14，WebKit 参考与 compare-multiselect.sh 的做法相同：点击 420,250 后按 Escape，指针留在行上）：--demo list-row-hover（指针移到同一行后按 Escape）该行 0.10% / 0.08% / 0.10%，列表区 0.02% / 0.02% / 0.09%（浅色中文、深色中文、浅色英文）；没有指针的 --demo row-focus 与同一张参考差 1.1%–1.3%，差在胶囊上，与只跟随指针一致。未做：过渡过程的录屏对比 |
| 打开会话并自动已读 | `ThreadRow :225-238` | `markReadOnOpen` 乐观更新；预取相邻会话 | `get_thread_detail`、`mutate_threads` | — | 原生已完成 | browser:unread-reader；已验证：读取 markReadOnOpen（--demo settings-e2e 端到端，关闭后打开的未读会话仍为未读）；与 selectThread 一致，会话读到后才标为已读（读取被后来的打开取代或失败时不标；列表刷新、移走后接替打开的也不标），不在列表里的会话读到后显示并标为已读、数据库里也为已读（--demo list-e2e）；打开 160ms 后在后台预读列表中上下相邻的会话（超过 500 封邮件的不读），缓存 12 个会话、共 500 封邮件，再次打开或 J 到预读过的相邻会话时同一帧就显示（--demo list-e2e；缓存上限单测 app/detail.rs the_cache_keeps_twelve_conversations_and_five_hundred_messages）。载入和切换范围后自动打开第一封，与 React 的 refreshThreads 相同：宽布局（≥964px）在启动、切换账号、文件夹、标签或筛选后，已打开的会话还在新列表里就保留，否则打开第一封（不标已读）；窄布局都不打开；已验证：--demo list-e2e 与 --demo list-e2e-narrow（tests/list_paging_e2e.rs，2026-12-14 通过，8.50 秒）每一步断言打开了哪一封：宽布局启动时打开统一收件箱第一封，每个文件夹和标签打开第一封，稍后提醒为空时不打开，切换未读 / 有附件 / 全部时保留仍在列表里的会话；窄布局（--size 900x820）启动时、切换收件箱、归档、未读后都不打开，切回全部时保留已选的会话 |
| 多选 | ThreadRow、`lib/threadSelection.ts` | ⌘/Ctrl 点击、Shift 点击、点头像 | — | Mac 与 Win 的修饰键 | 原生已完成 | unit:threadSelection、browser:batch-trash；已验证：`app/selection.rs`：⌘ 点击（Windows/Linux 为 Ctrl）切换、Shift 点击按锚点和 rangeBase 选范围、点头像切换、Shift+↑/↓、⌘A、Esc。tests/unit/threadSelection.test.mjs 的用例一一移植，另加 9 个新用例（共 11 个，全部通过）。e2e 选范围（Shift 点击行和头像）后核对勾选。头像变形逐帧对比 WebKit：字母 140ms 缩到 0.8 并淡出，勾用 SPRING_TACTILE 弹入（过冲到约 1.055）一致；取消勾选时勾的退出按 motion 的计时（弹簧按 50ms 步长判断静止，透明度在 WAAPI 的 0..100 刻度上）为 500ms，WebKit 字母首帧在 531ms（透明度 0.40），原生 之前在 460ms 就画出字母（早约 60ms）；改正后在 504ms 首次画出（透明度 0.13），513ms 时到 0.39，比 WebKit 早约一帧（单元测试 `the_letter_returns_when_motions_exit_of_the_check_mark_ends`）。头像按下：`active:scale-95` 按 150ms Tailwind 默认曲线缩到 0.95，松开后从当前值返回（单元测试 `a_held_avatar_eases_to_95_percent_and_back_over_150ms`；e2e 按住 300ms 为 0.95、松开 300ms 后为 1，2026-12-14 构建通道经 scripts/e2e.sh 单次运行）。顺带修正：头像的 on_click 调用 `stop_propagation`，而 GPUI 冒泡阶段先执行点击再执行 mouse-up，松开没被记下，缩放停在 0.95（CI run 49243933301 四个平台都因此失败）；现在点击时也松开。`title="多选"` 用应用的提示组件（380ms 后显示，与其他 `title` 的做法相同）。`title="多选"` 在 macOS 上是 AppKit 自己的工具提示（`app/title_tip.rs`，`addToolTipRect`，e2e 核对已登记在头像上；屏幕上的样子未人工悬停核对）；头像命中区域是圆（单元测试 `the_avatars_corners_are_the_rows`，e2e 点角落开会话；2026-12-14 构建通道经 scripts/e2e.sh 单次运行通过） |
| 行键盘与焦点环 | `:248` | Enter / Space；focus-visible | — | 焦点模型 | 原生已完成 | 键盘走查；已验证：行上 Enter / Space 打开会话（e2e），焦点环按 WebKit 的 focus-visible 画法（2px、accent 45%、10px 圆角，只在键盘操作后、窗口为前台时显示）。截图对比（行获得键盘焦点，1280）：行区域 0.08–0.10%，列表区域 0.02–0.09%（浅色/深色 × 中文/英文；WebKit 参考点击后把指针移到阅读区，避免行上出现悬停按钮），见 screenshots/multiselect-focus-ring-*.png。Tab 顺序按 WKWebView 实测（webkit-interact，从无焦点、从行、从阅读区按 Tab / Shift+Tab，2026-12-14）：侧栏“文件夹 / 标签”的 `<summary>`（展开后还有各邮箱的）→ 列表里已绘制的行 → 阅读区每封邮件的 iframe → 正文链接按钮；越过两端时焦点离开页面，下一次 Tab 从头开始。原生（`app/multiselect.rs` `TabStop`、`tab_rows`）同样经过 summary（Enter / Space 展开收起，带焦点环）、行、正文，越过两端时焦点离开，再按从头开始；从正文 Shift+Tab 回到虚拟列表最后绘制的那一行（可见行之后 8 行，与 overscan 相同）；963 单栏时只有 summary 和正文。正文之后是正文里的链接（`TabStop::Link`，app/link_focus.rs，阅读助手实现）。e2e `tests/multiselect_e2e.rs`（2026-12-14 构建通道经 scripts/e2e.sh 单次运行）核对了 summary（Tab 到达、Enter / Space 展开收起）、行、正文和 Shift+Tab 越过开头到正文最后一个链接。本轮 multiselect_e2e 与 reader_link_tab_e2e 验证越过最后一个链接后焦点离开页面、反向回来、跨列横向滚动和正文重建后移除旧目标。侧栏 summary 环仍按系统样式近似，未单独截图。 |
| 会话右键菜单 | `ThreadMenuItems :470-660` | 10 项加 2 个子菜单，作用于多选或单行 | 多个 | 原生菜单或自绘 | 原生已完成 | 分别右键已选和未选的行；已验证：“移到文件夹…”（V）打开移动选择器（右键菜单截图对比 0.74%，差异只在右对齐的快捷键提示）；多选：右键已选中的行时作用于整个多选，否则只作用于该行（`row_targets`，与 ThreadMenuItems 相同），窗口验证在 tests/multiselect_e2e.rs（app/multiselect_e2e.rs：真实右键事件打到已勾选的行，菜单标题为“已选 2 个会话”、归档作用于两封；右键未勾选的行，第一项为“回复邮件”、只作用于该行），本次未重跑；分类子菜单已补（tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） filed 步骤；triage-menu 菜单区 0.15–0.33%（4 种外观），见“右键：分类”）；2026-12-14 复核：React 的 10 项和 2 个子菜单（稍后提醒、分类）原生都有并已接上动作（`thread_menu_entries`，稍后提醒的父项只开子菜单），状态改为已完成；剩下的差异是快捷键提示右对齐处的像素（0.74%）。窗口验证（e2e `tests/multiselect_e2e.rs`，2026-12-14 构建通道经 scripts/e2e.sh 单次运行，每步后只读查库）：勾选两行后右键其中一行，菜单首行是“已选 2 个会话”，用键盘选“归档”后两行都归档、勾选清空、其他会话不变，撤销后复原；右键未勾选的行时菜单只作用于该行（已读切换只改这一行）。顺带修正：右键打开菜单时，窗口内容区的 track_focus 在同一次 mouse-down 冒泡中把焦点抢回去，菜单的方向键失效（`open_context_menu` 里 `prevent_default`） |
| 右键：分类 | 子菜单 | 待回复复选加 7 个分类 | `set_thread_triage` | CheckboxItem | 原生已完成 | browser:ai-sorting-todos；已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） filed 步骤（推广 + 待回复写入 source 'user'，步骤等到库中确有 user 行才报告）；退出前刚分类的保存退出时最多等 3 秒（原生改进，Tauri 退出时不等），tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） 最后一步分类后同一刻退出，退出后库中有 user 行；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-menu 菜单区 0.15–0.33%（4 种外观）（screenshots/triage-menu-*.png） |
| 右键：移入垃圾邮件 | 菜单 | 每次都确认 | `mutate_threads`(spam) | 确认框 | 原生已完成 | 手动；已验证：确认框截图对比；核心测试 thread_changes.rs |
| 拖到侧栏 | `lib/threadDrag.ts` | 5px 阈值、ghost、Esc 取消、拖后 350ms 抑制点击 | `mutate_threads` | GPUI 的 `on_drag` / `on_drop` 加自定义预览 | 原生已实现，未验证 | browser:batch-trash；已验证：拖动预览截图对比（预览区浅色 0.59–0.62%、深色 0.57%）；--demo sidebar-e2e 端到端（sqlite3）：拖到“旅行”后 threads.folder_id 改为该标签、in_inbox=0，拖到归档邮件 is_archived=1，拖到废纸篓 is_trash=1，pending_ops 依次为 move / archive / trash，ui.moveTargets.v1 记下目标；接替被移走会话的那封只显示、不标已读（与 mutateThreads 一致）。未验证：真实鼠标拖动、5px 阈值、Esc 取消和拖后 350ms 抑制点击（本机不允许用脚本合成鼠标输入） |
| 虚拟滚动与自动加载 | `useVirtualizer` | 26/54/84、overscan 8、最后 6 行内加载、每页 150 | `list_threads`(before, limit 151) | 不等高列表 | 原生已完成 | 大收件箱滚动；已实现：GPUI list() 只布局和绘制可见行（另加 400px overdraw；React 为 overscan 8 行），最后 6 行内画出时按 before 游标读下一页（limit 151），整页都已在列表中时接着读下一页，与 loadMoreThreads 一致。还没画出的行按 React 的 estimateSize 计入内容高度（日期 26、卡片 84、紧凑 54，加载更多 54；vendor/gpui list.rs 的 WAFTMAIL 补丁，第一次布局和宽度变化时不再丢掉），滚动条把列表上下内边距算进去（同 scrollHeight）。已验证：--demo list-e2e（tests/list_paging_e2e.rs，--seed-large 2000 的隔离数据目录，每一步与 core.list_threads 按同样条件整读的前 N 个逐条比对）滚到底 150→300、J 到页末 300→450，开窗时内容高度 12718px（各行估计合计 12706px）；读取下一页途中到达的刷新（例如打开会话自动已读后邮件代码发来的变化），以及刷新进行中要求的下一页，下一页都照样读到，不卡住也不丢（--demo list-e2e 中 300、416 封与数据库整读一致；单测 app/list.rs a_refresh_arriving_mid_page_never_stalls_or_drops_the_page）；t01 滚动条滑块浅色、深色都在 y=145–453，与 WebKit 相同（之前 142–565，偏长），t13 都在 379–687，滑块宽 4px、内缩 3px、全圆角与 React 相同；45k 合成邮箱（3 个账号，native/target/list-large，2026-12-14 用当时的完整版本复测）--demo list-perf 连续加载 40 页到 6153 行，每页 7.4–17.1 ms（中位 12.6 ms），之后内存 97 MB（峰值 185 MB）；切换账号中位 26.9 ms、文件夹 23.9 ms、标签 33.5 ms（各含读取）；首个列表帧 515–538 ms，比第二阶段的版本慢约 55 ms（交替启动 5 次：462–489 对 525–538 ms），抽样显示多出的时间在菜单设置（AppKit 的 Writing Tools 检查现在在 set_menus 里、开窗之前），不在列表代码，未二分确认；2026-12-14 复测（native/target/list-large，45k 会话）：14:26 机器负载约 32 时，加载更多每页 32.6–67.0 ms（集中在约 33 ms 和约 63 ms 两档），首个列表帧与 04:30 的版本交替启动各 5 次为 781–886 对 765–970 ms，40 页后内存 98 MB（峰值 186 MB）；15:42 负载 8–9.5 时与 04:30 的版本交替各 2 次：加载更多每页 6.5–23.1 ms（中位 14.2 / 10.3 ms）对 5.7–23.1 ms（中位 14.8 / 10.4 ms），相同，之前的 33 / 63 ms 是负载所致；切换中位 5.4 / 4.2 ms 对 24.2 / 25.9 ms；首个列表帧 689 / 708 ms 对 622 / 592 ms，慢 70–115 ms，原因未查明（负载 32 时各 5 次看不出差别）；首帧变慢的原因（2026-12-14 晚查明）：04:30 之后加入的 `warm_reader_fonts`（第一次 render_inbox 时在后台载入阅读区 8 个字体族）在 AppleTextSystem 的锁里向 CoreText 取字形（`apply_features_and_fallbacks` 约 208 ms），第一帧排版在 `layout_line` 里等这把锁（1 ms 采样 259 个）；另外文件夹计数移到后台后，与 start_mail 里同步的 `list_accounts` 争数据库读锁（189 个采样，“mail started”一步 240–255 ms）。修复：字体族的字形在锁外读取、锁内只登记（vendor/gpui_platform_apple text_system.rs `font_id`），预热放到第一帧画完之后（`on_next_frame`）；文件夹计数放到 WaftApp::new 自己的同步读取之后。复测（构建通道各 1 次，负载 9–27，`--demo list-perf-scroll`：首帧后连续滚动列表 2 秒）：滚动期间主线程等锁的采样，旧做法（锁内载入）29 个，新做法 0 个；最长帧间隔 29.0 ms 对 84.3 ms，新的那次主线程上有 AppKit 无障碍初始化等 `os_unfair_lock` 约 39 ms，与文字系统无关；首个列表帧 557 / 695 ms 对 04:30 版本 521 ms，各只跑 1 次且负载高，不能说明首帧已经恢复。list 密度行高见“列表密度”。滑块颜色（2026-12-14 复核）：与 WebKit 逐像素一致。把原生截图按其嵌入的显示器描述文件（本机 25G3ZM）用 ColorSync 转回 sRGB 后，t01 滑块主体浅色 c8c9cd 对 WebKit c8cacd、深色 414245 对 414245，背景 f6f7f9 / 121316 相同；整张截图所有平坦区域与参考图平均差 ≤0.7 级（滑块所在 192–223 级 +0.00）。之前记的“深约 7 级”是比较方法造成的：原生截图（screencapture）在显示器色彩空间，WebKit 参考图（ui-snapshot）是 sRGB，所有中间调都偏 2–8 级，不只是滑块（compare-ui 阈值 40 看不出）；WebKit 测试页里带透明边框的滑块与同色方块完全相同（c9cbce），并不更浅。剩余差别：① 圆角抗锯齿，每端 4 个像素差 2–4 级（GPUI 按像素中心到边的距离算覆盖率，WebKit 按面积）；② 在这台显示器上实际显示时，半透明颜色 WebKit 先换到显示器色彩空间再混合，GPUI 先混合再整窗转换，两边都用 screencapture 截取时原生滑块深 6–9 级（浅色 c1c2c6 对 c7c9cb，深色 393a3c 对 424345），所有半透明填充都一样；来自这台显示器描述文件的色调曲线（约 γ1.96，sRGB 约 2.2），未在其他显示器上验证。没有为这台显示器单独调滑块颜色 |
| 手动加载更多 | 列表底部 | “加载更早的邮件” | `list_threads` | — | 原生已完成 | 手动；已实现：还有更多时列表末尾显示“加载更早的邮件”，读取中显示“正在加载…”并半透明、不可点（py-3；按钮 px-4 py-1.5、12px 中等字重、wash 底）；已验证：--demo list-e2e（tests/list_paging_e2e.rs，--seed-large 2000 的隔离数据目录，每一步与 core.list_threads 按同样条件整读的前 N 个逐条比对）核对按钮只在还有更多时出现。窗口实测在第二页注入一次读取失败，保留首屏 150 条，重绘不会反复自动请求。鼠标点击按钮重试，核对前 300 条与数据库一致。J 键与换邮箱后滚动仍能自动分页。 |
| 选中项跟随滚动 | `:839-866` | `align auto` | — | scroll-into-view | 原生已完成 | 连按 ↓；已验证：与 scrollToIndex(idx, { align: "auto" }) 相同（scrollPaddingStart 6、scrollPaddingEnd 14，滚动容器 py-1.5）：选中行伸进最后 8px 时滚到离底部 8px，伸进最前 12px 时滚到离顶部 12px，否则不动；t13（选中行在首屏以下）与 WebKit 截图对比列表区浅色中文 0.40%、深色中文 0.31%、浅色英文 0.95%，上下错位 0px（之前不跟随时 10.48%），滚动条位置相同；t01 打开第一封时列表不动（--demo list-e2e 核对仍在顶部）。和 scrollToIndex 一样只滚一次：选中后马上被别的操作滚动时以那次滚动为准（--demo list-e2e 打开会话的同时滚到底，300ms 后仍在底部；去掉这一点时该 e2e 在“page 2 again”卡住，列表被拉回顶部）；J 走到已加载的最后几封时读下一页（--demo list-e2e，选中项为原来的最后一封）。2x 下 t16 的行低 1 个设备像素（2026-12-14 修复）：WebKit 的列表从 y 141.625 开始，`clientHeight` 取 678（边缘四舍五入后的整像素），滚到底时 `scrollTop` 为整数 782（WAFT_UI_EVAL 读出：scrollTop 782、clientHeight 678、t16 行顶 729.625）；原生按 678.5 计算，停在 781.5，行在 2x 低半个逻辑像素。现在 GPUI list 按 WebKit 的 clientHeight 计算可滚动范围、`scroll_to_reveal_item` 和填满检查（vendor/gpui list.rs `client_height`，仅 CSS 文字盒模式），`reveal_shift` 也用同一高度并停在整像素。离屏截图对比（--snapshot 对 ui-snapshot --hidpi，选中 t16）列表区：2x 浅色中文 2.32% → 0.02%、深色中文 2.09% → 0.01%、浅色英文 2.35% → 0.04%；1x 为 0.01% / 0.01% / 0.05%（之前 0.19% / 0.17% / 0.05%）；tests/list_paging_e2e.rs 复跑通过 |
| 同步 / 写入进度底栏 | `:1405-1520` | 4 种文案，高度动画 | `waftmail://sync-status` | — | 原生已完成 | browser:account-sync、browser:sync-storage；已实现：4 种文案和“重试”/“去处理”按钮，需要重新授权时红字加“重新授权”/“更新密码”，出现和消失时高度动画 0.16 s（窗口打开时已有的不动画），列表为空时盖在列表底部；已验证：截图对比（亮色 zh-CN 1280×820，React 用 webkit-window-capture）（列表区 / 底栏区）需要重新授权 0.91% / 0.53%，同步中 0.93% / 0.50%，更新密码表单 1.14% / 1.78%（焦点环差异见“更新密码”）；高度动画录帧对比（WAFT_MOTION_TRACE 逐帧记录原生高度，React 在 WebKit 里逐帧记录 getBoundingClientRect，各 3 次）：状态变化后不透明度 0–4 ms 开始（React 1–7 ms），高度晚一帧、16–22 ms 开始（React 18–23 ms，framer-motion 先量 auto 高度），0.16 s EASE_APPLE；逐帧高度与 React 平均差 0.65–1.75 px、最大 2.4–5.2 px（出现、消失各 3 次）；原生满高 30 px，React 29.5 px；“去处理”打开设置 › 账号见“待核对同步操作” |
| 重新授权、更新密码 | 底栏 | 浏览器 OAuth；密码内联表单 | `start_oauth_account`、`update_account_password` | — | 原生已完成 | 模拟 needsReauth；已验证：重新授权见 4.10“重新授权”（--demo mail-oauth-e2e（tests/oauth_app_e2e.rs：测试扮演浏览器并核对授权页；令牌和 Graph 请求经测试的回环代理只到 login.microsoftonline.com、graph.microsoft.com 两个名字的替身，核对 PKCE verifier；不联系 Microsoft））；更新密码内联表单见 4.10“更新密码”（--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录））。未验证：真实 OAuth 账号 |
| 去处理 | 底栏 | 打开设置的 `accounts` 页 | — | — | 原生已完成 | 属同步底栏（不是决策模型）；已验证：见“待核对同步操作”（--demo mail-accounts-e2e，底栏“去处理”打开设置 › 账号） |
| 操作 toast 与撤销 | `mutateThreads` | `ACTION_LABELS` 加 `UNDO_ACTION`；乐观更新，选中项前移 | `mutate_threads` | toast 系统 | 原生已完成 | 逐个动作检查；已验证：核心测试 thread_changes.rs（动作与撤销）；移动：--demo move-e2e 在隔离的示例库上移到标签“账单”、归档邮件和（经更多菜单）“旅行”，toast“已移到「…」”，3s 内按撤销，sqlite3 核对移动后与撤销后的 threads 和 pending_ops；已加载 450 封时归档：会话立即从列表移除、选中下一封，刷新后仍为 450 封、下一封仍选中（--demo list-e2e（tests/list_paging_e2e.rs，--seed-large 2000 的隔离数据目录，每一步与 core.list_threads 按同样条件整读的前 N 个逐条比对））；用户认可的改进（2026-12-13，不算偏差）：在已归档里取消归档、在已加星标里取消星标、在垃圾邮件里标为非垃圾、取消稍后处理时，会话立即离开列表，React 要等下一次刷新才移走；单测 app/list.rs un_archiving_unsnoozing_not_spam_and_unstarring_leave_their_folder_at_once |
| 移至废纸篓前确认 | `confirmBeforeTrash` | 默认关闭 | — | 确认框 | 原生已完成 | browser:account-sync（trash confirmation）；已验证：开启后 --demo drafts-trash 端到端出现确认框 |
| 废纸篓内恢复 | `deleteEntry` | 菜单、hover、批量栏都变成“恢复” | `mutate_threads`(restore) | — | 原生已完成 | browser:drafts-trash；已验证：工具栏、右键菜单、hover 胶囊变为恢复；批量栏在全部已勾选的会话都在废纸篓时显示“恢复”（规则单元测试 `the_buttons_follow_any_unread_all_starred_and_all_in_the_trash`）；批量栏窗口截图对比：`--demo multiselect-trash`（全部示例会话放进废纸篓、打开废纸篓、勾选第 2–4 行，参考页 ui-reference/main-window.tsx 同名 demo），scripts/compare-list-states.sh，浅/深 × zh-CN/en：批量栏 0.00%、列表 0.06%、整窗 0.07–0.10%（screenshots/multiselect-trash-light-zh-CN / dark-zh-CN.webkit-vs-gpui.png）。批量栏“恢复”到服务器：tests/restore_e2e.rs（--demo restore-e2e，本地 IMAP/SMTP，只连 127.0.0.1；每步后测试读服务器上每封信所在文件夹） restore 步骤，打开废纸篓、⌘ 点选 trash 1、trash 2，点批量栏“恢复”：两封离开废纸篓列表、回到收件箱列表，pending_ops 清空后服务器上两封都在 INBOX，trash 3 仍在 Trash；批量栏“恢复”窗口验证（e2e `tests/multiselect_e2e.rs`，2026-12-14 构建通道经 scripts/e2e.sh 单次运行）：两封移到废纸篓后进入废纸篓、⌘ 勾选两封，批量栏只显示“恢复”不显示删除，点“恢复”后库里两封都回到原来的状态（只读查库）、勾选清空、离开废纸篓列表，回到收件箱一切如初 |
| 草稿箱中删除即舍弃 | `deleteEntry`、`discardDrafts` | 8s 内可撤销 | `discard_drafts`、`save_draft`、`restore_messages` | — | 原生已完成 | browser:drafts-trash、unit:draftDiscard；已验证：model.rs 单测（移植 draftDiscard 用例）、--demo drafts-trash 端到端（8s 撤销） |

### 4.4 阅读器

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 阅读器空态 | `ThreadReader.tsx:978-1023` | 写邮件、搜索；提示行；待办视图文案不同 | — | 容器宽度断点 560 / 600 | 原生已完成 | 亮暗截图；工具栏只有左边的写邮件和右边的搜索（与 React 没有 activeDetail 时相同，和“加载骨架”同一个工具栏，截图见下一行）。提示行“↑ / ↓ 切换 · E 归档 · L 稍后 · ⌘K 搜索”（非 macOS 为 Ctrl+K）和 React 的间距（图标 mb-3、标题 13.5px、提示 11.5px mt-1，行高 1.5 倍）已补上；已验证：list-empty-archive 截图对比，阅读器区域浅色中文 0.49%→0.10%、深色中文 0.40%→0.05%、浅色英文 0.49%→0.23%，图标、标题、提示的行位置与 WebKit 完全相同（387–430、447–459、470–482），英文提示行左右各宽 3px（英文字宽，与其他英文对比相同）。待办视图文案“选择一项待办查看原邮件”已补（todos 阅读器区域 0.03–0.08%（4 种外观））。宽度断点已核对（2026-12-14）：搜索 pill 按阅读器宽度走 layout.rs search_pill（≥600 显示“搜索”和 ⌘K，560–599 只显示“搜索”，<560 只剩放大镜，单测与 React 的 @min-[560px]/@min-[600px] 相同），空态工具栏用的就是它；list-empty-archive 在窗口 1280/1170/1150/1140/1100（阅读器 692/582/562/552/512，跨两个断点）与 WebKit 对比，pill 墨迹框逐像素相同（ui-bbox，如 562 宽 x 1078–1119、512 宽 x 1062–1073），工具栏 0.00–0.30%、阅读区 0.00–0.03%（浅中、深英）；同时修正：空态和加载骨架的工具栏去掉了从打开会话工具栏抄来的 1px 透明下边框（React 无 activeDetail 时的 52px 工具栏没有 border-b），写邮件图标原来比 WebKit 高 1px（y 19–31 对 20–32），修正后相同，空态工具栏 0.63–1.08% → 0.00–0.30%；list-reader-loading 复测 0.00–0.05%（4 种外观） |
| 加载骨架 | `ReaderSkeleton :598-619` | pulse | — | — | 原生已完成 | 慢速打开截图；已验证：会话在后台读取还没返回时显示（app/detail.rs，与 selectThread 一致：内存里有的会话直接显示）；--demo list-reader-loading（读取永不返回，与 fixture 相同）与 WebKit 截图对比阅读器区 0.26–0.31%，整体 0.32–0.46%（浅色/深色 × 中文/英文，两边 pulse 都定格）；--demo list-e2e 核对读取期间显示骨架、被后来的打开取代的读取被丢弃但留在内存；正文的解析、样式和排版移到后台线程（2026-12-14，app/thread_reader.rs 的正文任务，优先级 High），UI 线程只装上做好的正文；本机 --demo thread-open-timing（阅读器样本（之前 81 份、之后 82 份）依次作为会话最后一封打开，以及 3000 个会话的大邮箱前 40 个依次打开）：每次打开占 UI 线程的时间中位数 样本 23.5→0.3 ms、大邮箱 24.8→0.1 ms（p90 27.2→1.7、28.9→5.0 ms）；正文第一次画出 样本中位数 24.9→15.1 ms（p90 29.1）、大邮箱 27.9→9.3 ms（p90 32.0），最差一帧中位数 23.0→8.4 ms、23.8→8.4 ms（2026-12-14 18:25 scripts/prebuilt.sh 重测，含共用字体上下文；分段（WAFT_PERF）：等后台 0.0–0.1 ms、做正文 8.7 / 1.9 ms、交回 UI 线程 1.0 / 1.5 ms；17:38 那次每个后台正文各扫一次系统字体，首画为 51.8 / 59.5 ms） |
| 窄屏 overlay 与返回 | `App.tsx:410` | x 20 滑入 180ms；返回即取消选择 | — | — | 原生已完成 | 缩窄窗口；已验证：单栏时打开会话，列表 160ms 退出（x 0→−12、淡出），然后阅读器 180ms 从 x 20 滑入；“返回列表”即取消选择，反向播放（`layout.rs` `Presence`，单元测试 4 个）。e2e：963 宽时打开会话进入阅读器，返回后回到列表；740 宽时同样。逐帧对比 WebKit：两段曲线一致，原生约早一帧；阅读器挂载那一帧在原生较慢（60–90ms），所以进入从挂载后的下一帧算起（`Presence::frame`），WebKit 挂载帧约 40ms |
| 工具栏玻璃化 | `:1258` | 滚动超过 16px 切换为 glass，200ms | — | 背景模糊材质 | 原生已完成 | 滚动截图；已验证：滚到第 3 封（--demo thread-focus:2）时工具栏换成 glass 底色加背景模糊 22px、饱和度 1.65，与 React 截图对比工具栏亮 1.60%、暗 1.29%，与未滚动时相同（2026-12-13 用 --data-dir --seed 的 7 封会话重测为亮 1.69%、暗 1.35%：静止时的 glass 样式代码未变，样例库这封没有附件行，毛玻璃下面的内容不同）；200ms 过渡已实现（app/reader.rs toolbar_glass）：transition-all 的默认曲线 cubic-bezier(0.4,0,0.2,1)，底色与边框按预乘颜色插值，blur 0→22px、saturate 1→1.65 同步，中途反向按已走的比例回退；曲线数值与 motion/CSS 一致（单测 cubic_bezier_matches_motion_and_css、a_reversed_transition_takes_the_time_it_had_covered）；过渡过程本身没有逐帧截图 |
| 归档 / 稍后 / 删除三段胶囊 | 工具栏 | `deleteEntry` 三态 | `mutate_threads`、`discard_drafts` | liquid pill 样式（以计算样式为准） | 原生已完成 | 草稿箱、废纸篓场景；已验证：草稿箱舍弃、废纸篓恢复（--demo drafts-trash）；main-window 截图对比 |
| 搜索胶囊 | 工具栏 | 打开命令面板；按宽度断点变化 | — | — | 原生已完成 | `layout.rs` `search_pill`：点击打开命令面板。阅读区宽度小于 560 时只显示图标，从 560 起加上“搜索”，从 600 起再加上快捷键（macOS 为 ⌘K，Windows 和 Linux 为 Ctrl+K）。悬停时文字变深，并显示带快捷键的提示。单元测试 `the_breakpoints_are_the_apps`、`the_search_key_is_the_platforms_primary_modifier_and_k` 通过。截图对比（scripts/compare-ui.sh，另加 1150 和 1000 两种宽度）：胶囊所在的左侧按钮组在以下各组合中均为 0.00%：1280 宽的浅色中文、深色中文、浅色英文、深色英文，1150 宽和 1000 宽的浅色中文、深色英文。e2e `multiselect_e2e`：1280 宽显示文字和快捷键，600 宽只剩图标（屏幕放不下 1280 时按实际阅读区宽度判断）。按下时的缩放（0.97，150ms）和文字颜色过渡（120ms ease）已补上（`pointer_motion.rs` `PressPill`、`layout.rs`），并修正了重绘时动画被提前截断的问题（之前颜色只走到 86%、缩放停在 0.9709）。逐帧对比（WebKit 在 webkit-interact 窗口里用页面内鼠标事件驱动 React 主窗口逐帧记录；原生 `--demo motion-search-pill` 加 `WAFT_MOTION_TRACE=1`），四种外观各 5 步：拟合时长 WebKit 缩放 142–150ms、颜色 117–121ms，原生 149–150ms、120ms，曲线相同；各自从事件起算的最大进度差 1.5–27.7%，差在起点（WebKit 首帧在事件后 14–28ms 才变，原生 6–13ms），不在曲线。快捷键前按 React 的 `kbd … ml-0.5` 在按钮的 gap-1.5 之外再留 2px（2026-12-14 补上，此前缺少）；t01 屏幕截图对比的工具栏区（浅色中文、深色中文、浅色英文）：补上前 0.63% / 0.31% / 0.62%，补上后 0.28% / 0.03% / 0.28%，浅色剩下的 101 个像素里 73 个是窗口右上角的圆角（屏幕截图有圆角，WebKit 参考没有），其余 24 个（0.07%）；离屏截图（--snapshot 对 WebKit ui-snapshot --hidpi）1x 为 0.06% / 0.03% / 0.06%，2x 为 0.02% / 0.01% / 0.02% |
| 回复 | 工具栏 R、每封 hover 按钮 | 回复最新的非草稿邮件 | `get_message_body`、`open_compose_window` | — | 原生已完成 | 多封会话；已验证：回复辅助函数 1575 例与 TS 一致；每封邮件的回复按钮（折叠卡片悬停才显示，展开卡片常显，截图核对）；--demo thread-reply:3 端到端打开写信窗口，收件人、主题、引用均取自第 4 封 |
| 全部回复 / 转发 | 菜单、每封按钮、Shift+R、F | 转发时先准备原附件 | `prepare_forward_attachments` | — | 原生已完成 | 手动；已实现：每封邮件的全部回复、转发按钮，与回复走同一路径（thread_reader.rs `reply_from_card`）；转发先准备原附件（`prepare_forward_attachments`，需要时从服务器读取）；已验证：--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录） 转发带原附件，模拟 SMTP 收到一封且附件字节一致 |
| 星标动画 | 工具栏 S | `scale [1,1.28,0.94,1]` `SPRING_TACTILE` | `mutate_threads` | spring 关键帧 | 原生已完成 | 星标切换和实心琥珀色已完成；缩放动画核对后确认 React 实际不动，原生也不加：motion 14.14 的 spring 只取首尾两个关键帧（generators/spring.mjs：origin = keyframes[0]、target = keyframes[last]，生产构建不检查“spring 只支持两帧”），`[1,1.28,0.94,1]` 是从 1 到 1，0ms 就静止（node 直接调 motion-dom 的 spring，0/16/50/100/200ms 全是 1、done）；`initial: scale 0.7` 在挂载的同一任务里 1ms 内被改回 1，没有一帧画出来（2026-12-14 WebKit 实测：按 ThreadReader 原样写的 motion.span 单独打包（native/target/star-probe），webkit-interact 真实点击 3 次，每个 rAF 读 computed transform 都是 none，只有 MutationObserver 看到 scale(0.7)→none 相隔 1ms）；`transition-colors` 在重新挂载的 svg 上也不起作用，颜色是瞬间换的，与原生一致 |
| 更多：提取待办 | 菜单 | 按候选邮件规则；toast.loading 流程 | `extract_mail_todos` | 显示条件 | 原生已完成 | 已验证：tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库） ai off / extracted / again 步骤（AI 未启用时打开 AI 设置；extracted 步骤打开“更多操作”，提取待办在第三项（转发之后），经窗口事件分发真实点击它；toast 依次为“正在提取…”“新增 2 项待办”，再提取为“没有发现新的待办”；请求只含这封邮件）；菜单在会话的邮件读到之前打开时，读到后补上这一项（同 React 重新渲染，app/todos.rs offer_todo_in_open_menu）；与 WebKit 对比（1x，--demo reader-menu / reader-menu-move）：浅深 zh-CN 菜单区 0.00%、含移到子菜单 0.01%，浅深 en 0.02% / 0.02%（参考页原先按中文 aria-label 找“更多操作”，en 下菜单没打开，ui-reference/main-window.tsx 改用 uiText 后可比；screenshots/reader-menu-*.webkit-vs-gpui.png） |
| 更多：移到子菜单 | 菜单 | 最近使用排序、文件夹颜色、“查找文件夹…” | `mutate_threads`(move) | 子菜单定位 | 原生已完成 | 手动；已验证：截图对比（子菜单 0.15%，最近用过“账单”时 0.15%，深色 0.07%）；--demo move-e2e:menu:旅行 端到端（移动与撤销，sqlite3 核对）；选项逻辑单测 move_targets.rs |
| 更多：已读 / 未读、垃圾 / 非垃圾 | 菜单 | 会话级垃圾邮件由 store 确认 | `mutate_threads` | — | 原生已实现，未验证 | 手动；更多菜单开发中 |
| 下载 EML | 菜单、导出模态 | toast 显示后端返回的文本 | `export_message_eml` | — | 原生已完成 | 手动；已验证：端到端 tests/reader_export_e2e.rs（2026-12-14 本机构建通道连续 3 次通过；--demo reader-export-e2e：回环 IMAP/SMTP 与本地 HTTPS 图片服务器、隔离数据目录；下载目录可注入，测试里指向数据目录下的 reader-export-e2e/downloads，从不写 ~/Downloads；要打开的链接、文件和访达选中只记录不打开）：写出“Quarterly export check.eml”，toast 原样显示后端文本“已下载邮件到下载文件夹：路径”，文件与 `get_message_raw_source` 的结果逐字节相同；mail-parser 读出主题、Message-ID、List-Unsubscribe 正确，只含最后一封、不含附件；core 单测 the_export_is_the_preview_written_to_downloads（同名另取新名，找不到邮件时“未找到该邮件记录”）。待决定：这句 toast 是后端中文原文，React 在其他语言界面下也不翻译（目录里已有译文），原生照做 |
| 导出正文预览 | 菜单 | 自绘模态；复制源码；下载；没有 Esc | `get_message_raw_source` | 是否补上键盘支持需产品决策 | 原生部分完成 | 截图；已验证：截图（scripts/compare-reader-export.sh reader-export-source，与 React 同一份导出文本）：模态 亮 0.01%、暗 0.00%、英文亮 0.04%、英文暗 0.02%（其中标题栏 0.00% / 0.00% / 0.34% / 0.31%，英文剩下的只是三个图标收缩到小数宽度后的栅格化差别；docs/native-rewrite/screenshots/reader-export-source-*.webkit-vs-gpui.png；整窗 1.2–1.4% 是原生画出的 backdrop-blur-xs，WebKit 截图里没有），换行位置与 WebKit 逐行相同；复制源码（剪贴板与导出一致，“已复制导出正文”，按钮 1.5s“已复制”）、下载 .eml 与菜单同一路径、点背景关闭、换会话关闭；端到端核对模态文本与导出一致，选中全文按 ⌘C 得到的是显示的文本（CRLF 为一个换行），不含零宽空格。break-all 用 GPUI 的 break_all()（文字系统按 WebKit 的 InlineContentBreaker 实现：溢出的词在放得下的最长处断开，不在标点前断开），本模态的 41 处换行与 WebKit 逐处相同。入场与退场同 AnimatePresence（背景 TRANSITION_FAST 淡入淡出，面板 SPRING_GENTLE 从透明、下移 8px 进来，退到透明、下移 6px 再移除，减弱动态效果时位移直接到位、透明度照常变化；单测 the_modals_come_in_and_leave_as_animate_presence_plays_them，端到端核对关闭后先播退场再移除；过程没有逐帧截图）。和 React 一样没有 Esc（建议补上，需产品决策）。行高照 WebKit 的 LayoutUnit 取 18.390625px（18.4px 按 1/64px 向下取；之前用 18.4px，第 9 行起有 6 行比 WebKit 低 1px，占当时差异像素的 98%，29 行的实测位置只有这个模型吻合）；英文标题栏里图标和 ✕ 也随按钮收缩（WebKit 实测标题图标 15.27px、按钮图标 13.16px、✕ 按钮 26.44px）。字形本身没有差别（docs/native-rewrite/screenshots/reader-export-source-glyphs-*.webkit-vs-gpui.png，放大 4 倍，差异图无红点）；原生截图在显示器色彩空间、WebKit 参考图是 sRGB，背景相差 1 级，转到同一色彩空间后一致。原生缺：面板 0.96↔1 的缩放（GPUI 不能缩放整个元素，确认框同样没有） |
| 打印 / PDF | 菜单 | 隐藏 iframe 打印，只含最后一封，不加载远程图 | `get_message_body` | 原生打印或 PDF 管线 | 原生部分完成 | 生成 PDF 对比；已验证：macOS：打印文档照 React 模板生成（app/reader/print.rs：标题、发件人/收件人/抄送/时间行、样式、data-waftmail-link 还原成 href；单测 the_document_is_the_apps、links_get_their_targets_back，times_read_as_webkit_writes_them 核对 6 种界面语言的 toLocaleString 格式），重新清洗且不放行远程图，用阅读器自己的渲染器排成 PDF（crates/mail-print，无 WebView），交给系统打印面板（可另存 PDF）；端到端 tests/reader_export_e2e.rs（2026-12-14 本机构建通道连续 3 次通过；--demo reader-export-e2e：回环 IMAP/SMTP 与本地 HTTPS 图片服务器、隔离数据目录；下载目录可注入，测试里指向数据目录下的 reader-export-e2e/downloads，从不写 ~/Downloads；要打开的链接、文件和访达选中只记录不打开） 写到文件：1 页，PDFKit 读出标题 Quarterly export check 与“发件人：/收件人：/时间：”三行、LAST-MESSAGE-MARKER、链接文字 Your account，不含前一封的 EARLIER-MESSAGE-MARKER；PDF 里只有 1 个图片对象（内嵌 cid 图），远程图没有加载（图片服务器只收到阅读器自己的 1 次请求）。排版照 WebKit 打印（2026-12-14 实测 WKWebView printOperation 存 PDF 得出）：按可打印宽度的 1.25 倍排版（印出来 80%，最多缩到 1/2），不印背景，太浅的文字按 WebKit 省墨规则加深（mail-print Rendering::WEBKIT；单测 text_too_light_for_paper_is_darkened_as_webkit_does，pdf 测试 a_mail_prints_as_webkit_prints_it）。与 React 打印对比：同一封信（React 打印模板）用 WKWebView 打印存 PDF 与原生 PDF 并排（screenshots/reader-export-print-a4-light-zh-CN.webkit-vs-gpui.png，A4、2 倍渲染）：都是 1 页，行、表格、图片、链接、页脚位置一致，整页 3.86%，全部来自原生内容整体高约 1pt、左约 0.5pt（原生右移 1pt、下移 1pt 后整页 1.80%，各区 3–8%，余下是字形边缘与图片边缘插值）。Windows：PrintDlgExW 选打印机后用 GDI 按页送 300dpi 位图；Linux：xdg-desktop-portal 打印（PreparePrint 对话框 + Print 送 PDF），没有 portal 时生成 A4 PDF 用系统查看器打开；两者共用页面光栅化（tiny-skia，单测 a_page_is_drawn_where_the_layout_puts_things，pdf 测试 pictures_of_pages_look_like_the_vector_pdf 与矢量 PDF 逐页比对），只经 scripts/check-cross.sh 类型检查，未在 Windows/Linux 上运行。注意：React 在 macOS 上这个菜单很可能没有反应（Tauri 只在主 frame 改写 window.print，wry 没实现 WKUIDelegate 的 iframe 打印回调；实测 WKWebView 不实现该回调时 iframe 的 print() 无任何效果），Windows/Linux 上 WebView 自带打印。原生缺：打印面板本身未截图（测试里不弹）；Windows/Linux 的 PDF 是位图（文字不可选）；Wayland 下打印对话框没有父窗口 |
| 拷贝邮件信息 | 菜单 | 主题加发件人 | — | 剪贴板 | 原生已实现，未验证 | 手动；更多菜单开发中 |
| 深色调暗开关 | 菜单、设置 | 关闭时正文显示为白纸卡片 | `save_settings` | 两种外观 | 原生已实现，未验证 | 亮暗截图；已验证：设置页开关 --demo settings-e2e 端到端（sqlite3 核对，未知字段保留）；未验证：更多菜单里的开关（与设置页共用写入路径） |
| 菜单：打开退订页 | 菜单 | 仅 https | `open_mail_link`、`preview_mail_link` | — | 原生已完成 | 手动；已验证：只有 List-Unsubscribe 含 https 地址时出现在菜单末尾（单测 only_https_unsubscribe_pages_are_offered），经 app/links.rs 的链接检查打开；截图 reader-export-menu 菜单区 亮 0.00%、暗 0.00%、英文亮 0.04%、英文暗 0.03%（docs/native-rewrite/screenshots/reader-export-menu-*.webkit-vs-gpui.png）；端到端记录到打开 https://lumen-news.example/unsubscribe?u=42。React 检查期间菜单项显示“正在打开…”，原生的检查是同步的，不会出现 |
| 退订 | “更多”菜单末尾（0.5.7 前是发件人旁的 chip，容易误触，#123） | 一键退订后归档可撤销 / 打开页面 / 写退订邮件 | `unsubscribe_message`、`mutate_threads` | 三个分支 | 原生已完成 | 各种 List-Unsubscribe 邮件；只在邮件带可用的退订地址时出现（core 单测 the_reader_knows_how_a_list_would_be_left）；一键退订先弹“退订这个发件人的邮件？”，默认停在“取消”；三个分支都已接上（app/reader/export.rs `unsubscribe`）：一键退订成功后静默归档并给“撤销”，失败改开退订页并提示“未能直接退订，已改为打开退订页面”，mailto 打开写信窗口；进行中 toast 显示“正在退订…”。已验证（端到端 tests/reader_export_e2e.rs，2026-12-14 本机构建通道连续 3 次通过）：打开页面分支（经链接检查打开页面）；一键退订分支：回环 HTTPS 站点只收到 1 次 RFC 8058 请求（POST /unsubscribe/one-click?u=7，正文 List-Unsubscribe=One-Click），随后 toast“已退订，邮件已归档”带“撤销”，点撤销后回到收件箱；写退订邮件分支：打开写信窗口，收件人 leave-notes@lumen-news.example、主题 Unsubscribe notes、正文取自 mailto，从收信账号发出；core 单测 a_list_message_is_left_through_its_page_without_a_one_click_header |
| 复制发件人邮箱 | 邮件头 | 视口 ≥640 才显示 | — | 断点按视口宽度 | 原生已实现，未验证 | 手动；点击复制并提示“已复制 …”；原生窗口最小宽度 740，断点不会触发，按钮常显 |
| 收件人详情 | `MessageRecipients` | 摘要行加 popover | — | — | 原生已完成 | browser:reader-details；已验证：--demo thread-recipients:3 与 React 截图对比，弹层亮 2.59%、暗 1.93%，阅读区亮 0.87%、暗 0.54%（差异为 WebKit 行高 17.4 的小数行位置造成的文字抗锯齿）；单测 recipients_read_as_message_recipients_shows_them |
| 卡片展开 / 折叠 | header、箭头 | 默认展开源邮件或最后一封 | — | 箭头 spring 动画 | 原生已完成 | 多封会话；已验证：7 封会话与 React 截图对比（thread / thread-middle / thread-collapsed，阅读区亮 0.91% / 0.66% / 0.91%，暗 0.48% / 0.37% / 0.48%）；折叠的卡片不加载正文，收起即释放（展开收起 1000 次后 footprint 58→56 MB、存活堆不变）；单测 the_newest_or_the_searched_message_is_expanded；箭头 spring 动画已实现（SPRING_SNAPPY 520/38/0.9，rotate 0 ↔ -90°，中途反向保留速度，静止后换回静态图标），单测 springs_move_as_motion_moves_them 与 motion 14.14 自己的 spring 在 0/50/100/150/200ms 的角度和 264ms 的静止点一致；React 一侧已逐帧核对（2026-12-14，按 ThreadReader 原样写的箭头 motion.span 单独打包，WebKit 里点击后每个 rAF 读 computed transform：8/27/42/58/76/91/108ms 为 -1.4/-11.6/-23.8/-37.5/-51.4/-61.2/-70.0°，约 275ms 停在 -90°），与 motion 的 spring 解析值逐帧最多差 1.7°（WAAPI 用 linear() 近似弹簧的误差），也就是 WebKit 画的就是原生单测核对过的那条曲线；正文展开/收起的 0.2s 淡入淡出（AnimatePresence + TRANSITION_BASE）已实现：opacity 走 TRANSITION_BASE（200ms，EASE_APPLE），收起时正文留到淡出结束，中途反向从当前值重新走满 200ms（与 motion 一致，单测 an_animation_turned_back_takes_the_whole_duration_as_motion_does）；逐帧核对（2026-12-14）：原生用 --data-dir --seed 的 7 封会话跑 --demo thread-fold:6，加 WAFT_MOTION_TRACE=1（thread_reader.rs 打印每帧箭头角度和正文不透明度），最新一封收起、展开、收起、展开，间隔 300ms，跑 2 次共 7 段；WebKit 用按 ThreadReader 原样写的箭头 motion.span 和 AnimatePresence initial={false} 的正文 motion.div 单独打包，同样 4 段跑 2 次；每段按开始时刻拟合，WebKit 不透明度与 EASE_APPLE 200ms 最大差 0.010、箭头与 SPRING_SNAPPY 最大差 0.43°，起始延迟 0–1.9ms；原生不透明度最大差 0.0013、箭头 0.17°，延迟 0–0.3ms，展开和收起都一样，曲线一致；第一次记录时发现原生每次收起在开始后约 139–144ms 起整个窗口停画约 65–80ms（箭头最后约 8° 一步跳到 -90°），原因是箭头和正文的 Animation 时长按“本次渲染时剩下的时间”给，而 GPUI 每次渲染都重读时长、却从第一次渲染起计时，动画只走到一半左右就不再请求帧；已改为 Spring::span() / Transition::span()（整段时长，每次渲染相同，motion.rs，另一位助手修正，同类问题 flow.rs、reader.rs 一并改）；修正后重录 2 次共 8 段：箭头每段一直出帧到 260–262ms 静止、正文到 196–200ms，没有间隙（只有一处单帧 12.5ms），拟合不透明度最大差 0.0016、箭头 0.16°，延迟 0–0.3ms；卡片头的日期照 ThreadReader 的 toLocaleString（month short、hour12:false，跨年加年份）按系统 jsc（与 WebKit 同一份 ICU）逐字核对 6 种语言（单测 the_reader_heads_date_reads_as_to_locale_string，2026-12-14 修正：英文原为 “Dec 10, 09:05”，WebKit 是 “Dec 10 at 09:05”；法文、西文原为数字日期，WebKit 是 “10 déc. à 09:05”“10 dic, 09:05”） |
| 已回复标记 | 邮件头 | `isAnswered` | — | — | 原生已完成 | isAnswered 为真时，列表和邮件头显示同一 14px 图标，鼠标悬停提示与无障碍名称共用六语文案。reader_link_tab_e2e 在合成邮件上开关该标志，验证 macOS 窗口中注册的两处提示同步出现、消失。未实测读屏。 |
| 草稿继续编辑 | chip | uncertain 时先 `window.confirm` | `edit_local_draft` | 原生确认框 | 原生已完成 | 草稿场景；已验证：重新打开草稿；tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录）：最后一个 SMTP 回复丢失使投递结果待确认，未确认时 core 拒绝编辑（“请先在已发送中核对这封邮件”），阅读器显示待确认；确认框答“取消”不开窗口，答“确定”后 edit_local_draft(id, true) 打开草稿，再发送后模拟 SMTP 只多 1 封；确认框本身是系统对话框，端到端用脚本代答（文案同 window.confirm，未截图） |
| 舍弃单封草稿 | chip | 无确认，8s 内可撤销 | `discard_drafts` | — | 原生已实现，未验证 | browser:drafts-trash；舍弃与撤销的核心逻辑由 tests/drafts.rs 覆盖 |
| 投递状态标签 | 邮件头 | queued / failed / uncertain | `waftmail://delivery` | — | 原生已实现，未验证 | 断网发信；按 local_state 显示标签；发信已接入（--demo mail-e2e），标签本身没有在端到端中核对 |
| 阅读器 OTP 条 | 正文上方 | 复制后显示“已复制”1.4s | — | 动画 | 原生已完成 | 手动；已验证：t02 与 React 截图对比（scripts/compare-ui.sh … t02），邮件头加验证码条亮 0.56%、暗 0.32%、英文 0.74%，正文 0.13% / 0.11% / 0.16%；复制与“已复制”1.4s；按钮标签切换按 AnimatePresence mode="wait"：“复制”0.14s（EASE_APPLE）缩到 0.85 淡出，“已复制”以 SPRING_TACTILE 从 0.6 弹入，1.4s 后反向；单测 the_copy_label_swaps_as_animate_presence_does 用 motion 自己的数值核对；“已复制”状态与切换过程没有截图对比 |
| 远程图片屏蔽与单封放行 | 屏蔽条 | 按风险等级决定是否默认放行；放行按 `bodyVersion` 生效 | — | 网络策略 | 原生已完成 | 带图邮件；已验证：默认放行同 useDefaultRemoteImages（未开阻止远程图片、非垃圾邮件、风险 safe/caution），“显示这封邮件的图片”按 bodyVersion 放行、换封后失效（单测 remote_pictures_load_by_default_only_for_checked_mail、showing_a_mails_pictures_allows_that_version_of_it）；端到端 tests/remote_images_e2e.rs（本地 IMAP + 本地 HTTPS 图片服务器，不联网）：设置开时 A 显示“已屏蔽 4 张远程图片”、0 次请求，关掉后加载、正文随迟到 1.5s 的图片长高 387→569px；C 默认加载；B 按按钮后加载 2 张、再切换设置不受影响，换封再打开重新屏蔽；服务器核对每张图的请求次数、追踪像素与 http（直连或重定向）0 次、不带 Cookie/Referer/Authorization/Origin/Accept-Language；屏蔽条与 React t13 截图对比：该区域亮 1.45%、暗 1.43%、英文 2.12%（WebKit 的下划线在 g 的下伸部分断开，GPUI 不断开）；网络策略见 crates/remote-images 文档（只走 https、无凭据、最多 5 次重定向且每跳复核、连接 10s/总 30s、单图 16 MiB、解码 ≤16MP、.test/.example/.invalid 不发 DNS）；内存：60 封各 6 张图来回切换存活堆持平 36.8 MB。跨邮件图片缓存（2026-12-14，crates/remote-images/src/cache.rs，同 WebKit 内存缓存的规则：新鲜的直接用，过期的带 If-None-Match/If-Modified-Since 复核，no-store 不留，同一张图同时只下一次；只在内存、按字节上限 32 MiB 淘汰最久未用的，只留 200 且未重定向的答复；Blitz 端相同像素解码只留一份，blitz-dom net.rs `shared_decodes`）：tests/fetch.rs 3 个新用例（各缓存头的请求次数、换封回来 0 次请求、三封同时要同一张图只下 1 次）；实测 60 封×6 张、180 次切换（--demo thread-images-memory:180，WAFT_PROBE_MAILS=60，本地图片服务器）：no-store 时服务器收到 1080 次请求、存活堆 41.9 MB 持平、footprint 179–181 MB；max-age 时 360 次（每张只下一次）、存活堆 47.0 MB 持平（第 60 次起不再增长）、footprint 184 MB；`srcset`、`<picture>`/`<source>`、`sizes` 按 WebKit 的方式选图（按正文栏宽和屏幕密度，source 的 type 只认本构建能解码的格式，blitz-dom srcset.rs，单测 srcset_parses_as_the_standard_says / the_candidate_is_picked_as_webkit_picks_it / source_types_this_build_decodes）；与 WebKit 不同：窗口变宽窄或换屏后不重新选图，AVIF 不能解码 |
| 附件列表 | `AttachmentList :107-199` | 单个保存、全部保存、hover 保存、忙碌态；28 字符中间省略 | `save_attachment_to_downloads` | 中间省略算法 | 原生已完成 | 手动；已验证：--demo thread-expand:3 与 React thread-middle 截图对比（阅读区亮 0.66%、暗 0.37%）；中间省略与大小单测 file_names_and_sizes_read_as_in_the_app 与 TS 一致；保存、全部保存（“正在保存 {0} 个附件…”原地换成结果 toast）、hover 保存、忙碌态（转圈、保存按钮隐藏、全部保存变淡）已接上（app/reader/attachments.rs）；截图 reader-export-menu/risk 附件区 0.00–0.03%；端到端：预览里保存 1 个、全部保存 3 个（同名另取新名），下载目录里的文件与邮件里发出的字节相同 |
| 附件打开确认 | `openMailAttachment` | 后端给出风险原因时先确认 | `open_attachment` | — | 原生已完成 | exe 附件；已验证：截图 reader-export-risk 确认框 亮 0.00%、暗 0.00%、英文亮 0.02%、英文暗 0.02%（reader-export-risk-*.webkit-vs-gpui.png）（卡片同时显示忙碌）；端到端：LumenSetup.exe 先问“用系统应用打开附件？”，问的时候卡片忙碌，接受后才交给系统（测试里替换 opener，只记录附件库里的路径），statement.pdf 不问直接交给系统，“已交给系统应用打开”；core 单测 risky_attachments_ask_first_and_open_only_when_confirmed（.exe 名称、#! 内容） |
| 附件图片预览 | 自建模态 | 只支持栅格 data URL；没有 Esc | `save_attachment_to_downloads`、`open_attachment` | — | 原生部分完成 | 截图；已验证：截图 reader-export-preview 模态 四种外观都是 0.01%（reader-export-preview-*.webkit-vs-gpui.png；整窗 2.6% 是原生画出的 backdrop-blur-xs，WebKit 截图里没有）；端到端：点图片附件按正文的 inlinePreviews 打开预览（120×80），预览里保存至下载；只认栅格 data URL（单测 only_raster_data_urls_preview、picture_sizes_come_from_their_headers）。入场与退场同导出正文预览（单测同上，端到端核对关闭后先播退场再移除）。和 React 一样没有 Esc。AVIF：原生自带解码（crates/avif：rav1d 纯 Rust、无汇编，BSD-2；容器 zenavif-parse，MPL-2.0；yuv，BSD-3/Apache），在子进程里解码（rav1d 遇损坏数据会中止整个进程，所以交给本程序以 --waft-decode-avif 启动的子进程，限 64 MiB、15 秒）；色度按 ImageIO 的位置插值，与 ImageIO（WebKit 在 macOS 用它显示 AVIF）对比平均差 0.70 / 0.57 / 0.14（4:2:0 / 4:4:4 / 10 位带透明，最大差 ≤ 2；tests/decode.rs）；端到端：子进程解出 96×64，损坏的文件被拒而应用不退出。体积：发布版二进制里约 +1.19 MiB（按符号统计）。原生缺：面板 0.96↔1 的缩放（同上） |
| 在文件夹中显示 | toast action | 文案随平台 | plugin-opener `revealItemInDir` | 原生 reveal | 原生部分完成 | 手动；已验证：文案按平台（在访达中显示 / 在资源管理器中显示 / 在文件夹中显示）；macOS 用 NSWorkspace activateFileViewerSelectingURLs 一次选中全部保存的文件；端到端记录选中 1 个和 3 个文件（不真的打开访达）。Windows 用 SHOpenFolderAndSelectItems 每个文件夹一次选中其中全部文件；Linux 用 FileManager1.ShowItems（D-Bus）传全部 URI，失败时退回打开所在文件夹（app/reader/reveal.rs），只经 scripts/check-cross.sh 类型检查。原生缺：Windows/Linux 未在真机运行 |
| 会话头（多封） | `:1654-1724` | 主题 19px、标签 chip、TriageTag | — | — | 原生已完成 | 截图；已验证：2026-12-14 用 7 封会话（--data-dir --seed 加 scripts/seed-thread-extras.sh，React 为 t16 的 thread demo）对比，会话头 reader-head（588,52,692×160）与主题行（692×80）浅中、深中、浅英全部 0.00%（0–2 px），整个阅读区 0.57–0.63%；之前记的亮 1.19%、暗 1.12% 是 t16 在示例 fixture 里只有一封、走单封 flat 版式时的数（今天同样条件复测为 1.18% / 1.11%），不是多封会话头；标签 chip 按 React 类名实现（px-2.5 py-0.5、11px medium、wash 底、ink-2，与主题间距 space-y-2），示例里的多封会话都没有标签，chip 本身没有单独截图；TriageTag 已补（triage-tag-menu 阅读器头 0.00–0.27%（4 种外观），见“分拣修正”） |
| 滚动到源邮件 | 从待办或搜索打开 | 源邮件距顶 8px | — | — | 原生已完成 | browser:ai-sorting-todos；已验证：⌘K 搜索结果打开会话、只展开那封并滚到它（--demo palette-e2e 端到端）；--demo thread-focus:2 截图对比阅读区亮 2.91%、暗 2.39%（WebKit 停在 0.64px 的小数滚动位置，原生按整像素）；从待办打开已接上：点待办行走 open_todo_mail → open_thread_at(会话, 源邮件)，与 ⌘K 搜索结果是同一条路径（reader.open_at → 只展开源邮件并滚到距顶 8px），与 React 的 `todoSelection?.messageId ?? searchMessageId` 一致；已验证：tests/todos_e2e.rs 的 jump 步骤（打开的是待办的会话、源邮件是待办的那封）；todos-open 截图阅读区 0.04–0.06%（4 种外观，2026-12-14 复测）；剩下：示例 fixture 里待办指向的会话都只有一封，从待办打开多封会话时的滚动位置没有单独截图（滚动代码与已截图的 thread-focus 相同） |
| 释放后恢复阅读位置 | `takeRestoredReader` | 每 100ms 轮询，最多 5s，用户一操作就停止 | `take_released_view` | 重建的窗口按 ReleasedView 的 `readerScrollTop` 和 `translationTarget` 恢复：只对原来那封信，信打开就重新开始翻译；每 100ms 看一次，信够长就滚回原位置，5s 后还不够长就滚到最底；用户先滚动或换了信就停止（app/released.rs `restore_reader_place`）。列表滚动在列表读完后恢复一次 | 原生已完成 | browser:released-view；已验证（原生）：释放后经 Dock 和菜单栏重建，ReleasedView（含列表第一行与偏移、阅读器滚动）与释放前逐项相同，窗口截图差 0.00%（tests/system_e2e.rs the_hidden_window_is_let_go_and_built_again_as_it_was）；翻译恢复的那一支本机测试没有走到（测试里没有翻译） |
| 邮件内查找（⌘F，新功能） | ⌘F / Ctrl+F；Enter、⇧Enter、⌘G、⇧⌘G、↑↓；Esc | React 版没有（用户 2026-12-13 批准新增） | — | 在会话每张展开卡片的正文里找：不分大小写、全半角、重音，中日文可找；只找看得见的正文（主题、隐藏内容、收起的引用不算，引用展开后算），翻译后找译文；折叠卡片按正文文本计数，跳到时展开；跳到的匹配滚进视野（宽表格横向也滚）；随输入、图片到达、翻译、窗口变宽窄重新查找；“3 / 12”/无结果 六种语言；Esc 清除并把焦点还给阅读器；换邮件即关闭；搜索框有无障碍角色和名称 | 原生已完成 | 已验证：mail-html 单测 8 个（document/find.rs：text_compares_without_case_accents_or_width、matches_are_counted_without_overlap、the_shown_text_is_searched_in_order、hidden_text_is_not_found、folded_quotes_count_once_they_are_shown、matches_follow_the_layout、a_match_in_a_wide_table_is_past_the_column、a_folded_cards_text_is_what_the_reader_would_show）；tests/reader_find_e2e.rs（--demo reader-find-e2e，两封的会话、较早一封折叠，真实按键：⌘F 打开并聚焦、输入后两张卡片都有匹配、Enter 逐个滚进视野并打开折叠卡片、⇧Enter 与 ⌘G 往回往前、翻译后英文词 backups 10→0 而其译文找到 10、translate="no" 的品牌名保留 lumen 8→4、还原后回到 8、Esc 关闭清除并把焦点还给阅读器）本机连续 3 次通过（6.2 / 5.7 / 5.8 s），1024×700、1024×768 窗口下也通过（阅读区宽 440）；外观没有 React 参照，没有做截图对比 |

### 4.5 邮件正文渲染

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| HTML 清洗 | `lib/emailSanitizer.ts` | DOMPurify；只取 body（head 里的 style 会丢）；禁用标签和属性名单；链接只保留 http(s) 和 mailto | — | 在 Rust 中实现等价清洗（如 ammonia / html5ever），保留“只取 body”的行为 | 原生已完成 | browser:equivalence；已验证：sanitize_equivalence 2584/2592 与 WebKit 逐字节一致，其余 8 个为已记录的超深嵌套差异 |
| 追踪器拦截 | `trackerRules.json` | 33 家 vendor 加微像素规则；计数和 vendor 名供 SecurityCard 显示 | — | 在 Rust 中复用同一份规则表 | 原生已完成 | browser:equivalence；已验证：同一份规则表，计数与 vendor 在 sanitize_equivalence 中比对 |
| 远程图片占位 | sanitizer | 尺寸 ≤48 换成 1×1 透明图，否则换成 160×72 占位 SVG；处理 srcset 和 background | — | — | 原生已完成 | 带图邮件截图；已验证：sanitize_equivalence（含 1168 个图片样式用例） |
| 沙箱渲染 | `SandboxedEmailFrame :185-246` | srcDoc、CSP、no-referrer、`base target`、字体、链接色、选区色 | — | 选型 Blitz 或嵌入 WebView（见第 10 节） | 原生已完成 | 像素对比语料；已验证：frame 文档与 WebKit 导出一致（sanitize_equivalence），81 份合成邮件亮暗像素差均 <1%；下划线像 WebKit 一样绕开字形下伸部分（text-decoration-skip-ink: auto，mail-view skip_ink.rs，单测 the_ink_in_the_band_is_found_as_webkit_finds_it / the_underline_goes_around_the_ink_as_webkit_draws_it / cjk_is_drawn_through_and_latin_skipped，中日文字形不绕）；加载不出的图片像 WebKit 一样画替代框（2026-12-14，blitz-dom broken_image.rs、blitz-paint render/broken_image.rs；另修了 Blitz 图片请求出错时不通知文档、图片永远“加载中”的问题）：请求前就被拒的（没有 src、找不到的 cid、CSP 不允许的 http: 等）只画 alt 文字，大小为文字宽加 4 × 字体高加 4、按此宽高比缩放（没有 alt 为 0×0）；开始加载后失败的（连不上、404、不是图片、解码失败、超出大小限制）画 16px 的破图图标（照 WebKit 的样子用矢量图形自己画，不含 WebKit 的像素），默认 20×20、宽高比 1:1；1 个设备像素的 #c0c0c0 边框在 6px 圆角处收窄；alt 文字与图标的位置和“放得下才画”的规则同 WebKit；被“阻止远程图片”挡住的图片仍按 React 换成占位 SVG（React 也不画替代框）；已验证：tests/webkit-boxes/broken-images.html 23 种情况的盒子与 WebKit 记录一致（webkit_boxes），tests/broken_images.rs 4 个，blitz-paint 圆角收窄单测；无头渲染与 WebKit 截图逐像素对比（每通道差 >24 记为不同）：加载失败、没有 src、cid 被拒、各种尺寸四页在 1x 和 2x 下 0 像素不同；解码失败页只有小于 20px 的框不同（1x 6 像素、2x 88 像素：WebKit 把图标也裁进圆角，原生不裁）；corpus-links-and-images 亮 0.003%、暗 0.004%（之前不画替代框时 0.101%） |
| 高度自适应 | `:248-282` | 测量公式；settled 后 150ms 动画；帧合并 | — | 布局查询 API | 原生已完成 | 截图；已验证：webkit_boxes 测试覆盖高度公式；给出正文 350ms 后（settled）高度变化走 150ms cubic-bezier(0.22,1,0.36,1)，变化不足 2px 不更新（单测 the_height_moves_only_once_settled）；图片迟到时正文长高（remote_images_e2e：387→569px）；每帧只布局一次（绘制时布局）；选区面板打开后图片才到时（tests/reader_ai_e2e.rs 第 12 步，回环图片服务器扣住图片直到面板打开）：正文 2462→2744px 长到内容全高（不裁切），阅读区可滚动高度同步加 282px，顶部与已下滚 150px 两种情况滚动位置不变、面板不移动不关闭，每张图片只请求一次，2026-12-14 本机 scripts/e2e.sh 通过；与 React 不同：原生在首帧前就量好高度，没有初始 140px |
| 宽邮件缩放 | `:284-312` | `zoom`，0.55 阈值；`data-mail-wide` 放宽阅读列；`keepWideTablesReachable` | — | 整体缩放 | 原生已完成 | 宽表格邮件；`data-mail-wide`：`MailDocument::mail_wide()`，条件与 React 相同：zoom 1 时正文比阅读列宽 4px 以上，且列宽超过 120px。置位后同一文档内一直保持。置位时阅读器去掉列宽上限：thread_reader `column(wide)` 去掉 780px，flow.rs 去掉 740px，正文按放宽后的宽度重新排版（reader.rs `body_wide_widths`）。`keepWideTablesReachable`：mail-html document.rs `keep_wide_tables_reachable`，裁切宽表格的祖先加 `overflow: visible !important`，居中的行向 flex 父元素加 `justify-content: safe center !important`，判断条件与 React 相同。已验证：tests/wide_mail.rs 4 个（a_body_that_fits_leaves_the_column_alone、a_wide_body_widens_the_column_and_stays_wide、a_wrapper_that_clips_a_wide_table_lets_it_show、a_wrapper_that_scrolls_vertically_is_left_clipping）；阅读器 82 个样本亮暗共 164 张，同一构建里打开和关闭这些改动，图片逐字节相同（2026-12-14，测试通道）。没有在窗口里截图核对放宽后的阅读列 |
| 横向滚动条 | `:598-626` | range 控件，支持 RTL | — | — | 原生已完成 | RTL 邮件；已做（mail-view mail_body.rs）：与 React 相同的一行，含 16px MoveHorizontal 图标、20px 高的 range、4px 轨道（`--waftmail-wash-strong`）和 32×8 的滑块（`--waftmail-scroll-thumb-hover`），颜色随主题（reader.rs `SliderColors`）；可以拖动滑块，点轨道时滑块中心跳到点击处；轨道上显示左右箭头光标；滚轮和触控板仍然可用。已验证：单测 slider_tests::the_thumb_follows_the_scroll_and_a_drag_scrolls_back。RTL（2026-12-14）：根元素为 `direction: rtl` 且正文宽于阅读列时，滚动范围与 React 的 `horizontalBounds` 一致，为 −溢出量..0，从 0 开始（先显示右端），滑块初始在最右，向左拖时露出左侧溢出的内容；向左溢出的宽度计入缩放与放宽阅读列的判断（mail-html `ReaderLayout::min_scroll_x`、`natural_left`；滚轮、⌘F 定位、拖动都按这个范围夹取）。左到右的正文仍是 0..溢出量。已验证：单测 slider_tests::a_right_to_left_body_starts_with_the_thumb_at_the_right，document::scroll_tests 2 项（1400px 表格放在 500px 列中：LTR 范围 0..>800；RTL 最大 0、最小 <−800；放得下的 RTL 正文不滚动）。原生缺：没有截图对比 |
| 链接点击 / 中键 | 覆盖层 | `elementFromPoint` 命中校验 | `open_mail_link` | 直接在渲染树上做 hit-test | 原生已实现，未验证 | 手动 |
| 链接确认 | `mailConfirmation.ts` | 目标网站、实际地址、中转网站三行；替换 bidi 字符 | `open_mail_link`、`preview_mail_link` | — | 原生已完成 | 钓鱼链接邮件；已验证：核心测试 tests/link_warning.rs、--demo link-warning |
| 链接悬停预览 | 气泡 | 固定在右下角 | `preview_mail_link` | — | 原生已完成 | 手动；已验证：--demo link-preview |
| 链接右键菜单 | Radix ContextMenu | 打开、复制地址 | — | — | 原生已完成 | 手动；已验证：--demo link-menu |
| 链接 Tab 顺序 | 覆盖层 | 每个链接只有第一个 rect 可聚焦 | — | 正文这一站之后，Tab 按文档顺序停在正文的每个链接上（`renderedLinks` 的规则：带 `data-waftmail-link` 的 a/area，跳过 visibility hidden、opacity 0、pointer-events none 和没有盒子的链接，例如收起的引用），再到下一封；⇧Tab 反向；越过两端焦点离开页面。聚焦的链接在第一个盒子外画 2px 强调色方框（`outline-2 outline-[var(--waftmail-accent)]`，裁在正文范围内），右下角显示链接去向；Enter/空格经同样的链接检查打开（需要时先问“打开这个链接？”）；不在视野里时滚到中间；在正文里按下鼠标焦点回到正文（mail-html `document/links.rs`，mail-view `LinkRing`，app/link_focus.rs，multiselect.rs `TabStop::Link`） | 原生已完成 | mail-html 单测 3 个（document/links.rs）；tests/reader_link_tab_e2e.rs（--demo reader-link-tab-e2e，真实按键：Tab 依次到两个链接并有焦点环和去向、越过最后一个离开页面、⇧Tab 回来、Enter 打开、在正文里按下鼠标后焦点离开链接）：通过；tests/multiselect_e2e.rs 的 Tab 顺序（行、正文、正文的链接、越过两端离开页面）。修正：正文上的 Tab 键绑定原来写成 `MailWindow && MailBody`，GPUI 要求两个名字在同一层上下文里，窗口和正文各有一层，从来不匹配，Tab 在正文里什么都不做；改成 `MailWindow > MailBody` |
| 引用折叠 | 按钮 | 多套选择器加多语言启发式识别引用；只切换 class | — | 在 Rust 中实现引用识别 | 原生已完成 | sanitize_equivalence 覆盖识别规则。reader_link_tab_e2e 用合成 Gmail 回复，在窗口内点击展开再收起，核对正文对象未被重建，历史中的链接只在展开时参与 Tab 遍历。引用标志在解析时缓存。 |
| 深色第 1 层 | `darkFormatter.ts` | 改写内联样式和 `<style>`；按亮度压暗背景、提亮前景 | — | 原生 DOM 上重写 | 原生已完成 | browser:equivalence；已验证：dark_equivalence 第 1 层 171/171 逐字节一致 |
| 深色第 2 层 | `applyDarkLuminanceInversion` | 对前 4000 个元素读 computed style 并回写 `!important` | — | 需要 computed style | 原生已完成 | browser:equivalence；已验证：dark_equivalence 第 2 层，只余 2 个已记录的 Stylo 差异 |
| cid 内联图 | `messageBody.ts` | 最多 8 张，全局并发 2 | `load_inline_images` | 异步图片注入 | 原生已完成 | 带内联图的邮件；app/thread_reader/inline_images.rs 照 useMessageBody 实现：候选为内联的 image/*（svg 除外），以及带 cid 的 application/octet-stream 或 png，只取前 8 个；只有正文含 `cid:` 且 id 不以 demo 开头时才请求；请求条件是没有预览，或非 cid 的 Graph 图片；全局最多 2 个请求同时进行，失败时视为没有图片；正文自带的 inline_previews 优先于附件的 previewDataUrl（mergeBody）。图片到达后，`MailDocument::fill_inline_images` 只放入 png/jpeg/gif/webp/avif 的 base64 data URL，按 fillInlineImages 的规则规范化 cid 键，只填 src 为对应 `cid:` 的 `<img>`，然后重新排版。清洗、远程图片策略和 cid 隔离都没有改。新增 `Core::load_inline_images`。已验证：mail-html tests/inline_images.rs 2 个（a_picture_that_arrives_later_fills_the_img_naming_it、only_raster_data_urls_are_put_in），waftmail-native 单测 3 个（cid_is_found_as_a_word、only_the_first_eight_candidates_count、only_inline_pictures_without_a_preview_are_asked_for），2026-12-14 测试通道全部通过。没有在窗口里用真实邮箱验证 |
| 正文缓存 | `messageBody.ts`、`bodyCache.ts` | LRU 8MB / 64 条；同一请求去重；窗口隐藏时裁剪 | `get_message_body` | 两层。① 读过的正文（src/body_cache.rs，照搬 bodyCache.ts：按邮件 id 和正文版本，LRU，64 条、8MB，大小按 UTF-16 每单位两字节算 HTML、纯文本和内嵌预览，超出整个预算的不存），`read_message_body` 先查它；从服务器重新下载的正文到达时不放入，下载写进数据库后下次读取时放入。② 原生新增：最近排好版的正文（thread_reader/kept_bodies.rs，最多 8 封、HTML 合计 4MB），卡片折叠或会话关闭时留下，再次打开时如果版本、主题、调暗、字号、远程图片和跟踪器设置都相同，就直接显示，不再清洗、解析和排版；翻译过的、展开了引用的、出错的不留；外观改变时清空。窗口隐藏 15 秒后两层都只留当前会话的（`trimInactiveCaches`）。同一请求去重不需要：原生读取是同步的 | 原生已完成 | unit：body_cache.rs 5 个（版本分开、LRU、字节预算与超大不存、裁剪）；tests/body_cache_e2e.rs（--demo thread-body-cache-e2e:100：依次打开 100 封，排好版的正文最多留 8 封，重开上一封立即显示、不再排版，裁剪后只留当前会话的）：通过；常驻内存 170.1MB → 读 100 封后 231.1MB（+61MB），裁剪后 231.2MB（释放的内存留在分配器里，进程常驻不降） |
| 纯文本邮件 | IMAP/POP3：mail-parser 的 `body_html` 把文本放进 `<html><body>`，换行变 `<br/>`，只转义 `<`（连续空格合并，文本里写的实体会被解析）；Gmail、Outlook：转义 `& < >` 后放进不带样式的 `<pre>`（UA 默认 `white-space: pre`，等宽字体，长行不换行而走宽邮件缩放或横向滚动）。都不识别链接、不标引用行、不处理 format=flowed | 整封翻译：IMAP 形式按普通 HTML 翻译；`<pre>` 形式桌面版跳过（原生翻译它是已批准的改进，见翻译部分） | — | 原生用同一份后端代码（waftmail-core 编译 src-tauri），正文 HTML 与桌面版逐字节相同；阅读器同样不加链接、不标引用（保持一致，不做 linkify） | 原生已完成 | tests/plain_text_fixtures.rs（fixtures/mail/26–28 与 mail-parser 及 gmail/graph 的输出一致）；与 WebKit 对比（1x/2x，浅色/深色）：26 IMAP 形式 0.003–0.010%，28 短 `<pre>` 中文 0.000–0.018%，27 宽 `<pre>` 0.000%（原来 0.41–0.52%：`<pre>` 里的制表符只占一个空格宽，现在和 WebKit 一样按 8 个空格对齐到制表位，vendor/parley `preserved_tab_advance`），高度都相同 |
| 性能打点 | `lib/perf.ts` | `waft:mail-measure` 等 User Timing 标记 | — | 换成 tracing span | 原生已完成 | 桌面版的打点名称已由 crates/mail-html/src/perf.rs 对应（`waft:sanitize`、`waft:dark-layer1/2`、`waft:mail-measure`、`waft:mail-frame-load`、`waft:thread-open` → `waft:thread-open-to-body` 等，`WAFT_PERF=1` 打到 stderr）；2026-12-14 改为同时走 `tracing`（target `waft_perf`）：标记是从 mark 到被测量时关闭的 span，每个 measure 是带 `ms` 的事件；另在打开邮件、正文、列表查询、同步处加了 span：`waft:list-query`（Core::list_threads，folder、limit）、`waft:thread-detail`、`waft:body-read`（Core::get_message_body）、`waft:body-make`（后台线程清洗并排版正文，app/thread_reader.rs）、`waft:sync`（Core::sync_account，从请求到同步返回）。默认关闭：不设 `WAFT_PERF_TRACE` 就不装 subscriber，tracing 在调用点只读一次静态级别就跳过，mail-html 的计时也不做；`WAFT_PERF_TRACE=<文件>`（或 `-` 为 stderr）时 apps/waftmail/src/perf_trace.rs 的 subscriber 每个 span / measure 写一行 JSON（`{"at":起始 epoch ms,"name":…,"ms":…,"fields":{…}}`），供基准脚本读取；单测 `spans_and_measures_are_written_as_lines_and_other_targets_are_not`、`text_is_escaped_for_json`；2026-12-14 用 `WAFT_PERF_TRACE=<文件> scripts/e2e.sh security_e2e` 跑一次（通过）实测：写出 1045 行，含 `waft:list-query` 14、`waft:thread-detail` 16、`waft:body-read` 5、`waft:body-make` 5、`waft:thread-open-to-body-made` 4（mark 的 span，不与事件重复）以及 sanitize、dark-layer1/2、mail-measure、mail-frame-load 等。同日补齐：`waft:sync-round` 在原生收到 `waftmail://sync-status` 处计时每个账号的每轮同步（定时的和手动的都算，从变为 syncing 到不再 syncing/writing，字段 account、ended；src/perf_trace.rs `sync_status`，app/mail.rs 一行调用，未改 src-tauri）；`waft:thread-open-to-body-made` 改用新的 `perf::measure_to_here`（量到此处但不消费标记，已与阅读器助手确认），`waft:thread-open-to-body` 恢复出现，仍由它清除标记，同 React；复跑一次 `WAFT_PERF_TRACE=… scripts/e2e.sh security_e2e`（通过）：1087 行，含 `waft:sync-round` 6、`waft:thread-open-to-body` 4、`waft:thread-open-to-body-made` 4、`waft:list-query` 14、`waft:thread-detail` 16、`waft:body-read` 5、`waft:body-make` 5；已把用法告诉基准助手，scripts/bench 由它接入。无头验证（2026-12-14，测试通道）：`WAFT_PERF=1` 跑 reader-snapshot `--time-open`，依次打出 waft:sanitize、waft:dark-layer1、waft:mail-parse、waft:dark-layer2、waft:mail-measure、waft:mail-scene、waft:mail-prepare、waft:mail-frame-load、waft:mail-paint；不设时一行也不打；单测 perf::tests::nothing_is_recorded_while_off、measures_are_kept_per_name_up_to_the_limit 通过 |

### 4.6 安全

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 本地安全分析 | `SecurityCard :174-217` | 展开且没有预存结果时执行 | `analyze_email_security` | — | 原生已完成 | app/security.rs（卡片 effect 同 React：依赖 messageId、initialAnalysis、expanded、isSpam、aiConfig、language）；本地检查的结果也用于远程图片默认放行（onLocalAnalysis）；已验证：tests/security_e2e.rs（--demo security-e2e，本地 IMAP + 本地 CONNECT 代理代答 cloudflare-dns.com、AI 服务和读者自己邮箱域名的网站图标（reader-home.example 与 www.reader-home.example，首页与 /favicon.ico 各至多一次；同 React，只为账号地址取图标），其他域名一律拒绝并让测试失败，另断言没有任何发件人域名或其链接地址被连接；2026-12-14 本机构建通道 `WAFT_LANE=build scripts/locked.sh cargo test --release -p waftmail-native --test security_e2e` 通过，23.2s；加入对话框键盘焦点后连跑 3 次都通过，23.8/24.2/24.7s）：普通邮件、仿冒 PayPal（SPF/DKIM/DMARC 失败头）、西里尔字母仿冒 apple 域名、裸 IP 链接发票四封合成邮件的判定与卡片外观；单测 app/security/text.rs 13 个、demo.rs 判定夹具 1 个 |
| 安全卡片 5 种外观 | `SecurityCard` | 核验中、不可用、安全胶囊、caution、danger | — | — | 原生已完成 | app/security.rs `WaftApp::security_card`（画法在 app/security/view.rs；可复用，阅读器与 Flow 共用 thread_reader 的 `security_line`）；已验证：`scripts/compare-security.sh`（React 窗口 ui-reference/security-demos.ts 与原生 `--demo security-…` 同一份判定 fixtures/ui/security.json，WebKit 渲染对比，亮 zh-CN / 暗 zh-CN / 亮 en / 暗 en），卡片区 600,160,660,70：安全胶囊 0.00/0.00/0.00/0.00%，caution 警示条 0.03/0.03/0.06/0.05%，danger 警示条 0.03/0.03/0.11/0.10%，核验中 0.42/0.42/0.68/0.68%（胶囊本身一致，差异是下方远程图片条链接文字 1px），模型提示胶囊 0.00×4，发件域核验通过（caution）0.03/0.03/0.06/0.05%，发件域核验失败胶囊 0.00×4；不可用：多封会话截图对比（之前已验证）；截图 docs/native-rewrite/screenshots/security-card-*.webkit-vs-gpui.png |
| 安全详情模态 | ModalDialog `:478-711` | 风险分、域名三格、认证说明、发现列表、建议、AI 意见 | 同上 | — | 原生已完成 | app/security/view.rs `render_security_modal`（Escape、点外面关闭；同 React，单键快捷键不因它暂停）；键盘（2026-12-14 加，app/security.rs `security_modal_key_down`、text.rs `next_control`）：打开时焦点在 ✕（Radix 自动聚焦第一个可 Tab 的元素），Tab / Shift-Tab 在可用的按钮间循环、不离开对话框，跳过灰掉的（同 Radix FocusScope 的 loop + trapped，候选同样排除 disabled），Enter / 空格按下焦点所在的按钮；用键盘移动过焦点后，焦点按钮画 2px 强调色描边（PressButton 的 `focus-visible:outline-2 outline-offset-[-2px]`），核验链接画 WebKit 默认焦点环的近似（按 UA 样式，未截图对比）；单元测试 `tab_goes_round_the_dialogs_buttons_and_skips_disabled_ones`、`the_dialogs_buttons_are_the_ones_it_draws_in_order`；已验证：`scripts/compare-security.sh`（React 窗口 ui-reference/security-demos.ts 与原生 `--demo security-…` 同一份判定 fixtures/ui/security.json，WebKit 渲染对比，亮 zh-CN / 暗 zh-CN / 亮 en / 暗 en），对话框区 400,24,480,772：danger 0.72/0.46/0.50/0.36%，caution 1.16/0.87/0.60/0.36%，模型提示 1.34/1.00/0.65/0.38%（2026-12-14 圆点改画实心圆、注释行高改 Tailwind 的 4/3 后重测；放大看圆点与文字已对齐，剩下的是标题粗体字形抗锯齿与背景模糊）；端到端 tests/security_e2e.rs 打开详情，焦点在 ✕，Shift-Tab 绕到最后一个按钮（移入垃圾），Tab 两次到 查询域名记录、Enter 按下它，Escape 关闭（2026-12-14 构建通道 `cargo test --release -p waftmail-native --test security_e2e` 连跑 3 次都通过，23.8/24.2/24.7s）；剩下的差异是字形抗锯齿、对话框外的模糊背景，以及链接下划线低 1px（GPUI 的下划线位置，全应用的链接都一样）；截图 docs/native-rewrite/screenshots/security-modal-*.webkit-vs-gpui.png；内容高过窗口时正文区滚动，用应用的 `.waftmail-scroll` 滚动条（app/scrollbar.rs，溢出时占 10px 槽）：2026-12-14 窗口 1280×560 时与 React（同一份 security-danger-modal 参考页用 ui-snapshot 以 560 高渲染）对比，对话框区 400,10,480,540 亮 zh-CN 1.17%、暗 en 0.33%；放大看两边都出现滚动条且正文同样让出槽宽，差异是亮 zh-CN 中“从邮箱读取原件…”以下几行低 1px（820 高时不错位，像是对话框贴顶时的取整）和滑块下端差 1–2px，留到最后一轮；截图 docs/native-rewrite/screenshots/security-modal-scroll-*.webkit-vs-gpui.png；与 React 的差异：没有打开时的缩放动画（只有淡入和上移 8px）；Mac 默认键盘设置（未开“键盘导航”）下 WebKit 的 Tab 不停在按钮上，按 Radix 源码推断 React 里 Tab 会让焦点留在 ✕、只有 Shift-Tab 能跳到最后一个按钮（未实测），原生按 Windows 和打开键盘导航时的行为在按钮间循环，与原生确认框（app/confirm.rs）一致 |
| 发件域核验 | 模态、自动 | 仅 OAuth 的 Gmail / Outlook 账号 | `verify_sender_domain` | — | 原生已实现，未验证 | 直接调用桌面版命令（waftmail-core mail_security.rs）；可疑邮件自动静默核验一次（senderChecks，按 authKey）；已验证：核心单测 only_oauth_gmail_and_outlook_mail_is_verified（密码账号、IMAP 账号返回 unknown，不发请求）、端到端中密码账号 0 次核验；核验通过/失败两种外观只用 --demo security-pass / security-fail 截图对比。未端到端：真实核验要从 Gmail/Graph 取原件再走 DNS over TLS（不经代理），无法在不联网的前提下跑 |
| 查询域名记录 | 模态、自动 | 每个会话只查一次 | `analyze_email_security`（force） | — | 原生已完成 | 可疑邮件每封自动静默查一次（同 React 的 senderChecks，按邮件 id、会话内有效）；详情里“查询域名记录”再查并 toast“已查询发件域名记录 / 域名记录暂不可用”；已验证：tests/security_e2e.rs（--demo security-e2e，本地 IMAP + 本地 CONNECT 代理代答 cloudflare-dns.com、AI 服务和读者自己邮箱域名的网站图标（reader-home.example 与 www.reader-home.example，首页与 /favicon.ico 各至多一次；同 React，只为账号地址取图标），其他域名一律拒绝并让测试失败，另断言没有任何发件人域名或其链接地址被连接；2026-12-14 本机构建通道 `WAFT_LANE=build scripts/locked.sh cargo test --release -p waftmail-native --test security_e2e` 通过，23.2s；加入对话框键盘焦点后连跑 3 次都通过，23.8/24.2/24.7s）：仿冒域名 MX/TXT/_dmarc 各问 1 次、三格显示“缺失”，再按“查询域名记录”走桌面版 10 分钟缓存不再发 DNS；仿冒 apple 域名按 punycode xn--pple-43d.example 查询，三格“正常 / 已设 / 缺失”；普通邮件 0 次 |
| AI 复核与同意 | 警示条、模态 | 同意记录在 `waftmail.aiReviewConsent` | `analyze_email_security`（useAi） | 迁移 localStorage 中的同意记录 | 原生已完成 | 原生把同意的服务地址存在 UI 值库 `ui.aiReviewConsent`（kv_settings，JSON 数组，键同 React 的规范化地址）；桌面版 WebView 里的同意记录在第一次启动时迁移一次（web_storage.rs，见 6.1；Windows 不迁）；AI 未启用时提示并打开设置 → AI；本机服务（loopback）不问；已验证：tests/security_e2e.rs（--demo security-e2e，本地 IMAP + 本地 CONNECT 代理代答 cloudflare-dns.com、AI 服务和读者自己邮箱域名的网站图标（reader-home.example 与 www.reader-home.example，首页与 /favicon.ico 各至多一次；同 React，只为账号地址取图标），其他域名一律拒绝并让测试失败，另断言没有任何发件人域名或其链接地址被连接；2026-12-14 本机构建通道 `WAFT_LANE=build scripts/locked.sh cargo test --release -p waftmail-native --test security_e2e` 通过，23.2s；加入对话框键盘焦点后连跑 3 次都通过，23.8/24.2/24.7s）：同意框“将脱敏摘录用于 AI 复核？”（服务 / 模型两行），按“返回邮件”不发请求、不存同意；同意后发 1 次、存下 `["https://review.model.example/v1"]`，再复核不再询问；请求带密钥、不含读者地址、链接已脱敏；意见按界面语言显示；同意框截图对比（`security-danger-consent`）：亮 zh-CN 0.15%、暗 zh-CN 0.13%、亮 en 0.15%、暗 en 0.14%，截图 docs/native-rewrite/screenshots/security-ai-consent-*.webkit-vs-gpui.png |
| 决策模型提示 | `useDecisionPhishingHints` | 阈值 0.75，4s 后重试一次 | `get_message_triage` | — | 原生已完成 | 只做提示的显示（决策模型设置属另一项）；可见（展开或详情打开）且决策模型就绪并开启钓鱼识别时读取；已验证：tests/security_e2e.rs（--demo security-e2e，本地 IMAP + 本地 CONNECT 代理代答 cloudflare-dns.com、AI 服务和读者自己邮箱域名的网站图标（reader-home.example 与 www.reader-home.example，首页与 /favicon.ico 各至多一次；同 React，只为账号地址取图标），其他域名一律拒绝并让测试失败，另断言没有任何发件人域名或其链接地址被连接；2026-12-14 本机构建通道 `WAFT_LANE=build scripts/locked.sh cargo test --release -p waftmail-native --test security_e2e` 通过，23.2s；加入对话框键盘焦点后连跑 3 次都通过，23.8/24.2/24.7s）：没有结果的普通邮件在第一次读取 ≥4s 后再读一次、之后不再读（共 2 次）；仿冒邮件第一次无结果、4s 后读到并显示“催促你立刻操作”“索要密码、验证码或付款”（0.9、0.8，0.3 的一项不显示，按可能性降序）；单测 phishing_hints_start_at_three_quarters_most_likely_first、hints_need_a_ready_decision_model_that_looks_for_phishing |
| 单封移入 / 移出垃圾 | SecurityCard | 移入前确认；7s 内可撤销 | `set_message_spam`、`undo_message_spam` | — | 原生已完成 | 已验证：tests/security_e2e.rs（--demo security-e2e，本地 IMAP + 本地 CONNECT 代理代答 cloudflare-dns.com、AI 服务和读者自己邮箱域名的网站图标（reader-home.example 与 www.reader-home.example，首页与 /favicon.ico 各至多一次；同 React，只为账号地址取图标），其他域名一律拒绝并让测试失败，另断言没有任何发件人域名或其链接地址被连接；2026-12-14 本机构建通道 `WAFT_LANE=build scripts/locked.sh cargo test --release -p waftmail-native --test security_e2e` 通过，23.2s；加入对话框键盘焦点后连跑 3 次都通过，23.8/24.2/24.7s）：确认框“将这封邮件移入垃圾邮件？”（主题、发件人两行，按钮“返回邮件 / 移入垃圾邮件”），Escape 不移动；确认后 toast 带“撤销”，按撤销“已恢复原位置”且服务器上从未移动；再次移入，toast 7.01s 后关闭（从应用显示时刻计，要求 ≥7s 且 ≤8s；CI 第 8 次运行 Windows 上 8s 仍未关：定时器在 Windows 上按系统时钟节拍可能比 `Instant` 早到，早到的检查发现未到期就不再看，toast 永远不关；现由 src/deadline.rs `until` 等到真正过点再检查，单测 deadline::tests，本机构建通道 1 次通过 7.017s），8.6s 后撤销提示“撤销期已结束，可在垃圾邮件中恢复这封邮件。”；在垃圾邮件中“这封移回收件箱”不再确认，“已移回收件箱”；服务器只看到 `UID MOVE … "Junk"` 与 `UID MOVE … "INBOX"` 各一次；确认框截图对比（`scripts/compare-security.sh … security-danger-spam`，区 390,250,500,330）：亮 zh-CN 0.16%、暗 zh-CN 0.14%、亮 en 0.30%、暗 en 0.28%，截图 docs/native-rewrite/screenshots/security-spam-confirm-*.webkit-vs-gpui.png；CI 运行 49243933301（Apple silicon）：移回收件箱后同步已把那封邮件按收件箱重新读入（Junk 里的旧 id 没了），端到端改为接受“同一封已不在 Junk”或“已在收件箱重新列出”并检查收件箱里能看到它（服务器上的两次 MOVE 断言不变）；2026-12-14 本机 scripts/e2e.sh 跑 1 次通过，24s，Junk toast 7.025s 关闭 |
| 风险盾（列表） | ThreadRow | 按 risk 等级显示 | — | — | 原生已完成 | app/security/view.rs `row_shield`（danger 红 ShieldAlert、caution 琥珀，同步时存下的判定 `ThreadSummary.security_risk`）；已验证：`scripts/compare-security.sh … security-list` 与 React 截图对比（列表区 220,0,368,820）：亮 zh-CN 0.10%、暗 zh-CN 0.09%、亮 en 0.21%、暗 en 0.18%（差异在时间与 OTP 文字的亚像素）；端到端 tests/security_e2e.rs 里四封合成邮件的列表判定为 safe / danger / danger / caution；截图 docs/native-rewrite/screenshots/security-list-shield-*.webkit-vs-gpui.png |
| 安全文案本地化 | `lib/securityText.ts`、`uiDiagnostic` | 后端中文原文按模式翻译 | — | 保留同一套 catalog | 原生已完成 | i18n.rs `Lang::diagnostic`（整句、按 en.json 带占位符的模式、按标题）+ app/security/text.rs（summarizeReasons、securitySummary、securityFindingDetail、Intl.ListFormat 的各语言写法）；已验证：英文 danger 详情截图对比（“The link text “Review sign-in activity” leads to IP address 45.83.12.7 (http://45.83.12.7/login)…”按模式翻译，与 React 逐字一致），单测 the_summary_lists_danger_before_warnings_in_each_language、lists_are_formatted_as_webkit_formats_them、an_attachment_name_stays_as_written、only_a_review_in_the_interface_language_is_shown |

### 4.7 选区、AI、翻译

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 选区菜单 | 右键、ContextMenu 键、Shift+F10 | 复制、翻译、问 AI；每 120ms 轮询选区 | — | 选区 API 与 range rects | 原生已完成 | browser:mail-text-actions；已验证：多封会话中每封正文各自选择，⌘C 复制聚焦那封的选区，键盘打开的选区菜单取同一封（--demo thread-select:3）；“翻译”打开选区翻译面板（见下一行）；ContextMenu 键与 Shift+F10 在正文里打开选区菜单、焦点环在第一项（键盘打开时），桌面版代码本意如此但 WebKit 的 frame 拦下了这两个键——2026-12-14 批准为原生对桌面版的修正（不是对齐差异）；已验证：tests/reader_keys_e2e.rs（--demo reader-keys-e2e，真实按键经窗口分发：⌘A 全选、双击选词、Shift+F10 → 第一项带焦点环、↓ 到第二项、Esc 关闭、ContextMenu 键同上、右键无焦点环）；“问 AI”打开选区问 AI 面板（app/reader.rs 菜单第三项 → open_text_panel(PanelKind::Ai)，见下两行） |
| 选区翻译 | 菜单、T（有选区时） | 17 种语言；重试 | `translate_segments` | 焦点保持 | 原生已完成 | browser:mail-text-actions；已实现（app/reader/translation_panel.rs）：菜单“翻译”、正文聚焦且有选区时的 T 和工具栏按钮都打开 332px 面板，17 种语言下拉、复制（1.1s 对勾）、失败时“重试”、Esc 和点外面关闭；已验证：截图对比（--demo reader-translate-selection@870,420，对照 React 同一 demo）整窗 0.51%、面板区 2.76%、正文区 0.40%，面板区的差异是整体右移 1px（选区矩形左端 WebKit 约 859、原生 860）。结果文字可以选中（同 React 的 `waftmail-selectable`）：--demo …+reader-translate-result-select 全选结果后打印选区与 ⌘C 取到的文字。注：React 参考里禁用脚本的邮件 frame 不跑按键监听，参考截图改为正文聚焦后点工具栏按钮（走同一条 translateSelection 路径）。正文聚焦且有选区时按 T 打开选区翻译面板而不翻译整封（2026-12-14 批准为对桌面版的修正，见上一行）；已验证：tests/reader_keys_e2e.rs（T 打开面板、文字等于选区、整封未翻译、面板拿到译文） |
| 选区问 AI | 菜单 | 两个预设、自定义问题、附上正文、停止 | `ai_ask_mail_selection`、`ai_cancel` | 流式输出 | 原生已完成 | browser:mail-text-actions；已实现（app/reader/translation_panel.rs 的 AI 段，app/ai_ui.rs）：解释这段、提炼要点、自定义问题、附上正文、流式、停止、复制；已验证：tests/reader_ai_e2e.rs（种子数据目录，回环上的 IMAP/SMTP 与模型替身） 第 1–6 步：解释这段只带选区、输入的问题带上正文（mailContext），全部流式、按界面语言（新库为简体中文）回答；500 失败后“重试”；401 拒绝密钥后面板内 AiQuickSetup 粘贴新密钥、连接探测、用新密钥重问并保存；回答中途“停止”与关闭面板都挂断了流（替身记录到挂断）；2026-12-14 14 次完整日志运行全部通过（其中 5 次 18 核满载）；第 11、12 步：在仍在排版的长邮件上打开、以及打开后图片才到（正文长高 282px）时，面板都停在原处，滚动位置不变（顶部与下滚 150px）；scripts/compare-ask-ai.sh 对照 React：正文区 0.11–0.26%，面板区 0.12–0.50% |
| AI 回复弹层 | 工具栏、I、Flow | 语气、快捷回复、自定义要点、回复全部开关、流式、停止 | `ai_generate_reply`、`ai_cancel` | Channel 流式 | 原生部分完成 | browser:mail-interactions；已实现（app/ai_reply.rs）：工具栏按钮与 I 键打开 compact 弹层，回复给 / 回复全部开关、语气（选中后存为默认语气）、快捷回复、自定义要点、流式、停止、未配置时 AiQuickSetup；写完打开回复窗口（收件人、主题、In-Reply-To、正文加引用）；已验证：tests/reader_ai_e2e.rs（种子数据目录，回环上的 IMAP/SMTP 与模型替身） 第 7、8 步：礼貌确认、默认语气、只回发件人、带会话历史、流式，intent 按桌面版措辞（“根据用户补充要求撰写回复”）；回复窗口 51–52ms 打开；中途停止挂断流、不开窗口；scripts/compare-ai-reply.sh：未配置态弹层 0.38–0.40%，就绪态弹层 0.03–0.25%，正文区 0.06–0.19%（浅、深中文与浅色英文；英文未配置态原为 1.10%，窄处换行的“前往 DeepSeek 获取密钥”“地址与模型”WebKit 按 `<button>` 居中，原生改为居中后 0.40%）。Flow 入口由 Flow 移植接上（app/flow.rs 调用 toggle_ai_reply），未在 Flow 里验证 |
| AI 快速配置 | `AiQuickSetup` | 粘贴即连；连接后自动重试 | `test_ai_connection`、`save_ai_config` | — | 原生已完成 | 首次使用 AI；已实现（app/ai_ui.rs QuickSetup，问 AI 面板、AI 回复弹层、写信窗口三处共用）：8 个预设、粘贴即连、连接、地址与模型折叠、KeyPageLink，连好后重试原请求，打开时聚焦密钥框（同 React 的 requestAnimationFrame focus）；已验证：tests/reader_ai_e2e.rs（种子数据目录，回环上的 IMAP/SMTP 与模型替身） 第 4 步（面板内粘贴即连后重问）、第 10 步（AI 关闭时面板先显示配置）；scripts/compare-compose-ai.sh ai-setup 下半区 0.62–0.65%（差在密钥框焦点环：WebKit 参考窗口不是 key window，不画 :focus） |
| AI 失败分类 | `AiFailureNotice` | 修配置与重试两类按钮 | — | 按 kind 映射 | 原生已完成 | 用错误 key 测试；已实现（app/ai_ui.rs AiFailureNotice）：setup/key/quota/model/region 给“更新密钥 / 修改 AI 设置”，rate_limited/timeout/network/server/rejected/output/app 给“重试”；已验证：单测 failures_offer_what_the_notice_offers；tests/reader_ai_e2e.rs（种子数据目录，回环上的 IMAP/SMTP 与模型替身）：问 AI 500（Server）→ 重试、401（Key）→ 面板内配置，写信窗口润色指令 500 → 重试 |
| 整封翻译 | 工具栏 T、Flow T | 主题单独翻译；分批；失败恢复原文 | `translate_segments` | DOM 分段与回填 | 原生已完成 | browser:reader-details；已验证：`emailTranslator.ts` 移植到 Blitz DOM（crates/mail-html/src/document/translation.rs），scripts/compare-translation.sh 对 81 封阅读器样本与 WebKit 里跑的原版逐封比较分段、回填后的正文和恢复，zh-CN 与 en 各 81/81 一致，恢复后的 DOM 与原文完全相同（React 自己只有 70/81、75/81 恢复成相同标记）；mail-html 单测覆盖恢复后节点、链接、选区、文本相同，高度随译文变化并恢复；scripts/translation-e2e.sh（种子数据目录、经 core、回环上的自定义模型替身）：主题单独 1 段，正文按 ai / custom_llm 规则 12 段一批、3 路（12/12/9），高度 773→965→773，翻译中展开的折叠邮件也会翻译、恢复时一起恢复，再次翻译 0 个新请求（缓存）；替身返回 503 时（MOCK_LLM_FAIL=1）toast“AI 服务暂时出错（503），请稍后重试”并恢复原文（toast 上的“翻译设置”按钮已实现，没有端到端）；截图对比（--demo reader-translate）整窗 0.99%（正文区 1.51%，差在粗体汉字字形，换行相同）。Flow 的 T 见 Flow 行。纯文本邮件（原生改进，2026-12-13 批准）：后端包成 `<pre>` 的正文（Gmail、Outlook，与“纯文本邮件”行同一份 HTML）桌面版整封翻译跳过，原生按空行分段翻译，引用行（`>` 开头）、署名分隔线以下不翻，段落之间的文字原样留在文本节点里（crates/mail-html/src/document/translation.rs `plain_text_pre`、`begin_plain_translation`）；IMAP/POP3 的 `<br/>` 形式本来就按普通 HTML 翻译；tests/plain_text_translation_e2e.rs（回环 IMAP 与模型替身）：模型收到的段落和分批、缓存后 0 个新请求、拒绝时恢复、自动翻译、恢复后节点逐个相同且高度复原，2026-12-14 本机 scripts/e2e.sh 一次通过 |
| 自动翻译 | `autoTranslate=always` | 至少 18 字且不是目标语言 | `translate_segments` | 语言检测阈值 | 原生已完成 | 外语邮件；已验证：--demo reader-translate-auto 英文会话（t01）自动翻译，中文会话（t03、t07）不翻译，英文界面下中文会话（t03）翻成英文；mail-html 单测 a_mail_needs_translating_from_eighteen_characters_in_another_script、script_ratios_decide_what_is_already_in_the_target。垃圾邮件不自动翻译、每个会话只判断一次：已实现，没有端到端 |
| 翻译图标动画 | `TranslateToggleIcon` | 420ms 两组 path 交换 | — | 路径动画 | 原生已实现，未验证 | 录屏；已实现：两组图形各自平移加缩放关键帧，420ms cubic-bezier(0.65,0,0.35,1)，翻译中 pulse，已翻译时强调色；静止时画成一个 SVG（与 React 同一组 path、stroke 2、圆头圆角；languages / languages-translated），交换的 420ms 内两组图形各为一层整幅 24 单位的 SVG，按 motion 以各自包围盒中心缩放（单测 a_glyph_layer_lands_where_motion_puts_the_glyph）；已验证：单测 the_icon_eases_as_css_does，scripts/compare-translate-icon.sh（构建通道）图标区打开态 1x、2x 浅深色均 0.00%（原先两层叠画 1x 为 9.76% / 7.40%），已翻译态 0.00–0.15%，工具栏区 0.01–0.28%；没有录屏对比。动画中途再按从图形当前位置平滑反向（motion 的 null 首帧），单测 a_toggle_mid_swap_reverses_from_where_the_glyphs_are |
| 提取待办（手动） | 阅读器菜单 | AI 未启用时跳到设置 | `extract_mail_todos` | — | 原生已完成 | browser:ai-sorting-todos；已验证：tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库） ai off / extracted / again 步骤；数据库 mail_todos 与 mail_todo_scans 每步核对 |
| 自动提取待办 | 设置开关 | 后端按扫描窗口提取 | `save_settings`（`todos::wake_auto_scan`） | — | 原生已完成 | browser:ai-sorting-todos；`todos::wake_auto_scan` 已接到桌面版的后台扫描（core decision_model.rs 启动 `todos::background_scan`）；已验证：tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库） auto 步骤（开自动提取、48 小时、自定规则后只请求窗口内未读未扫描的那封，规则附在系统提示末尾） |

### 4.8 Flow、分拣、稍后、移动、待办

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 进入 / 退出 Flow | 列表按钮、命令面板 | 没有显式的返回按钮 | — | 视图切换动画 160ms | 原生已完成 | 手动；已验证：app/flow.rs，列表头部“逐封处理”、命令面板“进入逐封处理”进入，完成页“返回收件箱”和再按一次退出；进出时旧视图上移 4px 淡出、新视图从下方 4px 淡入（各 160ms EASE_APPLE）；收件箱原来打开的会话在退出时还回去。队列就是列表本身（同一范围、筛选、分页、刷新）。tests/flow_e2e.rs 由按钮进入、退出后在列表里做同样的操作。未验证：过渡动画没有录屏对比 |
| Flow 头部进度 | `FlowView.tsx:353-373` | 剩余数、已处理数、进度条 spring | — | — | 原生已完成 | 截图；已验证：“逐封处理 · 还剩 N 封”、今日已处理（数字滚动，Intl 分组）、进度条宽度 SPRING_GENTLE；截图对比（--demo flow / flow-mid / flow-done 与 React 里按同样的键）见 Flow 卡片行；单测：进度取整、数字分组 |
| Flow 卡片 | `:391-519` | 头像、日期、主题、收件人、安全卡、OTP、图片屏蔽、正文 | `get_thread_detail` | 正文渲染同 4.5 | 原生已完成 | 截图；已验证：卡片用阅读器自己的正文排版（app/thread_reader.rs），不另写一份；时间按 WebKit 的 toLocaleString 写法（6 种语言单测，含繁中的凌晨/清晨/中午/晚上）；只有“暂不可用”的风险检查那一行是内联文字，下面不留 20px。截图对比（1280×820，WebKit 快照 vs 原生 --backdrop）：第一张卡 浅色 zh-CN 0.11%、en 0.07%，深色 zh-CN 0.08%、en 0.09%；第二张（验证码卡）0.40–0.45%；长邮件（第 11 张，资讯邮件，远程图片已屏蔽）0.16–0.22%（2026-12-14 本机，之前 0.77–1.23%）；稍后弹层打开时 1.01–1.20%。长邮件之前的差异不是横线（两边都画了双线），而是“已屏蔽远程图片”提示条以下整封邮件低 1px：WebKit 的提示条从进度条下的 y+0.5 开始、高 31.98px，按边缘取整成 31 行，GPUI 把起点和高度分别取整成 32 行；提示条行高减半像素后对齐。剩下的差异：稍后弹层里 WebKit 参考是脚本派发的按键，没有 :focus-visible，原生第一项有键盘高亮；侧栏收件箱未读数，React 参考的固定数据不随处理减少。卡片进出的缩放（进入 0.99→1、离开 1→0.98 完成 / 0.96 稍后 / 0.95 删除、完成页 0.92→1）由另一个助手在 vendored GPUI 里加的绘制时缩放（`gpui::scaled`，见 vendor/WAFTMAIL-PATCHES.md）实现，静止时截图不变（flow 0.08%、flow-mid 0.09%、flow-long 1.19%、flow-snooze 0.74%、flow-done 0.08%，浅色 zh-CN，该助手的运行）；缩放过程没有录屏对比 |
| Flow 卡片退出方向 | flowCardVariants | 3 种方向 | — | 自绘动画 | 原生已实现，未验证 | 录屏；已实现：完成向左、稍后向右上、删除向下，160ms EASE_APPLE，下一张在上一张离开后以 SPRING_GENTLE 上移 12px 淡入；离开时按方向缩到 0.98 / 0.96 / 0.95，进入 0.99→1（同一进度，减少动态效果时直接到终点）；单测 the_exit_goes_where_the_action_sends_it（含缩放）。未验证：没有录屏对比 |
| Flow 完成 | E、操作条 | 静默归档；已处理 +1 | `mutate_threads`(archive) | — | 原生已完成 | tests/flow_e2e.rs（新数据目录、回环 IMAP/SMTP，10 封）：Flow 里 E、S 后点“完成”与列表右键菜单对同样的邮件做同样的事，数据库里每对状态相同，服务器上都进了 Archive，都没有被标 \Seen，今日已处理 +1 |
| Flow 稍后 | L、操作条 | toast 可撤销；+1 | `mutate_threads`(snooze) | — | 原生已完成 | tests/flow_e2e.rs：L 再按 1 与列表菜单“稍后提醒”第一项结果相同（toast“已设稍后提醒”带撤销，+1）；稍后弹层截图见 Flow 卡片行 |
| Flow 删除 | ⌫、操作条 | toast 可撤销；不计入已处理 | `mutate_threads`(trash) | — | 原生已完成 | tests/flow_e2e.rs：⌫ 与列表菜单“移至废纸篓”结果相同（服务器上都到 Trash），不计入已处理；V 移到“Projects”同样一致 |
| Flow 翻译 / AI / 回复 / 星标 | T / I / R / S | 失败时 toast 带“翻译设置” | `translate_segments` | — | 原生已实现，未验证 | 已验证：S（tests/flow_e2e.rs，星标后完成，服务器上 \Flagged）。已实现：T 用阅读器的整封翻译（按钮在“翻译 / 原文”之间切换），R / ⇧R / F 回复、全部回复、转发卡片这封，I 和“AI 回复”按钮打开原生的 AiReplyPopover，挂在按钮上方 10px（FlowView 的 side="top"；app/ai_reply.rs 加了一处“逐封处理时朝上”）。未验证：T、R、I 在 Flow 里没有端到端或截图 |
| Flow 空态、加载、错误 | `:279-324` | “待处理已清空” | — | — | 原生部分完成 | 清空收件箱；已验证：完成页“待处理已清空”“今天已处理 {0} 封邮件。保持从容与专注。”“返回收件箱”，截图对比（--demo flow-done，React 里按 E 直到清空）浅色 zh-CN 0.12%、en 0.04%，深色 0.13% / 0.05%；Flow 的 30 条文案 6 种语言都有译文（单测）。加载中“正在加载邮件…”和出错（列表的错误视图“无法加载邮件”“重试”）：ui-reference 加了 flow-loading（list_threads 不返回）、flow-error（list_threads 报错）两个演示，原生 `--demo flow-loading` / `flow-error`，native/scripts/compare-flow.sh 对比（2026-12-14 本机）：加载 浅色 zh-CN 0.08%、en 0.08%，深色 0.05% / 0.05%；出错 浅色 0.08% / 0.08%，深色 0.05% / 0.05%（截图 flow-loading-light-zh-CN、flow-error-dark-en.webkit-vs-gpui.png） |
| 待回复徽章 | `ReplyBadge` | 列表和阅读器；进出动画 | — | — | 原生已完成 | browser:ai-sorting-todos；列表与阅读器都有，进出动画同 ReplyBadge；已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） badges 步骤；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-chips 列表 0.09–0.23%（4 种外观）、triage-compact 列表 0.02–0.08%（4 种外观） |
| 分拣修正 | `TriageTag` | 待回复复选、改分类 | `set_thread_triage` | — | 原生已完成 | browser:ai-sorting-todos；已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） tag 步骤（阅读器标签菜单取消待回复，source 'user'、reply_p 0）；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-tag-menu 菜单 0.00%（4 种外观）（screenshots/triage-tag-menu-*.png） |
| 稍后预设 | `lib/snooze.ts:59-85` | 5 项，按当前时刻计算 | — | 本地时间与夏令时 | 原生已完成 | 单测（20:00 后、周六、周日）；已验证：snooze.rs 单测（周四上午、周六 21:00、六种语言） |
| 记住上次稍后选择 | `waftmail.snooze.last` | 打开时聚焦上次那项 | — | 迁移该键 | 原生已完成 | 按 L 再按 Enter；已验证：存于 kv_settings ui.snooze.last（tests/ui_values.rs）；旧 localStorage 值第一次启动时迁移（web_storage.rs，原生已有选择时保留原生的；单测 the_import_happens_once_and_keeps_what_the_client_has）。会话右键菜单的“稍后提醒”子菜单选了某个时间也记下（同 MessageList.tsx 的 `rememberSnoozeChoice`；app/menu.rs `snooze_choice_of`，单测 the_row_menus_snooze_submenu_remembers_its_choice_too：五个时间按顺序对应，“自定义提醒时间”和别的子菜单不算）；窗口测试 tests/restore_e2e.rs（--demo restore-e2e，本地 IMAP/SMTP，只连 127.0.0.1；每步后测试读服务器上每封信所在文件夹） snooze 步骤：右键一行 → 键盘进“稍后提醒”子菜单选第 4 项，last_snooze 为 weekend、kv_settings ui.snooze.last 写成 "weekend"，随后对打开的会话按 L，弹层高亮的正是该项 |
| Snooze 弹层键盘 | `SnoozePopover` | 1–5、↑/↓/Home/End；Esc 不清空多选 | — | 焦点归还 | 原生已完成 | 键盘走查；已验证：数字键、方向键；截图对比 snooze-popover.webkit-vs-gpui.png（差 0.32%） |
| L 键挂起与认领 | `requestSnoozeChoices` | 由可见按钮认领，挂起 1.5s | — | 换成全局 action | 原生已实现，未验证 | 阅读器加载中按 L；已改为全局 action |
| 自定义提醒时间 | `CustomSnoozeDialog` | `datetime-local`；默认 +1h；校验必须是将来 | `mutate_threads`(snooze) | 自建日期时间选择器 | 原生部分完成 | browser:mail-interactions；`native/apps/waftmail/src/datetime_field.rs` 与 `app/custom_snooze.rs` 单元测试；截图对比 custom-snooze（浅色、深色、错误提示）；隔离数据目录端到端：逐位输入 2027/01/05 08:00 后数据库 `snooze_until` 正确。日历弹出面板（native/apps/waftmail/src/datetime_popover.m、datetime_popover.rs）：照 WebKit 的 WebDateTimePickerMac.mm 做，AppKit 的 NSDatePicker（日历样式，年月日）放在字段左下角下方 139×148 的无边框子窗口里，带窗口阴影，左上角直角、其余 10pt 圆角；点字段打开（获得焦点时不开），不拿键盘焦点（选中的日子画在灰色方块上，与 WebKit 相同），点某天只改日期、保留时间，日历不关，◀ / ▶ 翻月，● 回到所选日期的月份，最早可选时间之前的日子是灰的、点了取最早时间，字段里改值时日历跟着变，字段失焦或对话框关闭时关闭，深浅色跟随界面。与 WebKit 自己的弹层对比（同一对话框、同一位置 497,421）：浅色、深色 zh-CN 弹层和阴影区域都是 0.00%（calendar-popover-light-zh-CN / dark-zh-CN.webkit-vs-gpui.png）。tests/calendar_e2e.rs（macOS；日子的位置不再用本机量出的格子，而是让 AppKit 把日历按选中该日和同列两周外的另一天各画一次，取不同像素的中心，所以在 CI 的 macOS 15 上格子不同也能点中；点下后松开若还在队列里，直接交给日历窗口）：点 22 号得 2026-12-22 10:30，点最早时间之前的 8 号得 2026-12-10 09:30，↑ 改年份后日历跟到 2027，Tab 离开后关闭。Windows、Linux 的日历用 GPUI 画（native/apps/waftmail/src/datetime_popover/drawn.rs）：Windows 照 Chromium（WebView2）的 datetime-local 弹层（Blink 的 calendar_picker.css/.js、time_picker.css、datetimelocal_picker.js 的尺寸和颜色：月份标题、↑ ↓ 翻月、星期行、6 行 28px 的日子、清除 / 今天，右侧小时和分钟两列，深浅色），打开后接管键盘（方向键移动所选日子、Page Up/Down 翻月、Enter 关闭、Esc 还原或关闭），每次选择立即写回字段，最早时间之前的日子是灰的、不能选；Linux 照 WebKitGTK 的 GtkCalendar + GtkPopover（libadwaita 的 _calendar.scss、_popovers.scss：月份和年份各有 ‹ ›、今天下划线、选中日子用强调色），不限最早时间（WebKitGTK 不传），方向键移动焦点、Enter/空格选择、Esc 关闭。单测 datetime_popover::drawn（星期起始、Chromium 的限制与键盘、GTK 的焦点与选择）；check-cross 在 Windows、Linux 目标上编译通过（2026-12-14 19:51，两者都 compiles）。在本机用 `--demo custom-snooze-calendar-chromium` / `-gtk` 强制画出这两种看过；没有与 Windows、Linux 上真实弹层截图对比（本机没有这两个系统）。没做：Chromium 标题后面的年月列表、时间列的无限循环（改为三轮，从中间一轮开始）。字段里获得焦点的数字：macOS 改成 WebKit 的 #007aff 底、白字、3px 圆角、20px 高（深浅色相同，WebKit html.css 的 Cocoa 分支）；Windows 用 Chromium 的选中色 #3390ff、Linux 用 Adwaita 强调色 #3584e4，都是白字，未与真机对照。截图 calendar-drawn-chromium.gpui.png、calendar-drawn-gtk.gpui.png（本机强制画出）。与 WebKit 自己弹层的对比（compare-calendar.sh，2026-12-14）：弹层、阴影 0.00%，对话框区域浅色 0.45%、深色 0.43%。原生缺：只核对了中文区域格式，其他区域格式与 12 小时制未与 WebKit 对照 |
| 移动选择器 | `MovePicker` | 打分、最近 5 项、多账号同路径、IME 守卫 | — | combobox | 原生已完成 | moveTargets 逻辑单测；已验证：move_targets.rs 单测（移植 account-sync 的 moveOptions 用例：多账号同路径、Gmail 标签、打分、最近 5 项）；截图对比（浅色 0.02–0.20%，深色 0.00%）；最近目标存于 kv_settings ui.moveTargets.v1；多选：`--demo move-picker-multi`（勾选第 2–4 行后按 V，参考页同名 demo），scripts/compare-list-states.sh 后对选择器面板区域单独比较（450,131,380×123；整窗差 5% 来自原生遮罩的背景模糊，离屏 WebKit 快照不画 backdrop-filter）：面板浅色 0.14%、深色 0.09%，“3 个会话”标记 0.00%（zh-CN、en 相同；screenshots/move-picker-multi-light-zh-CN / dark-zh-CN.webkit-vs-gpui.png）；IME 守卫：tests/restore_e2e.rs（--demo restore-e2e，本地 IMAP/SMTP，只连 127.0.0.1；每步后测试读服务器上每封信所在文件夹） ime 步骤，按 V 打开选择器，经输入框的输入处理器（`replace_and_mark_text_in_range`）放入组字中的 "Proj"，再按系统在组字时转交的方式发 Enter（只发按键事件，同 gpui_platform_macos 的 keyDown）：选择器仍开、仍在组字、没有移动；输入法提交 "Projects"（`replace_text_in_range`）后组字结束、列表只剩 Projects，再按 Enter 移到 Projects，服务器上该信在 Projects。没有用真实输入法（系统的输入法窗口）测过；组字中的文字也参与筛选（同 React 的 onChange），所以本例提交前后列表都是 Projects |
| 移动执行与撤销 | `moveThreads`、`undoMove` | 按账号分组调用；returnTrip | `mutate_threads` | — | 原生已完成 | browser:batch-trash；已验证：move_targets.rs 单测（分组调用、returnTrip）；--demo move-e2e 端到端（标签、归档邮件，撤销后 sqlite3 核对回到收件箱） |
| 待办列表 | `MailTodos` | 两个 tab、列表动画、空态 | `list_mail_todos`；`waftmail://todos-changed`、`data-changed` | — | 原生已完成 | browser:ai-sorting-todos；两个 tab、列表进出动画、空态；todos-changed / data-changed 时重读；已验证：tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库）；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：空态 todos 0.00–0.02%（4 种外观），todos-filled 0.00%（4 种外观），todos-done 0.02%（4 种外观）（screenshots/todos-*.png）；标题与计数按文字基线对齐（gpui 的 items_baseline 对齐的是行框底边，计数低 1px；改用 list_view::line_baseline 算出下移量）：ui-bbox 量计数墨迹，修改前 y 25–32 对 WebKit 24–31，修改后与 WebKit 完全一致（todos / todos-filled / todos-done × 4 种外观，12 张全部一致） |
| 添加待办 | 添加行 | Enter 添加 / Esc 清空；提交时只读 | `add_mail_todo` | — | 原生已完成 | 已验证：tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库） added 步骤（Esc 清空，Enter 添加，空白合并，输入行清空）；截图 todos-typing 0.02%（4 种外观） |
| 完成 / 重开 / 移除待办 | 行 | 280ms 后提交；移除不可撤销 | `update_mail_todo` | — | 原生已完成 | 已验证：tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库） completed / reopened / removed 步骤（勾选后 280ms 才提交，期间仍显示；重开回到待处理；移除写库且不可撤销）；原生改进（React 没有）：280ms 内退出时仍保存为完成，正在写的保存退出时最多等 3 秒（app/saves.rs，单测 app::saves::tests）；已验证：tests/todos_e2e.rs 最后一步在同一刻勾选（280ms 内）、改名、新增、分类、全部标为已读、改设置后退出，退出后只读查库全部已写入，退出期间不再请求模型；从发出退出到进程结束 11 ms（远低于 3 秒上限）（scripts/e2e.sh 构建通道运行 1 次通过，2026-12-14） |
| 重命名待办 | 双击、铅笔 | 乐观更新，失败回滚 | `rename_mail_todo` | IME 守卫 | 原生已完成 | 已验证：tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库） renamed 步骤（编辑框带出原标题，Enter 提交，库中标题更新）；截图 todos-editing 0.66–0.79%（4 种外观）（剩余：参考图无键盘焦点，选区是灰色，原生窗口激活时为蓝色；焦点环 1.5px 的上下边落在半像素的方式不同）；输入法组字时 Enter/Esc 由共享输入框忽略（compose/input.rs on_key_down 在有 marked 文本时直接返回）；未用真实中文输入法测试；失败回滚只在代码中（未构造失败） |
| 从待办跳到邮件 | 行点击 | `todoSelection` | — | — | 原生已完成 | browser:ai-sorting-todos；已验证：tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库） jump 步骤（打开待办的来源邮件，选中会话）；截图 todos-open 0.05–0.06%（4 种外观） |

### 4.9 写信与草稿

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 打开写信窗口 | C、⌘N、命令面板、回复、菜单栏“写新邮件” | 后端创建窗口；层叠偏移 26px；同一草稿去重；1.5s 兜底显示 | `open_compose_window`、`compose_window_draft`；`waftmail://compose-requested` | GPUI 多窗口 | 原生已完成 | 连开 3 个窗口；已验证：C、⌘N、回复可打开，层叠 26px、同一草稿去重；tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录）：同时开两个新邮件窗口，草稿 id 各不相同；从草稿箱再次打开同一草稿时把已开的窗口提到前面而不新开；命令面板“撰写新邮件”与菜单栏“写新邮件”接到同一入口（app/palette.rs、src/system/shell.rs → app/system_hooks.rs `compose_from_system`），未实测点击；1.5s 兜底显示在原生不需要（窗口同步创建） |
| 写信窗口外观 | `ComposeWindow.tsx` | 720×640，最小 520×420；Overlay 标题栏，红绿灯 (16,20) | — | — | 原生已完成 | 截图；已验证：scripts/compare-compose.sh（new 0.12%、reply 0.09%、new-cc 0.23%、reply-quote 0.49%、forward 1.16%）；scripts/compare-compose-states.sh 对 WebKit 参考逐状态对比（已填写、附件、联系人建议、地址不完整、发件人列表、三种发送前检查），浅色 / 深色 zh-CN 与浅色 en 在 720×640 差 0.10%–0.35%，520×420 最小尺寸差 0.17%–0.66%（docs/native-rewrite/screenshots/compose-*.webkit-vs-gpui.png）；未覆盖：红绿灯（WebKit 参考没有，对比区域从 x=84 起） |
| 发件人选择 | Popover `:697-748` | 账号列表（React 没有别名，也不随账号换签名） | — | — | 原生已完成 | 多账号；已验证：scripts/compare-compose-states.sh from（浅色 zh-CN 0.12%、深色 0.12%、en 0.13%、最小尺寸 0.25%）；键盘同 Radix Popover：打开后焦点在列表，Tab / Shift-Tab 移动并显示焦点环，Enter / 空格选中，Esc 关闭；未验证：键盘操作没有端到端 |
| 收件人输入 | `RecipientField` | 建议 80ms；分隔符；Backspace 删除；粘贴拆分；IME 守卫 | `suggest_contacts` | tag 输入组件 | 原生已完成 | 中文输入法与粘贴列表；地址拆分、补全函数与 TS 用例一致；已验证：scripts/compare-compose-states.sh 截图对比 filled（地址 chip，0.10%）、suggest（建议列表打开，0.22%，最小尺寸 0.50%，列表同 react-aria 限高到窗口底部上方 12px 并滚动）、invalid（地址不完整提示，0.13%）；建议走 core `suggest_contacts`（与桌面同一联系人库），在后台线程查询，过时的结果丢弃。compose_e2e 在新窗口收件人栏注入 GPUI 中文组字事件，候选未上屏时回车与发送快捷键保留组字，提交“林晓”后等到两名联系人，用方向键选择，再用混合分隔符的多个邮箱覆盖选区并按大小写去重。回环服务器核对最终收件人。未切换真实系统输入法。 |
| 抄送 / 密送切换 | 写信窗口 | 显示与隐藏 | — | — | 原生已完成 | 手动；已验证：写信窗口截图对比 new-cc（native/target/compose-cmp-final.txt，差 0.41%） |
| 富文本编辑 | tiptap | StarterKit、Underline、Link、TextStyle、Color、TextAlign、Placeholder；工具栏 B / I / U / 两种列表 | — | 原生富文本编辑器，HTML 往返 | 原生已完成 | 编辑后保存，对比 HTML；已验证：rich-text 对照 TipTap 3.35.1 的导入与编辑测试 |
| 粘贴图片为附件 | 写信窗口 | 文件名 image.<扩展名> | `stage_attachment` | 剪贴板图片 | 原生已完成 | 截图粘贴；已验证：tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录） 把 PNG 交给编辑器的粘贴入口，附件名 pasted.png 暂存后随信发出，模拟 SMTP 收到的附件字节一致；未验证：从系统剪贴板读取图片这一步 |
| 附件添加 | 文件选择 | 单个 20MB 上限；串行暂存 | `stage_attachment` | 原生文件对话框 | 原生已完成 | 选择 21MB 文件；暂存由 tests/drafts.rs 覆盖；已验证：tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录）：300 KB 文件暂存后发出，模拟 SMTP 收到的字节一致；20 MiB + 1 字节的文件被拒并提示“附件 huge.bin 超过 20 MB 限制”；3 MiB 文件读取中关窗被拒并提示“附件正在读取，请稍后关闭窗口”；移除附件后不再发出；暂存失败时退回内联，读不到字节时提示读取失败而不附空文件；附件 chip 截图对比 0.21%（深色 0.25%、最小尺寸 0.53%）；另加了拖入文件（React 没有）；未验证：原生文件对话框本身（端到端直接交给同一入口） |
| 自动保存 | `:305-307` | 350ms / 1500ms；比较指纹 | `save_draft` | — | 原生已完成 | 输入后检查草稿箱；已验证：SQLite 核对草稿写入，核心测试 tests/drafts.rs；tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录）：输入后自动保存一次，再改正文后再存，本地始终只有 1 份草稿；草稿同桌面一样只存本地，服务器草稿箱不 APPEND（每一步都核对模拟 IMAP 的 Drafts 为空）；发出后草稿删除 |
| 关窗保存 | `onCloseRequested :337` | 静默保存；附件读取中则阻止关闭 | `save_draft` | 窗口关闭钩子 | 原生已完成 | 关窗后检查草稿箱；已验证：tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录）：⌘W 静默保存后关窗，从草稿箱重新打开内容还在；附件读取中关窗被拒；没有改动的空窗口关闭不存草稿 |
| 发送 | 按钮、⌘Enter | IME 守卫；先做发送前检查 | `queue_delivery` | — | 原生已完成 | 手动；已验证：--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录）：写信窗口发送回复（Cc、Bcc、附件）走 queue_delivery，模拟 SMTP 只收到 1 封，信封含 Bcc 而数据里没有 Bcc 头，To/Cc/主题/In-Reply-To/References 正确，附件字节一致，已发送文件夹 1 份，原邮件标为已回复；tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录）：模拟 SMTP 在 MAIL FROM 回 550，投递标为失败；从草稿重新打开后连按两次发送（第二次在提交中被忽略），模拟 SMTP 只收到 1 封；最后一个回复丢失时投递标为结果待确认，重开需确认（见“草稿继续编辑”），确认后再发只多 1 封，全程没有重复投递 |
| 发送前检查 | `lib/sendChecks.ts` | 5 种本地检查，加决策模型附件检查（阈值 0.7） | `decision_check_draft` | 确认框 | 原生部分完成 | 各种情形逐一构造；已验证：本地检查与 TS 用例一致，空收件人提示；scripts/compare-compose-states.sh 确认框截图：缺主题（check-subject 0.21%，深色 0.23%，最小尺寸 0.44%）、正文提到附件但没有附件（check-attachment 0.23%）、回复地址未同步（check-reply 0.21%）；zh-Hant、fr、es 0.37%–0.46%；es 的回复地址提示（5.1%）与 ja 的附件提示（5.3%）换行与 WebKit 不同（GPUI 换行用不带字距调整的字宽，ja 用的系统字体不是 WebKit 的比例假名；均非写信窗口代码）；决策模型检查的流程已接好（指纹快照，期间草稿变了提示“草稿已更改，请核对后重新发送。”，阈值 0.7 有单测），`ComposeEnv.decision_check` 已接到 core 的 `decision_check_draft`：tests/reader_ai_e2e.rs（种子数据目录，回环上的 IMAP/SMTP 与模型替身） 第 9 步，正文提到附件却没有附件时，用决策模型的地址和密钥问一个封闭问题，发送停在说明附件的确认框。本次新增确认期间更改正文、附件仍在读取的保护及回归，旧确认不能发送修改后的内容。 |
| 撤销发送 | 主窗口 toast `delivery:<id>` | 按 `sendDelaySeconds` 倒计时，每秒刷新 | `undo_scheduled_delivery`；`waftmail://delivery` | 可更新的 toast | 原生已完成 | 设为 10 秒后发送；已验证：--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录）设为 5 秒，主窗口出现 delivery:<id> 倒计时 toast“邮件将在 {0} 秒后发出”（每秒更新），按“撤销发送”后出现“已撤销发送，返回草稿编辑”并重新打开写信窗口，再次发送后模拟 SMTP 只收到 1 封；未验证：倒计时 toast 没有截图对比 |
| 回复后归档 | `archiveAfterReply` | — | `mutate_threads` | — | 原生已完成 | 开启后回复；已验证：tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录） 打开开关后回复“Budget question”，模拟 SMTP 收到带 In-Reply-To 的回复，原会话离开收件箱进入归档，待同步操作清零 |
| 舍弃草稿（写信窗口） | 按钮 | 无确认；主窗口 toast 8s 内可撤销 | `discard_drafts` | — | 原生已完成 | browser:drafts-trash；已验证：核心测试 tests/drafts.rs（舍弃与撤销）；tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录）：舍弃后窗口关闭，主窗口提示“已舍弃草稿”带“撤销”，草稿离开草稿箱、会话进入废纸篓，按撤销后回到草稿箱；同 React 没有确认框 |
| 存草稿按钮 | 按钮 | 带通知 | `save_draft(notify)` | — | 原生已完成 | 手动；已验证：tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录） 按存草稿后窗口关闭，主窗口提示“已保存至草稿箱”，本地草稿 1 份 |
| AI 润色 | 抽屉 | 9 个 chip 加自定义；流式；替换 / 追加 / 再来一版 | `ai_polish_draft`、`ai_cancel` | 流式 | 原生部分完成 | 手动；已实现（compose/window/ai.rs）：9 个 chip 加自定义指令，流式，预览（去掉脚本和图片），替换 / 追加 / 再来一版，正文为空时提示；已验证：tests/reader_ai_e2e.rs（种子数据目录，回环上的 IMAP/SMTP 与模型替身） 7d/7e：润色优化带草稿 HTML、纯文本、主题和桌面版的动作措辞，流式 18 步，替换后主题“Re: Quarterly plan, agreed”、toast“已应用 AI 优化结果”；自定义指令先 500 再重试，追加后 toast“已追加到正文末尾”；scripts/compare-compose-ai.sh 抽屉下半区 0.04–0.08%，预览 0.06–0.12%；抽屉开合按 React 的 `{opacity:0,height:0}` ↔ `height:auto` 走 160ms EASE_APPLE（compose/window/ai.rs，量出抽屉高度再收放，未对照录屏）；预览文字可以选中（`.waftmail-ai-preview` 是 `waftmail-selectable`）：拖动跨段选择、双击选词、三击选段、Shift 扩展，⌘C 复制，点别处取消（compose/quote_view.rs `render_selectable_quote`，按需开启，回复引用预览不变；单测 a_drag_selects_across_blocks_and_copies_them_on_lines_of_their_own、double_and_triple_clicks_take_words_and_blocks；tests/reader_ai_e2e.rs 7d 用系统鼠标事件从第一段拖到最后一段，选中 "Agreed, Bob: sync first, then search.\nSearch follows i"，2026-12-14 本机一次通过）。与 React 不同：在预览里右键没有菜单（WebKit 有 拷贝 / 查询 等）；编辑器丢掉没有 href 的 <a>（文字保留，看不出差别） |
| AI 草稿版本 | `AiDraftBar` | 换一版、更短、更长，可切版本 | `ai_generate_reply` | — | 原生已完成 | 手动；已实现（compose/window/ai.rs AiDraftBar）：换一版 / 更短 / 更长、版本前后切换、生成中停止；已验证：tests/reader_ai_e2e.rs（种子数据目录，回环上的 IMAP/SMTP 与模型替身） 7b/7c：换一版带当前版本重写（模型收到“换一版”），逐段写入、版本 2/2、可前后切换；更短中途停止后条回到空闲、没有失败提示；scripts/compare-compose-ai.sh ai-bar、ai-bar-versions 下半区 0.00–0.01%（2026-12-14 宽度改为弹簧给定后 0.01–0.06%）；条出现时淡入并从下方 10px 处按 SPRING_GENTLE 弹到位，消失时 150ms 淡出下移 8px（compose/window/ai.rs `bar_motion`，未对照录屏）。进出时的 0.97 缩放用绘制时缩放（`gpui::scaled`，以条的中心为原点）；`layout`：条的宽度跟随内容宽度按 SPRING_GENTLE 弹簧变化（内容在绘制时测量，下一帧开始移动），Reduce Motion 下 y、缩放和宽度直接跳到位。与 React 不同：条里内容自己的 `layout="position"` 移动和忙 / 空闲两种内容的淡入淡出没有画 |
| 写信窗口打开设置 | 模型名、“未配置” | 让主窗口打开设置并聚焦 | `waftmail://compose-open-settings` | 跨窗口消息 | 原生已完成 | 手动；已实现（app/ai_ui.rs open_ai_settings）：激活主窗口并打开设置的 AI 页；已验证：tests/reader_ai_e2e.rs（种子数据目录，回环上的 IMAP/SMTP 与模型替身） 写信窗口步骤末尾：设置打开且在 AI 页 |
| 写信完成通知 | `reportComposeFinished` | 主窗口执行 finishCompose | `waftmail://compose-finished` | — | 原生已完成 | 手动；已验证：进入投递后主窗口显示倒计时 toast 并刷新（--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录））；tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录）：已保存、已舍弃（带撤销）、回复后归档三种结果都由主窗口处理 |
| 窗口标题跟随主题 | `:374` | 250ms 防抖 | — | — | 原生已完成 | 手动；已验证：tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录） 新窗口标题“新邮件”，输入主题后标题变为主题（读的是 macOS 窗口标题；其他平台 gpui 读不回标题，这一检查只在 macOS 做）；防抖 250ms |
| 回复引用与签名 | `lib/reply.ts`、`replyQuote.ts` | Re: / Fwd: 前缀；gmail_quote 引用；签名插入规则 | — | HTML 生成保持一致 | 原生已完成 | unit:replyQuote；与旧版本生成的 HTML 对比；已验证：compose::tests::reply_helpers_match_the_app，1575 例与 TS 一致 |
| 更新前关闭写信窗口 | `closeComposeWindows` | 最多等 6s | 跨窗口事件 | — | 原生已完成 | 写信中触发更新；已实现：compose::close_all_windows 让每个写信窗口按用户关窗处理（先存草稿），6 秒内全部关闭返回 true；重启更新（app/updater.rs）在预留更新闸门之前调用它，没关完时提示“请等草稿或附件处理完成后再重启”；已验证：tests/compose_e2e.rs（--demo compose-e2e，回环模拟 IMAP/SMTP，隔离数据目录） 两个窗口一起关闭，有内容的存为草稿、空窗口不存；tests/update_e2e.rs（--demo update-e2e）写信窗口有内容时点更新说明里的重启更新，窗口关闭、草稿已存 |

### 4.10 添加账号与账号管理

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 提供商画廊 | AddAccountModal 第一步 | Gmail、Outlook 精选，10 个网格，加自定义 | `list_provider_presets` | 两步切换带方向 | 原生已完成 | 截图；已验证：截图对比（亮色 zh-CN 1280×820，React 用 webkit-window-capture）窗口 0.44% / 面板 0.89%（Gmail 页 0.40% / 0.66%，Outlook 页 0.35% / 0.85%）；--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录） 从画廊进入“自定义邮箱”。两步切换的方向动画已实现，未录屏对比 |
| Outlook OAuth | 第二步 | 需要编译期 client id；成功 toast | `start_oauth_account` | 打开系统浏览器并接收回调 | 原生已完成 | 用真实账号授权；已验证：--demo mail-oauth-e2e（tests/oauth_app_e2e.rs：测试扮演浏览器并核对授权页；令牌和 Graph 请求经测试的回环代理只到 login.microsoftonline.com、graph.microsoft.com 两个名字的替身，核对 PKCE verifier；不联系 Microsoft），以测试用 client id 构建时“继续使用 Microsoft 登录”添加新邮箱、出现成功 toast；本仓库构建没有 client id，按钮按桌面端显示未配置（同一测试核对）。未验证：真实 Microsoft 账号 |
| 自动发现 | 第二步 | 根据结果给出提示 | `discover_email_autoconfig` | — | 原生已实现，未验证 | unit:providerDomains；已实现：填地址后调用 core `discover_autoconfig`（桌面端同一代码）并按结果提示；未验证：自动发现要查外部 DNS / HTTP，测试只允许回环，没有端到端 |
| 域名后缀下拉 | 第二步 | 固定后缀的提供商 | — | 下拉菜单 | 原生已完成 | 手动；已验证：截图对比（亮色 zh-CN 1280×820，React 用 webkit-window-capture）（QQ 邮箱，后缀菜单展开）窗口 0.50% / 面板 1.73% |
| Zoho 服务器选择 | 第二步 | standard / organization / custom | — | select | 原生已实现，未验证 | 手动；已实现：standard / organization / custom 三项 select；未验证：没有截图对比 |
| 密码 / 应用专用密码 | 第二步 | Gmail 指引；Enter 添加 | — | IME 守卫 | 原生已完成 | 手动；已验证：Gmail 指引页截图对比（亮色 zh-CN 1280×820，React 用 webkit-window-capture） 0.40% / 0.66%；密码圆点按 WebKit 的大小与位置画成抗锯齿圆（16 个点：间距 8.115 / 8.111 px，首点中心 x 407.55 / 407.59，纵向中心 335.89 / 335.89，每点墨量 21.9 / 21.3；密码框区域 0.56%）；已实现：密码框 Enter 添加，输入法组字时 Enter 不提交（共用 TextInput）；端到端（tests/accounts_app_e2e.rs，真实点击与按键）：点进密码框用键盘输入，最后一段经输入法组字（setMarkedText）；组字时按 Enter 只到达 key-down，不添加账号、不改动密码框；输入法提交（insertText）后按 Enter 开始添加并同步，回环服务器接受这个密码 |
| 高级服务器设置 | 第二步 | IMAP 或 POP3，加 SMTP | — | 表单 | 原生已完成 | 自定义服务器；已验证：截图对比（亮色 zh-CN 1280×820，React 用 webkit-window-capture）“自定义邮箱”窗口 0.68% / 面板 1.45%；--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录） 以自定义 IMAP+SMTP 添加。POP3 只在 core tests/mail_e2e.rs 添加过，窗口里没有端到端 |
| 仅收信 | 第二步、设置账号行、更新密码 | “仅收信，不配置 SMTP”复选框（#90）：勾选后隐藏 SMTP 字段，测试按钮改为“测试收信连接”（只连收件服务器），保存 `receiveOnly` 且不带发件服务器；设置账号行显示“仅收信”；从未同步且需更新密码时显示“仅收信 · 收件服务器” | `test_imap_connection`、`add_password_account` | 已有账号在“服务器与网络”里切换（下一行，React 没有）；写信端见写信行 | 原生已完成 | 端到端（tests/accounts_app_e2e.rs `receive_only_is_stored_and_tagged`，回环 IMAP/SMTP，真实点击）：点选“仅收信，不配置 SMTP”后 SMTP 字段消失、摘要只剩 IMAP、按钮为“测试收信连接”且测试通过；取消勾选恢复 SMTP 字段并清掉测试结果；添加后 core 存 receiveOnly=true、SMTP 主机/端口/加密为空并完成同步；不勾选添加的第二个邮箱保留 SMTP；设置账号页只给第一个显示“仅收信”；第二个邮箱添加前模拟 SMTP 服务器零次登录。单测：receive_only_drops_the_outgoing_server（与 React passwordServerConfig 的 JSON 相同）。截图对比（WebKit ui-snapshot 离屏，1280×820，亮/暗 × zh-CN/en）：设置账号行“仅收信”标签 0.00%，更新密码“仅收信 · 收件服务器”一行（设置页与列表底栏）0.00%；添加表单面板 1.74%（亮）/ 1.47%（暗，zh-CN），差异主要是离屏快照不画复选框方框与 select 外观；未验证：复选框屏上 WebKit 对照、测试中禁用态 |
| 测试连接 | 第二步 | — | `test_imap_connection` | — | 原生已完成 | 手动；已验证：--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录） 错误密码时显示服务器的拒绝原因且不保存账号；测试结果截图 0.74% / 1.65%；不受信任的证书在发送密码前拒绝（core tests/mail_e2e.rs）。未验证：超时文案 |
| 添加账号 | 第二步 | — | `add_password_account` | — | 原生已完成 | 手动；已验证：--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录） 添加后窗口关闭、toast“已添加邮箱 …，正在后台同步”、列表由同步事件填满 |
| 同步范围（添加时） | `SyncRangeField` | 30 / 90 / 365 / 全部 | — | — | 原生已实现，未验证 | 手动；已实现：30 / 90 / 365 / 全部，随添加保存；截图中可见（“自定义邮箱”截图对比（亮色 zh-CN 1280×820，React 用 webkit-window-capture） 0.68% / 1.45%）；未验证：所选范围的同步效果 |
| 重新授权 | 设置账号行、列表底栏 | 同一时刻只允许一个 | `start_oauth_account(reauthorizeId)` | — | 原生已完成 | 让 token 失效；已验证：--demo mail-oauth-e2e（tests/oauth_app_e2e.rs：测试扮演浏览器并核对授权页；令牌和 Graph 请求经测试的回环代理只到 login.microsoftonline.com、graph.microsoft.com 两个名字的替身，核对 PKCE verifier；不联系 Microsoft）：列表底栏“重新授权”先拒绝（toast“授权未完成…”，底栏仍提示），再授权成功（toast“已重新授权 …”，needsReauth 清除）；已实现：设置账号行入口（进行中显示“等待浏览器授权”），同一时刻只允许一个。未验证：真实 OAuth 账号，设置行入口没有端到端 |
| 更新密码 | `AccountPasswordForm` | 先验证后保存；失败时全选输入框 | `update_account_password` | Esc 冲突 | 原生已完成 | 输错再输对；已验证：--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录） 服务器改密码后底栏出现“更新密码”，先输错被拒（输入框全选）再输对保存并重新同步；底栏表单截图 1.78%（原生有焦点环，React 截图窗口未激活无焦点），设置页表单 0.44% / 0.78%；表单展开收起录帧对比（WAFT_MOTION_TRACE 逐帧记录原生高度，React 在 WebKit 里逐帧记录 getBoundingClientRect，各 3 次）：高度 19.5–20.7 ms 开始（React 17–23.6 ms），逐帧高度平均差 0.42–1.01 px、最大 2.6–4.9 px（展开、收起各 3 次） |
| 服务器与网络 | 设置账号行（密码登录的邮箱）、写信窗口 | 收件服务器只读；开关“用这个邮箱发信”；打开时填 SMTP 主机 / 端口 / 加密，用已保存的密码登录验证后才保存，关闭时不连服务器；邮件和草稿保留，有邮件等待发送时不能关闭；“仅收信”旁有“开启发信”。写信窗口用仅收信邮箱点“发送”或按 ⌘↩ 时说明原因，“去开启发信”直接打开该邮箱的这一栏，保存后回到写信窗口。新邮件默认选能发信的邮箱 | `update_account_outgoing` | React 没有；收件服务器不能改 | 原生已完成 | core tests/mail_e2e.rs（回环 IMAP/SMTP）：关闭、重新开启、错误服务器被拒且原设置不变、等待发送时拒绝关闭；端到端 tests/accounts_app_e2e.rs `receive_only_is_stored_and_tagged`、tests/compose_e2e.rs 第 9 步；单测：settings/servers.rs、compose/tests.rs `a_new_mail_is_written_from_a_mailbox_that_can_send` |
| 网络代理、网络连接 | 设置“通用”、设置账号行的“服务器与网络”、添加邮箱第二步 | “通用”里选收发邮件怎样联网：直接连接（默认）、跟随系统代理、手动设置（SOCKS5 / HTTP），“测试连接”逐个连接各邮箱的服务器；检查更新、翻译和 AI 默认跟随系统代理，手动设置时走填写的代理。每个邮箱（含网页授权登录的）可以单独选“跟随通用设置 / 直接连接 / 跟随系统代理”，选后立即生效并同步一次；添加邮箱时也能先选，验证和首次同步都按它走。选了代理但连不上时报错，不改成直连；局域网地址始终直连 | `save_settings`（`networkProxy`、`accountNetwork`，只存本机，不进 WebDAV 同步）、`test_imap_connection`、`add_password_account`、`start_oauth_account` | React 没有；不支持 PAC 和要用户名密码的代理；远程图片、退订请求、WebDAV 同步不走它；Linux 只读环境变量 | 原生已完成 | 单元（src-tauri/src/net_proxy/tests.rs）、core tests/network_proxy.rs（回环服务器与代理）、端到端（tests/accounts_app_e2e.rs `mail_goes_through_the_proxy_set_in_general`） |
| 编辑资料 | 设置账号行 | 别名 60 字、分组 40 字（datalist）、显示名、签名；后端三方合并 | `edit_account_profile`、`get_settings` | datalist 组件 | 原生已完成 | 两处同时编辑制造冲突；已验证：别名 60 字、分组 40 字、显示名、签名，保存走 core `edit_mailbox_profile`（三方合并，别处改过的字段不覆盖，core tests/settings_dialog.rs）；截图 0.13% / 0.22%；分组 datalist 建议（按输入的包含关系过滤、去掉与输入相同的项；↑↓ 移动不循环，Enter 选中，点选，失焦关闭；贴着输入框、行高 20、系统蓝高亮、下方阴影）：过滤单测（settings/accounts.rs），截图对比（亮色 zh-CN 1280×820，React 用 webkit-window-capture）建议区 1.04%（空输入两项）/ 1.09%（输入“工”后按 ↓ 高亮）。端到端（tests/accounts_app_e2e.rs `group_suggestions_take_return_and_click`，--seed 示例邮箱，真实点击与按键）：两个邮箱各键入并保存一个分组（经 core），再次编辑时点击输入框显示建议，清空后两项都在，↓ 不循环、↑ 返回，Enter 选中且不保存、不关闭编辑区，键入过滤，点选另一项后保存资料写入；未验证：深色 datalist（没有 WebKit 深色参照） |
| 移除账号 | 设置账号行 | 先取三项计数，再行内确认 | `account_removal_counts`、`remove_account` | — | 原生已完成 | 有草稿的账号；已验证：--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录） 在设置 › 账号移除，先显示三项计数再确认；确认截图 0.41% / 0.72% |
| 待核对同步操作 | 设置账号页 | 重新提交 / 采用服务器状态 | `review_sync_ops`、`retry_review_flag`、`dismiss_review_op` | — | 原生已完成 | 构造冲突操作；已验证：--demo mail-accounts-e2e（tests/accounts_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录；按钮用真实点击、按键经窗口自己的事件分发与命中测试）：归档时服务器执行了 UID MOVE 但回复丢失（连接断开），操作进入待核对，底栏“去处理”打开设置 › 账号，“采用服务器状态”后列表清空、同步恢复，模拟 IMAP 只收到一次 UID MOVE；--demo mail-review-retry-e2e（同一测试文件）：星标被服务器拒绝五次后进入待核对，服务器恢复后“重新提交”发出（模拟 IMAP 上该邮件带 \Flagged） |
| 同步范围（设置） | 设置账号页 | 修改后执行一次全量同步 | `save_settings`、`sync_account(null)` | — | 原生已实现，未验证 | 手动；已实现：修改后保存 sync_window_days 并执行一次 `sync_account(None)`；设置页截图 0.28% / 0.54% |
| 本地存储清理 | `AccountStoragePanel` | 附件缓存和旧正文；三种 toast | `local_storage_info`、`clear_local_storage` | — | 原生已完成 | browser:sync-storage；已验证：--demo mail-accounts-e2e（tests/accounts_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录；按钮用真实点击、按键经窗口自己的事件分发与命中测试）：“管理”展开面板；30 天范围下“清理旧邮件正文”确认后 toast“已释放 … 本地空间”（先用 UID SEARCH BEFORE 核对服务器仍有原件）；“清理附件缓存”确认后删除服务器仍有原件的空附件，toast“已清理本地内容，数据库空间可供复用”；再清理一次（只剩服务器已删除的邮件的附件，不能删）toast“当前没有可清理的本地副本”；面板截图 0.34% / 0.56%；清理后阅读器先显示“正在加载邮件正文…”再显示正文（--demo mail-e2e（tests/mail_app_e2e.rs，回环模拟 IMAP/SMTP，隔离数据目录）） |
| 签名编辑（撰写页） | 设置撰写页 | 选择账号只在本地有效；有未保存修改时不覆盖 | `edit_account_profile` | — | 原生已实现，未验证 | 手动；已验证：--demo settings-e2e 端到端（sqlite3 核对，未知字段保留）保存后 accounts.signature 更新、显示名不变；core 测试 settings_dialog.rs（三方合并冲突时不写入）；截图对比 0.04%。未验证：有未保存修改时不覆盖 |
| 示例账号移除 | `forgetAccounts` | toast“示例邮件已移除” | — | — | 原生已完成 | `list.rs` `accounts_read`：第一个真实邮箱加入后，示例邮箱的会话、已打开的邮件、缓存的正文和发件人检查立即移除，并只显示一次 toast“示例邮件已移除”。与桌面端一样没有确认框。tests/samples_app_e2e.rs（`--demo mail-samples-e2e`）通过。截图对比新加的 `toast-samples-removed` 演示（ui-reference/main-window.tsx），toast 区域：浅色中文 0.00%、深色中文 0.16%、浅色英文 0.00%、深色英文 0.16% |

### 4.11 设置（逐项）

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 设置窗口外观 | `SettingsModal`、`ModalDialog` | 820×590、86vh、圆角 18、遮罩 32% 加模糊、spring | — | overlay、模糊、spring | 原生已完成 | 亮暗截图；已验证：截图对比面板区（浅色 zh-CN 五页 0.03–0.08%，联系人、Agent 0.01–0.03%；通用、撰写、联系人、Agent 的深色 0.01–0.04%、英文 0.05–0.10%）；进场照 ModalDialog（app/settings/view.rs `entrance`）：遮罩 TRANSITION_FAST 淡入，面板 SPRING_GENTLE 透明度 0→1、上移 8px、缩放 0.96→1（`motion::modal_scale`，用 vendored GPUI 新加的绘制时缩放 `gpui::scaled` 以面板中心为原点，见 vendor/WAFTMAIL-PATCHES.md；安全详情、更新弹窗同样接上），减少动态效果时位移和缩放立即到位、透明度照动；单测 dialogs_scale_up_from_96_percent；切页照 `motion.div key={tab}`：透明度 0.92→1、上移 4px，140ms EASE_APPLE；关闭按钮悬停时图标变 ink；单测 the_dialog_comes_in_as_modal_dialog_brings_it、a_page_comes_in_over_140_ms（2026-12-14 通过）。React 没有出场动画（Radix 关闭即卸载），原生同样直接消失。遮罩模糊已用 `backdrop_blur(4)`，参考截图工具画不出 backdrop-filter，没有对比；进场动画没有录屏对比 |
| 导航 pill 动画 | `:1185-1222` | `layoutId` spring 520/38 | — | 共享元素动画 | 原生已完成 | `settings/nav_pill.rs`：换页时，选中项的底色按 `SPRING_SNAPPY`（520/38/0.9）从旧项滑到新项；两项高度不同时边滑边变形；滑动中又换页，就从当前位置出发；开启“减少动态效果”时直接跳到新项。单元测试 `nav_pill::tests` 4 项通过（50、100、150 ms 时的进度与 motion 的弹簧一致）。静止状态的截图对比（compare-webdav.sh base，设置窗口停在“账号”页），对话框区域：浅色中文 0.00%、深色中文 0.00%、浅色英文 0.01%、深色英文 0.01%。导航文字的颜色过渡（`transition-colors`，Tailwind 4 默认 150ms、cubic-bezier(0.4, 0, 0.2, 1)）已补上（2026-12-14，`nav_pill.rs`）：悬停、移开、悬停到下一项、点击时，文字颜色在 ink-2 和 ink 之间渐变；粗细和图标颜色不渐变，与 React 相同。逐帧对比：WebKit 侧在 webkit-interact 窗口里用页面内的鼠标事件驱动 React 设置页，脚本每帧记录各项文字颜色；原生侧用 `--demo motion-settings-nav`（`WAFT_MOTION_TRACE=1`）按同样的步骤逐帧打印。把每一步的颜色变化按缓动曲线拟合：WebKit 各步 149–152ms，原生 150ms，曲线相同（拟合残差 WebKit 0.21–0.45%，原生 0.03–0.09%）。两边各自从事件时刻起对齐比较，进度最大差：深色中文 7.1–7.6%，浅色英文 0.9–6.9%，深色英文 2.2–4.3%；浅色中文的“移开”为 1.0%，但“悬停”和“悬停到下一项”为 27.1% 和 23.8%。这两步差在起点：拟合出的开始时刻一边 3ms、另一边 20ms，而且两步中慢的一方不同（“悬停”慢的是原生，“悬停到下一项”慢的是 WebKit），所以是记录起点的抖动，不是缓动不同 |
| 深链映射 | `normalizeTab` | privacy → reading 等 | — | 枚举映射 | 原生已完成 | 从各入口打开；已验证：单测 tabs_open_their_page。命令面板的设置项仍提示未实现（可改调 `open_settings(Some(tab))`） |
| 界面语言 | 通用 | 6 种语言 | `save_settings`（重设托盘和菜单栏文案） | 即时切换 i18n | 原生已完成 | 切换后看托盘菜单；已验证：tests/settings_prefs_e2e.rs（--demo settings-prefs-e2e，种子示例数据目录，2026-12-14 本机 scripts/e2e.sh 跑 1 次通过，10.4s）：依次切到 en、zh-Hant、es、zh-CN、ja、fr，每次存储值、界面语言（`app.lang`）立即一致，Mac 上开着轻量模式时菜单栏图标菜单里的“打开 Waft / 写新邮件 / 退出”读回来（muda 菜单项文字，src/system/shell.rs `shown_labels`）就是该语言的词条；不带 --lang 重启按存储的 fr 打开。首次运行照 `adoptSettings`（app/settings/mod.rs `adopt_first_run_language`，在托盘和窗口读设置之前）：存储语言为空时写入窗口打开时的语言——Windows 先取安装器写在 `HKCU\Software\app.waftmail.desktop\InstallerLanguage` 的语言（同桌面端 `initialize_ui_language`），否则 --lang，否则系统语言（sys-locale，`detectUiLanguage`/`uiLanguageForTag` 规则，WebKit 平台只看第一个首选语言、Windows 看全部，匹配不到用 en）；端到端里 --lang ja 的新目录存下 ja，不带 --lang 的新目录存下并显示本机系统语言；单测 the_first_run_language_is_found_as_the_app_finds_it。原生不写 WebView 的 `waftmail.ui-language` 缓存（原生启动时直接读数据库，不需要）。tests/system_e2e.rs 的新邮件通知用例改为带 `--lang zh-CN`（它断言中文通知，原先依赖新库默认简体中文）。未验证：Windows 安装器语言和 Win/Linux 托盘文字未在对应系统上运行（check-cross 通过） |
| 外观主题 | 通用 | system / light / dark | `save_settings` | — | 原生已完成 | 手动；已验证：--demo settings-e2e 端到端（sqlite3 核对，未知字段保留）；重启后保留 |
| 列表密度 | 通用 | card / list | `save_settings` | — | 原生已完成 | 手动；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））；列表跟随（见 4.3 列表密度行：截图对比 0.55%） |
| 打开即已读 | 通用 | 开关 | `save_settings` | — | 原生已完成 | 手动；已验证：--demo settings-e2e 端到端（sqlite3 核对，未知字段保留）关闭后打开未读会话仍为未读 |
| 新邮件通知 | 通用 | 开关 | `save_settings` | — | 原生部分完成 | 后台收信；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））；已验证（原生）：本地 mock IMAP 投递新邮件，窗口在后台时 1.0s 内发出一条“Waft / 你有新邮件。”，指向最新未读会话；窗口在前台时不发（规则检查把“有 Waft 窗口在前台”注入通知路径：前台 0 条、后台 1 条；另外真实激活成功时也断言不发，本机激活成功、0 条；激活失败时测试输出说明，不静默通过）；点击通知打开该会话（tests/system_e2e.rs new_mail_is_announced_only_in_the_background_and_a_click_opens_it、mail_keeps_syncing_in_the_background_and_the_app_idles，可注入的记录后端 `WAFT_NOTIFY_LOG`）；真实系统横幅：未运行（用户决定暂缓：不打包 dev .app、不触发系统授权；未打包的二进制没有 bundle id，UNUserNotificationCenter 不可用）；Windows/Linux 已实现，与桌面端一致：Windows 用 notify-rust 发 toast（`app_id` 为本客户端标识、默认提示音），启动时 `SetCurrentProcessExplicitAppUserModelID`；Linux 用 notify-rust 走 D-Bus；两边点击都不打开会话，桌面端也不打开（src/system/notify.rs `OtherNotifier`）。用 check-cross 做过 Linux/Windows 类型检查，未在 Win/Linux 上运行 |
| 显示新邮件详情 | 通用（开着“新邮件通知”时显示） | 开关 | `save_settings` | — | 原生新增 | 默认关，锁屏也可能看到；一个邮箱时标题是发件人，多个邮箱时标题是收件邮箱；登录验证码和登录链接邮件、应用锁锁定时仍只说“你有新邮件。”（crates/waftmail-core/src/shim/new_mail_details.rs 单测、reliability_tests a_notification_is_about_the_letter_received_last、mail_e2e、system/notify.rs a_locked_app_says_only_that_there_is_new_mail） |
| 通知权限行 | `NotificationPermissionRow` | 7 种状态；窗口获得焦点时重查 | `notification_permission`、`request_notification_permission`、`open_notification_settings` | 读取系统权限 | 原生部分完成 | 首次安装；已验证（原生）：权限行与 React 逐像素一致：未请求、已允许两种状态 × 浅色/深色 × zh-CN/en，行区域差异 0.00%（`--demo system-settings-notify-<状态>` 对照参考 `settings-notify-<状态>`，截图 docs/native-rewrite/screenshots/notification-permission-row-*.webkit-vs-gpui.png）；7 种状态文案 6 种语言单测；窗口获得焦点时重查（src/system/notify.rs）。已验证（原生）：在按钮画出的位置点“允许通知”和“打开系统通知设置”，经可注入的记录后端（`WAFT_NOTIFY_LOG`、`WAFT_NOTIFY_PERMISSION=notDetermined`）：请求一次后变为已允许、“允许通知”消失，打开设置一次且未失败（tests/system_e2e.rs the_permission_rows_buttons_ask_and_open_the_settings）。真实系统授权：未运行（用户决定暂缓）。Windows 读通知权限与桌面端相同：编译桌面端 `mail_notifications/windows_sender.rs`（原地编译）的 `setting`，已启用为“系统已允许”、四种禁用为“已关闭”，打开设置为 `ms-settings:notifications`；Linux 与桌面端一样为 `Unsupported`（check-cross 类型检查，未在 Win/Linux 上运行）；未打包运行时系统返回不支持，行不显示 |
| 刘海验证码开关（mac） | 通用 | 开关 | `save_settings` | cfg macOS | 原生已完成 | 收验证码；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））；刘海面板已接入（见“刘海验证码”行），是否弹出仍由桌面端 `sign_in_notch::present` 按这个开关判断。已验证（原生，本机）：本地 mock IMAP 在 Waft 退到后台时投递一封带一次性验证码的登录邮件，1.0s 后刘海弹出，且这封不再另发新邮件通知；15.3s 后收起（notch.m `kShownFor` 15s）；按设置保存的方式关掉开关后再投递一封，3.0s 内作为新邮件通知发出（“你有新邮件。”），刘海不弹（tests/system_e2e.rs mail_keeps_syncing_in_the_background_and_the_app_idles，经 scripts/e2e.sh 运行） |
| 程序坞未读角标（mac，#136） | 通用 | 开关，默认开；只计收件箱里未读的会话，超过 99 显示“99+” | `save_settings`（`dockBadge`） | 只在 macOS 显示这一行 | 原生已完成 | 桌面端没有。已验证（原生，本机）：默认显示、关掉后立即清除、再打开重新计数、在窗口里读一封后不等服务器就减一（tests/settings_prefs_e2e.rs）；启动后角标与菜单栏计数一致（tests/system_e2e.rs the_menu_bar_item_shows_the_unread_count_and_the_dock_icon_follows_the_window）。macOS 只对已允许通知、并打开“标记应用程序图标”的应用显示角标，所以申请通知权限时一并申请角标；0.5.9 及以前只申请了横幅和声音，升级后再申请一次会在系统设置里加上这个开关（不弹窗，默认关），这一行会说明去哪里打开。已验证（本机，macOS 27.0.1，临时签名的预览包）：按 0.5.9 的方式授权后启动新版，程序坞不显示；打开该开关后不重启就显示 4 |
| 回复后归档 | 通用 | 开关 | `save_settings` | — | 原生已完成 | 手动；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））；已实现：回复进入投递后按开关归档原会话。compose_e2e 通过设置变更入口开启后，核对模拟服务器收到回复、原会话离开收件箱并进入归档、待同步操作清零。没有模拟鼠标点击该开关。 |
| 移至废纸篓前确认 | 通用 | 开关 | `save_settings` | — | 原生已完成 | 手动；已验证：--demo settings-e2e 端到端（sqlite3 核对，未知字段保留）写入后 `confirm_before_trash()` 立即读到；确认框见 4.3 同名行 |
| 关闭窗口后继续后台 | 通用 | 关闭时连带关闭轻量模式；描述有三种 | `save_settings` | 联动逻辑 | 原生已完成 | 关窗；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））、联动单测 changes_patch_the_settings_as_the_app_does；已验证（原生）：关窗只隐藏窗口，应用继续运行，点 Dock 图标重新打开（tests/system_e2e.rs closing_the_window_keeps_waft_running_and_the_dock_brings_it_back）；全屏时先退出全屏再隐藏；隐藏期间继续收信：本地 mock IMAP 账号在后台保持 IDLE，空闲 301s 共用 0.06s CPU（单核 0.02%，每 5s 采样峰值 1.9%，持构建锁测量），随后投递的新邮件 1.0s 内发出通知（tests/system_e2e.rs mail_keeps_syncing_in_the_background_and_the_app_idles，`WAFT_IDLE_SECS=300`） |
| 轻量模式（mac） | 通用 | 开启时连带开启 closeToTray；900ms 后及每次窗口获得焦点时查询状态栏空间 | `menu_bar_icon_in_view`、`save_settings` | 状态栏项可见性检测 | 原生已完成 | 菜单栏挤满时观察；已验证：写入并连带 closeToTray（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））；已验证（原生）：开启后出现状态栏项（未读数 4），关窗后 Dock 图标隐藏、重新打开后恢复，首次气泡只出现一次（tests/system_e2e.rs the_menu_bar_item_shows_the_unread_count_and_the_dock_icon_follows_the_window，截图 docs/native-rewrite/screenshots/system-menu-bar-item-bubble-zh-CN.png）；状态栏空间检测接入（900ms 后和窗口获得焦点时）；未验证：菜单栏挤满时描述切换 |
| 开机自启 | 通用 | — | `save_settings`（`autostart::apply`） | 登录项 | 原生已完成 | 重启系统；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））；已实现：保存前先应用，失败则不保存并提示，与桌面端一致；mac 写 LaunchAgent plist、Linux 写 autostart .desktop、Windows 写 Run 注册表项，内容来自桌面端 `autostart.rs`，加上 `--data-dir`（src/system/autostart.rs，假 HOME 单测 4 个）。安装后的程序与桌面端一样写入系统；还在 cargo 构建目录里的程序（上层目录有 cargo 的 `CACHEDIR.TAG`：开发、测试、scripts/e2e.sh 的副本）以及 mac 上不在 .app 里的程序只写到 `<数据目录>/autostart-preview`；`WAFT_SYSTEM_AUTOSTART=1/0` 可强制（单测 an_installed_copy_registers_and_a_build_does_not）。本机没有注册过登录项（~/Library/LaunchAgents 里没有 Waft 的项） |
| 启动最小化 | 通用 | 描述有三种 | `save_settings` | — | 原生已完成 | 重启应用；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））；已实现：设置开启或带 `--minimized` 启动时窗口不显示，只留 Dock/菜单栏入口（src/system/mod.rs `starts_hidden`）；已验证（原生，本机）：设置里保存“启动时最小化到后台”后不带参数启动，窗口一直没上屏（等待时间设为 2s 后被释放，只有没在屏幕上的窗口才会释放），再启动一次（同 Dock / 托盘“打开 Waft”）重建并显示窗口（tests/system_e2e.rs starting_minimized_from_settings_keeps_the_window_away_until_asked，经 scripts/e2e.sh 运行）。与桌面端的差别：带 `--minimized` 启动时桌面端不建窗口，原生先建一个隐藏窗口、120s 后释放 |
| 阻止远程图片 / 跟踪器 | 阅读 | 开关 | `save_settings` | — | 原生已完成 | 手动；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））；阻止跟踪器由阅读器读取，切换后正文立即重新净化（--demo settings-trackers-off：t06 拦截数 1→0，“已拦截 1 个疑似追踪资源”消失；两种状态的头部截图与 React 0.28%）；阻止远程图片对打开的邮件立即生效（remote_images_e2e：打开 A 时打开设置→屏蔽 4 张、0 次请求，关闭→重新加载，已按按钮放行的 B 不受影响） |
| AI 复核意见自动获取 | 阅读、AI | 两处共用同一状态；写入 AiConfig | `save_ai_config` | — | 原生已完成 | 一处切换，另一处同步；已验证：阅读页开关写入 `ai_config.autoAnalyzePhishing`（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留）），core 测试 the_ai_review_switch_changes_nothing_else；AI 页的开关写同一字段：tests/ai_settings_e2e.rs（“AI 复核意见 on”后 review true，其他字段不变） |
| 深色调暗邮件 | 阅读、菜单 | — | `save_settings` | — | 原生已完成 | 手动；已验证：阅读页开关 --demo settings-e2e 端到端（sqlite3 核对，未知字段保留），立即生效 |
| 文字大小加预览 | 阅读 | 4 档加自定义值；预览字号有动画；Windows 上显示“Ctrl++” | `save_settings` | — | 原生已完成 | 手动；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））、单测 zoom_values_read_as_the_app_writes_them、截图对比 0.05%；预览字号照 `transition-[font-size] duration-150`（Tailwind 默认曲线，每次新字号重新起步，减少动态效果时立即到位，view.rs `preview_step`）：单测 the_preview_size_moves_over_150_ms，tests/settings_prefs_e2e.rs（--demo settings-prefs-e2e，种子示例数据目录，2026-12-14 本机 scripts/e2e.sh 跑 1 次通过，10.4s） 选 125% 后 50ms 字号在 13.5 与 16.9 之间、之后停在 16.9；预览文字的修饰键按平台显示（`PRIMARY_MODIFIER`：Mac ⌘，Windows/Linux “Ctrl+”）。未验证：Windows 上的预览没有截图 |
| 旧版图片许可记录 | 阅读 | 移除时没有错误处理 | `list_allowed_image_senders`、`revoke_image_sender` | — | 原生已实现，未验证 | 有旧数据时（原生没有用含许可记录的数据运行过） |
| 撤销发送缓冲 | 撰写 | 0 / 5 / 10 | `save_settings` | — | 原生已完成 | 手动；已验证：写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））；发送读取这一项（--demo mail-e2e：设为 5 秒时出现倒计时 toast，设为 1 秒时按时发出） |
| AI 启用与服务商预设 | AI | 8 个预设，切换时覆盖地址和模型 | `save_ai_config` | — | 原生已完成 | 手动；已实现（app/settings/ai.rs、view/ai_page.rs）；已验证：单测 presets_are_the_apps（8 个预设同 aiPresets.ts）；tests/ai_settings_e2e.rs（回环上的模型替身，密钥在内存凭据库）：首次打开为 DeepSeek、关闭；选本地 Ollama 覆盖地址和模型（http://localhost:11434/v1、qwen3.5:9b）；关闭 AI 只改 enabled；截图对比（scripts/compare-ai-reply-settings.sh … settings-ai）AI 页对话框 0.13%、页面区 0.18–0.19%（浅、深中文与浅色英文） |
| AI 地址 / 模型 | AI | 失焦时值变化才保存 | `save_ai_config` | blur 钩子 | 原生已完成 | 手动；已验证：tests/ai_settings_e2e.rs（回环上的模型替身，密钥在内存凭据库）：测试前先保存改过的地址与模型；局域网 HTTP 地址提示“AI 服务需使用 HTTPS，本机服务可使用 HTTP”且不保存；单测 local_models_need_no_key_and_only_https_reaches_elsewhere |
| AI 密钥 | AI | 粘贴拦截，失焦或 Enter 时测试；“仍然保存”；清除密钥 | `test_ai_connection`、`save_ai_config` | paste 钩子；IME 守卫 | 原生部分完成 | 粘贴有效和无效 key；已验证：tests/ai_settings_e2e.rs（回环上的模型替身，密钥在内存凭据库）：Enter 测试被拒的密钥（提示“AI 服务不认这个密钥，可能填错了或已失效”，密钥留在框里）、“仍然保存”（AI 打开，占位“••••••••（已保存）”，toast“AI 配置已保存”）、粘贴即测并保存（“AI 已可用”）、测试连接、清除密钥（“已清除 API Key”）；替身只收到三次连接探测，密钥依次为被拒的、新的、新的（2026-12-14 本机 scripts/e2e.sh 再跑一次通过）。输入法守卫：组字期间（有 marked text）字段的按键处理直接返回，Enter 交给输入法确认文字（app/settings/field.rs `on_key_down`），只读过代码，没有用真实输入法验证 |
| 获取密钥链接 | `KeyPageLink`、`lib/keyPages.ts` | 9 个服务 | `openUrl` | — | 原生已完成 | unit:keyPages；已实现：AI 的 6 个服务（app/settings/ai.rs key_page）加决策模型的 3 个（view/decision_page.rs），与 lib/keyPages.ts 的 9 项相同；中文名前后不加空格；窄处换行时文字居中（`<button>` 的 text-align）；已验证：单测 presets_are_the_apps 的 key_page 断言；点击用系统浏览器打开（测试中没有点） |
| AI 子页切换 | `:983-994`、`PageArrival` | 方向滑动；恢复滚动和焦点 | — | 区分键盘与鼠标 | 原生部分完成 | 键盘进入再返回；已实现（app/settings/ai.rs `show_ai_detail`、view/ai_page.rs）：`AnimatePresence mode="wait"`：当前页先 120ms 淡出并向另一侧移 14px（AI_PAGE.leave），再让新页从来的方向 22px 处 240ms EASE_APPLE 滑入淡入；进入功能页从顶部开始，返回 AI 页回到离开时的滚动位置（aiPageScroll，在新页到达时恢复）；tests/ai_reply_settings_e2e.rs 进入 AI 回复页仍通过（2026-12-14 本机一次），动画和滚动恢复未对照录屏。设置窗口的 Tab（2026-12-14）：同 WebKit 在“键盘导航”关闭时，Tab / Shift-Tab 只在文本框之间按文档顺序移动，移到的框全选并滚入视野，到头不再移动（Radix FocusScope 把焦点留在对话框里）（app/settings/field.rs `tab_order`、`tab_target`，view.rs `settings_tab`；单测 tab_moves_through_the_fields_and_stops_at_either_end；tests/ai_reply_settings_e2e.rs 经窗口发送按键：名称 → 提示 → 长期要求 → 停住 → Shift-Tab 回到提示，本机一次通过）。原生缺：键盘进入功能页后返回时焦点回到入口：功能行和“返回”都是按钮，WebKit 在键盘导航关闭时 Tab 不会停在按钮上，所以这条路径在桌面版同样走不到，原生没有做；`<select>` 还不是 Tab 停靠点（WebKit 会停在 select 上）；不跟随系统“键盘导航”打开时停在所有控件上的设置 |
| 快捷回复 / 语气 / 长期要求 | `AiReplySettings` | 400ms 防抖；删除可撤销；恢复默认 | `save_settings`（aiReply） | — | 原生已完成 | 删除后撤销；已实现（app/settings/ai_reply_page.rs）：三张卡、展开编辑（名称聚焦并全选）、400ms 防抖保存、离开页面时立即保存、删除后 toast“已删除「…」”可撤销、添加、设默认语气、恢复默认（toast 可撤销，aiReply 存为空）、长度上限 16/500/1000（按 UTF-16 计）；已验证：tests/ai_reply_settings_e2e.rs、单测 max_length_counts_as_webkit_does 与 new_ids_look_like_the_apps；scripts/compare-ai-reply-settings.sh 打开态页面区 0.07–0.16%，展开编辑态 0.45–0.61%（剩下的是名称框焦点环与选区颜色：WebKit 参考窗口不是 key window；原为 1.83–2.27%，textarea 作为行内元素在行框里多出的 6px 已补上）。2026-12-14 补上：展开收起按 React 的 `{opacity:0,height:0}` ↔ `height:auto` 走 160ms EASE_APPLE（收起时保留原字段直到动画结束），未对照录屏；`maxLength` 改为输入前拦下：字段的 `max_len` 在打字、粘贴、输入法确认时只放进剩余长度（按 UTF-16 计，不拆字符，app/settings/field.rs `fitting`，单测 max_length_cuts_what_goes_in_to_the_room_left），原来的截断保留为兜底；tests/ai_reply_settings_e2e.rs 2026-12-14 本机再跑一次通过 |
| 待办提取设置 | `AiTodoSettings` | AI 未就绪时显示横幅；自动提取；范围 24 / 48 / 168；规则文本加 4 个示例 chip | `save_settings` | chip 动画 | 原生已完成 | 已验证：tests/todos_e2e.rs（--demo todos-e2e，本地 IMAP/SMTP 加本地假 AI 模型，只连 127.0.0.1；每步后只读查库） auto 步骤（规则、范围、开关经设置写入）；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：todo-settings 页面 0.06–0.36%（4 种外观），AI 未就绪横幅 todo-settings-noai 0.06–0.22%（4 种外观）（screenshots/todos-settings-*.png） |
| 决策模型开关 | `DecisionSettings` | 缺少密钥时聚焦密钥框 | `save_decision_config` | — | 原生已完成 | 已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） enabled / off 步骤；缺少密钥时开关会聚焦密钥框（settings/decision.rs）；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-settings 页面 0.03–0.06%（4 种外观） |
| 补分拣 | `DecisionSettings` | 只有布尔状态，没有进度；用版本号丢弃过期结果 | `decision_backfill`；`waftmail://decision-backfill` | — | 原生已完成 | 已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） failure / retried 步骤，decision-backfill 事件依次 false、true、false；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-settings-backfill 0.03–0.06%（4 种外观） |
| 决策服务卡片 | `DecisionSettings` | jev / aliyun / tencent / custom；`role=radiogroup` | `save_decision_config` | radio 卡片 | 原生已完成 | 已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） custom 步骤；选中卡片的 1.5px 内描边按设备像素取整（1x 为 2px，同 WebKit）；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-settings 0.03–0.06%（4 种外观）、triage-settings-custom 0.03–0.06%（4 种外观） |
| 决策地址 / 模型 / 密钥 | `DecisionSettings` | 失焦或 Enter 提交；粘贴时测试 | `test_decision_connection`、`save_decision_config` | IME 守卫 | 原生已完成 | 已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） custom / refused / kept / accepted 步骤（失焦或 Enter 提交，被拒的密钥“仍然保存”，有效密钥测试后保存）；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-settings-key 0.03–0.06%（4 种外观）、triage-settings-refused 0.05–0.09%（4 种外观）；密钥圆点与 WebKit 一致（共享输入框改用 WebKit 实测的圆点后重测） |
| 初始化不覆盖新选择和输入（v0.4.8 #92） | `DecisionSettings :78-95` | 迟到的首次 `getDecisionConfig` 只在期间没有保存、草稿也没变时才写入；刚选的服务和未提交的模型名保留 | `get_decision_config`、`save_decision_config` | — | 原生已完成 | browser:mail-interactions "a late initial read preserves the selected decision service and pending edits"；原生没有迟到的首次读取：打开 AI › 决策模型时 `enter_decision_pane` 同步读 `core.decision_config()`（settings/decision.rs）。已验证：tests/triage_e2e.rs（--demo triage-e2e，`pending_edits_survive`，settings/decision/e2e.rs）：模型框输入后不提交，300ms 后仍显示输入、保存的配置不变；选“自定义”后保存进行中再输入模型名，保存的回答回来后服务仍是自定义、模型框仍是新输入的内容，配置里服务为 custom |
| 决策状态行 | `DecisionSettings` | 6 种 tone；working 持续超过 400ms 才显示 | `get_decision_status`；`waftmail://decision-status` | 呼吸动画 | 原生已完成 | 6 种 tone，working 超过 400ms 才显示，呼吸动画；已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） 的 decision-status 事件；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：ready 0.03–0.06%（4 种外观）、working 0.04–0.07%（4 种外观） |
| 分拣失败与重试 | 失败横幅 | grid 展开动画 | `decision_retry` | — | 原生已完成 | 已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库） failure / retried 步骤（401 时横幅说明并停在原处，重试后补完 4 封）；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-settings-failure 0.05–0.08%（4 种外观）（时间接在文字后同一行；剩余差异：时间不是等宽数字） |
| 4 个决策功能开关 | `DecisionSettings` | 待回复、分类、发送前查附件、可疑提示 | `save_decision_config` | — | 原生已完成 | 已验证：tests/triage_e2e.rs（--demo triage-e2e，本地 IMAP/SMTP 加本地假决策模型，只连 127.0.0.1；每步后用 rusqlite 只读查库）（开关写入 save_decision_config，关后筛选消失）；scripts/compare-triage.sh 对照 WebKit 参考（ui-reference/triage-demos.ts），浅/深 × zh-CN/en：triage-settings-ready 0.03–0.06%（4 种外观）；原生改进（React 没有）：保存按提出的顺序在单独的线程上写，从排队起退出时就会等（app/saves.rs），排在正在写的那次后面的保存也不丢（单测 settings::decision::tests::saves_are_written_in_the_order_asked_for_and_one_failing_stops_none）；已验证：tests/triage_e2e.rs 最后一步在同一刻分类并连续拨两个开关（第二次保存排在第一次后面）后退出，退出后查库 decision_config 两个开关都已写入、分类的 user 行也在（scripts/e2e.sh 构建通道运行 1 次通过，2026-12-14） |
| 翻译目标与策略 | 翻译 | 17 种语言或跟随界面；manual / always | `save_translation_config` | Intl.DisplayNames | 原生已完成 | 手动；已验证：--demo settings-translation-e2e（scripts/translation-e2e.sh，种子数据目录）选日语和“总是”后从 core 读回 ja / always；单测 languages_are_named_as_the_reader_names_them、the_default_target_follows_the_interface_until_one_is_chosen；截图对比翻译页（面板区）0.05% |
| 翻译引擎与字段 | 翻译 | 5 个引擎；字段失焦或 Enter 提交；先测试后保存；“仍然保存”；卸载时提交 | `test_translation_config`、`save_translation_config` | 视图销毁前提交 | 原生已完成 | 输入后直接关窗；已验证：--demo settings-translation-e2e（经 core，回环模型替身，密钥在内存凭据库）：地址和模型提交后保存；替身拒绝的密钥显示“AI 服务不认这个密钥，可能填错了或已失效”和“仍然保存”，点后保存；替身接受的密钥先测试再保存（“密钥有效，已保存”），之后“测试翻译”发出的是存下的密钥；清除密钥；在模型框输入后不离开、直接关窗，关窗时保存（读回 mock-translate-typed）；core 测试按 google / deepl / microsoft / ai / custom_llm 各自的请求和响应格式对回环替身验证；截图对比五个引擎和测试结果：面板区 0.05–0.06%，对话框区 0.04–0.05% |
| 清除翻译缓存 | 翻译 | toast 显示清除条数 | `clear_translation_cache` | — | 原生已完成 | 手动；已验证：--demo settings-translation-e2e 在阅读器翻译之后清除，toast“已清除 5 条翻译缓存”；core 测试 translations_are_cached_per_engine_model_target_and_text_until_cleared、桌面单测 sqlite_translation_cache_roundtrip_and_clear |
| 快捷键方案 | 快捷键 | modern / gmail；每方案 15 行清单 | `save_settings` | 按平台显示键名 | 原生已完成 | Win / Mac 截图；已验证：Mac 截图对比 0.10%、写入（--demo settings-e2e 端到端（sqlite3 核对，未知字段保留））、单测 the_shortcut_table_follows_the_scheme（含按平台的 ⌘A/Ctrl+A、⌫/Del、⌘K/Ctrl+K）；键位按方案切换（useHotkeys.ts 的 `preset`）：主窗口在 Gmail 经典下的键上下文多一个 `Gmail`（app/settings/mod.rs `mail_key_context`、`bind_scheme_keys`），↑/↓ 只在 Waft 现代下切换会话（J/K 两种都有），A（含 ⇧A）回复全部、⇧I 切换已读只在 Gmail 经典下有（⇧R、U 两种都有）；tests/settings_prefs_e2e.rs（--demo settings-prefs-e2e，种子示例数据目录，2026-12-14 本机 scripts/e2e.sh 跑 1 次通过，10.4s）：现代下 ↓ 移到下一封，绑定为 next [down, j]、回复全部 [shift-r]、已读 [u]；改成 Gmail 后 ↓ 不动、J 移动、⇧I 把当前会话改为未读，绑定为 next [j]、回复全部 [a, shift-a, shift-r]、已读 [shift-i, u]（A 只查绑定，不实际打开写信窗口）；重启后仍是 gmail。未验证：Windows 上的清单没有截图 |
| 联系人导入导出 | 联系人 | 见 2.20 | `preview_contact_import`、`import_contacts_csv`、`export_contacts_csv` | 原生文件对话框与解码 | 原生已实现，未验证 | 导入 UTF-16 和 GBK 文件；已验证：单测 csv_files_read_as_the_app_reads_them（UTF-8 BOM、UTF-16 LE/BE、GBK 拒绝、5MB 上限）、an_export_never_replaces_a_file，core 测试 contacts_import_what_the_preview_counted_and_export_them；种子数据目录端到端（--demo settings-contacts-e2e）预览 2/1/1、导入后 address_book 多 2 行（sqlite3 核对）、导出两次得到“Waft Contacts.csv”和“Waft Contacts (1).csv”（UTF-8 BOM）；截图对比 0.01%（预览 0.01%，深色 0.00%，英文 0.00%）。未验证：点击按钮打开系统文件选择框、导出到“下载”后 toast 的“在文件夹中显示”。示例模式（无数据目录）下提示暂不可用 |
| WebDAV 连接与预览 | 账号页 WebDAV | HTML 校验；自签证书；本地网络权限；冲突选择 | `webdav_status`、`preview_webdav_sync`、`confirm_webdav_sync`、`cancel_webdav_preview`、`inspect_webdav_certificate`、`open_local_network_settings`、`sync_webdav_accounts`、`disconnect_webdav`；`waftmail://account-sync-changed`、`local-network-waiting` | 自建表单校验；靠中文错误原文判断的字符串契约 | 原生已完成 | browser:account-sync；已验证：桌面 `src-tauri/src/account_sync/`（含 crypto、dav、plan、trust）与 `local_network.rs` 原样编进 core（build.rs 抽取 mod.rs，其余 `#[path]`；只去掉 `#[tauri::command]` 属性，命令由 core `webdav.rs` 调用，事件进 core 事件流，自动同步与桌面一样 12 秒后开始、每 300 秒一次，随 `start_mail` 在 core 运行时里跑，不占界面线程），桌面 account_sync 全部测试在 core 里运行（含坚果云先建后 MOVE 两台设备往返、证书钉住）；格式互通：独立实现（rust-argon2 + orion）解开桌面代码写的 WAFTDAV1 文件并重封成同样字节、桌面代码解开独立实现写的文件、固定样本文件、两边 Cargo.lock 里格式相关 crate 版本一致；core 端到端 tests/webdav_e2e.rs（回环 HTTPS 自签证书 WebDAV 替身）：首次上传、第二个空数据目录下载、无重复账号、别名改动同步、冲突两种选择、错误同步密码、错误/改回 WebDAV 密码、PUT 500 与 GET 503 中途失败后重试、过期预览、断开后保留邮箱和文件、自动同步约 12 秒后自行拉取且期间状态查询都在 500ms 内返回，日志/事件/数据目录/请求中都没有密钥；原生窗口端到端 tests/webdav_settings_e2e.rs（--demo settings-webdav-e2e，种子数据目录，内存凭据库）：卡片按钮走完证书确认、错误密码、预览、开始同步、立即同步、断开；截图对比 16 个状态 × 浅/深 × 中/英（scripts/compare-webdav.sh；连同凭据 10 个状态和“opened”共 27 个状态 108 张，2026-12-14 GPUI 精确长度改动之后重跑：页面区域差异平均 0.20%、最大 0.82%）；点 连接 后表单按 React 的 `scrollIntoView({ block: "nearest" })` 滚入视野（同一帧之后、立即滚动、按钮行下方 `scroll-mb-6` 24px 贴住设置页底边，已在视野内时不动）：opened 状态（两边都只点 连接、不额外滚动）与 WebKit 截图差 0.01%，原生窗口端到端断言 连接 前滚动 0、之后 159px（最大 175px），按钮行下 24px 与页面底边差 0.00px，另 4 种语言原生截图人工检查，单测 every_text_of_the_card_is_the_apps_in_six_languages；1x 下 0.5px 分隔线是否出现随小数位置与 WebKit 略有不同，macOS 非活动窗口下 WebKit 的单选/复选框画法不同 |
| 凭据同步 | `WebDavCredentialSettings` | 6 步状态机；恢复密钥 | `webdav_credentials_status`、`prepare_webdav_credentials`、`confirm_webdav_credentials`、`retry_webdav_credentials`、`preview_webdav_credential_restore`、`confirm_webdav_credential_restore`、`cancel_webdav_credential_preview`、`disable_webdav_credentials`；`waftmail://mail-credential-sync-changed` | — | 原生已完成 | 两台设备；已验证：桌面 `account_sync/vault/` 原样编进 core，桌面 vault 测试全部在 core 运行；格式互通测试（WAFTCRD1：独立实现解开并重封成同样字节、反向解开、恢复密钥格式与错误密钥）；core 端到端：备份（恢复密钥 wv1- 47 字符，Debug 不显示）、确认、文件无明文、另一台设备错误/格式错误/正确恢复密钥预览、关闭后撤回；core 端到端的邮箱密码按 更新密码 的路径存（`store_account_password_for_test`，Windows 上进桌面代码的 DPAPI 文件，不再只写钥匙串）；原生窗口端到端：凭据同步 → 下一步 出现新恢复密钥（wv1- 47 字符，输出里不出现）、同步所选凭据 时样例邮箱没有密码被拒（所选邮箱需要先登录，再开启凭据同步）且服务器上不生成凭据文件、格式错误的恢复密钥；截图对比 10 个步骤状态 × 浅/深 × 中/英；未运行：恢复确认对真实邮箱服务器的登录验证（只用桌面 vault 测试覆盖） |
| Agent 访问（mac） | `AgentAccessSettings` | 授权邮箱、两个开关、复制接入说明 | `get_agent_access`、`save_agent_access` | — | 原生已完成 | 用 CLI 验证；已验证：桌面端 `src-tauri/src/agent/`（socket 服务、协议、权限检查、`mail.rs`、`cli.rs`）原样编进 core（build.rs 整体抽取 mod.rs，其余 include!），只替换 `WebviewWindow` 和 `compose_window`（shim/agent.rs）；socket 在原生数据目录下（`<--data-dir>/agent/sock`），命令是 `waftmail-native --data-dir DIR agent …`，不给数据目录或给正式版目录（含经符号链接）都回 unavailable、不创建任何文件。core 测试：桌面端 agent/tests.rs 5 个 + 原生 4 个全过；tests/agent_cli.rs 让桌面端原样的 CLI 客户端和原生命令行对同一个原生 socket 跑 19 组命令，标准输出和退出码逐字相同。端到端 scripts/agent-e2e.py（种子数据目录 + --demo agent-e2e，通过设置页自己的开关驱动）44/44：关闭时 unavailable；开启后 socket 目录 0700；accounts 只有授权邮箱；list 分页不重复、--unread、search、read 与 --offset 都只在授权邮箱内且不改未读（sqlite3 只读核对）；别的邮箱的邮件 not_found；没开草稿权限时 draft_access_denied；越权参数 invalid_request 退出码 2；draft reply 存成授权邮箱的草稿、不进发件箱、正文 HTML 转义，窗口收到 data-changed 后草稿箱计数 +1；同样的回复幂等；draft update 旧版本 draft_conflict；draft open 打开写信窗口（截图），再开只把同一个窗口提前；窗口编辑时 update 被拒，关掉后可写；换授权邮箱后原邮箱 not_found / draft_unavailable；关掉草稿权限 draft_access_denied；关闭访问删除 socket、库里存 enabled=false；退出后 socket 文件消失。截图对比（compare-agent-page.sh，面板区/页面区）：关闭、就绪（真实监听）、接入未启动三态 × 浅深 × 中英 12 张 0.01–0.07% / 0.01–0.03%；繁中、法、西 0.06–0.09% / 0.02–0.09%，日文 1.5–2.1%（同字体同布局，假名排版宽几像素，属文字系统）；截图见 screenshots/agent-page-*.png。未验证：点击“复制接入说明”写入剪贴板（为了不覆盖本机剪贴板没有运行；文字由单测 the_instructions_mention_drafts_only_when_allowed 覆盖）。仅 macOS，与桌面端一致；Linux / Windows 需要的改动见 03-backend-ipc-inventory.md“原生版的 Agent 桥” |
| 关于 | 关于 | 版本、检查更新、缓存统计、隐私声明；`formatBytes` 没有 GB 档 | `get_cache_stats` | 编译期版本号 | 原生已完成 | 截图；已实现：检查更新按钮只在支持更新时出现（与 `updater.supported` 相同），检查中显示“正在检查更新…”并禁用，结果用 toast 告知；已验证：截图对比 0.08%、单测 bytes_read_as_format_bytes；检查更新两种状态（--demo update-about、update-about-checking）截图对比 对话框 0.05%、页面 0.06%；tests/update_e2e.rs 在 Linux 上确认按钮不出现、手动检查不联网 |
| 设置写入失败回滚 | store | 串行队列；失败回滚并 toast | `save_settings` | — | 原生已实现，未验证 | 模拟写入失败（存储值损坏时实测写入失败、界面不变；失败 toast 没有截图） |

### 4.12 命令面板、首次运行、更新、原生界面

| 功能 | 入口/组件 | 现有实现要点 | 依赖的后端命令/事件 | 原生迁移要点 | 状态 | 验证方式 |
|---|---|---|---|---|---|---|
| 命令面板开关 | ⌘K、搜索胶囊 | 自绘 overlay 加 cmdk | — | 命令面板组件 | 原生已完成 | `app/palette.rs`；⌘K/Ctrl+K 切换、搜索胶囊打开、Esc 和点遮罩关闭。遮罩模糊 4px、玻璃面板 22px 加 165% 饱和度。截图对比（WebKit 屏幕实拍，因为 WebKit 的快照接口不画背景模糊；1280×820）：空面板浅色 0.17%、深色 0.07%；搜索结果 0.43% / 0.30%；“归档”命令 0.13% / 0.07%；移动子页 0.11% / 0.07%，头部 0.00% |。出入场按 AnimatePresence：遮罩 TRANSITION_FAST 淡入淡出，面板 SPRING_GENTLE 从上方 8px、0.97 倍落下放大到 1，退场上移 6px、缩回 0.97 并淡出（缩放用 vendored GPUI 的 `gpui::scaled`，绕面板中心；静止时恰为 1，直接按无变换绘制），退场期间面板仍画着但不响应，减弱动态效果时位移和缩放直接到位、只保留透明度（单测 it_comes_and_goes_as_the_app_animates_it；端到端核对入场时缩放小于 1、静止后正好 1）。--demo palette-* 截图时动画已在终点，静止画面不变。cmdk 的按键：↑↓、⌃J/⌃P（⌃N/⌃K 先被写邮件和 ⌘K 接走，与 React 全局快捷键一致）、Home/End、⌘↑/⌘↓ 首尾、⌥↑/⌥↓ 跳组、不循环，输入法组字时不处理（单测 keys_move_as_cmdk_moves）。tests/palette_e2e.rs（`--demo palette-check`，`--seed` 隔离数据目录，按键经窗口派发）2026-12-14 跑 1 次通过：分组、提示键、上述按键逐个核对高亮且不进输入框，Esc 后立即关闭、退场时仍在画面上、结束后移除，⌘K 再按关闭
| 固定命令 | `CommandPalette.tsx:274-480` | 22 个固定 id，加账号与文件夹动态项；移动子页 | 多个 | 检索词包含拼音首字母 | 原生已完成 | 过滤和排序逐条移植（`normalize`、`match_score`、`filter_commands`），设置分页检索词含拼音首字母；单元测试 6 个通过。“归档”命令截图 0.35% / 0.30%。移动子页端到端移动并出 toast。设置命令打开设置窗口的对应分页，端到端：“szkjj”回车打开快捷键页，“设置”打开通用页，“关于”打开关于页。“立即同步”同步当前账号（React 的 activeAccountId；--demo mail-e2e 执行同一动作，命令面板输入未在端到端中操作）。“添加账号”打开添加邮箱窗口（未端到端） |。tests/palette_e2e.rs（`--demo palette-check`，`--seed` 隔离数据目录，按键经窗口派发）2026-12-14 跑 1 次通过：根页 26 条命令的 id 顺序与 React buildCommands 一致（含 2 个账号项），四个分组标题，撰写 C、归档 E、星标 S、稍后 L、设置 ⌘, 的提示键；“jrdclst”回车进入逐封处理；输入邮箱地址回车切换到该账号；“qbyx”回车切换到全部邮箱；“xsyd”回车开始新手引导。“添加新邮箱账号”由 accounts_e2e 的“tjzh”回车覆盖。未在端到端中从命令面板执行：立即同步（同一动作由 --demo mail-e2e 覆盖）
| 邮件搜索 | 命令面板 | 120ms 防抖；请求串行化；limit 20；可在全部账号中搜索；pendingEnter | `search_messages` | — | 原生已完成 | 隔离数据目录端到端（`native/target/palette-e2e/`）：“包裹”立刻回车，结果返回后打开第一封；“lumen”17 条结果、↓ 回车打开；无结果显示“未找到匹配”。结果截图 0.63% / 0.51%。按当前账号搜索（侧栏切换账号后）：--demo palette-e2e:包裹 在当前账号为 acct-work 时显示“未找到匹配”和“在全部账号中搜索”，为 acct-personal 时找到并打开 t05。**已批准的修复（桌面版与原生版同一处）**：中文摘要显示成二元分词（“…您的 的包 ⟦包裹⟧ 裹已 已发 发货…”）。原因是索引正文为“原文 + 汉字二元组”（`privacy.rs` `tokenize_for_fts`），FTS5 的 snippet() 从这段索引文字里截窗口。修复在 `src-tauri/src/db/search_snippet.rs`：`search_messages` 仍用原来的 SQL 取命中和排序，只为返回的这些命中取摘要。含汉字的正文用 highlight() 取标记，从原文截窗口（原文即索引正文去掉二元组的前缀，逐字校验 `tokenize_for_fts(原文)` 与索引正文相同，否则退回原 snippet），命中的二元组标回原文对应的字，标记仍是 char(1)/char(2)。不含汉字的正文照旧用 FTS5 snippet()，逐字节不变。没有 schema 改动，也不重建索引。证据：`search_hits_and_their_order_are_unchanged`（1,200 封合成邮件，26 个查询 × 6 种筛选/limit，命中 id 与顺序和修复前的 SQL 逐条一致）；`every_snippet_is_cut_from_the_original_text`（同一邮箱全部命中：无汉字的摘要与修复前逐字节相同，含汉字的摘要都是原文的一段）；另有中文、长文、中英混排、emoji、日文、窗口不切断命中等单测。3 万封合成邮箱基准 `bench_search_snippets`：26 个查询各跑 limit 20/40，合计 787.7 → 649.7 ms，没有一项变慢。`cd src-tauri && cargo test --locked` 377 通过；`native/scripts/locked.sh cargo test --release -p waftmail-core` 全部通过。原生面板端到端（修复后的新构建，--seed 隔离数据目录，--demo palette-e2e:包裹）：t05 的摘要由修复前的“…潮汐 汐商 商城  物流 流通 通知  您的 的包 ⟦包裹⟧ 裹已 已发 发货  已下 下单…”变为原文“…潮汐商城 · 物流通知 您的⟦包裹⟧已发货 🚚 …”；“物流”“发货”同样是原文，“lumen”的结果仍是 FTS5 原样。摘要开头的 `padding:20px 28px;">` 是样例邮件纯文本版本里本来就有的文字，不是这次修复带来的 |。输入变了就丢掉上一次的结果（React onValueChange 的 setResponse(undefined)），改回原来的词会重新搜索而不是立刻显示旧结果。tests/palette_e2e.rs（`--demo palette-check`，`--seed` 隔离数据目录，按键经窗口派发）2026-12-14 跑 1 次通过：当前账号 acct-work 搜“包裹”只有“未找到匹配”和高亮的“在全部账号中搜索”，回车后标题“全部账号中的邮件 (1)”、列出 t05；t05 摘要为“您的⟦包裹⟧已发货”原文，无二元组；“lumen”→“lume”→“lumen”时结果先清空再重新返回。修复仍在：`cargo test --release -p waftmail-core -- search` 12 个 search_snippet/搜索单测通过（含 search_hits_and_their_order_are_unchanged、every_snippet_is_cut_from_the_original_text），1 个基准忽略，tests/search.rs 通过
| 搜索结果打开 | 命令面板 | 设置 `searchMessageId`，阅读器定位到该邮件 | `get_thread_detail` | — | 原生已完成 | 端到端选中结果所在会话并关闭面板；命中的会话在别的账号且不在当前列表时（acct-team 的归档，当前为 acct-work），列表切到该账号的收件箱，会话保持打开，刷新后仍打开（--demo list-e2e（tests/list_paging_e2e.rs，--seed-large 2000 的隔离数据目录，每一步与 core.list_threads 按同样条件整读的前 N 个逐条比对））。会话在后台读取并核对命中（与 selectThread 的 hit 分支一致）：读取期间又打开了别的会话，或列表范围变了，结果丢弃（--demo list-e2e 中命中后立刻点另一封，400ms 后仍是那一封）；读到的会话直接给阅读器用，不再读第二次 |。打开命中前先离开逐封处理（setViewMode("inbox")，不播切换动画，避免切换结束时把收件箱原来的会话盖回去）；在待办事项里打开命中时列表回到收件箱。列表因换账号刷新后重读同一会话时保留打开位置（React 的 searchMessageId 在刷新后仍在；之前刷新会把定位丢掉）。tests/palette_e2e.rs（`--demo palette-check`，`--seed` 隔离数据目录，按键经窗口派发）2026-12-14 跑 1 次通过：从逐封处理打开 t05 后退出逐封处理；在 acct-work 下经“在全部账号中搜索”打开 t05，列表切到 acct-personal 收件箱，刷新后阅读器仍定位在命中的那封；从待办事项搜“migration”打开 7 封邮件会话里较早的一封（acct-work:sent:imap:1:5），阅读器定位在它、列表回到收件箱。滚动到命中那封的位置见“滚动到源邮件”行
| 启动动画 | `lib/launchIntro` | Canvas 场景；快进；减少动态效果分支 | — | GPUI 自绘 | 原生已完成 | 录屏；已验证：场景由 `crates/launch-intro` 照 scene.ts 逐帧用 Core Graphics 画（与 WebKit 逐帧对比的记录见 launch-intro-*.png）；app/intro.rs 把它放进首次运行：时钟按实际帧走（单帧最多算 50ms），2.8s 出“开始使用”（520ms EASE_APPLE 自下方 12px 进入，悬停上移 2px），按钮出现前点击或按键以 3.4 倍速快进，Enter / Space 进入，Tab 停在按钮上，顶部 52px 仍能拖动窗口，指针跟随与悬停加风，进入后按钮淡出并被吹走、天空 0.85s 吹散，减少动态效果时静止画面 0.28s 淡出；场景显示时主窗口不收按键（⌘Q 除外）。截图对比 `--demo first-run-seek:<at>[:<exitAt>]`（即 `__waftIntro.seek`，React 参考用同一函数）：1.2s、3.4s（带按钮）、3.8s 退出中，浅色 zh-CN 与深色 en 共 6 张 0.06–0.24%。tests/first_run_e2e.rs（新数据目录、回环 IMAP/SMTP，2026-12-14 在本机通过）：欢迎场景出现；按钮出现前按 a 只快进、Enter 不进入；按钮出现后 Enter 进入，`ui.firstRun.intro` 写入，场景消失后打开“添加邮箱账号”；同一数据目录再次启动时不再显示（phase Done）；动态效果由测试指定（WAFT_REDUCE_MOTION=0，不随机器设置），同一测试再在新目录用减少动态效果跑一遍：按钮立即出现，按键不快进，Enter 进入。 单测：快进、帧停顿、退出时长、减少动态效果。Windows、Linux 也显示欢迎场景：同一份场景代码（crates/launch-intro/src/draw.rs）在那两个系统上用 tiny-skia 画（skia/canvas.rs 按 Chromium canvas 的规则：颜色透明度、globalAlpha 作用于阴影、阴影 sigma = blur/2 的三次盒式模糊），文字用 fontdb + read-fonts 取系统字体（按 scene.ts 的字体列表，含 wght/opsz 可变轴）、harfrust 排版；本机单测 the_skia_canvas_draws_as_core_graphics_does 把 tiny-skia 与 Core Graphics 逐像素比（1.0s、3.4s 浅色和深色、3.8s 退出中）：差超过 6 级的像素 0.19–0.27%（不含字标那一带，字标肉眼对比相同）；first_run_e2e 在所有系统上都走欢迎场景。未验证：没有在 Windows、Linux 上运行或截图（只用 check-cross 编译），那里的字体与 Chromium、WebKitGTK 实际选到的是否相同未核对；指针跟随和悬停加风没有录屏对比 |
| 新手引导 | `FirstRunTour` | 6 步聚光灯；按键在捕获阶段处理 | 通知权限相关命令 | 锚点定位 API | 原生已完成 | unit:firstRun；已验证：app/tour.rs，6 步（侧栏、列表、阅读器、逐封处理按钮、键盘、添加邮箱），锚点由各部分绘制时记下位置；遮罩浅色 rgba(10,18,44,.44)、深色 rgba(0,0,0,.56)，孔洞 SPRING_GENTLE，遮罩 0.24s 淡入淡出，卡片 0.22s 进 / 0.1s 出，placeCard（宽 336、间距 16、边距 14）；Esc 跳过、←/→、Tab、Enter；阅读器一步在没有打开的会话时打开第一封示例会话；侧栏一步嵌入通知权限行（开启新邮件通知时）；最后一步三种分支。截图对比 `--demo tour-1…6` 与 React 里按 ⌘K 新手引导、→ 走到同一步：浅色 zh-CN 0.09–0.68%，深色 en 0.08–0.64%（12 张）。tests/first_run_e2e.rs：在“添加邮箱账号”里加上账号、关掉窗口后才开始引导（账号加上时仍在等待），→ / ← 切换，最后一步“可以开始了”“开始使用”、没有“稍后再说”，Enter 结束并写入 `ui.firstRun.tour`；命令面板重放后 Esc 跳过；再次启动时欢迎、引导、添加邮箱都不出现。 单测：阶段、卡片位置、按键提示、最后一步文案、5 种语言译文。命令面板“新手引导”已接入。截图里通知权限行是“无法读取系统通知状态”：未打包的二进制读不到通知权限，React 参考在这几个演示里也按此返回 |
| 首次运行状态 | `lib/firstRun.ts` | 两个 localStorage 键 | — | 迁移这两个键 | 原生已完成 | unit:firstRun；已验证：两个键存在数据库 kv_settings（`ui.firstRun.intro`、`ui.firstRun.tour`，后台线程写入），新数据目录从欢迎场景开始，看过欢迎后从等待阶段开始（单测 each_part_of_the_first_run_is_shown_once；端到端见新手引导行）。没有数据库（示例模式）、`--demo` 运行和种子示例邮箱不显示首次运行。从桌面版换过来（用户决定）：第一次启动时 native/apps/waftmail/src/web_storage.rs 把桌面版 WebView 的 localStorage 只读一次（先复制到临时目录再以只读方式打开，WebKit 的两种存放位置都找；值是 UTF-16），把 6.1 里有用的键写进 kv_settings（原生已有的值不覆盖），记下 `ui.webStorage.imported` 后不再读；数据目录里已有账号时，即使没有找到旧值，欢迎和引导也都跳过并记为看过（app/tour.rs）。已验证（只用临时目录里合成的存储文件，没有读本机真实的 WebKit 目录）：单测 web_storage（UTF-16 解码、两种 WebKit 布局、只导入一次且保留原生已有值，含 AI 复核同意）；tests/first_run_e2e.rs a_mailbox_is_asked_for_after_the_welcome_only（2026-12-14 本机通过）：新目录 → phase Intro；带 intro、tour 的桌面存储 → Done；只有 intro → Waiting，三种都不会一启动就打开“添加邮箱账号”（与 React 的 askForAccount 一致，只在欢迎结束时打开）。原生缺：Windows 的 WebView2 存储是 LevelDB，从副本读取（`rusty-leveldb`），键按 Chromium 的 `_<来源>\0` 加格式字节（0 为 UTF-16、1 为 Latin-1）解码；单元测试用本次生成的合成 LevelDB（压缩表 + 日志 + 删除的键 + 其他来源），损坏的存储报错、不标记完成、下次再试 |
| 自动检查更新 | `useDesktopUpdater` | 5s 后一次，之后每 60 分钟；超时 20s / 5min | `desktop_update_target`、plugin-updater | 自建 updater 并校验签名 | 原生已完成 | 模拟 manifest；已实现：waftmail-core 的 updater.rs 按 tauri-plugin-updater 2.14.1 拉取同一个 latest.json（Accept: application/json，204 视为没有更新），版本比较、平台键（`{os}-{arch}-{installer}` 再 `{os}-{arch}`）、下载（Accept: application/octet-stream，按块回报进度）、minisign 验签（含 requireSignedVersion）都照插件做；pubkey 和地址在编译期读 tauri.conf.json，pubkey 为空即不支持；走 core 的 http 客户端；app/updater.rs 按桌面端的计时和超时检查；已验证：单测（manifest 解析、版本比较、平台选择、Tauri 自带签名样例、测试内生成的密钥、改动一字节的包被拒）；tests/update_e2e.rs 用回环模拟服务器和测试密钥跑通自动检查、下载进度、签名不符进入失败状态、重新下载后验签通过；测试地址和测试公钥只在 test-updater 特性（仅测试构建）下读取，发布构建无法改向 |
| 侧栏更新卡片 | `DesktopUpdateCard` | 4 种 phase；“稍后”后折叠 | — | — | 原生已完成 | browser:update-notes；已实现：app/updater/view.rs 的完整卡（发现新版、更新内容、重启更新 / 正在下载 / 重新下载 / 正在重启、稍后 / 前往下载）和折叠后的 28px 图标；已验证：截图对比（ready、downloading、failed、installing、collapsed、later，浅色深色，zh-CN 和 en） ready、downloading、installing、later 0.00–0.31%，failed 0.00–0.82%（英文状态折两行），collapsed 0.31–1.17%（含窗口圆角）；failed 另比 zh-Hant 0.00–0.15%、es 0.63–0.89%、ja 0.90–1.20%、fr 1.93–2.26%，2 倍裁剪并排看排版和折行一致，差异是文字抗锯齿和折行文字约 1px 的位置；tests/update_e2e.rs 点击卡片按钮走完下载失败、重新下载、打开说明 |
| 更新说明 | 对话框 | history 分组、纯文本 notes、发布页三选一 | — | 解析 manifest | 原生已完成 | unit:updateNotes；已实现：app/updater/notes.rs 移植 updateNotePoints / updateHistory，view.rs 画对话框（Esc、点遮罩关闭，模糊遮罩，淡入上移）；已验证：桌面端 updateNotes 单测全部移植并通过；截图对比（分组、纯文本、发布页链接、下载失败，浅色深色，zh-CN 和 en，只量面板） 分组和下载失败 0.36–0.49%，纯文本 0.01%，发布页链接 0.11–0.13%；另加 zh-Hant、ja、fr、es 的分组面板 0.43–0.57%。面板背后的 backdrop-blur：WebKit 离屏快照不画模糊，改用真实 WebKit 窗口截图（webkit-window-capture）对比 zh-CN 浅色深色，左、右、上三块背景都是 0.00%，并把 2 倍裁剪并排目视核对过；原生差异：面板入场没有 0.96→1 的缩放（GPUI 不能缩放元素） |
| 重启更新 | `restartToUpdate` | 再次确认包、关闭写信窗口、预留、安装、重启 | `reserve_desktop_update`、`restart_after_update`、`release_desktop_update` | 活动闸门、macOS 重启 | 原生已完成 | 发信中尝试重启；已实现：按桌面端顺序再次检查、关闭写信窗口、预留闸门（复用 desktop_update 的 UPDATE_GATE 和 begin_activity）、安装、macOS 用 REOPEN_WHEN_GONE 重启、最后释放；安装中整页不可交互、快捷键停用（UpdateInstalling 键上下文）；macOS 按插件做法替换 .app（同盘临时目录、renamex_np 交换、失败退回 rename 再退回管理员权限的 osascript）；Windows 以 /P /UPDATE /R /ARGS 运行 NSIS 安装包；已验证：tests/update_e2e.rs 在 WebDAV 同步预览持有闸门时点重启更新被拒、什么都没装，同步结束后安装：macOS 替换测试临时目录里的一次性 Waft.app 并由替身 open 重新打开；core 单测覆盖替换、坏包、被改动的包；Windows 和 Linux 路径只在 CI 上跑，本机未运行，只用 `scripts/check-cross.sh` 做了类型检查（两者都通过）；Linux 与桌面端一样没有应用内更新（目标为空，卡片不显示） |
| 托盘 | `tray.rs` | 两项菜单、未读 tooltip、未读圆点 | — | 原生托盘（继续用 Rust 实现） | 原生已实现，未验证 | 现有 Rust 单测；已实现：tray-icon 托盘，两项菜单、6 种语言、未读 tooltip，未读圆点用桌面端 `unread_icon` 画（src/system/shell.rs；core 里桌面端托盘像素单测通过）；Linux 每 100ms 泵一次 GTK。“退出 Waft”先保存写信草稿再退出（与 ⌘Q 同走 `system::quit`，在 macOS 上用 ⌘Q 验证）。未验证：没有在 Windows、Linux 上运行 |
| 菜单栏模式 | `menu_bar.rs`、`item.m` | 未读计数、4 项菜单、Dock 图标显隐、首次气泡 | `menu_bar_icon_in_view` | 保留 Obj-C 实现 | 原生已完成 | 菜单栏挤满测试；已验证（原生）：直接编译桌面端 `menu_bar/item.m`；未读计数（0 不显示，超过 99 显示“99+”，core 单测）、4 项菜单、Dock 图标显隐、首次气泡（tests/system_e2e.rs the_menu_bar_item_shows_the_unread_count_and_the_dock_icon_follows_the_window）。菜单的“打开 Waft”“写新邮件”经 AppKit 菜单实际触发：窗口回来、打开一个写信窗口（同一测试）；“退出 Waft”与 ⌘Q 同走 `system::quit`，先保存写信草稿再退出（quitting_keeps_what_was_just_typed_in_a_compose_window，用 ⌘Q 验证）。Dock 未读角标：见“程序坞未读角标”行（0.5.10 起默认开，用户决定）。未验证：菜单栏挤满 |
| 刘海验证码 | `sign_in_notch.rs`、`notch.m` | NSPanel spring 动画；复制或打开链接；显示 15s | — | 保留，与 GPUI 无关 | 原生已完成 | `WAFT_QA_SIGN_IN_DIR` 投递 eml；已验证（原生）：直接编译桌面端 `sign_in_notch/notch.m`；刘海屏（模拟 185×32 刘海）与无刘海屏两种布局的面板、形状、按钮尺寸与 notch.m 公式一致，6 种语言 × 验证码/链接（tests/system_e2e.rs the_sign_in_notch_is_laid_out_as_notch_m_lays_it_out）；真实 WindowServer 截图 docs/native-rewrite/screenshots/system-notch-panel-*.png；实际显示 15.2s 后收起（`--demo system-notch`）。已验证（原生）：点“复制”后按钮变为“已复制”，剪贴板为验证码并带 concealed 类型（测试前后保存并恢复剪贴板），1.7s 后收起（notch.m 复制后 1.1s 再收起）；点“打开链接”打开该链接（测试截获 `openURL:`，没有真的打开）并在 0.3s 内收起（tests/system_e2e.rs the_notch_buttons_copy_the_code_and_open_the_link）。复制验证码后把那封邮件所在的会话标为已读（#138）：没有窗口时也写入数据库并同步到服务器，只影响这一封（tests/system_e2e.rs mail_keeps_syncing_in_the_background_and_the_app_idles，core tests/thread_changes.rs）。未验证：鼠标悬停、离开后 4s 的计时 |
| 刘海复制后立即收起（v0.4.8 #90） | `notch.m` `copyCodeTo:` | 复制后立即隐藏数字、收起为“已复制”，`kCopiedFor` 2.1s 后隐藏；期间忽略鼠标，停在面板上也不延长 | — | 原生直接编译桌面端 `notch.m`，行为随合并进入 | 原生已完成 | tests/macos/sign-in-notch.m（桌面端，鼠标停留时复制）；原生：tests/system_e2e.rs the_notch_buttons_copy_the_code_and_open_the_link 的收起时间改为 2.0–3.0s，`--demo system-notch-buttons` 在复制时让鼠标移入、移出再移入面板，复制后停在面板上（`waft_native_notch_hover`，同桌面端测试）。已验证（原生，本机 scripts/e2e.sh system_e2e 14/14）：复制后 2.3s 收起（2.0–3.0s 内），打开链接后 0.2s 收起 |
| 系统通知 | `mail_notifications.rs` | 只有一句话；窗口在前台时不发 | — | 保留 | 原生部分完成 | tests/native/notification_*.rs；已实现：标题、正文、每轮同步只发一条、窗口在前台不发，均沿用桌面端；点击打开该会话。已验证：见“新邮件通知”行。真实系统横幅：未运行（用户决定暂缓，需要打包的 .app 和授权）；Win/Linux 通知已实现，见“新邮件通知”行（check-cross 类型检查，未在 Win/Linux 上运行） |
| 主窗口释放 | `main_window.rs`、`releasedView.ts` | 8 种阻止原因；ReleasedView v1；补发漏掉的事件 | `release_main_window`、`keep_main_window`、`take_released_view`、`take_missed_events`；`waftmail://release-main-window` | 按桌面端：隐藏 120s（同一个 `WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS`）后，有写信窗口就再等；否则问主窗口的阻止原因（`whatHoldsPage` 的 8 种：列表首次加载、菜单/对话框/选择器/全窗口层、新手引导、浏览器登录、多选、loading toast、更新进行中、任何文本框里有字；菜单和对话框这类层按 pageAtRest.ts 读文档的方式从窗口画出的内容读，隐藏的窗口先在不显示的情况下画一遍再读），有就过 120s 再问；没有就交出 ReleasedView v1 的全部字段、记下窗口位置、关闭窗口并丢掉视图（src/system/release.rs、app/released.rs）。之后 Dock、托盘/菜单栏“打开 Waft”、第二次启动、点通知、写新邮件（隐藏重建）、Agent `draft open`（隐藏重建再打开草稿）都会在原位置重建窗口，像冷启动一样读邮箱和设置，再恢复 ReleasedView。邮件事件是整个运行期间的同一条流，释放期间只留投递结果（最多 50 条，`MISSED_LIMIT`），交给重建的窗口，不丢不重。同步、发送和撤销发送的延时发送都在核心里继续；翻译、AI 等窗口任务只弱引用视图，随视图结束。Agent 套接字每次运行只恢复一次，退出时无论有没有窗口都会关闭 | 原生部分完成 | browser:released-view、unit:releasedView；已验证（原生，macOS）：释放后窗口数 0，视图已被释放；经 Dock、菜单栏“打开 Waft”、点通知三种方式重建，前两种的 ReleasedView 与释放前逐项相同、位置相同、截图差 0.00%，点通知打开了通知里的会话；打开设置时不释放（`overlayOpen`），关掉后释放；写新邮件隐藏重建并打开写信窗口，写信窗口开着时不释放（`composing`），关掉后释放；等待期内重新显示不释放（tests/system_e2e.rs the_hidden_window_is_let_go_and_built_again_as_it_was）。带 5s 撤销发送的邮件在窗口释放后按时发出，服务器只收到一封，投递结果在重建的窗口里只提示一次，再释放重建不再提示（a_send_goes_out_while_the_window_is_away_and_is_told_once）。内存（footprint / 存活堆，`--demo system-release-probe`，打开过 20 封 / 1 封）：显示 102 / 56.1 MiB、82 / 46.8；隐藏 102 / 55.9、79 / 43.7；释放后 80 / 46.1、64 / 36.8；重建后 98 / 54.9、83 / 44.1（MB）。Linux（X11）现在与桌面端（tao/GTK 的 `hide()`）一样把窗口撤下屏幕和任务栏（ICCCM 撤回：unmap 加给根窗口的 UnmapNotify，src/system/linux.rs），所以能判断看不见、按时释放、点托盘重建；Wayland 没有 XID，仍是最小化、不释放；Linux 上“后台继续同步”的演示像用户一样打开“关闭时最小化到托盘”（Linux 默认关），没有托盘时如实报告“关闭即退出”（与桌面端相同）。释放后还清掉阅读器的深色 HTML 缓存，以及没有任何窗口时 GPUI 已载入的图片和字形边界、换行宽度缓存（vendored gpui `forget_loaded_assets`、`forget_layout_caches`），数据库裁剪后把分配器的空闲页还给系统（macOS `malloc_zone_pressure_relief`、glibc `malloc_trim`、Windows `HeapCompact`，src/system/memory.rs；15s 瘦身时也做）。原生缺：Windows、Linux 未运行（check-cross 类型检查通过）；`--minimized` 启动时桌面端不建窗口，原生先建一个隐藏窗口，120s 后释放 |

---

## 5. i18n

### 5.1 支持的语言
`src/i18n/languages.ts:1-8` 的 `UI_LANGUAGES`：

| 代码 | 名称 | 译文文件 | 条目数 |
|---|---|---|---|
| `zh-CN` | 简体中文 | 无（源语言，catalog 为空对象） | — |
| `zh-Hant` | 繁體中文 | `src/i18n/messages/zh-Hant.json` | 1429 |
| `en` | English | `messages/en.json` | 1429 |
| `ja` | 日本語 | `messages/ja.json` | 1429 |
| `fr` | Français | `messages/fr.json` | 1429 |
| `es` | Español | `messages/es.json` | 1429 |

- `DEFAULT_UI_LANGUAGE = "zh-CN"`（`languages.ts:13`）。
- `FALLBACK_UI_LANGUAGE = "en"`（`:16`），只在系统语言无法匹配时使用（`detectUiLanguage`，`:52-58`）。

### 5.2 加载与查找
- **打包方式**：5 个 JSON 在 `catalog.ts:2-6` 静态 import，随前端一起打包，运行时没有网络或懒加载。
- **key 就是中文源串**：调用 `uiText("中文", ...values)`（`index.ts:64`）→ `translate(lang, source, values)`（`catalog.ts:45-57`）。
  - 当前语言没有这个 key 时，**直接返回中文源串**，不会回退到英文。
  - 占位符为 `{0}`、`{1}`…；下标超出参数个数时保留原样。
- **后端错误串**：`uiDiagnostic(value)` → `translateDiagnostic`（`catalog.ts:59-90`）。处理顺序：
  1. zh-CN，或文本中没有汉字：原样返回。
  2. 精确匹配 key。
  3. 用 en catalog 中带占位符的 key，按需生成正则，匹配后对捕获到的值递归翻译。
  4. 按第一个 `:` 或 `：` 拆分：前半部分没有汉字时（例如邮箱地址）保留它，只翻译后半部分；否则翻译标题，并用 ` · ` 接上原文后半部分。
- **语言检测**：`detectUiLanguage(navigator.languages)` 按 BCP47 标签映射，zh-Hant、TW、HK、MO 都映射到 `zh-Hant`。
- **生效与缓存**：语言缓存在 localStorage 的 `waftmail.ui-language`；生效时改写 `document.documentElement.lang`。组件通过 `useUiLanguage()`（`useSyncExternalStore`）订阅语言变化。
- **首次运行**：采用系统语言并写回设置（`adoptSettings`，`useWaftmailStore.ts:274-285`）。后端 `language` 默认为 `""`，serde 遇到缺失时回退为 `"zh-CN"`。
- **字体随语言切换**：`index.css:235-243` 中，`html:lang(zh-Hant)` 使用 PingFang TC 字体栈，`html:lang(ja)` 使用 Hiragino Sans 字体栈；启动动画的部分样式在 en、fr、es 下有差异（`index.css:708-710`）。
- **Intl 依赖**：`Intl.RelativeTimeFormat`、`DateTimeFormat`（多种选项）、`NumberFormat`、`ListFormat`（追踪器 vendor 列表）、`DisplayNames`（翻译目标语言名称）、`toLocaleString` / `toLocaleTimeString`。
- **原生侧另有文案表**：`tray.rs:47-80`、`menu_bar.rs:25-47`、`sign_in_notch.rs:41-51`、`mail_notifications.rs:10-19` 各自用 `match language` 写了 6 种语言；未知语言回退为 zh-CN。`save_settings` 修改语言后，会调用 `tray::relabel` 和 `menu_bar::apply` 刷新这些文案。
- **与 UI 语言无关的两组语言**：
  - 内容翻译目标语言：17 种（`emailTranslator.ts`），是另一套概念。
  - NSIS 安装器语言：6 种（`tauri.conf.json`）。
- **测试**：`tests/ui-localization.test.mjs`（`pnpm test:i18n`）。
- **迁移要点**：
  - Rust 侧继续使用同一批 JSON（例如 `include_str!` 加 serde），保留“中文源串作 key”“缺失时回退中文”“诊断串模式匹配”三条语义。
  - Intl 输出用 ICU4X 对齐，用 `tests/unit/listTime.test.mjs` 等现有用例做对照。

---

## 6. 持久化、环境变量与隐藏功能

### 6.1 localStorage 键（WebView 私有存储；原生第一次启动时由 `native/apps/waftmail/src/web_storage.rs` 迁移一次，`waftmail.theme`、`waftmail.ui-language` 两个缓存不迁（数据库里有设置本身）；Windows 的 WebView2 LevelDB 用 `rusty-leveldb` 从副本读取，Linux 的 WebKitGTK 与 macOS 同一种 SQLite 文件）
| 键 | 内容 | 写入方 |
|---|---|---|
| `waftmail.theme` | 主题缓存，用于首帧避免闪烁 | store |
| `waftmail.layout.v1` | `{listWidth, sidebarCollapsed}` | store |
| `waftmail.collapsedLabels` | 已收起的标签节点 key 数组 | Sidebar |
| `waftmail.snooze.last` | 上次选择的稍后预设 id | SnoozePopover |
| `waftmail.moveTargets.v1` | 最近 12 个移动目标 | store / moveTargets |
| `waftmail.aiReviewConsent` | 已同意 AI 复核的服务地址数组。原生：存在 UI 值库 `ui.aiReviewConsent`（kv_settings，同样是规范化服务地址的 JSON 数组，app/security/text.rs `CONSENT_KEY`）；第一次启动时从桌面版 WebView 存储迁移一次（web_storage.rs；macOS、Linux，Windows 的 LevelDB 不读），同意过的服务不再问 | SecurityCard |
| `waftmail.ui-language` | 界面语言缓存 | i18n |
| `waftmail.firstRun.intro` | 启动动画是否已看过 | firstRun |
| `waftmail.firstRun.tour` | 新手引导进度 | firstRun |

### 6.2 `AppSettings` 24 个字段（后端持久化；前端默认值见 `useWaftmailStore.ts:206-231`）
| 字段 | 前端默认值 | 备注 |
|---|---|---|
| language | 系统语言 | 后端默认 `""` |
| theme | 读缓存，否则 system | — |
| listDensity | card | — |
| shortcutPreset | modern | — |
| blockRemoteImages | true | **后端默认 false**（`models.rs:631`），前端的 true 只在设置加载完成前生效 |
| blockTrackers | true | — |
| darkenMessages | true | — |
| sendDelaySeconds | 0 | — |
| markReadOnOpen | true | — |
| archiveAfterReply | false | — |
| confirmBeforeTrash | false | — |
| textZoom | 1.0 | — |
| syncWindowDays | null（全部） | — |
| autoExtractTodos | false | — |
| todoScanHours | 48 | — |
| todoRules | "" | 最长 1000 字 |
| newMailNotifications | true | — |
| showNotificationDetails | false | 只有原生版读取；通知显示收件邮箱、发件人、主题和摘要（#93） |
| signInNotch | true | 只在 macOS 生效 |
| closeToTray | Linux 上为 false，其它平台为 true | — |
| launchAtLogin | false | — |
| startMinimized | false | — |
| menuBarMode | false | 只在 macOS 生效 |
| aiReply | null（使用默认预设） | 包括 quickReplies、tones、defaultTone、guidance |
| accountOrganization | — | `{[accountId]: {alias, group}}` |

另外三个独立的配置对象：`AiConfig`（6 项）、`DecisionConfig`（10 项）、`TranslationConfig`（8 项）；`AgentAccess` 3 项。字段明细见 2.19。

### 6.3 环境变量（`WAFT_*`）与构建开关
| 变量 | 位置 | 时机 | 作用 |
|---|---|---|---|
| `WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS` | `src-tauri/src/main_window.rs:28` | 运行时 | 覆盖主窗口隐藏后释放的延迟（默认 120s） |
| `WAFT_OUTLOOK_CLIENT_ID` | `src-tauri/src/mail/oauth.rs:45`（`option_env!`） | **编译期** | 没有设置时 Outlook OAuth 按钮禁用（`AddAccountModal.tsx:739-750`） |
| `WAFT_GMAIL_CLIENT_ID` | `mail/oauth.rs:44` | 编译期 | 后端支持 Gmail OAuth，但前端只对 Outlook 开放 OAuth |
| `WAFT_QA_SIGN_IN_DIR` | `sign_in_notch.rs:197-202` | 运行时，仅调试构建 | 把放入该目录的 `.eml` 当作新邮件投递，用于测试刘海面板；文件名为 `*.trusted.eml` 时视为发件人已验证 |
| `WAFT_STAND_IN`、`WAFT_START_AT` | `desktop_update.rs:254-271` | 仅测试 | 模拟更新安装器 |
| `WAFT_TEST_MAIL_TLS_DIR`、`WAFT_TEST_MAIL_TLS_TRUSTED` | `mail/tls/tests.rs:298-299` | 仅测试 | TLS 测试夹具 |
| `WAFT_PROBE` | `providers/discovery.rs:1934` | 仅测试 | 探测一台真实服务器 |
| `WAFT_DISCOVERY_EMAIL`、`_LIST`、`_OUT`、`_JOBS` | `providers/discovery.rs:1968-1985` | 仅测试 | 批量自动发现 |
| `WAFT_ICON_DOMAIN`、`WAFT_ICON_OUT` | `providers/domain_icon.rs:505-511` | 仅测试 | 抓取网站图标 |
| `import.meta.env.DEV` | `main.tsx:126` | 前端编译期 | 安装 `window.__waftIntro` 调试工具 |
| updater `pubkey` | `tauri.conf.json:37` | 构建配置 | 为空时整个更新 UI 隐藏 |

前端 `src/` 中没有读取任何 `WAFT_*` 变量，也没有 feature flag 系统。

### 6.4 隐藏功能、边界流程与平台分支（容易漏掉）
1. **只在 macOS 出现**：Agent 访问页、刘海验证码开关、轻量模式开关、菜单栏或程序坞相关的描述文案、`restart_after_update`、右键路由。判断方式有两种：`USES_DOCK=/^Mac/i` 和 `KeyCap` 的 `/Mac|iPhone|iPad/`，两者略有差异。
2. **轻量模式与“关闭窗口后继续在后台收信”联动**：开启轻量模式会同时开启 closeToTray；关闭 closeToTray 会同时关闭轻量模式。
3. **列表外的值**：文字大小和同步范围会追加一个自定义选项；`sendDelaySeconds` 和 `todoScanHours` 不会，原生 select 会显示空白。
4. **设置 tab 与 store 不同步**：窗口开着时，再次请求与 store 当前值相同的 tab 不会切换过去（`SettingsModal.tsx:1007-1024`）。
5. **AI 设置的竞态**：`get_ai_config` 返回前切换开关，会用默认草稿覆盖已保存的配置（潜在 bug）。
6. **WebDAV 依赖中文错误原文**：用 `UNTRUSTED_CERTIFICATE`、`LOCAL_NETWORK_DENIED` 两个中文常量做等值比较（`WebDavSettings.tsx:14-15`）。
7. **作用对象不一致**：EML、导出正文、打印、拷贝信息、菜单里的退订都作用于 `lastMessage`（可能是草稿）；回复、转发、AI 回复作用于最新的非草稿邮件。
8. **退订入口**：旧版菜单只提供 https，chip 还支持 mailto 和 RFC 8058 一键退订；原生版 0.5.7 起三种都在菜单里，不再有 chip。
9. **垃圾邮件**：不显示退订、不提取待办、不自动翻译、不自动 AI 复核、从不默认放行远程图片。
10. **OTP 标已读规则不同**：列表 OTP 卡复制后 600ms 标为已读；Flow 的 OTP 复制后不标已读。
11. **Flow 计数**：删除不计入“今日已处理”；`flowHandledToday` 不会按日期重置。
12. **在归档文件夹里归档**：仍然 toast“已归档”，撤销会把邮件移到收件箱（是否 bug 待确认）。
13. **头像首字母**：取 `slice(0,1)`，以 emoji 或代理对开头的名字会显示半个字符。哈希 `Math.abs(INT32_MIN)` 在 Rust 中会溢出。
14. **未来时间的邮件**显示“刚刚”。
15. **文件夹置顶**：API 支持 `isPinned`，但 UI 没有入口。
16. **单例确认框**：`MailConfirmation` 已打开时，新的确认请求直接返回 false。
17. **demo 账号**：id 以 `demo` 开头。很多功能会跳过它：内联图、本地存储面板、凭据同步、标签编辑、重新授权提示。
18. **`get_cached_security_analysis`**：在 `tauri.ts:319` 定义了，但前端没有调用。
19. **`translationForceRefresh`**：在 UI 中永远为 false，没有“强制重新翻译”的入口。
20. **测试用 `data-*` 属性**：`data-tour`、`data-ai-feature`、`data-settings-back`、`data-ai-page`、`data-key-page`、`data-todo-rules`、`data-service`、`data-decision-status`、`data-desktop-update`、`data-update-notes`、`data-message-id`、`data-mail-selection-source`、`data-waft-scroll`、`data-translation-target`、`data-discard-draft`、`data-ignore-keyboard` 等。浏览器测试依赖这些属性定位元素；原生版本需要提供等价的测试钩子（如 GPUI 的 test id 或 debug selector）。

---

## 7. 后端接口索引（前端用到的全部）

### 7.1 命令（115 个，按领域分组；前 110 个来自 `src/lib/tauri.ts`）
- **启动 / 通知 / Agent**：`get_startup_issue`、`notification_permission`、`request_notification_permission`、`open_notification_settings`、`get_agent_access`、`save_agent_access`
- **账号**：`list_provider_presets`、`discover_email_autoconfig`、`get_domain_icon`、`test_imap_connection`、`add_password_account`、`start_oauth_account`、`list_accounts`、`edit_account_profile`、`update_account_password`、`review_sync_ops`、`dismiss_review_op`、`retry_review_flag`、`account_removal_counts`、`local_storage_info`、`clear_local_storage`、`remove_account`
- **文件夹与会话**：`list_folders`、`update_folder_meta`、`rename_folder`、`delete_folder`、`set_folder_hidden`、`list_threads`、`get_thread_detail`、`get_message_body`、`load_inline_images`、`set_message_spam`、`undo_message_spam`、`mutate_threads`、`discard_drafts`、`restore_messages`、`mark_folder_read`、`restore_unread`、`sync_account`、`search_messages`
- **联系人**：`suggest_contacts`、`preview_contact_import`、`import_contacts_csv`、`export_contacts_csv`
- **发送与设置**：`send_message`、`allow_image_sender`、`revoke_image_sender`、`list_allowed_image_senders`、`get_settings`、`save_settings`
- **窗口 / 内存**：`trim_memory`、`release_main_window`、`keep_main_window`、`take_released_view`、`menu_bar_icon_in_view`、`take_missed_events`
- **WebDAV**：`webdav_status`、`preview_webdav_sync`、`confirm_webdav_sync`、`cancel_webdav_preview`、`inspect_webdav_certificate`、`open_local_network_settings`、`sync_webdav_accounts`、`disconnect_webdav`、`webdav_credentials_status`、`prepare_webdav_credentials`、`confirm_webdav_credentials`、`retry_webdav_credentials`、`preview_webdav_credential_restore`、`confirm_webdav_credential_restore`、`cancel_webdav_credential_preview`、`disable_webdav_credentials`
- **安全**：`get_cache_stats`、`get_cached_security_analysis`（未使用）、`verify_sender_domain`、`analyze_email_security`
- **决策与分拣**：`get_decision_config`、`save_decision_config`、`decision_backfill`、`test_decision_connection`、`decision_check_draft`、`get_decision_status`、`decision_retry`、`set_thread_triage`、`get_message_triage`、`get_triage_counts`
- **AI 与待办**：`get_ai_config`、`save_ai_config`、`test_ai_connection`、`ai_generate_reply`、`ai_ask_mail_selection`、`ai_polish_draft`（后三个经 Channel 流式返回）、`list_mail_todos`、`extract_mail_todos`、`add_mail_todo`、`rename_mail_todo`、`update_mail_todo`
- **翻译**：`get_translation_config`、`save_translation_config`、`test_translation_config`、`translate_segments`、`clear_translation_cache`
- **写信与投递**：`stage_attachment`、`save_draft`、`queue_delivery`、`undo_scheduled_delivery`、`open_compose_window`、`compose_window_draft`、`edit_local_draft`
- **附件与链接**：`open_attachment`、`preview_mail_link`、`open_mail_link`、`prepare_forward_attachments`、`save_attachment_to_downloads`、`unsubscribe_message`、`export_message_eml`、`get_message_raw_source`
- **其余 5 个直接 invoke**：`desktop_update_target`、`reserve_desktop_update`、`restart_after_update`、`release_desktop_update`（`useDesktopUpdater.ts`），`ai_cancel`（`aiStream.ts`）
- **插件调用（不是 invoke）**：`plugin-opener` 的 `openUrl`、`revealItemInDir`；`plugin-updater` 的 `check`、`download`、`install`；`@tauri-apps/api/app` 的 `getVersion`；`getCurrentWindow()` 的 `setTitle`、`onCloseRequested`、`unminimize`、`setFocus`。

### 7.2 事件
| 事件 | 发出方 | 监听方 | payload / 用途 |
|---|---|---|---|
| `waftmail://release-main-window` | 后端 `main_window.rs` | App | 请求释放页面 |
| `waftmail://data-changed` | 后端 | App（70ms 合并）、MailTodos、菜单栏（Rust） | 变化的范围 |
| `waftmail://sync-status` | 后端 | App、Sidebar、MessageList | 同步进度与错误 |
| `waftmail://delivery` | 后端 | App | 投递状态，用于撤销 toast |
| `waftmail://ai-config-changed` | 后端 | App、ComposeWindow | AI 配置更新 |
| `waftmail://todos-changed` | 后端 | MailTodos | 待办变化 |
| `waftmail://decision-backfill` | 后端 | DecisionSettings | 布尔值，补分拣是否进行中 |
| `waftmail://decision-status` | 后端 | DecisionSettings | `DecisionStatus` |
| `waftmail://account-sync-changed` | 后端 | App、WebDavSettings | WebDAV 账号同步状态 |
| `waftmail://mail-credential-sync-changed` | 后端 | WebDavCredentialSettings | 凭据同步状态 |
| `waftmail://local-network-waiting` | 后端 | WebDavSettings | 布尔值，等待 macOS 本地网络权限 |
| `waftmail://compose-requested` | 后端 `main_window.rs:447`（推断来源是菜单栏的“写新邮件”）。页面未在监听时，请求会挂起，等下一个页面加载后再送达 | App | 请求打开写信窗口 |
| `waftmail://compose-finished` | 写信窗口（emitTo main） | App | 写信结束 |
| `waftmail://compose-open-settings` | 写信窗口 | App | payload 为 tab 名 |
| `waftmail:toggle-translate`（window） | useHotkeys | ThreadReader、FlowView | T 键 |
| `waftmail:ai-reply`（window） | useHotkeys | AiReplyPopover | I 键 |
| `waftmail:open-snooze`（window） | `lib/snooze.ts` | 可见的 SnoozePopover 触发按钮 | L / B 键，未认领时挂起 1.5s |
| `waftmail:mail-text-action`（iframe 元素） | SandboxedEmailFrame、desktopContextMenu | MailTextActions | `{action:"menu"\|"translate", point?}` |
| `window.__waftContextMenu(x,y)` | Rust `context_menu.rs` 调用 | `desktopContextMenu.ts` | 返回 bool 表示是否已处理 |

---

## 8. 设计令牌与动效常量（像素复刻用）

### 8.1 颜色（`src/styles/index.css:3-131`；“—”表示本次没有摘录，需回查源码）
| token | 浅色 | 深色 |
|---|---|---|
| `--waftmail-sidebar` | `rgba(241,243,246,.72)`（叠在 vibrancy 上） | `rgba(20,21,26,.62)` |
| `--waftmail-list-bg` | `#f6f7f9` | `#121316` |
| `--waftmail-paper` | `#fff` | `#17181c` |
| `--waftmail-surface` | `#fff` | `#1b1d22` |
| `--waftmail-surface-elevated` | `#fff` | `#202229` |
| `--waftmail-row-active-bg` | `#fff`（Windows 上为 `#eaf0fc`） | `#22242c` |
| `--waftmail-ink` / `-2` / `-3` | `#18181c` / `#585963` / `#8c8d96` | `#eceef2` / `#9a9da8` / `#636773` |
| `--waftmail-wash` / `-strong` | `rgba(15,18,28,.042)` / `.072` | `rgba(255,255,255,.05)` / `.088` |
| `--waftmail-accent` / `-text` / `-soft` | `#2563eb` / `#1d4ed8` / `rgba(37,99,235,.095)` | `#3b82f6` / `#7cb3ff` / `rgba(59,130,246,.14)` |
| `--waftmail-amber` / `green` / `red` | `#d97706` / `#16a34a` / `#dc2626` | `#f59e0b` / `#34d399` / `#f87171` |
| `--waftmail-border` / `-subtle` / `-strong` | `rgba(15,18,28,.068)` / `.04` / `.12` | — |
| `--waftmail-keycap-bg` | `#e9ecf2` | `#393d49` |
| `--waftmail-settings-bg` | `#f5f5f7` | `#16171b` |
| `--waftmail-settings-sidebar` | `rgba(244,245,248,.88)` | `rgba(28,29,34,.88)` |
| `--waftmail-settings-card` | `#fff` | `#202127` |
| Linux 侧栏 | `#eff1f5` | `#1d1f24` |
| 硬编码颜色 | 开关、返回按钮、语气单选用 `#007AFF`；成功底 `rgba(22,163,74,.1)`；失败底 `rgba(220,38,38,.1)`；警告底 `rgba(217,119,6,.14)` | — |

### 8.2 字体与通用类
- **字体栈**：`-apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Segoe UI"`，`font-feature-settings "cv02","cv03","cv04","cv11"`，开启 antialiased。zh-Hant 和 ja 另有字体栈。
- **全局 `user-select: none`**，只有 `.waftmail-selectable` 等少数元素可选中文字。
- **界面文字换行**：原生按 WebKit 625.1.21（macOS 27 自带）及以后的规则换行，所有系统上都一样（GPUI 的 `waftmail_line_break.rs`，阅读器的 Parley 用同一套）。**已接受的差异：较老的 macOS（macOS 26 及以前，系统 WebKit 早于 625.1.21）上，桌面版按旧规则换行，原生仍按新规则。** 差别只有 WebKit 的两处修正：
  - 625.1.14（311088@main，“word-break: break-all allows CJK close punctuation to start a line”）：一行连第一个字都放不下时，新规则把紧跟其后、不能放在行首的标点（’ … “ ” 、 。 」 等）留在同一行，旧规则在第一个字后面断开。同一处修正的另一面：旧规则下 break-all 在任意两个字之间都能断，也会在不能放在行首的字前（句号后的ー）或 UAX #14 不拆开的一对字中间（' 和 あ 之间）断开，新规则不断；
  - 625.1.21（“Line break should not appear after U+201D”）：‘ “ « 是开引号、’ ” » 是闭引号，紧挨汉字时在开引号前、闭引号后可以断行，其他情况不断；旧规则下 ‘ ’ « » 两侧都不断，“ ” 交给 ICU。
  
  这两处都是 WebKit 修正的错误，两套规则在 macOS 27 上结果相同；只用一套让界面和阅读器一致，也不必在代码里保留旧错误。`tests/text_wrap_webkit.rs` 在系统 WebKit 较老时把能用这两处修正解释的情形单独列出并计数，其他任何差异仍然失败。
- **材质**：
  - `.waftmail-liquid-pill`：高 32，`blur(20px) saturate(165%)`。
  - `.waftmail-liquid-seg`：高 31，`min-width 34`，padding `0 9px`。
  - `.waftmail-glass`：`blur(22px) saturate(165%)`。
  - `.waftmail-dropdown-menu`：`blur(28px) saturate(185%)`。
  - Windows 上带拖动区的 glass 元素关闭 blur。
- **按压效果** `.press-scale`：按下时 scale 0.97，transform 150ms，颜色 120ms。
- **滚动条** `.waftmail-scroll`：宽 10px，thumb 最小高 32px。
- **注意 CSS 层叠**：`index.css` 没有使用 `@layer`。这些自定义类不在任何 layer 中，优先级高于 Tailwind v4 的 utilities（它们在 `@layer utilities` 里），所以组件上写的 `w-[32px] p-0`、`h-7 rounded-lg` 等可能被覆盖。**像素值必须以 DevTools 的计算样式或截图为准，不能照搬类名**。

### 8.3 动效（`src/lib/motion.ts` 等）
| 名称 | 参数 |
|---|---|
| `EASE_APPLE` | cubic-bezier(0.22, 1, 0.36, 1) |
| `SPRING_SNAPPY` | stiffness 520 / damping 38 / mass 0.9 |
| `SPRING_GENTLE` | 380 / 34 / 1 |
| `SPRING_TACTILE` | 600 / 28 |
| SlidingTabs pill | 460 / 34 |
| `TRANSITION_FAST` | 140ms EASE_APPLE |
| `TRANSITION_BASE` | 200ms |
| 菜单 | 打开 160ms、关闭 110ms；popover 打开 170ms、关闭 120ms |
| tooltip | 延迟 380ms，动画 140ms |
| Radix Switch | 颜色 180ms，拇指 200ms |
| 共享元素 | `waftmail-folder-pill`、`settings-nav-pill`、`settings-ai-pane` |

**已接受的差异：起步早一帧。** 原生动画在状态改变后提交的那一帧就开始，framer-motion 要到下一帧才开始（它在提交后的下一帧读取起点并启动动画），所以原生在所有 motion 动画上都比 React 早一帧（60 Hz 下约 16.7ms），曲线和时长相同。帧录制可以看出这一点，例如批量操作栏、勾选框和 inbox↔flow 切换（`--demo motion-list` 对比 WebKit 的 `__waftListMotion`）。经决定，所有地方都接受这一帧差，不加人为延迟。

---

## 9. 不确定项（需实测，不要据此直接实现）
1. sonner toast 的默认时长：代码没有设置，推断约 4s。
2. `ModalDialog` 是否有退场动画：Radix Presence 可能立即卸载。
3. Radix 在捕获阶段处理 Esc：关闭设置、菜单或弹层时，是否会连带清空多选；`AccountPasswordForm` 中按 Esc 是否会关闭整个设置窗。
4. `backdrop-blur-xs` 的实际值（推断为 Tailwind v4 的 4px）；liquid 控件的最终尺寸（见 8.2 的层叠问题）。
5. tiptap 的默认快捷键集合（代码没有显式配置）。
6. 写信窗口能否拖入附件：代码中没有实现，Tauri 的原生文件拖放事件也没有接入。
7. ~~正式发布构建是否在 CI 注入了 updater pubkey。~~ 已确认：`release.yml` 从仓库变量 `WAFT_UPDATER_PUBLIC_KEY` 注入（见 2.23）。
8. 焦点在 iframe 内时：WebKit 下 T、Shift+F10 是否生效；全局单键快捷键是否失效。
9. Windows（WebView2）的右键路由：Rust 侧没有对应分支，前端的监听是否生效。
10. cmdk 默认的 vim 绑定（Ctrl+N/P/J/K）与全局 Ctrl+N 写信是否冲突。
11. 单实例回调的具体行为；macOS 应用菜单是否就是 Tauri 默认菜单（WebView 中拷贝、粘贴、撤销依赖它的编辑菜单）。（原生已按 Tauri 默认菜单重建，见第 3 节“macOS 应用菜单”；原生单实例在第二次启动时唤起前一个窗口。）
12. 点击标签颜色色块后，右键菜单是否保持打开。
13. 稍后处理文件夹的后端排序方式：如果不是按时间倒序，日期分组标题可能重复出现。
14. 附件预览模态打开时，全局快捷键是否仍然生效（它没有设置 `data-ignore-keyboard`）。
15. 纯文本邮件（后端包成 `<pre>`）整封翻译后正文是否不变。（按代码是不变：`<pre>` 被跳过。原生改为翻译它，用户 2026-12-13 批准，见“整封翻译”行。）
16. `NotificationPermissionRow` 返回 null 时，`SettingsCard` 是否多出一条分隔线（双线）。是否保留这个怪癖，需要设计确认。

---

## 10. GPUI 复刻风险（按风险从高到低）
1. **HTML 邮件渲染**（`SandboxedEmailFrame`、`emailSanitizer`、`darkFormatter`、`emailTranslator`）。
   - 依赖 iframe 和 DOM 的能力有：清洗（只取 body）、CSP 与网络策略、高度测量、CSS `zoom` 适配与 0.55 阈值、`:has` 放宽阅读列、链接 rect 与 `elementFromPoint` 命中校验、文本选区与 range rects、深色模式两层处理（需要 computed style）、翻译时按 computed display 分段并回填、引用折叠、cid 图片注入、打印。
   - 每封展开的邮件各有一个独立文档。
   - 可选方案：Blitz（Stylo + Taffy + Parley + Vello）嵌入 GPUI，或每封邮件嵌一个 WebView。两者都要用 `tests/browser/equivalence` 的语料对拍。
2. **富文本编辑器与收件人输入**。tiptap 的 HTML 往返、粘贴图片、撤销历史、placeholder、链接和颜色，以及 `RecipientField`（react-aria ComboBox + TagGroup）的分隔符、粘贴、IME。GPUI 没有现成的富文本编辑器，写信窗口是从零实现工作量最大的部分。
3. **材质与动效的像素一致性**：
   - backdrop blur：liquid pill 20、glass 22、dropdown 28，以及遮罩模糊；macOS vibrancy。
   - 共享元素 spring（文件夹 pill、设置导航、SlidingTabs）。
   - height:auto 展开、带退场动画的 `AnimatePresence`（Flow 卡片方向、popLayout 列表、数字滚动）。
   - CSS 层叠导致类名与实际像素不一致。
   - 0.5px 细线与半透明叠色。
   - 需要 spring 求解器，并支持“减少动态效果”。
4. **键盘、焦点与控件语义**：
   - Radix（Dialog、Dropdown、ContextMenu、Popover、Tooltip）、cmdk、react-aria 的键盘、typeahead、碰撞翻转和焦点归还规则。
   - 28 个全局键位及其守卫顺序、Escape 链。
   - 23 个原生 `<select>`（弹出层是系统菜单）、`datetime-local`、`<dialog>`、`datalist`、`<details>`、HTML 表单校验气泡。
   - IME：一部分输入有守卫，一部分没有。
   - 拖放（5px 阈值、ghost、拖后抑制点击）。
   - 这些在 GPUI 中都要自建，并且逐项对齐行为。
5. **多窗口协议、状态与本地化迁移**：
   - 写信窗口与主窗口之间的跨窗口事件（完成、打开设置、更新前关闭并保存）。
   - 主窗口释放与视图恢复（`ReleasedView` v1、补发漏掉的事件）。
   - 9 个 localStorage 键需要迁移，否则用户的布局、引导进度、AI 复核同意、最近移动目标都会丢失。
   - Intl 格式化逐字一致：6 种语言 × 相对时间、日期、列表、语言名。
   - 后端中文错误串与前端的字符串契约（`uiDiagnostic` 的模式匹配、WebDAV 的等值比较）。

其它中等风险：
- 虚拟列表行高不统一（`uniform_list` 不适用）。
- 容器查询断点：216、400、560、600、768，以及 `useTooNarrow` 的离屏测量。
- 视口断点 `sm` = 640。
- 自建 toast 栈：可更新、可带 action、loading 状态，并且 loading toast 会阻止主窗口释放。
- 头像哈希的 int32 行为。
- 可访问性：大量 aria 角色，GPUI 的 a11y 支持有限。
- 更新链路整体替换：plugin-updater 的签名校验和 manifest 的 history 解析。
- 原生 Obj-C 部分（刘海面板、菜单栏）可以直接保留，风险低。
