import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { flushSync } from "react-dom";
import { createRoot, type Root } from "react-dom/client";
import { toast } from "sonner";
import { App } from "@/App";
import { applyUiLanguage } from "@/i18n";
import { applyWindowsAppearance } from "@/lib/windowsAppearance";
import { moveOptions } from "@/lib/moveTargets";
import type { AccountProfileFields, NotificationPermissionState } from "@/lib/tauri";
import { useFirstRun } from "@/lib/firstRun";
import { useWaftmailStore } from "@/store/useWaftmailStore";
import type { Account, AppSettings, Folder, MailTodo, ThreadDetail, WebDavCredentialRow, WebDavCredentialStatus, WebDavPreview, WebDavSetup, WebDavStatus } from "@/types/mail";
import { open as openComposer, paste, pasteImage, stagedImages } from "./mail-interactions";
import { trashMutations } from "./trash-mutations";

const work = {
  id: "work", email: "team@example.test", displayName: "林舟", provider: "gmail",
  authMethod: "password", serverConfig: { imapHost: "imap.gmail.com" },
  color: "#3875ff", signature: "", unreadCount: 3,
} as Account;
const personal = {
  ...work, id: "personal", email: "personal@example.test", displayName: "周晴",
  provider: "outlook", authMethod: "oauth", serverConfig: { imapHost: "" },
} as Account;
const accounts = [work, personal];
const labels = ["官方邮件", "github", "google", "Nintendo", "openai", "steam", "青龙面板"];
const folders: Folder[] = labels.map((label, index) => ({
  id: "label-" + index, accountId: work.id, name: label, role: "label",
  remoteName: index > 0 && index < 6 ? "官方邮件/" + label : label,
  imapPath: index > 0 && index < 6 ? "官方邮件/" + label : undefined,
  unreadCount: 0, totalCount: 0, isPinned: false, sortOrder: index, isSystem: false, isHidden: false,
}));
folders.push({
  ...folders[0], id: "outlook-team", accountId: personal.id,
  remoteName: "outlook-team", pathSegments: ["官方邮件"],
}, {
  ...folders[1], id: "outlook-github", accountId: personal.id,
  remoteName: "outlook-github", imapPath: undefined, pathSegments: ["官方邮件", "github"],
});
const subjects = ["供应商合同确认", "项目评审材料", "报销单已受理"];
const actions = ["确认合同的交付日期", "提交项目评审反馈"];
const sender = { name: "示例团队", email: "projects@example.test" };
const letters = subjects.map((subject, index): ThreadDetail => {
  const id = "thread-" + index;
  const date = Date.now() - index * 3600_000;
  const text = index < 2 ? "请在本周内" + actions[index] + "。" : "已收到你的申请。";
  return {
    summary: {
      id, subject, accountId: work.id, accountEmail: work.email, accountColor: work.color,
      snippet: text, participants: [sender], lastDate: date, messageCount: 1, isUnread: true,
      inInbox: true, isStarred: false, isDraft: false, isSent: false, isTrash: false, isImportant: false,
      isArchived: false, isSpam: false, hasAttachments: false, folderId: "inbox", trackerCount: 0, labels: [],
    },
    messages: [{
      id: "message-" + index, subject, threadId: id, accountId: work.id,
      rfcMessageId: id + "@example.test", from: sender, replyTo: null, to: [], cc: [], bcc: [],
      snippet: text, date, isUnread: true, isStarred: false, isDraft: false,
      htmlBody: "<p>" + text + "</p>", textBody: text, trackerCount: 0, trackerVendors: [], attachments: [],
    }],
  };
});
letters[0].messages.push({
  ...letters[0].messages[0],
  id: "message-0-follow-up",
  subject: "交付安排补充",
  date: letters[0].messages[0].date + 60_000,
  snippet: "补充了交付地点，请查看项目群通知。",
  htmlBody: "<p>补充了交付地点，请查看项目群通知。</p>",
  textBody: "补充了交付地点，请查看项目群通知。",
});
letters[0].summary.messageCount = 2;

let root: Root | undefined;
let settings: AppSettings = {
  ...useWaftmailStore.getState().settings, language: "zh-CN", theme: "light", markReadOnOpen: false,
  accountOrganization: {
    work: { alias: "团队邮箱", group: "工作" },
    personal: { alias: "私人邮箱", group: "个人" },
  },
};
let todos: MailTodo[] = [];
const requests: { accountId?: string; messageId?: string }[] = [];
const profileUpdates: unknown[] = [];
const removed = new Set<string>();
const { mutations, mutate, moveWithUndo, undoMoves } = trashMutations(({ threadIds, action }) => {
  if (action === "trash") threadIds.forEach((id) => removed.add(id));
  if (action === "unarchive" || action === "restore") threadIds.forEach((id) => removed.delete(id));
});
const webdavCalls: string[] = [];
const NAS_FINGERPRINT = "7a5b58603c4383e2809344d54554b64a69b221bb1e6d853b516034fa4dac08de";
const externalUrls: string[] = [];
let webdav: WebDavStatus = { url: null, accountCount: 0, lastSyncedAt: null, issue: null };
const credentialCalls: string[] = [];
let credentialStatus: WebDavCredentialStatus = { enabled: false, selectedIds: [], issue: null, operation: null };
let failCredentialBackup = false;
let failCredentialWithdrawal = false;
let credentialKeyMissing = false;
let credentialSelection: string[] = [];
const fixtureRecoveryKey = "wv1-" + "R".repeat(43);
const credentialRows: WebDavCredentialRow[] = [
  { id: "finance", email: "finance@example.test", outcome: "ready" },
  { id: "work", email: work.email, outcome: "ready" },
  { id: "changed", email: "projects@example.test", outcome: "serverChanged" },
];
const importPreview: WebDavPreview = {
  token: "setup",
  items: [
    { id: "work", email: work.email, action: "upload", keepLocalServer: false, local: null, cloud: null },
    { id: "archive", email: "studio@example.test", action: "import", keepLocalServer: false, local: null, cloud: null },
  ],
};
const profile = { displayName: "林舟", alias: "团队邮箱", group: "工作", color: "#397afb", signature: "", incoming: "imap.example.test:993", outgoing: "smtp.example.test:587" };
const conflictPreview: WebDavPreview = {
  token: "conflict",
  items: [{
    id: "work", email: work.email, action: "conflict", keepLocalServer: true,
    local: profile, cloud: { ...profile, alias: "项目邮箱", incoming: "imap.studio.example.test:993" },
  }],
};

function addTodos(items: MailTodo[]) {
  const additions = items.filter((row) => !todos.some((saved) => saved.id === row.id));
  todos = [...todos, ...additions];
  if (additions.length > 0) void emit("waftmail://todos-changed");
  return additions.length;
}

function sampleTodo(index: number): MailTodo {
  return {
    id: "todo-" + index, messageId: "message-" + index, threadId: "thread-" + index, sourceSubject: subjects[index],
    title: actions[index], dueOn: index ? null : "2026-12-10", completed: false,
  };
}

export function deliverBackgroundTodos() {
  if (settings.autoExtractTodos) addTodos(actions.map((_, index) => sampleTodo(index)));
}

let permission: NotificationPermissionState = "denied";
export const notificationActions: string[] = [];
export function returnFromNotificationSettings(state: NotificationPermissionState) {
  permission = state;
  window.dispatchEvent(new Event("focus"));
}
export const startWelcomeTour = () => useFirstRun.setState({ phase: "waiting", askForAccount: false });

export function mount() {
  applyWindowsAppearance(document.documentElement, navigator.platform);
  if (/^Linux/i.test(navigator.platform)) {
    document.documentElement.dataset.windowPlatform = "linux";
  }
  const storage = new Map([["waftmail.firstRun.intro", "1"], ["waftmail.firstRun.tour", "1"]]);
  Object.defineProperty(window, "localStorage", { configurable: true, value: {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
    removeItem: (key: string) => storage.delete(key),
  }});
  applyUiLanguage("zh-CN");
  mockWindows("main");
  mockIPC((command, raw) => {
    const args = (raw ?? {}) as {
      accountId?: string; messageId?: string; threadId?: string; completed?: boolean; id?: string; settings?: AppSettings;
      req?: { threadIds: string[]; action: string }; request?: WebDavSetup; token?: string;
      accountIds?: string[]; recoveryKey?: string; url?: string; tokens?: string[];
      original?: AccountProfileFields; updated?: AccountProfileFields;
      choices?: Record<string, "local" | "cloud">;
    };
    switch (command) {
      case "plugin:opener|open_url": externalUrls.push(args.url!); return null;
      case "notification_permission": return permission;
      case "request_notification_permission":
        notificationActions.push("request"); permission = "denied"; return permission;
      case "open_notification_settings": notificationActions.push("settings"); return null;
      case "get_settings": return settings;
      case "save_settings": settings = args.settings!; return null;
      case "list_accounts": return [...accounts];
      case "list_provider_presets": return [];
      case "list_folders": return folders;
      case "list_allowed_image_senders":
      case "review_sync_ops": return [];
      case "get_cache_stats": return [0, 0];
      case "list_threads": return !args.accountId || args.accountId === work.id
        ? letters.filter((letter) => !removed.has(letter.summary.id)).map((letter) => letter.summary) : [];
      case "get_thread_detail": return letters.find((letter) => letter.summary.id === args.threadId) ?? null;
      case "mutate_threads": return mutate(args.req!);
      case "move_with_undo": return moveWithUndo(args.req!);
      case "undo_moves": return undoMoves(args.tokens!);
      case "webdav_status": return webdav;
      case "preview_webdav_sync":
        webdavCalls.push("preview");
        // A NAS on the home network: macOS refuses local network access after asking.
        if (args.request?.url.startsWith("https://192.168.1.20")) {
          void emit("waftmail://local-network-waiting", true);
          return new Promise((_, reject) => setTimeout(() => {
            void emit("waftmail://local-network-waiting", false);
            reject(new Error("macOS 未允许 Waft 访问本地网络。请在“隐私与安全性 › 本地网络”中打开 Waft"));
          }, 700));
        }
        // A NAS with a certificate it made itself.
        if (args.request?.url.startsWith("https://192.168.1.10")) {
          if (args.request.certificate !== NAS_FINGERPRINT) throw new Error("这台设备使用自己签发的证书，需要确认后才能连接");
          webdavCalls.push("trusted:" + args.request.certificate.slice(0, 8));
        }
        if (args.request?.passphrase !== "fixture correct sync phrase") throw new Error("同步密码错误或 WebDAV 文件已损坏");
        return importPreview;
      case "inspect_webdav_certificate":
        webdavCalls.push("inspect");
        return { host: "192.168.1.10", fingerprint: NAS_FINGERPRINT, name: "DiskStation", expires: Date.UTC(2036, 11, 8) };
      case "open_local_network_settings":
        webdavCalls.push("local-network-settings");
        return null;
      case "confirm_webdav_sync":
        webdavCalls.push("confirmed:" + args.token + ":" + (args.choices?.work ?? ""));
        if (args.token === "setup") {
          accounts.push({ ...personal, id: "studio", email: "studio@example.test", displayName: "工作室邮箱", needsReauth: true, lastSyncedAt: null });
          webdav = { url: "https://dav.example.test/waft/", accountCount: 2, lastSyncedAt: Date.now(), issue: null };
        } else if (args.token === "conflict") {
          settings = { ...settings, accountOrganization: { ...settings.accountOrganization, work: { alias: "项目邮箱", group: "工作" } } };
          accounts[0] = { ...accounts[0], signature: "New signature from the other device" };
        }
        void emit("waftmail://account-sync-changed", true);
        return null;
      case "cancel_webdav_preview":
        webdavCalls.push("cancelled:" + args.token);
        return null;
      case "sync_webdav_accounts":
        webdavCalls.push("sync");
        return conflictPreview;
      case "disconnect_webdav":
        webdav = { url: null, accountCount: 0, lastSyncedAt: null, issue: null };
        webdavCalls.push("disconnect");
        return null;
      case "webdav_credentials_status": return credentialStatus;
      case "prepare_webdav_credentials":
        credentialSelection = args.accountIds ?? [];
        credentialCalls.push("backup-preview");
        return { token: "credential-backup", recoveryKey: fixtureRecoveryKey, replacesOtherDevice: false };
      case "confirm_webdav_credentials":
        credentialCalls.push("backup-confirmed:" + args.token);
        if (failCredentialBackup) {
          failCredentialBackup = false;
          credentialStatus = { ...credentialStatus, operation: "backup" };
          void emit("waftmail://mail-credential-sync-changed");
          throw new Error("无法连接 WebDAV，请检查地址和网络");
        }
        credentialStatus = { enabled: true, selectedIds: credentialSelection, issue: null, operation: null };
        void emit("waftmail://mail-credential-sync-changed");
        return null;
      case "retry_webdav_credentials":
        credentialCalls.push("backup-retried");
        if (credentialKeyMissing && !args.recoveryKey) return false;
        if (credentialKeyMissing && args.recoveryKey !== fixtureRecoveryKey) throw new Error("恢复密钥错误或邮箱凭据文件损坏");
        credentialKeyMissing = false;
        credentialStatus = { enabled: true, selectedIds: credentialSelection, issue: null, operation: null };
        void emit("waftmail://mail-credential-sync-changed");
        return true;
      case "preview_webdav_credential_restore":
        credentialCalls.push("restore-preview");
        if (args.recoveryKey !== fixtureRecoveryKey) throw new Error("恢复密钥错误或邮箱凭据文件损坏");
        return { token: "credential-restore", rows: credentialRows, updatedAt: Date.now() };
      case "confirm_webdav_credential_restore": {
        credentialCalls.push("restore-confirmed:" + args.token);
        const finance = accounts.findIndex((account) => account.id === "finance");
        accounts[finance] = { ...accounts[finance], needsReauth: false };
        void emit("waftmail://data-changed");
        return credentialRows.map((row, index) => ({
          ...row, outcome: index === 0 ? "restored" : index === 1 ? "loginFailed" : row.outcome,
        }));
      }
      case "disable_webdav_credentials":
        credentialCalls.push("disabled");
        if (failCredentialWithdrawal) {
          failCredentialWithdrawal = false;
          credentialStatus = { ...credentialStatus, operation: "withdraw" };
          void emit("waftmail://mail-credential-sync-changed");
          throw new Error("无法连接 WebDAV，请检查地址和网络");
        }
        credentialStatus = { enabled: false, selectedIds: [], issue: null, operation: null };
        void emit("waftmail://mail-credential-sync-changed");
        return true;
      case "cancel_webdav_credential_preview": return null;
      case "get_ai_config": return { enabled: true, hasApiKey: true, providerPreset: "custom", baseUrl: "https://ai.example.test", model: "sample" };
      case "list_mail_todos":
        return (!args.accountId || args.accountId === work.id) ? todos : [];
      case "extract_mail_todos": {
        requests.push({ accountId: args.accountId, messageId: args.messageId });
        return { scanned: 1, added: 0 };
      }
      case "update_mail_todo":
        todos = args.completed == null ? todos.filter((row) => row.id !== args.id) :
          todos.map((row) => row.id === args.id ? { ...row, completed: Boolean(args.completed) } : row);
        void emit("waftmail://todos-changed");
        return null;
      case "update_account_profile": profileUpdates.push(args); return null;
      case "edit_account_profile": {
        const original = args.original!;
        const updated = args.updated!;
        const merge = <K extends keyof AccountProfileFields>(field: K, current: string) =>
          original[field] === updated[field] ? current : updated[field];
        const index = accounts.findIndex((a) => a.id === args.accountId);
        const current = accounts[index];
        const group = settings.accountOrganization?.[current.id];
        accounts[index] = { ...current, displayName: merge("displayName", current.displayName), signature: merge("signature", current.signature) };
        settings = { ...settings, accountOrganization: { ...settings.accountOrganization,
          [current.id]: { alias: merge("alias", group?.alias ?? ""), group: merge("group", group?.group ?? "") },
        } };
        return null;
      }
      default: return null;
    }
  }, { shouldMockEvents: true });
  document.title = "WaftMail community QA";
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  flushSync(() => root!.render(<App />));
}

export function click(text: string, scope = "body") {
  const button = [...document.querySelectorAll<HTMLButtonElement>(scope + " button")]
    .find((item) => item.textContent?.trim() === text || item.getAttribute("aria-label") === text);
  if (!button) throw new Error("Missing button " + text);
  button.click();
}

export function edit(label: string, value: string) {
  const input = [...document.querySelectorAll("label")]
    .find((item) => item.textContent?.trim() === label || item.firstElementChild?.textContent?.trim() === label)!
    .querySelector("input")!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

export function editSignature(value: string) {
  const box = document.querySelector<HTMLTextAreaElement>("[role=dialog] textarea")!;
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(box, value);
  box.dispatchEvent(new Event("input", { bubbles: true }));
}

export function syncSenderName(displayName: string) {
  accounts[0] = { ...accounts[0], displayName };
  void emit("waftmail://account-sync-changed", true);
}

function settingsControl<T extends HTMLElement>(label: string) {
  const target = [...document.querySelectorAll("label")].find((item) => item.textContent?.trim() === label);
  const control = target?.control;
  if (!control) throw new Error("Missing settings control " + label);
  return control as unknown as T;
}

export function choose(label: string, value: string) {
  const select = settingsControl<HTMLSelectElement>(label);
  select.value = value;
  select.dispatchEvent(new Event("change", { bubbles: true }));
}

export function toggle(label: string) {
  const button = settingsControl<HTMLButtonElement>(label);
  button.focus();
  button.click();
}

export function clickTodo(title: string) {
  const label = [...document.querySelectorAll("[data-mail-todos] li button > span")].find((item) => item.textContent === title);
  if (!label) throw new Error("Missing task " + title);
  const button = label.closest("button");
  button?.focus();
  button?.click();
}

export const openAccounts = () => useWaftmailStore.getState().setSettingsOpen(true, "accounts");
export const openGeneral = () => useWaftmailStore.getState().setSettingsOpen(true, "general");
export const openAiReplySettings = () => useWaftmailStore.getState().setSettingsOpen(true, "aiReply");

export function writeTodoRules(value: string) {
  const box = document.querySelector<HTMLTextAreaElement>("[data-todo-rules]")!;
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(box, value);
  box.dispatchEvent(new Event("input", { bubbles: true }));
}

export function clickRuleExample(text: string) {
  const chip = [...document.querySelectorAll<HTMLButtonElement>("[data-todo-rule-example]")]
    .find((item) => item.textContent?.trim() === text);
  if (!chip) throw new Error("Missing rule example " + text);
  chip.click();
}
export const selectThread = (id: string) => useWaftmailStore.getState().selectThread(id);
export const confirmTrash = (confirmBeforeTrash: boolean) => useWaftmailStore.getState().updateSettings({ confirmBeforeTrash });
export const darkMode = () => useWaftmailStore.getState().updateSettings({ theme: "dark" });
export const lightMode = () => useWaftmailStore.getState().updateSettings({ theme: "light" });
export function addCredentialMailboxes() {
  accounts.push(
    { ...work, id: "finance", email: "finance@example.test", displayName: "财务邮箱" },
    { ...work, id: "other", email: "other@example.test", displayName: "备用邮箱" },
  );
  void emit("waftmail://account-sync-changed", true);
}
export function useCredentialDevice(device: "source" | "destination") {
  const source = device === "source";
  credentialStatus = { enabled: source, selectedIds: source ? credentialSelection : [], issue: null, operation: null };
  for (const id of ["work", "finance"]) {
    const index = accounts.findIndex((account) => account.id === id);
    accounts[index] = { ...accounts[index], needsReauth: !source };
  }
  void emit("waftmail://mail-credential-sync-changed");
  void emit("waftmail://account-sync-changed", true);
}
export function interruptNextCredentialBackup() { failCredentialBackup = true; }
export function interruptNextCredentialWithdrawal() { failCredentialWithdrawal = true; }
export function loseCredentialKey() { credentialKeyMissing = true; }
export const clearToasts = () => toast.dismiss();
export function legacyMoveOptions(verified: boolean) {
  const first = { ...folders[1], name: "Projects", remoteName: "INBOX.Work.Projects", imapPath: undefined };
  const second = { ...first, id: "legacy-second", accountId: personal.id, remoteName: "INBOX.Personal.Projects" };
  return moveOptions(
    [letters[1].summary, { ...letters[2].summary, accountId: personal.id }],
    verified ? [
      { ...first, pathSegments: ["INBOX", "Work", "Projects"] },
      { ...second, pathSegments: ["INBOX", "Work", "Projects"] },
    ] : [first, second],
  ).filter((option) => option.destination.kind === "folder").map((option) => option.destination);
}
export const state = () => ({
  requests, profileUpdates, settings, mutations, webdavCalls, externalUrls, credentialCalls, credentialStatus,
  workSignature: accounts[0].signature,
  workSender: accounts[0].displayName,
  visibleSender: useWaftmailStore.getState().accounts.find((a) => a.id === work.id)?.displayName,
  selected: useWaftmailStore.getState().selectedThreadId,
  todo: useWaftmailStore.getState().todoSelection,
});

export function compose() {
  root?.unmount();
  openComposer("compose");
}

export const editor = ".tiptap";
export const pastePlain = (text: string) => paste(editor, text);
export const pasteScreenshot = () => pasteImage(editor);
export { stagedImages };
