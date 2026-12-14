//! `--demo update-e2e`: the in-app update end to end, driven by tests/update_e2e.rs against
//! its loopback manifest and download server, with the test's own signing key (a test build
//! reads them from WAFT_TEST_UPDATER_*, see waftmail_core::updater::test), on a seeded data
//! directory. Buttons are pressed with real clicks (`probe`). After each step the run prints
//! `[update-e2e] check <step>` and waits for the test to answer `ok` on stdin.
//!
//! Where updates are supported (macOS, 64-bit Windows):
//! 1. `refused`: the automatic check 5 seconds after launch finds the update; its download
//!    (served with one byte changed) arrives in several chunks, fails the signature check, and
//!    the card says 下载或验证失败，可以重新下载. The test then serves the signed package.
//! 2. 重新下载: downloaded again in chunks, verified, 更新已下载，可在侧栏重启更新; the card
//!    offers 重启更新, which opens the notes.
//! 3. `busy`: a WebDAV account sync preview (account sync started as 设置 › 账号同步 starts it;
//!    the test's WebDAV server keeps its requests waiting until this step is checked) holds
//!    the update gate; a compose window has text in it. 重启更新 in the dialog closes the
//!    compose window (its draft saved) and is refused: 正在发信或处理邮箱账号，请稍后重启更新.
//!    The test checks that nothing was installed.
//! 4. Once the sync is done, 重启更新 installs (macOS: the throwaway bundle the test named is
//!    replaced; Windows: the installer's path and arguments are written where the test
//!    asked instead of starting it), and Waft quits to restart.
//!
//! Elsewhere (Linux): updates are unsupported, as on the desktop: no card, no 检查更新, and
//! nothing asks the server anything.
//!
//! Prints `[update-e2e] PASS` and quits, or `… FAIL: …` and exits with status 1.

use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};

use super::Phase;
use crate::app::composing::ComposeAction;
use crate::app::mail::probe;
use crate::app::WaftApp;
use crate::compose;

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

impl WaftApp {
    pub(super) fn update_e2e(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.updater.hold_quit = true;
        probe::start();
        cx.spawn_in(window, async move |this, cx| match run(&this, cx).await {
            Ok(()) => {
                println!("[update-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                let toasts = this.update(cx, |app, _| app.toast_titles()).unwrap_or_default();
                println!("[update-e2e] FAIL: {e} (toasts: {toasts:?})");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Polls `check` on the window every 50 ms for up to `seconds`.
async fn wait(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, seconds: u64, mut check: impl FnMut(&WaftApp) -> bool) -> Step<()> {
    let started = Instant::now();
    loop {
        if this.update(cx, |app, _| check(app)).map_err(gone)? {
            println!("[update-e2e] {what}");
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("timed out waiting for: {what}"));
        }
        pause(cx, 50).await;
    }
}

/// Says the step is done and waits for the test's answer.
async fn checkpoint(cx: &mut AsyncWindowContext, step: &str) -> Step<()> {
    println!("[update-e2e] check {step}");
    let answer = cx
        .background_executor()
        .spawn(async move {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).map(|_| line)
        })
        .await
        .map_err(|e| e.to_string())?;
    match answer.trim() {
        "ok" => Ok(()),
        other => Err(format!("after {step} the test found: {other}")),
    }
}

fn toast_shown(app: &WaftApp, source: &str) -> bool {
    let text = app.lang.t(source);
    app.toast_titles().iter().any(|t| *t == text)
}

fn phase(app: &WaftApp) -> Option<Phase> {
    app.updater.notice.as_ref().map(|n| n.phase)
}

fn env(name: &str) -> Step<String> {
    std::env::var(name).map_err(|_| format!("{name} is not set"))
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    let target = this.update(cx, |app, _| app.updater.target).map_err(gone)?;
    let expected = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("darwin-aarch64"),
        ("macos", "x86_64") => Some("darwin-x86_64"),
        ("windows", "x86_64") => Some("windows-x86_64"),
        _ => None,
    };
    if target != expected {
        return Err(format!("the update target is {target:?}, not {expected:?}"));
    }
    if target.is_none() {
        return unsupported(this, cx).await;
    }

    // 1. The automatic check finds the update; the changed download is refused.
    wait(this, cx, "the automatic check found the update and refused the changed download", 40, |app| {
        phase(app) == Some(Phase::DownloadFailed) && !app.updater.checking
    })
    .await?;
    let progress = this.update(cx, |app, _| app.updater.progress()).map_err(gone)?;
    if progress.chunks < 2 || progress.total != Some(progress.received) {
        return Err(format!("the refused download did not arrive whole in chunks: {progress:?}"));
    }
    println!("[update-e2e] refused {} bytes received in {} chunks", progress.received, progress.chunks);
    probe::bounds(cx, "update-card", 5).await?;
    let label = this.update(cx, |app, _| app.update_action().map(|a| a.0)).map_err(gone)?;
    let retry = this.update(cx, |app, _| app.lang.t("重新下载")).map_err(gone)?;
    if label.as_deref() != Some(retry.as_str()) {
        return Err(format!("the failed card's button says {label:?}"));
    }
    checkpoint(cx, "refused").await?;

    // 2. 重新下载: the signed package, verified.
    probe::click(cx, "update-action").await?;
    wait(this, cx, "重新下载 downloaded and verified the signed package", 40, |app| {
        phase(app) == Some(Phase::Ready) && !app.updater.checking && toast_shown(app, "更新已下载，可在侧栏重启更新")
    })
    .await?;
    let progress = this.update(cx, |app, _| app.updater.progress()).map_err(gone)?;
    if progress.chunks < 2 || progress.total != Some(progress.received) {
        return Err(format!("the download did not arrive whole in chunks: {progress:?}"));
    }
    println!("[update-e2e] verified {} bytes received in {} chunks", progress.received, progress.chunks);
    // 重启更新 on the card opens the notes first.
    probe::click(cx, "update-action").await?;
    wait(this, cx, "重启更新 opened the notes", 5, |app| app.updater.notes.is_some()).await?;
    probe::bounds(cx, "update-notes-action", 5).await?;

    // 3. An account sync holds the gate: the install is refused, after the compose window
    //    was closed with its draft saved.
    // The sample mailbox doesn't run account sync: started as 设置 › 账号同步 starts it.
    let core = this.update_in(cx, |app, window, cx| app.webdav_core(window, cx)).map_err(gone)?.ok_or("account sync did not start")?;
    let setup = waftmail_core::webdav::WebDavSetup {
        url: env("WAFT_UPDATE_E2E_DAV_URL")?,
        username: env("WAFT_UPDATE_E2E_DAV_USER")?,
        password: env("WAFT_UPDATE_E2E_DAV_PASSWORD")?,
        passphrase: "update e2e sync passphrase 7d21".into(),
        certificate: Some(env("WAFT_UPDATE_E2E_DAV_FINGERPRINT")?),
    };
    let preview = cx.background_executor().spawn(core.preview_webdav_sync(setup));
    let started = Instant::now();
    while !waftmail_core::updater::activity_running() {
        if started.elapsed() > Duration::from_secs(10) {
            return Err("the account sync preview never held the update gate".into());
        }
        pause(cx, 20).await;
    }
    println!("[update-e2e] the account sync preview holds the update gate");
    let before = cx.update(|_, cx| compose::open_windows(cx)).map_err(gone)?;
    this.update_in(cx, |app, window, cx| app.run_compose_action(ComposeAction::New, window, cx)).map_err(gone)?;
    let mut composing = None;
    let started = Instant::now();
    while composing.is_none() {
        if started.elapsed() > Duration::from_secs(10) {
            return Err("no compose window opened".into());
        }
        pause(cx, 50).await;
        composing = cx
            .update(|_, cx| compose::open_windows(cx))
            .map_err(gone)?
            .into_iter()
            .find(|h| !before.iter().any(|b| b.window_id() == h.window_id()));
    }
    let composing = composing.unwrap();
    pause(cx, 300).await;
    let draft_id = composing
        .update(cx, |view, window, cx| {
            view.type_message(&["reader@example.test"], "Before the update", "<p>Typed just before restarting.</p>", window, cx);
            view.draft_id().to_owned()
        })
        .map_err(|_| "the compose window closed".to_owned())?;
    probe::click(cx, "update-notes-action").await?;
    wait(this, cx, "the install was refused while the account sync ran", 30, |app| {
        !app.updater.installing && toast_shown(app, "正在发信或处理邮箱账号，请稍后重启更新")
    })
    .await?;
    let open = cx.update(|_, cx| compose::open_windows(cx)).map_err(gone)?;
    if open.iter().any(|h| h.window_id() == composing.window_id()) {
        return Err("the compose window is still open".into());
    }
    let saved = {
        let (core, id) = (core.clone(), draft_id.clone());
        cx.background_executor().spawn(async move { core.draft_request(&id).map_err(|e| e.message().to_owned()) }).await?
    };
    if !saved.as_ref().is_some_and(|r| r.html_body.contains("Typed just before restarting.")) {
        return Err(format!("the draft was not saved before the install: {saved:?}"));
    }
    let still = this.update(cx, |app, _| (phase(app), app.updater.downloaded.is_some())).map_err(gone)?;
    if still != (Some(Phase::Ready), true) {
        return Err(format!("after the refusal the update is {still:?}"));
    }
    checkpoint(cx, "busy").await?;
    let previewed = preview.await;
    println!("[update-e2e] the account sync preview ended: {}", if previewed.is_ok() { "ok" } else { "with an error" });

    // 4. Installed, and Waft quits to restart into it.
    probe::click(cx, "update-notes-action").await?;
    wait(this, cx, "installed; Waft restarts", 60, |app| app.updater.quit_held).await?;
    let state = this.update(cx, |app, _| (phase(app), app.updater.downloaded.is_some(), app.updater.installing)).map_err(gone)?;
    if state != (Some(Phase::RestartRequired), false, false) {
        return Err(format!("after the install the update is {state:?}"));
    }
    Ok(())
}

/// Linux: no in-app updates. Nothing is asked, nothing is shown.
async fn unsupported(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    // Past the automatic check's 5 seconds.
    pause(cx, 7_000).await;
    let quiet = this
        .update(cx, |app, _| app.updater.notice.is_none() && !app.updater.checking && !app.updater.supported())
        .map_err(gone)?;
    if !quiet {
        return Err("an unsupported system checked for updates".into());
    }
    if probe::bounds(cx, "update-card", 1).await.is_ok() {
        return Err("the update card is drawn".into());
    }
    this.update_in(cx, |app, window, cx| app.open_settings(Some("about"), window, cx)).map_err(gone)?;
    pause(cx, 500).await;
    if probe::bounds(cx, "check-update", 1).await.is_ok() {
        return Err("检查更新 is shown".into());
    }
    // The button would check now; it is not there, and the update code refuses too.
    this.update(cx, |app, cx| app.check_for_update(true, cx)).map_err(gone)?;
    pause(cx, 500).await;
    if this.update(cx, |app, _| app.updater.checking || app.updater.notice.is_some()).map_err(gone)? {
        return Err("an unsupported system checked for updates".into());
    }
    checkpoint(cx, "unsupported").await
}
