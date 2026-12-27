# Waft for Android

安卓版，用 Kotlin 和 Jetpack Compose 编写，支持 Android 10 及更新的 64 位手机、折叠屏和平板。收发信、数据库、安全检查、AI 和翻译与桌面版共用一份 Rust 代码，见[手机版说明](../README.md)。

## 运行

需要 JDK 21、[rustup](https://rustup.rs/) 和 Android SDK。App 只有 ARM64 版本，在 Apple 芯片的 Mac 上可以直接用模拟器，其他电脑接一台手机更方便。

1. 安装编译共用代码要用的 Rust，版本与 [`bridge/rust-toolchain.toml`](bridge/rust-toolchain.toml) 一致：

   ```sh
   rustup toolchain install 1.100.1 --target aarch64-linux-android
   ```

2. 安装 NDK，版本与 [`gradle/libs.versions.toml`](gradle/libs.versions.toml) 一致。在 Android Studio 的 SDK Manager 里勾选，或者：

   ```sh
   sdkmanager "ndk;28.2.13676358"
   ```

3. 用 Android Studio 打开 `mobile/android`，选一台设备，运行。命令行是 `./gradlew :app:installDebug`。

第一次运行要编译共用的 Rust 代码，会多花几分钟，之后只编译改动过的部分。

### 虚构邮箱

运行后是空的，从添加邮箱开始。想直接看到内容，就用下面的地址打开。App 会打开一个虚构的邮箱，不联网，也不碰真实账号，每次启动都从头开始：

```sh
adb shell am start -n app.waftmail.android.debug/app.waftmail.MainActivity -d "waft-demo://inbox?theme=dark"
```

`inbox` 可以换成别的画面，例如 `compose`、`settings`，名称在各功能文件夹的 `*Scenes.kt` 里。不写 `theme` 就跟随系统。只有调试版认识这个地址。

### 本机设置

因人而异的设置写进 `local.properties`，这个文件不进 Git。也可以用同名的环境变量。用不到的行可以不写：

```properties
# Microsoft 登录的 Application (client) ID
WAFT_OUTLOOK_CLIENT_ID=00000000-0000-0000-0000-000000000000
# Google 登录的 client ID
WAFT_GMAIL_CLIENT_ID=000000000000-example.apps.googleusercontent.com
```

没有 `WAFT_OUTLOOK_CLIENT_ID` 就加不了 Outlook 邮箱。没有 `WAFT_GMAIL_CLIENT_ID`，Gmail 仍可以用应用专用密码添加。怎么申请见[发版手册](../../docs/releasing.md)。

### 正式包

`./gradlew :app:assembleRelease` 生成精简过的安装包，不含虚构邮箱。公开的安装包放在官网，用一条命令发布，见[官网说明](../../web/README.md#发布安卓新版)。

只有负责发布的电脑上有签名密钥，在那里打出来的正式包会自动签名。别的电脑打出来的没有签名，不能安装，只能用来检查能不能编译。换一台电脑发布时：

1. 把密钥文件放在仓库外面，在 `~/.gradle/gradle.properties` 里写上它的位置，路径不要有中文：

   ```properties
   WAFT_ANDROID_KEY=/Users/me/Documents/Waft-Android-Signing/waft-android.keystore
   ```

2. Mac 把密码存进钥匙串，名称是 `Waft Android signing key`。其他系统在同一个文件里加一行 `WAFT_ANDROID_KEY_PASSWORD`。

密钥只有一把，公开发布后不能更换：手机只接受同一把密钥签的更新。下载的安装包是不是我们签的，可以这样核对：

```sh
apksigner verify --print-certs app-release.apk
# SHA-256：879130bab120ece8ef3a00711f4fb7d98f6194449b66769db811c35f58fa0398
```

## 目录

| 位置 | 内容 |
| --- | --- |
| [`app/`](app) | App 本身 |
| [`bridge/`](bridge) | 把共用的 Rust 代码编译成 `libwaft.so`，Kotlin 用 JSON 调用它。接口与 iPhone 版相同，见 [`ios/Bridge`](../ios/Bridge) |
| [`measure/`](measure) | 测量启动和滚动，检查读屏软件，生成安装时预先编译的清单 |
| [`scripts/`](scripts) | 编译共用代码、管理界面文字、测量 |

`app/src/main/kotlin/app/waftmail` 里：

| 位置 | 内容 |
| --- | --- |
| `core/` | 调用共用代码，以及它返回的数据 |
| `stores/` | 各页面共用的数据、跳转和邮件操作，都从 `app` 取用 |
| `ui/` | 颜色、动画、文字和控件 |
| `mail/` | 邮件正文、图片、附件和链接 |
| `system/` | 剪贴板、震动、权限、屏幕锁等系统能力 |
| `shell/` | 窗口里放几页、放在哪、怎么切换，以及页面和地址的对应关系 `Pages.kt` |
| `features/` | 各个功能的页面：邮箱和列表、阅读、写信、搜索、账号、设置、系统功能 |

`features` 里的文件夹互不引用。要打开别处的页面，用 `app.router`；页面和地址的对应关系只写在 `shell/Pages.kt`。

正文的脚本和样式直接用 iPhone 版的 [`ios/Shared/Mail`](../ios/Shared/Mail)，编译时放进 App。

## 大屏幕和折叠屏

用哪种布局只在 [`shell/Plan.kt`](app/src/main/kotlin/app/waftmail/shell/Plan.kt) 里决定，只看窗口大小和折痕，不看机型。各个页面不自己判断设备：

| 窗口 | 布局 |
| --- | --- |
| 手机、折叠屏的外屏、竖向折叠屏、很窄的分屏 | 一次一页 |
| 展开的折叠屏、横过来的手机、竖着的平板 | 左边列表，右边邮件，中间的线可以拖动 |
| 半折成书本，折痕是竖的 | 两页各占一半，折痕处不放内容 |
| 半折立在桌上，折痕是横的 | 上半屏邮件，下半屏列表；写信时下半屏是键盘和工具 |
| 平板、三折屏，窗口宽 1000 dp 以上 | 邮箱、列表、邮件三栏 |

写页面时要留意：

- **可用空间：** 页面从 `LocalRoom` 知道自己有多宽、多高，系统栏和折痕占了哪里，不要用屏幕尺寸。
- **弹出的卡片：** 用 `FittedSheet` 和 `SheetHeader`。放在底部还是中间、放在哪一半屏幕，由外壳决定。键盘弹出后高度不够时，标题和按钮会先让位，保证看得见正在填的那一行。自己排版的卡片用 `SheetColumn`，可以让位的部分包上 `GivesWay`。
- **返回：** 页面和弹出的卡片按打开的先后排成一列，记在 [`stores/Router.kt`](app/src/main/kotlin/app/waftmail/stores/Router.kt)，显示在窗口的哪里由这一列推算。返回总是关掉最后打开的那个。从卡片里打开页面时直接调用 `push`，不要先关掉卡片，否则返回时会跳过它。
- **折叠、旋转、改窗口大小时：** 界面不会重新创建，页面留在原处，只是换位置。系统结束进程后再回来，由 `Router` 恢复打开的页面。读到哪、打开了什么，存进 `app.router.memory(of)`。
- **写信和问 AI：** 有两页时，它们占其中一页，原信留在旁边；放不下时是弹出的卡片。页面只管调用 `present` 或 `compose`。
- **外接键盘和鼠标：** 快捷键都在 [`ui/Shortcuts.kt`](app/src/main/kotlin/app/waftmail/ui/Shortcuts.kt)。Tab 和方向键只在最上面一层里移动，由 [`shell/Layers.kt`](app/src/main/kotlin/app/waftmail/shell/Layers.kt) 负责。页面里滚动的部分加上 `Modifier.underBars()`，方向键才能从顶栏和底栏进到里面。可以选中的文字用 `Selectable`，键盘移动时会跳过它。键盘和滚轮也会让内容滚动，但不会像手指那样松开，所以跟着手指拉动的东西（例如下拉收信）只在 `Finger.isMoving` 时才动。
- **读屏软件（TalkBack）：** 打开一页时焦点先到标题，返回时回到刚才那一项，由 [`shell/ScreenReader.kt`](app/src/main/kotlin/app/waftmail/shell/ScreenReader.kt) 负责。所以每个页面都要有标了 `heading()` 的标题。只有图的按钮要写 `contentDescription`；`pressable` 的 `label` 说的是点两下会做什么，不是名字。

## 离开 App 之后

没有推送服务器，新邮件靠手机自己去收。为了省电，App 不在屏幕上时不保持连接。这部分在 [`features/system`](app/src/main/kotlin/app/waftmail/features/system) 里：

| 情况 | 怎么做 | 代码 |
| --- | --- | --- |
| 刚离开的一分钟 | 连接还开着，收到登录验证码就通知 | `Presence.kt` |
| 信还没发完 | 用前台服务继续发，最多 3 分钟，从最近任务里划掉 App 也不会中断。Android 12 起超过 10 秒才显示通知 | `Sending.kt` |
| 归档、删除等操作还没传到服务器 | 有网络时由系统任务继续，重启手机后也会补上 | `MailJob.kt` |
| 之后的新邮件 | 系统最快每 15 分钟叫醒 App 收一次，App 用得越少间隔越长 | `MailJob.kt` |
| 稍后处理的邮件到时间了 | 系统闹钟叫醒 App，把信放回收件箱并通知。Android 14 起要用户在系统设置里允许“闹钟和提醒”才能准到分钟，否则最多晚 10 分钟，手机深度休眠时最多晚 1 小时 | `Returning.kt` |

发送途中被强行结束的信不会自动重发，以免对方收到两封。App 会通知用户，让用户核对后再决定。

## 修改

- **界面文字：** 写页面时先直接写中文，例如 `str("收件箱")`，再运行 `python3 scripts/strings.py adopt`。脚本会把文字放进资源，译文取自 iPhone 版。iPhone 版没有的，按提示用 `strings.py add` 补齐六种语言。`strings.py check` 检查有没有遗漏和多余。
- **图标：** 用 [Material Symbols](https://fonts.google.com/icons) 的 Rounded 样式，存成 `res/drawable/ic_<名称>.xml`。邮箱图标与 iPhone 版相同，出处见 [iPhone 版说明](../ios/README.md#修改)。
- **旧系统：** 正文由系统的 WebView 显示，很多手机从不更新它。80 版以后都要能完整显示，缺的功能补在 [`assets/mail/mail-old.js`](app/src/main/assets/mail/mail-old.js)。更旧的只显示原样，没有 WebView 时显示纯文字。150 版以前的 WebView 有个缺陷，读屏软件有时读不到刚载入的正文，所以 `MailPage.kt` 让正文晚一点才对读屏软件出现。
- **共用代码：** 改动 `native/` 或 `src-tauri/` 会同时影响桌面版和 iPhone 版，需要一起测试。

## 测试

```sh
./gradlew :app:testDebugUnitTest :app:lintDebug
python3 scripts/strings.py check
```

共用代码的接口另有一组测试，在 [`ios/Bridge`](../ios/Bridge) 里运行 `cargo test`。

改动阅读页、列表或页面切换后，接一台装有 TalkBack 的设备，再运行 `./scripts/measure.sh reader`。它自己打开 TalkBack，检查每封信的正文都读得到，打开、返回和归档之后焦点停在该停的地方，测完还原。约一分半钟。

改动布局后，至少在这些设备上各看一遍，折叠屏还要试展开、合上和半折：普通手机、横向和竖向折叠屏、阔折叠屏、平板，以及一个 Android 10 的手机。

## 测量

接上设备后运行。测的是带虚构邮箱的正式包，会装在旁边，不影响已有的 App。只比较同一台设备上的数字：

```sh
./scripts/measure.sh speed     # 启动要多久，滚动和打开邮件跟不跟得上
./scripts/measure.sh profile   # 重新生成预先编译的清单，首屏有较大改动后运行
```
