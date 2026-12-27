import "./desk.css";
import type { Os } from "../download";
import type { Lang } from "../i18n";
import exmail from "../../../src/assets/providers/exmail.svg?url";
import feishu from "../../../src/assets/providers/feishu.svg?url";
import gmail from "../../../src/assets/providers/gmail.svg?url";
import icloud from "../../../src/assets/providers/icloud.svg?url";
import imap from "../../../src/assets/providers/imap.svg?url";
import netease163 from "../../../src/assets/providers/netease163.svg?url";
import outlook from "../../../src/assets/providers/outlook.svg?url";
import qq from "../../../src/assets/providers/qq.svg?url";
import { openCompose, type Compose, type ComposeStart, type Letter, type Person } from "./compose";
import { ARRIVAL, landscape, mailbox, PEOPLE, type Account, type Box, type Mail, type Two, type View } from "./data";
import { createHand } from "./hand";
import { icon } from "./icons";
import { el, esc, paragraphs, pause, plain, tool, type Kit } from "./kit";
import { createToast, openDialog, openMenu, type Item, type Open } from "./menu";
import { focusPalette, openPalette, type Command, type Palette } from "./palette";
import {
  barHtml,
  bodyHtml,
  chipsHtml,
  codeHtml,
  emptyHtml,
  flowBarHtml,
  flowEndHtml,
  flowTopHtml,
  headHtml,
  lastPart,
  listed,
  listHeadHtml,
  noteHtml,
  olderHtml,
  riskHtml,
  rowGroup,
  rowHtml,
  sideHtml,
  todoRowsHtml,
  type Filter,
  type State,
} from "./views";
import { WORDS } from "./words";

// The desktop app, as something to click on the page. It is a drawing of Waft with its habits:
// the mailbox is made up, lives in this tab, and is gone when the page is closed. The buttons
// beside it can ask for a show, in which a hand uses the window; the first press inside ends it.

interface DeskOptions {
  lang(): Lang;
  reducedMotion: boolean;
  os: Os;
  /** A letter was sent, put away or has come in. */
  onMove(kind: "sent" | "moved"): void;
  /** The visitor uses the window themselves: whatever it was showing is over. */
  onTaken(): void;
}

export interface Desk {
  /** The window can be seen: the first time, a letter comes in. */
  arrive(): void;
  /** Plays one of its scenes. The hand comes in from the button that asked. */
  play(name: string, from?: Element): void;
  refresh(): void;
  enlarge(): void;
}

interface Scene {
  /** Waits, and ends the show there if it has been overtaken meanwhile. */
  wait(ms: number): Promise<void>;
  /** The hand goes to a button and presses it. What the button does is up to the scene. */
  press(button: string): Promise<HTMLElement>;
  alive(): boolean;
}
const Over = Symbol("show over");

const EASE = "cubic-bezier(0.16, 1, 0.3, 1)";
/** The app folds its sidebar to icons when it runs out of room, then shows one pane at a time. */
const FOLDS = 860;
const NARROW = 700;
const TINY = 440;

const PROVIDERS: [Two, string][] = [
  [["Gmail", "Gmail"], gmail],
  [["Outlook", "Outlook"], outlook],
  [["iCloud", "iCloud"], icloud],
  [["QQ 邮箱", "QQ Mail"], qq],
  [["网易 163", "NetEase 163"], netease163],
  [["腾讯企业邮", "Tencent Exmail"], exmail],
  [["飞书邮箱", "Feishu Mail"], feishu],
  [["其他邮箱", "Any other"], imap],
];

const SAME: Two = [
  "你好：\n\n来信收到，谢谢。我看完之后再回复你。\n\n予安",
  "Hello,\n\nThank you, I have your message. I will read it properly and write back.\n\nYu’an",
];

export function createDesk(root: HTMLElement, { lang, reducedMotion, os, onMove, onTaken }: DeskOptions): Desk {
  const pc = os === "win" || os === "linux";
  const keyName = pc ? "Ctrl " : "⌘";

  const s: State = {
    mails: mailbox(),
    view: "inbox",
    acct: "all",
    filter: "all",
    open: "review",
    dark: false,
    dense: false,
    block: false,
    safety: true,
    code: true,
    labels: false,
    found: new Set(["plan", "bill"]),
    seen: new Map(),
    flow: null,
  };
  s.mails.find((m) => m.id === s.open)!.unread = false;

  // ---- The window's frame ---------------------------------------------------
  root.innerHTML = `
    <div class="d-win${pc ? " pc" : ""}" tabindex="-1" data-pane="list">
      ${pc ? `<div class="d-caption"><img src="/favicon.png" alt="" width="16" height="16" /><span>Waft</span><i></i><button type="button" data-do="away">${icon("minus", 15)}</button><button type="button" data-do="big">${icon("square", 13)}</button><button type="button" data-do="shut">${icon("x", 16)}</button></div>` : ""}
      <aside class="d-side">
        <div class="d-side-top">${pc ? "" : '<div class="d-lights"><button type="button" class="r" data-do="shut"></button><button type="button" class="y" data-do="away"></button><button type="button" class="g" data-do="big"></button></div>'}<div class="d-pill" data-p="toggle"></div></div>
        <div class="d-scroll" data-p="side"></div>
        <footer data-p="foot"></footer>
      </aside>
      <section class="d-list">
        <header data-p="listhead"></header>
        <div class="d-chips" data-p="chips"></div>
        <div class="d-code" data-p="code"></div>
        <div class="d-scroll" data-p="listscroll"><ul class="d-rows"></ul><div data-p="empty"></div></div>
      </section>
      <section class="d-read">
        <div class="d-bar" data-p="bar"></div>
        <div class="d-scroll d-paper" data-p="paper"></div>
      </section>
      <section class="d-flow" hidden>
        <div class="d-flow-top" data-p="flowtop"></div>
        <div class="d-scroll d-paper" data-p="flowpaper"></div>
        <div class="d-flow-bar" data-p="flowbar"></div>
      </section>
      <div class="d-scrim"></div>
      <div class="d-layer"></div>
    </div>
    <button type="button" class="d-reopen" data-do="reopen" hidden><img src="/icon-128.png" alt="" width="56" height="56" /><span></span></button>`;
  const win = root.querySelector<HTMLElement>(".d-win")!;
  const layer = win.querySelector<HTMLElement>(".d-layer")!;
  const part = (name: string) => win.querySelector<HTMLElement>(`[data-p="${name}"]`)!;
  const rowsBox = win.querySelector<HTMLElement>(".d-rows")!;
  const flowBox = win.querySelector<HTMLElement>(".d-flow")!;
  const reopenButton = root.querySelector<HTMLButtonElement>(".d-reopen")!;

  // ---- Who is at the wheel --------------------------------------------------
  let live = false;
  let run = 0;
  const kit: Kit = {
    layer,
    reduced: reducedMotion,
    lang,
    two: (text) => text[lang() === "en" ? 1 : 0],
    w: (word) => WORDS[word][lang() === "en" ? 1 : 0],
    toast: createToast(layer, () => WORDS.undo[lang() === "en" ? 1 : 0]),
    alive: () => {
      const mine = run;
      return () => mine === run;
    },
  };
  const { w, two } = kit;
  const hand = createHand(layer, reducedMotion);

  function takeOver() {
    if (live) return;
    live = true;
    run++;
    hand.leave();
    win.classList.add("live");
    compose?.point("send", false);
    onTaken();
  }

  // ---- Room -----------------------------------------------------------------
  let side: "auto" | "open" | "rail" = "auto";
  function fit() {
    const width = win.clientWidth;
    const tiny = width < TINY;
    win.classList.toggle("one", width < NARROW);
    win.classList.toggle("tiny", tiny);
    win.classList.toggle("rail", !tiny && (side === "rail" || (side === "auto" && width < FOLDS)));
    win.classList.toggle("drawer", side === "open" && width < NARROW);
  }

  const get = (id: string) => s.mails.find((m) => m.id === id);
  const current = () => (s.flow ? get(s.flow.queue[0] ?? "") : s.open ? get(s.open) : undefined);
  const narrow = () => win.clientWidth < NARROW;
  function seenOf(m: Mail) {
    let seen = s.seen.get(m.id);
    if (!seen) s.seen.set(m.id, (seen = {}));
    return seen;
  }

  // ---- Painting -------------------------------------------------------------
  const painted = new WeakMap<Element, string>();
  const keyOf = (n: HTMLElement) =>
    n.dataset?.do ? `[data-do="${n.dataset.do}"]${n.dataset.arg ? `[data-arg="${CSS.escape(n.dataset.arg)}"]` : ""}` : null;

  /** Fills a pane only when what it shows has changed, and keeps the keyboard where it was. */
  function put(node: HTMLElement, html: string) {
    if (painted.get(node) === html) return false;
    const held = node.contains(document.activeElement) ? keyOf(document.activeElement as HTMLElement) : null;
    painted.set(node, html);
    node.innerHTML = html;
    if (held) (node.querySelector<HTMLElement>(held) ?? win).focus({ preventScroll: true });
    return true;
  }

  const selection = el('<li class="d-sel" aria-hidden="true"></li>');
  const rowNodes = new Map<string, HTMLElement>();
  let listKey = "";

  function paintRows(rows: Mail[]) {
    const key = [s.view, s.acct, s.filter, s.dense, lang()].join("|");
    const moving = key === listKey && !reducedMotion;
    if (key !== listKey) {
      listKey = key;
      rowNodes.clear();
      rowsBox.replaceChildren(selection);
      part("listscroll").scrollTop = 0;
      if (!reducedMotion) rowsBox.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, easing: "ease-out" });
    }
    win.classList.toggle("dense", s.dense);

    if (s.view === "todos") {
      const node = rowNodes.get("todos") ?? el('<li class="d-todo-list"></li>');
      rowNodes.set("todos", node);
      if (!node.isConnected) rowsBox.append(node);
      put(node, rows.length ? `<ul>${todoRowsHtml(s, kit, rows)}</ul>` : "");
      selection.style.opacity = "0";
      return;
    }

    const wanted: { key: string; make(): HTMLElement; html?: string; mail?: Mail }[] = [];
    let group = "";
    for (const m of rows) {
      const g = rowGroup(s, kit, m);
      if (g !== group) wanted.push({ key: `g:${g}`, make: () => el(`<li class="d-group">${g}</li>`) });
      group = g;
      wanted.push({ key: m.id, make: () => el('<li class="d-row"></li>'), html: rowHtml(s, kit, m), mail: m });
    }

    const keep = new Set(wanted.map((x) => x.key));
    const gone: HTMLElement[] = [];
    for (const [k, node] of rowNodes) {
      if (keep.has(k)) continue;
      rowNodes.delete(k);
      gone.push(node);
    }
    const fresh: HTMLElement[] = [];
    let cursor: Element | null = rowsBox.firstElementChild;
    for (const item of wanted) {
      let node = rowNodes.get(item.key);
      if (!node) {
        node = item.make();
        rowNodes.set(item.key, node);
        fresh.push(node);
      }
      if (item.html) put(node, item.html);
      if (item.mail) {
        node.classList.toggle("on", s.open === item.mail.id);
        node.classList.toggle("unread", !!item.mail.unread);
      }
      while (cursor && (cursor === selection || cursor.classList.contains("leaving") || gone.includes(cursor as HTMLElement))) cursor = cursor.nextElementSibling;
      if (cursor === node) cursor = node.nextElementSibling;
      else rowsBox.insertBefore(node, cursor);
    }
    aim(gone, moving);
    if (!moving) {
      gone.forEach((node) => node.remove());
      return;
    }
    gone.forEach(leave);
    if (fresh.length < 6) fresh.forEach(enter);
  }

  /** The white card behind the open mail slides to its place instead of blinking there. */
  function aim(gone: HTMLElement[] = [], moving = false) {
    const node = s.open ? rowNodes.get(s.open) : undefined;
    if (!node) {
      selection.style.opacity = "0";
      return;
    }
    let top = 0;
    for (const c of Array.from(rowsBox.children) as HTMLElement[]) {
      if (c === node) break;
      if (c !== selection && !gone.includes(c) && !c.classList.contains("leaving")) top += c.offsetHeight;
    }
    const from = selection.style.opacity === "1";
    selection.classList.toggle("still", !moving || !from);
    selection.style.transform = `translateY(${top}px)`;
    selection.style.height = `${node.offsetHeight}px`;
    selection.style.opacity = "1";
    const box = part("listscroll");
    if (top < box.scrollTop) box.scrollTo({ top: Math.max(0, top - 30), behavior: moving ? "smooth" : "auto" });
    else if (top + node.offsetHeight > box.scrollTop + box.clientHeight) box.scrollTo({ top: top + node.offsetHeight - box.clientHeight + 12, behavior: moving ? "smooth" : "auto" });
  }

  function leave(node: HTMLElement) {
    node.classList.add("leaving");
    const h = `${node.offsetHeight}px`;
    node
      .animate(
        [
          { height: h, opacity: 1, transform: "none" },
          { height: h, opacity: 0, transform: "translateX(26px)", offset: 0.42 },
          { height: "0px", opacity: 0, transform: "translateX(26px)" },
        ],
        { duration: 340, easing: "cubic-bezier(0.3, 0, 0.2, 1)" },
      )
      .finished.catch(() => undefined)
      .then(() => node.remove());
  }

  function enter(node: HTMLElement) {
    node.animate([{ height: "0px", opacity: 0 }, { height: `${node.offsetHeight}px`, opacity: 1 }], { duration: 300, easing: EASE });
  }

  /** One mail laid out for reading. The reader and the one-by-one view each keep a sheet. */
  function sheet(paper: HTMLElement) {
    const node = el('<article class="d-sheet"><header class="d-head"></header><div></div><div></div><div class="d-body"></div><div class="d-older"></div></article>');
    const [head, risk, note, body, older] = Array.from(node.children) as HTMLElement[];
    const blank = el(`<div class="d-blank"></div>`);
    paper.append(node, blank);
    let shown = "";
    return (m: Mail | undefined, from: "side" | "below" = "side") => {
      node.hidden = !m;
      blank.hidden = !!m;
      if (!m) {
        shown = "";
        put(blank, `${icon("mail", 22)}<b>${w("pickOne")}</b>`);
        return;
      }
      const seen = seenOf(m);
      const turned = shown !== m.id;
      shown = m.id;
      put(head, headHtml(kit, m, seen));
      put(risk, riskHtml(s, kit, m, seen));
      put(note, noteHtml(s, kit, m, seen));
      if (put(body, bodyHtml(s, kit, m, seen))) {
        body.querySelectorAll("a").forEach((a) => {
          a.tabIndex = 0;
          a.setAttribute("role", "link");
        });
      }
      put(older, olderHtml(kit, m, seen));
      if (!turned) return;
      paper.scrollTop = 0;
      if (reducedMotion) return;
      const far = from === "below" ? 26 : 7;
      node.animate([{ opacity: 0, transform: `translateY(${far}px)` }, { opacity: 1, transform: "none" }], { duration: from === "below" ? 380 : 240, easing: EASE });
    };
  }
  const readSheet = sheet(part("paper"));
  const flowSheet = sheet(part("flowpaper"));

  let codeCopied = false;
  function paint() {
    win.dataset.theme = s.dark ? "dark" : "light";
    const rows = listed(s);
    put(part("toggle"), tool("panel-left", "side", w("sidebar")));
    put(part("side"), sideHtml(s, kit));
    put(part("foot"), `<button type="button" class="d-add" data-do="addacct" title="${w("addAccount")}">${icon("plus", 15)}<span>${w("addAccount")}</span></button>${tool(s.dark ? "moon" : "sun", "theme", w("theme"))}${tool("settings", "settings", w("settings"))}`);
    put(part("listhead"), listHeadHtml(s, kit, rows));
    for (const [name, html] of [["chips", chipsHtml(s, kit)], ["code", codeHtml(s, kit, codeCopied)], ["empty", rows.length ? "" : emptyHtml(s, kit)]] as const) {
      put(part(name), html);
      part(name).hidden = !html;
    }
    paintRows(rows);

    const m = s.open ? get(s.open) : undefined;
    put(part("bar"), barHtml(kit, m, m ? seenOf(m) : {}, keyName));
    readSheet(m);
    paintFlow();
    paintFrame();
  }

  function paintFrame() {
    const name = (sel: string, word: "closeWindow" | "bigger" | "smaller") =>
      root.querySelectorAll<HTMLElement>(sel).forEach((b) => {
        b.setAttribute("aria-label", w(word));
        b.title = w(word);
      });
    name('.d-win [data-do="shut"], .d-win [data-do="away"]', "closeWindow");
    name('.d-win [data-do="big"]', big ? "smaller" : "bigger");
    reopenButton.querySelector("span")!.textContent = w("reopen");
  }

  function paintFlow(from: "side" | "below" = "side") {
    const f = s.flow;
    flowBox.hidden = !f;
    win.classList.toggle("flowing", !!f);
    if (!f) return;
    put(part("flowtop"), flowTopHtml(s, kit));
    const m = current();
    part("flowbar").hidden = !m;
    if (m) {
      flowBox.querySelector(".d-flow-end")?.remove();
      put(part("flowbar"), flowBarHtml(kit, m, seenOf(m)));
      flowSheet(m, from);
      return;
    }
    flowSheet(undefined);
    part("flowpaper").querySelector<HTMLElement>(".d-blank")!.hidden = true;
    if (!flowBox.querySelector(".d-flow-end")) part("flowpaper").append(el(flowEndHtml(s, kit)));
  }

  // ---- Things that open on top ----------------------------------------------
  let menu: Open | null = null;
  let palette: Palette | null = null;
  let dialog: Open | null = null;
  let compose: Compose | null = null;

  function openItems(anchor: Element, items: (Item | null)[], byHand = true) {
    menu?.close();
    menu = openMenu(kit, anchor, items, () => (menu = null), byHand);
  }

  /** Clears the table. A letter with something in it is kept, unless a show wrote it. */
  function clear(throwAway = false) {
    menu?.close();
    palette?.close();
    dialog?.close();
    if (throwAway) compose?.discard();
    else compose?.close();
  }

  const home = () => {
    if (live && (win.contains(document.activeElement) || document.activeElement === document.body)) win.focus({ preventScroll: true });
  };

  function search(byHand = true) {
    if (palette) return palette.close();
    clear();
    palette = openPalette({
      kit,
      mails: () => s.mails,
      commands,
      open: (m) => jump(m),
      onClose: () => {
        palette = null;
        if (byHand) home();
      },
    });
    if (byHand) focusPalette(layer);
    return undefined;
  }

  const commands = (): Command[] => [
    { icon: "square-pen", label: w("compose"), hint: "C", run: () => write({ title: w("newMail") }) },
    { icon: "list-todo", label: w("focus"), run: startFlow },
    { icon: s.dark ? "sun" : "moon", label: w("theme"), run: () => acts.theme("", win) },
    { icon: "check-check", label: w("readAll"), run: () => acts.readall("", win) },
    { icon: "clock", label: w("snoozed"), run: () => go("snoozed") },
    { icon: "list-todo", label: w("todos"), run: () => go("todos") },
    { icon: "archive", label: w("archive"), run: () => go("archive") },
    { icon: "plus", label: w("addAccount"), run: addAccount },
    { icon: "settings", label: w("settings"), run: settings },
  ];

  function settings() {
    clear();
    const line = (key: "dark" | "dense" | "block" | "safety", word: "setDark" | "setDense" | "setBlock" | "setSafety") =>
      `<button type="button" role="switch" aria-checked="${s[key]}" data-set="${key}"><span>${w(word)}</span><i></i></button>`;
    const opened = openDialog(
      kit,
      w("settings"),
      `<div class="d-settings">${line("dark", "setDark")}${line("dense", "setDense")}${line("block", "setBlock")}${line("safety", "setSafety")}</div>`,
      () => {
        dialog = null;
        home();
      },
    );
    opened.box.addEventListener("click", (e) => {
      const b = (e.target as Element).closest<HTMLElement>("[data-set]");
      if (!b) return;
      const key = b.dataset.set as "dark" | "dense" | "block" | "safety";
      s[key] = !s[key];
      b.setAttribute("aria-checked", String(s[key]));
      paint();
    });
    dialog = opened;
  }

  function addAccount() {
    clear();
    const opened = openDialog(
      kit,
      w("addTitle"),
      `<p class="d-dialog-sub">${w("addSub")}</p><div class="d-providers">${PROVIDERS.map(([name, src]) => `<button type="button" data-provider><img src="${src}" alt="" width="26" height="26" /><span>${two(name)}</span></button>`).join("")}</div><div class="d-dialog-end" hidden><p>${w("addDemo")}</p><a href="#installers" data-out>${w("getWaft")}</a></div>`,
      () => {
        dialog = null;
        home();
      },
    );
    opened.box.addEventListener("click", (e) => {
      const target = e.target as Element;
      const b = target.closest<HTMLElement>("[data-provider]");
      if (b) {
        opened.box.querySelectorAll("[data-provider]").forEach((x) => x.classList.toggle("on", x === b));
        opened.box.querySelector<HTMLElement>(".d-dialog-end")!.hidden = false;
      }
      // The page scrolls to the downloads, so the window steps back into it first.
      if (target.closest("[data-out]")) {
        opened.close();
        shrink(true);
      }
    });
    dialog = opened;
  }

  // ---- Moving about -----------------------------------------------------------
  function go(view: View) {
    s.view = view;
    s.flow = null;
    s.filter = "all";
    if (!listed(s).some((m) => m.id === s.open)) s.open = null;
    win.dataset.pane = "list";
    foldBack();
    paint();
  }

  /** Where the sidebar lies over the list, choosing something in it puts it away. */
  function foldBack() {
    if (!narrow()) return;
    side = "auto";
    fit();
  }

  function show(id: string) {
    const m = get(id);
    if (!m) return;
    if (m.box === "drafts") return editDraft(m);
    s.open = id;
    m.unread = false;
    win.dataset.pane = "read";
    paint();
  }

  /** From search: to wherever the mail is kept. */
  function jump(m: Mail) {
    s.flow = null;
    if (s.acct !== "all" && s.acct !== m.acct) s.acct = "all";
    if (!listed(s).some((x) => x.id === m.id)) {
      s.view = m.box;
      s.filter = "all";
    }
    show(m.id);
  }

  /** Puts a mail somewhere else and opens the next one; the toast can bring it back. */
  function move(id: string, box: Box, text: string, wake?: Two) {
    const m = get(id);
    if (!m) return;
    const was = { box: m.box, wake: m.wake, open: s.open, queue: s.flow && [...s.flow.queue], done: s.flow?.done ?? 0 };
    const rows = listed(s);
    const at = rows.findIndex((x) => x.id === id);
    m.box = box;
    m.wake = wake;
    if (s.open === id && at >= 0) {
      const next = listed(s).some((x) => x.id === id) ? m : (rows[at + 1] ?? rows[at - 1]);
      s.open = next && !narrow() ? next.id : null;
      if (next && s.open) next.unread = false;
      if (!s.open) win.dataset.pane = "list";
    }
    if (s.flow) {
      s.flow.queue = s.flow.queue.filter((x) => x !== id);
      s.flow.done++;
    }
    paint();
    kit.toast(text, () => {
      m.box = was.box;
      m.wake = was.wake;
      s.open = was.open;
      if (s.flow && was.queue) {
        s.flow.queue = was.queue;
        s.flow.done = was.done;
      }
      paint();
    });
    onMove("moved");
  }

  const LATER: Two[] = [WORDS.later1, WORDS.later2, WORDS.later3, WORDS.later4, WORDS.later5];
  function snoozeMenu(anchor: Element, then: (wake: Two) => void, byHand = true) {
    const icons = ["clock", "sunset", "sunrise", "calendar", "calendar-days"] as const;
    openItems(
      anchor,
      LATER.map((wake, i) => ({ icon: icons[i], label: two(wake), key: String(i + 1), tone: "amber" as const, run: () => then(wake) })),
      byHand,
    );
  }
  const snooze = (m: Mail, from: Element, byHand = true) => snoozeMenu(from, (wake) => move(m.id, "snoozed", snoozed(wake), wake), byHand);
  const snoozed = (wake: Two) => `${w("doneSnooze")}${lang() === "zh" ? "：" : ": "}${two(wake)}`;

  // ---- Writing ----------------------------------------------------------------
  let made = 0;
  const asPerson = (name: Two, email: string): Person => ({ name: two(name), email });

  function keep(letter: Letter, box: "sent" | "drafts", old?: Mail) {
    if (old) s.mails = s.mails.filter((m) => m !== old);
    const same = (text: string): Two => [text, text];
    const names = letter.to.map((p) => p.name).join(lang() === "en" ? ", " : "、");
    const text = plain(letter.body);
    const m: Mail = {
      id: `mine${++made}`,
      acct: letter.from,
      box,
      from: same(names || w("me")),
      email: letter.to[0]?.email ?? "",
      subject: same(letter.subject),
      preview: same(text),
      reply: same(""),
      parts: [{ from: ["我", "Me"], to: same(names), at: "0 09:41", body: same(letter.body), files: letter.files.map((name) => ({ name: same(name), size: "", kind: "pdf" as const })) }],
    };
    s.mails.push(m);
    drafts.set(m.id, letter);
  }
  const drafts = new Map<string, Letter>();

  function write(start: ComposeStart, source?: Mail, draft?: Mail) {
    clear();
    compose = openCompose({
      kit,
      start,
      onSend(letter) {
        keep(letter, "sent", draft);
        if (source) source.needsReply = false;
        paint();
        kit.toast(w("doneSent"));
        onMove("sent");
      },
      onSave(letter) {
        keep(letter, "drafts", draft);
        paint();
        kit.toast(w("doneDraft"));
      },
      onDiscard() {
        if (draft) s.mails = s.mails.filter((m) => m !== draft);
        paint();
        kit.toast(w("doneDiscard"));
      },
      onClose() {
        compose = null;
        home();
      },
    });
    if (live) compose.focus();
    return compose;
  }

  function editDraft(m: Mail) {
    const kept = drafts.get(m.id);
    if (kept) write({ title: w("draftTag"), ...kept }, undefined, m);
    else write({ title: w("draftTag"), from: m.acct, to: [asPerson(m.from, m.email)], subject: two(m.subject), body: paragraphs(two(m.reply ?? m.preview)) }, undefined, m);
  }

  const re = (m: Mail) => (/^re:/i.test(two(m.subject)) ? two(m.subject) : `Re: ${two(m.subject)}`);

  function reply(m: Mail, all = false) {
    const names = all ? lastPart(m).to[0].split("、") : [];
    const others = PEOPLE.filter((p) => names.includes(p.name[0]) && p.email !== m.email);
    const to = [asPerson(m.from, m.email), ...others.map((p) => asPerson(p.name, p.email))];
    const list = to.map((p) => `<b>${esc(p.name)}</b>`).join(lang() === "en" ? ", " : "、");
    return write({ title: w("reply"), from: m.acct, to, subject: re(m), prepared: two(m.reply ?? SAME), note: `${icon("reply", 15)}<span>${w("checkPeople")} ${list}</span>` }, m);
  }

  function forward(m: Mail) {
    const part = lastPart(m);
    const files = (part.files ?? []).map((f) => two(f.name));
    const quoted = `<p><br></p><p><b>${esc(two(m.from))}</b> &lt;${m.email}&gt;<br>${esc(two(m.subject))}</p>${paragraphs(plain(two(part.body)))}`;
    write({
      title: w("forward"),
      from: m.acct,
      subject: `Fwd: ${two(m.subject)}`,
      body: quoted,
      files,
      note: files.length ? `${icon("paperclip", 15)}<span>${w("checkCarried")}</span>` : undefined,
    });
  }

  let toldAboutAi = false;
  async function draftReply(m: Mail) {
    const c = reply(m);
    await c.write(two(m.reply ?? SAME), kit.alive(), 14);
    if (toldAboutAi) return;
    toldAboutAi = true;
    c.tell(w("aiDemo"));
  }

  // ---- What a mail can be asked -------------------------------------------------
  async function translate(m: Mail) {
    const seen = seenOf(m);
    if (seen.translating) return;
    if (!lastPart(m).translated) return kit.toast(w("noTranslate"));
    if (seen.translated) seen.translated = false;
    else {
      seen.translating = true;
      paint();
      if (!reducedMotion) await pause(850);
      seen.translating = false;
      seen.translated = true;
    }
    paint();
  }

  function findTodos(m: Mail) {
    if (!m.todos?.length || s.found.has(m.id)) return kit.toast(w("noTodos"));
    s.found.add(m.id);
    paint();
    kit.toast(w("newTodos").replace("{n}", String(m.todos.length)));
  }

  // ---- One by one ----------------------------------------------------------------
  function startFlow() {
    clear();
    s.view = "inbox";
    s.filter = "all";
    const queue = listed(s).map((m) => m.id);
    s.flow = { queue, done: 0, total: queue.length };
    const first = current();
    if (first) first.unread = false;
    paint();
  }

  /** The mail in hand goes up and away, the next one comes from below. */
  async function stepFlow(act: (m: Mail) => void) {
    const m = current();
    const node = part("flowpaper").querySelector<HTMLElement>(".d-sheet");
    if (!m || !node || node.dataset.going) return;
    if (!reducedMotion) {
      node.dataset.going = "1";
      await node.animate([{ opacity: 1, transform: "none" }, { opacity: 0, transform: "translateY(-34px)" }], { duration: 190, easing: "cubic-bezier(0.5, 0, 0.8, 0.4)" }).finished.catch(() => undefined);
      delete node.dataset.going;
    }
    act(m);
    const next = current();
    if (next) next.unread = false;
    paintFlow("below");
    paint();
  }

  // ---- Every button in the window --------------------------------------------------
  let arrived = false;
  function deliver() {
    arrived = true;
    s.mails.push({ ...ARRIVAL });
    paint();
    onMove("moved");
  }

  const withMail = (act: (m: Mail, from: HTMLElement) => void) => (_: string, from: HTMLElement) => {
    const m = current();
    if (m) act(m, from);
  };
  const acts: Record<string, (arg: string, from: HTMLElement) => void> = {
    view: (arg) => go(arg as View),
    acct(_, from) {
      const pick = (acct: "all" | Account, name: Two) => ({ label: two(name), on: s.acct === acct, run: () => ((s.acct = acct), go(s.view)) });
      openItems(from, [pick("all", WORDS.allMail), pick("me", ["个人 · yuan@example.com", "Personal · yuan@example.com"]), pick("work", ["工作 · yuan@studio.example", "Work · yuan@studio.example"]), null, { icon: "plus", label: w("addAccount"), run: addAccount }]);
    },
    labels: () => ((s.labels = !s.labels), paint()),
    side() {
      const folded = win.classList.contains("rail") || (win.classList.contains("tiny") && side !== "open");
      side = folded ? "open" : narrow() ? "auto" : "rail";
      fit();
    },
    addacct: addAccount,
    settings,
    theme: () => ((s.dark = !s.dark), paint()),
    focus: startFlow,
    density: () => ((s.dense = !s.dense), paint()),
    async refresh(_, from) {
      if (from.classList.contains("spin")) return;
      from.classList.add("spin");
      if (!reducedMotion) await pause(900);
      from.classList.remove("spin");
      if (arrived) return kit.toast(w("upToDate"));
      deliver();
      kit.toast(w("arrived"));
    },
    chip: (arg) => ((s.filter = arg as Filter), paint()),
    readall() {
      s.mails.forEach((m) => m.box === "inbox" && (m.unread = false));
      paint();
      kit.toast(w("doneRead"));
    },
    copycode() {
      // The digits are made up, but they really land on the clipboard.
      void navigator.clipboard?.writeText("482913").catch(() => undefined);
      codeCopied = true;
      paint();
      window.setTimeout(() => ((codeCopied = false), paint()), 1800);
    },
    open: (arg) => show(arg),
    "row-archive": (arg) => move(arg, "archive", w("doneArchive")),
    "row-delete": (arg) => move(arg, "trash", w("doneTrash")),
    "row-inbox": (arg) => move(arg, "inbox", w("doneInbox")),
    "row-read"(arg) {
      const m = get(arg);
      if (m) m.unread = !m.unread;
      paint();
    },
    back: () => ((win.dataset.pane = "list"), paint()),
    compose: () => void write({ title: w("newMail") }),
    search: () => search(),
    archive: withMail((m) => move(m.id, "archive", w("doneArchive"))),
    inbox: withMail((m) => move(m.id, "inbox", w("doneInbox"))),
    delete: withMail((m) => move(m.id, "trash", w("doneTrash"))),
    junk: withMail((m) => move(m.id, "junk", w("doneJunk"))),
    snooze: withMail((m, from) => snooze(m, from)),
    reply: withMail((m) => void reply(m)),
    star: withMail((m) => ((m.star = !m.star), paint())),
    translate: withMail((m) => void translate(m)),
    ai: withMail((m) => void draftReply(m)),
    more: withMail((m, from) => moreMenu(m, from)),
    why: withMail((m) => ((seenOf(m).why = !seenOf(m).why), paint())),
    pictures: withMail((m) => ((seenOf(m).pictures = true), paint())),
    people: withMail((m) => ((seenOf(m).people = !seenOf(m).people), paint())),
    part(arg) {
      const m = current();
      if (!m) return;
      const seen = seenOf(m);
      seen.parts ??= new Set();
      if (!seen.parts.delete(Number(arg))) seen.parts.add(Number(arg));
      paint();
    },
    todo(arg) {
      const [id, i] = arg.split(":");
      const todo = get(id)?.todos?.[Number(i)];
      if (todo) todo.done = !todo.done;
      paint();
    },
    photo(arg, from) {
      clear();
      dialog = openDialog(kit, from.getAttribute("aria-label") ?? "", `<div class="d-photo">${landscape(Number(arg))}</div>`, () => ((dialog = null), home()));
    },
    file: () => kit.toast(w("file")),
    "f-exit": () => go("inbox"),
    "f-done": () => void stepFlow((m) => move(m.id, "archive", w("doneArchive"))),
    "f-delete": () => void stepFlow((m) => move(m.id, "trash", w("doneTrash"))),
    "f-later": (_, from) => snoozeMenu(from, (wake) => void stepFlow((m) => move(m.id, "snoozed", snoozed(wake), wake))),
    away: () => putAway(),
    shut: () => putAway(),
    big: () => enlarge(),
    reopen: () => comeBack(true),
  };

  function moreMenu(m: Mail, from: Element, byHand = true) {
    openItems(
      from,
      [
        { icon: "reply-all", label: w("replyAll"), key: "A", run: () => void reply(m, true) },
        { icon: "forward", label: w("forward"), key: "F", run: () => forward(m) },
        { icon: "list-todo", label: w("findTodos"), run: () => findTodos(m) },
        null,
        { icon: "folder-input", label: w("moveTo"), run: () => moveMenu(m, from) },
        { icon: m.unread ? "mail-open" : "mail", label: w(m.unread ? "markRead" : "markUnread"), key: "U", run: () => ((m.unread = !m.unread), paint()) },
        { icon: "shield-alert", label: w("toJunk"), run: () => move(m.id, "junk", w("doneJunk")) },
        { icon: "trash-2", label: w("toTrash"), tone: "red", run: () => move(m.id, "trash", w("doneTrash")) },
      ],
      byHand,
    );
  }

  function moveMenu(m: Mail, anchor: Element) {
    const to: { box: Box; icon: Item["icon"]; word: "inbox" | "archive" | "junk" | "trash"; done: "doneInbox" | "doneArchive" | "doneJunk" | "doneTrash" }[] = [
      { box: "inbox", icon: "inbox", word: "inbox", done: "doneInbox" },
      { box: "archive", icon: "archive", word: "archive", done: "doneArchive" },
      { box: "junk", icon: "shield-alert", word: "junk", done: "doneJunk" },
      { box: "trash", icon: "trash-2", word: "trash", done: "doneTrash" },
    ];
    openItems(anchor, to.map((t) => ({ icon: t.icon, label: w(t.word), on: m.box === t.box, run: () => m.box !== t.box && move(m.id, t.box, w(t.done)) })));
  }

  root.addEventListener("pointerdown", takeOver, true);
  win.querySelector(".d-scrim")!.addEventListener("click", foldBack);
  root.addEventListener("keydown", takeOver, true);
  root.addEventListener("click", (e) => {
    const target = e.target as Element;
    const link = target.closest(".d-mail a");
    if (link) {
      e.preventDefault();
      kit.toast(w(link.classList.contains("bad") ? "linkStopped" : "linkDemo"));
      return;
    }
    const b = target.closest<HTMLElement>("[data-do]");
    if (b?.dataset.do) acts[b.dataset.do]?.(b.dataset.arg ?? "", b);
  });

  // ---- Keys, while the window has them -------------------------------------------
  const KEYS: Record<string, [string, string]> = {
    e: ["archive", "f-done"],
    l: ["snooze", "f-later"],
    i: ["ai", "ai"],
    backspace: ["delete", "f-delete"],
    delete: ["delete", "f-delete"],
    r: ["reply", "reply"],
    s: ["star", "star"],
    t: ["translate", "translate"],
  };
  let held = false;
  document.addEventListener("pointerdown", (e) => (held = win.contains(e.target as Node)), true);
  // Pressing “undo” removes the very button that had the focus; the keys stay with the window.
  document.addEventListener("keydown", (e) => {
    if (held && document.activeElement === document.body) onKey(e);
  });
  win.addEventListener("keydown", onKey);
  function onKey(e: KeyboardEvent) {
    const target = e.target as HTMLElement;
    if (e.isComposing) return;
    const k = e.key.toLowerCase();
    if (e.key === "Escape") {
      const top = menu ?? palette ?? dialog ?? compose;
      if (top) top.close();
      else if (s.flow) go("inbox");
      else if (big) shrink();
      else return;
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if ((e.metaKey || e.ctrlKey) && k === "k") {
      e.preventDefault();
      search();
      return;
    }
    if (target.matches("a") && e.key === "Enter") return target.click();
    if (e.metaKey || e.ctrlKey || e.altKey || menu || palette || dialog || compose) return;
    const known = KEYS[k];
    if (known) {
      const name = known[s.flow ? 1 : 0];
      const button = win.querySelector<HTMLElement>(`${s.flow ? ".d-flow" : ".d-read"} [data-do="${name}"]`);
      if (!button) return;
      e.preventDefault();
      button.click();
      return;
    }
    const m = current();
    if (k === "c") void write({ title: w("newMail") });
    else if (k === "a" && m) void reply(m, true);
    else if (k === "f" && m) forward(m);
    else if (k === "u" && m) acts["row-read"](m.id, win);
    else if ((k === "arrowdown" || k === "arrowup" || k === "j" || k === "k") && !s.flow && s.view !== "todos") {
      const rows = listed(s);
      const at = rows.findIndex((x) => x.id === s.open);
      const next = rows[k === "arrowdown" || k === "j" ? at + 1 : Math.max(0, at - 1)];
      if (next && next.box !== "drafts") show(next.id);
    } else return;
    e.preventDefault();
  }

  // ---- Larger, smaller, away -------------------------------------------------------
  let big = false;
  let veil: HTMLElement | null = null;
  let still: HTMLElement[] = [];
  let zoom: Animation | null = null;

  const frame = (r: DOMRect) => ({ top: `${r.top}px`, left: `${r.left}px`, width: `${r.width}px`, height: `${r.height}px` });

  function enlarge() {
    if (big) return shrink();
    takeOver();
    if (win.classList.contains("away")) comeBack(false);
    const from = win.getBoundingClientRect();
    big = true;
    veil = el('<div class="d-veil"></div>');
    veil.addEventListener("click", () => shrink());
    veil.addEventListener("wheel", (e) => e.preventDefault(), { passive: false });
    win.before(veil);
    document.documentElement.classList.add("desk-open");
    win.classList.add("big");
    // Everything around the window waits: Tab stays inside, and a screen reader hears one thing.
    for (let n: HTMLElement = root; n !== document.body && n.parentElement; n = n.parentElement) {
      for (const other of Array.from(n.parentElement.children) as HTMLElement[]) {
        if (other === n || other.inert || other.tagName === "SCRIPT") continue;
        other.inert = true;
        still.push(other);
      }
    }
    zoom?.cancel();
    if (!reducedMotion) zoom = win.animate([frame(from), frame(win.getBoundingClientRect())], { duration: 460, easing: EASE });
    win.focus({ preventScroll: true });
    paintFrame();
    return undefined;
  }

  function shrink(now = false) {
    if (!big) return;
    big = false;
    still.forEach((n) => (n.inert = false));
    still = [];
    const from = win.getBoundingClientRect();
    const old = veil;
    veil = null;
    const settle = () => {
      if (big) return;
      win.classList.remove("big");
      document.documentElement.classList.remove("desk-open");
      old?.remove();
    };
    zoom?.cancel();
    paintFrame();
    if (reducedMotion || now) return settle();
    old?.classList.add("out");
    zoom = win.animate([frame(from), frame(root.getBoundingClientRect())], { duration: 340, easing: "cubic-bezier(0.3, 0, 0.1, 1)", fill: "forwards" });
    zoom.finished
      .then(() => {
        settle();
        zoom?.cancel();
      })
      .catch(() => old?.remove());
  }

  function putAway() {
    if (big) return shrink();
    clear();
    win.classList.add("away");
    win.inert = true;
    reopenButton.hidden = false;
    reopenButton.focus({ preventScroll: true });
    return undefined;
  }

  function comeBack(byHand: boolean) {
    win.classList.remove("away");
    win.inert = false;
    reopenButton.hidden = true;
    if (byHand) win.focus({ preventScroll: true });
  }

  // ---- Showing what it can do --------------------------------------------------------
  /** A scene starts from a tidy desk, with its mail where it belongs, whatever was done before. */
  function setScene(id: string, pane: "list" | "read" = "read") {
    let m = get(id);
    if (!m) s.mails.push((m = mailbox().find((x) => x.id === id)!));
    m.box = "inbox";
    m.wake = undefined;
    m.unread = false;
    s.seen.delete(id);
    Object.assign(s, { view: "inbox", acct: "all", filter: "all", flow: null, open: id });
    win.dataset.pane = pane;
    foldBack();
    paint();
    return m;
  }

  /** A button as it stands in the window now. In a small window some are folded away. */
  const visible = (button: string) => Array.from(win.querySelectorAll<HTMLElement>(button)).find((b) => b.getClientRects().length);

  const scenes: Record<string, (scene: Scene) => Promise<void>> = {
    async search({ wait, press, alive }) {
      setScene("review", "list");
      await wait(120);
      await press('[data-do="search"]');
      search(false);
      await palette?.type(w("tryWords"), alive);
    },
    async reply({ wait, press, alive }) {
      const m = setScene("review");
      await wait(240);
      await press('.d-bar [data-do="reply"]');
      const letter = reply(m);
      await wait(420);
      await letter.write(two(m.reply!), alive, 20);
      await wait(200);
      // Sending it is left to the visitor: the hand only shows where.
      letter.point("send", true);
      await hand.to(win.querySelector(".d-send")!);
      await wait(1500);
    },
    async snooze({ wait, press }) {
      const m = setScene("review");
      await wait(200);
      snooze(m, await press('.d-bar [data-do="snooze"]'), false);
      await wait(420);
      (await press(".d-menu button:nth-of-type(2)")).click();
    },
    async phish({ wait, press }) {
      const m = setScene("phish");
      await wait(480);
      await press('.d-risk [data-do="why"]');
      seenOf(m).why = true;
      paint();
    },
    async translate({ wait, press }) {
      const m = setScene("lars");
      await wait(420);
      await press('.d-bar [data-do="translate"]');
      await translate(m);
    },
    async todos({ wait, press }) {
      s.found.delete("review");
      const m = setScene("review");
      m.todos?.forEach((todo) => (todo.done = false));
      await wait(280);
      moreMenu(m, await press('.d-bar [data-do="more"]'), false);
      await wait(420);
      (await press(".d-menu button:nth-of-type(3)")).click();
      await wait(700);
      const list = '[data-do="view"][data-arg="todos"]';
      if (visible(list)) await press(list);
      go("todos");
    },
  };

  let played: string | null = null;
  function play(name: string, from?: Element) {
    const scene = scenes[name];
    if (!scene) return;
    played = name;
    // What the visitor was writing is kept as a draft; what a show wrote is not.
    const theirs = live;
    live = false;
    run++;
    win.classList.remove("live");
    if (win.classList.contains("away")) comeBack(false);
    clear(!theirs);
    hand.enter(from);
    const alive = kit.alive();
    async function wait(ms: number) {
      if (!reducedMotion) await pause(ms);
      if (!alive()) throw Over;
    }
    async function press(button: string) {
      const node = visible(button);
      if (!node) throw Over;
      await hand.press(node);
      await wait(0);
      return node;
    }
    scene({ wait, press, alive })
      .catch((e) => {
        if (e !== Over) throw e;
      })
      .finally(() => alive() && hand.leave());
  }

  let seen = false;
  async function arrive() {
    if (seen) return;
    seen = true;
    if (!reducedMotion) await pause(1100);
    if (!arrived) deliver();
  }

  new ResizeObserver(() => {
    fit();
    aim();
  }).observe(win);
  fit();
  paint();

  return {
    arrive: () => void arrive(),
    play,
    enlarge: () => void enlarge(),
    refresh() {
      if (!live && played) play(played);
      else {
        clear();
        paint();
      }
    },
  };
}
