// What can be done with a message, one or many at once. All of it can be undone, so nothing asks first.

import { moveSheet, snoozeSheet } from "./boxes.js";
import { Compose } from "./compose.js";
import { Boxes, Cats, Labels } from "./data.zh.js";
import { futureTime } from "./dates.zh.js";
import { tell } from "./dom.js";
import { Haptic } from "./gestures.js";
import { Bus, label, Prefs, thread } from "./mailbox.js";
import { ask } from "./menu.js";
import { Toast } from "./notices.js";

export const Mail = {
  change(ids, patch, text, opt = {}) {
    ids = [].concat(ids);
    if (!ids.length) return;
    const before = ids.map((id) => {
      const t = thread(id);
      return [t, { ...t }];
    });
    before.forEach(([t]) => Object.assign(t, typeof patch === "function" ? patch(t) : patch));
    Bus.emit();
    Haptic.tap();
    if (text)
      Toast.show(ids.length > 1 && !opt.plain ? `${text} ${ids.length} 封` : text, {
        icon: opt.icon,
        undo: opt.noUndo
          ? null
          : () => {
              before.forEach(([t, old]) => Object.assign(t, old));
              Bus.emit();
            },
      });
  },
  move(ids, box, opt) {
    const text = { archive: "已归档", trash: "已移到废纸篓", junk: "已移入垃圾邮件", inbox: "已移回收件箱" }[box];
    this.change(ids, { box, wake: null }, text, { icon: Boxes[box].icon, ...opt });
    if (box === "archive") tell("archived");
    if (box === "trash") tell("deleted");
  },
  read(ids, unread, quiet) {
    this.change(ids, { unread }, quiet ? "" : unread ? "已标为未读" : "已标为已读", {
      icon: unread ? "mail" : "mail-open",
    });
  },
  star(ids, star) {
    this.change(ids, { star }, star ? "已加星标" : "已取消星标", { icon: "star" });
  },
  snooze(ids, when) {
    this.change(ids, { box: "snoozed", wake: when }, `${futureTime(when)} 回到收件箱`, { icon: "clock", plain: true });
  },
  tag(ids, id) {
    const l = label(id);
    this.change(
      ids,
      (t) => ({ labels: t.labels.includes(id) ? t.labels.filter((x) => x !== id) : [...t.labels, id] }),
      `${thread([].concat(ids)[0]).labels.includes(id) ? "已移出" : "已归入"}「${l.name}」`,
      { icon: "tag", plain: true },
    );
  },
  run(kind, ids) {
    const t = thread([].concat(ids)[0]);
    ({
      archive: () => this.move(ids, t.box === "archive" ? "inbox" : "archive"),
      trash: () =>
        Prefs.confirmTrash
          ? ask({
              title: "移到废纸篓？",
              text: "30 天内都能在废纸篓里找回。",
              buttons: [
                { label: "移到废纸篓", kind: "warn", run: () => this.move(ids, "trash") },
                { label: "取消", cancel: true },
              ],
            })
          : this.move(ids, "trash"),
      read: () => this.read(ids, !t.unread, true),
      star: () => this.star(ids, !t.star),
      snooze: () => snoozeSheet(ids),
      move: () => moveSheet(ids),
    })[kind]();
  },
};

/** What a swipe on a row can do. */
export const SwipeKinds = {
  archive: { label: "归档", icon: "archive", cls: "arch", out: true },
  trash: { label: "删除", icon: "trash-2", cls: "del", out: true },
  read: { label: "已读", icon: "mail-open", cls: "read" },
  snooze: { label: "稍后", icon: "clock", cls: "snooze" },
  star: { label: "星标", icon: "star", cls: "star" },
  move: { label: "移动", icon: "folder-input", cls: "move" },
  more: { label: "更多", icon: "ellipsis", cls: "more" },
};

/** The menu for one message, in lists and in the reader. */
export function mailMenu(t, { quick } = {}) {
  return [
    ...(quick
      ? [
          {
            row: [
              { label: "回复", icon: "reply", run: () => Compose.reply(t) },
              { label: "全部回复", icon: "reply-all", run: () => Compose.reply(t, "all") },
              { label: "转发", icon: "forward", run: () => Compose.reply(t, "fwd") },
            ],
          },
        ]
      : []),
    {
      label: t.unread ? "标为已读" : "标为未读",
      icon: t.unread ? "mail-open" : "mail",
      run: () => Mail.read(t.id, !t.unread),
    },
    { label: t.star ? "取消星标" : "加星标", icon: "star", fill: t.star, run: () => Mail.star(t.id, !t.star) },
    { label: "稍后处理…", icon: "clock", run: () => snoozeSheet(t.id) },
    "-",
    { label: "分类与标签", icon: "tag", items: tagItems(t) },
    { label: "移动到…", icon: "folder-input", run: () => moveSheet(t.id) },
    t.box !== "inbox"
      ? { label: "移回收件箱", icon: "inbox", run: () => Mail.move(t.id, "inbox") }
      : { label: "归档", icon: "archive", run: () => Mail.move(t.id, "archive") },
    "-",
    ...(t.box === "junk" ? [] : [{ label: "移入垃圾邮件", icon: "shield-alert", run: () => Mail.move(t.id, "junk") }]),
    { label: "删除", icon: "trash-2", red: true, run: () => Mail.run("trash", t.id) },
  ];
}

export const tagItems = (t) => [
  ...Labels.filter((l) => l.acct === t.acct).map((l) => ({
    label: l.name,
    dot: l.color,
    on: t.labels.includes(l.id),
    run: () => Mail.tag(t.id, l.id),
  })),
  "-",
  ...Cats.slice(2, 9).map((c) => ({
    label: c.name,
    on: t.cat === c.id,
    run: () => Mail.change(t.id, { cat: c.id }, `以后这类邮件归到「${c.name}」`, { icon: "tag", plain: true }),
  })),
];
