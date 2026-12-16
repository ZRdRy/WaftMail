// Records what the application's reply helpers (src/lib/reply.ts, replyQuote.ts,
// recipientAddresses.ts, sendChecks.ts) return for a fixed set of inputs, in Playwright's WebKit,
// for the Rust port's unit tests (native/apps/waftmail/src/compose/reply.rs and friends).
//
// Inputs: the snippets and messages in native/scripts/reply-export-entry.ts, the synthetic mail
// corpus (tests/browser/corpus.ts) and native/fixtures/mail/*.html. Writes one JSON array to
// native/fixtures/compose/reply-cases.json. Dates are recorded with the local time the engine
// gave them, so the expectations do not depend on the time zone the tests run in.
//
// Usage: node native/scripts/export-reply.mjs [--engine WebKit|Chromium]

import { mkdirSync, readFileSync, readdirSync, writeFileSync, existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { availableEngines, buildTestBundle } from "../../tests/browser/engines.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const nativeRoot = path.resolve(here, "..");
const outDir = path.join(nativeRoot, "fixtures/compose");
const fixtureDir = path.join(nativeRoot, "fixtures/mail");
const engineName = process.argv.includes("--engine") ? process.argv[process.argv.indexOf("--engine") + 1] : "WebKit";

const engine = availableEngines().find((candidate) => candidate.name === engineName);
if (!engine?.path) {
  console.error(engine?.missing ?? `${engineName} not available`);
  process.exit(1);
}

const fixtures = existsSync(fixtureDir)
  ? readdirSync(fixtureDir)
      .filter((f) => f.endsWith(".html"))
      .sort()
      .map((file) => ({ name: file.replace(/\.html$/, ""), html: readFileSync(path.join(fixtureDir, file), "utf8") }))
  : [];

const code = await buildTestBundle("../../native/scripts/reply-export-entry.ts", "__waftReply");
const browser = await engine.launch();
let json;
try {
  const page = await browser.openPage();
  await page.evaluate(code + "\n;void 0");
  json = await page.evaluate(`__waftReply.run(${JSON.stringify(fixtures)})`);
} finally {
  await browser.close();
}
const cases = JSON.parse(json);
mkdirSync(outDir, { recursive: true });
const suffix = engineName === "WebKit" ? "" : "." + engineName.toLowerCase();
writeFileSync(path.join(outDir, `reply-cases${suffix}.json`), JSON.stringify({ engine: engineName, timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone, cases }, null, 0) + "\n");
const counts = {};
for (const c of cases) counts[c.fn] = (counts[c.fn] ?? 0) + 1;
console.log(`${engineName}: ${cases.length} cases -> ${path.relative(process.cwd(), path.join(outDir, `reply-cases${suffix}.json`))}`);
console.log(counts);
