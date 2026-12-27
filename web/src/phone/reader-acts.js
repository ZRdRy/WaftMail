// What the buttons and menus in the reader do.

import { Acts, copied } from "./acts.js";
import { aiReplySheet } from "./ai-reply.js";
import { moveSheet, snoozeSheet } from "./boxes.js";
import { Compose } from "./compose.js";
import { $, app, el, esc, icon, tell } from "./dom.js";
import { findIn } from "./find.js";
import { Mail, tagItems } from "./mail.js";
import { attOf, Bus, Prefs, setThreads, thread, Threads, Todos } from "./mailbox.js";
import { ask, Menu } from "./menu.js";
import { msgHTML, strip, trBar } from "./message.js";
import { Spring, wait } from "./motion.js";
import { Toast } from "./notices.js";
import { Nav } from "./pages.js";
import { Reader, todoPop } from "./reader.js";
import { securitySheet } from "./security.js";
import { todoPage } from "./todos.js";
import { photoView, quickLook } from "./viewer.js";
import { miniTranslate, shareNote } from "./words.js";

Object.assign(Acts, {
  "rd-up": () => Reader.page.load(Reader.page.near(-1), -1),
  "rd-down": () => Reader.page.load(Reader.page.near(1), 1),
  "rd-do": (b) => {
    const t = Reader.t;
    const k = b.dataset.k;
    if (k === "snooze") return snoozeSheet(t.id);
    if (k === "trash" && t.box === "trash")
      return Reader.after(t.id, () => {
        setThreads(Threads.filter((x) => x !== t));
        tell("deleted");
        Bus.emit();
        Toast.show("已永久删除", { icon: "trash-2" });
      });
    Reader.after(t.id, () =>
      Mail.move(t.id, k === "archive" && ["archive", "trash", "junk"].includes(t.box) ? "inbox" : k),
    );
  },
  reply: () => Compose.reply(Reader.t),
  "ai-reply": () => aiReplySheet(Reader.t),
  resend: () => Compose.again(Reader.t),
  star: () => Mail.change(Reader.t.id, { star: !Reader.t.star }),
  security: () => securitySheet(Reader.t),
  "to-junk": () => {
    const t = Reader.t;
    Reader.after(t.id, () => Mail.move(t.id, "junk"));
  },
  "msg-open": (b) => {
    const p = Reader.page;
    const i = +b.dataset.m;
    const t = thread(p.id);
    const h0 = b.offsetHeight;
    p.open.add(i);
    const n = el(msgHTML(t, t.msgs[i], i, true));
    b.replaceWith(n);
    const h = n.offsetHeight;
    n.style.overflow = "hidden";
    new Spring((v) => (n.style.height = v + "px"), h0).set(h0).to(h, {
      response: 0.36,
      done: () => {
        n.style.height = n.style.overflow = "";
      },
    });
    $("header", n).addEventListener("click", (e) => {
      if (e.target.closest("button")) return;
      p.open.delete(i);
      n.replaceWith(el(msgHTML(t, t.msgs[i], i, false)));
    });
  },
  rcpt: (b) => {
    const d = $(".rcpt", b.closest(".msg"));
    b.classList.toggle("open", d.hidden);
    d.hidden = !d.hidden;
  },
  "copy-addr": (b) => {
    copied();
    Toast.show(`已拷贝 ${b.dataset.v}`, { icon: "copy" });
  },
  "show-img": (b) => {
    Reader.t.msgs[b.dataset.m].shown = true;
    $(".mbody", b.closest(".msg")).classList.remove("noimg");
    b.parentNode.innerHTML = `<span>${icon("image")}已显示这封邮件的图片</span><button data-act="always-img">总是显示此发件人</button>`;
  },
  "always-img": (b) => {
    b.parentNode.remove();
    Toast.show(`以后会显示 ${Reader.t.from} 的图片`, { icon: "image" });
  },
  translate: async () => {
    const p = Reader.page;
    const t = thread(p.id);
    const m = t.msgs.find((x) => x.tr);
    const bar = $(".tr-bar", p.el);
    const bd = $(".mbody", bar.closest(".msg"));
    if (m.busy) return;
    if (!m.on) {
      m.busy = true;
      bar.innerHTML = trBar(t, m);
      bd.classList.add("wait");
      await wait(850);
      m.busy = false;
      m.on = true;
    } else m.on = false;
    if (Reader.page !== p || p.id !== t.id) return;
    bd.classList.remove("wait");
    bar.innerHTML = trBar(t, m);
    bd.innerHTML = m.on ? m.tr : m.body;
    $(".subj", p.el).textContent = m.on && t.subjectT ? t.subjectT : t.subject;
    bd.animate?.([{ opacity: 0.1 }, { opacity: 1 }], { duration: 280 });
  },
  quote: (b) => {
    const q = b.nextElementSibling;
    q.hidden = !q.hidden;
    b.classList.toggle("on", !q.hidden);
  },
  att: (b) => quickLook(b, attOf(Reader.t)[+b.dataset.i]),
  photo: (b) => photoView(b, +b.dataset.i),
  share: shareNote,
  "save-all": () =>
    Toast.show(Reader.t.msgs.some((m) => m.photos) ? "6 张照片已存到相册" : "已存到“文件”App", { icon: "download" }),
  "td-open": (b) => todoPop(b, Reader.t),
  unsub: () => {
    const t = Reader.t;
    ask({
      title: `退订 ${esc(t.from)}？`,
      text: "Waft 会替你发送退订请求，并把这封归档。归档可以撤销，退订请求发出后不能收回。",
      buttons: [
        {
          label: "退订并归档",
          kind: "prom",
          run: () =>
            Reader.after(t.id, () =>
              Mail.change(t.id, { box: "archive", unsub: false }, `已退订 ${t.from}`, {
                icon: "bell-off",
                plain: true,
              }),
            ),
        },
        { label: "取消", cancel: true },
      ],
    });
  },
  "rd-more": (b) => {
    const t = Reader.t;
    const p = Reader.page;
    const sizes = [0.9, 1, 1.1, 1.25];
    const resize = (d) => {
      Prefs.size = sizes[sizes.indexOf(Prefs.size) + d];
      app.style.setProperty("--fs", Prefs.size);
    };
    Menu.open(
      b,
      [
        {
          row: [
            { label: "全部回复", icon: "reply-all", run: () => Compose.reply(t, "all") },
            { label: "转发", icon: "forward", run: () => Compose.reply(t, "fwd") },
            {
              label: "未读",
              icon: "mail",
              run: () => Reader.after(t.id, () => Mail.read(t.id, true)),
            },
          ],
        },
        ...(t.lang
          ? [
              {
                label: t.msgs.some((m) => m.on) ? "显示原文" : "翻译成中文",
                icon: "languages",
                run: () => Acts.translate(),
              },
            ]
          : [
              {
                label: "翻译成英文",
                icon: "languages",
                run: () => miniTranslate(strip(t.msgs[t.msgs.length - 1].body)),
              },
            ]),
        {
          label: Todos.some((x) => x.src === t.id) ? "重新提取待办" : "提取待办",
          icon: "list-todo",
          run: () => extractTodos(t),
        },
        "-",
        { label: "分类与标签", icon: "tag", items: tagItems(t) },
        { label: "移动到…", icon: "folder-input", run: () => moveSheet(t.id) },
        ...(t.box === "junk"
          ? [{ label: "不是垃圾邮件", icon: "inbox", run: () => Reader.after(t.id, () => Mail.move(t.id, "inbox")) }]
          : [{ label: "移入垃圾邮件", icon: "shield-alert", run: () => Acts["to-junk"]() }]),
        "-",
        { label: "在邮件里查找", icon: "search", run: () => findIn(p) },
        {
          label: "文字大小",
          icon: "a-large-small",
          items: [
            { label: "缩小", icon: "minus", off: Prefs.size === sizes[0], run: () => resize(-1) },
            { label: "放大", icon: "plus", off: Prefs.size === sizes[sizes.length - 1], run: () => resize(1) },
          ],
        },
        {
          label: "导出与打印",
          icon: "printer",
          items: [
            {
              label: "打印或存为 PDF",
              icon: "printer",
              run: () => Toast.show("在 App 里，这里会打开系统的打印面板", { icon: "printer" }),
            },
            {
              label: "下载 .eml 原件",
              icon: "file-down",
              run: () => Toast.show("原件已存到“文件”", { icon: "file-down" }),
            },
            { label: "导出正文", icon: "file-text", run: () => Toast.show("正文已存到“文件”", { icon: "file-text" }) },
            {
              label: "拷贝邮件信息",
              icon: "copy",
              run: () => {
                copied();
                Toast.show("已拷贝发件人、主题和时间", { icon: "copy" });
              },
            },
          ],
        },
        ...(t.msgs.some((m) => m.html)
          ? [
              {
                label: t.noDim ? "深色下调暗这封" : "深色下保持原色",
                icon: "sun-moon",
                run: () => {
                  t.noDim = !t.noDim;
                  p.draw();
                },
              },
            ]
          : []),
        ...(t.unsub ? ["-", { label: "退订", icon: "bell-off", red: true, run: () => Acts.unsub() }] : []),
      ],
      { w: 266 },
    );
  },
});

async function extractTodos(t) {
  Toast.show("正在提取待办…", { icon: "sparkles", ms: 6000 });
  await wait(900);
  const fresh = (t.todos || []).filter((x) => !Todos.some((y) => y.text === x));
  fresh.forEach((x, i) => Todos.unshift({ id: Date.now() + i, text: x, src: t.id }));
  Bus.emit();
  Toast.show(
    fresh.length
      ? `提取到 ${fresh.length} 项待办`
      : (t.todos || []).length
        ? "待办都已经在了"
        : "这封邮件里没有要做的事",
    {
      icon: "list-todo",
      undo: fresh.length ? () => Nav.push(todoPage()) : null,
      undoLabel: "查看",
    },
  );
}
