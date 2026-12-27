// The page stack: push and pop with a slide that can be dragged from the left edge, and pages with a large title.

import { $, $$, clamp, el, icon, W } from "./dom.js";
import { Focus } from "./focus.js";
import { mouseScroll, pan, pt, sideways } from "./gestures.js";
import { Kbd } from "./keyboard.js";
import { Theme } from "./look.js";
import { Motion, project, Spring } from "./motion.js";

export const Nav = {
  root: $("#nav"),
  /** Pages from the first to the one in front. */
  stack: [],
  /** The page sliding out, until it is gone. */
  leaving: null,
  sp: null,
  get top() {
    return this.stack[this.stack.length - 1];
  },
  get prev() {
    return this.stack[this.stack.length - 2];
  },
  layout(x) {
    const top = this.leaving || this.top;
    const under = this.leaving ? this.top : this.prev;
    if (!top) return;
    const w = W();
    const k = clamp(x / w, 0, 1);
    const rest = x <= 0.3;
    top.el.style.transform = rest ? "" : `translate3d(${x}px,0,0)`;
    top.el.classList.toggle("moving", !rest);
    if (!under) return;
    under.el.style.transform = rest ? "" : `translate3d(${-0.28 * w * (1 - k)}px,0,0)`;
    under.el.style.visibility = rest && !this.leaving ? "hidden" : "";
    under.dim.style.opacity = rest ? 0 : (1 - k) * (Theme.dark ? 0.45 : 0.1);
  },
  flush() {
    if (this.leaving) {
      const l = this.leaving;
      this.leaving = null;
      l.gone();
    }
    this.sp.halt();
    this.sp.x = 0;
    this.layout(0);
    if (this.top) {
      this.top.el.style.visibility = "";
      this.top.dim.style.opacity = 0;
    }
  },
  push(page, { animated = true } = {}) {
    this.flush();
    Kbd.hide();
    this.root.append(page.el);
    this.stack.push(page);
    page.mount();
    if (page.fade && !Motion.reduced) {
      const u = this.prev;
      this.sp.set(0);
      u.el.style.visibility = "";
      page.el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 190, easing: "ease-out" }).onfinish = () => {
        if (this.prev === u && !this.leaving) u.el.style.visibility = "hidden";
      };
    } else if (animated && this.stack.length > 1) this.sp.set(W()).to(0, { response: 0.42 });
    else this.sp.set(0);
    page.show();
    Focus.into(page.el);
  },
  pop({ v = 0, animated = true, then } = {}) {
    if (this.stack.length < 2) return;
    if (this.leaving) this.flush();
    Kbd.hide();
    if (this.top.fade && this.sp.x < 1 && !Motion.reduced) {
      const l = this.stack.pop();
      const t = this.top;
      l.el.style.pointerEvents = "none";
      t.el.style.transform = t.el.style.visibility = "";
      t.dim.style.opacity = 0;
      t.show();
      l.el.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 180, easing: "ease-in", fill: "forwards" }).onfinish =
        () => {
          l.gone();
          then?.();
        };
      Focus.back(l.el);
      return;
    }
    this.sp.halt();
    const out = (this.leaving = this.stack.pop());
    this.leaving.el.style.pointerEvents = "none";
    this.top.show();
    const end = () => {
      const l = this.leaving;
      this.leaving = null;
      l?.gone();
      const t = this.top;
      t.el.style.transform = "";
      t.el.style.visibility = "";
      t.dim.style.opacity = 0;
      this.sp.x = 0;
      then?.();
    };
    if (animated) this.sp.to(W(), { v, response: 0.38, done: end });
    else end();
    Focus.back(out.el);
  },
  popTo(name) {
    while (this.stack.length > 2 && this.prev.name !== name) this.stack.splice(-2, 1)[0].gone();
    if (this.top.name !== name) this.pop();
  },
  reset(pages) {
    this.flush();
    this.stack.splice(0).forEach((p) => p.gone());
    pages.forEach((p, i) => {
      this.root.append(p.el);
      this.stack.push(p);
      p.mount();
      p.el.style.visibility = i < pages.length - 1 ? "hidden" : "";
    });
    this.sp.set(0);
    this.top.show();
  },
  init() {
    this.sp = new Spring((x) => this.layout(x), 0);
    let gx = 0;
    const wide = (e) =>
      this.top.wideBack && !e.target.closest(".noback,input,[contenteditable=true],.cats,[data-scroll=x]");
    const drag = {
      axis: "x",
      slop: 7,
      when: (e) => this.stack.length > 1 && !this.leaving && (pt(e).x < 28 || wide(e)),
      accept: (dx) => dx > 0,
      start: () => {
        this.sp.halt();
        gx = this.sp.x;
        this.prev.el.style.visibility = "";
        Kbd.hide();
      },
      move: (g) => this.sp.set(Math.max(0, gx + g.dx)),
      end: (g) => {
        if (this.sp.x + project(g.vx, 0.99) * 2 > W() * 0.5 && g.vx > -80) this.pop({ v: g.vx });
        else this.sp.to(0, { v: g.vx });
      },
    };
    pan(this.root, drag);
    // On a trackpad there is no edge to start from: two fingers to the right go back from anywhere.
    sideways(this.root, {
      ...drag,
      when: (e) =>
        !e.defaultPrevented && this.stack.length > 1 && !this.leaving && !e.target.closest(".cats,[data-scroll=x]"),
      // Far enough: no need to wait for the fingers to leave.
      move: (g) => {
        drag.move(g);
        if (this.sp.x > W() * 0.6) return false;
      },
      end: () => (this.sp.x > W() * 0.3 ? this.pop() : this.sp.to(0)),
    });
  },
};

export class Page {
  constructor({
    name,
    cls = "",
    bar = "",
    body = "",
    foot = "",
    title = "",
    sub = "",
    big = true,
    init,
    onShow,
    onGone,
    wideBack = false,
  }) {
    Object.assign(this, { name, init, onShow, onGone, wideBack, isBig: big });
    this.el =
      el(`<section class="page ${cls} ${big ? "" : "flat"}" data-page="${name}"${title ? ` aria-label="${title}"` : ""}>
      <div class="scroll">${body}</div><div class="edge-t"></div>
      <div class="ttl ${big ? "" : "fixed"}"><b class="ell">${title}</b><span class="ell">${sub}</span></div>
      <div class="topbar">${bar}</div>${foot ? `<div class="edge-b"></div><div class="botbar">${foot}</div>` : ""}<div class="dim"></div></section>`);
    this.sc = $(".scroll", this.el);
    this.dim = $(".dim", this.el);
  }
  mount() {
    if (this.mounted) return;
    this.mounted = true;
    const edge = $(".edge-t", this.el);
    const ttl = $(".ttl", this.el);
    this.onScroll = () => {
      const y = this.sc.scrollTop;
      const from = this.fadeAt ?? (this.isBig ? 34 : 4);
      edge.style.opacity = clamp((y - Math.min(from, 34) + 14) / 22, 0, 1);
      if (this.isBig) {
        const k = clamp((y - from) / 18, 0, 1);
        ttl.style.opacity = k;
        ttl.style.transform = `translateY(${(1 - k) * 8}px)`;
        const large = $("h1", this.sc);
        if (large) large.style.opacity = 1 - k;
      }
      this.scrolled?.(y);
    };
    this.sc.addEventListener("scroll", this.onScroll, { passive: true });
    mouseScroll(this.sc);
    this.init?.(this.el, this);
    $$(".cats,[data-scroll=x]", this.el).forEach(mouseScroll);
  }
  /** Runs each time the page comes to the front. */
  show() {
    this.el.style.pointerEvents = "";
    this.onShow?.(this.el, this);
    this.onScroll();
  }
  gone() {
    this.onGone?.();
    this.el.remove();
  }
}

export const backBtn = (label = "返回") =>
  `<button class="gbtn glass" data-act="back" aria-label="${label}">${icon("chevron-left")}</button>`;
