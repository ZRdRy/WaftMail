// The keyboard: drawn on a computer, the phone's own on a phone. Tool panels take its place at the same height.

import { $, app, H, icon, isEmbedded, isPhone } from "./dom.js";
import { Motion, Spring } from "./motion.js";
import { Sheets } from "./sheets.js";

export const FIELD = "input:not([type=range]):not([type=checkbox]),textarea,[contenteditable=true]";

export const Kbd = {
  /** How much of the screen it covers now, and when it is up. */
  h: 0,
  full: 336,
  node: $("#kbd"),
  field: null,
  /** A tool panel shown in its place, and what to run when that leaves. */
  pan: null,
  gone: null,
  init() {
    const row = (s) => [...s].map((c) => `<button data-k="${c}">${c}</button>`).join("");
    this.node.innerHTML = `<div class="k-keys" aria-hidden="true"><div class="k-sug"><span>好的</span><span>收到</span><span>谢谢</span><span>周五</span><span>没问题</span></div>
      <div class="k-r">${row("qwertyuiop")}</div><div class="k-r k-m">${row("asdfghjkl")}</div>
      <div class="k-r"><button class="k-x">${icon("arrow-big-up")}</button>${row("zxcvbnm")}<button class="k-x" data-k="del">${icon("delete")}</button></div>
      <div class="k-r"><button class="k-x k-w">123</button><button class="k-sp" data-k=" ">空格</button><button class="k-x k-w" data-k="ret">换行</button></div>
      <div class="k-b">${icon("globe")}${icon("mic")}</div></div>`;
    this.sp = new Spring((h) => this.apply(h), 0);
    // On a touch screen inside the main page the drawn keyboard is the only one.
    if (isEmbedded && matchMedia("(pointer: coarse)").matches) {
      app.addEventListener("pointerdown", (e) => e.target.closest(FIELD)?.setAttribute("inputmode", "none"), true);
    }

    const fit = () => {
      if (isPhone()) return;
      const low = H() < 740;
      this.full = low ? 268 : 336;
      this.node.classList.toggle("low", low);
      if (this.sp.target) this.sp.to(this.full);
    };
    fit();
    addEventListener("resize", fit);
    const put = (s) => document.execCommand("insertText", false, s);
    this.node.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      const w = e.target.closest(".k-sug span");
      if (w) return put(w.textContent);
      const k = e.target.closest("[data-k]")?.dataset.k;
      if (!k) return;
      if (k === "del") document.execCommand("delete");
      else if (k === "ret") {
        if (this.field?.matches("[contenteditable=true],textarea")) put("\n");
        else this.field?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      } else put(k);
    });
    this.node.addEventListener("mousedown", (e) => e.preventDefault());
    app.addEventListener("focusin", (e) => {
      if (e.target.matches(FIELD)) {
        this.field = e.target;
        if (e.target.dataset.pane === undefined) this.show();
      }
    });
    app.addEventListener("focusout", () =>
      setTimeout(() => {
        const a = document.activeElement;
        if (!a || !a.matches?.(FIELD)) this.hide(true);
      }, 40),
    );

    let at = null;
    app.addEventListener(
      "touchstart",
      (e) => {
        const t = e.touches[0];
        at = [t.clientX, t.clientY];
      },
      { passive: true },
    );
    app.addEventListener(
      "touchend",
      (e) => {
        const t = e.changedTouches[0];
        const f = isPhone() && e.target.closest?.(FIELD);
        if (f && at && Math.hypot(t.clientX - at[0], t.clientY - at[1]) < 10 && f !== document.activeElement)
          this.take(f);
      },
      { passive: true },
    );
    const pin = () => isPhone() && (scrollY || visualViewport.offsetTop) && scrollTo(0, 0);
    addEventListener("scroll", pin);
    window.visualViewport?.addEventListener("scroll", pin);
    if (window.visualViewport)
      visualViewport.addEventListener("resize", () => {
        if (!isPhone()) return;
        const h = this.sys();
        if (h > 200) {
          this.full = h;
          this.node.style.height = h + "px";
          if (this.pan && !this.gone) {
            clearTimeout(this.tm);
            this.tm = setTimeout(() => this.pan && !this.gone && this.swap(), 340);
          }
        }
        if (!this.pan) this.sp.set(h);
      });
  },

  /** Puts the cursor in a field, inside the tap so that a real phone brings up its keyboard. */
  take(f, then) {
    const old = document.activeElement;
    const go = () => {
      f.focus({ preventScroll: true });
      then?.();
    };
    go();
    if (!isPhone() || old === f || !old?.matches?.(FIELD)) return;
    // Safari can hand focus back to the old field right after a tap; take it again.
    const h = (e) => {
      if (e.target !== old) return;
      e.stopImmediatePropagation();
      done();
      setTimeout(go);
    };
    const done = () => app.removeEventListener("focusin", h, true);
    app.addEventListener("focusin", h, true);
    setTimeout(done, 150);
  },

  /** Height of the phone's own keyboard. */
  sys: () => Math.max(0, Math.round(H() - (window.visualViewport?.height ?? H()))),
  show(pane) {
    if (isPhone() && !pane) {
      if (this.pan) {
        this.left();
        clearTimeout(this.tm);
        this.tm = setTimeout(() => {
          if (this.pan && !this.gone) this.sp.to(this.sys(), { response: 0.34, done: () => this.swap() });
        }, 600);
      }
      return;
    }
    if (this.pan && !pane) this.swap();
    this.sp.to(this.full, { response: 0.38 });
  },
  hide(fromBlur) {
    if (!fromBlur) {
      const a = document.activeElement;
      if (a && app.contains(a) && a.matches(FIELD)) a.blur();
    }
    this.left();
    if ((!isPhone() || this.pan) && this.sp && this.sp.target !== 0)
      this.sp.to(0, { response: 0.34, done: () => this.pan && this.swap() });
  },

  left() {
    const g = this.gone;
    this.gone = null;
    g?.();
  },

  /** Trades the keys for a tool panel of the same height, or back; the cursor stays where it is. */
  swap(pane, { dir = 0, gone } = {}) {
    const old = this.pan;
    const up = this.h > 40;
    const at = (x, y) => (Motion.reduced ? "none" : `translate(${x}px,${y}px)`);
    const t = (ms) => ({ duration: ms, easing: "cubic-bezier(.22,1,.36,1)" });
    this.left();
    this.pan = pane || null;
    this.gone = gone || null;
    this.node.classList.toggle("pan", !!pane);
    if (old) {
      old.style.pointerEvents = "none";
      if (!up) old.remove();
      else
        old.animate(
          [
            { opacity: 1, transform: "none" },
            { opacity: 0, transform: at(-dir * 24, 0) },
          ],
          { ...t(170), fill: "forwards" },
        ).onfinish = () => old.remove();
    }
    if (pane) {
      this.node.append(pane);
      if (up)
        pane.animate(
          [
            { opacity: 0, transform: at(dir * 24, dir ? 0 : 14) },
            { opacity: 1, transform: "none" },
          ],
          t(300),
        );
    }
  },
  apply(h) {
    this.h = h;
    app.style.setProperty("--kb", h + "px");
    app.classList.toggle("typing", h > 40);
    this.node.style.transform = `translate3d(0,${this.full - h}px,0)`;
    for (const s of Sheets) if (!s.tall && !s.closing) s.layout(s.sp.x);
  },
};
