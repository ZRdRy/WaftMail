// Mounts the current React compose window (ComposeWindowRoot) on the synthetic data in
// fixtures/ui/main-window.json, with a mocked backend, so the WebView interface can be captured
// as the reference the GPUI compose window is compared against. The draft is built the way the
// main window builds it (openCompose / openReply in useWaftmailStore.ts, replyFields in
// lib/reply.ts). Nothing here talks to a real account or the network, and nothing is sent.
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { MotionGlobalConfig } from "motion/react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { ComposeWindowRoot } from "@/components/ComposeWindow";
import { latestReplyMessage, replyFields, signatureHtml } from "@/lib/reply";
import { useWaftmailStore } from "@/store/useWaftmailStore";
import type { Account, ComposeDraft, MessageDetail } from "@/types/mail";
import "@/styles/index.css";
import data from "../fixtures/ui/main-window.json";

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
})) as Account[];

/** The conversation's one message, as ui-reference/main-window.tsx serves it. */
function message(t: (typeof data.threads)[number]): MessageDetail {
  const account = accounts.find((a) => a.id === t.account)!;
  return {
    id: t.id + "-m1", threadId: t.id, accountId: account.id, rfcMessageId: t.id + "@example.test",
    subject: t.subject, snippet: t.snippet, from: { name: t.from[0], email: t.from[1] }, replyTo: null,
    to: [{ name: account.displayName, email: account.email }],
    cc: [], bcc: [], date: NOW - t.ago * 60_000, isUnread: !!t.unread, isStarred: !!t.starred, isDraft: false,
    bodyVersion: 1, htmlBody: body(t.fixture), textBody: t.snippet, trackerCount: 0, trackerVendors: [],
    otpCode: t.otp ?? null, attachments: [],
  } as unknown as MessageDetail;
}

export interface MountOptions {
  theme: "light" | "dark";
  language: string;
  /** "new": 新邮件 (compose button, ⌘N). "reply"/"replyAll"/"forward": of `thread`. */
  scenario: "new" | "reply" | "replyAll" | "forward";
  thread?: string;
  /** A new message's fields filled (compose/window/demo.rs `demo_partial`, the same values). */
  fill?: "filled" | "attachments" | "check-subject" | "check-attachment";
  /**
   * "quote": the quoted original expanded; "cc": Cc and Bcc shown; "from": the account
   * picker open; "suggest": `lumen` typed in To, its suggestions open; "invalid": an
   * incomplete address typed in To and left; "send": 发送 pressed (the checks' dialog).
   */
  demo?: "quote" | "cc" | "from" | "suggest" | "invalid" | "send";
  /**
   * The AI states (compose/window/ai.rs `run_ai_demo`): "setup" the drawer without AI set up
   * (AiQuickSetup); "drawer" the drawer set up; "preview" 润色优化 run and its preview shown;
   * "bar" a reply AI wrote, with AiDraftBar; "bar-versions" that bar after 换一版. The answers
   * are the native sample mailbox's stand-in's.
   */
  ai?: "setup" | "drawer" | "preview" | "bar" | "bar-versions";
}

/** The native sample mailbox's stand-in answers (compose/window/ai.rs). */
const SAMPLE_POLISH_NOTE = "（示例邮箱没有连接 AI 服务，这是演示结果。）";
const SAMPLE_REPLY = "（示例邮箱没有连接 AI 服务，这是演示草稿。）";
/** The request an AI-written reply came from (compose/window/ai.rs `run_ai_demo`). */
const SAMPLE_AI_REPLY = {
  threadId: "t03", intent: "confirm", tone: "professional", customInstruction: "", intentPrompt: "", tonePrompt: "",
  guidance: "", audience: [], previousVersion: "", revision: "",
};

/** The fields `fill` puts in a new message (as compose/window/demo.rs `demo_partial`). */
function filled(fill: MountOptions["fill"]): Partial<ComposeDraft> | undefined {
  if (!fill) return undefined;
  const base: Partial<ComposeDraft> = {
    to: ["xiaowen.lin@lumen.example", "priya@lumen.example"],
    cc: ["ops-bot@lumen.example"],
    subject: "Q1 发布计划 / Q1 launch plan",
    htmlBody: "<p>晓雯、Priya：评审时间定在周四下午三点。</p><p>The review is on Thursday at 3 pm.</p>",
  };
  const inline = (filename: string, mimeType: string, text: string) =>
    ({ filename, mimeType, dataBase64: btoa(text), stagedId: null, size: text.length });
  switch (fill) {
    case "attachments":
      return {
        ...base,
        attachments: [
          inline("Q1-launch-plan.pdf", "application/pdf", "%PDF-1.4 synthetic\n"),
          inline("review-agenda.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "synthetic"),
        ],
      };
    case "check-subject": return { ...base, subject: "" };
    case "check-attachment":
      return { ...base, htmlBody: "<p>评审材料见附件。</p><p>The review notes are attached.</p>" };
    default: return base;
  }
}

/**
 * `suggest_contacts` over the sample mailbox's correspondents, as the native client's sample
 * mode answers it (compose/store.rs `MemoryDrafts`): the query anywhere in the address or the
 * name, the most frequent first, then by address, at most eight.
 */
function suggestContacts(query: string) {
  const contacts: { email: string; name: string; score: number }[] = [];
  for (const t of data.threads) {
    const [name, email] = t.from;
    const known = contacts.find((c) => c.email.toLowerCase() === email.toLowerCase());
    if (known) known.score += 1;
    else contacts.push({ email, name, score: 1 });
  }
  const q = query.trim().toLowerCase();
  return contacts
    .filter((c) => c.email.toLowerCase().includes(q) || c.name.toLowerCase().includes(q))
    .sort((a, b) => b.score - a.score || (a.email < b.email ? -1 : a.email > b.email ? 1 : 0))
    .slice(0, 8);
}

/** Types into a React-controlled field, as the keyboard would. */
function typeInto(input: HTMLInputElement, text: string) {
  input.focus();
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

/** `openCompose(partial)` in useWaftmailStore.ts, with the window's draft id fixed. */
function openCompose(partial: Partial<ComposeDraft> | undefined): ComposeDraft {
  const defaultAcc = partial?.accountId || accounts.find((a) => a.provider !== "demo")?.id || accounts[0]?.id || "";
  const acc = accounts.find((a) => a.id === defaultAcc);
  const sigHtml = signatureHtml(acc?.signature);
  const mode = partial?.mode ?? (partial?.inReplyTo != null ? "reply" : "new");
  const newReply = (mode === "reply" || mode === "replyAll") && !partial?.draftId;
  return {
    attachments: partial?.attachments ?? [],
    mode,
    replyNotice: partial?.replyNotice,
    accountId: defaultAcc,
    to: partial?.to ?? [],
    cc: partial?.cc ?? [],
    bcc: partial?.bcc ?? [],
    subject: partial?.subject ?? "",
    htmlBody: newReply ? (partial?.htmlBody ?? "") + sigHtml : partial?.htmlBody ?? sigHtml,
    quotedReply: partial?.quotedReply ?? null,
    inReplyTo: partial?.inReplyTo ?? null,
    references: partial?.references ?? null,
    threadId: partial?.threadId ?? null,
    draftId: partial?.draftId ?? "draft:00000000-0000-4000-8000-000000000001",
    aiReply: partial?.aiReply ?? null,
  };
}

function draftFor(options: MountOptions): ComposeDraft {
  if (options.scenario === "new") return openCompose(filled(options.fill));
  const t = data.threads.find((x) => x.id === (options.thread ?? "t03"))!;
  const msg = latestReplyMessage([message(t)]);
  const own = accounts.find((a) => a.id === msg.accountId)!.email;
  const aiReply = options.ai?.startsWith("bar") ? SAMPLE_AI_REPLY : undefined;
  return openCompose({ ...replyFields(msg, options.scenario, own), attachments: [], aiReply } as Partial<ComposeDraft>);
}

export function mount(options: MountOptions) {
  fixClock();
  MotionGlobalConfig.skipAnimations = true;
  mockWindows("compose-1");
  let draft: ComposeDraft | undefined;
  mockIPC(async (command, args) => {
    switch (command) {
      case "compose_window_draft": return draft;
      case "get_settings":
        return { ...useWaftmailStore.getState().settings, language: options.language, theme: options.theme };
      case "list_accounts": return accounts;
      case "get_ai_config":
        return options.ai && options.ai !== "setup"
          ? { enabled: true, providerPreset: "deepseek", baseUrl: "https://api.deepseek.com/v1", model: "deepseek-flash", autoAnalyzePhishing: false, hasApiKey: true }
          : null;
      case "ai_polish_draft": {
        const req = (args as { req: { draftHtml: string; draftText: string } }).req;
        return { revisedSubject: null, revisedHtml: req.draftHtml, revisedText: req.draftText, changeSummary: SAMPLE_POLISH_NOTE };
      }
      case "ai_generate_reply":
        return { subject: "", htmlBody: `<p>${SAMPLE_REPLY}</p>`, textBody: SAMPLE_REPLY };
      case "suggest_contacts": return suggestContacts(String((args as { query?: string })?.query ?? ""));
      case "save_draft": return draft?.draftId ?? null;
      default: return null;
    }
  }, { shouldMockEvents: true });
  // The draft is built in the interface language, as the main window builds it.
  void import("@/i18n").then(({ applyUiLanguage }) => {
    applyUiLanguage(options.language as Parameters<typeof applyUiLanguage>[0]);
    draft = draftFor(options);
    const host = document.body.appendChild(document.createElement("div"));
    host.id = "root";
    const root = createRoot(host);
    flushSync(() => root.render(<ComposeWindowRoot />));
    void ready();
  });
  // The send button: the one with lucide's Send icon, whatever the interface language.
  const sendButton = () => document.querySelector<SVGElement>("button svg.lucide-send")?.closest("button");
  const ready = async () => {
    for (let i = 0; i < 100 && !document.querySelector(".ProseMirror"); i++) await new Promise((r) => setTimeout(r, 30));
    await new Promise((r) => setTimeout(r, 400));
    if (options.demo === "quote") {
      document.querySelector<HTMLButtonElement>("[data-reply-quote] button[aria-expanded]")?.click();
    } else if (options.demo === "cc") {
      for (const button of Array.from(document.querySelectorAll<HTMLButtonElement>("button"))) {
        if (["抄送", "Cc", "密送", "Bcc"].includes(button.textContent ?? "")) button.click();
      }
    } else if (options.demo === "from") {
      document.querySelector<HTMLButtonElement>('button[aria-haspopup="dialog"]')?.click();
    } else if (options.demo === "suggest" || options.demo === "invalid") {
      const to = document.querySelector<HTMLInputElement>('input[autocomplete="off"]')!;
      typeInto(to, options.demo === "suggest" ? "lumen" : "xiaowen.lin@");
      if (options.demo === "invalid") {
        // Left for the subject (RecipientField's blur).
        const inputs = Array.from(document.querySelectorAll<HTMLInputElement>("input"));
        inputs.find((i) => i !== to && i.getAttribute("autocomplete") !== "off" && i.type !== "file")?.focus();
      }
    } else if (options.demo === "send") {
      sendButton()?.click();
    }
    if (options.ai === "setup" || options.ai === "drawer" || options.ai === "preview") {
      // The toolbar's AI 润色整理.
      document.querySelector<SVGElement>("button svg.lucide-sparkles")?.closest("button")?.click();
      await new Promise((r) => setTimeout(r, 300));
      if (options.ai === "preview") {
        // 润色优化, the first chip (the chips sit just before the instruction's form).
        document.querySelector("form")?.previousElementSibling?.querySelector<HTMLButtonElement>("button")?.click();
      }
    } else if (options.ai === "bar-versions") {
      // AI 草稿's 换一版.
      document.querySelector<HTMLButtonElement>("[data-ai-draft-bar] button")?.click();
    }
    await new Promise((r) => setTimeout(r, 500));
    (window as { __waftReady?: boolean }).__waftReady = true;
  };
}
