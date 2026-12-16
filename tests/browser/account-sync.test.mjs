import assert from "node:assert/strict";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { availableEngines, buildTestBundle } from "./engines.mjs";

for (const engine of availableEngines()) {
  test(engine.name + ": trash confirmation, grouped folders and WebDAV account sync", async (t) => {
    if (!engine.path && process.env.WAFT_REQUIRE_BROWSER !== "1") return t.skip(engine.missing);
    assert.ok(engine.path, engine.missing);
    const browser = await engine.launch();
    try {
      const page = await browser.openPage();
      await page.startErrorCapture?.();
      if (page.setViewport) await page.setViewport(1280, 820);
      const read = (expression) => page.evaluate(expression);
      const run = (method, ...args) => read("community." + method + "(" + args.map(JSON.stringify).join(",") + "); void 0");
      const until = async (expression) => {
        for (let i = 0; i < 180; i++) {
          if (await read(expression)) return;
          await delay(35);
        }
        assert.fail("Expected " + expression + "\n" + (await read("document.body.innerText")).slice(0, 2100));
      };
      const screenshot = async (filename, selector) => {
        const directory = process.env.WAFT_QA_SCREENSHOT_DIR;
        if (!directory || !page.screenshot) return;
        if (selector) await read("document.querySelector(" + JSON.stringify(selector) + ").scrollIntoView({block:'center'}); void 0");
        await delay(350);
        mkdirSync(directory, { recursive: true });
        writeFileSync(path.join(directory, filename + ".png"), await page.screenshot());
      };
      const cssDir = new URL("../../dist/assets/", import.meta.url);
      const css = readdirSync(cssDir).filter((file) => file.endsWith(".css"))
        .map((file) => readFileSync(new URL(file, cssDir), "utf8")).join("\n");
      assert.ok(css.length > 10_000, "Use the built application stylesheet");
      await read("document.head.appendChild(document.createElement('style')).textContent = " + JSON.stringify(css) + "; void 0");
      await read((await buildTestBundle("community-feedback.tsx", "community")) + "\n;void 0");
      await run("mount");

      const work = "details[data-folder-owner=work]";
      const personal = "details[data-folder-owner=personal]";
      await until("!!document.querySelector('" + personal + "') && document.body.innerText.includes('供应商合同确认')");
      assert.equal(await read("document.querySelector('" + work + "').parentElement.open"), false);
      await read("document.querySelector('" + work + "').parentElement.querySelector('summary').click(); void 0");
      await read("document.querySelector('" + work + " summary').click(); document.querySelector('" + personal + " summary').click(); void 0");
      assert.ok(await read("document.querySelector('" + work + "').innerText.includes('团队邮箱') && document.querySelector('" + personal + "').innerText.includes('私人邮箱')"));
      const groupOwnership = "[...document.querySelectorAll('[data-drop-name$=github]')].map(tab=>tab.closest('[data-folder-owner]').dataset.folderOwner)";
      assert.deepEqual(await read(groupOwnership), ["work", "personal"]);
      await run("selectThread", "thread-0");
      const reader = "[data-tour=reader]";
      const trash = reader + ' [aria-label="移至废纸篓"]';
      await until("!!document.querySelector(" + JSON.stringify(trash) + ")");
      await screenshot("account-folders-light");

      await run("openGeneral");
      await until("[...document.querySelectorAll('label')].some(el => el.textContent === '移至废纸篓前显示确认')");
      if (!await read("community.state().settings.confirmBeforeTrash")) {
        await run("toggle", "移至废纸篓前显示确认");
      }
      await until("community.state().settings.confirmBeforeTrash === true");
      await run("click", "关闭设置");
      await until("!document.querySelector('[role=dialog]')");
      await read("window.confirm = () => { throw new Error('Unexpected native confirmation'); }; void 0");
      await run("click", "移至废纸篓", reader);
      await until("document.querySelector('dialog[open] #mail-confirm-title')?.textContent === '移至废纸篓？'");
      assert.equal(await read("document.activeElement.textContent"), "取消");
      assert.ok(await read("document.querySelector('dialog[open]').innerText.includes('1')"));
      assert.deepEqual(await read("community.state().mutations"), []);
      await screenshot("trash-confirmation-light");
      await read("document.querySelector('dialog[open]').dispatchEvent(new Event('cancel',{cancelable:true})); void 0");
      await until("!document.querySelector('dialog[open]')");
      assert.deepEqual(await read("community.state().mutations"), []);

      await read("window.dispatchEvent(new KeyboardEvent('keydown',{key:'Delete',bubbles:true,cancelable:true})); void 0");
      await until("!!document.querySelector('dialog[open] #mail-confirm-title')");
      await run("click", "移至废纸篓", "dialog[open]");
      await until("community.state().mutations.length === 1 && !document.querySelector('dialog[open]')");
      assert.deepEqual(await read("community.state().mutations[0].threadIds"), ["thread-0"]);
      await run("confirmTrash", false);
      await run("selectThread", "thread-1");
      await until("community.state().selected === 'thread-1' && !community.state().settings.confirmBeforeTrash");
      await run("click", "移至废纸篓", reader);
      await until("community.state().mutations.length === 2");
      assert.ok(!await read("document.querySelector('dialog[open]')"));

      await run("clearToasts");
      await run("openAccounts");
      const card = 'section[aria-label="WebDAV 同步"]';
      const section = "document.querySelector(" + JSON.stringify(card) + ")";
      const guideSelector = card + " form details";
      const guide = "document.querySelector(" + JSON.stringify(guideSelector) + ")";
      const folderUrl = "document.querySelector(" + JSON.stringify(card + " input[type=url]") + ").value";
      const narrow = page.setViewport && !process.env.WAFT_TEST_KEEP_WIDE;
      const button = (label) => "[...document.querySelectorAll(" + JSON.stringify(card + " button") + ")].find(button => (button.getAttribute('aria-label') || button.textContent.trim()) === " + JSON.stringify(label) + ")";
      const connect = button("连接 WebDAV");
      await until(connect + "?.disabled === false");
      const accountSections = ["添加邮箱账号", "同步邮件范围", "本地存储", "WebDAV 同步"];
      const actualOrder = await read("[..." + section + ".parentElement.children].flatMap(row => " +
        JSON.stringify(accountSections) + ".filter(label => row.innerText.trimStart().startsWith(label)))");
      assert.deepEqual(actualOrder, accountSections);
      assert.equal(await read(connect + ".getAttribute('aria-expanded')"), "false");
      await read("document.activeElement.blur(); void 0");
      await screenshot("webdav-account-placement-light");

      if (narrow) {
        await page.setViewport(740, 560);
        await until("innerWidth === 740 && innerHeight === 560");
      }
      await read(connect + ".scrollIntoView({block:'nearest'}); void 0");
      await until(`(() => {
        const target = ${connect};
        const rect = target.getBoundingClientRect();
        return target.contains(document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2));
      })()`);
      await run("click", "连接 WebDAV", card);
      await until(guide + "?.open === false");
      const submitVisible = `(() => {
        const card = ${section};
        const pane = card.closest('.waftmail-scroll').getBoundingClientRect();
        const submit = card.querySelector('form button[type=submit]').getBoundingClientRect();
        return submit.top >= pane.top && submit.bottom <= pane.bottom + 1;
      })()`;
      await until(submitVisible).catch(async (error) => {
        await screenshot("webdav-account-setup-scroll-failure");
        throw error;
      });
      await run("darkMode");
      await until("document.documentElement.classList.contains('dark')");
      await screenshot(narrow ? "webdav-account-setup-dark-740" : "webdav-account-setup-dark");
      assert.ok(await read(submitVisible), "WebDAV submit must stay visible after switching themes");
      if (narrow) {
        // Resize an already-open form. Verify the pane really changed size
        // before checking the button, without scrolling it from the driver.
        const paneHeight = section + ".closest('.waftmail-scroll').clientHeight";
        const compactHeight = await read(paneHeight);
        await page.setViewport(1280, 820);
        await until(paneHeight + " > " + compactHeight);
        await page.setViewport(740, 560);
        await until(paneHeight + " === " + compactHeight + " && " + submitVisible);
        await page.setViewport(1280, 820);
      }
      await run("lightMode");
      await until("!document.documentElement.classList.contains('dark')");

      await screenshot("webdav-setup-light", card);
      await read(guide + ".querySelector('summary').click(); void 0");
      const guides = [
        ["坚果云", "https://help.jianguoyun.com/?p=2064"],
        ["Koofr", "https://koofr.eu/help/koofr_with_webdav/how-do-i-connect-a-service-to-koofr-through-webdav/"],
        ["Nextcloud", "https://docs.nextcloud.com/server/stable/user_manual/en/files/access_webdav.html"],
        ["群晖 NAS", "https://kb.synology.com/en-global/DSM/tutorial/How_to_access_files_on_Synology_NAS_with_WebDAV"],
      ];
      assert.equal(await read(guide + ".querySelectorAll('li').length"), guides.length);
      assert.deepEqual(await read("community.state().externalUrls"), []);
      for (const [service] of guides) await run("click", service + " · 配置指南", guideSelector);
      assert.deepEqual(await read("community.state().externalUrls"), guides.map(([, url]) => url));
      for (const [service, url] of [
        ["Koofr", "https://app.koofr.net/dav/Koofr/WaftMail/"],
        ["坚果云", "https://dav.jianguoyun.com/dav/WaftMail/"],
      ]) {
        await run("click", service + " · 填入地址", guideSelector);
        await until(folderUrl + " === " + JSON.stringify(url));
      }
      assert.equal(await read("document.activeElement.type"), "url");
      await screenshot("webdav-common-services-light", guideSelector);
      await run("darkMode");
      await until("document.documentElement.classList.contains('dark')");
      if (narrow) await page.setViewport(740, 560);
      await screenshot(narrow ? "webdav-common-services-dark-740" : "webdav-common-services-dark", guideSelector);
      assert.ok(await read("(() => {const guide = " + guide + "; const rect = guide.getBoundingClientRect(); return rect.left >= 0 && rect.right <= innerWidth + 1 && guide.scrollWidth <= guide.clientWidth + 1})()"));
      if (narrow) await page.setViewport(1280, 820);
      await run("lightMode");
      await until("!document.documentElement.classList.contains('dark')");

      await run("edit", "WebDAV 文件夹地址", "https://dav.example.test/waft");
      await run("edit", "WebDAV 用户名", "fixture");
      // macOS capitalizes and corrects as you type unless a field opts out: "nas" became "Nas".
      assert.deepEqual(await read("[...document.querySelectorAll(" + JSON.stringify(card + " form input:not([type=password]):not([type=radio])") + ")]" +
        ".map(input => [input.getAttribute('autocapitalize'), input.getAttribute('autocorrect'), input.spellcheck])"),
        [["off", "off", false], ["off", "off", false]]);
      const presets = "[..." + guide + ".querySelectorAll('button')].filter(el => el.textContent.trim() === '填入地址')";
      await until(presets + ".filter(el => el.disabled).length === 2");
      await run("click", "坚果云 · 填入地址", guideSelector);
      assert.equal(await read(folderUrl), "https://dav.example.test/waft");
      await run("edit", "WebDAV 用户名", "");
      await until(presets + ".filter(el => !el.disabled).length === 2");
      await run("edit", "WebDAV 应用密码", "fixture-app-password");
      await until(presets + ".filter(el => el.disabled).length === 2");
      await run("click", "Koofr · 填入地址", guideSelector);
      assert.equal(await read(folderUrl), "https://dav.example.test/waft");
      assert.deepEqual(await read("community.state().webdavCalls"), []);
      await run("edit", "WebDAV 用户名", "fixture");
      await read(guide + ".querySelector('summary').click(); void 0");
      await run("edit", "同步密码", "fixture wrong sync phrase");
      await run("click", "连接并预览", card);
      await until("document.body.innerText.includes('同步密码错误或 WebDAV 文件已损坏')");
      assert.deepEqual(await read("community.state().webdavCalls"), ["preview"]);
      await run("edit", "同步密码", "fixture correct sync phrase");
      await run("click", "连接并预览", card);
      await until("document.body.innerText.includes('添加 · 待登录')");
      assert.deepEqual(await read("community.state().webdavCalls"), ["preview", "preview"]);
      await run("click", "开始同步", card);
      await until(button("立即同步") + "?.disabled === false && document.body.innerText.includes('studio@example.test')");
      assert.ok(await read("document.body.innerText.includes('需重新授权')"));
      assert.ok(await read("community.state().webdavCalls.includes('confirmed:setup:')"));

      await run("darkMode");
      if (narrow) await page.setViewport(740, 560);
      await run("click", "立即同步", card);
      await until("document.body.innerText.includes('选择保留的版本') && " + button("应用同步") + "?.disabled === true");
      await screenshot(narrow ? "webdav-conflict-dark-740" : "webdav-conflict-dark", card);
      assert.ok(await read("(()=>{const c=document.querySelector(" + JSON.stringify(card) + ");const rect=c.getBoundingClientRect();return rect.left>=0 && rect.right<=innerWidth+1 && c.scrollWidth<=c.clientWidth+1})()"));
      await run("click", "编辑邮箱");
      await until("document.body.innerText.includes('邮箱分组')");
      await read("[...document.querySelectorAll(" + JSON.stringify(card + " input[type=radio]") + ")].at(-1).click(); void 0");
      await until(button("应用同步") + "?.disabled === false");
      await run("click", "应用同步", card);
      await until(button("立即同步") + "?.disabled === false && community.state().webdavCalls.includes('confirmed:conflict:cloud')");
      await until("document.body.innerText.includes('项目邮箱')");
      await run("edit", "邮箱分组", "协作");
      await run("click", "保存资料");
      await until("community.state().settings.accountOrganization.work.group === '协作'");
      assert.equal(await read("community.state().settings.accountOrganization.work.alias"), "项目邮箱");
      assert.equal(await read("community.state().workSignature"), "New signature from the other device");
      assert.deepEqual(await read("community.legacyMoveOptions(false)"), []);
      assert.deepEqual(await read("community.legacyMoveOptions(true)"), [{
        kind: "folder", name: "INBOX › Work › Projects",
        folderIds: { work: "label-1", personal: "legacy-second" },
      }]);
      await until("!document.body.innerText.includes('邮箱分组')");
      await run("clearToasts");

      await run("click", "撰写与签名");
      await until("document.querySelector('[role=dialog] textarea')?.value === 'New signature from the other device'");
      await run("editSignature", "Local signature draft");
      await run("syncSenderName", "同步后的名称");
      await until("community.state().visibleSender === '同步后的名称'");
      assert.equal(await read("document.querySelector('[role=dialog] textarea').value"), "Local signature draft");
      await run("click", "保存签名");
      await until("community.state().workSignature === 'Local signature draft' && document.body.innerText.includes('已保存签名设置')");
      assert.equal(await read("community.state().workSender"), "同步后的名称");
      await run("clearToasts");
      await run("click", "账号", "[role=dialog]");

      const vault = 'section[aria-label="加密同步邮箱登录凭据"]';
      const toggle = "document.querySelector(" + JSON.stringify(vault + " [role=switch]") + ")";
      await until(toggle + "?.disabled === false");
      assert.equal(await read(toggle + ".getAttribute('aria-checked')"), "false");
      assert.deepEqual(await read("community.state().credentialCalls"), []);
      await run("addCredentialMailboxes");
      if (narrow) await page.setViewport(1280, 820);
      await run("lightMode");
      await until("!document.documentElement.classList.contains('dark')");
      await screenshot("credential-vault-default-off", vault);
      await read(toggle + ".click(); void 0");
      const boxes = "[...document.querySelectorAll(" + JSON.stringify(vault + " fieldset input[type=checkbox]") + ")]";
      await until(boxes + ".length === 3");
      assert.ok(await read(boxes + ".every(input => !input.checked)"));
      assert.ok(await read(button("下一步") + ".disabled"));
      await read(boxes + ".filter(input => /team@example.test|finance@example.test/.test(input.closest('label').textContent)).forEach(input=>input.click()); void 0");
      await until(boxes + ".filter(input=>input.checked).length === 2");
      await screenshot("credential-vault-selection", vault);
      await run("click", "下一步", vault);
      await until("document.querySelector('#webdav-generated-recovery-key')?.type === 'password'");
      assert.ok(await read(button("同步所选凭据") + ".disabled"));
      assert.equal(await read(toggle + ".getAttribute('aria-checked')"), "false");
      await screenshot("credential-vault-recovery-key", vault);
      await read("document.querySelector(" + JSON.stringify(vault + " input[type=checkbox]") + ").click(); void 0");
      await run("interruptNextCredentialBackup");
      await run("click", "同步所选凭据", vault);
      await until(button("重试备份") + "?.disabled === false && document.body.innerText.includes('备份结果待确认')");
      assert.ok(await read(toggle + ".disabled"));
      assert.ok(!await read("document.querySelector('#webdav-generated-recovery-key')"));
      await screenshot("credential-vault-backup-pending", vault);
      await run("loseCredentialKey");
      await run("click", "重试备份", vault);
      await until(button("重试备份") + "?.disabled === true && !!document.querySelector(" + JSON.stringify(vault + " input[type=password]") + ")");
      await run("edit", "恢复密钥", "wv1-" + "R".repeat(43));
      await run("click", "重试备份", vault);
      await until(toggle + ".getAttribute('aria-checked') === 'true'");
      assert.deepEqual(await read("community.state().credentialStatus.selectedIds"), ["work", "finance"]);
      assert.ok(!await read("document.querySelector('#webdav-generated-recovery-key')"));

      await run("useCredentialDevice", "destination");
      await until(toggle + ".getAttribute('aria-checked') === 'false'");
      await run("darkMode");
      if (narrow) await page.setViewport(740, 560);
      await run("click", "恢复邮箱登录", vault);
      await run("edit", "恢复密钥", "wrong");
      await run("click", "预览要恢复的邮箱", vault);
      await until("document.body.innerText.includes('恢复密钥错误或邮箱凭据文件损坏')");
      assert.ok(!await read("community.state().credentialCalls.some(call => call.startsWith('restore-confirmed'))"));
      await run("edit", "恢复密钥", "wv1-" + "R".repeat(43));
      await run("click", "预览要恢复的邮箱", vault);
      await until(button("恢复并登录 2 个邮箱") + "?.disabled === false");
      assert.ok(await read("document.body.innerText.includes('服务器不同 · 请手动登录')"));
      assert.ok(!await read("document.querySelector(" + JSON.stringify(vault + " input[type=password]") + ")"));
      await screenshot("credential-vault-restore-preview", vault);
      await run("click", "恢复并登录 2 个邮箱", vault);
      await until("document.body.innerText.includes('邮箱恢复结果') && document.body.innerText.includes('验证失败 · 待登录')");
      assert.ok(await read("document.querySelector(" + JSON.stringify(vault) + ").innerText.includes('已登录')"));
      assert.equal(await read("community.state().credentialCalls.filter(call => call === 'restore-confirmed:credential-restore').length"), 1);
      await screenshot("credential-vault-result", vault);
      await run("click", "完成", vault);
      assert.equal(await read(toggle + ".getAttribute('aria-checked')"), "false");
      await run("useCredentialDevice", "source");
      await until(toggle + ".getAttribute('aria-checked') === 'true'");
      await read(toggle + ".click(); void 0");
      await until(button("关闭凭据同步") + "?.disabled === false");
      await run("interruptNextCredentialWithdrawal");
      await run("click", "关闭凭据同步", vault);
      await until(button("继续撤回") + "?.disabled === false && document.body.innerText.includes('撤回备份待完成')");
      await screenshot("credential-vault-withdraw-pending", vault);
      await run("click", "继续撤回", vault);
      await until(toggle + ".getAttribute('aria-checked') === 'false'");
      assert.ok(await read("community.state().credentialCalls.includes('disabled')"));

      await run("click", "断开连接", card);
      await run("click", "确认断开", card);
      await until(button("连接 WebDAV") + "?.disabled === false");
      assert.ok(await read("document.body.innerText.includes('studio@example.test')"));

      // A NAS on the home network: macOS asks for local network access, and a certificate the
      // NAS made itself is shown once for the person to trust.
      await run("lightMode");
      await run("click", "连接 WebDAV", card);
      await until("!!document.querySelector('" + card + " form')");
      await run("edit", "WebDAV 文件夹地址", "https://192.168.1.20:5006/WaftMail/");
      await run("edit", "WebDAV 用户名", "fixture");
      await run("edit", "WebDAV 应用密码", "fixture-app-password");
      await run("edit", "同步密码", "fixture correct sync phrase");
      await run("click", "连接并预览", card);
      await until("document.querySelector('" + card + " [role=status]')?.innerText.includes('等待 macOS 允许访问本地网络')");
      await screenshot("webdav-local-network-waiting", card);
      await until("document.querySelector('" + card + " [role=alert]')?.innerText.includes('macOS 未允许 Waft 访问本地网络')");
      assert.ok(!await read("!!document.querySelector('" + card + " [role=status]')"));
      await screenshot("webdav-local-network-denied", card);
      await run("click", "打开隐私与安全性", card);
      await until("community.state().webdavCalls.includes('local-network-settings')");

      await run("edit", "WebDAV 文件夹地址", "https://192.168.1.10:5006/WaftMail/");
      await run("click", "连接并预览", card);
      const review = "document.querySelector('" + card + " [role=group][aria-label=\"确认这台设备的证书\"]')";
      await until(review + "?.innerText.includes('DiskStation')");
      assert.equal(await read(review + ".querySelector('[data-fingerprint]').textContent.slice(0, 11)"), "7A 5B 58 60");
      assert.ok(await read(review + ".innerText.includes('192.168.1.10')"));
      assert.ok(!await read("!!document.querySelector('" + card + " form button[type=submit]')"), "one primary action at a time");
      assert.ok(!await read("!!document.querySelector('" + card + " [role=alert]')"), "a certificate to review is not an error");
      await screenshot("webdav-certificate-review-light", card + " [role=group]");
      await run("darkMode");
      await until("document.documentElement.classList.contains('dark')");
      await screenshot("webdav-certificate-review-dark", card + " [role=group]");
      await run("lightMode");
      await run("click", "信任并连接", card);
      await until("document.body.innerText.includes('同步预览')");
      assert.ok(await read("community.state().webdavCalls.includes('trusted:7a5b5860')"));
      await run("click", "取消", card);
      await until("!document.body.innerText.includes('同步预览')");
      assert.deepEqual(page.getApplicationErrors?.() ?? [], []);
    } finally {
      await browser.close();
    }
  });
}
