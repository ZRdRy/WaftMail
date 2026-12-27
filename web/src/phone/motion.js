// Springs. Any of them can be caught mid-way and goes on from where it is, as fast as it was moving.
// Damping 1 comes to rest without a bounce; whatever a finger throws uses about 0.8.

export const Motion = { reduced: matchMedia("(prefers-reduced-motion: reduce)").matches };
export const wait = (ms) => new Promise((r) => setTimeout(r, Motion.reduced ? Math.min(ms, 60) : ms));

const live = new Set();
let rafId = 0;
let rafLast = 0;

function frame(now) {
  const dt = Math.min(0.04, Math.max(0, (now - rafLast) / 1000));
  rafLast = now;
  for (const s of [...live]) s.step(dt);
  // Nothing runs once everything is at rest.
  rafId = live.size ? requestAnimationFrame(frame) : 0;
}

export class Spring {
  constructor(render, x = 0, eps = 0.3) {
    this.render = render;
    this.x = this.target = x;
    this.v = 0;
    this.eps = eps;
    this.done = null;
  }
  get moving() {
    return live.has(this);
  }
  halt() {
    live.delete(this);
    this.done = null;
    return this;
  }
  set(x) {
    this.halt();
    this.x = this.target = x;
    this.v = 0;
    this.render(x);
    return this;
  }
  to(target, { v, damping = 1, response = 0.36, done } = {}) {
    this.target = target;
    this.z = damping;
    this.w = (2 * Math.PI) / response;
    this.done = done || null;
    if (v !== undefined) this.v = v;
    if (Motion.reduced) return this.rest();
    if (!live.has(this)) {
      live.add(this);
      if (!rafId) {
        rafLast = performance.now();
        rafId = requestAnimationFrame(frame);
      }
    }
    return this;
  }
  rest() {
    const done = this.done;
    this.halt();
    this.x = this.target;
    this.v = 0;
    this.render(this.x);
    done?.();
    return this;
  }
  step(dt) {
    const { z, w } = this;
    const a = this.x - this.target;
    const b = this.v;
    if (z >= 1) {
      const c = b + w * a;
      const e = Math.exp(-w * dt);
      this.x = this.target + (a + c * dt) * e;
      this.v = (b - w * c * dt) * e;
    } else {
      const wd = w * Math.sqrt(1 - z * z);
      const e = Math.exp(-z * w * dt);
      const c = Math.cos(wd * dt);
      const s = Math.sin(wd * dt);
      const k = (b + z * w * a) / wd;
      this.x = this.target + e * (a * c + k * s);
      this.v = e * ((k * wd - z * w * a) * c - (a * wd + z * w * k) * s);
    }
    if (Math.abs(this.x - this.target) < this.eps && Math.abs(this.v) < this.eps * 24) this.rest();
    else this.render(this.x);
  }
}

/** Where a throw would come to rest, by the same law as scrolling. */
export const project = (v, d = 0.998) => ((v / 1000) * d) / (1 - d);
/** The further past its edge, the heavier it gets. */
export const rubber = (o, dim, c = 0.55) => (o * dim * c) / (dim + c * Math.abs(o));
