import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../../web/${path}`, import.meta.url), "utf8");
const html = read("index.html");
const letter = html.slice(html.indexOf('<article class="letter"'), html.indexOf("</article>", html.indexOf('<article class="letter"')));

test("the letter says where to write back", () => {
  const [, href, text] = letter.match(/<p class="letter-from">[\s\S]*?<a href="([^"]+)"[^>]*>([\s\S]*?)<\/a>/) ?? [];
  assert.equal(href, "https://github.com/peng2132/WaftMail");
  assert.equal(text.replace(/<[^>]*>/g, "").trim(), "WaftMail", "the project by name, not its whole address");
});

test("every line of the letter has its English", () => {
  const english = read("src/i18n.ts").split("const zhExtra")[0];
  const keys = [...letter.matchAll(/data-i18n(?:="|-attr="[\w-]+:)([\w.]+)"/g)].map(([, key]) => key);
  assert.ok(keys.length > 8);
  for (const key of keys) assert.ok(english.includes(`"${key}":`), key);
});
