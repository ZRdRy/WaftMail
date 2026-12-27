// Photos and attached files, full screen.

import { Photos } from "./data.zh.js";
import { $, $$, clamp, el, esc, H, icon, mix, W } from "./dom.js";
import { Focus } from "./focus.js";
import { Haptic, mouseScroll, pan, rectOf, sideways } from "./gestures.js";
import { barLight } from "./look.js";
import { project, rubber, Spring } from "./motion.js";
import { scene } from "./scenes.js";

/** Something that grows out of its thumbnail to fill the screen and can be thrown back down. */
function zoomView({ from, cls, html, dark, init }) {
  const l = el(`<div class="layer zoom-layer ${cls}"><div class="zv">${html}</div></div>`);
  $("#over").append(l);
  const v = $(".zv", l);
  const w = W();
  const h = H();
  let k = 0;
  let dy = 0;
  let dx = 0;
  const draw = () => {
    const r = from?.isConnected ? rectOf(from) : { x: w / 2 - 40, y: h / 2, w: 80, h: 60 };
    const s = mix(Math.max(0.12, r.w / w), 1, k) * (1 - clamp(dy / 1600, 0, 0.3));
    v.style.transform = `translate3d(${mix(r.x + r.w / 2 - w / 2, 0, k) + dx}px,${mix(r.y + r.h / 2 - h / 2, 0, k) + dy}px,0) scale(${s})`;
    v.style.clipPath = `inset(${mix(clamp(50 - (r.h / r.w) * (w / h) * 50, 0, 46), 0, k)}% 0 round ${mix(40, dy ? 40 : 0, k)}px)`;
    v.style.opacity = clamp(k * 2.4, 0, 1);
    l.style.setProperty("--bg", clamp(k - dy / 460, 0, 1));
  };
  const sp = new Spring((x) => ((k = x), draw()), 0, 0.002);
  const sd = new Spring((x) => ((dy = x), draw()));
  const sx = new Spring((x) => ((dx = x), draw()));
  if (from) from.style.opacity = 0;
  if (dark) barLight(true);
  const close = (vy = 0) => {
    l.style.pointerEvents = "none";
    if (dark) barLight(false);
    Focus.back(l);
    sd.to(0, { v: vy, response: 0.34 });
    sx.to(0, { response: 0.34 });
    sp.to(0, {
      response: 0.34,
      done: () => {
        if (from) from.style.opacity = "";
        l.remove();
      },
    });
  };
  sp.set(0).to(1, { response: 0.4, damping: 0.9 });
  pan(v, {
    axis: "y",
    when: (e) => !e.target.closest(".nodrag"),
    accept: (x, y, g) => {
      const s = g.target.closest(".zs");
      return y > 0 && (!s || s.scrollTop <= 0);
    },
    start: () => sp.halt(),
    move: (g) => {
      sd.set(Math.max(-30, g.dy));
      sx.set(g.dx * 0.6);
    },
    end: (g) =>
      sd.x + project(g.vy, 0.99) > 170 ? close(g.vy) : (sd.to(0, { v: g.vy, damping: 0.84 }), sx.to(0), sp.to(1)),
  });
  const zs = $(".zs", l);
  if (zs) {
    let y0 = 0;
    zs.addEventListener("touchstart", (e) => (y0 = e.touches[0].clientY), { passive: true });
    zs.addEventListener(
      "touchmove",
      (e) => {
        if (zs.scrollTop <= 0 && e.touches[0].clientY > y0 && e.cancelable) e.preventDefault();
      },
      { passive: false },
    );
    zs._pull = true;
    mouseScroll(zs);
  }
  $$("[data-x]", l).forEach((b) => (b.onclick = () => close()));
  init?.(l, close);
  l._close = () => close();
  Focus.into(l);
}

const pdfPages = `<div class="pdf"><h2>评审方案 v3</h2><p>远山工作室 · 2026年12月22日</p><h3>一、目标</h3><p>让第一次打开的人，在两分钟内完成一件真正的事。</p><h3>二、范围</h3><ul><li>首次使用流程</li><li>搜索与筛选</li><li>离线可用</li></ul><div class="pd-n">1 / 3</div></div><div class="pdf"><h3>三、用户访谈结论</h3><p>五位受访者中，四位在第二步停下来：他们不确定数据会不会丢。</p><div class="pd-q">“我不是不会用，我是怕按错。”</div><p>因此本版把所有不可逆的操作都改成了可撤销。</p><div class="pd-n">2 / 3</div></div><div class="pdf"><h3>四、时间线<em>已更新</em></h3><div class="gantt">${[
  ["设计定稿", 0, 26, "#2563eb"],
  ["开发", 18, 46, "#16a34a"],
  ["灰度第一批", 58, 14, "#f59e0b"],
  ["灰度第二批", 70, 12, "#f59e0b"],
  ["全量发布", 90, 10, "#e5484d"],
]
  .map(([n, a, b, c]) => `<div><span>${n}</span><i style="left:${a}%;width:${b}%;background:${c}"></i></div>`)
  .join("")}</div><p>第二批灰度比 v2 推迟三天，发布日期不变。</p><div class="pd-n">3 / 3</div></div>`;

const plainDoc = (a) =>
  a.k === "xls"
    ? `<div class="pdf sheet-doc"><table>${[
        ["阶段", "开始", "结束", "负责"],
        ["设计", "1月5日", "1月16日", "苏黎"],
        ["开发", "1月12日", "2月6日", "周宁"],
        ["灰度", "2月9日", "2月20日", "小林"],
        ["发布", "2月24日", "", "林晓雯"],
      ]
        .map((r, i) => `<tr>${r.map((c) => (i ? `<td>${c}</td>` : `<th>${c}</th>`)).join("")}</tr>`)
        .join("")}</table></div>`
    : `<div class="pdf inv"><h2>电子发票</h2><table class="em-kv"><tr><td>购买方</td><td>远山工作室</td></tr><tr><td>项目</td><td>设计服务</td></tr><tr><td>金额</td><td>${a.sum || "—"}</td></tr><tr><td>税率</td><td>${a.tax || "—"}</td></tr></table><div class="pd-n">1 / 1</div></div>`;

export const quickLook = (from, a) =>
  zoomView({
    from,
    cls: "ql",
    html: `<div class="ql-bar"><button class="gbtn glass" data-x aria-label="关闭">${icon("x")}</button><div><b class="ell">${esc(a.n)}</b><small>${a.s}</small></div><button class="gbtn glass" data-act="share" aria-label="共享">${icon("share")}</button></div><div class="zs">${a.doc === "proposal" ? pdfPages : plainDoc(a)}</div>`,
  });

export function photoView(from, i) {
  zoomView({
    from,
    cls: "pv",
    dark: true,
    html: `<div class="pv-track">${Photos.map((p, k) => `<div class="pv-i" role="img" aria-label="${p[0]}">${scene(k)}</div>`).join("")}</div><div class="pv-top"><button class="gbtn glass" data-x aria-label="关闭">${icon("x")}</button><span></span><button class="gbtn glass" data-act="share" aria-label="共享">${icon("share")}</button></div><div class="pv-cap"></div>`,
    init(l) {
      const tr = $(".pv-track", l);
      const w = W();
      const cap = () => {
        $(".pv-cap", l).innerHTML = `<b>${Photos[i][0]}</b><span>${Photos[i][1]} · ${i + 1} / ${Photos.length}</span>`;
      };
      let x0 = 0;
      const sp = new Spring((x) => {
        tr.style.transform = `translate3d(${x}px,0,0)`;
      }, 0).set(-i * (w + 16));
      cap();
      const drag = {
        axis: "x",
        start: () => {
          sp.halt();
          x0 = sp.x;
        },
        move: (g) => {
          let x = x0 + g.dx;
          const min = -(Photos.length - 1) * (w + 16);
          if (x > 0) x = rubber(x, w);
          if (x < min) x = min + rubber(x - min, w);
          sp.set(x);
        },
        end: (g) => {
          const t = clamp(
            Math.round(-(sp.x + clamp(project(g.vx, 0.99), -w * 0.6, w * 0.6)) / (w + 16)),
            Math.max(0, i - 1),
            Math.min(Photos.length - 1, i + 1),
          );
          if (t !== i) Haptic.tick();
          i = t;
          sp.to(-i * (w + 16), { v: g.vx, response: 0.34 });
          cap();
        },
      };
      pan(l, drag);
      sideways(l, drag);
      l.addEventListener("keydown", (e) => {
        const d = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
        if (!d || !Photos[i + d]) return;
        i += d;
        sp.to(-i * (w + 16), { response: 0.34 });
        cap();
      });
    },
  });
}
