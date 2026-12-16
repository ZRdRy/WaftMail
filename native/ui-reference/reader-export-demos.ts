// The reader's 更多 menu export actions and its attachment sheets (`reader-export-…`), reached
// as a person reaches them: the open message gets what fixtures/ui/reader-export.json adds (a
// List-Unsubscribe header, a picture and a program attached), the menu or a card is clicked,
// and the app's commands are answered here. The native client draws the same states from the
// same values (apps/waftmail/src/app/reader/export_demo.rs). Nothing here talks to a mail
// server or the network.
//
// - `reader-export-menu`: 更多操作 opened, down to 下载邮件正文 (.eml) (打开退订页面 is last);
// - `reader-export-source`: 查看导出正文 chosen (the modal with the export);
// - `reader-export-preview`: the picture's card clicked (the image preview);
// - `reader-export-risk`: the program's card clicked ("用系统应用打开附件？").
import { uiText } from "@/i18n";
import type { MessageDetail, Participant, ThreadDetail } from "@/types/mail";
import fixture from "../fixtures/ui/reader-export.json";

export function isExportDemo(demo: string) {
  return demo.startsWith("reader-export");
}

/** The open conversation's newest message with the fixture's header and attachments. */
export function exportDetail(demo: string, detail: ThreadDetail): ThreadDetail {
  if (!isExportDemo(demo)) return detail;
  const last = detail.messages.length - 1;
  const messages = detail.messages.map((m, i): MessageDetail => (i < last ? m : {
    ...m,
    listUnsubscribe: fixture.listUnsubscribe,
    attachments: fixture.attachments.map((f, n) => ({
      id: `${m.id}:att:${n}`, messageId: m.id, filename: f.filename, mimeType: f.mimeType, size: f.size,
      isInline: false, contentId: null, localPath: null, previewDataUrl: f.photo ? fixture.photo : null,
    })),
  }));
  return { ...detail, messages };
}

// ---- `build_rfc822_eml` (src-tauri/src/commands.rs), for `get_message_raw_source` ----------

const sanitizeHeader = (raw: string) => raw.replace(/[\r\n]/g, " ").trim();

function person(p: Participant) {
  const email = sanitizeHeader(p.email);
  const name = sanitizeHeader(p.name);
  if (!name) return email;
  if (!email) return name;
  return `"${name.replace(/"/g, '\\"')}" <${email}>`;
}

/** chrono's `to_rfc2822()` in UTC: the day without a leading zero, `+0000`. */
function rfc2822(ms: number) {
  const d = new Date(ms);
  const two = (n: number) => String(n).padStart(2, "0");
  const day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][d.getUTCDay()];
  const month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][d.getUTCMonth()];
  return `${day}, ${d.getUTCDate()} ${month} ${String(d.getUTCFullYear()).padStart(4, "0")} `
    + `${two(d.getUTCHours())}:${two(d.getUTCMinutes())}:${two(d.getUTCSeconds())} +0000`;
}

function eml(msg: MessageDetail) {
  const msgId = msg.rfcMessageId.trim() ? sanitizeHeader(msg.rfcMessageId) : `<${msg.id}@waftmail.local>`;
  const headers = [`From: ${person(msg.from)}`];
  if (msg.replyTo && msg.replyTo.length) headers.push(`Reply-To: ${msg.replyTo.map(person).join(", ")}`);
  if (msg.to.length) headers.push(`To: ${msg.to.map(person).join(", ")}`);
  if (msg.cc.length) headers.push(`Cc: ${msg.cc.map(person).join(", ")}`);
  headers.push(`Subject: ${sanitizeHeader(msg.subject)}`);
  headers.push(`Date: ${rfc2822(msg.date)}`);
  headers.push(`Message-ID: ${msgId}`);
  if (msg.listUnsubscribe && msg.listUnsubscribe.trim()) headers.push(`List-Unsubscribe: ${sanitizeHeader(msg.listUnsubscribe)}`);
  headers.push("MIME-Version: 1.0");
  const hasText = msg.textBody.trim() !== "";
  const hasHtml = msg.htmlBody.trim() !== "";
  if (hasText && hasHtml) {
    const boundary = `----=_WaftmailPart_${msg.id.replace(/-/g, "")}`;
    headers.push(`Content-Type: multipart/alternative; boundary="${boundary}"`);
    return `${headers.join("\r\n")}\r\n\r\n--${boundary}\r\nContent-Type: text/plain; charset="UTF-8"\r\nContent-Transfer-Encoding: 8bit\r\n\r\n${msg.textBody}`
      + `\r\n\r\n--${boundary}\r\nContent-Type: text/html; charset="UTF-8"\r\nContent-Transfer-Encoding: 8bit\r\n\r\n${msg.htmlBody}\r\n\r\n--${boundary}--\r\n`;
  }
  const [type, body] = hasHtml ? ["text/html", msg.htmlBody] : ["text/plain", msg.textBody];
  headers.push(`Content-Type: ${type}; charset="UTF-8"`);
  headers.push("Content-Transfer-Encoding: 8bit");
  return `${headers.join("\r\n")}\r\n\r\n${body}\r\n`;
}

/**
 * The app's commands for these demos: the export of the open message, and `open_attachment`'s
 * risk reason for the program (the desktop's words for an .exe). `undefined` for the others.
 */
export function exportAnswer(demo: string, command: string, args: Record<string, unknown>, detail: (threadId: string) => ThreadDetail | null): unknown {
  if (!isExportDemo(demo)) return undefined;
  const message = (id: string) => {
    const found = detail(id.replace(/-m\d+$/, ""));
    return found ? exportDetail(demo, found).messages.find((m) => m.id === id) ?? null : null;
  };
  switch (command) {
    case "get_message_raw_source": {
      const msg = message(String(args.messageId ?? ""));
      if (!msg) throw "未找到该邮件记录";
      return eml(msg);
    }
    case "open_attachment": {
      const id = String(args.attachmentId ?? "");
      const at = id.lastIndexOf(":att:");
      const file = at < 0 ? undefined : fixture.attachments[Number(id.slice(at + 5))];
      return !args.confirmed && file && !file.photo ? fixture.risk : null;
    }
    default: return undefined;
  }
}

const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

function key(target: EventTarget, name: string) {
  target.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true }));
}

/** 更多操作 clicked (Radix opens on pointerdown); its items. */
async function openMenu() {
  const trigger = document.querySelector<HTMLElement>(`button[aria-label="${uiText("更多操作")}"]`)
    ?? document.querySelector<HTMLElement>('button[aria-label="更多操作"]');
  trigger?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true, button: 0, pointerType: "mouse" }));
  await pause(300);
  const content = document.querySelector<HTMLElement>("[role=menu]");
  return { content, items: Array.from(content?.querySelectorAll<HTMLElement>("[role=menuitem]") ?? []) };
}

export async function openExportDemo(demo: string) {
  switch (demo) {
    case "reader-export-menu": {
      // ArrowDown to 下载邮件正文 (.eml), as `reader-menu` highlights its first item.
      const { content, items } = await openMenu();
      if (!content) return;
      const target = items.findIndex((el) => el.textContent?.includes(uiText("下载邮件正文 (.eml)")));
      for (let i = 0; i <= target; i++) {
        key(document.activeElement ?? content, "ArrowDown");
        await pause(30);
      }
      await pause(500);
      return;
    }
    case "reader-export-source": {
      const { items } = await openMenu();
      items.find((el) => el.textContent?.includes(uiText("查看导出正文")))?.click();
      await pause(800);
      return;
    }
    case "reader-export-preview":
    case "reader-export-risk": {
      const file = fixture.attachments.find((f) => f.photo === (demo === "reader-export-preview"));
      document.querySelector<HTMLElement>(`[title="${file?.filename}"]`)?.closest("button")?.click();
      await pause(800);
      return;
    }
  }
}
