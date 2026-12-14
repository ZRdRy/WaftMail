//! `--demo mail-samples-e2e:<IMAP port>:<SMTP port>` (tests/samples_app_e2e.rs): a data
//! directory holding only the desktop's sample mailbox (`populate_demo`, which the test seeds),
//! and a real mailbox added on loopback servers.
//!
//! The samples show, one of their conversations is open and the sidebar shows one sample
//! mailbox on its own. 添加邮箱账号 adds a real mailbox; the app then removes the samples
//! (`retire_demo_after_real_account`) and the window takes them off the screen at once, with
//! the toast 示例邮件已移除 (`forgetAccounts` in useWaftmailStore.ts): no sample mailbox,
//! conversation or open letter is left, and the sidebar goes back to 全部邮箱. Prints every
//! toast (`[samples-e2e] toast: …`), then `[samples-e2e] PASS` and quits, or `… FAIL: …` and
//! exits with status 1.

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};

use super::{toast_titled, wait_for, E2E_PASSWORD, E2E_USER};
use crate::app::WaftApp;

/// The sample mailbox's accounts (`provider: "demo"`, ids starting with `demo`).
fn is_sample(provider: &str, id: &str) -> bool {
    provider == "demo" || id.starts_with("demo")
}

impl WaftApp {
    pub(super) fn samples_e2e_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut ports = demo.split(':').skip(1).map(|p| p.parse::<u16>().ok());
        let (Some(Some(imap)), Some(Some(smtp))) = (ports.next(), ports.next()) else {
            println!("[samples-e2e] FAIL: usage --demo mail-samples-e2e:<imap port>:<smtp port>");
            std::process::exit(1);
        };
        let samples_only = !self.mailbox.accounts.is_empty() && self.mailbox.accounts.iter().all(|a| is_sample(&a.provider, &a.id));
        if self.mail_running().is_none() || !samples_only {
            println!("[samples-e2e] FAIL: needs a --data-dir holding only the sample mailbox");
            std::process::exit(1);
        }
        self.mail.e2e = true;
        // Every toast, as it is shown.
        cx.spawn(async move |this, cx| {
            let mut shown: Vec<String> = Vec::new();
            while let Ok(now) = this.update(cx, |app, _| app.toast_titles()) {
                for title in now.iter().filter(|t| !shown.contains(t)) {
                    println!("[samples-e2e] toast: {title}");
                }
                shown = now;
                cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| match run(&this, imap, smtp, cx).await {
            Ok(()) => {
                println!("[samples-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                let seen = this
                    .update(cx, |app, _| {
                        let accounts: Vec<String> = app.mailbox.accounts.iter().map(|a| format!("{} ({})", a.id, a.provider)).collect();
                        format!("accounts {accounts:?}, {} conversations, toasts {:?}", app.mailbox.threads.len(), app.toast_titles())
                    })
                    .unwrap_or_default();
                println!("[samples-e2e] FAIL: {e}; the window showed {seen}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

async fn run(this: &WeakEntity<WaftApp>, imap: u16, smtp: u16, cx: &mut AsyncWindowContext) -> Result<(), String> {
    let closed = |_| "the window closed".to_owned();
    wait_for(this, cx, "the sample conversations are listed", 30, |app| {
        app.list.settled() && app.mailbox.threads.iter().any(|t| t.account_id.starts_with("demo"))
    })
    .await?;
    // One sample mailbox on its own, and one of its conversations open.
    let sample = this
        .update(cx, |app, cx| {
            let sample = app.mailbox.accounts.first().map(|a| a.id.clone());
            app.show_account(sample.clone(), cx);
            sample
        })
        .map_err(closed)?
        .ok_or("no sample mailbox")?;
    wait_for(this, cx, "the sample mailbox is shown on its own", 30, |app| {
        app.list.settled() && app.mailbox.threads.iter().any(|t| t.account_id == sample)
    })
    .await?;
    let open = this
        .update(cx, |app, cx| {
            let first = app.mailbox.threads.iter().find(|t| t.account_id == sample).map(|t| t.id.clone());
            if let Some(id) = &first {
                app.select_thread(id);
                cx.notify();
            }
            first
        })
        .map_err(closed)?
        .ok_or("no sample conversation to open")?;
    println!("[samples-e2e] opened sample conversation {open} in {sample}");

    // 添加邮箱账号 › 自定义邮箱 on the loopback servers.
    this.update_in(cx, |app, window, cx| {
        app.open_add_account(window, cx);
        app.choose_preset("customImap", window, cx);
        app.fill_add_account(E2E_USER, E2E_PASSWORD, Some(("127.0.0.1", imap, "127.0.0.1", smtp)), cx);
        app.add_password_account(window, cx);
    })
    .map_err(closed)?;
    wait_for(this, cx, "添加邮箱 saved the mailbox", 60, |app| toast_titled(app, "已添加邮箱 {0}，正在后台同步")).await?;
    wait_for(this, cx, "示例邮件已移除 shows", 60, |app| toast_titled(app, "示例邮件已移除")).await?;

    // Nothing of the samples is left on screen.
    let left = this
        .update(cx, |app, _| {
            let mut left = Vec::new();
            if let Some(a) = app.mailbox.accounts.iter().find(|a| is_sample(&a.provider, &a.id)) {
                left.push(format!("the sample mailbox {}", a.id));
            }
            if !app.mailbox.accounts.iter().any(|a| a.email == E2E_USER) {
                left.push("the new mailbox is missing".to_owned());
            }
            if let Some(t) = app.mailbox.threads.iter().find(|t| t.account_id.starts_with("demo")) {
                left.push(format!("the sample conversation {}", t.id));
            }
            if app.selected.as_deref() == Some(open.as_str()) {
                left.push(format!("the open sample conversation {open}"));
            }
            if app.sidebar.active_account.is_some() {
                left.push(format!("the sidebar still shows {:?}", app.sidebar.active_account));
            }
            if app.multi.selection.ids().iter().any(|id| id.starts_with("demo")) {
                left.push("ticked sample conversations".to_owned());
            }
            let toasts = app.toast_titles();
            let removed = app.lang.t("示例邮件已移除");
            let times = toasts.iter().filter(|t| **t == removed).count();
            if times != 1 {
                left.push(format!("示例邮件已移除 shown {times} times"));
            }
            left
        })
        .map_err(closed)?;
    if !left.is_empty() {
        return Err(left.join("; "));
    }
    // The real mailbox's mail arrives in its place.
    wait_for(this, cx, "the new mailbox's mail is listed", 60, |app| {
        app.mailbox.threads.iter().any(|t| t.subject == "Welcome to the real mailbox")
    })
    .await?;
    Ok(())
}
