// Builds the React compose window with the synthetic fixture (ui-reference/compose-window.tsx)
// into one self-contained HTML page per scenario, theme and language, for
// scripts/ui-snapshot.swift to capture at the window's size (720×640).
// Usage: node native/scripts/export-compose-reference.mjs <out-dir>
// Writes compose-<scenario>-<theme>-<language>.html for the scenarios "new" (新邮件) and
// "reply" (回复 t03), and "reply-quote" (the quoted original expanded) in light Chinese.
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { buildTestBundle } from "../../tests/browser/engines.mjs";

const out = path.resolve(process.argv[2] ?? "native/target/compose-reference");
mkdirSync(out, { recursive: true });
const bundle = await buildTestBundle("../../native/ui-reference/compose-window.tsx", "fixture", { styles: true });
const page = (language, options) =>
  `<!doctype html><html lang="${language}"><head><meta charset="utf-8"></head><body>`
  + `<script>${bundle.replace(/<\/script/gi, "<\\/script")}\n;fixture.mount(${JSON.stringify(options)});</script></body></html>`;
for (const scenario of ["new", "reply"]) {
  for (const theme of ["light", "dark"]) {
    for (const language of ["zh-CN", "en"]) {
      const options = { theme, language, scenario, thread: "t03" };
      writeFileSync(path.join(out, `compose-${scenario}-${theme}-${language}.html`), page(language, options));
    }
  }
}
for (const [name, options] of [
  ["reply-quote", { scenario: "reply", thread: "t03", demo: "quote" }],
  ["new-cc", { scenario: "new", demo: "cc" }],
  ["forward", { scenario: "forward", thread: "t03" }],
]) {
  writeFileSync(path.join(out, `compose-${name}-light-zh-CN.html`), page("zh-CN", { theme: "light", language: "zh-CN", ...options }));
}
console.log(out);
