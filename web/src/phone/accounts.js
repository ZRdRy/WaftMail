// Adding a mailbox, and signing in again when a password has changed.

import { Accounts } from "./data.zh.js";
import { $, $$, el, icon, W } from "./dom.js";
import { Haptic, mouseScroll } from "./gestures.js";
import { Kbd } from "./keyboard.js";
import { bringBack, goHome } from "./launch.js";
import { logo, LOGOS } from "./logos.js";
import { acct, Bus, Prefs, Seed } from "./mailbox.js";
import { Menu } from "./menu.js";
import { Spring, wait } from "./motion.js";
import { Toast } from "./notices.js";
import { Nav } from "./pages.js";
import { waftArt } from "./rows.js";
import { openSettings } from "./settings.js";
import { Sheet, sheetHead } from "./sheets.js";

const Provs = [
  ["gmail", "Gmail", "gmail.com"],
  ["outlook", "Outlook", "outlook.com"],
  ["icloud", "iCloud", "icloud.com"],
  ["qq", "QQ 邮箱", "qq.com"],
  ["netease163", "163 邮箱", "163.com"],
  ["netease126", "126 邮箱", "126.com"],
  ["exmail", "腾讯企业邮", ""],
  ["aliyun", "阿里邮箱", ""],
  ["feishu", "飞书邮箱", ""],
  ["yahoo", "Yahoo", "yahoo.com"],
  ["zoho", "Zoho", "zoho.com"],
  ["fastmail", "Fastmail", "fastmail.com"],
];

const Guides = {
  gmail: ["打开 Google 账号的“两步验证”", "创建“应用专用密码”，名称填 Waft", "把 16 位密码粘贴到这里"],
  qq: ["在 QQ 邮箱网页版打开“账号与安全”", "开启 IMAP/SMTP 服务，按提示发短信", "把 16 位授权码粘贴到这里"],
  icloud: ["打开 Apple 账户的“登录与安全性”", "生成一个“App 专用密码”", "把密码粘贴到这里"],
};

/** What each provider calls the password that mail apps need. */
const pwName = (k, short) => {
  if (["gmail", "icloud", "yahoo", "fastmail"].includes(k)) return short ? "专用密码" : "应用专用密码";
  return ["qq", "netease163", "netease126"].includes(k) ? "授权码" : "密码";
};

const flip = (b) => b.setAttribute("aria-checked", b.classList.toggle("on"));

/** The new mailbox joins the others. No mail comes in: nothing is behind the demo. */
function join(kind, email) {
  const name = (Provs.find((p) => p[0] === kind) || [0, "其他邮箱"])[1];
  if (Accounts.some((a) => a.email === email)) return;
  const id = "n" + Math.random().toString(36).slice(2, 8);
  const [first] = Seed.accts;
  Accounts.push({
    ...structuredClone(first),
    id,
    name,
    kind: LOGOS[kind] ? kind : "imap",
    label: name,
    email,
    synced: "刚刚",
    size: "0 MB",
    alias: [],
    host: email.split("@")[1],
  });
  Object.assign(Prefs, { ["nt_" + id]: "all", ["grp_" + id]: "me", ["ro_" + id]: false, ["cp_" + id]: true });
  Bus.emit();
  Nav.top?.refresh?.();
}

export function addMailbox({ first } = {}) {
  let sheet;
  let done = false;
  let cur = "gmail";
  let mail = "";
  const handle = Seed.accts[0].email.split("@")[0];
  const own = Seed.accts[1].email;
  const swap = (html, dir = 1) => {
    const w = $(".wz", sheet.el);
    const o = w.firstElementChild;
    const n = el(`<div class="wz-p s-scroll">${html}</div>`);
    w.append(n);
    mouseScroll(n);
    n._pull = true;
    sheet.dragFromTop(n);
    if (!o) return n;
    o.style.pointerEvents = "none";
    new Spring((x) => {
      n.style.transform = x ? `translate3d(${x * dir}px,0,0)` : "";
      o.style.transform = `translate3d(${-dir * 0.28 * (W() - x)}px,0,0)`;
      o.style.opacity = x / W();
    }, W())
      .set(W())
      .to(0, { response: 0.4, done: () => o.remove() });
    return n;
  };
  const top = (t, back) =>
    `<header class="s-head">${back ? `<button class="gbtn glass" data-w="back" aria-label="返回">${icon("chevron-left")}</button>` : `<button class="gbtn glass" data-act="sheet-close" aria-label="关闭">${icon("x")}</button>`}<b>${t}</b><i></i></header>`;
  const pick = (d) =>
    swap(
      `${top("添加邮箱")}<p class="s-lead">选一个邮箱服务。密码和令牌只存在这台手机的钥匙串里。</p><div class="prov">${Provs.map(([k, n]) => `<button data-w="${k}"><span ${logo(k)}></span>${n}</button>`).join("")}</div><div class="grp"><div class="cell-list"><button class="cell" data-w="imap"><span class="gi">${icon("at-sign")}</span><span class="tx">其他邮箱<small>自动查找服务器，支持 IMAP 和 POP3</small></span><span class="go">${icon("chevron-right")}</span></button><button class="cell" data-w="restore"><span class="gi">${icon("cloud-download")}</span><span class="tx">从备份恢复<small>用 WebDAV 里的备份一次登录所有邮箱</small></span><span class="go">${icon("chevron-right")}</span></button></div></div>`,
      d,
    );
  const form = (k) => {
    const [, name, dom] = Provs.find((p) => p[0] === k) || [k, "其他邮箱", ""];
    const g = Guides[k];
    if (k === "outlook") {
      const n = swap(
        `${top(name, 1)}<div class="oauth"><span class="pl" ${logo("outlook")}></span><h2>用 Microsoft 账号登录</h2><p>会打开 Microsoft 的登录页面。Waft 看不到你的密码。</p><button class="btn prom" data-w="oauth">继续</button></div>`,
      );
      return n;
    }
    return swap(`${top(name, 1)}<div class="oauth" style="padding-bottom:18px">${LOGOS[k] ? `<span class="pl" ${logo(k)}></span>` : ""}</div><div class="grp"><div class="cell-list"><div class="cell"><label>邮箱</label><input data-mail aria-label="邮箱" value="${dom ? handle : own}" autocapitalize="off" autocomplete="off" spellcheck="false">${dom ? `<button class="suf" data-w="suf">@${dom}${["qq.com", "outlook.com", "yahoo.com"].includes(dom) ? icon("chevrons-up-down") : ""}</button>` : ""}</div><div class="cell"><label>${pwName(k, 1)}</label><input type="password" data-pw aria-label="${pwName(k)}" autocomplete="new-password" placeholder="${pwName(k)}"></div></div>${g ? "" : `<p class="foot">填好地址后，Waft 会自动查找并实际连接收发服务器。</p>`}</div>
      ${g ? `<div class="grp"><h3>怎么拿到${pwName(k)}</h3><ol class="guide">${g.map((x) => `<li>${x}</li>`).join("")}</ol><button class="btn soft" style="margin-top:12px" data-w="web">${icon("arrow-up-right")}打开设置页</button></div>` : `<div class="grp"><div class="cell-list srv" hidden><div class="cell"><label>收信协议</label><div class="seg" style="flex:1"><button class="on">IMAP</button><button>POP3</button></div></div><div class="cell"><label>收信</label><input aria-label="收信" value="imap.studio.example : 993"></div><div class="cell"><label>发信</label><input aria-label="发信" value="smtp.studio.example : 465"></div><div class="cell"><label>用户名</label><input aria-label="用户名" value="${own}"></div><div class="cell"><span class="tx">只收信，不发信</span><button class="sw" role="switch" aria-checked="false" aria-label="只收信，不发信" data-w="ro"></button></div></div><button class="link more-srv" data-w="srv">手动填写服务器</button></div>`}<div class="s-foot"><button class="btn prom" data-w="go">连接</button></div>`);
  };
  const run = async (k) => {
    const name = (Provs.find((p) => p[0] === k) || [0, "邮箱"])[1];
    const typed = $("[data-mail]", sheet.el)?.value.trim() || handle;
    const host =
      $("[data-w=suf]", sheet.el)?.textContent ||
      (Provs.find((p) => p[0] === k)?.[2] ? "@" + Provs.find((p) => p[0] === k)[2] : "");
    mail = typed.includes("@") ? typed : typed + host;
    const n = swap(
      `${top("正在连接", 1)}<div class="conn">${waftArt("float")}<ul>${["找到收发服务器", "登录", "读取文件夹", "开始收信"].map((x) => `<li><i>${icon("check")}</i>${x}</li>`).join("")}</ul></div>`,
    );
    for (const li of $$("li", n)) {
      li.classList.add("on");
      await wait(620);
      if (sheet.closing) return;
      li.classList.add("ok");
      Haptic.tick();
    }
    await wait(260);
    if (sheet.closing) return;
    done = true;
    if (!first) join(k, mail);
    swap(
      `<header class="s-head"><i></i><b></b><i></i></header><div class="okd"><span class="big-ok">${icon("check")}</span><h2>${name}${/\w$/.test(name) ? " " : ""}已连接</h2><p>先收最近的邮件，更早的在后台慢慢下载。</p></div><div class="grp"><h3>保留多久的邮件</h3><div class="seg" data-seg><button>30 天</button><button class="on">3 个月</button><button>1 年</button><button>全部</button></div><p class="foot">已下载的邮件会保留，随时能改。</p></div><div class="grp"><div class="cell-list"><div class="cell"><span class="tx">新邮件通知<small>包括一键复制验证码</small></span><button class="sw on" role="switch" aria-checked="true" aria-label="新邮件通知" data-w="ro"></button></div></div></div><div class="s-foot"><button class="btn prom" data-w="fin">进入收件箱</button><button class="btn text" data-w="again">再添加一个</button></div>`,
    );
  };
  sheet = new Sheet({
    name: "add",
    tall: true,
    cls: "wzs",
    html: `<div class="wz"></div>`,
    init(n, s) {
      sheet = s;
      pick(1);
      n.addEventListener(
        "keydown",
        (e) => e.key === "Enter" && e.target.matches("input") && $('.wz-p:last-child [data-w="go"]', n)?.click(),
      );
      n.addEventListener("click", (e) => {
        const sg = e.target.closest(".seg button");
        if (sg) $$("button", sg.parentNode).forEach((b) => b.classList.toggle("on", b === sg));
        const b = e.target.closest("[data-w]");
        if (!b) return;
        const w = b.dataset.w;
        if (w === "back") return pick(-1);
        if (w === "again") return pick(1);
        if (w === "ro") return flip(b);
        if (w === "web") return Toast.show("在 App 里，这里会打开邮箱的设置页", { icon: "arrow-up-right" });
        if (w === "srv") {
          $(".srv", n).hidden = false;
          b.remove();
          return;
        }
        if (w === "suf")
          return Menu.open(
            b,
            {
              "@qq.com": ["qq.com", "foxmail.com", "vip.qq.com"],
              "@outlook.com": ["outlook.com", "hotmail.com"],
              "@yahoo.com": ["yahoo.com", "yahoo.co.jp"],
            }[b.textContent]?.map((x) => ({
              label: "@" + x,
              run: () => (b.innerHTML = `@${x}${icon("chevrons-up-down")}`),
            })) || [{ head: "固定后缀" }],
            { w: 200 },
          );
        if (w === "restore") {
          sheet.close();
          return setTimeout(() => (first ? bringBack() : openSettings("backup")), 200);
        }
        if (w === "go" || w === "oauth") {
          Kbd.hide();
          return run(cur);
        }
        if (w === "fin") return sheet.close();
        cur = w;
        form(w);
      });
    },
    onClose() {
      if (first && done) goHome();
    },
  });
  return sheet;
}

export function fixAccount(id) {
  const a = acct(id);
  new Sheet({
    name: "fix",
    html: `${sheetHead("更新密码")}<div class="oauth" style="padding-bottom:14px"><span class="pl" ${logo(a.kind)}></span><p>${a.email}</p></div><div class="grp"><div class="cell-list"><div class="cell"><label>${pwName(a.kind, 1)}</label><input type="password" autocomplete="new-password" aria-label="${pwName(a.kind)}" placeholder="粘贴新的${pwName(a.kind)}"></div></div><p class="foot">${pwName(a.kind)}在邮箱网页版的设置里生成。</p></div><div class="s-foot"><button class="btn prom" data-ok>验证并保存</button></div>`,
    init(n, s) {
      $("[data-ok]", n).onclick = async () => {
        $("[data-ok]", n).textContent = "正在验证…";
        Kbd.hide();
        await wait(900);
        a.bad = "";
        a.synced = "刚刚";
        s.close();
        Bus.emit();
        Nav.top.refresh?.();
        Toast.show(`${a.name}已恢复收信`, { icon: "mail-open" });
      };
    },
  });
}
