//! `--demo mail-accounts-e2e:<IMAP port>:<SMTP port>` and `mail-review-retry-e2e:…`, with a new
//! `--data-dir` (tests/accounts_app_e2e.rs runs them against loopback servers). Buttons are
//! pressed with real clicks and keys (`probe`): the window's hit test and key bindings decide
//! what they reach.
//!
//! `mail-accounts-e2e`: 添加邮箱账号 opens by itself on the empty data folder and adds the
//! mailbox; then each way in opens it again and Escape closes it: the sidebar's 添加邮箱, the
//! account popover's 添加邮箱账号…, the palette (⌘K, "tjzh", Enter) and Settings › 账号's
//! 添加邮箱账号. In 本地存储 (管理): 清理旧邮件正文 frees a large old body (已释放 … 本地空间);
//! with one mail gone from the server, 清理附件缓存 removes the empty attachment that can still
//! be downloaded (已清理本地内容，数据库空间可供复用), then finds nothing it may remove
//! (当前没有可清理的本地副本). An archive whose confirmation is lost (the connection drops after
//! UID MOVE) waits for review: the strip's 去处理 opens Settings › 账号, where 采用服务器状态
//! settles it.
//!
//! `mail-review-retry-e2e`: a star the server refuses five times waits for review; once the
//! server takes flags again, 重新提交 sends it.
//!
//! The test is asked for each change on the servers with a line on stdout and answers with a
//! file in `WAFT_E2E_ACK_DIR`. Every toast shown is printed (`[accounts-e2e] toast: …`). Prints
//! `[accounts-e2e] PASS` and quits, or `… FAIL: …` with what the window showed and exits with
//! status 1.

use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};

use super::{probe, thread_by_subject, toast_titled, wait_for, MailAction, StripView, E2E_PASSWORD, E2E_USER};
use crate::app::settings::values::Page;
use crate::app::WaftApp;

impl WaftApp {
    pub(super) fn accounts_e2e_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let retry = demo.starts_with("mail-review-retry-e2e");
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
            let result = match run.add_account(imap, smtp, cx).await {
                Ok(account) if retry => run.review_retry(&account, cx).await,
                Ok(account) => run.accounts(&account, cx).await,
                Err(e) => Err(e),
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

    /// 添加邮箱账号 open by itself on the empty data folder; the loopback mailbox added in it,
    /// synced and listed. Returns its id.
    async fn add_account(&self, imap: u16, smtp: u16, cx: &mut AsyncWindowContext) -> Result<String, String> {
        self.wait(cx, "添加邮箱账号 opened by itself on the empty data folder", 10, |app| app.add_account_open()).await?;
        self.update(cx, |app, window, cx| {
            app.choose_preset("customImap", window, cx);
            app.fill_add_account(E2E_USER, E2E_PASSWORD, Some(("127.0.0.1", imap, "127.0.0.1", smtp)), cx);
            app.add_password_account(window, cx);
        })?;
        self.wait(cx, "the mailbox was added", 60, |app| !app.add_account_open() && !app.mailbox.accounts.is_empty()).await?;
        self.added.set(Some(Instant::now()));
        let account = self.update(cx, |app, _, _| app.mailbox.accounts.first().map(|a| a.id.clone()))?.ok_or("no mailbox")?;
        self.wait(cx, "the first sync finished and the mail is listed", 60, |app| {
            app.mail.statuses.iter().any(|s| s.account_id == account && s.state == "idle") && thread_by_subject(app, "Quarterly plan").is_some()
        })
        .await?;
        Ok(account)
    }

    /// Escape closes 添加邮箱账号 (it has the keyboard as it opens).
    async fn close_add_account(&self, cx: &mut AsyncWindowContext, way: &str) -> Result<(), String> {
        self.wait(cx, &format!("{way} opened 添加邮箱账号"), 10, |app| app.add_account_open()).await?;
        probe::key(cx, "escape").await?;
        self.wait(cx, "Escape closed it", 10, |app| !app.add_account_open()).await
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
