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
  /** "quote": the quoted original expanded; "cc": Cc and Bcc shown. */
  demo?: "quote" | "cc";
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
  if (options.scenario === "new") return openCompose(undefined);
  const t = data.threads.find((x) => x.id === (options.thread ?? "t03"))!;
  const msg = latestReplyMessage([message(t)]);
  const own = accounts.find((a) => a.id === msg.accountId)!.email;
  return openCompose({ ...replyFields(msg, options.scenario, own), attachments: [] });
}

export function mount(options: MountOptions) {
  fixClock();
  MotionGlobalConfig.skipAnimations = true;
  mockWindows("compose-1");
  let draft: ComposeDraft | undefined;
  mockIPC(async (command) => {
    switch (command) {
      case "compose_window_draft": return draft;
      case "get_settings":
        return { ...useWaftmailStore.getState().settings, language: options.language, theme: options.theme };
      case "list_accounts": return accounts;
      case "get_ai_config": return null;
      case "suggest_contacts": return [];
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
  const ready = async () => {
    for (let i = 0; i < 100 && !document.querySelector(".ProseMirror"); i++) await new Promise((r) => setTimeout(r, 30));
    await new Promise((r) => setTimeout(r, 400));
    if (options.demo === "quote") {
      document.querySelector<HTMLButtonElement>("[data-reply-quote] button[aria-expanded]")?.click();
    } else if (options.demo === "cc") {
      for (const button of Array.from(document.querySelectorAll<HTMLButtonElement>("button"))) {
        if (["抄送", "Cc", "密送", "Bcc"].includes(button.textContent ?? "")) button.click();
      }
    }
    await new Promise((r) => setTimeout(r, 500));
    (window as { __waftReady?: boolean }).__waftReady = true;
  };
}
