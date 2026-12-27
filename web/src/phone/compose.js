// Writing a mail: a sheet that can be put down at the bottom of the screen and picked up again.

import { copied } from "./acts.js";
import { aiPick } from "./ai-reply.js";
import { Abroad, Drafts, Rewrites, Rewritten, Templates } from "./ai.zh.js";
import { NOW } from "./clock.js";
import { Accounts, Contacts, Me, Photos } from "./data.zh.js";
import { fullTime, longDate, monthDay } from "./dates.zh.js";
import { Dock } from "./dock.js";
import { $, $$, avatar, el, esc, H, icon, isPhone, mix, tell, W } from "./dom.js";
import { Haptic, mouseScroll, rectOf, Stage } from "./gestures.js";
import { ICONS } from "./icons.js";
import { FIELD, Kbd } from "./keyboard.js";
import { logo } from "./logos.js";
import { acct, attOf, Bus, fileIcon, Prefs, Scope, setThreads, thread, Threads } from "./mailbox.js";
import { ask, Menu } from "./menu.js";
import { mailOf, nameOf, strip } from "./message.js";
import { Spring } from "./motion.js";
import { Toast } from "./notices.js";
import { waftArt } from "./rows.js";
import { scene } from "./scenes.js";
import { Sheet, sheetHead } from "./sheets.js";
import { stream } from "./words.js";

const toHTML = (s) =>
  s
    .split("\n")
    .map((x) => `<div>${esc(x) || "<br>"}</div>`)
    .join("");

const person = (name, t) => ({ name: nameOf(name), email: mailOf(name, t) });

/** Said once, when someone asks for something the demo can't really write. */
let told = false;
function readyMade() {
  if (told) return;
  told = true;
  Toast.show("演示里没有连接 AI，这段是预先写好的", { icon: "info" });
}

/** How many letters apart two addresses are. */
const near = (a, b) => {
  const m = Array.from({ length: a.length + 1 }, (_, i) => [i]);
  for (let j = 1; j <= b.length; j++) m[0][j] = j;
  for (let i = 1; i <= a.length; i++)
    for (let j = 1; j <= b.length; j++)
      m[i][j] = Math.min(m[i - 1][j] + 1, m[i][j - 1] + 1, m[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
  return m[a.length][b.length];
};

function contactPicker(sel, done) {
  new Sheet({
    name: "contacts",
    medium: 600,
    html: `${sheetHead("选择联系人", { right: `<button class="gbtn prom" data-ok aria-label="完成">${icon("check")}</button>` })}<div class="s-scroll"><div class="grp"><div class="cell-list">${[
      ...Contacts,
    ]
      .sort((a, b) => b.n - a.n)
      .map(
        (c) =>
          `<button class="cell" data-e="${c.email}">${avatar(c.name, c.email, "s")}<span class="tx">${c.name}<small>${c.email}</small></span><span class="ckk ${sel.some((x) => x.email === c.email) ? "on" : ""}">${icon("check")}</span></button>`,
      )
      .join("")}</div></div></div>`,
    init(n, s) {
      n.addEventListener("click", (e) => {
        const b = e.target.closest("[data-e]");
        if (b) {
          const i = sel.findIndex((x) => x.email === b.dataset.e);
          i >= 0 ? sel.splice(i, 1) : sel.push({ ...Contacts.find((c) => c.email === b.dataset.e) });
          $(".ckk", b).classList.toggle("on", i < 0);
          Haptic.tick();
        }
        if (e.target.closest("[data-ok]")) s.close();
      });
    },
    onClose: done,
  });
}

export const Compose = {
  cur: null,
  open(o = {}) {
    this.show({
      mode: "new",
      acct: o.acct || (Scope.acct === "all" ? Prefs.from : Scope.acct),
      to: [],
      cc: [],
      bcc: [],
      subject: "",
      html: "",
      atts: [],
      ...o,
    });
  },
  reply(t, mode = "one", o = {}) {
    const last = t.msgs[t.msgs.length - 1];
    const who = last.from === Me.self ? last.to[0] : last.from || t.from;
    const fwd = mode === "fwd";
    const others = [...new Set(t.msgs.flatMap((m) => [m.from || t.from, ...m.to, ...(m.cc || [])]))].filter(
      (x) => ![Me.self, Me.name, who].includes(x),
    );
    this.show({
      mode: fwd ? "fwd" : "reply",
      thread: t.id,
      acct: t.acct,
      orig: t.acct,
      to: fwd ? [] : [person(who, t)],
      cc: mode === "all" ? others.map((x) => person(x, t)) : [],
      bcc: [],
      subject: `${fwd ? "转发：" : "Re: "}${t.subject.replace(/^(Re|Fwd|转发)[:：]\s*/i, "")}`,
      html: o.text ? toHTML(o.text) : "",
      atts: fwd ? attOf(t).map((a) => ({ ...a })) : [],
      quote: { who: nameOf(last.from || t.from), when: fullTime(last.at), body: last.body, html: last.html },
      ai: o.ai,
      tone: o.tone,
    });
  },
  draft(t) {
    this.show({
      mode: "draft",
      draftId: t.id,
      acct: t.acct,
      to: t.draftTo.map((x) => person(x, t)),
      cc: [],
      bcc: [],
      subject: t.subject,
      html: t.msgs[0].body,
      atts: [],
      failed: t.failed,
    });
  },
  again(t) {
    const m = t.msgs[t.msgs.length - 1];
    this.show({
      mode: "new",
      acct: t.acct,
      to: m.to.map((x) => person(x, t)),
      cc: [],
      bcc: [],
      subject: t.subject,
      html: m.body,
      atts: [],
    });
  },
  show(d) {
    d.size ??= 0;
    this.cur?.sheet.close({ force: true });
    const title = { new: "新邮件", reply: "回复", fwd: "转发", draft: "草稿" }[d.mode];
    let mode = "dock";
    const chip = (p) =>
      `<span class="tk ${p.bad ? "bad" : ""}" data-e="${esc(p.email)}">${p.bad ? icon("circle-alert") : avatar(p.name || p.email, p.email, "xs")}<b>${esc(p.name || p.email)}</b></span>`;
    const field = (k, lab) =>
      `<div class="f" data-f="${k}"><label>${lab}</label><div class="tok"><span class="tks">${d[k].map(chip).join("")}</span><input autocapitalize="off" autocomplete="off" spellcheck="false" inputmode="email" aria-label="${lab}"></div>${k === "to" ? `<button class="f-add" data-c="book" aria-label="从通讯录选">${icon("user-round-plus")}</button>` : ""}</div>`;
    const a = acct(d.acct);
    const sheet = new Sheet({
      name: "compose",
      tall: true,
      cls: "cp",
      html: `<header class="cp-h"><button class="gbtn glass" data-c="close" aria-label="关闭">${icon("x")}</button><div class="cp-t"><b>${title}</b><small></small></div><button class="gbtn glass" data-c="more" aria-label="更多">${icon("ellipsis")}</button><button class="gbtn prom" data-c="send" aria-label="发送">${icon("arrow-up")}</button></header>
        <div class="s-scroll cp-b">${d.failed ? `<div class="note warn">${icon("circle-alert")}<span>昨天 22:41 没有发出去，草稿还在这里</span></div>` : ""}${field("to", "收件人")}<div class="cp-fav shut" data-scroll="x">${[
          ...Contacts,
        ]
          .sort((x, y) => y.n - x.n)
          .slice(0, 8)
          .map(
            (x) =>
              `<button data-fav="${x.email}">${avatar(x.name, x.email, "l")}<span class="ell">${x.name.split(" ")[0]}</span></button>`,
          )
          .join("")}</div>
          <button class="f f-more" data-c="fields"><label>抄送、密送</label><span class="ell">发件人 ${a.email}</span></button><div class="f-x" hidden>${field("cc", "抄送")}${field("bcc", "密送")}<div class="f"><label>发件人</label><button class="f-from" data-c="from"><span class="pi" ${logo(a.kind)}></span><span class="ell">${a.email}</span>${icon("chevrons-up-down")}</button></div></div>
          <div class="f"><input class="subj-in" placeholder="主题" aria-label="主题" value="${esc(d.subject)}"></div>
          <div class="ed" contenteditable="true" role="textbox" aria-multiline="true" aria-label="正文" data-ph="写点什么">${d.html}</div><div class="sign"></div><div class="cp-atts"></div>${d.quote ? `<div class="quote cq"><button data-c="quote" aria-label="引用">···</button><blockquote hidden></blockquote></div>` : ""}<div class="cp-pad"></div></div>
        <div class="cp-sug" hidden></div>
        <div class="cp-bar"><div class="cp-tools glass"><button data-c="fmt" aria-label="格式">${icon("a-large-small")}</button><button data-c="att" aria-label="附件">${icon("paperclip")}</button><button data-c="ai" aria-label="AI 写作">${icon("sparkles")}</button><button data-c="plus" aria-label="插入">${icon("plus")}</button><i></i><button class="swp" data-c="down" aria-label="收起键盘">${icon("chevron-down")}${icon("keyboard")}</button></div>
          <div class="cp-ver glass" hidden></div><div class="cp-ask glass" hidden><span>${icon("sparkles")}</span><input placeholder="告诉 AI 要写什么" aria-label="告诉 AI 要写什么"><button class="gbtn" data-c="ask-x" aria-label="取消">${icon("x")}</button><button class="gbtn prom" data-c="ai-go" aria-label="生成">${icon("arrow-up")}</button></div></div>`,
      init: (n, s) => {
        const ed = $(".ed", n);
        const c = (this.cur = { d, sheet: s, n, ed, vers: [], vi: 0 });
        const bars = { tools: $(".cp-tools", n), ver: $(".cp-ver", n), ask: $(".cp-ask", n) };
        const bar = (k) => {
          for (const [x, b] of Object.entries(bars)) b.hidden = x !== k;
        };
        const book = { to: d.to, cc: d.cc, bcc: d.bcc };
        const saved = $(".cp-t small", n);
        let st;
        const touch = () => {
          d.html = ed.innerHTML;
          d.subject = $(".subj-in", n).value;
          clearTimeout(st);
          saved.textContent = "";
          st = setTimeout(() => {
            if (has()) saved.textContent = "草稿已保存";
          }, 700);
          ready();
        };
        const text = () => ed.innerText.trim();
        const has = () => d.to.length || d.subject.trim() || text() || d.atts.length;
        const fav = $(".cp-fav", n);
        const ready = () => {
          const at = document.activeElement;
          fav.classList.toggle(
            "shut",
            d.to.length > 0 ||
              !!$('[data-f="to"] input', n).value.trim() ||
              at === ed ||
              at === $(".subj-in", n) ||
              !$(".f-x", n).hidden,
          );
          $('[data-c="send"]', n).classList.toggle("dim", !d.to.length);
          ed.classList.toggle("empty", !ed.textContent.trim() && !$("li,img,hr", ed));
        };
        const paintTok = (k) => {
          const f = $(`[data-f="${k}"]`, n);
          if (f) $(".tks", f).innerHTML = book[k].map(chip).join("");
        };
        const paintAtt = () => {
          $(".cp-atts", n).innerHTML = d.atts
            .map(
              (x, i) =>
                `<span class="att"><span class="at-i k-${x.k}">${icon(fileIcon(x.k))}</span><span class="at-t"><b class="ell">${esc(x.n)}</b><small>${x.s}</small></span><button data-c="att-x" data-i="${i}" aria-label="移除">${icon("x")}</button></span>`,
            )
            .join("");
        };
        const paintSign = () => {
          const sg = acct(d.acct).sign;
          $(".sign", n).innerText = d.noSign || !Prefs.sign ? "" : sg;
        };
        paintSign();
        paintAtt();
        ready();
        setTimeout(ready, 0);
        c.paint = () => {
          paintTok("to");
          paintTok("cc");
          paintAtt();
        };

        const sug = $(".cp-sug", n);
        let act = null;
        fav.addEventListener("click", (e) => {
          const b = e.target.closest("[data-fav]");
          if (!b) return;
          const m = Contacts.find((x) => x.email === b.dataset.fav);
          d.to.push({ name: m.name, email: m.email });
          paintTok("to");
          touch();
          Haptic.tick();
          (d.subject ? ed : $(".subj-in", n)).focus({ preventScroll: true });
        });
        const commit = (inp, v = inp.value) => {
          v = v.trim().replace(/[,，;；]$/, "");
          if (!v) return;
          const k = inp.closest("[data-f]").dataset.f;
          const m = Contacts.find((x) => x.name === v || x.email === v);
          book[k].push(
            m
              ? { name: m.name, email: m.email }
              : { name: "", email: v, bad: !/^[^\s@]+@[^\s@]+\.[^\s@.]{2,}$/.test(v) },
          );
          inp.value = "";
          sug.hidden = true;
          paintTok(k);
          touch();
        };
        const suggest = (inp) => {
          const q = inp.value.trim().toLowerCase();
          const k = inp.closest("[data-f]").dataset.f;
          const used = book[k].map((x) => x.email);
          act = inp;
          ready();
          if (!q) return (sug.hidden = true);
          let l = Contacts.filter(
            (x) => !used.includes(x.email) && (x.name.toLowerCase().includes(q) || x.email.includes(q)),
          );
          let html = l
            .slice(0, 5)
            .map(
              (x) =>
                `<button class="cell" data-pick="${x.email}">${avatar(x.name, x.email, "s")}<span class="tx">${esc(x.name)}<small>${x.email}</small></span></button>`,
            )
            .join("");
          if (q.includes("@") && !l.length) {
            const [u, dm = ""] = q.split("@");
            html = ["qichuan.example", "studio.example", "gmail.com", "outlook.com", "qq.com", "163.com"]
              .filter((x) => x.startsWith(dm))
              .slice(0, 4)
              .map(
                (x) =>
                  `<button class="cell" data-raw="${esc(u)}@${x}"><span class="gi">${icon("at-sign")}</span><span class="tx">${esc(u)}@${x}</span></button>`,
              )
              .join("");
          }
          sug.hidden = !html;
          if (!html) return;
          sug.innerHTML = html;
          const f = inp.closest(".f");
          sug.style.top =
            f.getBoundingClientRect().bottom / Stage.scale - n.getBoundingClientRect().top / Stage.scale + "px";
        };
        n.addEventListener("input", (e) => {
          if (e.target.closest(".tok")) {
            if (/[,，;；\s]$/.test(e.target.value)) return commit(e.target);
            suggest(e.target);
          } else if (!e.target.closest(".cp-ask")) touch();
          if (e.target === ed) follow();
        });
        n.addEventListener("focusin", (e) => {
          if (e.target.closest(".tok")) suggest(e.target);
          else sug.hidden = true;
          if (!bars.ask.hidden && !e.target.closest(".cp-ask")) bar("tools");
          n.classList.toggle("in-body", !!e.target.closest(".ed,.subj-in,.cp-ask"));
        });
        n.addEventListener("focusin", (e) => {
          if (e.target.matches('.ed,.subj-in,[data-f="to"] input')) ready();
          if (e.target === ed) follow();
        });
        n.addEventListener("focusout", (e) => {
          if (e.target.closest(".tok"))
            setTimeout(() => {
              if (document.activeElement !== e.target) {
                commit(e.target);
                sug.hidden = true;
              }
            }, 120);
        });
        n.addEventListener("keydown", (e) => {
          const t = e.target.closest(".tok");
          if (t) {
            const k = e.target.closest("[data-f]").dataset.f;
            if (e.key === "Enter") {
              e.preventDefault();
              const f = !sug.hidden && $("[data-pick],[data-raw]", sug);
              f && e.target.value ? pick(f) : commit(e.target);
            }
            if (e.key === "Backspace" && !e.target.value && book[k].length) {
              book[k].pop();
              paintTok(k);
              touch();
            }
          }
          if (e.target.closest(".cp-ask") && e.key === "Enter") acts["ai-go"]();
          if (
            tool &&
            !e.metaKey &&
            !e.ctrlKey &&
            (e.key.length === 1 || ["Enter", "Backspace", "Escape"].includes(e.key))
          )
            closeTool(true);
        });
        const pick = (b) => {
          const k = act.closest("[data-f]").dataset.f;
          const m = Contacts.find((x) => x.email === b.dataset.pick);
          book[k].push(m ? { name: m.name, email: m.email } : { name: "", email: b.dataset.raw });
          act.value = "";
          paintTok(k);
          sug.hidden = true;
          act.focus();
          touch();
        };
        sug.addEventListener("pointerdown", (e) => {
          const b = e.target.closest("[data-pick],[data-raw]");
          if (b) {
            e.preventDefault();
            pick(b);
          }
        });
        sug.addEventListener("mousedown", (e) => e.preventDefault());
        n.addEventListener("click", (e) => {
          const t = e.target.closest(".tk");
          if (t) {
            const k = t.closest("[data-f]").dataset.f;
            const p = book[k].find((x) => x.email === t.dataset.e);
            Menu.open(
              t,
              [
                { head: esc(p.email) },
                ...(p.bad
                  ? [
                      {
                        label: "地址少了后缀，点这里修改",
                        icon: "pencil",
                        run: () => {
                          book[k].splice(book[k].indexOf(p), 1);
                          paintTok(k);
                          const i = $("input", t.closest(".tok") || $(`[data-f="${k}"]`, n));
                          i.value = p.email;
                          i.focus();
                        },
                      },
                    ]
                  : [{ label: "拷贝地址", icon: "copy", run: copied }]),
                {
                  label: "移除",
                  icon: "x",
                  red: true,
                  run: () => {
                    book[k].splice(book[k].indexOf(p), 1);
                    paintTok(k);
                    touch();
                  },
                },
              ],
              { w: 250 },
            );
          }
        });

        let tool = "";
        let was = false;
        let range = null;
        const keep = () => {
          const g = getSelection();
          if (g.rangeCount && ed.contains(g.anchorNode)) range = g.getRangeAt(0).cloneRange();
        };
        const back = () =>
          Kbd.take(ed, () => {
            const g = getSelection();
            if (!range || !ed.contains(range.startContainer)) {
              range = document.createRange();
              range.selectNodeContents(ed);
              range.collapse(false);
            }
            g.removeAllRanges();
            g.addRange(range);
          });
        const mark = () => {
          n.classList.toggle("tooling", !!tool);
          for (const b of $$("[data-c]", bars.tools)) {
            const on = b.dataset.c === tool;
            b.classList.toggle("on", on);
            if (Panes[b.dataset.c]) b.setAttribute("aria-pressed", on);
            else b.setAttribute("aria-label", tool ? "回到键盘" : "收起键盘");
          }
        };
        const cell = (t, ic, name) =>
          `<button class="c" data-t="${t}">${ICONS[ic] ? icon(ic) : `<em>${ic}</em>`}<span>${name}</span></button>`;
        const wide = (t, ic, name, sub, on) =>
          `<button class="tp-w ${on ? "on" : ""}" data-t="${t}">${icon(ic)}<span>${name}<small>${sub}</small></span></button>`;
        const signed = () => !d.noSign && Prefs.sign;
        const today = monthDay(NOW);
        const attNote = () => {
          const mb = d.atts.reduce((m, x) => m + parseFloat(x.s) * (/KB/.test(x.s) ? 0.001 : 1), 0);
          return d.atts.length ? `已加 ${d.atts.length} 个，共 ${mb.toFixed(1)} MB，最多 20 MB` : "附件合计最多 20 MB";
        };
        const Panes = {
          fmt: () =>
            [
              ["h1", "大标题"],
              ["h2", "标题"],
              ["h3", "小标题"],
              ["div", "正文"],
            ]
              .map(([k, x]) => `<button class="st ${k}" data-t="b:${k}">${x}</button>`)
              .join("") +
            [
              ["x:bold", "bold", "粗体"],
              ["x:italic", "italic", "斜体"],
              ["x:underline", "underline", "下划线"],
              ["b:blockquote", "text-quote", "引用"],
              ["x:insertUnorderedList", "list", "列表"],
              ["x:insertOrderedList", "list-ordered", "编号"],
              ["b:pre", "code", "代码块"],
              ["x:insertHorizontalRule", "minus", "分隔线"],
            ]
              .map((x) => cell(...x))
              .join(""),

          att: () =>
            `${cell("cam", "camera", "拍照")}${Photos.map((p, i) => `<button class="tp-ph ${d.atts.some((x) => x.n === p[1]) ? "on" : ""}" data-t="ph:${i}" aria-label="${p[0]}">${scene(i)}<i>${icon("check")}</i></button>`).join("")}${cell("lib", "image", "照片图库")}${wide("file", "folder", "文件", "从“文件”App 选")}${wide("scan", "scan-text", "扫描文稿", "拍成 PDF")}<p class="num">${attNote()}</p>`,

          ai: () =>
            `<button class="ask" data-t="ask">${icon("sparkles")}<span>告诉 AI 要写什么</span></button>` +
            Rewrites.map(([k, name, ic]) => cell("ai:" + k, ic, name)).join(""),
          plus: () =>
            `<header><b>模板</b>${text() ? `<button class="link" data-t="tpl-save">把正文存为模板</button>` : ""}</header><div class="tp-cards" data-scroll="x">${Templates.map((x, i) => `<button data-t="tpl:${i}"><b class="ell">${esc(x.name)}</b><p>${esc(x.text).replace(/\n+/g, "<br>")}</p></button>`).join("")}</div>${wide("sign", "signature", "签名", signed() ? "已加上" : "没有加", signed())}${wide("date", "calendar-days", "今天的日期", today)}`,
        };
        const tags = () => {
          const l = new Set();
          for (let x = getSelection().anchorNode; x && x !== ed && ed.contains(x); x = x.parentNode)
            if (x.nodeType === 1) l.add(x.tagName.toLowerCase());
          return l;
        };

        const paintFmt = () => {
          if (tool !== "fmt" || !ed.contains(getSelection().anchorNode)) return;
          const g = tags();
          const st = (k) => {
            try {
              return document.queryCommandState(k);
            } catch {
              return false;
            }
          };
          const big = ["h1", "h2", "h3"].some((k) => g.has(k));
          const on = {
            "x:bold": st("bold") && !big,
            "x:italic": st("italic"),
            "x:underline": st("underline"),
            "x:insertUnorderedList": g.has("ul"),
            "x:insertOrderedList": g.has("ol"),
            "b:div": !big && !["blockquote", "pre", "ul", "ol"].some((k) => g.has(k)),
          };
          for (const b of $$("[data-t]", Kbd.pan))
            b.classList.toggle("on", on[b.dataset.t] ?? g.has(b.dataset.t.slice(2)));
        };
        const order = ["fmt", "att", "ai", "plus"];
        const openTool = (k) => {
          if (tool === k) return closeTool();
          const dir = tool ? Math.sign(order.indexOf(k) - order.indexOf(tool)) : 0;
          if (!tool) was = Kbd.h > 40;
          else Kbd.left();
          if (k !== "att" && document.activeElement !== ed) back();

          const f = document.activeElement;
          const own = f && n.contains(f) && f.matches(FIELD);
          const im = own ? f.getAttribute("inputmode") : null;
          // The field keeps its cursor while the panel stands where the keyboard was.
          if (own) {
            f.setAttribute("inputmode", "none");
            f.dataset.pane = "";
          }
          const p = el(
            `<div class="tp tp-${k}" role="group" aria-label="${$(`[data-c=${k}]`, bars.tools).getAttribute("aria-label")}">${Panes[k]()}</div>`,
          );
          p.addEventListener("pointerdown", keep);
          p.addEventListener("click", (e) => {
            const b = e.target.closest("[data-t]");
            if (b) run(b.dataset.t, b);
          });
          $$("[data-scroll=x]", p).forEach(mouseScroll);
          Kbd.swap(p, {
            dir,
            gone: () => {
              if (own) {
                im === null ? f.removeAttribute("inputmode") : f.setAttribute("inputmode", im);
                delete f.dataset.pane;
              }
              document.removeEventListener("selectionchange", paintFmt);
              tool = "";
              mark();
            },
          });
          tool = k;
          mark();
          Kbd.show(true);
          Haptic.tick();
          if (k === "fmt") {
            document.addEventListener("selectionchange", paintFmt);
            paintFmt();
          }
          if (k !== "att") follow();
        };

        const closeTool = (keys = was) => {
          if (!tool) return;
          if (!keys) return Kbd.hide();
          const f = document.activeElement;
          const own = f && n.contains(f) && f.matches(FIELD);
          Haptic.tick();
          if (!own) return back();
          Kbd.show();

          if (isPhone()) {
            keep();
            f.blur();
            f === ed ? back() : f.focus({ preventScroll: true });
          }
        };

        const sc = $(".cp-b", n);
        const lift = new Spring((y) => (sc.scrollTop = y), 0);
        for (const k of ["pointerdown", "wheel"]) sc.addEventListener(k, () => lift.halt(), { passive: true });
        const reveal = (x) => {
          const r = rectOf(x);
          const over = r.y + r.h - (H() - Kbd.full - 74);
          if (over <= 0) return;
          if (!lift.moving) {
            lift.x = sc.scrollTop;
            lift.v = 0;
          }
          lift.to(sc.scrollTop + over, { response: 0.32 });
        };

        const line = () => {
          const g = getSelection();
          const r = g.rangeCount && ed.contains(g.focusNode) ? document.createRange() : null;
          if (r) {
            r.setStart(g.focusNode, g.focusOffset);
            if (r.getBoundingClientRect().height) return r;
          }
          let x = r ? g.focusNode : ed;
          if (x.nodeType === 1 && x.childNodes.length)
            x = x.childNodes[Math.min(g.focusOffset, x.childNodes.length - 1)];
          if (x.nodeType !== 1) x = x.parentNode;
          const q = x.getBoundingClientRect();
          return {
            getBoundingClientRect: () => ({
              left: q.left,
              top: q.top,
              width: q.width,
              height: Math.min(q.height, 44 * Stage.scale),
            }),
          };
        };
        const follow = () => requestAnimationFrame(() => this.cur === c && reveal(line()));
        const insert = (x) => {
          back();
          document.execCommand("insertText", false, x);
        };
        const saveTpl = () => {
          Templates.push({ name: d.subject || `我的模板 ${Templates.length - 2}`, text: text() });
          Toast.show("已存为模板");
          if (tool === "plus") {
            const p = Kbd.pan;
            const l = $(".tp-cards", p);
            l.insertAdjacentHTML("beforeend", $$(".tp-cards button", el(`<div>${Panes.plus()}</div>`)).pop().outerHTML);
            new Spring((x) => (l.scrollLeft = x), l.scrollLeft).to(l.scrollWidth - l.clientWidth, { response: 0.5 });
          }
        };
        const run = (t, b) => {
          const [k, v] = t.split(":");
          if (k === "ask") return askBar();
          if (k === "ai") return polish(v);
          if (k === "tpl-save") return saveTpl();
          if (k === "x" || k === "b") {
            back();
            if (k === "x") document.execCommand(v);
            else document.execCommand("formatBlock", false, tags().has(v) ? "div" : v);
            touch();
            keep();
            return paintFmt();
          }
          if (k === "ph") {
            const [, f] = Photos[v];
            const i = d.atts.findIndex((x) => x.n === f);
            i >= 0
              ? d.atts.splice(i, 1)
              : d.atts.push({ n: f, s: ["2.4 MB", "3.1 MB", "2.8 MB", "2.2 MB", "3.6 MB", "1.9 MB"][v], k: "img" });
            b.classList.toggle("on", i < 0);
            $("p", Kbd.pan).textContent = attNote();
            Haptic.tick();
            paintAtt();
            touch();
            return i < 0 && reveal($(".cp-atts", n));
          }
          if (k === "sign") {
            d.noSign = signed();
            paintSign();
            b.classList.toggle("on", signed());
            $("small", b).textContent = signed() ? "已加上" : "没有加";
            Haptic.tick();
            return touch();
          }
          if (k === "tpl") {
            const x = Templates[v];
            if (text()) insert(x.text);
            else {
              ed.innerHTML = toHTML(x.text);
              range = null;
              back();
            }
            touch();
            follow();
            return closeTool();
          }
          if (k === "date") {
            insert(longDate(NOW));
            touch();
            return closeTool();
          }
          add(
            {
              lib: { n: "IMG_4078.JPG", s: "2.6 MB", k: "img" },
              cam: { n: "白板.jpg", s: "1.9 MB", k: "img" },
              scan: { n: "扫描件.pdf", s: "640 KB", k: "pdf" },
              file: { n: "访谈提纲.pdf", s: "212 KB", k: "pdf" },
            }[k],
          );
          closeTool();
          reveal($(".cp-atts", n));
        };

        let job;
        const askBar = () => {
          bar("ask");
          $("input", bars.ask).focus();
        };
        const drawVer = (busy) => {
          bars.ver.innerHTML = busy
            ? `<span class="v-busy">${icon("sparkles")}正在写…</span><i></i><button data-v="stop">${icon("square", "fill")}停止</button>`
            : `<button data-v="prev" ${c.vi <= 0 ? "disabled" : ""} aria-label="上一版">${icon("chevron-left")}</button><em class="num">${c.vi + 1}/${c.vers.length}</em><button data-v="next" ${c.vi >= c.vers.length - 1 ? "disabled" : ""} aria-label="下一版">${icon("chevron-right")}</button><i></i><button data-v="1">换一版</button><button data-v="2">更短</button><button data-v="3">更长</button><button data-v="ok" class="ok" aria-label="就用这版">${icon("check")}</button>`;
          bar("ver");
        };
        const gen = (k, which = 0) => {
          job?.stop();
          if (text() && !c.vers.includes(ed.innerHTML)) c.vers.push(ed.innerHTML);
          const src = k === "write" ? Drafts.any.write : aiPick(d.thread && thread(d.thread), k);
          c.kind = k;
          Kbd.hide();
          drawVer(true);
          ed.setAttribute("contenteditable", "false");
          ed.classList.remove("empty");
          const tx = src[which] || src[0];
          job = stream(ed, tx, {
            speed: 46,
            tick: () => {
              const sc = $(".cp-b", n);
              if (ed.offsetHeight > sc.clientHeight - 260) sc.scrollTop = sc.scrollHeight;
            },
            done: () => {
              const out = ed.innerText;
              ed.innerHTML = toHTML(out);
              ed.setAttribute("contenteditable", "true");
              c.vers.push(ed.innerHTML);
              c.vi = c.vers.length - 1;
              if (this.cur === c) drawVer();
              if (k === "write" && !d.subject) {
                d.subject = "例会改到周四下午两点";
                $(".subj-in", n).value = d.subject;
              }
              touch();
            },
          });
        };
        bars.ver.addEventListener("click", (e) => {
          const v = e.target.closest("[data-v]")?.dataset.v;
          if (!v) return;
          Haptic.tick();
          if (v === "stop") return job.stop();
          if (v === "ok") return bar("tools");
          if (v === "prev" || v === "next") {
            c.vi += v === "next" ? 1 : -1;
            ed.innerHTML = c.vers[c.vi];
            ed.animate?.([{ opacity: 0.2 }, { opacity: 1 }], { duration: 220 });
            drawVer();
            return touch();
          }
          gen(c.kind, +v);
        });
        /** Drafts the demo knows have their versions ready; for anything else it says so. */
        const rewrite = (how) => {
          const known = Rewritten[d.draftId];
          if (known) return known[how] || known.polish;
          if (!c.vers.length)
            return "演示里没有连接 AI，只准备了几封草稿的改写。在 App 里，这里是你选的 AI 模型改好的版本。";
          if (how === "zh" || how === "en") return Abroad[d.thread]?.[how] || Abroad.any[how];
          return aiPick(d.thread && thread(d.thread), c.kind)[{ short: 2, long: 3 }[how] ?? 1];
        };
        const polish = (how) => {
          const before = text();
          const out = rewrite(how);
          let j2;
          new Sheet({
            name: "polish",
            medium: 640,
            html: `${sheetHead(Rewrites.find((x) => x[0] === how)[1])}<div class="s-scroll pol"><small>改好的</small><div class="p-new"></div><small>原来的</small><div class="p-old">${esc(before).replace(/\n/g, "<br>")}</div></div><div class="s-foot row3"><button class="btn soft" data-a="again">再来一版</button><button class="btn soft" data-a="add">追加</button><button class="btn prom" data-a="use">替换</button></div>`,
            init(m, z) {
              const go = () => {
                j2 = stream($(".p-new", m), out, { speed: 60, tick: () => z.refit() });
              };
              go();
              m.addEventListener("click", (e) => {
                const k = e.target.closest("[data-a]")?.dataset.a;
                if (!k) return;
                if (k === "again") {
                  j2.stop();
                  return setTimeout(go, 60);
                }
                const old = ed.innerHTML;
                ed.innerHTML = k === "use" ? toHTML(out) : old + toHTML("\n" + out);
                touch();
                z.close();
                Toast.show(k === "use" ? "已替换正文" : "已追加到正文", {
                  icon: "sparkles",
                  undo: () => {
                    ed.innerHTML = old;
                    touch();
                  },
                });
              });
            },
          });
        };

        const acts = {
          close: () => {
            mode = "save";
            s.close();
          },
          down: () => (tool ? closeTool(true) : Kbd.hide()),
          fields: () => {
            $(".f-more", n).hidden = true;
            $(".f-x", n).hidden = false;
          },
          from: (b) =>
            Menu.open(
              b,
              Accounts.map((x) => ({
                label: x.email,
                sub: x.recvOnly ? "只收信" : x.name,
                on: x.id === d.acct,
                run: () => {
                  d.acct = x.id;
                  $(".f-from", n).innerHTML =
                    `<span class="pi" ${logo(x.kind)}></span><span class="ell">${x.email}</span>${icon("chevrons-up-down")}`;
                  paintSign();
                  touch();
                },
              })),
              { w: 280 },
            ),
          fmt: () => openTool("fmt"),
          att: () => openTool("att"),
          plus: () => openTool("plus"),

          ai: () => (text() || tool === "ai" ? openTool("ai") : askBar()),
          "ask-x": () => {
            bar("tools");
            back();
          },
          "att-x": (b) => {
            const [x] = d.atts.splice(+b.dataset.i, 1);
            paintAtt();
            touch();
            if (tool === "att") {
              $("p", Kbd.pan).textContent = attNote();
              $$(".tp-ph", Kbd.pan)[Photos.findIndex((p) => p[1] === x.n)]?.classList.remove("on");
            }
          },
          "ai-go": () => {
            const i = $("input", bars.ask);
            if (!i.value.trim()) return i.focus();
            i.value = "";
            gen("write");
            readyMade();
          },
          book: () =>
            contactPicker(d.to, () => {
              paintTok("to");
              touch();
            }),
          quote: (b) => {
            const q = b.nextElementSibling;
            if (q.hidden)
              q.innerHTML = `<small>${d.quote.who} · ${d.quote.when}</small><div class="${d.quote.html ? "mail-html dimmed" : ""}">${d.quote.body}</div><div class="cq-a"><button data-c="q-in">移入正文</button><button data-c="q-del">移除引用</button></div>`;
            q.hidden = !q.hidden;
            b.classList.toggle("on", !q.hidden);
          },
          "q-in": (b) => {
            ed.innerHTML += `<blockquote>${d.quote.body}</blockquote>`;
            b.closest(".quote").remove();
            d.quote = null;
            touch();
          },
          "q-del": (b) => {
            b.closest(".quote").remove();
            d.quote = null;
            touch();
          },
          more: (b) =>
            Menu.open(
              b,
              [
                {
                  label: "收到底部，先看别的邮件",
                  icon: "panel-bottom",
                  run: () => {
                    mode = "dock";
                    s.close();
                  },
                },
                { label: "存为草稿并关闭", icon: "file-pen-line", run: () => acts.close() },
                { label: "把正文存为模板", icon: "save", off: !text(), run: saveTpl },
                "-",
                {
                  label: "舍弃",
                  icon: "trash-2",
                  red: true,
                  run: () => {
                    mode = "drop";
                    s.close();
                  },
                },
              ],
              { w: 270 },
            ),
          send: () => {
            $$(".tok input", n).forEach((i) => i.value && commit(i));
            this.check(c, () => {
              mode = "sent";
              s.close();
            });
          },
        };
        const add = (x) => {
          d.atts.push(x);
          paintAtt();
          touch();
        };
        n.addEventListener("click", (e) => {
          const b = e.target.closest("[data-c]");
          if (b && !b.disabled) {
            e.stopPropagation();
            acts[b.dataset.c]?.(b);
          }
          if (e.target.closest(".cp-pad")) ed.focus();
          if (tool && e.target.closest(".ed,.cp-pad,.sign")) {
            const k = tool;
            setTimeout(() => tool === k && getSelection().isCollapsed && closeTool(true), k === "fmt" ? 280 : 0);
          }
        });

        n.addEventListener(
          "mousedown",
          (e) => e.target.closest("button,.cp-bar") && !e.target.closest("input") && e.preventDefault(),
        );
        $(".cp-bar", n).addEventListener("pointerdown", (e) => {
          if (!e.target.closest("input")) keep();
        });
        s.focusAt = (w) =>
          setTimeout(() => {
            const f = w === "to" ? $('[data-f="to"] input', n) : ed;
            f.focus({ preventScroll: true });
            if (w !== "to") {
              const r = document.createRange();
              r.selectNodeContents(ed);
              r.collapse(d.mode !== "draft");
              const g = getSelection();
              g.removeAllRanges();
              g.addRange(r);
            }
          }, 420);
        if (d.ai) setTimeout(() => gen(d.ai, d.tone === 1 ? 2 : 0), 380);
        // A draft that failed first shows why.
        else if (!d.still && !d.failed) s.focusAt(d.to.length ? "body" : "to");
        c.gen = gen;
        c.acts = acts;
        c.has = has;
        c.touch = touch;
        c.tool = openTool;
        c.forget = () => {
          mode = "sent";
          s.close({ force: true });
        };
        if (d.cc.length || d.bcc.length) acts.fields();
      },
      onClose: () => {
        const c = this.cur;
        const full = c.has();
        c.touch();
        this.cur = null;
        if (mode === "sent") return;
        const drop = () => {
          if (d.draftId) setThreads(Threads.filter((t) => t.id !== d.draftId));
        };
        if (!full) {
          drop();
          Bus.emit();
          return Dock.sync();
        }
        if (mode === "drop") {
          const old = Threads.find((t) => t.id === d.draftId);
          drop();
          Bus.emit();
          Dock.sync();
          return Toast.show("草稿已舍弃", {
            icon: "trash-2",
            undo: () => {
              if (old) Threads.push(old);
              Compose.show(d);
            },
          });
        }
        this.saveDraft(d);
        if (mode === "dock") {
          Dock.list = Dock.list.filter((x) => x !== d);
          Dock.list.push(d);
          Dock.sync();
        } else {
          Dock.sync();
          Toast.show("已存到草稿箱", {
            icon: "file-pen-line",
            undoLabel: "舍弃",
            undo: () => {
              setThreads(Threads.filter((t) => t.id !== d.draftId));
              Bus.emit();
            },
          });
        }
      },
    });
    Dock.list = Dock.list.filter((x) => x !== d);
    Dock.sync();
    return sheet;
  },
  saveDraft(d) {
    const pv = strip(d.html).slice(0, 60);
    let t = Threads.find((x) => x.id === d.draftId);
    if (!t) {
      t = { id: (d.draftId = "dr" + Date.now()), box: "drafts", labels: [], from: d.to[0]?.name || "未填收件人" };
      Threads.push(t);
    }
    Object.assign(t, {
      acct: d.acct,
      email: d.to[0]?.email || "-",
      draftTo: d.to.map((x) => x.name || x.email),
      subject: d.subject,
      preview: pv || "（还没有正文）",
      at: new Date(NOW),
      failed: "",
      msgs: [{ from: Me.self, at: new Date(NOW), to: d.to.map((x) => x.name || x.email), ok: true, body: d.html }],
    });
    Bus.emit();
  },

  /** Before sending: only speaks up when something looks wrong. */
  check(c, go) {
    const d = c.d;
    const body = strip(d.html || "");
    const warn = [];
    if (!d.to.length) {
      Haptic.ok();
      const f = $('[data-f="to"]', c.n);
      f.animate?.(
        [0, -7, 6, -4, 2, 0].map((x) => ({ transform: `translateX(${x}px)` })),
        { duration: 340 },
      );
      return $("input", f).focus();
    }
    const bad = [...d.to, ...d.cc, ...d.bcc].find((x) => x.bad);
    if (bad) return Toast.show(`${bad.email} 少了后缀，改好才能发送`, { icon: "circle-alert" });
    const a = acct(d.acct);
    if (a.recvOnly)
      return ask({
        title: "这个邮箱现在只收信",
        text: `${a.email} 还没有开启发信。打开后就能从这里发送。`,
        buttons: [
          {
            label: "开启发信",
            kind: "prom",
            run: () => {
              a.recvOnly = false;
              Toast.show("已开启发信");
            },
          },
          {
            label: "换个账号发",
            run: () => {
              c.acts.fields();
              c.acts.from($(".f-from", c.n));
            },
          },
        ],
      });
    const like = d.to
      .map((x) => ({
        x,
        m: Contacts.find(
          (k) => k.email !== x.email && k.email.split("@")[0] === x.email.split("@")[0] && near(k.email, x.email) <= 2,
        ),
      }))
      .find((x) => x.m);
    if (like)
      warn.push([
        "shield-alert",
        "地址和联系人很像，但不一样",
        `你写的是 ${like.x.email}，通讯录里${like.m.name}是 ${like.m.email}`,
        {
          label: "改成通讯录的",
          run: () => {
            Object.assign(like.x, { name: like.m.name, email: like.m.email });
            c.paint();
          },
        },
      ]);
    if (/附件|附上|随信|attach/i.test(body) && !d.atts.length)
      warn.push([
        "paperclip",
        "提到了附件，但还没有添加",
        "",
        { label: "去添加", run: () => c.acts.att($('[data-c="att"]', c.n)) },
      ]);
    if (!d.subject.trim())
      warn.push(["type", "主题是空的", "", { label: "填写主题", run: () => $(".subj-in", c.n).focus() }]);
    if (d.orig && d.orig !== d.acct)
      warn.push(["at-sign", "换了发件账号", `对方原来写给 ${acct(d.orig).email}，现在用 ${a.email} 回复`]);
    if (!warn.length) {
      go();
      return this.fly(d);
    }
    new Sheet({
      name: "check",
      html: `${sheetHead("发送前看一眼")}<div class="chk">${warn.map(([i, t, s, f], k) => `<div class="ck-i">${icon(i)}<div><b>${t}</b>${s ? `<p>${s}</p>` : ""}${f ? `<button class="link" data-f="${k}">${f.label}</button>` : ""}</div></div>`).join("")}</div><div class="ck-to"><small>会发给</small>${[...d.to, ...d.cc, ...d.bcc].map((x) => `<div>${avatar(x.name || x.email, x.email, "xs")}<b>${esc(x.name || "")}</b><span class="ell">${esc(x.email)}</span></div>`).join("")}</div><div class="s-foot"><button class="btn prom" data-go>仍然发送</button></div>`,
      init: (n, s) => {
        n.addEventListener("click", (e) => {
          const f = e.target.closest("[data-f]");
          if (f) s.close({ then: warn[f.dataset.f][3].run });
          if (e.target.closest("[data-go]")) {
            s.close();
            setTimeout(() => {
              go();
              this.fly(d);
            }, 120);
          }
        });
      },
    });
  },

  /** Off it goes: the envelope flies away, and for some seconds the mail can still be called back. */
  fly(d) {
    tell("sent");
    const env = el(`<div class="sendfly">${waftArt()}</div>`);
    $("#over").append(env);
    const w = W();
    const h = H();
    const sp = new Spring(
      (k) => {
        env.style.transform = `translate(${mix(w / 2 - 44, w + 60, k * k)}px,${mix(h * 0.42, 40, k)}px) rotate(${mix(0, -16, k)}deg) scale(${mix(1, 0.5, k)})`;
        env.style.opacity = k < 0.06 ? k * 16 : 1;
      },
      0,
      0.004,
    ).set(0);
    setTimeout(() => sp.to(1, { response: 0.9, done: () => env.remove() }), 90);
    const back = () => this.show(d);
    const sent = () => {
      if (d.draftId) setThreads(Threads.filter((t) => t.id !== d.draftId));
      const names = d.to.map((x) => x.name || x.email);
      Threads.push({
        id: "st" + Date.now(),
        acct: d.acct,
        box: "sent",
        labels: [],
        from: names.join("、"),
        email: d.to[0].email,
        subject: d.subject,
        preview: strip(d.html).slice(0, 60),
        at: new Date(NOW),
        msgs: [
          {
            from: Me.self,
            at: new Date(NOW),
            to: names,
            ok: true,
            body: d.html,
            atts: d.atts.length ? d.atts : undefined,
          },
        ],
      });
      const t = d.thread && thread(d.thread);
      if (t && d.mode === "reply") {
        t.replied = true;
        t.reply = false;
        if (Prefs.replyArchive) t.box = "archive";
      }
      Bus.emit();
    };
    if (!Prefs.undo) {
      sent();
      return Toast.show("已发送", { icon: "send" });
    }
    setTimeout(
      () =>
        Toast.show("即将发出", {
          count: Prefs.undo,
          undo: back,
          onEnd: () => {
            sent();
            setTimeout(() => !Toast.cur && Toast.show("已发送", { icon: "send", ms: 1800 }), 30);
          },
        }),
      260,
    );
  },
};
