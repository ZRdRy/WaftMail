import assert from "node:assert/strict";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { availableEngines, buildTestBundle } from "./engines.mjs";

let bundle;
const cssDir = new URL("../../dist/assets/", import.meta.url);
for (const engine of availableEngines()) {
  test(engine.name + ": reading unread mail keeps the selected conversation", async (t) => {
    if (!engine.path) {
      if (process.env.WAFT_REQUIRE_BROWSER === "1") assert.fail(engine.missing);
      return t.skip(engine.missing);
    }
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      const css = readdirSync(cssDir).filter((file) => file.endsWith(".css"))
        .map((file) => readFileSync(new URL(file, cssDir), "utf8")).join("\n");
      assert.ok(css.length > 10_000);
      for (const width of [1250, 740]) {
        await page.setViewport?.(width, 660);
        await page.evaluate("document.body.replaceChildren(); document.body.style.margin='0';"
          + "var f = document.createElement('iframe'); f.style.border='0'; f.width="
          + width + "; f.height=660; document.body.append(f); void 0");
        const read = (expression) => page.evaluate("document.querySelector('iframe').contentWindow.eval("
          + JSON.stringify(expression) + ")");
        const until = async (condition) => {
          for (let i = 0; i < 100; i++) {
            if (await read(condition)) return;
            await delay(35);
          }
          assert.fail("At width " + width + " expected " + condition + " " + JSON.stringify(await read("fixture.state()")));
        };
        await read("document.head.appendChild(document.createElement('style')).textContent = "
          + JSON.stringify(css) + "; void 0");
        await read((await (bundle ??= buildTestBundle("unread-reader.tsx", "fixture"))) + "\n;void 0");
        await read("fixture.mount(); void 0");
        await until("fixture.state().rows.length === 3");
        await until("!!fixture.mailRow(1)?.querySelector('[role=img][aria-label=Replied]')");
        assert.equal(await read("!!fixture.mailRow(0)?.querySelector('[aria-label=Replied]')"), false);
        const capture = async (name) => {
          if (page.screenshot && process.env.WAFT_QA_SCREENSHOT_DIR) {
            await delay(200);
            writeFileSync(join(process.env.WAFT_QA_SCREENSHOT_DIR, name + "-" + width + ".png"), await page.screenshot());
          }
        };
        await capture("reply-status-list");
        await read("fixture.clickButton('Unread'); void 0");
        await until("fixture.state().unread");
        await read("fixture.clickLetter(1); void 0");
        await until("fixture.state().rows.join(',') === '0,2' && fixture.state().marked.join(',') === '1'");
        assert.equal(await read("fixture.state().selected"), "1", "mark-read refresh replaced the open reader");
        await until("fixture.state().rendered.includes('Unread sample Bravo')");
        const replied = "document.querySelector('[data-tour=reader] [role=img][aria-label=Replied]')";
        await until("!!" + replied);
        const badgeBounds = await read("[" + replied + ".getBoundingClientRect().width,"
          + replied + ".getBoundingClientRect().right, innerWidth]");
        assert.ok(badgeBounds[0] > 0 && badgeBounds[1] <= badgeBounds[2]);
        await capture("reply-status-reader");
        if (width === 1250) {
          for (const mode of ["reply", "replyAll"]) {
            await read("fixture.reply(" + JSON.stringify(mode) + "); void 0");
            await until("fixture.latestDraft()?.mode === " + JSON.stringify(mode));
            const draft = await read("fixture.latestDraft()");
            assert.equal(draft.mode, mode);
            assert.equal(draft.accountId, "unread-fixture");
            assert.deepEqual(draft.to, ["sender@example.test"]);
            assert.equal(draft.htmlBody.split("Regards, &lt;Fixture&gt;").length, 2);
          }
          const reopened = await read("fixture.reopenReply()");
          assert.equal(reopened.htmlBody, "<p>Edited reply</p>");
        }
        if (width === 740) await read("fixture.goBack(); void 0");
        await until("!!fixture.mailRow(2)");
        await read("fixture.clickLetter(2); void 0");
        await until("fixture.state().rows.join(',') === '0' && fixture.state().marked.join(',') === '1,2'");
        assert.equal(await read("fixture.state().selected"), "2");
        await until("fixture.state().rendered.includes('Unread sample Charlie')");
        await until("!" + replied);
        await until("document.querySelectorAll('[data-edit-as-new]').length === 1");
        await capture("edit-as-new");
        await read("document.querySelector('[data-edit-as-new]').click()");
        await until("fixture.latestDraft()?.mode === 'new'");
        const copy = await read("fixture.latestDraft()");
        assert.equal(copy.accountId, "unread-fixture");
        assert.equal(copy.subject, "Project plan");
        assert.deepEqual([copy.to, copy.cc, copy.bcc], [["sender@example.test"], ["team@example.test"], ["private@example.test"]]);
        assert.deepEqual([copy.inReplyTo, copy.references, copy.threadId, copy.quotedReply], [null, null, null, null]);
        assert.equal(copy.htmlBody, "<p><strong>Original</strong> text</p>");
        assert.equal(copy.attachments[0].stagedId, "original");
        await read("document.querySelector('[data-edit-as-new]').click()");
        await until("fixture.latestDraft().draftId !== " + JSON.stringify(copy.draftId));
        if (width === 1250) {
          await read("fixture.clickButton('All'); void 0");
          await until("!fixture.state().unread && fixture.state().rows.length === 3");
          await read("fixture.clickButton('Unread'); void 0");
          await until("fixture.state().unread && fixture.state().rows.join(',') === '0'");
          assert.equal(await read("fixture.state().selected"), "0", "a new filter scope picks a matching row");
        }
      }
    } finally {
      await browser.close();
    }
  });
}
