// Mail lists: the inbox with its categories, and every other box and label.

import { addMailbox } from "./accounts.js";
import { Acts, copied } from "./acts.js";
import { moveSheet, snoozeSheet } from "./boxes.js";
import { Compose } from "./compose.js";
import { Accounts, Boxes, Cats, CodeMail } from "./data.zh.js";
import { fullTime, groupOf } from "./dates.zh.js";
import { Dock } from "./dock.js";
import { $, $$, avatar, clamp, el, esc, H, icon, mix } from "./dom.js";
import { openFlow } from "./flow.js";
import { Arena, Haptic, hold, pan, pt, rectOf, Stage } from "./gestures.js";
import { Mail, mailMenu } from "./mail.js";
import { acct, boxName, Bus, hasAtt, inAcct, inBox, label, Prefs, Scope, Seed, thread, Threads } from "./mailbox.js";
import { Menu } from "./menu.js";
import { Motion, rubber, Spring, wait } from "./motion.js";
import { Island } from "./notices.js";
import { backBtn, Nav, Page } from "./pages.js";
import { openThread } from "./reader.js";
import { blank, LiveList, rowParts, waftArt } from "./rows.js";
import { openSearch } from "./search.js";
import { swipeable } from "./swipe.js";

export const breeze = `<svg viewBox="0 0 402 210" preserveAspectRatio="none"><path d="M214 66c44-16 92-14 128-2s52 6 70-4"/><path d="M262 92c38-10 70-8 98 0s38 4 52-2"/><path d="M-10 26c40-13 74-9 104 1"/><path d="M300 34c22-8 44-8 62-3"/></svg>`;

export const Sky = `<div class="sky">${breeze}</div>`;

export function listPage(box = "inbox", { cat = "all" } = {}) {
  const scope = { box, cat, only: "all" };
  const smart = box === "inbox";
  /** A label belongs to one mailbox, so its list always shows that one. */
  const own = box.startsWith("l:") && acct(label(box.slice(2)).acct);
  const page = new Page({
    name: box === "inbox" ? "inbox" : `box:${box}`,
    title: boxName(box),
    cls: smart ? "list-page" : "list-page lp-plain",
    bar: `<span class="b-norm">${backBtn("邮箱")}</span><span class="b-pick"><button class="gbtn glass" data-act="pick-all"><span class="t" style="padding:0 16px">全选</span></button></span><span class="sp"></span>
      ${
        smart
          ? `<span class="b-norm gpill glass"><button class="gbtn" data-act="flow" aria-label="逐封处理">${icon("gallery-vertical-end")}</button><button class="gbtn" data-act="list-more" aria-label="更多">${icon("ellipsis")}</button></span>`
          : `<button class="b-norm gbtn glass" data-act="list-more" aria-label="更多">${icon("ellipsis")}</button>`
      }
      <span class="b-pick"><button class="gbtn prom" data-act="pick-off" aria-label="完成">${icon("check")}</button></span>`,
    body: `<div class="pull">${Sky}<div class="ptr">${waftArt("fly")}<span></span></div><div class="big"><h1>${boxName(box)}</h1><div class="sub"></div></div>${smart ? `<div class="cats noback"></div>` : `<div style="height:12px"></div>`}<div class="note-slot"></div><div class="list" role="list"></div></div>`,
    foot: `<span class="b-norm" style="display:contents"><button class="gbtn glass" data-act="filter" aria-label="仅看未读">${icon("list-filter")}</button><button class="searchpill glass" data-act="search">${icon("search")}<span>搜索邮件</span></button><button class="gbtn prom" data-act="compose" aria-label="写邮件">${icon("square-pen")}</button></span>
      <span class="b-pick pickbar glass">${[
        ["archive", "archive", "归档"],
        ["snooze", "clock", "稍后"],
        ["mark", "tag", "标记"],
        ["move", "folder-input", "移动"],
        ["trash", "trash-2", "删除"],
      ]
        .map(([k, i, l]) => `<button data-act="pick-do" data-k="${k}">${icon(i)}<span>${l}</span></button>`)
        .join("")}</span>`,
    init(node, p) {
      const listEl = $(".list", node);
      const ll = (p.ll = new LiveList(listEl, p));
      p.scope = scope;
      p.picked = new Set();
      swipeable(listEl, p);
      pullable(p);
      p.items = () => {
        const l = Threads.filter((t) => inBox(t, box) && (own || inAcct(t)));
        p.pool = l;
        return l
          .filter(
            (t) =>
              (scope.cat === "all" || (scope.cat === "reply" ? t.reply : t.cat === scope.cat)) &&
              (scope.only === "all" || (scope.only === "unread" ? t.unread || p.keep?.has(t.id) : hasAtt(t))),
          )
          .sort((a, b) => (box === "snoozed" ? a.wake - b.wake : b.at - a.at));
      };
      p.refresh = (animate = true) => {
        if (p.frozen) return;
        const items = p.items();
        const out = [];
        let g = "";
        for (const t of items) {
          const k = box === "snoozed" ? "" : groupOf(t.at);
          if (k && k !== g) {
            g = k;
            out.push({ key: "h:" + k, html: `<div class="sec">${k}</div>` });
          }
          out.push({ key: t.id, ...rowParts(t, scope) });
        }
        if (!items.length) {
          const c = scope.cat !== "all" || scope.only !== "all";
          out.push({
            key: "blank" + scope.cat + scope.only,
            html: blank(
              c
                ? ["这里没有邮件", scope.only === "unread" ? "都读过了" : "换个分类看看"]
                : Boxes[box]?.empty || ["这个标签下还没有邮件", "长按一封邮件，选「分类与标签」"],
            ),
          });
        }
        ll.render(out, animate);
        p.head();
        listEl.classList.toggle("compact", Prefs.density === "compact");
        listEl.style.setProperty("--pv", Prefs.preview);
      };
      p.head = () => {
        const n = p.pool.filter((t) => t.unread).length;
        const a = own ? own.name : Scope.acct === "all" ? "全部邮箱" : acct(Scope.acct).name;
        const f = scope.only === "unread" ? "仅看未读" : scope.only === "att" ? "仅看有附件" : "";
        const bad = !own && Scope.acct !== "all" && acct(Scope.acct).bad;
        $(".sub", node).innerHTML =
          `${own ? `<span>${a}</span>` : `<button data-act="acct-menu">${a}${icon("chevron-down")}</button>`}<span>${f ? `<button class="on" data-act="filter-menu">${f}</button>` : box === "inbox" ? (n ? `${n} 封未读` : "没有未读") : `${p.pool.length} 封`}</span>${box === "inbox" && !bad ? `<span class="st">${p.state || "刚刚更新"}</span>` : ""}`;
        $(".ttl span", node).textContent = f || (box === "inbox" ? `${a} · ${n ? n + " 封未读" : "没有未读"}` : a);
        $('[data-act="filter"]', node)?.classList.toggle("on", !!f);
        const c = $(".cats", node);
        if (c) {
          const html = Cats.map((k) => {
            const m = k.id === "all" ? 0 : p.pool.filter((t) => (k.id === "reply" ? t.reply : t.cat === k.id)).length;
            if (k.id !== "all" && !m) return "";
            return `<button class="cat ${scope.cat === k.id ? "on" : ""}" data-act="cat" data-k="${k.id}">${k.name}${m ? `<em>${m}</em>` : ""}</button>`;
          }).join("");
          if (c._h !== html) {
            c._h = html;
            c.innerHTML = html;
          }
        }
        $(".note-slot", node).innerHTML = bad
          ? `<div class="note warn">${icon("key-round")}<span>密码可能改过了，昨天 22:10 起没有收信</span><button data-act="acct-fix" data-id="${Scope.acct}">更新密码</button></div>`
          : "";
      };
      p.setPicking = (on) => {
        p.closeSwipe();
        p.picking = on;
        node.classList.toggle("picking", on);
        if (!on) {
          p.picked.clear();
          $$(".row.sel", node).forEach((r) => r.classList.remove("sel"));
        }
        p.countPick();
      };
      p.toggle = (id, on) => {
        const r = $(`.row[data-id="${id}"]`, node);
        on = on ?? !p.picked.has(id);
        on ? p.picked.add(id) : p.picked.delete(id);
        r?.classList.toggle("sel", on);
        p.countPick();
        Haptic.tick();
      };
      p.countPick = () => {
        const n = p.picked.size;
        $(".pickbar", node).classList.toggle("off", !n);
        const b = $(".ttl b", node);
        const s = $(".ttl span", node);
        node.classList.toggle("show-ttl", p.picking);
        b.textContent = p.picking ? (n ? `已选择 ${n} 封` : "选择邮件") : boxName(box);
        if (p.picking) s.textContent = "";
        else p.head();
        $('[data-act="pick-all"] .t', node).textContent = n && n === p.items().length ? "取消全选" : "全选";
      };

      listEl.addEventListener("pointerdown", (e) => {
        const r = e.target.closest(".row");
        if (!r || e.target.closest("button")) return;
        const p0 = pt(e);
        const t = setTimeout(() => r.classList.add("press"), 40);
        const off = () => {
          clearTimeout(t);
          r.classList.remove("press");
          ["pointerup", "pointercancel"].forEach((k) => removeEventListener(k, off));
          removeEventListener("pointermove", mv);
        };
        const mv = (ev) => {
          const q = pt(ev);
          if (Math.hypot(q.x - p0.x, q.y - p0.y) > 8) off();
        };
        addEventListener("pointerup", off);
        addEventListener("pointercancel", off);
        addEventListener("pointermove", mv);
      });
      listEl.addEventListener("click", (e) => {
        const r = e.target.closest(".row");
        if (!r || e.target.closest("button")) return;
        if (p.swiped) return p.closeSwipe();
        const id = r.dataset.id;
        if (p.picking) return p.toggle(id);
        if (e.target.closest(".ava")) {
          p.setPicking(true);
          return p.toggle(id, true);
        }
        r.classList.add("held");
        setTimeout(() => r.classList.remove("held"), 420);
        const t = thread(id);
        t.box === "drafts" ? Compose.draft(t) : openThread(id);
      });
      listEl.addEventListener("keydown", (e) => {
        if (!e.target.classList.contains("row") || (e.key !== "Enter" && e.key !== " ")) return;
        e.preventDefault();
        if (e.key === " " && !p.picking) p.setPicking(true);
        e.key === " " ? p.toggle(e.target.dataset.id) : e.target.click();
      });
      hold(listEl, ".row", (r) => {
        if (p.picking) return;
        p.closeSwipe();
        peek(r, thread(r.dataset.id));
      });

      // While selecting, a finger down the left side takes in one message after another.
      pan(listEl, {
        axis: "y",
        slop: 5,
        when: (e) => p.picking && pt(e).x < 60,
        start(g) {
          const r = g.target.closest(".row");
          g.val = !p.picked.has(r?.dataset.id);
          g.seen = new Set();
        },
        move(g, ev) {
          const r = document.elementFromPoint(ev.clientX, ev.clientY)?.closest?.(".row");
          if (r && !g.seen.has(r.dataset.id)) {
            g.seen.add(r.dataset.id);
            p.toggle(r.dataset.id, g.val);
          }
        },
      });
      p.sc.addEventListener("scroll", () => p.swiped && p.closeSwipe(), { passive: true });
      hold(node, '[data-act="filter"]', (b) => filterMenu(b, p));
      hold(node, '[data-act="compose"]', (b) => composeMenu(b));
      p.off = Bus.on(() => p.refresh());
      p.refresh(false);
      p.fadeAt = 32;
    },
    onShow(n, p) {
      p.refresh();
      Dock.sync();
    },
    onGone() {
      page.off();
    },
  });
  return page;
}

/** The list in front, if a list is in front. */
const curList = () => {
  const t = Nav.top;
  return t?.ll ? t : null;
};

/** Pulling the list down fetches mail; the envelope flies in, and off again when it is done. */
function pullable(p) {
  const sc = p.sc;
  const box = $(".pull", p.el);
  const ptr = $(".ptr", p.el);
  const env = $(".waft", ptr);
  const tip = $("span", ptr);
  const TH = 78;
  sc._pull = true;
  sc.style.overscrollBehaviorY = "none";
  let busy = false;
  let armed = false;
  const sp = new Spring((y) => {
    box.style.transform = y > 0.3 ? `translate3d(0,${y}px,0)` : "";
    const k = clamp(y / TH, 0, 1.4);
    ptr.style.opacity = clamp((k - 0.2) * 1.6, 0, 1);
    if (!busy)
      env.style.transform = `translate(${(1 - k) * -26}px,${(1 - k) * 10}px) rotate(${mix(14, -3, k)}deg) scale(${mix(0.6, 1, clamp(k, 0, 1))})`;
  }, 0);
  const move = (dy) => {
    if (busy) return;
    sp.set(rubber(Math.max(0, dy), 340, 0.62));
    const a = sp.x > TH;
    if (a !== armed) {
      armed = a;
      if (a) Haptic.tap();
    }
    tip.textContent = a ? "松手收信" : "";
  };
  const end = (v = 0) => {
    if (busy) return;
    if (armed) p.sync();
    else sp.to(0, { v: v * 0.3 });
    armed = false;
  };
  p.sync = async () => {
    if (busy) return;
    busy = true;
    tip.textContent = "";
    p.state = "正在收信…";
    p.head();
    sp.to(TH - 6, { response: 0.34 });
    env.style.transform = "";
    ptr.classList.add("go");
    ptr.style.opacity = 1;
    await wait(1250);
    ptr.classList.add("bye");
    await wait(330);
    const fresh = !thread("otp") && inAcct(CodeMail);
    p.state = fresh ? "收到 1 封新邮件" : "没有新邮件";
    sp.to(0, { response: 0.42 });
    if (fresh) setTimeout(() => codeArrives(), 120);
    else p.head();
    await wait(420);
    ptr.classList.remove("go", "bye");
    busy = false;
    ptr.style.opacity = 0;
  };
  let y0 = 0;
  let x0 = 0;
  let on = false;
  sc.addEventListener(
    "touchstart",
    (e) => {
      y0 = e.touches[0].clientY;
      x0 = e.touches[0].clientX;
      on = false;
    },
    { passive: true },
  );
  sc.addEventListener(
    "touchmove",
    (e) => {
      const dy = (e.touches[0].clientY - y0) / Stage.scale;
      const dx = (e.touches[0].clientX - x0) / Stage.scale;
      if (!on && sc.scrollTop <= 0 && dy > 4 && dy > Math.abs(dx) && !Arena.own.size) on = true;
      if (!on) return;
      if (e.cancelable) e.preventDefault();
      if (dy > 0) return move(dy);
      on = false;
      sp.set(0);
    },
    { passive: false },
  );
  sc.addEventListener("touchend", () => {
    if (on) end();
    on = false;
  });
  pan(sc, {
    axis: "y",
    when: (e) => e.pointerType === "mouse" && !p.picking,
    accept: (dx, dy) => sc.scrollTop <= 0 && dy > 0,
    move: (g) => move(g.dy),
    end: (g) => end(g.vy),
  });
}

/** The mail with the sign-in code lands on top, and its code comes up over whatever is on screen. */
export function codeArrives(always) {
  if (!thread("otp")) Threads.unshift(Object.assign(CodeMail, Seed.code));
  Bus.emit();
  if (!Prefs.otpTop && !always) return;
  Island.show({
    who: { name: CodeMail.from, email: CodeMail.email },
    code: "482 913",
    sub: "登录验证码",
    onCopy: () => {
      copied();
      CodeMail.unread = false;
      Bus.emit();
    },
    onOpen: () => openThread("otp"),
  });
}

/** A long press on a row: a closer look, with everything that can be done. */
function peek(rowEl, t) {
  const r = rectOf(rowEl);
  const h = H();
  const m = t.msgs[t.msgs.length - 1];
  const l = el(
    `<div class="layer peek-layer"><div class="blur"></div><button class="peek"><div class="pk-h">${avatar(t.from, t.email, "s")}<div><b>${esc(t.from)}</b><small>${fullTime(t.at)}</small></div></div><h4>${esc(t.subject)}</h4><div class="pk-b">${m.html ? `<div class="mail-html">${m.body}</div>` : m.body}</div></button></div>`,
  );
  $("#over").append(l);
  const items = mailMenu(t, { quick: true });
  const mh = Menu.measure(items, 264);
  const card = $(".peek", l);
  const bl = $(".blur", l);
  const ch = Math.max(96, Math.min(card.offsetHeight, 268, h - mh - 112));
  const top = clamp(r.y + r.h / 2 - ch / 2, 62, Math.max(62, h - 34 - mh - 10 - ch));
  card.style.height = ch + "px";
  rowEl.style.visibility = "hidden";
  const sp = new Spring(
    (k) => {
      card.style.transform = `translate3d(0,${mix(r.y + r.h / 2 - ch / 2, top, k)}px,0) scale(${mix(0.9, 1, k)},${mix(clamp(r.h / ch, 0.3, 1), 1, k)})`;
      card.style.opacity = clamp(0.35 + k, 0, 1);
      bl.style.opacity = clamp(k, 0, 1);
    },
    0,
    0.003,
  );
  const close = (then) => {
    l.style.pointerEvents = "none";
    sp.to(0, {
      response: 0.26,
      done: () => {
        l.remove();
        rowEl.style.visibility = "";
        then?.();
      },
    });
  };
  sp.set(0).to(1, { response: 0.36, damping: 0.84 });
  card.onclick = () => {
    Menu.close();
    rowEl.style.visibility = "";
    openThread(t.id);
  };
  Menu.open(null, items, {
    w: 264,
    point: { x: 16, y: top + ch + 2 },
    below: true,
    through: card,
    onClose: () => close(),
  });
}

const filterMenu = (b, p) =>
  Menu.open(
    b,
    [
      ["all", "全部"],
      ["unread", "未读"],
      ["att", "有附件"],
    ].map(([k, n]) => ({
      label: n,
      on: p.scope.only === k,
      run: () => {
        p.scope.only = k;
        p.keep = new Set();
        p.refresh();
      },
    })),
    { w: 200 },
  );

export const composeMenu = (b) => {
  const ds = Threads.filter((t) => t.box === "drafts");
  Menu.open(b, [
    { label: "写新邮件", icon: "square-pen", run: () => Compose.open() },
    ...(ds.length
      ? [
          "-",
          { head: "继续写" },
          ...ds.map((d) => ({
            label: esc(d.subject || "（无主题）"),
            sub: `给 ${d.draftTo.join("、")}`,
            icon: "file-pen-line",
            run: () => Compose.draft(d),
          })),
        ]
      : []),
  ]);
};

Object.assign(Acts, {
  cat(b) {
    const p = curList();
    p.scope.cat = p.scope.cat === b.dataset.k ? "all" : b.dataset.k;
    p.ll.node.innerHTML = "";
    p.refresh(false);
    p.ll.node.animate?.(
      [
        { opacity: 0, transform: "translateY(8px)" },
        { opacity: 1, transform: "none" },
      ],
      { duration: Motion.reduced ? 0 : 260, easing: "cubic-bezier(.22,1,.36,1)" },
    );
    $(`.cat[data-k="${p.scope.cat}"]`, p.el)?.scrollIntoView({
      inline: "center",
      block: "nearest",
      behavior: "smooth",
    });
  },
  filter() {
    const p = curList();
    p.scope.only = p.scope.only === "all" ? "unread" : "all";
    p.keep = new Set();
    Haptic.tick();
    p.refresh();
  },
  "filter-menu": (b) => filterMenu(b, curList()),
  "acct-menu": (b) =>
    Menu.open(
      b,
      [
        { label: "全部邮箱", on: Scope.acct === "all", run: () => setAcct("all") },
        ...Accounts.map((a) => ({
          label: a.name,
          sub: a.bad ? `<i class="bad">${a.bad}</i>` : a.email,
          on: Scope.acct === a.id,
          run: () => setAcct(a.id),
        })),
        "-",
        { label: "添加邮箱…", icon: "plus", run: () => addMailbox() },
      ],
      { w: 270 },
    ),
  "list-more": (b) => {
    const p = curList();
    Menu.open(b, [
      { label: "选择邮件", icon: "circle-check", off: !p.pool.length, run: () => p.setPicking(true) },
      {
        label: "全部标为已读",
        icon: "mail-open",
        off: !p.pool.some((t) => t.unread),
        run: () =>
          Mail.change(
            p
              .items()
              .filter((t) => t.unread)
              .map((t) => t.id),
            { unread: false },
            "已读",
            { icon: "mail-open" },
          ),
      },
      {
        label: "立即收信",
        icon: "refresh-cw",
        run: () => {
          p.sc.scrollTop = 0;
          p.sync();
        },
      },
      "-",
      {
        label: "舒适",
        icon: "layout-list",
        on: Prefs.density === "cozy",
        run: () => {
          Prefs.density = "cozy";
          Bus.emit();
        },
      },
      {
        label: "紧凑",
        icon: "rows-3",
        on: Prefs.density === "compact",
        run: () => {
          Prefs.density = "compact";
          Bus.emit();
        },
      },
    ]);
  },
  "pick-off": () => curList().setPicking(false),
  "pick-all": () => {
    const p = curList();
    const all = p.items().map((t) => t.id);
    const on = p.picked.size !== all.length;
    all.forEach((id) => {
      on ? p.picked.add(id) : p.picked.delete(id);
      $(`.row[data-id="${id}"]`, p.el)?.classList.toggle("sel", on);
    });
    p.countPick();
  },
  "pick-do": (b) => {
    const p = curList();
    const ids = [...p.picked];
    if (!ids.length) return;
    const k = b.dataset.k;
    const done = (f) => {
      p.setPicking(false);
      f();
    };
    if (k === "mark") {
      const anyU = ids.some((i) => thread(i).unread);
      const anyS = ids.some((i) => !thread(i).star);
      return Menu.open(
        b,
        [
          {
            label: anyU ? "标为已读" : "标为未读",
            icon: anyU ? "mail-open" : "mail",
            run: () => done(() => Mail.read(ids, !anyU)),
          },
          { label: anyS ? "加星标" : "取消星标", icon: "star", run: () => done(() => Mail.star(ids, anyS)) },
          { label: "移入垃圾邮件", icon: "shield-alert", run: () => done(() => Mail.move(ids, "junk")) },
        ],
        { w: 220 },
      );
    }
    if (k === "snooze") return snoozeSheet(ids, () => p.setPicking(false));
    if (k === "move") return moveSheet(ids, () => p.setPicking(false));
    done(() => Mail.run(k, ids));
  },
  "copy-otp": (b) => {
    const t = thread(b.dataset.id);
    copied();
    Haptic.ok();
    b.textContent = "已复制";
    setTimeout(() => {
      t.unread = false;
      Bus.emit();
    }, 700);
  },
  search: () => openSearch(),
  compose: () => Compose.open(),
  flow: () => openFlow(),
});

function setAcct(id) {
  Scope.acct = id;
  const p = curList();
  if (p) {
    p.ll.node.innerHTML = "";
    p.refresh(false);
  }
  Bus.emit();
}
