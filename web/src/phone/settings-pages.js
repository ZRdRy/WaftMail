// The settings pages: what stands on them, as plain tables.

import { addMailbox, fixAccount } from "./accounts.js";
import { copied } from "./acts.js";
import { Templates } from "./ai.zh.js";
import { at } from "./clock.js";
import { Accounts, Contacts } from "./data.zh.js";
import { fullTime } from "./dates.zh.js";
import { esc, icon } from "./dom.js";
import { startOver } from "./launch.js";
import { acct, Bus, Prefs, Scope, setThreads, setTodos, thread, Threads, Todos } from "./mailbox.js";
import { ask } from "./menu.js";
import { wait } from "./motion.js";
import { Toast } from "./notices.js";
import { Nav } from "./pages.js";
import { presetSheet, releaseNotes } from "./settings.js";
import { Sheet, sheetHead } from "./sheets.js";
import { faceLock, lockScreen } from "./system.js";

const nav = (n, i, c, to, val = "") => ({ t: "nav", n, i, c, to, val });

const sw = (n, k, sub = "") => ({ t: "sw", n, k, sub });

const pick = (n, k, opts, sub = "") => ({ t: "pick", n, k, opts, sub });

const btn = (n, run, kind = "blue") => ({ t: "btn", n, run, kind });

/** Says that something was done. The demo has nothing behind it that could fail. */
export const say =
  (t, i = "check") =>
  () =>
    Toast.show(t, { icon: i });

const AIs = [
  ["own", "你自己配置的服务", "https://ai.example.com/v1"],
  ["home", "自己电脑上的模型", "http://192.168.1.20:11434/v1"],
];
const nameIn = (list, k) => list.find((x) => x[0] === k)[1];

const TrLangs = [
  "简体中文",
  "繁體中文",
  "English",
  "日本語",
  "한국어",
  "Français",
  "Deutsch",
  "Español",
  "Português",
  "Italiano",
  "Русский",
];

const Engines = [
  ["online", "在线翻译", "免配置 · 免费"],
  ["ai", "当前的 AI 模型", "术语更自然"],
  ["own", "自定义模型", "填好地址和密钥就能用"],
];
export const engineName = () => nameIn(Engines, Prefs.trEngine);

const Quick = [
  ["礼貌确认", "礼貌确认收到并同意、配合推进"],
  ["追问细节", "礼貌追问关键细节、时间节点或下一步行动"],
  ["真诚致谢", "真诚致谢并简洁收尾"],
  ["委婉拒绝", "温和得体地婉拒或暂缓"],
];

const ToneList = [
  ["专业得体", "专业、克制、礼貌"],
  ["简明扼要", "直接切入重点"],
  ["亲切自然", "温暖自然、有人情味但保持得体"],
];

const SK = [
  ["archive", "归档"],
  ["trash", "删除"],
  ["read", "已读 / 未读"],
  ["snooze", "稍后"],
  ["star", "星标"],
  ["move", "移动"],
];

Object.assign(Prefs, {
  nt_me: "all",
  nt_work: "all",
  nt_qq: "people",
  ds1: true,
  ds2: true,
  ds3: true,
  ds4: true,
  davKind: "nas",
  davCred: true,
  tone: 0,
  preview: 1,
  trTo: 0,
  autoLock: 0,
  keep: 1,
  todoRange: 0,
});
for (const a of Accounts)
  Object.assign(Prefs, {
    ["grp_" + a.id]: a.id === "work" ? "work" : "me",
    ["ro_" + a.id]: false,
    ["cp_" + a.id]: true,
  });

/** The choices of a picker that are only counted. */
const byNumber = (list) => list.map((name, i) => [i, name]);

/** People whose mails may load their pictures. */
const Senders = [thread("dispatch")?.from, thread("focuswell")?.from, thread("coffee")?.from].filter(Boolean);

export const Pages = {
  root: () => ({
    title: "设置",
    groups: [
      {
        rows: [
          ...Accounts.map((a) => ({ t: "acct", a })),
          { t: "btn", n: "添加邮箱", i: "plus", run: () => addMailbox(), kind: "blue" },
        ],
      },
      {
        rows: [
          nav("通用", "settings-2", "#8a8f9c", "general"),
          nav("通知", "bell", "#e5484d", "notify", Prefs.notify ? "开" : "关"),
          nav("滑动操作", "move-horizontal", "#2f74f0", "swipe"),
          nav("应用锁", "scan-face", "#16a34a", "lock", Prefs.lock ? "面容 ID" : "关"),
        ],
      },
      {
        rows: [
          nav("阅读", "book-open", "#e08a0c", "read"),
          nav("撰写与签名", "pen-line", "#2f74f0", "write"),
          nav("翻译", "languages", "#0d9488", "trans", engineName()),
          nav("AI 与安全", "sparkles", "#7c5ce0", "ai", Prefs.ai ? "开" : "未开启"),
        ],
      },
      {
        rows: [
          nav("联系人", "book-user", "#8a8f9c", "contacts", `${Contacts.length} 位`),
          nav(
            "备份与同步",
            "cloud-upload",
            "#2f9fe0",
            "backup",
            Prefs.icloud ? "iCloud" : Prefs.webdav ? "WebDAV" : "关",
          ),
        ],
      },
      { rows: [nav("关于 Waft", "info", "#8a8f9c", "about", "1.0")] },
    ],
  }),
  general: () => ({
    title: "通用",
    groups: [
      { h: "外观", rows: [{ t: "looks" }] },
      {
        h: "列表",
        rows: [
          { t: "dens" },
          pick("正文预览", "preview", [
            [0, "不显示"],
            [1, "1 行"],
            [2, "2 行"],
          ]),
        ],
      },
      { rows: [{ t: "lang", n: "界面语言" }] },
      {
        h: "看完一封以后",
        rows: [
          sw("打开邮件时自动标为已读", "openRead"),
          pick("归档或删除后", "afterDone", [
            ["list", "返回列表"],
            ["next", "打开下一封"],
          ]),
          sw("回复后自动归档", "replyArchive", "发送后把这封移出收件箱"),
          sw("移到废纸篓前先确认", "confirmTrash", "关闭时直接移走，可以撤销"),
        ],
      },
      { rows: [nav("外接键盘快捷键", "keyboard", "#8a8f9c", "keys")] },
    ],
  }),
  notify: () => ({
    title: "通知",
    groups: [
      {
        rows: [
          sw("新邮件通知", "notify"),
          ...(Prefs.notify
            ? [sw("显示邮件内容", "notifyDetail", "关闭后只提示“有新邮件”"), sw("App 图标显示未读数", "badge")]
            : []),
        ],
      },
      {
        h: "验证码",
        f: "验证码到了，从屏幕顶部弹出，点一下就复制，复制后自动标为已读。锁屏时在通知里直接复制。",
        rows: [sw("在顶部显示登录验证码", "otpTop")],
      },
      {
        h: "哪些邮件会提醒",
        rows: Accounts.map((a) =>
          pick(a.name, "nt_" + a.id, [
            ["all", "全部来信"],
            ["people", "只有往来邮件和验证码"],
            ["none", "不提醒"],
          ]),
        ),
      },
      {
        h: "关于后台收信",
        f: "Waft 没有自己的服务器，手机直接从邮箱收信。App 不在前台时，由系统决定多久收一次，提醒可能晚几分钟到几十分钟。",
        rows: [sw("后台 App 刷新", "refresh"), btn("看看锁屏上的样子", () => lockScreen())],
      },
    ],
  }),
  swipe: () => ({
    title: "滑动操作",
    groups: [
      { rows: [{ t: "swipes" }] },
      { h: "往左滑", rows: [pick("滑到底", "swipeL2", SK), pick("中间的按钮", "swipeL1", SK)] },
      { h: "往右滑", rows: [pick("滑到底", "swipeR1", SK), pick("中间的按钮", "swipeR2", SK)] },
    ],
  }),
  lock: () => ({
    title: "应用锁",
    groups: [
      {
        f: "打开 Waft 时先看一眼面容 ID。它保护的是 App 界面，不会额外加密手机上的文件。",
        rows: [
          sw("用面容 ID 锁定 Waft", "lock"),
          ...(Prefs.lock
            ? [pick("自动锁定", "autoLock", byNumber(["立即", "离开 1 分钟后", "离开 5 分钟后", "离开 15 分钟后"]))]
            : []),
        ],
      },
      ...(Prefs.lock ? [{ rows: [btn("现在锁定", () => faceLock())] }] : []),
    ],
  }),
  read: () => ({
    title: "阅读",
    groups: [
      { h: "文字大小", rows: [{ t: "size" }] },
      {
        h: "隐私",
        rows: [
          sw("阻止远程图片", "blockImg", "需要时在邮件里点一下显示"),
          sw("阻止跟踪器", "blockTrack"),
          nav("已允许显示图片的发件人", "", "", "senders", Senders.length),
        ],
      },
      { h: "显示", rows: [sw("深色模式下调暗邮件", "dim", "白底的邮件也变成深色")] },
      {
        h: "AI 复核",
        f: "会把发件域名、脱敏摘录和链接域名发给你选的 AI 服务。风险等级始终由本机规则判断。",
        rows: [sw("打开邮件时自动获取 AI 复核意见", "aiReview")],
      },
    ],
  }),
  senders: () => ({
    title: "已允许显示图片",
    groups: [
      {
        f: Senders.length ? "点一下可以移除。" : "还没有允许任何人。",
        rows: Senders.map((n) => ({
          t: "btn",
          n,
          kind: "",
          run() {
            Senders.splice(Senders.indexOf(n), 1);
            Nav.top.refresh();
            Toast.show(`已移除 ${n}`, { icon: "image-off" });
          },
        })),
      },
    ],
  }),
  write: () => ({
    title: "撰写与签名",
    groups: [
      {
        h: "撤销发送",
        f: "点发送后先等几秒，这段时间里可以收回来。",
        rows: [
          {
            t: "seg",
            k: "undo",
            opts: [
              [0, "立即发送"],
              [5, "5 秒"],
              [10, "10 秒"],
            ],
          },
        ],
      },
      {
        rows: [
          pick(
            "默认从哪个邮箱发",
            "from",
            Accounts.map((a) => [a.id, a.name]),
          ),
          sw("自动加上签名", "sign"),
        ],
      },
      ...Accounts.filter((a) => !a.bad).map((a) => ({
        h: `${a.name} · ${a.email}`,
        rows: [
          { t: "in", n: "显示名称", v: a.sendAs, set: (v) => (a.sendAs = v) },
          { t: "area", v: a.sign, ph: "签名", set: (v) => (a.sign = v) },
        ],
      })),
      {
        h: "模板",
        f: "写信时点键盘上方的 ＋ 就能插入。",
        rows: [
          ...Templates.map((t) => ({
            t: "btn",
            n: t.name,
            kind: "",
            run: () =>
              new Sheet({
                name: "tpl",
                html: `${sheetHead(t.name)}<div class="mini-tr"><p class="src" style="white-space:pre-line">${esc(t.text)}</p></div><div class="s-foot"><button class="btn prom" data-act="sheet-close">完成</button></div>`,
              }),
          })),
          btn("新建模板", () => {
            Templates.push({ name: "新模板", text: "" });
            Nav.top.refresh();
          }),
        ],
      },
    ],
  }),
  trans: () => ({
    title: "翻译",
    groups: [
      {
        rows: [
          pick("翻译成", "trTo", byNumber(TrLangs)),
          {
            t: "seg",
            k: "trWhen",
            opts: [
              ["ask", "手动翻译"],
              ["always", "外语邮件总是翻译"],
            ],
          },
        ],
      },
      {
        h: "翻译引擎",
        f: "保留邮件原来的排版、链接和图片位置。密钥存在系统钥匙串里。",
        rows: Engines.map(([v, n, sub]) => ({ t: "radio", k: "trEngine", v, n, sub })),
      },
      ...(Prefs.trEngine === "own"
        ? [
            {
              h: engineName(),
              rows: [
                { t: "in", n: "密钥", ph: "粘贴后自动测试", pw: 1 },
                { t: "in", n: "接口地址", ph: "https://" },
                { t: "in", n: "模型", ph: "模型名称" },
              ],
            },
          ]
        : []),
      {
        rows: [
          btn("测试翻译", () => Toast.show("试译结果：早上好，信已收到。", { icon: "languages" })),
          btn("清除本地译文缓存", say("已清除 32 条译文", "trash-2")),
        ],
      },
    ],
  }),
  ai: () => ({
    title: "AI 与安全",
    groups: [
      { f: "用于起草回复、润色、提取待办和复核可疑邮件。", rows: [sw("启用 AI 助手", "ai")] },
      ...(Prefs.ai
        ? [
            {
              h: "AI 模型",
              f: "密钥只存在这台手机的钥匙串里。修改后自动测试并保存。",
              rows: [
                pick("服务商", "aiProvider", AIs),
                { t: "in", n: "模型", ph: "模型名称", v: "my-model" },
                { t: "in", n: "密钥", v: "123456789012", pw: 1 },
                { t: "in", n: "地址", v: AIs.find((x) => x[0] === Prefs.aiProvider)[2], ph: "https://" },
                btn("测试连接", async () => {
                  Toast.show("正在测试…", { icon: "loader-circle", ms: 5000 });
                  await wait(900);
                  Toast.show("连接正常");
                }),
              ],
            },
            {
              h: "AI 功能",
              rows: [
                nav("AI 回复", "", "", "ai-reply", `${Quick.length} 个快捷回复`),
                nav("待办提取", "", "", "todo", Prefs.todoAuto ? "自动" : "手动"),
                sw("AI 复核可疑邮件", "aiPhish"),
              ],
            },
          ]
        : []),
      {
        h: "自动分拣",
        f: "用一个又快又省的小模型分拣收件箱，和上面的 AI 模型各自独立。",
        rows: [
          sw("启用决策模型", "aiSort"),
          ...(Prefs.aiSort
            ? [
                { t: "txt", n: "服务", val: nameIn(AIs, "own") },
                sw("找出待回复的邮件", "ds1"),
                sw("按类别归类", "ds2"),
                sw("发送前检查有没有漏附件", "ds3", "会把草稿的主题和正文发给决策模型"),
                sw("提示可疑邮件", "ds4", "风险等级仍由本机规则判断"),
                btn("补分拣最近 300 封", async () => {
                  Toast.show("正在分拣…", { icon: "sparkles", ms: 5000 });
                  await wait(1300);
                  Toast.show("分拣了 41 封邮件", { icon: "sparkles" });
                }),
              ]
            : []),
        ],
      },
    ],
  }),
  "ai-reply": () => ({
    title: "AI 回复",
    groups: [
      {
        h: "快捷回复",
        f: "在「AI 回复」里点一下，就按这段要求起草。",
        rows: [
          ...Quick.map((q) => ({ t: "two", n: q[0], sub: q[1], run: () => presetSheet(q, Quick) })),
          btn("添加快捷回复", () => presetSheet(null, Quick)),
        ],
      },
      {
        h: "语气",
        f: "上次用过的会自动成为默认。",
        rows: [
          ...ToneList.map((q, i) => ({
            t: "two",
            n: q[0],
            sub: q[1],
            on: (Prefs.tone ?? 0) === i,
            run: () => presetSheet(q, ToneList),
          })),
          btn("添加语气", () => presetSheet(null, ToneList)),
        ],
      },
      {
        h: "每次回复都遵守",
        rows: [
          { t: "area", v: Prefs.aiEvery || "", ph: "例如：落款写全名；不用感叹号", set: (v) => (Prefs.aiEvery = v) },
        ],
      },
    ],
  }),
  todo: () => ({
    title: "待办提取",
    groups: [
      {
        f: "开启后，符合范围的未读来信会发给你配置的 AI 服务，用来找出要做的事。",
        rows: [
          sw("自动提取待办", "todoAuto"),
          ...(Prefs.todoAuto ? [{ t: "seg", k: "todoRange", opts: byNumber(["24 小时", "48 小时", "7 天"]) }] : []),
        ],
      },
      {
        h: "提取规则",
        rows: [{ t: "area", v: "只提取需要我本人去做的事；忽略营销和系统通知；有截止时间的写明日期。", set() {} }],
      },
    ],
  }),
  contacts: () => ({
    title: "联系人",
    right: `<button class="gbtn glass" data-act="csv" aria-label="导入导出">${icon("ellipsis")}</button>`,
    find: "姓名或邮箱",
    groups: [
      {
        h: "常联系",
        f: "联系人来自你的往来邮件。只存在这台手机上。",
        rows: [...Contacts].sort((a, b) => b.n - a.n).map((c) => ({ t: "person", c })),
      },
    ],
  }),
  backup: () => ({
    title: "备份与同步",
    groups: [
      {
        f: "你的 iPhone、iPad 和 Mac 会用同一套邮箱、签名、模板、待办和 AI 设置，新设备不用再登录一遍。内容加密后才存进你的 iCloud，邮件本身不会存进去。",
        rows: [
          sw("用 iCloud 同步", "icloud"),
          ...(Prefs.icloud ? [{ t: "txt", n: `${Accounts.length} 个邮箱`, val: "刚刚同步" }] : []),
        ],
      },
      {
        f: "把邮箱账号配置加密后存到你自己的网盘，换手机或在电脑上装 Waft 时一次恢复。",
        rows: [sw("用 WebDAV 同步", "webdav")],
      },
      ...(Prefs.webdav
        ? [
            {
              h: "网盘",
              rows: [
                {
                  t: "seg",
                  k: "davKind",
                  opts: [
                    ["nas", "家里的 NAS"],
                    ["other", "其他"],
                  ],
                },
                { t: "in", n: "地址", v: "https://dav.example.com" },
                { t: "in", n: "用户名", v: Accounts[0]?.email.split("@")[0] },
                { t: "in", n: "应用密码", v: "12345678", pw: 1 },
                { t: "in", n: "同步密码", v: "123456789012", pw: 1 },
              ],
            },
            {
              h: "状态",
              rows: [
                { t: "txt", n: `${Accounts.length} 个邮箱`, val: "刚刚同步" },
                btn("立即同步", say("已经是最新的", "cloud-upload")),
              ],
            },
            {
              h: "登录凭据",
              f: "恢复密钥请存在密码管理器里，换手机时要用。",
              rows: [
                sw("一起备份邮箱登录", "davCred"),
                btn("查看恢复密钥", () =>
                  ask({
                    title: "恢复密钥",
                    text: `<span class="key">WAFT-7K2M-9QXD-4LTP</span><br>在新手机上恢复邮箱登录时需要它。`,
                    buttons: [{ label: "拷贝", kind: "prom", run: copied }, { label: "完成" }],
                  }),
                ),
                btn("从备份恢复邮箱", say("备份里的邮箱都已在这台手机上")),
              ],
            },
          ]
        : []),
    ],
  }),
  keys: () => ({
    title: "快捷键",
    groups: [
      {
        f: "接上键盘后可以用。长按 ⌘ 也能看到这张表。",
        rows: [
          ["下一封 / 上一封", "J / K"],
          ["归档", "E"],
          ["稍后处理", "H"],
          ["标为未读", "U"],
          ["星标", "S"],
          ["翻译邮件", "T"],
          ["回复 / 全部 / 转发", "R / A / F"],
          ["AI 回复", "G"],
          ["删除", "#"],
          ["写新邮件", "C"],
          ["搜索", "⌘ K"],
        ].map(([n, v]) => ({ t: "txt", n, val: v, mono: 1 })),
      },
    ],
  }),
  about: () => ({
    title: "关于",
    groups: [
      { rows: [{ t: "about" }] },
      {
        rows: [
          btn("更新说明", () => releaseNotes()),
          {
            t: "btn",
            n: "在 GitHub 上查看源代码",
            kind: "blue",
            run: say("在 App 里，这里会打开 GitHub", "arrow-up-right"),
          },
        ],
      },
      {
        f: "下载的邮件和草稿只存在这台手机上。密码和密钥也一样，打开 iCloud 同步后，它们会加密存进你自己的 iCloud。Waft 没有自己的服务器，也不收集使用数据。",
        rows: [{ t: "txt", n: "本机邮件", val: "1.6 GB" }, btn("清理附件缓存", say("已释放 318 MB", "hard-drive"))],
      },
    ],
  }),
  acct: (id) => {
    const a = acct(id);
    return {
      title: a.name,
      groups: [
        { rows: [{ t: "head", a }] },
        ...(a.bad
          ? [
              {
                f: "密码或授权码可能改过了。更新后会自动补收这段时间的邮件。",
                rows: [btn("更新密码", () => fixAccount(a.id))],
              },
            ]
          : [
              {
                rows: [
                  { t: "txt", n: "上次收信", val: a.synced },
                  btn("立即收信", say(`${a.name} · 已是最新`, "refresh-cw")),
                ],
              },
            ]),
        {
          h: "身份",
          rows: [
            {
              t: "in",
              n: "名称",
              v: a.name,
              set: (v) => {
                a.name = v;
                Bus.emit();
              },
            },
            { t: "in", n: "发件人", v: a.sendAs, set: (v) => (a.sendAs = v) },
            { t: "in", n: "别名", v: a.alias.join("、"), ph: "用逗号分开多个地址" },
            pick("分组", "grp_" + id, [
              ["none", "不分组"],
              ["me", "个人"],
              ["work", "工作"],
            ]),
          ],
        },
        {
          h: "邮件",
          rows: [
            pick("保留多久的邮件", "keep", byNumber(["最近 30 天", "最近 3 个月", "最近 1 年", "全部"])),
            sw("只收信，不发信", "ro_" + id),
            sw("保存服务器发件副本", "cp_" + id),
          ],
        },
        {
          h: "服务器",
          rows:
            a.id === "work"
              ? [{ t: "txt", n: "登录方式", val: "Microsoft 登录" }, btn("重新授权", () => fixAccount(a.id))]
              : [
                  { t: "in", n: "收信", v: `imap.${a.host} : 993` },
                  { t: "in", n: "发信", v: `smtp.${a.host} : 465` },
                  { t: "in", n: "用户名", v: a.email },
                  btn("更新密码", () => fixAccount(a.id)),
                ],
        },
        {
          h: "本地存储",
          rows: [
            { t: "txt", n: "占用空间", val: a.size },
            btn("清理附件缓存", say("已释放 126 MB", "hard-drive")),
            btn("清理同步范围外的正文", say("已清理旧邮件正文", "hard-drive")),
          ],
        },
        {
          h: "待核对的操作",
          f: "网络中断时没等到结果的操作会列在这里。",
          rows: [
            {
              t: "two",
              n: "归档 · 访谈录音整理好了",
              sub: `${fullTime(at(1, "19:02"))}，服务器还没有确认`,
              run: () =>
                ask({
                  title: "这个操作没等到结果",
                  text: "可以再提交一次，或者以服务器上的状态为准。",
                  buttons: [
                    { label: "重新提交", kind: "prom", run: say("已重新提交") },
                    { label: "以服务器为准", run: say("已按服务器状态更新", "refresh-cw") },
                  ],
                }),
            },
          ],
        },
        {
          rows: [
            btn(
              "移除这个邮箱",
              () =>
                ask({
                  title: `移除 ${a.name}？`,
                  text: "会清除这台手机上的邮件、草稿和缓存。服务器上的邮件不受影响。",
                  buttons: [
                    {
                      label: "移除",
                      kind: "warn",
                      run: () => {
                        Nav.pop({
                          then: () => {
                            Accounts.splice(Accounts.indexOf(a), 1);
                            setThreads(Threads.filter((t) => t.acct !== a.id));
                            setTodos(Todos.filter((t) => !t.src || thread(t.src)));
                            Scope.acct = "all";
                            Bus.emit();
                            Nav.top.refresh?.();
                            Toast.show(`已移除 ${a.name}`, { icon: "trash-2" });
                            if (!Accounts.length) startOver();
                          },
                        });
                      },
                    },
                    { label: "保留" },
                  ],
                }),
              "red",
            ),
          ],
        },
      ],
    };
  },
};
