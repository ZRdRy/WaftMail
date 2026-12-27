// Menus that grow out of what was pressed, and questions.

import { $, $$, clamp, el, H, icon, mix, W } from "./dom.js";
import { Focus } from "./focus.js";
import { Haptic, Mute, rectOf } from "./gestures.js";
import { Kbd } from "./keyboard.js";
import { Spring } from "./motion.js";

export const Menu = {
  cur: null,
  html(items) {
    return items
      .map((it, i) => {
        if (it === "-") return "<hr>";
        if (it.head) return `<div class="m-head">${it.head}</div>`;
        if (it.row)
          return `<div class="m-row">${it.row.map((r, j) => `<button class="m-sq ${r.red ? "red" : ""}" role="menuitem" data-i="${i}.${j}">${icon(r.icon, r.fill ? "fill" : "")}<span>${r.label}</span></button>`).join("")}</div>`;
        const pic = it.dot
          ? `<i class="m-dot" style="background:${it.dot}"></i>`
          : it.icon
            ? icon(it.icon, it.fill ? "fill" : "")
            : "";
        return `<button class="m-item ${it.red ? "red" : ""}" ${it.on === undefined ? `role="menuitem"` : `role="menuitemradio" aria-checked="${!!it.on}"`} data-i="${i}" ${it.off ? "disabled" : ""}><span class="m-tick">${it.on ? icon("check") : ""}</span><span class="m-l">${pic}</span><span class="m-t">${it.label}${it.sub ? `<small>${it.sub}</small>` : ""}</span>${it.items ? icon("chevron-right", "m-go") : it.hint ? `<em>${it.hint}</em>` : ""}</button>`;
      })
      .join("");
  },

  /** How tall it will be. */
  measure(items, w = 256) {
    const m = el(
      `<div class="menu ${this.flags(items)}" style="width:${w}px;visibility:hidden">${this.html(items)}</div>`,
    );
    $("#over").append(m);
    const h = m.offsetHeight;
    m.remove();
    return Math.min(h, H() - 130);
  },
  flags(items) {
    return `${items.some((i) => i.on !== undefined) ? "ticks" : ""} ${items.some((i) => i.icon || i.dot) ? "pics" : ""}`;
  },
  open(anchor, items, { w = 264, point, below, cls = "", through, onClose, html } = {}) {
    this.close(true);
    const a = point ? { ...point, w: 0, h: 0 } : rectOf(anchor);
    // With the keyboard up, a menu stays above it.
    const h = H() - (Kbd.h > 40 && !Kbd.node.contains(anchor) ? Kbd.h : 0);
    const ww = W();
    const layer = el(
      `<div class="layer menu-layer"><div class="catch"></div><div class="menu ${cls} ${this.flags(items)}" role="menu" style="width:${w}px">${html ?? this.html(items)}</div></div>`,
    );
    $("#over").append(layer);
    const m = $(".menu", layer);
    m.style.maxHeight = h - 130 + "px";
    const mh = m.offsetHeight;
    const down = below || a.y + a.h / 2 < h * 0.52 || a.y < mh + 70;
    let x = a.x + a.w / 2 < ww / 2 ? a.x : a.x + a.w - w;
    x = clamp(x, 12, ww - w - 12);
    let y = down ? a.y + a.h + 8 : a.y - mh - 8;
    y = clamp(y, 56, h - mh - 30);
    m.style.left = x + "px";
    m.style.top = y + "px";
    m.style.transformOrigin = `${clamp(a.x + a.w / 2 - x, 20, w - 20)}px ${down ? -10 : mh + 10}px`;
    const sp = new Spring(
      (k) => {
        m.style.transform = `scale(${mix(0.28, 1, k)})`;
        m.style.opacity = clamp(k * 1.7, 0, 1);
      },
      0,
      0.002,
    );
    sp.set(0).to(1, { response: 0.32, damping: 0.86 });
    anchor?.classList?.add("menu-open");
    const inside = (e) => {
      const r = through?.getBoundingClientRect();
      return !!r && e.clientX > r.left && e.clientX < r.right && e.clientY > r.top && e.clientY < r.bottom;
    };
    $(".catch", layer).addEventListener("pointerdown", (e) => {
      if (inside(e)) return;
      Mute.for(400);
      this.close();
    });
    $(".catch", layer).addEventListener("click", (e) => inside(e) && through.onclick());
    m.addEventListener("click", (e) => {
      const b = e.target.closest("[data-i]");
      if (b) this.pick(b.dataset.i);
    });
    // The finger that opened the menu can slide straight onto an entry and let go there.
    let moved = false;
    const over = (e) => {
      const p = document.elementFromPoint(e.clientX, e.clientY)?.closest?.(".m-item,.m-sq");
      $$(".hot", m).forEach((n) => n !== p && n.classList.remove("hot"));
      if (p && m.contains(p) && !p.classList.contains("hot")) {
        p.classList.add("hot");
        Haptic.tick();
        moved = true;
      }
    };
    const rel = () => {
      const p = $(".hot", m);
      off();
      if (p && moved) this.pick(p.dataset.i);
    };
    const off = () => {
      removeEventListener("pointermove", over);
      removeEventListener("pointerup", rel);
      removeEventListener("pointercancel", off);
    };
    addEventListener("pointermove", over);
    addEventListener("pointerup", rel);
    addEventListener("pointercancel", off);
    this.cur = { layer, m, sp, items, anchor, off, onClose };
    layer._close = () => this.close();
    Focus.into(layer);
    return m;
  },
  /** One level down or up, in place. */
  swap(items) {
    const c = this.cur;
    c.items = items;
    c.m.innerHTML = this.html(items);
    c.m.className = `menu ${this.flags(items)}`;
    Focus.into(c.layer);
  },
  pick(key) {
    const c = this.cur;
    if (!c) return;
    const [i, j] = key.split(".");
    const it = j !== undefined ? c.items[i].row[j] : c.items[i];
    if (it.items) return this.swap([{ label: it.label, icon: "chevron-left", back: c.items }, "-", ...it.items]);
    if (it.back) return this.swap(it.back);
    this.close();
    it.run?.();
  },
  close(now) {
    const c = this.cur;
    if (!c) return;
    this.cur = null;
    c.off();
    c.anchor?.classList?.remove("menu-open");
    c.layer.style.pointerEvents = "none";
    c.onClose?.();
    if (!now) Focus.back(c.layer);
    if (now) return c.layer.remove();
    c.sp.to(0, { response: 0.22, done: () => c.layer.remove() });
  },
};

/** A question in the middle of the screen, only for what can't be undone. */
export function ask({ title, text = "", buttons }) {
  const l = el(
    `<div class="layer alert-layer"><div class="scrim"></div><div class="alert" role="alertdialog"><b>${title}</b>${text ? `<p>${text}</p>` : ""}<div class="a-btns">${buttons.map((b, i) => `<button class="btn ${b.kind || "soft"}" data-b="${i}">${b.label}</button>`).join("")}</div></div></div>`,
  );
  $("#over").append(l);
  const box = $(".alert", l);
  const sc = $(".scrim", l);
  const sp = new Spring(
    (k) => {
      box.style.transform = `scale(${mix(1.12, 1, k)})`;
      box.style.opacity = sc.style.opacity = clamp(k, 0, 1);
    },
    0,
    0.002,
  )
    .set(0)
    .to(1, { response: 0.3 });
  const choose = (b) => {
    l.style.pointerEvents = "none";
    sp.to(0, { response: 0.2, done: () => l.remove() });
    Focus.back(l);
    b?.run?.();
  };
  $$("[data-b]", l).forEach((n) => n.addEventListener("click", () => choose(buttons[n.dataset.b])));
  l._close = () => choose(buttons.find((b) => b.cancel));
  Focus.into(l);
}
