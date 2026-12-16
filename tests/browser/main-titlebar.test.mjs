import assert from "node:assert/strict";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { availableEngines, buildTestBundle } from "./engines.mjs";

let bundle;
for (const engine of availableEngines()) {
  test(engine.name + ": main-window titlebar drag regions and collapsed sidebar", async (t) => {
    if (!engine.path) {
      if (process.env.WAFT_REQUIRE_BROWSER === "1") assert.fail(engine.missing);
      return t.skip(engine.missing);
    }
    const started = Date.now();
    const stage = (name) => {
      if (process.env.CI) console.log(`[titlebar] ${name} at ${Date.now() - started} ms`);
    };
    stage("launch");
    const browser = await engine.launch();
    try {
      stage("open page");
      const page = await browser.openPage();
      for (const platform of ["MacIntel", "Win32", "Linux x86_64"]) {
        stage(platform + " frame");
        await page.evaluate(`document.body.replaceChildren(); var iframe = document.createElement("iframe");
          iframe.width = 740; iframe.height = 560; document.body.append(iframe); void 0`);
        const read = (expression) => page.evaluate("document.querySelector('iframe').contentWindow.eval("
          + JSON.stringify(expression) + ")");
        await read(`Object.defineProperty(navigator, "platform", { value: ${JSON.stringify(platform)} }); void 0`);
        if (!bundle) stage("build bundle");
        const script = await (bundle ??= buildTestBundle("unread-reader.tsx", "fixture"));
        stage(platform + " mount");
        await read(script + "\n;fixture.mount(); void 0");
        const until = async (expression) => {
          let matches = 0;
          for (let i = 0; i < 100; i++) {
            matches = await read(expression) ? matches + 1 : 0;
            if (matches === 3) return;
            await delay(35);
          }
          assert.fail(platform + ": " + expression);
        };
        stage(platform + " wait for rows");
        await until("fixture.state().rows.length === 3");

        const dragMode = (selector) => read(`document.querySelector(${JSON.stringify(selector)})
          ?.closest("[data-tauri-drag-region]")?.getAttribute("data-tauri-drag-region")`);
        await t.test(platform + ": title text drags and Flow still opens", async () => {
          assert.equal(await dragMode('[data-tour="list"] h1'), "deep");
          await read('document.querySelector(\'[data-tour="flow"]\').click(); void 0');
          await until("!document.querySelector('[data-tour=list]')");
          assert.equal(await dragMode('[data-tour="sidebar"] + div [data-tauri-drag-region] > span'), "deep");
        });

        await t.test(platform + ": collapsed rail reserves space for native controls", async () => {
          const toggle = "document.querySelector('[data-tour=sidebar] header button[aria-expanded]')";
          await read(toggle + ".click(); void 0");
          await until("document.querySelector('[data-tour=sidebar] header').dataset.collapsed === 'true'");
          const railWidth = platform === "MacIntel" ? 92 : 64;
          const width = "document.querySelector('[data-tour=sidebar]').getBoundingClientRect().width";
          await until(`Math.abs(${width} - ${railWidth}) < 0.5`);
          await read(toggle + ".click(); void 0");
          await until(`Math.abs(${width} - 220) < 0.5`);
        });
      }
    } finally {
      await browser.close();
    }
  });
}
