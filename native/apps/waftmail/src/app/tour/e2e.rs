//! The first run end to end, driven by tests/first_run_e2e.rs:
//!
//! - `--demo first-run-e2e:<imap>:<smtp>` on a new data directory: the welcome scene shows; a
//!   key before its button hurries it (with reduced motion the button is there at once and a key
//!   changes nothing); Enter on the button ends it (remembered), and 添加邮箱账号
//!   is open under the clearing sky. The tour waits while the dialog is open; an account is
//!   added on the test's loopback servers and the dialog closed, and the tour starts at its
//!   first step. → and ← step, the last card (a mailbox of one's own) is 可以开始了 with 开始使用,
//!   and Enter ends it (remembered). ⌘K 新手引导 shows it again, and Escape skips it.
//!   Prints `[first-run-e2e] PASS` and quits.
//! - `--demo first-run-check`: prints what the directory remembers once the window is up
//!   (`[first-run] phase Done intro false tour false add-account false`) and quits.

use std::time::{Duration, Instant};

use gpui::{AppContext as _, AsyncWindowContext, Context, Keystroke, WeakEntity, Window};

use super::{Phase, TourAction, INTRO_KEY, STEP_COUNT, TOUR_KEY};
use crate::app::WaftApp;

const PASSWORD: &str = "loopback-app-password";
/// The mailbox, as tests/first_run_e2e.rs makes it.
const USER: &str = "first-run@example.test";

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

impl WaftApp {
    pub(in crate::app) fn first_run_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ports: Vec<u16> = demo.split(':').skip(1).filter_map(|p| p.parse().ok()).collect();
        if ports.len() != 2 {
            println!("[first-run-e2e] FAIL: usage --demo first-run-e2e:<imap>:<smtp>");
            std::process::exit(1);
        }
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[first-run-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        cx.spawn_in(window, async move |this, cx| match run(&this, core, &ports, cx).await {
            Ok(()) => {
                println!("[first-run-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[first-run-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }

    /// `--demo first-run-check`: what this directory's first run is at, once the window is up.
    pub(in crate::app) fn first_run_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            let line = this
                .update(cx, |app, _| {
                    format!(
                        "[first-run] phase {:?} intro {} tour {} add-account {}",
                        app.tour.phase,
                        app.intro.is_some(),
                        app.tour.showing(),
                        app.add_account_open()
                    )
                })
                .unwrap_or_else(|_| "[first-run] the window closed".to_owned());
            println!("{line}");
            cx.update(|_, cx| cx.quit()).ok();
        })
        .detach();
    }
}

async fn wait_until(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    mut check: impl FnMut(&WaftApp) -> bool,
) -> Step<()> {
    let started = Instant::now();
    loop {
        if this
            .update(cx, |app, cx| {
                cx.notify();
                check(app)
            })
            .map_err(gone)?
        {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(60) {
            return Err(format!("timed out waiting for {what}"));
        }
        cx.background_executor().timer(Duration::from_millis(30)).await;
    }
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Keys pressed as a person types them, each through the window (outside any update of the
/// app, which drawing the window needs).
async fn keys(cx: &mut AsyncWindowContext, keys: &[&'static str]) -> Step<()> {
    for key in keys {
        let stroke = Keystroke::parse(key).map_err(|e| format!("{key}: {e}"))?;
        cx.update(|window, cx| {
            window.dispatch_keystroke(stroke, cx);
        })
        .map_err(gone)?;
        pause(cx, 80).await;
    }
    Ok(())
}

fn check(ok: bool, what: impl FnOnce() -> String) -> Step<()> {
    if ok { Ok(()) } else { Err(what()) }
}

/// The welcome scene, on a directory that has never shown it: hurried by a key, entered with
/// Enter once its button has come, remembered at once, gone when the sky has cleared.
async fn welcome(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    wait_until(this, cx, "the welcome scene", |app| app.intro.is_some()).await?;
    let (phase, accounts) = this.update(cx, |app, _| (app.tour.phase, app.mailbox.accounts.len())).map_err(gone)?;
    check(phase == Phase::Intro && accounts == 0, || format!("a new directory starts at {phase:?} with {accounts} accounts"))?;
    println!("[first-run-e2e] welcome shown");

    let reduced = this.update(cx, |app, _| app.intro.as_ref().is_some_and(|i| i.reduced())).map_err(gone)?;
    if reduced {
        // Reduced motion: the still scene with its button at once; a key doesn't hurry it.
        wait_until(this, cx, "the 开始使用 button", |app| app.intro.as_ref().is_some_and(|i| i.button_shown())).await?;
        keys(cx, &["a"]).await?;
        let (hurried, entered) =
            this.update(cx, |app, _| app.intro.as_ref().map(|i| (i.hurried(), i.entered()))).map_err(gone)?.unwrap_or_default();
        check(!hurried && !entered, || format!("reduced motion, after a key: hurried {hurried}, entered {entered}"))?;
        println!("[first-run-e2e] reduced motion: button at once");
    } else {
        // A key before the button has come hurries the scene; Enter can't enter yet.
        keys(cx, &["a"]).await?;
        let (hurried, shown) =
            this.update(cx, |app, _| app.intro.as_ref().map(|i| (i.hurried(), i.button_shown()))).map_err(gone)?.unwrap_or_default();
        check(hurried && !shown, || format!("after a key: hurried {hurried}, button {shown}"))?;
        keys(cx, &["enter"]).await?;
        let entered = this.update(cx, |app, _| app.intro.as_ref().is_some_and(|i| i.entered())).map_err(gone)?;
        check(!entered, || "Enter before the button entered".into())?;
        let started = Instant::now();
        wait_until(this, cx, "the 开始使用 button", |app| app.intro.as_ref().is_some_and(|i| i.button_shown())).await?;
        // 2.8s of scene at 3.4 times the pace: a little over 0.8s.
        let took = started.elapsed();
        check(took < Duration::from_millis(2400), || format!("the hurried scene took {took:?} to its button"))?;
        println!("[first-run-e2e] button after {:.2}s hurried", took.as_secs_f32());
    }

    // Enter on the button: the welcome is over and remembered at once; 添加邮箱账号 follows.
    keys(cx, &["enter"]).await?;
    let (phase, remembered) = this
        .update(cx, |app, _| (app.tour.phase, app.mailbox.core.as_ref().and_then(|c| c.ui_value(INTRO_KEY).ok().flatten())))
        .map_err(gone)?;
    check(phase == Phase::Waiting && remembered.as_deref() == Some("1"), || format!("after Enter: {phase:?}, remembered {remembered:?}"))?;
    wait_until(this, cx, "the sky cleared", |app| app.intro.is_none()).await?;
    Ok(())
}

async fn run(this: &WeakEntity<WaftApp>, core: waftmail_core::Core, ports: &[u16], cx: &mut AsyncWindowContext) -> Step<()> {
    use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};

    if cfg!(target_os = "macos") {
        welcome(this, cx).await?;
    } else {
        // Where the scene can't be drawn the mailbox is reached at once, and that is remembered.
        wait_until(this, cx, "the welcome passed over", |app| {
            app.tour.phase != Phase::Intro && app.mailbox.core.as_ref().and_then(|c| c.ui_value(INTRO_KEY).ok().flatten()).is_some()
        })
        .await?;
    }
    wait_until(this, cx, "添加邮箱账号", |app| app.add_account_open()).await?;
    println!("[first-run-e2e] welcome done, 添加邮箱账号 open");

    // A mailbox added; the tour waits for the dialog.
    core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: USER.into(),
        display_name: Some("first run".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: ServerConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: ports[0],
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "127.0.0.1".into(),
            smtp_port: ports[1],
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
        },
    })
    .await
    .map_err(|e| e.message().to_owned())?;
    wait_until(this, cx, "the account listed", |app| app.mailbox.accounts.len() == 1 && app.list_settled()).await?;
    pause(cx, 300).await;
    let phase = this.update(cx, |app, _| app.tour.phase).map_err(gone)?;
    check(phase == Phase::Waiting, || format!("with 添加邮箱账号 open the first run is at {phase:?}"))?;
    this.update_in(cx, |app, window, cx| app.close_add_account(window, cx)).map_err(gone)?;
    wait_until(this, cx, "the tour", |app| app.tour.phase == Phase::Tour && app.tour.showing()).await?;
    println!("[first-run-e2e] tour started");

    // → and ← step; at the last step a mailbox of one's own is greeted, and Enter ends it.
    let at = |this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext| this.update(cx, |app, _| app.tour.index).map_err(gone);
    check(at(this, cx)? == 0, || "the tour starts past its first step".into())?;
    keys(cx, &["right"]).await?;
    check(at(this, cx)? == 1, || "→ didn't step".into())?;
    keys(cx, &["left"]).await?;
    check(at(this, cx)? == 0, || "← didn't step back".into())?;
    for n in 1..STEP_COUNT {
        keys(cx, &["right"]).await?;
        let index = at(this, cx)?;
        check(index == n, || format!("step {n}: at {index}"))?;
        pause(cx, 150).await;
    }
    keys(cx, &["right"]).await?;
    check(at(this, cx)? == STEP_COUNT - 1, || "→ went past the last step".into())?;
    let (title, primary, dismiss) = this
        .update(cx, |app, _| {
            let w = app.tour_wording();
            (w.title, w.primary, w.dismiss)
        })
        .map_err(gone)?;
    let lang = this.update(cx, |app, _| app.lang).map_err(gone)?;
    check(title == lang.t("可以开始了") && primary == lang.t("开始使用") && dismiss.is_none(), || {
        format!("the last card: {title} / {primary} / {dismiss:?}")
    })?;
    keys(cx, &["enter"]).await?;
    let (phase, remembered) = this
        .update(cx, |app, _| (app.tour.phase, app.mailbox.core.as_ref().and_then(|c| c.ui_value(TOUR_KEY).ok().flatten())))
        .map_err(gone)?;
    check(phase == Phase::Done && remembered.as_deref() == Some("1"), || format!("after 开始使用: {phase:?}, remembered {remembered:?}"))?;
    wait_until(this, cx, "the tour gone", |app| !app.tour.showing()).await?;
    println!("[first-run-e2e] tour finished");

    // ⌘K 新手引导 shows it again from the first step; Escape skips it.
    this.update_in(cx, |app, window, cx| app.run_tour_action(TourAction::Replay, window, cx)).map_err(gone)?;
    wait_until(this, cx, "the tour again", |app| app.tour.phase == Phase::Tour && app.tour.index == 0).await?;
    keys(cx, &["right", "escape"]).await?;
    wait_until(this, cx, "the replay skipped", |app| app.tour.phase == Phase::Done && !app.tour.showing()).await?;
    println!("[first-run-e2e] replay skipped");

    // Written before quitting.
    let flushed = core.clone();
    cx.background_spawn(async move { flushed.flush_ui_values() }).await.map_err(|e| e.message().to_owned())?;
    Ok(())
}
