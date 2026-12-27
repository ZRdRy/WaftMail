#!/usr/bin/env node
/**
 * Puts the website on Cloudflare, together with the Android package it offers.
 *
 *   pnpm publish:site       the website as it is here; the package stays the one that is out
 *   pnpm publish:android    builds and signs the package first, then the same with the new one
 *
 * The package is too big for Git. public/android/latest.json says which one is out, and the pages take
 * its address and size from there. A computer without the file gets it from the website, so that no
 * deployment leaves it out.
 */
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as wait } from "node:timers/promises";

const WEB = resolve(import.meta.dirname, "..");
const APP = join(WEB, "../mobile/android");
const PACKAGES = join(WEB, "public/android");
const NOTE = join(PACKAGES, "latest.json");
const SITE = "https://waftmail.app";
const WRANGLER = "wrangler@4.162.0";
/** Cloudflare takes no larger file along with a website. */
const LIMIT = 25 * 1024 * 1024;
/** The key of every release (mobile/android/README.md). A phone takes no update that is signed with another. */
const CERTIFICATE = "879130bab120ece8ef3a00711f4fb7d98f6194449b66769db811c35f58fa0398";

const fail = (why) => {
  console.error(`\n${why}`);
  process.exit(1);
};
const run = (cwd, command, ...args) => execFileSync(command, args, { cwd, stdio: "inherit" });
const read = (command, ...args) => execFileSync(command, args, { encoding: "utf8" });
const noted = () => JSON.parse(readFileSync(NOTE, "utf8"));
const sha256 = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");
const list = (folder) => (existsSync(folder) ? readdirSync(folder).sort().reverse() : []);
/** With curl, which goes through the computer's proxy by itself. */
const load = (path, file) => read("curl", "-fsS", "--retry", "3", "-m", "600", "-o", file, SITE + path);

/** Which package the website offers now; nothing before the first one. */
function out() {
  const [status, ...text] = read("curl", "-sS", "--retry", "3", "-m", "60", "-w", "\n%{http_code}", `${SITE}/android/latest.json`)
    .split("\n")
    .reverse();
  if (status === "404") return null;
  if (status !== "200") fail(`${SITE} answered ${status}. Nothing was changed.`);
  return JSON.parse(text.reverse().join("\n"));
}

/** Gradle needs Java, which Android Studio brings along but does not tell anyone about. */
function findJava() {
  if (process.env.JAVA_HOME) return;
  const homes = [
    ...[join(homedir(), "Library/Java"), "/Library/Java/JavaVirtualMachines"].flatMap((folder) =>
      list(folder).map((name) => join(folder, name, "Contents/Home")),
    ),
    "/Applications/Android Studio.app/Contents/jbr/Contents/Home",
  ];
  const home = homes.find((folder) => existsSync(join(folder, "bin/java")));
  if (home) process.env.JAVA_HOME = home;
}

function signer(file) {
  const tools = join(process.env.ANDROID_HOME ?? join(homedir(), "Library/Android/sdk"), "build-tools");
  const tool = list(tools).map((version) => join(tools, version, "apksigner")).find(existsSync);
  if (!tool) fail(`There is no apksigner in ${tools}. Set ANDROID_HOME to the Android SDK.`);
  try {
    return read(tool, "verify", "--print-certs", file).match(/certificate SHA-256 digest: (\w+)/)?.[1];
  } catch {
    return undefined;
  }
}

function buildPackage(before) {
  findJava();
  run(APP, "./gradlew", ":app:assembleRelease");
  const folder = join(APP, "app/build/outputs/apk/release");
  const [built] = JSON.parse(readFileSync(join(folder, "output-metadata.json"), "utf8")).elements;
  const file = join(folder, built.outputFile);
  if (signer(file) !== CERTIFICATE) fail("The package is not signed with the key of the releases. See mobile/android/README.md.");

  const { size } = statSync(file);
  if (size > LIMIT) fail(`The package has ${(size / 1e6).toFixed(1)} MB. Cloudflare takes ${(LIMIT / 1e6).toFixed(1)} MB at most.`);
  const note = { version: built.versionName, versionCode: built.versionCode, file: `Waft-${built.versionName}.apk`, size, sha256: sha256(file) };
  if (before && note.sha256 !== before.sha256 && (note.versionCode <= before.versionCode || note.version === before.version)) {
    fail(`${before.version} (${before.versionCode}) is already out. Raise versionCode and versionName in mobile/android/app/build.gradle.kts.`);
  }

  for (const name of list(PACKAGES)) if (name.endsWith(".apk")) rmSync(join(PACKAGES, name));
  copyFileSync(file, join(PACKAGES, note.file));
  writeFileSync(NOTE, `${JSON.stringify(note, null, 2)}\n`);
}

/** The file of the package that is out, on this computer. */
function bringPackage() {
  const { file, sha256: wanted } = noted();
  const here = join(PACKAGES, file);
  if (existsSync(here) && sha256(here) === wanted) return;
  console.log(`Getting ${file} from the website`);
  load(`/android/${file}`, here);
  if (sha256(here) !== wanted) {
    rmSync(here);
    fail(`The ${file} on the website is not the one in public/android/latest.json. Pull the newest main first.`);
  }
}

/** Looks at the website as a visitor gets it, until the new one has reached them. */
async function check() {
  const { file, sha256: wanted, version } = noted();
  const page = readFileSync(join(WEB, "dist/index.html"), "utf8").match(/assets\/main-[\w-]+\.js/)[0];
  const folder = mkdtempSync(join(tmpdir(), "waft-site-"));
  const isOut = () => {
    try {
      load("/", join(folder, "index.html"));
      load(`/android/${file}`, join(folder, file));
      return readFileSync(join(folder, "index.html"), "utf8").includes(page) && sha256(join(folder, file)) === wanted;
    } catch {
      return false;
    }
  };
  let tries = 12;
  while (!isOut()) {
    if (--tries === 0) fail(`${SITE} does not show what was just deployed. Look at it before you try again.`);
    await wait(5_000);
  }
  rmSync(folder, { recursive: true });
  console.log(`\n${SITE} is up to date and offers Waft ${version} for Android.`);
}

const before = out();
if (process.argv.includes("--android")) buildPackage(before);
if (before && noted().versionCode < before.versionCode) fail(`The website already offers ${before.version}. Pull the newest main first.`);
bringPackage();
run(WEB, "pnpm", "build");
run(WEB, "pnpm", "dlx", WRANGLER, "deploy", "--config", "wrangler.jsonc");
await check();
if (read("git", "-C", WEB, "status", "--porcelain", "--", NOTE)) console.log("Commit web/public/android/latest.json, so that the next deployment knows this package.");
