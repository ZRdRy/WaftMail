# 04 邮件正文渲染规格（WebView 现状）

> 目标：把当前基于 WebView（`<iframe srcDoc>`）的 HTML 邮件阅读器，逐项描述到可以被原生渲染器（Blitz / Stylo / Taffy / Parley，经 GPUI 绘制）复刻且不回归的程度。
>
> 依据：分支 `codex/gpui-native-rewrite` 上的源码与测试，只读阅读得出，没有运行构建或测试。文中“黄金值”一节的数字是用仓库里的 `src/lib/darkFormatter.ts` 在 Node 22 下直接计算得到的。
>
> 本文描述的是**现状**，包括一些看起来像意外、但已经被用户长期看到的行为（例如 `<head>` 里的样式被丢弃）。原生实现如果要改动其中任何一项，应当作为有意的行为变更单独评审，并同步更新测试。

## 0. 范围、结论速览与未核实项

### 0.1 结论速览

| 问题 | 现状 |
|---|---|
| 渲染在哪里发生 | Rust 只做 MIME 解析、正文/内嵌图片读取与缓存、链接安全判定、翻译请求；**清洗、深色变换、排版、测量、翻译回填全部在 WebView 的 JS/DOM 中完成** |
| 正文容器 | 每封邮件一个 `<iframe srcDoc sandbox="allow-same-origin">`，无脚本、无表单、无弹窗 |
| 自定义 URI scheme | **没有**。`src-tauri/src/lib.rs` 只注册了 single_instance、opener、notification、updater、process 插件，没有 `register_uri_scheme_protocol`。图片只以 `data:` URL（内嵌图）或 `https:`（允许远程图片时）进入正文 |
| CSS 是否清洗 | **不清洗**。`style` 属性和 `<style>` 文本原样通过 DOMPurify；网络访问只靠 iframe 内的 CSP 拦截 |
| `<head>` 里的 `<style>` | **被丢弃**（见 1.6），只有出现在正文内容之后的 `<style>` 生效 |
| 高度自适应 | 父页面里的 `ResizeObserver` 观察 iframe 的 `body` 和容器，加上图片 load/error、多个定时器；**不使用 postMessage**（iframe 里没有脚本） |
| 宽内容 | 先尝试 `zoom` 缩放到可用宽度（缩放系数 ≥ 0.55 才缩），否则保持 1 并在 iframe 上方显示自绘横向滑块 |
| 链接点击 | iframe 内的链接 `href` 已被删除；父页面在每个链接矩形上覆盖透明 `<button role="link">` 接管点击 |
| 邮件内查找（Cmd+F）与高亮 | **不存在**。全仓库唯一的 `<mark>` 高亮在 CommandPalette 的搜索摘要里，与正文无关 |
| 正文内脚本 | 不存在。所有交互（右键菜单、选区菜单、T 键翻译）都由父页面挂在 iframe 文档上的监听器或原生宿主转发实现 |

### 0.2 未核实项

1. **DOMPurify 版本**：`package-lock.json` 锁定 `dompurify@3.5.0`，但仓库没有安装 `node_modules`。第 1.5 节的默认白名单取自本机另一个项目里的 3.4.12（`purify.es.mjs`）。原生实现前**必须对照 3.5.0 源码复核**。
2. **mail-parser 0.11 的 `body_html()`**：cargo registry 里没有它的源码。根据用法推断，没有 HTML 部分时它会把 text/plain 转成 HTML，但 `mime.rs` 自己也有 `<pre>` 兜底（见 1.1）。转换的确切格式未核实。
3. 少数结论是按 HTML 解析规则推断的，没有在浏览器里跑过，文中标注为“推断”。

## 1. 从原始 MIME 到像素的数据流

### 1.1 总体流程

| # | 步骤 | 运行位置 | 代码 |
|---|---|---|---|
| 1 | 解析 MIME，生成 `html_body` / `text_body` / 附件 | Rust | `src-tauri/src/mail/mime.rs` `incoming_message`；Gmail `mail/gmail.rs`；Outlook `mail/graph.rs` |
| 2 | 正文落盘 / 读取 / 被逐出后重新拉取 | Rust | `mail/cache.rs` `read_body`、`read_local_body` |
| 3 | 内嵌图片（CID）读取或按需下载 | Rust | `mail/cache.rs` `load_inline_images_for_message`、`persist_fetched_inline_image` |
| 4 | 前端正文 LRU 缓存、内嵌图请求队列 | WebView JS | `src/lib/messageBody.ts`、`src/lib/bodyCache.ts` |
| 5 | 决定是否允许远程图片 | WebView JS | `useDefaultRemoteImages`、ThreadReader/FlowView 的“显示这封邮件的图片” |
| 6 | 清洗：DOMPurify + 追踪像素 + 远程图片 + CID + 链接 + 引用折叠 + `<font>` | WebView JS | `src/lib/emailSanitizer.ts` `sanitizeMessageHtml` → `sanitizeEmailHtml` |
| 7 | 深色第 1 层（字符串级，iframe 外） | WebView JS | `src/lib/darkFormatter.ts` `transformHtmlForDarkModeCached` |
| 8 | 拼装 `srcDoc`（基础样式表 + CSP） | WebView JS | `src/components/SandboxedEmailFrame.tsx` |
| 9 | 浏览器排版、绘制 | WebView 引擎 | WebKit（macOS/Linux）、WebView2（Windows） |
| 10 | 深色第 2 层（读取计算样式后写回） | WebView JS（父页面操作 iframe DOM） | `applyDarkLuminanceInversion` |
| 11 | 缩放、宽表处理、测高、链接矩形采集 | WebView JS | `recomputeScale`、`keepWideTablesReachable`、`measureNow` |
| 12 | CID 图片后到时原地填充 | WebView JS | `fillInlineImages` |
| 13 | 整封翻译：原地包裹、请求、回填 | WebView JS + Rust | `src/lib/emailTranslator.ts`、`src-tauri/src/translate.rs` |
| 14 | 点击链接：预览、风险判定、确认、打开 | WebView JS + Rust | `openMailLink`（`src/lib/mailConfirmation.ts`）、`security.rs` |

### 1.2 Rust：MIME 解析（`mail/mime.rs` `incoming_message`）

- `html_body` = 所有 `body_html(i)` 用 `"\n"` 连接；`text_body` = 所有 `body_text(i)` 连接。
- 如果 HTML 为空而文本不为空，HTML 由文本生成：

  ```
  <pre style="white-space:pre-wrap;font-family:-apple-system,sans-serif;">{escaped text}</pre>
  ```

  转义只处理 `&`、`<`、`>` 三个字符。
- Gmail（`gmail.rs`）和 Outlook（`graph.rs`）的兜底是不带样式的 `<pre>…</pre>`。Gmail 的 `multipart/mixed` 按顺序拼接各部分，文本部分包在 `<pre>` 里。测试期望值：`"<pre>A &lt; B</pre>\n<p>Full version</p>\n<pre>Final line</pre>"`。
- 附件：`id` = `{msg_id}:att:{idx}`；有 Content-ID 时 `is_inline` 为 true。
- `preview_data_url`：只有在附件没有写盘（大小超过 `attachment_limit`）并且 `can_read_disk_preview` 通过时，才由 `raster_preview` 生成，上限 `INLINE_PREVIEW_LIMIT = 512_000` 字节。
- `raster_preview_with_limit` 按魔数识别图片，只会产出 `data:image/{png|jpeg|gif|webp|avif};base64,…`：
  - PNG：签名，且第 12..16 字节是 `IHDR`
  - JPEG：`FF D8 FF`
  - GIF：`GIF87a` / `GIF89a`，且长度 ≥ 13
  - WebP：`RIFF…WEBP`，且带 `VP8 ` / `VP8L` / `VP8X`
  - AVIF：`ftyp` 为 `avif` / `avis`
  - **SVG 永远不会成为内嵌预览。**
- `can_read_disk_preview`：`image/*`（`image/svg+xml` 除外）为真；或者内联、有 CID、类型是 `application/octet-stream` / `application/png` 时为真。测试 `mislabeled_cid_images_generate_a_preview_only_for_recognized_bytes` 覆盖六种组合：image/png、octet-stream + CID、application/png + CID 会生成预览；内容是 SVG 的 octet-stream、没有 CID 的 octet-stream、application/pdf 不生成。
- 没有文件名、被 `forwarded_header` 识别为邮件的 octet-stream 部分，改为 `message/rfc822`，文件名为 `{Subject}.eml`。

### 1.3 Rust：正文与内嵌图片读取（`mail/cache.rs`）

- `read_body`：读取本地正文；如果正文已被逐出，就通过 IMAP 重新拉取并重新解析。
- `read_local_body` 从缓存文件填充 `inline_previews`：内联且有 CID 的部分上限为 `graph::INLINE_IMAGE_LIMIT`（2 MiB），其他 512 KB。
- `load_inline_images_for_message`：
  - 每次最多 8 个 id，总预算 4 MiB，单张 ≤ 2 MiB。
  - Outlook Graph 下载并发为 `buffer_unordered(2)`。
  - 演示账号和 POP3 账号不发起下载。
  - `persist_fetched_inline_image` 把图片写成按内容去重的 blob，**数据库里不再存 base64**（v0.4.2 的改动）。

### 1.4 前端：正文缓存与内嵌图队列（`src/lib/messageBody.ts`、`src/lib/bodyCache.ts`）

- `getBody` 使用 `bodyCache.ts` 的 LRU：上限 8 MiB、64 条；每条的字节数按 `2 × (html + text + 内嵌预览)` 计算。
- `pending` 表保存 `{id, request, keep}`。只有 `keep` 为 true 时，读取结果才写入缓存（1bdc883 引入，见 4.14）。
- `useMessageBody(message, open)`：
  - 候选内嵌图：内联附件中 `image/(?!svg)` 的，或带 CID 且类型为 octet-stream / png 的；最多取 8 个。
  - 只有正文里包含 `cid:` 才加载内嵌图；只为还没有预览的附件发请求（Graph 附件则是没有 cid 的）。
  - 同时最多 2 个图片请求（`maxImageRequests=2`）；组件卸载时丢弃排队中的请求。
- `mergeBody` 把 `inlinePreviews[attachment.id]` 写进附件的 `previewDataUrl`。

### 1.5 远程图片开关

- 设置默认值：`blockRemoteImages: true`、`blockTrackers: true`、`darkenMessages: true`、`textZoom: 1.0`。
- `useDefaultRemoteImages`：`allowByDefault = !blockRemoteImages && !isSpam && (risk === "safe" || risk === "caution")`。
- 用户可以点“显示这封邮件的图片”：ThreadReader 用 `imagesAllowedFor === version` 记录，FlowView 用 `imageKey = JSON.stringify([id, bodyVersion])` 记录。也就是说，许可只对这一封邮件的这一个正文版本有效。
- 开关变化会同时改变清洗结果（`html` 变化）和 `srcDoc` 中的 CSP，因此会**重建 iframe 文档**。

### 1.6 清洗：`sanitizeMessageHtml` / `sanitizeEmailHtml`（`src/lib/emailSanitizer.ts`）

#### 输入与缓存

- 输入是 `message.htmlBody || message.textBody`。**纯文本也被当作 HTML 解析，不做转义**（单元测试“the text body is the input when there is no HTML body”）。正常情况下 Rust 已经生成了 `<pre>` 兜底，这条路径只在 htmlBody 为空串时出现。
- 第一级缓存：按邮件对象建的 `WeakMap`，键是两个开关。
- 第二级缓存：按内容的 `createSanitizeCache`，只在 `bodyVersion` 有定义时使用；上限 32 条、6_000_000 字符。
  - 键：`JSON.stringify([id, bodyVersion ?? null, allow ? 1 : 0, block ? 1 : 0])`。
  - 命中还要求原始 HTML 完全相同，并且内联列表 `[contentId, previewDataUrl, …]`（按附件顺序）完全相同。
- `clearSanitizeCache()` 同时清空两级缓存。

#### 步骤（严格按顺序）

1. **深色声明检测**：在原始 HTML 上用正则 `/<meta[^>]+name=["']color-scheme["'][^>]+content=["'][^"']*dark/i` 求 `declaresDarkScheme`。注意属性顺序必须是 name 在前、content 在后。
2. **`cleanMailBody`**：
   - `new DOMParser().parseFromString(rawHtml, "text/html").body`。
   - 原始 HTML 开头的空白（`/^[\r\n\t ]+/`）被插到 body 最前面（与 DOMPurify 字符串模式的行为一致）。
   - `DOMPurify.sanitize(body, {...rules, IN_PLACE: true})`；如果不支持，退回 `DOMPurify.sanitize(rawHtml, {...rules, RETURN_DOM: true})`。
   - `rules`（逐字）：

     ```js
     FORBID_TAGS: ["script","iframe","object","embed","form","input","button","meta","base","link"],
     FORBID_ATTR: ["onerror","onload","onclick","onmouseover","onfocus"],
     ADD_ATTR: ["target","data-waftmail-src"],
     ```

   - **重要：只处理 `body`。** HTML 解析器放进 `<head>` 的内容全部丢失，包括 `<title>`、`<meta>`，以及**任何出现在第一个正文内容之前的 `<style>`**（不管有没有写 `<head>` 标签）。DOMPurify 默认的字符串模式（没有 `FORCE_BODY`）同样会丢弃开头的 `<style>`，所以这是长期存在的行为，不是 1bdc883 引入的。出现在正文内容之后的 `<style>`（包括 `<body>` 标签之内的）会保留。
3. `DOMPurify.removed.length = 0`（释放对已删除节点的引用，见 4.14）。
4. **CID 表**：对每个同时有 `contentId` 和 `previewDataUrl` 的附件，键 = `contentId.trim().replace(/^<|>$/g, "").toLowerCase()`，值 = `previewDataUrl`。
5. **追踪像素 / srcset 循环**：遍历 `img, picture source[srcset]`（规则见 1.8）。
6. 不允许远程图片时，删除所有元素上的 `background` 属性（`table`/`td` 的旧式背景图）。
7. **`<img>` 循环**（见 1.9、1.10）。
8. **链接循环** `a,area`（见 1.11）。
9. **引用折叠**（见 1.12）。
10. 所有 `<font>` 删除 `size` 和 `face` 属性，`color` 保留。
11. 返回：

    ```ts
    { html: body.innerHTML, blockedImageCount, blockedTrackerCount,
      blockedTrackerVendors /* 已排序 */, hasQuotes, declaresDarkScheme }
    ```

测试里的完整期望值（`tests/browser/entry.ts`）：

```
输入：' \n<!doctype html><html><head><title>Subject</title><meta name="color-scheme" content="dark"></head><body><p>Tea &amp; coffee</p><input><div id="divRplyFwdMsg">From</div><p>Previous reply</p></body></html>'
输出 html：' \n<p>Tea &amp; coffee</p><div class="waftmail-quote-block"><div id="divRplyFwdMsg">From</div><p>Previous reply</p></div>'
declaresDarkScheme === true，hasQuotes === true
```

#### 邮件可以“借用”的保留名

清洗**不会**去掉邮件自带的这些名字，所以邮件可以影响阅读器的行为：

- `class="waftmail-quote-block"`：被基础样式隐藏，并让“展开历史引用”按钮出现（按钮出现的判据是 `html.includes("waftmail-quote-block")`）。
- `class="waftmail-tr"`、`translate="no"`、`class="notranslate"`：翻译时跳过。
- `data-waftmail-dark="1"`：深色第 2 层跳过该元素（语料“pre-marked elements”专门测这一点；只有值为 `"1"` 才算）。
- `<span data-waftmail-link=…>`：无害，链接采集只看 `a`、`area`；`a`/`area` 上自带的 `data-waftmail-link` 会先被删除。

### 1.7 DOMPurify 默认白名单（3.4.12，待对照 3.5.0 复核）

在上面的 `FORBID_TAGS` / `FORBID_ATTR` / `ADD_ATTR` 之外，全部使用默认值。

**HTML 标签**：a, abbr, acronym, address, area, article, aside, audio, b, bdi, bdo, big, blink, blockquote, body, br, ~~button~~, canvas, caption, center, cite, code, col, colgroup, content, data, datalist, dd, decorator, del, details, dfn, dialog, dir, div, dl, dt, element, em, fieldset, figcaption, figure, font, footer, ~~form~~, h1, h2, h3, h4, h5, h6, head, header, hgroup, hr, html, i, img, ~~input~~, ins, kbd, label, legend, li, main, map, mark, marquee, menu, menuitem, meter, nav, nobr, ol, optgroup, option, output, p, picture, pre, progress, q, rp, rt, ruby, s, samp, search, section, select, shadow, slot, small, source, spacer, span, strike, strong, style, sub, summary, sup, table, tbody, td, template, textarea, tfoot, th, thead, time, tr, track, tt, u, ul, var, video, wbr。（删除线表示被 `FORBID_TAGS` 禁止。）

注意：`textarea`、`select`、`option`、`label`、`fieldset`、`progress`、`meter`、`details`/`summary`、`dialog`、`marquee`、`video`、`audio`、`canvas` 都能通过。在无脚本的 iframe 里，`textarea` 仍可输入，`details` 仍可点开，`marquee` 仍会滚动；`video`/`audio` 因 CSP `media-src 'none'` 加载不到任何媒体。

**SVG 标签**：svg, a, altglyph, altglyphdef, altglyphitem, animatecolor, animatemotion, animatetransform, circle, clippath, defs, desc, ellipse, enterkeyhint, exportparts, filter, font, g, glyph, glyphref, hkern, image, inputmode, line, lineargradient, marker, mask, metadata, mpath, part, path, pattern, polygon, polyline, radialgradient, rect, stop, style, switch, symbol, text, textpath, title, tref, tspan, view, vkern；滤镜 feBlend … feTurbulence 全系列。

**SVG 禁止**：animate, color-profile, cursor, discard, font-face 系列, foreignobject, hatch, hatchpath, mesh 系列, missing-glyph, script, set, solidcolor, unknown, use。

**MathML**：math, menclose, … mprescripts（默认 MathML 列表）。

**HTML 属性**：accept, action, align, alt, autocapitalize, autocomplete, autopictureinpicture, autoplay, background, bgcolor, border, capture, cellpadding, cellspacing, checked, cite, class, clear, color, cols, colspan, command, commandfor, controls, controlslist, coords, crossorigin, datetime, decoding, default, dir, disabled, disablepictureinpicture, disableremoteplayback, download, draggable, enctype, enterkeyhint, exportparts, face, for, headers, height, hidden, high, href, hreflang, id, inert, inputmode, integrity, ismap, kind, label, lang, list, loading, loop, low, max, maxlength, media, method, min, minlength, multiple, muted, name, nonce, noshade, novalidate, nowrap, open, optimum, part, pattern, placeholder, playsinline, popover, popovertarget, popovertargetaction, poster, preload, pubdate, radiogroup, readonly, rel, required, rev, reversed, role, rows, rowspan, spellcheck, scope, selected, shape, size, sizes, slot, span, srclang, start, src, srcset, step, style, summary, tabindex, title, translate, type, usemap, valign, value, width, wrap, xmlns；另加 SVG、MathML、xlink/xml 属性列表；另加 `target`、`data-waftmail-src`。`data-*`、`aria-*` 默认允许。`onerror` 等事件属性本来就会被 DOMPurify 删除，`FORBID_ATTR` 只是双保险。

**URL 协议**：

```
IS_ALLOWED_URI = /^(?:(?:(?:f|ht)tps?|mailto|tel|callto|sms|cid|xmpp|matrix):|[^a-z]|[a-z+.\-]+(?:[^a-z+.\-:]|$))/i
```

- `data:` 只允许出现在 audio、video、img、source、image、track 的 src/href/xlink:href 上。
- URI 安全属性（不做 URL 检查）：alt, class, for, id, label, name, pattern, placeholder, role, summary, title, value, style, xmlns。
- 之后 `emailSanitizer` 自己还会删掉所有链接的 `href`（见 1.11），所以链接上真正能“用”的协议只有 `http:`、`https:`、`mailto:`。

**被删除时连内容一起删（`FORBID_CONTENTS`）**：annotation-xml, audio, colgroup, desc, foreignobject, head, iframe, math, mi, mn, mo, ms, mtext, noembed, noframes, noscript, plaintext, script, selectedcontent, style, svg, template, thead, title, video, xmp。其余被删除的标签 `KEEP_CONTENT: true`（保留子内容，例如 `<form>` 里的文字、`<button>` 里的文字保留）。

**DOM clobbering 检查**：`SANITIZE_DOM` 对 `id`/`name` 生效。

**CSS**：`style` 属性和 `<style>` 内容**不做任何清洗**，包括 `url()`、`@import`、`@font-face`、`position:fixed`、`expression()` 等，全部交给浏览器和 CSP。

### 1.8 `<style>` 与媒体查询

- `<style>` 中可以使用任意选择器（包括 `:has()`、转义写法 `:h\61s`）、`!important`、`@media`、`@keyframes`、`animation`、`transition`、`@font-face`。
- 媒体查询在 iframe 视口里求值：宽度是 iframe 宽度（716px 左右，或加宽后的列宽），`zoom` 改变之后布局视口也随之变化。
- `@media (prefers-color-scheme: dark)` 跟随 iframe 的 `color-scheme`（`srcDoc` 根元素上的 `color-scheme: … !important` 和 iframe 元素的 `style.colorScheme`）。
- 深色第 1 层对 `<style>` 的处理见 2.5：块内只要出现 `prefers-color-scheme: dark`，整个块就不改写。
- **推断的边界情况**：如果清洗后的 HTML 以 `<style>` 开头（例如原文写了 `<body><style>…`），浅色模式下它在 `srcDoc` 的 `<body>` 里生效；深色模式下第 1 层用 `DOMParser` 重新解析时它会落进 `<head>`，而第 1 层只返回 `body.innerHTML`，于是这段样式在深色模式下丢失。

### 1.9 追踪像素与远程图片

#### 追踪像素检测（`blockTrackers` 为 true 时）

对每个 `img` 和 `picture source[srcset]`：

- 候选 URL = `src` + `srcset` 中每个候选项的第一个词。`remoteUrl` 只接受 `http:`/`https:`；`//` 开头的补成 `https:`。
- `tiny` = `width` 和 `height` **两个属性都**匹配 `^0*[0-2](?:\.0+)?(?:px)?$`（不区分大小写，先 trim）。没有属性就不算 tiny。
- 厂商匹配：主机名（去掉结尾的点）匹配 `host`，且 `pathname` 匹配 `path`（空字符串匹配任何路径）。
- 判定：`known.length > 0`，或者 `tiny` 且至少有一个远程 URL。
  - `blockedTrackerCount++`；把命中的厂商名加入集合；如果一个厂商都没命中，加入 `"微型远程图片"`。
  - 如果 `tiny`、或者 `src` 本身命中厂商、或者节点是 `SOURCE`：**删除节点**。
  - 否则只删除 `srcset`（只有 srcset 里的某个候选命中）。
- 然后，如果不允许远程图片且节点仍有 `srcset`：当 `src` 为空且某个候选是远程地址时 `blockedImageCount++`；删除 `srcset`。

Rust 侧 `src-tauri/src/privacy.rs` 的 `scan_trackers_in_doc` 通过 `include_str!` 使用**同一份** `trackerRules.json` 和同样的判定，用于风险面板计数（matched || (external && tiny)；tiny、外部、未命中厂商时记为“微型远程图片”）。Rust 测试：

- `ordinary_images_and_tracking_links_do_not_count_as_pixels`：logo、banner、`width=1 height=60`、百分比尺寸都计 0；1×1 计 1。
- `detects_multiple_tracker_vendors`：计数 3，厂商为 HubSpot、Substack、微型远程图片。

`src/lib/trackerRules.json` 全文（逐字）：

```json
{
  "tinyDimension": "^0*[0-2](?:\\.0+)?(?:px)?$",
  "vendors": [
    {"name":"Mailchimp","host":"^(?:(?:[a-z0-9-]+\\.)*(?:list-manage\\.com|mailchi\\.mp))$","path":"^/track/open(?:\\.php)?(?:/|$)"},
    {"name":"HubSpot","host":"^(?:(?:t\\.hubspotemail\\.net|track\\.hubspot\\.com|t\\.(?:sidekickopen\\d*|signaux[a-z]*|senal[a-z]*)\\.com))$","path":""},
    {"name":"Salesforce Marketing","host":"^(?:(?:pi\\.pardot\\.com|[a-z0-9.-]+\\.salesforce\\.com))$","path":"^/(?:servlet/servlet\\.ImageServer|r/|l/)"},
    {"name":"Constant Contact","host":"^(?:(?:[a-z0-9.-]+\\.)?rs6\\.net)$","path":"^/on\\.jsp$"},
    {"name":"ConvertKit","host":"^(?:open\\.(?:convertkit|kit)-mail\\d*\\.com)$","path":""},
    {"name":"ActiveCampaign","host":"^(?:(?:[a-z0-9-]+\\.)*lt\\.acemln[a-z]\\.com)$","path":""},
    {"name":"Intercom","host":"^(?:via\\.intercom\\.io)$","path":""},
    {"name":"Substack","host":"^(?:email\\.mg\\d*\\.substack\\.com)$","path":""},
    {"name":"Superhuman","host":"^(?:r\\.superhuman\\.com)$","path":""},
    {"name":"Yesware","host":"^(?:t\\.yesware\\.com)$","path":""},
    {"name":"Outreach","host":"^(?:mailfoogae\\.appspot\\.com)$","path":""},
    {"name":"Mailspring","host":"^(?:(?:[a-z0-9.-]+\\.)?getmailspring\\.com)$","path":"^/api/\\d+/noauth/companies/[^/]+/seen"},
    {"name":"Cirrus Insight","host":"^(?:tracking\\.cirrusinsight\\.com)$","path":""},
    {"name":"LinkedIn","host":"^(?:px\\.ads\\.linkedin\\.com)$","path":""},
    {"name":"X / Twitter","host":"^(?:analytics\\.twitter\\.com)$","path":""},
    {"name":"Netflix","host":"^(?:beaconimages\\.netflix\\.net)$","path":""},
    {"name":"Google Analytics","host":"^(?:(?:[a-z0-9.-]+\\.)?(?:google-analytics\\.com|googleadservices\\.com))$","path":""},
    {"name":"Bing Ads","host":"^(?:bat\\.bing\\.com)$","path":""},
    {"name":"Matomo","host":"^(?:(?:[a-z0-9.-]+\\.)?(?:matomo\\.cloud|matomo\\.org))$","path":"/(?:matomo|piwik)\\.php$"},
    {"name":"SendGrid","host":"^(?:(?:[a-z0-9.-]+\\.)?sendgrid\\.net)$","path":"^/wf/open(?:/|$)"},
    {"name":"Brevo / Sendinblue","host":"^(?:(?:[a-z0-9.-]+\\.)?(?:sendinblue|brevo)\\.com)$","path":"/(?:track|open)"},
    {"name":"Klaviyo","host":"^(?:trk\\.klaviyomail\\.com)$","path":""},
    {"name":"Customer.io","host":"^(?:e\\.customeriomail\\.com)$","path":""},
    {"name":"Mixpanel","host":"^(?:api\\.mixpanel\\.com)$","path":"^/track"},
    {"name":"Segment","host":"^(?:api\\.segment\\.io)$","path":""},
    {"name":"Postmark","host":"^(?:(?:[a-z0-9.-]+\\.)?pstmrk\\.it)$","path":""},
    {"name":"SparkPost","host":"^(?:(?:[a-z0-9.-]+\\.)?spmailtechno\\.com)$","path":""},
    {"name":"Campaign Monitor","host":"^(?:(?:[a-z0-9.-]+\\.)?(?:cmail\\d*|createsend\\d*)\\.com)$","path":"^/t/"},
    {"name":"Drip","host":"^(?:(?:[a-z0-9.-]+\\.)?getdrip\\.com)$","path":"/(?:track|open)"},
    {"name":"Mailgun","host":"^(?:(?:[a-z0-9.-]+\\.)?mailgun\\.(?:org|net))$","path":"^/o/"},
    {"name":"Amazon SES","host":"^(?:(?:[a-z0-9.-]+\\.)?awstrack\\.me)$","path":""},
    {"name":"ByteDance / Feishu","host":"^(?:tracking\\.feishu\\.cn)$","path":""},
    {"name":"Tencent Cloud","host":"^(?:mail\\.qq\\.com)$","path":"^/cgi-bin/report$"}
  ]
}
```

（前端 `new RegExp(host)` / `new RegExp(path)` **不带** `i` 标志，只有 `tinyDimension` 带 `i`。主机名经 `URL` 解析后已是小写，路径则区分大小写。Rust 侧用 `regex` crate 编译同样的字符串，同样区分大小写。）

#### 远程图片拦截（`allowRemoteImages` 为 false 时）

- 对每个 `img`：`src` 去空白后，非空且不以 `data:`、`cid:`、`#` 开头即视为“外部”。**相对路径也算外部**，也会被拦。
- 外部图片：
  - `blockedImageCount += 1`；
  - 设置 `data-waftmail-blocked-src` = 原 `src`；
  - `parseInt(width) <= 48` 或 `parseInt(height) <= 48`：`src` 换成 1×1 透明 SVG `TINY_TRANSPARENT_SVG`；
  - 否则换成 `BLOCKED_IMAGE_SVG`（160×72 圆角矩形加图片图标，灰色），并写内联样式 `max-width:100%; height:auto; border-radius:6px`。

  ```js
  TINY_TRANSPARENT_SVG = "data:image/svg+xml;utf8," + encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1" viewBox="0 0 1 1"></svg>');
  BLOCKED_IMAGE_SVG = "data:image/svg+xml;utf8," + encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="72" viewBox="0 0 160 72">' +
    '<rect x="0.5" y="0.5" width="159" height="71" rx="8" fill="rgba(128,128,128,0.08)" stroke="rgba(128,128,128,0.22)"/>' +
    '<rect x="68" y="24" width="24" height="18" rx="3" fill="none" stroke="rgba(128,128,128,0.5)" stroke-width="1.5"/>' +
    '<circle cx="75" cy="30" r="2" fill="rgba(128,128,128,0.5)"/>' +
    '<path d="M70 40l6-6 4 4 4-3 6 5" fill="none" stroke="rgba(128,128,128,0.5)" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>' +
    "</svg>");
  ```

- 允许远程图片时，外部图片加 `referrerpolicy="no-referrer"` 和 `loading="eager"`（**不懒加载**）。
- CSS 里的 `url(https://…)` 背景图**不计数、不替换**，只由 CSP 决定加载与否。
- 由于 CSP 只放行 `https:`，**`http:` 图片无论开关如何都不会加载**（显示为破图或空白，由引擎决定）。
- UI：阅读器显示“已屏蔽 {0} 张远程图片”和按钮“显示这封邮件的图片”；SecurityCard 显示“已拦截 {0} 个{追踪像素|疑似追踪资源}”。

### 1.10 CID 与 base64 图片

两个阶段：

1. **清洗时**：`img[src^=cid:]`（不区分大小写），键 = `src.slice(4).trim()` 去尖括号、小写。命中 CID 表就把 `src` 换成 `previewDataUrl`（此处**不检查** data URL 格式）；没命中就保留 `cid:…` 原样（破图）。
2. **文档已挂载后**（`fillInlineImages`，在 `attachDocument` 以及每次 `inlineImages` 变化时运行）：只接受匹配 `/^data:image\/(?:png|jpeg|gif|webp|avif);base64,/i` 的预览；遍历 `img[src]`，`cid:` 命中就先挂一次性的 `load` 监听（触发 `recomputeScale`），再**原地**设置 `img.src`。这一步**不重建文档**，测试要求填充前后是同一个 `contentDocument` 对象。

其他：

- 邮件正文里的 `data:` 图片（任意 MIME，包括 `data:image/svg+xml`）直接通过；CSP `img-src data: blob:` 允许。
- 附件列表 `canPreviewImage` 只接受 `data:image/(png|jpe?g|gif|webp|avif)`。
- 内联附件在附件列表里隐藏，除非它是一张没能解析的图片。

### 1.11 链接改写与可疑链接警告

#### 清洗时（`a,area`）

- 读取 `href`（没有就读 `xlink:href`）并 trim；
- 删除 `href`、`xlink:href`、`ping`、`download`、`target`、`data-waftmail-link`；
- 如果匹配 `/^(https?:\/\/|mailto:)/i`：设置 `data-waftmail-link = href`，并删除 `role`、`tabindex`；
- `javascript:`、`tel:`、相对地址等其他情况：链接被彻底“去功能化”，只剩文字。

因此 iframe 里**没有任何可导航的 `href`**；`<base target="_blank">` 只是兜底。

#### 点击与预览（父页面）

- 每个链接矩形上覆盖一个透明 `<button role="link">`（见 4.9）。
- 悬停或聚焦时调用 `api.previewMailLink(href)`，在窗口右下角显示状态框：可能有前缀“经 {via} ·”，然后是加粗的 `site`（如果 `host` 不等于 `site`，后面跟“（host）”），或者“最终网站未知”。
- 打开链接走 `openMailLink`（`src/lib/mailConfirmation.ts`）：先调用 `api.openMailLink(messageId, url, display, false)`；如果 Rust 返回理由，就弹出确认框“打开这个链接？”，行为“目标网站 / 实际地址 / 中转网站”，按钮“返回邮件”/“继续打开”；用户确认后以 `confirmed = true` 再调用一次。

#### Rust 侧（`src-tauri/src/security.rs`）

- `open_mail_link` 只接受 `https`、`http`、`mailto`。理由 = `link_open_warning` 或 `brand_action_warning`，再经 `open_warning` 处理：如果整封邮件的判定是 danger，追加“这封邮件已被标记为高风险。”。
- `link_preview`：解开 safelinks 的 `url=`，以及 google.com/url 的 `url` / `q` 参数（恰好一个、且必须是 http(s)）。`via` = 网关主机；`unknown_destination` = 有 via 并且（解不开，或目标本身又是网关）；`site` = 可注册域（mailto 用地址本身）。
- `link_open_warning` 的理由：mailto 带 cc/bcc；mailto 的显示文字是另一个地址；`unusual_target`（URL 含 userinfo、公网 IP、易混淆的 punycode 主机）；网关的目标参数解不开；敏感字样经网关；http 链接配敏感字样或看起来像登录的路径；显示的 URL 与真实目标的组织不同。
- `brand_action_warning`：品牌发件人的敏感字样链接指向非官方主机，或者经过网关。
- 网关列表 `LINK_REDIRECTOR_DOMAINS`：safelinks.protection.outlook.com, urldefense.com, urldefense.proofpoint.com, protect-us.mimecast.com, protect-eu.mimecast.com, mimecastprotect.com, sendgrid.net, list-manage.com, mandrillapp.com, awstrack.me, hubspotemail.net, hubspotlinks.com, sparkpostmail.com, mailgun.org, klclick.com, exacttarget.com, substack.com, beehiiv.com, sendcloud.net；路径规则：sendgrid `/ls/click`，list-manage `/track/click`，mailgun `/c/`，substack/beehiiv `/redirect/`、`/app-link/`。

这些逻辑都在 Rust，原生阅读器可以直接复用，只需把“链接矩形 + href”交给它。

### 1.12 引用折叠（`wrapReplyHistory` 与引用类名）

- 起点：`#divRplyFwdMsg`；没有的话，找第一个满足下列条件的 `div[style*="border-top" i]`：内部有 `<br>`，并且其中的 `b,strong` 文本（trim，去掉末尾的 `:` 或 `：`）同时命中四组标签：
  - `/^(from|von|de|da|发件人|寄件者|差出人)$/i`
  - `/^(sent|date|gesendet|enviado|envoyé|inviato|发送时间|寄件日期|送信日時)$/i`
  - `/^(to|an|para|à|a|收件人|收件者|宛先)$/i`
  - `/^(subject|betreff|asunto|objet|oggetto|主题|主旨|件名)$/i`
- 从起点向上爬：父元素是 DIV、只有这一个子元素、且没有自己的文字时继续向上。然后在起点前插入 `div.waftmail-quote-block`，把起点及其后所有兄弟节点移进去。
- 之后对 `.gmail_quote`、`blockquote[type='cite']`、`#appendonsend`、`.yahoo_quoted`、`div[data-marker='__QUOTED_TEXT__']`、`.moz-cite-prefix` **各自的第一个匹配**加上 `waftmail-quote-block` 类。
- 基础样式让 `.waftmail-quote-block` 默认 `display:none`，`html.waftmail-quotes-open` 时显示并加 `margin-top: 12px`（见第 5 节）。

### 1.13 注入 iframe 的内容

- iframe 属性：`srcDoc={srcDoc}`、`sandbox="allow-same-origin"`、`data-mail-selection-source={messageId}`、`title="邮件正文"`、`style={{height: \`${height}px\`, colorScheme}}`、类 `w-full border-0 block opacity-100`；首次稳定后加 `transition-[height] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)]`；浅色纸张模式（深色主题但关闭“调暗邮件”）加 `rounded-xl bg-white shadow-[0_1px_3px_rgba(0,0,0,0.28)]`，否则 `bg-transparent`。
- `sandbox="allow-same-origin"` 的含义：没有 `allow-scripts`（不执行任何脚本）、没有 `allow-forms`、`allow-popups`、`allow-top-navigation`；保留同源是为了让父页面能直接读写 `contentDocument`。
- 文档头：`<meta charset="utf-8">`、`<meta name="referrer" content="no-referrer">`、CSP（见下）、`<base target="_blank">`、基础样式表（第 5 节逐字给出）。
- **CSP**：

  ```
  default-src 'none'; style-src 'unsafe-inline'; img-src data: blob: ${allowRemoteImages ? "https:" : ""}; font-src data:; media-src 'none'; frame-src 'none'; form-action 'none';
  ```

  后果：外部样式表、外部字体、媒体、子框架、表单提交全部禁止；图片只允许 `data:`、`blob:`，允许远程时再加 `https:`。
- 不注入任何脚本。iframe 里的所有“行为”都由父页面对同源文档直接操作实现。
- 应用级 CSP（`tauri.conf.json`，供参考）：`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https: http:; font-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost; frame-src 'self' about: blob:; object-src 'none'; base-uri 'self'; form-action 'none'`。主窗口 1280×820，最小 740×560。

### 1.14 打印 / 导出 PDF

`handlePrintOrPdf`（ThreadReader）：以 `allowRemoteImages: false` 重新清洗，写入一个隐藏 iframe（`sandbox="allow-same-origin allow-modals"`，CSP `img-src data: blob:`），把 `data-waftmail-link` 还原成 `href`，然后调用打印。原生实现需要提供等价的打印路径（或者继续用一个仅用于打印的 WebView）。

## 2. 深色模式（`src/lib/darkFormatter.ts`）

本节写的是 WebView 阅读器的两层做法。原生阅读器的三种显示模式与它相同，但不用这两层：`MailDocument::darken` 在排版时读出发件人写的颜色，再一次上好色，文字背后的图片和渐变、logo、图标、二维码也一起处理；图片陆续到达时会再处理一遍。规则写在 `native/crates/mail-html/src/dark/mail.rs`，测试是 `native/crates/mail-html/tests/dark_mail.rs`。两层的 Rust 移植只用来和 WebKit 对照（`tests/dark_equivalence.rs`）。

### 2.1 三种显示模式

| 应用主题 | 设置 `darkenMessages` | 变量 | 结果 |
|---|---|---|---|
| 浅色 | 任意 | `isDarkActive=false`，`colorScheme="light"` | 不做颜色变换，`body` 透明背景，文字 `#18181c`，链接 `#1d4ed8`，`padding: 2px 0` |
| 深色 | true（默认） | `isDarkActive=true`，`colorScheme="dark"` | 第 1 层 + 第 2 层，文字 `#eceef2`，链接 `#7cb3ff`，`padding: 2px 0`，背景透明 |
| 深色 | false | `isLightPaperInDark=true`，`colorScheme="light"` | 不做颜色变换；`body` 白底 `#ffffff`，`padding: 18px 20px`；iframe 是圆角白卡片加阴影 |

公式：`isDarkActive = darken && isDark`，`isLightPaperInDark = isDark && !darken`，`colorScheme = isDark && !isLightPaperInDark ? "dark" : "light"`。

### 2.2 颜色工具

- `DEFAULT_DARK_CANVAS = rgb(23, 24, 28)`（#17181c）。
- `NAMED_COLORS`：33 个，black, white, gray/grey, silver, dimgray, darkgray, lightgray, slategray, darkslategray, navy, darkblue, mediumblue, blue, royalblue, red, darkred, crimson, green, darkgreen, teal, purple, indigo, maroon, olive, brown, orange, yellow，以及对应的英式拼写。**不是完整的 CSS 颜色名表**：不在表里的名字（例如 `tomato`）在第 1 层解析失败、原样保留；第 2 层读的是计算样式（`rgb(...)`），不受影响。
- `parseCssColor` 接受：`transparent`（alpha 0）、3/4/6/8 位十六进制、`color(srgb r g b / a)`、逗号或空格加斜杠写法的 `rgb()/rgba()`（支持百分比）、`hsl()/hsla()`；`inherit`、`initial`、`currentcolor` 和无法识别的写法返回 null。结果有 512 条的缓存。
- `relativeLuminance`：WCAG 公式，sRGB 线性化阈值 0.03928。
- `contrastRatio = (L1 + 0.05) / (L2 + 0.05)`（亮者在上）。
- `compositeOver(fg, bg)`：alpha ≥ 0.999 视为不透明。
- `formatCssColor`：`rgb(r, g, b)`，或 `rgba(r, g, b, a.toFixed(3))`。

### 2.3 `darkenLightBackground(c)`

- alpha ≤ 0.12，或相对亮度 ≤ 0.28：原样返回。
- 否则在 HSL 空间：`newL = clamp(0.1 + (1 − l) × 0.36)`；`newS = s < 0.12 ? s × 0.45 : s × 0.58`；色相和 alpha 不变。

### 2.4 `liftForegroundForBackground(fg, effBg, minContrast?)`

- `preferLight = lum(effBg) < 0.35`；`isNeutralInk = s < 0.42`。
- 如果 `preferLight`、`l ≥ 0.72` 且当前对比度 ≥ 4.5：原样返回。
- `maxAchievable` = 白色（preferLight）或黑色与背景的对比度。
- `desired = minContrast ?? (preferLight ? (neutral ? (l < 0.35 ? 11.2 : 7.5) : 5.6) : 5.2)`。
- `target = min(desired, max(4.5, maxAchievable × 0.92))`；当前对比度 ≥ target：原样返回。
- `adjS = neutral ? s × 0.15 : min(0.92, s × 0.95)`。
- `preferLight`：在 `lo = min(0.96, max(l, 0.52))`、`hi = 0.96` 之间二分亮度 16 次，返回满足目标的 `hi`。
- 否则：在 `lo = 0.06`、`hi = min(l, 0.45)` 之间二分 16 次，返回 `lo`。
- alpha 不变。

### 2.5 第 1 层：`transformHtmlForDarkMode(html, declaresDarkScheme)`（iframe 外，字符串到字符串）

- `declaresDarkScheme` 为真或 HTML 为空：原样返回。
- `DOMParser` 解析。
- 每个 `<style>` 经 `rewriteStaticCssBlock`：
  - 文本里任何位置出现 `/prefers-color-scheme\s*:\s*dark/i`：整块原样保留。
  - 否则先用 `/(^|[;{\s])(background-color)\s*:\s*([^;!}]+)(!important)?/gi` 把可解析的值换成 `darkenLightBackground` 的结果；
  - 再用 `/(^|[;{\s])(color)\s*:\s*([^;!}]+)(!important)?/gi` 把可解析的值换成 `liftForegroundForBackground(值, DEFAULT_DARK_CANVAS)`；
  - `background` 简写、`border-color` 不处理；`!important` 保留。
- 元素遍历：从 `body` 的子元素开始深度优先，父背景初值为 `DEFAULT_DARK_CANVAS`。对每个元素：
  - 背景来源优先级：内联 `style.backgroundColor` → 从内联 `background` 简写里提取的颜色（含 `gradient(` 或 `url(` 的跳过；依次找 `rgb/hsl/color()` 函数、十六进制、命名色）→ `bgcolor` 属性。
  - 能解析且 alpha > 0.12：变暗；如果变了，有内联 backgroundColor 或 bgcolor 时写 `style.backgroundColor`（有 bgcolor 时同时改写 `bgcolor` 属性）；来自简写时只写 `style.backgroundColor`。`currentBg = compositeOver(变暗后的颜色, 父背景)`。
  - 前景：`style.color` 或 `color` 属性（`<font color>`），按 `currentBg` 提亮；变了就写 `style.color`，有 `color` 属性时同时改写。
  - 边框：`style.borderColor` 或 `style.borderTopColor` 能解析、alpha > 0.12 且亮度 > 0.55：`style.borderColor = "rgba(255, 255, 255, 0.14)"`。
- 返回 `body.innerHTML`。
- 缓存 `transformHtmlForDarkModeCached`：24 条，权重上限 6_000_000（原文长度 + 结果长度）；`clearDarkHtmlCache()` 清空。

### 2.6 第 2 层：`applyDarkLuminanceInversion(doc, declaresDarkScheme, {plainAncestorWalk})`（iframe 内，基于计算样式）

只在 `isDarkActive` 时、每个文档在 `attachDocument` 中**运行一次**（不会在图片加载、翻译、展开引用后再跑）。

- 没有声明深色：`body.style.backgroundColor = "transparent"`，`body.style.color = "#eceef2"`（内联、非 important）。
- `canvas` = `DEFAULT_DARK_CANVAS`；声明了深色时，为根元素计算背景叠在 `DEFAULT_DARK_CANVAS` 上的结果。
- “最近的不透明祖先背景”：从父元素向上，到 `documentElement` 为止（不含），第一个计算背景 alpha > 0.25 的元素，值为它叠在 canvas 上的结果。默认用带记忆的 `createAncestorResolver`；如果任何 `<style>` 可能用到 `:has(`（`cssMayUseHas` 能识别转义写法），改用不记忆的 `createAncestorWalker`。两者的输出必须逐字节相同。
- 遍历 `body.querySelectorAll("*")` 的**前 4000 个元素**（文档顺序；`body` 自身不在内），跳过 `data-waftmail-dark="1"` 的元素。对每个元素：
  - 计算背景 alpha > 0.15：没有声明深色时变暗，变了就 `setProperty("background-color", …, "important")`；`effBg = compositeOver(变暗后, canvas)`（注意叠在 canvas 上，不是叠在祖先上）。
  - 否则：`effBg` = 最近的不透明祖先背景，没有则为 canvas。
  - 计算前景 alpha > 0.15，并且（没有声明深色，或者前景叠在 effBg 上与 effBg 的对比度 < 4.5）：提亮；变了就 `setProperty("color", …, "important")`。
  - 没有声明深色时：计算 `borderTopColor` 的 alpha > 0.12 且亮度 > 0.55：`setProperty("border-color", "rgba(255, 255, 255, 0.14)", "important")`。
  - 设置 `data-waftmail-dark="1"`。
- 因为写入的是 `!important` 内联样式，后续的伪类（`:hover`）、动画、`:has()` 引起的变化不会再被纠正；动画中途读到的颜色也会被“冻结”成 important（语料 motion 邮件专门覆盖这一点）。

### 2.7 黄金值（由当前源码计算）

`darkenLightBackground`：

| 输入 | 输出 | 输入亮度 |
|---|---|---|
| #ffffff | rgb(26, 26, 26) | 1.000 |
| #fafafa | rgb(27, 27, 27) | 0.956 |
| #f3f4f6 | rgb(27, 28, 32) | 0.904 |
| #eff6ff | rgb(12, 26, 45) | 0.915 |
| #fef3c7 | rgb(56, 48, 16) | 0.893 |
| #e0f2fe | rgb(14, 35, 48) | 0.865 |
| #cccccc | rgb(44, 44, 44) | 0.604 |
| #999999 | rgb(62, 62, 62) | 0.319 |
| #808080 | 不变（亮度 0.216 ≤ 0.28） | 0.216 |
| #2563eb | 不变 | 0.153 |
| #111827 | 不变 | 0.009 |
| rgba(255,255,255,0.1) | 不变（alpha ≤ 0.12） | |
| rgba(255,255,255,0.5) | rgba(26, 26, 26, 0.5) | |

`liftForegroundForBackground`，背景为 `#17181c`：

| 输入 | 输出 |
|---|---|
| #000000 | rgb(206, 206, 206) |
| #111827 | rgb(204, 206, 209) |
| #222222 | rgb(206, 206, 206) |
| #374151 | rgb(204, 206, 207) |
| #6b7280 | rgb(168, 169, 170) |
| #9ca3af | rgb(167, 169, 170) |
| #2563eb | rgb(100, 142, 237) |
| #1d4ed8 | rgb(109, 142, 232) |
| #dc2626 | rgb(228, 108, 108) |
| #065f46 | rgb(30, 235, 178) |
| #ffffff / #eceef2 | 不变 |
| rgba(0,0,0,0.5) | rgba(245, 245, 245, 0.5) |

其他：背景为变暗后的白（rgb(26,26,26)）时 #000000 → rgb(208, 208, 208)、#2563eb → rgb(101, 144, 237)；#2563eb 背景上的白字不变；`#070707` 在 `#141414` 上 → rgb(202, 202, 202)（对应 reader-details 的“自带深色方案”用例）。

原生实现建议直接把 `darkFormatter.ts` 的纯函数移植到 Rust，并用这张表和 equivalence 语料做逐值比对。

## 3. 翻译（`src/lib/emailTranslator.ts`、`SandboxedEmailFrame.tsx`、`src-tauri/src/translate.rs`）

### 3.1 触发

- 阅读器（ThreadReader / FlowView）设置 `translationTarget` 和 `translationNonce`（“重新翻译”时 nonce 加一、可带 `translationForceRefresh`）。
- 帧内 effect：文档已挂载（`dataset.waftmailBound === "1"`）时调用 `runLiveTranslation(doc, target, force)`；文档挂载时如果已有目标，在 `attachDocument` 末尾启动。
- 自动翻译：`autoTranslate === "always"` 且不是垃圾邮件；采样 = 主题 + 纯文本尾部（或摘要）；`detectNeedsTranslation` 要求清理后长度 ≥ 18 且不是目标语言。
- `resolveTranslationTarget`：`"auto"` 或空时用界面语言（`zh-Hant` → `zh-TW`）。
- 主题单独翻译，messageId 为 `${threadId}:subject`。
- 测试要求：手动模式下点“翻译邮件”才翻译，切到下一封邮件**不会**自动翻译下一封。

### 3.2 收集与包裹：`collectAndWrapParagraphs`

- 先恢复原文，再遍历 `body`。
- 跳过的子树：`UNTRANSLATED_TAGS`（SCRIPT, STYLE, NOSCRIPT, TEMPLATE, PRE, TEXTAREA, SVG, MATH, SELECT, OBJECT, VIDEO, AUDIO, CANVAS, HEAD, TITLE）、`translate="no"`、类 `notranslate` / `waftmail-quote-block` / `waftmail-tr`。**历史引用不翻译**。
- 行内节点：文本、`ATOMIC_TAGS`（IMG, CODE, KBD, SAMP, TT, VAR, WBR, INPUT, BUTTON, SVG, MATH, VIDEO, AUDIO, CANVAS, OBJECT）、BR，以及计算样式 `display` 为 `none`、`contents` 或 `inline*` 的元素。`block`、`flex`、`grid`、`table*` 结束当前段；拿不到计算样式时以 `BLOCK_TAGS` 兜底。**这一步依赖计算样式**。
- 一段内遇到连续两个 BR 时切开。
- 保留条件：字母数 ≥ 2，且 `isAlreadyInTarget` 为假：
  - 目标为 zh、ja、ko、ru、uk、ar 时，对应文字比例 > 0.4 视为已是目标语言；
  - 目标为 en、fr、de、es、pt、it、nl、pl、id、ca 时，非拉丁字符比例 < 0.15 视为已是目标语言；
  - 其他语言一律为假。
- `serializeNodes` 生成片段：
  - 文本转义；
  - BR → `<br i="n">`；如果这段是“硬换行文本”（≥ 3 行、去掉最后一行后 ≥ 2 行非空、其中 ≥ 60% 的行长度 ≥ 50），BR 改为空格；
  - 原子元素 → ` <img i="n"></img> ` 或 ` <span i="n"></span> `；
  - A → `a`，B/STRONG → `b`，I/EM → `i`，其他 → `span`，均带 `i="n"`。
- 整段原节点被包进 `<font class="waftmail-tr">`（基础样式 `font.waftmail-tr { font: inherit; color: inherit; }` 让它不影响外观）；记录存在按文档建的 `WeakMap` 里。

### 3.3 请求

- 批大小：`"ai"` / `"custom_llm"` 为 12 段、3 条并行通道；其他提供方 30 段、1 条通道。
- `api.translateSegments({messageId: messageId || "inline-mail", targetLang, segments, forceRefresh})`。
- Rust `translate.rs`：Google `translate_a/t`（dict-chrome-ex），失败退回 `single`（gtx）；DeepL `tag_handling: html`；Microsoft `textType: html`；LLM 用 JSON 提示并要求保留 `i` 占位；SQLite 缓存以提供方、模型、目标语言、片段为键，`forceRefresh` 时绕过。

### 3.4 回填与重新排版

- `applyTranslatedRecord` → `rebuildFragment`：解析译文 HTML；只有 `i` 合法的元素被重建为原节点的克隆（保留原属性和样式）；未知标签拆包；原子元素和 BR 只克隆一次；译文漏掉的非空原子元素追加到末尾；恢复前后空白；替换包裹元素的子节点。
- **原地修改 DOM，不重建 iframe 文档**；深色第 2 层不重跑（克隆节点带着原节点上的 important 内联颜色和 `data-waftmail-dark`）。
- 每批结束后 `measureHeight`；全部结束后 `recomputeScale`。
- 全部批次失败：恢复原文，状态 `"failed"`，弹 toast 并调用 showOriginal。
- 清空目标：`restoreDocumentTranslation` 恢复原文，然后 `recomputeScale`。
- 选区翻译（`MailTextActions`）走另一条路径：只把选中文字作为一个段落发送，结果显示在弹出面板里，**不修改正文**（测试断言正文文本不变）。

## 4. 帧行为

### 4.1 生命周期与重试

- `srcDoc` 变化（正文、远程图片开关、配色、浅色纸张模式、`textZoom`）时：清空待测队列（`flush`），重置链接、横向状态、引用展开、`settled`、`scale = 1`，翻译任务号加一。
- 挂载尝试：一个 `requestAnimationFrame`，加上 30、120、350、900 ms 的定时器；`iframe onLoad` 也会调用 `attachDocument()` 和 `recomputeScale`。350 ms 及以后的定时器成功挂载时 `settled = true`，此后高度变化才有 150 ms 过渡动画（首屏直接以真实高度出现，不从 140 长上去）。
- `attachDocument` 要求 `body` 有子节点（空正文不挂载，高度保持初值 140）。每个文档只挂载一次（`documentElement.dataset.waftmailBound = "1"`），后续调用只做一次测量。
- 挂载顺序：删除容器的 `data-mail-wide` → 深色第 2 层 → 设置引用展开类 → `recomputeScale` → `fillInlineImages` → 绑定 scroll / contextmenu / keydown → 未完成图片的 load（→ `recomputeScale`）与 error（→ 测量）→ 新建 `ResizeObserver` → 有翻译目标则开始翻译。

### 4.2 高度自适应

- 初值 140px。
- `measureNow(doc)`：

  ```js
  const rectHeight = doc.body.getBoundingClientRect().height;
  const scaledScroll = doc.body.scrollHeight * scaleRef.current;
  const next = Math.max(40, Math.ceil(Math.max(rectHeight, scaledScroll)) + 16);
  setHeight((prev) => (Math.abs(prev - next) >= 2 ? next : prev));
  ```

  量的是 `body` 而不是 `documentElement`，这样内容变短（例如译文更短）时 iframe 能收缩。同一次测量还更新横向滚动状态和链接矩形。
- 节流：`createFrameCoalescer(measureNow, frameOrTimeout(window, 100))`。每帧第一个请求立即执行；同一帧内的后续请求合并为下一帧开头的一次执行，参数取最新值；窗口隐藏、没有动画帧时用 100 ms 定时器代替。
- 触发源：父页面中的 `ResizeObserver`（观察 iframe 的 `body` 和外层容器；容器宽度变化 ≥ 4px 时 `recomputeScale`，否则只测量）、图片 load（`recomputeScale`）与 error（测量）、iframe 文档 scroll、翻译每批完成、展开/收起引用、挂载定时器。**没有 postMessage，也没有 iframe 内脚本。**
- iframe 自身不出现纵向滚动（`html { overflow-y: hidden !important }`）；纵向滚动由外层阅读器滚动容器负责。
- 测试要求（1330×850，两种视图都要满足）：短内容 iframe 高 < 300；一张晚到的 80×1800 图片后 ≥ 1800；正文改成 1200 次 “Longer text ” 后 ≥ 3000；再改回短内容并删掉图片后回到 < 300；任何时刻末尾元素 `#ending` 的底部 ≤ iframe `clientHeight + 1`。

### 4.3 宽内容、缩放与横向滚动

`recomputeScale(doc)`：

```js
const viewportWidth = () => container?.clientWidth || iframe.clientWidth || 680;
const contentWidth = () => Math.max(doc.body.scrollWidth, doc.documentElement.scrollWidth);
let availWidth = viewportWidth();
doc.documentElement.style.zoom = "1";
keepWideTablesReachable(doc, availWidth);
let naturalWidth = contentWidth();
if (container && container.dataset.mailWide === undefined &&
    availWidth > 120 && naturalWidth > availWidth + OVERFLOW_TOLERANCE) {
  container.dataset.mailWide = "";      // 阅读列加宽（见下）
  availWidth = viewportWidth();
  naturalWidth = contentWidth();
}
lastWidthRef.current = availWidth;
const fit = availWidth > 120 && naturalWidth > availWidth + OVERFLOW_TOLERANCE ? availWidth / naturalWidth : 1;
const scale = fit >= 0.55 ? fit : 1;
scaleRef.current = scale;
doc.documentElement.style.zoom = String(scale);
measureHeight(doc);
```

- `OVERFLOW_TOLERANCE = 4`。
- **加宽阅读列**：容器上的 `data-mail-wide` 配合全局 CSS `.waftmail-reading-column:has([data-mail-wide]) { max-width: none; }`，让阅读列从 780px（ThreadReader）/ 740px（FlowView）放开到窗口可用宽度。每个文档只设置一次，直到文档被替换（`attachDocument` 开头删除）为止；内容后来变窄也保持加宽。
- **缩放**：用 CSS `zoom`（不是 transform），会影响布局视口、媒体查询、`getBoundingClientRect`。缩放后文字小于 55% 时放弃缩放，改为横向滚动。
- `keepWideTablesReachable(doc, viewportWidth)`：
  - 对每个宽度 > 视口 + 4 且高度不为 0 的 `table`，沿祖先向上直到 `body`（跳过已处理、`clientWidth` 或 `clientHeight` 为 0 的祖先；表格已完全落在祖先内容框内的也跳过）。
  - 祖先是表格的直接父元素、`display` 为 flex/inline-flex、`flex-direction: row`、`justify-content: center`：设置 `justify-content: safe center !important`（避免居中后左侧被切到负坐标）。
  - 祖先 `overflow-x` 为 hidden 或 clip、`overflow-y` 不是 auto/scroll，且 `scrollHeight ≤ clientHeight + 4`：设置 `overflow: visible !important`（**纵向确实在裁切的容器不改**，保留有意的裁切）。
- **横向边界** `horizontalBounds(scrollingElement)`：`overflow = scrollWidth − clientWidth`，≤ 4 视为没有；`direction: rtl` 时范围是 `{min: −overflow, max: 0}`，否则 `{min: 0, max: overflow}`。
- **滑块**：有横向溢出时，iframe 上方显示一行：`MoveHorizontal` 图标 + `<input type="range" min max value>`，`aria-label` 和 `title` 都是“横向滚动邮件正文”，类 `waftmail-mail-scroll`。`onChange`：按比例 `fraction = (value − min) / (max − min)`；如果容器宽度相对上次变化 ≥ 4，先 `recomputeScale`；然后**重新读取**边界（容忍 React 还没渲染新范围的“过期”滑块）并设置 `scrollLeft = min + fraction × (max − min)`；最后测量。
- iframe 内部也能直接横向滚动（`html { overflow-x: auto !important }`，触控板、Shift+滚轮、方向键），scroll 事件会触发测量，从而同步滑块位置和链接覆盖层。
- 基础样式 `table { max-width: 100% }`、`img { max-width: 100% }`、`img:not([height]) { height: auto }` 让多数“宽”内容根本不溢出。

测试场景（reader-details）：

| 场景 | 期望 |
|---|---|
| 480px 宿主，`min-width:2000px` 的块 | fit < 0.55，`zoom` 保持 "1"，`overflowX` 计算值为 "auto"，`scrollWidth > clientWidth`；滚到最右后链接 `https://example.test/tail` 完整可见 |
| 1330×850，`<div style="width:1440px">` + `min-width:1440px; table-layout:fixed` 表格（两种视图） | iframe `clientWidth > 1150`，最后一格完整可见，**没有滑块**，`zoom > 0.8` |
| 同上外面再包 `width:100%; overflow:hidden` | 1330 宽时同样能完整显示；缩到 740×560 后出现滑块、iframe ≤ 740、最后一格看不全；在 React 更新范围之前把表格加宽到 1620 并把滑块拖到最大，仍能滚到最后一格；链接覆盖层跟着移动、仍在 iframe 范围内；把 `scrollLeft` 设回 0，滑块值变为 0；回到 1330 宽，滑块消失；切到下一封普通邮件，iframe `clientWidth === 716` 且没有滑块（阅读列恢复 780px） |
| `<img width="1440">`（无 height） | iframe 716、图片 716，没有滑块 |
| `overflow:hidden; height:12px` 裁切容器包住宽表 | 容器 `style.overflow` 仍为 "hidden"，`scrollHeight > 12`，没有滑块 |
| `.gmail_quote` 里的宽表 | 折叠时没有滑块；展开后出现滑块且最后一格有宽度；收起后滑块消失 |
| `display:flex; justify-content:center` 里的宽表 | 出现滑块，第一格的 `left ≥ 0` |
| `html{direction:rtl}` 的宽表 | 滑块 `min < 0`、初值 0；点击滑块最左端后 `scrollLeft < 0` 且最后一格完整可见 |

### 4.4 晚到的图片触发重新排版

- 挂载时对所有 `!img.complete` 的图片挂一次性 `load` → `recomputeScale`、`error` → 测量。
- `fillInlineImages` 替换 CID 时也挂 `load` → `recomputeScale`。
- `ResizeObserver` 观察 `body`，作为兜底。
- 远程图片是 `loading="eager"`，不存在懒加载。

### 4.5 窗口尺寸变化

- 外层容器宽度变化 ≥ 4px（`ResizeObserver`）→ `recomputeScale`（重新计算缩放、宽表处理、高度）。
- 拖动面板分隔条时，`body.waftmail-resizing iframe { pointer-events: none; }`，防止 iframe 吞掉指针事件。

### 4.6 多封邮件的堆叠：ThreadReader 与 FlowView

- **ThreadReader**：
  - 只有一个外层纵向滚动容器 `[data-waft-scroll="reader"]`（带 `data-translation-target`）。
  - 阅读列 `.waftmail-reading-column max-w-[780px] mx-auto px-8 pt-4 pb-10 space-y-4`，所以 iframe 宽度为 780 − 64 = **716px**（测试断言的数字）。
  - 会话中每封邮件一个 `MessageBodyBlock`，各自有自己的 iframe，按时间顺序纵向排列；iframe 高度等于内容高度，所以整个会话作为一个连续页面在外层容器里滚动。
  - 消息块可折叠；默认展开最后一封，或指定的来源邮件。只有一封邮件时使用平铺布局。
  - 附件列表位于正文之前；折叠的消息头上显示附件图标（`title="1 个附件"`）。
- **FlowView**：只渲染当前会话**最新一封**邮件的 iframe（`key={lastMessage.id}`），外层 `flex-1 overflow-y-auto waftmail-scroll px-8 pt-4 pb-28`，阅读列 `.waftmail-reading-column max-w-[740px] mx-auto`；切换会话时 `AnimatePresence` 做卡片进出动画。
- 选区是每个 iframe 各自独立的，不能跨两封邮件拖选。

### 4.7 滚动位置

- 切换会话时外层容器回到顶部。
- 带 `sourceMessageId` 打开时，滚到对应 `[data-message-id]` 的位置减 8px。
- 页面被释放后恢复（见 4.14）：`takeRestoredReader` 取回之前的 `scrollTop` 和翻译状态，每 100ms 尝试一次，直到页面足够高或超过 5 秒；用户一旦滚轮、按下指针或按键就取消。测试：60 段的长邮件 `scrollHeight > 1200`，`scrollTop` 420 被恢复；用户滚到 80 后不会被拉回。
- iframe 内部只有横向滚动位置；`srcDoc` 重建时归零。

### 4.8 文本选择与复制

- 正文可以用鼠标正常拖选（iframe 内原生选区），选中颜色由基础样式 `::selection` 决定。
- Cmd+C 走 WebView 原生复制（无脚本参与）。
- 右键菜单里的“复制”把选中文字写入剪贴板，并提示“已复制”。

### 4.9 链接点击

- 链接矩形采集 `renderedLinks(doc)`：
  - 选择器 `a[data-waftmail-link], area[data-waftmail-link]`；
  - 计算样式 `visibility: hidden`、`opacity: 0`、`pointer-events: none` 的跳过；
  - 标签 = 可见文本（没有子元素时用 `textContent`，否则用 `innerText`）→ `alt` 属性 → 内部 `img` 的 `alt` → href；
  - 矩形：链接没有文字、只有图片时用图片矩形；否则用 `getClientRects()`（每个行盒一个）加上图片矩形；丢弃宽或高为 0 的。
  - 推断：`<area>` 通常没有布局盒，`getClientRects()` 为空，所以图片热区链接实际上点不到。
- 覆盖层：iframe 上方一个 `pointer-events-none absolute inset-0 overflow-hidden` 容器，每个矩形放一个绝对定位、透明的 `<button type="button" role="link">`：`aria-label` = 标签，`title` = href，第一个矩形 `tabIndex=0`、其余 `-1` 且 `aria-hidden`，聚焦时有焦点轮廓。
- 因为覆盖层盖住了链接，iframe 里的 `a:hover { text-decoration: underline }` 和 `cursor: pointer` 实际不会生效；鼠标指针来自按钮的 `cursor-pointer`。
- 单击：`!e.detail || linkAtPointer(...)` 时打开（键盘触发的 click `detail` 为 0，直接打开）。`linkAtPointer` 用 iframe 文档的 `elementFromPoint` 确认指针下确实是同一个 href 的链接；如果不是（图片、翻译或排版让链接移动了），就触发一次测量而不打开。
- 中键（`auxclick`，button 1）：同样确认后打开。
- 右键链接：如果有选区，转给选区菜单；否则弹出 Radix ContextMenu，菜单项“打开链接”和“复制链接地址”（写入剪贴板，提示“链接地址已复制”）。

### 4.10 右键菜单与选区操作（`MailTextActions.tsx`、`mailTextSelection.ts`、`desktopContextMenu.ts`、`src-tauri/src/context_menu.rs`）

- iframe 文档上的 `contextmenu` 监听：`preventDefault()`，派发 `CustomEvent("waftmail:mail-text-action", {detail: {action: "menu", point: {x, y}}})`。
- WebKit 在禁用脚本的 iframe 里不一定派发这个事件，所以宿主也会转发：macOS 用 NSEvent 监视器，Linux 用 webkit2gtk 的 `connect_context_menu`，都调用 `window.__waftContextMenu(x / width, y / height)`，由前端做命中测试后把菜单动作派发到对应 iframe。
- 全局 `document` 的 `contextmenu` 一律阻止（可编辑元素除外，例如 textarea）。
- `readMailTextSelection`：要求 iframe `body` 内有非折叠选区；有指针坐标时用包含该点的选区矩形，否则用最后一个矩形，作为弹出层锚点。
- 弹出层放在阅读器内部，`role="menu"` 或 `"dialog"`，`data-mail-text-actions=类型`。菜单项：复制、翻译、问 AI。
  - 翻译面板：目标语言选择、复制结果、重试，结果容器 `data-mail-text-result`。
  - AI 面板：“解释这段”“提炼要点”、问题输入框（最长 2000 字）、“附上邮件正文”复选框，流式输出，可“停止”。
- 关闭条件：每 120ms 轮询一次选区，选区变了就关（WebKit 不把选区事件传给父页面）；任何包含它的元素滚动、窗口尺寸变化、在别处右键、按 Escape（焦点回到阅读器）。方向键、Home、End 在菜单项之间移动焦点。
- 没有选区时右键**不显示**任何覆盖层；拖选过程中也不显示。

### 4.11 iframe 内的键盘

- iframe 文档的 `keydown` 监听（有 Alt、Ctrl、Meta 或正在输入法组合时忽略）：
  - `ContextMenu` 键或 Shift+F10：打开选区菜单（有选区时）。
  - `t`（不带 Shift）：派发 `translate` 动作：有选区时打开选区翻译面板；工具栏翻译按钮在 iframe 保持焦点时同样作用于选区（按钮的 mousedown 不抢焦点）。
- 全局快捷键收不到 iframe 内的按键；iframe 获得焦点时只有上面这几个键生效。
- 其余按键（方向键、空格、PageDown 等）是 WebView 的默认行为：iframe 内只能横向滚动。纵向按键是否会传到外层滚动容器取决于引擎，**未核实**。

### 4.12 邮件内查找与高亮

不存在。没有 Cmd+F 处理，也没有正文内高亮。原生实现不需要复刻，但如果要新增，属于新功能。

### 4.13 缩放（字号）

- `textZoom` 范围 0.8–1.4，Cmd/Ctrl + `+` / `−` / `0` 以 0.1 为步长调整；设置页提供 0.9、1、1.1、1.25。
- 只影响基础样式里的 `font-size: Math.round(14.5 × textZoom × 10) / 10 px`（默认 14.5px），邮件里写死的像素字号不变。
- 改变会重建 `srcDoc`（整个文档重新加载、重新挂载）。
- 与 4.3 的 `zoom` 缩放无关；两者会叠加。

### 4.14 内存相关措施

**1bdc883（Reduce WebKit mail reader memory while preserving adaptive layout）**：

- 清洗全程放在一个脱离文档的 `DOMParser` 文档里，用 `IN_PLACE` 原地清洗，不再经过 DocumentFragment 加 `<template>`（旧做法会让许多旧文档常驻 WebKit）。
- 每次清洗后 `DOMPurify.removed.length = 0`，避免被删节点拖住整个文档。
- `wrapReplyHistory` 用节点的 `ownerDocument` 创建包裹元素，不再用全局 `document`。
- `clearSanitizeCache()` 同时重置按对象的 `WeakMap`。
- 正文 `pending` 表加 `keep` 标记：缓存修剪之后仍在进行中的读取，结果照常交给调用者，但不再回填缓存。
- `cacheGeneration` 计数：修剪之后，预取、`refreshOpenThread`、`selectThread` 都不再写缓存或预取。
- 测试：`entry.ts` 的清洗用例；reader-details 的 `trimDuringReads`（调用序列 `["active","previous","previous"]`，交付 `["active","previous"]`）。

**更早的措施**：

- v0.2.1（c3058d5）：按内容记住清洗和变暗的结果；每帧只测量一次（`frameCoalescer`）；消息块和 iframe 组件 memo 化；祖先背景记忆（`createAncestorResolver`）；`jsonEqual` 避免无谓的状态更新。
- v0.4.0（3e96748）：正文 LRU（`bodyCache`）。窗口隐藏 15 秒后，`App.tsx` 调用 `trimInactiveCaches()`（保留当前会话的正文；清空清洗缓存和深色缓存；详情缓存只保留选中会话）和 `api.trimMemory()`（SQLite `PRAGMA shrink_memory`）。
- v0.4.2（b0ba648）：内嵌图片改存去重的磁盘缓存，数据库不再存 base64；CID 图片缺失时按需重新拉取。
- v0.4.3（c42e402）：窗口隐藏 120 秒（`RELEASE_AFTER`，`main_window.rs`）后释放整个页面，用 `releasedView` 交接阅读位置；同时清空深色缓存。
- v0.3.8（e3df9a0）和 88c1b40：宽邮件滑块的修复。

## 5. 基础样式表（逐字）

`SandboxedEmailFrame.tsx` 生成的完整 `srcDoc` 模板（`${…}` 为插值）：

```html
<!doctype html>
<html style="color-scheme: ${colorScheme} !important;">
<head>
<meta charset="utf-8">
<meta name="referrer" content="no-referrer">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data: blob: ${allowRemoteImages ? "https:" : ""}; font-src data:; media-src 'none'; frame-src 'none'; form-action 'none';">
<base target="_blank">
<style>
  html, body {
    margin: 0;
    padding: ${bodyPadding};
    height: auto !important;
    min-height: 0 !important;
    background: ${bodyBg};
    color: ${textColor};
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", sans-serif;
    font-size: ${Math.round(14.5 * textZoom * 10) / 10}px;
    line-height: 1.7;
    word-wrap: break-word;
    -webkit-font-smoothing: auto;
  }
  html { overflow-x: auto !important; overflow-y: hidden !important; }
  body { overflow: visible !important; }
  ::selection { background-color: ${colorScheme === "dark" ? "rgba(89,143,255,0.40)" : "rgba(59,130,246,0.25)"}; }
  font.waftmail-tr { font: inherit; color: inherit; }
  table { max-width: 100%; }
  img { max-width: 100%; border-radius: 6px; }
  img:not([height]) { height: auto; }
  a { color: ${linkColor}; text-decoration: none; }
  [data-waftmail-link] { cursor: pointer; }
  a:hover { text-decoration: underline; }
  pre, code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }
  .waftmail-quote-block { display: none; }
  html.waftmail-quotes-open .waftmail-quote-block { display: block; margin-top: 12px; }
</style>
</head>
<body>${preparedHtml}</body>
</html>
```

插值取值：

| 变量 | 浅色主题 | 深色 + 调暗（默认） | 深色 + 不调暗（浅色纸张） |
|---|---|---|---|
| `colorScheme` | `light` | `dark` | `light` |
| `bodyPadding` | `2px 0` | `2px 0` | `18px 20px` |
| `bodyBg` | `transparent` | `transparent` | `#ffffff` |
| `textColor` | `#18181c` | `#eceef2` | `#18181c` |
| `linkColor` | `#1d4ed8` | `#7cb3ff` | `#1d4ed8` |
| `::selection` | `rgba(59,130,246,0.25)` | `rgba(89,143,255,0.40)` | `rgba(59,130,246,0.25)` |
| `font-size`（`textZoom` = 1） | `14.5px` | `14.5px` | `14.5px` |
| `preparedHtml` | 清洗结果 | 清洗结果经第 1 层 | 清洗结果 |

说明：

- 同一条规则同时作用于 `html` 和 `body`，所以内边距实际出现两次（例如浅色纸张模式下内容距 iframe 边缘约 36px × 40px）。
- 以上都是普通作者样式；邮件自己的 `<style>` 和内联样式按正常层叠覆盖它们，只有带 `!important` 的几条（`height`、`min-height`、`overflow`、根元素 `color-scheme`）邮件改不动（除非邮件自己也用 `!important` 且优先级更高）。
- 测试辅助 `tests/browser/entry.ts` 的 `frameDocument` 是这份模板的副本，差别是它把 `overflow: hidden` 写在 `html, body` 规则里，没有单独的两行 overflow。

阅读器外层与 iframe 相关的全局 CSS（`src/styles/index.css`，逐字）：

```css
/* While a pane divider is dragged, mail frames must not capture the pointer. */
body.waftmail-resizing iframe {
  pointer-events: none;
}

.waftmail-reading-column:has([data-mail-wide]) {
  max-width: none;
}

@media (forced-colors: none) {
  .waftmail-mail-scroll {
    appearance: none;
    background: transparent;
  }

  .waftmail-mail-scroll::-webkit-slider-runnable-track {
    height: 4px;
    border-radius: 999px;
    background: var(--waftmail-wash-strong);
  }

  .waftmail-mail-scroll::-webkit-slider-thumb {
    appearance: none;
    width: 32px;
    height: 8px;
    margin-top: -2px;
    border-radius: 999px;
    background: var(--waftmail-scroll-thumb-hover);
  }
}
```

## 6. 测试语料实际覆盖的 HTML/CSS 特性目录

来源：`tests/browser/corpus.ts`（equivalence 测试在 Chromium 和 WebKit 中各跑一遍）、`tests/browser/reader-details.tsx`、`mail-text-actions.tsx`、`released-view` 夹具。原生引擎至少要把这些渲染正确。

### 6.1 具名邮件

| 邮件 | 覆盖的特性 |
|---|---|
| plain paragraphs | `p`、`b` |
| text only | 没有 HTML 部分；文本里有 `<not a tag>` 和 `&`（走“纯文本当 HTML”路径） |
| nested backgrounds | `table width=600 bgcolor cellpadding=0 cellspacing=0 style="border…"`；`td` 的 `padding`、`background`；`h1` 的 `color`、`margin`；`span` 颜色；`div` 的 `background-color`、`border`、`padding`；`a` 的 `display:inline-block`、`border-radius`；rgba 徽章；`linear-gradient` 背景；`background: url(data:…) #fde68a`；`td bgcolor=#111827`；`<font color size=2 face=Arial>` |
| translucent ladder | rgba 透明度阶梯；`b`、`em`、`u` |
| zebra table | `table border=1 bordercolor`、`border-collapse`；`thead th colspan=8`；`tr bgcolor` 和 `style="border-color"`；`td` 的 `border-top`、`background-color` |
| beyond 4000 elements | 45 节 × 12 行；`h3`、`table`、`td`、`b`、`i`、`u`、`em`（验证第 2 层的 4000 上限） |
| pre-marked elements | 邮件自带 `data-waftmail-dark="1"` / `"0"`；`section`、`article`；`background:#000;color:#000` |
| style sheet（`<style>` 在开头）和 style sheet in body（在 `<p class="lead">` 之后） | `!important`；类、后代、子代、相邻兄弟、通用兄弟选择器；`inherit`、`currentColor`；属性选择器 `[style*=…]`、`[data-waftmail-dark="1"]`；`display:none`、`display:contents`；`:not()`、`:nth-child(odd)`；`@media (max-width: 9999px)`；`body { background-color: #ffffff !important; color: #222; }` |
| has selector（普通与转义 `:h\61s`，放在开头和正文里各一份） | `:has([data-waftmail-dark="1"])`、`:has(> span[style*="color"])`、`:has(.late[data-waftmail-dark="1"]) .inner`、`:has(+ .row[data-waftmail-dark])`（依赖第 2 层写入的属性，测试记忆与不记忆两种遍历的等价） |
| transitions and animations | `transition`、`@keyframes`、`animation`（包括暂停的、负延迟的） |
| deep chain | 70 层嵌套 `div`、120 个 `span` |
| links and images | `a` 带 `target`/`ping`；`mailto:`；`javascript:`；`cid:` 图片（`<Logo@Example.test>` 大小写混合）和缺失的 cid；远程横幅 `width=600`；24×24 图标；`//` 协议相对地址加 `srcset`；1×1 `open.gif`；google-analytics 2×2；data URI 像素；`picture`/`source srcset`；`map`/`area`；`table`/`td` 的 `background` 属性；`form`/`input`/`button`、`script`、`iframe`、`object`；`onclick`/`onmouseover`；`.gmail_quote` 内含 `blockquote type=cite`；`#divRplyFwdMsg` 内含 `<font size face color>`。附件：att-logo（预览为 PIXEL，cid `<Logo@Example.test>`）、notes.pdf、late.png（cid 缺失、无预览） |
| declares a dark scheme | `<meta name="color-scheme" content="light dark">`；`@media (prefers-color-scheme: dark)` |
| svg and oddities | 内联 `svg` 的 `rect`/`text` 与 `fill`；`currentColor`/`inherit`/`initial`；`border-top-color`；rgba 边框；颜色 alpha 0.1 / 0.15 / 0.16（卡在阈值两侧）；`#2563EB`、`hsl()`；`pre`/`code`；`blockquote` 的 `border-left`；嵌套 `ul`/`li`；空 `div`；`br`；`hr` |
| empty | 空字符串 |
| unclosed and misnested | 未闭合、交叉嵌套的标签（考验 HTML5 解析的纠错规则） |

### 6.2 随机生成的邮件

28 封随机邮件（30–260 个元素）和 8 封带 `:has` 的随机邮件。标签：`div`、`p`、`span`、`b`、`i`、`a`、`section`、`ul`、`li`、`h2`、`blockquote`、`font`、`table`。颜色取自 COLORS 列表：3/6/8 位十六进制、命名色、空格写法的 `rgb()`、`rgb(100% 0% 0%)`、`rgba`、`/` 透明度、`hsl`/`hsla`。部分使用 `!important`、`bgcolor`、`font color`，以及 `display: none | contents | inline-block`。

### 6.3 阅读器夹具里额外出现的特性

- `min-width:2000px` 块、`display:block; text-align:right` 的链接。
- `min-width:1440px; table-layout:fixed` 表格、`td style="width:1120px"`、`text-align:center`。
- `width:100%; overflow:hidden` 包裹层；`overflow:hidden; height:12px` 裁切层。
- `display:flex; justify-content:center` 包裹层。
- `<p dir="rtl">` 阿拉伯文、正文中段的 `<style>html{direction:rtl}</style>`。
- `<img width="1440">` 的 data PNG；`data:image/svg+xml` 的 80×1800 SVG 作为晚到图片。
- `<meta name="color-scheme" content="light dark">` 加深色背景 `#141414` 上的 `#070707` 文字。
- 60 段长邮件（释放页面后恢复滚动）。
- 纯文本邮件（`htmlBody: ""`），包含中文句子。

### 6.4 最低支持清单（从以上归纳）

- **HTML 解析**：完整 HTML5 树构建算法（含纠错、`<head>`/`<body>` 归属规则、`<table>` 寄养）。
- **表格**：`table`/`thead`/`tbody`/`tr`/`td`/`th`，`colspan`，`table-layout: fixed` 与自动布局，`border-collapse`，`min-width` 与 `width`。
- **旧式表现属性**：`bgcolor`、`width`、`height`、`align`、`valign`、`cellpadding`、`cellspacing`、`border`、`bordercolor`、`background`（远程允许时）、`<font color>`、`dir`。
- **CSS 选择器**：类型、类、ID、属性（含 `*=`）、后代、子代、`+`、`~`、`:not()`、`:nth-child()`、`:has()`（含转义写法）、`:hover`、`::selection`。
- **CSS 层叠**：`!important`、内联 > 样式表、`inherit`、`initial`、`currentColor`。
- **CSS 属性**：`color`、`background`/`background-color`/`background-image`（`linear-gradient`、`url(data:)`）、`border*`（含单边颜色）、`border-radius`、`padding`、`margin`、`display`（block、inline、inline-block、flex、none、contents、table*）、`justify-content`（含 `safe center`）、`flex-direction`、`overflow`/`overflow-x`/`overflow-y`、`width`/`min-width`/`max-width`/`height`、`text-align`、`direction`、`white-space: pre-wrap`、`word-wrap: break-word`、`line-height`、`font-family`/`font-size`、`text-decoration`、`visibility`、`opacity`、`pointer-events`、`cursor`、`zoom`、`color-scheme`、`transition`、`animation`。
- **@ 规则**：`@media (max-width)`、`@media (prefers-color-scheme: dark)`、`@keyframes`；（未在语料中出现但邮件常见：`@font-face` 的 `data:` 字体、`@import` 会被 CSP 拦截）。
- **替换元素**：`img`（`data:` PNG/GIF/SVG、`width`/`height` 属性、`max-width:100%` + `height:auto` 的保持宽高比缩放）、`picture`/`source`、内联 `svg`（`rect`、`text`、`fill`、`currentColor`）、`hr`、`br`。
- **颜色语法**：十六进制 3/4/6/8 位、全部 CSS 命名色、`rgb()/rgba()` 逗号与空格斜杠写法、百分比、`hsl()/hsla()`、`transparent`、`color(srgb …)`。

## 7. 现有测试中原生阅读器也必须满足的不变量（检查清单）

### 7.1 清洗（`equivalence.test.mjs` / `entry.ts`，Chromium 与 WebKit）

- [ ] 完整文档输入得到 1.6 节给出的**逐字**输出，`declaresDarkScheme` 与 `hasQuotes` 均为 true。
- [ ] 清洗后 `DOMPurify.removed` 为空（原生实现的等价要求：清洗不保留对已删除节点或源文档的引用）。
- [ ] 清空缓存后重新打开，结果相等。
- [ ] 全部语料 × 4 种开关组合：带缓存的结果与直接清洗的结果相等。
- [ ] 三个内容相同的新对象只清洗一次；嵌在其他邮件里的邮件按对象缓存。
- [ ] 逐出之后会重新清洗 8 次。
- [ ] 同一 id 下内容改变时绝不返回旧缓存。
- [ ] 命中次数 = 2 × 实际运行次数。
- [ ] 回复引用（`mail-interactions`）里的原文不包含任何 `img`（`[data-reply-quote-body]` 内）；AI 润色预览去掉 `img`、`javascript:`、`onerror`。

### 7.2 深色第 1 层

- [ ] 带缓存与不带缓存的结果相同；同一 HTML 最多运行一次。
- [ ] 声明了深色方案时原样通过；空输入返回 `""`。
- [ ] 清空缓存只会遗忘，不会改变结果。

### 7.3 深色第 2 层

- [ ] 对每封语料的三个变体（第 1 层之后、只清洗、原始 HTML），带记忆的遍历与普通遍历结果逐字节相同（整个 `outerHTML` 以及每个元素的 `style`）。
- [ ] 带记忆的样式读取次数 ≤ 普通遍历；含 `:has()` 的邮件走普通遍历，读取次数相同；总体上带记忆的读取次数 < 普通遍历。
- [ ] 被第 2 层改动的帧数 > 50；带邮件样式表的帧数 > 60；走普通遍历的帧数 ≥ 12。
- [ ] 第 4001 个及以后的元素不处理；`data-waftmail-dark="1"` 的元素不处理，`"0"` 照常处理。

### 7.4 阅读器（`reader-details.test.mjs`，两种视图）

- [ ] 主题标题显示；收件人详情对话框列出 34 人；安全详情对话框可打开、关闭。
- [ ] 手动模式下点“翻译邮件”才翻译；切到下一封不翻译；“always”模式自动翻译。
- [ ] 两封邮件的会话渲染为 2 个 `article`。
- [ ] 480px 宿主、`min-width:2000px`：`zoom === "1"`，`overflowX === "auto"`，`scrollWidth > clientWidth`，滚到最右后链接完整可见。
- [ ] 自带深色方案的邮件：`#070707` 文字的计算颜色不再是 `rgb(7, 7, 7)`；`#ececec` 保持 `rgb(236, 236, 236)`。
- [ ] 折叠消息头显示“1 个附件”；附件在 iframe 之前（文档顺序）。
- [ ] 历史引用块（`#divRplyFwdMsg` 之后的内容）不进入翻译输入。
- [ ] 内嵌预览：先显示正文，`img` 的 `src` 保持 `cid:screen@example.test`；预览到达后变成 `data:image/png;…`，且**仍是同一个文档对象**。
- [ ] 快速切换 8 封邮件：内嵌图请求序列为 `["example:graph:inline", "example:graph:inline:1"]`，第一个完成后第三个请求是 `example:graph:inline:8`（中间排队的被丢弃）。
- [ ] 4.2 节的高度伸缩断言（< 300 → ≥ 1800 → ≥ 3000 → < 300，末尾元素始终在 iframe 内）。
- [ ] 4.3 节表格中的全部宽内容断言（1440 模板缩放 > 0.8 且无滑块、裁切包裹层、过期滑块范围、链接覆盖层跟随、滑块值归零、恢复 716、响应式图片、纵向裁切、引用中的宽表、居中 flex、RTL）。
- [ ] 后台修剪：调用 `["active","previous","previous"]`，交付 `["active","previous"]`。

### 7.5 选区与右键（`mail-text-actions.test.mjs`）

- [ ] iframe `sandbox` 属性恰好为 `"allow-same-origin"`（原生等价：正文不执行脚本、不提交表单、不弹窗、不导航）。
- [ ] 拖选得到的选区文字与段落文字完全一致；拖选过程中不出现覆盖层。
- [ ] 没有选区时右键不出现覆盖层；有选区时右键恰好出现一个菜单，位于阅读器范围内；点击别处关闭。
- [ ] 按 End 聚焦到“问 AI”；“复制”把段落写入剪贴板并提示“已复制”。
- [ ] 侧边栏的 `contextmenu` 被阻止；textarea 的不被阻止。
- [ ] 在 iframe `body` 上按 ContextMenu 键打开菜单（Chromium）。
- [ ] 选区翻译请求为 `{messageId: "message-0", segments: [段落], targetLang: "zh-CN"}`；正文文字不变；结果面板位置正确；复制结果、失败、重试、改为 fr 都正常。
- [ ] Escape 把焦点还给阅读器；AI 请求、失败、密钥设置、流式输出、停止都按测试进行；切换会话会取消进行中的请求。
- [ ] 纯文本邮件（`htmlBody: ""`）能选中“请查看下周的项目安排。”；工具栏翻译按钮打开面板，段落为该句。
- [ ] 深色模式、740×560 窗口下面板位置正确。
- [ ] 工具栏翻译按钮获得焦点时按 T 翻译整封邮件，段落中包含“Our warehouse team”。
- [ ] 全程没有应用错误。

### 7.6 页面释放与未读（`released-view.test.mjs`、`unread-reader.test.mjs`）

- [ ] 60 段邮件：阅读器 `scrollHeight > 1200`；`scrollTop` 420 被恢复；用户滚到 80 后不被拉回。
- [ ] 从搜索结果打开垃圾邮件文件夹里的命中邮件（`spam-hit`）：该邮件展开并渲染正文 iframe，同一会话里更新的那封（`newest`）保持折叠、没有 iframe，不属于该文件夹的 `regular` 不显示。
- [ ] 阅读器显示主题文字；“已回复”徽标的位置边界正确。

### 7.7 单元测试（`tests/unit`）

- [ ] sanitizeCache：同对象命中；不同开关、id、版本分开存；正文与纯文本输入；内联 id、预览、顺序都参与判定；键不冲突；LRU 与字符上限；超大条目不保留。
- [ ] bodyCache：修剪时保留活动条目；字节计数精确。
- [ ] frameCoalescer：第一个请求立即运行；合并为最新参数；每帧最多一次；flush；cancel；可重入；抛错处理；`frameOrTimeout` 兜底；隐藏窗口下运行 `[1, 3]`。
- [ ] ancestorMemo：与普通遍历相等；每个祖先只问一次；`:has` 检测；转义 `:has` 检测。

### 7.8 Rust（`security.rs`、`privacy.rs`、`mime.rs`、`gmail.rs`、`reliability_tests.rs`）

- [ ] `click_preview_and_confirmation_follow_the_visible_destination`：safelinks 预览 host 为 docs.example.org、site 为 example.org、via 正确、不是未知；substack 跳转为未知，只在“Sign in”或 URL 形式的标签时警告；`http://…/login` 配“Sign in”警告；alice/bob 的 github.io 互指警告；proofpoint 标签不一致警告；公网 IP 203.0.113.8 警告；西里尔字母 `аpple` 主机警告；品牌警告按预期；mailto 的 site 是地址本身。
- [ ] `full_html_body_and_quoted_security_advisory`、`routine_svg_keeps_an_attachment_warning_without_flagging_the_mail`。
- [ ] `ordinary_images_and_tracking_links_do_not_count_as_pixels`、`detects_multiple_tracker_vendors`。
- [ ] `mislabeled_cid_images_generate_a_preview_only_for_recognized_bytes`、`unnamed_forwarded_attachments_are_recognized_and_keep_their_bytes`。
- [ ] Gmail `multipart/mixed` 拼接期望 `"<pre>A &lt; B</pre>\n<p>Full version</p>\n<pre>Final line</pre>"`。
- [ ] `inline_images_store_no_sqlite_base64_deduplicate_blobs_migrate_legacy_rows_and_refetch_cid_after_clear`、`graph_inline_images_are_loaded_from_validated_attachment_metadata`、`previously_cached_mislabeled_cid_images_display_without_downloading`。

## 8. 对原生渲染器的含义（摘要）

1. 清洗目前依赖浏览器 `DOMParser` 和 DOMPurify。原生版本需要一个语义等价的 Rust 清洗器（html5ever 树构建 + 等价的白名单），并逐字复现第 1.6 节的步骤顺序和 `<head>` 丢弃规则；建议把 equivalence 语料的清洗输出导出成黄金文件来比对。
2. 深色第 2 层、翻译分段、链接矩形、宽表处理都读取**计算样式和布局几何**；原生引擎必须在层叠和布局之后提供这些查询，并允许写回 `!important` 内联样式后增量重排。
3. 现在“iframe 无脚本 + 父页面覆盖层”的结构，在原生实现里可以简化为：渲染器直接做命中测试，但对外行为（只打开 http/https/mailto、先确认、预览状态框、中键、右键菜单、键盘可达）必须保持。
4. 网络策略要等价于 CSP：只允许 `data:`、`blob:`，允许远程时再加 `https:`；`http:` 永不加载；字体只允许 `data:`；不加载样式表、媒体、子框架。
