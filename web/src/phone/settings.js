// Draws the settings pages and answers what is pressed on them.

import { Acts } from "./acts.js";
import { Compose } from "./compose.js";
import { $, $$, app, avatar, esc, icon } from "./dom.js";
import { Haptic } from "./gestures.js";
import { APP_ICON, logo } from "./logos.js";
import { Theme } from "./look.js";
import { SwipeKinds } from "./mail.js";
import { Bus, Prefs } from "./mailbox.js";
import { ask, Menu } from "./menu.js";
import { Toast } from "./notices.js";
import { backBtn, Nav, Page } from "./pages.js";
import { Pages, say } from "./settings-pages.js";
import { Sheet, sheetHead } from "./sheets.js";

const Spoken = [
  ["zh", "简体中文"],
  ["en", "English"],
];
const lang = () => document.documentElement.lang.slice(0, 2);

const optOf = (o) => (Array.isArray(o) ? o : [o, o]);

function rowSet(r, i) {
  const go = `<span class="go">${icon("chevron-right")}</span>`;
  const sub = r.sub ? `<small>${r.sub}</small>` : "";
  switch (r.t) {
    case "nav":
      return `<button class="cell ${r.i ? "ic" : ""}" data-r="${i}">${r.i ? `<span class="ci" style="--c:${r.c}">${icon(r.i)}</span>` : ""}<span class="tx">${r.n}</span><span class="val ell">${r.val}</span>${go}</button>`;
    case "sw":
      return `<div class="cell"><span class="tx">${r.n}${sub}</span><button class="sw ${Prefs[r.k] ? "on" : ""}" role="switch" aria-checked="${!!Prefs[r.k]}" aria-label="${r.n}" data-r="${i}"></button></div>`;
    case "pick":
      return `<button class="cell" data-r="${i}"><span class="tx">${r.n}${sub}</span><span class="val ell">${(r.opts.map(optOf).find((o) => o[0] === Prefs[r.k]) || [0, Prefs[r.k]])[1]}</span><span class="go" style="font-size:15px">${icon("chevrons-up-down")}</span></button>`;
    case "lang":
      return `<button class="cell" data-r="${i}"><span class="tx">${r.n}</span><span class="val ell">${Spoken.find((x) => x[0] === lang())[1]}</span><span class="go" style="font-size:15px">${icon("chevrons-up-down")}</span></button>`;
    case "radio":
      return `<button class="cell" data-r="${i}"><span class="tx">${r.n}${sub}</span>${Prefs[r.k] === r.v ? `<span class="tick">${icon("check")}</span>` : ""}</button>`;
    case "seg":
      return `<div class="cell"><div class="seg" style="flex:1">${r.opts
        .map(optOf)
        .map(
          ([v, n]) =>
            `<button data-r="${i}" data-v="${v}" class="${String(Prefs[r.k]) === String(v) ? "on" : ""}">${n}</button>`,
        )
        .join("")}</div></div>`;
    case "btn":
      return `<button class="cell ${r.kind}" data-r="${i}">${r.i ? `<span class="gi">${icon(r.i)}</span>` : ""}<span class="tx">${r.n}</span></button>`;
    case "two":
      return `<button class="cell" data-r="${i}"><span class="tx">${esc(r.n)}<small>${esc(r.sub)}</small></span>${r.on ? `<span class="tick">${icon("check")}</span>` : ""}${go}</button>`;
    case "txt":
      return `<div class="cell"><span class="tx">${r.n}</span><span class="val ${r.mono ? "mono" : ""}">${r.val}</span></div>`;
    case "in":
      return `<div class="cell"><label>${r.n}</label><input data-r="${i}" aria-label="${r.n}" ${r.pw ? 'type="password" autocomplete="new-password"' : 'autocomplete="off"'} value="${esc(r.v || "")}" placeholder="${r.ph || ""}"></div>`;
    case "area":
      return `<div class="cell"><textarea data-r="${i}" rows="2" aria-label="${r.ph || "提取规则"}" placeholder="${r.ph || ""}">${esc(r.v || "")}</textarea></div>`;
    case "acct":
      return `<button class="cell ic" data-r="${i}"><span class="pi" ${logo(r.a.kind)}></span><span class="tx">${r.a.name}<small class="${r.a.bad ? "bad" : ""}">${r.a.bad || r.a.email}</small></span>${go}</button>`;
    case "person":
      return `<div class="cell">${avatar(r.c.name, r.c.email, "s")}<span class="tx">${r.c.name}<small>${r.c.email}</small></span><button class="link" style="font-size:20px" data-r="${i}" aria-label="写信">${icon("square-pen")}</button></div>`;
    case "head":
      return `<div class="a-head"><span class="pi" ${logo(r.a.kind)}></span><b>${r.a.email}</b><small>${r.a.label} · ${r.a.proto}</small></div>`;
    case "looks":
      return `<div class="looks">${[
        ["auto", "跟随系统"],
        ["light", "浅色"],
        ["dark", "深色"],
      ]
        .map(
          ([k, n]) =>
            `<button data-look="${k}" class="${Theme.mode === k ? "on" : ""}"><span class="lk ${k}"><i></i><i></i><i></i></span>${n}<em>${icon("check")}</em></button>`,
        )
        .join("")}</div>`;
    case "dens":
      return `<div class="looks two">${[
        ["cozy", "舒适"],
        ["compact", "紧凑"],
      ]
        .map(
          ([k, n]) =>
            `<button data-den="${k}" class="${Prefs.density === k ? "on" : ""}"><span class="dn ${k}">${(k === "cozy" ? [1, 2, 3] : [1, 2, 3, 4, 5]).map(() => "<i><u></u><u></u></i>").join("")}</span>${n}<em>${icon("check")}</em></button>`,
        )
        .join("")}</div>`;
    case "size":
      return `<div class="size-r"><p style="font-size:${17 * Prefs.size}px">天气预报说周六放晴，早上七点出发怎么样？</p><div class="sz"><span>小</span><div class="szt nodrag">${[0.9, 1, 1.1, 1.25].map((v) => `<button data-sz="${v}" class="${Prefs.size === v ? "on" : ""}" aria-label="${Math.round(v * 100)}%"></button>`).join("")}</div><span>大</span></div></div>`;
    case "swipes":
      return `<div class="sws">${[
        ["L", [Prefs.swipeL1, Prefs.swipeL2]],
        ["R", [Prefs.swipeR1, Prefs.swipeR2]],
      ]
        .map(
          ([s, ks]) =>
            `<div class="swd ${s}"><span class="swr"><i></i><u></u><u></u></span>${ks.map((k) => `<b class="act ${SwipeKinds[k].cls}">${icon(SwipeKinds[k].icon)}</b>`).join("")}</div>`,
        )
        .join("")}</div>`;
    case "about":
      return `<div class="a-head"><img src="${APP_ICON}" alt="" width="76" height="76"><b>Waft</b><small>让邮件轻一点</small><small>版本 1.0</small></div>`;
  }
  return "";
}

function settingsPage(key) {
  const [k, arg] = key.split(":");
  let rows = [];
  const page = new Page({
    name: `set:${key}`,
    title: Pages[k](arg).title,
    cls: "grouped set",
    big: k === "root",
    bar: `${backBtn()}<span class="sp"></span><span class="s-r"></span>`,
    body: `${k === "root" ? `<div class="big"><h1>设置</h1></div>` : ""}${Pages[k](arg).find ? `<label class="searchpill set-f">${icon("search")}<input type="search" placeholder="${Pages[k](arg).find}" aria-label="${Pages[k](arg).find}" autocapitalize="off" autocomplete="off" spellcheck="false"></label>` : ""}<div class="set-b"></div>`,
    init(n, p) {
      p.refresh = () => {
        const d = Pages[k](arg);
        rows = [];
        $(".s-r", n).innerHTML = d.right || "";
        const f = document.activeElement;
        if (f && f.matches(".set-b input,.set-b textarea") && n.contains(f)) return;
        const q = $(".set-f input", n)?.value.trim().toLowerCase();
        if (q) d.groups = [{ rows: d.groups[0].rows.filter((r) => (r.c.name + r.c.email).toLowerCase().includes(q)) }];
        if (q && !d.groups[0].rows.length) d.groups = [{ f: "没有找到这个人", rows: [] }];
        $(".set-b", n).innerHTML = d.groups
          .map(
            (g) =>
              `<div class="grp">${g.h ? `<h3>${g.h}</h3>` : ""}<div class="cell-list">${g.rows
                .map((r) => {
                  rows.push(r);
                  return rowSet(r, rows.length - 1);
                })
                .join("")}</div>${g.f ? `<p class="foot">${g.f}</p>` : ""}</div>`,
          )
          .join("");
      };
      const set = (r, v) => {
        Prefs[r.k] = v;
        Haptic.tick();
        Bus.emit();
      };
      n.addEventListener("click", (e) => {
        const l = e.target.closest("[data-look]");
        const den = e.target.closest("[data-den]");
        const sz = e.target.closest("[data-sz]");
        if (l) {
          Theme.set(l.dataset.look);
          return p.refresh();
        }
        if (den) {
          Prefs.density = den.dataset.den;
          Bus.emit();
          return p.refresh();
        }
        if (sz) {
          Prefs.size = +sz.dataset.sz;
          app.style.setProperty("--fs", Prefs.size);
          Haptic.tick();
          return p.refresh();
        }
        const b = e.target.closest("[data-r]");
        if (!b) return;
        const r = rows[b.dataset.r];
        if (r.t === "nav") Nav.push(settingsPage(r.to));
        if (r.t === "acct") Nav.push(settingsPage("acct:" + r.a.id));
        if (r.t === "sw") {
          set(r, !Prefs[r.k]);
          b.classList.toggle("on", Prefs[r.k]);
          b.setAttribute("aria-checked", !!Prefs[r.k]);
          if (["ai", "aiSort", "lock", "webdav", "icloud", "todoAuto", "notify"].includes(r.k))
            setTimeout(p.refresh, 260);
        }
        if (r.t === "pick")
          Menu.open(
            b,
            r.opts.map(optOf).map(([v, name]) => ({
              label: name,
              on: Prefs[r.k] === v,
              run: () => {
                set(r, v);
                p.refresh();
              },
            })),
            { w: 240 },
          );
        if (r.t === "lang")
          Menu.open(
            b,
            Spoken.map(([v, name]) => ({ label: name, on: v === lang(), run: () => window.waftTry.setLang(v) })),
            { w: 200 },
          );
        if (r.t === "radio") {
          set(r, r.v);
          p.refresh();
        }
        if (r.t === "seg") {
          set(r, r.opts.map(optOf).find((o) => String(o[0]) === b.dataset.v)[0]);
          $$("button", b.parentNode).forEach((x) => x.classList.toggle("on", x === b));
        }
        if (r.t === "btn" || r.t === "two") r.run && r.run();
        if (r.t === "person") Compose.open({ to: [{ name: r.c.name, email: r.c.email }] });
      });
      n.addEventListener("input", (e) => {
        if (e.target.closest(".set-f")) return p.refresh();
        const r = rows[e.target.dataset.r];
        r?.set && r.set(e.target.value);
      });
      p.refresh();
    },
    onShow: (n, p) => p.refresh(),
  });
  return page;
}

export function openSettings(key) {
  if (!key) return Nav.push(settingsPage("root"));
  if (Nav.top.name === "set:" + key) return;
  Nav.push(settingsPage(key));
}

export function presetSheet(q, list) {
  new Sheet({
    name: "preset",
    html: `${sheetHead(q ? q[0] : "新建", { right: `<button class="gbtn prom" data-ok aria-label="完成">${icon("check")}</button>` })}<div class="grp"><div class="cell-list"><div class="cell"><label>名称</label><input value="${esc(q?.[0] || "")}" placeholder="名称" aria-label="名称"></div><div class="cell"><textarea rows="3" placeholder="要 AI 怎么写" aria-label="要 AI 怎么写">${esc(q?.[1] || "")}</textarea></div></div></div>${q ? `<div class="s-foot"><button class="btn redtext" data-del>删除</button></div>` : ""}`,
    init(n, s) {
      n.addEventListener("click", (e) => {
        if (e.target.closest("[data-ok]")) {
          const v = [$("input", n).value.trim() || "未命名", $("textarea", n).value.trim()];
          if (q) q.splice(0, 2, ...v);
          else list.push(v);
          s.close();
          Nav.top.refresh?.();
        }
        if (e.target.closest("[data-del]")) {
          const i = list.indexOf(q);
          list.splice(i, 1);
          s.close();
          Nav.top.refresh?.();
          Toast.show(`已删除「${q[0]}」`, {
            icon: "trash-2",
            undo: () => {
              list.splice(i, 0, q);
              Nav.top.refresh?.();
            },
          });
        }
      });
    },
  });
}

Acts.csv = (b) =>
  Menu.open(b, [
    {
      label: "导入 CSV…",
      icon: "file-down",
      run: () =>
        ask({
          title: "导入 24 位联系人？",
          text: "另有 3 位重复、1 项无效，会自动跳过。",
          buttons: [{ label: "确认导入", kind: "prom", run: say("演示里不会真的导入", "users") }, { label: "取消" }],
        }),
    },
    { label: "导出 CSV…", icon: "share", run: say("在 App 里，联系人会存到“文件”", "download") },
  ]);

export function releaseNotes() {
  new Sheet({
    name: "notes",
    html: `${sheetHead("新版本带来了什么")}<div class="rn"><img src="${APP_ICON}" alt="" width="64" height="64">${[
      ["wind", "Waft 来到 iPhone", "桌面版的收信、写信、AI 和安全检查都在这里。"],
      ["hand", "左右滑就能处理", "归档、删除、稍后，都可以撤销。"],
      ["scan-face", "面容 ID 应用锁", "把手机借给别人时也放心。"],
    ]
      .map(([i, a, b]) => `<div>${icon(i)}<p><b>${a}</b>${b}</p></div>`)
      .join("")}</div><div class="s-foot"><button class="btn prom" data-act="sheet-close">知道了</button></div>`,
  });
}
