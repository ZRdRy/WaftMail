//! `--demo mail-oauth-e2e`: Microsoft sign-in end to end, driven by tests/oauth_app_e2e.rs, on
//! a data directory the test made with one Outlook mailbox that waits for sign-in (stored
//! without credentials). The test plays both the browser and Microsoft: sign-in pages go to it
//! on stdout (`[oauth-e2e] open <url>`, never to a browser), and the app reaches the token
//! endpoint and Graph through the test's loopback proxy, whose certificates only test builds
//! trust.
//!
//! The run, as a person would do it:
//! 1. the strip under the list offers 重新授权 for the mailbox;
//! 2. 添加邮箱账号 › Outlook: in a build without a Microsoft client id the sign-in button is off
//!    and says 当前版本未启用 Microsoft 登录。; with one, 继续使用 Microsoft 登录 adds a second
//!    mailbox (the test signs in as another address);
//! 3. the strip's 重新授权, declined in the browser: the error toast, nothing changed;
//! 4. 重新授权 again, signed in: 已重新授权, the mailbox no longer waits, the strip goes.
//! 5. The initial token expires. The same account syncs and indexes the fixture automatically.
//!
//! Before each sign-in the run prints what the browser should do (`[oauth-e2e] next …`).
//! Prints `[oauth-e2e] PASS` and quits, or `[oauth-e2e] FAIL: …` and exits with status 1.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};

use super::{toast_titled, MailAction, StripView};
use crate::app::WaftApp;

/// The mailbox the test stored, and the one it signs in as from 添加邮箱账号.
pub(crate) const OAUTH_E2E_OWNER: &str = "owner@example.test";
const OAUTH_E2E_NEW: &str = "new@example.test";

impl WaftApp {
    pub(super) fn oauth_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.mail_running() else {
            println!("[oauth-e2e] FAIL: the mail code is not running (needs the test's --data-dir)");
            std::process::exit(1);
        };
        // Sign-in pages go to the test, never to a browser.
        core.set_url_opener(Some(Arc::new(|url: &str| {
            println!("[oauth-e2e] open {url}");
            Ok(())
        })));
        // Only on the test's data directory: its one Outlook mailbox, waiting for sign-in.
        let ours = self.mailbox.accounts.len() == 1
            && self.mailbox.accounts.iter().all(|a| a.email == OAUTH_E2E_OWNER && a.provider == "outlook" && a.needs_reauth);
        if !ours {
            println!("[oauth-e2e] FAIL: needs the data directory tests/oauth_app_e2e.rs makes");
            std::process::exit(1);
        }
        self.mail.e2e = true;
        cx.spawn_in(window, async move |this, cx| match run(&this, cx).await {
            Ok(()) => {
                println!("[oauth-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[oauth-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

/// Polls `check` on the window every 50 ms for up to `seconds`.
async fn wait(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    seconds: u64,
    mut check: impl FnMut(&mut WaftApp) -> bool,
) -> Result<(), String> {
    let started = Instant::now();
    loop {
        if this.update(cx, |app, _| check(app)).map_err(|_| "the window closed".to_owned())? {
            println!("[oauth-e2e] {what}");
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("timed out waiting for: {what}"));
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
}

fn signing_in(app: &WaftApp) -> bool {
    matches!(app.strip_view(), Some(StripView::SignIn { .. }))
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Result<(), String> {
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(|_| "the window closed".to_owned())
    };
    let owner = this
        .update(cx, |app, _| app.mailbox.accounts.first().map(|a| a.id.clone()))
        .map_err(|_| "the window closed".to_owned())?
        .ok_or("no mailbox")?;

    // 1. The strip offers 重新授权.
    wait(this, cx, "the strip offers 重新授权", 20, |app| signing_in(app)).await?;

    // 2. 添加邮箱账号 › Outlook.
    let mut available = false;
    update(cx, &mut |app, window, cx| {
        app.open_add_account(window, cx);
        app.choose_preset("outlook", window, cx);
        available = app.outlook_sign_in_available();
    })?;
    println!("[oauth-e2e] Outlook sign-in available: {available}");
    if available {
        println!("[oauth-e2e] next sign in as {OAUTH_E2E_NEW}");
        update(cx, &mut |app, window, cx| app.add_oauth_account(window, cx))?;
        wait(this, cx, "继续使用 Microsoft 登录 added the mailbox", 60, |app| {
            !app.add_account_open()
                && app.mailbox.accounts.iter().any(|a| a.email == OAUTH_E2E_NEW && a.provider == "outlook")
                && toast_titled(app, "OAuth2 授权成功：{0}")
        })
        .await?;
    } else {
        update(cx, &mut |app, window, cx| app.close_add_account(window, cx))?;
    }

    // 3. 重新授权, declined in the browser.
    println!("[oauth-e2e] next decline");
    update(cx, &mut |app, window, cx| app.run_mail_action(MailAction::Reauthorize(owner.clone()), window, cx))?;
    wait(this, cx, "the declined sign-in is reported", 60, |app| {
        app.mail.reauthorizing.is_none() && toast_titled(app, "授权未完成。请检查同意授权或组织的访问权限。")
    })
    .await?;
    if !this.update(cx, |app, _| signing_in(app)).map_err(|_| "the window closed".to_owned())? {
        return Err("the strip stopped offering 重新授权 after a declined sign-in".into());
    }

    // 4. 重新授权, signed in.
    println!("[oauth-e2e] next sign in as {OAUTH_E2E_OWNER}");
    update(cx, &mut |app, window, cx| app.run_mail_action(MailAction::Reauthorize(owner.clone()), window, cx))?;
    wait(this, cx, "已重新授权, and the mailbox no longer waits", 60, |app| {
        app.mail.reauthorizing.is_none()
            && toast_titled(app, "已重新授权 {0}")
            && app.mailbox.account(&owner).is_some_and(|a| !a.needs_reauth)
            && !signing_in(app)
    })
    .await?;
    let search = waftmail_core::models::SearchRequest {
        query: "renewal".into(),
        account_id: Some(owner.clone()),
        only_unread: false,
        has_attachment: false,
        limit: Some(2),
    };
    wait(this, cx, "the same mailbox synced and indexed the message after renewal", 30, |app| {
        let Some(core) = app.mail_running() else { return false };
        let synced = core.list_accounts().is_ok_and(|accounts| {
            accounts.iter().any(|a| a.id == owner && !a.needs_reauth && a.last_synced_at.is_some())
        });
        synced && !signing_in(app) && core.search_messages(&search).is_ok_and(|hits| {
            hits.len() == 1 && hits[0].account_id == owner && hits[0].subject == "Synthetic renewal"
        })
    })
    .await?;
    Ok(())
}
