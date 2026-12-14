import assert from "node:assert/strict";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { buildTestBundle, findChromium, launchChromium } from "./engines.mjs";

test("community feedback in the full desktop UI", async (t) => {
  const executable = findChromium();
  if (!executable && process.env.WAFT_REQUIRE_BROWSER !== "1") return t.skip("Chromium is unavailable");
  assert.ok(executable, "Chromium must be installed");
  const browser = await launchChromium(executable);
  try {
    const page = await browser.openPage();
    await page.startErrorCapture();
    await page.setViewport(1280, 820);
    const read = (expr) => page.evaluate(expr);
    const run = (method, ...args) => read("community." + method + "(" + args.map((arg) => JSON.stringify(arg)).join(",") + "); void 0");
    const until = async (expr) => {
      for (let i = 0; i < 160; i++) {
        if (await read(expr)) return;
        await delay(35);
      }
      assert.fail("Expected " + expr + "\n" + (await read("document.body.innerText")).slice(0, 1000)
        + "\n" + page.getApplicationErrors().join("\n").slice(0, 1400));
    };
    const screenshot = async (name) => {
      const directory = process.env.WAFT_VISUAL_DIRECTORY;
      if (!directory) return;
      await delay(300);
      mkdirSync(directory, { recursive: true });
      writeFileSync(path.join(directory, name + ".png"), await page.screenshot());
    };
    const cssDir = new URL("../../dist/assets/", import.meta.url);
    const css = readdirSync(cssDir).filter((file) => file.endsWith(".css"))
      .map((file) => readFileSync(new URL(file, cssDir), "utf8")).join("\n");
    assert.ok(css.length > 10_000, "Use the built application stylesheet");
    await read("document.head.appendChild(document.createElement('style')).textContent = " + JSON.stringify(css) + "; void 0");
    await read((await buildTestBundle("community-feedback.tsx", "community")) + "\n;void 0");
    await run("mount");
    await until("document.body.innerText.includes('供应商合同确认') && !!document.querySelector('details[data-folder-owner=work]')");
    await read("document.querySelector('details[data-folder-owner=work]').parentElement.querySelector('summary').click(); void 0");
    await read("document.querySelector('details[data-folder-owner=work] summary').click(); void 0");
    assert.equal(await read("document.title"), "WaftMail community QA");
    const label = (id) => "[data-drop-folder=label-" + id + "]";
    assert.ok(await read("parseFloat(getComputedStyle(document.querySelector('" + label(1) + "')).paddingLeft) > parseFloat(getComputedStyle(document.querySelector('" + label(0) + "')).paddingLeft)"));
    await run("click", "收起 官方邮件");
    await until("!document.querySelector('" + label(1) + "') && !!document.querySelector('" + label(0) + "')");
    await run("click", "展开 官方邮件");
    await until("!!document.querySelector('" + label(1) + "')");

    await run("openAccounts");
    await until("!!document.querySelector('[aria-label=编辑邮箱]')");
    await run("click", "编辑邮箱");
    await until("[...document.querySelectorAll('label')].some(x => x.textContent.trim() === '邮箱别名')");
    await run("edit", "邮箱别名", "项目邮箱");
    await run("edit", "邮箱分组", "工作项目");
    await screenshot("mailbox-settings");
    await run("click", "保存资料");
    await until("community.state().settings.accountOrganization.work.alias === '项目邮箱' && !document.body.innerText.includes('保存资料')");
    assert.deepEqual(await read("community.state().profileUpdates"), []);
    await run("clearToasts");
    await run("click", "关闭设置");
    await until("!document.querySelector('[role=dialog]')");

    await read("document.querySelector('[data-tour=sidebar] button[aria-haspopup=dialog]').click(); void 0");
    await until("!![...document.querySelectorAll('[role=dialog]')].find(x => x.innerText.includes('工作项目') && x.innerText.includes('私人邮箱'))");
    await screenshot("mailbox-groups");
    await read("[...document.querySelectorAll('[role=dialog] button')].find(x=>x.innerText.includes('team@example.test')).click(); void 0");
    await until("!document.querySelector('[role=dialog]')");
    await screenshot("gmail-label-tree");
    await until("document.querySelector('[data-tour=sidebar] button[aria-label=待办事项]')?.textContent.trim() === '待办事项'");
    await run("click", "待办事项", "[data-tour=sidebar]");
    await until("document.querySelector('[data-mail-todos] h1')?.textContent === '待办事项' && document.body.innerText.includes('暂无待办')");
    assert.ok(await read("!document.querySelector('[role=dialog]') && document.querySelector('[data-tour=sidebar] button[aria-label=待办事项]').getAttribute('aria-current') === 'page'"));
    assert.ok(!await read("document.querySelector('[data-mail-todos]').innerText.includes('扫描近')"));
    assert.deepEqual(await read("community.state().requests"), []);

    await run("click", "配置自动提取", "[data-mail-todos]");
    await until("[...document.querySelectorAll('label')].some(label => label.textContent === '待办扫描范围')");
    assert.equal(await read("community.state().settings.autoExtractTodos"), false);
    assert.equal(await read("community.state().settings.todoScanHours"), 48);
    await run("choose", "待办扫描范围", "168");
    await until("community.state().settings.todoScanHours === 168");
    await run("toggle", "自动提取待办事项");
    await until("community.state().settings.autoExtractTodos");
    await screenshot("mail-todos-settings");
    // The to-do shortcut lands on its own page under AI, where the user's own rules are kept.
    const aiPage = "document.querySelector('[data-ai-page]')?.dataset.aiPage";
    assert.equal(await read(aiPage), "todos");
    assert.equal(await read("community.state().settings.todoRules"), "");
    await run("writeTodoRules", "只提取需要我回复的事");
    await until("community.state().settings.todoRules === '只提取需要我回复的事'");
    await run("clickRuleExample", "会议邀请也算一项待办");
    await until("community.state().settings.todoRules === '只提取需要我回复的事\\n会议邀请也算一项待办'");
    assert.equal(await read("document.querySelector('[data-todo-rules]').value"), "只提取需要我回复的事\n会议邀请也算一项待办");
    await run("clickRuleExample", "会议邀请也算一项待办");
    await until("community.state().settings.todoRules === '只提取需要我回复的事'");
    await run("clickRuleExample", "忽略营销、订阅和系统通知");
    await until("community.state().settings.todoRules === '只提取需要我回复的事\\n忽略营销、订阅和系统通知'");
    assert.ok(await read("[...document.querySelectorAll('[data-todo-rule-example][aria-pressed=true]')].map(x=>x.textContent.trim()).join() === '忽略营销、订阅和系统通知'"));
    await screenshot("ai-todo-rules");
    // Back on the AI page, each feature is one row that says how it is set.
    const press = (selector, detail) => read("document.querySelector(" + JSON.stringify(selector)
      + ").dispatchEvent(new MouseEvent('click',{bubbles:true,cancelable:true,detail:" + detail + "})); void 0");
    await press("[data-settings-back]", 1);
    await until(aiPage + " === 'main' && !!document.querySelector('[data-ai-feature=todos]')");
    assert.ok(!await read("document.activeElement?.matches('[data-ai-feature]')"), "A pointer click leaves focus alone");
    assert.equal(await read("document.querySelector('[data-ai-feature=todos]').innerText.replace(/\\s+/g,' ').trim()"),
      "待办提取 自动提取近 7 天的来信 · 已自定义规则");
    assert.match(await read("document.querySelector('[data-ai-feature=reply]').innerText"), /\d+ 个快捷回复 · 默认语气：/);
    assert.ok(!await read("[...document.querySelectorAll('label')].some(label => label.textContent === '待办扫描范围')"));
    assert.ok(!await read("document.querySelector('[role=dialog]').innerText.includes('每次回复都遵守')"));
    await read("document.querySelector('[data-ai-feature=todos]').scrollIntoView({block:'center'}); void 0");
    await screenshot("ai-features");
    // From the keyboard, focus follows: onto the back button, then back onto the row.
    await press("[data-ai-feature=reply]", 0);
    await until(aiPage + " === 'reply' && document.querySelector('[role=dialog]').innerText.includes('每次回复都遵守')");
    assert.ok(await read("document.activeElement?.matches('[data-settings-back]')"));
    await press("[data-settings-back]", 0);
    await until(aiPage + " === 'main'");
    assert.ok(await read("document.activeElement?.matches('[data-ai-feature=reply]')"));
    // Changing the section leaves the feature page; the reply popover's shortcut opens the reply page.
    await read("document.querySelector('[data-ai-feature=todos]').click(); void 0");
    await until(aiPage + " === 'todos'");
    await run("click", "翻译");
    await until("!document.querySelector('[data-ai-page]')");
    await run("click", "AI 与安全");
    await until(aiPage + " === 'main'");
    await run("click", "关闭设置");
    await until("!document.querySelector('[role=dialog]')");
    await run("openAiReplySettings");
    await until(aiPage + " === 'reply'");
    await run("click", "关闭设置");
    await until("!document.querySelector('[role=dialog]')");

    await run("deliverBackgroundTodos");
    const listText = "document.querySelector('[data-mail-todos]')?.innerText";
    await until(listText + "?.includes('确认合同的交付日期') && " + listText + "?.includes('提交项目评审反馈')");
    assert.deepEqual(await read("community.state().requests"), []);
    assert.ok(await read("document.querySelector('[data-tour=reader]').innerText.includes('选择一项待办查看原邮件')"));
    await run("clickTodo", "确认合同的交付日期");
    await until("community.state().selected === 'thread-0' && !!document.querySelector('[data-message-id=message-0] button[aria-expanded=true]')");
    assert.equal(await read("community.state().todo.messageId"), "message-0");
    assert.ok(await read("document.querySelector('[data-message-id=message-0-follow-up] button[aria-expanded=false]') !== null"));
    assert.ok(await read("(()=>{const n=document.querySelector('[data-tour=sidebar]').getBoundingClientRect(),l=document.querySelector('[data-mail-todos]').getBoundingClientRect(),r=document.querySelector('[data-tour=reader]').getBoundingClientRect();return n.right<=l.left+1 && l.right<=r.left+1 && r.right<=innerWidth})()"));
    await screenshot("mail-todos-light");

    await run("clickTodo", "提交项目评审反馈");
    await until("community.state().selected === 'thread-1' && !!document.querySelector('[data-message-id=message-1]')");
    await read("window.dispatchEvent(new KeyboardEvent('keydown',{key:'j',bubbles:true})); void 0");
    assert.equal(await read("community.state().selected"), "thread-1");
    await run("click", "完成 确认合同的交付日期", "[data-mail-todos]");
    await until("!" + listText + "?.includes('确认合同的交付日期')");
    await run("click", "已完成", "[data-mail-todos]");
    await until(listText + "?.includes('确认合同的交付日期')");
    await run("click", "重新打开 确认合同的交付日期", "[data-mail-todos]");
    await run("click", "待处理", "[data-mail-todos]");
    await until(listText + "?.includes('确认合同的交付日期')");

    const openAccountPicker = () => read("document.querySelector('[data-tour=sidebar] button[aria-haspopup=dialog]').click(); void 0");
    const pickMailbox = (email) => read("[...document.querySelectorAll('[role=dialog] button')].find(x=>x.innerText.includes(" + JSON.stringify(email) + ")).click(); void 0");
    await openAccountPicker();
    await until("!![...document.querySelectorAll('[role=dialog] button')].find(x=>x.innerText.includes('personal@example.test'))");
    await pickMailbox("personal@example.test");
    await until(listText + "?.includes('私人邮箱') && " + listText + "?.includes('暂无待办')");
    assert.equal(await read("community.state().selected"), null);
    await openAccountPicker();
    await until("!![...document.querySelectorAll('[role=dialog] button')].find(x=>x.innerText.includes('team@example.test'))");
    await pickMailbox("team@example.test");
    await until(listText + "?.includes('确认合同的交付日期')");
    await run("clickTodo", "提交项目评审反馈");
    await until("community.state().selected === 'thread-1'");

    const openReaderMenu = () => read("document.querySelector('[data-tour=reader] [aria-label=更多操作]').dispatchEvent(new KeyboardEvent('keydown', {key:'Enter',bubbles:true,cancelable:true})); void 0");
    const openMenu = "[role=menu][data-state=open]";
    const moveTrigger = openMenu + " [role=menuitem][aria-haspopup=menu]";
    const verifyReaderMenu = async (theme) => {
      await read("document.querySelector('[data-tour=reader] [aria-label=更多操作]').dispatchEvent(new PointerEvent('pointerdown',{pointerType:'mouse',button:0,bubbles:true,cancelable:true})); void 0");
      await until("!!document.querySelector('" + moveTrigger + "')");
      await read("(()=>{const item=document.querySelector('" + moveTrigger + "');"
        + "item.dispatchEvent(new PointerEvent('pointerdown',{pointerType:'mouse',bubbles:true,button:0}));"
        + "item.click();})()");
      await until("document.querySelectorAll('" + openMenu + "').length === 2 && !!document.querySelector('" + moveTrigger + "[aria-expanded=true]')");
      await screenshot("reader-move-menu-" + theme);
      // Check both Radix states together even when headless Chromium gives focus to the submenu.
      const appearance = await read("(()=>{"
        + "const reference=document.createElement('span');"
        + "reference.style.cssText='display:none;background:var(--waftmail-surface-elevated);color:var(--waftmail-ink)';"
        + "document.body.appendChild(reference);"
        + "const expected={surface:getComputedStyle(reference).backgroundColor,ink:getComputedStyle(reference).color};"
        + "reference.remove();"
        + "const item=document.querySelector('" + moveTrigger + "').cloneNode(false);"
        + "item.removeAttribute('id');item.style.display='none';item.setAttribute('data-highlighted','');"
        + "document.body.appendChild(item);const trigger=getComputedStyle(item).color;item.remove();"
        + "return {expected,surfaces:[...document.querySelectorAll('" + openMenu + "')].map(menu=>getComputedStyle(menu).backgroundColor),trigger};"
        + "})()");
      assert.deepEqual({ surfaces: appearance.surfaces, trigger: appearance.trigger },
        { surfaces: [appearance.expected.surface, appearance.expected.surface], trigger: appearance.expected.ink }, theme);
      await read("document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true})); void 0");
      await until("!document.querySelector('" + openMenu + "')");
    };

    await verifyReaderMenu("light");
    await page.setViewport(740, 560);
    await run("darkMode");
    await until("document.documentElement.classList.contains('dark') && !!document.querySelector('[data-tour=reader] button[aria-label=返回列表]')");
    await run("click", "返回列表", "[data-tour=reader]");
    await until("document.querySelector('[data-mail-todos]') && " + listText + "?.includes('确认合同的交付日期')");
    assert.ok(await read("(()=>{const r=document.querySelector('[data-mail-todos]').getBoundingClientRect();return r.left>=0 && r.right<=innerWidth && r.top>=0 && r.bottom<=innerHeight})()"));
    await screenshot("mail-todos-dark-740");
    await run("clickTodo", "确认合同的交付日期");
    await until("community.state().selected === 'thread-0' && !!document.querySelector('[data-tour=reader] [aria-label=更多操作]')");
    await screenshot("mail-todos-source-740");
    await verifyReaderMenu("dark");
    await openReaderMenu();
    await until("[...document.querySelectorAll('[role=menuitem]')].some(x => x.innerText === '提取待办')");
    await read("[...document.querySelectorAll('[role=menuitem]')].find(x => x.innerText === '提取待办').click(); void 0");
    await until("community.state().requests.length === 1 && !document.body.innerText.includes('正在提取…')");
    assert.deepEqual(await read("community.state().requests[0]"), { accountId: "work", messageId: "message-0" });
    assert.ok(!await read("document.querySelector('[role=dialog]')"));

    await run("clearToasts");
    await page.setViewport(1280, 820);
    await run("returnFromNotificationSettings", "notDetermined");
    await run("startWelcomeTour");
    await until("!!document.querySelector('[data-tour-card]') && document.body.innerText.includes('允许通知')");
    assert.deepEqual(await read("community.notificationActions"), []);
    await screenshot("first-use-notifications");
    await run("click", "允许通知", "[data-tour-card]");
    await until("document.querySelector('[data-tour-card]').innerText.includes('系统已关闭 Waft 的通知')");
    await run("click", "打开系统通知设置", "[data-tour-card]");
    assert.deepEqual(await read("community.notificationActions"), ["request", "settings"]);
    await run("click", "跳过引导", "[data-tour-card]");
    await until("!document.querySelector('[data-tour-card]')");
    await page.setViewport(740, 560);
    await run("openGeneral");
    await until("document.querySelector('[role=dialog]')?.innerText.includes('系统已关闭 Waft 的通知')");
    await screenshot("system-notifications-denied-narrow");
    await run("click", "打开系统通知设置", "[role=dialog]");
    await run("returnFromNotificationSettings", "noSound");
    await until("document.body.innerText.includes('系统已关闭通知声音')");
    await run("returnFromNotificationSettings", "allowed");
    await until("document.body.innerText.includes('系统已允许 Waft 发送通知')");
    assert.deepEqual(await read("community.notificationActions"), ["request", "settings", "settings"]);
    await run("click", "关闭设置");
    await until("!document.querySelector('[role=dialog]')");
    await page.setViewport(1280, 820);

    await run("compose");
    await until("!!document.querySelector('.tiptap')");
    await run("pastePlain", "正常粘贴的正文");
    await until("document.querySelector('.tiptap').innerText.includes('正常粘贴的正文')");
    await run("pasteScreenshot");
    await until("document.body.innerText.includes('截图.png') && community.stagedImages().length === 1");
    await screenshot("compose-paste-image");
    const before = await read("document.querySelector('.tiptap').innerHTML");
    for (const action of ["paste", "drop"]) {
      const handled = await read(`(() => {
        const data = new DataTransfer();
        data.items.add(new File(["PDF"], "${action} 报告.pdf", {type:"application/pdf"}));
        data.items.add(new File(["DOCX"], "${action} 计划.docx"));
        data.setData("text/plain", "C:\\\\chat\\\\private.docx");
        const options = {bubbles:true, cancelable:true, clipboardData:data, dataTransfer:data};
        const editor = document.querySelector(".tiptap");
        return !editor.dispatchEvent("${action}" === "paste"
          ? new ClipboardEvent("paste", options) : new DragEvent("drop", options));
      })()`);
      assert.ok(handled, action + " should attach the files and suppress path text");
      await until(`document.body.innerText.includes('${action} 计划.docx')`);
      assert.equal(await read("document.querySelector('.tiptap').innerHTML"), before);
    }
    assert.deepEqual(await read("community.stagedImages().slice(1).map(value => atob(value))"), ["PDF", "DOCX", "PDF", "DOCX"]);
    await page.setViewport(520, 420);
    await screenshot("compose-documents-narrow");
    assert.deepEqual(page.getApplicationErrors(), []);
  } finally {
    await browser.close();
  }
});
