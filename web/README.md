# Waft 官网

这里是 [waftmail.app](https://waftmail.app/) 的源码。官网提供中英文产品介绍、可以直接操作的桌面版和手机版演示、隐私政策、桌面版和安卓版的安装包，以及 iPhone 版的内测邀请。站点由 Vite 构建为静态文件，通过 Cloudflare Workers Static Assets 发布。

## 本地开发

使用仓库根目录 `.nvmrc` 指定的 Node.js 和 pnpm 10.32.0。从仓库根目录执行以下命令。

```sh
cd web
pnpm install --frozen-lockfile
pnpm dev
```

开发服务默认位于 `http://localhost:4319`。运行 `pnpm build` 会先做 TypeScript 检查，再把生产文件写入 `web/dist/`。在同一目录运行 `pnpm preview`，可在 `http://localhost:4320` 检查构建结果。

## 内容与入口

| 要修改的内容 | 文件 |
| --- | --- |
| 首页结构、中文文案和下载区 | `index.html` |
| 英文文案与语言切换 | `src/i18n.ts` |
| 页面布局和交互 | `src/styles.css`、`src/main.ts` |
| 点开信封看到的信 | 中文和 GitHub 地址在 `index.html`，英文在 `src/i18n.ts`，邮票是 `public/stamp.svg` |
| 信件和背景动画 | `src/letter.ts`、`src/scene/` |
| 桌面版演示：虚构邮件、界面文字、各个窗格，以及首页里的那个窗口 | `src/desk/data.ts`、`src/desk/words.ts`、`src/desk/`、`src/desk-stage.ts` |
| 手机版演示：独立页面，以及首页里的那台手机 | `try/index.html`、`src/phone/`、`src/phone-stage.ts` |
| 演示旁边的按钮：点哪个，窗口或手机就演示哪个 | `index.html` 里的 `data-tries`；动作在 `src/desk/desk.ts` 的 `scenes` 和 `src/phone/show.js` |
| 下载按钮、平台识别和发行信息 | `src/download.ts`、`vite.config.ts` |
| iPhone 版的下载地址 | `vite.config.ts` 里的 `IPHONE_APP` |
| 安卓安装包的版本、大小和文件名 | `public/android/latest.json`，由 `scripts/publish.mjs` 写入 |
| 首页二维码打开的地址 | `app/index.html`、`src/app-link.ts` |
| 隐私政策，中英文在同一页 | `privacy.html`、`src/policy.css`、`src/policy.ts` |
| 站点图和缓存策略 | `public/sitemap.xml`、`public/_headers` |
| 中文标题和信件用的字体 | `scripts/fonts.py`，生成 `src/fonts/` 里的 `waft-serif.woff2`（标题）和 `waft-kai.woff2`（信件） |

修改首页文字时，同时更新对应的英文翻译。手机版演示的界面文字直接写中文，英文放在 `src/phone/en.ts`，漏译一句构建就会停下。改了中文标题或信件后，运行一次 `python3 scripts/fonts.py`，让新用到的字进入字体文件；漏了也能显示，只是那几个字会换成别的字体。

信封里露出的半截信纸是 `src/scene/envelope.ts` 画的，要和展开后的信完全对得上。改信纸的条纹、横格或折痕时，这里和 `src/styles.css` 要一起改。

iPhone 版现在是内测，`IPHONE_APP` 是 TestFlight 的公开邀请链接。上架后换成 App Store 的地址，再把 `index.html`、`src/i18n.ts` 和隐私政策里关于 TestFlight 和内测的话改成下载的说法。漏改了，仓库根目录的 `pnpm test:unit` 会指出来。

二维码固定指向 `/app/`，换地址时不用重做。电脑上把鼠标放到 iPhone 或安卓的下载按钮上，也会弹出这个二维码。安卓手机打开这一页就开始下载，iPhone 转到 `IPHONE_APP`。微信里装不了 App，会提示改用浏览器打开。

两个演示只用虚构的邮件，不发出任何网络请求。按钮只演示 App 里真有的功能。App 处理数据的方式有变化时，同时更新隐私政策的中英文和页首日期。

修改下载区时，同时检查 Apple 芯片 Mac、Intel Mac、Windows x64、Linux DEB、Linux AppImage、iPhone 和安卓七个入口。

## 发布

发布要用有权部署 `waftmail` Worker 的 Cloudflare 账户。第一次先运行 `pnpm dlx wrangler@4.162.0 login`，在浏览器里登录。

### 只更新网页

在 `web/` 运行 `pnpm publish:site`。安卓安装包保持线上现在的版本。

### 发布安卓新版

1. 在 [`build.gradle.kts`](../mobile/android/app/build.gradle.kts) 里调高 `versionCode` 和 `versionName`。
2. 在 `web/` 运行 `pnpm publish:android`。它会打包、核对签名，把安装包和网页一起部署，再从线上下载一遍，确认和本机的一致。
3. 提交 `public/android/latest.json`。

只有存着签名密钥的电脑才能发布安卓版，准备方法见[安卓版说明](../mobile/android/README.md#正式包)。

安装包不进 Git，和网页一起放在 Cloudflare，单个文件最大 26 MB。电脑上没有这个文件时，脚本会先从官网取回来，所以在哪台电脑上更新网页都不会弄丢它。

### 桌面版发版后

构建时从仓库根目录的 `package.json` 读取桌面版版本号，作为接受下载信息的最低版本。浏览器获取 GitHub 最新正式版的完整资产列表后，下载区显示五个安装包直链、版本和发布日期。页面初次加载、脚本关闭或接口不可用时，五个入口都打开 GitHub 的最新正式版页面。

1. 确认桌面版已公开，GitHub Release 已包含两个 DMG、Windows 安装器、DEB 和 AppImage。[桌面发版手册](../docs/releasing.md)
2. 检出该版本的源码，在 `web/` 运行 `pnpm install --frozen-lockfile` 和 `pnpm publish:site`。域名在 `wrangler.jsonc` 里，是 `waftmail.app` 和 `www.waftmail.app`。
3. 打开两个域名的下载区，核对显示的版本和五个安装包的标签、文件名，再与 Release 附带的 `SHA256SUMS.txt` 比对。另在 GitHub 发布接口不可用时核对五个入口均指向最新正式版页面。[官网下载区](https://waftmail.app/#download) · [GitHub 最新正式版](https://github.com/peng2132/WaftMail/releases/latest)
