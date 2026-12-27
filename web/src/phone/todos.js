// The to-do list. Things to do come out of mails and lead back to them.

import { Acts } from "./acts.js";
import { dayGap } from "./clock.js";
import { $, $$, avatar, clamp, esc, icon, W } from "./dom.js";
import { Haptic, pan, pt, sideways } from "./gestures.js";
import { Sky } from "./list.js";
import { Bus, setTodos, thread, Threads, Todos } from "./mailbox.js";
import { Menu } from "./menu.js";
import { project, Spring, wait } from "./motion.js";
import { Toast } from "./notices.js";
import { backBtn, Nav, Page } from "./pages.js";
import { readerPage } from "./reader.js";
import { blank, LiveList } from "./rows.js";
import { openSettings } from "./settings.js";

export function todoPage() {
  let tab = "open";
  const page = new Page({
    name: "todo",
    title: "待办",
    cls: "grouped",
    bar: `${backBtn("邮箱")}<span class="sp"></span><button class="gbtn glass" data-act="todo-more" aria-label="更多">${icon("ellipsis")}</button>`,
    body: `${Sky}<div class="big"><h1>待办</h1><div class="sub"><span class="td-n"></span></div></div><div class="grp" style="margin-top:14px"><div class="seg"><button data-t="open" class="on">待处理</button><button data-t="done">已完成</button></div></div><div class="grp"><div class="tds"></div></div>`,
    foot: `<label class="searchpill glass td-in">${icon("plus")}<input placeholder="添加待办" aria-label="添加待办" enterkeyhint="done"></label><button class="gbtn glass" data-act="todo-scan" aria-label="从邮件里提取">${icon("sparkles")}</button>`,
    init(n, p) {
      const list = new LiveList($(".tds", n), p);
      p.scope = { box: "todo" };
      p.refresh = (a = true) => {
        const l = Todos.filter((t) => !!t.done === (tab === "done"));
        $(".td-n", n).textContent = `${Todos.filter((t) => !t.done).length} 项待处理`;
        list.render(
          l.length
            ? l.map((t) => {
                const s = t.src && thread(t.src);
                return {
                  key: String(t.id),
                  cls: `row tdr ${t.done ? "done" : ""}`,
                  inner: `<button class="ck" data-ck aria-label="完成">${icon("check")}</button><div class="tdr-m"><span class="tdr-t" role="button" tabindex="0">${esc(t.text)}</span>${s ? `<button class="tdr-s" data-src="${s.id}">${avatar(s.from, s.email, "xs")}<span class="ell">${esc(s.from)} · ${esc(s.subject)}</span></button>` : ""}</div>${t.due && !t.done ? `<span class="due ${t.hot ? "hot" : ""}">${t.due}</span>` : ""}`,
                };
              })
            : [
                {
                  key: "e" + tab,
                  html: blank(
                    tab === "open" ? ["没有要做的事", "新邮件里的待办会自动出现在这里"] : ["还没有完成的待办", ""],
                  ),
                },
              ],
          a,
        );
        $(".tds", n).classList.toggle("cell-list", l.length > 0);
      };
      const get = (e) => {
        const r = e.target.closest(".row");
        return r && Todos.find((t) => String(t.id) === r.dataset.id);
      };
      n.addEventListener("click", (e) => {
        const tb = e.target.closest("[data-t]");
        const t = get(e);
        if (tb) {
          tab = tb.dataset.t;
          $$("[data-t]", n).forEach((b) => b.classList.toggle("on", b === tb));
          $(".tds", n).innerHTML = "";
          return p.refresh(false);
        }
        if (e.target.closest(".act")) return;
        if (!t) return;
        if (e.target.closest("[data-src]")) return Nav.push(readerPage(t.src, [t.src]));
        if (e.target.closest("[data-ck]")) {
          const r = e.target.closest(".row");
          r.classList.toggle("done");
          Haptic.ok();
          setTimeout(() => {
            t.done = !t.done;
            Bus.emit();
            Toast.show(t.done ? "已完成" : "放回待处理", {
              undo: () => {
                t.done = !t.done;
                Bus.emit();
              },
            });
          }, 360);
          return;
        }
        const s = e.target.closest(".tdr-t");
        if (s && !$("input", s)) {
          s.innerHTML = `<input value="${esc(t.text)}" aria-label="待办">`;
          const i = $("input", s);
          i.focus();
          const end = () => {
            t.text = i.value.trim() || t.text;
            s.closest(".row")._sig = "";
            Bus.emit();
          };
          i.addEventListener("blur", end, { once: true });
          i.addEventListener("keydown", (ev) => ev.key === "Enter" && i.blur());
        }
      });

      let row, sp;
      const drag = {
        axis: "x",
        when: (e) => pt(e).x > 40 && !!e.target.closest(".row"),
        start(g) {
          row = g.target.closest(".row");
          const f = $(".row-fg", row);
          const a = $(".acts", row);
          a.innerHTML = `<button class="act del" style="right:0">${icon("trash-2")}</button>`;
          sp = new Spring((x) => {
            f.style.transform = `translate3d(${x}px,0,0)`;
            const w = Math.max(0, -x - 12);
            a.firstElementChild.style.cssText = `right:6px;width:${w}px;opacity:${clamp(w / 50, 0, 1)}`;
          }, 0);
        },
        move: (g) => sp.set(Math.min(0, g.dx)),
        end(g) {
          const t = Todos.find((x) => String(x.id) === row.dataset.id);
          if (sp.x + project(g.vx, 0.99) < -150) {
            sp.to(-W(), { v: g.vx, response: 0.3 });
            const i = Todos.indexOf(t);
            setTimeout(() => {
              Todos.splice(i, 1);
              Bus.emit();
              Toast.show("已移除待办", {
                icon: "trash-2",
                undo: () => {
                  Todos.splice(i, 0, t);
                  Bus.emit();
                },
              });
            }, 120);
          } else sp.to(0, { v: g.vx });
        },
      };
      pan($(".tds", n), drag);
      sideways($(".tds", n), { ...drag, when: (e) => !!e.target.closest(".row"), accept: (dx) => dx < 0 });
      const inp = $(".td-in input", n);
      inp.addEventListener("keydown", (e) => {
        if (e.key === "Enter" && inp.value.trim()) {
          Todos.unshift({ id: Date.now(), text: inp.value.trim() });
          inp.value = "";
          if (tab === "done") $('[data-t="open"]', n).click();
          Bus.emit();
          Haptic.tap();
        }
      });
      p.off = Bus.on(() => p.refresh());
      p.refresh(false);
    },
    onGone: () => page.off(),
  });
  return page;
}

Object.assign(Acts, {
  "todo-more": (b) =>
    Menu.open(b, [
      { label: "从最近的邮件里提取", icon: "sparkles", run: () => Acts["todo-scan"]() },
      {
        label: "清除已完成",
        icon: "list-x",
        off: !Todos.some((t) => t.done),
        run: () => {
          const old = Todos;
          setTodos(Todos.filter((t) => !t.done));
          Bus.emit();
          Toast.show("已清除", {
            undo: () => {
              setTodos(old);
              Bus.emit();
            },
          });
        },
      },
      "-",
      { label: "自动提取设置", icon: "settings-2", run: () => openSettings("todo") },
    ]),
  "todo-scan": async () => {
    Toast.show("正在看最近 24 小时的来信…", { icon: "sparkles", ms: 6000 });
    await wait(1100);
    const all = Threads.filter((t) => t.box === "inbox" && dayGap(t.at) < 2).flatMap((t) =>
      (t.todos || [])
        .filter((x) => !Todos.some((y) => y.text === x))
        .map((x) => ({ id: Math.random(), text: x, src: t.id })),
    );
    Todos.unshift(...all);
    Bus.emit();
    Toast.show(all.length ? `提取到 ${all.length} 项待办` : "没有新的待办", {
      icon: "list-todo",
      undo: all.length
        ? () => {
            setTodos(Todos.filter((t) => !all.includes(t)));
            Bus.emit();
          }
        : null,
    });
  },
});
