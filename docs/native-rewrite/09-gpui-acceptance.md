# 原生桌面端验收记录

2026 年 12 月 14 日至 15 日在 macOS 27.0.1、Apple 芯片上运行。使用独立目录、合成邮件和本机回环服务。没有访问生产账户、替换现有安装、签发正式更新或合并 main。线上对照版本和前一批三轮对照详见 [08 对照记录](08-gpui-polish.md)。

## 阅读与输入

- [224 组逐图数据](perf/2026-12-14-narrow.csv) 来自 28 封合成邮件，分别以 375 和 521 CSS 像素宽，按浅色、深色、1× 和 2× 对照同机 WebKit。各图的差异率等权取平均，不能推断任意邮件的兼容率。最终 224 组尺寸全部一致，像素差均值 0.1075%，最大 0.607%。最初深色 521px 1× 物流通知为 1.020%。修复 SVG 背景裁剪、透明行内阴影和重叠表格背景压住文本后，该组降至 0.374%。[三列对照图](screenshots/reader-521-04-shipping-dark.webkit-vs-gpui.png) 自左向右为 WebKit、GPUI 和差异标记。右上角极少量像素仍有圆角差异。
- 验证使用 `native/scripts/compare-2x.sh light fixture --width 375 --scale 1`，切换主题、宽度和倍率，各组使用独立的 `WAFT_COMPARE_OUT`。宽栏另核对 716px 的 85 组既有样本，84 组不变，物流通知由 0.166% 降到 0.121%。运行 `WAFT_LANE=test scripts/locked.sh cargo test --release --locked -p waftmail-mail-html` 通过 83 项。更改样式缓冲区和系统断行器后，再次生成 224 组图像，尺寸和逐图差异率全部未变。
- `WAFT_COMPOSE_APPKIT_IME=1 native/scripts/test-compose-ime.sh` 经真实 ABC 输入上下文，随后回放中文组字回调。收件人、主题、正文均检查选区、候选框锚点、组字时按 ⌘ 回车不会误发、提交后不重复插入。另核对联系人建议。
- 真机测试在隔离的只收信写信窗口临时选择系统简体拼音。用硬件键码向该窗口的原生输入上下文提交 nihao 和空格。主题和正文均由真实输入法产生标记区并选词上屏，检查了候选位置在窗口内。测试后通过系统 TIS 和 HIToolbox 分别确认恢复到 ABC。已选中简体拼音时的复跑方式为 `WAFT_COMPOSE_APPKIT_IME=pinyin native/scripts/test-compose-ime.sh`。仓库内脚本不会替用户切换输入法。未对收件人运行真实选词，也未覆盖第三方输入法。

## 窗口和升级

- `cd native` 后执行 `scripts/e2e.sh --all body_cache_e2e list_paging_e2e system_e2e -- --test-threads=1 --nocapture`。17 项通过，1 项可选对照默认忽略。覆盖翻页和预读、中途清缓存、隐藏后重建、位置还原、关闭与退出、草稿保留、菜单栏、通知与后台同步。30 秒后台静置消耗 0.01 秒 CPU，约为单核的 0.03%。
- 同样通过了 `update_e2e`、`takeover_e2e`，分别使用本地测试签名的更新服务和模拟 Tauri 数据目录。正式身份的数据接管与测试应用升级各自独立验收。
- arm64 测试包以 `--no-default-features` 构建。DMG、更新归档校验通过，隔离 DMG 挂载、签名、架构、导入符号、入口、启动、替换、再次启动和移除均通过。未动系统应用目录。2026 年 12 月 15 日在修正窗口缓存、字体和归档后重新打包、验证两个 SHA256、隔离安装，再次跑通下一项升级及重启检查。
- `python3 -I scripts/package/smoke-macos-upgrade.py "路径/Waft Native.app.tar.gz"` 完整跑通。以同一份代码构建合成低版本 0.4.6，临时密钥签署实际 0.4.8 测试归档。拒绝被改动的下载，重试成功，同步期间阻止安装，保留草稿，结束同步后安装。隔离重启器带测试目录启动新程序，仅一次重启。安装后及重启后均核对完整性、外键、数据摘要与可执行文件。2 个账号、28 封邮件、28 份正文、1 份草稿和 5 条附件元数据一致。未使用真实旧版 Tauri 正式包、生产签名或默认 Launch Services 重启。
- `scripts/check-cross.sh` 在 Mac 上对 Linux x64、Windows x64 的程序和测试做 Rust 类型检查，通过。脚本使用本地替代工具，不执行原生链接或安装。X11 窗口按客户端原点请求定位，避免窗口管理器重复叠加边框和标题栏偏移。此项已纳入 Linux 必过测试。Windows 的打包任务增加了临时构建低版本 NSIS 包、当前版本验签、升级、注册表、两处数据和新窗口核对。实际结果以对应平台的 CI 为准。

## 内存与稳定性

[逐次读数和二进制摘要](perf/2026-12-14-acceptance.csv) 使用 `scripts/bench/run.py`、`analyze.py`，1280×820 窗口，每轮独立复制同一种子库。物理占用统计每个采样点归属应用的全部进程，包括系统输入辅助进程。稳态取操作后 20% 且至少 10 秒的中位数。回落取冷却末尾至多 30 秒的中位数。短测有并行编译，不能用来比较 CPU 或严格证明某一改动的因果效果。

| 本机短测 | 本轮开始 | 首次回收后 | 增加 SQLite 空闲回收后 |
| --- | ---: | ---: | ---: |
| 图片邮件稳态 | 256.78 MiB | 253.04 MiB | 240.25 MiB |
| 图片邮件冷却 | 166.22 MiB | 166.58 MiB | 143.25 MiB |
| 连续 120 封稳态 | 246.17 MiB | 243.36 MiB | 240.41 MiB |
| 连续 120 封冷却 | 157.81 MiB | 155.11 MiB | 152.31 MiB |

- 每轮图片场景打开 30 封、每封 8 张，全部 240 张均加载。各列为单轮。与前一批 Tauri main 三轮稳态中位数 457.88 MiB 对照，240.25 MiB 约低 47.5%。不同批次存在波动。
- 关闭设置后的第一帧就释放模糊纹理。独立探针在同一尺寸测得从 12,595,200 字节、2 张纹理减少到 0。此值只统计纹理池。短测设置关闭后进程合计回落值为 102.55 → 86.92 MiB，两轮冷却时长分别为 8 和 12 秒。
- 读信停止 15 秒后收缩后台排版、正文副本，保留当前卡片和最多两份最近轻量排版。确实有淘汰时在后台释放 SQLite 闲置页和分配器空闲页。窗口释放后清理可重建的字体尺寸、回退和制表样式缓存，保持字体标识有效。100 封切换测试中重开最近几封的中位数为 0.1 毫秒，该指标只计等待已有正文恢复的时间。
- `WAFT_BENCH_BACKGROUND=4,135,4` 隐藏后第 5–115 秒中位数 80.63 MiB，第 125 秒至重开前 69.83 MiB。窗口重建标记为 1，显示耗时 136.9 毫秒。单轮短测。

### 调整后再次对照图片邮件

在 `final-idle` 构建中启用空闲字形回收、样式遍历池和 ICU 清理。与前次 Tauri main 的三轮独立测量使用同机、同一组 30 封和相同的稳态口径。两批测试未交替运行，冷却时间分别为 28 秒与 12 秒，不能直接比较冷却读数。

| 3 轮，均为 30 封 × 8 张 | 稳态中位数 | 稳态范围 | 峰值中位数 |
| --- | ---: | ---: | ---: |
| Tauri main | 457.88 MiB | 453.35–468.49 MiB | 546.83 MiB |
| GPUI | 241.85 MiB | 238.20–249.85 MiB | 245.21 MiB |

每轮加载 240 张。该场景稳态约低 47.2%。GPUI 另跑 120 封连续读信，单轮稳态 241.42 MiB，冷却 149.35 MiB，系统报告可疑块合计 24,560 字节。后续修正了 Core Text 字体描述符所有权，未计入这两组短测。

### 首次 30 分钟实测

使用本轮内存、输入、窗口及缩放改动的 release 测试构建，运行期间无编译任务。后续物流通知的绘制修正、跨平台脚本修正未计入此次长跑。复测使用 `python3 scripts/bench/bench.py run --quiet --apps native --scenarios stability --reps 1 --tag endurance --native-bin <冻结的构建>`。活动结束后额外静置 120 秒并由系统检查。使用 `python3 scripts/bench/check_stability.py <rep1 目录>` 复核工作量、采样和趋势。合成回归 7 项全部通过。

- 实际活动 1,812 秒，1,799 个活动采样点。89 轮完整循环，4,717 次打开，445 封图片邮件共加载 3,560 张图片，178 次写信窗口开合，178 次设置开合，178 组翻译和恢复原文。回环翻译无错误，图片未漏载。
- 前 5 分钟中位数 274.76 MiB，末 5 分钟 263.64 MiB。全程峰值 374.16 MiB，冷却末 30 秒中位数 162.55 MiB。后半段全部进程斜率 −1.746 MiB/分钟，主进程 −1.747 MiB/分钟。脚本容许上限为每分钟增长 1 MiB。这个阈值用于发现回归，不能排除更小的泄漏。
- 系统 `leaks` 在长跑结束后报告 3,846 个可疑块，共 7,164,576 字节（6.83 MiB）。这与总内存没有持续增长可以同时发生。需要结合分配来源继续核查，不作零泄漏结论。

### 排查与修正

- 按空闲、读信、写信、设置和混合负载分开复测。使用仅对测试子进程开启的 `MallocStackLogging=1` 和 `leaks` 检查分配栈。原构建在空闲、混合 1 分钟、3 分钟和 30 分钟时分别报告 61,952、3,847,632、4,451,456 和 7,164,576 字节。报告是系统扫描结果，不能把每个块都算成无法释放的泄漏。
- Stylo 的样式共享缓存和 Bloom 过滤器曾为每个工作线程保留永久分配。改为每次遍历独占，清空后回收，每类全进程最多保留 8 份闲置分配。首次栈中确认了 32 KiB 的样式缓存。跨线程归还、竞争、异常退出和容量回归通过。
- macOS 断行器曾在工作线程退出后留下系统 ICU 句柄。改为每线程最多保留 8 个语种变体，淘汰、异常或线程退出时关闭，只有解绑 UTF-16 原文后才能复用。独立测试副本 `parley_engine` 39 项和 2 项文档测试通过。
- 读 120 封后系统标记的两个大块分别为 1,343,488 与 1,212,416 字节，分配栈指向窗口字形表和 Metal 图集索引。读信历史被淘汰时才收缩大表，保留当前帧可重放的所有字形，图片和 SVG 不参与淘汰。多窗口时保留共享字形边界。仅 Metal 和无头测试图集启用图块回收。

- macOS 上系统字体家族查找复用已有的 Core Text 数组所有权处理。对比原实现，中英文、系统 UI、表情及缺失字体的匹配和顺序相同，224 组阅读对照数据未变。对写信开合 10 次开启分配栈跟踪后，原始记录包含样式缓存、ICU 断行器及字体描述符数组。修正后这几处记录消失，余下 26,352 字节来自系统 NSXPCConnection 引用环。

### 回收修正后的第二次 30 分钟实测

12 月 15 日 00:16 启动冻结的 `font-life` 构建，用 `--tag final-long` 重复相同的合成负载，再静置 120 秒。包含 Stylo、ICU、Metal 和 Core Text 的回收修正，未包含随后完成的 AVIF、日历和非 macOS 工具栏等改动。两次程序各自从冷启动开始，不能等同于一次连续一小时或多天驻留。

| 相同的 89 轮工作量 | 第一次 | 第二次 |
| --- | ---: | ---: |
| 前 5 分钟中位数 | 274.76 MiB | 278.17 MiB |
| 末 5 分钟中位数 | 263.64 MiB | 268.86 MiB |
| 最高采样 | 374.16 MiB | 375.03 MiB |
| 后半段趋势 | −1.746 MiB/分钟 | −0.863 MiB/分钟 |
| 停止后末 30 秒中位数 | 162.55 MiB | 151.94 MiB |
| `leaks` 标记的块 | 3,846 | 414 |
| `leaks` 标记的字节 | 7,164,576 | 19,920 |

第二次完成 1,807.991 秒活动，1,796 个有效采样点。实际打开邮件 4,717 次，445 封图片邮件各显示 8 张图片。写信与设置窗口分别开关 178 次，翻译再恢复 178 次。负载监测的 948 个采样点都没有编译或测试通道占用。主进程和归属进程合计的后半段斜率均为 −0.863 MiB/分钟，`python3 -B scripts/bench/check_stability.py <rep1 目录>` 通过。对 28 次原生采样运行 `python3 -B scripts/bench/nobrowser.py processes`，未发现单独的浏览器引擎进程。

系统标记的可疑字节数下降 99.72%，报告里仍有 NSXPCConnection 相关引用环。高峰和末段中位数没有下降，停止活动后的内存回落更多。两次各自的增长趋势都在回归阈值内，仍需更长时间、不同机器和多账号日常负载来评估长期稳定性。

## 跨平台回归

- Linux CI 中原信移出收件箱至归档生成新 UID 的空档可能出现已发送回复重建会话，导致归档标记缺失。用本地服务器暂缓归档抓取稳定复现。共享数据库层现在会参考被回复邮件的实际文件夹，并保留收件箱优先级。`WAFT_LANE=test scripts/locked.sh cargo test --release --locked -p waftmail-core --test archive_after_reply --test mail_e2e -- --nocapture` 通过，覆盖 15 种时序和移回收件箱。
- WebDAV 设置在入场动画中快速展开时偏差 4 像素。等待位移结束后再计算目标位置。在 Mac 上 `scripts/e2e.sh --all --times 2 webdav_settings_e2e -- --test-threads=1 --nocapture` 两次均为 0 像素。Linux X11 另修正窗口管理器重新设置父窗口后的坐标转换。
- Windows 恢复操作后的右键测试改为等待实际绘制并按会话 ID 定位，额外断言稍后提醒操作保留了正确的会话。Mac 上 `scripts/locked.sh cargo test --release --locked -p waftmail-native --test restore_e2e --test multiselect_e2e -- --nocapture` 两项通过。Windows 旧版安装包的临时源码归档补齐了共享模块依赖的 `tests/native`。

- 同一构建复跑六组窗口测试，出现一次后台验证码提示未收起。系统指针正悬停在面板时会暂停倒计时。仅在这个无人操作的测试中探测悬停并向该面板提交离开事件，不移动系统指针。保留原定时和折叠断言。单项复测命中悬停分支，14.3 秒后自然收起，关闭开关后新邮件正常通知。正式运行的交互不变。
- `WAFT_LANE=test scripts/locked.sh cargo test --release --locked -p waftmail-core --features test-updater --test windows_package_upgrade` 在 Mac 上合成签名用例通过，使用真实 NSIS 文件的 1 项留给 Windows 打包任务。

### 不同系统的显示差异

- 第二轮 macOS 26 Apple 芯片的 716px 原始样本中，浅色和深色均完成 84/85，各只有 4 组差异低于 1%。两种主题的平均差异分别为 7.872% 和 6.978%。这是另一台机器上的宽栏数据，不能用本机 macOS 27 的窄栏结果代替。超长邮件超过单张纹理的尺寸限制，现已将 1× 截图改走和 2× 相同的分段渲染。
- 为排查系统排版差异，在 `native/` 构建 `waftmail-reader-snapshot` 后运行 `scripts/locked.sh python3 scripts/ci/line-metrics.py --out target/line-metrics.json`。同机对照 8 个字号、3 个行高系数、3 种 CSS 写法、单行与三行表格，并加入匿名表格，分别测 1× 和 2×。每次保存 290 个盒子高度和系统版本。默认记录差异，缺样本会报错。传入 `--check` 可检查每个盒子相差不超过 0.05 CSS 像素。
- macOS 原生阅读工具栏保留背景模糊和色彩过渡。Linux 使用无模糊后端时改用不透明底色，以免滚动时正文穿过工具栏。Windows 继续使用窗口表面色。
- [第三轮跨平台测试](https://github.com/peng2132/WaftMail/actions/runs/49337091070) 针对 `41a775a`。新增窄栏检查会逐项核对每种宽度、主题、倍率的样本集合并报告尺寸和像素差。运行成功表示所有样本都已比较，仍要查阅实际差异值。
- 本机 macOS 27.0.1 的 WebKit 22625.1.29.11.28 与 GPUI 在上述 290 个高度上完全一致。85 封宽栏样本中此前在托管机上无法截图的 `corpus-beyond-4000-elements`，本机通过 `scripts/compare.sh light corpus-beyond-4000-elements` 及深色复测，双方均为 716×18,759，浅色和深色差异分别为 0.058% 和 0.068%。深色 521px 2× 物流通知再次对照为 0.188%。旧版系统以托管机上的结果为准。

## 统一回归

12 月 15 日 00:48–00:52，本机在第二次内存测试结束后同时启动构建、单元测试、交叉检查与打包。会抢焦点的窗口按顺序运行。以下命令以 `native/` 为工作目录，另行注明的除外。

- `WAFT_LANE=test scripts/locked.sh cargo test --release --locked` 分别选择 `-p waftmail-avif`、`-p waftmail-native --bin waftmail-native`、`-p waftmail-core --features test-updater --test windows_package_upgrade --test archive_after_reply` 和 `-p waftmail-mail-html -p waftmail-mail-view -p blitz-paint`。四组合计 513 项通过，其中应用本身 385 项。Windows 真安装包验签那一项只在 Windows 有实际安装文件时运行。
- `scripts/e2e.sh --all accounts_app_e2e calendar_e2e takeover_e2e -- --test-threads=4 --nocapture` 共 6 项通过。验证账户建议、只收信、同步失败恢复、日历点击、原数据目录接管和回到桌面端后的内容。
- `scripts/check-cross.sh` 在本机使用两套目标的 Rust 类型检查，均成功。脚本改为直接检查 Cargo 退出码，工具缺失等故障也会失败。根目录 `cargo test --locked --manifest-path src-tauri/Cargo.toml` 再次通过 382 项、忽略 15 项。前端原文件独立副本的 `pnpm build` 通过，仍有大分块提示。
- 测试身份执行 `scripts/package/package.sh --flavour test`，DMG 和更新包均通过 SHA-256 校验。运行 `scripts/package/smoke-macos.sh <DMG> arm64 --isolated-install <输出目录>` 和 `python3 -I scripts/package/smoke-macos-upgrade.py <更新包>`，验证旧测试版本到 0.4.8 的替换、窗口和单次重启。重启后 2 个账号、28 封邮件与正文、1 份草稿、5 条附件记录均与替换前一致。
- 仓库根目录 `python3 -I tests/native/tauri-upgrade/run.py "路径/Waft Native.app.tar.gz"` 另测从桌面端升级到 GPUI。使用原版锁定的 Tauri 2.12.7 和更新插件 2.14.1、模拟运行环境和旧版占位应用包（版本 0.4.6）。真实插件从本机回环服务下载，经一次性测试密钥验签，拒绝损坏下载并保留旧包，重试后将 GPUI 0.4.8 装入原位置。新包通过 macOS 本地签名检查。两次直接启动都出现窗口，首开采用的法语、原数据库文件、完整性和外键检查均通过。全程使用测试身份，未运行公开发行的旧版界面，未通过 Launch Services 进行正式重启，不能代表正式签名、生产安装路径或 Windows 升级通过。

## 此前的检查和范围

- `WAFT_LANE=test scripts/locked.sh cargo test --release --locked -p waftmail-native --bin waftmail-native` 通过 384 项。`WAFT_LANE=test scripts/locked.sh scripts/test-gpui.sh` 通过 GPUI 562 项、忽略 2 项，Apple 平台 45 项通过。修复了带相反符号 NaN 的矩形在绘制树与直接比较之间的排序差异。原始随机用例和缩小后的复现用例都通过。
- `cargo test --locked --manifest-path src-tauri/Cargo.toml` 通过 382 项、忽略 15 项。`pnpm build` 在原前端文件的独立副本中通过，保留构建工具原有的大分块提示。
- 独立测试分支 [codex/gpui-acceptance-20261214](https://github.com/peng2132/WaftMail/tree/codex/gpui-acceptance-20261214)。[第一轮](https://github.com/peng2132/WaftMail/actions/runs/49315207556) Intel 打包下载 npm 依赖超时，推送新提交时工作流自动取消旧任务。[第二轮](https://github.com/peng2132/WaftMail/actions/runs/49318638602) 增加一次保留锁文件的低并发重试，并运行升级和渲染回归。第二轮三个桌面 Rust 任务和 macOS 两架构、Linux 的打包任务通过。Windows 旧版本打包、Linux、Windows、Apple 芯片的原生测试有失败，需在修正提交上重新判断。普通桌面 Rust 测试与原生 GPUI 窗口和打包为不同任务。
