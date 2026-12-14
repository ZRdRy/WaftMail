# 06 原生客户端的跨平台 CI

> 目标：原生 GPUI 客户端（`native/`，可执行文件 `waftmail-native`）在 GitHub Actions 上为 macOS（Apple 芯片、Intel）、Windows x64 和 Linux x64 构建并测试；记录每个平台能构建什么、跑了哪些测试、哪些没过以及原因，以及离 Windows、Linux 与 macOS 同等可用还差什么。
>
> 每条结果都标明来源：
>
> - 【VM】GitHub Actions 托管虚拟机上的运行，附运行链接；
> - 【交叉】只在 macOS 上做的交叉编译检查（`cargo check --target …`，不编译 C 代码，不链接、不运行）；
> - 【本机】开发用 Mac 上的运行；
> - 【未运行】没有在任何机器上运行过。
>
> 本文的数字全部来自下面列出的运行，没有估算。

## 1. 运行记录

| 次 | 提交 | 运行 | 结论 |
| --- | --- | --- | --- |
| 1 | `1f28ee4` | https://github.com/peng2132/WaftMail/actions/runs/49114078088 | Linux 通过；Windows、Apple 芯片在测试步骤失败；Intel 构建时托管机失联 |
| 2 | `99c2b17` | https://github.com/peng2132/WaftMail/actions/runs/49126223163 | 四个平台的非窗口测试全部通过；窗口测试步骤在四个平台都有失败 |
| 3 | `4fbd8cc` | https://github.com/peng2132/WaftMail/actions/runs/49138425577 | Windows 回环邮件测试通过；四个平台都因 WebDAV 半成品失败（第 3 节） |
| 4 | `b59361f` | https://github.com/peng2132/WaftMail/actions/runs/49167095008 | 平台相关的修复全部生效；四个平台都因其他模块新加的、在 macOS 托管机上同样失败的测试而失败（第 3 节） |
| 5 | `5b36d4b` | https://github.com/peng2132/WaftMail/actions/runs/49191048566 | 四个平台的非窗口测试全部通过；窗口测试的失败几乎都是在 Mac 托管机上同样失败的半成品（第 3 节） |
| 6 | `865d09b` | https://github.com/peng2132/WaftMail/actions/runs/49206621589 | Windows 装上 `sqlite3` 后待办、分拣测试通过；四个平台都因同一批新加的单元测试失败（多选动画、引导文案），与平台无关（第 3 节） |
| 7 | `44b191c` | https://github.com/peng2132/WaftMail/actions/runs/49219641218 | 新增的桌面端 Rust 测试在三个平台全部通过；Windows 屏幕调到 1920x1080 后两项已知失败通过；原生任务仍因其他模块新加的测试失败（第 3 节） |
| 8 | `17ba2fa` | https://github.com/peng2132/WaftMail/actions/runs/49231525414 | 四个平台的发布二进制都通过检查；Linux、Windows 的非窗口测试全部通过；macOS 屏幕调到 1920x1080；桌面端测试全部通过；窗口测试的失败来自合并移植和其他模块的半成品（第 3 节） |

## 2. 工作流设计（`.github/workflows/native.yml`）

- **触发**：推送到 `codex/gpui-native-rewrite` 且改动了 `native/**`、`src-tauri/src/**`（`waftmail-core` 直接编译桌面端源码）或工作流本身；或手动 `workflow_dispatch`。同一分支的新推送会取消还在跑的旧运行。不在 `main`、标签或 PR 上运行，不签名、不打包、不发布；`ci.yml`、`release.yml` 没有改动。
- **权限**：`contents: read`。不使用任何密钥。
- **矩阵**（`fail-fast: false`）：

  | 名称 | 镜像 | 目标 | 说明 |
  | --- | --- | --- | --- |
  | macOS (Apple silicon) | `macos-26` | `aarch64-apple-darwin` | 另跑阅读器与 WebKit 的对比 |
  | macOS (Intel) | `macos-26-intel` | `x86_64-apple-darwin` | 同时只跑 2 个编译器（`CARGO_BUILD_JOBS=2`），超时 300 分钟 |
  | Windows (x64) | `windows-2025` | `x86_64-pc-windows-msvc` | 测试用的回环证书颁发机构加入虚拟机的根证书库 |
  | Linux (x64) | `ubuntu-24.04` | `x86_64-unknown-linux-gnu` | 窗口测试在 Xvfb + Openbox 里运行 |

  任务要求的是 `macos-14` 和 `macos-13`。`macos-13` 已经下线；桌面端的 `ci.yml` 用的是 `macos-26` 和 `macos-26-intel`，阅读器测试里记录的 WebKit 数值也来自较新的 macOS，所以这里用同样的两个镜像（见第 7 节）。
- **缓存**：`Swatinem/rust-cache`（工作区 `native -> target`，键 `native-<目标>`，失败时也保存）。动作的版本与桌面端工作流钉在同一提交。
- **步骤**（工作目录 `native`）：
  1. Linux：安装 GPUI 的 X11/Wayland/wgpu 依赖（libxkbcommon、wayland、x11-xcb、vulkan、fontconfig 等）、托盘需要的 GTK 3/AppIndicator/libxdo、Secret Service 用的 D-Bus、OpenSSL，以及 Xvfb、Openbox、Mesa 的软件 Vulkan/OpenGL 驱动和 Noto 字体；打印 Vulkan 设备和 fontconfig 为 `sans-serif`、600 字重、中文、`monospace` 选中的字体。
  1a. Windows：用 `choco install sqlite` 安装 `sqlite3` 命令行工具（有几个窗口测试用它改应用的数据库；macOS 和 Ubuntu 托管机自带）。
  1b. Windows：用 `scripts/ci/windows-display.ps1`（`ChangeDisplaySettings`）把托管机的屏幕从 1024x768 调到 1920x1080，打印显示器提供的分辨率和调整后的结果（不阻塞；只改这台用完即弃的虚拟机）。macOS 上用 `scripts/ci/macos-display.swift` 做同样的事（第 8 次运行起）。
  2. 删掉缓存带回的导出目录（`target/frames`、`target/sanitize`、`target/dark`、`target/compare`）。rust-cache 会保留 `target/` 下的其他目录，但会清空里面的文件，空的 `target/frames` 会被测试当成“导出了，但没有帧”。
  3. `scripts/ci/test-lists.sh check`：窗口测试清单和已知失败清单必须与源码一致（见下）。
  4. `cargo build --release --locked -p waftmail-native`，用 `scripts/ci/check-release-binary.sh` 检查它不带测试功能（第 8 节），再上传可执行文件（保留 3 天）。
  5. **非窗口测试**（阻塞）：`waftmail-core`、`waftmail-mail-html`、`waftmail-mail-view`、`waftmail-remote-images`、`waftmail-rich-text`、`waftmail-native`、`waftmail-keychain`、`waftmail-dirs` 的全部测试，`-- --exact` 加上窗口测试和本平台已知失败的 `--skip`。步骤开头打印它留下的每个测试。
  6. **窗口测试**（阻塞）：`scripts/ci/window-tests.txt` 列出的、会启动应用窗口的测试（`apps/waftmail/tests` 里用到 `CARGO_BIN_EXE_waftmail-native` 的全部测试），减去本平台的已知失败。Linux 上在 `scripts/ci/x11-session.sh`（Xvfb 1440x960、D-Bus 会话、Openbox）里跑。结果表写进运行摘要。
  7. **已知失败**（不阻塞）：`scripts/ci/known-failures.txt` 里本平台的每个测试单独运行一次，摘要里写明“仍失败”还是“已通过，应从清单移除”。这些测试每次推送都会运行，并没有被跳过。
  8. **截图**（不阻塞）：用 `--data-dir <临时目录> --seed` 启动应用三次（主窗口、`--demo palette-command`、`--theme dark --lang en`），截窗口和整个屏幕，上传（保留 7 天）。
  9. macOS：用本机 WebKit 重新记录 `crates/mail-html/tests/webkit-boxes` 的元素盒子（只改运行目录里的副本），再跑 `webkit_boxes`（不阻塞）。
  10. Apple 芯片：Playwright WebKit 导出 81 个阅读器样本，用系统 WebKit 和原生阅读器分别绘制后逐个比较（不阻塞），结果表写进运行摘要并上传 `summary.*.jsonl`。
- **桌面端 Rust 测试**（另一个任务 `desktop`，从第 7 次运行起）：`waftmail-core` 直接编译 `src-tauri/src`，所以这个分支也改了桌面端的后端代码。桌面端自己的 `cargo test --locked`（`src-tauri`）会以桌面端的服务名 `app.waftmail.desktop` 在系统凭据库里存取临时密钥，因此只在用完即弃的托管机上运行，不在开发机上运行。设置照抄 `ci.yml`：先 `pnpm build` 生成 `dist/`（`tauri::generate_context!` 要嵌入它），再运行全部测试，然后在隔离的钥匙串（macOS）、Windows 凭据库、`dbus-run-session` 里的 gnome-keyring（Linux）中运行带 `--ignored` 的凭据测试。平台：Apple 芯片 `macos-26`、`windows-2025`、`ubuntu-22.04`（与 `ci.yml` 相同）。触发路径因此从 `src-tauri/src/**` 扩大到 `src-tauri/**`。
- **测试清单的规则**：
  - 不静默跳过任何测试。`--skip` 只来自两个有说明的清单；`check` 子命令在清单漏掉一个窗口测试、或清单里的测试已不存在时让构建失败。
  - `window-tests.txt`：会打开窗口的测试，单独成一步运行。
  - `known-failures.txt`：按平台列出在托管机上失败的测试，每条写明运行里看到的现象、原因是否查明。

## 3. 各平台结果

### 第 8 次运行（`17ba2fa`）【VM】

https://github.com/peng2132/WaftMail/actions/runs/49231525414

这次提交带着 `main` 的合并（0.4.8：仅收信账号、把已发送邮件再次编辑为新邮件、文档粘贴和拖放、决策设置的初始化），以及发布二进制的检查（第 8 节）和 macOS 屏幕调整。

| 平台 | 任务 | 用时 | 构建 | 发布二进制检查 | 非窗口测试 | 窗口测试 | 已知失败 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Linux x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49231525414/job/151456362739) | 18 分 30 秒 | 通过（5 分 3 秒） | 通过 | **809 通过，0 失败**，13 忽略 | 31 通过，3 失败 | 2 个仍失败 |
| Windows x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49231525414/job/151456362796) | 32 分 26 秒 | 通过（11 分 31 秒） | 通过 | **809 通过，0 失败**，12 忽略 | 31 通过，4 失败 | 1 个通过 |
| macOS Apple 芯片 | [job](https://github.com/peng2132/WaftMail/actions/runs/49231525414/job/151456362759) | 38 分 4 秒 | 通过（5 分 46 秒） | 通过 | 837 通过，1 失败，12 忽略 | 40 通过，3 失败 | 3 个仍失败，1 个通过 |
| macOS Intel | [job](https://github.com/peng2132/WaftMail/actions/runs/49231525414/job/151456362589) | 69 分 14 秒 | 通过（20 分 22 秒） | 通过 | 837 通过，1 失败，12 忽略 | 39 通过，4 失败 | 2 个仍失败，2 个通过 |

桌面端 Rust 测试（`desktop` 任务）：

| 平台 | 任务 | 用时 | 全部测试 | 凭据库测试（`--ignored`） |
| --- | --- | --- | --- | --- |
| Linux x64（`ubuntu-22.04`） | [job](https://github.com/peng2132/WaftMail/actions/runs/49231525414/job/151456362721) | 2 分 10 秒 | **372 通过，0 失败**，16 忽略 | gnome-keyring：3 通过 |
| Windows x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49231525414/job/151456362187) | 2 分 43 秒 | **374 通过，0 失败**，15 忽略 | Windows 凭据库：2 通过 |
| macOS Apple 芯片 | [job](https://github.com/peng2132/WaftMail/actions/runs/49231525414/job/151456362840) | 3 分 21 秒 | **382 通过，0 失败**，15 忽略 | 隔离的钥匙串：2 通过 |

- **发布二进制检查**：四个平台在构建后都输出 “ok: target/release/waftmail-native[.exe] has none of the test-only features”。
- **macOS 屏幕调大生效**：Apple 芯片的显示器提供 640x480 到 1920x1080 的分辨率；调整前 1024x768，`CGConfigureDisplayWithDisplayMode` 返回 0，调整后 1920x1080。Intel 托管机本来就是 1920x1080（“already at least 1920x1080”），没有改动。恢复窗口位置的测试在两台 Mac 上仍失败，但 Apple 芯片上的原因变了：屏幕够大以后窗口打开在 “320 107 1280 821”，与 Intel（“320 101 1280 821”）一样比要的 1280x820 高 1 点。这是应用在 macOS 上的差别，不是屏幕问题，已转给负责人。
- **Windows**：屏幕再次从 1024x768 调到 1920x1080。`reader_export_e2e` 通过（规范路径的修正生效）。已知失败 `mail_keeps_syncing_in_the_background_and_the_app_idles` 第一次通过，按规则从 Windows 清单移除；如果再失败就加回去。
- **Linux**：`security_e2e` 通过（发件域名图标不再连网）。两个已知失败（Openbox 下的窗口位置、关窗后在后台收信）仍失败，现象与第 3 到 7 次运行相同。
- **第 7 次运行的失败已修好**：繁体 “完成”、`ai_reply_settings_e2e`（全部平台）；`first_run_e2e`、`system_e2e` 的 `a_send_goes_out…`（Mac）。
- 新的失败（其他模块的半成品或合并移植，已转给负责人）：
  - `compose_e2e`（全部平台）：`Keystroke::parse("secondary-enter")` 在没有指定系统时不接受 `secondary-`（gpui `keystroke.rs`），在 Linux 和 Mac 上报 “InvalidKeystrokeError”。工作区里已经改成 macOS 用 `cmd-enter`、其他系统用 `ctrl-enter`。Windows 上更早失败：回复并归档后原邮件既不在收件箱也不在归档里（“the archive did not reach the server: 0 waiting, inbox [], archive ["Re: Budget question"]”），第 7 次运行时 Windows 上通过，原因未查明。
  - `edit_as_new_e2e`（全部平台，合并带来的新测试）：“no 正在准备原附件… while the file is staged”。
  - `triage_e2e`（Linux、Windows；Mac 上通过）：在阅读器里去掉 “待回复” 后，列表显示对了，但分拣记录仍是模型的判断（“model|people|0.92”），测试要的是用户的判断（“user|people|0.0”）。
  - `security_e2e`（Windows）：比第 7 次走得更远，在第二次移入垃圾邮件后提示 8 秒还没消失。
  - 只在 Mac 上（两台都失败）：`text_wrap_webkit`（8944 处换行里 300 处与 WebKit 不同，第 7 次是 3326 处里 12 处）、`calendar_e2e`（“timed out waiting for the 22nd chosen”）；Intel 上还有 `text_menu_e2e`（“did not finish in 90s”，与第 7 次相同）。
    - `text_wrap_webkit` 的原因：约 270 处来自运行环境。macos-26 镜像的系统 WebKit 早于开发机 macOS 27 上的 625.1.29，缺两处换行修正：625.1.14 的行首禁则（257 处 1px 的 break-all，例如 en "a’" WebKit 是 [1]，开发机上是 []）和 625.1.21 的引号分类（约 13 处，例如 "Q ’中"、"Q ”@"、"Q )“"）。其余约 30 处与开发机上的相同，是正在修的换行问题。
    - 决定：原生在所有系统上都用 625.1.21 及以后的规则，不按系统版本切换。较老的 macOS 上 break-all 与引号处的换行按新规则，是**已接受的差异**（见 01 清单 8.2“界面文字换行”）。测试读系统 WebKit 的版本：625.1.21 及以后必须逐处相同；更老时，能用这两处修正解释的情形单独列出并计数，其他差异照常失败。
- Mac 的已知失败：`plain_text_translation_e2e` 在两台 Mac 上都通过，已从清单移除。`reader_ai_e2e` 在 Intel 上通过，在 Apple 芯片上仍失败（标记数 0，应为 1），清单按系统分，所以保留。`webkit_boxes` 仍失败。
- **阅读器样本比较**：合并带来一个新样本 `fixture-25-long-tokens-and-links-en`（浅色 12.505%、深色 13.547%，原生高 17px），样本数从 81 变成 82。其余 80 个比较过的样本的数字与第 7 次运行逐个相同（对比两次的 `summary.*.jsonl`）。

  | 主题 | 样本 | 比较了 | 差异 < 1% | 最大 % | 平均 % | 没比较 |
  | --- | --- | --- | --- | --- | --- | --- |
  | 浅色 | 82 | 81 | 4 | 35.190 | 7.861 | 1 |
  | 深色 | 82 | 81 | 4 | 22.113 | 6.900 | 1 |

### 第 7 次运行（`44b191c`）【VM】

https://github.com/peng2132/WaftMail/actions/runs/49219641218

这次提交第一次包括了 `src-tauri` 的改动（第 7 节第 10 条），也第一次运行桌面端的 Rust 测试。

| 平台 | 任务 | 用时 | 构建 | 非窗口测试 | 窗口测试 | 已知失败 |
| --- | --- | --- | --- | --- | --- | --- |
| Linux x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49219641218/job/151418070839) | 22 分钟 | 通过（10 分 7 秒） | 794 通过，1 失败，13 忽略 | 30 通过，2 失败 | 2 个仍失败，1 个通过 |
| Windows x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49219641218/job/151418070861) | 29 分钟 | 通过（9 分 6 秒） | 794 通过，1 失败，12 忽略 | 29 通过，3 失败 | 1 个仍失败，2 个通过 |
| macOS Apple 芯片 | [job](https://github.com/peng2132/WaftMail/actions/runs/49219641218/job/151418070821) | 38 分钟 | 通过（5 分 26 秒） | 822 通过，2 失败，12 忽略 | 37 通过，5 失败 | 4 个仍失败 |
| macOS Intel | [job](https://github.com/peng2132/WaftMail/actions/runs/49219641218/job/151418070747) | 76 分钟 | 通过（18 分 13 秒） | 822 通过，2 失败，12 忽略 | 36 通过，6 失败 | 2 个仍失败，2 个通过 |

桌面端 Rust 测试（`desktop` 任务，`src-tauri` 的 `cargo test --locked`）：

| 平台 | 任务 | 用时 | 全部测试 | 凭据库测试（`--ignored`） |
| --- | --- | --- | --- | --- |
| Linux x64（`ubuntu-22.04`） | [job](https://github.com/peng2132/WaftMail/actions/runs/49219641218/job/151418070749) | 4 分 32 秒 | **369 通过，0 失败**，16 忽略 | gnome-keyring：3 通过 |
| Windows x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49219641218/job/151418070577) | 5 分 3 秒 | **371 通过，0 失败**，15 忽略 | Windows 凭据库：2 通过 |
| macOS Apple 芯片 | [job](https://github.com/peng2132/WaftMail/actions/runs/49219641218/job/151418071048) | 6 分 21 秒 | **379 通过，0 失败**，15 忽略 | 隔离的钥匙串：2 通过 |

- **Windows 屏幕调大生效**：显示器提供 640x480 到 1920x1080 的分辨率；调整前 1024x768，`ChangeDisplaySettings` 返回 0，调整后 1920x1080。`multiselect_e2e` 在 Windows 上通过；已知失败里的 `the_window_opens_where_it_was_on_a_screen_that_is_there` 也通过了。
- **Windows 关窗后隐藏**：`closing_the_window_keeps_waft_running_and_the_dock_brings_it_back` 在 Windows 上通过（“background hidden true”）。`mail_keeps_syncing_in_the_background_and_the_app_idles` 仍失败，但走得更远了：隐藏后来了新邮件，60 秒内没有提示（“new mail was not announced”）。
- **Linux 的 `mark_read_e2e` 通过**：这次提交带着同步修复，测试在 Linux 上通过，已从已知失败清单移除。
- 第 5、6 次运行四个平台都失败的 `reader_find_e2e`、多选和引导的单元测试，这次都通过了（查找功能的接线这次一起提交了）。
- 四个平台都失败、与平台无关的（其他模块的半成品，已转给负责人）：
  - 单元测试 `app::flow::tests::every_text_is_translated`（繁体 “完成” 与简体相同）；
  - `ai_reply_settings_e2e`（“typed: stored none”）；
  - `security_e2e`：应用在安全检查的测试里连了发件人的网站（“CONNECT example.test:443”“GET http://example.test/”），测试只允许 DNS over HTTPS 和 AI 两个地址。看起来是新加的发件域名图标在取网站图标。
- 只在 Mac 上失败的（两台 Mac 都失败，其他模块的半成品，已转给负责人）：`text_wrap_webkit`（3326 处换行里有 12 处与 WebKit 不同）、`calendar_e2e`（“no word from the app”）、`first_run_e2e`（“after a key: hurried false, button true”）、`system_e2e` 的 `a_send_goes_out_while_the_window_is_away_and_is_told_once`；Intel 上还有 `text_menu_e2e`（“did not finish in 90s”）。
- Mac 的已知失败：`plain_text_translation_e2e` 和 `reader_ai_e2e` 在 Intel 上通过、在 Apple 芯片上仍失败，所以保留；恢复窗口位置在 Intel 上仍是 “320 101 1280 821”（高了 1 点），在 Apple 芯片上是屏幕太小（“0 31 1024 674”）。
- **Windows 上 `reader_export_e2e`**：应用里的检查这次全部通过（“复制源码”的 CRLF 修正生效），但测试外层比较路径时失败：应用报告的是规范路径 `\\?\D:\…\downloads`，测试拼的是 `D:\…\reader-export-e2e/downloads`。测试改为在 Windows 上先 `canonicalize` 再比较（第 4 节）。
- 阅读器样本比较的数字与第 3 到 6 次运行完全相同。

### 第 6 次运行（`865d09b`）【VM】

https://github.com/peng2132/WaftMail/actions/runs/49206621589

| 平台 | 任务 | 用时 | 构建 | 非窗口测试 | 窗口测试 | 已知失败 |
| --- | --- | --- | --- | --- | --- | --- |
| Linux x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49206621589/job/151376389151) | 18 分钟 | 通过（4 分 37 秒） | 731 通过，4 失败，11 忽略 | 25 通过，1 失败 | 2 个仍失败，1 个通过 |
| Windows x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49206621589/job/151376389291) | 27 分钟 | 通过（8 分 44 秒） | 731 通过，4 失败，10 忽略 | 23 通过，3 失败 | 3 个仍失败 |
| macOS Apple 芯片 | [job](https://github.com/peng2132/WaftMail/actions/runs/49206621589/job/151376389368) | 48 分钟 | 通过（7 分 10 秒） | 759 通过，5 失败，10 忽略 | 29 通过，4 失败 | 4 个仍失败 |
| macOS Intel | [job](https://github.com/peng2132/WaftMail/actions/runs/49206621589/job/151376388831) | 51 分钟 | 通过（17 分 50 秒） | 759 通过，5 失败，10 忽略 | 30 通过，3 失败 | 2 个仍失败，2 个通过 |

- **Windows 的 `sqlite3` 生效**：`choco install sqlite` 装上 3.55.0；`todos_e2e`、`triage_e2e` 在 Windows 上通过，日志里不再有 “program not found”。
- 四个平台都失败、与平台无关的（其他模块的半成品，已转给负责人）：
  - 单元测试 `app::multiselect::tests` 的两项（等待 “600ms”）；
  - 单元测试 `app::tour::tests` 的两项（繁体 “下一步” 与简体相同；“按 ” 后的空格被拆成单独一段）；
  - `reader_find_e2e`（“translated: 4 matches left”）。
- 只在 Mac 上失败的，也转给了负责人：
  - `system_font_language`（两台 Mac，“60 widths differ from WebKit's”，例如日文界面下 11px 的 “·”）；
  - `the_hidden_window_lets_its_surfaces_go_and_comes_back_whole`（两台 Mac；源码里这个测试已经改名）；
  - `list_paging_e2e`（两台 Mac，“stale page: dropped 10 → 10”；第 4、5 次运行在 Mac 上通过，第 2、3 次运行也有类似失败）；
  - `triage_e2e`（只有 Apple 芯片，“timed out waiting for: the new mail sorted”）。
- 平台相关的两项：
  - **Windows 上 `multiselect_e2e` 的 1280 宽布局**：测试把窗口设成 1280 点宽，Windows 托管机的屏幕只有 1024x768，窗口实际只有 1028 宽（“at 1280px: Layout { width: 1028.0, … }”），所以 “搜索 ⌘K” 显示成图标。Linux（1440x960）和两台 Mac 上通过。没有列为已知失败，而是从下一次运行起先把 Windows 托管机的屏幕调到 1920x1080（第 2 节第 1b 步）；多选那边也让测试按窗口实际得到的宽度检查。
  - **Windows 上 `reader_export_e2e` 的 “复制源码”**：剪贴板里是 CRLF 换行的导出正文（Windows 应用都这样期待），而 gpui 的 Windows 后端读剪贴板时把 CRLF 换成 LF（`gpui_platform_windows/src/clipboard.rs`）。测试在 Windows 上改为与换成 LF 的导出正文比较，macOS 和 Linux 的比较不变。
- 已知失败清单：
  - Linux 的 `mark_read_e2e` 这次通过了。但同步代码的修复还没有推送（第 6 次运行用的是修复之前的代码），说明这个竞争并不是每次都出现，所以这一条暂时保留，等修复推送、运行通过后再去掉。
  - `plain_text_translation_e2e` 和 `reader_ai_e2e` 在 Intel 上通过、在 Apple 芯片上仍失败。清单按操作系统而不是芯片区分，所以这两条保留。
- 阅读器样本比较与第 3 到 5 次运行的数字完全相同（浅色、深色都是 81 个样本中比较了 80 个，4 个差异低于 1%，平均 7.803% / 6.816%，最大 35.190% / 22.113%）。

### 第 5 次运行（`5b36d4b`）【VM】

https://github.com/peng2132/WaftMail/actions/runs/49191048566

| 平台 | 任务 | 用时 | 构建 | 非窗口测试 | 窗口测试 | 已知失败 |
| --- | --- | --- | --- | --- | --- | --- |
| Linux x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49191048566/job/151326031391) | 22 分钟 | 通过（5 分 41 秒） | **728 通过，0 失败**，11 忽略 | 20 通过，6 失败 | 2 个仍失败 |
| Windows x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49191048566/job/151326031321) | 30 分钟 | 通过（8 分 56 秒） | **728 通过，0 失败**，10 忽略 | 18 通过，7 失败 | 3 个仍失败 |
| macOS Apple 芯片 | [job](https://github.com/peng2132/WaftMail/actions/runs/49191048566/job/151326031010) | 59 分钟 | 通过（10 分 28 秒） | **755 通过，0 失败**，10 忽略 | 26 通过，6 失败 | 4 个仍失败 |
| macOS Intel | [job](https://github.com/peng2132/WaftMail/actions/runs/49191048566/job/151326031372) | 50 分钟 | 通过（13 分 52 秒） | **755 通过，0 失败**，10 忽略 | 26 通过，6 失败 | 3 个仍失败，1 个通过 |

- `native/.gitattributes` 生效：Windows 上 `security::demo` 一项通过，Windows 的非窗口测试全部通过。
- 窗口测试的失败几乎都是其他模块新加、在两台 Mac 托管机上同样失败的测试，与平台无关，已转给负责人：
  - `multiselect_e2e`；
  - `reader_find_e2e`（“timed out”）；
  - `todos_e2e`（多出一条“新增 2 项待办”）；
  - `webdav_settings_e2e`（“offset=-0.00”，负零）；
  - `update_e2e`（Mac 和 Windows）；
  - `reader_ai_e2e`（自定义语气的取值）；
  - Mac 上的 `the_hidden_window_lets_its_surfaces_go_and_comes_back_whole`。
- 平台相关的两项：
  - **Windows 托管机没有 `sqlite3` 命令行工具**，`todos_e2e`、`triage_e2e` 和 `system_e2e` 的一项调用它时报 “program not found”。下一次运行起，Windows 任务先用 `choco install sqlite` 安装。
  - **`mark_read_e2e` 只在 Linux 上失败**（第 4、5 次运行；第 2、3 次运行通过）：服务器收下了全部改动之后，等“统一收件箱再次全部已读”超时。原因已经查明，是共享同步代码里的竞争：如果一次同步在“全部已读”推送之前就开始了，它会用服务器上旧的已读标记覆盖本地的，要等下一次 60 秒轮询才恢复。列表那边正在修，期间列为 Linux 的已知失败。
- 阅读器样本比较与第 3、4 次运行的数字完全相同。

### 第 4 次运行（`b59361f`）【VM】

https://github.com/peng2132/WaftMail/actions/runs/49167095008

| 平台 | 任务 | 用时 | 构建 | 非窗口测试 | 窗口测试 | 已知失败 |
| --- | --- | --- | --- | --- | --- | --- |
| Linux x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49167095008/job/151249048741) | 18 分钟 | 通过（4 分 49 秒） | 678 通过，2 失败，11 忽略 | 14 通过，8 失败 | 2 个仍失败 |
| Windows x64 | [job](https://github.com/peng2132/WaftMail/actions/runs/49167095008/job/151249048499) | 30 分钟 | 通过（10 分 14 秒） | 676 通过，3 失败，10 忽略 | 13 通过，8 失败 | 3 个仍失败，1 个通过 |
| macOS Apple 芯片 | [job](https://github.com/peng2132/WaftMail/actions/runs/49167095008/job/151249048711) | 44 分钟 | 通过（9 分 29 秒） | 697 通过，2 失败，10 忽略 | 18 通过，7 失败 | 4 个仍失败，1 个通过 |
| macOS Intel | [job](https://github.com/peng2132/WaftMail/actions/runs/49167095008/job/151249048670) | 95 分钟 | 通过（32 分 13 秒，`-j2`） | 696 通过，3 失败，10 忽略 | 18 通过，7 失败 | 2 个仍失败，3 个通过 |

上一轮针对平台的修复，这一轮都确认生效了：

- Windows 的 `mail_e2e` 通过（不受信任的颁发机构已经分开）；
- Windows 的 `webdav_e2e` 密码备份测试通过（WebDAV 那边改成按桌面端的方式存密码）；
- `reader_frames_match_the_exported_frames` 在 Apple 芯片上通过（缓存带回的空目录已删除）；
- `list_paging_e2e` 在两台 Mac 上都通过。

已从已知失败清单里移出的，都是在运行里确认通过的。

失败的测试几乎都是这几个小时里其他模块新加的测试。它们在 macOS 托管机上也失败，所以和平台无关，已经转给各自的负责人：

- `flow_e2e`、`multiselect_e2e`：测试辅助代码在实体更新里派发按键，窗口脏的时候会重入绘制，报“cannot update WaftApp while it is already being updated”；
- `reader_keys_e2e`：“⌘A selected nothing”；
- macOS 上的 `the_edit_menu_is_enabled_as_webkit_enables_it`：同样是没有选区；
- `security_e2e`；
- `startup_e2e` 的损坏数据库一项：数据目录里多出 `native-instance*`；
- `the_permission_rows_buttons_ask_and_open_the_settings`；
- 单元测试 `ai_reply::tests::the_starting_tone_is_the_default_while_it_exists` 和 `toast::tests::spinner_fades_as_sonner_spin`。

只在部分平台出现的失败：

| 测试 | 平台 | 现象 | 原因 |
| --- | --- | --- | --- |
| `security::demo::tests::the_fixture_is_the_rules_verdicts` | Windows | 夹具 JSON 带 CRLF | Windows 默认按 CRLF 检出。已加 `native/.gitattributes`（`eol=lf`，`vendor/` 保持原样），第 5 次运行确认通过 |
| `startup_e2e::a_data_directory_that_cannot_be_made_shows_where_it_failed` | Windows | 期望 “Not a directory (os error 20)”，Windows 给的是 “(os error 183)” | 测试写死了 Unix 的错误文字，已告知负责人 |
| `accounts_app_e2e::ways_in_storage_and_review` | Linux、Windows | 分别在“清理附件缓存”和“去处理”两步超时 | 没查明，已告知负责人 |
| `mark_read_e2e` | Linux | “timed out waiting for the unified Inbox read again” | 同步代码里的竞争（见第 5 次运行）；第 2、3 次运行在 Linux 上通过，第 5 次运行再次失败 |
| `remote-images` 的 `bodies_asking_for_the_same_picture_at_once_share_one_download` | Intel | 下载了 2 次，应为 1 次 | 没查明 |

阅读器样本比较（Apple 芯片）的结果与第 3 次运行完全相同（表格见下）。Linux 的字体（第 4 次运行新加的输出）：`sans-serif` 是 Noto Sans Regular，600 字重是 Noto Sans **Bold**，中文是 Noto Sans CJK SC，`monospace` 是 DejaVu Sans Mono。

### 第 3 次运行（`4fbd8cc`）

下表是第 3 次运行（`4fbd8cc`，https://github.com/peng2132/WaftMail/actions/runs/49138425577）的结果，全部【VM】。“非窗口测试”“窗口测试”“已知失败”分别是第 2 节的第 5、6、7 步。四个平台的失败里有两项相同，都与平台无关：

- `app::settings::webdav::tests::every_text_of_the_card_is_the_apps_in_six_languages`：报“the native card doesn't show "连接 WebDAV"”；
- `webdav_settings_e2e::the_webdav_card_connects_syncs_and_disconnects_through_its_own_buttons`。

这两项是 WebDAV 卡片当时的半成品：React 端 `WebDavSettings.tsx:267` 的 `uiText("连接 WebDAV")` 在原生卡片里还没有，这个测试只比较源码文本，在任何机器上结果都一样。另外 Apple 芯片上的 `reader_frames_match_the_exported_frames` 失败，原因是缓存带回了上次运行的空 `target/frames` 目录，属于工作流问题，见第 4 节。

#### Linux x64（`ubuntu-24.04`，Mesa llvmpipe / lavapipe）【VM】

任务：https://github.com/peng2132/WaftMail/actions/runs/49138425577/job/151157480907 ，用时 12 分钟。

| 项目 | 结果 |
| --- | --- |
| 构建 `cargo build --release -p waftmail-native` | 通过，3 分 22 秒（有缓存） |
| 非窗口测试（47 个测试程序） | 604 通过，1 失败（WebDAV 文本，见上），11 忽略 |
| 窗口测试（Xvfb + Openbox） | 9 通过，2 失败：`the_window_opens_where_it_was_on_a_screen_that_is_there`（Openbox 自己摆放窗口，见第 6 节），WebDAV 卡片 |
| 已知失败 | `mail_keeps_syncing_in_the_background_and_the_app_idles` 仍失败；`list_paging_e2e`、`compose_e2e`、`new_mail_is_announced_only_in_the_background_and_a_click_opens_it` 已通过，已移出清单 |
| 截图 | 主窗口、命令面板、深色英文三张，带 Openbox 标题栏（第 5 节） |
| 只在 macOS 上编译的窗口测试，没有运行 | `the_main_menu_is_the_shipping_apps`、`the_sign_in_notch_is_laid_out_as_notch_m_lays_it_out`、`the_menu_bar_item_shows_the_unread_count_and_the_dock_icon_follows_the_window` |

`closing_the_window_keeps_waft_running_and_the_dock_brings_it_back` 在 Linux 上通过，但它在 Linux 上什么也不检查：测试按桌面端的默认值，在 Linux 上直接返回。

#### Windows x64（`windows-2025`，镜像 `windows-2025-vs2026` 20261207.335.1）【VM】

任务：https://github.com/peng2132/WaftMail/actions/runs/49138425577/job/151157480983 ，用时 29 分钟。

| 项目 | 结果 |
| --- | --- |
| 构建 | 通过，10 分 05 秒 |
| 非窗口测试（47 个测试程序） | 602 通过，1 失败（WebDAV 文本），10 忽略 |
| 窗口测试 | 4 通过，1 失败（WebDAV 卡片） |
| 已知失败 | 测试证书颁发机构加进虚拟机根证书库后，原来报“无法验证 IMAP 服务器的证书”的 `mail_app_e2e`、`mark_read_e2e`、`plain_text_translation_e2e`、`reader_ai_e2e`、`remote_images_e2e` 全部通过，`list_paging_e2e`、`compose_e2e` 也通过，都已移出清单。仍失败的 5 个见下 |
| 截图 | 三张，系统标题栏、不透明窗口（第 5 节） |

仍失败的 5 个：

- `mail_e2e::mail_end_to_end_against_loopback_servers`：测试第二次用 `TestTls::new()` 造了一个“不受信任”的颁发机构，在 Windows 上它也被加进了根证书库，于是本该被拒的连接通过了。现在改用 `TestTls::untrusted()`，见第 4 节。
- `webdav_e2e::a_mail_password_backup_opens_on_the_other_computer_with_its_recovery_key`：测试把邮箱密码存进钥匙串，但 Windows 上桌面端的代码从 DPAPI 文件里读密码，读不到，报“所选邮箱需要先登录”。这是测试的写法与 Windows 存储方式不一致，不是同步代码的问题。
- `system_e2e::closing_the_window_keeps_waft_running_and_the_dock_brings_it_back`：关窗后窗口仍在屏幕上（“shown true”）。
- `system_e2e::mail_keeps_syncing_in_the_background_and_the_app_idles`：报“background hidden false”，原因同上。
- `system_e2e::the_window_opens_where_it_was_on_a_screen_that_is_there`：托管机屏幕只有 1024x768，系统把 1280x820 的窗口缩成“0 0 1024 720”。

#### macOS Apple 芯片（`macos-26`，Apple Paravirtual device）【VM】

任务：https://github.com/peng2132/WaftMail/actions/runs/49138425577/job/151157480893 ，用时 45 分钟。

| 项目 | 结果 |
| --- | --- |
| 构建 | 通过，9 分 09 秒 |
| 非窗口测试 | 622 通过，2 失败（WebDAV 文本；`reader_frames_match_the_exported_frames`，原因是缓存带回的空目录），10 忽略 |
| 窗口测试 | 12 通过，1 失败（WebDAV 卡片） |
| 已知失败 | `list_paging_e2e`、`compose_e2e` 通过；`plain_text_translation_e2e`（“the original did not come back as it was”）、`reader_ai_e2e`（标记数 1，应为 2）、`webkit_boxes`、窗口位置（“0 31 1024 674”）仍失败 |
| 截图 | 三张，窗口被限制在 1024x674 |
| 用托管机自己的 WebKit 重新记录元素盒子 | 仍不一致：`anonymous-tables` 的 `<body>` 原生 306.3px，WebKit 299.5px |
| 81 个阅读器样本与系统 WebKit 比较（1x） | 见下 |

阅读器样本比较（每个样本单独绘制，结果在运行摘要和 `reader-compare-aarch64-apple-darwin` 构件里）：

| 主题 | 样本 | 比较了 | 差异 < 1% | < 5% | < 10% | 中位数 | 平均 | 最大 | 未比较 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| light | 81 | 80 | 4 | 33 | 57 | 6.378% | 7.803% | 35.190%（`corpus-translucent-ladder`） | 1 |
| dark | 81 | 80 | 4 | 38 | 61 | 5.327% | 6.816% | 22.113%（`corpus-zebra-table`） | 1 |

- 没比较的那个样本是 `corpus-beyond-4000-elements`：它有 18759px 高，超过托管机虚拟 GPU 16384px 的纹理上限，原生截图工具中止。
- 80 个样本里有 78 个原生绘制得比 WebKit 高，1 个一样高（`corpus-empty`），1 个矮 7px（`corpus-random-2`）（例如 `corpus-declares-a-dark-scheme` 45px 对 44px，`corpus-translucent-ladder` 7181px 对 6996px）。这与元素盒子的差别方向一致：在这台托管机上，原生的行高比系统 WebKit 大。原因还没查明。这台 Mac 的系统和字体与开发机不同，开发机上的比较结果不能用来推断这里的结果。

#### macOS Intel（`macos-26-intel`）【VM】

任务：https://github.com/peng2132/WaftMail/actions/runs/49138425577/job/151157480778 ，用时 45 分钟。

| 项目 | 结果 |
| --- | --- |
| 构建 | 通过，19 分 02 秒（`CARGO_BUILD_JOBS=2`） |
| 非窗口测试 | 623 通过，1 失败（WebDAV 文本），10 忽略 |
| 窗口测试 | 12 通过，1 失败（WebDAV 卡片） |
| 已知失败 | `compose_e2e`、`plain_text_translation_e2e`、`reader_ai_e2e` 通过；`list_paging_e2e`（“stale scope: dropped 9 → 9”）、`webkit_boxes`、窗口位置仍失败。窗口位置这里报“320 101 1280 821”：这台托管机的屏幕更大，但窗口比要求的高 1 点 |
| 截图 | 三张，1280x821 |
| 用托管机 WebKit 记录元素盒子 | 与 Apple 芯片相同，仍不一致 |
| 阅读器样本比较 | 没有运行，只在 Apple 芯片上跑 |

## 4. 为 Windows 和 Linux 做的改动

- **Windows 后端与 Linux 渲染器能编译**【VM】：仓库内修改过的 gpui 给 `FontRun` 加了 `letter_spacing`，crates.io 上的 `gpui_platform_windows` 和 `gpui_renderer_wgpu` 0.3.0 构造 `FontRun` 时没有这个字段，编译失败。两者已放进 `native/vendor/` 并补上字段（`vendor/WAFTMAIL-PATCHES.md` 有说明），绘制内容没有其他改动。
- **Linux 真正打开窗口**【VM】：`gpui_platform` 不开 `x11`/`wayland` 特性时 Linux 后端没有显示服务器，永远不会开窗。`apps/waftmail/Cargo.toml` 在 Linux 上打开这两个特性（和 Zed 一样：有 `WAYLAND_DISPLAY` 用 Wayland，否则 X11）。
- **窗口外观对齐桌面端在该平台的样子**【VM 截图】：桌面端在 Windows、Linux 上窗口不透明（`src-tauri/src/lib.rs` 里 `transparent = false`）、使用系统标题栏。原生版在这两个平台：
  - 窗口不透明（相当于 `--backdrop`），不再请求模糊的透明窗口；
  - 使用系统标题栏（`appears_transparent` 只在 macOS 为真），主窗口和写信窗口都是；
  - 颜色取桌面端该平台的值（`theme.rs` 的 `for_platform`）：Windows 侧栏、列表、阅读区和窗口底色都是 `windowsPalette.json` 的窗口表面色（浅色 `rgb(248,249,251)`，深色 `rgb(23,24,28)`），选中行 `#eaf0fc` / `#22242c`；Linux 侧栏 `#eff1f5` / `#1d1f24`，窗口底色是 `--waftmail-bg`。
  - macOS 不变：这些改动在 macOS 上编译出的可执行文件与改动前**逐字节相同**【本机】（同一源码树，改动前后各构建一次，sha256 都是 `f1a5f34b…7313`；为排除行号变化，比较时去掉了新增的注释行）。
- **Windows 上邮件代码可以启动**【VM】：桌面端在 Windows 上把账号密码和 OAuth 令牌存成 DPAPI 加密文件，路径是 `dirs::data_local_dir()\app.waftmail.desktop\account-secrets`（`credentials/windows_store.rs`）。原生版原样编译这份代码，所以以前 `Core::start_mail` 在 Windows 上直接拒绝，而 WebDAV 账号同步那条路径会写进桌面端的目录。新的 `crates/waftmail-dirs` 作为 `dirs` 提供给 core，`data_local_dir()` 按本进程选定的凭据存储回答：
  - 内存存储（默认，测试都用它）：本进程自己的临时目录；
  - `--keychain native-dev`：`%LOCALAPPDATA%\app.waftmail.native-dev` 下面；
  - 只有显式选择桌面端的服务名时才是 `%LOCALAPPDATA%` 本身（目前没有代码这样用）。
  `start_mail` 的拒绝已去掉。第 2 次运行里 `service::tests::oauth_sign_in_opens_the_page_and_reads_the_loopback_callback` 在 Windows 上通过。
- **Windows 上拒绝连接报为连接失败**【VM】：Windows 对被拒绝的连接会重试约 2 秒，远程图片的 600 ms 连接超时先到，日志原来写成“timed out”。现在同时是连接错误和超时的报“could not connect in time”。`slow_and_failing_servers_end_in_an_error` 在第 2 次运行的 Windows 上通过。
- **Windows 测试信任回环证书**【VM】：Windows 上邮件代码经由系统校验证书（`rustls-platform-verifier`，与桌面端相同），不读 `SSL_CERT_FILE`。第 2 次运行里所有连回环 IMAP 的测试都报“无法验证 IMAP 服务器的证书”。`mock_servers.rs` 现在只在 GitHub 托管的 Windows 虚拟机上、且工作流设置了 `WAFT_TRUST_TEST_CA=machine-root` 时，把本次测试的颁发机构用 `certutil` 加进虚拟机的根证书库，做法与桌面端 CI 的 `test-windows-mail-tls.ps1` 一致；开发者的电脑上不会生效。第 3 次运行里，原来因此失败的 5 个窗口测试在 Windows 上全部通过。
- **Linux 窗口管理器**【VM】：第 2 次运行的 Xvfb 里没有窗口管理器，没有窗口能成为活动窗口，`new_mail_is_announced_only_in_the_background_and_a_click_opens_it` 因此失败。`scripts/ci/x11-session.sh` 在 Xvfb 里先启动 Openbox。
  第 3 次运行里这个测试在 Linux 上通过。
- **测试里“不受信任”的颁发机构**【VM】：`mail_e2e` 要确认邮件代码拒绝来自另一个颁发机构的证书，原来也用 `TestTls::new()` 造这个机构，在 Windows 托管机上它同样被加进根证书库，于是拒绝失效（第 3 次运行）。`mock_servers.rs` 现在分成 `TestTls::new()`（本次受信任的机构）和 `TestTls::untrusted()`（谁都不信任的机构），`mail_e2e` 的陌生服务器用后者。本机 `cargo test --release -p waftmail-core --test mail_e2e` 通过，Windows 交叉检查通过。第 4 次运行里 `mail_e2e` 在 Windows 上通过。
- **所有平台都按 LF 检出**【VM】：Windows 默认按 CRLF 检出，逐字节比较夹具的测试因此失败（第 4 次运行的 `security::demo` 一项）。`native/.gitattributes` 设为 `* text=auto eol=lf`，`vendor/**` 设为 `-text`，保持上游原样（harfrust 有几个 CRLF 文件）。
- **Windows 托管机装上 `sqlite3`**【VM】：几个窗口测试调用 `sqlite3` 命令行工具，macOS 和 Ubuntu 镜像自带，Windows 镜像没有（第 5 次运行）。工作流在 Windows 上先安装它；第 6 次运行里 `todos_e2e`、`triage_e2e` 在 Windows 上通过。
- **Windows 托管机的屏幕调到 1920x1080**【VM】：托管机桌面是 1024x768，放不下几个窗口测试要的 1280 点宽窗口。工作流在 Windows 上先用 `ChangeDisplaySettings` 调大（`scripts/ci/windows-display.ps1`）。第 7 次运行：调整后 1920x1080，`multiselect_e2e` 和恢复窗口位置的测试在 Windows 上通过。
- **Apple 芯片托管机的屏幕**【VM】：同样是 1024x768。工作流在 macOS 上用 `CGConfigureDisplayWithDisplayMode` 把主显示器调到至少 1920x1080（`scripts/ci/macos-display.swift`，只对本次登录会话有效；已经够大的显示器不动）。没有在开发机上运行过。第 8 次运行：显示器提供 640x480 到 1920x1080，调整前 1024x768，调整后 1920x1080。
- **Windows 上导出测试的路径比较**【VM】：应用在 Windows 上用 `canonicalize` 得到的 `\\?\` 规范路径报告下载目录，`reader_export_e2e` 在 Windows 上也先规范化再比较。第 8 次运行里 `reader_export_e2e` 在 Windows 上通过。
- **Windows 剪贴板的换行**【VM】：gpui 在 Windows 上写剪贴板时把 LF 换成 CRLF，读回时再换回 LF。`reader_export_e2e` 在 Windows 上与换成 LF 的导出正文比较（`apps/waftmail/src/app/reader/export_demo.rs`）。第 7 次运行里这一步在 Windows 上通过。
- **已知失败清单可以写二进制里的单元测试**：`test-lists.sh` 接受 `bin` 作为目标（`cargo test --bins`），测试名写完整的模块路径。

## 5. 截图

全部来自第 3 次运行【VM】。`smoke-*.sh` / `smoke-windows.ps1` 用 `--data-dir <临时目录> --seed` 启动（16 封合成会话，不连任何服务器）。每次运行的完整截图在构件 `waftmail-native-screenshots-<目标>` 里，保留 7 天。

| 平台 | 截图 | 看到的情况 |
| --- | --- | --- |
| Linux（Xvfb 1440x960 + Openbox，lavapipe） | ![](screenshots/ci-linux-main-window-screen.png) | 整个屏幕。窗口 1280x820，Openbox 标题栏，窗口不透明。未读行的发件人和主题**没有加粗**（Windows、macOS 上加粗），见第 6 节 |
| Linux 深色英文 | ![](screenshots/ci-linux-dark-en.png) | 深色主题和英文界面正常；同样没有加粗 |
| Windows（1024x768） | ![](screenshots/ci-windows-main-window.png) | 系统标题栏，窗口表面是桌面端 Windows 的颜色；窗口 1000x700（屏幕放不下 1280x820） |
| Windows 命令面板 | ![](screenshots/ci-windows-palette.png) | 面板是 84% 不透明的白色，但**没有模糊**，后面的列表文字透了出来。桌面端在 WebView2 里这里是模糊的，见第 6 节 |
| macOS Apple 芯片（1024x768） | ![](screenshots/ci-macos-arm-main-window.png) | 与开发机上的样子一致，窗口被系统限制在 1024x674 |
| macOS Intel | ![](screenshots/ci-macos-intel-main-window.png) | 1280x821 |

## 6. Windows、Linux 与 macOS 同等可用还差什么

每一项都标明依据。“桌面端”指同一平台上的 Tauri 版。

| 方面 | Windows | Linux | 依据 |
| --- | --- | --- | --- |
| 构建和启动 | 能构建、能开窗、能同步收发（回环服务器） | 同左 | 【VM】第 3 次运行 |
| 关窗后在后台继续收信 | 关窗后隐藏可以了：第 7 次运行 `closing_the_window…` 在 Windows 上通过（“background hidden true”）。第 7 次运行隐藏后来的新邮件 60 秒内没有提示（“new mail was not announced”）；第 8 次运行 `mail_keeps_syncing…` 第一次通过，还需要再看几次运行是否稳定 | 桌面端在 Linux 上默认不开这个选项；打开后同样不行 | 【VM】`closing_the_window…`、`mail_keeps_syncing…` |
| 托盘图标 | 代码在 `system/shell.rs`（`tray-icon`），CI 上没有检查托盘是否出现 | 同左（AppIndicator） | 【未运行】 |
| 系统通知 | 没有：非 macOS 上 `notify.rs` 返回 `Unsupported`。桌面端用 `tauri-plugin-notification`（Windows toast，Linux 走 D-Bus）。测试只检查 `WAFT_NOTIFY_LOG` 文件 | 同左 | 【VM】只验证了日志文件 |
| 输入法（IME） | GPUI 的 Windows 后端有 IMM 支持，没有测试过 | GPUI 的 X11（XIM）和 Wayland（text-input）支持，没有测试过 | 【未运行】 |
| 高 DPI | 托管机都是 1x，没有测试过 125%/150%/200% | Xvfb 1x；没有测试过缩放和 Wayland 分数缩放 | 【未运行】 |
| 毛玻璃（backdrop blur） | 仓库里改过的 gpui 只在 Metal 上画模糊，Windows 的 D3D11 渲染器不画。桌面端 Windows 上：标题栏拖动区里的玻璃（阅读器工具栏）关掉模糊，用不透明的窗口表面色；命令面板和 Flow 操作条在 WebView2 里**有模糊**。原生版在这些地方只有半透明底色，后面的文字会透出来（见命令面板截图）。阅读器工具栏在 Windows 上应改用不透明表面色，尚未改 | wgpu 渲染器同样不画模糊；WebKitGTK 开启合成时会画模糊 | 【VM 截图】+ `src/styles/index.css` |
| 凭据 | 内存模式（默认）可用；`--keychain` 模式下密码按桌面端的做法存成 DPAPI 文件，放在 `%LOCALAPPDATA%\app.waftmail.native-dev` 下面。CI 上没有跑过钥匙串模式 | `--keychain` 模式走 Secret Service；CI 的会话里没有 Secret Service 服务，没有跑过 | 【VM】内存模式；其余【未运行】 |
| 字体 | 界面字体走 DirectWrite 回退，截图正常。原生的等宽字体 `.AppleSystemUIFontMonospaced` 在 Windows 上解析不到；桌面端的字体栈是 `ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace` | `.SystemUIFont` 在 Linux 上映射到没有安装的 “IBM Plex Sans”，然后走 GPUI 的回退列表；**未读行没有加粗**（截图）；等宽字体同 Windows | 【VM 截图】；第 4 次运行起打印 `fc-match` 结果 |
| 快捷键文字 | 原生版到处写 “⌘K”；桌面端在非 Apple 平台写 “Ctrl+”（`KeyCap.tsx` 的 `PRIMARY_MODIFIER`） | 同左 | 【VM 截图】 |
| 恢复窗口位置 | 第 7 次运行把托管机屏幕调到 1920x1080 后，测试在 Windows 上通过 | Openbox 下不恢复位置：GPUI 的 X11 后端（`gpui_platform_linux` 0.3.0 `x11/window.rs`）在 `WM_NORMAL_HINTS` 里不写位置，窗口管理器就自己摆放窗口（“220 138” 对保存的 “100 200”）。修法是写入 `USPosition`，需要再放一份 vendor | 【VM】 |
| 安装包 | 没有。桌面端出 NSIS 安装包 | 没有。桌面端出 deb 等 | — |
| 自动更新 | 原生版有自己的更新器（`waftmail-core` 的 `updater.rs`），读桌面端的发布清单，选 `windows-x86_64` 的 NSIS 安装包，按桌面端插件的参数（`/P /UPDATE /R /ARGS …`）运行；`update_e2e` 在 Windows 上通过（回环服务器）。原生版还没有自己的安装包和发布渠道，所以没法真正更新 | 与桌面端一样没有更新目标（`desktop_target` 为 None）；`update_e2e` 在 Linux 上通过 | 【VM】第 7 次运行 |
| 单实例 | `a_second_launch_on_the_same_data_directory_hands_over_to_the_first` 通过 | 通过 | 【VM】 |
| 阅读器与 WebKit 的像素对比 | 只在 macOS 上有基准（系统 WebKit）。Windows、Linux 上没有可比较的基准，没有做 | 同左 | — |

## 7. 需要决定的事

1. **macOS 镜像**：任务要求 `macos-14` 和 `macos-13`。`macos-13` 已经下线，这里用的是桌面端 CI 已经在用的 `macos-26` / `macos-26-intel`。如果一定要 `macos-14`，需要另外决定基准：阅读器测试里记录的 WebKit 数值来自较新的系统。
2. **Intel 任务的代价**：Intel 托管机在第 1 次运行里构建时失联。现在限制为 2 个编译器、超时 300 分钟。整个任务在第 2、3 次运行里用了 55 分钟和 45 分钟，在第 4 次运行里用了 95 分钟（其中构建 32 分钟）。可以选择保持现状，或者只在 `workflow_dispatch` 时运行 Intel。
3. **已知失败清单**：清单里的测试每次推送都会运行，但不让任务失败。这样做是为了让各平台的状态能看出来，代价是这些测试退化了也不会挡住推送。需要确认这个做法可以接受。清单只收平台相关的失败。在 macOS 托管机上也失败的测试（其他模块的半成品，第 3 节）不放进清单，它们会让四个任务一直失败，直到负责人修好。第 3 次运行的 WebDAV 两项就是这样修好的。
4. **Windows 托管机的根证书**：为了让回环邮件测试在 Windows 上跑通，测试会把本次生成的颁发机构加进虚拟机的 LocalMachine\Root。只有在 `GITHUB_ACTIONS=true`、`RUNNER_ENVIRONMENT=github-hosted`、`WAFT_TRUST_TEST_CA=machine-root` 三个条件同时满足时才会这样做，做法与桌面端 CI 一致。自托管的 Windows 机器上不会生效，这一点要知道。
5. **Windows、Linux 上的毛玻璃**：可以把 Metal 的模糊移植到 D3D11 和 wgpu 渲染器（工作量较大），也可以先在非 macOS 上把玻璃改成不透明。在没有模糊的情况下，不透明更接近桌面端的观感。另外有一处是确定的：阅读器工具栏在 Windows 上按桌面端应该用不透明的窗口表面色。这需要改 `app/reader.rs`，那是阅读器那边的文件，这里没有改。
6. **Linux 恢复窗口位置**：需要给 `gpui_platform_linux` 打补丁（写 `USPosition`），也就是再放一份 vendor。也可以接受 Linux 上由窗口管理器决定窗口位置。
7. ~~**`webdav_e2e` 在 Windows 上的写法**~~：已解决。WebDAV 那边让测试在 Windows 上按桌面端的方式存密码，第 4 次运行起在 Windows 上通过，已从已知失败清单移除。
8. **托管 Mac 上的阅读器基准**：原生在 macOS 26 托管机上比系统 WebKit 高，80 个样本里有 78 个如此。可以去查（例如这台机器上的字体），也可以只把这项比较当作参考，以开发机为准。
9. **提交里带着其他人的半成品**：按约定，CI 提交包括了当时 `native/` 下其他人未完成的修改，前提是本机能编译。
10. **这个分支上的 `src-tauri` 改动**：第 7 次运行（`44b191c`）起，提交里也包括 `src-tauri/src` 的改动：CJK 搜索摘要（`db/search_snippet.rs`、`db/mod.rs`、`privacy.rs`）、保留未发送的已读和星标改动的同步修复（`db/mod.rs`、`mail/imap.rs`、`reliability_tests.rs`），以及更新器重新打开应用时不受系统语言设置影响的修复（`desktop_update.rs`）。第 9 次运行（第 3 节）又加了 `credentials.rs`：测试构建（`cfg(test)`）里凭据库的服务名改成 `app.waftmail.desktop.tests`（Windows 上文件存储的目录名也跟着改），桌面端的测试因此不可能读、改或删真实用户保存的密码和密钥；正式构建的服务名不变。最初的任务说明不允许提交 `src-tauri`。这次是协调方转达用户的决定后放开的，条件是各部分的负责人确认完成，且本机的 `waftmail-core` 测试和 `src-tauri` 测试的编译检查都通过。桌面端的 `cargo test` 会在系统凭据库里以 `app.waftmail.desktop` 存取临时密钥，所以没有在开发机上运行，改由新的 `desktop` 任务在托管机上运行（第 2 节）。这些改动只在开发分支上，合并到 `main` 前桌面端的 `ci.yml` 还会完整检查一遍。

## 8. 打包前的检查：发布用的二进制不能带测试功能

`native/scripts/ci/check-release-binary.sh` 检查一个准备发布的 `waftmail-native` 是否混进了只给测试用的功能。每个功能用一段只有它的代码才有的字符串来认：

| 功能 | 作用 | 认它的字符串 |
| --- | --- | --- |
| `waftmail-core` 的 `test-updater` | 更新器从 `WAFT_TEST_UPDATER_*` 取地址和公钥，测试可以自己签包 | `WAFT_TEST_UPDATER_` |
| `waftmail-tls-roots` 的 `test-roots` | 邮件 TLS 信任 `SSL_CERT_FILE` 里的颁发机构 | `certificate in SSL_CERT_FILE` |
| `waftmail-remote-images` 的 `test-roots` | 远程图片同样信任 `SSL_CERT_FILE` | `SSL_CERT_FILE: ` |
| `ui-snapshot` | 离屏截图，用于截图对比 | `could not draw the window: `（`apps/waftmail/src/main.rs` 里 ui-snapshot 的出错路径） |

- **为什么会混进来**：`cargo test` 会带着开发依赖的功能重新构建应用，并把 `target/release/waftmail-native` 换成带测试功能的那一份。所以 CI 在普通的 `cargo build --release --locked -p waftmail-native` 之后、任何 `cargo test` 之前运行这个检查，然后才上传二进制（第 2 节第 4 步之后）。
- **对照**（协调方在开发用 Mac 上做的）【本机】：
  - 正对照：测试通道里 `cargo test` 留下的二进制，检查失败，前三个字符串都找到了；
  - 反对照：在单独的目标目录里干净地 `cargo build --release -p waftmail-native --locked`，检查通过（“ok”）；
  - `ui-snapshot` 的正对照：`--features ui-snapshot` 构建出的二进制，检查失败（找到了）。最初用的字符串是 `--snapshot`，这个对照发现它认不出 ui-snapshot 构建：`match` 里的短字面量会被编译成整数比较，不以文本形式留在二进制里。所以改成了 ui-snapshot 出错路径里的一句话。
  - 四段字符串所在的代码旁边都加了一行注释，说明这个脚本依赖它们，改的时候要一起改。
  - 本流程的本机验证里，同样在 `cargo build` 之后、`cargo test` 之前检查了暂存树构建出的二进制（结果见第 3 节）。
- **规则**：打包的二进制必须来自在干净的目标目录里执行的普通 `cargo build --release --locked`，并且在签名之前用这个脚本检查同一个文件。
- **打包前还要做的（未做）**：应用二进制现在把端到端测试的驱动也编译了进去：`app/*/e2e.rs` 和 `--demo …`、`WAFT_E2E_ACK_DIR`、`WAFT_WEBDAV_E2E_*`、`WAFT_UPDATE_E2E_DAV_*`（其中有一个证书指纹）、`WAFT_PROBE_*`。正常使用不会走到这些代码，但在发布任何东西之前，它们要放到只有测试构建才打开的功能后面，检查脚本也要再加上这些字符串。这次没有做这个改动，只记录在这里。
