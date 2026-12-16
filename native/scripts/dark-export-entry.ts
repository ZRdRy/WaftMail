// Runs inside a real browser engine (tests/browser/engines.mjs). Calls the application's own
// dark-mode code (src/lib/darkFormatter.ts) the way the reader does, for the Rust port's
// equivalence test (native/crates/mail-html/tests/dark_equivalence.rs):
//
// - `layer1`: `transformHtmlForDarkMode` on a body, its HTML or the error it throws;
// - `layer2`: the dark reader document (`SandboxedEmailFrame.tsx`'s srcDoc around the layer-1
//   body) loaded in a 716 px wide iframe, the computed colours of `<body>` and every element in
//   it before and after `applyDarkLuminanceInversion`.
//
// Nothing here changes application code; it only calls it.

import { applyDarkLuminanceInversion, transformHtmlForDarkMode } from "@/lib/darkFormatter";
import { sanitizeEmailHtml } from "@/lib/emailSanitizer";
import { buildCorpus } from "../../tests/browser/corpus";

/** SandboxedEmailFrame.tsx srcDoc for the dark ("dim mail") theme, verbatim (as in frame-export-entry.ts). */
function darkFrameDocument(preparedHtml: string, textZoom = 1, allowRemoteImages = false): string {
  return `<!doctype html>
<html style="color-scheme: dark !important;">
<head>
<meta charset="utf-8">
<meta name="referrer" content="no-referrer">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data: blob: ${allowRemoteImages ? "https:" : ""}; font-src data:; media-src 'none'; frame-src 'none'; form-action 'none';">
<base target="_blank">
<style>
  html, body {
    margin: 0;
    padding: 2px 0;
    height: auto !important;
    min-height: 0 !important;
    background: transparent;
    color: #eceef2;
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", sans-serif;
    font-size: ${Math.round(14.5 * textZoom * 10) / 10}px;
    line-height: 1.7;
    word-wrap: break-word;
    -webkit-font-smoothing: auto;
  }
  html { overflow-x: auto !important; overflow-y: hidden !important; }
  body { overflow: visible !important; }
  ::selection { background-color: rgba(89,143,255,0.40); }
  font.waftmail-tr { font: inherit; color: inherit; }
  table { max-width: 100%; }
  img { max-width: 100%; border-radius: 6px; }
  img:not([height]) { height: auto; }
  a { color: #7cb3ff; text-decoration: none; }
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

export function corpus(): string {
  return JSON.stringify(buildCorpus().map((m) => ({ name: m.name, html: m.html || m.text || "", attachments: m.attachments ?? [] })));
}

/** The reader's sanitizer call (remote images blocked, trackers blocked). */
export function sanitize(json: string): string {
  const { html, attachments } = JSON.parse(json) as { html: string; attachments: unknown[] };
  const result = sanitizeEmailHtml(html, { allowRemoteImages: false, blockTrackers: true, attachments: attachments as never });
  return JSON.stringify({ html: result.html, declaresDarkScheme: result.declaresDarkScheme });
}

export function layer1(json: string): string {
  const { html, declaresDarkScheme } = JSON.parse(json) as { html: string; declaresDarkScheme: boolean };
  try {
    return JSON.stringify({ ok: true, html: transformHtmlForDarkMode(html, declaresDarkScheme) });
  } catch (error) {
    return JSON.stringify({ ok: false, error: String(error) });
  }
}

const COLOR_PROPERTIES = [
  "color",
  "background-color",
  "border-top-color",
  "border-right-color",
  "border-bottom-color",
  "border-left-color",
] as const;

function colours(doc: Document): unknown[] {
  const win = doc.defaultView!;
  const elements = [doc.body, ...Array.from(doc.body.querySelectorAll("*"))];
  return elements.map((el) => {
    const style = win.getComputedStyle(el);
    return [el.localName, ...COLOR_PROPERTIES.map((p) => style.getPropertyValue(p))];
  });
}

/**
 * `darkHtml` (the layer-1 body) in the dark reader document, loaded like the reader loads it,
 * then layer 2 as `attachDocument` runs it (only when the body has child nodes).
 */
export function layer2(json: string): string {
  const { darkHtml, declaresDarkScheme } = JSON.parse(json) as { darkHtml: string; declaresDarkScheme: boolean };
  const frame = darkFrameDocument(darkHtml);
  const iframe = document.createElement("iframe");
  iframe.setAttribute("sandbox", "allow-same-origin");
  iframe.style.cssText = "display:block;width:716px;height:300px;border:0";
  document.body.appendChild(iframe);
  try {
    const doc = iframe.contentDocument!;
    doc.open();
    doc.write(frame);
    doc.close();
    const before = colours(doc);
    let ran = false;
    let error: string | null = null;
    if (doc.body && doc.body.childNodes.length) {
      try {
        applyDarkLuminanceInversion(doc, declaresDarkScheme);
        ran = true;
      } catch (e) {
        error = String(e);
      }
    }
    const after = colours(doc);
    return JSON.stringify({ frame, ran, error, before, after });
  } finally {
    iframe.remove();
  }
}
