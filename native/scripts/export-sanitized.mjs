// Records what the application's mail sanitizer (src/lib/emailSanitizer.ts, DOMPurify 3) makes
// of a set of synthetic mails, in Playwright's WebKit, for the Rust port's equivalence test
// (native/crates/mail-html/tests/sanitize_equivalence.rs).
//
// Inputs: the synthetic corpus (tests/browser/corpus.ts), native/fixtures/mail/*.html, the
// hostile inputs in native/fixtures/sanitize/adversarial.txt and the image styles in
// native/fixtures/sanitize/img-styles.txt. Every mail runs with allowRemoteImages × blockTrackers
// on and off, with and without attachments for its cid: images. Each run's input, options and
// the sanitizer's result (HTML, a dump of the sanitized DOM, counts and flags) is one line of
// native/target/sanitize/cases.jsonl. The DOM-clobbering names DOMPurify reads from the engine
// go to native/target/sanitize/clobber-names.json.
//
// Usage: node native/scripts/export-sanitized.mjs [--engine WebKit|Chromium]

import { mkdirSync, readFileSync, readdirSync, writeFileSync, existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { availableEngines, buildTestBundle } from "../../tests/browser/engines.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const nativeRoot = path.resolve(here, "..");
const outDir = path.join(nativeRoot, "target/sanitize");
const fixtureDir = path.join(nativeRoot, "fixtures/mail");
const sanitizeFixtures = path.join(nativeRoot, "fixtures/sanitize");
const engineName = process.argv.includes("--engine") ? process.argv[process.argv.indexOf("--engine") + 1] : "WebKit";

// A 6x6 opaque PNG; each attachment gets its own copy (a different `name` parameter), so a cid:
// image mapped to the wrong attachment shows up as a difference.
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAYAAAAGCAYAAADgzO9IAAAAHElEQVR42mNk+M9Qz0AEYBxVSF+FjKMKBqVCAAOgDQkhFzWQAAAAAElFTkSuQmCC";
const preview = (i) => `data:image/png;name=inline-${i};base64,${PNG}`;

/** `=== name` lines separate the cases of a text file; the newline before a separator is not part of the case. */
function readCases(file) {
  const text = readFileSync(file, "utf8");
  const cases = [];
  let current = null;
  for (const line of text.split("\n")) {
    if (line.startsWith("=== ")) {
      if (current) cases.push(current);
      current = { name: line.slice(4).trim(), lines: [] };
    } else if (current) {
      current.lines.push(line);
    }
  }
  if (current) cases.push(current);
  return cases.map((c) => ({ name: c.name, html: c.lines.join("\n").replace(/\n$/, "") }));
}

/** Attachments for the cid: references of a mail, with the Content-ID written in the ways mail clients do. */
function cidAttachments(html, label) {
  const cids = [...new Set([...html.matchAll(/cid:([^"'\s)>]+)/gi)].map((m) => m[1]))];
  const attachments = cids.map((cid, i) => ({
    id: `inline-${i}`,
    messageId: label,
    filename: `inline-${i}.png`,
    mimeType: "image/png",
    size: 120,
    isInline: true,
    contentId: [`<${cid}>`, ` <${cid.toUpperCase()}> `, cid][i % 3],
    previewDataUrl: preview(i),
  }));
  if (attachments.length) {
    // Parts the sanitizer must skip: no preview, no Content-ID, an empty one.
    attachments.push({ id: "np", messageId: label, filename: "np.png", mimeType: "image/png", size: 1, isInline: true, contentId: `<${cids[0]}>`, previewDataUrl: null });
    attachments.push({ id: "nc", messageId: label, filename: "nc.png", mimeType: "image/png", size: 1, isInline: true, contentId: null, previewDataUrl: preview(99) });
    attachments.push({ id: "ec", messageId: label, filename: "ec.png", mimeType: "image/png", size: 1, isInline: true, contentId: "<>", previewDataUrl: preview(98) });
  }
  return attachments;
}

function fixtureMails() {
  if (!existsSync(fixtureDir)) return [];
  return readdirSync(fixtureDir)
    .filter((f) => f.endsWith(".html"))
    .sort()
    .map((file) => ({ source: "fixture", name: file.replace(/\.html$/, ""), html: readFileSync(path.join(fixtureDir, file), "utf8") }));
}

function adversarialMails() {
  const file = path.join(sanitizeFixtures, "adversarial.txt");
  return existsSync(file) ? readCases(file).map((c) => ({ source: "adversarial", ...c })) : [];
}

function styleMails() {
  const file = path.join(sanitizeFixtures, "img-styles.txt");
  if (!existsSync(file)) return [];
  return readFileSync(file, "utf8")
    .split("\n")
    .filter((line) => line.trim() && !line.startsWith("#"))
    .map((style, i) => ({
      source: "style",
      name: `img style ${i + 1}`,
      // One blocked picture (restyled), one small icon (left alone) and a quoted variant.
      html: `<p><img src="https://img.example.test/s/${i}.png" width="300" style="${style.replace(/"/g, "&quot;")}"> <img src="https://img.example.test/i/${i}.png" width="20" style='${style.replace(/'/g, "&#39;")}'></p>`,
    }));
}

const engine = availableEngines().find((candidate) => candidate.name === engineName);
if (!engine?.path) {
  console.error(engine?.missing ?? `${engineName} not available`);
  process.exit(1);
}

const code = await buildTestBundle("../../native/scripts/sanitize-export-entry.ts", "__waftSanitize");
const browser = await engine.launch();
mkdirSync(outDir, { recursive: true });
const lines = [];
const tally = { runs: 0, errors: 0, mails: 0 };
try {
  const page = await browser.openPage();
  await page.evaluate(code + "\n;void 0");
  const corpus = JSON.parse(await page.evaluate("__waftSanitize.corpus()")).map((m) => ({
    source: "corpus",
    name: m.name,
    html: m.html || m.text || "",
    attachments: m.attachments,
  }));
  const mails = [...corpus, ...fixtureMails(), ...adversarialMails(), ...styleMails()];
  for (const mail of mails) {
    tally.mails++;
    const withAttachments = mail.attachments ?? cidAttachments(mail.html, mail.name);
    for (const attachments of [withAttachments, []]) {
      for (const allowRemoteImages of [false, true]) {
        for (const blockTrackers of [true, false]) {
          const input = { html: mail.html, allowRemoteImages, blockTrackers, attachments };
          const result = JSON.parse(await page.evaluate(`__waftSanitize.run(${JSON.stringify(JSON.stringify(input))})`));
          tally.runs++;
          if (!result.ok) tally.errors++;
          lines.push(JSON.stringify({
            source: mail.source,
            name: mail.name,
            withAttachments: attachments.length > 0,
            ...input,
            expected: result,
          }));
        }
      }
    }
  }
  writeFileSync(path.join(outDir, "clobber-names.json"), await page.evaluate("__waftSanitize.clobberNames()"));
} finally {
  await browser.close();
}
const suffix = engineName === "WebKit" ? "" : "." + engineName.toLowerCase();
writeFileSync(path.join(outDir, `cases${suffix}.jsonl`), lines.join("\n") + "\n");
writeFileSync(path.join(outDir, `engine${suffix}.txt`), `${engineName} ${engine.path}\n`);
console.log(
  `${engineName}: ${tally.mails} mails, ${tally.runs} runs (${tally.errors} threw) -> ${path.relative(process.cwd(), path.join(outDir, `cases${suffix}.jsonl`))}`
);
