import { ACCOUNTS, CODE, LABELS, landscape, type Account, type Mail, type View } from "./data";
import { icon, type IconName } from "./icons";
import { avatar, esc, fullTime, group, shortTime, tool, type Kit } from "./kit";
import type { Word } from "./words";

// Everything the three panes show, as strings. desk.ts decides when each piece is due for a new one.

export type Filter = "all" | "unread" | "files" | "reply";

/** What the reader has been asked to show for one mail. */
export interface Seen {
  translated?: boolean;
  translating?: boolean;
  why?: boolean;
  /** Its pictures were asked for, though the setting holds them back. */
  pictures?: boolean;
  people?: boolean;
  parts?: Set<number>;
}

export interface State {
  mails: Mail[];
  view: View;
  acct: "all" | Account;
  filter: Filter;
  open: string | null;
  dark: boolean;
  dense: boolean;
  /** Pictures from the internet stay out until they are asked for. */
  block: boolean;
  safety: boolean;
  code: boolean;
  labels: boolean;
  /** Mails whose to-dos have been picked out. */
  found: Set<string>;
  seen: Map<string, Seen>;
  /** One by one: the mails still waiting, and how many have been dealt with. */
  flow: { queue: string[]; done: number; total: number } | null;
}

export const lastPart = (m: Mail) => m.parts[m.parts.length - 1];
const hasFiles = (m: Mail) => m.parts.some((part) => part.files?.length);

function belongs(s: State, m: Mail, view: View) {
  if (s.acct !== "all" && m.acct !== s.acct) return false;
  if (view === "starred") return !!m.star && m.box !== "trash" && m.box !== "junk";
  if (view === "todos") return s.found.has(m.id) && m.box !== "trash";
  if (view.startsWith("label:")) return m.label === view.slice(6) && m.box !== "trash";
  return m.box === view;
}

function passes(s: State, m: Mail) {
  if (s.view !== "inbox" || s.filter === "all") return true;
  if (s.filter === "unread") return !!m.unread || m.id === s.open;
  return s.filter === "files" ? hasFiles(m) : !!m.needsReply;
}

export const listed = (s: State) => s.mails.filter((m) => belongs(s, m, s.view) && passes(s, m)).sort(newest);

function newest(a: Mail, b: Mail) {
  const [ad, at] = lastPart(a).at.split(" ");
  const [bd, bt] = lastPart(b).at.split(" ");
  return Number(ad) - Number(bd) || bt.localeCompare(at);
}

export const VIEWS: { view: View; icon: IconName; word: Word }[] = [
  { view: "inbox", icon: "inbox", word: "inbox" },
  { view: "starred", icon: "star", word: "starred" },
  { view: "snoozed", icon: "clock", word: "snoozed" },
  { view: "todos", icon: "list-todo", word: "todos" },
  { view: "sent", icon: "send", word: "sent" },
  { view: "drafts", icon: "file-text", word: "drafts" },
  { view: "archive", icon: "archive", word: "archive" },
  { view: "junk", icon: "shield-alert", word: "junk" },
  { view: "trash", icon: "trash-2", word: "trash" },
];

export function viewName(s: State, k: Kit) {
  const label = s.view.startsWith("label:") && LABELS[s.view.slice(6)];
  return label ? k.two(label.name) : k.w(VIEWS.find((v) => v.view === s.view)!.word);
}

// ---- Sidebar ----------------------------------------------------------------

export function sideHtml(s: State, k: Kit) {
  const who = s.acct === "all" ? null : ACCOUNTS[s.acct];
  const nav = VIEWS.map(({ view, icon: name, word }, i) => {
    const all = s.mails.filter((m) => belongs(s, m, view));
    const n = view === "inbox" ? all.filter((m) => m.unread).length : view === "drafts" ? all.length : 0;
    const on = s.view === view;
    return `${i === 4 ? "<hr />" : ""}<button type="button" class="d-nav" data-do="view" data-arg="${view}" title="${k.w(word)}" ${on ? 'aria-current="page"' : ""}>${icon(name, 17)}<span>${k.w(word)}</span>${n ? `<b>${n}</b>` : ""}</button>`;
  }).join("");
  const labels = Object.entries(LABELS)
    .map(([id, l]) => `<button type="button" class="d-nav sub" data-do="view" data-arg="label:${id}" ${s.view === `label:${id}` ? 'aria-current="page"' : ""}><i style="background:${l.tint}"></i><span>${esc(k.two(l.name))}</span></button>`)
    .join("");
  return `
    <button type="button" class="d-acct" data-do="acct" aria-haspopup="menu" title="${k.w("allMail")}">
      ${who ? `<i class="d-acct-dot" style="background:${who.tint}"></i>` : icon("layers", 17)}
      <span><b>${who ? esc(k.two(who.name)) : k.w("allMail")}</b><small>${who ? who.email : k.w("accounts")}</small></span>${icon("chevron-down", 14)}
    </button>
    ${nav}
    <button type="button" class="d-nav fold" data-do="labels" aria-expanded="${s.labels}">${icon("chevron-right", 13)}<span>${k.w("labels")}</span></button>
    ${s.labels ? labels : ""}`;
}

// ---- List -------------------------------------------------------------------

export function listHeadHtml(s: State, k: Kit, rows: Mail[]) {
  const focusable = s.view === "inbox" && rows.length > 0;
  return `
    <div class="d-pill d-menu-button">${tool("panel-left", "side", k.w("sidebar"))}</div><h3>${esc(viewName(s, k))}</h3><em>${rows.length || ""}</em>
    ${focusable ? `<button type="button" class="d-pill text" data-do="focus">${icon("list-todo", 15)}<span>${k.w("focus")}</span></button>` : "<i></i>"}
    <div class="d-pill d-alone">${tool("search", "search", k.w("search"))}${tool("square-pen", "compose", k.w("compose"))}</div>
    <div class="d-pill">${tool("refresh-cw", "refresh", k.w("refresh"))}${tool(s.dense ? "layout-list" : "rows-3", "density", k.w("density"), `aria-pressed="${s.dense}"`)}</div>`;
}

export function chipsHtml(s: State, k: Kit) {
  if (s.view !== "inbox") return "";
  const chip = (f: Filter, word: Word) => `<button type="button" class="d-chip" data-do="chip" data-arg="${f}" aria-pressed="${s.filter === f}">${k.w(word)}</button>`;
  const unread = s.mails.some((m) => m.box === "inbox" && m.unread);
  return `${chip("all", "chipAll")}${chip("unread", "chipUnread")}${chip("files", "chipFiles")}${chip("reply", "chipReply")}
    ${unread ? `<button type="button" class="d-readall" data-do="readall" title="${k.w("readAll")}" aria-label="${k.w("readAll")}">${icon("check-check", 14)}<span>${k.w("readAll")}</span></button>` : ""}`;
}

export function codeHtml(s: State, k: Kit, copied: boolean) {
  if (s.view !== "inbox" || s.filter !== "all" || !s.code || s.acct === "work") return "";
  return `<span class="d-code-key">${icon("key-round", 15)}</span>
    <span class="d-code-text"><small>${esc(k.two(CODE.from))} · ${k.w("codeOf")}</small><b>${CODE.digits}</b></span>
    <button type="button" class="d-copy${copied ? " done" : ""}" data-do="copycode">${icon(copied ? "check" : "copy", 13)}<span>${k.w(copied ? "copied" : "copy")}</span></button>`;
}

export const rowGroup = (s: State, k: Kit, m: Mail) => (s.view === "snoozed" ? "" : k.w(group(lastPart(m).at)));

export function rowHtml(s: State, k: Kit, m: Mail) {
  const from = k.two(m.from);
  const n = m.parts.length;
  const time = m.box === "snoozed" && m.wake ? `<time class="wake">${esc(k.two(m.wake))}</time>` : `<time>${shortTime(lastPart(m).at, k.lang())}</time>`;
  const inTrash = m.box === "trash";
  return `
    <button type="button" class="d-row-main" data-do="open" data-arg="${m.id}" ${s.open === m.id ? 'aria-current="true"' : ""}>
      <i class="d-new"></i>${avatar(from)}
      <span class="d-row-text">
        <span class="d-row-top"><b>${esc(from)}</b>${n > 1 ? `<em>${n}</em>` : ""}<span>${hasFiles(m) ? icon("paperclip", 12) : ""}${m.star ? `<i class="d-starred">${icon("star", 12)}</i>` : ""}${time}</span></span>
        <span class="d-row-subject">${m.box === "drafts" ? `<i class="d-draft">${k.w("draftTag")}</i>` : ""}${esc(k.two(m.subject) || k.w("newMail"))}</span>
        <span class="d-row-preview">${esc(k.two(m.preview))}</span>
      </span>
    </button>
    <span class="d-row-acts">
      ${inTrash ? tool("inbox", "row-inbox", k.w("toInbox"), `data-arg="${m.id}"`) : tool("archive", "row-archive", k.w("archiveIt"), `data-arg="${m.id}"`)}
      ${tool(m.unread ? "mail-open" : "mail", "row-read", k.w(m.unread ? "markRead" : "markUnread"), `data-arg="${m.id}"`)}
      ${inTrash ? "" : tool("trash-2", "row-delete", k.w("deleteIt"), `data-arg="${m.id}" data-tone="red"`)}
    </span>`;
}

/** One line per thing to do, each leading back to the mail it came from. */
export function todoRowsHtml(s: State, k: Kit, rows: Mail[]) {
  return rows
    .map(
      (m) => `<li class="d-todo-group"><button type="button" class="d-todo-from" data-do="open" data-arg="${m.id}" ${s.open === m.id ? 'aria-current="true"' : ""}>${avatar(k.two(m.from))}<b>${esc(k.two(m.from))}</b><span>${esc(k.two(m.subject))}</span></button>${todosHtml(k, m)}</li>`,
    )
    .join("");
}

const todosHtml = (k: Kit, m: Mail) =>
  (m.todos ?? [])
    .map((t, i) => `<button type="button" class="d-todo" role="checkbox" aria-checked="${!!t.done}" data-do="todo" data-arg="${m.id}:${i}"><i>${icon("check", 12)}</i><span>${esc(k.two(t.text))}</span></button>`)
    .join("");

export function emptyHtml(s: State, k: Kit) {
  const [name, title, sub]: [IconName, Word, Word | null] =
    s.view === "inbox" ? ["inbox", "emptyInbox", "emptyInboxSub"] : s.view === "todos" ? ["list-todo", "emptyTodos", "emptyTodosSub"] : ["mail", "emptyList", null];
  return `<div class="d-empty">${icon(name, 22)}<b>${k.w(title)}</b>${sub ? `<small>${k.w(sub)}</small>` : ""}</div>`;
}

// ---- Reader -----------------------------------------------------------------

export function barHtml(k: Kit, m: Mail | undefined, seen: Seen, keyName: string) {
  const search = `<button type="button" class="d-pill text d-find" data-do="search" title="${k.w("search")}">${icon("search", 15)}<span>${k.w("search")}</span><kbd>${keyName}K</kbd></button>`;
  const compose = `<div class="d-pill">${tool("square-pen", "compose", k.w("compose"))}</div>`;
  const back = `<div class="d-pill d-back">${tool("arrow-left", "back", k.w("back"))}</div>`;
  if (!m) return `${compose}<i></i>${search}`;
  const lang = seen.translated ? 'aria-pressed="true"' : 'aria-pressed="false"';
  return `${back}${compose}
    <div class="d-pill">
      ${m.box === "archive" || m.box === "trash" || m.box === "junk" ? tool("inbox", "inbox", k.w("toInbox")) : tool("archive", "archive", k.w("archiveIt"))}
      <button type="button" class="d-tool wide" data-do="snooze" aria-haspopup="menu" aria-label="${k.w("snoozeIt")}" title="${k.w("snoozeIt")}">${icon("clock", 16)}${icon("chevron-down", 12)}</button>
      ${tool("trash-2", "delete", k.w("deleteIt"))}
    </div>${search}<i></i>
    <div class="d-pill">
      ${tool("reply", "reply", k.w("reply"))}
      ${tool("star", "star", k.w("star"), `aria-pressed="${!!m.star}" data-tone="amber"`)}
      ${tool("sparkles", "ai", k.w("ai"))}
      ${tool("languages", "translate", k.w("translate"), lang)}
    </div>
    <div class="d-pill">${tool("ellipsis", "more", k.w("more"), 'aria-haspopup="menu"')}</div>`;
}

export function headHtml(k: Kit, m: Mail, seen: Seen) {
  const part = lastPart(m);
  const mine = part.from[0] === "我";
  const from = mine ? ACCOUNTS[m.acct].who : part.from;
  const email = mine ? ACCOUNTS[m.acct].email : m.email;
  const label = m.label && LABELS[m.label];
  const subject = seen.translated && m.subjectT ? m.subjectT : m.subject;
  return `${avatar(k.two(from))}
    <div class="d-head-text">
      <p class="d-head-from"><b>${esc(k.two(from))}</b><small>&lt;${email}&gt;</small><time>${fullTime(part.at, k.lang())}</time></p>
      <h4>${esc(k.two(subject))}${label ? `<button type="button" class="d-label" data-do="view" data-arg="label:${m.label}"><i style="background:${label.tint}"></i>${esc(k.two(label.name))}</button>` : ""}</h4>
      <button type="button" class="d-people-line" data-do="people" aria-expanded="${!!seen.people}">${k.w("to")} ${esc(k.two(part.to))}${icon("chevron-down", 12)}</button>
      ${seen.people ? `<p class="d-people-more">${k.w("from")} ${esc(k.two(from))} &lt;${email}&gt;<br />${k.w("viaAccount")} ${ACCOUNTS[m.acct].email}</p>` : ""}
    </div>`;
}

export function riskHtml(s: State, k: Kit, m: Mail, seen: Seen) {
  if (!m.risk || !s.safety) return "";
  const why = (m.finds ?? []).map(([title, sub]) => `<li><b>${esc(k.two(title))}</b><span>${esc(k.two(sub))}</span></li>`).join("");
  return `<div class="d-risk ${m.risk}">
      <div class="d-risk-top">${icon("shield-alert", 16)}<b>${k.w(m.risk === "high" ? "riskHigh" : "riskMid")}</b>
        <button type="button" data-do="why" aria-expanded="${!!seen.why}">${k.w(seen.why ? "riskHide" : "riskWhy")}</button>
        ${m.box === "junk" ? `<button type="button" data-do="inbox">${k.w("notJunk")}</button>` : `<button type="button" class="red" data-do="junk">${k.w("toJunk")}</button>`}
      </div>
      <div class="d-why${seen.why ? " open" : ""}"><ul>${why}</ul></div>
    </div>`;
}

export function noteHtml(s: State, k: Kit, m: Mail, seen: Seen) {
  const lines: string[] = [];
  const foreign = m.foreign && k.two(m.foreign);
  if (foreign && (seen.translating || seen.translated)) {
    lines.push(
      seen.translating
        ? `<p class="d-note busy">${icon("languages", 14)}<span>${k.w("translating")}</span></p>`
        : `<p class="d-note">${icon("languages", 14)}<span>${k.w("translatedFrom")}${k.lang() === "zh" ? "" : " "}${esc(foreign)}</span><button type="button" data-do="translate">${k.w("showOriginal")}</button></p>`,
    );
  }
  const held = heldBack(s, m, seen);
  if (held) {
    lines.push(
      `<p class="d-note">${icon("image-off", 14)}<span>${k.w("held").replace("{n}", String(held))}</span><button type="button" data-do="pictures">${k.w("showPictures")}</button></p>`,
    );
  }
  if (m.trackers) lines.push(`<p class="d-note">${icon("shield-check", 14)}<span>${k.w("trackers")} × ${m.trackers}</span></p>`);
  return lines.join("");
}

/** How many pictures of a mail the setting is holding back. */
const heldBack = (s: State, m: Mail, seen: Seen) =>
  s.block && !seen.pictures ? lastPart(m).body[0].split('class="em-chart"').length - 1 : 0;

export function bodyHtml(s: State, k: Kit, m: Mail, seen: Seen) {
  const part = lastPart(m);
  const text = seen.translated && part.translated ? part.translated : part.body;
  return `<div class="d-mail${seen.translating ? " translating" : ""}${heldBack(s, m, seen) ? " held" : ""}">${k.two(text)}</div>${filesHtml(k, m, m.parts.length - 1)}`;
}

function filesHtml(k: Kit, m: Mail, i: number) {
  const files = m.parts[i].files ?? [];
  if (!files.length) return "";
  const photos = files.every((f) => f.kind === "photo");
  return `<div class="${photos ? "d-photos" : "d-attach"}">${files
    .map((f) =>
      f.kind === "photo"
        ? `<button type="button" data-do="photo" data-arg="${f.scene ?? 0}" aria-label="${esc(k.two(f.name))}">${landscape(f.scene ?? 0)}<span>${esc(k.two(f.name))}</span></button>`
        : `<button type="button" class="d-file" data-do="file"><i class="${f.kind}">${icon("file-text", 16)}</i><span><b>${esc(k.two(f.name))}</b><small>${f.size}</small></span></button>`,
    )
    .join("")}</div>`;
}

/** The rest of the conversation, folded, newest first. */
export function olderHtml(k: Kit, m: Mail, seen: Seen) {
  if (m.parts.length < 2) return "";
  const rows = m.parts
    .slice(0, -1)
    .map((part, i) => {
      const from = k.two(part.from[0] === "我" ? ACCOUNTS[m.acct].who : part.from);
      const open = !!seen.parts?.has(i);
      const body = k.two(part.body);
      return `<li class="${open ? "open" : ""}"><button type="button" data-do="part" data-arg="${i}" aria-expanded="${open}">${avatar(from)}<b>${esc(from)}</b><span>${body.replace(/<[^>]+>/g, " ")}</span><time>${fullTime(part.at, k.lang())}</time></button><div><div class="d-mail">${body}${filesHtml(k, m, i)}</div></div></li>`;
    })
    .reverse()
    .join("");
  return `<p>${k.w("older")}</p><ul>${rows}</ul>`;
}

// ---- One by one -------------------------------------------------------------

export function flowTopHtml(s: State, k: Kit) {
  const f = s.flow!;
  const fill = (word: Word, n: number) => k.w(word).replace("{n}", `<b>${n}</b>`);
  return `<div class="d-pill">${tool("arrow-left", "f-exit", k.w("flowBack"))}</div><span>${fill("flowLeft", f.queue.length)}</span><i></i><span>${fill("flowToday", f.done)}</span><u style="transform:scaleX(${f.total ? f.done / f.total : 1})"></u>`;
}

export function flowBarHtml(k: Kit, m: Mail, seen: Seen) {
  const key = (name: string) => `<kbd>${name}</kbd>`;
  return `<button type="button" class="go" data-do="f-done">${icon("archive", 15)}<span>${k.w("done")}</span>${key("E")}</button>
    <button type="button" data-do="f-later" data-tone="amber" aria-haspopup="menu">${icon("clock", 15)}<span>${k.w("later")}</span>${key("L")}</button><hr />
    <button type="button" data-do="ai" data-tone="blue">${icon("sparkles", 15)}<span>${k.w("ai")}</span>${key("I")}</button>
    <button type="button" data-do="translate" aria-pressed="${!!seen.translated}">${icon("languages", 15)}<span>${k.w("translate")}</span>${key("T")}</button>
    <button type="button" data-do="reply">${icon("reply", 15)}<span>${k.w("reply")}</span>${key("R")}</button><hr />
    <button type="button" class="bare" data-do="star" data-tone="amber" aria-pressed="${!!m.star}" aria-label="${k.w("star")}">${icon("star", 15)}${key("S")}</button>
    <button type="button" class="bare" data-do="f-delete" aria-label="${k.w("deleteIt")}">${icon("trash-2", 15)}${key("⌫")}</button>`;
}

export function flowEndHtml(s: State, k: Kit) {
  return `<div class="d-flow-end"><span>${icon("circle-check", 24)}</span><h4>${k.w("flowEnd")}</h4><p>${k.w("flowEndSub").replace("{n}", String(s.flow!.done))}</p><button type="button" class="d-pill text" data-do="f-exit">${icon("arrow-left", 15)}<span>${k.w("flowBack")}</span></button></div>`;
}
