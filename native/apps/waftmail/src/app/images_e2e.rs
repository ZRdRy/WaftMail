//! `--demo images-e2e:<imap>:<smtp>`: remote pictures end to end, driven by
//! tests/remote_images_e2e.rs. On a new data directory the window adds an account on the test's
//! loopback IMAP/SMTP servers, whose mails show pictures from the test's loopback HTTPS
//! server (and one its own, `cid:`), then checks what `useDefaultRemoteImages` and MessageBodyBlock do in the app. It
//! starts with 阻止远程图片 on, so the mail the list opens by itself asks for nothing.
//!
//! 1. "Pictures A", checked safe (or worth caution), is blocked while the setting is on
//!    (已屏蔽 4 张远程图片) and asks for nothing;
//! 2. the setting switched off while A is open loads its pictures, and the body grows as they
//!    arrive; on again blocks them, off again shows them;
//! 3. "Pictures C" opened with the setting off loads its picture by itself;
//! 4. "Pictures B", opened while the setting is on, asks for nothing until
//!    显示这封邮件的图片 is pressed; then it grows, and switching the setting no longer blocks it;
//! 5. opening B again after another mail blocks its pictures again (the allow is the open
//!    card's, as in the app);
//! 6. "Pictures D" shows the two pictures it carries itself (`cid:`), whatever the setting:
//!    the first time it is opened, and again after another mail.
//!
//! The test then checks on the server what was asked for, and how.

use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};

use super::settings::values::Change;
use super::WaftApp;

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";

impl WaftApp {
    pub(super) fn images_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut ports = demo.split(':').skip(1).map(|p| p.parse::<u16>().ok());
        let (Some(Some(imap)), Some(Some(smtp))) = (ports.next(), ports.next()) else {
            println!("[images-e2e] FAIL: usage --demo images-e2e:<imap port>:<smtp port>");
            std::process::exit(1);
        };
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[images-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        if !self.mailbox.accounts.is_empty() {
            println!("[images-e2e] FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        cx.spawn_in(window, async move |this, cx| match run(&this, core, imap, smtp, cx).await {
            Ok(()) => {
                println!("[images-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[images-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

/// What the open conversation's first card shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Shown {
    has_body: bool,
    /// The body shown is the one last asked for: a card made again in the background shows
    /// the body before until the new one lands (`remote` is what was asked for).
    made: bool,
    remote: bool,
    blocked: usize,
    requests: usize,
    answers: usize,
    height: f32,
    /// Its own (`cid:`) pictures that arrived; none while they are still asked for.
    inline: Option<usize>,
}

fn shown(app: &WaftApp, subject: &str) -> Option<Shown> {
    let view = app.reader.thread.as_ref()?;
    let card = view.cards.first().filter(|c| c.msg.subject == subject)?;
    let body = card.body.as_ref().map(|b| b.borrow());
    Some(Shown {
        has_body: body.is_some(),
        made: !card.building,
        remote: card.remote_images,
        blocked: card.blocked_images,
        requests: body.as_ref().map_or(0, |b| b.doc.remote_image_requests()),
        answers: body.as_ref().map_or(0, |b| b.doc.remote_image_answers()),
        height: body.as_ref().map_or(0., |b| b.doc.reader_layout().frame_height),
        inline: card.inline_images.as_ref().map(Vec::len),
    })
}

fn thread_by_subject(app: &WaftApp, subject: &str) -> Option<String> {
    app.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
}

/// Polls `check` every 50 ms for up to `seconds`, the window drawn in between (bodies are laid
/// out when drawn).
async fn wait_for<T>(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    seconds: u64,
    mut check: impl FnMut(&mut WaftApp) -> Option<T>,
) -> Result<T, String> {
    let started = Instant::now();
    loop {
        let found = this
            .update(cx, |app, cx| {
                cx.notify();
                check(app)
            })
            .map_err(|_| "the window closed".to_owned())?;
        if let Some(found) = found {
            println!("[images-e2e] {what}");
            return Ok(found);
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("timed out waiting for: {what}"));
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
}

/// Waits until every picture the open body asked for has been answered and its height has
/// stopped changing for 600 ms.
///
/// Bodies are laid out when the window is drawn, and macOS stops drawing a window that is
/// covered (GPUI stops its display link on `windowDidChangeOcclusionState`). When the window is
/// covered and the body waits for a layout, this lays it out at its column width as the next
/// frame would; while the window is shown, a layout still pending after 2 s fails the run.
async fn settled(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, subject: &str) -> Result<Shown, String> {
    let mut last = None;
    let mut since = Instant::now();
    let started = Instant::now();
    let mut pending_since: Option<Instant> = None;
    loop {
        let now = this.update_in(cx, |app, window, cx| {
            cx.notify();
            let card = app.reader.thread.as_ref().and_then(|v| v.cards.first()).filter(|c| c.msg.subject == subject);
            let body = card.and_then(|c| c.body.clone());
            let pending = body.as_ref().is_some_and(|b| b.borrow().doc.needs_layout());
            if pending && !window.is_visible() {
                let mut body = body.as_ref().map(|b| b.borrow_mut());
                if let Some(body) = body.as_mut() {
                    let column = body.doc.reader_layout().column_width;
                    if column > 0. {
                        body.doc.layout(column);
                        println!("[images-e2e] the window is covered: {subject} laid out without a frame");
                    }
                }
            }
            let pending = body.as_ref().is_some_and(|b| b.borrow().doc.needs_layout());
            (shown(app, subject), pending)
        });
        let (now, pending) = now.map_err(|_| "the window closed".to_owned())?;
        // Pending here means the window is shown (a covered one was laid out above) and has not
        // drawn the body since its picture arrived.
        match (pending, pending_since) {
            (false, _) => pending_since = None,
            (true, None) => pending_since = Some(Instant::now()),
            (true, Some(at)) if at.elapsed() > Duration::from_secs(2) => {
                return Err(format!("{subject}: the window is shown but the body was not laid out again ({now:?})"));
            }
            _ => {}
        }
        // The fetcher counts an answer before waking GPUI to lay out the new image.
        // Time spent waiting for that answer cannot count towards the settled frame.
        if now != last {
            since = Instant::now();
        }
        last = now;
        let answered = last.is_some_and(|s| s.answers == s.requests);
        if let Some(s) = last.filter(|s| answered && !pending && s.has_body && s.made && s.height > 0. && since.elapsed() > Duration::from_millis(600)) {
            return Ok(s);
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(format!("{subject}: the body did not settle ({last:?})"));
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
}

async fn run(this: &WeakEntity<WaftApp>, core: waftmail_core::Core, imap: u16, smtp: u16, cx: &mut AsyncWindowContext) -> Result<(), String> {
    use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(|_| "the window closed".to_owned())
    };
    let set_block = |cx: &mut AsyncWindowContext, on: bool| {
        update(cx, &mut |app, _, cx| app.change_setting(Change::BlockRemoteImages(on), cx))
    };
    let select = |cx: &mut AsyncWindowContext, subject: &str| {
        update(cx, &mut |app, _, cx| {
            if let Some(id) = thread_by_subject(app, subject) {
                app.select_thread(&id);
                cx.notify();
            }
        })
    };
    // 阻止远程图片 on to begin with, so the mail the list opens by itself asks for nothing.
    set_block(cx, true)?;
    core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: USER.into(),
        display_name: Some("Reader".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: ServerConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: imap,
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "127.0.0.1".into(),
            smtp_port: smtp,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
            login_name: None,
        },
    })
    .await
    .map_err(|e| e.message().to_owned())?;
    wait_for(this, cx, "the four mails are listed", 60, |app| {
        ["Pictures A", "Pictures B", "Pictures C", "Pictures D"].iter().all(|s| thread_by_subject(app, s).is_some()).then_some(())
    })
    .await?;
    let verdict = |subject: &'static str| {
        move |app: &mut WaftApp| {
            let card = app.reader.thread.as_ref()?.cards.first().filter(|c| c.msg.subject == subject)?;
            card.msg.security_analysis.as_ref().map(|a| a.risk_level.clone())
        }
    };

    // 1. A, checked safe (or worth caution), with the setting on: blocked, nothing asked for.
    select(cx, "Pictures A")?;
    let risk = wait_for(this, cx, "A has its security verdict", 60, verdict("Pictures A")).await?;
    println!("[images-e2e] A's verdict: {risk}");
    if !matches!(risk.as_str(), "safe" | "caution") {
        return Err(format!("A should be checked as safe or caution, not {risk}"));
    }
    let blocked = settled(this, cx, "Pictures A").await?;
    println!("[images-e2e] A with 阻止远程图片: {blocked:?}");
    // blockedImageCount counts the four remote <img>s (the CSS background isn't an image the
    // sanitizer counts, and the tracker pixel is gone).
    if blocked.remote || blocked.blocked != 4 || blocked.requests != 0 {
        return Err(format!("A should show 已屏蔽 4 张远程图片 and ask for nothing: {blocked:?}"));
    }

    // 2. The setting switched off while A is open: its pictures load, and the body grows as
    //    they arrive.
    set_block(cx, false)?;
    let early = wait_for(this, cx, "A is made again with its pictures allowed", 20, |app| {
        shown(app, "Pictures A").filter(|s| s.has_body && s.made && s.remote && s.height > 0. && s.requests == 5)
    })
    .await?;
    // The loopback server holds the unsized chart until we have measured its placeholder.
    println!("[images-e2e] release a-big");
    let loaded = settled(this, cx, "Pictures A").await?;
    println!("[images-e2e] A: {early:?} first, then {loaded:?}");
    // Five requests: the three pictures, the plain http one (asked for at its own address,
    // its port not http's) and the one redirected to plain http (refused at the redirect); the
    // tracker pixel removed.
    if loaded.blocked != 0 || loaded.requests != 5 {
        return Err(format!("A should ask for five pictures and block none: {loaded:?}"));
    }
    // The 300×200 picture arrives where a line of text was.
    if early.answers == early.requests || loaded.height < early.height + 150. {
        return Err(format!("A's body did not grow as its pictures arrived: {early:?} → {loaded:?}"));
    }
    println!("[images-e2e] metrics [{},{},{},{},{}]", early.requests, early.answers, loaded.answers, early.height, loaded.height);
    // On and off again.
    set_block(cx, true)?;
    let again_blocked = settled(this, cx, "Pictures A").await?;
    if again_blocked.remote || again_blocked.blocked != 4 || (again_blocked.height - blocked.height).abs() > 1. {
        return Err(format!("A should be blocked again: {again_blocked:?} (was {blocked:?})"));
    }
    set_block(cx, false)?;
    let again = settled(this, cx, "Pictures A").await?;
    println!("[images-e2e] A with the setting off again: {again:?}");
    if !again.remote || again.blocked != 0 || (again.height - loaded.height).abs() > 1. {
        return Err(format!("A should show its pictures again: {again:?} (was {loaded:?})"));
    }

    // 3. C opened with the setting off loads its picture by itself.
    select(cx, "Pictures C")?;
    let risk = wait_for(this, cx, "C has its security verdict", 60, verdict("Pictures C")).await?;
    let c = settled(this, cx, "Pictures C").await?;
    println!("[images-e2e] C ({risk}) opened: {c:?}");
    // C's picture has 1x and 2x candidates: the one for this display is asked for (checked on
    // the server by the test).
    let scale = this.update_in(cx, |_, window, _| window.scale_factor()).map_err(|_| "the window closed".to_owned())?;
    println!("[images-e2e] display scale: {scale}");
    if !c.remote || c.blocked != 0 || c.requests != 1 {
        return Err(format!("C should load its picture by default: {c:?}"));
    }

    // 4. B opened with the setting on: nothing is asked for until 显示这封邮件的图片.
    set_block(cx, true)?;
    select(cx, "Pictures B")?;
    wait_for(this, cx, "B has its security verdict", 60, verdict("Pictures B")).await?;
    let b_blocked = settled(this, cx, "Pictures B").await?;
    println!("[images-e2e] B blocked: {b_blocked:?}");
    if b_blocked.remote || b_blocked.blocked != 2 || b_blocked.requests != 0 {
        return Err(format!("B should show 已屏蔽 2 张远程图片 and ask for nothing: {b_blocked:?}"));
    }
    let before = update_body_ptr(this, cx)?;
    update(cx, &mut |app, _, cx| app.show_card_images(0, cx))?;
    println!("[images-e2e] 显示这封邮件的图片 pressed");
    let b_shown = settled(this, cx, "Pictures B").await?;
    println!("[images-e2e] B shown: {b_shown:?}");
    if !b_shown.remote || b_shown.blocked != 0 || b_shown.requests != 2 || b_shown.height < b_blocked.height + 100. {
        return Err(format!("B should load its two pictures: {b_shown:?} (was {b_blocked:?})"));
    }
    let shown_body = update_body_ptr(this, cx)?;
    if shown_body == before {
        return Err("B's body was not made again".into());
    }
    // The setting switched now leaves B as it is (allowed for this version of its body).
    set_block(cx, false)?;
    set_block(cx, true)?;
    let b_kept = settled(this, cx, "Pictures B").await?;
    if !b_kept.remote || update_body_ptr(this, cx)? != shown_body {
        return Err(format!("B should keep its pictures, body untouched: {b_kept:?}"));
    }
    println!("[images-e2e] B keeps its pictures while the setting is switched");

    // 5. Another mail, then B again: blocked again (the allow was the open card's).
    select(cx, "Pictures A")?;
    settled(this, cx, "Pictures A").await?;
    select(cx, "Pictures B")?;
    let b_reopened = settled(this, cx, "Pictures B").await?;
    println!("[images-e2e] B opened again: {b_reopened:?}");
    if b_reopened.remote || b_reopened.blocked != 2 || b_reopened.requests != 0 {
        return Err(format!("B should be blocked again: {b_reopened:?}"));
    }

    // 6. D's own pictures, 200×150 and 120×90, show with 阻止远程图片 on (nothing is remote):
    //    as it is opened, and when it is opened again.
    let mut heights = Vec::new();
    for time in ["opened", "opened again"] {
        select(cx, "Pictures D")?;
        wait_for(this, cx, &format!("D {time}: its two pictures arrive"), 20, |app| {
            shown(app, "Pictures D").filter(|s| s.inline == Some(2))
        })
        .await?;
        let d = settled(this, cx, "Pictures D").await?;
        println!("[images-e2e] D {time}: {d:?}");
        if d.blocked != 0 || d.requests != 0 || d.height < 150. + 90. {
            return Err(format!("D should show its two pictures: {d:?}"));
        }
        heights.push(d.height);
        select(cx, "Pictures B")?;
        settled(this, cx, "Pictures B").await?;
    }
    if (heights[0] - heights[1]).abs() > 1. {
        return Err(format!("D should look the same opened again: {heights:?}"));
    }
    Ok(())
}

/// The open first card's body, as an address (to tell whether it was made again).
fn update_body_ptr(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Result<usize, String> {
    this.update(cx, |app, _| {
        app.reader.thread.as_ref().and_then(|v| v.cards.first()).and_then(|c| c.body.as_ref()).map_or(0, |b| std::rc::Rc::as_ptr(b) as usize)
    })
    .map_err(|_| "the window closed".to_owned())
}
