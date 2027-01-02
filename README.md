# ![Waftmail — The fast, quiet email client.](docs/assets/waftmail-banner-en.webp)

<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">One inbox for all your accounts, on your computer, phone, or tablet.</p>

<p align="center">All apps share a Rust mail engine. Waft uses <a href="https://www.gpui.rs/">GPUI</a> on desktop, SwiftUI on iPhone and iPad, and Jetpack Compose on Android.</p>

<p align="center">
  <a href="#download-and-connect"><strong>Download and connect</strong></a> ·
  <a href="#phones-and-tablets">Mobile demos</a> ·
  <a href="#run-from-source">Run from source</a> ·
  <a href="#contributing">Contributing</a>
</p>

![Waft's main window showing a sample mailbox: the folder sidebar, the message list, and an open message](docs/assets/waftmail-screenshot-en.png)

## Phones and tablets

[Try the interactive demo](https://waftmail.app/#phone) with sample mail, [join the iPhone and iPad beta](https://testflight.apple.com/join/9FqReZdN), or [get the Android APK](https://waftmail.app/#download).

Swipe to archive on **iPhone**, drag an attachment into a reply on **iPad**, or compare a translation with the original on **iPhone Duo**. The recordings use the Chinese interface and sample messages.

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

## Everyday email

- **Find a message** with local search across subjects and message bodies. Browse mail by account, folder, or conversation.
- **Pick up where you left off** with saved drafts. Check who will receive a reply and carry original attachments when forwarding.
- **Check unfamiliar mail** with notices about senders, suspicious links, and tracking pixels.
- **Translate a message or polish a draft** with the translation service or AI model you configure.
- **Use a local agent on macOS, Windows, and Linux** to search selected mailboxes or all current and future mailboxes and optionally save reply drafts. [Agent CLI guide](docs/agent-cli.md#english)

## Download and connect

Desktop installers are available on [GitHub Releases](https://github.com/peng2132/WaftMail/releases). You can also [run Waft from source](#run-from-source).

| Platform | Installer |
| --- | --- |
| Apple silicon Mac | Download `*_aarch64.dmg`, open it, and drag Waft to Applications. |
| Intel Mac | Download `*_x64.dmg`, open it, and drag Waft to Applications. |
| Windows x64 | Download `*_x64-setup.exe`. See the release notes for its signing status. |
| Linux x64 | Install the `.deb` on compatible Ubuntu or Debian systems, or make the `.AppImage` executable and run it. |
| iPhone and iPad | [Join the TestFlight beta](https://testflight.apple.com/join/9FqReZdN). Requires iOS 26 or iPadOS 26 or later. |
| Android | [Download the APK](https://waftmail.app/#download) for 64-bit ARM phones, foldables, and tablets running Android 10 or later. |

- **Gmail**. In Waft, choose **Add account → Gmail**. [Turn on Google 2-Step Verification](https://myaccount.google.com/signinoptions/two-step-verification), then [create an app password](https://myaccount.google.com/apppasswords) named `Waft`. Enter your Gmail address and the generated 16-character password. Some work or school accounts and accounts with Advanced Protection may not offer app passwords. [Google app password help](https://support.google.com/accounts/answer/185833)
- **Outlook**. Choose **Outlook → Continue with Microsoft** to authorize Waft in your browser. Work or school accounts may require administrator approval.
- **Other providers**. Use IMAP or POP3 for incoming mail and SMTP for outgoing mail. Enter an app password if your provider requires one.

Signing in on Linux requires a desktop Secret Service such as GNOME Keyring.

## Data and privacy

Waftmail stores its mail index and drafts in a local database. The operating system protects account credentials and service keys. Mail and drafts sync directly with your email provider. When you enable translation or AI features, those requests go to the service you configured.

## Run from source

For mobile builds, see the [iPhone and iPad guide](mobile/ios/README.md) or the [Android guide](mobile/android/README.md). Both guides are in Chinese.

The desktop app lives in [`native/`](native). Install [rustup](https://rustup.rs/). [`native/rust-toolchain.toml`](native/rust-toolchain.toml) pins the Rust version.

- **macOS** requires Xcode. GPUI's shaders are built with its Metal compiler, which the Command Line Tools don't include.
- **Windows x64** requires MSVC and the Windows SDK, for example from the Visual Studio Build Tools.
- **Linux x64** requires a Vulkan driver and these development packages on Ubuntu or Debian:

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

This opens a sample mailbox with made-up messages. To add your own accounts, give the app a folder for its data: `cargo run --release -p waftmail-native -- --data-dir ~/waft-dev`. A build from source never opens the installed Waft's mailbox, and it keeps account passwords in memory for that run only.

## Contributing

Bug reports and ideas are welcome in [Issues](https://github.com/peng2132/WaftMail/issues). Before making changes, read the [contribution guide](CONTRIBUTING.md), [AI development rules (Chinese)](AGENTS.md), and [testing requirements (Chinese)](docs/testing.md).

Report vulnerabilities privately as described in the [security policy](SECURITY.md). The [documentation index](docs/README.md) links to testing, releases, and desktop updates.

Waftmail is licensed under the [Apache License 2.0](LICENSE).

## Community

- [LINUX DO](https://linux.do/): Share your experience, report issues, and suggest improvements.
