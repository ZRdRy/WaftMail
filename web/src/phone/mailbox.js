// The mailbox while the page is open: everything the lists, the reader and the settings change.
// It starts over with the page; nothing is kept and nothing is sent anywhere.

import { Accounts, Boxes, CodeMail, Contacts, Labels, Letters, Tasks } from "./data.zh.js";

export const acct = (id) => Accounts.find((a) => a.id === id);
export const label = (id) => Labels.find((l) => l.id === id);
export const contact = (name) => Contacts.find((c) => c.name === name);

for (const t of [...Letters, CodeMail]) {
  t.email ||= contact(t.from)?.email || "someone@example.com";
  t.labels ||= [];
  t.at = t.msgs[t.msgs.length - 1].at;
}

export let Threads = structuredClone(Letters);
export let Todos = structuredClone(Tasks);
export const setThreads = (list) => {
  Threads = list;
};
export const setTodos = (list) => {
  Todos = list;
};
export const thread = (id) => Threads.find((t) => t.id === id);

export const Prefs = {
  density: "cozy",
  preview: 1,
  openRead: true,
  notify: true,
  notifyDetail: true,
  refresh: true,
  otpTop: true,
  badge: true,
  replyArchive: false,
  confirmTrash: false,
  afterDone: "list",
  lock: false,
  swipeL1: "archive",
  swipeL2: "trash",
  swipeR1: "read",
  swipeR2: "snooze",
  blockImg: true,
  blockTrack: true,
  aiReview: false,
  dim: true,
  size: 1,
  undo: 10,
  sign: true,
  from: "work",
  trWhen: "ask",
  trEngine: "online",
  ai: true,
  aiProvider: "own",
  aiPhish: true,
  aiReplyOn: true,
  aiSort: true,
  todoAuto: true,
  icloud: false,
  webdav: false,
};

export const Seed = { accts: structuredClone(Accounts), labels: structuredClone(Labels), code: { ...CodeMail } };

/** Puts back mail that a walk through the features needs, without undoing the rest. */
export function restore(id) {
  const old = structuredClone(Letters.find((t) => t.id === id));
  const t = thread(id);
  if (t) Object.assign(t, old, { star: t.star, labels: t.labels });
  else setThreads([...Threads, old]);
}

/** Tells every open list and page that something changed. */
export const Bus = {
  fns: new Set(),
  on(f) {
    this.fns.add(f);
    return () => this.fns.delete(f);
  },
  emit() {
    this.fns.forEach((f) => f());
  },
};

/** Which mailbox the lists show, or "all". */
export const Scope = { acct: "all" };

export const inAcct = (t, a = Scope.acct) => a === "all" || t.acct === a;
export const inBox = (t, box) =>
  box === "star"
    ? t.star && t.box !== "trash" && t.box !== "junk"
    : box.startsWith("l:")
      ? t.labels.includes(box.slice(2)) && t.box !== "trash"
      : t.box === box;
export const boxName = (box) => (box.startsWith("l:") ? label(box.slice(2)).name : Boxes[box].name);
export const countOf = (box, a = Scope.acct) => {
  const l = Threads.filter((t) => inBox(t, box) && inAcct(t, a));
  return box === "inbox" || box === "junk" ? l.filter((t) => t.unread).length : l.length;
};

export const attOf = (t) => t.msgs.flatMap((m) => m.atts || []);
export const hasAtt = (t) => attOf(t).length || t.msgs.some((m) => m.photos);
export const fileIcon = (k) => ({ pdf: "file-text", xls: "file-spreadsheet", img: "image" })[k] || "file";
