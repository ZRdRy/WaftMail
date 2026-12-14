//! `--demo settings-webdav-e2e` (tests/webdav_settings_e2e.rs): the WebDAV 同步 card used as a
//! person would, through its own actions, against the loopback WebDAV server the test runs.
//! The folder address, user name, app password and 同步密码 come in the environment
//! (`WAFT_WEBDAV_E2E_URL`, `_USER`, `_PASSWORD`, `_PASSPHRASE`; `_WRONG` a password the server
//! refuses); every step prints a `settings-webdav-e2e:` line the test reads. Secrets are never
//! printed.
//!
//! 连接 (the form scrolled into view) → the form filled with the wrong password → 连接并预览 (the home device's certificate
//! shown) → 信任并连接 (refused) → the right password → 连接并预览 → 开始同步 → 立即同步 →
//! 加密同步邮箱登录凭据 on with the work mailbox (this run has none of its passwords) → 恢复邮箱登录
//! with a malformed key → 断开连接 → 确认断开.

use std::time::{Duration, Instant};

use gpui::{px, AsyncWindowContext, Context, WeakEntity, Window};

use super::credentials::Step;
use super::super::WaftApp;

const LINE: &str = "settings-webdav-e2e:";

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// What the card shows, in one line: no secrets, only what a person reads.
fn report(app: &WaftApp, step: &str, cx: &gpui::App) {
    let state = &app.settings.webdav;
    let status = state.status.as_ref();
    let preview = state.preview.as_ref().map(|p| {
        p.items.iter().map(|i| format!("{}={:?}", i.email, i.action)).collect::<Vec<_>>().join(",")
    });
    let credentials = &state.credentials;
    println!(
        "{LINE} {step}: connected={} accounts={} synced={} expanded={} busy={} error={:?} certificate={:?} preview={:?} \
         issue={:?} credentials_enabled={:?} credential_step={:?} credential_error={:?} mailboxes={}",
        state.connected(),
        status.map_or(0, |s| s.account_count),
        status.is_some_and(|s| s.last_synced_at.is_some()),
        state.expanded,
        state.busy,
        state.error,
        state.certificate.as_ref().map(|c| format!("{} {}", c.host, c.fingerprint)),
        preview,
        status.and_then(|s| s.issue.clone()),
        credentials.status.as_ref().map(|s| s.enabled),
        credentials.step,
        credentials.error,
        app.mail.details.iter().map(|a| a.email.as_str()).collect::<Vec<_>>().join(","),
    );
    let _ = cx;
}

/// How far the page is scrolled down (`scrollTop`), never "-0".
fn scrolled_by(scroll: &gpui::ScrollHandle) -> f32 {
    // A page at the top can sit a few thousandths of a pixel off zero, which `{:.2}` would
    // print as "-0.00"; anything under half a hundredth is the top.
    let by = 0.0 - f32::from(scroll.offset().y);
    if by.abs() < 0.005 { 0.0 } else { by }
}

/// Waits (up to 20 s) until `done` holds, then reports `step`.
async fn settle(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, step: &str, done: impl Fn(&WaftApp) -> bool) -> bool {
    let start = Instant::now();
    let executor = cx.background_executor().clone();
    loop {
        executor.timer(Duration::from_millis(50)).await;
        let Ok(ready) = this.update(cx, |app, _| done(app)) else { return false };
        if ready || start.elapsed() > Duration::from_secs(20) {
            let _ = this.update(cx, |app, cx| report(app, step, cx));
            if !ready {
                println!("{LINE} timed out at {step}");
            }
            return ready;
        }
    }
}

impl WaftApp {
    fn webdav_e2e_fill(&mut self, password: &str, cx: &mut Context<Self>) {
        let values = [env("WAFT_WEBDAV_E2E_URL"), env("WAFT_WEBDAV_E2E_USER"), password.to_owned(), env("WAFT_WEBDAV_E2E_PASSPHRASE")];
        let Some(form) = self.settings.webdav.form.as_mut() else { return };
        form.kept = values.clone();
        for (field, text) in form.fields().into_iter().zip(values.iter()) {
            field.update(cx, |f, cx| f.set_text(text, cx));
        }
    }

    pub(super) fn run_webdav_e2e(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some("accounts"), window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let idle = |app: &WaftApp| !app.settings.webdav.busy;
            settle(&this, cx, "opened", |app| app.settings.webdav.status.is_some()).await;

            // 连接: the form opens, and its button row scrolls into view (`block: "nearest"`,
            // with the row's 24 px scroll margin below it).
            let _ = this.update(cx, |app, _| println!("{LINE} before 连接: offset={:.2}", scrolled_by(&app.settings.scroll)));
            let _ = this.update_in(cx, |app, window, cx| {
                // Exercise a click during the page entrance even on a runner where
                // loading the status took longer than the animation.
                app.settings.page_shown = Instant::now();
                app.webdav_toggle(window, cx);
            });
            settle(&this, cx, "连接", |app| app.settings.webdav.show_setup() && app.settings.scroll.offset().y < px(0.)).await;
            // Drawn where it scrolled to.
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update(cx, |app, _| {
                let scroll = &app.settings.scroll;
                let view = scroll.bounds();
                let gap = app.settings.webdav.setup_actions.get().map(|row| f32::from(view.bottom() - (row.bottom() + px(24.))));
                println!(
                    "{LINE} scrolled: offset={:.2} max={:.2} gap={}",
                    scrolled_by(scroll),
                    f32::from(scroll.max_offset().y),
                    gap.map_or("none".into(), |g| format!("{g:.2}")),
                );
            });

            let _ = this.update_in(cx, |app, window, cx| {
                app.webdav_e2e_fill(&env("WAFT_WEBDAV_E2E_WRONG"), cx);
                app.webdav_connect(false, window, cx);
            });
            settle(&this, cx, "连接并预览", |app| idle(app) && app.settings.webdav.certificate.is_some()).await;

            let _ = this.update_in(cx, |app, window, cx| app.webdav_connect(true, window, cx));
            settle(&this, cx, "信任并连接 with the wrong password", |app| idle(app) && app.settings.webdav.error.is_some()).await;

            let _ = this.update_in(cx, |app, window, cx| {
                app.webdav_e2e_fill(&env("WAFT_WEBDAV_E2E_PASSWORD"), cx);
                app.webdav_connect(false, window, cx);
            });
            settle(&this, cx, "the right password", |app| idle(app) && app.settings.webdav.preview.is_some()).await;

            let _ = this.update_in(cx, |app, window, cx| app.webdav_confirm(window, cx));
            settle(&this, cx, "开始同步", |app| idle(app) && app.settings.webdav.connected()).await;

            let _ = this.update_in(cx, |app, window, cx| app.webdav_sync_now(window, cx));
            let before = Instant::now();
            settle(&this, cx, "立即同步", |app| idle(app)).await;
            let _ = before;

            let _ = this.update_in(cx, |app, window, cx| {
                app.credential_switch(true, window, cx);
                if !app.settings.webdav.credentials.selected.iter().any(|id| id == "acct-work") {
                    app.credential_toggle_account("acct-work".into(), cx);
                }
                app.credential_prepare(window, cx);
            });
            settle(&this, cx, "凭据同步 下一步", |app| {
                let c = &app.settings.webdav.credentials;
                !c.busy && (c.error.is_some() || c.step == Some(Step::Backup))
            })
            .await;
            // The new backup's recovery key is on screen (never printed): whether it has the
            // key's form.
            let _ = this.update(cx, |app, _| {
                let key = app.settings.webdav.credentials.backup.as_ref().and_then(|b| b.recovery_key.as_deref());
                let well_formed = key.is_some_and(|k| {
                    k.len() == 47 && k.starts_with("wv1-") && k[4..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                });
                println!("{LINE} recovery key: shown={} well_formed={well_formed}", key.is_some());
            });

            // 我已保存恢复密钥, then 同步所选凭据: this is where the mailbox passwords are read.
            let _ = this.update_in(cx, |app, window, cx| {
                app.settings.webdav.credentials.saved_key = true;
                app.credential_confirm(window, cx);
            });
            settle(&this, cx, "同步所选凭据", |app| {
                let c = &app.settings.webdav.credentials;
                !c.busy && (c.error.is_some() || c.step != Some(Step::Backup))
            })
            .await;

            let _ = this.update_in(cx, |app, window, cx| {
                app.credential_start(Some(Step::Unlock), window, cx);
                if let Some(key) = app.settings.webdav.credentials.key.clone() {
                    key.update(cx, |f, cx| f.set_text("not-a-recovery-key", cx));
                }
                app.credential_unlock(window, cx);
            });
            settle(&this, cx, "恢复邮箱登录 with a malformed key", |app| {
                let c = &app.settings.webdav.credentials;
                !c.busy && c.error.is_some()
            })
            .await;

            let _ = this.update_in(cx, |app, window, cx| {
                app.credential_start(None, window, cx);
                app.webdav_ask_disconnect(true, cx);
                app.webdav_disconnect(window, cx);
            });
            settle(&this, cx, "确认断开", |app| idle(app) && !app.settings.webdav.connected()).await;

            let _ = this.update(cx, |_, cx| {
                println!("{LINE} done");
                cx.quit();
            });
        })
        .detach();
    }
}
