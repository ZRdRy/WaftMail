// Reading a mail: the page, moving between mails, and the to-dos taken from it.

import { Compose } from "./compose.js";
import { $, esc, icon } from "./dom.js";
import { Haptic, hold } from "./gestures.js";
import { attOf, Bus, Prefs, thread, Todos } from "./mailbox.js";
import { Menu } from "./menu.js";
import { readerHTML } from "./message.js";
import { Spring } from "./motion.js";
import { Toast } from "./notices.js";
import { backBtn, Nav, Page } from "./pages.js";
import { todoPage } from "./todos.js";
import { quickLook } from "./viewer.js";
import { clearPick, pickSentence, shareNote } from "./words.js";

/** The mail that is open, if one is. */
export const Reader = {
  get page() {
    return Nav.top?.name === "reader" ? Nav.top : null;
  },
  get t() {
    return this.page && thread(this.page.id);
  },

  /** Does something that takes the open mail out of its list: back to the list first, or on to the next. */
  after(ids, fn) {
    const p = this.page;
    if (!p || ![].concat(ids).includes(p.id)) return fn();
    const next = p.near(1) || p.near(-1);
    if (Prefs.afterDone === "next" && next) {
      fn();
      return p.load(next, 1);
    }
    if (Nav.prev?.ll) {
      Nav.prev.frozen = true;
      Nav.pop();
      fn();
      const l = Nav.top;
      setTimeout(() => {
        l.frozen = false;
        l.refresh();
      }, 300);
    } else {
      Nav.pop();
      fn();
    }
  },
};

export function readerPage(id, order) {
  const page = new Page({
    name: "reader",
    big: false,
    title: "",
    wideBack: true,
    bar: `${backBtn()}<span class="sp"></span><span class="gpill glass"><button class="gbtn" data-act="rd-up" aria-label="上一封">${icon("chevron-up")}</button><button class="gbtn" data-act="rd-down" aria-label="下一封">${icon("chevron-down")}</button></span><button class="gbtn glass" data-act="rd-more" aria-label="更多">${icon("ellipsis")}</button>`,
    body: `<div class="rd-wrap"></div>`,
    foot: `<span class="gpill glass"><button class="gbtn" data-act="rd-do" data-k="archive" aria-label="归档">${icon("archive")}</button><button class="gbtn" data-act="rd-do" data-k="snooze" aria-label="稍后处理">${icon("clock")}</button><button class="gbtn" data-act="rd-do" data-k="trash" aria-label="删除">${icon("trash-2")}</button></span><span class="sp" style="flex:1"></span><button class="gbtn glass" data-act="ai-reply" aria-label="AI 回复">${icon("sparkles")}</button><button class="gbtn prom rep" data-act="reply">${icon("reply")}<span class="t">回复</span></button>`,
    init(n, p) {
      p.order = order;
      p.near = (d) => {
        const i = p.order.indexOf(p.id);
        return (d > 0 ? p.order.slice(i + 1) : p.order.slice(0, i).reverse()).find(thread);
      };
      p.draw = () => {
        const t = thread(p.id);
        if (!t) return;
        $(".rd-wrap", n).innerHTML = readerHTML(t, p);
        $(".ttl b", n).textContent = t.subject;
        // The bar takes the title over once the large one has gone under it.
        const h = $("h1", n);
        p.fadeAt = Math.max(26, h.offsetTop + h.offsetHeight - $(".edge-t", n).offsetHeight + 12);
        $(".ttl", n).classList.remove("fixed");
        $('[data-act="rd-up"]', n).disabled = !p.near(-1);
        $('[data-act="rd-down"]', n).disabled = !p.near(1);
        const a = $('[data-k="archive"]', n);
        const restore = ["archive", "trash", "junk"].includes(t.box);
        a.innerHTML = icon(restore ? "inbox" : "archive");
        a.setAttribute("aria-label", restore ? "移回收件箱" : "归档");
        const r = $(".rep", n);
        const sent = t.box === "sent";
        r.dataset.act = sent ? "resend" : "reply";
        r.innerHTML = `${icon(sent ? "square-pen" : "reply")}<span class="t">${sent ? "再次编辑" : "回复"}</span>`;
        $('[data-act="ai-reply"]', n).hidden = sent || !Prefs.aiReplyOn || !Prefs.ai;
      };
      p.load = (nid, dir) => {
        const t = thread(nid);
        const w = $(".rd-wrap", n);
        const first = !p.id;
        p.id = nid;
        p.open = new Set(t.msgs.map((m, i) => i).filter((i) => i === t.msgs.length - 1));
        if (t.lang && Prefs.trWhen === "always") t.msgs.forEach((m) => m.tr && (m.on = true));
        p.draw();
        p.sc.scrollTop = 0;
        if (!first) {
          const slide = new Spring((y) => {
            w.style.transform = y ? `translate3d(0,${y}px,0)` : "";
            w.style.opacity = 1 - Math.abs(y) / 160;
          });
          slide.set(dir * 90).to(0, { response: 0.36 });
        }
        if (Prefs.openRead && t.unread)
          setTimeout(() => {
            t.unread = false;
            Bus.emit();
          }, 500);
      };
      p.isBig = true;
      p.load(id);
      // Drawn again only when something that is to be seen on it has changed.
      const state = () => {
        const { star, labels, wake, box } = thread(p.id) || {};
        return JSON.stringify([p.id, star, labels, wake, box, Todos.filter((x) => x.src === p.id)]);
      };
      let drawn = state();
      p.off = Bus.on(() => {
        const now = state();
        if (now === drawn) return;
        drawn = now;
        const y = p.sc.scrollTop;
        p.draw();
        p.sc.scrollTop = y;
      });
      hold(n, ".rep", (b) => {
        const t = thread(p.id);
        Menu.open(
          b,
          [
            { label: "回复", icon: "reply", run: () => Compose.reply(t) },
            { label: "全部回复", icon: "reply-all", run: () => Compose.reply(t, "all") },
            { label: "转发", icon: "forward", run: () => Compose.reply(t, "fwd") },
          ],
          { w: 200 },
        );
      });
      hold(n, ".mbody", (b, e) => pickSentence(b, e), 420);
      hold(n, ".att", (b) => {
        const a = attOf(thread(p.id))[b.dataset.i];
        Menu.open(b, [
          { label: "预览", icon: "eye", run: () => quickLook(b, a) },
          {
            label: "存到“文件”",
            icon: "folder-input",
            run: () => Toast.show(`已存到“文件”· ${a.n}`, { icon: "download" }),
          },
          { label: "共享…", icon: "share", run: shareNote },
          { label: "转发这个附件", icon: "forward", run: () => Compose.reply(thread(p.id), "fwd") },
        ]);
      });
      p.sc.addEventListener("scroll", clearPick, { passive: true });
    },
    onGone() {
      page.off();
      clearPick();
    },
  });
  return page;
}

export function openThread(id) {
  const l = Nav.top?.ll ? Nav.top.items().map((t) => t.id) : Nav.top?.found || [id];
  const t = thread(id);
  if (!t) return;
  Nav.push(readerPage(id, l.includes(id) ? l : [id, ...l]));
}

/** The to-dos behind the tag: tick them off here, without leaving the mail. */
export function todoPop(b, t) {
  const mine = () => Todos.filter((x) => x.src === t.id);
  const rows = mine()
    .map(
      (x) =>
        `<button class="td ${x.done ? "done" : ""}" role="menuitemcheckbox" aria-checked="${!!x.done}" data-todo="${x.id}"><i class="ck">${icon("check")}</i><span>${esc(x.text)}</span></button>`,
    )
    .join("");
  const pop = Menu.open(b, [], {
    w: 312,
    below: true,
    cls: "td-pop",
    html: `${rows}<hr><button class="td-all" role="menuitem">全部待办${icon("chevron-right")}</button>`,
  });
  pop.addEventListener("click", (e) => {
    const row = e.target.closest("[data-todo]");
    if (e.target.closest(".td-all")) {
      Menu.close();
      return Nav.push(todoPage());
    }
    if (!row) return;
    const x = Todos.find((y) => y.id === +row.dataset.todo);
    x.done = !x.done;
    row.classList.toggle("done", x.done);
    row.setAttribute("aria-checked", x.done);
    Haptic.tick();
    Bus.emit();
    const cur = Menu.cur;
    if (mine().every((y) => y.done)) setTimeout(() => Menu.cur === cur && Menu.close(), 700);
  });
}
