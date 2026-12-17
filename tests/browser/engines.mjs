// Drives a real browser engine for the equivalence tests, without a browser-automation
// dependency: Chromium over the DevTools protocol (a WebSocket), and the WebKit build that
// Playwright ships over its inspector pipe. Both only ever load a blank page and evaluate
// the test bundle in it; nothing is fetched from the network.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, "../..");
const START_TIMEOUT_MS = 30_000;

function playwrightCacheDirs() {
  const home = os.homedir();
  return [
    process.env.PLAYWRIGHT_BROWSERS_PATH,
    path.join(home, "Library/Caches/ms-playwright"),
    path.join(home, ".cache/ms-playwright"),
    process.env.LOCALAPPDATA && path.join(process.env.LOCALAPPDATA, "ms-playwright"),
  ].filter((dir) => dir && existsSync(dir));
}

/** Newest first: `chromium_headless_shell-1234` before `chromium_headless_shell-1208`. */
function cachedBuilds(prefix) {
  const found = [];
  for (const dir of playwrightCacheDirs()) {
    for (const name of readdirSync(dir)) {
      const match = name.match(/^(.+)-(\d+)$/);
      if (match && match[1] === prefix) found.push({ dir: path.join(dir, name), build: Number(match[2]) });
    }
  }
  return found.sort((a, b) => b.build - a.build).map((entry) => entry.dir);
}

function firstExisting(candidates) {
  return candidates.find((candidate) => candidate && existsSync(candidate)) ?? null;
}

export function findChromium() {
  if (process.env.WAFT_TEST_CHROMIUM) return process.env.WAFT_TEST_CHROMIUM;
  const shells = cachedBuilds("chromium_headless_shell").flatMap((dir) =>
    readdirSync(dir)
      .filter((name) => name.startsWith("chrome-headless-shell") || name.startsWith("chrome-linux"))
      .flatMap((name) => [
        path.join(dir, name, "chrome-headless-shell"),
        path.join(dir, name, "headless_shell"),
        path.join(dir, name, "chrome-headless-shell.exe"),
      ])
  );
  return firstExisting([
    ...shells,
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    process.env.PROGRAMFILES && path.join(process.env.PROGRAMFILES, "Google/Chrome/Application/chrome.exe"),
    process.env["PROGRAMFILES(X86)"] && path.join(process.env["PROGRAMFILES(X86)"], "Microsoft/Edge/Application/msedge.exe"),
  ]);
}

export function findWebKit() {
  if (process.env.WAFT_TEST_WEBKIT) return process.env.WAFT_TEST_WEBKIT;
  return firstExisting(cachedBuilds("webkit").map((dir) => path.join(dir, "pw_run.sh")));
}

function scratchDir(label) {
  // A throwaway browser profile; removed when the engine closes.
  const base = process.env.SSD_DEV_TMP_DIR || os.tmpdir();
  return mkdtempSync(path.join(base, "waft-" + label + "-"));
}

function withTimeout(promise, ms, what) {
  let timer;
  return Promise.race([
    promise,
    new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(what + " did not answer within " + ms + " ms")), ms);
    }),
  ]).finally(() => clearTimeout(timer));
}

function stop(child, profile, ownGroup = false) {
  return new Promise((resolve) => {
    const done = () => {
      try {
        rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
      } catch {
        // A leftover empty profile directory in the temp folder is harmless.
      }
      resolve();
    };
    for (const stream of child.stdio) stream?.destroy();
    if (!child.pid || child.exitCode !== null || child.signalCode !== null) return done();
    child.once("exit", done);
    try {
      // WebKit starts through a shell script; the group takes the browser with it.
      if (ownGroup) process.kill(-child.pid, "SIGKILL");
      else child.kill("SIGKILL");
    } catch {
      child.kill("SIGKILL");
    }
  });
}

async function waitForChromiumPage(child, profile) {
  let output = "";
  let spawnError;
  child.once("error", (error) => { spawnError = error; });
  for (const stream of [child.stdout, child.stderr]) {
    stream.on("data", (chunk) => { output = (output + chunk).slice(-2400); });
  }
  const activePort = path.join(profile, "DevToolsActivePort");
  const deadline = Date.now() + START_TIMEOUT_MS;
  while (Date.now() < deadline) {
    if (spawnError) throw spawnError;
    if (child.exitCode !== null || child.signalCode !== null) {
      throw new Error("Chromium exited with " + (child.exitCode ?? child.signalCode) + ": " + output);
    }
    let port = output.match(/DevTools listening on ws:\/\/[^/]+:(\d+)\//)?.[1];
    if (!port) {
      try {
        port = readFileSync(activePort, "utf8").match(/^(\d+)\r?\n/)?.[1];
      } catch (error) {
        // Windows can expose the file while Chromium still holds it open without sharing.
        if (error.code !== "ENOENT" && error.code !== "EBUSY") throw error;
      }
    }
    if (port) {
      try {
        const response = await fetch("http://127.0.0.1:" + port + "/json/list", {
          signal: AbortSignal.timeout(800),
        });
        const targets = await response.json();
        const page = targets.find((target) => target.type === "page");
        if (page) return page;
      } catch {
        // The listening socket and the blank page may become available on different ticks.
      }
    }
    await delay(75);
  }
  throw new Error("Chromium DevTools did not start within " + START_TIMEOUT_MS + " ms: " + output);
}

export async function launchChromium(executable) {
  const profile = scratchDir("chromium");
  const args = [
    "--headless",
    "--remote-debugging-port=0",
    "--user-data-dir=" + profile,
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-gpu",
    "--disable-extensions",
    "--disable-background-networking",
    "--window-size=1100,800",
    ...(process.platform === "linux" ? ["--no-sandbox", "--disable-dev-shm-usage"] : []),
    "about:blank",
  ];
  const child = spawn(executable, args, { stdio: ["ignore", "pipe", "pipe"] });
  try {
    const page = await waitForChromiumPage(child, profile);

    const socket = new WebSocket(page.webSocketDebuggerUrl);
    await withTimeout(
      new Promise((resolve, reject) => {
        socket.addEventListener("open", resolve, { once: true });
        socket.addEventListener("error", () => reject(new Error("cannot reach the DevTools socket")), { once: true });
      }),
      START_TIMEOUT_MS,
      "The DevTools socket"
    );
    let serial = 0;
    const waiting = new Map();
    const applicationErrors = [];
    let disconnected;
    const disconnect = (reason) => {
      disconnected ??= reason;
      for (const request of waiting.values()) request.fail(disconnected);
      waiting.clear();
    };
    socket.addEventListener("close", () => disconnect("socket closed"));
    socket.addEventListener("error", () => disconnect("socket error"));
    child.once("exit", () => disconnect("browser exited"));
    child.once("error", () => disconnect("browser process error"));
    socket.addEventListener("message", (event) => {
      const message = JSON.parse(event.data);
      if (message.method === "Runtime.exceptionThrown") {
        const error = message.params.exceptionDetails;
        applicationErrors.push(error.exception?.description || error.text);
      }
      const answer = waiting.get(message.id);
      if (!answer) return;
      if (message.error) answer.fail("protocol error");
      else answer.resolve(message.result);
    });
    const send = (method, params = {}) => {
      const id = ++serial;
      const label = "Chromium " + method;
      const response = new Promise((resolve, reject) => {
        const fail = (reason) => reject(new Error(label + ": " + reason));
        if (disconnected || socket.readyState !== WebSocket.OPEN) return fail(disconnected ?? "socket not open");
        waiting.set(id, { resolve, fail });
        try {
          socket.send(JSON.stringify({ id, method, params }));
        } catch {
          fail("send failed");
        }
      });
      return withTimeout(response, START_TIMEOUT_MS, label).finally(() => waiting.delete(id));
    };

    const session = {
      async startErrorCapture() {
        await send("Runtime.enable");
      },
      getApplicationErrors: () => [...applicationErrors],
      setViewport: (width, height) => send("Emulation.setDeviceMetricsOverride", {
        width, height, deviceScaleFactor: 1, mobile: false,
      }),
      pointer: (type, x, y, button, buttons) => send("Input.dispatchMouseEvent", {
        type: { move: "mouseMoved", down: "mousePressed", up: "mouseReleased" }[type],
        x, y, button, buttons, clickCount: type === "move" ? 0 : 1,
      }),
      async screenshot() {
        const { data } = await send("Page.captureScreenshot", { format: "png" });
        return Buffer.from(data, "base64");
      },
      async evaluate(expression) {
        const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, returnByValue: true });
        if (exceptionDetails) {
          throw new Error(exceptionDetails.exception?.description || exceptionDetails.text || "evaluation failed");
        }
        return result.value;
      },
      setTimeZone: (zone) => send("Emulation.setTimezoneOverride", { timezoneId: zone }),
    };
    return {
      name: "Chromium",
      /** The time zone of a page can be changed while its scripts run. */
      liveTimeZone: true,
      async openPage({ timeZone } = {}) {
        // Full Chrome runs headless pages as background pages, which never get focus events;
        // the headless shell and the app's own window always have focus.
        await send("Emulation.setFocusEmulationEnabled", { enabled: true });
        if (timeZone) await session.setTimeZone(timeZone);
        return session;
      },
      async close() {
        socket.close();
        await stop(child, profile);
      },
    };
  } catch (error) {
    await stop(child, profile);
    throw error;
  }
}

export async function launchWebKit(script) {
  const profile = scratchDir("webkit");
  const child = spawn(
    script,
    ["--inspector-pipe", "--headless", "--no-startup-window", "--user-data-dir=" + profile],
    { stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"], detached: process.platform !== "win32" }
  );
  const ownGroup = process.platform !== "win32";
  try {
    const toBrowser = child.stdio[3];
    const fromBrowser = child.stdio[4];
    toBrowser.on("error", () => {});
    let buffered = Buffer.alloc(0);
    let serial = 0;
    const waiting = new Map();
    const listeners = new Set();
    fromBrowser.on("data", (chunk) => {
      buffered = Buffer.concat([buffered, chunk]);
      let end;
      // Messages are JSON texts separated by a zero byte.
      while ((end = buffered.indexOf(0)) >= 0) {
        const message = JSON.parse(buffered.subarray(0, end).toString("utf8"));
        buffered = buffered.subarray(end + 1);
        const answer = message.id !== undefined ? waiting.get(message.id) : undefined;
        if (answer) {
          waiting.delete(message.id);
          if (message.error) answer.reject(new Error(message.error.message));
          else answer.resolve(message.result);
        } else {
          for (const listener of [...listeners]) listener(message);
        }
      }
    });
    const exited = new Promise((_, reject) => {
      child.once("error", reject);
      child.once("exit", (code) => reject(new Error("WebKit exited with " + code)));
    });
    exited.catch(() => {});
    const send = (method, params = {}, extra = {}) =>
      Promise.race([
        new Promise((resolve, reject) => {
          const id = ++serial;
          waiting.set(id, { resolve, reject });
          toBrowser.write(JSON.stringify({ id, method, params, ...extra }) + "\0");
        }),
        exited,
      ]);
    const nextEvent = (matches) =>
      new Promise((resolve) => {
        const listener = (message) => {
          if (!matches(message)) return;
          listeners.delete(listener);
          resolve(message);
        };
        listeners.add(listener);
      });

    await withTimeout(send("Playwright.enable"), START_TIMEOUT_MS, "WebKit");
    const { browserContextId } = await send("Playwright.createContext");

    const openPage = async ({ timeZone } = {}) => {
      const pageCreated = nextEvent(
        (message) => message.method === "Target.targetCreated" && message.params.targetInfo.type === "page"
      );
      await send("Playwright.createPage", { browserContextId });
      const created = await withTimeout(pageCreated, START_TIMEOUT_MS, "The WebKit page");
      const pageProxyId = created.pageProxyId;
      const { targetId, isPaused } = created.params.targetInfo;

      // Commands for the page travel wrapped in a message to its target.
      const sendToPage = (method, params = {}) => {
        const id = ++serial;
        const answered = nextEvent((message) => {
          if (message.method !== "Target.dispatchMessageFromTarget" || message.params.targetId !== targetId) return false;
          return JSON.parse(message.params.message).id === id;
        }).then((message) => {
          const inner = JSON.parse(message.params.message);
          if (inner.error) throw new Error(inner.error.message);
          return inner.result;
        });
        return Promise.race([
          send("Target.sendMessageToTarget", { targetId, message: JSON.stringify({ id, method, params }) }, { pageProxyId })
            .then(() => answered),
          exited,
        ]);
      };
      // This build applies a time zone only to a page whose scripts have not started yet.
      if (timeZone) await sendToPage("Page.setTimeZone", { timeZone });
      if (isPaused) await send("Target.resume", { targetId }, { pageProxyId });

      return {
        setViewport: (width, height) => send("Emulation.setDeviceMetricsOverride", {
          width, height, fixedLayout: false, deviceScaleFactor: 1,
        }, { pageProxyId }),
        pointer: (type, x, y, button, buttons) => send("Input.dispatchMouseEvent", {
          type, x, y, button, buttons, modifiers: 0, clickCount: type === "move" ? 0 : 1,
        }, { pageProxyId }),
        async evaluate(expression) {
          const { result, wasThrown } = await sendToPage("Runtime.evaluate", { expression, returnByValue: true });
          if (wasThrown) throw new Error(result?.description || "evaluation failed");
          return result.value;
        },
      };
    };

    return {
      name: "WebKit",
      liveTimeZone: false,
      openPage,
      async close() {
        await withTimeout(send("Playwright.close"), 3000, "WebKit").catch(() => {});
        await stop(child, profile, ownGroup);
      },
    };
  } catch (error) {
    await stop(child, profile, ownGroup);
    throw error;
  }
}

/** The engines found on this machine, each with the reason a missing one is skipped. */
export function availableEngines() {
  const chromium = findChromium();
  const webkit = findWebKit();
  return [
    {
      name: "WebKit",
      path: webkit,
      launch: () => launchWebKit(webkit),
      missing: "no Playwright WebKit build found (set WAFT_TEST_WEBKIT to its pw_run.sh)",
    },
    {
      name: "Chromium",
      path: chromium,
      launch: () => launchChromium(chromium),
      missing: "no Chromium, Chrome or Edge found (set WAFT_TEST_CHROMIUM to the executable)",
    },
  ];
}

/**
 * The test code and the application modules it exercises, as one script for the page. It
 * defines the global `globalName`.
 */
export async function buildTestBundle(entry = "entry.ts", globalName = "__waftBrowserTests", { styles = false } = {}) {
  const { build } = await import("vite");
  const result = await build({
    configFile: false,
    root: repoRoot,
    logLevel: "silent",
    plugins: styles ? [(await import("@tailwindcss/vite")).default()] : [],
    resolve: { alias: { "@": path.join(repoRoot, "src") } },
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      write: false,
      minify: false,
      target: "es2022",
      lib: { entry: path.join(here, entry), formats: ["iife"], name: globalName },
    },
  });
  const outputs = (Array.isArray(result) ? result : [result]).flatMap((item) => item.output);
  const chunk = outputs.find((item) => item.type === "chunk");
  if (!chunk) throw new Error("the test bundle is empty");
  if (styles) {
    const css = outputs.find((item) => item.type === "asset" && item.fileName.endsWith(".css"));
    if (!css) throw new Error("the test stylesheet is empty");
    return `document.head.appendChild(document.createElement("style")).textContent = ${JSON.stringify(css.source)};\n${chunk.code}`;
  }
  return chunk.code;
}
