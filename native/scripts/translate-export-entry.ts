// Runs inside Playwright's WebKit (tests/browser/engines.mjs). Loads a reader frame document in
// an iframe 716 px wide, as SandboxedEmailFrame shows it, and runs the application's own
// translation code on it (src/lib/emailTranslator.ts): the paragraphs it would send, the body's
// text with every paragraph translated by a stand-in translator, and whether showing the
// original gives back the same body. Nothing here changes application code; it only calls it.

import { applyTranslatedRecord, collectAndWrapParagraphs, restoreDocumentTranslation } from "@/lib/emailTranslator";

// The stand-in translator of crates/mail-html (`pseudo_translate`): every ASCII letter outside
// tags and character references becomes a Chinese character.
const TABLE = "安北测大饿风高和见技看了满你哦片去人是天优为我西言字";

export function pseudoTranslate(html: string): string {
  let out = "";
  let inTag = false;
  let inReference = false;
  for (const c of html) {
    if (inTag) {
      inTag = c !== ">";
      out += c;
    } else if (c === "<") {
      inTag = true;
      out += c;
    } else if (inReference) {
      inReference = /^[A-Za-z0-9#]$/.test(c);
      out += c;
    } else if (c === "&") {
      inReference = true;
      out += c;
    } else if (/^[A-Za-z]$/.test(c)) {
      out += TABLE[c.toLowerCase().charCodeAt(0) - 97];
    } else {
      out += c;
    }
  }
  return out;
}

export async function run(frameHtml: string, target: string): Promise<string> {
  const iframe = document.createElement("iframe");
  iframe.style.cssText = "width:716px;height:200px;border:0;display:block";
  document.body.appendChild(iframe);
  await new Promise<void>((resolve) => {
    iframe.onload = () => resolve();
    iframe.srcdoc = frameHtml;
  });
  const doc = iframe.contentDocument!;
  const before = doc.body?.innerHTML ?? "";
  const originalText = doc.body?.textContent ?? "";
  const records = collectAndWrapParagraphs(doc, target);
  const segments = records.map((r) => r.html);
  for (const record of records) applyTranslatedRecord(doc, record, pseudoTranslate(record.html));
  const translatedText = doc.body?.textContent ?? "";
  restoreDocumentTranslation(doc);
  const after = doc.body?.innerHTML ?? "";
  iframe.remove();
  return JSON.stringify({ segments, originalText, translatedText, restoredSame: before === after });
}

let result: string | null = null;

/** Starts `run`; the page's evaluate does not wait for promises, so the driver polls `result`. */
export function start(frameHtml: string, target: string): void {
  result = null;
  run(frameHtml, target).then(
    (value) => (result = value),
    (error) => (result = JSON.stringify({ error: String(error) }))
  );
}

export function poll(): string | null {
  return result;
}
