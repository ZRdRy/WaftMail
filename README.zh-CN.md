# ![Waftmail —— 极速、安静的现代邮箱客户端。](docs/assets/waftmail-banner.webp)

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong>
</p>

<p align="center">把几个邮箱放进同一个收件箱。在电脑上翻旧信，出门用手机回邮件。</p>

<p align="center">各端共用一套 Rust 邮件核心。桌面版用 <a href="https://www.gpui.rs/">GPUI</a> 绘制界面，iPhone 和 iPad 版用 SwiftUI，Android 版用 Jetpack Compose。</p>

<p align="center">
  <a href="#下载与登录"><strong>下载与登录</strong></a> ·
  <a href="#手机与平板">手机与平板演示</a> ·
  <a href="#从源码运行">从源码运行</a> ·
  <a href="#参与贡献">参与贡献</a>
</p>

![Waft 主窗口，显示示例邮箱：左侧文件夹、中间邮件列表和右侧打开的邮件（英文界面）](docs/assets/waftmail-screenshot-en.png)

## 手机与平板

[在网页上试用手机版](https://waftmail.app/#phone) · [iPhone 和 iPad 加入 TestFlight 公测](https://testflight.apple.com/join/9FqReZdN) · [Android 下载 APK](https://waftmail.app/#download)

在 **iPhone** 上滑一下归档，在 **iPad** 上把附件拖进回信，展开 **iPhone Duo** 就能左右对照原文和译文。三段录屏用的都是示例邮件。

<table>
<tr>
  <td width="38%" align="center">

https://github.com/user-attachments/assets/61014d80-dc69-4734-bc3d-ba5b4dc3687b

  </td>
  <td width="62%" align="center">

https://github.com/user-attachments/assets/ff42a7c4-caaf-4982-9e38-c3fc5dfd78d1

https://github.com/user-attachments/assets/878fa34f-b68c-4588-9070-b715fcf35961

  </td>
</tr>
</table>

## 日常邮件

- **找邮件**时，可以在本机搜索主题和正文，也可以按账号、文件夹或会话翻阅。
- **写信和回信**时，可以保存草稿、核对回复对象，转发时带上原邮件的附件。
- **读到陌生邮件**时，可以查看发件人、可疑链接和跟踪像素的提示，再决定如何处理。
- **遇到外文或想润色草稿**时，可以按需配置翻译服务或 AI 模型。
- **在 macOS、Windows 和 Linux 上让本机 Agent 查邮件**，可以在设置中勾选多个邮箱或授权全部邮箱（含以后新增的邮箱），并选择是否允许保存回复草稿。 [Agent CLI 使用说明](docs/agent-cli.md)

## 下载与登录

桌面版安装包在 [GitHub Releases](https://github.com/peng2132/WaftMail/releases)，也可以[从源码运行](#从源码运行)。

| 平台 | 安装包 |
| --- | --- |
| Apple 芯片 Mac | 下载 `*_aarch64.dmg`，打开后将 Waft 拖入「应用程序」。 |
| Intel 芯片 Mac | 下载 `*_x64.dmg`，打开后将 Waft 拖入「应用程序」。 |
| Windows x64 | 下载 `*_x64-setup.exe`。发布说明会标明签名状态。 |
| Linux x64 | Ubuntu 或 Debian 用户可安装 `.deb`，也可为 `.AppImage` 添加执行权限后运行。 |
| iPhone 和 iPad | [加入 TestFlight 公测](https://testflight.apple.com/join/9FqReZdN)，支持 iOS 26、iPadOS 26 及以上版本。 |
| Android | [官网下载 APK](https://waftmail.app/#download)，支持 Android 10 及以上版本的 64 位 ARM 手机、折叠屏和平板。 |

- **Gmail**。在 Waft 里选择「添加邮箱 → Gmail」。先[开启 Google 两步验证](https://myaccount.google.com/signinoptions/two-step-verification)，再[创建应用专用密码](https://myaccount.google.com/apppasswords)，应用名称填 `Waft`。回到 Waft，填入邮箱地址和生成的 16 位密码。部分工作或学校账号，以及启用了高级保护的账号，可能无法创建应用专用密码。 [Google 应用专用密码帮助](https://support.google.com/accounts/answer/185833?hl=zh-Hans)
- **Outlook**。选择「Outlook → 继续使用 Microsoft 登录」，在浏览器完成授权。工作或学校账号可能需要管理员批准。
- **其他邮箱**。用 IMAP 或 POP3 收信，用 SMTP 发信。按服务商要求填写服务器配置和应用专用密码。

Linux 登录需要桌面会话提供可用的 Secret Service，例如 GNOME Keyring。

## 数据与隐私

邮件索引和草稿保存在本机数据库，邮箱凭据与服务密钥由系统加密保护。邮件和草稿的同步直连对应邮箱服务商。开启翻译或 AI 功能时，相关请求会交给你配置的服务处理。

## 从源码运行

手机和平板的编译步骤见 [iPhone 和 iPad 版](mobile/ios/README.md)与 [Android 版](mobile/android/README.md)。

桌面应用的代码在 [`native/`](native) 目录。先安装 [rustup](https://rustup.rs/)，Rust 版本由 [`native/rust-toolchain.toml`](native/rust-toolchain.toml) 指定。

- **macOS** 需要安装 Xcode。GPUI 的着色器要用 Xcode 自带的 Metal 编译器构建，只装命令行工具不够。
- **Windows x64** 需要 MSVC 和 Windows SDK，可以通过 Visual Studio Build Tools 安装。
- **Linux x64** 需要 Vulkan 驱动。Ubuntu 或 Debian 上还要安装以下开发库：

  ```sh
  sudo apt-get install pkg-config libssl-dev libdbus-1-dev libfontconfig-dev libfreetype-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
    libgtk-3-dev libxdo-dev libayatana-appindicator3-dev
  ```

```sh
git clone https://github.com/peng2132/WaftMail.git
cd WaftMail/native
cargo run --release -p waftmail-native
```

运行后会打开一个示例邮箱，里面都是虚构的邮件。想添加自己的邮箱，可以给应用指定一个数据目录：`cargo run --release -p waftmail-native -- --data-dir ~/waft-dev`。从源码运行的版本不会打开已安装 Waft 的邮箱数据，邮箱密码也只在本次运行期间保存在内存里。

## 参与贡献

欢迎在 [Issues](https://github.com/peng2132/WaftMail/issues) 报告问题或提出建议。准备改代码时，请查看[贡献指南](CONTRIBUTING.zh-CN.md)、[AI 开发规则](AGENTS.md)和[测试要求](docs/testing.md)。

安全问题请按[安全政策](SECURITY.zh-CN.md)私下报告。测试、发版和应用内更新见[文档索引](docs/README.md)。

项目代码采用 [Apache License 2.0](LICENSE)。

## 社区

- [LINUX DO](https://linux.do/)：交流使用经验、反馈问题与建议。
