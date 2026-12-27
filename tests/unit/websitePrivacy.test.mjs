import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../../web/${path}`, import.meta.url), "utf8");

test("the privacy policy says the same things in both languages", () => {
  const html = read("privacy.html");
  const part = (lang) => html.slice(html.indexOf(`<article id="${lang}"`), html.indexOf("</article>", html.indexOf(`<article id="${lang}"`)));
  const zh = part("zh");
  const en = part("en");
  const sections = (text) => [...text.matchAll(/<section id="\w+-([\w-]+)"/g)].map(([, name]) => name);
  const contents = (text) => [...text.matchAll(/<a href="#\w+-([\w-]+)"/g)].map(([, name]) => name);
  assert.ok(sections(zh).length > 10);
  assert.deepEqual(sections(en), sections(zh));
  assert.deepEqual(contents(zh), sections(zh), "the contents list every section");
  assert.deepEqual(contents(en), sections(en), "the contents list every section");
  for (const tag of ["<tr", "<dt", "<li"]) assert.equal(en.split(tag).length, zh.split(tag).length, `as many ${tag}> in both`);
  assert.match(zh, /mailto:support@waftmail\.app/);
  assert.match(en, /mailto:support@waftmail\.app/);
});

test("the home page links to the privacy policy", () => {
  assert.match(read("index.html"), /<a href="\/privacy\.html"[^>]*data-i18n="foot\.privacy"/);
});
