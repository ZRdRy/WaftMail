//! `--demo mail-accounts-e2e:<IMAP port>:<SMTP port>` and `mail-review-retry-e2e:…`, with a new
//! `--data-dir` (tests/accounts_app_e2e.rs runs them against loopback servers). Buttons are
//! pressed with real clicks and keys (`probe`): the window's hit test and key bindings decide
//! what they reach.
//!
//! `mail-accounts-e2e`: 添加邮箱账号 opens by itself on the empty data folder and adds the
//! mailbox with Return in the password field, typed with the keys and its last word composed
//! in an input method (Return while composing adds nothing); then each way in opens it again
//! and Escape closes it: the sidebar's 添加邮箱, the account popover's 添加邮箱账号…, the
//! palette (⌘K, "tjzh", Enter) and Settings › 账号's 添加邮箱账号. In 本地存储 (管理):
//! 清理旧邮件正文 frees a large old body (已释放 … 本地空间); with one mail gone from the
//! server, 清理附件缓存 removes the empty attachment that can still be downloaded
//! (已清理本地内容，数据库空间可供复用), then finds nothing it may remove
//! (当前没有可清理的本地副本). An archive whose confirmation is lost (the connection drops
//! after UID MOVE) waits for review: the strip's 去处理 opens Settings › 账号, where
//! 采用服务器状态 settles it.
//!
//! `mail-review-retry-e2e`: a star the server refuses five times waits for review; once the
//! server takes flags again, 重新提交 sends it.
//!
//! `mail-receive-only-e2e`: 仅收信，不配置 SMTP ticked with a click hides the SMTP fields and
//! turns the test into 测试收信连接, which passes on the IMAP server alone; a click clears it
//! (the test's answer goes, the fields come back) and another ticks it again. 添加邮箱 stores
//! the mailbox receiving only, without an outgoing server, and it syncs. A second mailbox added
//! with the box left clear keeps its SMTP server. Settings › 账号 tags the first 仅收信, not the
//! second. The test checks that the SMTP server saw no login until the second mailbox. Then
//! 开启发信 beside the tag opens 收发服务器: a server that doesn't answer is refused and not
//! saved, the right one is signed in to and saved; the server button and the switch turn
//! sending off again without a login, and the mail stays (`sending_on_and_off`).
//!
//! `mail-proxy-e2e:<proxy port>:<a closed port>`: 通用's 网络代理 (`proxy`). 手动设置 typed with
//! the keys isn't used until 保存; then a mailbox whose servers only the proxy can find is
//! added through it and syncs, 测试连接 reaches its server, and with a port nothing listens on
//! names the proxy. 直接连接 keeps the address for the next 手动设置. Then 网络连接 of the
//! mailbox (`own_network`), chosen from its panel in 账号 with the mouse and the keys: directly
//! its server can't be found while 通用 still says the proxy, and 跟随通用设置 syncs again.
//!
//! `mail-groups-e2e` (on `--seed`'s sample mailboxes, no servers): 邮箱分组's suggestions taken
//! with Return and with a click (`groups_e2e_demo`).
//!
//! The test is asked for each change on the servers with a line on stdout and answers with a
//! file in `WAFT_E2E_ACK_DIR`. Every toast shown is printed (`[accounts-e2e] toast: …`). Prints
//! `[accounts-e2e] PASS` and quits, or `… FAIL: …` with what the window showed and exits with
//! status 1.

use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, EntityInputHandler, Focusable, WeakEntity, Window};
use waftmail_core::models::NetworkProxy;

use super::{probe, thread_by_subject, toast_titled, wait_for, MailAction, StripView, E2E_PASSWORD, E2E_USER};
use crate::app::settings::proxy::Tried;
use crate::app::settings::values::Page;
use crate::app::WaftApp;

impl WaftApp {
    pub(super) fn accounts_e2e_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let retry = demo.starts_with("mail-review-retry-e2e");
        let receive_only = demo.starts_with("mail-receive-only-e2e");
        let proxy = demo.starts_with("mail-proxy-e2e");
        let mut ports = demo.split(':').skip(1).map(|p| p.parse::<u16>().ok());
        let (Some(Some(imap)), Some(Some(smtp))) = (ports.next(), ports.next()) else {
            println!("[accounts-e2e] FAIL: usage --demo mail-accounts-e2e:<imap port>:<smtp port>");
            std::process::exit(1);
        };
        let Some(acks) = std::env::var_os("WAFT_E2E_ACK_DIR").map(std::path::PathBuf::from) else {
            println!("[accounts-e2e] FAIL: WAFT_E2E_ACK_DIR is not set");
            std::process::exit(1);
        };
        if self.mail_running().is_none() || !self.mailbox.accounts.is_empty() {
            println!("[accounts-e2e] FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        self.mail.e2e = true;
        probe::start();
        cx.spawn(async move |this, cx| {
            let mut shown: Vec<String> = Vec::new();
            while let Ok(now) = this.update(cx, |app, _| app.toast_titles()) {
                for title in now.iter().filter(|t| !shown.contains(t)) {
                    println!("[accounts-e2e] toast: {title}");
                }
                shown = now;
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let run = Run { this: this.clone(), acks, added: Cell::new(None) };
            let result = if receive_only {
                run.receive_only(imap, smtp, cx).await
            } else if proxy {
                run.proxy(imap, smtp, cx).await
            } else {
                match run.add_account(imap, smtp, cx).await {
                    Ok(account) if retry => run.review_retry(&account, cx).await,
                    Ok(account) => run.accounts(&account, cx).await,
                    Err(e) => Err(e),
                }
            };
            match result {
                Ok(()) => {
                    println!("[accounts-e2e] PASS");
                    cx.update(|_, cx| cx.quit()).ok();
                }
                Err(e) => {
                    let toasts = this.update(cx, |app, _| app.toast_titles()).unwrap_or_default();
                    let shown = this.update(cx, |app, _| shown(app)).unwrap_or_default();
                    println!("[accounts-e2e] FAIL: {e} (toasts: {toasts:?}; {shown})");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    }
}

struct Run {
    this: WeakEntity<WaftApp>,
    acks: std::path::PathBuf,
    /// When the mailbox was added.
    added: Cell<Option<Instant>>,
}

fn closed<E>(_: E) -> String {
    "the window closed".to_owned()
}

/// What the window shows that the steps wait for, for a failure's message.
fn shown(app: &WaftApp) -> String {
    let storage = &app.mail.accounts_page.storage;
    let syncs: Vec<String> = app
        .mail
        .statuses
        .iter()
        .map(|s| format!("{} {}{}{}: {}", s.account_id, s.state, if s.needs_review { " review" } else { "" }, if s.needs_reauth { " reauth" } else { "" }, s.detail))
        .collect();
    format!(
        "settings open {} on {:?}; {} to review; syncs {syncs:?}; strip {:?}; storage open {} busy {} confirm {:?} info {:?}",
        app.settings.open,
        app.settings.page,
        app.mail.accounts_page.review.len(),
        app.strip_view(),
        storage.open,
        storage.busy,
        storage.confirm,
        storage.info,
    )
}

/// How long after a mailbox is added the background sync has certainly picked it up: the
/// desktop's `background_sync` looks for new mailboxes every 5 s and syncs one as it finds it
/// (then every 60 s), besides the first sync adding it starts.
const BACKGROUND_PICKUP: Duration = Duration::from_secs(7);

impl Run {
    async fn wait(&self, cx: &mut AsyncWindowContext, what: &str, seconds: u64, check: impl FnMut(&mut WaftApp) -> bool) -> Result<(), String> {
        wait_for(&self.this, cx, what, seconds, check).await
    }

    fn update<R>(&self, cx: &mut AsyncWindowContext, f: impl FnOnce(&mut WaftApp, &mut Window, &mut Context<WaftApp>) -> R) -> Result<R, String> {
        self.this.update_in(cx, f).map_err(closed)
    }

    /// Asks the test for a change on the servers (`[accounts-e2e] <what> now`) and waits for
    /// its answer, the file `name` in the answers' folder.
    async fn ask(&self, cx: &mut AsyncWindowContext, what: &str, name: &str) -> Result<(), String> {
        println!("[accounts-e2e] {what} now");
        let file = self.acks.join(name);
        let started = Instant::now();
        while !file.exists() {
            if started.elapsed() > Duration::from_secs(30) {
                return Err(format!("the test did not answer: {what}"));
            }
            cx.background_executor().timer(Duration::from_millis(50)).await;
        }
        Ok(())
    }

    /// 添加邮箱账号 open by itself on the empty data folder; the loopback mailbox added in it
    /// with Return in the password field (`password_with_input_method`), synced and listed.
    /// Returns its id.
    async fn add_account(&self, imap: u16, smtp: u16, cx: &mut AsyncWindowContext) -> Result<String, String> {
        self.wait(cx, "添加邮箱账号 opened by itself on the empty data folder", 10, |app| app.add_account_open()).await?;
        self.update(cx, |app, window, cx| {
            app.choose_preset("customImap", window, cx);
            app.fill_add_account(E2E_USER, "", Some(("127.0.0.1", imap, "127.0.0.1", smtp)), cx);
        })?;
        self.password_with_input_method(cx).await?;
        probe::key(cx, "enter").await?;
        self.wait(cx, "Return in the password field started 添加并同步", 10, |app| app.add_account_sent() || !app.mailbox.accounts.is_empty()).await?;
        self.wait(cx, "the mailbox was added", 60, |app| !app.add_account_open() && !app.mailbox.accounts.is_empty()).await?;
        self.added.set(Some(Instant::now()));
        let account = self.update(cx, |app, _, _| app.mailbox.accounts.first().map(|a| a.id.clone()))?.ok_or("no mailbox")?;
        self.wait(cx, "the first sync finished and the mail is listed", 60, |app| {
            app.mail.statuses.iter().any(|s| s.account_id == account && s.state == "idle") && thread_by_subject(app, "Quarterly plan").is_some()
        })
        .await?;
        Ok(account)
    }

    /// The password put in as a person does: a click in its field, the keys, and the last word
    /// through an input method (as with pinyin: the letters composed, `setMarkedText`, then
    /// committed as they are, `insertText`). Return while the word is still composing reaches
    /// the field as just the key-down (the input method takes it to commit the word) and must
    /// neither add the mailbox nor change the field.
    async fn password_with_input_method(&self, cx: &mut AsyncWindowContext) -> Result<(), String> {
        const TYPED: &str = "l o o p b a c k - a p p -";
        const COMPOSED: &str = "password";
        let input = self.update(cx, |app, _, _| app.add_account_password_input())?.ok_or("添加邮箱账号 closed")?;
        probe::click(cx, "add-account-password").await?;
        if !self.update(cx, |_, window, cx| input.read(cx).focus_handle(cx).is_focused(window))? {
            return Err("the click in the password field left it without the keyboard".into());
        }
        probe::key(cx, TYPED).await?;
        let state = |app: &mut WaftApp, window: &mut Window, cx: &mut Context<WaftApp>| {
            let composing = input.update(cx, |input, cx| input.marked_text_range(window, cx));
            let sent = app.add_account_sent() || !app.add_account_open() || !app.mailbox.accounts.is_empty();
            (input.read(cx).text().to_owned(), composing, sent)
        };
        let (text, _, _) = self.update(cx, state)?;
        if text != TYPED.replace(' ', "") {
            return Err(format!("the keys typed {} characters into the password field", text.chars().count()));
        }
        self.update(cx, |_, window, cx| {
            input.update(cx, |input, cx| {
                input.replace_and_mark_text_in_range(None, "pass", None, window, cx);
                input.replace_and_mark_text_in_range(None, COMPOSED, None, window, cx);
            })
        })?;
        probe::key_down(cx, "enter").await?;
        cx.background_executor().timer(Duration::from_millis(300)).await;
        let (text, composing, sent) = self.update(cx, state)?;
        if sent {
            return Err("Return added the mailbox while the input method was composing".into());
        }
        if text != E2E_PASSWORD || composing.is_none() {
            return Err(format!("Return while composing changed the password field ({} characters, composing {composing:?})", text.chars().count()));
        }
        self.update(cx, |_, window, cx| input.update(cx, |input, cx| input.replace_text_in_range(None, COMPOSED, window, cx)))?;
        cx.background_executor().timer(Duration::from_millis(300)).await;
        let (text, composing, sent) = self.update(cx, state)?;
        if sent || text != E2E_PASSWORD || composing.is_some() {
            return Err(format!("committing the word: sent {sent}, {} characters, composing {composing:?}", text.chars().count()));
        }
        probe::key(cx, if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" }).await?;
        if self.update(cx, state)?.0 != TYPED.replace(' ', "") {
            return Err("undo did not remove the whole committed IME word".into());
        }
        self.update(cx, |_, window, cx| input.update(cx, |input, cx| input.replace_text_in_range(None, COMPOSED, window, cx)))?;
        println!("[accounts-e2e] Return while composing left the password as it was and added nothing");
        Ok(())
    }

    /// The form's 仅收信 state: (ticked, 服务器高级设置's text, the test button's).
    fn receive_only_form(&self, cx: &mut AsyncWindowContext) -> Result<(bool, String, String), String> {
        self.update(cx, |app, _, cx| app.add_account_receive_only(cx))?.ok_or_else(|| "添加邮箱账号 closed".to_owned())
    }

    /// Whether `name` is drawn now (the window drawn again, a second to show it).
    async fn drawn(&self, cx: &mut AsyncWindowContext, name: &str) -> bool {
        probe::bounds(cx, name, 1).await.is_ok()
    }

    /// The stored mailbox `id` (`list_accounts`).
    fn stored(&self, cx: &mut AsyncWindowContext, id: &str) -> Result<waftmail_core::models::Account, String> {
        let core = self.update(cx, |app, _, _| app.mail_running())?.ok_or("mail is not running")?;
        let list = core.list_accounts().map_err(|e| e.to_string())?;
        list.into_iter().find(|a| a.id == id).ok_or_else(|| format!("{id} is not stored"))
    }

    /// `mail-receive-only-e2e` (see the top of this file).
    async fn receive_only(&self, imap: u16, smtp: u16, cx: &mut AsyncWindowContext) -> Result<(), String> {
        self.wait(cx, "添加邮箱账号 opened by itself on the empty data folder", 10, |app| app.add_account_open()).await?;
        let fill = |app: &mut WaftApp, window: &mut Window, cx: &mut Context<WaftApp>| {
            app.choose_preset("customImap", window, cx);
            app.fill_add_account(E2E_USER, E2E_PASSWORD, Some(("127.0.0.1", imap, "127.0.0.1", smtp)), cx);
        };
        self.update(cx, fill)?;
        let both = (
            false,
            format!("服务器高级设置（IMAP 127.0.0.1:{imap} · SMTP 127.0.0.1:{smtp}）"),
            "测试收发连接 (IMAP + SMTP)".to_owned(),
        );
        let incoming = (true, format!("服务器高级设置（IMAP 127.0.0.1:{imap}）"), "测试收信连接".to_owned());
        let form = self.receive_only_form(cx)?;
        if form != both || !self.drawn(cx, "add-account-smtp-host").await {
            return Err(format!("自定义邮箱 opened with (仅收信, servers, test) {form:?}, SMTP fields drawn: {}", self.drawn(cx, "add-account-smtp-host").await));
        }
        probe::click(cx, "add-account-receive-only").await?;
        let form = self.receive_only_form(cx)?;
        if form != incoming || self.drawn(cx, "add-account-smtp-host").await {
            return Err(format!("a click on 仅收信 left (仅收信, servers, test) {form:?}, SMTP fields drawn: {}", self.drawn(cx, "add-account-smtp-host").await));
        }
        println!("[accounts-e2e] 仅收信 ticked: the SMTP fields hidden, 测试收信连接");
        probe::click(cx, "add-account-test").await?;
        self.wait(cx, "测试收信连接 answered", 30, |app| app.add_account_result().is_some() && !app.add_account_busy()).await?;
        match self.update(cx, |app, _, _| app.add_account_result())? {
            Some((true, message)) => println!("[accounts-e2e] 测试收信连接 passed: {message}"),
            other => return Err(format!("测试收信连接 answered {other:?}")),
        }
        probe::click(cx, "add-account-receive-only").await?;
        let (form, result) = (self.receive_only_form(cx)?, self.update(cx, |app, _, _| app.add_account_result())?);
        if form != both || result.is_some() || !self.drawn(cx, "add-account-smtp-host").await {
            return Err(format!("clearing 仅收信 left (仅收信, servers, test) {form:?} and the answer {result:?}"));
        }
        probe::click(cx, "add-account-receive-only").await?;
        let form = self.receive_only_form(cx)?;
        if form != incoming {
            return Err(format!("ticking 仅收信 again left {form:?}"));
        }
        println!("[accounts-e2e] clearing 仅收信 brought the SMTP fields back and dropped the answer; ticked again");
        probe::click(cx, "add-account-submit").await?;
        self.wait(cx, "添加邮箱 added the 仅收信 mailbox", 60, |app| !app.add_account_open() && !app.mailbox.accounts.is_empty()).await?;
        let first = self.update(cx, |app, _, _| app.mailbox.accounts.first().map(|a| a.id.clone()))?.ok_or("no mailbox")?;
        let stored = self.stored(cx, &first)?.server_config;
        if !stored.receive_only || !stored.smtp_host.is_empty() || stored.smtp_port != 0 || !stored.smtp_tls.is_empty() || stored.imap_port != imap {
            return Err(format!("the 仅收信 mailbox was stored as {stored:?}"));
        }
        self.ask(cx, "the 仅收信 mailbox is added", "receive-only").await?;
        self.wait(cx, "the 仅收信 mailbox synced and its mail is listed", 60, |app| {
            app.mail.statuses.iter().any(|s| s.account_id == first && s.state == "idle") && thread_by_subject(app, "Quarterly plan").is_some()
        })
        .await?;
        println!("[accounts-e2e] the 仅收信 mailbox was stored without an outgoing server and synced");
        // A second mailbox, the box left clear, from the sidebar's 添加邮箱.
        probe::click(cx, "add-account").await?;
        self.wait(cx, "the sidebar's 添加邮箱 opened 添加邮箱账号", 10, |app| app.add_account_open()).await?;
        self.update(cx, fill)?;
        let form = self.receive_only_form(cx)?;
        if form != both {
            return Err(format!("添加邮箱账号 opened again with {form:?}"));
        }
        probe::click(cx, "add-account-submit").await?;
        self.wait(cx, "添加邮箱 added the second mailbox", 60, |app| !app.add_account_open() && app.mailbox.accounts.len() == 2).await?;
        let second = self.update(cx, |app, _, _| app.mailbox.accounts.iter().find(|a| a.id != first).map(|a| a.id.clone()))?.ok_or("no second mailbox")?;
        let stored = self.stored(cx, &second)?.server_config;
        if stored.receive_only || stored.smtp_host != "127.0.0.1" || stored.smtp_port != smtp {
            return Err(format!("the second mailbox was stored as {stored:?}"));
        }
        self.ask(cx, "the mailbox that sends is added", "sending").await?;
        println!("[accounts-e2e] the mailbox added with 仅收信 clear kept its SMTP server");
        self.create_folders(&second, cx).await?;
        // Settings › 账号: the tag on the first only.
        self.open_accounts_page(cx).await?;
        probe::bounds(cx, &format!("account-edit-{second}"), 10).await?;
        probe::bounds(cx, &format!("account-receive-only-{first}"), 10).await?;
        if self.drawn(cx, &format!("account-receive-only-{second}")).await {
            return Err("Settings › 账号 tagged the mailbox that sends 仅收信".into());
        }
        let tagged = self.update(cx, |app, _, _| {
            app.mail.details.iter().map(|d| (d.id == first, d.receive_only, d.smtp_host.clone())).collect::<Vec<_>>()
        })?;
        if !tagged.contains(&(true, true, String::new())) || !tagged.contains(&(false, false, "127.0.0.1".into())) {
            return Err(format!("the account page read {tagged:?}"));
        }
        println!("[accounts-e2e] Settings › 账号 tagged the 仅收信 mailbox and not the other");
        self.sending_on_and_off(&first, smtp, cx).await
    }

    /// Both test mailboxes share a server, so check the selected account in the dialog too.
    async fn create_folders(&self, account: &str, cx: &mut AsyncWindowContext) -> Result<(), String> {
        use crate::app::multiselect_e2e::right_click;
        self.update(cx, |app, window, cx| app.select_account(None, window, cx))?;
        probe::click(cx, "folders-summary").await?;
        let row = probe::bounds(cx, &format!("folders-of-{account}"), 10).await?;
        right_click(cx, row.center()).await?;
        probe::key(cx, "down enter").await?;
        probe::bounds(cx, &format!("creating-in-{account}"), 10).await?;
        probe::key(cx, "b i l l s x").await?;
        probe::key(cx, if cfg!(target_os = "macos") { "cmd-z enter" } else { "ctrl-z enter" }).await?;
        let folder_id = |app: &WaftApp, path: &[&str]| {
            app.mailbox.folders.iter()
                .find(|f| f.account_id == account && f.path_segments.as_deref().is_some_and(|p| p == path))
                .map(|f| f.id.clone())
        };
        self.wait(cx, "the root folder appeared", 30, |app| folder_id(app, &["bills"]).is_some()).await?;
        let id = self.update(cx, |app, _, _| folder_id(app, &["bills"]))?.ok_or("missing bills folder")?;
        let row = probe::bounds(cx, &format!("label-{id}"), 10).await?;
        right_click(cx, row.center()).await?;
        probe::click(cx, "new-subfolder").await?;
        probe::bounds(cx, &format!("creating-in-{account}"), 10).await?;
        probe::key(cx, "t a x enter").await?;
        self.wait(cx, "the subfolder appeared under bills", 30, |app| folder_id(app, &["bills", "tax"]).is_some()).await?;

        // With the parent folded, pick the same action from the keyboard. Saving reveals the child.
        probe::click(cx, &format!("fold-{id}")).await?;
        let row = probe::bounds(cx, &format!("label-{id}"), 10).await?;
        right_click(cx, row.center()).await?;
        probe::key(cx, "down enter").await?;
        probe::bounds(cx, &format!("creating-in-{account}"), 10).await?;
        probe::key(cx, "v a t enter").await?;
        self.wait(cx, "the second child was created", 30, |app| folder_id(app, &["bills", "vat"]).is_some()).await?;
        let vat = self.update(cx, |app, _, _| folder_id(app, &["bills", "vat"]))?.ok_or("missing vat folder")?;
        probe::bounds(cx, &format!("label-{vat}"), 10).await?;
        Ok(())
    }

    /// 收发服务器 on the 仅收信 mailbox `id`: 开启发信 with a server that isn't there (refused,
    /// nothing saved), then with the right one; then sending switched off again. Its mail stays.
    async fn sending_on_and_off(&self, id: &str, smtp: u16, cx: &mut AsyncWindowContext) -> Result<(), String> {
        let before = self.stored(cx, id)?.server_config;
        let form = |cx: &mut AsyncWindowContext| {
            self.update(cx, |app, _, cx| {
                let form = app.mail.accounts_page.servers.as_ref().filter(|f| !f.closing)?;
                Some((form.account.clone(), form.sending, form.host.read(cx).text().to_owned(), form.port.read(cx).text().to_owned(), form.tls.clone(), form.error.clone()))
            })
        };
        let port = |cx: &mut AsyncWindowContext, text: String| {
            self.update(cx, move |app, _, cx| {
                if let Some(form) = app.mail.accounts_page.servers.as_ref() {
                    form.port.clone().update(cx, |f, cx| f.set_text(&text, cx));
                }
            })
        };
        probe::click(cx, &format!("enable-sending-{id}")).await?;
        self.wait(cx, "开启发信 opened 收发服务器", 10, |app| app.mail.accounts_page.servers.is_some()).await?;
        probe::bounds(cx, "server-smtp-host", 10).await?;
        let opened = form(cx)?;
        let expected = Some((id.to_owned(), true, "127.0.0.1".to_owned(), "465".to_owned(), "tls".to_owned(), None));
        if opened != expected {
            return Err(format!("开启发信 opened 收发服务器 with {opened:?}"));
        }
        // Nothing listens on port 1.
        port(cx, "1".into())?;
        probe::click(cx, "servers-save").await?;
        self.wait(cx, "验证并保存 with a server that isn't there was refused", 60, |app| {
            app.mail.accounts_page.servers.as_ref().is_some_and(|f| !f.saving && f.error.is_some())
        })
        .await?;
        if self.stored(cx, id)?.server_config != before {
            return Err("a refused SMTP server was saved".into());
        }
        println!("[accounts-e2e] an SMTP server that didn't answer was not saved: {}", form(cx)?.and_then(|f| f.5).unwrap_or_default());
        port(cx, smtp.to_string())?;
        probe::click(cx, "servers-save").await?;
        self.wait(cx, "验证并保存 turned sending on", 60, |app| {
            app.mail.accounts_page.servers.is_none() && app.mail.details.iter().any(|a| a.id == id && !a.receive_only)
        })
        .await?;
        let stored = self.stored(cx, id)?.server_config;
        let mut on = before.clone();
        (on.receive_only, on.smtp_host, on.smtp_port, on.smtp_tls) = (false, "127.0.0.1".into(), smtp, "tls".into());
        if stored != on || self.drawn(cx, &format!("account-receive-only-{id}")).await {
            return Err(format!("with sending on the mailbox was stored as {stored:?}, tag drawn: {}", self.drawn(cx, &format!("account-receive-only-{id}")).await));
        }
        self.ask(cx, "sending is turned on", "sending-on").await?;
        println!("[accounts-e2e] 开启发信 verified the SMTP server, saved it and took the 仅收信 tag away");
        // Off again, with the server button and the switch.
        probe::click(cx, &format!("account-servers-{id}")).await?;
        self.wait(cx, "the server button opened 收发服务器", 10, |app| app.mail.accounts_page.servers.is_some()).await?;
        probe::bounds(cx, "server-smtp-host", 10).await?;
        let opened = form(cx)?;
        if opened != Some((id.to_owned(), true, "127.0.0.1".to_owned(), smtp.to_string(), "tls".to_owned(), None)) {
            return Err(format!("the server button opened 收发服务器 with {opened:?}"));
        }
        probe::click(cx, "server-sending").await?;
        self.wait(cx, "用这个邮箱发信 switched off", 10, |app| app.mail.accounts_page.servers.as_ref().is_some_and(|f| !f.sending)).await?;
        if self.drawn(cx, "server-smtp-host").await {
            return Err("用这个邮箱发信 off left the SMTP fields".into());
        }
        probe::click(cx, "servers-save").await?;
        self.wait(cx, "保存 turned sending off", 30, |app| {
            app.mail.accounts_page.servers.is_none() && app.mail.details.iter().any(|a| a.id == id && a.receive_only)
        })
        .await?;
        probe::bounds(cx, &format!("account-receive-only-{id}"), 10).await?;
        let stored = self.stored(cx, id)?.server_config;
        if stored != before {
            return Err(format!("with sending off again the mailbox was stored as {stored:?}, not {before:?}"));
        }
        self.ask(cx, "sending is turned off", "sending-off").await?;
        if self.update(cx, |app, _, _| thread_by_subject(app, "Quarterly plan").is_none())? {
            return Err("turning sending on and off lost the mailbox's mail".into());
        }
        println!("[accounts-e2e] sending switched off again: 仅收信 as before, its mail still listed");
        Ok(())
    }

    /// 通用 in Settings, opened with ⌘, from the window.
    async fn open_general_page(&self, cx: &mut AsyncWindowContext) -> Result<(), String> {
        probe::key(cx, "cmd-,").await?;
        self.wait(cx, "⌘, opened Settings", 10, |app| app.settings.open).await?;
        self.update(cx, |app, window, cx| {
            app.select_settings_page(Page::General, window, cx);
            // Scrolled to, as a person would: 网络代理 is the page's last card.
            app.show_proxy_card(cx);
        })?;
        cx.background_executor().timer(Duration::from_millis(400)).await;
        Ok(())
    }

    /// 测试连接 pressed: each server asked and whether it answered (with what went wrong).
    async fn try_proxy(&self, what: &str, cx: &mut AsyncWindowContext) -> Result<Vec<(String, Option<String>)>, String> {
        probe::click(cx, "proxy-test").await?;
        self.wait(cx, what, 60, |app| matches!(app.settings.proxy.tried, Some(Tried::Answers(_) | Tried::Failed(_)))).await?;
        self.update(cx, |app, _, _| match &app.settings.proxy.tried {
            Some(Tried::Answers(answers)) => Ok(answers.iter().map(|a| (a.host.clone(), a.answered.clone().err())).collect()),
            Some(Tried::Failed(e)) => Err(e.clone()),
            _ => Err("the answers went".to_owned()),
        })?
    }

    /// `mail-proxy-e2e` (see the top of this file).
    async fn proxy(&self, port: u16, closed: u16, cx: &mut AsyncWindowContext) -> Result<(), String> {
        let stored = |cx: &mut AsyncWindowContext| {
            self.update(cx, |app, _, _| app.mailbox.core.as_ref().and_then(|core| core.settings().ok()).map(|s| s.network_proxy))?.ok_or("no settings".to_owned())
        };
        let choose = |cx: &mut AsyncWindowContext, mode: &'static str| self.update(cx, move |app, window, cx| app.choose_setting("proxy-mode", mode.to_owned(), window, cx));
        self.wait(cx, "添加邮箱账号 opened by itself on the empty data folder", 10, |app| app.add_account_open()).await?;
        self.update(cx, |app, window, cx| app.close_add_account(window, cx))?;
        self.wait(cx, "添加邮箱账号 closed", 10, |app| !app.add_account_open()).await?;
        self.open_general_page(cx).await?;
        let direct = NetworkProxy::default();
        if stored(cx)? != direct {
            return Err(format!("a new data folder starts with {:?}", stored(cx)?));
        }
        choose(cx, "manual")?;
        probe::click(cx, "proxy-host").await?;
        probe::key(cx, "1 2 7 . 0 . 0 . 1").await?;
        probe::click(cx, "proxy-port").await?;
        // Leaked: a few bytes, in a test.
        let digits: &'static str = port.to_string().chars().map(String::from).collect::<Vec<_>>().join(" ").leak();
        probe::key(cx, digits).await?;
        if self.try_proxy("测试连接 without a mailbox answered", cx).await? != [] {
            return Err("测试连接 without a mailbox asked a server".into());
        }
        if stored(cx)? != direct {
            return Err("手动设置 was used before 保存".into());
        }
        println!("[accounts-e2e] the proxy typed is not used before 保存");
        probe::click(cx, "proxy-save").await?;
        let typed = NetworkProxy { mode: "manual".into(), kind: "socks5".into(), host: "127.0.0.1".into(), port };
        if stored(cx)? != typed {
            return Err(format!("保存 stored {:?}", stored(cx)?));
        }
        self.update(cx, |app, window, cx| app.close_settings(window, cx))?;
        probe::click(cx, "add-account").await?;
        self.wait(cx, "the sidebar's 添加邮箱 opened 添加邮箱账号", 10, |app| app.add_account_open()).await?;
        self.update(cx, |app, window, cx| {
            app.choose_preset("customImap", window, cx);
            app.fill_add_account(E2E_USER, E2E_PASSWORD, Some(("imap.mail.test", 993, "smtp.mail.test", 465)), cx);
        })?;
        probe::click(cx, "add-account-submit").await?;
        self.wait(cx, "添加邮箱 added the mailbox through the proxy", 60, |app| !app.add_account_open() && !app.mailbox.accounts.is_empty()).await?;
        self.wait(cx, "the mailbox behind the proxy synced", 60, |app| thread_by_subject(app, "Quarterly plan").is_some()).await?;
        println!("[accounts-e2e] a mailbox was added and synced through the proxy");
        self.open_general_page(cx).await?;
        let answers = self.try_proxy("测试连接 answered", cx).await?;
        if answers != [("imap.mail.test".to_owned(), None)] {
            return Err(format!("测试连接 through the proxy found {answers:?}"));
        }
        println!("[accounts-e2e] 测试连接 reached the mailbox's server");
        self.update(cx, move |app, _, cx| {
            if let Some(form) = &app.settings.proxy.form {
                form.port.clone().update(cx, |f, cx| f.set_text(&closed.to_string(), cx));
            }
        })?;
        let answers = self.try_proxy("测试连接 with a closed port answered", cx).await?;
        let named = |e: &String| e.starts_with(&format!("无法连接代理 127.0.0.1:{closed}"));
        if !matches!(answers.as_slice(), [(host, Some(e))] if host == "imap.mail.test" && named(e)) {
            return Err(format!("测试连接 with a closed port found {answers:?}"));
        }
        if stored(cx)? != typed {
            return Err("测试连接 saved what it tried".into());
        }
        println!("[accounts-e2e] a proxy that isn't there is named: {}", answers[0].1.clone().unwrap_or_default());
        choose(cx, "direct")?;
        let kept = NetworkProxy { mode: "direct".into(), ..typed.clone() };
        if stored(cx)? != kept || self.drawn(cx, "proxy-host").await {
            return Err(format!("直接连接 stored {:?}", stored(cx)?));
        }
        choose(cx, "manual")?;
        if stored(cx)? != typed {
            return Err(format!("手动设置 again stored {:?}", stored(cx)?));
        }
        println!("[accounts-e2e] 直接连接 and back kept the proxy's address");
        self.own_network(cx).await
    }

    /// 网络连接 in the only mailbox's panel (see the top of this file).
    async fn own_network(&self, cx: &mut AsyncWindowContext) -> Result<(), String> {
        let id = self.update(cx, |app, window, cx| {
            app.select_settings_page(Page::Accounts, window, cx);
            app.mail.details.first().map(|a| a.id.clone())
        })?;
        let id = id.ok_or("no mailbox")?;
        let chosen = |cx: &mut AsyncWindowContext| {
            self.update(cx, |app, _, _| {
                let stored = app.mailbox.core.as_ref().and_then(|core| core.settings().ok()).map(|s| s.account_network);
                (stored.unwrap_or_default().into_iter().collect::<Vec<_>>(), app.settings.values.account_network.len())
            })
        };
        let sync = |cx: &mut AsyncWindowContext| {
            let id = id.clone();
            self.update(cx, move |app, _, _| app.mailbox.core.as_ref().map(|core| core.sync_account(Some(&id)))).map(|task| task.expect("a mailbox"))
        };
        probe::click(cx, &format!("account-servers-{id}")).await?;
        self.wait(cx, "the server button opened the panel", 10, |app| app.mail.accounts_page.servers.is_some()).await?;
        probe::click(cx, "account-network").await?;
        self.wait(cx, "网络连接 opened its list", 10, |app| app.settings.select.is_some()).await?;
        probe::key(cx, "down").await?;
        probe::key(cx, "enter").await?;
        self.wait(cx, "直接连接 was chosen", 10, |app| !app.settings.values.account_network.is_empty()).await?;
        if chosen(cx)? != (vec![(id.clone(), "direct".to_owned())], 1) {
            return Err(format!("直接连接 stored {:?}", chosen(cx)?));
        }
        // The panel stays, for a look at what it says now.
        if self.update(cx, |app, _, _| app.mail.accounts_page.servers.is_none())? {
            return Err("choosing 网络连接 closed the panel".into());
        }
        match sync(cx)?.await {
            Err(e) if !e.message().contains("代理") => {}
            other => return Err(format!("directly, a server only the proxy can find gave {other:?}")),
        }
        println!("[accounts-e2e] 直接连接 for one mailbox left the proxy out");
        probe::click(cx, "account-network").await?;
        self.wait(cx, "网络连接 opened its list again", 10, |app| app.settings.select.is_some()).await?;
        probe::key(cx, "up").await?;
        probe::key(cx, "enter").await?;
        self.wait(cx, "跟随通用设置 was chosen", 10, |app| app.settings.values.account_network.is_empty()).await?;
        if chosen(cx)? != (vec![], 0) {
            return Err(format!("跟随通用设置 stored {:?}", chosen(cx)?));
        }
        sync(cx)?.await.map_err(|e| format!("跟随通用设置 did not sync through the proxy: {}", e.message()))?;
        println!("[accounts-e2e] 跟随通用设置 synced through the proxy again");
        probe::click(cx, &format!("account-servers-{id}")).await?;
        self.wait(cx, "the server button closed the panel", 10, |app| app.mail.accounts_page.servers.is_none()).await
    }

    /// Opening the dialog must not show a tooltip that consumes the first Escape.
    async fn close_add_account(&self, cx: &mut AsyncWindowContext, way: &str) -> Result<(), String> {
        self.wait(cx, &format!("{way} opened 添加邮箱账号"), 10, |app| app.add_account_open()).await?;
        probe::key(cx, "escape").await?;
        self.wait(cx, "the first Escape closed the account dialog", 10, |app| !app.add_account_open()).await
    }

    /// Waits until the syncs started so far are over: the background sync has picked the
    /// mailbox up (`BACKGROUND_PICKUP`), then a sync of its own is queued behind those and
    /// awaited. The next background sync is a minute away, so it doesn't change the mailbox
    /// (its database pages, or a mail deleted on the server) in the middle of the next steps.
    async fn settle_syncs(&self, account: &str, cx: &mut AsyncWindowContext) -> Result<(), String> {
        let since = self.added.get().map_or(Duration::ZERO, |added| added.elapsed());
        if let Some(left) = BACKGROUND_PICKUP.checked_sub(since) {
            cx.background_executor().timer(left).await;
        }
        let sync = self.update(cx, |app, _, _| app.mail_running().map(|core| core.sync_account(Some(account))))?.ok_or("mail is not running")?;
        sync.await.map_err(|e| format!("the sync failed: {}", e.message()))?;
        println!("[accounts-e2e] the syncs so far are over");
        Ok(())
    }

    async fn open_accounts_page(&self, cx: &mut AsyncWindowContext) -> Result<(), String> {
        if !self.update(cx, |app, _, _| app.settings.open)? {
            probe::key(cx, "cmd-,").await?;
            self.wait(cx, "⌘, opened Settings", 10, |app| app.settings.open).await?;
        }
        self.update(cx, |app, window, cx| app.select_settings_page(Page::Accounts, window, cx))?;
        self.wait(cx, "Settings › 账号 shows", 10, |app| app.settings.page == Page::Accounts).await
    }

    async fn accounts(&self, account: &str, cx: &mut AsyncWindowContext) -> Result<(), String> {
        // Every way in to 添加邮箱账号.
        probe::click(cx, "add-account").await?;
        self.close_add_account(cx, "the sidebar's 添加邮箱").await?;
        probe::click(cx, "account-button").await?;
        probe::bounds(cx, "account-add", 10).await?;
        println!("[accounts-e2e] the account popover opened");
        probe::click(cx, "account-add").await?;
        self.close_add_account(cx, "the popover's 添加邮箱账号…").await?;
        probe::key(cx, "cmd-k").await?;
        self.wait(cx, "⌘K opened the palette", 10, |app| app.palette.is_some()).await?;
        probe::key(cx, "t j z h").await?;
        self.wait(cx, "\"tjzh\" highlights 添加新邮箱账号", 10, |app| app.palette_active() == Some("cmd:account-add")).await?;
        probe::key(cx, "enter").await?;
        self.close_add_account(cx, "the palette's 添加新邮箱账号").await?;
        self.open_accounts_page(cx).await?;
        probe::click(cx, "settings-add-account").await?;
        self.wait(cx, "Settings closed for it", 10, |app| !app.settings.open).await?;
        self.close_add_account(cx, "Settings › 账号's 添加邮箱账号").await?;

        // 本地存储, with a 30-day range: the old mail's large body is outside it.
        self.open_accounts_page(cx).await?;
        self.update(cx, |app, window, cx| app.choose_setting("sync-range", "30".into(), window, cx))?;
        self.wait(cx, "the range is 30 days", 10, |app| app.settings.values.sync_window_days == Some(30)).await?;
        // The cleanups below expect the mailbox as they leave it (no pages freed by a sync, the
        // budget mail still listed after it leaves the server).
        self.settle_syncs(account, cx).await?;
        probe::click(cx, "storage-toggle").await?;
        self.wait(cx, "管理 opened 本地存储", 10, |app| app.mail.accounts_page.storage.open).await?;
        // Counted again until the saved range is read (the panel counts as it opens).
        let started = Instant::now();
        loop {
            let counted = self.update(cx, |app, _, cx| {
                app.load_storage_info(cx);
                app.mail.accounts_page.storage.info.as_ref().is_some_and(|(_, info)| info.older_bodies > 0 && info.attachment_bytes > 0)
            })?;
            if counted {
                println!("[accounts-e2e] 本地存储 counts the old body and the cached attachments");
                break;
            }
            if started.elapsed() > Duration::from_secs(20) {
                return Err("本地存储 never counted the old body".into());
            }
            cx.background_executor().timer(Duration::from_millis(200)).await;
        }
        probe::click(cx, "storage-bodies").await?;
        self.wait(cx, "清理旧邮件正文 asks first", 10, |app| app.mail.accounts_page.storage.confirm == Some(true)).await?;
        probe::click(cx, "storage-confirm").await?;
        self.wait(cx, "确认清理 freed the body: 已释放 … 本地空间", 60, |app| toast_titled(app, "已释放 {0} 本地空间")).await?;
        self.wait(cx, "the panel counts again", 20, |app| {
            let storage = &app.mail.accounts_page.storage;
            !storage.busy && storage.info.as_ref().is_some_and(|(_, info)| info.older_bodies == 0)
        })
        .await?;

        self.ask(cx, "hide the budget mail", "hidden").await?;
        probe::click(cx, "storage-attachments").await?;
        self.wait(cx, "清理附件缓存 asks first", 10, |app| app.mail.accounts_page.storage.confirm == Some(false)).await?;
        probe::click(cx, "storage-confirm").await?;
        self.wait(cx, "确认清理 removed the empty attachment: 已清理本地内容，数据库空间可供复用", 60, |app| {
            toast_titled(app, "已清理本地内容，数据库空间可供复用")
        })
        .await?;
        self.wait(cx, "the panel counts again", 20, |app| {
            let storage = &app.mail.accounts_page.storage;
            !storage.busy && storage.confirm.is_none() && storage.info.as_ref().is_some_and(|(_, info)| info.attachment_bytes > 0)
        })
        .await?;
        probe::click(cx, "storage-attachments").await?;
        self.wait(cx, "清理附件缓存 asks again", 10, |app| app.mail.accounts_page.storage.confirm == Some(false)).await?;
        probe::click(cx, "storage-confirm").await?;
        self.wait(cx, "确认清理 found nothing to remove: 当前没有可清理的本地副本", 60, |app| toast_titled(app, "当前没有可清理的本地副本")).await?;
        self.update(cx, |app, window, cx| app.close_settings(window, cx))?;

        // An archive whose confirmation is lost waits for review.
        self.ask(cx, "drop the next move reply", "move").await?;
        let thread = self.update(cx, |app, _, _| thread_by_subject(app, "Quarterly plan"))?.ok_or("no Quarterly plan")?;
        self.update(cx, |app, window, cx| {
            app.select_thread(&thread);
            window.focus(&app.focus, cx);
            cx.notify();
        })?;
        probe::key(cx, "e").await?;
        self.wait(cx, "E archived it", 10, |app| thread_by_subject(app, "Quarterly plan").is_none()).await?;
        self.wait(cx, "the strip asks to 去处理 the unconfirmed move", 60, |app| {
            let lang = app.lang;
            matches!(app.strip_view(), Some(StripView::Status { retry: Some((label, MailAction::OpenAccountSettings)), .. }) if label == lang.t("去处理"))
        })
        .await?;
        probe::click(cx, "sync-retry").await?;
        self.wait(cx, "去处理 opened Settings › 账号 with the move to review", 20, |app| {
            app.settings.open && app.settings.page == Page::Accounts && app.mail.accounts_page.review.iter().any(|op| op.account_id == account)
        })
        .await?;
        let op = self.update(cx, |app, _, _| app.mail.accounts_page.review.first().map(|op| (op.id.clone(), op.action.clone(), op.reason.clone())))?;
        let (op_id, action, reason) = op.ok_or("nothing to review")?;
        println!("[accounts-e2e] to review: {action}: {reason}");
        probe::click(cx, &format!("review-dismiss-{op_id}")).await?;
        self.wait(cx, "采用服务器状态 settled it and the mailbox synced", 60, |app| {
            app.mail.accounts_page.review.is_empty() && app.mail.statuses.iter().any(|s| s.account_id == account && s.state == "idle" && !s.needs_review)
        })
        .await?;
        Ok(())
    }

    async fn review_retry(&self, account: &str, cx: &mut AsyncWindowContext) -> Result<(), String> {
        self.ask(cx, "refuse flag changes", "refuse").await?;
        let thread = self.update(cx, |app, _, _| thread_by_subject(app, "Quarterly plan"))?.ok_or("no Quarterly plan")?;
        self.update(cx, |app, window, cx| {
            app.select_thread(&thread);
            window.focus(&app.focus, cx);
            cx.notify();
        })?;
        probe::key(cx, "s").await?;
        self.wait(cx, "S starred it", 10, |app| app.mailbox.threads.iter().any(|t| t.id == thread && t.starred)).await?;
        // Five refusals, 15, 30, 45 and 60 s apart; 立即同步 tries whatever is due.
        let started = Instant::now();
        loop {
            let review = self.update(cx, |app, _, _| app.mail.statuses.iter().any(|s| s.account_id == account && s.needs_review))?;
            if review {
                println!("[accounts-e2e] the star waits for review after {} s", started.elapsed().as_secs());
                break;
            }
            if started.elapsed() > Duration::from_secs(300) {
                return Err("the refused star never waited for review".into());
            }
            self.update(cx, |app, window, cx| app.run_mail_action(MailAction::SyncNow(Some(account.to_owned())), window, cx))?;
            cx.background_executor().timer(Duration::from_secs(3)).await;
        }
        self.ask(cx, "take flag changes again", "take").await?;
        probe::click(cx, "sync-retry").await?;
        self.wait(cx, "去处理 opened Settings › 账号 with the star to review", 20, |app| {
            app.settings.open && app.mail.accounts_page.review.iter().any(|op| op.account_id == account && op.retryable)
        })
        .await?;
        let op = self.update(cx, |app, _, _| app.mail.accounts_page.review.first().map(|op| (op.id.clone(), op.reason.clone())))?;
        let (op_id, reason) = op.ok_or("nothing to review")?;
        println!("[accounts-e2e] to review: {reason}");
        probe::click(cx, &format!("review-retry-{op_id}")).await?;
        self.wait(cx, "重新提交 took it off the list", 20, |app| app.mail.accounts_page.review.is_empty()).await?;
        // It goes with the next round.
        let started = Instant::now();
        loop {
            let left = self.update(cx, |app, _, _| app.mail_running().map(|core| core.count_pending_ops(Some(account))))?;
            if matches!(left, Some(Ok(0))) {
                println!("[accounts-e2e] the star was sent");
                return Ok(());
            }
            if started.elapsed() > Duration::from_secs(120) {
                return Err(format!("the star was not sent: {left:?}"));
            }
            self.update(cx, |app, window, cx| app.run_mail_action(MailAction::SyncNow(Some(account.to_owned())), window, cx))?;
            cx.background_executor().timer(Duration::from_secs(3)).await;
        }
    }
}

impl WaftApp {
    /// `--demo mail-groups-e2e` with a new `--data-dir` and `--seed` (the two sample mailboxes,
    /// no mail servers; tests/accounts_app_e2e.rs runs it): in Settings › 账号 each mailbox is
    /// put in a group typed into 编辑邮箱's 邮箱分组 and saved (home, work). In the first one's
    /// editor again a click in the field shows the suggestions; emptied (⌘A ⌫) it suggests both;
    /// ↓ stops at the last, ↑ moves back, and Return takes the highlighted one without saving
    /// or closing the editor; typing filters them; a click on a row takes it; 保存资料 saves it.
    /// Prints `[accounts-e2e] PASS` and quits, or `… FAIL: …` and exits with status 1.
    pub(super) fn groups_e2e_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mailbox.core.is_none() || self.mailbox.accounts.len() < 2 || self.mailbox.accounts.iter().any(|a| !a.group.is_empty()) {
            println!("[accounts-e2e] FAIL: needs a new --data-dir with --seed");
            std::process::exit(1);
        }
        probe::start();
        cx.spawn_in(window, async move |this, cx| {
            let run = Groups { this: this.clone() };
            match run.run(cx).await {
                Ok(()) => {
                    println!("[accounts-e2e] PASS");
                    cx.update(|_, cx| cx.quit()).ok();
                }
                Err(e) => {
                    let shown = this
                        .update(cx, |app, cx| format!("suggestions {:?}; 邮箱分组 {:?}; toasts {:?}", suggestions(app), group_field(app, cx), app.toast_titles()))
                        .unwrap_or_default();
                    println!("[accounts-e2e] FAIL: {e} ({shown})");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    }
}

/// The suggestions under 邮箱分组 and the highlighted one, while they show.
fn suggestions(app: &WaftApp) -> Option<(Vec<String>, Option<usize>)> {
    let editor = app.mail.accounts_page.editor.as_ref().filter(|e| !e.closing)?;
    editor.groups.as_ref().map(|list| (list.items.clone(), list.highlighted))
}

/// What 邮箱分组 holds while an editor is open.
fn group_field(app: &WaftApp, cx: &gpui::App) -> Option<String> {
    let editor = app.mail.accounts_page.editor.as_ref().filter(|e| !e.closing)?;
    Some(editor.group.read(cx).text().to_owned())
}

/// Both groups suggested, in either order.
fn both(app: &WaftApp) -> bool {
    suggestions(app).is_some_and(|(mut items, _)| {
        items.sort();
        items == ["home", "work"]
    })
}

struct Groups {
    this: WeakEntity<WaftApp>,
}

impl Groups {
    async fn wait(&self, cx: &mut AsyncWindowContext, what: &str, mut check: impl FnMut(&WaftApp, &gpui::App) -> bool) -> Result<(), String> {
        let started = Instant::now();
        loop {
            if self.this.update(cx, |app, cx| check(app, cx)).map_err(closed)? {
                println!("[accounts-e2e] {what}");
                return Ok(());
            }
            if started.elapsed() > Duration::from_secs(10) {
                return Err(format!("timed out waiting for: {what}"));
            }
            cx.background_executor().timer(Duration::from_millis(50)).await;
        }
    }

    fn read<R>(&self, cx: &mut AsyncWindowContext, f: impl FnOnce(&WaftApp) -> R) -> Result<R, String> {
        self.this.update(cx, |app, _| f(app)).map_err(closed)
    }

    /// 编辑邮箱 clicked on the mailbox's row.
    async fn open_editor(&self, cx: &mut AsyncWindowContext, id: &str) -> Result<(), String> {
        probe::click(cx, &format!("account-edit-{id}")).await?;
        self.wait(cx, &format!("编辑邮箱 opened {id}'s editor"), |app, _| {
            app.mail.accounts_page.editor.as_ref().is_some_and(|e| e.account == id && !e.closing)
        })
        .await
    }

    /// 保存资料 clicked: the editor closes, 已保存 shows and the mailbox is in `group`.
    async fn save(&self, cx: &mut AsyncWindowContext, id: &str, group: &str) -> Result<(), String> {
        probe::click(cx, "profile-save").await?;
        self.wait(cx, &format!("保存资料 put {id} in {group}"), |app, _| {
            app.mail.accounts_page.editor.is_none()
                && toast_titled(app, "已保存")
                && app.mailbox.accounts.iter().any(|a| a.id == id && a.group == group)
                && app.settings.values.account_organization.get(id).is_some_and(|o| o.group == group)
        })
        .await
    }

    async fn run(&self, cx: &mut AsyncWindowContext) -> Result<(), String> {
        probe::key(cx, "cmd-,").await?;
        self.wait(cx, "⌘, opened Settings", |app, _| app.settings.open).await?;
        self.this.update_in(cx, |app, window, cx| app.select_settings_page(Page::Accounts, window, cx)).map_err(closed)?;
        self.wait(cx, "Settings › 账号 lists the two sample mailboxes", |app, _| app.settings.page == Page::Accounts && app.mail.details.len() >= 2).await?;
        let ids: Vec<String> = self.read(cx, |app| app.mail.details.iter().take(2).map(|a| a.id.clone()).collect())?;
        for (id, group, keys) in [(&ids[0], "home", "h o m e"), (&ids[1], "work", "w o r k")] {
            self.open_editor(cx, id).await?;
            probe::click(cx, "profile-group").await?;
            probe::key(cx, keys).await?;
            self.wait(cx, &format!("{group} typed into 邮箱分组"), |app, cx| group_field(app, cx).as_deref() == Some(group)).await?;
            self.save(cx, id, group).await?;
        }
        let first = &ids[0];
        self.open_editor(cx, first).await?;
        probe::click(cx, "profile-group").await?;
        self.wait(cx, "a click in 邮箱分组 shows its suggestions", |app, _| suggestions(app).is_some()).await?;
        probe::key(cx, "cmd-a backspace").await?;
        self.wait(cx, "emptied, it suggests both groups, none highlighted", |app, _| both(app) && suggestions(app).is_some_and(|(_, lit)| lit.is_none())).await?;
        // ↑/↓ move the highlight without wrapping.
        probe::key(cx, "down down down").await?;
        self.wait(cx, "↓ stops at the last suggestion", |app, _| suggestions(app).is_some_and(|(_, lit)| lit == Some(1))).await?;
        probe::key(cx, "up").await?;
        self.wait(cx, "↑ moves back to the first", |app, _| suggestions(app).is_some_and(|(_, lit)| lit == Some(0))).await?;
        if self.read(cx, |app| suggestions(app).is_some_and(|(items, _)| items[0] != "home"))? {
            probe::key(cx, "down").await?;
        }
        self.wait(cx, "home is highlighted", |app, _| suggestions(app).is_some_and(|(items, lit)| lit.and_then(|i| items.get(i)).is_some_and(|g| g == "home"))).await?;
        probe::key(cx, "enter").await?;
        self.wait(cx, "Return took home: the field holds it, the list closed, the editor still open and unsaved", |app, cx| {
            group_field(app, cx).as_deref() == Some("home") && suggestions(app).is_none() && !app.mail.accounts_page.profile_saving
        })
        .await?;
        // Typing filters them; a click takes one.
        probe::key(cx, "cmd-a backspace r").await?;
        self.wait(cx, "typing r leaves work", |app, _| suggestions(app).is_some_and(|(items, _)| items == ["work"])).await?;
        probe::key(cx, "backspace").await?;
        self.wait(cx, "emptied again, both are suggested", |app, _| both(app)).await?;
        let row = self.read(cx, |app| suggestions(app).and_then(|(items, _)| items.iter().position(|g| g == "work")))?.ok_or("work is not suggested")?;
        probe::click(cx, &format!("group-suggestion-{row}")).await?;
        self.wait(cx, "a click took work: the field holds it and the list closed", |app, cx| {
            group_field(app, cx).as_deref() == Some("work") && suggestions(app).is_none()
        })
        .await?;
        self.save(cx, first, "work").await
    }
}
