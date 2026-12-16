// Runs inside a real browser engine (tests/browser/engines.mjs). Prepares mails exactly like the
// current reader (sanitizer, dark-mode layers, SandboxedEmailFrame's srcDoc template) and returns
// the resulting frame documents, so the WebView baseline and the native renderer are given the
// same input. Nothing here changes application code; it only calls it.

import { sanitizeEmailHtml } from "@/lib/emailSanitizer";
import { applyDarkLuminanceInversion, transformHtmlForDarkMode } from "@/lib/darkFormatter";
import { buildCorpus } from "../../tests/browser/corpus";

type Theme = "light" | "dark" | "paper";

interface RawMail {
  name: string;
  html: string;
  text?: string;
  attachments?: unknown[];
}

const THEMES: Record<Theme, { colorScheme: string; bodyPadding: string; bodyBg: string; textColor: string; linkColor: string; selection: string }> = {
  light: { colorScheme: "light", bodyPadding: "2px 0", bodyBg: "transparent", textColor: "#18181c", linkColor: "#1d4ed8", selection: "rgba(59,130,246,0.25)" },
  dark: { colorScheme: "dark", bodyPadding: "2px 0", bodyBg: "transparent", textColor: "#eceef2", linkColor: "#7cb3ff", selection: "rgba(89,143,255,0.40)" },
  paper: { colorScheme: "light", bodyPadding: "18px 20px", bodyBg: "#ffffff", textColor: "#18181c", linkColor: "#1d4ed8", selection: "rgba(59,130,246,0.25)" },
};

/** SandboxedEmailFrame.tsx srcDoc, verbatim (docs/native-rewrite/04-mail-rendering-spec.md §5). */
function frameDocument(preparedHtml: string, theme: Theme, textZoom = 1, allowRemoteImages = false): string {
  const t = THEMES[theme];
  return `<!doctype html>
<html style="color-scheme: ${t.colorScheme} !important;">
<head>
<meta charset="utf-8">
<meta name="referrer" content="no-referrer">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data: blob: ${allowRemoteImages ? "https:" : ""}; font-src data:; media-src 'none'; frame-src 'none'; form-action 'none';">
<base target="_blank">
<style>
  html, body {
    margin: 0;
    padding: ${t.bodyPadding};
    height: auto !important;
    min-height: 0 !important;
    background: ${t.bodyBg};
    color: ${t.textColor};
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", sans-serif;
    font-size: ${Math.round(14.5 * textZoom * 10) / 10}px;
    line-height: 1.7;
    word-wrap: break-word;
    -webkit-font-smoothing: auto;
  }
  html { overflow-x: auto !important; overflow-y: hidden !important; }
  body { overflow: visible !important; }
  ::selection { background-color: ${t.selection}; }
  font.waftmail-tr { font: inherit; color: inherit; }
  table { max-width: 100%; }
  img { max-width: 100%; border-radius: 6px; }
  img:not([height]) { height: auto; }
  a { color: ${t.linkColor}; text-decoration: none; }
  [data-waftmail-link] { cursor: pointer; }
  a:hover { text-decoration: underline; }
  pre, code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }
  .waftmail-quote-block { display: none; }
  html.waftmail-quotes-open .waftmail-quote-block { display: block; margin-top: 12px; }
</style>
</head>
<body>${preparedHtml}</body>
</html>`;
}

/** Applies dark layer 2 the way the reader does (on the mounted frame) and serializes the result. */
function bakeDarkLayer2(srcDoc: string, declaresDarkScheme: boolean): string {
  const iframe = document.createElement("iframe");
  iframe.setAttribute("sandbox", "allow-same-origin");
  iframe.style.cssText = "display:block;width:716px;height:300px;border:0";
  document.body.appendChild(iframe);
  try {
    const doc = iframe.contentDocument!;
    doc.open();
    doc.write(srcDoc);
    doc.close();
    applyDarkLuminanceInversion(doc, declaresDarkScheme);
    return "<!doctype html>\n" + doc.documentElement.outerHTML;
  } finally {
    iframe.remove();
  }
}

export function corpus(): string {
  return JSON.stringify(buildCorpus().map((m) => ({ name: m.name, html: m.html, text: m.text, attachments: m.attachments })));
}

export function exportMail(json: string): string {
  const mail = JSON.parse(json) as RawMail;
  const sanitized = sanitizeEmailHtml(mail.html || mail.text || "", {
    allowRemoteImages: false,
    blockTrackers: true,
    attachments: (mail.attachments ?? []) as never,
  });
  const light = frameDocument(sanitized.html, "light");
  const paper = frameDocument(sanitized.html, "paper");
  const darkLayer1 = transformHtmlForDarkMode(sanitized.html, sanitized.declaresDarkScheme);
  const dark = bakeDarkLayer2(frameDocument(darkLayer1, "dark"), sanitized.declaresDarkScheme);
  return JSON.stringify({
    name: mail.name,
    light,
    dark,
    paper,
    blockedImageCount: sanitized.blockedImageCount,
    blockedTrackerCount: sanitized.blockedTrackerCount,
    hasQuotes: sanitized.hasQuotes,
    declaresDarkScheme: sanitized.declaresDarkScheme,
  });
}
