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

## 跨平台回归

- Linux CI 中原信移出收件箱至归档生成新 UID 的空档可能出现已发送回复重建会话，导致归档标记缺失。用本地服务器暂缓归档抓取稳定复现。共享数据库层现在会参考被回复邮件的实际文件夹，并保留收件箱优先级。`WAFT_LANE=test scripts/locked.sh cargo test --release --locked -p waftmail-core --test archive_after_reply --test mail_e2e -- --nocapture` 通过，覆盖 15 种时序和移回收件箱。
- WebDAV 设置在入场动画中快速展开时偏差 4 像素。等待位移结束后再计算目标位置。在 Mac 上 `scripts/e2e.sh --all --times 2 webdav_settings_e2e -- --test-threads=1 --nocapture` 两次均为 0 像素。Linux X11 另修正窗口管理器重新设置父窗口后的坐标转换。
- Windows 恢复操作后的右键测试改为等待实际绘制并按会话 ID 定位，额外断言稍后提醒操作保留了正确的会话。Mac 上 `scripts/locked.sh cargo test --release --locked -p waftmail-native --test restore_e2e --test multiselect_e2e -- --nocapture` 两项通过。Windows 旧版安装包的临时源码归档补齐了共享模块依赖的 `tests/native`。

- 同一构建复跑六组窗口测试，出现一次后台验证码提示未收起。系统指针正悬停在面板时会暂停倒计时。仅在这个无人操作的测试中探测悬停并向该面板提交离开事件，不移动系统指针。保留原定时和折叠断言。单项复测命中悬停分支，14.3 秒后自然收起，关闭开关后新邮件正常通知。正式运行的交互不变。
- `WAFT_LANE=test scripts/locked.sh cargo test --release --locked -p waftmail-core --features test-updater --test windows_package_upgrade` 在 Mac 上合成签名用例通过，使用真实 NSIS 文件的 1 项留给 Windows 打包任务。

## 检查和范围

- `WAFT_LANE=test scripts/locked.sh cargo test --release --locked -p waftmail-native --bin waftmail-native` 通过 384 项。`WAFT_LANE=test scripts/locked.sh scripts/test-gpui.sh` 通过 GPUI 562 项、忽略 2 项，Apple 平台 45 项通过。修复了带相反符号 NaN 的矩形在绘制树与直接比较之间的排序差异。原始随机用例和缩小后的复现用例都通过。
- `cargo test --locked --manifest-path src-tauri/Cargo.toml` 通过 382 项、忽略 15 项。`pnpm build` 在原前端文件的独立副本中通过，保留构建工具原有的大分块提示。
- 独立测试分支 [codex/gpui-acceptance-20261214](https://github.com/peng2132/WaftMail/tree/codex/gpui-acceptance-20261214)。[第一轮](https://github.com/peng2132/WaftMail/actions/runs/49315207556) Intel 打包下载 npm 依赖超时，推送新提交时工作流自动取消旧任务。[第二轮](https://github.com/peng2132/WaftMail/actions/runs/49318638602) 增加一次保留锁文件的低并发重试，并运行升级和渲染回归。第二轮三个桌面 Rust 任务和 macOS 两架构、Linux 的打包任务通过。Windows 旧版本打包、Linux、Windows、Apple 芯片的原生测试有失败，需在修正提交上重新判断。普通桌面 Rust 测试与原生 GPUI 窗口和打包为不同任务。
