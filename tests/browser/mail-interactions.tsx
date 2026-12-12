import * as Tooltip from "@radix-ui/react-tooltip";
import type { Channel } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { createRoot, type Root } from "react-dom/client";
import { flushSync } from "react-dom";
import { AddAccountModal } from "@/components/AddAccountModal";
import { ComposeWindowRoot } from "@/components/ComposeWindow";
import { DecisionSettings } from "@/components/DecisionSettings";
import { SnoozePopover } from "@/components/SnoozePopover";
import { applyUiLanguage } from "@/i18n";
import type { UiLanguage } from "@/i18n/languages";
import { editAsNewFields, replyFields } from "@/lib/reply";
import { useWaftmailStore } from "@/store/useWaftmailStore";
import type {
  AiConfig, AiPolishRequest, AiReplyRequest, ComposeDraft, DecisionStatus, MessageDetail, ProviderPreset, SaveAiConfigRequest,
} from "@/types/mail";

const account = { id: "demo", displayName: "Example", email: "sender@example.test", provider: "demo" };
const preset = { id: "customImap", name: "自定义邮箱", authMethod: "password",
  imapHost: "imap.example.test", imapPort: 993, smtpHost: "smtp.example.test", smtpPort: 465,
  imapTls: true, smtpTls: "tls", accentColor: "#2563eb" } as ProviderPreset;
const qqPreset = { id: "qq", name: "QQ 邮箱 / Foxmail", authMethod: "password", authHint: "Fixture QQ hint",
  imapHost: "imap.qq.com", imapPort: 993, smtpHost: "smtp.qq.com", smtpPort: 465,
  imapTls: true, smtpTls: "tls", needsImapId: false, accentColor: "#1677ff" } as ProviderPreset;
const baseDraft: ComposeDraft = { accountId: "demo", mode: "new", to: [], cc: [], bcc: [], subject: "", htmlBody: "<p>请查阅附件。</p>", attachments: [] };
const originalReplyMessage: MessageDetail = {
  id: "orig-1",
  threadId: "thread-orig-1",
  accountId: "demo",
  rfcMessageId: "<orig-1@example.test>",
  subject: "项目报价核对",
  snippet: "请查阅附件中的报价单。",
  from: { name: "林知夏", email: "zhixia@example.test" },
  replyTo: [],
  to: [{ name: "Example", email: "sender@example.test" }],
  cc: [],
  bcc: [],
  date: Date.UTC(2026, 11, 9, 10, 30),
  isUnread: false,
  isStarred: false,
  isDraft: false,
  htmlBody: `<p>请查阅附件中的报价单。</p><img src="https://tracker.example.test/open.gif" width="1" height="1" /><table><tr><td>项目</td><td>价格</td></tr></table><p><a href="https://example.test/quote">查看详情</a></p>`,
  textBody: "请查阅附件中的报价单。\n项目 价格",
  trackerCount: 1,
  trackerVendors: ["tracker.example.test"],
  attachments: [],
};
let activeDraft: ComposeDraft = baseDraft;
let root: Root | undefined;
const sent: unknown[] = [];
const sendDelays: number[] = [];
const reminders: number[] = [];
const accountRequests: { command: string; args: unknown }[] = [];
const decisions: boolean[] = [];
const backfills: boolean[] = [];
const pastedFiles: string[] = [];
export const decisionSaves = () => decisions;
export const backfillActions = () => backfills;
export const deliveries = () => sent;
export const deliveryDelays = () => sendDelays;
export const pickedTimes = () => reminders;
export const accountsSubmitted = () => accountRequests;
export const stagedImages = () => pastedFiles;

// AI polish: set up from the drawer, an answer that streams until it is finished or stopped.
let aiFixture: AiConfig | null = null;
const polishRequests: AiPolishRequest[] = [];
const aiCancelled: string[] = [];
let finishing: (() => void) | undefined;
let stopping: (() => void) | undefined;
const POLISHED =
  '<p>请查看<a href="https://example.test/plan">方案</a>，<strong>周五</strong>前回复。</p>' +
  '<img src="https://tracker.example.test/x.gif" onerror="window.__polishRan=1">' +
  '<p><a href="javascript:window.__polishRan=1">点这里</a></p>';
export const polishFixture = () => ({ polishRequests, aiCancelled, aiFixture });
export const finishPolish = () => { finishing?.(); finishing = undefined; };
export function openPolishFixture() {
  open("compose", "zh-CN", {
    ...baseDraft,
    subject: "方案确认",
    htmlBody: '<p>请看下<a href="https://example.test/plan">方案</a>，<strong>周五</strong>前回我。</p>',
  });
}

// An AI reply opened in the compose window, written again from there.
const redoRequests: AiReplyRequest[] = [];
let redoFinishing: (() => void) | undefined;
let aiAtStart: AiConfig | null = null;
const REDONE = "<p>林老师，您好！</p><p>报价已核对无误，下周一前发合同。</p>";
export const redoFixture = () => ({ redoRequests, aiCancelled });
export const finishRedo = () => { redoFinishing?.(); redoFinishing = undefined; };
export function openAiDraftFixture() {
  aiAtStart = {
    enabled: true, providerPreset: "custom", baseUrl: "https://ai.example.test",
    model: "sample", autoAnalyzePhishing: false, hasApiKey: true,
  };
  redoRequests.length = 0;
  const aiReply: AiReplyRequest = { threadId: "thread-orig-1", intent: "confirm", tone: "formal", customInstruction: "" };
  open("compose", "zh-CN", {
    ...replyFields(originalReplyMessage, "reply", account.email, { includeQuote: false }),
    cc: [], bcc: [], attachments: [], quotedReply: null,
    htmlBody: "<p>林老师，您好！</p><p>报价单我已经逐项核对过了，价格和数量都没有问题。我们这边可以按这个报价推进，下周一前把合同发给您。</p>",
    aiReply,
  });
}

// The decision model has stopped; settings says why and offers to try again.
let statusAtStart: DecisionStatus = { working: false, decided: 0 };
let decisionAtStart: Record<string, unknown> = {};
const retries: number[] = [];
export const decisionRetries = () => retries.length;
let deferDecisionRead = false;
let finishDecisionRead: (() => void) | undefined;
export function openDecisionLoading() {
  useWaftmailStore.setState({ decisionConfig: null });
  deferDecisionRead = true;
  open("decision");
}
export const decisionReadPending = () => !!finishDecisionRead;
export const decisionProvider = () => useWaftmailStore.getState().decisionConfig?.provider;
export function finishDecisionLoad() {
  finishDecisionRead?.();
  finishDecisionRead = undefined;
}
export function openDecisionFailure() {
  decisionAtStart = { enabled: true, hasApiKey: true };
  statusAtStart = {
    working: false, error: "决策模型拒绝了 API 密钥，请更新密钥", detail: "HTTP 401: invalid key",
    failedAt: Date.now() - 60_000, decided: 0,
  };
  retries.length = 0;
  open("decision");
}
export const decisionRecovered = (decided: number) =>
  emit("waftmail://decision-status", { working: false, checkedAt: Date.now(), decided });

export function open(
  view: "compose" | "snooze" | "account" | "decision",
  language: UiLanguage = "zh-CN",
  customDraft?: ComposeDraft
) {
  root?.unmount();
  activeDraft = customDraft ?? baseDraft;
  sent.length = reminders.length = 0;
  sendDelays.length = 0;
  accountRequests.length = 0;
  decisions.length = 0;
  backfills.length = 0;
  pastedFiles.length = 0;
  aiFixture = aiAtStart;
  aiAtStart = null;
  polishRequests.length = aiCancelled.length = 0;
  let decision = {
    enabled: false, provider: "jev", baseUrl: "https://decision.example.test", model: "synthetic",
    protocol: "systemone", reply: true, categories: true, sendCheck: true, phishing: true, hasApiKey: false,
    ...decisionAtStart,
  };
  let decisionStatus = statusAtStart;
  decisionAtStart = {};
  statusAtStart = { working: false, decided: 0 };
  let backfill = false;
  applyUiLanguage(language);
  mockWindows(view === "compose" ? "compose-fixture" : "main");
  mockIPC(async (command, args) => {
    switch (command) {
      case "get_settings": return { ...useWaftmailStore.getState().settings, language };
      case "list_accounts": return [account, {
        ...account, id: "inbox", email: "inbox@example.test", serverConfig: { receiveOnly: true },
      }];
      case "compose_window_draft": return activeDraft;
      case "stage_attachment": {
        const { dataBase64 } = args as { dataBase64: string };
        pastedFiles.push(dataBase64);
        return { stagedId: "synthetic-image", size: atob(dataBase64).length };
      }
      case "suggest_contacts": {
        const { query } = args as { query: string };
        const address = query === "old" ? "stale" : "lin";
        if (query === "old") await new Promise((resolve) => setTimeout(resolve, 300));
        return [1, 2].map(n => ({ name: "林", email: address + n + "@example.test", score: 3 - n }));
      }
      case "queue_delivery": {
        const { req, delaySeconds } = args as { req: unknown; delaySeconds: number };
        sent.push(req);
        sendDelays.push(delaySeconds);
        return { deliveryId: "demo-id", sendAt: Date.now() + delaySeconds * 1000 };
      }
      case "discover_email_autoconfig": {
        const { email } = args as { email: string };
        if (email.endsWith("@imap-only.example.test")) {
          return {
            found: true, imapHost: "imap.imap-only.example.test", imapPort: 993, imapTls: true,
            smtpHost: "smtp.imap-only.example.test", smtpPort: 465, smtpTls: "tls",
            imapVerified: true, smtpVerified: true, needsImapId: false,
          };
        }
        return {
          found: false, imapHost: "", imapPort: 0, imapTls: false,
          smtpHost: "smtp.example.test", smtpPort: 465, smtpTls: "tls",
          imapVerified: false, smtpVerified: true, needsImapId: false,
          pop3Only: true, pop3Host: "pop.example.test", pop3Port: 110, pop3Security: "starttls",
        };
      }
      case "test_imap_connection": {
        accountRequests.push({ command, args });
        const { email, serverConfig } = args as { email: string; serverConfig: { pop3?: { port: number }; receiveOnly?: boolean } };
        if (serverConfig.receiveOnly) return { ok: true, message: "Fixture incoming passed" };
        if (email === "certificate@example.test") {
          return { ok: false, message: "无法验证 IMAP 服务器的证书。请检查网络或联系邮箱管理员。" };
        }
        if (serverConfig.pop3?.port === 465) {
          return { ok: false, message: "这个端口提供的是 SMTP 发信服务，请填写 POP3 收信端口。" };
        }
        return serverConfig.pop3
          ? { ok: true, message: "Fixture POP3 passed" }
          : { ok: false, message: "Fixture timeout" };
      }
      case "get_decision_config": {
        const snapshot = decision;
        if (deferDecisionRead) {
          deferDecisionRead = false;
          await new Promise<void>(resolve => { finishDecisionRead = resolve; });
        }
        return snapshot;
      }
      case "test_decision_connection": return { ok: true, message: "Connection available", latencyMs: 1 };
      case "save_decision_config": {
        const { req } = args as { req: typeof decision & { apiKey: string | null } };
        decisions.push(req.enabled);
        const { apiKey, ...saved } = req;
        decision = {
          ...saved,
          baseUrl: saved.provider === "jev" ? "https://decision.example.test" : saved.baseUrl,
          hasApiKey: apiKey ? true : decision.hasApiKey,
        };
        return decision;
      }
      case "decision_backfill": {
        const { start } = args as { start?: boolean };
        if (typeof start === "boolean") {
          backfill = start;
          backfills.push(start);
        }
        return backfill;
      }
      case "get_ai_config": return aiFixture;
      case "get_decision_status": return decisionStatus;
      case "decision_retry":
        retries.push(Date.now());
        decisionStatus = { ...decisionStatus, working: true };
        void emit("waftmail://decision-status", decisionStatus);
        return null;
      case "ai_generate_reply": {
        const { req, onEvent } = args as { req: AiReplyRequest; onEvent: Channel<{ delta: string }> };
        redoRequests.push(req);
        onEvent.onmessage({ delta: "林老师，您好！\n\n报价已核对" });
        return new Promise((resolve, reject) => {
          redoFinishing = () => resolve({
            subject: "Re: 项目报价核对", htmlBody: REDONE, textBody: "林老师，您好！\n\n报价已核对无误，下周一前发合同。",
          });
          stopping = () => reject({ kind: "cancelled", message: "已停止", detail: "" });
        });
      }
      case "test_ai_connection": return { ok: true, message: "连接成功（模型：sample）", detail: "", latencyMs: 3 };
      case "save_ai_config": {
        const { req } = args as { req: SaveAiConfigRequest };
        const { apiKey: _key, ...kept } = req;
        aiFixture = { ...kept, hasApiKey: true };
        return aiFixture;
      }
      case "ai_polish_draft": {
        const { req, onEvent } = args as { req: AiPolishRequest; onEvent: Channel<{ delta: string }> };
        polishRequests.push(req);
        // What the model has written so far, a link cut off partway.
        onEvent.onmessage({ delta: '<p>请查看<a href="https://exa' });
        onEvent.onmessage({ delta: 'mple.test/plan">方案</a>，' });
        return new Promise((resolve, reject) => {
          finishing = () => resolve({
            revisedSubject: null, revisedHtml: POLISHED, revisedText: "请查看方案，周五前回复。", changeSummary: "更简洁",
          });
          stopping = () => reject({ kind: "cancelled", message: "已停止", detail: "" });
        });
      }
      case "ai_cancel":
        aiCancelled.push((args as { requestId: string }).requestId);
        stopping?.();
        stopping = undefined;
        return true;
      case "add_password_account": accountRequests.push({ command, args }); return account;
      case "list_folders":
      case "list_threads": return [];
      default: return null;
    }
  }, { shouldMockEvents: true });
  useWaftmailStore.setState({ presets: [preset, qqPreset], addAccountOpen: view === "account" });
  const host = document.getElementById("root") ?? document.body.appendChild(document.createElement("div"));
  host.id = "root";
  root = createRoot(host);
  flushSync(() => root!.render(<Tooltip.Provider>
    {view === "compose" ? <ComposeWindowRoot /> : view === "account" ? <AddAccountModal /> : view === "decision" ? <DecisionSettings /> :
      <SnoozePopover onSelect={(time) => reminders.push(time)}><button>稍后提醒</button></SnoozePopover>}
  </Tooltip.Provider>));
}

export function type(selector: string, value: string) {
  const node = document.querySelector<HTMLInputElement>(selector)!;
  node.focus();
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(node, value);
  node.dispatchEvent(new Event("input", { bubbles: true }));
}
export function select(selector: string, value: string) {
  const node = document.querySelector<HTMLSelectElement>(selector)!;
  node.value = value;
  node.dispatchEvent(new Event("change", { bubbles: true }));
}
export function key(selector: string, key: string, composing = false) {
  document.querySelector(selector)!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, isComposing: composing }));
}
export function paste(selector: string, text: string) {
  const data = new DataTransfer();
  data.setData("text/plain", text);
  document.querySelector(selector)!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
}
export function pasteImage(selector: string) {
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScLbtAAAAABJRU5ErkJggg==";
  const data = new DataTransfer();
  data.items.add(new File([Uint8Array.from(atob(png), (char) => char.charCodeAt(0))], "截图.png", { type: "image/png" }));
  document.querySelector(selector)!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
}
export function openSentCopy() {
  const fields = editAsNewFields({
    ...originalReplyMessage, isSent: true, from: { name: "Example", email: account.email },
    to: [originalReplyMessage.from], cc: [{ name: "", email: "cc@example.test" }],
    bcc: [{ name: "", email: "bcc@example.test" }], htmlBody: "", textBody: "Title\nA < B",
  });
  open("compose", "zh-CN", { ...fields, draftId: "draft:copy", attachments: [
    { filename: "report.pdf", mimeType: "application/pdf", stagedId: "staged-copy", size: 3, dataBase64: "" },
  ] });
}

export function openReplyFixture(language: UiLanguage = "zh-CN") {
  applyUiLanguage(language);
  const replyDraft: ComposeDraft = {
    ...replyFields(originalReplyMessage, "reply", account.email),
    cc: [],
    bcc: [],
    attachments: [],
    draftId: "draft:reply-quote-fixture",
  };
  open("compose", language, replyDraft);
}

export function reopenReplyDraftHtml(savedHtmlBody: string, language: UiLanguage = "zh-CN") {
  const savedDraft: ComposeDraft = {
    ...replyFields(originalReplyMessage, "reply", account.email, { includeQuote: false }),
    cc: [],
    bcc: [],
    attachments: [],
    htmlBody: savedHtmlBody,
    quotedReply: null,
    draftId: "draft:reply-quote-reopened",
  };
  open("compose", language, savedDraft);
}

/** Opens a Radix menu the way a mouse press does, then picks the item that starts with `text`. */
export function openMenu(selector: string) {
  document.querySelector(selector)!.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true, button: 0, pointerType: "mouse" }));
}
export function pickMenuItem(text: string) {
  const item = [...document.querySelectorAll<HTMLElement>("[role=menuitem]")].find((node) => (node.textContent ?? "").trim().startsWith(text));
  if (!item) throw new Error("Missing menu item " + text);
  item.click();
}

export function click(text: string) {
  const button = [...document.querySelectorAll("button")].find(item => (item.textContent ?? "").trim().startsWith(text));
  if (!button) throw new Error("Missing button " + text);
  button.click();
}
