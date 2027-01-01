import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { toast } from "sonner";
import { App } from "@/App";
import { applyUiLanguage } from "@/i18n";
import { useWaftmailStore } from "@/store/useWaftmailStore";
import type { Account, AppSettings, ComposeRequest, Folder, MessageDetail, ThreadDetail } from "@/types/mail";
import { trashMutations } from "./trash-mutations";

// A mailbox small enough to follow by eye: a question with a reply being written, mail filed
// in a folder of the user's, and one message already in the Trash.
const work = {
  id: "work", email: "team@example.test", displayName: "林舟", provider: "customImap",
  authMethod: "password", serverConfig: { imapHost: "imap.example.test" },
  color: "#3875ff", signature: "", unreadCount: 1,
} as Account;
const projects: Folder = {
  id: "label-projects", accountId: work.id, name: "项目", role: "label", remoteName: "Projects",
  unreadCount: 0, totalCount: 1, isPinned: false, sortOrder: 20, isSystem: false, isHidden: false,
};
const sender = { name: "示例团队", email: "projects@example.test" };
const me = { name: work.displayName, email: work.email };

function letter(id: string, subject: string, text: string, age: number): ThreadDetail {
  const date = Date.now() - age * 3600_000;
  return {
    summary: {
      id, subject, accountId: work.id, accountEmail: work.email, accountColor: work.color,
      snippet: text, participants: [sender], lastDate: date, messageCount: 1, isUnread: false,
      inInbox: true, isStarred: false, isDraft: false, isSent: false, isTrash: false, isImportant: false,
      isArchived: false, isSpam: false, hasAttachments: false, folderId: "work:inbox", trackerCount: 0, labels: [],
    },
    messages: [{
      id: id + "-received", subject, threadId: id, accountId: work.id,
      rfcMessageId: id + "@example.test", from: sender, replyTo: null, to: [me], cc: [], bcc: [],
      snippet: text, date, isUnread: false, isStarred: false, isDraft: false,
      htmlBody: "<p>" + text + "</p>", textBody: text, trackerCount: 0, trackerVendors: [], attachments: [],
    }],
  };
}

const replyRequest: ComposeRequest = {
  accountId: work.id, to: [sender.email], cc: [], bcc: [], subject: "Re: 交付日期确认",
  htmlBody: "<p>周五可以交付，细节稍后补充。</p>", textBody: "周五可以交付，细节稍后补充。",
  threadId: "question", draftId: "draft:reply", attachments: [],
};

function draftMessage(request: ComposeRequest, received: MessageDetail): MessageDetail {
  return {
    ...received, id: request.draftId!, subject: request.subject, from: me, to: [sender],
    snippet: request.textBody, date: received.date + 60_000, isDraft: true,
    htmlBody: request.htmlBody, textBody: request.textBody,
  };
}

const letters = [
  letter("question", "交付日期确认", "请确认本周五能否交付。", 1),
  letter("filed", "项目评审材料", "评审材料已放入共享文件夹。", 2),
  letter("deleted", "旧的活动通知", "活动已经结束。", 3),
];
letters[0].messages.push(draftMessage(replyRequest, letters[0].messages[0]));
letters[1].summary = { ...letters[1].summary, inInbox: false, folderId: projects.id };
letters[2].summary = { ...letters[2].summary, isTrash: true, inInbox: false };
const stored = new Map<string, ComposeRequest>([[replyRequest.draftId!, replyRequest]]);
// Where trashed mail was, as the app's own store keeps it.
const origins = new Map<string, { inInbox: boolean }>([["deleted", { inInbox: true }]]);

function refresh(entry: ThreadDetail) {
  entry.summary = {
    ...entry.summary,
    isDraft: entry.messages.some((message) => message.isDraft),
    messageCount: entry.messages.length,
  };
}
letters.forEach(refresh);

const { mutations, mutate, moveWithUndo, undoMoves } = trashMutations(({ threadIds, action }) => {
  for (const entry of letters.filter((item) => threadIds.includes(item.summary.id))) {
    if (action === "trash") {
      origins.set(entry.summary.id, { inInbox: entry.summary.inInbox });
      entry.summary = { ...entry.summary, isTrash: true, inInbox: false };
    } else if (action === "restore") {
      entry.summary = {
        ...entry.summary, isTrash: false, inInbox: origins.get(entry.summary.id)?.inInbox ?? true,
      };
    }
  }
});
const discards: { threadIds: string[]; messageId: string | null }[] = [];
const saves: string[] = [];
let settings: AppSettings = {
  ...useWaftmailStore.getState().settings, language: "zh-CN", theme: "light", markReadOnOpen: false,
  confirmBeforeTrash: false,
};

export function mount() {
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
      folderRole?: string; folderId?: string | null; threadId?: string; settings?: AppSettings;
      req?: { threadIds: string[]; action: string } & ComposeRequest;
      threadIds?: string[]; messageId?: string | null; ids?: string[]; tokens?: string[];
    };
    switch (command) {
      case "get_settings": return settings;
      case "save_settings": settings = args.settings!; return null;
      case "list_accounts": return [work];
      case "list_folders": return [projects];
      case "list_provider_presets":
      case "list_allowed_image_senders":
      case "review_sync_ops": return [];
      case "get_cache_stats": return [0, 0];
      case "list_threads": return letters.map((entry) => entry.summary).filter((summary) => {
        if (args.folderRole === "trash") return summary.isTrash;
        if (summary.isTrash) return false;
        if (args.folderRole === "drafts") return summary.isDraft;
        if (args.folderRole === "inbox") return summary.inInbox;
        return args.folderId ? summary.folderId === args.folderId : false;
      });
      case "get_thread_detail": {
        const entry = letters.find((item) => item.summary.id === args.threadId);
        return entry ? structuredClone(entry) : null;
      }
      case "mutate_threads": {
        const request = args.req!;
        mutate(request);
        const restored: string[] = [];
        const fallback: string[] = [];
        if (request.action === "restore") {
          for (const id of request.threadIds) {
            const origin = origins.get(id);
            if (origin) restored.push(origin.inInbox ? "inbox" : projects.id);
            else fallback.push("inbox");
          }
        }
        return { restored, fallback };
      }
      case "move_with_undo": return moveWithUndo(args.req!);
      case "undo_moves": return undoMoves(args.tokens!);
      case "discard_drafts": {
        discards.push({ threadIds: args.threadIds ?? [], messageId: args.messageId ?? null });
        const requests: ComposeRequest[] = [];
        for (const entry of letters) {
          const gone = entry.messages.filter((message) => message.isDraft && (args.messageId
            ? message.id === args.messageId
            : (args.threadIds ?? []).includes(entry.summary.id)));
          if (!gone.length) continue;
          entry.messages = entry.messages.filter((message) => !gone.includes(message));
          refresh(entry);
          for (const message of gone) {
            const request = stored.get(message.id);
            if (request) requests.push(request);
            stored.delete(message.id);
          }
        }
        return { requests, trashedMessages: [], trashedThreads: [] };
      }
      case "save_draft": {
        const request = args.req as ComposeRequest;
        saves.push(request.draftId!);
        const entry = letters.find((item) => item.summary.id === request.threadId)!;
        stored.set(request.draftId!, request);
        entry.messages.push(draftMessage(request, entry.messages[0]));
        refresh(entry);
        return request.draftId;
      }
      default: return null;
    }
  }, { shouldMockEvents: true });
  document.title = "WaftMail drafts and trash QA";
  const host = document.body.appendChild(document.createElement("div"));
  flushSync(() => createRoot(host).render(<App />));
}

export const open = (role: string, folderId: string | null = null) =>
  useWaftmailStore.getState().selectFolder(role, folderId);
export const select = (id: string) => useWaftmailStore.getState().selectThread(id);

export function click(name: string, scope = "body") {
  const button = [...document.querySelectorAll<HTMLElement>(`${scope} button`)]
    .find((item) => item.textContent?.trim() === name || item.getAttribute("aria-label") === name);
  if (!button) throw new Error(`no button named ${name}`);
  button.click();
}

export const clearToasts = () => toast.dismiss();

/** What is on screen: the listed conversations and the messages of the open one. */
export const state = () => ({
  mutations, discards, saves,
  listed: [...document.querySelectorAll<HTMLElement>("[data-tour=list] [data-thread-id]")].map((row) => row.dataset.threadId),
  open: [...document.querySelectorAll<HTMLElement>("[data-tour=reader] [data-message-id]")].map((block) => block.dataset.messageId),
  discardButtons: document.querySelectorAll("[data-tour=reader] [data-discard-draft]").length,
  toast: [...document.querySelectorAll("[data-sonner-toast] [data-title]")].map((item) => item.textContent),
});
