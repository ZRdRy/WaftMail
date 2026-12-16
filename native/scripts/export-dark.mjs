// Records what the application's dark-mode code (src/lib/darkFormatter.ts) does, in Playwright's
// WebKit, for the Rust port's equivalence test (native/crates/mail-html/tests/dark_equivalence.rs).
//
// Mails: the synthetic corpus (tests/browser/corpus.ts), native/fixtures/mail/*.html and the
// colour cases in native/fixtures/dark/colors.txt. Each mail is sanitized as the reader does
// (remote images and trackers blocked, the fixtures' cid: images given the same inline picture
// as scripts/export-frames.mjs), then:
//
// - layer 1 (`transformHtmlForDarkMode`) runs on the sanitized body with the mail's own
//   `declaresDarkScheme` and, when that is true, once more with false; the colour cases also
//   run unsanitized, straight into layer 1;
// - layer 2 runs on the dark reader document made from the layer-1 body, recording every
//   element's computed colours before and after `applyDarkLuminanceInversion`.
//
// Output: native/target/dark/cases.jsonl (one line per mail).
// Usage: node native/scripts/export-dark.mjs

import { mkdirSync, readFileSync, readdirSync, writeFileSync, existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { availableEngines, buildTestBundle } from "../../tests/browser/engines.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const nativeRoot = path.resolve(here, "..");
const outDir = path.join(nativeRoot, "target/dark");
const fixtureDir = path.join(nativeRoot, "fixtures/mail");
const colorCases = path.join(nativeRoot, "fixtures/dark/colors.txt");

// The inline picture export-frames.mjs gives every cid: of a fixture.
const INLINE_PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAYAAAAGCAYAAADgzO9IAAAAHElEQVR42mNk+M9Qz0AEYBxVSF+FjKMKBqVCAAOgDQkhFzWQAAAAAElFTkSuQmCC";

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

function cidAttachments(html, label) {
  const cids = [...new Set([...html.matchAll(/cid:([^"'\s)>]+)/gi)].map((m) => m[1]))];
  return cids.map((cid, i) => ({
    id: `inline-${i}`,
    messageId: label,
    filename: `inline-${i}.png`,
    mimeType: "image/png",
    size: 120,
    isInline: true,
    contentId: `<${cid}>`,
    previewDataUrl: INLINE_PNG,
  }));
}

function fixtureMails() {
  if (!existsSync(fixtureDir)) return [];
  return readdirSync(fixtureDir)
    .filter((f) => f.endsWith(".html"))
    .sort()
    .map((file) => {
      const html = readFileSync(path.join(fixtureDir, file), "utf8");
      return { source: "fixture", name: file.replace(/\.html$/, ""), html, attachments: cidAttachments(html, file) };
    });
}

const webkit = availableEngines().find((engine) => engine.name === "WebKit");
if (!webkit?.path) {
  console.error(webkit?.missing ?? "WebKit not available");
  process.exit(1);
}

const code = await buildTestBundle("../../native/scripts/dark-export-entry.ts", "__waftDark");
const browser = await webkit.launch();
mkdirSync(outDir, { recursive: true });
const lines = [];
const tally = { mails: 0, layer1: 0, layer1Threw: 0, layer2: 0 };
try {
  const page = await browser.openPage();
  await page.evaluate(code + "\n;void 0");
  const call = async (fn, arg) => JSON.parse(await page.evaluate(`__waftDark.${fn}(${JSON.stringify(JSON.stringify(arg))})`));
  const corpus = JSON.parse(await page.evaluate("__waftDark.corpus()")).map((m) => ({ source: "corpus", ...m }));
  const colours = existsSync(colorCases) ? readCases(colorCases).map((c) => ({ source: "colors", ...c, attachments: [] })) : [];
  for (const mail of [...corpus, ...fixtureMails(), ...colours]) {
    tally.mails++;
    const sanitized = await call("sanitize", { html: mail.html, attachments: mail.attachments });
    const layer1 = [];
    const inputs = [{ input: "sanitized", html: sanitized.html, declaresDarkScheme: sanitized.declaresDarkScheme }];
    if (sanitized.declaresDarkScheme) inputs.push({ input: "sanitized", html: sanitized.html, declaresDarkScheme: false });
    if (mail.source === "colors") inputs.push({ input: "raw", html: mail.html, declaresDarkScheme: false });
    for (const run of inputs) {
      const result = await call("layer1", run);
      tally.layer1++;
      if (!result.ok) tally.layer1Threw++;
      layer1.push({ ...run, expected: result });
    }
    // The reader's own path: layer 1 with the mail's flag, then layer 2 on its frame.
    const reader = layer1[0].expected;
    let layer2 = null;
    if (reader.ok) {
      layer2 = await call("layer2", { darkHtml: reader.html, declaresDarkScheme: sanitized.declaresDarkScheme });
      tally.layer2++;
    }
    lines.push(JSON.stringify({ source: mail.source, name: mail.name, raw: mail.html, attachments: mail.attachments, sanitized, layer1, layer2 }));
  }
} finally {
  await browser.close();
}
writeFileSync(path.join(outDir, "cases.jsonl"), lines.join("\n") + "\n");
writeFileSync(path.join(outDir, "engine.txt"), `WebKit ${webkit.path}\n`);
console.log(
  `WebKit: ${tally.mails} mails, ${tally.layer1} layer-1 runs (${tally.layer1Threw} threw), ${tally.layer2} layer-2 runs -> ${path.relative(process.cwd(), path.join(outDir, "cases.jsonl"))}`
);
