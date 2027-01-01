// Going through the inbox one mail at a time: right for done, left for later.

import { aiReplySheet } from "./ai-reply.js";
import { Compose } from "./compose.js";
import { fullTime } from "./dates.zh.js";
import { $, $$, avatar, clamp, el, esc, H, icon, tell, W } from "./dom.js";
import { Focus } from "./focus.js";
import { Haptic, pan } from "./gestures.js";
import { breeze } from "./list.js";
import { acct, Bus, inAcct, thread, Threads } from "./mailbox.js";
import { project, Spring } from "./motion.js";
import { Toast } from "./notices.js";
import { openThread } from "./reader.js";
import { waftArt } from "./rows.js";

export function openFlow() {
  const inbox = (unread) =>
    Threads.filter((t) => t.box === "inbox" && inAcct(t) && !!t.unread === unread)
      .sort((a, b) => b.at - a.at)
      .map((t) => t.id);
  // The unread mail. What was read before comes only when it is asked for.
  const queue = inbox(true);
  let total = queue.length;
  let withRead = false;
  const done = [];
  const log = { archive: 0, snooze: 0, trash: 0 };
  const l = el(
    `<div class="layer flow"><div class="fl-sky">${breeze}</div><header><button class="gbtn glass" data-x aria-label="关闭">${icon("x")}</button><div class="fl-p"><b></b><i><u></u></i></div><button class="gbtn glass" data-undo aria-label="撤销" disabled>${icon("undo-2")}</button></header><div class="deck"></div><footer><button data-k="snooze">${icon("clock")}<span>稍后</span><small>明早 9 点</small></button><button data-k="trash">${icon("trash-2")}<span>删除</span></button><button data-k="reply">${icon("reply")}<span>回复</span></button><button data-k="archive" class="prom">${icon("check")}<span>完成</span><small>移到归档</small></button></footer></div>`,
  );
  $("#over").append(l);
  const deck = $(".deck", l);
  const sp = new Spring((k) => (l.style.transform = `translate3d(0,${(1 - k) * H()}px,0)`), 0, 0.001);
  sp.set(0).to(1, { response: 0.42 });
  let top = null;
  const close = () => {
    l.style.pointerEvents = "none";
    Focus.back(l);
    sp.to(0, { response: 0.36, done: () => l.remove() });
    Bus.emit();
  };
  l._close = close;
  Focus.into(l);
  const card = (id) => {
    const t = thread(id);
    const m = t.msgs[t.msgs.length - 1];
    return el(
      `<article class="fcard" data-id="${id}"><div class="fc-h">${avatar(t.from, t.email)}<div><b class="ell">${esc(t.from)}</b><small>${fullTime(t.at)} · ${acct(t.acct).name}</small></div><button data-star class="${t.star ? "on" : ""}" aria-label="星标">${icon("star", t.star ? "fill" : "")}</button></div><h2>${esc(t.subject)}</h2>${t.risk === "high" ? `<div class="risk-card high slim"><div class="rk-1">${icon("shield-alert")}<div><b>高危钓鱼风险</b><p>不要点链接，也不要填密码。</p></div></div></div>` : ""}<div class="fc-b s-scroll nodrag-x"><div class="${m.html ? "mail-html dimmed" : "plain"}">${m.body}</div>${(m.atts || []).map((a) => `<span class="chip">${icon("paperclip")}${esc(a.n)}</span>`).join("")}</div><div class="fc-a">${t.lang ? `<button data-tr>${icon("languages")}翻译</button>` : ""}${t.reply ? `<button data-ai>${icon("sparkles")}AI 回复</button>` : ""}<button data-open>${icon("maximize-2")}打开</button></div><span class="stamp ok">完成</span><span class="stamp later">稍后</span></article>`,
    );
  };
  const paint = () => {
    const left = queue.length;
    $(".fl-p b", l).textContent = left ? `还剩 ${left} 封` : "处理完了";
    $(".fl-p u", l).style.width = ((total - left) / Math.max(1, total)) * 100 + "%";
    $("[data-undo]", l).disabled = !done.length;
    l.classList.toggle("end", !left);
    const want = queue.slice(0, 3);
    $$(".fcard", deck).forEach((c) => !c._out && !want.includes(c.dataset.id) && c.remove());
    want.forEach((id, i) => {
      let c = $$(".fcard", deck).find((x) => x.dataset.id === id && !x._out);
      if (!c) {
        c = card(id);
        deck.prepend(c);
        c._d = new Spring((v) => c.style.setProperty("--d", v), 2, 0.002).set(2.6);
        const place = () => {
          c.style.setProperty("--x", c._x.x + "px");
          c.style.setProperty("--y", c._y.x + "px");
          c.style.setProperty("--r", clamp(c._x.x / 26, -14, 14) + "deg");
          c.style.setProperty("--ok", clamp((c._x.x - 24) / 80, 0, 1));
          c.style.setProperty("--later", clamp((-c._x.x - 24) / 80, 0, 1));
        };
        c._x = new Spring(place);
        c._y = new Spring(place);
      }
      c._d.to(i, { response: 0.4 });
      c.style.zIndex = 10 - i;
      c.classList.toggle("top", i === 0);
    });
    top = want[0] && $$(".fcard", deck).find((x) => x.dataset.id === want[0] && !x._out);
    if (!left && !$(".fl-end", l)) {
      const parts = [
        log.archive && `完成 ${log.archive} 封`,
        log.snooze && `稍后 ${log.snooze} 封`,
        log.trash && `删除 ${log.trash} 封`,
      ]
        .filter(Boolean)
        .join("，");
      const read = withRead ? [] : inbox(false);
      deck.append(
        el(
          `<div class="fl-end">${waftArt("float")}<h2>待处理已清空</h2><p>${parts || (withRead ? "收件箱里没有待处理的邮件" : "收件箱里没有未读邮件")}</p><button class="btn" data-x>回到收件箱</button>${read.length ? `<button class="btn" data-more>继续看已读的</button>` : ""}</div>`,
        ),
      );
      $("[data-x]", deck).onclick = close;
      const more = $("[data-more]", deck);
      if (more)
        more.onclick = () => {
          withRead = true;
          queue.push(...read);
          total += read.length;
          paint();
        };
    }
    if (left) $(".fl-end", l)?.remove();
  };
  const fly = (kind, vx = 0, vy = 0) => {
    const c = top;
    if (!c) return;
    const id = queue.shift();
    const t = thread(id);
    const before = { ...t };
    c._out = true;
    done.push([id, before, kind]);
    log[kind]++;
    Haptic.ok();
    if (kind === "archive" || kind === "trash") {
      t.box = kind;
      tell(kind === "trash" ? "deleted" : "archived");
    }
    if (kind === "snooze") {
      t.box = "snoozed";
      t.wake = new Date(2026, 11, 23, 9, 0);
    }
    t.unread = false;
    const dir = kind === "snooze" ? -1 : 1;
    if (kind === "trash") c._y.to(H(), { v: 600, response: 0.5, done: () => c.remove() });
    else c._x.to(dir * W() * 1.5, { v: vx || dir * 900, response: 0.5, done: () => c.remove() });
    if (kind === "snooze") Toast.show("明天 09:00 回到收件箱", { icon: "clock", undo, ms: 2600 });
    paint();
  };
  const undo = () => {
    const d = done.pop();
    if (!d) return;
    Object.assign(thread(d[0]), d[1]);
    log[d[2]]--;
    queue.unshift(d[0]);
    paint();
    const c = top;
    const dir = d[2] === "snooze" ? -1 : 1;
    c._d.set(0);
    if (d[2] === "trash") c._y.set(H()).to(0, { response: 0.44 });
    else c._x.set(dir * W() * 1.3).to(0, { response: 0.44 });
  };
  pan(deck, {
    axis: "x",
    slop: 7,
    when: (e) => top && e.target.closest(".fcard") === top,
    start: () => {
      top._x.halt();
      top.g0 = top._x.x;
    },
    move: (g) => {
      if (!top?._x) return;
      top._x.set(top.g0 + g.dx);
      top._y.set(g.dy * 0.25);
      const o = Math.abs(top._x.x) > 96;
      if (o !== top.arm) {
        top.arm = o;
        if (o) Haptic.tick();
      }
    },
    end: (g) => {
      if (!top?._x) return;
      const x = top._x.x + project(g.vx, 0.99) * 1.2;
      if (Math.abs(x) > 120 && Math.sign(x) === Math.sign(top._x.x)) {
        fly(x > 0 ? "archive" : "snooze", g.vx);
      } else {
        top._x.to(0, { v: g.vx, damping: 0.8 });
        top._y.to(0, { damping: 0.8 });
      }
    },
  });
  l.addEventListener("click", (e) => {
    const k = e.target.closest("footer [data-k]")?.dataset.k;
    const t = top && thread(top.dataset.id);
    if (e.target.closest("header [data-x]")) return close();
    if (e.target.closest("[data-undo]")) return undo();
    if (!t) return;
    if (k === "reply") return Compose.reply(t);
    if (k) return fly(k);
    if (e.target.closest("[data-star]")) {
      t.star = !t.star;
      const b = $("[data-star]", top);
      b.classList.toggle("on", t.star);
      b.innerHTML = icon("star", t.star ? "fill" : "");
      Haptic.tap();
    }
    if (e.target.closest("[data-ai]")) aiReplySheet(t);
    if (e.target.closest("[data-open]")) {
      close();
      setTimeout(() => openThread(t.id), 120);
    }
    const tr = e.target.closest("[data-tr]");
    if (tr) {
      const m = t.msgs.find((x) => x.tr);
      const b = $(".fc-b>div", top);
      m.on = !m.on;
      b.innerHTML = m.on ? m.tr : m.body;
      tr.innerHTML = `${icon("languages")}${m.on ? "原文" : "翻译"}`;
      $("h2", top).textContent = m.on && t.subjectT ? t.subjectT : t.subject;
    }
  });
  l.addEventListener("keydown", (e) => {
    const k = { ArrowRight: "archive", ArrowLeft: "snooze", Backspace: "trash", Delete: "trash" }[e.key];
    if (!k || !top) return;
    e.preventDefault();
    fly(k);
  });
  paint();
}
