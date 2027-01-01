import assert from "node:assert/strict";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { availableEngines, buildTestBundle } from "./engines.mjs";

const cssDir = new URL("../../dist/assets/", import.meta.url);
const reader = "[data-tour=reader]";
const row = (id) => `[data-tour=list] [data-thread-id="${id}"]`;
const undo = "[...document.querySelectorAll('[data-sonner-toast] button')].find(button => button.textContent === '撤销')";

let bundle;
for (const engine of availableEngines()) {
  test(engine.name + ": a draft goes on its own and trashed mail returns to where it was", async (t) => {
    if (!engine.path && process.env.WAFT_REQUIRE_BROWSER !== "1") return t.skip(engine.missing);
    assert.ok(engine.path, engine.missing);
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      await page.setViewport(1280, 820);
      const read = (expression) => page.evaluate(expression);
      const act = (expression) => read(expression + "; void 0");
      const until = async (expression) => {
        for (let attempt = 0; attempt < 150; attempt++) {
          if (await read(expression)) return;
          await delay(30);
        }
        assert.fail("Missing state: " + expression + "\n" + JSON.stringify(await read("qa.state()")));
      };
      const shows = (field, value) => until(`JSON.stringify(qa.state().${field}) === ${JSON.stringify(JSON.stringify(value))}`);
      const press = (css) => until(`(() => {
        const target = document.querySelector(${JSON.stringify(css)});
        if (!target) return false;
        target.click();
        return true;
      })()`);
      const quiet = async () => {
        await act("qa.clearToasts()");
        await until("document.querySelectorAll('[data-sonner-toast]').length === 0");
      };
      const shot = async (name) => {
        const directory = process.env.WAFT_QA_SCREENSHOT_DIR;
        if (!directory || !page.screenshot) return;
        await until(`!document.getAnimations().some(animation => animation.playState === "running"
          && animation.effect?.getTiming().iterations !== Infinity)`);
        mkdirSync(directory, { recursive: true });
        writeFileSync(join(directory, name + ".png"), await page.screenshot());
      };
      const css = readdirSync(cssDir).filter((file) => file.endsWith(".css"))
        .map((file) => readFileSync(new URL(file, cssDir), "utf8")).join("\n");
      assert.ok(css.length > 10_000);
      await act("document.head.appendChild(document.createElement('style')).textContent = " + JSON.stringify(css));
      await act(await (bundle ??= buildTestBundle("drafts-trash.tsx", "qa")));
      await act("qa.mount()");
      await shows("listed", ["question"]);

      // In the conversation: the draft has its own way out, and the mail it answers stays.
      await act('qa.select("question")');
      await shows("open", ["question-received", "draft:reply"]);
      assert.equal(await read("qa.state().discardButtons"), 1);
      await shot("draft-in-conversation");
      // In a narrow window the two draft actions stay clear of the date and of each other.
      for (const width of [1030, 900, 740]) {
        await page.setViewport(width, 760);
        await until(`(() => {
          const discard = document.querySelector("${reader} [data-discard-draft]");
          return !!discard && discard.getBoundingClientRect().width > 0;
        })()`);
        const measure = () => read(`(() => {
          const discard = document.querySelector("${reader} [data-discard-draft]");
          const row = discard.parentElement.parentElement;
          const parts = [...discard.parentElement.children, ...row.lastElementChild.children]
            .filter((part) => part.getBoundingClientRect().width > 0 && getComputedStyle(part).opacity !== "0");
          const overlaps = (a, b) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
          const clashes = [];
          parts.forEach((one, index) => parts.slice(index + 1).forEach((other) => {
            if (overlaps(one.getBoundingClientRect(), other.getBoundingClientRect())) {
              clashes.push(one.textContent.trim() + " / " + other.textContent.trim());
            }
          }));
          const box = discard.getBoundingClientRect();
          const hit = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
          if (!discard.contains(hit)) clashes.push("the discard button is covered");
          const card = row.closest("[data-message-id]").getBoundingClientRect();
          if (box.right > card.right || row.lastElementChild.getBoundingClientRect().right > card.right) clashes.push("the header leaves its card");
          return clashes;
        })()`);
        // The panes slide to their new widths; the header is measured once they have settled.
        let covered = await measure();
        for (let attempt = 0; attempt < 60 && covered.length; attempt++) {
          await delay(50);
          covered = await measure();
        }
        if (width === 1030) await shot("draft-in-conversation-narrow");
        assert.deepEqual(covered, [], "draft header at " + width + " px");
      }
      // Back to the wide window: the list is laid out again before anything is read from it.
      await page.setViewport(1280, 820);
      await shows("listed", ["question"]);
      await press(`${reader} [data-discard-draft]`);
      await shows("open", ["question-received"]);
      assert.deepEqual(await read("qa.state().discards"), [{ threadIds: [], messageId: "draft:reply" }]);
      assert.deepEqual(await read("qa.state().mutations"), [], "nothing was moved to the Trash");
      await shows("listed", ["question"]);
      await until("qa.state().toast.includes('已舍弃草稿')");
      await shot("draft-discarded");
      // Undo writes the same draft again.
      await until(`!!(${undo})`);
      await act(`(${undo}).click()`);
      await shows("open", ["question-received", "draft:reply"]);
      assert.deepEqual(await read("qa.state().saves"), ["draft:reply"]);
      await quiet();

      // In Drafts, deleting the row discards the draft and leaves the received mail in the Inbox.
      await act('qa.open("drafts")');
      await shows("listed", ["question"]);
      await press(`${row("question")} button[aria-label="舍弃草稿"]`);
      await shows("listed", []);
      assert.deepEqual(await read("qa.state().discards[1]"), { threadIds: ["question"], messageId: null });
      assert.deepEqual(await read("qa.state().mutations"), []);
      await quiet();
      await act('qa.open("trash")');
      await shows("listed", ["deleted"]);
      await act('qa.open("inbox")');
      await shows("listed", ["question"]);
      await act('qa.select("question")');
      await shows("open", ["question-received"]);
      assert.equal(await read("qa.state().discardButtons"), 0);

      // In the Trash the delete control is a restore, in the list and in the reader.
      await act('qa.open("trash")');
      await shows("listed", ["deleted"]);
      await until(`!!document.querySelector(${JSON.stringify(row("deleted") + ' button[aria-label="恢复"]')})`);
      assert.equal(await read(`!!document.querySelector(${JSON.stringify(row("deleted") + ' button[aria-label="移至废纸篓"]')})`), false);
      await act('qa.select("deleted")');
      await until(`!!document.querySelector("${reader} [data-restore-thread]")`);
      await shot("trash-restore");
      await press(`${reader} [data-restore-thread]`);
      await shows("listed", []);
      assert.deepEqual(await read("qa.state().mutations"), [{ threadIds: ["deleted"], action: "restore" }]);
      await until("qa.state().toast.includes('已恢复原位置「收件箱」')");
      await quiet();
      await act('qa.open("inbox")');
      await shows("listed", ["question", "deleted"]);

      // Deleting from a folder: undo restores to that folder instead of moving to the Inbox.
      await act('qa.open("label", "label-projects")');
      await shows("listed", ["filed"]);
      await press(`${row("filed")} button[aria-label="移至废纸篓"]`);
      await shows("listed", []);
      assert.deepEqual(await read("qa.state().mutations[1]"), { threadIds: ["filed"], action: "trash" });
      await until(`!!(${undo})`);
      await act(`(${undo}).click()`);
      await shows("listed", ["filed"]);
      assert.deepEqual(await read("qa.state().mutations[2]"), { threadIds: ["filed"], action: "undo" });
      await act('qa.open("inbox")');
      await shows("listed", ["question", "deleted"]);
      await quiet();

      // Mail without a draft that is opened while Drafts is showing (from a search) is
      // deleted as usual, and its Undo puts it back even though Drafts is still showing.
      await act('qa.open("drafts")');
      await shows("listed", []);
      await act('qa.select("filed")');
      await shows("open", ["filed-received"]);
      const toolbarDelete = (label) =>
        `[...document.querySelectorAll('button[aria-label="${label}"]')].find((button) => !button.closest("[data-thread-id]"))`;
      await until(`!!(${toolbarDelete("移至废纸篓")})`);
      assert.equal(await read(`!!(${toolbarDelete("舍弃草稿")})`), false);
      const discardsBefore = await read("qa.state().discards.length");
      await act(`(${toolbarDelete("移至废纸篓")}).click()`);
      await until("qa.state().mutations.length === 4");
      assert.deepEqual(await read("qa.state().mutations[3]"), { threadIds: ["filed"], action: "trash" });
      await until(`!!(${undo})`);
      await act(`(${undo}).click()`);
      await until("qa.state().mutations.length === 5");
      assert.deepEqual(await read("qa.state().mutations[4]"), { threadIds: ["filed"], action: "undo" });
      assert.equal(await read("qa.state().discards.length"), discardsBefore, "nothing was discarded");
    } finally {
      await browser.close();
    }
  });
}
