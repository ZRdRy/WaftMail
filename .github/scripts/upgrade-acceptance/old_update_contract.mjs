// Exercise the unchanged 0.4.8 updater hook against the release assembler's
// manifest. All calls across the desktop boundary are recorded stand-ins.
// This cannot prove that an installed application discovered a candidate.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { pathToFileURL } from "node:url";

const path = "src/hooks/useDesktopUpdater.ts";
const source = readFileSync(path);
assert.equal(createHash("sha1").update("blob " + source.length + "\0").update(source).digest("hex"),
  "6696eef3e315ab2bc66a70e6099c3ac4e7a26143", "use the released v0.4.8 source");
const manifest = JSON.parse(readFileSync(process.argv[2], "utf8"));
const targets = ["darwin-aarch64", "darwin-x86_64", "windows-x86_64"];
assert.equal(manifest.version, "0.5.0");
assert.deepEqual(Object.keys(manifest.platforms).sort(), targets);
assert.ok(manifest.history[0].version === "0.5.0" && manifest.notes.includes("GPUI"));

let app;
const mocks = {
  "@tauri-apps/api/app": ["getVersion"],
  "@tauri-apps/api/core": ["invoke", "isTauri"],
  "@tauri-apps/plugin-opener": ["openUrl"],
  "@tauri-apps/plugin-updater": ["check"],
  react: ["useCallback", "useEffect", "useRef", "useState"],
  sonner: ["toast"],
  "@/i18n": ["uiText"],
};
globalThis.ports = new Proxy({}, { get: (_, key) => (...args) => app[key](...args) });
const hooks = registerHooks({
  resolve(specifier, context, next) {
    if (!Object.hasOwn(mocks, specifier)) return next(specifier, context);
    const code = mocks[specifier].map(name => "export const " + name + " = " +
      (name === "toast" ? "({info(){},error(){},success(){}})" : "globalThis.ports." + name) + ";").join("\n");
    return { url: "data:text/javascript," + encodeURIComponent(code), shortCircuit: true };
  },
});
const { useDesktopUpdater } = await import(pathToFileURL(path).href);
hooks.deregister();

async function fixture(target, scenario) {
  const state = [], effects = [], calls = [];
  let i, checks = 0, initial, periodic;
  const record = name => { calls.push(name); };
  globalThis.window = {
    setTimeout: (fn, ms) => { initial = { fn, ms }; },
    setInterval: (fn, ms) => { periodic = { fn, ms }; },
  };
  app = {
    useCallback: fn => fn,
    useEffect: fn => effects.push(fn),
    useState(value) {
      const index = i++;
      if (!(index in state)) state[index] = value;
      return [state[index], v => { state[index] = v; }];
    },
    useRef(value) {
      const index = i++;
      return state[index] ??= { current: value };
    },
    async getVersion() { return "0.4.8"; },
    isTauri: () => true,
    uiText: s => s,
    async invoke(cmd) {
      if (cmd === "desktop_update_target") return target;
      record(cmd);
      return !(cmd === "reserve_desktop_update" && scenario === "busy");
    },
    async check({ timeout }) {
      record("check-" + timeout);
      checks++;
      if (checks > 1 && scenario === "withdrawn") return null;
      const rawJson = structuredClone(manifest);
      const entry = rawJson.platforms[target];
      if (checks > 1) {
        if (scenario === "changed-url") entry.url += ".changed";
        if (scenario === "changed-signature") entry.signature += "A";
        if (scenario === "changed-version") rawJson.version = "0.5.1";
        if (scenario === "removed-platform") delete rawJson.platforms[target];
      }
      return {
        rawJson, version: rawJson.version, body: rawJson.notes, currentVersion: "0.4.8",
        async close() {},
        async download(_, { timeout }) {
          record("download-" + timeout);
          if (scenario === "interrupted" && checks === 1) throw Error("offline");
        },
        async install() {
          record("install");
          if (scenario === "failed-install") throw Error("no space");
        },
      };
    },
  };
  function render() {
    i = 0;
    effects.length = 0;
    return useDesktopUpdater(async () => {
      record("save");
      return scenario !== "draft";
    });
  }
  render();
  effects.forEach(fn => fn());
  await new Promise(resolve => setImmediate(resolve));
  const ready = render();
  assert.equal(ready.version, "0.4.8");
  assert.equal(ready.supported, true);
  effects.at(-1)();
  assert.equal(initial.ms, 5000);
  assert.equal(periodic.ms, 3600000);
  initial.fn();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(calls, ["check-20000", "download-300000"]);
  const expected = [...calls];
  if (scenario === "interrupted") {
    assert.equal(render().notice.phase, "downloadFailed");
    await render().restartToUpdate();
    assert.deepEqual(calls, expected);
    periodic.fn();
    await new Promise(resolve => setImmediate(resolve));
    expected.push("check-20000", "download-300000");
  }
  const downloaded = render();
  assert.equal(downloaded.notice.phase, "ready");
  assert.equal(downloaded.notice.version, "0.5.0");
  assert.equal(downloaded.notice.from, "0.4.8");
  assert.deepEqual(downloaded.notice.history, manifest.history);
  await downloaded.restartToUpdate();
  expected.push("check-20000");
  if (["withdrawn", "changed-url", "changed-signature", "changed-version", "removed-platform"].includes(scenario)) {
    assert.equal(render().notice, null);
  } else {
    expected.push("save");
    if (scenario !== "draft") {
      expected.push("reserve_desktop_update");
      if (scenario !== "busy") {
        expected.push("install");
        if (scenario !== "failed-install") {
          if (target.startsWith("darwin-")) expected.push("restart_after_update");
          assert.equal(render().notice.phase, "restartRequired");
        }
        expected.push("release_desktop_update");
      }
    }
  }
  assert.deepEqual(calls, expected);
  assert.equal(render().installing, false);
}
const scenarios = ["normal", "changed-url", "changed-signature", "changed-version", "withdrawn",
  "removed-platform", "draft", "busy", "interrupted", "failed-install"];
for (const target of targets) {
  for (const scenario of scenarios) await fixture(target, scenario);
  console.log("old-hook target=%s scenarios=%d ipc=simulated installed=unverified", target, scenarios.length);
}
