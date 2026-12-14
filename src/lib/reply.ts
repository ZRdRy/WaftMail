import { getUiLanguage, uiText } from "@/i18n";
import DOMPurify from "dompurify";
import type { ComposeDraft, MessageDetail, QuotedReply } from "@/types/mail";
import { formatQuotedSender, plainTextToQuoteHtml } from "./replyQuote";

export type ReplyMode = "reply" | "replyAll" | "forward";
export type ComposeAction = ReplyMode | "editAsNew";

const QUOTE_ALLOWED_TAGS = [
  "div", "span", "p", "br", "hr", "strong", "em", "u", "b", "i", "s", "del",
  "code", "pre", "blockquote", "ol", "ul", "li", "a", "table", "thead", "tbody",
  "tfoot", "tr", "td", "th", "h1", "h2", "h3", "h4", "h5", "h6",
];
const QUOTE_ALLOWED_ATTR = ["href", "colspan", "rowspan"];
const INLINE_QUOTE_ALLOWED_TAGS = [
  "p", "br", "strong", "em", "u", "b", "i", "s", "code", "pre", "blockquote",
  "ol", "ul", "li", "a", "h1", "h2", "h3", "h4",
];
const SAFE_HREF_PROTOCOLS = new Set(["http:", "https:", "mailto:"]);

function stripUnsafeLinks(root: ParentNode) {
  for (const anchor of Array.from(root.querySelectorAll("a[href]"))) {
    const rawHref = (anchor.getAttribute("href") ?? "").trim();
    try {
      const url = new URL(rawHref, "https://waftmail.invalid");
      if (!SAFE_HREF_PROTOCOLS.has(url.protocol)) {
        anchor.removeAttribute("href");
      }
    } catch {
      anchor.removeAttribute("href");
    }
  }
}

function fragmentToReadableText(root: ParentNode): string {
  const parts: string[] = [];
  const walk = (node: Node) => {
    if (node.nodeType === 3) {
      parts.push(node.textContent ?? "");
      return;
    }
    if (node.nodeType !== 1) return;
    const tag = (node as Element).tagName;
    if (tag === "BR") {
      parts.push("\n");
      return;
    }
    const isBlock = ["P", "DIV", "TR", "LI", "BLOCKQUOTE", "PRE", "HR", "H1", "H2", "H3", "H4", "H5", "H6"].includes(tag);
    if (isBlock && parts.length > 0 && !parts[parts.length - 1].endsWith("\n")) {
      parts.push("\n");
    }
    for (const child of Array.from(node.childNodes)) walk(child);
    if ((tag === "TD" || tag === "TH") && (node as Element).nextElementSibling) {
      parts.push(" ");
    } else if (isBlock && parts.length > 0 && !parts[parts.length - 1].endsWith("\n")) {
      parts.push("\n");
    }
  };
  for (const child of Array.from(root.childNodes)) walk(child);
  return parts.join("").replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
}

export function sanitizeQuoteHtml(
  rawHtml: string,
  fallbackText = ""
): { html: string; text: string } | null {
  const trimmedFallback = fallbackText.trim();
  if (!rawHtml.trim()) {
    return trimmedFallback
      ? { html: plainTextToQuoteHtml(trimmedFallback), text: trimmedFallback }
      : null;
  }

  const fragment = DOMPurify.sanitize(rawHtml, {
    RETURN_DOM_FRAGMENT: true,
    ALLOWED_TAGS: QUOTE_ALLOWED_TAGS,
    ALLOWED_ATTR: QUOTE_ALLOWED_ATTR,
  });
  stripUnsafeLinks(fragment);
  const extractedText = fragmentToReadableText(fragment);
  if (!extractedText) {
    return trimmedFallback
      ? { html: plainTextToQuoteHtml(trimmedFallback), text: trimmedFallback }
      : null;
  }

  const template = document.createElement("template");
  template.content.append(fragment);
  return {
    html: template.innerHTML,
    text: trimmedFallback || extractedText,
  };
}

export function buildQuotedReply(msg: MessageDetail): QuotedReply | null {
  const clean = sanitizeQuoteHtml(msg.htmlBody || "", msg.textBody || "");
  if (!clean) return null;
  const sender = formatQuotedSender(msg.from);
  const dateText = msg.date > 0
    ? new Intl.DateTimeFormat(getUiLanguage(), {
        year: "numeric",
        month: "short",
        day: "numeric",
        hour: "2-digit",
        minute: "2-digit",
      }).format(new Date(msg.date))
    : "";
  const attribution = dateText
    ? uiText("在 {0}，{1} 写道：", dateText, sender)
    : sender
      ? `${sender}:`
      : "";
  return {
    attribution,
    html: clean.html,
    text: clean.text,
  };
}

export function extractComposeQuotedReply(
  compose: Pick<ComposeDraft, "htmlBody" | "quotedReply">
): { editorHtml: string; quotedReply: QuotedReply | null } {
  if (compose.quotedReply) {
    return { editorHtml: compose.htmlBody, quotedReply: compose.quotedReply };
  }
  if (
    !compose.htmlBody ||
    !compose.htmlBody.includes('data-waftmail-reply-quote="1"') ||
    typeof document === "undefined"
  ) {
    return { editorHtml: compose.htmlBody, quotedReply: null };
  }

  const template = document.createElement("template");
  template.innerHTML = compose.htmlBody;
  const last = template.content.lastElementChild;
  if (last?.getAttribute("data-waftmail-reply-quote") === "1") {
    const attribution = (last.querySelector('[data-waftmail-quote-attr="1"]')?.textContent ?? "").trim();
    const rawInner = last.querySelector('blockquote[data-waftmail-quote-body="1"]')?.innerHTML ?? "";
    const clean = sanitizeQuoteHtml(rawInner);
    last.remove();
    if (clean) {
      return {
        editorHtml: template.innerHTML,
        quotedReply: { attribution, html: clean.html, text: clean.text },
      };
    }
  }
  return { editorHtml: compose.htmlBody, quotedReply: null };
}

export function quoteToInlineEditorHtml(quote: QuotedReply): string {
  const template = document.createElement("template");
  template.innerHTML = quote.html;
  for (const cell of Array.from(template.content.querySelectorAll("td, th"))) {
    if (cell.nextElementSibling?.matches("td, th")) {
      cell.append(document.createTextNode(" · "));
    }
  }
  for (const block of Array.from(template.content.querySelectorAll("tr, div"))) {
    const paragraph = document.createElement("p");
    while (block.firstChild) paragraph.append(block.firstChild);
    block.replaceWith(paragraph);
  }
  const cleanFragment = DOMPurify.sanitize(template.innerHTML, {
    RETURN_DOM_FRAGMENT: true,
    ALLOWED_TAGS: INLINE_QUOTE_ALLOWED_TAGS,
    ALLOWED_ATTR: ["href"],
  });
  stripUnsafeLinks(cleanFragment);
  const cleanTemplate = document.createElement("template");
  cleanTemplate.content.append(cleanFragment);
  const inner = cleanTemplate.innerHTML.trim() || plainTextToQuoteHtml(quote.text);
  const attrParagraph = quote.attribution ? `<p>${escapeText(quote.attribution)}</p>` : "";
  return `<p></p>${attrParagraph}<blockquote>${inner}</blockquote><p></p>`;
}

export function latestReplyMessage(messages: MessageDetail[]) {
  return [...messages].reverse().find((m) => !m.isDraft) ?? messages[messages.length - 1];
}

export function editAsNewFields(msg: MessageDetail) {
  return {
    mode: "new" as const,
    accountId: msg.accountId,
    to: msg.to.map((p) => p.email),
    cc: msg.cc.map((p) => p.email),
    bcc: msg.bcc.map((p) => p.email),
    subject: msg.subject,
    htmlBody: sanitizeQuoteHtml(msg.htmlBody, msg.textBody)?.html ?? "",
  };
}

export function replyFields(
  msg: MessageDetail,
  mode: ReplyMode,
  ownAddress = "",
  options?: { includeQuote?: boolean }
) {
  const seen = new Set([ownAddress.trim().toLowerCase()]);
  const distinct = (addresses: string[]) =>
    addresses
      .map((a) => a.trim())
      .filter((a) => {
        const key = a.toLowerCase();
        if (!key || seen.has(key)) return false;
        seen.add(key);
        return true;
      });
  const all = mode === "replyAll";
  const own = ownAddress.trim().toLowerCase();
  const fromSelf = !!own && msg.from.email.trim().toLowerCase() === own;
  const preferred = fromSelf ? msg.to : msg.replyTo?.length ? msg.replyTo : [msg.from];
  const to = mode === "forward" ? [] : distinct([
    ...preferred.map((p) => p.email),
    ...(all ? msg.to.map((p) => p.email) : []),
  ]);
  const redirected = !fromSelf && msg.replyTo?.some(
    (p) => p.email.trim().toLowerCase() !== msg.from.email.trim().toLowerCase()
  );
  let replyNotice = "";
  if (mode !== "forward" && redirected) {
    replyNotice = uiText("原发件人是 {0}。这封邮件指定回复到 {1}。", msg.from.email, msg.replyTo!.map((p) => p.email).join("、"));
  } else if (mode !== "forward" && msg.replyTo == null) {
    replyNotice = uiText("这封旧邮件的回复地址尚未同步，请核对实际收件人。");
  }
  const cc = all ? distinct(msg.cc.map((p) => p.email)) : [];
  const prefix = mode === "forward" ? "Fwd:" : "Re:";
  const subject = msg.subject.toLowerCase().startsWith(prefix.toLowerCase())
    ? msg.subject
    : prefix + " " + msg.subject;
  const htmlBody =
    mode === "forward"
      ? "<p><br></p><blockquote>" +
        DOMPurify.sanitize(msg.htmlBody || escapeText(msg.textBody), {
          ALLOWED_TAGS: [
            "p",
            "br",
            "strong",
            "em",
            "u",
            "blockquote",
            "b",
            "i",
            "ol",
            "ul",
            "li",
            "pre",
            "a",
            "table",
            "tr",
            "td",
            "th",
          ],
          ALLOWED_ATTR: ["href"],
        }) +
        "</blockquote>"
      : "";
  return {
    mode,
    replyNotice,
    accountId: msg.accountId,
    to,
    cc,
    subject,
    htmlBody,
    quotedReply: mode === "forward" || options?.includeQuote === false ? null : buildQuotedReply(msg),
    threadId: msg.threadId,
    inReplyTo: mode === "forward" ? null : msg.rfcMessageId,
    references: mode === "forward" ? null : msg.rfcMessageId,
  };
}

/** An account's signature as it is placed under a new message. */
export function signatureHtml(signature?: string | null): string {
  return signature
    ? `<br/><br/><div style="color:#6e6e73;font-size:13px;">${escapeText(signature).replace(/\n/g, "<br/>")}</div>`
    : "";
}

export function escapeText(value: string) {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}
