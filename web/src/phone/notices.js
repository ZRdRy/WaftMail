// Short notices.

import { $, avatar, clamp, el, esc, icon, mix, W } from "./dom.js";
import { Haptic, pan } from "./gestures.js";
import { rubber, Spring } from "./motion.js";

/** A line at the bottom, often with an undo; `count` seconds run down in a ring before `onEnd`. */
export const Toast = {
  cur: null,
  show(text, { icon: ic = "check", undo, undoLabel = "撤销", ms = 4200, count, onEnd } = {}) {
    this.hide(true);
    const ring = `<svg class="ring" viewBox="0 0 28 28"><circle cx="14" cy="14" r="11.5"/><circle cx="14" cy="14" r="11.5" pathLength="1" class="p"/></svg><i class="num">${count}</i>`;
    const t = el(
      `<div class="toast" role="status"><span class="t-ic">${count ? ring : icon(ic)}</span><span class="t-tx">${text}</span>${undo ? `<button class="t-un">${undoLabel}</button>` : ""}</div>`,
    );
    $("#toasts").append(t);
    const sp = new Spring(
      (y) => {
        t.style.transform = `translate(-50%,${y}px)`;
        t.style.opacity = 1 - clamp(y / 90, 0, 1);
      },
      90,
      0.4,
    )
      .set(90)
      .to(0, { response: 0.42, damping: 0.82 });
    const c = (this.cur = { t, sp, onEnd });
    const life = count ? count * 1000 : ms;
    if (count) {
      const p = $(".p", t);
      p.style.transition = `stroke-dashoffset ${life}ms linear`;
      requestAnimationFrame(() => requestAnimationFrame(() => (p.style.strokeDashoffset = 1)));
      let n = count;
      c.iv = setInterval(() => {
        n--;
        if (n > 0) $(".num", t).textContent = n;
      }, 1000);
    }
    c.timer = setTimeout(() => this.hide(), life);
    if (undo)
      $(".t-un", t).addEventListener("click", () => {
        c.onEnd = null;
        this.hide();
        Haptic.tap();
        undo();
      });
    pan(t, {
      axis: "y",
      slop: 4,
      move: (g) => sp.set(g.dy > 0 ? g.dy : rubber(g.dy, 60)),
      end: (g) => (g.dy > 18 || g.vy > 200 ? this.hide() : sp.to(0, { v: g.vy, damping: 0.8 })),
    });
    return c;
  },
  hide(now) {
    const c = this.cur;
    if (!c) return;
    this.cur = null;
    clearTimeout(c.timer);
    clearInterval(c.iv);
    c.onEnd?.();
    c.t.style.pointerEvents = "none";
    if (now) return c.t.remove();
    c.sp.to(90, { response: 0.3, done: () => c.t.remove() });
  },
};

/** The card that grows out of the top of the screen when a sign-in code arrives. */
export const Island = {
  node: $("#island"),
  sp: null,
  init() {
    this.sp = new Spring((k) => this.draw(k), 0, 0.002);
    this.draw(0);
  },
  draw(k) {
    const st = this.node.style;
    st.width = mix(126, W() - 22, k) + "px";
    st.height = mix(37, 84, k) + "px";
    st.borderRadius = mix(18.5, 42, k) + "px";
    st.setProperty("--k", clamp((k - 0.45) / 0.55, 0, 1));
    this.node.classList.toggle("up", k > 0.02);
  },
  show({ who, code, sub, onCopy, onOpen }) {
    const c = $(".is-body", this.node);
    clearTimeout(this.t);
    c.innerHTML = `${avatar(who.name, who.email)}<button class="is-tx"><small>${esc(who.name)} · ${esc(sub)}</small><b class="num">${code}</b></button><button class="is-copy">${icon("copy")}复制</button>`;
    const cp = $(".is-copy", c);
    cp.onclick = () => {
      cp.innerHTML = `${icon("check")}已复制`;
      cp.classList.add("ok");
      Haptic.ok();
      onCopy?.();
      clearTimeout(this.t);
      this.t = setTimeout(() => this.hide(), 1100);
    };
    $(".is-tx", c).onclick = () => {
      this.hide();
      onOpen?.();
    };
    this.sp.to(1, { response: 0.46, damping: 0.78 });
    Haptic.ok();
    this.t = setTimeout(() => this.hide(), 9000);
  },
  hide() {
    clearTimeout(this.t);
    this.sp.to(0, { response: 0.36, damping: 0.9 });
  },
};
