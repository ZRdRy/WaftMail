# Waft for iPhone and iPad

iPhone 和 iPad 版，用 SwiftUI 编写，支持 iOS 26、iPadOS 26 及更新的系统，也适配了可以折叠的 iPhone Duo。收发信、数据库、安全检查、AI 和翻译与桌面版共用一份 Rust 代码，见[手机版说明](../README.md)。

## 运行

需要一台 Apple 芯片的 Mac、Xcode 27 和 [rustup](https://rustup.rs/)。

1. 安装编译共用代码要用的 Rust，版本与 [`Bridge/rust-toolchain.toml`](Bridge/rust-toolchain.toml) 一致：

   ```sh
   rustup toolchain install 1.100.1 --target aarch64-apple-ios-sim --target aarch64-apple-ios
   ```

2. 用 Xcode 打开 `Waft.xcodeproj`，选一个 iPhone 或 iPad 模拟器，运行。

第一次运行要编译共用的 Rust 代码，会多花几分钟，之后只编译改动过的部分。

### 虚构邮箱

运行后是空的，从添加邮箱开始。想直接看到内容，就在 Xcode 的 **Product › Scheme › Edit Scheme › Run › Arguments** 里勾上 `-demo`：App 会打开一个虚构的邮箱，不联网，也不碰真实账号，每次启动都从头开始。

调试时还能加这几个参数，仅限 Debug 版本：

| 参数 | 作用 |
| --- | --- |
| `-scene <名称>` | 直接打开虚构邮箱的某个画面，例如 `-scene compose`。名称在各功能文件夹的 `*Scenes.swift` 里 |
| `-theme dark` | 用深色外观打开 |
| `-width <点数>` | 把 App 限制在这个宽度里，用来看 iPad 上较窄的窗口；小于 600 时按窄屏显示，和左右分屏一样 |

### 本机设置

因人而异的设置写进 `Config/Local.xcconfig`，这个文件不进 Git。用不到的行可以不写：

```
// 签名用的 Team ID
DEVELOPMENT_TEAM = ABCDE12345
// 你自己的 App 标识，两个扩展会在后面加上各自的部分
WAFT_BUNDLE_ID = com.example.waft
// Microsoft 登录的 Application (client) ID
WAFT_OUTLOOK_CLIENT_ID = 00000000-0000-0000-0000-000000000000
// 没有付费的开发者账号时写 NO，签名里就不带 iCloud
WAFT_ICLOUD = NO
```

没有 `WAFT_OUTLOOK_CLIENT_ID` 就加不了 Outlook 邮箱，其他邮箱不受影响。怎么申请见[发版手册](../../docs/releasing.md)。

### 装到自己的 iPhone 或 iPad

在本机设置里填好 Team ID 和 App 标识，接上设备运行。

如果签名时提示账号不支持某项通知能力，从 [`App/Waft.entitlements`](App/Waft.entitlements)（`WAFT_ICLOUD = NO` 时是 [`App/WaftWithoutICloud.entitlements`](App/WaftWithoutICloud.entitlements)）里删掉它，App 会改发普通通知。

### iCloud 同步

“设置 › 备份与同步”里的 iCloud 同步要用开发者账号签名才有：App 标识打开 iCloud（键值存储），签名里带上键值存储和共用的钥匙串组。没有签名、`WAFT_ICLOUD = NO` 或在模拟器里运行时，这个开关不显示。

- 和 Mac 版共用的位置叫 `app.waftmail.sync`，前面会加上 Team ID，所以两个 App 要用同一个账号签名。
- Debug 版用 `app.waftmail.sync.test`，不会碰到平时用的邮箱。
- 在模拟器里试：`-demo` 里有一个虚构的 iCloud。想让两台模拟器或 Mac 版互相同步，给 Debug 版设置环境变量 `WAFT_TEST_ICLOUD_DIR`，几边都指向同一个文件夹，它就代替 iCloud。
- 在真机上试：加上 `-fresh`，Debug 版会像在新手机上一样从空的开始，用真的服务器和 iCloud，同时不动你自己的邮箱。再加上 `-scene icloud-live`，它会自己带回 iCloud 里的邮箱、存一个模板传给别的设备，并把每次变化打印出来。

同步的内容、加密和冲突的处理写在共用代码的 [`icloud`](../../native/crates/waftmail-core/src/icloud/mod.rs) 模块里。

## 目录

| 位置 | 内容 |
| --- | --- |
| [`App/`](App) | 入口、首屏，以及页面和地址的对应关系 `Pages.swift` |
| [`Features/`](Features) | 各个功能的页面：邮箱和列表、阅读、写信、搜索、账号、设置、系统功能 |
| [`Shared/`](Shared) | 各页面共用的数据、跳转、邮件操作和控件 |
| [`Widgets/`](Widgets) | 灵动岛和锁屏上的登录验证码 |
| [`CodeNotice/`](CodeNotice) | 展开验证码通知时看到的内容 |
| [`Config/`](Config) | 构建设置里因人而异的部分 |
| [`Bridge/`](Bridge) | 把共用的 Rust 代码编译成静态库 `libwaft_core.a`，Swift 用 JSON 调用它 |
| [`Fixtures/`](Fixtures) | 虚构邮箱的内容 |
| [`Tests/`](Tests) | 单元测试 |

`Features` 里的文件夹互不引用。要打开别处的页面，用 `app.router`；页面和地址的对应关系只写在 `App/Pages.swift`。

## 打开和返回

返回总是回到刚离开的那一步，看到哪、写了什么都还在。所以打开页面时不先关掉眼前的东西：

| 方法 | 用在哪里 |
| --- | --- |
| `push` | 往里走一层，例如从列表打开一封信 |
| `visit` | 中途去看一眼别的页面，例如写信时去 AI 设置。眼前是页面时和 `push` 一样；是弹出的卡片时，在上面再开一层 |
| `show` | 换个地方重新开始，例如点通知，或加好邮箱后进入收件箱。打开着的页面都会收起 |

## 大屏幕和折叠屏

放得下的时候，左边是列表，右边是打开的内容。用哪种布局只在 [`App/RootView.swift`](App/RootView.swift) 的 `MainPages` 里决定，各个页面不自己判断设备：

| 屏幕 | 布局 |
| --- | --- |
| 普通 iPhone、合上的 iPhone Duo、很窄的 iPad 窗口 | 一次一页 |
| 展开的 iPhone Duo、不到 1000 点宽的 iPad 窗口 | 左边列表，右边邮件 |
| 半折立在桌上的 iPhone Duo，折线是横的 | 上半屏邮件，下半屏列表；写信时下半屏是键盘 |
| 更宽的 iPad 窗口 | 邮箱、列表、邮件三栏 |

写页面时要留意：

- **折线：** 页面从 `GeometryProxy.fold`（[`Shared/UI/Fold.swift`](Shared/UI/Fold.swift)）知道折线在哪、是不是正折着。文字和按钮不压在折线上。
- **工具栏：** iPhone Duo 会把它竖着放在侧边，所以每个按钮都要有文字和图标，“更多”菜单用 `MoreMenu`。
- **弹出的卡片：** 用 `fittedSheet()` 或 `sheetStyle()`，顶栏用 `SheetHeader`（都在 [`Shared/UI/SheetParts.swift`](Shared/UI/SheetParts.swift)）。它们会在合上的 iPhone Duo 上用满宽度、让开系统的时间和信号，放不下时可以滚动。
- **折叠和展开时不能丢的东西：** 换布局时页面会重新创建。读到哪、打开了什么，存进 `app.router.memory(of:)`；列表的滚动位置用 `ScrollPlace`。
- **写信和问 AI：** 有两页时，它们占其中一页，原信留在旁边；放不下时是弹出的卡片。由 `Router` 决定，页面只管调用 `present` 或 `compose`。
- **菜单栏和快捷键：** 菜单在 [`App/Commands.swift`](App/Commands.swift)，按键在 [`Shared/UI/Shortcuts.swift`](Shared/UI/Shortcuts.swift)。

## 修改

- **新增文件：** 放进上面的文件夹就会自动加入工程。
- **工程设置：** `Waft.xcodeproj` 由 `project.yml` 生成。改动后运行 [`xcodegen`](https://github.com/yonaskolb/XcodeGen)，两者一起提交。
- **界面文字：** 代码里直接写中文，译文在 [`Resources/Localizable.xcstrings`](Resources/Localizable.xcstrings)。每条文字都要有简体中文、繁体中文、英语、日语、法语和西班牙语。共用 Rust 代码返回的文字在 `Core.xcstrings`。
- **启动页：** 点开图标时 iOS 先显示 [`App/LaunchScreen.storyboard`](App/LaunchScreen.storyboard)，App 起来后由 `WelcomePage` 接着画同一个画面。storyboard 用的两张图是从 `WelcomePicture.swift` 画出来的，改了信封、文字或颜色就重画一次：

  ```sh
  TEST_RUNNER_DRAW_LAUNCH_SCREEN=1 xcodebuild test -project Waft.xcodeproj -scheme Waft \
    -destination 'platform=iOS Simulator,name=iPhone 17 Pro' -only-testing:WaftTests/LaunchTests
  ```

  新图要重新编译才会进 App，所以接着再跑一次测试。两个画面对不上时，`LaunchTests` 不会通过。
- **邮箱图标：** [`Resources/Assets.xcassets/Providers`](Resources/Assets.xcassets/Providers) 里都是各家官方的图标，不自己画。每张 264×264 像素，铺满整个方块，圆角由 App 裁。各家换了图标时从同样的地方取新的：

  | 来源 | 图标 |
  | --- | --- |
  | App Store 上的 App 图标 | Gmail、Outlook、QQ 邮箱、阿里邮箱、飞书、Yahoo Mail、Zoho Mail |
  | 官网 | iCloud（www.icloud.com 分享图里的图标）、Fastmail（网站图标） |
  | 官网页面上的标志 | 163、126（网易邮箱注册页，白字，底色用标志的红和绿）、腾讯企业邮（手机版首页，白底，颜色用登录页上的蓝） |

  商标归各家所有，在这里只用来表示邮箱是哪一家的。
- **共用代码：** 改动 `native/` 或 `src-tauri/` 会同时影响桌面版，需要一起测试。

## 测试

在 Xcode 里按 <kbd>⌘U</kbd>，测试使用虚构邮箱。命令行：

```sh
xcodebuild test -project Waft.xcodeproj -scheme Waft -destination 'platform=iOS Simulator,name=iPhone 17 Pro'
```

共用代码和 Swift 之间的接口另有一组测试，在 `Bridge` 里运行 `cargo test`。
