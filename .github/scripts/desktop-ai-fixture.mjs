import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { startAiService } from "./desktop-ai-service.mjs";

// The installed app with the sample mailbox, in Simplified Chinese, against a pretend AI
// service on this machine. Everything is done through the interface the way a person would:
//  - adding a QQ mailbox keeps the address suffix fixed (#84);
//  - AI is set up where it was asked for, a refused request explains itself and offers the fix,
//    a reply is written as it arrives, can be stopped, and can answer everyone;
//  - in the compose window, the AI draft is made shorter, earlier versions stay at hand, and
//    polishing shows its writing before it is applied;
//  - the decision model sorts the inbox: replies awaited are marked, and a category and the
//    mark can be changed by hand;
//  - the AI settings open one feature at a time, a to-do rule is sent with extraction, a
//    message read again adds nothing twice, and to-dos can be renamed and added by hand.
//
// `composeWindow()` reaches the compose window's page ({ evaluate, capture?, done }) or returns
// null where the platform's automation cannot.
export async function checkInstalledAi({ evaluate, waitFor, capture, composeWindow, platform }) {
  const q = JSON.stringify;
  const until = (js, name, seconds = 30) => waitFor(() => evaluate(js), Boolean, name, seconds);
  const all = (selector) => "[...document.querySelectorAll(" + q(selector) + ")]";
  const withText = (selector, text) => all(selector) + ".find((n) => n.textContent.trim() === " + q(text) + ")";
  const clickNode = async (node, name) => {
    await until("!!(" + node + ")", "Find " + name);
    await evaluate("(" + node + ").click(), true");
  };
  const press = (selector, text) => clickNode(withText(selector, text), text);
  const setValue = (node, value) => evaluate(`(() => {
    const field = ${node};
    if (!field) return false;
    field.focus();
    const kind = field instanceof HTMLTextAreaElement ? HTMLTextAreaElement
      : field instanceof HTMLSelectElement ? HTMLSelectElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(kind.prototype, "value").set.call(field, ${q(value)});
    field.dispatchEvent(new Event(field instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
    return field.value === ${q(value)};
  })()`);
  const type = async (node, value, name) => {
    await until("!!(" + node + ")", "Find " + name);
    assert.ok(await setValue(node, value), "Could not type into " + name);
  };
  const key = (node, name) => evaluate("(" + node + ").dispatchEvent(new KeyboardEvent('keydown', "
    + "{ key: " + q(name) + ", bubbles: true, cancelable: true })), true");
  const one = (selector) => "document.querySelector(" + q(selector) + ")";
  const text = (selector) => evaluate("(" + one(selector) + "?.innerText ?? '').trim()");
  const row = (subject) => all("[data-tour=list] [data-thread-id]") + ".find((n) => n.textContent.includes(" + q(subject) + "))";
  const openRow = async (subject) => {
    await clickNode("(" + row(subject) + ")?.querySelector('[role=button]') ?? " + row(subject), "the message " + subject);
    await until("!!document.querySelector('[data-tour=reader] article') && "
      + all("[data-tour=reader] h2") + ".some((n) => n.textContent.includes(" + q(subject) + "))",
    "Open " + subject + " in the reader");
  };
  const toast = (words) => until(all("[data-sonner-toast]") + ".some((n) => n.innerText.includes(" + q(words) + "))",
    "Show the notice " + words);
  const openSettings = async (section) => {
    if (!(await evaluate("!!document.querySelector('button[aria-label=关闭设置]')"))) {
      await clickNode(one("button[aria-label=设置]"), "Settings");
    }
    await press("[role=dialog] button", section);
  };
  const closeSettings = async () => {
    await clickNode(one("button[aria-label=关闭设置]"), "Close settings");
    await until("!document.querySelector('[role=dialog]')", "Close the settings");
  };
  const roadmap = "Q4 产品路线图与设计走查";

  assert.equal(await evaluate("document.documentElement.lang"), "zh-CN");
  const service = await startAiService();
  try {
    // 1. #84: a QQ mailbox takes only the name; the domain stays put and can be changed.
    if (await evaluate("!!document.querySelector('[data-tour=add-account]')")) {
      await clickNode(one("[data-tour=add-account]"), "Add mailbox");
    } else { // The sidebar is folded to a rail: the account menu has the same entry.
      await clickNode(one("[data-tour=sidebar] button[aria-haspopup=dialog]"), "the account menu");
      await press("button", "添加邮箱账号…");
    }
    await clickNode(all("[role=dialog] button") + ".find((b) => b.textContent.includes('QQ 邮箱'))", "QQ Mail");
    await until(one("[data-address-domain]") + "?.textContent.trim() === '@qq.com'", "Show the fixed @qq.com suffix");
    const field = one("#waft-account-email");
    assert.equal(await evaluate(field + ".placeholder"), "用户名");
    await type(field, "waft.qa", "the user name");
    await capture("84-fixed-suffix");
    await evaluate(one("[data-address-domain]") + ".focus(), true");
    await key(one("[data-address-domain]"), "Enter");
    await until("!!" + one("[data-address-domain-menu]"), "Open the address suffix menu");
    assert.deepEqual(await evaluate(all("[data-address-domain-menu] [role=menuitem]") + ".map((n) => n.textContent.trim())"),
      ["@qq.com", "@foxmail.com", "@vip.qq.com", "其他域名…"]);
    await press("[data-address-domain-menu] [role=menuitem]", "@foxmail.com");
    await until(one("[data-address-domain]") + "?.textContent.trim() === '@foxmail.com' && " + field + ".value === 'waft.qa'",
      "Switch to @foxmail.com and keep the name");
    // The field splits it as it is typed, so it then holds only the name.
    await setValue(field, "lin@vip.qq.com");
    await until(one("[data-address-domain]") + "?.textContent.trim() === '@vip.qq.com' && " + field + ".value === 'lin'",
      "Split a pasted QQ address into name and suffix");
    await evaluate(one("[data-address-domain]") + ".focus(), true");
    await key(one("[data-address-domain]"), "Enter");
    await clickNode(all("[data-address-domain-menu] [role=menuitem]") + ".find((n) => n.textContent.includes('其他域名'))", "Other domain");
    await until("!document.querySelector('[data-address-domain]') && " + field + ".value === 'lin@'",
      "Write out a whole address on another domain");
    await clickNode(one("button[aria-label=关闭添加邮箱]"), "Close add mailbox");
    await until("!document.querySelector('#waft-account-email')", "Close add mailbox");
    assert.equal((await evaluate("window.__TAURI_INTERNALS__.invoke('list_accounts')")).length, 1);
    console.log("REAL_APP_FIXED_SUFFIX: a QQ mailbox took only the name, kept @qq.com, switched suffix, split a pasted address and allowed another domain.");

    // 2. AI is set up where it was asked for, against the pretend service.
    await openRow(roadmap);
    const aiButton = one("button[aria-label='AI 智能回复']");
    await clickNode(aiButton, "AI reply");
    await until("!!" + one("[data-ai-quick-setup]"), "Offer AI setup in the reply popover");
    await capture("ai-1-setup-in-place");
    await setValue(one("select[aria-label='AI 服务']"), "custom");
    await type(one("input[aria-label='API 基础地址']"), service.url, "the AI address");
    await type(one("input[aria-label='模型名称']"), service.model, "the AI model");
    await evaluate(one("[data-ai-quick-setup] form") + ".requestSubmit(), true");
    const prompt = one("input[placeholder='输入你的回复要点…']");
    await until("!!" + prompt + " && !document.querySelector('[data-ai-quick-setup]')", "Finish AI setup in place", 45);
    assert.ok(service.of("probe").length >= 1, "Setup did not test the service");
    const saved = await evaluate("window.__TAURI_INTERNALS__.invoke('get_ai_config')");
    assert.equal(saved.enabled, true);
    assert.equal(saved.baseUrl, service.url);
    console.log("REAL_APP_AI_SETUP_IN_PLACE: AI was set up inside the reply popover and the connection was tested before saving.");

    // 3. A refused request is explained in plain words, with the fix offered in place.
    service.failNext("reply", "model");
    await type(prompt, "同意预算", "the reply points");
    await evaluate(prompt + ".form.requestSubmit(), true");
    await until("!!" + one("[data-ai-failure]"), "Explain the refused request", 45);
    const refusal = await evaluate(`(() => {
      const node = ${one("[data-ai-failure]")};
      return { kind: node.dataset.aiFailure, text: node.innerText.trim(), detail: node.title,
        actions: [...node.querySelectorAll("button")].map((b) => b.textContent.trim()) };
    })()`);
    assert.equal(refusal.kind, "model", JSON.stringify(refusal));
    assert.ok(!/404|model_not_found|\{/.test(refusal.text) && refusal.text.length > 6, JSON.stringify(refusal));
    assert.match(refusal.detail, /does not exist/);
    assert.deepEqual(refusal.actions, ["修改 AI 设置"]);
    await capture("ai-2-refused");
    await press("[data-ai-failure] button", "修改 AI 设置");
    await until("!!" + one("[data-ai-quick-setup]"), "Open setup in place from the failure");
    console.log("REAL_APP_AI_FAILURE: a missing model was explained in plain words with 修改 AI 设置; the service's words stayed in the tooltip.");

    // 4. Fixed, the request runs again by itself; it is written as it arrives and can be stopped.
    await evaluate(one("[data-ai-quick-setup] form") + ".requestSubmit(), true");
    const writing = "(" + one("[data-ai-writing]") + "?.innerText ?? '')";
    // Until the first words arrive, the box says the reply is being written.
    const first = await waitFor(() => evaluate("document.querySelector('[data-ai-writing] .animate-pulse') ? 0 : " + writing + ".length"),
      (length) => length >= 4, "Show the reply as it is written", 45);
    await delay(600);
    const later = await evaluate(writing);
    assert.ok(later.length > first, "The reply did not grow while it was written: " + later);
    assert.ok(!later.trimStart().startsWith("{"), "The reply shows raw JSON while written: " + later);
    await press("button", "停止");
    await until("!document.querySelector('[data-ai-writing]')", "Stop writing the reply");
    await waitFor(async () => service.of("reply").at(-1), (entry) => entry?.aborted, "Close the request to the service", 15);
    assert.equal(await evaluate("!!document.querySelector('[data-ai-failure]')"), false);
    console.log("REAL_APP_AI_STREAM_STOP: after the fix the reply ran again by itself, appeared piece by piece, and Stop ended the request.");

    // 5. Reply to everyone: the cc'd person is named and the whole audience goes to the service.
    const to = "(" + one("[data-ai-reply-to]") + "?.textContent ?? '')";
    assert.match(await evaluate(to), /mo\.chen@waft\.example/);
    assert.doesNotMatch(await evaluate(to), /zhixia@studio-aura\.design/);
    await clickNode(one("button[role=switch][title^='回复全部']"), "Reply to everyone");
    await until("/zhixia@studio-aura\\.design/.test(" + to + ") && /mo\\.chen@waft\\.example/.test(" + to + ")",
      "Name everyone in the conversation");
    await capture("ai-4-reply-all");
    await type(prompt, "同意预算，周五前给反馈", "the reply points");
    await evaluate(prompt + ".form.requestSubmit(), true");
    await waitFor(async () => service.of("reply").at(-1), (entry) => entry?.finished && entry.payload.replyAudience,
      "Write the reply to everyone", 45);
    const audience = service.of("reply").at(-1).payload.replyAudience;
    assert.equal(audience.length, 2, JSON.stringify(audience));
    assert.ok(audience.some((entry) => entry.includes("mo.chen@waft.example")) &&
      audience.some((entry) => entry.includes("zhixia@studio-aura.design")), JSON.stringify(audience));
    await toast("AI 已生成回复草稿");
    console.log("REAL_APP_AI_REPLY_ALL: the reply popover named the cc'd person once everyone was chosen and sent both to the service.");

    // 6. In the compose window: shorter, earlier versions, polishing.
    const page = await composeWindow();
    if (page) {
      const c = (js, name, seconds = 30) => waitFor(() => page.evaluate(js), Boolean, name, seconds);
      const editor = "(document.querySelector('.tiptap')?.innerText ?? '')";
      const bar = "document.querySelector('[data-ai-draft-bar]')";
      const barButton = (label) => "[...document.querySelectorAll('[data-ai-draft-bar] button')].find((b) => "
        + "b.textContent.trim() === " + q(label) + " || b.getAttribute('aria-label') === " + q(label) + ")";
      await c(editor + ".includes('各位好！') && " + bar + "?.dataset.state === 'idle'", "Open the AI reply in the compose window");
      await page.evaluate(barButton("更短") + ".click(), true");
      await c("(document.querySelector('[data-ai-draft-writing]')?.innerText ?? '').length > 0", "Write the shorter version over the draft");
      await c(editor + ".includes('收到，谢谢。') && document.querySelector('[data-ai-draft-version]')?.textContent === '2/2'",
        "Replace the draft with the shorter version", 45);
      const redo = service.of("reply").at(-1);
      assert.equal(redo.payload.revision, "更短");
      assert.ok(String(redo.payload.previousVersion ?? "").includes("各位好"), JSON.stringify(redo.payload).slice(0, 400));
      await page.capture?.("ai-5-compose-shorter");
      await page.evaluate(barButton("上一版") + ".click(), true");
      await c(editor + ".includes('如果还有需要补充的地方') && document.querySelector('[data-ai-draft-version]')?.textContent === '1/2'",
        "Go back to the first version");
      await page.evaluate(barButton("下一版") + ".click(), true");
      await c(editor + ".includes('收到，谢谢。')", "Go forward to the shorter version");
      console.log("REAL_APP_AI_DRAFT_VERSIONS: the compose window wrote a shorter version over the draft and kept the first one a click away.");

      await page.evaluate("[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'AI 润色整理').click(), true");
      await c("[...document.querySelectorAll('button')].some((b) => b.textContent.trim() === '润色优化')", "Open AI polishing");
      await page.evaluate("[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === '润色优化').click(), true");
      await c("!!document.querySelector('[data-ai-writing], [data-ai-preview]')", "Show the polish being written", 45);
      await c("document.querySelector('[data-ai-preview]')?.innerText.includes('如有任何问题')", "Show the polished draft", 45);
      await page.capture?.("ai-6-compose-polish");
      await page.evaluate("[...document.querySelectorAll('button')].find((b) => b.textContent.trim() === '采用替换').click(), true");
      await c(editor + ".includes('如有任何问题')", "Apply the polished draft");
      console.log("REAL_APP_AI_POLISH: polishing in the compose window showed its writing and replaced the draft once applied.");
      await page.checkDocuments?.();
      await page.evaluate("document.querySelector('[data-discard-draft]').click(), true").catch(() => {});
      await page.done();
    } else {
      console.log("REAL_APP_AI_COMPOSE_NOT_REACHED: " + platform + " automation cannot reach the compose window; its AI draft bar is checked on Windows.");
      await evaluate(`(async () => {
        const { invoke } = window.__TAURI_INTERNALS__;
        const labels = await invoke("plugin:window|get_all_windows");
        for (const label of labels.filter((name) => name.startsWith("compose-"))) {
          await invoke("plugin:window|close", { label }).catch(() => {});
        }
        return true;
      })()`);
    }

    // 7. The decision model sorts the inbox.
    await openSettings("AI 与安全");
    await press("[role=dialog] [role=tab]", "决策模型");
    await clickNode(one("[role=radio][data-service=custom]"), "the custom decision service");
    await until(all("[role=dialog] label") + ".some((l) => l.textContent.trim() === '接口类型')", "Offer the interface type");
    await setValue(all("[role=dialog] label") + ".find((l) => l.textContent.trim() === '接口类型').control", "chat");
    await type(one("#decision-address"), service.url, "the decision address");
    await key(one("#decision-address"), "Enter");
    await type(one("#decision-model"), service.model, "the decision model");
    await key(one("#decision-model"), "Enter");
    await until("(async () => { const c = await window.__TAURI_INTERNALS__.invoke('get_decision_config');"
      + " return c.provider === 'custom' && c.model === " + q(service.model) + "; })()", "Save the decision service");
    await clickNode(all("[role=dialog] label") + ".find((l) => l.textContent.trim() === '启用决策模型').control", "Enable the decision model");
    await until(one("[data-decision-status]") + "?.dataset.decisionStatus === 'ready'", "Get the decision model ready");
    await press("[role=dialog] button", "开始补分拣");
    await waitFor(async () => service.of("decision").filter((entry) => entry.finished).length, (count) => count >= 3,
      "Sort the sample inbox with the decision model", 90);
    await until(all("[role=dialog] button") + ".some((b) => b.textContent.trim() === '开始补分拣')", "Finish sorting", 90);
    await capture("sorting-1-settings");
    await closeSettings();
    // On failure, say how the app filed each thread.
    await waitFor(() => evaluate(`(async () => ({
      badge: !!(${row(roadmap)})?.querySelector("[data-reply-badge]"),
      threads: (await window.__TAURI_INTERNALS__.invoke("list_threads", {
        accountId: "demo-waftmail", folderRole: "inbox", onlyUnread: false, hasAttachment: false,
      })).map((t) => [t.subject.slice(0, 24), t.triageCategory ?? null, t.needsReply ?? null]),
    }))()`), (state) => state.badge, "Mark the roadmap thread as awaiting a reply", 60);
    console.log("REAL_APP_SORTING: the decision model sorted the sample inbox and the list marked the thread waiting for a reply.");

    // 8. A category is changed from the reader, the reply mark from the list.
    await openRow(roadmap);
    await until(one("[data-triage-tag]") + "?.textContent.includes('往来邮件')", "Show the category in the reader");
    await evaluate(one("[data-triage-tag]") + ".focus(), true");
    await key(one("[data-triage-tag]"), "Enter");
    await press("[data-triage-tag-menu] [role=menuitem]", "通知");
    await until(one("[data-triage-tag]") + "?.textContent.includes('通知') && !document.querySelector('[data-triage-tag-menu]')",
      "Change the category by hand");
    await delay(300);
    const stripe = "Stripe 结算通知";
    assert.equal(await evaluate("!!(" + row(stripe) + ")?.querySelector('[data-reply-badge]')"), false);
    await evaluate(`(() => {
      const target = (${row(stripe)}).querySelector("[role=button]") ?? ${row(stripe)};
      const rect = target.getBoundingClientRect();
      target.dispatchEvent(new MouseEvent("contextmenu", {
        bubbles: true, cancelable: true, button: 2, clientX: rect.x + 12, clientY: rect.y + 12,
      }));
      return true;
    })()`);
    await press("[role=menuitem]", "分类");
    await until("!!" + one("[data-triage-menu]"), "Open the category menu");
    await capture("sorting-2-list-menu");
    await press("[data-triage-menu] [role=menuitemcheckbox]", "待回复");
    await until("!!(" + row(stripe) + ")?.querySelector('[data-reply-badge]')", "Mark a thread as awaiting a reply by hand");
    await until("!document.querySelector('[data-triage-menu]')", "Close the category menu");
    console.log("REAL_APP_SORTING_BY_HAND: a category was changed from the reader and a reply mark set from the list.");

    // 9. AI settings: one row per feature, each opening its own page; a to-do rule is chosen.
    await openSettings("AI 与安全");
    await press("[role=dialog] [role=tab]", "AI 模型");
    await clickNode(one("[data-ai-feature=reply]"), "the AI reply feature");
    await until("!!" + one("[data-ai-page=reply]"), "Open the AI reply page");
    await clickNode(one("[data-settings-back]"), "Back");
    await until("!!" + one("[data-ai-page=main]"), "Return to the AI page");
    await clickNode(one("[data-ai-feature=todos]"), "the to-do feature");
    await until("!!" + one("[data-ai-page=todos]") + " && !!" + one("[data-todo-rules]"), "Open the to-do page");
    const rule = "待办标题不超过 15 个字";
    await press("[data-todo-rule-example]", rule);
    await until("(async () => (await window.__TAURI_INTERNALS__.invoke('get_settings')).todoRules?.includes(" + q(rule) + "))()",
      "Save the to-do rule");
    await capture("todos-1-rules");
    await closeSettings();
    console.log("REAL_APP_AI_SETTINGS: the AI page opened AI reply and to-do extraction each on its own page, and a rule was saved.");

    // 10. To-dos: extracted with the rule, read again without doubles, renamed and added.
    await openRow(roadmap);
    const extract = async (count, notice) => {
      const more = one("[data-tour=reader] button[aria-label=更多操作]");
      await until("!!" + more, "Find More actions");
      await evaluate(more + ".focus(), true");
      await key(more, "Enter");
      await press("[role=menuitem]", "提取待办");
      await waitFor(async () => service.of("todos").filter((entry) => entry.finished).length, (n) => n === count,
        "Extract to-dos with the AI service", 45);
      await toast(notice);
    };
    await extract(1, "新增");
    assert.ok(service.of("todos")[0].rules.includes(rule), service.of("todos")[0].rules);
    await extract(2, "没有发现新的待办");
    await clickNode(one("button[aria-label=待办事项]"), "To-dos");
    await until(all("[data-mail-todos] [data-todo]") + ".length >= 2", "List the extracted to-dos");
    // Each to-do's title, as its tick button names it ("完成 …"); WebKit's innerText starts with a line break.
    const todoTitles = all("[data-mail-todos] [data-todo]")
      + ".map((n) => (n.querySelector('button[aria-label^=\"完成 \"]')?.getAttribute('aria-label') ?? '').slice(3))";
    const titles = await evaluate(todoTitles);
    assert.equal(new Set(titles).size, titles.length, "A message read again added a to-do twice: " + JSON.stringify(titles));
    const ruled = titles.find((title) => title.startsWith("回复「"));
    assert.ok(ruled && [...ruled].length <= 15, "The rule did not shape the title: " + JSON.stringify(titles));
    await capture("todos-2-extracted");
    const review = all("[data-mail-todos] [data-todo]") + ".find((n) => n.innerText.includes('整理走查意见发给设计组'))";
    await clickNode("(" + review + ")?.querySelector('button[aria-label=修改待办]')", "Rename to-do");
    await until("!!" + one("[data-todo-title-field]"), "Edit the to-do title in place");
    await type(one("[data-todo-title-field]"), "整理走查意见并发给设计组", "the to-do title");
    await key(one("[data-todo-title-field]"), "Enter");
    await until(todoTitles + ".includes('整理走查意见并发给设计组') && !document.querySelector('[data-todo-title-field]')",
      "Rename the to-do");
    await type(one("[data-add-todo] input"), "预订三楼会议室", "a new to-do");
    await evaluate(one("[data-add-todo]") + ".requestSubmit(), true");
    await until(todoTitles + ".includes('预订三楼会议室')", "Add a to-do by hand");
    const stored = await evaluate("window.__TAURI_INTERNALS__.invoke('list_mail_todos', { accountId: null })")
      .catch(() => null);
    if (Array.isArray(stored)) {
      const names = stored.map((todo) => todo.title);
      assert.ok(names.includes("整理走查意见并发给设计组") && names.includes("预订三楼会议室"), JSON.stringify(names));
    }
    await capture("todos-3-edited");
    console.log("REAL_APP_TODOS: to-dos were extracted under the chosen rule, reading the message again added none twice, one was renamed and one added by hand.");
  } finally {
    await service.stop();
  }
}
