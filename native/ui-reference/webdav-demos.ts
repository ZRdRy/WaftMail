// Settings › 账号's WebDAV 同步 card in each of its states (`settings-webdav…`), reached as a
// person reaches them: the card's buttons clicked and its fields typed into, with the app's
// commands answered here. The native client draws the same states from the same values
// (apps/waftmail/src/app/settings/webdav/demo.rs). Nothing here talks to a WebDAV server.
import { emit } from "@tauri-apps/api/event";
import { uiText } from "@/i18n";
import { useWaftmailStore } from "@/store/useWaftmailStore";

const JIANGUOYUN = "https://dav.jianguoyun.com/dav/WaftMail/";
const NAS = "https://nas.local:5006/WaftMail/";
const USERNAME = "alex@lumen.example";
const PASSWORD = "app-password-1234";
const PASSPHRASE = "correct horse battery";
/** 2026-05-14 01:42 UTC. */
const SYNCED_AT = 1778722920000;
/** 2026-05-12 13:05:09 UTC. */
const BACKED_UP_AT = 1778591109000;
/** 2027-03-09 UTC. */
const CERTIFICATE_EXPIRES = 1804550400000;
const FINGERPRINT = "444ddcd4f998da843425a3e043248484487600782867777c14acc2b2fe4a05a5";
const RECOVERY_KEY = "wv1-r0ZYGZQaEg43xPuMPkYON_rSTBSaYCfVhx-chR6TU74";
const LOGIN_REFUSED = "WebDAV 登录失败或没有文件夹权限";
const UNTRUSTED_CERTIFICATE = "这台设备使用自己签发的证书，需要确认后才能连接";
const LOCAL_NETWORK_DENIED = "macOS 未允许 Waft 访问本地网络。请在“隐私与安全性 › 本地网络”中打开 Waft";

const LUMEN_LOCAL = {
  displayName: "Lumen", alias: "工作", group: "Lumen", color: "#e8590c", signature: "Alex · Lumen",
  incoming: "imap.lumen.example:993", outgoing: "smtp.lumen.example:465",
};
const LUMEN_CLOUD = {
  displayName: "Lumen Studio", alias: "", group: "Lumen", color: "#7048e8", signature: "",
  incoming: "imap.lumen.example:993", outgoing: "smtp.lumen.example:587",
};
const item = (id: string, email: string, action: string, keepLocalServer = false) =>
  ({ id, email, action, keepLocalServer, local: null, cloud: null });
const FIRST_PREVIEW = {
  token: "demo-preview",
  items: [
    item("gmail/oauth/alex.chen@example.test", "alex.chen@example.test", "upload"),
    { ...item("customImap/password/alex@lumen.example", "alex@lumen.example", "conflict"), local: LUMEN_LOCAL, cloud: LUMEN_CLOUD },
    item("customImap/password/mara@example.test", "mara@example.test", "import"),
    item("customImap/password/old@lumen.example", "old@lumen.example", "update", true),
  ],
};
const SYNC_PREVIEW = {
  token: "demo-sync",
  items: [
    { ...item("customImap/password/alex@lumen.example", "alex@lumen.example", "conflict"), local: LUMEN_LOCAL, cloud: null },
    item("customImap/password/old@lumen.example", "old@lumen.example", "stopSharing"),
  ],
};
const row = (id: string, email: string, outcome: string) => ({ id, email, outcome });

const CONNECTED = new Set(["settings-webdav-connected", "settings-webdav-syncing", "settings-webdav-issue",
  "settings-webdav-conflict", "settings-webdav-disconnect"]);
const connected = (demo: string) => CONNECTED.has(demo) || demo.startsWith("settings-webdav-cred");
const never = () => new Promise<never>(() => {});

/** The app's answers to the card's commands in `demo`; `undefined` for any other command. */
export function webdavAnswer(command: string, demo: string): unknown {
  if (!demo.startsWith("settings-webdav")) return undefined;
  switch (command) {
    case "webdav_status":
      return connected(demo)
        ? { url: JIANGUOYUN, accountCount: 2, lastSyncedAt: SYNCED_AT, issue: demo === "settings-webdav-issue" ? LOGIN_REFUSED : null }
        : { url: null, accountCount: 0, lastSyncedAt: null, issue: null };
    case "webdav_credentials_status":
      if (demo === "settings-webdav-cred-on" || demo === "settings-webdav-cred-disable") {
        return { enabled: true, selectedIds: ["acct-work"], issue: null, operation: null };
      }
      if (demo === "settings-webdav-cred-pending") return { enabled: true, selectedIds: ["acct-work"], issue: null, operation: "backup" };
      return { enabled: false, selectedIds: [], issue: null, operation: null };
    case "preview_webdav_sync":
      switch (demo) {
        case "settings-webdav-busy":
        case "settings-webdav-waiting": return never();
        case "settings-webdav-error": return Promise.reject(LOGIN_REFUSED);
        case "settings-webdav-denied": return Promise.reject(LOCAL_NETWORK_DENIED);
        case "settings-webdav-certificate": return Promise.reject(UNTRUSTED_CERTIFICATE);
        case "settings-webdav-preview-empty": return { token: "demo-empty", items: [] };
        default: return FIRST_PREVIEW;
      }
    case "inspect_webdav_certificate":
      return { host: "nas.local", fingerprint: FINGERPRINT, name: "Waft Test NAS", expires: CERTIFICATE_EXPIRES };
    case "sync_webdav_accounts":
      if (demo === "settings-webdav-syncing") return never();
      return demo === "settings-webdav-conflict" ? SYNC_PREVIEW : null;
    case "prepare_webdav_credentials":
      if (demo === "settings-webdav-cred-backup") return { token: "demo-backup", recoveryKey: RECOVERY_KEY, replacesOtherDevice: false };
      if (demo === "settings-webdav-cred-update") return { token: "demo-backup", recoveryKey: null, replacesOtherDevice: true };
      return { token: null, recoveryKey: null, replacesOtherDevice: false };
    case "preview_webdav_credential_restore":
      return {
        token: "demo-restore", updatedAt: BACKED_UP_AT,
        rows: [
          row("customImap/password/alex@lumen.example", "alex@lumen.example", "ready"),
          row("customImap/password/mara@example.test", "mara@example.test", "missingAccount"),
        ],
      };
    case "confirm_webdav_credential_restore":
      return [
        row("customImap/password/alex@lumen.example", "alex@lumen.example", "restored"),
        row("customImap/password/mara@example.test", "mara@example.test", "loginFailed"),
      ];
    case "cancel_webdav_preview":
    case "cancel_webdav_credential_preview":
      return null;
    default: return undefined;
  }
}

const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** The card: the dialog's last top-level section. */
function card() {
  const sections = [...document.querySelectorAll<HTMLElement>("[role=dialog] section")].filter((s) => !s.parentElement?.closest("section"));
  return sections.at(-1) ?? null;
}

/** A button of the card whose text is `source` translated. */
function press(source: string, root: ParentNode | null = card()) {
  const text = uiText(source);
  const button = [...(root ?? document).querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.trim() === text);
  button?.click();
  return button;
}

function type(input: HTMLInputElement | null | undefined, value: string) {
  if (!input) return;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

function scrollDown() {
  const area = document.querySelector<HTMLElement>("[role=dialog] .waftmail-scroll");
  if (area) area.scrollTop = area.scrollHeight;
}

/** Opens Settings › 账号 and brings the card into the state `demo` names. */
export async function openWebDavDemo(demo: string) {
  useWaftmailStore.getState().setSettingsOpen(true, "accounts");
  await pause(900);
  const state = demo.slice("settings-webdav".length).replace(/^-/, "");
  const typed = ["busy", "error", "certificate", "waiting", "denied"].includes(state);
  if (typed || state === "form" || state === "services" || state === "opened") {
    press("连接");
    await pause(300);
  }
  if (state === "services") card()?.querySelector("summary")?.click();
  if (typed) {
    const inputs = [...(card()?.querySelectorAll<HTMLInputElement>("form input") ?? [])];
    const url = state === "busy" || state === "error" ? JIANGUOYUN : NAS;
    [url, USERNAME, PASSWORD, PASSPHRASE].forEach((value, i) => type(inputs[i], value));
    await pause(200);
    press("连接并预览");
    await pause(400);
    if (state === "waiting") await emit("waftmail://local-network-waiting", true);
  }
  if (state.startsWith("preview")) {
    press("连接");
    await pause(300);
    const inputs = [...(card()?.querySelectorAll<HTMLInputElement>("form input") ?? [])];
    [JIANGUOYUN, USERNAME, PASSWORD, PASSPHRASE].forEach((value, i) => type(inputs[i], value));
    await pause(200);
    press("连接并预览");
    await pause(400);
    if (state === "preview-chosen") card()?.querySelectorAll<HTMLInputElement>("input[type=radio]")[1]?.click();
  }
  if (state === "syncing" || state === "conflict") press("立即同步");
  if (state === "disconnect") press("断开连接");
  const toggle = () => card()?.querySelector<HTMLButtonElement>("button[role=switch]")?.click();
  if (state === "cred-select" || state === "cred-key" || state === "cred-backup" || state === "cred-update") {
    toggle();
    await pause(200);
    if (state !== "cred-select") {
      card()?.querySelector<HTMLInputElement>("input[type=checkbox]")?.click();
      await pause(100);
      press("下一步");
    }
  }
  if (state === "cred-unlock" || state === "cred-preview" || state === "cred-result") {
    press("恢复邮箱登录");
    await pause(200);
    if (state !== "cred-unlock") {
      type(card()?.querySelector<HTMLInputElement>("input[type=password]"), RECOVERY_KEY);
      await pause(100);
      press("预览要恢复的邮箱");
      await pause(300);
      if (state === "cred-result") {
        const ready = [...(card()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => b.textContent?.trim() === uiText("恢复并登录 {0} 个邮箱", 1));
        ready?.click();
      }
    }
  }
  if (state === "cred-disable") toggle();
  await pause(500);
  // "opened": where 连接 leaves the page by itself (the form's scrollIntoView).
  if (state !== "opened") scrollDown();
  await pause(300);
}
