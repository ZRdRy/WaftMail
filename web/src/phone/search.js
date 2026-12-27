// Search over mail, people, attachments and places in the app.

import { addMailbox } from "./accounts.js";
import { dayGap } from "./clock.js";
import { Compose } from "./compose.js";
import { Accounts, Boxes, Contacts, Labels } from "./data.zh.js";
import { shortTime } from "./dates.zh.js";
import { $, $$, avatar, esc, icon } from "./dom.js";
import { openFlow } from "./flow.js";
import { mouseScroll } from "./gestures.js";
import { Kbd } from "./keyboard.js";
import { listPage } from "./list.js";
import { attOf, Bus, fileIcon, hasAtt, label, Scope, Threads } from "./mailbox.js";
import { strip } from "./message.js";
import { Nav, Page } from "./pages.js";
import { openThread } from "./reader.js";
import { openSettings } from "./settings.js";
import { todoPage } from "./todos.js";

/** Places a search can lead to besides mail. */
const Commands = () => [
  { n: "逐封处理", i: "layers", k: "逐封 清空 flow", run: () => openFlow() },
  { n: "写新邮件", i: "square-pen", k: "写 compose", run: () => Compose.open() },
  { n: "待办事项", i: "list-todo", k: "待办 todo", run: () => Nav.push(todoPage()) },
  ...["star", "snoozed", "drafts", "sent", "archive", "junk", "trash"].map((b) => ({
    n: Boxes[b].name,
    i: Boxes[b].icon,
    k: b,
    run: () => Nav.push(listPage(b)),
  })),
  ...Labels.map((l) => ({ n: l.name, i: "folder", k: "文件夹 标签", run: () => Nav.push(listPage("l:" + l.id)) })),
  ...Accounts.map((a) => ({
    n: `切换到「${a.name}」`,
    i: "at-sign",
    k: a.email + a.label,
    run: () => {
      Scope.acct = a.id;
      Bus.emit();
      Nav.pop();
    },
  })),
  ...[
    ["general", "通用"],
    ["notify", "通知"],
    ["swipe", "滑动操作"],
    ["read", "阅读"],
    ["write", "撰写与签名"],
    ["trans", "翻译"],
    ["ai", "AI 与安全"],
    ["contacts", "联系人"],
    ["backup", "备份与同步"],
    ["lock", "应用锁"],
    ["about", "关于"],
  ].map(([k, n]) => ({ n: `设置 › ${n}`, i: "settings", k: "设置 " + k, run: () => openSettings(k) })),
  { n: "添加邮箱", i: "plus", k: "账号 登录", run: () => addMailbox() },
];

let Recent = ["发票", "陈禾 评审", "灯塔"];

export function openSearch(q0 = "") {
  let scope = Scope.acct;
  const flt = new Set();
  const page = new Page({
    name: "search",
    big: false,
    cls: "search-page",
    bar: `<div class="seg sr-seg">${[["all", "全部邮箱"], ...Accounts.map((a) => [a.id, a.name])].map(([k, n]) => `<button data-s="${k}" class="${k === scope ? "on" : ""}">${n}</button>`).join("")}</div>`,
    body: `<div class="sr"></div>`,
    foot: `<label class="searchpill glass sr-in">${icon("search")}<span class="sr-tk"></span><input type="search" placeholder="搜索邮件、联系人、附件" aria-label="搜索邮件、联系人、附件" autocapitalize="off" autocomplete="off" spellcheck="false" enterkeyhint="search"><button data-clr hidden aria-label="清空">${icon("circle-x", "fillx")}</button></label><button class="gbtn glass" data-act="back" aria-label="关闭搜索">${icon("x")}</button>`,
    init(n, p) {
      const inp = $("input", n);
      const hint = inp.placeholder;
      const out = $(".sr", n);
      const F = [
        ["unread", "未读", "mail"],
        ["att", "有附件", "paperclip"],
        ["star", "星标", "star"],
        ["week", "近 7 天", "calendar-days"],
      ];
      const hl = (s, ws) => {
        let h = esc(s);
        ws.forEach((w) => {
          h = h.replace(new RegExp(esc(w).replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi"), (m) => `<mark>${m}</mark>`);
        });
        return h;
      };
      const draw = () => {
        const q = inp.value.trim();
        const ws = q.split(/\s+/).filter(Boolean);
        const low = ws.map((w) => w.toLowerCase());
        $("[data-clr]", n).hidden = !q && !flt.size;
        inp.placeholder = flt.size ? "" : hint;
        $(".sr-tk", n).innerHTML = [...flt].map((f) => `<b>${F.find((x) => x[0] === f)[1]}</b>`).join("");
        if (!q && !flt.size) {
          out.innerHTML = `<div class="sr-sec"><h3>快速筛选</h3><div class="sr-f noback" data-scroll="x">${F.map(([k, l, i]) => `<button data-f="${k}">${icon(i)}${l}</button>`).join("")}</div></div><div class="sr-sec"><h3>常联系的人</h3><div class="sr-p noback" data-scroll="x">${[
            ...Contacts,
          ]
            .sort((a, b) => b.n - a.n)
            .slice(0, 7)
            .map(
              (c) =>
                `<button data-q="${esc(c.name)}">${avatar(c.name, c.email, "l")}<span class="ell">${c.name.split(" ")[0]}</span></button>`,
            )
            .join(
              "",
            )}</div></div>${Recent.length ? `<div class="sr-sec"><h3>最近搜索<button class="link" data-forget>清除</button></h3>${Recent.map((r) => `<button class="cell" data-q="${r}"><span class="gi" style="color:var(--ink-3)">${icon("history")}</span><span class="tx">${r}</span></button>`).join("")}</div>` : ""}`;
          $$("[data-scroll=x]", out).forEach(mouseScroll);
          return;
        }
        const hay = (t) =>
          [
            t.from,
            t.email,
            t.subject,
            t.preview,
            ...t.labels.map((l) => label(l).name),
            ...t.msgs.map((m) => strip(m.body) + (m.atts || []).map((a) => a.n).join(" ") + (m.from || "")),
          ]
            .join(" ")
            .toLowerCase();
        const res = Threads.filter(
          (t) =>
            t.box !== "drafts" &&
            (scope === "all" || t.acct === scope) &&
            low.every((w) => hay(t).includes(w)) &&
            (!flt.has("unread") || t.unread) &&
            (!flt.has("att") || hasAtt(t)) &&
            (!flt.has("star") || t.star) &&
            (!flt.has("week") || dayGap(t.at) < 7),
        ).sort((a, b) => b.at - a.at);
        p.found = res.map((t) => t.id);
        const ppl = low.length
          ? Contacts.filter((c) => low.some((w) => (c.name + c.email).toLowerCase().includes(w))).slice(0, 2)
          : [];
        const cmds = low.length
          ? Commands()
              .filter((c) => low.every((w) => (c.n + c.k).toLowerCase().includes(w)))
              .slice(0, 3)
          : [];
        const files = low.length
          ? res
              .flatMap((t) =>
                attOf(t)
                  .filter((a) => low.some((w) => a.n.toLowerCase().includes(w)))
                  .map((a) => [a, t]),
              )
              .slice(0, 3)
          : [];
        out.innerHTML = `${cmds.length ? `<div class="sr-sec"><h3>去这里</h3>${cmds.map((c, i) => `<button class="cell" data-cmd="${esc(c.n)}"><span class="gi">${icon(c.i)}</span><span class="tx">${hl(c.n, ws)}</span><span class="go">${icon("arrow-up-right")}</span></button>`).join("")}</div>` : ""}${ppl.length ? `<div class="sr-sec"><h3>联系人</h3>${ppl.map((c) => `<button class="cell" data-q="${esc(c.email)}">${avatar(c.name, c.email, "s")}<span class="tx">${hl(c.name, ws)}<small>${hl(c.email, ws)}</small></span></button>`).join("")}</div>` : ""}${files.length ? `<div class="sr-sec"><h3>附件</h3>${files.map(([a, t]) => `<button class="cell" data-o="${t.id}"><span class="at-i k-${a.k}">${icon(fileIcon(a.k))}</span><span class="tx ell">${hl(a.n, ws)}<small>${t.from} · ${shortTime(t.at)}</small></span></button>`).join("")}</div>` : ""}
          ${
            res.length || !(cmds.length || ppl.length)
              ? `<div class="sr-sec"><h3>邮件${res.length ? ` · ${res.length} 封` : ""}</h3>${
                  res
                    .map((t) => {
                      const b = strip(t.msgs[t.msgs.length - 1].body);
                      const i = low[0] ? b.toLowerCase().indexOf(low[0]) : -1;
                      const word = b.lastIndexOf(" ", i - 6) + 1;
                      const s = i > 14 ? "…" + b.slice(i - word < 24 ? word : i - 10, i + 60) : t.preview;
                      return `<button class="sr-m" data-o="${t.id}">${avatar(t.from, t.email)}<span><span class="l1"><b class="from ell">${hl(t.from, ws)}</b><i class="time">${shortTime(t.at)}</i></span><span class="l2 ell">${hl(t.subject, ws)}</span><span class="l3">${hl(s, ws)}</span>${t.box !== "inbox" ? `<em>${Boxes[t.box].name}</em>` : ""}</span></button>`;
                    })
                    .join("") ||
                  `<div class="blank small"><b>没有找到相关邮件</b><p>换个词，或者看看是不是选对了邮箱</p></div>`
                }</div>`
              : ""
          }`;
      };
      inp.addEventListener("input", draw);
      inp.addEventListener("keydown", (e) => {
        if (e.key === "Enter") Kbd.hide();
        if (e.key === "Backspace" && !inp.value && flt.size) {
          flt.delete([...flt].pop());
          draw();
        }
      });
      n.addEventListener("click", (e) => {
        const g = (a) => e.target.closest(`[data-${a}]`)?.dataset[a];
        const s = g("s");
        const f = g("f");
        const q = g("q");
        const o = g("o");
        const c = g("cmd");
        if (s) {
          scope = s;
          $$("[data-s]", n).forEach((b) => b.classList.toggle("on", b.dataset.s === s));
          draw();
        }
        if (f) {
          flt.add(f);
          draw();
        }
        if (q) {
          inp.value = q;
          draw();
        }
        if (o) {
          Kbd.hide();
          openThread(o);
        }
        if (c) {
          Kbd.hide();
          Commands()
            .find((x) => x.n === c)
            .run();
        }
        if (e.target.closest("[data-forget]")) {
          Recent = [];
          draw();
        }
        if (e.target.closest("[data-clr]")) {
          inp.value = "";
          flt.clear();
          draw();
          inp.focus();
        }
      });
      p.sc.addEventListener("scroll", () => p.sc.scrollTop > 12 && Kbd.h > 40 && Kbd.hide(), { passive: true });
      inp.value = q0;
      draw();
      p.focus = () => inp.focus({ preventScroll: true });
    },
  });
  page.fade = true;
  Nav.push(page, { animated: false });
  page.focus();
  return page;
}
