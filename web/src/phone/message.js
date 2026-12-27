// How a mail is laid out in the reader.

import { dayGap, hm } from "./clock.js";
import { Me, Photos } from "./data.zh.js";
import { fullTime, futureTime, shortTime } from "./dates.zh.js";
import { avatar, esc, icon } from "./dom.js";
import { acct, contact, fileIcon, label, Prefs, Todos } from "./mailbox.js";
import { scene } from "./scenes.js";
import { engineName } from "./settings-pages.js";

/** Mail to and from the owner says "me"; the name is only for the picture. */
export const nameOf = (who) => (who === Me.self ? Me.name : who);

export const mailOf = (who, t) =>
  who === Me.self || who === Me.name ? acct(t.acct).email : contact(who)?.email || t.email;

/** The words of a message, without its markup. */
export const strip = (html) => {
  const d = document.createElement("div");
  d.innerHTML = html.replace(/<\/(p|div|h\d|li|tr|small)>|<br>/g, "$& ");
  return d.textContent.trim().replace(/\s+/g, " ");
};

const attTile = (a, i) =>
  `<button class="att" data-act="att" data-i="${i}"><span class="at-i k-${a.k}">${icon(fileIcon(a.k))}</span><span class="at-t"><b class="ell">${esc(a.n)}</b><small>${a.s}</small></span></button>`;

export const trBar = (t, m) =>
  m.busy
    ? `<span>${icon("languages")}正在翻译…</span>`
    : m.on
      ? `<span>${icon("languages")}译自${t.lang} · ${engineName()}</span><button data-act="translate">显示原文</button>`
      : `<span>${icon("languages")}这封邮件是${t.lang}</span><button data-act="translate">翻译</button>`;

export function msgHTML(t, m, i, open) {
  const who = m.from || t.from;
  const mail = mailOf(who, t);
  const me = who === Me.self;
  if (!open)
    return `<article class="msg shut" data-m="${i}" data-act="msg-open" role="button" tabindex="0">${avatar(nameOf(who), mail, "s")}<div class="ms-t"><div class="ms-1"><b>${esc(who)}</b><time>${shortTime(m.at)}</time></div><p class="ell">${esc(strip(m.body))}</p></div></article>`;
  const last = i === t.msgs.length - 1;
  const blockedImg = m.imgs && Prefs.blockImg && !m.shown;
  const strips = [];
  if (blockedImg)
    strips.push(
      `<span>${icon("image-off")}已屏蔽 ${m.imgs} 张远程图片</span><button data-act="show-img" data-m="${i}">显示</button>`,
    );
  else if (m.track && Prefs.blockTrack) strips.push(`<span>${icon("shield-check")}已拦截 ${m.track} 个追踪像素</span>`);
  if (t.unsub && last) strips.push(`<button data-act="unsub">退订</button>`);
  const tr = t.lang && m.tr ? `<div class="tr-bar" data-m="${i}">${trBar(t, m)}</div>` : "";
  return `<article class="msg" data-m="${i}">
    <header>${avatar(nameOf(who), mail)}<div class="mh"><div class="mh-1"><b class="ell">${esc(who)}</b>${me ? "" : `<button class="ver ${m.ok ? "ok" : "bad"}" data-act="security" aria-label="${m.ok ? "发件域已验证" : "发件域验证失败"}">${icon(m.ok ? "badge-check" : "shield-alert")}</button>`}</div><button class="to" data-act="rcpt">发给${m.to.map((x) => (x === Me.name ? Me.to : x)).join("、")}${m.cc ? ` 等 ${m.to.length + m.cc.length} 人` : ""}${icon("chevron-down")}</button></div><time class="num">${dayGap(m.at) ? `${shortTime(m.at)} ${dayGap(m.at) < 7 ? hm(m.at) : ""}` : hm(m.at)}</time>${last ? `<button class="mstar ${t.star ? "on" : ""}" data-act="star" aria-label="星标">${icon("star", t.star ? "fill" : "")}</button>` : ""}</header>
    <dl class="rcpt" hidden>${[["发件人", who, mail], ...m.to.map((x, k) => [k ? "" : "收件人", x === Me.name ? Me.self : x, mailOf(x, t)]), ...(m.cc || []).map((x, k) => [k ? "" : "抄送", x, mailOf(x, t)])].map(([a, b, c]) => `<div><dt>${a}</dt><dd><button data-act="copy-addr" data-v="${esc(c)}"><b>${esc(b)}</b> ${esc(c)}${icon("copy")}</button></dd></div>`).join("")}<div><dt>时间</dt><dd>${fullTime(m.at)}</dd></div></dl>
    ${strips.length ? `<div class="strip">${strips.join("")}</div>` : ""}${tr}
    <div class="mbody ${m.html ? "mail-html" : "plain"} ${blockedImg ? "noimg" : ""} ${m.html && Prefs.dim && !t.noDim ? "dimmed" : ""}">${m.on && m.tr ? m.tr : m.body}</div>
    ${
      m.photos
        ? `<div class="photos">${Photos.slice(0, m.photos)
            .map((p, k) => `<button data-act="photo" data-i="${k}" aria-label="${p[0]}">${scene(k)}</button>`)
            .join("")}</div>`
        : ""
    }
    ${m.atts || m.photos ? `<div class="atts"><div class="at-h"><span>${m.photos ? `${m.photos} 张照片 · ${m.size}` : `${m.atts.length} 个附件`}</span><button class="link" data-act="save-all">${m.photos || m.atts.length > 1 ? "全部保存" : "保存"}</button></div>${(m.atts || []).map(attTile).join("")}</div>` : ""}
    ${m.quote ? `<div class="quote"><button data-act="quote" aria-label="显示引用的内容">···</button><blockquote hidden><small>${m.quote.who} · ${m.quote.when}</small>${m.quote.body}</blockquote></div>` : ""}
  </article>`;
}

/** To-dos taken from this mail: a tag beside its mailbox that opens in place. */
const todoTag = (t) => {
  const list = Todos.filter((x) => x.src === t.id);
  if (!list.length) return "";
  const left = list.filter((x) => !x.done).length;
  return `<button class="td-tag ${left ? "" : "all"}" data-act="td-open" aria-haspopup="menu">${icon(left ? "list-todo" : "check")}<b>${left ? `${left} 项待办` : "待办已完成"}</b>${icon("chevron-down", "cv")}</button>`;
};

/** Everything between the bars of the reader. */
export function readerHTML(t, p) {
  const n = t.msgs.length;
  const risky = t.risk === "high" || t.risk === "mid";
  const tags = t.labels
    .map((l) => `<span class="chip lab" style="--c:${label(l).color}">${label(l).name}</span>`)
    .join("");
  let body = "";
  t.msgs.forEach((m, i) => {
    body += msgHTML(t, m, i, p.open.has(i));
  });
  return `<div class="rd"><h1 class="subj">${esc(t.msgs.some((m) => m.on) && t.subjectT ? t.subjectT : t.subject || "（无主题）")}</h1><div class="rd-tags">${tags}<span>${acct(t.acct).name}${n > 1 ? ` · ${n} 封` : ""}</span>${todoTag(t)}${t.wake ? `<span class="chip lab" style="--c:#d97706">${icon("clock")}${futureTime(t.wake)}</span>` : ""}</div>
    ${risky ? `<div class="risk-card ${t.risk}"><div class="rk-1">${icon("shield-alert")}<div><b>${t.risk === "high" ? "高危钓鱼风险" : "需谨慎核实"}</b><p>${t.risk === "high" ? "里面有危险的链接或内容。不要点链接，也不要填密码。" : "发件人的身份没有得到验证。"}</p></div></div><div class="rk-2"><button data-act="security">查看详情</button>${t.box === "junk" ? "" : `<button class="hot" data-act="to-junk">移入垃圾邮件</button>`}</div></div>` : ""}
    <div class="thread">${body}</div></div>`;
}
