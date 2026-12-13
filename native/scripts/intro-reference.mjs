// Builds the WebKit reference page for the welcome scene (src/lib/launchIntro/scene.ts) and the
// list of frames to compare, for scripts/intro-webkit.swift (WebKit's canvas) and
// `cargo run -p waftmail-launch-intro --example frames` (the Rust port) to draw.
//
// Usage: node native/scripts/intro-reference.mjs [out-dir]   (default native/target/intro)
// Writes <out>/reference.html and <out>/frames.tsv: one frame per line,
//   name  width  height  dpr  time  exitAt|inf  drift  pointerX  pointerY  dark(0|1)  tagline
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { buildTestBundle } from "../../tests/browser/engines.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const out = path.resolve(process.argv[2] ?? path.join(here, "../target/intro"));
mkdirSync(out, { recursive: true });

const en = JSON.parse(readFileSync(path.join(here, "../../src/i18n/messages/en.json"), "utf8"));
const taglines = { zh: "让邮件轻一点", en: en["让邮件轻一点"] };

const frames = [];
for (const dark of [false, true]) {
  for (const [lang, tagline] of Object.entries(taglines)) {
    const theme = dark ? "dark" : "light";
    const add = (name, time, exitAt = Infinity, pointerX = 0, pointerY = 0) =>
      frames.push([`${theme}-${lang}-${name}`, 1280, 820, 2, time, exitAt, 0, pointerX, pointerY, dark ? 1 : 0, tagline]);
    for (const time of [0.3, 1.0, 1.6, 2.4, 3.4]) add(`t${time.toFixed(1)}`, time);
    add("exit0.2", 3.4 + 0.2, 3.4);
    add("exit0.5", 3.4 + 0.5, 3.4);
    add("pointer", 3.4, Infinity, 0.6, -0.4);
  }
}
writeFileSync(
  path.join(out, "frames.tsv"),
  frames.map((f) => f.map((v) => (v === Infinity ? "inf" : String(v))).join("\t")).join("\n") + "\n"
);

const bundle = await buildTestBundle("../../native/scripts/intro-reference-entry.ts", "introRef");
const html = `<!doctype html><html><head><meta charset="utf-8"><style>html,body{margin:0;background:transparent}</style></head><body>`
  + `<script>${bundle.replace(/<\/script/gi, "<\\/script")}</script></body></html>`;
writeFileSync(path.join(out, "reference.html"), html);
console.log(`${out} (${frames.length} frames)`);
