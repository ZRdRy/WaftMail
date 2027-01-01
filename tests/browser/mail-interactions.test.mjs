import assert from "node:assert/strict";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { availableEngines, buildTestBundle } from "./engines.mjs";

let bundle;
const screenshot = async (page, engine, name) => {
  const directory = process.env.WAFT_QA_SCREENSHOT_DIR;
  if (engine.name !== "Chromium" || !directory) return;
  mkdirSync(directory, { recursive: true });
  await delay(260);
  writeFileSync(path.join(directory, name + ".png"), await page.screenshot());
};
for (const engine of availableEngines()) {
  test(engine.name + ": address entry, send confirmation, account validation and custom snooze", async (t) => {
    if (!engine.path) {
      if (process.env.WAFT_REQUIRE_BROWSER === "1") assert.fail(engine.missing);
      return t.skip(engine.missing);
    }
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      const read = (expr) => page.evaluate(expr);
      const run = (method, ...args) => read("fixture." + method + "(" + args.map(arg => JSON.stringify(arg)).join(",") + "); void 0");
      const until = async (expr) => {
        for (let i = 0; i < 100; i++) {
          if (await read(expr)) return;
          await delay(35);
        }
        assert.fail("Expected " + expr);
      };
      await read((await (bundle ??= buildTestBundle("mail-interactions.tsx", "fixture"))) + "\n;void 0");
      await run("open", "compose");
      const field = (name) => 'input[role=combobox][aria-label="' + name + '"]';
      await until("!!document.querySelector('[role=combobox]')");
      for (const name of ["收件人", "抄送", "密送"]) {
        if (name !== "收件人") await run("click", name);
        const selector = field(name);
        if (name === "收件人") {
          await run("type", selector, "old");
          await delay(120);
        }
        await run("type", selector, "林");
        await run("key", selector, "Enter", true);
        await until("document.querySelector('[role=option]')?.textContent.includes('lin1@example.test')");
        await delay(250);
        assert.equal(await read("document.querySelector('[role=combobox]:focus')?.value"), "林");
        assert.equal(await read("document.querySelector('[role=option]').textContent.includes('stale')"), false);
        await run("key", selector, "ArrowDown");
        if (name === "抄送") await run("key", selector, "ArrowDown");
        await run("key", selector, "Enter");
        await until("document.querySelector(" + JSON.stringify(selector) + ").value === ''");
      }
      await run("paste", field("密送"), "extra@example.test；EXTRA@example.test; remove@example.test");
      await until("!!document.querySelector('[title=\"remove@example.test\"]')");
      await run("key", field("密送"), "Backspace");
      await until("document.activeElement?.getAttribute('role') === 'row'");
      await run("key", ":focus", "Delete");
      await until("!document.querySelector('[title=\"remove@example.test\"]')");
      await run("click", "发送");
      await until("!!document.querySelector('dialog[open]')");
      let dialog = await read("document.querySelector('dialog').innerText");
      for (const part of ["正文提到了附件", "邮件主题是空的", "sender@example.test", "lin2@example.test", "extra@example.test"]) assert.ok(dialog.includes(part), part);
      await run("click", "返回编辑");
      assert.equal(await read("fixture.deliveries().length"), 0);
      await run("click", "发送");
      await run("click", "确认发送");
      await until("fixture.deliveries().length === 1");
      assert.deepEqual(await read("fixture.deliveryDelays()"), [0]);
      const sent = (await read("fixture.deliveries()"))[0];
      assert.deepEqual([sent.to, sent.cc, sent.bcc], [["lin1@example.test"], ["lin2@example.test"], ["lin1@example.test", "extra@example.test"]]);

      await run("openSentCopy");
      await until("document.querySelector('.tiptap')?.innerText.includes('A < B')");
      await run("paste", ".tiptap", "Revised ");
      await until("document.querySelector('.tiptap').innerText.includes('Revised')");
      await run("click", "发送");
      await until("fixture.deliveries().length === 1");
      const copy = (await read("fixture.deliveries()"))[0];
      assert.equal(copy.accountId, "demo");
      assert.deepEqual([copy.to, copy.cc, copy.bcc], [["zhixia@example.test"], ["cc@example.test"], ["bcc@example.test"]]);
      assert.equal(copy.attachments[0].stagedId, "staged-copy");
      assert.match(copy.textBody, /Revised/);
      assert.equal(copy.subject, "项目报价核对");

      await run("open", "compose", "zh-CN", {
        accountId: "inbox", mode: "new", subject: "Blocked", to: ["team@example.test"],
        cc: [], bcc: [], htmlBody: "<p>Body</p>", attachments: [],
      });
      await until("!!document.querySelector('.tiptap') && document.body.innerText.includes('仅收信')");
      assert.ok(await read("[...document.querySelectorAll('button')].some(b => b.textContent.trim().startsWith('发送') && b.disabled)"));
      for (const modifier of ["ctrlKey", "metaKey"]) {
        await read(`document.querySelector('.tiptap').dispatchEvent(new KeyboardEvent('keydown', {key:'Enter', ${modifier}:true, bubbles:true}))`);
      }
      await until("document.body.innerText.includes('此账号仅收信')");
      assert.deepEqual(await read("fixture.deliveries()"), []);

      await run("open", "account");
      await until("!!document.querySelector('[role=dialog]:focus-within')");
      assert.equal(await read("document.querySelector('[aria-label=关闭添加邮箱]').dataset.state"), "closed");
      await run("key", "[role=dialog]", "Escape");
      await until("!document.querySelector('[role=dialog]')");

      for (const protocol of ["imap", "pop3"]) {
        await run("open", "account");
        await run("click", "自定义邮箱");
        await until("!!document.querySelector('#waft-account-email')");
        await run("type", "#waft-account-email", "inbox@example.test");
        await run("type", "#waft-account-password", "synthetic");
        await run("type", "#waft-smtp-port", "99999");
        if (protocol === "pop3") await run("type", "#waft-imap-port", "99999");
        await run("select", "#waft-incoming-protocol", protocol);
        await run("type", "#waft-incoming-host", protocol + ".example.test");
        await read("document.querySelector('#waft-receive-only').click()");
        await until("!document.querySelector('#waft-smtp-port')");
        await run("type", "#waft-" + protocol + "-port", "0");
        await until("[...document.querySelectorAll('button')].some(b => b.textContent.trim() === '添加邮箱' && b.disabled)");
        await run("type", "#waft-" + protocol + "-port", protocol === "imap" ? "993" : "995");
        await run("click", "测试收信连接");
        await until("document.body.innerText.includes('Fixture incoming passed')");
        const config = (await read("fixture.accountsSubmitted()"))[0].args.serverConfig;
        assert.equal(config.receiveOnly, true);
        assert.equal(config.smtpHost, "");
        assert.equal(config.smtpPort, 0);
        assert.equal(config.imapPort, protocol === "imap" ? 993 : 0);
        assert.equal(config.pop3?.host ?? config.imapHost, protocol + ".example.test");
        await run("click", "添加邮箱");
        await until("fixture.accountsSubmitted().length === 2");
        assert.deepEqual((await read("fixture.accountsSubmitted()"))[1].args.req.serverConfig, config);
        await until("!document.querySelector('#waft-account-email')");
      }

      await run("open", "account");
      await run("click", "自定义邮箱");
      await until("!!document.querySelector('#waft-account-email')");
      await run("type", "#waft-account-email", "invalid");
      await run("type", "#waft-account-password", "synthetic");
      await until("!!document.getElementById('waft-email-error')");
      await run("type", "#waft-account-email", "demo@example.test");
      for (const port of ["imap", "smtp"]) {
        await run("type", "#waft-" + port + "-port", "99999");
        await until("!!document.querySelector('#waft-" + port + "-port-error')");
        assert.ok(await read("[...document.querySelectorAll('button')].filter(b=>/^(添加邮箱|测试收发连接)/.test(b.textContent.trim())).every(b=>b.disabled)"));
        await run("type", "#waft-" + port + "-port", "993");
      }
      await run("click", "测试收发连接");
      await until("document.body.innerText.includes('Fixture timeout')");
      assert.equal((await read("fixture.accountsSubmitted()"))[0].args.serverConfig.pop3, undefined);

      await run("select", "#waft-incoming-protocol", "pop3");
      await until("document.querySelector('#waft-pop3-port')?.value === '995'");
      await run("select", "#waft-incoming-security", "starttls");
      await until("document.querySelector('#waft-pop3-port')?.value === '110'");
      await run("select", "#waft-incoming-protocol", "imap");
      await until("document.querySelector('#waft-imap-port')?.value === '993'");
      await run("click", "探测");
      await until("document.body.innerText.includes('使用 POP3 继续')");
      await run("click", "使用 POP3 继续");
      await until("document.querySelector('#waft-incoming-protocol')?.value === 'pop3'");
      assert.deepEqual(await read("['#waft-incoming-host','#waft-pop3-port','#waft-incoming-security'].map(s=>document.querySelector(s).value)"), [
        "pop.example.test", "110", "starttls",
      ]);
      await run("type", "#waft-pop3-port", "99999");
      await until("!!document.querySelector('#waft-pop3-port-error')");
      await run("select", "#waft-incoming-security", "tls");
      await run("type", "#waft-pop3-port", "465");
      await run("click", "测试收发连接");
      await until("document.body.innerText.includes('这个端口提供的是 SMTP 发信服务，请填写 POP3 收信端口。')");
      assert.deepEqual((await read("fixture.accountsSubmitted()")).map((item) => item.command), [
        "test_imap_connection", "test_imap_connection",
      ]);
      await run("select", "#waft-incoming-security", "starttls");
      await run("type", "#waft-pop3-port", "110");
      const settings = { host: "pop.example.test", port: 110, security: "starttls" };
      await run("click", "测试收发连接");
      await until("document.body.innerText.includes('Fixture POP3 passed')");
      assert.deepEqual((await read("fixture.accountsSubmitted()"))[2].args.serverConfig.pop3, settings);
      await run("click", "添加邮箱");
      await until("fixture.accountsSubmitted().length === 4");
      const added = (await read("fixture.accountsSubmitted()"))[3];
      assert.equal(added.command, "add_password_account");
      assert.deepEqual(added.args.req.serverConfig.pop3, settings);
      await until("!document.querySelector('#waft-account-email')");

      await run("open", "account");
      await run("click", "自定义邮箱");
      await until("!!document.querySelector('#waft-account-email')");
      await run("type", "#waft-account-email", "demo@example.test");
      await run("click", "探测");
      await until("document.body.innerText.includes('使用 POP3 继续')");
      await run("click", "使用 POP3 继续");
      await until("document.querySelector('#waft-incoming-protocol')?.value === 'pop3'");
      await run("type", "#waft-account-password", "first-fixture-password");
      await run("type", "#waft-account-email", "demo@imap-only.example.test");
      await until("document.querySelector('#waft-incoming-host').value === ''");
      assert.equal(await read("document.querySelector('#waft-account-password').value"), "");
      await run("click", "测试收发连接");
      await run("click", "添加邮箱");
      assert.deepEqual(await read("fixture.accountsSubmitted()"), []);
      await run("click", "探测");
      await until("document.querySelector('#waft-incoming-host').value === 'imap.imap-only.example.test'");
      await run("type", "#waft-account-password", "second-fixture-password");
      await run("click", "添加邮箱");
      await until("fixture.accountsSubmitted().length === 1");
      const replaced = (await read("fixture.accountsSubmitted()"))[0].args.req.serverConfig;
      assert.equal(replaced.pop3, undefined);
      assert.equal(replaced.imapHost, "imap.imap-only.example.test");
      assert.equal(replaced.smtpHost, "smtp.imap-only.example.test");
      await until("!document.querySelector('#waft-account-email')");

      // A provider with its own domains: only the name is typed; the domain stays and can be changed.
      {
      await run("open", "account");
      await run("click", "QQ 邮箱");
      await until("!!document.querySelector('[data-address-domain]')");
      const qqHelp = await read("document.body.innerText");
      assert.match(qqHelp, /设置 → 账号与安全 → 安全设置/);
      assert.match(qqHelp, /收取选项.*全部邮件.*收取我的文件夹/);
      const field = "document.querySelector('#waft-account-email')";
      const domainShown = "document.querySelector('[data-address-domain]')?.textContent.trim()";
      const submitted = (index) => read("fixture.accountsSubmitted()[" + index + "].args.email");
      assert.equal(await read(domainShown), "@qq.com");
      assert.equal(await read(field + ".placeholder"), "用户名");
      await run("type", "#waft-account-email", "10001");
      await run("type", "#waft-account-password", "fixture");
      await screenshot(page, engine, "add-account-fixed-domain");
      await run("click", "测试收发连接");
      await until("fixture.accountsSubmitted().length === 1");
      assert.equal(await submitted(0), "10001@qq.com");
      await run("openMenu", "[data-address-domain]");
      await until("!!document.querySelector('[data-address-domain-menu]')");
      assert.deepEqual(await read("[...document.querySelectorAll('[data-address-domain-menu] [role=menuitem]')].map(x=>x.textContent.trim())"),
        ["@qq.com", "@foxmail.com", "@vip.qq.com", "其他域名…"]);
      await run("pickMenuItem", "@foxmail.com");
      await until(domainShown + " === '@foxmail.com' && !document.querySelector('[data-address-domain-menu]')");
      assert.equal(await read(field + ".value"), "10001");
      await until("document.activeElement === " + field);
      await run("click", "测试收发连接");
      await until("fixture.accountsSubmitted().length === 2");
      assert.equal(await submitted(1), "10001@foxmail.com");
      // A whole address pasted on one of its domains keeps the split.
      await run("type", "#waft-account-email", "lin@vip.qq.com");
      await until(domainShown + " === '@vip.qq.com' && " + field + ".value === 'lin'");
      // Any other domain is written out in full and kept as typed.
      await run("openMenu", "[data-address-domain]");
      await until("!!document.querySelector('[data-address-domain-menu]')");
      await run("pickMenuItem", "其他域名");
      await until("!document.querySelector('[data-address-domain]') && " + field + ".value === 'lin@'");
      await until("document.activeElement === " + field + " && !document.querySelector('[data-address-domain-menu]')");
      await run("type", "#waft-account-email", "lin@example.test");
      await read(field + ".blur(); void 0");
      assert.equal(await read(field + ".value"), "lin@example.test");
      await run("click", "测试收发连接");
      await until("fixture.accountsSubmitted().length === 3");
      assert.equal(await submitted(2), "lin@example.test");
      // Written back onto a QQ domain, the address splits again once the field is left.
      await run("type", "#waft-account-email", "lin@qq.com");
      await read(field + ".blur(); void 0");
      await until(domainShown + " === '@qq.com' && " + field + ".value === 'lin'");
      await run("click", "测试收发连接");
      await until("fixture.accountsSubmitted().length === 4");
      assert.equal(await submitted(3), "lin@qq.com");
      }

      await run("open", "snooze");
      await run("click", "稍后提醒");
      await until("document.body.innerText.includes('自定义提醒时间')");
      await run("click", "自定义提醒时间");
      await until("!!document.querySelector('dialog[open] input')");
      await run("type", "dialog input", "2000-01-01T12:00");
      await run("click", "设置提醒");
      await until("!!document.getElementById('snooze-time-error')");
      assert.deepEqual(await read("fixture.pickedTimes()"), []);
      await run("type", "dialog input", "2090-01-05T15:30");
      await run("click", "设置提醒");
      await until("!document.querySelector('dialog[open]')");
      assert.deepEqual(await read("fixture.pickedTimes()"), [await read("new Date(2090, 0, 5, 15, 30).getTime()")]);

      await t.test("testing a model key leaves sorting off and history requires its own action", async () => {
        await run("open", "decision");
        await until("!!document.querySelector('input[type=password]')");
        await run("paste", "input[type=password]", "synthetic-api-key");
        await until("fixture.decisionSaves().length === 1");
        assert.deepEqual(await read("fixture.decisionSaves()"), [false]);
        assert.deepEqual(await read("fixture.backfillActions()"), []);
        await until("document.querySelector('[data-decision-status]')?.textContent.includes('密钥已保存')");
        await read("document.querySelector('[role=switch]').click()");
        await until("fixture.decisionSaves().length === 2");
        assert.deepEqual(await read("fixture.decisionSaves()"), [false, true]);
        await until("[...document.querySelectorAll('button')].some(b => b.textContent.includes('开始补分拣') && !b.disabled)");
        await run("click", "开始补分拣");
        await until("document.body.innerText.includes('停止补分拣')");
        await run("click", "停止补分拣");
        await until("document.body.innerText.includes('开始补分拣')");
        assert.deepEqual(await read("fixture.backfillActions()"), [true, false]);
      });
      await t.test("a late initial read preserves the selected decision service and pending edits", async () => {
        await run("openDecisionLoading");
        await until("fixture.decisionReadPending()");
        await run("type", "#decision-model", "unsaved-model");
        await run("finishDecisionLoad");
        await until("fixture.decisionProvider() === 'jev'");
        assert.equal(await read("document.querySelector('#decision-model')?.value"), "unsaved-model");
        assert.deepEqual(await read("fixture.decisionSaves()"), []);

        await run("openDecisionLoading");
        await until("fixture.decisionReadPending()");
        await read("document.querySelector('[role=radio][data-service=custom]').click()");
        await until("fixture.decisionProvider() === 'custom' && !!document.querySelector('#decision-address')");
        await run("type", "#decision-model", "edited-model");
        await run("finishDecisionLoad");
        await delay(100);
        assert.equal(await read("fixture.decisionProvider()"), "custom");
        assert.equal(await read("document.querySelector('#decision-model')?.value"), "edited-model");
        assert.ok(await read("[...document.querySelectorAll('label')].some(l => l.textContent.trim() === '接口类型')"));
      });
    } finally {
      await browser.close();
    }
  });

  test(engine.name + ": AI polish is set up in the drawer, shows its writing, stops, and keeps links and bold", async (t) => {
    if (!engine.path) {
      if (process.env.WAFT_REQUIRE_BROWSER === "1") assert.fail(engine.missing);
      return t.skip(engine.missing);
    }
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      const read = (expression) => page.evaluate(expression);
      const run = (method, ...args) => read("fixture." + method + "(" + args.map(arg => JSON.stringify(arg)).join(",") + "); void 0");
      const until = async (expression) => {
        for (let attempt = 0; attempt < 140; attempt++) {
          if (await read(expression)) return;
          await delay(35);
        }
        assert.fail("Expected " + expression + "\n" + (await read("document.body.innerText")));
      };
      await read((await (bundle ??= buildTestBundle("mail-interactions.tsx", "fixture"))) + "\n;void 0");
      await run("openPolishFixture");
      await until("!!document.querySelector('.tiptap')?.textContent.includes('周五')");
      await run("click", "AI 润色整理");
      // No AI yet: setup is right where it was asked for.
      await until("!!document.querySelector('[data-ai-quick-setup]')");
      await run("type", "[data-ai-quick-setup] input[type=password]", "sk-fixture");
      await run("click", "连接");
      await until("[...document.querySelectorAll('button')].some(b => b.textContent.trim() === '润色优化')");
      assert.equal(await read("fixture.polishFixture().aiFixture.enabled"), true);

      await run("click", "润色优化");
      await until("document.querySelector('[data-ai-writing]')?.innerText.includes('请查看方案，')");
      await run("click", "停止");
      await until("fixture.polishFixture().aiCancelled.length === 1");
      await until("!document.querySelector('[data-ai-writing]')");
      assert.equal(await read("!!document.querySelector('[data-ai-preview], [data-ai-failure]')"), false);

      await run("click", "润色优化");
      await until("fixture.polishFixture().polishRequests.length === 2");
      await until("!!document.querySelector('[data-ai-writing]')");
      await run("finishPolish");
      await until("!!document.querySelector('[data-ai-preview]')");
      const preview = await read("document.querySelector('[data-ai-preview]').innerHTML");
      assert.ok(preview.includes('<a href="https://example.test/plan">方案</a>'), preview);
      assert.ok(preview.includes("<strong>周五</strong>"), preview);
      assert.ok(!preview.includes("<img") && !preview.includes("javascript:") && !preview.includes("onerror"), preview);
      const [sent] = await read("fixture.polishFixture().polishRequests");
      assert.ok(sent.draftHtml.includes('href="https://example.test/plan"') && sent.draftHtml.includes("<strong>周五</strong>"), sent.draftHtml);
      assert.equal(sent.draftText.includes("周五前回我"), true);

      await run("click", "采用替换");
      await until("document.querySelector('.tiptap').innerHTML.includes('https://example.test/plan')");
      const applied = await read("document.querySelector('.tiptap').innerHTML");
      assert.ok(applied.includes("<strong>周五</strong>") && applied.includes("方案</a>"), applied);
      assert.equal(await read("window.__polishRan"), undefined);
    } finally {
      await browser.close();
    }
  });

  test(engine.name + ": an AI reply is written again in the compose window and earlier versions stay at hand", async (t) => {
    if (!engine.path) {
      if (process.env.WAFT_REQUIRE_BROWSER === "1") assert.fail(engine.missing);
      return t.skip(engine.missing);
    }
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      await page.setViewport?.(720, 640);
      const read = (expression) => page.evaluate(expression);
      const run = (method, ...args) => read("fixture." + method + "(" + args.map(arg => JSON.stringify(arg)).join(",") + "); void 0");
      const until = async (expression) => {
        for (let attempt = 0; attempt < 140; attempt++) {
          if (await read(expression)) return;
          await delay(35);
        }
        assert.fail("Expected " + expression + "\n" + (await read("document.body.innerText")));
      };
      const bar = "document.querySelector('[data-ai-draft-bar]')";
      const editorText = "(document.querySelector('.tiptap')?.textContent ?? '')";
      const press = (label) => read("[...document.querySelectorAll('[data-ai-draft-bar] button')].find(b => " +
        "b.textContent.trim() === " + JSON.stringify(label) + " || b.getAttribute('aria-label') === " + JSON.stringify(label) + ").click(); void 0");
      const cssDir = new URL("../../dist/assets/", import.meta.url);
      const css = readdirSync(cssDir).filter((file) => file.endsWith(".css"))
        .map((file) => readFileSync(new URL(file, cssDir), "utf8")).join("\n");
      await read("document.head.appendChild(document.createElement('style')).textContent = " + JSON.stringify(css) + "; void 0");
      await read((await (bundle ??= buildTestBundle("mail-interactions.tsx", "fixture"))) + "\n;void 0");
      await run("openAiDraftFixture");
      await until(editorText + ".includes('逐项核对')");
      await until(bar + "?.dataset.state === 'idle'");
      assert.equal(await read("!!document.querySelector('[data-ai-draft-version]')"), false);
      await screenshot(page, engine, "b2-06-draft-bar");

      // Shorter: the editor rests while the new version is written over it.
      await press("更短");
      await until(bar + ".dataset.state === 'busy'");
      await until("document.querySelector('[data-ai-draft-writing]')?.innerText.includes('报价已核对')");
      assert.equal(await read("document.querySelector('.tiptap').getAttribute('contenteditable')"), "false");
      await screenshot(page, engine, "b2-07-draft-writing");
      const [first] = await read("fixture.redoFixture().redoRequests");
      assert.equal(first.revision, "shorter");
      assert.equal(first.threadId, "thread-orig-1");
      assert.ok(first.previousVersion.includes("报价单我已经逐项核对过了"), first.previousVersion);

      // Stopping keeps the draft as it was.
      await press("停止");
      await until("fixture.redoFixture().aiCancelled.length === 1");
      await until(bar + ".dataset.state === 'idle'");
      await until("!document.querySelector('[data-ai-draft-writing]')");
      assert.equal(await read(editorText + ".includes('逐项核对')"), true);
      assert.equal(await read("document.querySelector('.tiptap').getAttribute('contenteditable')"), "true");

      await press("更短");
      await until("fixture.redoFixture().redoRequests.length === 2");
      await run("finishRedo");
      await until(editorText + ".includes('报价已核对无误')");
      await until("document.querySelector('[data-ai-draft-version]')?.textContent === '2/2'");
      assert.equal(await read(editorText + ".includes('逐项核对')"), false);
      await screenshot(page, engine, "b2-08-draft-versions");

      // Back to the first version and forward again, each as it was.
      await press("上一版");
      await until(editorText + ".includes('逐项核对')");
      assert.equal(await read("document.querySelector('[data-ai-draft-version]').textContent"), "1/2");
      await press("下一版");
      await until(editorText + ".includes('报价已核对无误')");

      // Put away, the bar leaves the draft alone.
      await press("收起");
      await until("!" + bar);
      assert.equal(await read(editorText + ".includes('报价已核对无误')"), true);
    } finally {
      await browser.close();
    }
  });

  test(engine.name + ": a stopped sorting pass is explained in settings and can be retried", async (t) => {
    if (!engine.path) {
      if (process.env.WAFT_REQUIRE_BROWSER === "1") assert.fail(engine.missing);
      return t.skip(engine.missing);
    }
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      await page.setViewport?.(720, 900);
      const read = (expression) => page.evaluate(expression);
      const run = (method, ...args) => read("fixture." + method + "(" + args.map(arg => JSON.stringify(arg)).join(",") + "); void 0");
      const until = async (expression) => {
        for (let attempt = 0; attempt < 140; attempt++) {
          if (await read(expression)) return;
          await delay(35);
        }
        assert.fail("Expected " + expression + "\n" + (await read("document.body.innerText")));
      };
      const cssDir = new URL("../../dist/assets/", import.meta.url);
      const css = readdirSync(cssDir).filter((file) => file.endsWith(".css"))
        .map((file) => readFileSync(new URL(file, cssDir), "utf8")).join("\n");
      await read("document.head.appendChild(document.createElement('style')).textContent = " + JSON.stringify(css) + "; void 0");
      await read((await (bundle ??= buildTestBundle("mail-interactions.tsx", "fixture"))) + "\n;void 0");
      await run("openDecisionFailure");
      const failure = "document.querySelector('[data-decision-failure]')";
      await until(failure + "?.innerText.includes('决策模型拒绝了 API 密钥，请更新密钥')");
      await until("document.querySelector('[data-decision-status]')?.textContent.includes('分拣已暂停')");
      assert.equal(await read("document.querySelector('[data-decision-status]').dataset.decisionStatus"), "error");
      await screenshot(page, engine, "b2-09-sorting-paused");

      await read("[..." + failure + ".querySelectorAll('button')].find(b => b.textContent.includes('重试')).click(); void 0");
      await until("fixture.decisionRetries() === 1");
      await until(failure + "?.innerText.includes('重试中…')");
      await run("decisionRecovered", 3);
      await until("!" + failure);
      await until("/已就绪，.+ 分拣了 3 封新邮件/.test(document.querySelector('[data-decision-status]')?.textContent ?? '')");
      assert.equal(await read("document.querySelector('[data-decision-status]').dataset.decisionStatus"), "ready");
    } finally {
      await browser.close();
    }
  });

  test(engine.name + ": certificate errors stay readable and the connection test can be retried", async (t) => {
    if (!engine.path) {
      if (process.env.WAFT_REQUIRE_BROWSER === "1") assert.fail(engine.missing);
      return t.skip(engine.missing);
    }
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      const read = (expression) => page.evaluate(expression);
      const run = (method, ...args) => read("fixture." + method + "(" + args.map(arg => JSON.stringify(arg)).join(",") + "); void 0");
      const until = async (expression) => {
        for (let attempt = 0; attempt < 140; attempt++) {
          if (await read(expression)) return;
          await delay(35);
        }
        assert.fail("Expected " + expression + "\n" + (await read("document.body.innerText")));
      };

      const assets = new URL("../../dist/assets/", import.meta.url);
      const css = readdirSync(assets).filter(name => name.endsWith(".css"))
        .map(name => readFileSync(new URL(name, assets), "utf8")).join("\n");
      assert.ok(css.length > 10_000, "Use the built application stylesheet");
      await read("document.head.appendChild(document.createElement('style')).textContent = " + JSON.stringify(css) + "; void 0");
      await read((await (bundle ??= buildTestBundle("mail-interactions.tsx", "fixture"))) + "\n;void 0");
      await page.setViewport(740, 560);
      for (const [language, mailbox, action, message] of [
        ["zh-CN", "自定义邮箱", "测试收发连接", "无法验证 IMAP 服务器的证书。请检查网络或联系邮箱管理员。"],
        ["en", "Custom mailbox", "Test connections", "Couldn’t verify the IMAP server certificate. Check your network or contact your mail administrator."],
      ]) {
        await run("open", "account", language);
        await run("click", mailbox);
        await until("!!document.querySelector('#waft-account-email')");
        await run("type", "#waft-account-email", "certificate@example.test");
        await run("type", "#waft-account-password", "fixture");
        const canTest = "[...document.querySelectorAll('button')].some(b => !b.disabled && b.textContent.trim().startsWith(" + JSON.stringify(action) + "))";
        await until(canTest);
        await run("click", action);
        const result = "[...document.querySelectorAll('span')].find(s => s.textContent === " + JSON.stringify(message) + ")";
        await until("(() => {const s = " + result + "; return s?.clientWidth > 0 && s.scrollWidth <= s.clientWidth; })()");
        assert.equal(await read("document.querySelector('#waft-account-email').value"), "certificate@example.test");
        await until(canTest);
        await run("click", action);
        await until("fixture.accountsSubmitted().length === 2 && !!" + result);
        assert.deepEqual((await read("fixture.accountsSubmitted()")).map(item => item.command), [
          "test_imap_connection", "test_imap_connection",
        ]);
      }
    } finally {
      await browser.close();
    }
  });

  test(engine.name + ": reply quote collapses by default, strips remote images, avoids false attachment warnings, and round-trips saved drafts", async (t) => {
    if (!engine.path) {
      if (process.env.WAFT_REQUIRE_BROWSER === "1") assert.fail(engine.missing);
      return t.skip(engine.missing);
    }
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      const read = (expression) => page.evaluate(expression);
      const run = (method, ...args) => read("fixture." + method + "(" + args.map(arg => JSON.stringify(arg)).join(",") + "); void 0");
      const until = async (expression) => {
        for (let attempt = 0; attempt < 120; attempt++) {
          if (await read(expression)) return;
          await delay(35);
        }
        assert.fail("Expected " + expression + "\n" + (await read("document.body.innerText")));
      };

      await read((await (bundle ??= buildTestBundle("mail-interactions.tsx", "fixture"))) + "\n;void 0");
      await run("openReplyFixture", "zh-CN");
      await until("!!document.querySelector('[data-reply-quote]') && !!document.querySelector('.tiptap')");
      assert.equal(await read("!!document.querySelector('[data-reply-quote-body]')"), false);

      await run("click", "展开引用原文");
      await until("!!document.querySelector('[data-reply-quote-body]')");
      const quoteBody = await read("document.querySelector('[data-reply-quote-body]').innerText");
      assert.ok(quoteBody.includes("林知夏 <zhixia@example.test>"), quoteBody);
      assert.ok(quoteBody.includes("请查阅附件中的报价单。"), quoteBody);
      assert.equal(await read("document.querySelectorAll('[data-reply-quote-body] img').length"), 0);

      await run("paste", ".tiptap", "收到，我们明天对齐。");
      await until("document.querySelector('.tiptap').innerText.includes('收到，我们明天对齐。')");
      await run("click", "发送");
      await until("fixture.deliveries().length === 1");
      assert.equal(await read("!!document.querySelector('dialog[open]')"), false);

      const sent = (await read("fixture.deliveries()"))[0];
      assert.ok(sent.htmlBody.includes("收到，我们明天对齐。"));
      assert.ok(sent.htmlBody.includes('data-waftmail-reply-quote="1"'));
      assert.ok(sent.htmlBody.includes('<blockquote type="cite" data-waftmail-quote-body="1"'));
      assert.ok(sent.textBody.includes("收到，我们明天对齐。"));
      assert.ok(sent.textBody.includes("> 请查阅附件中的报价单。"));

      await run("reopenReplyDraftHtml", sent.htmlBody, "zh-CN");
      await until("!!document.querySelector('[data-reply-quote]') && document.querySelector('.tiptap')?.innerText.includes('收到，我们明天对齐。')");
      assert.equal(await read("document.querySelector('.tiptap').innerText.includes('报价单')"), false);

      await run("click", "移入正文编辑");
      await until("!document.querySelector('[data-reply-quote]') && !!document.querySelector('.tiptap blockquote')");
      const inlineText = await read("document.querySelector('.tiptap blockquote').innerText");
      assert.ok(inlineText.includes("项目 · 价格"), inlineText);

      await run("openReplyFixture", "zh-CN");
      await until("!!document.querySelector('[data-reply-quote]')");
      await run("click", "移除引用");
      await until("!document.querySelector('[data-reply-quote]')");
      await run("paste", ".tiptap", "收到。");
      await until("document.querySelector('.tiptap').innerText.includes('收到。')");
      await run("click", "发送");
      await until("fixture.deliveries().length === 1");
      const withoutQuote = (await read("fixture.deliveries()"))[0];
      assert.equal(withoutQuote.htmlBody.includes("data-waftmail-reply-quote"), false);
      assert.equal(withoutQuote.textBody.includes("请查阅附件中的报价单"), false);
    } finally {
      await browser.close();
    }
  });

  test(engine.name + ": continuing a saved draft puts the caret at the end and keeps reply focus at the start", async (t) => {
    if (!engine.path) {
      if (process.env.WAFT_REQUIRE_BROWSER === "1") assert.fail(engine.missing);
      return t.skip(engine.missing);
    }
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      const read = (expression) => page.evaluate(expression);
      const run = (method, ...args) => read("fixture." + method + "(" + args.map(arg => JSON.stringify(arg)).join(",") + "); void 0");
      const until = async (expression) => {
        for (let attempt = 0; attempt < 120; attempt++) {
          if (await read(expression)) return;
          await delay(35);
        }
        assert.fail("Expected " + expression);
      };
      await read((await (bundle ??= buildTestBundle("mail-interactions.tsx", "fixture"))) + "\n;void 0");

      const caretPosition = "(() => {\n        const editor = document.querySelector('.tiptap');\n        const selection = window.getSelection();\n        if (!editor || !selection?.anchorNode || !editor.contains(selection.anchorNode)) return -1;\n        const range = document.createRange();\n        range.selectNodeContents(editor);\n        range.setEnd(selection.anchorNode, selection.anchorOffset);\n        return range.toString().length;\n      })()";
      const body = "Saved draft body";
      await run("open", "compose", "zh-CN", {
        accountId: "demo", mode: "new", to: [], cc: [], bcc: [],
        subject: "Continue draft", htmlBody: `<p>${body}</p>`, attachments: [], draftId: "draft:continue",
        startAtEnd: true,
      });
      await until(`${caretPosition} === ${body.length}`);

      await run("open", "compose", "zh-CN", {
        accountId: "demo", mode: "new", to: ["recipient@example.test"], cc: [], bcc: [],
        subject: "Continue addressed draft", htmlBody: `<p>${body}</p>`, attachments: [], draftId: "draft:continue-addressed",
        startAtEnd: true,
      });
      await until(`${caretPosition} === ${body.length}`);

      await run("openReplyFixture", "zh-CN");
      await until(`${caretPosition} === 0`);
    } finally {
      await browser.close();
    }
  });
}
