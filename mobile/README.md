# Waft 手机版

这里放 Waft 的手机版和平板版。苹果和安卓各做一个原生应用。

| 文件夹 | 内容 | 状态 |
| --- | --- | --- |
| [`ios/`](ios) | iPhone 和 iPad 版，用 Swift 编写 | [加入 TestFlight 公测](https://testflight.apple.com/join/9FqReZdN)或[从源码运行](ios/README.md) |
| [`android/`](android) | 安卓手机、折叠屏和平板版，用 Kotlin 编写 | 可以在[官网](https://waftmail.app/app/)下载 |

## 哪些分开写，哪些共用

界面分开写，各自遵循系统的操作习惯。

同步、收发、数据库、钓鱼识别、AI 和翻译与桌面版共用一份代码，不在 Swift 或 Kotlin 里重写：

- 接口在 [`native/crates/waftmail-core`](../native/crates/waftmail-core)。
- 它直接编译 [`src-tauri/src`](../src-tauri/src) 里的源码。清理旧版桌面代码时，不要删除这个文件夹。
- iPhone 和 iPad 版通过 [`ios/Bridge`](ios/Bridge) 调用它，安卓版通过 [`android/bridge`](android/bridge) 用同一套接口。
- 正文的脚本和样式也只有一份，在 [`ios/Shared/Mail`](ios/Shared/Mail)。

手机和电脑不一样的地方也写在这份代码里，不改变桌面版的行为：

- 系统不同的，例如把密码存进 iOS 钥匙串，用 `target_os = "ios"` 或 `"android"` 区分。
- 只有手机用到的，例如从新到旧排列的搜索，放在 [`db_phone.rs`](../native/crates/waftmail-core/src/db_phone.rs)。
