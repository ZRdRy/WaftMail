# 02 · 设计令牌与视觉参数（GPUI 像素级迁移基准）

本文把 Waft（WaftMail）当前 React + Tailwind CSS v4 + Tauri WebView 界面的全部视觉参数整理成可直接落到 Rust + GPUI 的令牌表。目标是 GPUI 版本与现版本逐像素一致，所以这里只记录源码里写死或可推导的值，不做设计上的改动。

- 基线：分支 `codex/gpui-native-rewrite`，提交 `1bdc883`，版本 0.4.7。
- 读过的来源：`src/styles/index.css`（唯一的样式表）、`src/components/**`（className 与内联 style）、`src/main.tsx`、`src/App.tsx`、`src/store/useWaftmailStore.ts`、`src/lib/{motion,avatarPalette,domainIcon,windowsAppearance,threadDrag,launchIntro/*,darkFormatter,emailSanitizer}.ts`、`src/lib/windowsPalette.json`、`src/assets/providers/*`、`index.html`、`src-tauri/tauri.conf.json`、`src-tauri/src/{lib,main_window,compose_window,windows_appearance,tray}.rs`、`src-tauri/src/sign_in_notch/notch.m`、`src-tauri/src/menu_bar/item.m`、`src-tauri/icons/*`。
- 仓库里没有安装 `node_modules`。Tailwind v4（lockfile 中为 4.3.5）、Radix、cmdk、sonner、motion 14.14.0、react-aria 的库默认值来自上游资料，文中一律标注「（库默认，待核实）」。
- 文中 `L123` 指对应文件的行号。颜色、尺寸都是 CSS 逻辑像素（= GPUI `px()`）。

---

## 0. 读懂本文数值的前提（解析规则）

这些规则决定了「源码写的」和「屏幕上看到的」之间的差别，迁移时必须按「看到的」实现。

### 0.1 Tailwind v4 单位换算

| 类别 | 规则 |
|---|---|
| 间距 | 1 单位 = 4px：`p-2.5`=10px，`gap-1.5`=6px，`h-7`=28px，`h-8`=32px，`gap-px`=1px |
| 字号 | `text-xs` 12px / 行高 16px（无单位比值 1.3333）；`text-sm` 14/20（1.4286）；`text-base` 16/24；`text-[13px]` **只设字号，不设行高** |
| 字重 | `font-normal` 400，`font-medium` 500，`font-semibold` 600，`font-bold` 700 |
| 行高 | `leading-tight` 1.25，`leading-snug` 1.375，`leading-relaxed` 1.625，`leading-none` 1，`leading-4` 16px，`leading-5` 20px |
| 字距 | `tracking-wide` 0.025em，`tracking-wider` 0.05em，`tracking-widest` 0.1em |
| 圆角 | `rounded`=4px，`rounded-md` 6，`rounded-lg` 8，`rounded-xl` 12，`rounded-2xl` 16，`rounded-full` 9999 |
| 阴影 | `shadow`（=`shadow-sm`）`0 1px 3px 0 rgb(0 0 0/.1), 0 1px 2px -1px rgb(0 0 0/.1)`；`shadow-lg` `0 10px 15px -3px rgb(0 0 0/.1), 0 4px 6px -4px rgb(0 0 0/.1)`；`shadow-xl` `0 20px 25px -5px rgb(0 0 0/.1), 0 8px 10px -6px rgb(0 0 0/.1)` |
| 模糊 | `backdrop-blur-xs` = `blur(4px)` |
| 过渡 | `transition-colors/-opacity/-all/-transform` 默认 150ms `cubic-bezier(0.4,0,0.2,1)`；`duration-120` 等任意整数 = 该毫秒数 |
| 变换 | v4 的 `translate-x-*`、`scale-*`、`rotate-*` 写的是独立 CSS 属性 `translate`/`scale`/`rotate`，不是 `transform` |

### 0.2 行高继承

- 页面没有设置根字号，`body` 为 16px；Tailwind preflight 给 `html` 设 `line-height: 1.5`。
- `text-[Npx]` 没有配 `leading-*` 时，继承最近祖先的**无单位比值**，通常是 1.5，即行高 = 1.5 × N。
- 如果祖先用了 `text-xs`（比值 1.3333）或 `text-sm`（1.4286），子元素的 `text-[11px]` 会继承这个比值，例如 SecurityCard 里 11px 的说明文字行高是 14.67px。
- 常用结果：10→15，10.5→15.75，11→16.5，11.5→17.25，12→18，12.5→18.75，13→19.5，13.5→20.25，14→21，15→22.5，20→30。

### 0.3 层叠：index.css 未分层，优先级高于所有工具类

`index.css` 先 `@import "tailwindcss"`，自定义类都写在任何 `@layer` 之外。Tailwind v4 的工具类在 `@layer utilities` 里，而未分层的规则不论选择器权重都胜过分层规则。由此产生几个「源码写了但看不到」的效果，必须照最终效果实现：

1. `.waftmail-liquid-pill` 的 `background` 压过元素上的 `hover:bg-[var(--waftmail-liquid-hover)]` 和 PressButton ghost 的 `hover:bg-[var(--waftmail-wash)]`。**胶囊按钮悬停时背景不变**，只有文字从 ink-2 变 ink，再加按压缩放。
2. `.waftmail-liquid-seg` 设了 `height:31px; min-width:34px; padding:0 9px`，压过 `w-[32px] p-0 h-7`。分段按钮实际 **34×31**；它的 `:hover` 文字色 ink 也压过 `hover:text-[var(--waftmail-red)]`，所以阅读器工具栏的「删除」悬停**不变红**；AI 分段的 `text-[accent-text]` 同样不可见。
3. `.press-scale` 的 `transition` 压过同元素上任何 `transition-*`/`duration-*`。
4. Windows 上 `:root[data-window-platform="windows"] :is(body, #root, [data-tauri-drag-region])` 的权重为 (1,2,0)，压过 `.waftmail-glass`，所以 Windows 上所有拖拽区工具栏都是不透明的窗口底色，滚动后也没有毛玻璃。

### 0.4 其他规则

- 透明度修饰 `X/N`（如 `text-[var(--waftmail-ink)]/85`、`bg-black/40`）编译为 `color-mix(in oklab, X N%, transparent)`，效果等于把 X 的 alpha 乘以 N%。
- `cn()` 即 `twMerge(clsx())`：同组冲突时后写的类生效，例如调用方的 `rounded-full` 覆盖 PressButton 的 `rounded-lg`。
- v4 的 `hover:` 包在 `@media (hover: hover)` 里，触控设备上不出现悬停样式。
- 全局 `box-sizing: border-box`，固定高度包含边框。
- 全局 `user-select: none`，只有 `.waftmail-selectable`、`select-text` 和 ProseMirror 可选中文字；所有交互元素都用 `cursor-default`（箭头），唯一例外是设置开关 `cursor-pointer`。

---

## 1. 颜色令牌（CSS 自定义属性）

`:root` 定义 47 个令牌，`:root.dark` 把 47 个全部重定义，所以**每个主题 47 个令牌**。深色由 `useWaftmailStore.ts` 的 `applyThemeClass()` 给 `<html>` 切换 `dark` 类，`theme` 取 `system | light | dark`，`system` 跟随 `prefers-color-scheme` 并实时监听变化。`:root` 声明了 `color-scheme: light dark`。

GPUI 实现建议：每个令牌对应 `ThemeColors` 结构体的一个字段，用 `gpui::Rgba { r, g, b, a }` 的浮点值存，不要转成 8 位十六进制，否则 0.042、0.068 这类 alpha 会被量化。平台覆盖（§1.3）在加载主题时叠加。

### 1.1 平面（背景层）

界面分三层：半透明侧栏 → 列表画布 → 阅读纸面。

| 令牌 | Light | Dark | 使用位置 |
|---|---|---|---|
| `--waftmail-sidebar` | `rgba(241, 243, 246, 0.72)` | `rgba(20, 21, 26, 0.62)` | Sidebar 根 `motion.aside` 背景，叠在 macOS 窗口级 vibrancy 之上 |
| `--waftmail-list-bg` | `#f6f7f9` | `#121316` | MessageList、MailTodos 根；撰写窗口标题栏、AI 抽屉、底部工具栏；附件卡片底、原文 `<pre>`；SecurityCard 健康表、追踪行、页脚 |
| `--waftmail-bg` | `#f6f7f9` | `#121316` | 组件未使用；仅在 CSS 里作为 Linux 根背景和 Windows 覆盖 |
| `--waftmail-paper` | `#ffffff` | `#17181c` | ThreadReader 根和未滚动的工具栏、FlowView 根、撰写正文区、AiDraftWriting 遮罩、AI 输入框/流式框/预览卡底、SecurityCard 发现列表、AiQuickSetup 输入框、启动错误页 |
| `--waftmail-surface` | `#ffffff` | `#1b1d22` | 行悬停操作胶囊、多封会话卡片、撰写引用预览、AI 快捷词、各类输入框、SlidingTabs 滑块、DesktopUpdateCard、待办聚焦行、链接目标提示 |
| `--waftmail-surface-elevated` | `#ffffff` | `#202229` | 所有 popover、右键菜单、tooltip、ModalDialog 面板、撰写窗口外壳、AiDraftBar、引导卡片、拖拽幽灵、MailTextActions、原生 `<dialog>`；也是 `.waftmail-reader-menu` 的菜单底 |
| `--waftmail-modal-bg` | `#f8f9fb` | `#181a1f` | AddAccountModal、更新说明对话框 |
| `--waftmail-card-raised` | `#ffffff` | `rgba(255, 255, 255, 0.048)` | AddAccountModal 服务商卡片和网格 |
| `--waftmail-card-raised-hover` | `#fcfcfd` | `rgba(255, 255, 255, 0.088)` | 同上，悬停 |
| `--waftmail-card-raised-shadow` | `0 1px 2px rgba(15, 18, 28, 0.045), 0 0 0 0.5px rgba(15, 18, 28, 0.075)` | `inset 0 1px 0 rgba(255, 255, 255, 0.075), 0 1px 2px rgba(0, 0, 0, 0.24)` | 同上 |
| `--waftmail-glass` | `rgba(255, 255, 255, 0.84)` | `rgba(24, 26, 32, 0.80)` | 通过 `.waftmail-glass` 使用：阅读器工具栏（滚动后）、命令面板面板、Flow 底部操作条 |

### 1.2 线条、选中卡片、文字、语义色

| 令牌 | Light | Dark | 使用位置 |
|---|---|---|---|
| `--waftmail-border` | `rgba(15, 18, 28, 0.068)` | `rgba(255, 255, 255, 0.065)` | 侧栏和列表右边框、侧栏页脚上边框、SettingsCard 0.5px 分隔线、阅读器滚动后工具栏底边、输入框、卡片（约 90 处） |
| `--waftmail-border-subtle` | `rgba(15, 18, 28, 0.04)` | `rgba(255, 255, 255, 0.038)` | 列表筛选条底边、行间分隔线、右键菜单分隔线、撰写窗口分隔线、面板页脚、设置内部分隔（约 53 处） |
| `--waftmail-border-strong` | `rgba(15, 18, 28, 0.12)` | `rgba(255, 255, 255, 0.12)` | popover/菜单/tooltip/模态框边框、`.waftmail-liquid-divider`、列宽拖拽柄、引用竖线、下拉菜单分隔线、Flow 操作条、引导卡片 |
| `--waftmail-scroll-thumb` | `rgba(15, 18, 28, 0.2)` | `rgba(255, 255, 255, 0.2)` | `.waftmail-scroll` 滚动条滑块 |
| `--waftmail-scroll-thumb-hover` | `rgba(15, 18, 28, 0.36)` | `rgba(255, 255, 255, 0.34)` | 滑块悬停/拖动；邮件横向滚动 range 的滑块 |
| `--waftmail-row-active-bg` | `#ffffff` | `#22242c` | 邮件列表选中行、验证码卡片 |
| `--waftmail-row-active-shadow` | `0 1px 2px rgba(15, 18, 28, 0.05), 0 0 0 0.5px rgba(15, 18, 28, 0.075)` | `inset 0 1px 0 rgba(255, 255, 255, 0.065), 0 1px 2px rgba(0, 0, 0, 0.32)` | 同上 |
| `--waftmail-ink` | `#18181c` | `#eceef2` | 主文字（约 177 处）；根元素 `color` |
| `--waftmail-ink-2` | `#585963` | `#9a9da8` | 次级文字、未选中导航、ghost 按钮（约 142 处） |
| `--waftmail-ink-3` | `#8c8d96` | `#636773` | 三级文字、图标、时间、计数、占位符（约 210 处） |
| `--waftmail-wash` | `rgba(15, 18, 28, 0.042)` | `rgba(255, 255, 255, 0.05)` | 通用悬停底、chip、骨架屏、信息框（约 120 处） |
| `--waftmail-wash-strong` | `rgba(15, 18, 28, 0.072)` | `rgba(255, 255, 255, 0.088)` | 激活胶囊（侧栏文件夹、「全部」chip）、按下态、骨架、range 轨道、AI 骨架 |
| `--waftmail-accent` | `#2563eb` | `#3b82f6` | 未读点、多选头像、focus 轮廓、primary 按钮、进度条、下拉菜单高亮、激活分段图标 |
| `--waftmail-accent-text` | `#1d4ed8` | `#7cb3ff` | 链接与强调文字 |
| `--waftmail-accent-soft` | `rgba(37, 99, 235, 0.095)` | `rgba(59, 130, 246, 0.14)` | 多选行、开启的 chip、批量条、拖放高亮、图标底板、命令面板邮件结果选中、`<mark>` |
| `--waftmail-amber` | `#d97706` | `#f59e0b` | 星标、稍后、警告 |
| `--waftmail-green` | `#16a34a` | `#34d399` | 成功、安全 |
| `--waftmail-red` | `#dc2626` | `#f87171` | 删除、错误、高危 |

### 1.3 阴影与 Liquid 玻璃控件

| 令牌 | Light | Dark | 使用位置 |
|---|---|---|---|
| `--waftmail-shadow-sm` | `0 1px 2px rgba(15, 18, 28, 0.04), 0 0 0 0.5px rgba(15, 18, 28, 0.055)` | `0 1px 2px rgba(0, 0, 0, 0.22), inset 0 0 0 0.5px rgba(255, 255, 255, 0.06)` | PressButton primary、行悬停操作胶囊、SlidingTabs 滑块、撰写 AI 预览卡 |
| `--waftmail-shadow-md` | `0 8px 24px rgba(15, 18, 28, 0.08), 0 0 0 0.5px rgba(15, 18, 28, 0.06)` | `0 10px 28px rgba(0, 0, 0, 0.40), inset 0 0 0 0.5px rgba(255, 255, 255, 0.08)` | tooltip、AiDraftBar、拖拽幽灵 |
| `--waftmail-shadow-lg` | `0 20px 48px rgba(15, 18, 28, 0.14), 0 0 0 0.5px rgba(15, 18, 28, 0.08)` | `0 24px 60px rgba(0, 0, 0, 0.54), inset 0 0 0 0.5px rgba(255, 255, 255, 0.08)` | **未使用** |
| `--waftmail-modal-shadow` | `0 0 0 0.5px rgba(15, 18, 28, 0.08), 0 24px 64px rgba(15, 18, 28, 0.18), 0 4px 16px rgba(15, 18, 28, 0.06)` | `0 0 0 0.5px rgba(255, 255, 255, 0.09), 0 24px 64px rgba(0, 0, 0, 0.62), 0 4px 16px rgba(0, 0, 0, 0.28)` | 所有 popover、右键菜单、模态框、命令面板、Flow 操作条、引导卡片（21 处） |
| `--waftmail-liquid-bg` | `rgba(255, 255, 255, 0.76)` | `rgba(44, 46, 54, 0.64)` | `.waftmail-liquid-pill` 底 |
| `--waftmail-liquid-border` | `rgba(15, 18, 28, 0.085)` | `rgba(255, 255, 255, 0.13)` | 胶囊 0.5px 边框 |
| `--waftmail-liquid-shadow` | `inset 0 1px 0 rgba(255, 255, 255, 0.9), 0 1px 3px rgba(15, 18, 28, 0.06), 0 4px 12px rgba(15, 18, 28, 0.04)` | `inset 0 1px 0 rgba(255, 255, 255, 0.14), 0 2px 8px rgba(0, 0, 0, 0.34), 0 1px 2px rgba(0, 0, 0, 0.24)` | 胶囊阴影（含顶部内高光） |
| `--waftmail-liquid-hover` | `rgba(15, 18, 28, 0.06)` | `rgba(255, 255, 255, 0.11)` | `.waftmail-liquid-seg:hover` 底。写在胶囊上的 `hover:bg-` 无效，见 §0.3 |
| `--waftmail-keycap-bg` | `#e9ecf2` | `#393d49` | KeyCap |

### 1.4 设置面板与菜单

| 令牌 | Light | Dark | 使用位置 |
|---|---|---|---|
| `--waftmail-settings-sidebar` | `rgba(244, 245, 248, 0.88)` | `rgba(28, 29, 34, 0.88)` | 设置左栏（在不透明面板内，实际看到的是它与 settings-bg 的叠加色） |
| `--waftmail-settings-bg` | `#f5f5f7` | `#16171b` | 设置面板底、表单列、设置内输入框底、选中服务卡片 |
| `--waftmail-settings-card` | `#ffffff` | `#202127` | SettingsCard、AI 语气单选的内圈 |
| `--waftmail-settings-card-shadow` | `0 1px 2px rgba(15, 18, 28, 0.035), 0 0 0 0.5px rgba(15, 18, 28, 0.06)` | `inset 0 1px 0 rgba(255, 255, 255, 0.055), 0 1px 3px rgba(0, 0, 0, 0.28)` | SettingsCard |
| `--waftmail-settings-nav-active` | `rgba(15, 18, 28, 0.075)` | `rgba(255, 255, 255, 0.105)` | 设置导航激活胶囊 |
| `--waftmail-settings-control` | `rgba(15, 18, 28, 0.055)` | `rgba(255, 255, 255, 0.085)` | select 底、关闭按钮悬停、kbd 底、提示条、服务卡片未选中、NavRow 按下 |
| `--waftmail-settings-control-hover` | `rgba(15, 18, 28, 0.09)` | `rgba(255, 255, 255, 0.13)` | select 悬停、**开关关闭态轨道** |
| `--waftmail-menu-bg` | `rgba(255, 255, 255, 0.88)` | `rgba(34, 36, 43, 0.88)` | `.waftmail-dropdown-menu`（分类菜单、链接右键菜单、添加账号域名菜单） |
| `--waftmail-menu-shadow` | `0 0 0 0.5px rgba(15, 18, 28, 0.085), 0 16px 38px rgba(15, 18, 28, 0.14), 0 4px 12px rgba(15, 18, 28, 0.06)` | `0 0 0 0.5px rgba(255, 255, 255, 0.11), 0 20px 44px rgba(0, 0, 0, 0.56), 0 4px 12px rgba(0, 0, 0, 0.28)` | `.waftmail-dropdown-menu`、MailTextActions |

### 1.5 平台覆盖

`main.tsx` 在启动时调用 `applyWindowsAppearance()`（`navigator.platform` 以 `Win` 开头）或给 Linux 设置 `data-window-platform="linux"`。macOS 没有 CSS 覆盖，差异全在原生窗口（§4.1）。

**Windows**（`:root[data-window-platform="windows"]`，index.css L185–213）

- JS 内联注入两个令牌，值来自 `src/lib/windowsPalette.json`（Rust 端 `windows_appearance.rs` 也读同一个文件）：
  - `--waftmail-windows-light` = `rgb(248 249 251)`
  - `--waftmail-windows-dark` = `rgb(23 24 28)`
- 新增 `--waftmail-window-surface`：浅色 = `var(--waftmail-windows-light)`，深色 = `var(--waftmail-windows-dark)`。

| 令牌 | Windows Light | Windows Dark |
|---|---|---|
| `color-scheme` | `light` | `dark` |
| `--waftmail-sidebar` | `var(--waftmail-window-surface)` = `rgb(248,249,251)` | 继承规则 → `rgb(23,24,28)` |
| `--waftmail-list-bg` | 同上 | 同上 |
| `--waftmail-bg` | 同上 | 同上 |
| `--waftmail-paper` | 同上 | 同上 |
| `--waftmail-row-active-bg` | `#eaf0fc` | `#22242c` |

- 后果：Windows 上侧栏、列表、阅读区**是同一种不透明底色**，三层只靠 1px 边框区分；`--waftmail-surface` 等其他令牌不变。
- `html`、`body`、`#root`、所有 `[data-tauri-drag-region]` 的 `background-color` 都是 `var(--waftmail-window-surface)`；拖拽区只过渡 `border-color`；拖拽区上的 `.waftmail-glass` 去掉 `backdrop-filter`。

**Linux**（`:root[data-window-platform="linux"]`，L216–229）

| 令牌 | Linux Light | Linux Dark |
|---|---|---|
| `color-scheme` | `light` | `dark` |
| `--waftmail-sidebar` | `#eff1f5`（不透明） | `#1d1f24`（不透明） |
| `html, body, #root` 背景 | `var(--waftmail-bg)` | `var(--waftmail-bg)` |

**侧栏头部网格**（L165–183）

| 情形 | `grid-template` | 其他 |
|---|---|---|
| macOS 展开 | `". toggle" 52px "account account" auto / minmax(0, 1fr) auto` | 第一行让给红绿灯 |
| macOS 折叠 | `"." 52px "toggle" 32px "." 8px "account" auto / minmax(0, 1fr)` | |
| Windows/Linux 展开 | `"account toggle" 52px / minmax(0, 1fr) auto` | `column-gap: 4px; padding-bottom: 0; reading-flow: grid-rows` |
| Windows/Linux 折叠 | `"toggle" 52px "account" auto / minmax(0, 1fr)` | `padding-bottom: 8px` |

### 1.6 局部令牌覆盖

| 选择器 | 覆盖 | 效果 |
|---|---|---|
| `.waftmail-reader-menu` | `--waftmail-menu-bg: var(--waftmail-surface-elevated)` | 阅读器「更多」菜单和「移到」子菜单变为不透明（模糊仍在但看不出） |
| `.dark .waftmail-flow-actions` | `--waftmail-ink-2: var(--waftmail-ink)` | 深色模式 Flow 操作条里的 ghost 按钮文字和图标用全亮 ink |
| `.waftmail-intro-enter` | `--intro-button-text`（JS 内联，默认 `#0a4fe6`） | 欢迎页按钮文字色，日 `#0a4fe6` / 夜 `#143c9c` |

### 1.7 未令牌化的硬编码颜色（两种主题相同）

| 值 | 位置 | 说明 |
|---|---|---|
| `#007AFF` | 设置开关开启轨道、AI 子页返回链接、AiReplySettings「添加」行与默认语气单选、AiTodoSettings「去设置」 | 不随主题变化，也不同于 `--waftmail-accent` |
| `#ffffff` / `text-white` | 多选头像勾、primary 按钮字、开关滑块、下拉菜单高亮字、邮件「纸面模式」iframe 底 | |
| `text-white/80` | TriageChips 菜单高亮行的计数 | |
| `rgba(229,72,77,0.1)` | PressButton danger 悬停、Flow 删除悬停、添加账号测试失败底 | |
| `rgba(229,72,77,0.12)` | 列表行悬停操作里删除按钮的悬停底 | |
| `rgba(220,38,38,0.1)` | AiFailureNotice、AiQuickSetup 错误、Decision 失败、设置测试失败、列表右键菜单删除项高亮 | |
| `rgba(220,38,38,0.06)` / `0.12` / `0.22` | SecurityCard 高危条底 / 分数徽章 / 高危条边 | |
| `rgba(217,119,6,0.06)` / `0.12` / `0.14` / `0.22` | SecurityCard 警示条底 / 徽章 / 设置「需重新授权」徽章 / 警示条边 | |
| `rgba(245,158,11,0.14)` | 阅读器「投递结果待确认」徽章 | |
| `rgba(22,163,74,0.1)` / `0.12` | 测试成功条 / Flow「已清空」徽章、安全分数徽章 | |
| `rgba(255,255,255,0.06)` | 侧栏激活胶囊的 `inset 0 1px 0` 高光 | |
| `rgba(0,0,0,0.06)` / `0.08` | 头像 0.5px 内描边（列表、Flow / 阅读器） | |
| `rgba(0,0,0,0.28)` | 开关滑块阴影 `0 1px 3px`、纸面 iframe 阴影 `0 1px 3px` | |
| `#0088FF #16A34A #F59E0B #8E4EC6 #E5484D #0D9488` | Sidebar `LABEL_COLORS`（标签颜色色板） | `#0088FF` 也是新账号默认色 |
| `#64748B` | DomainIcon 无图标时的回退底色 | |
| `rgba(0,0,0,0.56)` / `rgba(10,18,44,0.44)` | 首次引导遮罩（深 / 浅） | |
| `bg-black/25` `/30` `/32` `/35` `/40`、`bg-black/5` | 各遮罩（§3.6）、附件预览图底 | |
| 头像 7 色 | §7.5 | |
| iframe 内文字/链接/选区色 | §8.4 | |
| 托盘未读点 `rgb(255,59,48)` | `tray.rs` | |

---

## 2. 字体排印

### 2.1 字体栈

| 场景 | `font-family`（逐字照录） | 位置 |
|---|---|---|
| 默认（zh-CN、en、fr、es 等） | `-apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Segoe UI", sans-serif` | index.css L156 |
| `html:lang(zh-Hant)` | `-apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang TC", "Microsoft JhengHei", "Noto Sans CJK TC", "Segoe UI", sans-serif` | L236 |
| `html:lang(ja)` | `-apple-system, BlinkMacSystemFont, "SF Pro Text", "Hiragino Sans", "Yu Gothic UI", "Noto Sans CJK JP", "Segoe UI", sans-serif` | L241 |
| `font-mono`（Tailwind） | `ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, "Liberation Mono", "Courier New", monospace` | 验证码、快捷键提示、原文、kbd |
| 引用预览里的 `pre, code` | `ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace`，12px | L496 |
| `font-sans`（Tailwind，仅 KeyCap 和引导页按键） | `ui-sans-serif, system-ui, sans-serif, "Apple Color Emoji", "Segoe UI Emoji", "Segoe UI Symbol", "Noto Color Emoji"` | |
| 邮件 iframe | `-apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", sans-serif`；`pre, code` 用 `ui-monospace, SFMono-Regular, Menlo, monospace` | SandboxedEmailFrame |
| 欢迎动画字标 | `600 {46u}px ui-rounded, "SF Pro Rounded", "Segoe UI Variable Display", "Segoe UI", system-ui, -apple-system, sans-serif` | launchIntro/scene.ts |
| 欢迎动画标语 | `500 {15.5u}px -apple-system, BlinkMacSystemFont, "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Segoe UI", sans-serif` | 同上 |

**各平台实际命中的字体**（CSS 回退按字符逐个匹配，以下是对应结论，需要截图核实）：

| 平台 | 拉丁文 | 中文 | 备注 |
|---|---|---|---|
| macOS | SF Pro（`-apple-system`，WebKit 按字号自动切换 Text/Display 光学尺寸） | PingFang SC | GPUI 用 `.SystemUIFont` 并配 `font_fallbacks` |
| Windows | **Microsoft YaHei 的拉丁字形**（前面几个字体都不存在，YaHei 自带拉丁字形，所以拉丁文也由它渲染，轮不到 Segoe UI） | Microsoft YaHei | KeyCap（`font-sans`）走 `system-ui`，即 Segoe UI。ja 界面的拉丁文由 Yu Gothic UI 渲染 |
| Linux | fontconfig 的 `sans-serif` 默认字体（随发行版而异） | 安装包 `Recommends: fonts-noto-cjk`，通常是 Noto Sans CJK | GPUI(cosmic-text) 需自行查询 fontconfig 的通用族 |

### 2.2 全局文本属性（`html, body, #root`，L146–162）

- `color: var(--waftmail-ink)`，字号 16px（未设置），行高 1.5（preflight）。
- `font-feature-settings: "cv02", "cv03", "cv04", "cv11"`。这些是 Inter 风格的字符变体标签，对 SF Pro / YaHei 是否生效要截图对比；GPUI 可用 `FontFeatures` 原样传入。
- `text-autospace: normal`：较新的 WebKit/Chromium 会在中文与拉丁字母、数字之间自动加约 1/8em 的间距。GPUI 没有这个功能（见 §9）。
- `-webkit-font-smoothing: antialiased`：macOS 上用灰度抗锯齿，并关闭字形加粗（font smoothing / dilation）。邮件 iframe 内是 `auto`，所以正文字形会比 UI 略粗。
- `user-select: none`。

### 2.3 字号使用频次

| 字号 | 次数 | 默认行高 | 主要角色 |
|---|---|---|---|
| `text-[10px]` | 7 | 15 | tooltip 里的 kbd、ReplyBadge、计数徽章、账号分组 chip |
| `text-[10.5px]` | 36 | 15.75 | 分组标题（大写）、账号邮箱、快捷键提示、KeyCap、计数 |
| `text-[11px]` | 108 | 16.5 | 时间、chip、tooltip、提示、设置说明、状态条 |
| `text-[11.5px]` | 93 | 17.25 | 摘要、次要按钮、标签、提示 |
| `text-[12px]` / `text-xs`(12/16) | 75 / 31 | 18 / 16 | 批量条、菜单、说明、输入框 |
| `text-[12.5px]` | 45 | 18.75 | 侧栏导航、主题行、右键菜单、撰写字段、设置输入框 |
| `text-[13px]` | 49 | 19.5 | 发件人、设置行标题、命令面板行、阅读器菜单、引导正文 |
| `text-[13.5px]` | 7 | 20.25 | 卡片发件人、验证码、空状态标题 |
| `text-[14px]` / `text-sm`(14/20) | 15 / 12 | 21 / 20 | 编辑器正文、对话框标题、命令面板输入框 |
| `text-[15px]` | 3 | 22.5 | 列表标题、待办标题、引导标题 |
| `text-base` / `text-[16px]` | 2 / 1 | 24 | 重命名、确认对话框标题、启动错误标题 |
| `text-[17px]` | 1 | 25.5 | AI 子页 h4 |
| `text-[19px]` | 1 | （1.35）25.65 | 多封会话主题 |
| `text-[20px]` | 2 | 30 / （1.35）27 | Flow 主题、Flow 完成标题 |
| 邮件正文 | — | 1.7 | `Math.round(14.5 × textZoom × 10) / 10` px，`textZoom` ∈ {0.9, 1, 1.1, 1.25} 或自定义 |

字重：`font-medium` 128 次，`font-semibold` 51 次，`font-bold` 3 次（只用于验证码），`font-normal` 7 次。

### 2.4 文字样式目录（按角色）

格式：字号/行高 · 字重 · 字距 · 颜色。未写行高的按 §0.2 推算。

| 角色 | 样式 | 组件 |
|---|---|---|
| 窗格标题 | 15px · 600 · `-0.02em` · ink | MessageList h1、MailTodos h1 |
| 窗格计数 | 11px · 400 · ink-3 · tabular-nums（AnimatedNumber） | 列表标题旁、侧栏计数 |
| 日期分组标题 | 10.5px · 600 · `tracking-wide` 0.025em · ink-3，行高 26px | MessageList section |
| 列表发件人 | 13px · 未读 600 ink / 已读 500 `ink/85` | ThreadRow |
| 列表主题 | 12.5px · 未读 500 ink / 已读 400 ink-2 | ThreadRow（卡片模式） |
| 列表摘要 | 11.5px/`leading-snug`(15.81) · ink-3 | ThreadRow |
| 紧凑模式单行 | 11.5px · ink-3；主题 500 ink-2，后接 ` — ` + 摘要 | ThreadRow（紧凑） |
| 列表时间 | 11px · ink-3 · tabular-nums | ThreadRow |
| 会话条数 | 10.5px · 500 · ink-3 · tabular-nums | ThreadRow |
| 筛选 chip | 11px · 500 | MessageList、TriageChips |
| 侧栏导航 | 12.5px · 未选 400 ink-2 / 选中 500 ink | Sidebar |
| 侧栏分组标题 | 10.5px · 600 · `uppercase` · `tracking-wider` 0.05em · ink-3 | Sidebar「文件夹 / 标签」、MovePicker、命令面板组标题 |
| 当前账号名 | 13px/`leading-tight`(16.25) · 600 · ink | Sidebar 头部 |
| 当前账号邮箱 | 10.5px/`leading-tight` · ink-3 · tabular-nums | Sidebar 头部 |
| 多封会话主题 | 19px/1.35 · 600 · `-0.022em` · ink · 可选中 | ThreadReader |
| 单封邮件主题 | 14px/1.4 · 500 · `-0.012em` · ink | ThreadReader（平铺） |
| Flow 主题 | 20px/1.35 · 600 · `-0.022em` | FlowView |
| 阅读器发件人 | 平铺 14px / 卡片 13.5px · 600 · ink，`max-w-[60%]` 截断 | ThreadReader |
| 阅读器地址/日期 | 11.5px ink-3 / 12px ink-3 tabular | ThreadReader |
| 菜单项 | 右键菜单 12.5px；下拉菜单 13px；子菜单 12.5px | MessageList、ThreadReader |
| 快捷键提示 | 10.5px · `font-mono` · ink-3（菜单）；10px mono ink-2（tooltip kbd）；11px mono ink-2（设置快捷键表） | |
| KeyCap | 10.5px/`leading-none` · 600 · `font-sans` | KeyCap |
| tooltip | 11px · 500 · ink | PressButton |
| 验证码 | `font-mono` 13.5px/`leading-tight` · 700 · `tracking-widest` 0.1em（列表卡片）；14px · 700 · 0.1em（阅读器、Flow） | |
| 编辑器正文 | 14px/1.65 · ink | `.tiptap.ProseMirror`、AiDraftWriting |
| 撰写标题栏 | 13px · 600 | ComposeWindow |
| 撰写字段 | 12.5px；主题输入 13px · 500 | ComposeWindow |
| 命令面板输入 | 14px；行 13px；提示 11px | CommandPalette |
| 设置标题 | 14px · 600 · `-0.01em` | SettingsModal 头部 |
| 设置导航 | 13px/`leading-tight` | SettingsModal |
| 设置行标题 / 说明 | 13px/`leading-snug`(17.875) ink / 11px/`leading-snug`(15.125) ink-3 | SettingsRows |
| 设置 select / 输入框 | 12.5px | SettingsRows、SettingsModal |
| 对话框标题 | 14px · 600（大多数）；16px · 600（`text-base`：重命名、发送确认） | |
| AI 子页标题 | 17px · 600 · `-0.015em` | SettingsModal |
| 引导卡片 | 标题 15px/`leading-snug` · 600；正文 13px/1.7 ink-2 | FirstRunTour |
| 更新说明条目 | 13px/1.65 | DesktopUpdateCard |
| 空状态标题 | 13px · 500 · ink-2（列表）；13.5px · 500 · ink-2（阅读器） | |
| 欢迎页按钮 | `max(13, 15 × unit)` px · 600 · `letter-spacing: 0.1em`（en/fr/es 为 0.02em）· `line-height: 1` | `.waftmail-intro-enter` |

### 2.5 其他文本处理

- `tabular-nums`：所有计数、时间、进度、版本号、计数徽章。
- `truncate`（单行省略号）用得非常多：发件人、主题、摘要、账号、菜单项、tag、文件名。附件文件名还额外做中段省略：`middleEllipsizeFilename(name, 28)`，算法见 ThreadReader L107 一带（保留扩展名，前 65% / 后 35%）。
- 没有用到 `line-clamp`。
- 换行：`break-words`、`break-all`（原文、链接提示、地址）、`[overflow-wrap:anywhere]`（收件人）、`whitespace-pre-wrap` / `pre-line`。
- `dir="auto"`（AI 结果）、`dir="ltr"`（链接提示、确认对话框的地址）。

---

## 3. 间距、圆角、边框、阴影、模糊、透明度、层级

### 3.1 间距

基础单位 4px，常用值为 2、4、6、8、10、12、14、16、20、24、28、32。非整数格的：`py-[1.5px]`（列表行外边距）、`pt-[9px]`（未读点）、`py-[3px]`（待办编辑框）、`pl-[10px]`（侧栏行）、`pl-[56px]`（会话卡片正文左缩进 = 16 + 28 + 12）。

### 3.2 圆角

| 值 | 写法 | 用途 |
|---|---|---|
| 1px | — | AI 插入符 |
| 4px | `rounded` | kbd、行悬停小按钮、标签 chip、分组 chip、`<mark>` |
| 5px | `rounded-[5px]` | KeyCap、引导页按键 |
| 6px | `rounded-md`、`rounded-[6px]` | tooltip、验证码图标底、阅读器卡片内按钮、文本操作、设置 kbd、iframe 内 `img` |
| 7px | `rounded-[7px]` | 侧栏系统文件夹行、设置 select、AI 子页返回、AiQuickSetup 字段 |
| 8px | `rounded-lg`、`rounded-[8px]` | PressButton、侧栏标签行、账号按钮、输入框、信息条、菜单项（右键） |
| 9px | `rounded-[9px]` | 批量条、下拉菜单项、设置导航项、账号图标底 |
| 10px | `rounded-[10px]` | 列表行卡片、验证码卡片、MovePicker 行、设置提示框、服务卡片 |
| 12px | `rounded-xl`、`rounded-[12px]` | popover、右键菜单、附件卡片、会话卡片、命令面板行、引导镂空 |
| 13px | `rounded-[13px]` | 阅读器「移到」子菜单 |
| 14px | `rounded-[14px]` | 下拉菜单、SettingsCard |
| 16px | `rounded-2xl` | 模态框、命令面板、AI 回复 popover、引导卡片、空状态图标底 |
| 18px | `rounded-[18px]` | 设置面板 |
| 9999px | `rounded-full` | 胶囊、chip、头像、未读点、开关、进度条 |

### 3.3 边框

| 宽度 | 用途 |
|---|---|
| 0.5px | `.waftmail-liquid-pill` 边框；`.waftmail-liquid-divider`（宽 0.5 × 高 15，`opacity: .65`）；列表行分隔线 `h-[0.5px]`（`left-12 right-3`，即左缩进 48、右缩进 12）；SettingsCard 分隔线 `mx-4 h-[0.5px]`；阅读器菜单分隔线 `h-[0.5px]`；所有阴影令牌里的 `0 0 0 0.5px` 描边 |
| 1px | 默认 `border`，窗格分隔、卡片、输入框、模态框 |
| 1.5px | Flow 进度条轨道高度；Decision 服务卡片选中 `inset 0 0 0 1.5px accent`；待办编辑框 `0 0 0 1.5px accent` |
| 2px | 列宽拖拽柄宽度；回复引用 `border-left: 2px`；`.waftmail-reply-quote-preview blockquote` |
| 2.5px | 编辑器和 AI 预览里的 `blockquote` `border-left: 2.5px` |
| 虚线 | 新建待办的加号圆圈 `border-dashed`（17×17） |

边框颜色只用三个令牌：`--waftmail-border`、`-subtle`、`-strong`，另有语义色半透明边（SecurityCard）和 `border-white/20`（标签色板圆点）。

### 3.4 阴影

令牌阴影见 §1.3。另外直接写在组件里的：

| 阴影 | 是否内阴影 | 位置 |
|---|---|---|
| `shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]` | 是 | 侧栏激活胶囊 |
| `shadow-[inset_0_0_0_0.5px_rgba(0,0,0,0.06)]` | 是 | 列表头像、Flow 头像 |
| `shadow-[inset_0_0_0_0.5px_rgba(0,0,0,0.08)]` | 是 | 阅读器头像 |
| `shadow-[inset_0_0_0_3px_var(--waftmail-settings-card)]` | 是 | AI 默认语气单选（呈现为蓝环 + 3px 底色间隙 + 8px 蓝点） |
| `shadow-[inset_0_0_0_1.5px_var(--waftmail-accent)]` | 是 | Decision 服务卡片选中 |
| `shadow-[0_0_0_1.5px_var(--waftmail-accent),0_0_0_4.5px_var(--waftmail-accent-soft)]` | 否（外扩环） | 待办编辑框 |
| `shadow-[0_1px_3px_rgba(0,0,0,0.28)]` | 否 | 开关滑块、纸面 iframe |
| `boxShadow: 0 0 0 200vmax {dim}` | 否 | 首次引导的遮罩（用巨大扩散模拟镂空） |
| `boxShadow: 0 0 0 5px var(--waftmail-accent-soft)` | 否 | 引导镂空的光晕（覆盖了 `ring-[1.5px]`） |
| `shadow` / `shadow-lg` / `shadow-xl` | 否 | 链接目标提示 / 启动错误卡片 / 原生 `<dialog>` |

含内阴影的令牌：深色的 `--waftmail-card-raised-shadow`、`--waftmail-row-active-shadow`、`--waftmail-shadow-sm/md/lg`、`--waftmail-settings-card-shadow`，以及两种主题的 `--waftmail-liquid-shadow`（顶部 1px 内高光）。

### 3.5 模糊与毛玻璃

| 来源 | 参数 | 背景 | 使用位置 | 平台 |
|---|---|---|---|---|
| 窗口级 vibrancy | `NSVisualEffectMaterial::Sidebar`（`window_vibrancy::apply_vibrancy`，state/radius 为 None） | 整个窗口背后；`html/body/#root` 透明 | 只有侧栏（`--waftmail-sidebar` 半透明）能透出来，其余窗格不透明 | 仅 macOS（`main_window.rs` L393） |
| `.waftmail-glass` | `blur(22px) saturate(165%)` | `--waftmail-glass` | 阅读器工具栏（`scrollTop > 16` 时）、命令面板、Flow 操作条 | Windows 拖拽区上禁用 |
| `.waftmail-liquid-pill` | `blur(20px) saturate(165%)` | `--waftmail-liquid-bg` | 侧栏折叠按钮、列表工具胶囊、阅读器工具栏胶囊 | 全平台 |
| `.waftmail-dropdown-menu` | `blur(28px) saturate(185%)` | `--waftmail-menu-bg` | 阅读器更多菜单（被 reader-menu 改为不透明）、分类菜单、链接右键菜单、域名菜单 | 全平台 |
| `backdrop-blur-xs` | `blur(4px)` | 叠在 `bg-black/N` 遮罩下 | ModalDialog 遮罩、命令面板、MovePicker、附件预览、原文预览 | 全平台 |
| 原生 `<dialog>::backdrop` | 无模糊 | `bg-black/30`、`/35` | CustomSnoozeDialog、MailConfirmation | |

### 3.6 遮罩颜色

| 值 | 位置 |
|---|---|
| `bg-black/25` | MovePicker |
| `bg-black/30` | 命令面板、重命名对话框、自定义稍后对话框（`::backdrop`） |
| `bg-black/32` | 设置 |
| `bg-black/35` | 添加账号、更新说明、发送确认（`::backdrop`） |
| `bg-black/40` | SecurityCard 详情、附件预览、原文预览 |
| `rgba(0,0,0,0.56)` / `rgba(10,18,44,0.44)` | 首次引导（深 / 浅） |

### 3.7 不透明度

| 值 | 用途 |
|---|---|
| `.45` | PressButton `disabled` |
| `.4` / `.5` / `.6` / `.75` | 其他禁用态（AiDraftBar、chip、表单、更新按钮） |
| `.55` | 阅读器菜单快捷键提示 |
| `.6` / `.7` / `.8` / `.9` | 菜单图标、子标题、延迟数字 |
| `.65` | `.waftmail-liquid-divider` |
| `0 → 1` | 行悬停操作胶囊、卡片回复按钮、编辑按钮的悬停显示 |
| `ink/85` | 已读发件人（`rgba(24,24,28,.85)` / `rgba(236,238,242,.85)`） |
| `wash/50` | 折叠会话卡片悬停底（`--waftmail-wash` 的 alpha 减半） |
| `1 - i × 0.09` | 列表骨架屏第 i 行 |

### 3.8 z-index 层级（从低到高）

| z | 元素 |
|---|---|
| `-z-10` / `z-10` | 组件内部：滑动胶囊在文字下方（侧栏、设置导航、SlidingTabs、列表行） |
| `z-20` | 列宽拖拽条、阅读器工具栏、Flow 操作条、侧栏标签展开按钮 |
| `z-[150]` | 侧栏账号 popover、收件人 popover |
| `z-[180]` | SnoozePopover |
| `z-[200]` | 侧栏标签右键菜单 |
| `z-[210]` | 侧栏重命名对话框 |
| `z-[220]` | 命令面板、设置、列表右键菜单及子菜单、AI 回复 popover、链接目标提示 |
| `z-[225]` | MovePicker、添加账号、更新说明 |
| `z-[230]` | tooltip、阅读器更多菜单、分类菜单、链接右键菜单、SecurityCard 详情、附件/原文预览 |
| `z-[235]` | MailTextActions |
| `z-[240]` | 阅读器「移到」子菜单、域名菜单 |
| `z-[250]` | 撰写窗口发件人 popover、收件人建议（react-aria 可能内联 `z-index:100000`，库默认，待核实） |
| `z-[300]` | 首次引导、拖拽幽灵 |
| `2147483646` | 欢迎动画宿主 |
| top layer | 原生 `<dialog>`（MailConfirmation、CustomSnoozeDialog），高于一切 |
| sonner Toaster | 库默认极大值（待核实） |

GPUI 里可以把这张表直接映射成渲染顺序：主界面 → `deferred()` 浮层，按上表的优先级排序。

---

## 4. 布局度量

### 4.1 窗口

**主窗口**（`src-tauri/tauri.conf.json`）

| 属性 | 值 |
|---|---|
| `label` / `title` | `main` / `Waft`（`hiddenTitle: true`） |
| 默认尺寸 | `width: 1280`，`height: 820` |
| 最小尺寸 | `minWidth: 740`，`minHeight: 560` |
| `decorations` | `true` |
| `titleBarStyle` | `Overlay`（内容延伸到标题栏下面） |
| `trafficLightPosition` | `{ "x": 16, "y": 28 }` |
| `transparent` | 配置为 `true`；`lib.rs` L204 在 Windows/Linux 强制改为 `false` |
| `macOSPrivateApi` | `true`（透明窗口需要） |
| 窗口效果 | macOS：`apply_vibrancy(NSVisualEffectMaterial::Sidebar)`（`main_window.rs` L393）。Windows：`windows_appearance::apply` 设置 webview 底色和 DWM 标题栏颜色（见下）。Linux：无 |
| 原生主题 | `apply_window_theme()` 对所有窗口 `set_theme(Light/Dark/None)` |

**Windows DWM 颜色**（`windowsPalette.json`，`DWMWA_CAPTION_COLOR / TEXT_COLOR / BORDER_COLOR`）

| | surface（标题栏底 + 窗口底） | text | frame（窗口边框） |
|---|---|---|---|
| light | `rgb(248,249,251)` | `rgb(24,24,28)` | `rgb(222,225,232)` |
| dark | `rgb(23,24,28)` | `rgb(236,238,242)` | `rgb(52,54,63)` |

Windows 和 Linux 使用原生标题栏，网页内容从标题栏下方开始。网页里的 52px 头部仍然绘制，只是没有红绿灯避让（§1.5）。

**撰写窗口**（`compose_window.rs`）

| 属性 | 值 |
|---|---|
| 尺寸 / 最小 | `720 × 640` / `520 × 420` |
| 位置 | 居中于主窗口：`x = main.x + max((main.w − 720)/2, 24) + cascade`，`y = main.y + max((main.h − 640)/2, 36) + cascade`，`cascade = (已开草稿数 % 8) × 26` |
| macOS | `TitleBarStyle::Overlay`、`hidden_title(true)`、`traffic_light_position(16, 20)` |
| 透明 / vibrancy | 不透明，无效果；外壳底色 `--waftmail-surface-elevated` |
| 显示 | 草稿加载完才 `show()`，1500ms 兜底 |

**已是原生的附属界面**（可以继续用 AppKit，不必移植到 GPUI）

- 登录验证码刘海（`sign_in_notch/notch.m`）：黑色形状从刘海处用弹簧长出（`CASpringAnimation` mass 1、stiffness 240、damping 21），最小宽 372，内容高 68，耳角 12，底角 24，阴影 `opacity .35 / radius 12 / offset (0,-3)`。字号：标题 11.5 medium、白色 60%；数字 `monospacedDigitSystemFont` 24 semibold、字距 1.2；按钮 13 semibold，底色白 16%（悬停 26%），高 30、圆角 15、最小宽 84。15 秒后自动收起。
- 菜单栏气泡（`menu_bar/item.m`）：`NSVisualEffectView`，箭头 20×9，圆角 12，图标 34，标题 13 semibold `labelColor`，正文 12 `secondaryLabelColor`，文字宽 236。

### 4.2 三栏布局常量（`useWaftmailStore.ts` L344–349）

| 常量 | 值 |
|---|---|
| `SIDEBAR_WIDTH` | 220 |
| 折叠侧栏宽度 `COLLAPSED_SIDEBAR_WIDTH` | macOS 92（让红绿灯落在侧栏里），其他 64 |
| `MIN_LIST_WIDTH` | 304 |
| `DEFAULT_LIST_WIDTH` | 368 |
| `MIN_DETAIL_WIDTH` | 440 |
| `NARROW_BREAKPOINT` | 220 + 304 + 440 = **964** |
| 自动折叠侧栏 | `window.innerWidth <= 740` 时强制折叠（最小窗口宽正好是 740） |
| 列表宽度上限 | `max(304px, calc(100% − 440px))`，以侧栏右侧容器为基准 |
| 持久化 | `localStorage["waftmail.layout.v1"]` 保存 `listWidth`、`sidebarCollapsed` |

**列宽拖拽条**（App.tsx L446–466）

- 命中区 `w-2 -mx-1`：8px 宽，左右各压进相邻窗格 4px，`z-20`，`cursor: ew-resize`。
- 可见柄：`h-8 w-[2px] rounded-full`（2×32），`--waftmail-border-strong`，默认 `opacity 0`，悬停 `1`；拖动时 `h-14`（56）并变为 `--waftmail-accent`。`transition-all duration-150`。
- 拖动时每帧直接写像素宽，松手才写入 store；`body.waftmail-resizing iframe { pointer-events: none }`。
- 双击恢复 368，宽度过渡 `200ms cubic-bezier(0.22,1,0.36,1)`。

**窄窗口（< 964px）**：列表和阅读器变成单窗格，靠 `selectedThreadId` 切换。

- 进入阅读：`{opacity 0, x 20} → {1, 0}`，0.18s。
- 返回列表：`{opacity 0, x -12} → {1, 0}`，0.16s。
- 阅读器左侧多出 32×32 的返回胶囊。

### 4.3 侧栏（Sidebar.tsx）

| 部位 | 尺寸 |
|---|---|
| 根 | 宽 220 / 92 / 64，宽度动画 `SPRING_GENTLE`；`border-r` `--waftmail-border` |
| 头部 | `px-2.5 pb-2`，网格见 §1.5；第一行 52px，是拖拽区 |
| 折叠按钮 | `.waftmail-liquid-pill` 32×32，`PanelLeft` 15px |
| 账号按钮 | `rounded-[8px] py-1.5 px-2`（折叠时 `px-0` 居中）；图标槽 20×20 内放 17px AccountIcon；名称、邮箱两行，`ChevronDown` 14px |
| 账号 popover | `w-64`（256）`rounded-xl p-1.5`，`sideOffset 6` 左对齐；行 `px-2.5 py-1.5/py-2 rounded-lg`；分隔线 `my-1 h-px` |
| 导航区 | `px-2.5 pb-3`，行间距 2px（`space-y-0.5`）；`.waftmail-scroll` |
| 系统文件夹行 | 高 30，`rounded-[7px]`，`gap-2.5`，`pl-[10px] pr-2`，图标 15px |
| 分组分隔线 | `my-1.5 mx-1 h-px` `--waftmail-border-subtle`（「已发送」前，「待办事项」行在其上方） |
| 标签区 | `pt-3.5`；标题 `px-2.5 pb-1`；行高 30，`rounded-[8px]`，缩进 `10 + min(depth,5) × 14`，有子级或深度 > 0 时再加 18；展开按钮 20×22 |
| 折叠时的写邮件按钮 | 高 30、`rounded-[7px]`、`SquarePen` 15px |
| 更新卡片 | `mx-2.5 mb-2 rounded-xl px-3 py-2.5`（折叠时 28×28 图标） |
| 页脚 | `h-10`（40）`px-2.5`，`border-t`；「添加邮箱」`px-1.5 py-1 rounded-lg`；主题和设置按钮 28×28，图标 14px（折叠时设置图标 16px） |

### 4.4 邮件列表（MessageList.tsx）

| 部位 | 尺寸 |
|---|---|
| 根 | `@container/message-list`，`border-r`，`--waftmail-list-bg` |
| 头部 | 高 52，`px-3`；容器宽 ≥ 400 时 `px-3.5`；拖拽区 `"deep"` |
| 工具区 | `@container/list-tools`，`min-w-28`，`gap-1.5`。「逐封处理」胶囊 32×32，容器 ≥ 216 时变为自适应宽 + `px-3` + 12px 文字；同步和密度切换在同一胶囊里（`px-0.5`），两个 34×31 分段夹一条 0.5px 分隔线 |
| 筛选条 | `px-3 pb-2`，底边 `--waftmail-border-subtle`；chip `min-h-6`（24）`px-2.5 rounded-full`，`gap-1.5`；「全部已读」靠右，空间不够时只显示图标（ResizeObserver 实测） |
| 批量条 | 高度从 0 动画展开，`mt 6`；`rounded-[9px] pl-2.5 pr-1 py-1` 12px，按钮 28×28，`gap-px` |
| 验证码卡片 | `mx-2.5 mt-2 rounded-[10px] px-3 py-2`，图标底 24×24 `rounded-md`，复制按钮高 26（`h-6.5`） |
| 滚动容器 | `px-2 py-1.5`，`.waftmail-scroll`；虚拟列表 `overscan 8`，`scrollPaddingStart 6 / End 14` |
| 日期分组行 | **26px**，`px-3` |
| 卡片模式行 | **84px**（外层 `py-[1.5px]`，可见卡片 81px） |
| 紧凑模式行 | **54px**（可见 51px） |
| 行内部 | `rounded-[10px] pl-1.5 pr-2.5 py-2 gap-2`；未读点槽 10px 宽，点 6×6，`pt-[9px]`；头像 28×28 `mt-0.5`；文字列三行，行间 `mt-0.5` |
| 行分隔线 | `absolute bottom-0 left-12 right-3 h-[0.5px]` `--waftmail-border-subtle`；选中行及其上一行、悬停时隐藏 |
| 悬停操作 | `absolute right-2 top-1.5 rounded-lg border px-1 py-0.5`，`--waftmail-surface` + `--waftmail-shadow-sm`；按钮 `p-1 rounded`，图标 14px（22×22），`gap-0.5` |
| 骨架屏 | 9 行，高度与真实行相同，`pl-5 pr-2.5 py-2`，圆 28，条 10px 高，宽 40% / 80% / 60% |
| 空状态 | 图标底 40×40 `rounded-2xl`，`Mail` 16px；按钮 `rounded-full px-3 py-1` |
| 加载更多 | `py-3` 居中，`rounded-full px-4 py-1.5` |
| 同步状态条 | `px-3 py-1.5` 11px，`border-t` `--waftmail-border-subtle`；高度动画 |

### 4.5 阅读器（ThreadReader.tsx、SandboxedEmailFrame.tsx）

| 部位 | 尺寸 |
|---|---|
| 根 | `@container/reader`，`--waftmail-paper` |
| 工具栏 | 高 52，`px-4`，`gap-2`，`z-20`；一直有 1px 底边（未滚动时透明，滚动 > 16 后为 `--waftmail-border` + `.waftmail-glass`），`transition-all duration-200` |
| 工具栏左组 | 返回（仅窄窗口）32×32、写邮件 32×32、分拣胶囊 `px-0.5`（归档 / 稍后 / 删除，34×31 分段，0.5px 分隔线）、搜索胶囊（32×32；容器 ≥ 560 显示「搜索」并 `px-3`，≥ 600 再显示 `⌘K`） |
| 工具栏右组 | 快捷胶囊 `px-1 gap-0.5`（回复、星标、AI、翻译，34×31）、更多 32×32 |
| 阅读列 | `max-w-[780px] mx-auto px-8 pt-4 pb-10`，块间距 16（`space-y-4`）；邮件比列宽时加 `data-mail-wide`，`:has()` 让列宽变为 `none` |
| 会话标题区 | `space-y-2 pt-1` |
| 平铺邮件头 | `gap-3.5 pt-1 pb-3.5 mb-3.5`，带底边；头像 36×36 |
| 会话卡片 | `rounded-xl border`，`--waftmail-surface`；头部 `gap-3 px-4 py-3`，头像 28×28；正文 `px-4 pb-4 pl-[56px]`；卡片间距 12 |
| 卡片内按钮 | 28×28（`size-7`）`rounded-md`，图标 14px |
| 附件卡片 | 232 宽，`rounded-xl py-2 pl-3 pr-10`；图标底 32×36 `rounded-lg`；间距 8 |
| 邮件 iframe | 初始高 140；高度 = `max(40, ceil(max(内容高, scrollHeight × scale)) + 16)`，变化 ≥ 2px 才更新，稳定后 `transition-[height] 150ms ease-apple`；宽度溢出 > 4px 时整体缩放 `zoom = avail / natural`，缩放比 < 0.55 时不缩放、改为横向滚动 |
| iframe 内边距 | 浅色或深色调暗 `2px 0`；深色不调暗（纸面模式）`18px 20px`，白底 `rounded-xl` + `0 1px 3px rgba(0,0,0,0.28)` |
| 空状态 | 图标底 44×44 `rounded-2xl`，`Mail` 20px |
| 骨架屏 | `max-w-[780px] px-8 pt-6`，头像 36，条高 12 / 10 |

### 4.6 其他窗格

- **FlowView**：头部 52 `px-8`，下接 1.5px 进度条；内容 `px-8 pt-4 pb-28`，列宽 `max-w-[740px]`；头像 32；底部操作条距底 24，`p-1.5 gap-1`，胶囊高 46（32 + 12 + 2），按钮 `md` 32 高；分隔线 1×16。
- **MailTodos**：头部 52 `px-3.5`；标签行 `px-3.5 pb-2`，tab 高 28；列表 `p-2`，行间距 4；行 `rounded-xl px-1.5`，勾选按钮 32×32，圆圈 17×17。
- **撰写窗口**：标题栏 52（macOS `pl-[84px]`，其他 `pl-4`）；地址区 `max-h-[48vh] px-4 py-1.5`，行 `py-1.5`，标签列宽 48；正文 `px-4 py-3`（AI 条出现时 `pb-14`）；编辑器 `min-height: 240px`（有引用时 140px）；底部工具栏 `px-3 py-2` 单行高 49，格式按钮 28×28；AI 草稿条高 32，距底 12。

### 4.7 弹层尺寸

| 弹层 | 尺寸 / 位置 |
|---|---|
| 设置 | `max-w-[820px] h-[590px] max-h-[86vh] rounded-[18px]`；左栏 196；头部 48 `px-7`；内容 `px-7 pb-7 pt-1`，满尺寸时内容宽 566 |
| 添加账号 | `max-w-[540px]`（Gmail 步骤 720）`max-h-[86vh] rounded-2xl`；头部 48；内容 `p-5`；Gmail 右栏 220 |
| 更新说明 | `max-w-[560px] max-h-[80vh]`；头部 `min-h-12` |
| SecurityCard 详情 | `max-w-[468px]`，头部 `px-5 pt-4 pb-3.5`，内容 `p-5` |
| 重命名 | `max-w-[380px] p-5`；输入框高 36 |
| MovePicker | `max-w-[380px]`，顶部 `pt-[16vh]`；搜索头 44；列表 `max-h-[320px] p-1.5`；页脚 32 |
| 命令面板 | `max-w-[580px]`，顶部 `pt-[14vh]`；输入头 48；列表 `max-h-[400px] p-2`；页脚 32；命令行约 35.5，邮件结果行约 55.5 |
| 附件预览 / 原文 | `max-w-[460px] p-5` / `max-w-[740px] max-h-[82vh]`，头部 48 |
| 发送确认 `<dialog>` | `w-[min(420px,92vw)] max-h-[80vh] p-5 rounded-2xl` |
| 自定义稍后 `<dialog>` | `w-[min(320px,92vw)] p-4 rounded-xl` |
| 首次引导卡片 | 宽 336，`p-4`；与锚点间距 16，距窗口边 14，顶部最小 60 |
| 账号 popover | 256 |
| 收件人 popover | 320，`max-h-[min(22rem, 可用高度)]`，`p-3.5` |
| AI 回复 popover | 320，`p-3 rounded-2xl` |
| SnoozePopover | `min-w-56`（224），`p-1.5` |
| 撰写发件人 / 收件建议 | 288 / 320 |
| MailTextActions | 面板 332；菜单 `min-w-32` |
| 阅读器更多菜单 | `min-w-[228px] rounded-[14px] p-1.5`；子菜单 `min-w-[176px] rounded-[13px]` |
| 分类菜单 / 域名菜单 | `min-w-[176px]` / `min-w-[188px]`，`rounded-[14px] p-1.5` |
| 列表右键菜单 | `w-48`（192）`rounded-xl p-1`；子菜单 `min-w-48` / `min-w-44` |
| tooltip | `px-2 py-1 rounded-md`，高约 26.5，`sideOffset 6`，延迟 380ms |
| 拖拽幽灵 | `max-w-[260px] px-2.5 py-1 rounded-lg`，相对指针偏移 (14, 12) |
| sonner 提示 | `bottom-right`，`borderRadius: 12px`，`fontSize: 12.5px`，`richColors`，`closeButton`；宽 356、边距 24、间距 14、最多 3 条、4000ms，且 `theme` 默认 `light`，深色模式下也显示浅色提示（库默认，待核实） |

### 4.8 设置面板内部

| 部位 | 尺寸 |
|---|---|
| 导航项 | `min-h-[34px] rounded-[9px] px-2.5 py-1.5 gap-2.5`，图标 16，项间距 2 |
| 卡片 | `rounded-[14px]`，卡片间距 20；子项之间插入 `mx-4 h-[0.5px]` 分隔线 |
| 开关行 | `min-h-[46px] px-4 py-3 gap-4`（有说明时 59） |
| 选择行 | `min-h-[46px] px-4 py-2.5`，左块 `basis-[9rem]`，放不下时 select 换到第二行；select 高 28 `rounded-[7px] pl-3 pr-7`，`ChevronsUpDown` 14px 距右 8 |
| 导航行（NavRow） | `min-h-[52px] px-4 py-2.5 gap-3`，箭头悬停右移 2px |
| 开关 | 轨道 38×22；滑块 18×18，`x = 2`（关）/ `18`（开） |
| 输入框 | 高 32，`rounded-[8px] px-2.5`，12.5px |
| 表单块 | `px-4 py-3.5`，字段间距 12 |

### 4.9 断点与容器查询

| 类型 | 条件 | 效果 |
|---|---|---|
| 窗口宽 | `< 964`（`NARROW_BREAKPOINT`） | 列表与阅读器单窗格 |
| 窗口宽 | `<= 740` | 侧栏强制折叠 |
| 视口 `sm` | `>= 640px` | 阅读器显示发件地址（`hidden sm:inline`）；设置网格 1 → 2 列，Decision 服务网格 2 → 4 列；添加账号 Gmail 两栏、高级设置 2 → 3 列 |
| `@container/message-list` | `@min-[400px]` | 列表头 `px-3` → `px-3.5` |
| `@container/list-tools` | `@min-[216px]` | 「逐封处理」显示文字 |
| `@container/reader` | `@min-[560px]` / `@min-[600px]` | 搜索胶囊显示文字 / 再加 `⌘K` |
| Flow 操作条 `@container` | `@max-[560px]` | 隐藏「完成」「稍后」文字 |
| Flow 操作条、AiReplyPopover | `@max-3xl`（< 768px） | 隐藏「AI 回复」「翻译」「回复」文字 |
| `:has()` | `.waftmail-reading-column:has([data-mail-wide])` | 阅读列取消最大宽度 |
| JS 实测 | `useTooNarrow`（ResizeObserver） | 「全部已读」、批量条「已选」文字放不下时只留图标 / 数字 |
| 欢迎动画 | `u = clamp(min(W/1180, H/760), 0.7, 1.2)` | 整个场景按 u 缩放 |

GPUI 没有容器查询，做法是在 `render` 里读本元素上一帧的布局宽度（或父级传下来的宽度）再选分支。

---

## 5. 交互状态

### 5.1 全局规则

- **按压**：`.press-scale` 的 `:active:not(:disabled)` 为 `transform: scale(0.97)`；过渡 `transform 150ms cubic-bezier(0.22,1,0.36,1)`，`background-color / border-color / color / box-shadow 120ms ease`。15 个组件在用。列表头像用 `active:scale-95`（150ms）。
- **悬停**只在 `(hover: hover)` 设备上生效。
- **禁用**：PressButton `opacity .45` 且 `pointer-events: none`；其余见 §3.7。
- **焦点**：
  - PressButton：`outline: 2px solid var(--waftmail-accent); outline-offset: -2px`。
  - 设置类控件（select、开关、服务卡片、复制按钮）：同色 2px，`outline-offset: 2px`。
  - 列表行：`ring-2`，颜色 `accent/45`。
  - 输入框没有 focus 环，只把边框变成 `--waftmail-accent`（20 处 `focus:border-[var(--waftmail-accent)]`，1 处 `focus-within`，都不带过渡）。
  - 没有自定义 focus 样式的元素（如发送确认的两个按钮）显示 WebKit 默认焦点环。GPUI 需要决定是否复刻。

### 5.2 按钮

**PressButton**（`motion/PressButton.tsx`）基础：`inline-flex gap-1.5 rounded-lg font-medium`。

| 尺寸 | 规格 |
|---|---|
| `sm`（默认） | 高 28，`px-2.5`，12px |
| `md` | 高 32，`px-3`，13px |
| `icon` | 28×28 |

| 变体 | 常态 | 悬停 |
|---|---|---|
| `ghost`（默认） | 文字 ink-2 | 底 wash，文字 ink |
| `subtle` | 1px `--waftmail-border-subtle` 边，底 wash，文字 ink | 底 wash-strong |
| `primary` | 底 accent，白字，`--waftmail-shadow-sm` | `filter: brightness(1.05)`（不在过渡列表里，瞬间切换） |
| `danger` | 文字 red | 底 `rgba(229,72,77,0.1)` |

**Liquid 胶囊**：`.waftmail-liquid-pill` 高 32 全圆角，悬停只改文字色（§0.3）。`.waftmail-liquid-seg` 34×31：悬停底 `--waftmail-liquid-hover`、文字 ink；`[data-active]` 时图标为 `--waftmail-accent`，无填充（翻译开启时）；过渡 `background-color 120ms ease, color 120ms ease, transform 150ms cubic-bezier(0.22,1,0.36,1)`。

**文字链接**：`--waftmail-accent-text`，`hover:underline`（部分 `underline-offset-2`）。

### 5.3 列表行与导航

| 元素 | 常态 | 悬停 | 选中 / 激活 | 其他 |
|---|---|---|---|---|
| 邮件行 | 透明 | 底 wash；右侧时间/星标淡出，操作胶囊淡入并从 x+4 滑入（140ms ease-apple） | 底 `--waftmail-row-active-bg` + `--waftmail-row-active-shadow` | 多选：底 accent-soft；键盘焦点 `ring-2 accent/45`；过渡 `duration-120` |
| 侧栏文件夹 | 文字 ink-2，图标 ink-3 | 底 wash，文字 ink | `layoutId="waftmail-folder-pill"` 胶囊：底 wash-strong + 顶部内高光，`SPRING_SNAPPY` 滑动；文字 500 ink，图标 ink | 拖放目标：底 accent-soft，文字 accent-text，`ring-1 accent/45` |
| 设置导航 | ink-2 | 只有文字变 ink，没有底色 | `layoutId="settings-nav-pill"` 胶囊，底 `--waftmail-settings-nav-active`，`SPRING_SNAPPY`；文字 500 | |
| 设置 NavRow | 透明 | 底 wash | 按下底 `--waftmail-settings-control` | 箭头 `translate-x-0.5` |
| 命令面板行 | 透明 | 指针移动即选中 | `aria-selected` 底 wash（邮件结果用 accent-soft） | |
| MovePicker 行 | 透明 | 鼠标移动设为激活 | 底 accent-soft，右侧显示 `↵` | 没有 CSS hover |
| SnoozePopover 选项 | 透明 | 悬停即聚焦 | `focus:bg wash` | 数字键 1–N 直接选 |
| 待办行 | `border-transparent` | 底 wash | 聚焦/编辑：边框 + surface 底 | 勾选后等 280ms 再更新 |
| chip（筛选） | 文字 ink-3 | 底 wash，文字 ink-2 | 「全部」：wash-strong + ink；开关类：accent-soft + accent-text | |

### 5.4 菜单项

| 菜单 | 项规格 | 高亮 | 禁用 |
|---|---|---|---|
| 右键菜单（列表、侧栏标签） | `rounded-lg px-2.5 py-1.5`（侧栏 `px-2`），12.5px，图标 14px | 底 wash；删除项红字，高亮底 `rgba(220,38,38,0.1)` | `opacity .5` |
| 下拉菜单（阅读器更多、分类、域名） | `rounded-[9px] px-2.5 py-1.5 gap-2.5`（分类、域名为 `gap-2`），13px，图标 15px `opacity-80` | **底 accent，白字**；删除项常态红字，高亮底 red | `opacity .4` |
| 阅读器子菜单 | `rounded-[8px] px-2.5 py-1.5`，12.5px | 底 accent，白字 | |
| 链接右键菜单 | `rounded-md px-2 py-1`，14px | `focus:bg wash` | |
| 子菜单触发项 | 同项 | 另加 `data-[state=open]:bg wash` | |
| 分隔线 | 右键 `my-1 h-px border-subtle`；下拉 `my-1.5 mx-2 h-[0.5px] border-strong`；分类 `mx-1 my-1 h-px border-subtle` | | |

### 5.5 输入框

| 输入框 | 规格 | 聚焦 | 占位符 |
|---|---|---|---|
| 设置输入框 | 高 32 `rounded-[8px] border` `--waftmail-settings-bg`，`px-2.5` 12.5px | 边框 accent | 默认（ink 50%） |
| 添加账号 | 高 36 `rounded-lg`，`--waftmail-surface`，`px-3`（密码 `pl-3 pr-10`） | 边框 accent（`focus-within` 过渡 150ms）；高级设置里的 host 输入框**没有**聚焦样式 | 默认 |
| 撰写主题 | 透明，13px 500 | 无 | 默认（ink 50%，继承 500 字重） |
| 收件人 | 透明，`py-0.5` | 无 | 默认 |
| 命令面板 / MovePicker | 透明，14px | 无 | ink-3 |
| AI 指令框 | 透明，12px | 无 | ink-3 |
| 待办编辑 | `rounded-[7px]` surface 底 | 一直显示 1.5px accent 环 + 4.5px accent-soft 外环（150ms） | — |
| 待办新建 | 透明 13px 500 | 外框变为边框 + surface 底 | 400 字重 ink-3 |
| 只读 | AccountPasswordForm `read-only:opacity-60` | | |

### 5.6 其他控件

- **开关**：轨道关 `--waftmail-settings-control-hover`，开 `#007AFF`，`transition-colors 180ms`；滑块白色 18px。`.waftmail-switch-thumb` 只给 `transform 200ms`、`width 150ms` 加了过渡，但 v4 的 `translate-x-*` 写的是 `translate` 属性，**滑块位移很可能没有动画**（跳变），只有轨道颜色渐变。需要运行核实后决定是否复刻。
- **SlidingTabs**：轨道 `rounded-full border p-0.5` wash 底，高 32；tab 高 26 `px-3 py-1` 12px 500；选中滑块 surface 底 + `--waftmail-shadow-sm` + 1px 边，`layoutId`，弹簧 stiffness 460 / damping 34；开关点 6×6（开 green，关 ink-3 40%）。
- **单选（AI 默认语气）**：16×16，1px 边；选中 `#007AFF` 边和底 + `inset 0 0 0 3px` 卡片色；未选边框 border-strong，悬停 ink-3。
- **服务卡片**：`min-h-[54px] rounded-[10px] px-2.5 py-2`；未选 settings-control（悬停 -hover），选中 settings-bg + 1.5px accent 内描边 + 右上角 14px 勾。
- **原生控件**：`<select>`（设置、AiQuickSetup 用 `appearance-none` 自绘外观，弹出的是原生菜单；添加账号的 select 保留原生外观）、`datetime-local`、`type=number`（带微调按钮）、checkbox/radio（`accent-color: var(--waftmail-accent)`）、`<details>`、`<datalist>`。

### 5.7 拖放与提示

- 拖拽幽灵：`--waftmail-surface-elevated`，边 border-strong，`--waftmail-shadow-md`，12px 500；拖动时 `cursor: grabbing`。
- 放置目标高亮见 §5.3。
- tooltip：Radix `delayDuration 380`，默认在上方，无箭头；可带 kbd（`rounded px-1 py-0.5` wash-strong 底，10px mono）。

---

## 6. 动画与过渡

### 6.1 曲线与弹簧（`src/lib/motion.ts`）

```ts
export const EASE_APPLE = [0.22, 1, 0.36, 1] as const;
export const SPRING_SNAPPY: Transition = { type: "spring", stiffness: 520, damping: 38, mass: 0.9 };
export const SPRING_GENTLE: Transition = { type: "spring", stiffness: 380, damping: 34, mass: 1 };
export const SPRING_TACTILE: Transition = { type: "spring", stiffness: 600, damping: 28 };
export const TRANSITION_FAST: Transition = { duration: 0.14, ease: EASE_APPLE };
export const TRANSITION_BASE: Transition = { duration: 0.2, ease: EASE_APPLE };
```

| 名称 | 阻尼比 ζ = d / (2√(k·m)) | 特征 |
|---|---|---|
| `SPRING_SNAPPY` | ≈ 0.878 | 轻微过冲 |
| `SPRING_GENTLE` | ≈ 0.872 | 轻微过冲 |
| `SPRING_TACTILE` | ≈ 0.572 | 明显回弹 |
| SlidingTabs 内联 `{stiffness 460, damping 34}` | ≈ 0.793 | |
| 刘海 `CASpringAnimation`（m 1, k 240, d 21） | ≈ 0.678 | 原生 |

其他曲线：`cubic-bezier(0.4,0,0.2,1)`（Tailwind 默认）、`ease`、`ease-in`、`ease-in-out`、`linear`、TranslateToggleIcon 的 `[0.65, 0, 0.35, 1]`、欢迎页按钮离场的 `cubic-bezier(0.5, 0, 0.9, 0.4)`。

GPUI 的 `Animation` 只提供时长加 easing 函数，没有弹簧。需要自己写：一个 `cubic_bezier(x1,y1,x2,y2)` 求解器，和一个解析或数值积分的阻尼弹簧（motion 的收敛阈值是库默认值，待核实），并保持「可以从当前值中途反向」的行为。

### 6.2 CSS 过渡

| 类 / 用法 | 属性与时长 |
|---|---|
| `.press-scale` | `transform 150ms cubic-bezier(0.22,1,0.36,1)`；`background-color, border-color, color, box-shadow 120ms ease` |
| `.waftmail-liquid-seg` | `background-color 120ms ease, color 120ms ease, transform 150ms cubic-bezier(0.22,1,0.36,1)` |
| `.waftmail-switch-thumb` | `transform 200ms cubic-bezier(0.22,1,0.36,1), width 150ms cubic-bezier(0.22,1,0.36,1)`（见 §5.6） |
| `.waftmail-intro-enter` | `opacity 520ms, transform 520ms cubic-bezier(0.22,1,0.36,1), box-shadow 200ms ease`；悬停 220ms 并上移 2px；按下 120ms `scale(0.97)`；离场 `opacity 240ms ease-in, transform 320ms cubic-bezier(0.5,0,0.9,0.4)` 向右 64px |
| `duration-120` | 列表行、侧栏行颜色 |
| `duration-140 ease-[cubic-bezier(0.22,1,0.36,1)]` | 行悬停操作胶囊 |
| `duration-150`（21 处） | 默认颜色/透明度过渡、iframe 高度 |
| `duration-180` | 开关轨道颜色 |
| `duration-200` | 阅读器工具栏玻璃切换、列宽复位、分类菜单箭头旋转、域名菜单箭头 |

### 6.3 关键帧

| 名称 | 定义 | 时长 / 曲线 | 使用 |
|---|---|---|---|
| `waftmail-pop-in` | `opacity 0, scale(0.95) translateY(-2px)` → `opacity 1, scale(1) translateY(0)` | 见下表 | popover、菜单、tooltip |
| `waftmail-pop-out` | `opacity 1, scale(1)` → `opacity 0, scale(0.96) translateY(-1px)` | 见下表 | 同上 |
| `waftmail-ai-shimmer` | `background-position 100% 0 → 0% 0`；5 段渐变 ink-3 / ink-3 35% / accent-text 50% / ink-3 65% / ink-3，`background-size 250%`，`background-clip: text`，角度 100deg | 1.8s linear infinite | AiDraftBar 忙碌文字 |
| `waftmail-ai-breathe` | 0/100%：`opacity 1, scale 1`；50%：`opacity .55, scale .88` | 1.6s ease-in-out infinite | AI 图标、Decision 工作中圆点 |
| `waftmail-ai-caret` | 0/100%：`opacity 1`；50%：`.2` | 1s ease-in-out infinite | AI 插入符（2px × 1.05em，`vertical-align: -0.16em`，`margin-left: 2px`，圆角 1，accent） |
| `waftmail-ai-skeleton` | 0/100%：`opacity 1`；50%：`.45` | 1.4s ease-in-out infinite | AI 骨架条（宽 88/72/80/46%，延迟 0/90/180/270ms） |
| Tailwind `pulse` | 50%：`opacity .5` | 2s `cubic-bezier(0.4,0,0.6,1)` infinite | 列表骨架（第 i 行延迟 70i ms）、同步中圆点、翻译中图标 |
| Tailwind `spin` | `rotate(360deg)` | 1s linear infinite | 同步图标（并变为 accent）、加载圈 |

| 类 | 打开 | 关闭 | `transform-origin` 回退值 |
|---|---|---|---|
| `.waftmail-dropdown-menu` | 160ms | 110ms | `top right` |
| `.waftmail-popover-content` | 170ms | 120ms | `center top` |
| `.waftmail-context-content` | 160ms | 110ms | `top left` |
| `.waftmail-tooltip-content` | 140ms（`delayed-open`/`instant-open`） | 100ms | `bottom center` |

以上曲线都是 `cubic-bezier(0.22, 1, 0.36, 1)`，origin 优先取 Radix 的 `--radix-*-content-transform-origin`。没有这些类的浮层（MailTextActions、收件人建议列表、原生 `<dialog>`）**没有**出现或消失动画。

### 6.4 motion 组件动画目录

| 场景 | initial → animate（→ exit） | transition |
|---|---|---|
| 收件箱 / Flow 模式切换 | `{opacity 0, y 4}` → `{1, 0}` → `{0, y -4}`，`mode="wait"` | 0.16s ease-apple |
| 窄窗口进入阅读 / 返回 | `x 20` / `x -12` 淡入淡出 | 0.18s / 0.16s |
| 侧栏宽度 | 220 ↔ 92/64 | `SPRING_GENTLE` |
| 侧栏账号文字 | `opacity 0, x -6` ↔ `1, 0` | 0.14s |
| 文件夹 / 设置导航胶囊 | `layoutId` 共享布局 | `SPRING_SNAPPY` |
| 主题图标切换 | `{opacity 0, rotate -25, scale .75}` → `{1, 0, 1}` → `{0, rotate 25, scale .75}` | 0.14s |
| 未读点 | `scale 0, opacity 0` ↔ `1` | `SPRING_TACTILE` |
| 头像 ↔ 勾选 | 勾 `scale .5` ↔ 1（TACTILE）；字母 `scale .8` ↔ 1（FAST） | |
| 批量条 / 验证码卡片 / 同步条 / 手风琴 | `height 0, opacity 0` ↔ `auto, 1`（批量条另加 `marginTop 0 → 6`） | 0.15–0.18s ease-apple |
| AnimatedNumber | 新数字 `y 6 → 0`，旧数字 `y 0 → -6`，`mode="popLayout"`，外层裁剪 | 0.16s |
| 阅读列切换会话 | `{opacity 0, y 4}` → `{1, 0}`，无退出动画 | 0.14s |
| 星标 | 加星：`initial scale .7`，`animate scale [1, 1.28, 0.94, 1]` | `SPRING_TACTILE`（多关键帧弹簧的实际表现待核实） |
| 会话卡片展开箭头 | `rotate 0 / -90` | `SPRING_SNAPPY` |
| 会话卡片正文 | `opacity 0 ↔ 1` | 0.2s |
| ModalDialog | 遮罩淡入（FAST）；面板 `{opacity 0, scale .96, y 8}` → `{1, 1, 0}`；**无退出动画** | `SPRING_GENTLE` |
| 命令面板 / MovePicker | 面板 `{opacity 0, scale .97, y -8}` → `{1,1,0}` → `{0, .97, y -6}` | `SPRING_GENTLE`（退出也用弹簧） |
| 附件 / 原文预览 | `{0, .96, y 8}` → `{1,1,0}` → `{0, .96, y 6}` | `SPRING_GENTLE` |
| Flow 卡片 | 进：`{opacity 0, y 12, scale .99}` → 弹簧；出：归档 `{x -44, scale .98}`、稍后 `{x 24, y -24, scale .96}`、删除 `{y 22, scale .95}`，0.16s | `mode="wait"` |
| Flow 进度条 | 宽度百分比 | `SPRING_GENTLE` |
| Flow 完成 | `{scale .92, opacity 0}` → 1 | `SPRING_GENTLE` |
| AiDraftBar | 进 `{opacity 0, y 10, scale .97}` → 弹簧（同时驱动 `layout` 宽度）；出 `{0, y 8, scale .97}` 0.15s；状态切换 `y ±4` 0.14s `popLayout` | `SPRING_GENTLE` |
| 设置换页 | `{opacity .92, y 4}` → `{1, 0}`，无退出 | 0.14s |
| AI 子页 | 进 `x = dir × 22` 0.24s；出 `x = dir × -14` 0.12s | ease-apple |
| 添加账号步骤 | 进 `x ±22` 0.18s；出 `x ∓18` 0.13s | ease-apple |
| 待办行 | `layout="position"`，进 `{0, y -6}` 0.2s，出 `{0, scale .98}` 0.15s | |
| TranslateToggleIcon | 汉字组 `x 0 ↔ 8`、`scale [当前, .62, 1]`；拉丁组 `x 0 ↔ -10`、`scale [当前, .86, 1]`（SVG 用户单位） | 0.42s `[0.65,0,0.35,1]` |
| 首次引导 | 层淡入 0.24s；镂空 `{x,y,w,h}` 弹簧；卡片 `translateY(8px)` → 0，0.22s，出 0.1s | `SPRING_GENTLE` |
| 欢迎动画 | Canvas 逐帧绘制，见 `launchIntro/scene.ts`（时间常量 `BUTTON_AT 2.8`、`SETTLED_AT 3.4`、`EXIT_DURATION 0.85` 等） | |

### 6.5 减少动态效果

- `App.tsx` 和撰写窗口都包了 `<MotionConfig reducedMotion="user">`：系统开启「减少动态效果」时，motion 让 `positionalKeys`（motion-dom 14.14 `render/utils/keys-position.mjs`：`width`、`height`、`top`、`left`、`right`、`bottom` 和全部变换，即位移、缩放、旋转）直接跳到终值，`layout` 动画也跳过；透明度、颜色、`margin` 等其他值照常动画。高度也会跳：WebKit 实测批量操作栏在减少动态效果下高度一帧到 36px，`marginTop` 和透明度仍走 160ms（多选助手 2026-12-14，ui-reference `motion-list-reduced`）。
- 全局 CSS（L723–730）：`*, *::before, *::after { animation-duration: 0.01ms !important; animation-iteration-count: 1 !important; transition-duration: 0.01ms !important; }`。
- AI 专用（L638–649）：shimmer 改为纯 `--waftmail-accent-text`，breathe、caret、skeleton 停止。
- 4 处加载圈有 `motion-reduce:animate-none`。
- 欢迎动画直接画终帧，按钮立即出现，离场改为宿主 0.28s 淡出。
- 刘海改为 0.2s 淡入。

GPUI 需要读取系统设置（macOS `NSWorkspace.accessibilityDisplayShouldReduceMotion`，Windows `SPI_GETCLIENTAREAANIMATION`，Linux 读 GTK/portal 设置），并按上面的规则分别降级。

---

## 7. 图标

### 7.1 lucide-react（v1.82.0）

- 几何：`viewBox 0 0 24 24`，`fill="none"`，`stroke="currentColor"`，`stroke-width="2"`，圆头圆角。描边随图标缩放：16px 时 1.33px，15px 时 1.25px，14px 时 1.17px，12px 时 1.0px。
- 尺寸：10、12、14（最常用）、15（工具栏、侧栏导航）、16、17（DomainIcon 回退）、20、28。
- 描边覆盖：`stroke-[2.5]`（多选勾）、`strokeWidth={2.5}`（待办加号、示例 chip 勾）、`strokeWidth={3}`（待办勾）、`strokeWidth={2.4}`（服务卡片勾）、`strokeWidth={1.75}`（`customImap` 的 `Mail`）。
- 填充：`Star` 加星后 `fill-[var(--waftmail-amber)]`；停止按钮的 `Square` 用 `fill-current`。
- 共 88 个：AlertCircle, AlertOctagon, AlertTriangle, Archive, ArrowDownToLine, ArrowLeft, Ban, BellOff, Bold, Calendar, CalendarDays, Check, CheckCheck, CheckCircle2, ChevronDown, ChevronLeft, ChevronRight, ChevronsUpDown, Clock, Cloud, Compass, Copy, Download, ExternalLink, Eye, EyeOff, FileCode2, FileDown, FileText, FolderInput, Forward, ImageOff, Inbox, Info, Italic, KeyRound, Keyboard, Languages, Layers, LayoutList, List, ListOrdered, ListTodo, Loader2, LoaderCircle, Mail, MailOpen, Monitor, Moon, MoreHorizontal, MoveHorizontal, PanelLeft, Paperclip, PenLine, Pencil, Plus, Printer, RefreshCw, Reply, ReplyAll, RotateCcw, RotateCw, Rows3, Save, Search, Send, Settings, Settings2, Shield, ShieldAlert, ShieldCheck, Sliders, Sparkles, Square, SquarePen, Star, Sun, SunMoon, Sunset, Tag, Tags, Terminal, Trash2, Underline, User, Users, Wand2, X。

GPUI 建议：从 lucide 1.82.0 导出这 88 个 SVG 打包进资源，用 `svg().path(..)` 着色。GPUI 的 `svg()` 是按 alpha 遮罩加单色渲染，描边宽度在导出时就要按目标尺寸固定（例如 15px 图标描边 2 个 viewBox 单位）；`stroke-[2.5]` 等变体需要另外导出一份。

### 7.2 自绘 SVG

- `TranslateToggleIcon`：lucide `languages` 的路径拆成两组。汉字组路径 `m5 8 6 6`、`m4 14 6-6 2-3`、`M2 5h12`、`M7 2h1`；拉丁组路径 `m22 22-5-10-5 10`、`M14 18h6`；两组分别动画（§6.4），`overflow: visible`。GPUI 需要拆成两个 svg 资源叠放，各自做位移和缩放。
- 远程图片被拦截时的占位图（`emailSanitizer.ts` L34–43）：160×72 data-URL SVG，在邮件 HTML 内部渲染。

### 7.3 服务商图标（`src/assets/providers/`，`ProviderIcon.tsx`）

- 设计规则 `VISIBLE_SHARE = 20/24`；`qq` 额外缩放 0.8333，`waft.png` 缩放 0.95238。
- `customImap` 和单色图标用 lucide `Mail`，`strokeWidth 1.75`，颜色 ink-2。
- 风险项：`qq.svg`、`netease163.svg`、`aliyun.svg` 内嵌 PNG pattern；`netease126.svg` 含 SVG `<text>`（-apple-system 6.2px、800 字重）；`gmail.svg`、`outlook.svg`、`icloud.svg`、`exmail.svg` 用多段线性渐变。GPUI 的 `svg()` 只取单色遮罩，彩色图标要预先栅格化成 PNG（@1x/@2x/@3x），然后用 `img()` 显示。
- `DomainIcon` 回退方块：边长 `round(size × 20/24)`，圆角 `max(2, tile × 0.22)`，底色为账号色或 `#64748B`，字号 `max(7, tile × 0.6)`、600、白色，显示域名首字母（去掉 `www.`/`mail.`）。后端拿到的站点图标已裁成 0.22 圆角。

### 7.4 应用图标与系统图标

| 资源 | 规格 |
|---|---|
| `src-tauri/icons/32x32.png`、`128x128.png`、`128x128@2x.png`、`icon.png` | 32、128、256、512 RGBA |
| `icon.icns`、`icon.ico` | macOS / Windows 打包 |
| `Waft.icon/` | Icon Composer 工程（`icon.json` + `Assets`），用于新版 macOS 的分层图标 |
| `menubar.svg` / `menubar@2x.png` | 菜单栏模板图（18×18pt，36×36 网格，黑色描边 2.6–2.8，由系统按明暗着色） |
| `src/assets/providers/waft.png` | 128×128，图形占 112；关于页 52px、引导 22px、添加账号 20px |
| 托盘未读标记 | 以 16 网格计：圆心 (13,13)，半径 3，外围透明间隙半径 4，颜色 `rgb(255,59,48)`（`tray.rs`） |
| 刘海 | SF Symbols `link` / `key.fill`（15pt semibold）；按钮图标 12pt |

### 7.5 头像算法（`avatarPalette.ts`）

- 种子是 `email || name`；哈希按 UTF-16 码元迭代 `hash = (hash × 31 + charCode) | 0`（32 位有符号回绕）；色调索引 = `|hash| % 7`。Rust 写法：`encode_utf16()` 加 `wrapping_mul`/`wrapping_add`，再 `(hash as i64).abs() % 7`。
- 字母：名字首字符转大写，没有则用 `?`。列表 28px / 11.5px 600；Flow 32px / 12.5px；阅读器平铺 36px / 13.5px，卡片 28px / 11.5px。

| # | 色调 | Light 底 | Light 字 | Dark 底 | Dark 字 |
|---|---|---|---|---|---|
| 0 | Sapphire | `#E6F1FE` | `#0066CC` | `rgba(10,132,255,0.22)` | `#6EB8FF` |
| 1 | Sage | `#E6F5EC` | `#15803D` | `rgba(52,211,153,0.2)` | `#5EEAD4` |
| 2 | Violet | `#EFE9FE` | `#6D28D9` | `rgba(167,139,250,0.22)` | `#C4B5FD` |
| 3 | Amber | `#FEF3DC` | `#B45309` | `rgba(251,191,36,0.2)` | `#FCD34D` |
| 4 | Rose | `#FCE8EE` | `#BE185D` | `rgba(244,114,182,0.22)` | `#F9A8D4` |
| 5 | Teal | `#E3F6F4` | `#0F766E` | `rgba(45,212,191,0.2)` | `#5EEAD4` |
| 6 | Indigo | `#E8ECFD` | `#4338CA` | `rgba(129,140,248,0.22)` | `#A5B4FC` |

多选状态下头像底为 `--waftmail-accent`，白色 14px 勾。

---

## 8. 滚动条、选区、插入符、占位符

### 8.1 `.waftmail-scroll` 滚动条（L349–376）

| 部位 | 值 |
|---|---|
| 轨道宽 / 高 | `10px`，透明（`::-webkit-scrollbar-track`、`-corner`） |
| 滑块 | `border: 3px solid transparent; background-clip: padding-box`，可见宽 **4px**；`border-radius: 999px`；`min-height: 32px`；`var(--waftmail-scroll-thumb)` |
| 滑块悬停 / 按下 | `border-width: 2px`，可见宽 **6px**；`var(--waftmail-scroll-thumb-hover)` |
| 显示策略 | 一直显示（注释说明 WebView2/WebKit 不会因窗格悬停而重绘滚动条，所以不做悬停才显示）；整条 10px 都可抓取 |

使用 `.waftmail-scroll` 的有 13 个组件：侧栏导航、邮件列表、阅读器、Flow、待办、命令面板、MovePicker、收件人 popover、MailTextActions、SecurityCard、设置、添加账号、撰写窗口。没有用的滚动区（更新说明正文、WebDav 预览列表、凭据列表等）显示平台默认滚动条：macOS 是浮动叠加式，Windows 是经典样式。GPUI 默认不画滚动条，需要自己做一个滚动条组件按上表绘制，并决定这些区域是否统一。

### 8.2 邮件横向滚动条（`.waftmail-mail-scroll`，L327–347）

仅在 `@media (forced-colors: none)` 下生效：`<input type=range>` 高 20px，轨道 4px、`border-radius: 999px`、`--waftmail-wash-strong`；滑块 32×8、`margin-top: -2px`、`--waftmail-scroll-thumb-hover`；左侧配 `MoveHorizontal` 16px 图标。

### 8.3 选区

- App 界面没有自定义 `::selection`，可选中区域（`.waftmail-selectable`、`select-text`、编辑器、输入框）使用系统高亮色（macOS 跟随强调色）。GPUI 需要按平台取系统选区色。
- 邮件 iframe 内（SandboxedEmailFrame L225）：`::selection` 浅色 `rgba(59,130,246,0.25)`，深色调暗 `rgba(89,143,255,0.40)`。

### 8.4 邮件 iframe 内的颜色

| 模式 | 文字 | 链接 | 背景 |
|---|---|---|---|
| 浅色 | `#18181c` | `#1d4ed8` | 透明（露出 paper） |
| 深色 + 调暗（`darkenMessages`，默认开） | `#eceef2` | `#7cb3ff` | 透明；darkFormatter 把邮件颜色改写到画布 `#17181c` 上 |
| 深色 + 不调暗 | `#18181c` | `#1d4ed8` | 白纸卡片 `#ffffff` |

链接默认无下划线，悬停有；`img` 圆角 6px；`.waftmail-quote-block` 默认隐藏，展开后 `margin-top: 12px`。

### 8.5 插入符

- 全局没有设置 `caret-color`，所有输入框和编辑器的插入符都用默认的 `currentColor`（ink），宽度由平台决定（WebKit 约 1–2px）。
- AI 流式写入时的「插入符」是一个假元素 `.waftmail-ai-caret`（2px 宽、accent、1s 闪烁），见 §6.3。

### 8.6 占位符

| 来源 | 颜色 |
|---|---|
| Tailwind v4 默认（未写 `placeholder:` 的输入框，如设置输入框、撰写主题、收件人、添加账号） | `color-mix(in oklab, currentColor 50%, transparent)`，即 ink 50%；同时继承字重 |
| 显式 `placeholder:text-[var(--waftmail-ink-3)]`（7 处：命令面板、MovePicker、AI 指令框、AI 回复输入、AiQuickSetup、AccountPasswordForm、待办新建） | `--waftmail-ink-3` |
| 待办新建另加 `placeholder:font-normal` | 400 字重 |
| ProseMirror 空段落（`p.is-editor-empty:first-child::before`） | `--waftmail-ink-3`，`float: left; height: 0` |

---

## 9. WebView 特有能力与 GPUI 替代方案

GPUI 能力以选定版本为准，下面的判断基于 Zed 主线 GPUI 的公开 API，落地前请逐项核实。

| # | 能力 | 出现位置 | GPUI 现状 | 建议方案 | 风险 |
|---|---|---|---|---|---|
| 1 | 用 iframe 渲染任意 HTML 邮件（CSP、缩放适配、`zoom`、`color-scheme`、`a:hover`、引用折叠、DOM 遍历的深色改写、按链接矩形叠加点击层、文字选区和选区菜单） | SandboxedEmailFrame、darkFormatter、MailTextActions、Flow | 不支持 HTML/CSS 布局 | 在 GPUI 窗口里嵌一个原生 WebView 子视图（wry：WKWebView / WebView2 / WebKitGTK）专门渲染正文，保留现有注入 CSS 和 darkFormatter 脚本；GPUI 负责定位、尺寸同步和浮层。注意 WebView 子视图总在 GPUI 内容之上，菜单和 tooltip 不能盖住它，需要用独立弹出窗口或调整布局 | **最高** |
| 2 | 富文本编辑（TipTap/ProseMirror：粗体、斜体、下划线、列表、链接、颜色、对齐、粘贴图片、占位符、IME） | 撰写窗口 | 只有面向代码的编辑器，没有富文本模型 | 方案 A：撰写区同样嵌 WebView，沿用 TipTap；方案 B：自研富文本（rope + 样式区间 + GPUI 文本布局），工作量很大 | **高** |
| 3 | `backdrop-filter` 模糊加饱和（22/165、20/165、28/185、4px） | 工具栏玻璃、胶囊、下拉菜单、遮罩 | 元素级背景模糊不支持；窗口级有 `WindowBackgroundAppearance::Blurred`，但它不等于 `NSVisualEffectMaterial::Sidebar` | 侧栏：GPUI 窗口用 `Transparent`，自己把 `NSVisualEffectView(.sidebar)` 插到 Metal 层下面（沿用 window-vibrancy）。窗口内的玻璃：保持令牌色但把 alpha 提高，或者对下层内容离屏渲染后做一次高斯模糊（需要改 GPUI 渲染器）。菜单可以考虑做成原生弹出窗口加 vibrancy | **高** |
| 4 | 文字渲染一致性：回退字体链（Windows 用 YaHei 渲染拉丁文）、`text-autospace` 中西文自动间距、`-webkit-font-smoothing: antialiased`、`cv02/03/04/11`、0.5px 级别的小数字号、CSS 半行距模型、省略号截断 | 全局 | 有 `font_fallbacks`、`FontFeatures`、`text_ellipsis`；**没有字距（letter-spacing，待核实）和自动间距** | 每个平台显式配置与 WebView 实际命中一致的主字体和回退链；中西文间距在排版前插入 1/8em 空白或扩展 shaper；macOS 关闭字形加粗以匹配 `antialiased`；字距需要给 GPUI 加 tracking 支持（用到的值：`-0.022em` 到 `0.1em` 共 8 种） | **高** |
| 5 | 元素变换（`scale` 0.97 按压、弹层 0.95/0.96 缩放、头像勾 0.5→1、未读点 0→1、图标旋转、`translateY`） | 几乎所有动效 | 一般元素不支持 scale/rotate（只有 svg/img 有 `Transformation`）；位移可以用相对定位偏移模拟 | 位移改为动画 `top/left` 偏移；缩放可以对小元素同步缩放尺寸、圆角和字号，或者给 GPUI 加图层变换；图标旋转用 svg 的 `Transformation::rotate` | 中高 |
| 6 | 内阴影（`inset`）、0.5px 外描边环（`0 0 0 0.5px`） | 深色模式阴影令牌、液态胶囊顶部高光、头像内描边、服务卡片选中、单选内圈 | `BoxShadow` 只有外阴影 | 0.5px 环改为 0.5px 边框（2x 屏 = 1 物理像素）；`inset 0 1px 0` 高光改为顶部 1px 线或内层 quad；`inset 0 0 0 Npx` 改为边框加内层元素 | 中 |
| 7 | 布局动画：`layoutId` 共享胶囊、`height: auto` 展开收起、`mode="popLayout"`、`layout` 宽度弹簧、`gridTemplateRows 0fr→1fr` | 侧栏、设置导航、SlidingTabs、批量条、手风琴、AiDraftBar、AnimatedNumber、待办 | 无 | 记录上一帧的 bounds，自己做 FLIP；高度动画先测量内容高再插值；数字滚动用裁剪容器加两层文字 | 中 |
| 8 | 容器查询、`:has()`、视口媒体查询 | §4.9 | 无 | 在 `render` 中按测得宽度分支；`data-mail-wide` 改为由正文视图回传状态 | 低 |
| 9 | 多段渐变与 `background-clip: text` | AI shimmer（5 段、文字裁剪）、欢迎页按钮（2 段） | 线性渐变只支持 2 个色标，不能裁剪到文字 | shimmer：逐字符计算颜色并每帧重排色，或用自定义 shader；2 段渐变可直接用 | 低 |
| 10 | Canvas 2D 欢迎动画（径向渐变、路径阴影模糊、斜切变换、`arcTo`、裁剪、`destination-out` 擦除露出下层应用、`measureText` 逐字排布） | `launchIntro/scene.ts` | `canvas()` 和 `PathBuilder` 可以画路径和描边，没有径向渐变、路径阴影和擦除合成 | 先渲染应用，再在上层画场景，离场时改为对覆盖层做 alpha 渐隐；径向渐变和阴影用预计算纹理或自定义 shader；也可以把整个场景做成视频或序列帧 | 中 |
| 11 | 原生表单控件：`<select>`（原生菜单）、`datetime-local`、`type=number`、checkbox/radio 的 `accent-color`、`<details>`、`<datalist>`、`<dialog>`、`title` 原生 tooltip、校验气泡 | 设置、添加账号、WebDav、稍后、发送确认 | 无 | select 改为自绘下拉或调用原生 `NSMenu`；日期时间自绘选择器；其他全部自绘；`title` 改为统一的 tooltip 组件 | 中 |
| 12 | 第三方组件行为：Radix（碰撞检测、`available-height` 变量、焦点管理、Esc/外部点击关闭、`transform-origin`）、cmdk（指针移动即选中、首项自动选中）、sonner（堆叠、展开、滑动关闭、`richColors`）、react-aria ComboBox/TagGroup | 所有浮层 | 有 `anchored()` 和 `deferred()` 定位原语 | 写一个统一的 Popover/Menu/Tooltip/Toast 层，按本文尺寸和动画参数实现，碰撞时翻转和平移的边距沿用（`collisionPadding` 8/12） | 中 |
| 13 | 彩色 SVG 资源（内嵌 PNG、`<text>`、多段渐变） | 服务商图标 | `svg()` 只按单色遮罩渲染 | 预栅格化为多倍图 PNG | 低 |
| 14 | 自定义滚动条、`overscroll-contain`、程序滚动 | §8.1 | 无内置滚动条 | 自绘滚动条组件（10px 命中区，4/6px 滑块） | 低 |
| 15 | 拖拽区：`data-tauri-drag-region`（含 `"deep"`） | 所有 52px 头部、引导和欢迎页顶部 | 有 `WindowControlArea::Drag` 或 `start_window_move` | 按区域标注，注意头部里的按钮要排除 | 低 |
| 16 | 0.5px 发丝线 | §3.3 | 支持小数像素，1x 屏会被抗锯齿成半透明 1px | 2x 屏直接画 0.5px；1x 屏按 WebView 实际效果（通常取整为 1px）截图比对后决定 | 低 |
| 17 | `filter: brightness(1.05)` | primary 按钮悬停 | 无滤镜 | 预先算好悬停色：`#2563eb` × 1.05 ≈ `#2768f7`，`#3b82f6` × 1.05 ≈ `#3e89ff`（按 sRGB 通道乘 1.05 后截断，需核实） | 低 |
| 18 | `color-mix(in oklab, X N%, transparent)` | 所有 `/N` 修饰 | 无 | 直接按 alpha × N% 预计算 | 低 |

---

## 10. 需要决定「复刻还是修正」的层叠怪癖

这些是现版本真实呈现、但很可能不是设计本意的效果。像素级迁移默认照现状复刻，可以逐条确认：

1. 胶囊按钮（`.waftmail-liquid-pill`）悬停**没有**背景变化（§0.3）。
2. 分段按钮实际 34×31，不是写的 32；删除分段悬停不变红；AI 分段不是强调色。
3. 设置开关滑块可能没有位移动画（§5.6）。
4. cmdk 把列表内容包进一个 sizer div，`Command.List` 上的 `space-y-2` 不起作用，命令面板的分组之间间距为 0（库默认，待核实）。
5. SettingsCard 给每个子元素前插分隔线，渲染为 `null` 的子组件也算，所以会出现双线或卡片底部多一条线；AccountStoragePanel 和 Decision 补分拣行既有 0.5px 分隔线又有自己的 1px 上边框。
6. 首次引导的高亮：内联 `boxShadow` 覆盖了 `ring-[1.5px]`，实际只有 5px accent-soft 光晕，没有 1.5px 描边。
7. HeroUI 的样式表从未引入，收件人字段只有 Tailwind 类生效，建议列表没有出现动画。
8. 添加账号的「探测」按钮高 32，旁边输入框高 36，顶对齐。
9. WebDav 设置和恢复密钥输入框继承了 label 的 500 字重。
10. sonner 默认浅色主题，深色模式下提示条也是浅色（待核实）。
11. ModalDialog 没有退出动画，关闭时立即消失；命令面板、MovePicker、预览框有退出动画。两者不一致。
12. 阅读器工具栏滚动切换用 `transition-all 200ms` 默认曲线；Windows 上只过渡 `border-color`，并且没有玻璃效果。

---

## 11. 待运行时核实清单

下列各项无法从源码确定，建议在三平台各截一组基准图，用于 GPUI 版本做像素比对：

- Tailwind 4.3.5、Radix、cmdk 1.1.1、sonner 2.0.8、motion 14.14.0、react-aria 的默认值（上文标注「库默认」的项）。
- 各平台实际命中的字体，以及 `cv02/03/04/11` 对 SF Pro / YaHei 是否有可见效果。
- `text-autospace` 在当前 macOS WebKit、WebView2、WebKitGTK 版本上是否生效。
- 设置开关滑块是否有位移动画；星标多关键帧弹簧的实际曲线。
- 红绿灯位置：Tauri 的 `trafficLightPosition (16, 28)` 与 GPUI `TitlebarOptions.traffic_light_position` 的坐标含义不同，需要按截图对齐，让红绿灯垂直中心落在 52px 头部的中线上（撰写窗口为 `(16, 20)`）。
- 1x 屏上 0.5px 线的实际渲染。
- `NSVisualEffectMaterial::Sidebar` 在浅色和深色下透过 `--waftmail-sidebar` 后的合成色（随壁纸变化，建议用纯色壁纸取基准）。
- 建议截图覆盖：三栏默认布局（浅/深）、窄窗口、侧栏折叠、列表卡片和紧凑模式（含悬停、选中、多选）、阅读器（单封、多封、滚动后工具栏）、命令面板、设置各页、添加账号、撰写窗口、Flow、首次引导、各类菜单和 tooltip。
