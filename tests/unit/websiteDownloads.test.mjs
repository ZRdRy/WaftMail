import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../../web/${path}`, import.meta.url), "utf8");

test("website installer links open the latest release until GitHub returns verified assets", () => {
  const html = read("index.html");
  const latestRelease = "https://github.com/peng2132/WaftMail/releases/latest";
  const downloadButtons = [...html.matchAll(/<a [^>]*data-asset="([^"]+)" href="([^"]+)"/g)];
  assert.deepEqual(downloadButtons.map(([, platform]) => platform), ["dmg", "dmg-intel", "exe", "deb", "appimage"]);
  for (const [, platform, url] of downloadButtons) assert.equal(url, latestRelease, platform);
  const primaryButtons = [...html.matchAll(/<a [^>]*href="([^"]+)" data-download>/g)];
  assert.deepEqual(primaryButtons.map(([, url]) => url), [latestRelease, latestRelease]);
  assert.match(html, /<b data-version[^>]*><\/b>/, "the displayed version must come from release metadata");
});

test("the website offers the Android package that was published last", () => {
  const { version, versionCode, file, size, sha256 } = JSON.parse(read("public/android/latest.json"));
  assert.equal(file, `Waft-${version}.apk`);
  assert.match(sha256, /^[0-9a-f]{64}$/);
  assert.ok(size > 1e6 && size < 25 * 1024 * 1024, "Cloudflare takes no larger file along with a website");
  const app = read("../mobile/android/app/build.gradle.kts");
  assert.ok(versionCode <= Number(app.match(/versionCode = (\d+)/)[1]), "the source is never behind what is out");

  const links = [...read("index.html").matchAll(/<a [^>]*data-app="android" href="([^"]+)"/g)].map(([, url]) => url);
  assert.deepEqual(links, ["/android/%VITE_ANDROID_FILE%", "/android/%VITE_ANDROID_FILE%"]);
  assert.match(read("app/index.html"), /href="\/android\/%VITE_ANDROID_FILE%"/);
});

test("the website speaks of a beta for as long as the iPhone app is on TestFlight", () => {
  const address = read("vite.config.ts").match(/const IPHONE_APP = "([^"]+)"/)[1];
  assert.match(address, /^https:\/\/(testflight\.apple\.com\/join\/\w+|apps\.apple\.com\/.+)$/);
  const links = [...read("index.html").matchAll(/<a [^>]*data-app="ios" href="([^"]+)"/g)].map(([, url]) => url);
  assert.deepEqual(links, ["%VITE_IPHONE_APP%", "%VITE_IPHONE_APP%"]);
  const beta = address.includes("testflight");
  for (const page of ["index.html", "src/i18n.ts", "privacy.html"]) assert.equal(/TestFlight|内测|\bbeta\b/i.test(read(page)), beta, page);
});

test("every text on the website has an English one", () => {
  const texts = read("src/i18n.ts");
  const english = texts.slice(texts.indexOf("const en:"), texts.indexOf("const zhExtra:"));
  const keys = ["index.html", "app/index.html", "try/index.html", "src/download.ts"].flatMap((path) =>
    [...read(path).matchAll(/data-i18n(-attr)?="([^"$]+)"/g)].flatMap(([, attr, value]) => (attr ? value.split(";").map((pair) => pair.split(":").at(-1)) : value)),
  );
  assert.ok(keys.length > 50);
  assert.deepEqual([...new Set(keys)].filter((key) => !english.includes(`\n  "${key}":`) && !english.includes(`\n  ${key}:`)), []);
});
