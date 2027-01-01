# 桌面发版手册

[文档索引](README.md) · [测试与验收](testing.md) · [应用内更新](automatic-updates.md)

正式发布使用 `Desktop release`。从 0.5.0 起，所有桌面安装包使用 Rust + GPUI 的 `waftmail-native` 可执行文件。保留原来的安装器工具、更新格式和客户端信任的签名。它为 Apple 芯片和 Intel 芯片 Mac、Windows x64 和 Linux x64 构建安装包，核对 Release 草稿中的安装和更新附件后自动公开。`Package macOS` 可在 `main` 单独生成两种架构的签名、公证 DMG 供验收，产物通过 Actions Artifacts 下载。[正式发版工作流](../.github/workflows/release.yml) · [macOS 单独打包](../.github/workflows/macos-package.yml)

## 版本与标签

- 使用 `v主版本.次版本.修订号`，例如 `v0.1.1`。同步更新 `package.json`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml` 和 `src-tauri/Cargo.lock` 中 `waftmail` 的版本，同时更新 `native/apps/waftmail/Cargo.toml` 和 `native/Cargo.lock` 中 `waftmail-native` 的版本。
- 在候选提交加入[版本更新说明](releases/README.md)文件 `docs/releases/v<版本>.md`，写明用户可见的新增、改进和修复。工作流将中英文列表和下载说明用于 Release 正文，并把中文更新列表写入应用内更新清单。补发草稿时使用同一份正文。
- 候选提交必须已进入 `main`，并由该提交推送触发的 `CI / verify` 通过后才会公开。发版工作流可以在这次 CI 还在运行时启动：安装包与 CI 同时构建，`CI on main` 任务等到 CI 通过才放行公开。正式发版授权在运行工作流或推送标签前确认。
- 一次发一个正式版本。启动前按版本号三段数值确认候选版本高于已公开的最高正式版。发布任务串行执行，在公开前再次核对最高版本，合格后将新版本设为 `Latest`。
- 已公开版本的标签与安装包作为发布记录保留。代码、签名配置或安装包内容有修订时，用更高版本重新走构建和验收。

## GitHub 的一次性设置

- 在 **Actions** 确认 `main` 上由推送触发的 `verify` 已成功运行。它汇总 macOS、Windows 和 Linux 的全部原生检查。PR 上的 `verify` 只跑[其中一部分](testing.md#合并检查)。在 **Settings → Rules → Rulesets** 为 `main` 要求通过 PR 合并、禁止强推与删除，并设置必过检查 `verify`。有独立审阅人时再设置最低审批人数。
- 在 **Settings → Environments** 配置 `macos-release`、`windows-release` 和 `linux-release`，允许 `main` 与发布标签 `v*`。签名凭据放在对应发布环境，公开 PR 的 CI 使用只读仓库权限和测试配置。
- 在 **Settings → Advanced Security** 启用 **Private vulnerability reporting**，使 [安全政策](../SECURITY.md) 中的私密报告入口可用。

## 签名与登录配置

macOS 使用开发者团队的 **Developer ID Application** 证书，并导出包含私钥的 `.p12`。签名和公证凭据放入 `macos-release` 环境的 secrets。证书导出和公证账户配置见 [Tauri macOS 签名文档](https://v2.tauri.app/distribute/sign/macos/)。

macOS 打包使用 Xcode 26 或更新版本编译 `Waft.icon`。DMG 和更新归档都必须包含 `Assets.car` 和供旧系统使用的 `icon.icns`。

| 环境 secret | 内容 |
| --- | --- |
| `APPLE_CERTIFICATE` | Developer ID Application 证书和私钥导出的 `.p12`，以 Base64 编码 |
| `APPLE_CERTIFICATE_PASSWORD` | 导出 `.p12` 时设置的密码 |
| `APPLE_SIGNING_IDENTITY` | 证书在钥匙串中的签名身份名称 |
| `APPLE_ID` | 公证使用的 Apple 账户 |
| `APPLE_PASSWORD` | 该账户的 App 专用密码 |
| `APPLE_TEAM_ID` | Apple Developer Team ID |
| `APPLE_PROVISIONING_PROFILE` | `app.waftmail.desktop` 的 Developer ID 描述文件，以 Base64 编码。iCloud 同步要用 |

iCloud 同步是受限的能力，macOS 只允许带着描述文件的 App 使用。在 Apple 开发者网站登记 App 标识 `app.waftmail.desktop`，打开 iCloud（键值存储），再生成一份 Developer ID 描述文件。[打开 App 的能力](https://developer.apple.com/help/account/identifiers/enable-app-capabilities/)需要账户持有人或管理员。没有配置 `APPLE_PROVISIONING_PROFILE` 时照常打包，但 App 里不显示 iCloud 同步的开关，构建记录里会有一条警告。描述文件和 App 或签名证书对不上时停止打包，因为 macOS 不会打开这样的 App。所以换签名证书时，描述文件也要勾选新证书重新生成，两个密钥一起更新。旧版中级证书签发的 Developer ID 证书在 2027 年 2 月 1 日后不能再用来签名，要[换成 G2 证书](https://developer.apple.com/help/account/certificates/replace-developer-id-certificates)。Mac 版和手机版共用 `app.waftmail.sync` 这个位置，要用同一个团队签名。

在仓库的 Actions **Variables** 中配置 `WAFT_UPDATER_PUBLIC_KEY`，使用 Tauri 生成的公钥内容。在 `macos-release` 和 `windows-release` 的 **Secrets** 配置同一把 `TAURI_SIGNING_PRIVATE_KEY`，以及使用私钥密码时的 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。正式构建从这组配置启用两平台的签名更新包，发布任务使用公钥验证签名绑定的版本与文件字节。生产私钥由维护者保管和备份。[Tauri 更新签名](https://v2.tauri.app/plugin/updater/#signing-updates)

Windows 当前发布未做 Authenticode 签名的 x64 NSIS 安装包。验收时用 `Get-AuthenticodeSignature -LiteralPath .\Waft_0.1.1_x64-setup.exe` 检查实际状态，文件名用对应发布版本。接入 Authenticode 后分别验证应用和安装包，并同步更新发布说明。[Tauri Windows 签名文档](https://v2.tauri.app/distribute/sign/windows/)

新添加的 Gmail 账号使用 Google 应用专用密码，通过 IMAP/SMTP 连接。发布构建无需设置 Google OAuth 客户端变量。Gmail 添加界面和中英文 README 提供了开启两步验证和创建应用专用密码的入口。

官方包的 Outlook 登录使用 Waft 自己的 Microsoft Entra **移动和桌面应用程序**注册。在 Entra 中选择支持任意组织目录和个人 Microsoft 账户，添加回调 `http://localhost/oauth/callback`。Waft 在授权时使用动态端口。配置 Microsoft Graph 的委托权限 `User.Read`、`Mail.ReadWrite` 和 `Mail.Send`，将 Application (client) ID 写入仓库的 Actions 变量 `WAFT_OUTLOOK_CLIENT_ID`，供三平台打包使用。Waft 使用 PKCE 和用户逐一授权。[Microsoft 应用注册](https://learn.microsoft.com/en-us/graph/auth-register-app-v2) · [Microsoft 回调地址规则](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url)

## 在独立虚拟机验证候选签名

1. 在验收分支 `gpui-acceptance` 用独立提交尾行 `GPUI-Gaps: candidate-policy` 运行签名预检。预检只有仓库读取权限，检查候选和发布流程的边界，并用已配置的公钥验证当前稳定版的两个 Mac 更新归档和 Windows 安装器。两种验签实现都要通过，改动过字节的副本必须被拒绝。
2. 经授权后，只为通过预检且包含当前 main 的验收分支顶端提交创建一次轻量候选标签，例如 `v0.5.0-rc.1`。标签公开可见。它只运行 [GPUI signed candidate](../.github/workflows/gpui-candidate.yml)，不触发正式发布。分支、旧标签和正式标签都不能进入候选签名模式。不可移动、复用已推送的标签。
3. 工作流在 GitHub 托管虚拟机上使用现有发布环境。两种 Mac 检查开发者签名、公证和更新签名，Windows 检查更新签名，Linux 分别核对 DEB 与 AppImage。各平台在本机验证包摘要，并用已发布的旧程序和示例库进行离线接管、复开及回退。安装包仅留在临时虚拟机内，不写入缓存或 Actions 附件，不创建 Release，不触碰 Latest。
4. 候选检查不写入升级放行表。离线换包不能证明原应用内更新、保留有效登录和联网同步。正式发布仍需独立验收这些路径、检查升级证据和 main CI，并对实际发布文件重新验签。

### 隔离账号接管专项

在签发下一份候选之前，可用 `GPUI installed upgrade rehearsal` 复用已有检查包。清单设置 `"sync": true`，`packages` 只列本次缺少验证的平台，`revisions` 用相同平台名逐项指定原始检查包的完整提交。示例见验收分支的 [演练请求](../.github/gpui-transition.json)。签名候选在最终包验签后运行同一组账号检查。脚本只在 GitHub 托管的临时虚拟机中使用刚创建的示例库。

- 测试程序给旧版的数据库和系统凭据存储写入三个随机生成的测试身份，分别使用密码、应用密码和未过期的 IMAP OAuth 令牌。只连接本机测试 IMAP 服务，禁用发送。
- 旧版复开、GPUI 接管、强退后重开和回退后，分别检查三个账号的重新认证、新邮件、同步时间、历史记录、全文索引、草稿和附件。Windows 被动安装前准备新邮件，确保检验安装器自动重启的进程。
- 分开核对旧版应用实际创建的凭据、服务商令牌刷新、发件账号的身份验证和应用内更新入口。合成 IMAP 收取结果不能单独放行。未通过的项目保留原始判定，只修正有证据的故障，复用已归档的检查包做定向复测。

## 执行正式发布

先执行 `bash native/scripts/ci/check-version.sh` 和 `python3 -B native/scripts/ci/check-upgrade-acceptance.py`。检查没有通过时保留现有稳定版。验收分支可用提交尾行 `GPUI-Gaps: apple-package intel-package windows-package linux-package` 选择平台打包，按需加上对应的 `apple-upgrade`、`intel-upgrade`、`windows-upgrade`、`linux-upgrade` 做隔离数据与凭据检查。只重测需要检查的项目。分支产物中的 `test` 用于隔离安装，`production` 仅用于检查正式身份且无发行签名。两者都不发给用户。

首次启动或正式标识的安装行为有修改时，用 `GPUI-Gaps: apple-installed intel-installed windows-installed linux-installed` 中对应的项，仅生成并安装最新正式标识检查包。仅在 GitHub 托管的全新虚拟机中执行。该检查没有发布权限，不使用正式密钥，不替代发版工作流中的验签和公证检查。

生成候选后用 `GPUI installed upgrade rehearsal` 复用对应平台的包。输入示例为 `{"previous":"0.4.8","packages":{"apple":49598929729,"intel":49598929729,"windows":49598929729,"deb":49598929729,"AppImage":49598929729}}`。跨提交复核时，额外用 `revision` 指定完整的 40 位原始提交号，复核结果只归属该版本。每个平台只填写实际成功生成安装包的 `Native client` 运行号。验收分支也可单独提交 `.github/gpui-transition.json` 发起同一演练。脚本校验来源和文件摘要，加载已发布版本创建的示例数据库，分别检查 GPUI 接管、复开、退回旧程序。它不会写入升级放行记录，仍须在隔离环境验证实际签名、应用内更新、登录和同步。

1. 在 GitHub Actions 从 `main` 运行 **Desktop release**，常规发版将 `resume_run` 留空。工作流从项目版本确定标签并在发布时创建。也可给通过检查的候选提交推送相同版本的标签。
2. 查看各平台任务的结果。macOS 验证 DMG 布局和公证票据，并从更新归档中核验 `.app` 的签名、Team ID、票据和架构。Windows 验证 NSIS 安装、启动、数据库创建和卸载。Linux 验证 DEB 的安装和卸载以及 DEB、AppImage 在虚拟显示器中的启动。
3. 工作流用同一公钥验证当前稳定版和新版本的三个更新目标，再把五个安装包、两个 macOS 更新归档、三个更新目标的签名、`latest.json`、`SHA256SUMS.txt` 和 `LICENSE` 上传到同一 Release。核对附件名称后公开，并从公开的 `Latest` 下载清单复查。
4. 从 Release 重新下载安装包与更新附件，核对标签、更新说明和实际签名状态。在附件所在目录用 `shasum -a 256 -c SHA256SUMS.txt` 比对校验值。Windows 可用 `Get-FileHash -Algorithm SHA256 -LiteralPath .\Waft_0.1.1_x64-setup.exe` 核对指定版本的安装包。按[发布候选验收](testing.md#发布候选验收)记录平台实测。

5. 用正式版的提交构建并部署官网。在两个域名核对五个安装包直链与同一个 GitHub Release 一致，并模拟发布接口不可用，核对下载入口仍可打开最新正式版。[官网下载与部署](../web/README.md#下载与发版)

发布说明记录用户能感知的变更、安装包适用的系统与架构、签名状态，以及需要用户操作的迁移步骤。验收记录附版本、提交、Actions 运行记录和实际覆盖。

## 重试与修订

公开版本的文案勘误可直接编辑 Release 正文。同步更新仓库内的对应版本说明，保留该版本原有的标签、安装包、签名和校验值。涉及应用或安装包内容的修订使用新标签。

| 情况 | 处理 |
| --- | --- |
| 构建、平台检查或公证出现临时失败 | 在同一候选提交重跑对应任务。若要改代码，先让新提交通过 `main` 的 CI，并按版本与标签规则发版。 |
| 发版构建期间 `main` 的 CI 失败 | 重跑失败的 CI 任务。十分钟内重跑时，发版运行继续等待并在通过后公开。超过后 `CI on main` 失败且不公开：等 CI 通过，再由 `main` 运行 **Desktop release** 并在 `resume_run` 填入这次发版的运行 ID，公开已构建并验收的安装包。 |
| 全部构建目标已成功，上传或公开失败 | Actions 产物保留 1 天。到期前可由 `main` 再次运行 **Desktop release**，在 `resume_run` 填入本仓库由 `main` 发起且已完成的发版运行 ID。工作流会核对来源、候选源码和构建结果。到期后重新打包。 |
| 存在同标签 Release | 工作流只能补齐自身创建并带标记的草稿。维护者先核对该标签是否仍对应候选提交。公开后的修订走更高版本。 |
| 发布后发现回归 | 记录受影响的平台、版本和数据兼容性，保留已验证的安装包，按更高版本发修订。应用内更新启用后，按[更新恢复策略](automatic-updates.md#恢复与密钥管理)处理更新入口。 |
