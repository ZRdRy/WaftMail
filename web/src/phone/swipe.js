// Swiping a row: a short one opens its buttons, a long one does the first of them.

import { $, clamp, icon, mix, W } from "./dom.js";
import { Haptic, pan, pt, sideways } from "./gestures.js";
import { Mail, mailMenu, SwipeKinds } from "./mail.js";
import { inBox, Prefs, thread } from "./mailbox.js";
import { Menu } from "./menu.js";
import { project, rubber, Spring } from "./motion.js";

export function swipeable(list, page) {
  let row, fg, acts, side, defs, full, fs, x0, sp;
  const OPEN = () => 16 + defs.length * 74;
  const FULL = () => W() * 0.62;
  const draw = (x) => {
    fg.style.transform = x ? `translate3d(${x}px,0,0)` : "";
    if (!x) {
      acts.innerHTML = "";
      side = 0;
      return;
    }
    const s = x < 0 ? -1 : 1;
    if (s !== side) build(s);
    const avail = Math.max(0, Math.abs(x) - 16);
    const n = defs.length;
    const w = Math.max(0, (avail - (n - 1) * 6) / n);
    let edge = 8;
    [...acts.children].forEach((b, i) => {
      const bw = i === 0 ? mix(w, avail, fs.x) : w * (1 - fs.x);
      b.style.width = bw + "px";
      b.style[side < 0 ? "right" : "left"] = edge + "px";
      b.style.opacity = clamp((bw - 14) / 30, 0, 1);
      b.firstElementChild.style.transform = `scale(${clamp(bw / 56, 0.5, 1)})`;
      edge += bw + 6 * (1 - (i === 0 ? 0 : fs.x));
    });
  };
  const build = (s) => {
    side = s;
    const t = thread(row.dataset.id);
    const kinds = s < 0 ? [Prefs.swipeL2, Prefs.swipeL1, "more"] : [Prefs.swipeR1, Prefs.swipeR2];
    defs = kinds.map((k) => ({
      k,
      ...SwipeKinds[k],
      ...(k === "read"
        ? t.unread
          ? { label: "已读" }
          : { label: "未读", icon: "mail" }
        : k === "archive" && t.box === "archive"
          ? { label: "移回", icon: "inbox" }
          : {}),
    }));
    acts.innerHTML = defs
      .map((d) => `<button class="act ${d.cls}" data-k="${d.k}">${icon(d.icon)}<span>${d.label}</span></button>`)
      .join("");
    fs.set(0);
    full = false;
  };
  const close = (v) => {
    if (row && sp && (sp.x || sp.moving)) sp.to(0, { v, response: 0.34 });
    page.swiped = null;
  };
  page.closeSwipe = close;
  const commit = (d, v = 0) => {
    const id = row.dataset.id;
    const r = row;
    if (d.k === "more") {
      Menu.open($("[data-k=more]", acts), mailMenu(thread(id), { quick: true }), { onClose: () => close() });
      return;
    }
    page.swiped = null;
    if (d.out) {
      const mySp = sp;
      mySp.to(side * W(), { v, response: 0.3 });
      setTimeout(() => {
        Mail.run(d.k, id);
        if (inBox(thread(id), page.scope.box)) mySp.to(0);
      }, 130);
    } else {
      close(v);
      setTimeout(() => Mail.run(d.k, id), d.k === "snooze" ? 60 : 160);
    }
    r.classList.remove("held");
  };
  const drag = {
    axis: "x",
    slop: 8,
    when: (e) => {
      const r = e.target.closest(".row");
      return r && !page.picking && pt(e).x > 28 && !e.target.closest("button:not(.act)");
    },
    start: (g) => {
      const r = g.target.closest(".row");
      if (row !== r) {
        close();
        row = r;
        fg = $(".row-fg", r);
        acts = $(".acts", r);
        side = 0;
        const f = fg;
        const mine =
          (sp =
          r._sp ||=
            new Spring((x) => {
              if (row === r) draw(x);
              else f.style.transform = x ? `translate3d(${x}px,0,0)` : "";
            }, 0));
        fs = r._fs ||= new Spring(() => row === r && draw(mine.x), 0, 0.004);
      }
      sp.halt();
      x0 = sp.x;
      page.swiped = row;
    },
    move: (g) => {
      let x = x0 + g.dx;
      // A trackpad runs on after the fingers have left, so it opens the buttons and never goes all the way.
      if (g.type === "wheel") x = clamp(x, -258, 184);
      const lim = W() - 10;
      if (Math.abs(x) > lim) x = Math.sign(x) * (lim + rubber(Math.abs(x) - lim, 60));
      sp.set(x);
      if (!x) return;
      const f = Math.abs(x) > FULL();
      if (f !== full) {
        full = f;
        Haptic.tick();
        fs.to(f ? 1 : 0, { response: 0.26 });
      }
    },
    end: (g) => {
      const x = sp.x;
      if (!x) return;
      if (full) return commit(defs[0], g.vx);
      const to = x + project(g.vx, 0.99) * 1.2;
      if (Math.sign(to) === side && Math.abs(to) > OPEN() * 0.45) sp.to(side * OPEN(), { v: g.vx, damping: 0.86 });
      else close(g.vx);
    },
  };
  pan(list, drag);
  sideways(list, { ...drag, when: (e) => e.target.closest(".row") && !page.picking });
  list.addEventListener("click", (e) => {
    const b = e.target.closest(".act");
    if (!b) return;
    e.stopPropagation();
    commit(defs.find((d) => d.k === b.dataset.k));
  });
}
