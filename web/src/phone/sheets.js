// Sheets that rise from the bottom, follow the finger and can be thrown away downwards.

import { $, $$, clamp, el, H, icon, isPhone, mix } from "./dom.js";
import { Focus } from "./focus.js";
import { mouseScroll, pan } from "./gestures.js";
import { Kbd } from "./keyboard.js";
import { project, rubber, Spring } from "./motion.js";
import { Nav } from "./pages.js";

export const Sheets = [];

export class Sheet {
  constructor({ name = "", html, cls = "", tall = false, dim = true, onClose, init, guard, medium }) {
    Object.assign(this, { name, tall, onClose, guard, medium });
    this.layer = el(
      `<div class="layer"><div class="scrim ${dim ? "" : "clear"}"></div><section class="sheet ${tall ? "tall" : ""} ${cls}" role="dialog" aria-modal="true"><div class="grab"></div>${html}</section></div>`,
    );
    this.el = $(".sheet", this.layer);
    this.scrim = $(".scrim", this.layer);
    Kbd.hide();
    $("#over").append(this.layer);
    Sheets.push(this);
    this.sp = new Spring((y) => this.layout(y), H());
    if (tall) Backdrop.push();
    this.measure();
    this.sp.set(H() + 20);
    init?.(this.el, this);
    this.el.setAttribute(
      "aria-label",
      $(".s-head b,.cp-t b", this.el)?.textContent || $("h2,h3", this.el)?.textContent || name,
    );
    this.measure();
    this.snap(this.rest, { response: tall ? 0.44 : 0.38 });
    this.scrim.addEventListener("click", () => this.close());
    let y0 = 0;
    pan(this.el, {
      axis: "y",
      slop: 6,
      when: (e) => {
        if (e.target.closest("input,textarea,[contenteditable=true],.nodrag")) return false;
        this.inner = e.target.closest(".s-scroll");
        return true;
      },
      accept: (dx, dy) => {
        if (!this.inner) return true;
        if (this.canGrow && dy < 0) return true;
        return this.inner.scrollTop <= 0 && dy > 0;
      },
      start: () => {
        this.sp.halt();
        y0 = this.sp.x;
      },
      move: (g) => {
        let y = y0 + g.dy;
        if (y < this.minY) y = this.minY + rubber(y - this.minY, 300, 0.3);
        this.sp.set(y);
      },
      end: (g) => {
        const y = this.sp.x + project(g.vy, 0.99) * 1.4;
        if (y > this.rest + (H() - this.rest) * 0.42 && g.vy > -60) return this.close({ v: g.vy });
        const t = this.stops.reduce((a, b) => (Math.abs(b - y) < Math.abs(a - y) ? b : a));
        this.big = this.stops.length > 1 && t === this.minY;
        this.snap(t, { v: g.vy, damping: Math.abs(g.vy) > 300 ? 0.84 : 1 });
      },
    });
    $$(".s-scroll", this.el).forEach((s) => {
      this.dragFromTop(s);
      mouseScroll(s);
      s._pull = true;
    });
    $$("[data-scroll=x]", this.el).forEach(mouseScroll);
    this.layer._close = () => this.close();
    Focus.into(this.layer);
  }

  /** At the top of its content, pulling down moves the sheet and not the text. */
  dragFromTop(s) {
    let y0 = 0;
    s.addEventListener(
      "touchstart",
      (e) => {
        y0 = e.touches[0].clientY;
      },
      { passive: true },
    );
    s.addEventListener(
      "touchmove",
      (e) => {
        const d = e.touches[0].clientY - y0;
        if (((s.scrollTop <= 0 && d > 0) || (this.canGrow && d < 0)) && e.cancelable) e.preventDefault();
      },
      { passive: false },
    );
  }
  get topY() {
    return isPhone() ? 48 : 58;
  }
  /** A sheet is as tall as what it holds; one with `medium` can also be pulled up to full height. */
  measure() {
    const h = H();
    if (this.tall) {
      this.minY = this.rest = this.topY;
      this.stops = [this.minY];
      this.canGrow = false;
      return;
    }
    const keep = this.el.style.height;
    this.el.style.height = "auto";
    this.el.style.left = this.el.style.right = "8px";
    this.fit = Math.min(this.el.offsetHeight, h - this.topY - 8);
    this.el.style.height = keep;
    if (this.medium) this.fit = Math.min(Math.max(this.fit, 0), this.medium);
    this.rest = h - this.fit - 8;
    this.minY = this.medium ? this.topY : this.rest;
    this.stops = this.medium ? [this.minY, this.rest] : [this.rest];
    this.canGrow = !!this.medium && !this.big;
  }
  layout(y) {
    const h = H();
    const st = this.el.style;
    if (this.tall) {
      st.transform = `translate3d(0,${y}px,0)`;
      st.height = h - this.minY + "px";
      Backdrop.follow(this, 1 - clamp((y - this.minY) / (h - this.minY), 0, 1));
    } else {
      const k = this.minY < this.rest ? clamp((this.rest - y) / (this.rest - this.minY), 0, 1) : 0;
      const m = 8 * (1 - k);
      const lift = Kbd.h ? Math.max(0, Kbd.h - 2) : 0;
      const top = Math.max(this.topY, y - lift);
      st.left = st.right = m + "px";
      st.transform = `translate3d(0,${top}px,0)`;
      st.height =
        Math.min(Math.max(this.fit || 0, h - y - m), h - top - (lift ? lift + 6 : 0) + (y > this.rest ? y : 0)) + "px";
      const rb = 36 * (1 - k);
      st.borderRadius = `36px 36px ${rb}px ${rb}px`;
      this.canGrow = !!this.medium && k < 0.98;
    }
    this.scrim.style.opacity = 1 - clamp((y - this.rest) / Math.max(1, h - this.rest), 0, 1);
  }
  snap(y, o) {
    this.sp.to(y, { response: 0.36, ...o });
  }

  /** After its content changed. */
  refit() {
    if (this.closing || this.tall) return;
    this.measure();
    this.snap(this.big ? this.minY : this.rest);
  }
  close({ v = 0, then, force } = {}) {
    if (this.closing) return;
    if (this.guard && !force && this.guard(v) === false) {
      this.snap(this.rest, { v });
      return;
    }
    this.closing = true;
    Kbd.hide();
    this.layer.style.pointerEvents = "none";
    const i = Sheets.indexOf(this);
    if (i >= 0) Sheets.splice(i, 1);
    this.onClose?.();
    Focus.back(this.layer);
    this.sp.to(H() + 30, {
      v,
      response: 0.34,
      done: () => {
        this.layer.remove();
        if (this.tall) Backdrop.pop();
        then?.();
      },
    });
  }
}

/** The page behind a full-height sheet steps back a little. */
const Backdrop = {
  n: 0,
  push() {
    this.n++;
  },
  pop() {
    this.n = Math.max(0, this.n - 1);
    if (!this.n) this.set(0);
  },
  follow(s, k) {
    if (this.n === 1) this.set(k);
  },
  set(k) {
    const st = Nav.root.style;
    if (k <= 0.001) {
      st.transform = st.borderRadius = "";
      return;
    }
    st.transform = `translate3d(0,${10 * k}px,0) scale(${1 - 0.07 * k})`;
    st.borderRadius = `${mix(62, 38, k)}px`;
  },
};

export const sheetHead = (title, { left, right } = {}) =>
  `<header class="s-head">${left ?? `<button class="gbtn glass" data-act="sheet-close" aria-label="关闭">${icon("x")}</button>`}<b>${title}</b>${right || "<i></i>"}</header>`;

export const topSheet = () => Sheets[Sheets.length - 1];
