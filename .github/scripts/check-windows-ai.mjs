// The installed Windows app's AI features, driven through its WebView2 pages over the loopback
// debug port the installer smoke test opened. The compose window is a page of its own.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { checkInstalledAi } from "./desktop-ai-fixture.mjs";

const [port, directory] = process.argv.slice(2);
const watchdog = setTimeout(() => {
  console.error("The installed AI check did not finish in time.");
  process.exit(1);
}, 12 * 60_000);

async function waitFor(read, accept, description, seconds = 15) {
  const deadline = Date.now() + seconds * 1000;
  let last;
  while (Date.now() < deadline) {
    try {
      last = await read();
      if (accept(last)) return last;
    } catch (error) {
      last = String(error);
    }
    await delay(150);
  }
  throw new Error(description + ": " + JSON.stringify(last));
}

const pages = async () => (await (await fetch("http://127.0.0.1:" + port + "/json/list")).json())
  .filter((target) => target.type === "page" && /^(?:https?:\/\/tauri\.localhost(?:\/|$)|tauri:)/.test(target.url));

async function connect(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  let serial = 0;
  const pending = new Map();
  await new Promise((resolve, reject) => {
    socket.addEventListener("open", resolve, { once: true });
    socket.addEventListener("error", () => reject(new Error("Cannot connect to a Waft WebView")), { once: true });
  });
  socket.addEventListener("message", ({ data }) => {
    const response = JSON.parse(data);
    const callback = pending.get(response.id);
    if (!callback) return;
    pending.delete(response.id);
    if (response.error) callback.reject(new Error(response.error.message));
    else callback.resolve(response.result);
  });
  socket.addEventListener("close", () => {
    for (const callback of pending.values()) callback.reject(new Error("The WebView closed"));
    pending.clear();
  });
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++serial;
    pending.set(id, { resolve, reject });
    socket.send(JSON.stringify({ id, method, params }));
  });
  const evaluate = async (expression) => {
    const result = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result.value;
  };
  const capture = async (stage) => {
    const result = await send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
    writeFileSync(join(directory, "ai-" + stage + ".png"), Buffer.from(result.data, "base64"));
  };
  const label = await waitFor(() => evaluate("window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label ?? null"),
    Boolean, "Read the window label of a Waft WebView");
  return { target, label, send, evaluate, capture, close: () => socket.close() };
}

async function findPage(accept, description, seconds) {
  return waitFor(async () => {
    for (const target of await pages()) {
      const page = await connect(target);
      if (accept(page.label)) return page;
      page.close();
    }
    return null;
  }, Boolean, description, seconds);
}

// Only the disposable Windows runner may replace the system clipboard.
async function checkDocuments(page) {
  const paste = join(process.env.RUNNER_TEMP, "Waft 报告.docx");
  const drop = join(process.env.RUNNER_TEMP, "Waft 计划.pdf");
  writeFileSync(paste, "fixture document");
  writeFileSync(drop, "fixture PDF");
  const original = await page.evaluate("document.querySelector('.tiptap').innerText");
  await page.send("Page.bringToFront");
  await page.evaluate("document.querySelector('.tiptap').focus()");
  execFileSync("powershell.exe", ["-NoProfile", "-STA", "-Command", `
    $ErrorActionPreference = 'Stop'
    Add-Type -AssemblyName System.Windows.Forms
    $files = New-Object System.Collections.Specialized.StringCollection
    [void]$files.Add($env:WAFT_PASTE_FILE)
    [System.Windows.Forms.Clipboard]::SetFileDropList($files)
  `], { env: { ...process.env, WAFT_PASTE_FILE: paste } });
  for (const type of ["rawKeyDown", "keyUp"]) {
    await page.send("Input.dispatchKeyEvent", { type, modifiers: 2, windowsVirtualKeyCode: 86, key: "v", code: "KeyV" });
  }
  await waitFor(() => page.evaluate("document.body.innerText.includes('Waft 报告.docx')"), Boolean, "Paste a document with Ctrl+V");
  const point = await page.evaluate(`(() => {
    const box = document.querySelector(".tiptap").getBoundingClientRect();
    return { x: box.left + 15, y: box.top + 10 };
  })()`);
  for (const type of ["dragEnter", "dragOver", "drop"]) {
    await page.send("Input.dispatchDragEvent", { type, ...point, data: { items: [], files: [drop], dragOperationsMask: 1 } });
  }
  await waitFor(() => page.evaluate("document.body.innerText.includes('Waft 计划.pdf')"), Boolean, "Drop a file on the editor");
  const files = await waitFor(() => page.evaluate(`(async () => {
    const { invoke } = window.__TAURI_INTERNALS__;
    const { draftId } = await invoke("compose_window_draft");
    const saved = await invoke("edit_local_draft", { id: draftId, confirmUncertain: false });
    return saved?.attachments;
  })()`), (items) => items?.length === 2, "Auto-save both attachments");
  assert.deepEqual(files.map(file => file.filename), ["Waft 报告.docx", "Waft 计划.pdf"]);
  for (const [i, file] of files.entries()) {
    const bytes = readFileSync(join(process.env.APPDATA, "app.waftmail.desktop", "staged-attachments", file.stagedId));
    assert.deepEqual(bytes, readFileSync([paste, drop][i]));
  }
  assert.equal(await page.evaluate("document.querySelector('.tiptap').innerText"), original);
  await page.capture("compose-documents");
  console.log("WebView2 verified Ctrl+V and document drop, unchanged body and both saved attachment payloads.");
}

const main = await findPage((label) => label === "main", "Find the installed Waft main WebView", 30);
try {
  await main.evaluate(`(async () => {
    const ipc = window.__TAURI_INTERNALS__;
    const settings = await ipc.invoke("get_settings");
    await ipc.invoke("save_settings", { settings: { ...settings, theme: "light", language: "zh-CN" } });
    localStorage.setItem("waftmail.firstRun.intro", "1");
    localStorage.setItem("waftmail.firstRun.tour", "1");
    localStorage.setItem("waftmail.theme", "light");
    return true;
  })()`);
  await main.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 820, deviceScaleFactor: 1, mobile: false });
  await main.send("Page.reload");
  await waitFor(() => main.evaluate("document.documentElement.lang === 'zh-CN' && !!document.querySelector('[data-tour=list] [role=button]')"),
    Boolean, "Load the synthetic inbox in Simplified Chinese", 30);
  await main.evaluate("document.fonts.ready.then(() => true)");

  await checkInstalledAi({
    platform: "Windows",
    evaluate: main.evaluate,
    waitFor,
    capture: main.capture,
    composeWindow: async () => {
      const page = await findPage((label) => label?.startsWith("compose-"), "Find the compose window's WebView", 30);
      return {
        evaluate: page.evaluate,
        capture: page.capture,
        checkDocuments: process.env.GITHUB_ACTIONS === "true" ? () => checkDocuments(page) : undefined,
        done: async () => {
          await waitFor(async () => (await pages()).some((target) => target.id === page.target.id), (open) => !open,
            "Close the compose window", 20);
          page.close();
        },
      };
    },
  });
  console.log("Installed Windows app: the AI features, sorting, to-dos and the fixed address suffix passed.");
} finally {
  clearTimeout(watchdog);
  main.close();
}
