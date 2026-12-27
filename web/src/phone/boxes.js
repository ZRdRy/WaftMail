// The page with all mailboxes, boxes and folders, and the sheets for snoozing, moving and naming folders.

import { addMailbox, fixAccount } from "./accounts.js";
import { Acts } from "./acts.js";
import { dayGap, hm, NOW } from "./clock.js";
import { Accounts, Boxes, Labels } from "./data.zh.js";
import { dayName, futureTime } from "./dates.zh.js";
import { Dock } from "./dock.js";
import { $, $$, clamp, esc, icon, isPhone } from "./dom.js";
import { Haptic, hold, pan } from "./gestures.js";
import { composeMenu, listPage, Sky } from "./list.js";
import { logo } from "./logos.js";
import { Mail } from "./mail.js";
import { acct, Bus, countOf, label, Scope, thread, Threads, Todos } from "./mailbox.js";
import { ask, Menu } from "./menu.js";
import { project, Spring } from "./motion.js";
import { Toast } from "./notices.js";
import { Nav, Page } from "./pages.js";
import { Reader } from "./reader.js";
import { openSettings } from "./settings.js";
import { Sheet, sheetHead } from "./sheets.js";
import { todoPage } from "./todos.js";

export function snoozeSheet(ids, after) {
  const d = (day, h) => {
    const x = new Date(NOW);
    x.setDate(x.getDate() + day);
    x.setHours(h, 0, 0, 0);
    return x;
  };
  const wd = NOW.getDay();
  const opts = [
    ["1 小时后", "timer", new Date(+NOW + 36e5)],
    ["今晚", "moon", d(0, 20)],
    ["明天早上", "sun", d(1, 9)],
    ["本周六", "coffee", d((6 - wd + 7) % 7 || 7, 10)],
    ["下周一", "briefcase", d((8 - wd) % 7 || 7, 9)],
  ];
  let day = 1;
  let hour = 9;
  new Sheet({
    name: "snooze",
    cls: "snz",
    html: `${sheetHead("稍后处理")}<p class="s-lead">到时间会回到收件箱最上面，并提醒你。</p><div class="snz-g">${opts
      .map(
        ([n, i, t], k) =>
          `<button data-k="${k}">${icon(i)}<b>${n}</b><span class="num">${dayGap(t) > -2 ? hm(t) : futureTime(t)}</span></button>`,
      )
      .join("")}<button data-k="x">${icon("calendar-clock")}<b>选个时间</b><span>日期和钟点</span></button></div>
      <div class="snz-x" hidden><div class="wheels nodrag"><div class="wheel" data-w="d">${Array.from(
        { length: 21 },
        (_, i) => `<i>${dayName(d(i, 9))}</i>`,
      ).join(
        "",
      )}</div><div class="wheel" data-w="h">${Array.from({ length: 24 }, (_, i) => `<i class="num">${String(i).padStart(2, "0")}:00</i>`).join("")}</div></div><button class="btn prom" data-k="ok">确定</button></div>`,
    init(n, s) {
      n.addEventListener("click", (e) => {
        const k = e.target.closest("[data-k]")?.dataset.k;
        if (k === undefined) return;
        if (k === "x") {
          $(".snz-g", n).hidden = true;
          $(".s-lead", n).hidden = true;
          $(".snz-x", n).hidden = false;
          s.refit();
          $$(".wheel", n).forEach((w) => {
            w.scrollTop = 38 * (w.dataset.w === "d" ? day : hour);
            wheel(w, (i) => (w.dataset.w === "d" ? (day = i) : (hour = i)));
          });
          return;
        }
        const when = k === "ok" ? d(day, hour) : opts[k][2];
        if (when <= NOW) return Toast.show("这个时间已经过了", { icon: "circle-alert" });
        s.close();
        after?.();
        setTimeout(() => Reader.after(ids, () => Mail.snooze(ids, when)), 120);
      });
    },
  });
}

/** A wheel to turn, like the system's date picker; one step is 38 px. */
function wheel(w, on) {
  const paint = () => {
    const c = w.scrollTop / 38;
    [...w.children].forEach((n, i) => {
      const o = i - c;
      n.style.transform = `rotateX(${clamp(o * -18, -80, 80)}deg) scale(${1 - Math.min(0.2, Math.abs(o) * 0.05)})`;
      n.style.opacity = clamp(1 - Math.abs(o) * 0.27, 0.12, 1);
      n.classList.toggle("on", Math.round(c) === i);
    });
  };
  let last = -1;
  w.addEventListener(
    "scroll",
    () => {
      paint();
      const i = clamp(Math.round(w.scrollTop / 38), 0, w.children.length - 1);
      if (i !== last) {
        last = i;
        Haptic.tick();
        on(i);
      }
    },
    { passive: true },
  );
  paint();
  if (!w._ms) {
    w._ms = 1;
    pan(w, {
      axis: "y",
      when: (e) => e.pointerType === "mouse",
      start(g) {
        g.s = w.scrollTop;
        w.style.scrollSnapType = "none";
      },
      move(g) {
        w.scrollTop = g.s - g.dy;
      },
      end(g) {
        const t = clamp(Math.round((w.scrollTop - project(g.vy, 0.99)) / 38), 0, w.children.length - 1) * 38;
        new Spring((y) => (w.scrollTop = y), w.scrollTop).to(t, {
          v: -g.vy,
          response: 0.4,
          done: () => (w.style.scrollSnapType = ""),
        });
      },
    });
    w.addEventListener("click", (e) => {
      const i = [...w.children].indexOf(e.target);
      if (i >= 0) w.scrollTo({ top: i * 38, behavior: "smooth" });
    });
  }
}

export function moveSheet(ids, after) {
  const list = [].concat(ids);
  const t = thread(list[0]);
  const a = t.acct;
  const cell = (k, ic, name, c) =>
    `<button class="cell ic" data-to="${k}">${c ? `<span class="gi"><i class="m-dot" style="background:${c}"></i></span>` : `<span class="gi">${icon(ic)}</span>`}<span class="tx">${name}</span>${t.box === k || t.labels.includes(k.slice(2)) ? `<span class="tick">${icon("check")}</span>` : ""}</button>`;
  new Sheet({
    name: "move",
    medium: 520,
    html: `${sheetHead(list.length > 1 ? `移动 ${list.length} 封` : "移动到", { right: `<button class="gbtn glass" data-act="new-folder" aria-label="新建文件夹">${icon("folder-plus")}</button>` })}<div class="s-scroll"><div class="grp"><div class="cell-list">${["inbox", "archive", "junk", "trash"].map((k) => cell(k, Boxes[k].icon, Boxes[k].name)).join("")}</div></div><div class="grp"><h3>${acct(a).name}的文件夹</h3><div class="cell-list" data-folders>${Labels.filter(
      (l) => l.acct === a,
    )
      .map((l) => cell("l:" + l.id, "", l.name, l.color))
      .join("")}</div></div></div>`,
    init(n, s) {
      n.addEventListener("click", (e) => {
        const k = e.target.closest("[data-to]")?.dataset.to;
        if (!k) return;
        s.close();
        after?.();
        setTimeout(
          () => (k.startsWith("l:") ? Mail.tag(ids, k.slice(2)) : Reader.after(ids, () => Mail.move(ids, k))),
          120,
        );
      });
    },
  });
}

/** Gmail's own system labels are folded away at first. */
const Hidden = { on: true };

export function boxesPage() {
  const page = new Page({
    name: "boxes",
    title: "邮箱",
    cls: "grouped",
    bar: `${isPhone() ? `<a class="way-back glass" href="/">${icon("chevron-left")}<span>waftmail.app</span></a>` : ""}<span class="sp"></span><button class="gbtn glass" data-act="settings" aria-label="设置">${icon("settings")}</button>`,
    body: `${Sky}<div class="big"><h1>邮箱</h1></div><div class="accts noback" data-scroll="x"></div><div class="tiles"></div><div class="grp"><div class="cell-list" data-more></div></div><div data-folders></div><p class="tail"></p>`,
    foot: `<button class="searchpill glass" data-act="search">${icon("search")}<span>搜索邮件</span></button><button class="gbtn prom" data-act="compose" aria-label="写邮件">${icon("square-pen")}</button>`,
    init(node, p) {
      p.refresh = () => {
        const all = Accounts.reduce((n, a) => n + countOf("inbox", a.id), 0);
        $(".accts", node).innerHTML =
          [{ id: "all", name: "全部", n: all }, ...Accounts.map((a) => ({ ...a, n: countOf("inbox", a.id) }))]
            .map(
              (a) =>
                `<button class="acct ${Scope.acct === a.id ? "on" : ""}" data-act="acct" data-id="${a.id}"><span class="ac-i" ${a.kind ? logo(a.kind) : ""}>${a.kind ? "" : icon("layers")}${a.bad ? `<em class="bad">!</em>` : a.n ? `<em class="num">${a.n}</em>` : ""}</span><span>${a.name}</span></button>`,
            )
            .join("") +
          `<button class="acct add" data-act="add-acct"><span class="ac-i">${icon("plus")}</span><span>添加</span></button>`;
        const todo = Todos.filter((t) => !t.done).length;
        $(".tiles", node).innerHTML = [
          ["inbox", "收件箱", "inbox", "#2563eb", countOf("inbox")],
          ["star", "星标", "star", "#e09b0b", countOf("star")],
          ["snoozed", "稍后", "clock", "#7c5ce0", countOf("snoozed")],
          ["todo", "待办", "list-todo", "#16a34a", todo],
        ]
          .map(
            ([k, n, i, c, v]) =>
              `<button class="tile" data-act="box" data-k="${k}" style="--c:${c}"><span class="ti">${icon(i, k === "star" ? "fill" : "")}</span><b class="num">${v || ""}</b><span class="tn">${n}</span></button>`,
          )
          .join("");
        $("[data-more]", node).innerHTML = ["drafts", "sent", "archive", "junk", "trash"]
          .map((k) => {
            const v = countOf(k);
            return `<button class="cell ic" data-act="box" data-k="${k}"><span class="gi">${icon(Boxes[k].icon)}</span><span class="tx">${Boxes[k].name}</span>${(k === "drafts" || k === "junk") && v ? `<span class="cnt">${v}</span>` : ""}<span class="go">${icon("chevron-right")}</span></button>`;
          })
          .join("");
        $("[data-folders]", node).innerHTML = Accounts.filter((a) => Scope.acct === "all" || a.id === Scope.acct)
          .map((a) => {
            const ls = Labels.filter((l) => l.acct === a.id);
            if (!ls.length) return "";
            const shut = p.shut?.has(a.id);
            return `<div class="grp"><h3><button data-act="fold" data-id="${a.id}" class="${shut ? "shut" : ""}">${a.name}的文件夹${icon("chevron-down")}</button><button class="link" data-act="new-folder">新建</button></h3>${shut ? "" : `<div class="cell-list">${ls.map((l) => `<button class="cell ic folder" data-act="box" data-k="l:${l.id}" data-l="${l.id}"><span class="gi"><i class="m-dot" style="background:${l.color}"></i></span><span class="tx">${l.name}</span><span class="cnt">${countOf("l:" + l.id, "all") || ""}</span><span class="go">${icon("chevron-right")}</span></button>`).join("")}</div>${a.id === "me" ? `<p class="foot">${Hidden.on ? `已收起 Gmail 的 4 个系统标签。<button class="link" data-act="sys-labels">显示</button>` : `正在显示 Gmail 的系统标签：重要、聊天、动态、论坛。<button class="link" data-act="sys-labels">收起</button>`}</p>` : ""}`}</div>`;
          })
          .join("");
        const bad = Accounts.find((a) => a.bad);
        $(".tail", node).textContent = `刚刚更新${bad ? ` · ${bad.name}需要更新密码` : ""}`;
      };
      p.shut = new Set();
      p.off = Bus.on(p.refresh);
      p.refresh();
      hold(node, ".folder", (b) => folderMenu(b, label(b.dataset.l)));
      hold(node, '[data-act="compose"]', (b) => composeMenu(b));
      hold(node, ".acct[data-id]", (b) => {
        const a = acct(b.dataset.id);
        if (!a) return;
        Menu.open(b, [
          { label: "立即收信", icon: "refresh-cw", run: () => Toast.show(`${a.name} · 已是最新`) },
          { label: "账号设置", icon: "settings-2", run: () => openSettings("acct:" + a.id) },
        ]);
      });
    },
    onShow(n, p) {
      p.refresh();
      Dock.sync();
    },
    onGone() {
      page.off();
    },
  });
  return page;
}

const folderMenu = (b, l) =>
  Menu.open(b, [
    { label: "重命名", icon: "pencil", run: () => folderSheet(l) },
    {
      label: "颜色",
      icon: "palette",
      items: ["#0088FF", "#16A34A", "#F59E0B", "#8E4EC6", "#E5484D", "#0D9488"].map((c, i) => ({
        label: ["天空蓝", "草地绿", "暖橙", "紫", "红", "湖水青"][i],
        dot: c,
        on: l.color === c,
        run: () => {
          l.color = c;
          Bus.emit();
        },
      })),
    },
    {
      label: "在列表中隐藏",
      icon: "eye-off",
      run: () => {
        const i = Labels.indexOf(l);
        Labels.splice(i, 1);
        Bus.emit();
        Toast.show(`已隐藏「${l.name}」`, {
          icon: "eye-off",
          undo: () => {
            Labels.splice(i, 0, l);
            Bus.emit();
          },
        });
      },
    },
    "-",
    {
      label: "删除文件夹",
      icon: "trash-2",
      red: true,
      run: () =>
        ask({
          title: `删除「${l.name}」？`,
          text: "只删除文件夹，里面的邮件会留在收件箱或归档里。",
          buttons: [
            {
              label: "删除文件夹",
              kind: "warn",
              run: () => {
                Labels.splice(Labels.indexOf(l), 1);
                Threads.forEach((t) => (t.labels = t.labels.filter((x) => x !== l.id)));
                Bus.emit();
              },
            },
            { label: "取消", cancel: true },
          ],
        }),
    },
  ]);

function folderSheet(l) {
  let color = l?.color || "#0088FF";
  let a = l?.acct || (Scope.acct === "all" ? "me" : Scope.acct);
  new Sheet({
    name: "folder",
    html: `${sheetHead(l ? "重命名" : "新建文件夹", { right: `<button class="gbtn prom" data-ok aria-label="完成">${icon("check")}</button>` })}<div class="grp"><div class="cell-list"><div class="cell"><input placeholder="文件夹名称" aria-label="文件夹名称" value="${esc(l?.name || "")}"></div></div></div><div class="grp"><div class="dots">${["#0088FF", "#16A34A", "#F59E0B", "#8E4EC6", "#E5484D", "#0D9488"].map((c) => `<button data-c="${c}" style="--c:${c}" class="${c === color ? "on" : ""}" aria-label="颜色"></button>`).join("")}</div></div>${
      l
        ? ""
        : `<div class="grp"><div class="seg">${Accounts.slice(0, 2)
            .map((x) => `<button data-a="${x.id}" class="${x.id === a ? "on" : ""}">${x.name}</button>`)
            .join("")}</div></div>`
    }`,
    init(n, s) {
      const i = $("input", n);
      setTimeout(() => i.focus(), 380);
      n.addEventListener("click", (e) => {
        const c = e.target.closest("[data-c]");
        const x = e.target.closest("[data-a]");
        if (c) {
          color = c.dataset.c;
          $$("[data-c]", n).forEach((y) => y.classList.toggle("on", y === c));
        }
        if (x) {
          a = x.dataset.a;
          $$("[data-a]", n).forEach((y) => y.classList.toggle("on", y === x));
        }
        if (e.target.closest("[data-ok]")) {
          const v = i.value.trim();
          if (!v) return i.focus();
          if (l) {
            l.name = v;
            l.color = color;
          } else Labels.push({ id: "n" + Date.now(), name: v, color, acct: a });
          s.close();
          Bus.emit();
        }
      });
      i.addEventListener("keydown", (e) => e.key === "Enter" && $("[data-ok]", n).click());
    },
  });
}

Object.assign(Acts, {
  acct: (b) => {
    Scope.acct = b.dataset.id;
    Haptic.tick();
    Bus.emit();
  },
  "add-acct": () => addMailbox(),
  settings: () => openSettings(),
  box: (b) => Nav.push(b.dataset.k === "todo" ? todoPage() : listPage(b.dataset.k)),
  fold: (b) => {
    const p = Nav.top;
    const id = b.dataset.id;
    p.shut.has(id) ? p.shut.delete(id) : p.shut.add(id);
    p.refresh();
  },
  "sys-labels": () => {
    Hidden.on = !Hidden.on;
    Bus.emit();
  },
  "new-folder": () => folderSheet(),
  "acct-fix": (b) => fixAccount(b.dataset.id),
});
