// Exports reader frame documents for the native/WebView comparison.
//
// Every mail of the synthetic test corpus (tests/browser/corpus.ts) and of
// native/fixtures/mail/*.html goes through the application's own sanitizer and dark-mode code in
// Playwright's WebKit, wrapped in SandboxedEmailFrame's srcDoc template. The results are written
// to native/target/frames/<slug>.<light|dark|paper>.html plus an index.json.
//
// Usage: node native/scripts/export-frames.mjs

import { mkdirSync, readFileSync, readdirSync, writeFileSync, existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { availableEngines, buildTestBundle } from "../../tests/browser/engines.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const nativeRoot = path.resolve(here, "..");
const outDir = path.join(nativeRoot, "target/frames");
const fixtureDir = path.join(nativeRoot, "fixtures/mail");

// A 6x6 opaque PNG used as the inline (cid:) part of fixture mails.
const INLINE_PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAYAAAAGCAYAAADgzO9IAAAAHElEQVR42mNk+M9Qz0AEYBxVSF+FjKMKBqVCAAOgDQkhFzWQAAAAAElFTkSuQmCC";

const slug = (name) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

function fixtureMails() {
  if (!existsSync(fixtureDir)) return [];
  return readdirSync(fixtureDir)
    .filter((f) => f.endsWith(".html"))
    .sort()
    .map((file) => {
      const html = readFileSync(path.join(fixtureDir, file), "utf8");
      const cids = [...new Set([...html.matchAll(/cid:([^"'\s)>]+)/gi)].map((m) => m[1]))];
      const attachments = cids.map((cid, i) => ({
        id: `inline-${i}`,
        messageId: file,
        filename: `inline-${i}.png`,
        mimeType: "image/png",
        size: 120,
        isInline: true,
        contentId: `<${cid}>`,
        previewDataUrl: INLINE_PNG,
      }));
      return { name: "fixture " + file.replace(/\.html$/, ""), html, attachments };
    });
}

const webkit = availableEngines().find((engine) => engine.name === "WebKit");
if (!webkit?.path) {
  console.error(webkit?.missing ?? "WebKit not available");
  process.exit(1);
}

const code = await buildTestBundle("../../native/scripts/frame-export-entry.ts", "__waftExport");
const browser = await webkit.launch();
mkdirSync(outDir, { recursive: true });
const index = [];
try {
  const page = await browser.openPage();
  await page.evaluate(code + "\n;void 0");
  const corpus = JSON.parse(await page.evaluate("__waftExport.corpus()"));
  const mails = [...corpus.map((m) => ({ ...m, name: "corpus " + m.name })), ...fixtureMails()];
  for (const mail of mails) {
    if (process.env.WAFT_EXPORT_ONLY && slug(mail.name) !== process.env.WAFT_EXPORT_ONLY) continue;
    const result = JSON.parse(await page.evaluate(`__waftExport.exportMail(${JSON.stringify(JSON.stringify(mail))})`));
    const base = slug(mail.name);
    for (const theme of ["light", "dark", "paper"]) {
      writeFileSync(path.join(outDir, `${base}.${theme}.html`), result[theme]);
    }
    index.push({
      slug: base,
      name: mail.name,
      blockedImageCount: result.blockedImageCount,
      blockedTrackerCount: result.blockedTrackerCount,
      hasQuotes: result.hasQuotes,
      declaresDarkScheme: result.declaresDarkScheme,
    });
  }
} finally {
  await browser.close();
}
if (process.env.WAFT_EXPORT_ONLY && index.length !== 1) throw new Error("Expected exactly one matching frame");
writeFileSync(path.join(outDir, "index.json"), JSON.stringify(index, null, 2));
console.log(`exported ${index.length} mails x 3 themes to ${path.relative(process.cwd(), outDir)}`);
