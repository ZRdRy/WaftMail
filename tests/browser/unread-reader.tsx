import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { App } from "@/App";
import { useWaftmailStore } from "@/store/useWaftmailStore";
import type { ComposeDraft, ThreadDetail } from "@/types/mail";
import type { ReplyMode } from "@/lib/reply";

const account = { id: "unread-fixture", email: "reader@example.test", provider: "demo",
  displayName: "Fixture", color: "#397afb", unreadCount: 3, signature: "Regards, <Fixture>" };
const sender = { name: "Fixture sender", email: "sender@example.test" };
const letters = new Map<string, ThreadDetail>();
const marked: string[] = [];
const drafts: ComposeDraft[] = [];
const subjects = ["Unread sample Alpha", "Unread sample Bravo", "Unread sample Charlie"];

function letter(index: number): ThreadDetail {
  const id = String(index);
  const subject = subjects[index];
  const date = Date.now() - index * 1000;
  return {
    summary: {
      id, subject, accountId: account.id, accountEmail: account.email, accountColor: account.color,
      snippet: subject, participants: [sender], lastDate: date, messageCount: 1, isUnread: true,
      inInbox: true, isStarred: false, isAnswered: index === 1, isDraft: false, isSent: false, isTrash: false,
      isImportant: false, isArchived: false, isSpam: false, hasAttachments: false,
      folderId: "inbox", trackerCount: 0, labels: [],
    },
    messages: [{
      id, subject, threadId: id, accountId: account.id, rfcMessageId: id + "@example.test",
      from: sender, replyTo: null, to: [], cc: [], bcc: [], snippet: subject, date,
      isUnread: true, isStarred: false, isAnswered: index === 1, isDraft: false, htmlBody: "<p>" + subject + "</p>",
      textBody: subject, trackerCount: 0, trackerVendors: [], attachments: [],
    }],
  };
}

export function mount() {
  // The blank browser-test page lacks secure-context APIs available in the desktop WebView.
  let draftSequence = 0;
  if (!crypto.randomUUID) {
    Object.defineProperty(crypto, "randomUUID", { value: () => `fixture-draft-${++draftSequence}` });
  }
  try {
    localStorage.setItem("waftmail.firstRun.intro", "1");
    localStorage.setItem("waftmail.firstRun.tour", "1");
  } catch {}
  subjects.forEach((_, index) => letters.set(String(index), letter(index)));
  const thread = letters.get("2")!;
  thread.summary.isSent = true;
  thread.summary.messageCount = 2;
  thread.messages.unshift({
    ...thread.messages[0], id: "sent", isSent: true, isUnread: false, subject: "Project plan",
    from: { name: "Fixture", email: account.email }, replyTo: [],
    to: [sender], cc: [{ name: "", email: "team@example.test" }], bcc: [{ name: "", email: "private@example.test" }],
    htmlBody: '<p><strong>Original</strong> text</p><img src="https://tracker.example.test/pixel">',
    attachments: [{ id: "file", messageId: "sent", filename: "plan.pdf", mimeType: "application/pdf", size: 3, isInline: false }],
  });
  mockWindows("main");
  mockIPC(async (command, args) => {
    switch (command) {
      case "get_settings": return { ...useWaftmailStore.getState().settings, language: "en" };
      case "list_accounts": return [account];
      case "list_provider_presets":
      case "list_folders": return [];
      case "list_threads":
        return [...letters.values()].map(detail => detail.summary)
          .filter(summary => !(args as { onlyUnread: boolean }).onlyUnread || summary.isUnread);
      case "get_thread_detail":
        return letters.get((args as { threadId: string }).threadId) ?? null;
      case "prepare_forward_attachments":
        if ((args as { messageId: string }).messageId !== "sent") throw new Error("Wrong source");
        return [{ filename: "plan.pdf", mimeType: "application/pdf", stagedId: "original", size: 3, dataBase64: "" }];
      case "open_compose_window":
        drafts.push((args as { draft: ComposeDraft }).draft);
        return null;
      case "mutate_threads": {
        const { req } = args as { req: { threadIds: string[]; action: string } };
        if (req.action !== "read") throw new Error("Expected a mark-read operation");
        for (const id of req.threadIds) {
          const detail = letters.get(id)!;
          letters.set(id, { ...detail, summary: { ...detail.summary, isUnread: false } });
          marked.push(id);
        }
        await emit("waftmail://data-changed", null);
        return null;
      }
      default: return null;
    }
  }, { shouldMockEvents: true });
  const host = document.body.appendChild(document.createElement("div"));
  host.style.height = "100vh";
  const root = createRoot(host);
  flushSync(() => root.render(<App />));
}

export function clickButton(label: string) {
  const button = [...document.querySelectorAll("button")].find(el => el.textContent?.trim() === label);
  if (!button) throw new Error("Missing button " + label);
  button.click();
}

export function mailRow(index: number) {
  return [...document.querySelectorAll<HTMLElement>('[data-tour="list"] [role="button"]')]
    .find(el => el.textContent?.includes(subjects[index]));
}

export function clickLetter(index: number) {
  const row = mailRow(index);
  if (!row) throw new Error("Missing mail row " + index);
  row.click();
}

export function goBack() {
  void useWaftmailStore.getState().selectThread(null);
}

export function reply(mode: ReplyMode) {
  const store = useWaftmailStore.getState();
  void store.openReply(letters.get("1")!.messages[0], mode);
}

export function latestDraft() {
  return drafts.at(-1);
}

export function reopenReply() {
  const draft = drafts.at(-1)!;
  useWaftmailStore.getState().openCompose({ ...draft, htmlBody: "<p>Edited reply</p>" });
  return drafts.at(-1);
}

export function state() {
  const store = useWaftmailStore.getState();
  return {
    rows: store.threads.map(thread => thread.id),
    selected: store.selectedThreadId,
    unread: store.onlyUnread,
    rendered: document.querySelector('[data-tour="reader"]')?.textContent ?? "",
    marked: [...marked],
  };
}
