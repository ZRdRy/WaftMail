# 07 · 在这台 Mac 上试用原生客户端

`native/` 是正在重写的 GPUI 原生客户端（窗口里叫 Waft）。下面这个脚本可以在不碰已安装的 WaftMail 的前提下，先用示例邮件看看它现在的样子。

## 打开

在仓库根目录运行：

```sh
native/scripts/try-native.sh
```

脚本会做这几件事：

1. 构建 release 版。第一次大约要几分钟，之后只编译改动过的部分。构建期间会拿着 native 工作区的构建锁（`native/scripts/locked.sh`）；如果别的构建或测试正在跑，会先显示 `[locked] waiting…` 并等待。
2. 把构建出的程序复制到预览文件夹，然后运行这份副本。之后别人重新构建也不会替换掉正在运行的程序。
3. 用单独的数据目录打开它。第一次打开时会放入示例邮箱。

脚本需要能构建 `native/` 工作区的环境：Rust 工具链（`~/.cargo/bin` 要在 PATH 里）和 Xcode 命令行工具。

预览脚本直接运行可执行文件，跳过 .app 打包。Dock 中可能只显示程序名。打包和安装验收单独记录在 [06 · 跨平台 CI](06-platform-ci.md)。

## 能试什么

各项功能的详细进度见 [01 · 功能清单](01-ui-and-feature-inventory.md) 的“原生迁移进度”。用示例邮箱可以试：

- **列表和阅读器**：
  - 会话列表：日期分组、筛选、滚动加载；
  - 阅读器：HTML 正文、多封会话、附件列表、远程图片的屏蔽与放行、验证码条。
- **邮件操作**：已读 / 未读、星标、归档、删除、移到文件夹、稍后提醒，都带撤销。这些操作只改预览数据库。
- **侧栏**：文件夹、标签树、两个示例账号的分组。
- **写信窗口**（回复、全部回复、转发）：
  - 能做：富文本、附件、草稿自动保存、关窗保存。
  - 不能做：发送。点发送时窗口会说明示例邮箱不能发送。
- **命令面板**（⌘K）和邮件搜索。
- **设置**（⌘,）：大部分页面，包括账号页的编辑资料（别名、分组、显示名、签名）、浅色 / 深色主题。

还可以查看逐封处理（Flow）、待办和阅读器导出。AI 润色、AI 回复需要配置对应服务，预览默认没有更新公钥。打印面板和系统通知要在相应平台单独验收。

建议先用示例邮件试一次列表密度切换、Tab 浏览正文链接、引用折叠和草稿恢复。见 [12 月 14 日的对照与回归记录](08-gpui-polish.md)。请只使用合成数据，以免真实邮件或凭据进入预览目录。

## 哪些是虚构的

- **账号**：两个示例账号都是假的，不连接任何服务器：
  - `alex.chen@example.test`（显示为 Gmail 登录）；
  - `alex@lumen.example`（密码登录）。

  预览版启动时如果发现只有示例账号，就不会启动收发和同步，日志里会写 `sample mailbox: mail sync and sending are off`。
- **邮件**：16 个会话、文件夹和标签，都来自仓库里的 `native/fixtures/`（`fixtures/ui/main-window.json` 和 `fixtures/mail/*.html`）。
- **邮件里的图片地址**：都是 `img.example.test`。`.test` 是保留域名，不存在，所以图片不会加载出来，也不会访问任何真实网站。
- **数据**：在预览里做的改动（已读、星标、归档、草稿、设置等）只写进预览文件夹里的数据库。

注意：程序是从仓库里的 `native/fixtures/` 读示例邮件的，所以试用期间不要移动或删除仓库。

## 数据在哪里

都在 `~/Library/Application Support/WaftMail Native Preview/` 下：

| 路径 | 内容 |
|---|---|
| `data/` | 数据库、设置、草稿、附件缓存；“开机自动启动”在预览里只写到 `data/autostart-preview/` |
| `bin/waftmail-native` | 这次构建出的程序副本 |
| `waft.log` | 每次打开的日志 |

## 不碰正式版

- **数据目录分开**：预览的数据目录路径里没有 `app.waftmail`。程序本身也会拒绝任何经过 `app.waftmail*` 的数据目录，正式版的数据所以不会被读写。（只有打包时用 `production-identity` 构建的正式版才会打开桌面端的数据目录，见 `06-platform-ci.md` 第 10 节；预览不是这种构建。）
- **钥匙串分开**：
  - 只有示例账号时，预览版完全不访问钥匙串。
  - 启动参数指定了开发用的服务名 `app.waftmail.native-dev`，不会用正式版的 `app.waftmail.desktop`。
- **不安装，不自启**：不装进 /Applications，不注册登录项。
- **不检查更新**：本地构建没有更新公钥，所以不检查、不下载更新。
- **不发系统通知**：没有 .app 包，用不了系统通知。设置里显示“无法读取系统通知状态”是正常的。

## 退出、重置、删除

- **退出**：在 Waft 窗口里按 ⌘Q。
  - 关掉窗口不会退出，Waft 会留在后台，和正式版一样；点 Dock 里的图标可以把窗口找回来。
  - 实在找不到窗口时，可以运行 `pkill -f "WaftMail Native Preview/bin/waftmail-native"`。这样退出，写信窗口里还没保存的内容会丢。
- **重置**：退出后运行 `native/scripts/try-native.sh --fresh`。它先清空预览文件夹，再重新构建、放入示例邮件并打开。
- **删除**：退出后运行 `native/scripts/try-native.sh --remove`，或者直接删掉 `~/Library/Application Support/WaftMail Native Preview`。
  - 预览版不会留下钥匙串条目或登录项。
  - 它也不在别处写邮件数据。唯一可能留下的是 macOS 按程序名记的一个很小的偏好文件 `~/Library/Preferences/waftmail-native.plist`，里面只有系统自己的窗口和输入设置，开发时运行的同名程序也共用它。介意的话可以运行 `defaults delete waftmail-native`。
  - 构建产物在 `native/target` 和 `~/.cargo/targets/` 下，属于开发工作区，不需要为预览单独清理。

脚本发现预览版还开着时，不会执行 `--fresh` 和 `--remove`，会先提示退出。
