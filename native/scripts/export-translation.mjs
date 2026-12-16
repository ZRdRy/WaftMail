// Records what the WebView reader's translation does with every exported reader frame
// (native/target/frames/*.light.html, from export-frames.mjs): the paragraphs it sends, the
// body's text once a stand-in translator's answers are in, and whether the original comes back.
// Written to native/target/translation-webkit/<slug>.json for scripts/compare-translation.sh.
//
// Usage: node native/scripts/export-translation.mjs [target-language]

import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { availableEngines, buildTestBundle } from "../../tests/browser/engines.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const nativeRoot = path.resolve(here, "..");
const framesDir = path.join(nativeRoot, "target/frames");
const outDir = path.join(nativeRoot, "target/translation-webkit");
const target = process.argv[2] ?? "zh-CN";

const webkit = availableEngines().find((engine) => engine.name === "WebKit");
if (!webkit?.path) {
  console.error(webkit?.missing ?? "WebKit not available");
  process.exit(1);
}

const code = await buildTestBundle("../../native/scripts/translate-export-entry.ts", "__waftTranslate");
const browser = await webkit.launch();
mkdirSync(outDir, { recursive: true });
let count = 0;
try {
  const page = await browser.openPage();
  await page.evaluate(code + "\n;void 0");
  for (const file of readdirSync(framesDir).filter((f) => f.endsWith(".light.html")).sort()) {
    const slug = file.replace(/\.light\.html$/, "");
    const html = readFileSync(path.join(framesDir, file), "utf8");
    await page.evaluate(`__waftTranslate.start(${JSON.stringify(html)}, ${JSON.stringify(target)})`);
    let result = null;
    for (let i = 0; i < 600 && result === null; i++) {
      result = await page.evaluate("__waftTranslate.poll()");
      if (result === null) await new Promise((resolve) => setTimeout(resolve, 20));
    }
    if (result === null) throw new Error(`${slug}: the frame never loaded`);
    writeFileSync(path.join(outDir, `${slug}.json`), JSON.stringify({ target, ...JSON.parse(result) }, null, 1));
    count += 1;
  }
} finally {
  await browser.close();
}
console.log(`recorded ${count} frames into ${target} in ${path.relative(process.cwd(), outDir)}`);
