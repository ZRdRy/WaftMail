// TipTap reference fixtures for the native rich-text editor (waftmail-rich-text).
//
// Runs the compose window's real editor configuration (TipTap 3.35.1, the extensions and
// options of src/components/ComposeWindow.tsx) in a real browser engine and records what it
// does with the inputs in this folder:
//
//   import_corpus.json      HTML given to the editor as content    -> getHTML(), getText(), getJSON()
//   quote_corpus.json       reply quotes run through quoteToInlineEditorHtml (src/lib/reply.ts),
//                           alone and after a typed paragraph       -> same, appended to the import cases
//   editing_scenarios.json  a document with a selection, then key presses, typing, pastes,
//                           toolbar commands, copies                -> final document with the selection
//
// Output: import_expected.<engine>.json and editing_expected.<engine>.json next to this file.
// WebKit (the engine of the app on macOS and Linux) is the reference; Chromium runs too when
// it is installed. Engines are found as in tests/browser/engines.mjs (Playwright's builds, or
// WAFT_TEST_WEBKIT / WAFT_TEST_CHROMIUM).
//
// Usage, from the repository root (needs `pnpm install`):
//   node native/crates/rich-text/tests/tiptap/run.mjs [--engine webkit|chromium|all]

import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { findChromium, findWebKit, launchChromium, launchWebKit } from "../../../../../tests/browser/engines.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "../../../../..");
const GLOBAL = "__tiptapHarness";

async function bundle() {
  const { build } = await import("vite");
  const result = await build({
    configFile: false,
    root: repoRoot,
    logLevel: "silent",
    resolve: { alias: { "@": path.join(repoRoot, "src") } },
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      write: false,
      minify: false,
      target: "es2022",
      lib: { entry: path.join(here, "entry.ts"), formats: ["iife"], name: GLOBAL },
    },
  });
  const outputs = (Array.isArray(result) ? result : [result]).flatMap((item) => item.output);
  const chunk = outputs.find((item) => item.type === "chunk");
  if (!chunk) throw new Error("the harness bundle is empty");
  return chunk.code;
}

const readJson = (name) => JSON.parse(readFileSync(path.join(here, name), "utf8"));
const writeJson = (name, value) => writeFileSync(path.join(here, name), JSON.stringify(value, null, 2) + "\n");

async function runEngine(label, launch, code) {
  const browser = await launch();
  try {
    const page = await browser.openPage();
    await page.evaluate(code + "\n;void 0");
    const call = async (fn, arg) => {
      const raw = await page.evaluate(`${GLOBAL}.${fn}(${JSON.stringify(JSON.stringify(arg))})`);
      if (typeof raw !== "string") throw new Error(`${fn} returned ${typeof raw}`);
      return JSON.parse(raw);
    };
    const corpus = readJson("import_corpus.json");
    const quotes = readJson("quote_corpus.json");
    const scenarios = readJson("editing_scenarios.json");

    const imported = await call("runImport", corpus);
    const quoted = await call("runQuotes", quotes);
    const importOut = {
      engine: imported.environment.userAgent,
      platform: imported.environment.platform,
      tiptap: "3.35.1",
      schema: imported.schema,
      cases: [...imported.cases, ...quoted],
    };
    writeJson(`import_expected.${label}.json`, importOut);

    const edited = await call("runScenarios", scenarios);
    writeJson(`editing_expected.${label}.json`, {
      engine: edited.environment.userAgent,
      platform: edited.environment.platform,
      tiptap: "3.35.1",
      cases: edited.cases,
    });

    const importErrors = importOut.cases.filter((c) => c.error);
    const editErrors = edited.cases.filter((c) => c.error);
    console.log(`${label}: ${importOut.engine}`);
    console.log(`  import cases: ${importOut.cases.length} (${importErrors.length} errors)`);
    console.log(`  editing scenarios: ${edited.cases.length} (${editErrors.length} errors)`);
    for (const c of [...importErrors, ...editErrors]) console.log(`  ERROR ${c.name}: ${c.error.split("\n")[0]}`);
    return { importOut, edited };
  } finally {
    await browser.close();
  }
}

const engineArg = (() => {
  const i = process.argv.indexOf("--engine");
  return i >= 0 ? process.argv[i + 1] : "all";
})();

const code = await bundle();
const engines = [
  { label: "webkit", path: findWebKit(), launch: (p) => launchWebKit(p) },
  { label: "chromium", path: findChromium(), launch: (p) => launchChromium(p) },
].filter((e) => engineArg === "all" || engineArg === e.label);

let ran = 0;
for (const engine of engines) {
  if (!engine.path) {
    console.log(`${engine.label}: not installed, skipped`);
    continue;
  }
  await runEngine(engine.label, () => engine.launch(engine.path), code);
  ran++;
}
if (!ran) {
  console.error("no browser engine found");
  process.exit(1);
}
