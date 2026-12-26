import assert from "node:assert/strict";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { availableEngines, buildTestBundle } from "./engines.mjs";

const cssDir = new URL("../../dist/assets/", import.meta.url);
const list = "[data-tour=list]";
const row = (index) => list + ' [data-thread-id="thread-' + index + '"]';
const selector = (css) => "document.querySelector(" + JSON.stringify(css) + ")";
const picked = `[...document.querySelectorAll("${list} [data-thread-id]")].filter(row =>
  row.querySelector('button[title="多选"][aria-pressed="true"]')).map(row => row.dataset.threadId)`;
const trash = `[...document.querySelectorAll('${list} button[aria-label="移至废纸篓"]')]
  .find(button => !button.closest("[data-thread-id]"))`;
const dialog = selector("dialog[open]");

let bundle;
for (const engine of availableEngines()) {
  test(engine.name + ": bulk actions, drag and undo keep the selected conversations", async (t) => {
    if (!engine.path && process.env.WAFT_REQUIRE_BROWSER !== "1") return t.skip(engine.missing);
    assert.ok(engine.path, engine.missing);
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      await page.setViewport(1280, 820);
      const read = (expression) => page.evaluate(expression);
      const until = async (expression) => {
        for (let attempt = 0; attempt < 150; attempt++) {
          if (await read(expression)) return;
          await delay(30);
        }
        assert.fail("Missing state: " + expression);
      };
      const css = readdirSync(cssDir).filter((file) => file.endsWith(".css"))
        .map((file) => readFileSync(new URL(file, cssDir), "utf8")).join("\n");
      assert.ok(css.length > 10_000);
      await read("document.head.appendChild(document.createElement('style')).textContent = " + JSON.stringify(css));
      await read((await (bundle ??= buildTestBundle("community-feedback.tsx", "community"))) + "\n;void 0");
      await read("community.mount(); void 0");
      await until("!!" + selector(row(2)));
      await read("community.confirmTrash(true); void 0");
      await until("community.state().settings.confirmBeforeTrash");

      const click = async (target) => {
        await until(`(() => {
          const target = (${target});
          if (!target) return false;
          const rect = target.getBoundingClientRect();
          const x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
          if (!target.contains(document.elementFromPoint(x, y))) return false;
          target.click();
          return true;
        })()`);
      };
      await click(selector(row(0) + ' button[title="多选"]'));
      await until(`(${picked}).includes("thread-0")`);
      await click(selector(row(1) + ' button[title="多选"]'));
      await until(`(${picked}).includes("thread-1")`);
      assert.deepEqual(await read(picked), ["thread-0", "thread-1"]);

      await read(`(() => {
        const target = ${selector(row(1) + " [role=button]")};
        const rect = target.getBoundingClientRect();
        target.dispatchEvent(new MouseEvent("contextmenu", {
          bubbles: true, cancelable: true, button: 2, clientX: rect.x + 12, clientY: rect.y + 12,
        }));
      })()`);
      await until("document.querySelector('[role=menu]')?.textContent.includes('已选 2 个会话')");
      await click("[...document.querySelectorAll('[role=menuitem]')].find(item => item.textContent.includes('移入垃圾邮件'))");
      await until(`${dialog}?.querySelector("#mail-confirm-title")?.textContent === "将选中的会话移入垃圾邮件？"`);
      assert.match(await read(dialog + ".innerText"), /会话\s*2/);
      assert.match(await read(dialog + ".innerText"), /邮件\s*3/);
      await read("community.click('返回邮件','dialog[open]'); void 0");
      await until("!" + dialog);

      const togglePalette = "window.dispatchEvent(new KeyboardEvent('keydown', {key:'k',ctrlKey:true,bubbles:true}))";
      await read(togglePalette);
      await until("!!document.querySelector('[data-value=\"cmd:star\"]')");
      await click(selector('[data-value="cmd:move"]'));
      await until("!!document.querySelector('[data-value=\"cmd:move-archive\"]')");
      assert.equal(await read("!!document.querySelector('[data-value=\"cmd:move-inbox\"]')"), false);
      await read(togglePalette);
      await until("!document.querySelector('[cmdk-root]')");
      assert.deepEqual(await read(picked), ["thread-0", "thread-1"]);

      const [x, y] = await read(`(() => {
        const rect = ${selector(row(1) + " [role=button]")}.getBoundingClientRect();
        return [rect.x + rect.width / 2, rect.y + rect.height / 2];
      })()`);
      await page.pointer("move", x, y, "none", 0);
      await page.pointer("down", x, y, "left", 1);
      await page.pointer("move", x + 12, y, "none", 1);
      await until("[...document.body.children].some(el => el.textContent === '移动 2 个会话')");
      await page.pointer("up", x + 12, y, "left", 0);
      await until("!document.body.classList.contains('waftmail-resizing')");
      assert.deepEqual(await read(picked), ["thread-0", "thread-1"]);

      await until(`!!(${trash}) && (${trash}).checkVisibility({checkOpacity:true})`);
      await until(`!(${trash}).closest("[data-tour=list]").getAnimations({subtree:true})
        .some(animation => animation.playState === "running" && animation.effect?.getTiming().iterations !== Infinity)`);
      const directory = process.env.WAFT_QA_SCREENSHOT_DIR;
      if (directory && page.screenshot) {
        mkdirSync(directory, { recursive: true });
        writeFileSync(join(directory, "batch-trash-toolbar.png"), await page.screenshot());
      }
      await click(trash);
      await until(`${dialog}?.querySelector("#mail-confirm-title")?.textContent === "移至废纸篓？"`);
      assert.match(await read(dialog + ".innerText"), /会话\s*2/);
      await read("community.click('取消','dialog[open]'); void 0");
      await until("!" + dialog);
      assert.deepEqual(await read("community.state().mutations"), []);
      assert.deepEqual(await read(picked), ["thread-0", "thread-1"]);

      await click(trash);
      await until("!!" + dialog);
      await read("community.click('移至废纸篓','dialog[open]'); void 0");
      await until(`!${selector(row(0))} && !${selector(row(1))} && !!${selector(row(2))}
        && community.state().mutations.length === 1`);
      const mutations = await read("community.state().mutations");
      assert.equal(mutations.length, 1);
      assert.equal(mutations[0].action, "trash");
      assert.deepEqual(mutations[0].threadIds, ["thread-0", "thread-1"]);
      await click("[...document.querySelectorAll('[data-sonner-toast] button')].find(button => button.textContent === '撤销')");
      await until(`!!${selector(row(0))} && !!${selector(row(1))} && !!${selector(row(2))}`);
      const undo = await read("community.state().mutations[1]");
      assert.equal(undo.action, "undo");
      assert.deepEqual(undo.threadIds, mutations[0].threadIds);
    } finally {
      await browser.close();
    }
  });
}
