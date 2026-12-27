//! `--demo settings-icloud-e2e` (tests/icloud_e2e.rs): iCloud sync used as a person would, by
//! clicking what 添加邮箱账号 and the card show, on a data directory without a mailbox and with a
//! folder in the place of iCloud (`WAFT_TEST_ICLOUD_DIR`), which the test shares as the reader's
//! iPhone. Every step prints a `settings-icloud-e2e:` line; the test answers some of them by doing
//! something on the iPhone or in iCloud, and the next step waits until it shows here.
//!
//! `settings-icloud-e2e-key` turns sync on while the key to what is in iCloud is missing, and ends
//! when the mailboxes are here after all.

use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};
use waftmail_core::icloud::ICloudHold;

use super::super::WaftApp;
use super::Question;
use crate::app::mail::probe;
use crate::compose::{template_names, DraftStore};

const LINE: &str = "settings-icloud-e2e:";

/// What the reader sees of it, in one line.
fn report(app: &WaftApp, step: &str) {
    let state = &app.settings.icloud;
    let status = &state.status;
    let mut mailboxes: Vec<&str> = app.mailbox.accounts.iter().map(|a| a.email.as_str()).collect();
    mailboxes.sort_unstable();
    let devices: Vec<String> =
        status.devices.iter().map(|d| format!("{}{}", d.kind, if d.this_device { " (this)" } else { "" })).collect();
    println!(
        "{LINE} {step}: on={} shared={} synced={} hold={:?} error={:?} issue={:?} asking={:?} devices={} mailboxes={} templates={} adding={}",
        state.on(),
        status.mailboxes.len(),
        status.last_synced_at.is_some(),
        status.hold,
        state.error,
        status.issue,
        state.asking,
        devices.join(","),
        mailboxes.join(","),
        templates(app).join(","),
        app.add_account_open(),
    );
}

/// Waits (up to 30 s) until `done` holds and the core is not at work, then reports `step`.
async fn settle(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, step: &str, done: impl Fn(&WaftApp) -> bool) -> Result<(), String> {
    let start = Instant::now();
    loop {
        cx.background_executor().timer(Duration::from_millis(50)).await;
        let ready = this.update(cx, |app, _| app.settings.icloud.working.is_none() && done(app)).map_err(|e| e.to_string())?;
        if ready || start.elapsed() > Duration::from_secs(30) {
            let _ = this.update(cx, |app, _| report(app, step));
            return if ready { Ok(()) } else { Err(format!("timed out at {step}")) };
        }
    }
}

/// What the compose window's 模板 would list.
fn templates(app: &WaftApp) -> Vec<String> {
    app.mailbox.core.clone().map(|core| template_names(&DraftStore::Core(core))).unwrap_or_default()
}

fn mailboxes(app: &WaftApp) -> usize {
    app.mailbox.accounts.len()
}

fn show_card(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) {
    let _ = this.update_in(cx, |app, window, cx| {
        app.open_settings(Some("accounts"), window, cx);
        app.scroll_settings_to_bottom(window, cx);
    });
}

/// Leaves the page and comes back to it, which asks for a round, until the key is missed.
async fn miss_the_key(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) {
    for _ in 0..20 {
        if this.update(cx, |app, _| app.settings.icloud.status.hold == Some(ICloudHold::Key)).unwrap_or(true) {
            break;
        }
        let _ = this.update_in(cx, |app, window, cx| app.open_settings(Some("general"), window, cx));
        show_card(this, cx);
        cx.background_executor().timer(Duration::from_secs(1)).await;
    }
}

async fn steps(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, key: bool) -> Result<(), String> {
    if key {
        show_card(this, cx);
        probe::click(cx, "icloud-switch").await?;
        settle(this, cx, "on without the key", |app| app.settings.icloud.on() && app.settings.icloud.status.hold == Some(ICloudHold::Key)).await?;
    }
    let _ = this.update_in(cx, |app, window, cx| app.open_add_account(window, cx));
    // The test has taken the key away, and puts it back.
    settle(this, cx, "the key is missing", |app| app.waits_for_icloud()).await?;
    if key {
        return settle(this, cx, "brought", |app| mailboxes(app) == 2 && !app.add_account_open()).await;
    }

    settle(this, cx, "offered", |app| app.icloud_offers()).await?;
    probe::click(cx, "icloud-offer").await?;
    settle(this, cx, "brought", |app| mailboxes(app) == 2 && !app.add_account_open()).await?;

    show_card(this, cx);
    settle(this, cx, "the card", |app| app.settings.icloud.on() && app.settings.icloud.status.devices.len() == 2).await?;
    // The test saves a template on the iPhone.
    settle(this, cx, "a template came", |app| !templates(app).is_empty()).await?;

    probe::click(cx, "icloud-switch").await?;
    settle(this, cx, "asked to stop", |app| app.settings.icloud.asking == Some(Question::TurnOff)).await?;
    probe::click(cx, "icloud-keep").await?;
    settle(this, cx, "kept", |app| app.settings.icloud.asking.is_none()).await?;
    probe::click(cx, "icloud-switch").await?;
    probe::click(cx, "icloud-confirm").await?;
    settle(this, cx, "stopped", |app| !app.settings.icloud.on()).await?;
    probe::click(cx, "icloud-switch").await?;
    settle(this, cx, "on again", |app| app.settings.icloud.on() && app.settings.icloud.status.devices.len() == 2).await?;

    // The test takes the key away for good.
    miss_the_key(this, cx).await;
    settle(this, cx, "the key is lost", |app| app.settings.icloud.status.hold == Some(ICloudHold::Key)).await?;
    probe::click(cx, "icloud-start-over").await?;
    settle(this, cx, "asked to start over", |app| app.settings.icloud.asking == Some(Question::StartOver)).await?;
    probe::click(cx, "icloud-confirm").await?;
    settle(this, cx, "started over", |app| app.settings.icloud.on() && app.settings.icloud.status.hold.is_none()).await?;

    settle(this, cx, "the iPhone came along", |app| app.settings.icloud.status.devices.len() == 2).await?;
    // The test renames the template on the iPhone.
    settle(this, cx, "renamed", |app| templates(app).iter().any(|name| name == "Thanks again")).await?;

    probe::click(cx, "icloud-erase").await?;
    settle(this, cx, "asked to delete", |app| app.settings.icloud.asking == Some(Question::Erase)).await?;
    probe::click(cx, "icloud-confirm").await?;
    settle(this, cx, "deleted", |app| !app.settings.icloud.on()).await
}

impl WaftApp {
    pub(super) fn run_icloud_e2e(&mut self, key: bool, window: &mut Window, cx: &mut Context<Self>) {
        probe::start();
        cx.spawn_in(window, async move |this, cx| {
            match steps(&this, cx, key).await {
                Ok(()) => println!("{LINE} done"),
                Err(why) => println!("{LINE} FAIL {why}"),
            }
            let _ = this.update(cx, |_, cx| cx.quit());
        })
        .detach();
    }
}
