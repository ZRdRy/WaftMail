// Builds the React main window with the synthetic fixture (ui-reference/main-window.tsx) into
// one self-contained HTML page per theme/language, for scripts/ui-snapshot.swift to capture.
// Usage: node native/scripts/export-ui-reference.mjs <out-dir> [select-thread-id] [demo...]
// Each demo ("menu", "snooze", "spam", …) also writes demo-<demo>-<theme>-<language>.html, with
// that menu or dialog open (the native client's `--demo`).
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { buildTestBundle } from "../../tests/browser/engines.mjs";

const out = path.resolve(process.argv[2] ?? "native/target/ui-reference");
const select = process.argv[3] ?? "t01";
const demos = process.argv.slice(4);
mkdirSync(out, { recursive: true });
// WAFT_REFERENCE_ENTRY picks another page of ui-reference/ with the same `mount` (startup.tsx:
// the app's startup screens, from src/main.tsx).
const entry = process.env.WAFT_REFERENCE_ENTRY ?? "main-window.tsx";
const bundle = await buildTestBundle(`../../native/ui-reference/${entry}`, "fixture", { styles: true });
for (const theme of ["light", "dark"]) {
  for (const language of ["zh-CN", "en"]) {
    const options = JSON.stringify({ theme, language, select });
    const html = `<!doctype html><html lang="${language}"><head><meta charset="utf-8"></head><body>`
      + `<script>window.__waftOptions = ${options};</script>`
      + `<script>${bundle.replace(/<\/script/gi, "<\\/script")}\n;fixture.mount(${options});</script></body></html>`;
    writeFileSync(path.join(out, `main-${theme}-${language}.html`), html);
  }
}
// Each demo in light and dark, Chinese and English (demo-<demo>-<theme>-<language>.html).
// WAFT_REFERENCE_LANGS=zh-CN,en,ja,… writes the demos in more languages (the options are also
// on `window.__waftOptions` before the bundle runs, for pages that read them as it loads).
const demoLanguages = (process.env.WAFT_REFERENCE_LANGS ?? "zh-CN,en").split(",");
for (const demo of demos) {
  for (const theme of ["light", "dark"]) {
    for (const language of demoLanguages) {
      const options = JSON.stringify({ theme, language, select, demo });
      const html = `<!doctype html><html lang="${language}"><head><meta charset="utf-8"></head><body>`
        + `<script>window.__waftOptions = ${options};</script>`
        + `<script>${bundle.replace(/<\/script/gi, "<\\/script")}\n;fixture.mount(${options});</script></body></html>`;
      writeFileSync(path.join(out, `demo-${demo}-${theme}-${language}.html`), html);
    }
  }
}
console.log(out);
