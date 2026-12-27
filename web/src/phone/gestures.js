// Drags, long presses, and a mouse and trackpad that work like a finger.

import { app, isPhone } from "./dom.js";
import { Motion } from "./motion.js";

/** How large the phone is drawn on the page; pointer positions are divided by it. */
export const Stage = { scale: 1 };
export const pt = (e) => {
  const r = app.getBoundingClientRect();
  return { x: (e.clientX - r.left) / Stage.scale, y: (e.clientY - r.top) / Stage.scale };
};
export const rectOf = (n) => {
  const a = app.getBoundingClientRect();
  const r = n.getBoundingClientRect();
  const k = Stage.scale;
  return { x: (r.left - a.left) / k, y: (r.top - a.top) / k, w: r.width / k, h: r.height / k };
};

/** One finger belongs to one gesture. */
export const Arena = {
  own: new Map(),
  claim(id, g) {
    if (this.own.has(id)) return this.own.get(id) === g;
    this.own.set(id, g);
    return true;
  },
  taken(id, g) {
    return this.own.has(id) && this.own.get(id) !== g;
  },
};

/** The click that ends a drag or a long press is not a click. */
export const Mute = {
  until: 0,
  for(ms) {
    this.until = performance.now() + ms;
  },
};
const letGo = (e) => setTimeout(() => Arena.own.delete(e.pointerId), 0);
addEventListener(
  "pointerdown",
  (e) => {
    Arena.own.delete(e.pointerId);
    Mute.until = 0;
  },
  true,
);
addEventListener("pointerup", letGo);
addEventListener("pointercancel", letGo);
// Chrome can take a finger close to the edge of the glass for one beside it; hand it back to what it touches.
addEventListener(
  "pointerdown",
  (e) => {
    if (e.pointerType !== "touch" || !e.isTrusted || app.contains(e.target)) return;
    const node = document.elementFromPoint(e.clientX, e.clientY);
    if (!node || !app.contains(node)) return;
    e.stopPropagation();
    node.dispatchEvent(new PointerEvent(e.type, e));
  },
  true,
);
addEventListener(
  "click",
  (e) => {
    if (performance.now() >= Mute.until) return;
    e.stopPropagation();
    e.preventDefault();
    Mute.until = 0;
  },
  true,
);
// Lets :active work on touch screens.
document.addEventListener("touchstart", () => {}, { passive: true });

/** A drag: finds its direction first, then follows the finger exactly and hands over its speed. */
export function pan(node, o) {
  node.addEventListener("pointerdown", (e) => {
    if (e.button > 0 || !e.isPrimary || (o.when && !o.when(e))) return;
    const p0 = pt(e);
    const g = {
      id: e.pointerId,
      type: e.pointerType,
      x0: p0.x,
      y0: p0.y,
      x: p0.x,
      y: p0.y,
      dx: 0,
      dy: 0,
      vx: 0,
      vy: 0,
      on: false,
      target: e.target,
    };
    const trail = [[performance.now(), p0.x, p0.y]];
    const speed = () => {
      const now = performance.now();
      while (trail.length > 2 && now - trail[0][0] > 90) trail.shift();
      const a = trail[0];
      const b = trail[trail.length - 1];
      const dt = Math.max(8, now - a[0]);
      g.vx = ((b[1] - a[1]) / dt) * 1000;
      g.vy = ((b[2] - a[2]) / dt) * 1000;
    };
    const move = (ev) => {
      if (ev.pointerId !== g.id) return;
      const p = pt(ev);
      g.x = p.x;
      g.y = p.y;
      trail.push([performance.now(), p.x, p.y]);
      if (trail.length > 12) trail.shift();
      let dx = p.x - g.x0;
      let dy = p.y - g.y0;
      if (!g.on) {
        if (Arena.taken(g.id, g)) return off();
        if (Math.max(Math.abs(dx), Math.abs(dy)) < (o.slop ?? 9)) return;
        const flat = Math.abs(dx) > Math.abs(dy) * 1.05;
        if ((o.axis === "x" && !flat) || (o.axis === "y" && flat)) return off();
        if (o.accept && !o.accept(dx, dy, g)) return off();
        if (!Arena.claim(g.id, g)) return off();
        g.on = true;
        g.x0 = p.x;
        g.y0 = p.y;
        dx = dy = 0;
        o.start?.(g);
      }
      g.dx = dx;
      g.dy = dy;
      o.move?.(g, ev);
    };
    const finish = (ev, cancelled) => {
      if (ev.pointerId !== g.id) return;
      off();
      if (!g.on) return;
      Mute.for(60);
      speed();
      if (cancelled) g.vx = g.vy = 0;
      o.end?.(g, cancelled);
    };
    const up = (ev) => finish(ev, false);
    const cancel = (ev) => finish(ev, true);
    const off = () => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
      removeEventListener("pointercancel", cancel);
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
    addEventListener("pointercancel", cancel);
  });
}

/** One movement of two fingers belongs to one thing, like a finger does. What the trackpad still sends after
    that thing is done belongs to nobody; a new movement begins after a short pause. */
const Wheel = {
  last: 0,
  by: null,
  own(by) {
    this.by = by;
  },
};
addEventListener(
  "wheel",
  (e) => {
    if (e.timeStamp - Wheel.last > 110) Wheel.by = null;
    Wheel.last = e.timeStamp;
    if (!Wheel.by && Math.abs(e.deltaY) > 2 && Math.abs(e.deltaY) > Math.abs(e.deltaX)) Wheel.by = "scroll";
  },
  { capture: true, passive: true },
);

/** Two fingers going sideways on a trackpad do what one finger does on the glass. `move` can return
    false to end it early. */
export function sideways(node, o) {
  const me = {};
  let g = null;
  let timer = 0;
  const end = () => {
    clearTimeout(timer);
    const was = g;
    g = null;
    if (was) o.end(was, false);
  };
  node.addEventListener(
    "wheel",
    (e) => {
      if (!g) {
        if (Wheel.by) return Wheel.by === me && e.preventDefault();
        if (Math.abs(e.deltaX) < 2 || Math.abs(e.deltaX) < Math.abs(e.deltaY) * 1.4 || (o.when && !o.when(e))) return;
        if (o.accept && !o.accept(-e.deltaX, 0, { target: e.target })) return;
        g = { type: "wheel", target: e.target, x: pt(e).x, y: pt(e).y, dx: 0, dy: 0, vx: 0, vy: 0 };
        Wheel.own(me);
        o.start(g);
      }
      e.preventDefault();
      g.dx -= e.deltaX;
      if (o.move(g, e) === false) return end();
      clearTimeout(timer);
      timer = setTimeout(end, 90);
    },
    { passive: false },
  );
}

/** A long press. The right mouse button does the same, at once. */
export function hold(node, sel, fn, ms = 400) {
  let stop = null;
  node.addEventListener("pointerdown", (e) => {
    const t = e.target.closest(sel);
    if (!t || e.button > 0 || e.ctrlKey || !e.isPrimary) return;
    const p = pt(e);
    const move = (ev) => {
      const q = pt(ev);
      if (Math.hypot(q.x - p.x, q.y - p.y) > 9) off();
    };
    const off = () => {
      clearTimeout(timer);
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", off);
      removeEventListener("pointercancel", off);
    };
    stop = off;
    const timer = setTimeout(() => {
      off();
      if (Arena.taken(e.pointerId)) return;
      Arena.claim(e.pointerId, "hold");
      Mute.until = Infinity;
      const free = () => {
        Mute.for(60);
        removeEventListener("pointerup", free, true);
        removeEventListener("pointercancel", free, true);
      };
      addEventListener("pointerup", free, true);
      addEventListener("pointercancel", free, true);
      Haptic.tap();
      fn(t, e);
    }, ms);
    addEventListener("pointermove", move);
    addEventListener("pointerup", off);
    addEventListener("pointercancel", off);
  });
  node.addEventListener("contextmenu", (e) => {
    const t = e.target.closest(sel);
    if (!t) return;
    e.preventDefault();
    if (e.pointerType === "touch") return;
    stop?.();
    fn(t, e);
  });
}

/** Lets the mouse drag a scrolling area, with the same glide as a finger. */
export function mouseScroll(sc) {
  if (sc._mouse) return;
  sc._mouse = true;
  const horiz = sc.classList.contains("cats") || sc.dataset.scroll === "x";
  let x0 = 0;
  let y0 = 0;
  let raf = 0;
  const stop = () => cancelAnimationFrame(raf);
  sc.addEventListener("pointerdown", stop);
  sc.addEventListener("wheel", stop, { passive: true });
  if (horiz) {
    // A wheel that only goes up and down still moves a strip that lies on its side.
    sc.addEventListener(
      "wheel",
      (e) => {
        if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
        const at = sc.scrollLeft;
        sc.scrollLeft += e.deltaY;
        if (sc.scrollLeft !== at) e.preventDefault();
      },
      { passive: false },
    );
  }
  pan(sc, {
    axis: horiz ? "x" : "y",
    when: (e) => e.pointerType === "mouse" && !e.target.closest("input,textarea,[contenteditable=true],.nodrag"),
    accept: (dx, dy) => horiz || !(sc._pull && sc.scrollTop <= 0 && dy > 0),
    start: () => {
      y0 = sc.scrollTop;
      x0 = sc.scrollLeft;
    },
    move: (g) => {
      if (horiz) sc.scrollLeft = x0 - g.dx;
      else sc.scrollTop = y0 - g.dy;
    },
    end: (g) => {
      let v = horiz ? -g.vx : -g.vy;
      let last = performance.now();
      const glide = (now) => {
        const dt = Math.min(32, now - last);
        last = now;
        if (horiz) sc.scrollLeft += (v * dt) / 1000;
        else sc.scrollTop += (v * dt) / 1000;
        v *= Math.pow(0.998, dt);
        if (Math.abs(v) > 14) raf = requestAnimationFrame(glide);
      };
      if (!Motion.reduced) raf = requestAnimationFrame(glide);
    },
  });
}

/** Phones that can answer a touch with a small knock. */
const buzz = (p) => {
  if (isPhone() && navigator.userActivation?.hasBeenActive) navigator.vibrate?.(p);
};
export const Haptic = { tap: () => buzz(8), tick: () => buzz(4), ok: () => buzz([8, 40, 10]) };
