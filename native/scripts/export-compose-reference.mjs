// Builds the React compose window with the synthetic fixture (ui-reference/compose-window.tsx)
// into one self-contained HTML page per scenario, theme and language, for
// scripts/ui-snapshot.swift to capture at the window's size (720×640).
// Usage: node native/scripts/export-compose-reference.mjs <out-dir>
// Writes compose-<scenario>-<theme>-<language>.html for the scenarios "new" (新邮件) and
// "reply" (回复 t03), "reply-quote" (the quoted original expanded) in light Chinese, and the
// states of compose/window/demo.rs (filled, attachments, suggest, invalid, from and the three
// checks before sending) in both themes and six languages.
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
// The states compose/window/demo.rs opens the native window in, in both themes and in all six
// languages (the copy check): recipients and attachments filled in, the suggestions, an
// incomplete address, the account picker, and the dialog of each check before sending.
for (const [name, options] of [
  ["filled", { scenario: "new", fill: "filled" }],
  ["attachments", { scenario: "new", fill: "attachments" }],
  ["suggest", { scenario: "new", demo: "suggest" }],
  ["invalid", { scenario: "new", demo: "invalid" }],
  ["from", { scenario: "new", demo: "from" }],
  ["check-subject", { scenario: "new", fill: "check-subject", demo: "send" }],
  ["check-attachment", { scenario: "new", fill: "check-attachment", demo: "send" }],
  ["check-reply", { scenario: "reply", thread: "t03", demo: "send" }],
  // The AI states (compose/window/ai.rs `run_ai_demo`).
  ["ai-setup", { scenario: "new", fill: "filled", ai: "setup" }],
  ["ai-drawer", { scenario: "new", fill: "filled", ai: "drawer" }],
  ["ai-preview", { scenario: "new", fill: "filled", ai: "preview" }],
  ["ai-bar", { scenario: "reply", thread: "t03", ai: "bar" }],
  ["ai-bar-versions", { scenario: "reply", thread: "t03", ai: "bar-versions" }],
]) {
  for (const theme of ["light", "dark"]) {
    for (const language of ["zh-CN", "zh-Hant", "en", "ja", "fr", "es"]) {
      writeFileSync(path.join(out, `compose-${name}-${theme}-${language}.html`), page(language, { theme, language, ...options }));
    }
  }
}
console.log(out);
