// Mounts the current React main window on the synthetic data in fixtures/ui/main-window.json,
// with a mocked backend, so the WebView interface can be captured as the reference the GPUI
// client is compared against. Nothing here talks to a real account or the network.
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { MotionGlobalConfig } from "motion/react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { toast } from "sonner";
import { App } from "@/App";
import { uiText } from "@/i18n";
import { useWaftmailStore, type SettingsTab } from "@/store/useWaftmailStore";
import type { Account, Folder, MessageDetail, ThreadDetail, ThreadSummary } from "@/types/mail";
import "@/styles/index.css";
import data from "../fixtures/ui/main-window.json";
/** `list_provider_presets` as the native build answers it (no OAuth client id in this build). */
import providerPresets from "./provider-presets.json";
import nativeCargo from "../apps/waftmail/Cargo.toml?raw";
/** Settings › 账号's WebDAV 同步 card in each of its states (`settings-webdav…`). */
import { openWebDavDemo, webdavAnswer } from "./webdav-demos";
// The first run: the tour's steps and the welcome scene (first-run-demos.ts).
import { isFirstRunDemo, openFirstRunDemo } from "./first-run-demos";
/** The reader's SecurityCard in each of its states and the list's shields (`security-…`). */
import { openSecurityDemo, prepareSecurityDemo, securityAnswer, securityRiskFor } from "./security-demos";
/** The decision model's filters, badges, tags and settings, and 待办事项 (`triage-…`, `todos…`). */
import { isTriageDemo, isTriageSettingsDemo, openTriageDemo, triageIpc } from "./triage-demos";
/** The in-app update's card, notes and 检查更新 (`update-…`). */
import { isUpdateDemo, openUpdateDemo, updateAnswer } from "./update-demos";
/** The reader's 更多 menu export actions and attachment sheets (`reader-export-…`). */
import { exportAnswer, exportDetail, isExportDemo, openExportDemo } from "./reader-export-demos";

const bodies = import.meta.glob("../fixtures/mail/*.html", { query: "?raw", import: "default", eager: true }) as Record<string, string>;
const body = (name: string) => bodies[`../fixtures/mail/${name}.html`] ?? "";

const [y, mo, d, h, mi] = data.now;
const NOW = new Date(y, mo - 1, d, h, mi).getTime();

function fixClock() {
  const Real = Date;
  class FixedDate extends Real {
    constructor(...args: unknown[]) {
      if (args.length === 0) super(NOW);
      else super(...(args as [number]));
    }
    static now() { return NOW; }
  }
  (globalThis as { Date: DateConstructor }).Date = FixedDate as unknown as DateConstructor;
}

const capabilities = { labels: true, threading: "native", serverSearch: true, drafts: true, sendAs: false, changeStream: "idle", realtime: "idle" };
const accounts: Account[] = data.accounts.map((a) => ({
  ...a,
  provider: a.provider as Account["provider"],
  authMethod: a.authMethod as Account["authMethod"],
  signature: "",
  serverConfig: { imapHost: "imap.example.test", imapPort: 993, imapTls: true, smtpHost: "smtp.example.test", smtpPort: 465, smtpTls: "tls", needsImapId: false },
  capabilities,
  needsReauth: false,
  lastSyncedAt: NOW - 60_000,
  createdAt: NOW - 400 * 86_400_000,
}));
type FixtureFolder = (typeof data.folders)[number] & { color?: string; system?: boolean; hidden?: boolean };
const toFolder = (f: FixtureFolder, i: number): Folder => ({
  id: `${f.accountId}:${f.role === "label" ? f.name : f.role}`,
  accountId: f.accountId, name: f.name, remoteName: f.name, role: f.role,
  color: f.color ?? null,
  unreadCount: f.unread, totalCount: f.total, isPinned: false, sortOrder: i,
  isSystem: f.system ?? f.role !== "label", isHidden: f.hidden ?? false,
});
let folders: Folder[] = data.folders.map(toFolder);

/**
 * The "sidebar-tree" demos' extra labels for Alex Chen's Gmail (the native client's
 * `sidebar::TREE_FOLDERS`): nested Gmail labels, a system label, and a hidden one.
 */
const TREE_FOLDERS: FixtureFolder[] = [
  { accountId: "acct-personal", role: "label", name: "工作", unread: 0, total: 2 },
  { accountId: "acct-personal", role: "label", name: "工作/客户", unread: 2, total: 5, color: "#0088FF" },
  { accountId: "acct-personal", role: "label", name: "工作/客户/2026", unread: 0, total: 1 },
  { accountId: "acct-personal", role: "label", name: "工作/周报", unread: 0, total: 3 },
  { accountId: "acct-personal", role: "label", name: "重要", unread: 1, total: 4, system: true },
  { accountId: "acct-personal", role: "label", name: "社交", unread: 0, total: 9, system: true, hidden: true },
];

function summary(t: (typeof data.threads)[number]): ThreadSummary {
  const account = accounts.find((a) => a.id === t.account)!;
  return {
    id: t.id, accountId: account.id, accountColor: account.color, accountEmail: account.email,
    subject: t.subject, snippet: t.snippet, participants: [{ name: t.from[0], email: t.from[1] }],
    lastDate: NOW - t.ago * 60_000, messageCount: t.count ?? 1, isUnread: !!t.unread,
    isStarred: !!t.starred, isImportant: false, inInbox: !allInTrash, isArchived: false, isTrash: allInTrash,
    isSpam: false, isSent: false, isDraft: false, hasAttachments: !!t.attachments, trackerCount: 0,
    otpCode: t.otp ?? null, labels: t.labels ?? [], folderId: `${account.id}:inbox`,
    securityRisk: securityRiskFor(t.id),
  };
}

function detail(t: (typeof data.threads)[number]): ThreadDetail {
  const s = summary(t);
  const html = body(t.fixture);
  return {
    summary: s,
    messages: [{
      id: t.id + "-m1", threadId: t.id, accountId: s.accountId, rfcMessageId: t.id + "@example.test",
      subject: t.subject, snippet: t.snippet, from: s.participants[0], replyTo: null,
      to: [{ name: accounts.find((a) => a.id === t.account)!.displayName, email: s.accountEmail }],
      cc: [], bcc: [], date: s.lastDate, isUnread: s.isUnread, isStarred: s.isStarred, isDraft: false,
      bodyVersion: 1, htmlBody: html, textBody: t.snippet, trackerCount: 0, trackerVendors: [],
      otpCode: s.otpCode, attachments: [],
    }],
  };
}

/**
 * `earlier_message` in waftmail-core/src/sample.rs: the body of a conversation's earlier
 * message (html, and the text its snippet is).
 */
function earlierMessage(from: string, to: string, subject: string, n: number, count: number) {
  const text = `Hi ${to}, a note on "${subject}" (${n} of ${count} in this conversation). Thanks, ${from}`;
  const html = `<div style="font-family:-apple-system,sans-serif;line-height:1.6"><p>Hi ${to},</p>`
    + `<p>A note on “${subject}” (${n} of ${count} in this conversation).</p><p>Thanks,<br>${from}</p></div>`;
  return { html, text };
}

/**
 * What the "thread" comparisons add to the seeded database with sqlite3 (see
 * native/scripts/seed-thread-extras.sh), by message number: two attachments on message 3 and
 * two people in Cc on message 4.
 */
const THREAD_EXTRAS: Record<number, Pick<MessageDetail, "attachments"> | Pick<MessageDetail, "cc">> = {
  3: {
    attachments: [
      ["eu-cluster-rollback-plan-final-v3-reviewed.pdf", "application/pdf", 182_340],
      ["migration-timeline.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", 48_212],
    ].map(([filename, mimeType, size], n) => ({
      id: `m3:att:${n}`, messageId: "", filename: filename as string, mimeType: mimeType as string,
      size: size as number, isInline: false, contentId: null, localPath: null, previewDataUrl: null,
    })),
  },
  4: { cc: [{ name: "Jonas Weber", email: "jonas@lumen.example" }, { name: "Mei Tan", email: "mei@lumen.example" }] },
};

/**
 * A conversation of several messages for the "thread" demos, as `waftmail-native --data-dir …
 * --seed` stores it (waftmail-core/src/sample.rs): the fixture's message last, after earlier
 * ones that alternate with the account owner's replies, 47 minutes apart; every message with
 * the local security check's "safe" verdict, as the database has it; and THREAD_EXTRAS.
 */
function conversation(t: (typeof data.threads)[number]): ThreadDetail {
  const s = summary(t);
  const account = accounts.find((a) => a.id === t.account)!;
  const owner = { name: account.displayName, email: account.email };
  const sender = s.participants[0];
  const count = t.count ?? 1;
  const messages: MessageDetail[] = [];
  for (let index = 0; index < count; index++) {
    const fromEnd = count - 1 - index;
    const last = fromEnd === 0;
    const byOwner = fromEnd % 2 === 1;
    const [from, to] = byOwner ? [owner, sender] : [sender, owner];
    const { html, text } = last ? { html: body(t.fixture), text: t.snippet } : earlierMessage(from.name, to.name, t.subject, index + 1, count);
    const id = `${t.id}-m${index + 1}`;
    messages.push({
      id, threadId: t.id, accountId: s.accountId, rfcMessageId: `${t.id}.${index + 1}@example.test`,
      subject: t.subject, snippet: text, from, replyTo: null, to: [to], cc: [], bcc: [],
      date: s.lastDate - fromEnd * 47 * 60_000, isUnread: last && s.isUnread, isStarred: last && s.isStarred,
      isAnswered: !last && !byOwner, isDraft: false, bodyVersion: 1, htmlBody: html, textBody: text,
      trackerCount: 0, trackerVendors: [], otpCode: null, attachments: [],
      securityAnalysis: {
        messageId: id, riskLevel: "safe", score: 0, summary: "本封邮件的本地规则检查未发现明显风险。",
        senderVerdict: `发件人 ${from.email} 格式与字符集正常。`, domainVerdict: "域名记录尚未取得，已完成本地规则检查。",
        recommendation: "涉及登录、付款或敏感资料时，请另行核实对方身份。", findings: [],
        domainHealth: { domain: from.email.split("@")[1], punycode: null, hasMx: null, hasSpf: null, dmarcPolicy: null, dmarcFound: null, checkedLive: false },
        analyzedAt: NOW,
      },
      ...THREAD_EXTRAS[index + 1],
    } as MessageDetail);
  }
  return { summary: s, messages };
}

export interface MountOptions {
  theme: "light" | "dark";
  language: string;
  select?: string;
  /** Opens a menu or dialog once the window is ready: "menu", "snooze", "snooze-popover", "spam", or the reader's 更多操作 menu ("reader-menu", with "reader-menu-move" its 移到 submenu). */
  demo?: "menu" | "snooze" | "snooze-popover" | "spam" | "toast" | "toasts" | "toast-loading" | "toast-samples-removed" | "reader-menu" | "reader-menu-move" | "reader-menu-move-recent"
    | "custom-snooze" | "custom-snooze-error"
    /** Settings opened on a tab (`setSettingsOpen(true, tab)`), as the macOS desktop app shows it. */
    | `settings-${string}`
    /** V: the 移到文件夹 picker, with 账单 used before ("-recent"), a search ("-query") or one that matches nothing ("-empty"). */
    | "move-picker" | "move-picker-recent" | "move-picker-query" | "move-picker-empty"
    /** ⌘K: the command palette, empty or with a query typed ("lumen": mail results; "归档": a command). */
    | "palette" | "palette-mail" | "palette-command"
    /** ⌘K, then 移动到… chosen: the palette's folder list. */
    | "palette-move"
    /** The sidebar (`openSidebarDemo`): the account popover, a mailbox chosen, the folder tree, a label's menu, rename and delete, a drag onto a folder. */
    | `sidebar-${string}`
    /** A conversation of several messages (`conversation`, `openThreadDemo`): as opened, a middle message expanded, all collapsed, opened from a search at message 3. */
    | "thread" | "thread-middle" | "thread-collapsed" | "thread-focus"
    /** 添加邮箱账号 (`openAccountDemo`): the providers, a provider's form, a failed test, the domain menu. */
    | "add-account" | `add-account-${string}`
    /** The strip under the list (`openAccountDemo`): Lumen's password refused, 更新密码 open, a sync under way. */
    | `strip-${string}`
    /** The height reveals run, for timing them (`MOTION`): the strip, and its 更新密码 form. */
    | "motion-strip" | "motion-strip-password"
    /**
     * Translation (`openTranslationDemo`, with `pseudoTranslate` answering): the toolbar's
     * translate button pressed; a word in the body selected, then the button pressed with the
     * body focused ("reader-translate-selection@x,y", the window point of the word).
     */
    | "reader-translate" | `reader-translate-selection${string}`
    /**
     * 问 AI (`openAskAiDemo`): the word at "reader-ask-ai@x,y" selected, the selection menu
     * opened there and 问 AI chosen. AI is off as in a fresh database (AiQuickSetup) unless
     * "+ready" (set up); "+answer" then asks 解释这段 (the native sample mailbox's answer),
     * "+failure" gets the key refused (AiFailureNotice).
     */
    | `reader-ask-ai${string}`
    /**
     * AI 智能回复 (the I key): the popover under the reader toolbar's AI button, AI off as in a
     * fresh database (AiQuickSetup) unless "+ready".
     */
    | `reader-ai-reply${string}`
    /**
     * The list's states (the native client's app/list_view.rs): the first read still under way,
     * the first read failing, a refresh failing over the rows, a system folder with nothing in
     * it, and the filters on.
     */
    | "list-loading" | "list-error" | "list-error-inline" | `list-empty-${string}`
    | "list-filter-unread" | "list-filter-attachment" | "list-filter-both"
    /** The conversation opened, its detail not read yet: ReaderSkeleton (app/detail.rs). */
    | "list-reader-loading"
    /**
     * 逐封处理 (the native client's app/flow.rs): entered with the list header's button; the
     * first card, after E pressed once ("flow-mid", the one-time code card) or ten times
     * ("flow-long", the newsletter), every card done ("flow-done"), and L after one ("flow-snooze");
     * entered while the list's first read is under way ("flow-loading") or has failed ("flow-error").
     */
    | "flow" | "flow-mid" | "flow-long" | "flow-done" | "flow-snooze" | "flow-loading" | "flow-error"
    /** The first run (first-run-demos.ts): `tour-<n>`, `first-run-seek:<at>[:<exitAt>]`. */
    | `tour-${number}` | `first-run-seek:${string}`
    /**
     * Ticking (the native client's app/multiselect_e2e.rs): the second to fourth rows ⌘-clicked
     * ("multiselect"), ⌘A ("multiselect-all"); "row-focus" focuses the first row as Tab does;
     * "resized" makes the window as wide as it is again from 1280px (`setViewportWidth`), as a
     * person resizing it does, so a width of 740 or less folds the sidebar.
     */
    | "multiselect" | "multiselect-all" | "row-focus" | "resized"
    /**
     * Every conversation in the Trash, the Trash open and its second to fourth rows ⌘-clicked
     * ("multiselect-trash": the batch bar's 恢复); the same three ticked in the Inbox, then V
     * ("move-picker-multi": the picker's "{0} 个会话").
     */
    | "multiselect-trash" | "move-picker-multi"
    /**
     * The list's motion run, for timing it (`LIST_MOTION`, `window.__waftListMotion`); "-reduced"
     * with the system's Reduce motion reported on to motion (`matchMedia` answers it), which the
     * app follows through `MotionConfig reducedMotion="user"`, without changing the setting.
     */
    | "motion-list" | "motion-list-reduced"
    /** The reader's SecurityCard, its dialog, its confirmations and the list's shields (security-demos.ts). */
    | `security-${string}`
    /** The in-app update's sidebar card, its notes and Settings › 关于's 检查更新 (update-demos.ts). */
    | `update-${string}`
    /** The reader's 更多 menu export actions and attachment sheets (reader-export-demos.ts). */
    | `reader-export-${string}`;
}

/** `list_threads` fails from now on (the "list-error" demos). */
let failList = false;
/** Every conversation is in the Trash (the "multiselect-trash" demo). */
let allInTrash = false;
/** The list demos that open nothing in the reader: no list to open it from. */
const NOTHING_OPEN_DEMOS = ["list-loading", "list-error", "flow-loading", "flow-error"];
/**
 * The list demos (and "multiselect-trash") read the list again after the conversation opened
 * was marked read; the database would answer with it read, as the native sample mailbox does.
 */
const LIST_STATE_DEMO = /^list-(loading|error|error-inline|empty-.+|filter-.+|reader-loading)$/;
const readThreads = new Set<string>();
/** The flow demos: the conversations archived (or snoozed, deleted) leave the Inbox. */
const flowGone = new Set<string>();

/** The fresh database's `get_translation_config` (`TranslationConfig::default()`). */
const FRESH_TRANSLATION_CONFIG = {
  provider: "google", targetLanguage: "", autoTranslate: "manual", deeplEndpoint: "",
  microsoftRegion: "global", customBaseUrl: "", customModel: "", hasApiKey: false,
};

/**
 * The stand-in translator the native client's sample mailbox answers with
 * (`waftmail_mail_html::pseudo_translate`, and scripts/translate-export-entry.ts): every ASCII
 * letter outside tags and character references becomes a Chinese character.
 */
const PSEUDO_TABLE = "安北测大饿风高和见技看了满你哦片去人是天优为我西言字";
function pseudoTranslate(html: string): string {
  let out = "";
  let inTag = false;
  let inReference = false;
  for (const c of html) {
    if (inTag) {
      inTag = c !== ">";
      out += c;
    } else if (c === "<") {
      inTag = true;
      out += c;
    } else if (inReference) {
      inReference = /^[A-Za-z0-9#]$/.test(c);
      out += c;
    } else if (c === "&") {
      inReference = true;
      out += c;
    } else if (/^[A-Za-z]$/.test(c)) {
      out += PSEUDO_TABLE[c.toLowerCase().charCodeAt(0) - 97];
    } else {
      out += c;
    }
  }
  return out;
}

/** The translation demos, as a person does them (see `MountOptions.demo`). */
async function openTranslationDemo(demo: string) {
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  if (demo === "reader-translate") {
    document.querySelector<HTMLElement>("[data-reader-translate]")?.click();
    await pause(1200);
    return;
  }
  // A double click on the word at the point (WebKit selects the word), then the toolbar's
  // translate button with the body still focused (its mousedown keeps the focus there).
  // WebKit runs no listener in the script-disabled mail document, so the frame's own `t`
  // listener can't be driven from here.
  const [x, y] = (demo.split("+")[0].split("@")[1] ?? "700,300").split(",").map(Number);
  const frame = document.querySelector<HTMLIFrameElement>('[data-tour="reader"] iframe');
  const doc = frame?.contentDocument;
  if (!frame || !doc) return;
  const box = frame.getBoundingClientRect();
  const caret = doc.caretRangeFromPoint(x - box.left, y - box.top);
  const selection = doc.getSelection();
  if (!caret || !selection) return;
  selection.removeAllRanges();
  selection.addRange(caret);
  selection.modify("move", "backward", "word");
  selection.modify("extend", "forward", "word");
  frame.focus();
  document.querySelector<HTMLElement>("[data-reader-translate]")?.click();
  await pause(900);
  // "...+reader-translate-result-select": the answer then selected, as a triple click on it
  // does (the press moves the focus out of the mail frame).
  if (demo.includes("+reader-translate-result-select")) {
    await pause(600);
    const result = document.querySelector<HTMLElement>("[data-mail-text-result]");
    if (!result) return;
    frame.blur();
    window.focus();
    document.getSelection()?.selectAllChildren(result);
    await pause(100);
  }
}

/** The native sample mailbox's 问 AI answer (app/reader/translation_panel.rs). */
function sampleAiAnswer(text: string) {
  return `（示例邮箱没有连接 AI 服务，这是演示回答。）\n\n${text.trim()}`;
}

async function openAskAiDemo(demo: string) {
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const [x, y] = (demo.split("+")[0].split("@")[1] ?? "700,300").split(",").map(Number);
  const frame = document.querySelector<HTMLIFrameElement>('[data-tour="reader"] iframe');
  const doc = frame?.contentDocument;
  if (!frame || !doc) return;
  const box = frame.getBoundingClientRect();
  const caret = doc.caretRangeFromPoint(x - box.left, y - box.top);
  const selection = doc.getSelection();
  if (!caret || !selection) return;
  selection.removeAllRanges();
  selection.addRange(caret);
  selection.modify("move", "backward", "word");
  selection.modify("extend", "forward", "word");
  frame.focus();
  // The frame's own right-click listener (SandboxedEmailFrame) asks for the menu at the point.
  frame.dispatchEvent(new CustomEvent("waftmail:mail-text-action", {
    bubbles: true, cancelable: true, detail: { action: "menu", point: { x: x - box.left, y: y - box.top } },
  }));
  await pause(400);
  document.querySelectorAll<HTMLElement>('[data-mail-text-actions="menu"] [role=menuitem], [data-mail-text-actions="menu"] button')[2]?.click();
  await pause(600);
  if (demo.includes("+answer") || demo.includes("+failure")) {
    document.querySelector<HTMLElement>('[data-mail-text-actions="ai"] .flex-wrap button')?.click();
    await pause(900);
  }
}

/**
 * The "thread" demos, done as a person would: "thread" is the conversation as it opens (the
 * last message expanded); "thread-middle" then a click on message 4's header; "thread-collapsed"
 * a click on the last message's header; "thread-focus" opens it from a search result at
 * message 3 (`selectThread` with the hit, as CommandPalette.tsx does).
 */
async function openThreadDemo(demo: string, select: string | undefined) {
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const cards = () => Array.from(document.querySelectorAll<HTMLElement>('[data-tour="reader"] article'));
  if (demo === "thread-middle") cards()[3]?.querySelector("header")?.click();
  if (demo === "thread-collapsed") cards().at(-1)?.querySelector("header")?.click();
  if (demo === "thread-focus" && select) {
    const t = data.threads.find((x) => x.id === select)!;
    await useWaftmailStore.getState().selectThread(select, undefined, {
      threadId: select, messageId: `${select}-m3`, accountId: t.account, accountColor: "", subject: t.subject,
      fromName: t.from[0], fromEmail: t.from[1], highlightedSnippet: "", isSpam: false, date: NOW, isUnread: false, hasAttachments: false,
    });
  }
  await pause(900);
}

/** The native client's version (its Cargo.toml), which its About page shows. */
const NATIVE_VERSION = /^version\s*=\s*"([^"]+)"/m.exec(nativeCargo)?.[1] ?? "0.0.0";

/**
 * What a fresh database answers to `get_settings` (`AppSettings::default()` in
 * src-tauri/src/models.rs), the native client's sample settings. The store's own defaults
 * differ only in `blockRemoteImages`, kept on until the saved value arrives.
 */
function freshSettings(language: string, theme: string) {
  return {
    language, theme, listDensity: "card", shortcutPreset: "modern", blockRemoteImages: false,
    blockTrackers: true, darkenMessages: true, sendDelaySeconds: 0, newMailNotifications: true,
    signInNotch: true, markReadOnOpen: true, archiveAfterReply: false, confirmBeforeTrash: false,
    textZoom: 1, syncWindowDays: null, closeToTray: true, launchAtLogin: false, startMinimized: false,
    menuBarMode: false, autoExtractTodos: false, todoScanHours: 48, todoRules: "",
  };
}

const utf8Length = (text: string) => new TextEncoder().encode(text).length;

function key(target: EventTarget, key: string) {
  target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
}

/** Where the sidebar demos point: x in the label rows, and each row's middle. */
const SIDEBAR_POINT_X = 80;

/** The middle of the sidebar row that accepts drops for `selector`, or of the label `name`. */
function rowMiddle(selector: string): { x: number; y: number } | null {
  const row = document.querySelector<HTMLElement>(selector);
  if (!row) return null;
  const box = row.getBoundingClientRect();
  return { x: SIDEBAR_POINT_X, y: Math.round(box.top + box.height / 2) };
}

/**
 * The sidebar demos, done as a person would: "-account…"/"-label…"/"-rename"/"-delete"/
 * "-tree…"/"-drag-label" first choose Alex Chen's mailbox in the account popover.
 * - sidebar-accounts: the account popover open (all mailboxes); "-scoped" with Alex Chen chosen.
 * - sidebar-account: Alex Chen chosen: the flat 文件夹 / 标签 list.
 * - sidebar-folders: all mailboxes, the folder section and Alex Chen's labels opened.
 * - sidebar-label: the label 账单 chosen.
 * - sidebar-label-menu: a right click on 账单; "sidebar-rename"/"sidebar-delete" then 重命名 / 删除标签.
 * - sidebar-tree: nested Gmail labels, a system label and a hidden one (TREE_FOLDERS), the
 *   hidden ones shown; "-collapsed" with 工作 collapsed and the hidden ones not shown.
 * - sidebar-drag-label / sidebar-drag-archive: the first conversation dragged onto 账单
 *   (Alex Chen chosen) / onto 归档邮件 (all mailboxes), not dropped.
 */
async function openSidebarDemo(demo: string) {
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const store = useWaftmailStore.getState();
  const scoped = /^sidebar-(account$|accounts-scoped|label|rename|delete|tree|drag-label)/.test(demo);
  if (scoped) {
    await store.selectAccount("acct-personal");
    await pause(400);
  }
  if (demo === "sidebar-accounts" || demo === "sidebar-accounts-scoped") {
    document.querySelector<HTMLElement>('[data-tour="sidebar"] header [aria-haspopup="dialog"]')?.click();
    await pause(500);
    return;
  }
  if (demo === "sidebar-folders") {
    document.querySelectorAll<HTMLDetailsElement>('[data-tour="sidebar"] nav details').forEach((d) => { d.open = true; });
    await pause(300);
    return;
  }
  if (demo === "sidebar-label") {
    await store.selectFolder("label", "acct-personal:账单");
    await pause(500);
    return;
  }
  if (demo.startsWith("sidebar-tree")) {
    if (demo === "sidebar-tree") {
      document.querySelectorAll<HTMLDetailsElement>('[data-tour="sidebar"] nav details').forEach((d) => { d.open = true; });
    } else {
      document.querySelector<HTMLElement>('[data-tour="sidebar"] nav button[aria-label="收起 工作"]')?.click();
    }
    await pause(300);
    return;
  }
  if (demo === "sidebar-label-menu" || demo === "sidebar-rename" || demo === "sidebar-delete") {
    const at = rowMiddle('[data-drop-folder="acct-personal:账单"]');
    if (!at) return;
    document.elementFromPoint(at.x, at.y)?.dispatchEvent(
      new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: at.x, clientY: at.y, button: 2 }),
    );
    await pause(400);
    const item = demo === "sidebar-rename" ? "重命名" : demo === "sidebar-delete" ? "删除标签" : null;
    if (item) {
      Array.from(document.querySelectorAll<HTMLElement>("[role=menuitem]")).find((el) => el.textContent?.includes(item))?.click();
      await pause(600);
    }
    return;
  }
  if (demo === "sidebar-drag-label" || demo === "sidebar-drag-archive") {
    // A press on the first conversation (420, 200), then the pointer over the folder.
    const row = document.elementFromPoint(420, 200);
    row?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType: "mouse", clientX: 420, clientY: 200 }));
    const at = rowMiddle(demo === "sidebar-drag-label" ? '[data-drop-folder="acct-personal:账单"]' : '[data-drop-role="archive"]');
    if (!at) return;
    for (const [x, y] of [[400, 200], [at.x, at.y]]) {
      window.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType: "mouse", clientX: x, clientY: y }));
      await pause(60);
    }
    await pause(300);
    return;
  }
  await pause(300);
}

/**
 * The "motion-" demos' steps (`window.__waftMotion`), for timing the height reveals against the
 * native client's (`WAFT_MOTION_TRACE`): `run(step)` changes the state as the app would and
 * records the panel's height and opacity at every frame for 600 ms after it, as JSON in
 * `window.__waftTrace` (`[{ t, h, o }]`, t in ms from the change, h 0 once it is gone).
 * - "strip-in" / "strip-out": Alex Chen's sync starts (the strip under the list appears) / ends;
 * - "form-open" / "form-close": the strip's 更新密码 / 取消 (the password form's reveal).
 */
const MOTION = {
  run(step: string) {
    const store = useWaftmailStore.getState();
    const strip = () => [...document.querySelectorAll<HTMLElement>("div.overflow-hidden.shrink-0")].find((el) => el.className.includes("border-t")) ?? null;
    const form = () => document.querySelector<HTMLInputElement>("input[type=password]")?.closest<HTMLElement>("div.overflow-hidden") ?? null;
    const find = step.startsWith("strip-") ? strip : form;
    (window as { __waftTrace?: string }).__waftTrace = undefined;
    const t0 = performance.now();
    if (step === "strip-in" || step === "strip-out") {
      store.setSyncStatus(step === "strip-in"
        ? { accountId: "acct-personal", state: "syncing", detail: "", pendingOpsCount: 0, progress: { folder: "收件箱", completed: 1240, total: 3480 } }
        : { accountId: "acct-personal", state: "idle", detail: "", pendingOpsCount: 0 });
    } else {
      buttonWith(step === "form-open" ? "更新密码" : "取消", strip() ?? document)?.click();
    }
    const out: { t: number; h: number; o: number }[] = [];
    const tick = () => {
      const t = performance.now() - t0;
      const el = find();
      out.push({ t: Math.round(t * 10) / 10, h: el ? Math.round(el.getBoundingClientRect().height * 100) / 100 : 0, o: el ? Number(getComputedStyle(el).opacity) : 0 });
      if (t < 600) requestAnimationFrame(tick);
      else (window as { __waftTrace?: string }).__waftTrace = JSON.stringify(out);
    };
    requestAnimationFrame(tick);
    return "started";
  },
};

/**
 * The "motion-list" demo's steps (`window.__waftListMotion`), for timing the list's motion
 * against the native client's (app/multiselect.rs, app/batch_bar.rs, app/layout.rs): `run(step)`
 * acts as a person would and records, at every frame for 700 ms after it, JSON in
 * `window.__waftTrace` (`[{ t, … }]`, t in ms from the change):
 * - "bar-in" / "bar-out": the third row ⌘-clicked / Escape; the batch bar's height, marginTop
 *   and opacity (`h`, `m`, `o`; h 0 once it is gone);
 * - "tick" / "untick": the third row ⌘-clicked; its avatar's face (`face` "check" or "letter",
 *   its `s` scale and `o` opacity);
 * - "narrow-open" / "narrow-back" (in a window narrower than 964px): the second conversation
 *   opened, then `selectThread(null)` as 返回列表 does; the one-column pane shown (`pane` "list"
 *   or "reader", its `x` offset and `o` opacity);
 * - "flow-in" / "flow-out": `setViewMode("flow")` / `setViewMode("inbox")`, as 逐封处理 and its
 *   way back do; the view shown (`view` "inbox" or "flow", its `y` offset and `o` opacity).
 */
const LIST_MOTION = {
  run(step: string) {
    const store = useWaftmailStore.getState();
    const rows = () => [...document.querySelectorAll<HTMLElement>("[data-thread-id] > [role=button]")]
      .sort((x, y) => x.getBoundingClientRect().top - y.getBoundingClientRect().top);
    const third = rows()[2];
    const id = third?.parentElement?.dataset.threadId;
    const matrix = (el: Element) => {
      const transform = getComputedStyle(el).transform;
      return new DOMMatrixReadOnly(transform === "none" ? undefined : transform);
    };
    const sample: () => Record<string, unknown> = step.startsWith("bar-")
      ? () => {
        const el = [...document.querySelectorAll<HTMLElement>("div.overflow-hidden")]
          .find((d) => d.firstElementChild?.className.includes("rounded-[9px]")) ?? null;
        if (!el) return { h: 0, m: 0, o: 0 };
        return { h: Math.round(el.getBoundingClientRect().height * 100) / 100, m: parseFloat(getComputedStyle(el).marginTop), o: Number(getComputedStyle(el).opacity) };
      }
      : step === "tick" || step === "untick"
        ? () => {
          const face = document.querySelector(`[data-thread-id="${id}"] button[aria-pressed] > span`);
          if (!face) return { face: null };
          return { face: face.querySelector("svg") ? "check" : "letter", s: Math.round(matrix(face).a * 1000) / 1000, o: Number(getComputedStyle(face).opacity) };
        }
        : step.startsWith("flow-")
          ? () => {
            // App's container of the view; the Inbox's own is `relative`, the flow's isn't.
            const host = document.querySelector("div.flex-1.flex.min-w-0.min-h-0.relative.overflow-hidden");
            return {
              views: [...(host?.children ?? [])].map((el) => ({
                view: el.classList.contains("relative") ? "inbox" : "flow",
                y: Math.round(matrix(el).f * 100) / 100,
                o: Number(getComputedStyle(el).opacity),
              })),
            };
          }
        : () => {
          // The innermost of the nested flex-1 containers holds the one-column panes.
          const host = [...document.querySelectorAll("div.flex-1.flex.min-w-0.min-h-0.relative.overflow-hidden")].at(-1);
          return {
            panes: [...(host?.children ?? [])].map((el) => ({
              pane: el.querySelector("[data-thread-id]") ? "list" : "reader",
              x: Math.round(matrix(el).e * 100) / 100,
              o: Number(getComputedStyle(el).opacity),
            })),
          };
        };
    (window as { __waftTrace?: string }).__waftTrace = undefined;
    const t0 = performance.now();
    if (step === "bar-in" || step === "tick" || step === "untick") {
      third?.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, metaKey: true }));
    } else if (step === "bar-out") {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    } else if (step === "narrow-open") {
      const second = rows()[1]?.parentElement?.dataset.threadId;
      if (second) void store.selectThread(second);
    } else if (step === "narrow-back") {
      void store.selectThread(null);
    } else if (step === "flow-in") {
      store.setViewMode("flow");
    } else if (step === "flow-out") {
      store.setViewMode("inbox");
    }
    const out: Record<string, unknown>[] = [];
    const tick = () => {
      const t = performance.now() - t0;
      out.push({ t: Math.round(t * 10) / 10, ...sample() });
      if (t < 700) requestAnimationFrame(tick);
      else (window as { __waftTrace?: string }).__waftTrace = JSON.stringify(out);
    };
    requestAnimationFrame(tick);
    return "started";
  },
};

/** Sets a React-controlled input's value as typing does. */
function typeInto(input: HTMLInputElement | null | undefined, value: string) {
  if (!input) return;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

/** A button whose text (or name) contains `text`. */
function buttonWith(text: string, root: ParentNode = document) {
  return [...root.querySelectorAll<HTMLButtonElement>("button")]
    .find((b) => (b.textContent ?? "").includes(text) || b.getAttribute("aria-label") === text);
}

/**
 * The account demos (the native client's `account_demo`), done as a person would:
 * - add-account: 添加邮箱账号 open on its providers; "-<preset id>" (qq, customImap, outlook,
 *   gmail, zoho) with that provider's card clicked; "-result": 自定义邮箱 with an address,
 *   a password and the servers typed, then 测试收发连接 refused (the mocked server says the
 *   password is wrong); "-domains": QQ 邮箱 with its domain menu open; "-receive-only":
 *   自定义邮箱 with an address, a password and the IMAP server typed, then 仅收信 ticked.
 * - strip-reauth: Lumen's password refused (`needsReauth`), the strip under the list;
 *   "strip-password": its 更新密码 clicked; "strip-syncing": Alex Chen's sync under way.
 * - settings-accounts-edit / -remove / -password / -storage: Settings › 账号 with Alex Chen's
 *   编辑邮箱, Alex Chen's 移除账号, Lumen's 更新密码 or 本地存储's 管理 clicked.
 * - settings-accounts-receive-only: Settings › 账号 with Lumen receiving only (`RECEIVE_ONLY`);
 *   "settings-accounts-password-receive-only" and "strip-password-receive-only": Lumen also
 *   never synced and its password refused, its 更新密码 clicked there.
 */
async function openAccountDemo(demo: string) {
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const store = useWaftmailStore.getState();
  if (demo.startsWith("add-account")) {
    store.setAddAccountOpen(true);
    await pause(700);
    const preset = demo === "add-account-result" || demo === "add-account-receive-only" ? "customImap"
      : demo === "add-account-domains" ? "qq" : demo.slice("add-account-".length);
    const chosen = providerPresets.find((p) => p.id === preset);
    if (demo === "add-account" || !chosen) return;
    const card = [...document.querySelectorAll<HTMLButtonElement>("[role=dialog] button")].find((b) => {
      const text = b.textContent ?? "";
      // The card's title as shown, in the page's language.
      return preset === "customImap" ? text.startsWith(uiText(chosen.name)) : text.startsWith(uiText(SHORT_TITLES[preset] ?? chosen.name));
    });
    card?.click();
    await pause(700);
    if (demo === "add-account-result") {
      typeInto(document.querySelector<HTMLInputElement>("#waft-account-email"), "alex@lumen.example");
      typeInto(document.querySelector<HTMLInputElement>("#waft-account-password"), "not-the-password");
      typeInto(document.querySelector<HTMLInputElement>("#waft-incoming-host"), "imap.lumen.example");
      const smtp = [...document.querySelectorAll<HTMLInputElement>("[role=dialog] input")].find((i) => i.previousElementSibling?.textContent === "SMTP 主机");
      typeInto(smtp, "smtp.lumen.example");
      await pause(200);
      buttonWith("测试收发连接")?.click();
      await pause(900);
    }
    if (demo === "add-account-receive-only") {
      typeInto(document.querySelector<HTMLInputElement>("#waft-account-email"), "alex@lumen.example");
      typeInto(document.querySelector<HTMLInputElement>("#waft-account-password"), "lumen-app-password");
      typeInto(document.querySelector<HTMLInputElement>("#waft-incoming-host"), "imap.lumen.example");
      await pause(200);
      document.querySelector<HTMLInputElement>("#waft-receive-only")?.click();
      await pause(700);
    }
    if (demo === "add-account-domains") {
      document.querySelector<HTMLElement>("[data-address-domain]")?.dispatchEvent(
        new PointerEvent("pointerdown", { bubbles: true, cancelable: true, button: 0, pointerType: "mouse" }),
      );
      await pause(600);
    }
    return;
  }
  if (demo === "strip-password" || demo === "strip-password-receive-only") {
    await pause(300);
    buttonWith(uiText("更新密码"))?.click();
    await pause(700);
    return;
  }
  if (demo === "strip-syncing") {
    store.setSyncStatus({
      accountId: "acct-personal", state: "syncing", detail: "", pendingOpsCount: 0,
      progress: { folder: "收件箱", completed: 1240, total: 3480 },
    });
    await pause(700);
    return;
  }
  if (demo.startsWith("settings-accounts-")) {
    store.setSettingsOpen(true, "accounts");
    await pause(900);
    const rows = [...document.querySelectorAll<HTMLElement>("[role=dialog] .space-y-2\\.5")];
    const row = (email: string) => rows.find((r) => r.textContent?.includes(email)) ?? document;
    if (demo === "settings-accounts-edit" || demo.startsWith("settings-accounts-groups")) buttonWith("编辑邮箱", row("alex.chen@example.test"))?.click();
    if (demo === "settings-accounts-remove") buttonWith("移除账号", row("alex.chen@example.test"))?.click();
    if (demo === "settings-accounts-password" || demo === "settings-accounts-password-receive-only") {
      buttonWith(uiText("更新密码"), row("alex@lumen.example"))?.click();
    }
    if (demo === "settings-accounts-storage") buttonWith("管理")?.click();
    await pause(900);
  }
}

/** The mailboxes' groups in the "settings-accounts-groups" demos. */
const DEMO_GROUPS = { "acct-personal": { alias: "", group: "个人" }, "acct-work": { alias: "", group: "工作" } };

/** `SHORT_LABELS`' titles (AddAccountModal.tsx): what the gallery's cards say. */
const SHORT_TITLES: Record<string, string> = {
  gmail: "Gmail", outlook: "Outlook", icloud: "iCloud", qq: "QQ 邮箱", netease163: "网易 163", netease126: "网易 126",
  fastmail: "Fastmail", yahoo: "Yahoo", zoho: "Zoho", exmailQq: "腾讯企业邮", aliyunQiye: "阿里企业邮", feishu: "飞书邮箱",
};

/** Opens what `--demo` opens in the native client, the same way a person would. */
async function openDemo(demo: NonNullable<MountOptions["demo"]>, select: string | undefined) {
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  if (isFirstRunDemo(demo)) {
    await openFirstRunDemo(demo);
    return;
  }
  if (isTriageDemo(demo)) {
    await openTriageDemo(demo);
    return;
  }
  if (isUpdateDemo(demo)) {
    await openUpdateDemo(demo);
    return;
  }
  if (demo.startsWith("sidebar-")) {
    await openSidebarDemo(demo);
    return;
  }
  if (demo === "thread" || demo.startsWith("thread-")) {
    await openThreadDemo(demo, select);
    return;
  }
  if (demo === "palette" || demo === "palette-mail" || demo === "palette-command" || demo === "palette-move") {
    // ⌘K, then the query typed into the palette's field.
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true, cancelable: true }));
    await pause(400);
    const typed = demo === "palette-mail" ? "lumen" : demo === "palette-command" ? "归档" : "";
    const input = document.querySelector<HTMLInputElement>("[cmdk-input]");
    if (input && typed) {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, typed);
      input.dispatchEvent(new Event("input", { bubbles: true }));
      await pause(600);
    }
    if (demo === "palette-move") {
      document.querySelector<HTMLElement>('[cmdk-item][data-value="cmd:move"]')?.click();
      await pause(400);
    }
    return;
  }
  if (demo === "multiselect" || demo === "multiselect-all" || demo === "multiselect-trash" || demo === "move-picker-multi" || demo === "row-focus" || demo === "resized" || demo === "motion-list" || demo === "motion-list-reduced") {
    // The rows in list order (the virtualizer places them by translateY).
    const rows = () => [...document.querySelectorAll<HTMLElement>("[data-thread-id] > [role=button]")]
      .sort((x, y) => x.getBoundingClientRect().top - y.getBoundingClientRect().top);
    if (demo === "multiselect-trash") {
      await useWaftmailStore.getState().selectFolder("trash");
      await pause(500);
    }
    if (demo === "multiselect" || demo === "multiselect-trash" || demo === "move-picker-multi") {
      for (const row of rows().slice(1, 4)) {
        row.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, metaKey: true }));
        await pause(50);
      }
    }
    if (demo === "move-picker-multi") {
      // V with the three ticked (useHotkeys.ts: `openMovePicker(targetIds)`).
      await pause(300);
      key(document.body, "v");
      await pause(300);
    }
    if (demo === "multiselect-all") {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "a", metaKey: true, bubbles: true, cancelable: true }));
    }
    if (demo === "row-focus") rows()[0]?.focus();
    if (demo === "resized") {
      const store = useWaftmailStore.getState();
      store.setViewportWidth(1280);
      store.setViewportWidth(window.innerWidth);
    }
    await pause(500);
    return;
  }
  if (demo === "list-error-inline") {
    failList = true;
    await useWaftmailStore.getState().refreshThreads();
    await pause(400);
    return;
  }
  if (demo.startsWith("list-empty-")) {
    await useWaftmailStore.getState().selectFolder(demo.slice("list-empty-".length));
    await pause(500);
    return;
  }
  if (demo.startsWith("list-filter-")) {
    const { toggleFilterUnread, toggleFilterAttachment } = useWaftmailStore.getState();
    if (demo !== "list-filter-attachment") await toggleFilterUnread();
    if (demo !== "list-filter-unread") await toggleFilterAttachment();
    await pause(700);
    return;
  }
  if (demo === "list-loading" || demo === "list-error" || demo === "list-reader-loading") {
    // The skeleton drawn still, as the native demo draws it (its pulse is checked by a test).
    const still = document.head.appendChild(document.createElement("style"));
    still.textContent = ".animate-pulse { animation: none !important; }";
    await pause(300);
    return;
  }
  if (demo === "list-compact") {
    // 列表密度 紧凑单行, as the setting or the list header's toggle leaves it.
    useWaftmailStore.setState((s) => ({ settings: { ...s.settings, listDensity: "list" } }));
    await pause(500);
    return;
  }
  if (demo === "trackers-off") {
    // 阻止跟踪器 turned off while the mail is open: its frame is sanitized again.
    useWaftmailStore.setState((s) => ({ settings: { ...s.settings, blockTrackers: false } }));
    await pause(700);
    return;
  }
  if (demo.startsWith("add-account") || demo.startsWith("strip-") || demo.startsWith("settings-accounts-")) {
    await openAccountDemo(demo);
    return;
  }
  if (demo.startsWith("settings-notify-")) {
    useWaftmailStore.getState().setSettingsOpen(true, "general");
    await pause(900);
    return;
  }
  if (demo.startsWith("settings-agent")) {
    // Agent 访问 has no tab of its own (normalizeTab opens 通用): its item is clicked.
    useWaftmailStore.getState().setSettingsOpen(true, "general");
    await pause(900);
    const item = [...document.querySelectorAll<HTMLButtonElement>("aside button")]
      // In every language: Agent Access, Accès de l’agent, Acceso del agente, エージェントアクセス.
      .find((b) => /agent|エージェント/i.test(b.textContent ?? ""));
    item?.click();
    await pause(600);
    return;
  }
  if (demo === "settings-contacts-preview") {
    // 导入联系人 with a file chosen: the hidden file input changes, then the preview shows.
    useWaftmailStore.getState().setSettingsOpen(true, "contacts");
    await pause(900);
    const input = document.querySelector<HTMLInputElement>('input[type="file"]');
    if (input) {
      const files = new DataTransfer();
      files.items.add(new File([CONTACTS_CSV], "contacts.csv", { type: "text/csv" }));
      input.files = files.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
    }
    await pause(600);
    return;
  }
  if (demo === "settings-translation-test") {
    // 翻译, then 测试翻译 (answered as the native sample mailbox answers it).
    useWaftmailStore.getState().setSettingsOpen(true, "translation");
    await pause(900);
    buttonWith("测试翻译")?.click();
    await pause(600);
    return;
  }
  if (demo === "settings-ai-test" || demo === "settings-ai-custom") {
    // AI 与安全, then 测试连接 (answered as the native sample mailbox answers it), or 自定义
    // chosen in 服务商预设 (the page's first select).
    useWaftmailStore.getState().setSettingsOpen(true, "ai");
    await pause(900);
    if (demo === "settings-ai-test") (buttonWith("测试连接") ?? buttonWith("Test connection"))?.click();
    const preset = document.querySelector<HTMLSelectElement>('[role="dialog"] select');
    if (demo === "settings-ai-custom" && preset) {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set?.call(preset, "custom");
      preset.dispatchEvent(new Event("change", { bubbles: true }));
    }
    await pause(600);
    return;
  }
  if (demo === "settings-aiReply-edit") {
    // AI 回复 with the first quick reply open for editing (its name button).
    useWaftmailStore.getState().setSettingsOpen(true, "aiReply");
    await pause(900);
    document.querySelector<HTMLButtonElement>('[role="dialog"] button[aria-expanded]')?.click();
    await pause(600);
    return;
  }
  if (demo.startsWith("settings-translation-")) {
    // 翻译, then another engine chosen in its select (the page's third).
    useWaftmailStore.getState().setSettingsOpen(true, "translation");
    await pause(900);
    const engine = document.querySelectorAll<HTMLSelectElement>('[role="dialog"] select')[2];
    if (engine) {
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set?.call(engine, demo.slice("settings-translation-".length));
      engine.dispatchEvent(new Event("change", { bubbles: true }));
    }
    await pause(600);
    return;
  }
  if (demo.startsWith("settings-webdav")) {
    await openWebDavDemo(demo);
    return;
  }
  if (demo.startsWith("settings-")) {
    // The sidebar's gear button or ⌘, with a tab chosen, as `setSettingsOpen(true, tab)` does
    // from elsewhere in the app; then the lazily loaded dialog settles.
    useWaftmailStore.getState().setSettingsOpen(true, demo.slice("settings-".length) as SettingsTab);
    await pause(900);
    return;
  }
  if (demo.startsWith("flow")) {
    // The list header's 逐封处理, then E as many times as the demo says (each once the one
    // before has been written), and for "flow-snooze" L.
    document.querySelector<HTMLElement>('[data-tour="flow"]')?.click();
    await pause(600);
    const presses = demo === "flow-mid" || demo === "flow-snooze" ? 1 : demo === "flow-long" ? 10 : demo === "flow-done" ? data.threads.length : 0;
    for (let i = 0; i < presses; i++) {
      key(document.body, "e");
      await pause(250);
    }
    if (demo === "flow-snooze") {
      key(document.body, "l");
      await pause(500);
    }
    // Let the card's frame load and settle its height.
    await pause(1200);
    return;
  }
  if (demo === "toast-loading") {
    // openReply's toast while a forward's original attachments are read (useWaftmailStore.ts),
    // its spinner's bars stopped 0.3 s into their 1.2 s cycle (the native demo draws that time).
    toast.loading("正在准备转发的原附件…");
    await pause(1200);
    for (const a of document.getAnimations()) {
      if ((a as CSSAnimation).animationName === "sonner-spin") { a.pause(); a.currentTime = 300; }
    }
    await pause(100);
    return;
  }
  if (demo === "toast-samples-removed") {
    // forgetAccounts' toast once the first real mailbox replaces the samples (useWaftmailStore.ts).
    toast.success(uiText("示例邮件已移除"));
    await pause(1200);
    return;
  }
  if (demo === "toast" || demo === "toasts") {
    // mutateThreads' toast after archiving (useWaftmailStore.ts), and two before it.
    if (demo === "toasts") {
      toast("没有未读邮件");
      await pause(120);
      toast.error("操作未完成：网络连接已断开");
      await pause(120);
    }
    toast.success("已归档", { action: { label: "撤销", onClick: () => {} } });
    await pause(1200);
    return;
  }
  if (demo === "custom-snooze" || demo === "custom-snooze-error") {
    // L, then 自定义提醒时间: the dialog with its date and time field focused.
    key(document.body, "l");
    await pause(500);
    const custom = Array.from(document.querySelectorAll<HTMLElement>("button, [role=menuitem]"))
      .find((el) => el.textContent?.includes("自定义提醒时间"));
    custom?.click();
    await pause(600);
    if (demo === "custom-snooze-error") {
      // A time an hour ago (the fixture's clock is 09:30), then 设置提醒: the message under
      // the field.
      const input = document.querySelector<HTMLInputElement>('dialog input[type="datetime-local"]');
      if (input) {
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
        setter?.call(input, "2026-12-10T08:30");
        input.dispatchEvent(new Event("input", { bubbles: true }));
        await pause(100);
        Array.from(document.querySelectorAll<HTMLButtonElement>("dialog button"))
          .find((el) => el.textContent?.includes("设置提醒"))?.click();
        await pause(300);
      }
    }
    return;
  }
  if (demo.startsWith("move-picker")) {
    // V with the conversation open (useHotkeys.ts), then, for "-query" and "-empty", text typed
    // into the picker's search box.
    key(document.body, "v");
    await pause(500);
    const query = demo === "move-picker-query" ? "a" : demo === "move-picker-empty" ? "zz" : null;
    const input = document.querySelector<HTMLInputElement>('[role=dialog] input[role=combobox]');
    if (query !== null && input) {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      setter?.call(input, query);
      input.dispatchEvent(new Event("input", { bubbles: true }));
      await pause(300);
    }
    await pause(300);
    return;
  }
  if (demo.startsWith("reader-translate")) {
    await openTranslationDemo(demo);
    return;
  }
  if (isExportDemo(demo)) {
    await openExportDemo(demo);
    return;
  }
  if (demo.startsWith("security-")) {
    await openSecurityDemo(demo);
    return;
  }
  if (demo.startsWith("reader-ask-ai")) {
    await openAskAiDemo(demo);
    return;
  }
  if (demo.startsWith("reader-ai-reply")) {
    // I: AiReplyPopover under the toolbar's AI button.
    key(document.body, "i");
    await pause(800);
    return;
  }
  if (demo === "snooze-popover") {
    // L: the snooze choices below the reader's clock button (SnoozePopover).
    key(document.body, "l");
    await pause(800);
    return;
  }
  if (demo === "reader-menu" || demo === "reader-menu-move" || demo === "reader-menu-move-recent") {
    // A click on the reader's 更多操作 button (Radix opens on pointerdown), then ArrowDown to
    // the first item; for the move submenu, down to 移到 and ArrowRight.
    // By the label in the page's language (`uiText`), as PressButton writes it.
    const trigger = document.querySelector<HTMLElement>(`button[aria-label="${uiText("更多操作")}"]`);
    trigger?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true, button: 0, pointerType: "mouse" }));
    await pause(300);
    const content = document.querySelector<HTMLElement>("[role=menu]");
    if (!content) return;
    const items = Array.from(content.querySelectorAll<HTMLElement>("[role=menuitem]"));
    const target = demo === "reader-menu" ? 0 : items.findIndex((el) => el.textContent?.includes(uiText("移到")));
    for (let i = 0; i <= target; i++) {
      key(document.activeElement ?? content, "ArrowDown");
      await pause(30);
    }
    if (demo !== "reader-menu") {
      key(document.activeElement ?? content, "ArrowRight");
      await pause(300);
    }
    await pause(500);
    return;
  }
  if (demo === "spam") {
    void useWaftmailStore.getState().mutateThreads(select ? [select] : [], "spam");
    await pause(500);
    return;
  }
  // In the app a key pressed in an open context menu also reaches the window's list
  // shortcuts (useHotkeys doesn't check for open menus), so ArrowDown moved the reader to
  // the next conversation as well. Keep the reader still so the menus can be compared;
  // the native client doesn't pass menu keys on.
  document.addEventListener("keydown", (e) => {
    if ((e.target as Element | null)?.closest?.("[role=menu]")) e.stopPropagation();
  });
  const row = document.elementFromPoint(420, 200);
  row?.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 420, clientY: 200, button: 2 }));
  await pause(300);
  const content = document.querySelector<HTMLElement>("[role=menu]");
  if (!content) return;
  const presses = demo === "menu" ? 2 : 5;
  for (let i = 0; i < presses; i++) {
    key(document.activeElement ?? content, "ArrowDown");
    await pause(30);
  }
  if (demo === "snooze") {
    key(document.activeElement ?? content, "ArrowRight");
    await pause(300);
    key(document.activeElement ?? content, "ArrowDown");
  }
  await pause(500);
}

/** The file 联系人 previews; the native demo reads the same rows from native/target/settings-contacts.csv. */
const CONTACTS_CSV = "Name,E-mail Address\n林晓,lin.xiao@example.test\nMara Ortiz,mara@example.test\n,not-an-address\nMara again,MARA@example.test\n";

/** The backend's answers the Settings dialog needs, as a fresh database gives them. */
function settingsAnswer(command: string, options: MountOptions, args: Record<string, unknown> = {}): unknown {
  const webdav = webdavAnswer(command, options.demo ?? "");
  if (webdav !== undefined) return webdav;
  switch (command) {
    case "get_settings": return {
      ...freshSettings(options.language, options.theme),
      // The "settings-accounts-groups" demos: each mailbox in a group (编辑邮箱's suggestions).
      ...(options.demo?.startsWith("settings-accounts-groups") ? { accountOrganization: DEMO_GROUPS } : {}),
    };
    case "plugin:app|version": return NATIVE_VERSION;
    // Supported, so 检查更新 shows; nothing here checks or downloads anything.
    case "desktop_update_target": return "darwin-aarch64";
    case "get_cache_stats":
      return [data.threads.length, data.threads.reduce((sum, t) => sum + utf8Length(body(t.fixture)), 0)];
    case "list_allowed_image_senders": return [];
    case "get_translation_config": return FRESH_TRANSLATION_CONFIG;
    // What a fresh database saves: no key for any engine but Google's (none needed).
    case "save_translation_config": {
      const req = (args.req ?? {}) as Record<string, unknown>;
      const { apiKey: _key, ...saved } = req;
      return { ...FRESH_TRANSLATION_CONFIG, ...saved, hasApiKey: saved.provider === "google" };
    }
    // The native sample mailbox's engine test: the stand-in translator, no network.
    case "test_translation_config":
      return { ok: true, translatedSample: pseudoTranslate("Hello, your monthly invoice is ready to review."), detectedLanguage: null, message: "Google 翻译 连接成功", latencyMs: 0 };
    case "get_ai_config":
      return { enabled: false, providerPreset: "deepseek", baseUrl: "https://api.deepseek.com/v1", model: "deepseek-flash", autoAnalyzePhishing: false, hasApiKey: false };
    // What a fresh database saves without a key, and the native sample mailbox's connection
    // test (no network: the answer a working service gives).
    case "save_ai_config": {
      const { apiKey: _key, ...saved } = (args.req ?? {}) as Record<string, unknown>;
      return { ...saved, hasApiKey: false };
    }
    case "test_ai_connection": {
      const req = (args.req ?? {}) as Record<string, unknown>;
      return { ok: true, message: `连接成功（模型：${String(req.model ?? "").trim()}）`, detail: "", latencyMs: 0 };
    }
    // The native client doesn't read the system's notification permission: no row.
    // `settings-notify-<state>`: 通用 with NotificationPermissionRow in that state.
    case "notification_permission": return options.demo?.startsWith("settings-notify-") ? options.demo.slice("settings-notify-".length) : "unsupported";
    case "menu_bar_icon_in_view": return true;
    // Agent 访问: off in a fresh database; `-on` and `-ready` with the first mailbox and
    // drafts allowed, the listener not running (as in the native client) or running.
    case "get_agent_access": {
      const on = options.demo === "settings-agent-on" || options.demo === "settings-agent-ready";
      return {
        enabled: on, allAccounts: false, accountIds: on && accounts.length ? [accounts[0].id] : [], allowDrafts: on,
        listening: options.demo === "settings-agent-ready",
        command: "'/Applications/Waft.app/Contents/MacOS/Waft' agent",
      };
    }
    // What the native client's database counts for CONTACTS_CSV in a fresh seeded mailbox.
    case "preview_contact_import": return { added: 2, duplicates: 1, invalid: 1 };
    // Settings › 账号 as the native sample mailbox has it: nothing to review, nothing kept
    // that removing would lose, no attachment cached.
    case "review_sync_ops": return [];
    case "account_removal_counts": return [0, 0, 0];
    case "local_storage_info": return { canClear: true, attachmentBytes: 0, olderBodies: 0, olderBodyBytes: 0, reclaimableDbBytes: 0 };
    default: return undefined;
  }
}

/** The demos with Lumen receiving only (the native client's `SampleServers`). */
const RECEIVE_ONLY = ["settings-accounts-receive-only", "settings-accounts-password-receive-only", "strip-password-receive-only"];

export function mount(options: MountOptions) {
  fixClock();
  allInTrash = options.demo === "multiselect-trash";
  if (options.demo?.startsWith("sidebar-tree")) folders = [...data.folders, ...TREE_FOLDERS].map(toFolder);
  // The strip demos: Lumen's server stopped taking its password.
  if (options.demo === "strip-reauth" || options.demo === "strip-password" || options.demo === "motion-strip-password") accounts[1].needsReauth = true;
  if (RECEIVE_ONLY.includes(options.demo ?? "")) {
    // 仅收信 as the app stores it: no outgoing server.
    accounts[1].serverConfig = { ...accounts[1].serverConfig, receiveOnly: true, smtpHost: "", smtpPort: 0, smtpTls: "" };
    // Never synced, its password refused: 更新密码 shows the servers it signs in to.
    if (options.demo !== "settings-accounts-receive-only") {
      accounts[1].needsReauth = true;
      accounts[1].lastSyncedAt = null;
    }
  }
  // Captures show every motion animation at its end state; the "motion-" demos run them.
  MotionGlobalConfig.skipAnimations = !options.demo?.startsWith("motion-");
  if (options.demo?.startsWith("motion-")) (window as { __waftMotion?: unknown }).__waftMotion = MOTION;
  if (options.demo === "motion-list" || options.demo === "motion-list-reduced") (window as { __waftListMotion?: unknown }).__waftListMotion = LIST_MOTION;
  if (options.demo === "motion-list-reduced") {
    const matchMedia = window.matchMedia.bind(window);
    window.matchMedia = (query: string) => {
      const list = matchMedia(query);
      if (!query.includes("prefers-reduced-motion")) return list;
      // The real list (its listeners and all), answering that Reduce motion is on.
      return new Proxy(list, {
        get: (target, key) => {
          if (key === "matches") return true;
          const value = Reflect.get(target, key, target);
          return typeof value === "function" ? value.bind(target) : value;
        },
      });
    };
  }
  try {
    localStorage.setItem("waftmail.firstRun.intro", "1");
    localStorage.setItem("waftmail.firstRun.tour", "1");
    // WebKit keeps localStorage between captures; only the "-recent" demos have a recent move
    // target (账单, as after one move there), set before the window first renders.
    if (options.demo?.endsWith("-recent")) localStorage.setItem("waftmail.moveTargets.v1", JSON.stringify(["acct-personal:账单"]));
    else localStorage.removeItem("waftmail.moveTargets.v1");
    // Every label starts expanded (the "-collapsed" demo collapses one itself).
    localStorage.removeItem("waftmail.collapsedLabels");
  } catch {}
  // Settings as the macOS desktop app draws it (its Agent 访问 page, the notch and
  // lightweight-mode rows, the version and 检查更新 under About), which the native client ports.
  const settingsDemo = (options.demo?.startsWith("settings-") ?? false) || isTriageSettingsDemo(options.demo ?? "") || isUpdateDemo(options.demo ?? "");
  if (settingsDemo) (globalThis as { isTauri?: boolean }).isTauri = true;
  // Conversations of several messages are served whole only for the "thread" demos; the
  // others keep the one-message conversations the earlier captures were made with.
  const threadDemo = options.demo === "thread" || (options.demo?.startsWith("thread-") ?? false);
  mockWindows("main");
  // The security demos' verdicts, sender checks and hints (security-demos.ts).
  const opened = data.threads.find((t) => t.id === options.select);
  if (opened) {
    prepareSecurityDemo(options.demo ?? "", {
      id: opened.id + "-m1", accountId: opened.account, bodyVersion: 1, fromEmail: opened.from[1],
      subject: opened.subject, rfcMessageId: opened.id + "@example.test",
    }, { language: options.language, theme: options.theme });
  }
  mockIPC(triageIpc(options.demo ?? "", async (command, args) => {
    const a = (args ?? {}) as Record<string, unknown>;
    const security = securityAnswer(command, a, (id) => {
      const t = data.threads.find((x) => x.id === id);
      return t ? detail(t) : null;
    });
    if (security !== undefined) return security;
    const exported = exportAnswer(options.demo ?? "", command, a, (id) => {
      const t = data.threads.find((x) => x.id === id);
      return t ? detail(t) : null;
    });
    if (exported !== undefined) return exported;
    const update = updateAnswer(command, options.demo ?? "", NATIVE_VERSION);
    if (update !== undefined) return update;
    if (settingsDemo) {
      const answer = settingsAnswer(command, options, a);
      if (answer !== undefined) return answer;
    }
    switch (command) {
      case "get_settings":
        return { ...useWaftmailStore.getState().settings, language: options.language, theme: options.theme };
      case "list_accounts": return accounts;
      // `tour-<n>`: what the native client reads when it runs outside an app bundle (the tour's
      // screenshots are of the bare binary), "unknown", so both show the tour's permission row.
      case "notification_permission": return /^tour-\d$/.test(options.demo ?? "") ? "unknown" : null;
      case "list_folders": return a.accountId ? folders.filter((f) => f.accountId === a.accountId) : folders;
      case "update_folder_meta": return null;
      case "set_folder_hidden": return null;
      case "list_provider_presets": return providerPresets;
      // 测试收发连接 in the "add-account-result" demo: the server refuses the password.
      case "test_imap_connection": return { ok: false, message: "邮箱服务器拒绝了密码或授权码: AUTHENTICATIONFAILED" };
      case "mutate_threads": {
        const req = (a.req ?? {}) as { threadIds?: string[]; action?: string };
        if ((LIST_STATE_DEMO.test(options.demo ?? "") || allInTrash) && req.action === "read") for (const id of req.threadIds ?? []) readThreads.add(id);
        if (options.demo?.startsWith("flow") && ["archive", "snooze", "trash", "spam"].includes(req.action ?? "")) {
          for (const id of req.threadIds ?? []) flowGone.add(id);
        }
        return null;
      }
      case "list_threads": {
        // The list demos: the first read never comes back, or fails; an empty system folder.
        if (options.demo === "list-loading" || options.demo === "flow-loading") return new Promise(() => {});
        if (failList || options.demo === "list-error" || options.demo === "flow-error") throw new Error("list_threads failed");
        if (options.demo?.startsWith("list-empty-") && a.folderRole !== "inbox") return [];
        if (LIST_STATE_DEMO.test(options.demo ?? "")) {
          const { onlyUnread, hasAttachment } = a as { onlyUnread?: boolean; hasAttachment?: boolean };
          return data.threads.filter((t) => !a.accountId || t.account === a.accountId).map(summary)
            .map((s) => (readThreads.has(s.id) ? { ...s, isUnread: false } : s))
            .filter((s) => (!onlyUnread || s.isUnread) && (!hasAttachment || s.hasAttachments));
        }
        const accountId = a.accountId as string | undefined;
        // A label lists what is filed in it; the fixture files everything in the Inbox.
        const folderId = a.folderId as string | undefined;
        return data.threads.filter((t) => !accountId || t.account === accountId).map(summary)
          .map((s) => (readThreads.has(s.id) ? { ...s, isUnread: false } : s))
          .filter((s) => !folderId || s.folderId === folderId)
          .filter((s) => !(a as { onlyUnread?: boolean }).onlyUnread || s.isUnread)
          .filter((s) => !flowGone.has(s.id));
      }
      case "get_thread_detail": {
        if (options.demo === "list-reader-loading") return new Promise(() => {});
        const t = data.threads.find((x) => x.id === a.threadId);
        return t ? exportDetail(options.demo ?? "", threadDemo && (t.count ?? 1) > 1 ? conversation(t) : detail(t)) : null;
      }
      case "get_message_body": {
        if (threadDemo) {
          const m = data.threads.filter((t) => (t.count ?? 1) > 1).flatMap((t) => conversation(t).messages)
            .find((x) => x.id === a.messageId);
          if (m) return { htmlBody: m.htmlBody, textBody: m.textBody, inlinePreviews: {} };
        }
        const t = data.threads.find((x) => x.id + "-m1" === a.messageId);
        return t ? { htmlBody: body(t.fixture), textBody: t.snippet, inlinePreviews: {} } : null;
      }
      case "get_triage_counts": return {};
      case "get_translation_config": return FRESH_TRANSLATION_CONFIG;
      case "translate_segments": {
        const req = (a.req ?? {}) as { segments?: string[] };
        return {
          translations: (req.segments ?? []).map(pseudoTranslate),
          detectedLanguage: null, provider: "google", providerLabel: "Google 翻译", fromCache: false,
        };
      }
      case "list_mail_todos": return [];
      // 问 AI ("reader-ask-ai" demos): set up with "+ready", the native sample mailbox's
      // answer written in pieces, or the key refused with "+failure".
      case "get_ai_config": {
        const ready = (options.demo?.startsWith("reader-ask-ai") || options.demo?.startsWith("reader-ai-reply")) && options.demo.includes("+ready");
        return ready
          ? { enabled: true, providerPreset: "deepseek", baseUrl: "https://api.deepseek.com/v1", model: "deepseek-flash", autoAnalyzePhishing: false, hasApiKey: true }
          : null;
      }
      case "ai_ask_mail_selection": {
        if (options.demo?.includes("+failure")) {
          throw { kind: "key", message: "AI 服务不认这个密钥，可能填错了或已失效", detail: "Incorrect API key provided" };
        }
        const answer = sampleAiAnswer(String(a.text ?? ""));
        const channel = a.onEvent as { onmessage?: (event: { delta: string }) => void } | undefined;
        for (let i = 0; i < answer.length; i += 4) channel?.onmessage?.({ delta: answer.slice(i, i + 4) });
        return answer;
      }
      case "search_messages": {
        // A plain substring match over subject and snippet, the first match in the snippet
        // marked as FTS5 marks it (the native client's sample mode searches the same way).
        const req = (a.req ?? {}) as { query?: string; accountId?: string | null; limit?: number };
        const query = String(req.query ?? "").trim().toLowerCase();
        if (!query) return [];
        return data.threads
          .filter((t) => !req.accountId || t.account === req.accountId)
          .filter((t) => (t.subject + "\n" + t.snippet).toLowerCase().includes(query))
          .slice(0, req.limit ?? 20)
          .map((t) => {
            const s = summary(t);
            const at = t.snippet.toLowerCase().indexOf(query);
            const snippet = at < 0 ? t.snippet
              : t.snippet.slice(0, at) + "\u0001" + t.snippet.slice(at, at + query.length) + "\u0002" + t.snippet.slice(at + query.length);
            return {
              threadId: t.id, messageId: t.id + "-m1", accountId: s.accountId, accountColor: s.accountColor,
              subject: t.subject, fromName: t.from[0], fromEmail: t.from[1], highlightedSnippet: snippet,
              isSpam: false, date: s.lastDate, isUnread: s.isUnread, hasAttachments: s.hasAttachments,
            };
          });
      }
      default: return null;
    }
  }), { shouldMockEvents: true });
  const host = document.body.appendChild(document.createElement("div"));
  host.id = "root";
  const root = createRoot(host);
  flushSync(() => root.render(<App />));
  const ready = async () => {
    const nothingOpen = NOTHING_OPEN_DEMOS.includes(options.demo ?? "");
    for (let i = 0; i < 100 && !nothingOpen && useWaftmailStore.getState().threads.length === 0; i++) await new Promise((r) => setTimeout(r, 30));
    // The reader-loading demo's read never comes back: the selection is left waiting.
    const readerWaits = options.demo === "list-reader-loading";
    if (options.select && !nothingOpen) {
      const opening = useWaftmailStore.getState().selectThread(options.select);
      if (!readerWaits) await opening;
    }
    // Let the reader frame load and settle its height.
    for (let i = 0; i < 60 && !readerWaits; i++) {
      await new Promise((r) => setTimeout(r, 50));
      const frame = document.querySelector<HTMLIFrameElement>('[data-tour="reader"] iframe');
      if (!options.select || (frame && frame.getBoundingClientRect().height > 150)) break;
    }
    await new Promise((r) => setTimeout(r, 700));
    if (options.demo) await openDemo(options.demo, options.select);
    (window as { __waftReady?: boolean }).__waftReady = true;
  };
  void ready();
}
