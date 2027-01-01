//! `--demo reader-ai-e2e:<imap>:<smtp>:<model>`: the reader's AI end to end, driven by
//! tests/reader_ai_e2e.rs against loopback servers only. On a new data directory the window
//! saves the AI settings through the core (a custom service at the test's stand-in model, with a
//! key), adds an account on the test's IMAP/SMTP servers, opens "Quarterly plan", selects its
//! text and, in the 问 AI panel:
//!
//! 1. 解释这段: the answer appears piece by piece as the model writes it;
//! 2. a typed question with 附上邮件正文 (the test checks the mail went with it);
//! 3. a question the model fails on (500): the notice with 重试, which asks again;
//! 4. a question the model refuses the key for (401): 更新密钥 sets AI up in the panel with a new
//!    key, which is tested and saved, and the question is asked again by itself;
//! 5. 停止 while the model is writing: what was written stays, no failure, the request ends;
//! 6. the panel closed while the model is writing: the request ends;
//! 7. AI 智能回复 (the toolbar's AI button): 礼貌确认 written as it comes, then opened as a
//!    reply to Bob in a compose window with the model's subject and words; there, AI 草稿's
//!    换一版 writes it again (shown over the editor as it comes; both versions kept and
//!    stepped through), 更短 is stopped while written (the draft stays), the drawer's 润色优化
//!    is previewed (unsafe links dropped) and 采用替换 puts it in the draft and the subject, and
//!    an instruction the model fails on (500) is retried with 重试 and 追加到正文 adds it;
//! 8. 停止 while a reply is written: nothing opens, the request ends;
//! 9. 发送前检查附件: a new message that speaks of a deck without attaching it, the decision
//!    model (System One, at the same stand-in) asked before sending: sending stops at the
//!    confirmation that says so;
//! 10. with AI turned off, the panel sets AI up first;
//! 11. the panel opened on a long mail as soon as its text is there, while its body is still
//!     being laid out and its frame grows to it, at the top and scrolled: it stays open, as
//!     React's closes only on a scroll or a resize (what it watches is logged as it changes);
//! 12. the panel opened through the text menu's 问 AI on a word under a picture the test's
//!     picture server holds until then (remote pictures allowed), at the top and scrolled 150px:
//!     once it comes, the body grows by all of it with nothing cut off, the reader stays where
//!     it was, and the panel stays open where it opened, as React's (anchored where the
//!     selection was, closed only by a scroll event or a resize; WebKit doesn't move scrollTop
//!     when the frame grows).
//!
//! Each step prints `[ai-e2e] mark <step>` once done and what the panel shows as
//! `[ai-e2e] panel …` lines.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};
use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, SaveAiConfigRequest, ServerConfig};

use super::PanelKind;
use crate::app::settings::field::FieldEvent;
use crate::app::WaftApp;

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";
pub(super) const SUBJECT: &str = "Quarterly plan";
/// Long mails (tests/reader_ai_e2e.rs), opened in step 11 while their bodies are laid out.
const LONG_SUBJECTS: [&str; 2] = ["Layout check", "Layout check, scrolled"];
/// Step 12's mails, the key their picture is held by, and whether the reader is scrolled first.
const GROW: [(&str, &str, bool); 2] = [("Pictures arrive", "grow-top", false), ("Pictures arrive, scrolled", "grow-scrolled", true)];

fn thread_by_subject(app: &WaftApp, subject: &str) -> Option<String> {
    app.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
}

/// What the panel shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PanelShown {
    pub kind: Option<PanelKind>,
    pub busy: bool,
    pub result: String,
    pub failure: Option<(String, String)>,
    pub setting_up: bool,
    pub setup_intro: Option<String>,
    pub stop_button: bool,
}

impl WaftApp {
    pub(super) fn panel_shown(&self) -> PanelShown {
        let p = self.reader.translation.panel.as_ref();
        PanelShown {
            kind: p.map(|p| p.kind),
            busy: p.is_some_and(|p| p.busy),
            result: p.map(|p| p.result.clone()).unwrap_or_default(),
            failure: p.and_then(|p| p.ai_failure.as_ref()).map(|f| (format!("{:?}", f.kind), f.message.clone())),
            setting_up: p.is_some_and(|p| p.setup.is_some()),
            setup_intro: p.and_then(|p| p.setup.as_ref()).and_then(|s| s.intro.clone()),
            stop_button: p.is_some_and(|p| p.kind == PanelKind::Ai && p.busy),
        }
    }

    pub(crate) fn reader_ai_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut ports = demo.split(':').skip(1).map(|p| p.parse::<u16>().ok());
        let (Some(Some(imap)), Some(Some(smtp)), Some(Some(model))) = (ports.next(), ports.next(), ports.next()) else {
            println!("[ai-e2e] FAIL: usage --demo reader-ai-e2e:<imap port>:<smtp port>:<model port>");
            std::process::exit(1);
        };
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[ai-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        cx.spawn_in(window, async move |this, cx| match run(&this, core, imap, smtp, model, cx).await {
            Ok(()) => {
                println!("[ai-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[ai-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

/// Polls `check` every 20 ms for up to `seconds`, the window drawn in between.
pub(super) async fn wait_for<T>(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    seconds: u64,
    mut check: impl FnMut(&mut WaftApp) -> Option<T>,
) -> Result<T, String> {
    let started = Instant::now();
    loop {
        let found = this
            .update_in(cx, |app, _, cx| {
                cx.notify();
                check(app)
            })
            .map_err(|_| "the window closed".to_owned())?;
        if let Some(found) = found {
            println!("[ai-e2e] {what} ({} ms)", started.elapsed().as_millis());
            return Ok(found);
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            let dismissed = this.update(cx, |app, _| app.reader.translation.panel_dismissed.clone()).ok().flatten();
            return Err(match dismissed {
                Some(why) => format!("timed out waiting for: {what} (the panel had closed by itself: {why})"),
                None => format!("timed out waiting for: {what}"),
            });
        }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
}

pub(super) fn ai_settings(url: &str, key: Option<&str>, enabled: bool) -> SaveAiConfigRequest {
    SaveAiConfigRequest {
        enabled,
        provider_preset: "custom".into(),
        base_url: url.into(),
        model: "mock-chat".into(),
        auto_analyze_phishing: false,
        api_key: key.map(str::to_owned),
        extra_body: None,
        thinking_enabled: Some(false),
    }
}

/// Adds the test's account and waits for `subject` to be listed and shown.
pub(super) async fn open_mail(
    this: &WeakEntity<WaftApp>,
    core: &waftmail_core::Core,
    imap: u16,
    smtp: u16,
    subject: &str,
    cx: &mut AsyncWindowContext,
) -> Result<(), String> {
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
    let id = wait_for(this, cx, "the mail is listed", 60, |app| thread_by_subject(app, subject)).await?;
    this.update(cx, |app, cx| {
        app.select_thread(&id);
        cx.notify();
    })
    .map_err(|_| "the window closed".to_owned())?;
    wait_for(this, cx, "the mail is shown", 30, |app| {
        let card = app.reader.thread.as_ref()?.cards.first().filter(|c| c.msg.subject == subject)?;
        let body = card.body.as_ref()?.borrow();
        (!body.doc.body_text_content().trim().is_empty()).then_some(())
    })
    .await
}

/// Waits until the window's size, the reader's scroll position and the body's height have
/// stayed the same for half a second: the panel closes itself when the first two change (as
/// React's does on a scroll or resize), which a window still settling would do mid-step.
pub(super) async fn settle(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Result<(), String> {
    let started = Instant::now();
    let (mut last, mut since) = (String::new(), Instant::now());
    loop {
        let now = this
            .update_in(cx, |app, window, cx| {
                cx.notify();
                let height = app.primary_card().and_then(|c| c.body.as_ref()).map(|b| b.borrow().doc.reader_layout().frame_height);
                format!("{:?} {:?} {:?}", window.viewport_size(), app.reader_scroll.offset(), height)
            })
            .map_err(|_| "the window closed".to_owned())?;
        if now != last {
            (last, since) = (now, Instant::now());
        } else if since.elapsed() > Duration::from_millis(500) {
            println!("[ai-e2e] the window settled: {last}");
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(20) {
            return Err(format!("the window kept changing: {last}"));
        }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
}

async fn run(this: &WeakEntity<WaftApp>, core: waftmail_core::Core, imap: u16, smtp: u16, model: u16, cx: &mut AsyncWindowContext) -> Result<(), String> {
    let url = format!("http://127.0.0.1:{model}/v1");
    let save = |req: SaveAiConfigRequest| {
        let core = core.clone();
        async move { core.save_ai_config(req).map_err(|e| e.to_string()) }
    };
    let saved = cx.background_executor().spawn(save(ai_settings(&url, Some("sk-e2e-reader"), true))).await?;
    this.update(cx, |app, _| app.settings.ai.config = Some(saved)).map_err(|_| "the window closed".to_owned())?;
    open_mail(this, &core, imap, smtp, SUBJECT, cx).await?;
    settle(this, cx).await?;

    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(|_| "the window closed".to_owned())
    };
    let open_panel = |cx: &mut AsyncWindowContext| {
        update(cx, &mut |app, window, cx| {
            let Some(body) = app.reader.thread.as_ref().and_then(|v| v.cards.first()).and_then(|c| c.body.clone()) else { return };
            let text = {
                let mut b = body.borrow_mut();
                b.doc.select_all();
                b.doc.selected_text().unwrap_or_default()
            };
            let anchor = (app.reader_left() + 60., 220., 240.);
            app.open_text_panel(PanelKind::Ai, text, anchor, &Rc::downgrade(&body), window, cx);
        })
    };
    // Done (or the panel gone, which the step then reports).
    let idle = |app: &mut WaftApp| {
        let shown = app.panel_shown();
        (!shown.busy || shown.kind.is_none()).then_some(shown)
    };
    open_panel(cx)?;
    // Drawn a few times: the panel closes itself when the reader scrolls or the window resizes.
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let opened = wait_for(this, cx, "the panel opened", 5, |app| Some(app.panel_shown())).await?;
    if opened.kind != Some(PanelKind::Ai) || opened.setting_up || opened.busy {
        return Err(format!("the panel isn't ready for a question: {opened:?}"));
    }

    // 1. 解释这段: the answer grows as it is written.
    update(cx, &mut |app, _, cx| {
        let question = app.lang.t("解释这段");
        app.submit_panel_question(question, cx);
    })?;
    let mut seen = Vec::new();
    let done = wait_for(this, cx, "the explanation finished", 30, |app| {
        let shown = app.panel_shown();
        if seen.last() != Some(&shown.result) {
            seen.push(shown.result.clone());
        }
        (!shown.busy).then_some(shown)
    })
    .await?;
    let growing = seen.iter().filter(|r| !r.is_empty()).count();
    println!("[ai-e2e] explained: {} steps {:?} then {:?}", growing, seen, done);
    if growing < 3 || done.failure.is_some() || done.kind.is_none() {
        return Err(format!("the answer didn't arrive piece by piece: {seen:?} {done:?}"));
    }
    println!("[ai-e2e] mark explained");

    // 2. A typed question, with the mail.
    update(cx, &mut |app, _, cx| {
        let Some(panel) = app.reader.translation.panel.as_mut() else { return };
        panel.include_context = true;
        if let Some(field) = panel.question.clone() {
            field.update(cx, |f, cx| {
                f.set_text("When does search ship?", cx);
                cx.emit(FieldEvent::Submitted);
            });
        }
    })?;
    let asked = wait_for(this, cx, "the typed question was answered", 30, |app| idle(app).filter(|s| !s.result.is_empty())).await?;
    println!("[ai-e2e] asked with the mail: {:?}", asked.result);
    println!("[ai-e2e] mark context");

    // 3. The model fails (500): 重试 asks again.
    update(cx, &mut |app, _, cx| {
        if let Some(panel) = app.reader.translation.panel.as_mut() {
            panel.include_context = false;
        }
        app.ask_panel("fail-500 once".into(), None, cx);
    })?;
    let failed = wait_for(this, cx, "the request failed", 30, |app| idle(app).filter(|s| s.failure.is_some())).await?;
    println!("[ai-e2e] failed: {failed:?}");
    if failed.failure.as_ref().map(|f| f.0.as_str()) != Some("Server") || !failed.result.is_empty() {
        return Err(format!("not a server failure: {failed:?}"));
    }
    update(cx, &mut |app, _, cx| app.ask_panel_again(cx))?;
    let retried = wait_for(this, cx, "the retry was answered", 30, |app| idle(app).filter(|s| !s.result.is_empty())).await?;
    println!("[ai-e2e] retried: {retried:?}");
    if retried.failure.is_some() {
        return Err(format!("the retry failed: {retried:?}"));
    }
    println!("[ai-e2e] mark retried");

    // 4. The key is refused (401): 更新密钥 sets AI up in the panel, then the question again.
    update(cx, &mut |app, _, cx| app.ask_panel("fail-401".into(), None, cx))?;
    let refused = wait_for(this, cx, "the key was refused", 30, |app| idle(app).filter(|s| s.failure.is_some())).await?;
    println!("[ai-e2e] refused: {refused:?}");
    if refused.failure.as_ref().map(|f| f.0.as_str()) != Some("Key") {
        return Err(format!("not a key failure: {refused:?}"));
    }
    // 更新密钥 on the panel: a panel already gone is the failure, said at once with the reason.
    let mut gone = None;
    update(cx, &mut |app, _, cx| {
        match app.reader.translation.panel.as_mut() {
            Some(panel) => {
                panel.fixing = true;
                panel.setup = None;
            }
            None => gone = Some(app.reader.translation.panel_dismissed.clone().unwrap_or_else(|| "closed, not by itself".into())),
        }
        cx.notify();
    })?;
    if let Some(why) = gone {
        return Err(format!("the panel was gone before 更新密钥: {why}"));
    }
    let fixing = wait_for(this, cx, "the panel sets AI up", 10, |app| Some(app.panel_shown()).filter(|s| s.setting_up)).await?;
    println!("[ai-e2e] setting up: {fixing:?}");
    update(cx, &mut |app, _, cx| {
        let Some(key) = app.reader.translation.panel.as_ref().and_then(|p| p.setup.as_ref()).map(|s| s.key.clone()) else { return };
        key.update(cx, |f, cx| {
            f.set_text("sk-e2e-new", cx);
            cx.emit(FieldEvent::Pasted);
        });
    })?;
    let fixed = wait_for(this, cx, "set up again and answered", 30, |app| {
        idle(app).filter(|s| !s.setting_up && !s.result.is_empty() && s.failure.is_none())
    })
    .await?;
    let has_key = this.update(cx, |app, _| app.ai_config().has_api_key).map_err(|_| "gone")?;
    println!("[ai-e2e] fixed: {fixed:?} key saved {has_key}");
    println!("[ai-e2e] mark fixed");

    // 5. 停止 while the model writes: what was written stays.
    update(cx, &mut |app, _, cx| app.ask_panel("hang".into(), None, cx))?;
    wait_for(this, cx, "the answer started", 30, |app| Some(app.panel_shown()).filter(|s| s.busy && s.stop_button && s.result.starts_with("Partial"))).await?;
    update(cx, &mut |app, _, cx| app.stop_panel_answer(cx))?;
    let stopped = wait_for(this, cx, "stopped", 5, |app| idle(app)).await?;
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let after = this.update(cx, |app, _| app.panel_shown()).map_err(|_| "gone")?;
    println!("[ai-e2e] stopped: {stopped:?} then {after:?}");
    if after.failure.is_some() || !after.result.starts_with("Partial") || after != stopped {
        return Err(format!("the stop didn't keep what was written: {after:?}"));
    }
    println!("[ai-e2e] mark stopped");

    // 6. The panel closed while the model writes.
    update(cx, &mut |app, _, cx| app.ask_panel("hang".into(), None, cx))?;
    wait_for(this, cx, "the answer started again", 30, |app| Some(app.panel_shown()).filter(|s| s.busy && s.result.starts_with("Partial"))).await?;
    update(cx, &mut |app, window, cx| app.close_translation_panel(true, window, cx))?;
    cx.background_executor().timer(Duration::from_millis(300)).await;
    println!("[ai-e2e] mark closed");

    reply_steps(this, &core, model, cx).await?;

    // 10. AI off: the panel sets it up first.
    let saved = cx.background_executor().spawn(save(ai_settings(&url, None, false))).await?;
    this.update(cx, |app, _| app.settings.ai.config = Some(saved)).map_err(|_| "the window closed".to_owned())?;
    open_panel(cx)?;
    let setup = wait_for(this, cx, "the panel sets AI up first", 10, |app| Some(app.panel_shown()).filter(|s| s.setting_up)).await?;
    println!("[ai-e2e] off: {setup:?}");
    println!("[ai-e2e] mark off");

    // 11. Opened while the body is laid out, at the top and scrolled: the panel stays.
    for (subject, scrolled) in [(LONG_SUBJECTS[0], false), (LONG_SUBJECTS[1], true)] {
        layout_step(this, subject, scrolled, cx).await?;
    }
    println!("[ai-e2e] mark layout");

    // 12. A picture coming after the panel opened: the body grows under it.
    this.update(cx, |app, cx| app.change_setting(crate::app::settings::values::Change::BlockRemoteImages(false), cx))
        .map_err(|_| "the window closed".to_owned())?;
    for (subject, hold, scrolled) in GROW {
        grow_step(this, subject, hold, scrolled, cx).await?;
    }
    println!("[ai-e2e] mark grow");
    cx.background_executor().timer(Duration::from_millis(1500)).await;
    Ok(())
}

/// What the panel's close rule watches (the window's size, the reader's place) and what moves
/// under it as a body is laid out (how far the reader can scroll, the body's height).
fn watched(app: &WaftApp, window: &Window) -> String {
    let height = app.primary_card().and_then(|c| c.body.as_ref()).map(|b| b.borrow().doc.reader_layout().frame_height);
    format!(
        "window {:?} scroll {:?} max {:?} body {:?}",
        window.viewport_size(),
        app.reader_scroll.offset().y,
        app.reader_scroll.max_offset().y,
        height
    )
}

/// Step 11 for one mail: selected, the panel opened on it as soon as its text is there (scrolled
/// first by as much as the reader allows then, up to 150px, as a reader would), then watched
/// until nothing has changed for 600 ms. The panel closing on its own fails the step.
async fn layout_step(this: &WeakEntity<WaftApp>, subject: &str, scrolled: bool, cx: &mut AsyncWindowContext) -> Result<(), String> {
    let id = wait_for(this, cx, "the long mail is listed", 30, |app| thread_by_subject(app, subject)).await?;
    this.update(cx, |app, cx| {
        app.select_thread(&id);
        cx.notify();
    })
    .map_err(gone)?;
    let started = Instant::now();
    let mut log: Vec<String> = Vec::new();
    let mut opened = false;
    let mut since = Instant::now();
    loop {
        let (now, gone_why) = this
            .update_in(cx, |app, window, cx| {
                cx.notify();
                if !opened {
                    let body = app
                        .reader
                        .thread
                        .as_ref()
                        .and_then(|v| v.cards.first())
                        .filter(|c| c.msg.subject == subject)
                        .and_then(|c| c.body.clone())
                        .filter(|b| !b.borrow().doc.body_text_content().trim().is_empty());
                    if let Some(body) = body {
                        if scrolled {
                            let reachable = f32::from(app.reader_scroll.max_offset().y);
                            app.reader_scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-reachable.min(150.))));
                        }
                        let text = {
                            let mut b = body.borrow_mut();
                            b.doc.select_all();
                            b.doc.selected_text().unwrap_or_default()
                        };
                        let anchor = (app.reader_left() + 60., 220., 240.);
                        app.open_text_panel(PanelKind::Ai, text, anchor, &Rc::downgrade(&body), window, cx);
                        opened = true;
                    }
                    return (None, None);
                }
                let gone_why = app.reader.translation.panel.is_none().then(|| {
                    app.reader.translation.panel_dismissed.clone().unwrap_or_else(|| "closed, not by itself".into())
                });
                (Some(watched(app, window)), gone_why)
            })
            .map_err(gone)?;
        if let Some(why) = gone_why {
            return Err(format!("{subject}: the panel closed while the body was laid out: {why}; seen {log:?}"));
        }
        if let Some(now) = now {
            if log.last() != Some(&now) {
                log.push(now);
                since = Instant::now();
            } else if since.elapsed() > Duration::from_millis(600) {
                break;
            }
        }
        if started.elapsed() > Duration::from_secs(20) {
            return Err(format!("{subject}: never settled: {log:?}"));
        }
        cx.background_executor().timer(Duration::from_millis(10)).await;
    }
    println!("[ai-e2e] layout {}: open through {} states: {log:?}", if scrolled { "scrolled" } else { "top" }, log.len());
    this.update_in(cx, |app, window, cx| app.close_translation_panel(true, window, cx)).map_err(gone)?;
    Ok(())
}

/// The panel's anchor and the corner it is drawn at (as render_translation_panel places it).
fn panel_place(app: &WaftApp, window: &Window) -> Option<((f32, f32, f32), (f32, f32))> {
    let panel = app.reader.translation.panel.as_ref()?;
    let viewport = window.viewport_size();
    let reader = (app.reader_left(), 0., f32::from(viewport.width), f32::from(viewport.height));
    let (x, top, bottom) = panel.anchor;
    let size = (super::WIDTH.min(reader.2 - reader.0 - 16.), panel.height.get());
    Some((panel.anchor, super::place(x, top, bottom, size, reader, window.scale_factor())))
}

/// Step 12's view of the reader, the mail's body and the panel.
#[derive(Clone, Debug, PartialEq)]
struct Grown {
    window: (f32, f32),
    scroll: f32,
    max: f32,
    frame: f32,
    content: f32,
    requests: usize,
    answers: usize,
    panel: Option<((f32, f32, f32), (f32, f32))>,
}

fn grown(app: &WaftApp, window: &Window, subject: &str) -> Option<Grown> {
    let body = app.reader.thread.as_ref()?.cards.first().filter(|c| c.msg.subject == subject)?.body.clone()?;
    let body = body.borrow();
    let layout = body.doc.reader_layout();
    let viewport = window.viewport_size();
    Some(Grown {
        window: (f32::from(viewport.width), f32::from(viewport.height)),
        scroll: f32::from(app.reader_scroll.offset().y),
        max: f32::from(app.reader_scroll.max_offset().y),
        frame: layout.frame_height,
        content: layout.content_height,
        requests: body.doc.remote_image_requests(),
        answers: body.doc.remote_image_answers(),
        panel: panel_place(app, window),
    })
}

/// Step 12 for one mail: laid out with its picture asked for (and held), scrolled 150px if
/// `scrolled`, a word on a line in the middle of the window selected and 问 AI chosen from the
/// text menu there; then `[ai-e2e] hold <key>: panel open` lets the test release the picture,
/// and the reader is watched until nothing has changed for 600 ms.
async fn grow_step(this: &WeakEntity<WaftApp>, subject: &str, hold: &str, scrolled: bool, cx: &mut AsyncWindowContext) -> Result<(), String> {
    let name = if scrolled { "scrolled" } else { "top" };
    let id = wait_for(this, cx, "the picture mail is listed", 30, |app| thread_by_subject(app, subject)).await?;
    this.update(cx, |app, cx| {
        app.select_thread(&id);
        cx.notify();
    })
    .map_err(gone)?;
    // Settled, with the picture asked for.
    let (mut last, mut since, started) = (None, Instant::now(), Instant::now());
    loop {
        let now = this.update_in(cx, |app, window, cx| {
            cx.notify();
            grown(app, window, subject)
        });
        let now = now.map_err(gone)?.filter(|g| g.requests >= 1 && g.frame > 0.);
        if now.is_some() && now == last {
            if since.elapsed() > Duration::from_millis(400) {
                break;
            }
        } else {
            (last, since) = (now, Instant::now());
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(format!("{subject}: never laid out with its picture asked for: {last:?}"));
        }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
    if scrolled {
        this.update(cx, |app, cx| {
            app.reader_scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(-150.)));
            cx.notify();
        })
        .map_err(gone)?;
        // Drawn there, so the body's place in the window is where it is now.
        cx.background_executor().timer(Duration::from_millis(200)).await;
    }
    this.update_in(cx, |app, window, cx| -> Result<(), String> {
        let card = app.reader.thread.as_ref().and_then(|v| v.cards.first()).filter(|c| c.msg.subject == subject).ok_or("the card is gone")?;
        let (body, focus) = (card.body.clone().ok_or("no body")?, card.focus.clone().ok_or("no focus")?);
        let at = {
            let mut b = body.borrow_mut();
            b.doc.select_all();
            let line = b.doc.selection_rects().into_iter().filter(|r| r.width() > 0. && r.height() > 0.).find_map(|r| {
                let (x, y) = (r.x0 + 3., (r.y0 + r.y1) / 2.);
                let at = b.to_window(x, y)?;
                (420. ..=560.).contains(&f32::from(at.y)).then_some((x, y, at))
            });
            let (x, y, at) = line.ok_or("no line in the middle of the window")?;
            b.doc.select_at(x, y, waftmail_mail_html::Granularity::Word);
            at
        };
        window.focus(&focus, cx);
        if !app.open_text_menu(Some(at), false, window, cx) {
            return Err(format!("the text menu didn't open on the word at {at:?}"));
        }
        app.run_text_action(2, window, cx);
        Ok(())
    })
    .map_err(gone)??;
    // Drawn, so the panel has measured itself and is placed as it stays.
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let before = this
        .update_in(cx, |app, window, cx| {
            cx.notify();
            grown(app, window, subject)
        })
        .map_err(gone)?
        .ok_or("the card is gone")?;
    if before.panel.is_none() || before.answers != 0 || before.scroll != if scrolled { -150. } else { 0. } {
        return Err(format!("{subject}: the panel should be open with the picture still held, at the place scrolled to: {before:?}"));
    }
    println!("[ai-e2e] hold {hold}: panel open");
    let (mut log, mut since, started) = (vec![format!("{before:?}")], Instant::now(), Instant::now());
    let mut now = before.clone();
    loop {
        let (seen, dismissed) = this
            .update_in(cx, |app, window, cx| {
                cx.notify();
                (grown(app, window, subject), app.reader.translation.panel_dismissed.clone())
            })
            .map_err(gone)?;
        let seen = seen.ok_or("the card is gone")?;
        if seen.panel.is_none() {
            return Err(format!("{subject}: the panel closed as the picture came: {}; seen {log:?}", dismissed.unwrap_or_else(|| "closed, not by itself".into())));
        }
        if seen != now {
            log.push(format!("{seen:?}"));
            (now, since) = (seen, Instant::now());
        } else if now.answers >= 1 && now.frame > before.frame && since.elapsed() > Duration::from_millis(600) {
            break;
        }
        if started.elapsed() > Duration::from_secs(20) {
            return Err(format!("{subject}: the picture never settled in: {log:?}"));
        }
        cx.background_executor().timer(Duration::from_millis(10)).await;
    }
    let grew = now.frame - before.frame;
    let line = format!(
        "body {} -> {} (content {}), reader max {} -> {}, scroll {} -> {}, panel {:?} -> {:?}, through {} states",
        before.frame,
        now.frame,
        now.content,
        before.max,
        now.max,
        before.scroll,
        now.scroll,
        before.panel,
        now.panel,
        log.len()
    );
    // The 300px picture in place of its line; the frame holds all the content and the reader
    // all the frame; the panel where it opened; the reader where it was.
    if grew < 250. || now.frame + 0.5 < now.content || (now.max - before.max - grew).abs() > 1. || now.panel != before.panel || now.scroll != before.scroll || now.window != before.window {
        return Err(format!("{subject}: {line}; seen {log:?}"));
    }
    println!("[ai-e2e] grow {name}: {line}");
    this.update_in(cx, |app, window, cx| app.close_translation_panel(true, window, cx)).map_err(gone)?;
    Ok(())
}

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

/// What the reply popover shows: open, writing, what was written, the failure, setting up.
fn reply_shown(app: &WaftApp) -> Option<(bool, bool, String, Option<String>, bool)> {
    let p = app.reader.ai_reply.popover.as_ref()?;
    Some((p.open, p.generating(), p.written.clone(), p.failure.as_ref().map(|f| format!("{:?}", f.kind)), p.setting_up()))
}

/// Steps 7 to 9: AI 智能回复, its 停止, and the attachment check before sending.
async fn reply_steps(this: &WeakEntity<WaftApp>, core: &waftmail_core::Core, model: u16, cx: &mut AsyncWindowContext) -> Result<(), String> {
    use crate::compose::{self, ComposePartial};
    let windows = |cx: &mut AsyncWindowContext| cx.update(|_, cx| compose::open_windows(cx)).map_err(gone);
    let before = windows(cx)?;

    // 7. 礼貌确认.
    this.update_in(cx, |app, window, cx| app.toggle_ai_reply(window, cx)).map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let opened = this.update(cx, |app, _| reply_shown(app)).map_err(gone)?;
    println!("[ai-e2e] reply popover: {opened:?}");
    if !opened.as_ref().is_some_and(|o| o.0 && !o.1 && !o.4) {
        return Err(format!("the reply popover isn't ready: {opened:?}"));
    }
    this.update(cx, |app, cx| {
        let choice = app.ai_reply_prefs().quick_replies.first().cloned();
        app.run_ai_reply(choice, String::new(), cx);
    })
    .map_err(gone)?;
    let mut seen: Vec<String> = Vec::new();
    let done = wait_for(this, cx, "the reply was written", 30, |app| {
        let shown = reply_shown(app)?;
        if seen.last() != Some(&shown.2) {
            seen.push(shown.2.clone());
        }
        (!shown.1).then_some(shown)
    })
    .await?;
    let growing = seen.iter().filter(|w| !w.is_empty()).count();
    println!("[ai-e2e] reply written: {growing} steps {seen:?} then {done:?}");
    if growing < 3 || done.0 || done.3.is_some() {
        return Err(format!("the reply wasn't written piece by piece and opened: {seen:?} {done:?}"));
    }
    // The notice shows as the reply is done (it lasts 4 s; the window may take longer to open).
    let toasts = this.update(cx, |app, _| app.toast_titles()).map_err(gone)?;
    println!("[ai-e2e] toasts: {toasts:?}");
    let mut opened = None;
    let started = Instant::now();
    while opened.is_none() {
        opened = windows(cx)?.into_iter().find(|h| !before.iter().any(|b| b.window_id() == h.window_id()));
        if started.elapsed() > Duration::from_secs(10) {
            return Err("no compose window opened for the reply".into());
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
    let handle = opened.ok_or("no window")?;
    println!("[ai-e2e] reply window opened ({} ms)", started.elapsed().as_millis());
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let request = handle.update(cx, |view, _, cx| view.current_request(cx)).map_err(gone)?;
    println!(
        "[ai-e2e] reply opened: to {:?} subject {:?} in-reply-to {:?} body {:?}",
        request.to, request.subject, request.in_reply_to, request.html_body
    );
    if request.to != ["bob@example.test"] || request.subject != "Re: Quarterly plan" || !request.html_body.contains("Thanks Bob") {
        return Err(format!("the reply opened wrong: {request:?}"));
    }
    if !toasts.iter().any(|t| t == "AI 已生成回复草稿，可继续微调或润色") {
        return Err(format!("no notice that the reply was drafted: {toasts:?}"));
    }
    println!("[ai-e2e] mark reply-opened");
    compose_ai_steps(&handle, cx).await?;
    handle.update(cx, |view, window, cx| view.press_discard(window, cx)).map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(500)).await;
    println!("[ai-e2e] mark replied");

    // 8. 停止 while the reply is written.
    let before = windows(cx)?;
    this.update_in(cx, |app, window, cx| app.toggle_ai_reply(window, cx)).map_err(gone)?;
    this.update(cx, |app, cx| app.run_ai_reply(None, "hang".into(), cx)).map_err(gone)?;
    wait_for(this, cx, "the reply started", 30, |app| reply_shown(app).filter(|s| s.1 && s.2.starts_with("Partial"))).await?;
    this.update(cx, |app, cx| app.stop_ai_reply(cx)).map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(400)).await;
    let stopped = this.update(cx, |app, _| reply_shown(app)).map_err(gone)?;
    // Nothing new opened. (Counting the windows would race with step 7's window, which may
    // still be closing after 舍弃.)
    let opened = windows(cx)?.into_iter().filter(|h| !before.iter().any(|b| b.window_id() == h.window_id())).count();
    println!("[ai-e2e] reply stopped: {stopped:?} new windows {opened}");
    if !stopped.as_ref().is_some_and(|s| s.0 && !s.1 && s.2.is_empty() && s.3.is_none()) || opened != 0 {
        return Err(format!("the stop didn't end the reply: {stopped:?}"));
    }
    this.update_in(cx, |app, window, cx| app.toggle_ai_reply(window, cx)).map_err(gone)?;
    println!("[ai-e2e] mark reply-stopped");

    // 9. The decision model asked before sending a message that speaks of a file.
    let decision = waftmail_core::decision_model::SaveDecisionConfigRequest {
        enabled: true,
        provider: "custom".into(),
        base_url: format!("http://127.0.0.1:{model}/v1/systemone"),
        model: "mock-decision".into(),
        protocol: "systemone".into(),
        reply: false,
        categories: false,
        send_check: true,
        phishing: false,
        api_key: Some("sk-e2e-decision".into()),
    };
    let saved = core.save_decision_config(decision).map_err(|e| e.to_string())?;
    println!("[ai-e2e] decision model: enabled {} send-check {} key {}", saved.enabled, saved.send_check, saved.has_api_key);
    let before = windows(cx)?;
    this.update_in(cx, |app, window, cx| app.open_compose(ComposePartial::default(), None, window, cx)).map_err(gone)?;
    let mut opened = None;
    let started = Instant::now();
    while opened.is_none() {
        opened = windows(cx)?.into_iter().find(|h| !before.iter().any(|b| b.window_id() == h.window_id()));
        if started.elapsed() > Duration::from_secs(10) {
            return Err("no compose window opened".into());
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
    let handle = opened.ok_or("no window")?;
    cx.background_executor().timer(Duration::from_millis(300)).await;
    handle
        .update(cx, |view, window, cx| {
            view.type_message(&["bob@example.test"], "Tuesday's deck", "<p>Here is the deck from Tuesday, have a look before we meet.</p>", window, cx);
            view.press_send(window, cx);
        })
        .map_err(gone)?;
    let started = Instant::now();
    let reason = loop {
        if let Some(reason) = handle.update(cx, |view, _, _| view.confirm_reason()).map_err(gone)? {
            break reason;
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err("sending didn't stop for the attachment".into());
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    };
    let title = handle.update(cx, |view, _, _| view.confirm_title()).map_err(gone)?;
    println!("[ai-e2e] before sending: {title:?} {reason:?}");
    if !reason.contains("正文提到了附件，但还没有添加文件。") {
        return Err(format!("the confirmation doesn't speak of the attachment: {reason:?}"));
    }
    handle
        .update(cx, |view, window, cx| {
            view.answer_confirm(false, window, cx);
            view.press_discard(window, cx);
        })
        .map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(500)).await;
    println!("[ai-e2e] mark attachment-check");
    Ok(())
}

/// Polls what the compose window's AI shows every 20 ms for up to `seconds`.
async fn wait_compose<T>(
    handle: &gpui::WindowHandle<crate::compose::ComposeWindow>,
    cx: &mut AsyncWindowContext,
    what: &str,
    seconds: u64,
    mut check: impl FnMut(&crate::compose::ComposeWindow, &gpui::App) -> Option<T>,
) -> Result<T, String> {
    let started = Instant::now();
    loop {
        let found = handle
            .update(cx, |view, _, cx| {
                cx.notify();
                check(view, cx)
            })
            .map_err(gone)?;
        if let Some(found) = found {
            println!("[ai-e2e] {what} ({} ms)", started.elapsed().as_millis());
            return Ok(found);
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            let shown = handle.update(cx, |view, _, cx| format!("{:?}", view.ai_shown(cx))).map_err(gone)?;
            return Err(format!("timed out waiting for: {what}: {shown}"));
        }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
}

/// Step 7's compose window: AI 草稿 (换一版, the versions, 更短 stopped) and the drawer
/// (润色优化 applied, a failed instruction retried and added).
async fn compose_ai_steps(handle: &gpui::WindowHandle<crate::compose::ComposeWindow>, cx: &mut AsyncWindowContext) -> Result<(), String> {
    let first = handle.update(cx, |view, _, cx| view.ai_shown(cx)).map_err(gone)?;
    println!("[ai-e2e] draft bar: {:?} version {:?}", first.bar, first.version);
    if first.bar != Some("idle") || first.version != (1, 1) {
        return Err(format!("no AI 草稿 bar on the reply: {first:?}"));
    }

    // 换一版: written over the editor as it comes, then the second version.
    handle.update(cx, |view, window, cx| view.press_ai_redo("different", window, cx)).map_err(gone)?;
    let mut seen: Vec<String> = Vec::new();
    let done = wait_compose(handle, cx, "the reply was written again", 30, |view, cx| {
        let shown = view.ai_shown(cx);
        if seen.last() != Some(&shown.redo_written) {
            if shown.bar == Some("busy") && !shown.redo_written.is_empty() {
                println!("[ai-e2e] redo visible bytes {}", shown.redo_written.len());
            }
            seen.push(shown.redo_written.clone());
        }
        (shown.bar == Some("idle")).then_some(shown)
    })
    .await?;
    let growing = seen.iter().filter(|w| !w.is_empty()).count();
    println!("[ai-e2e] redone: {growing} steps, version {:?}, body {:?}", done.version, done.body_html);
    if growing < 3 || done.version != (2, 2) || !done.body_html.contains("Agreed, Bob: sync goes first.") {
        return Err(format!("换一版 wasn't written piece by piece and kept: {seen:?} {done:?}"));
    }
    handle.update(cx, |view, window, cx| view.step_ai_draft(-1, window, cx)).map_err(gone)?;
    let back = handle.update(cx, |view, _, cx| view.ai_shown(cx)).map_err(gone)?;
    handle.update(cx, |view, window, cx| view.step_ai_draft(1, window, cx)).map_err(gone)?;
    let forward = handle.update(cx, |view, _, cx| view.ai_shown(cx)).map_err(gone)?;
    println!("[ai-e2e] stepped: {:?} {:?} / {:?} {:?}", back.version, back.body_html, forward.version, forward.body_html);
    if back.version != (1, 2) || !back.body_html.contains("Thanks Bob, sync first works for us.") || forward.version != (2, 2) || !forward.body_html.contains("Agreed, Bob") {
        return Err("the versions don't step back and forth".into());
    }
    println!("[ai-e2e] mark redone");

    // 更短, stopped while it is written: the draft stays as it was.
    handle.update(cx, |view, window, cx| view.press_ai_redo("shorter", window, cx)).map_err(gone)?;
    wait_compose(handle, cx, "更短 started", 30, |view, cx| {
        let shown = view.ai_shown(cx);
        (shown.bar == Some("busy") && shown.redo_written.starts_with("Partial")).then_some(())
    })
    .await?;
    handle.update(cx, |view, _, cx| view.stop_ai_draft(cx)).map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(400)).await;
    let stopped = handle.update(cx, |view, _, cx| view.ai_shown(cx)).map_err(gone)?;
    println!("[ai-e2e] redo stopped: {stopped:?}");
    if stopped.bar != Some("idle")
        || stopped.bar_failure.is_some()
        || stopped.version != (2, 2)
        || !stopped.body_html.contains("Agreed, Bob")
        || !stopped.redo_written.is_empty()
    {
        return Err(format!("停止 didn't leave the draft as it was: {stopped:?}"));
    }
    println!("[ai-e2e] mark redo-stopped");

    // The drawer: 润色优化 written as it comes, previewed, then 采用替换.
    handle.update(cx, |view, _, cx| view.press_ai_button(cx)).map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let opened = handle.update(cx, |view, _, cx| view.ai_shown(cx)).map_err(gone)?;
    if !opened.drawer || opened.setting_up {
        return Err(format!("the AI drawer isn't ready: {opened:?}"));
    }
    handle.update(cx, |view, window, cx| view.run_ai_polish("polish", String::new(), window, cx)).map_err(gone)?;
    let mut seen: Vec<String> = Vec::new();
    let done = wait_compose(handle, cx, "the draft was polished", 30, |view, cx| {
        let shown = view.ai_shown(cx);
        if seen.last() != Some(&shown.written) {
            if shown.busy && !shown.written.is_empty() {
                println!("[ai-e2e] polish visible bytes {}", shown.written.len());
            }
            seen.push(shown.written.clone());
        }
        (!shown.busy).then_some(shown)
    })
    .await?;
    let growing = seen.iter().filter(|w| !w.is_empty()).count();
    println!("[ai-e2e] polished: {growing} steps {seen:?} then {:?}", done.preview);
    let Some((summary, subject, html)) = done.preview.clone() else { return Err(format!("no preview: {done:?}")) };
    if growing < 3 || summary != "Smoothed the wording" || subject.as_deref() != Some("Re: Quarterly plan, agreed") || html.contains("javascript") || html.contains("<img") || !html.contains("<a>September</a>") {
        return Err(format!("the preview is wrong: {done:?}"));
    }
    // The preview's text is selectable (`waftmail-selectable`): a drag from its first block's
    // start into its last block, as the system sends it, selects across the blocks.
    cx.background_executor().timer(Duration::from_millis(150)).await;
    let selection = handle.update(cx, |view, _, _| view.ai_preview_selection()).map_err(gone)?;
    let lengths = selection.borrow().block_lengths();
    let (last, last_len) = (lengths.len().saturating_sub(1), lengths.last().copied().unwrap_or(0));
    let ends = {
        let s = selection.borrow();
        s.point_at(0, 0).zip(s.point_at(last, last_len / 2))
    };
    let Some(((from, h0), (to, h1))) = ends.filter(|_| lengths.len() >= 2) else {
        return Err(format!("the preview's text wasn't drawn as blocks: {lengths:?}"));
    };
    let (from, to) = (gpui::point(from.x + gpui::px(1.), from.y + h0 / 2.), gpui::point(to.x, to.y + h1 / 2.));
    {
        use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
        let m = Modifiers::default();
        gpui::AppContext::update_window(cx, (*handle).into(), |_, window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: from, pressed_button: None, modifiers: m }), cx);
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: from, modifiers: m, click_count: 1, first_mouse: false }),
                cx,
            );
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: to, pressed_button: Some(MouseButton::Left), modifiers: m }), cx);
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: to, modifiers: m, click_count: 1 }), cx);
        })
        .map_err(gone)?;
    }
    cx.background_executor().timer(Duration::from_millis(100)).await;
    let selected = selection.borrow().selected().unwrap_or_default();
    println!("[ai-e2e] preview selected: {selected:?}");
    if !selected.starts_with("Agreed, Bob") || selected.lines().count() < 2 {
        return Err(format!("a drag over the preview didn't select across it: {selected:?}"));
    }
    handle.update(cx, |view, window, cx| view.apply_ai_preview(true, window, cx)).map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(200)).await;
    let applied = handle.update(cx, |view, _, cx| view.ai_shown(cx)).map_err(gone)?;
    let toasts = handle.update(cx, |view, _, _| view.toast_list()).map_err(gone)?;
    println!("[ai-e2e] applied: subject {:?} body {:?} toasts {toasts:?}", applied.subject, applied.body_html);
    if applied.subject != "Re: Quarterly plan, agreed"
        || !applied.body_html.contains("Agreed, Bob: sync first, then search.")
        || applied.body_html.contains("Agreed, Bob: sync goes first.")
        || !applied.body_html.contains("https://plan.example/q3")
        || applied.preview.is_some()
        || !toasts.iter().any(|t| t == "已应用 AI 优化结果")
    {
        return Err(format!("采用替换 didn't put the preview in: {applied:?}"));
    }
    println!("[ai-e2e] mark polished");

    // An instruction the model fails on: the notice, 重试, then 追加到正文.
    handle.update(cx, |view, window, cx| view.submit_ai_instruction("fail-500 then tighten it", window, cx)).map_err(gone)?;
    let failed = wait_compose(handle, cx, "the instruction failed", 30, |view, cx| {
        let shown = view.ai_shown(cx);
        (!shown.busy && shown.failure.is_some()).then_some(shown)
    })
    .await?;
    println!("[ai-e2e] instruction failed: {:?}", failed.failure);
    if failed.failure != Some(waftmail_core::assistant::AiFailureKind::Server) {
        return Err(format!("the failure is wrong: {failed:?}"));
    }
    handle.update(cx, |view, window, cx| view.retry_ai_polish(false, window, cx)).map_err(gone)?;
    wait_compose(handle, cx, "the instruction was retried", 30, |view, cx| {
        let shown = view.ai_shown(cx);
        (!shown.busy && shown.preview.is_some() && shown.failure.is_none()).then_some(())
    })
    .await?;
    handle.update(cx, |view, window, cx| view.apply_ai_preview(false, window, cx)).map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(200)).await;
    let appended = handle.update(cx, |view, _, cx| view.ai_shown(cx)).map_err(gone)?;
    let toasts = handle.update(cx, |view, _, _| view.toast_list()).map_err(gone)?;
    println!("[ai-e2e] appended: body {:?} toasts {toasts:?}", appended.body_html);
    if appended.body_html.matches("Agreed, Bob: sync first, then search.").count() != 2 || !toasts.iter().any(|t| t == "已追加到正文末尾") {
        return Err(format!("追加到正文 didn't add the preview: {appended:?}"));
    }
    println!("[ai-e2e] mark polish-retried");

    // The drawer's model name: the main window shows AI 与安全, then it is closed again.
    handle.update(cx, |_, _, cx| crate::app::ai_ui::open_ai_settings(cx)).map_err(gone)?;
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let main = cx.update(|_, cx| crate::app::ai_ui::main_app(cx)).map_err(gone)?.ok_or("no main window")?;
    let shown = main.update(cx, |app, _| (app.settings.open, app.settings.page));
    println!("[ai-e2e] settings from the compose window: {shown:?}");
    if shown != (true, crate::app::settings::values::Page::Ai) {
        return Err(format!("the model name didn't open AI 与安全: {shown:?}"));
    }
    main.update(cx, |app, cx| app.with_main_window(cx, |app, window, cx| app.close_settings(window, cx)));
    cx.background_executor().timer(Duration::from_millis(300)).await;
    Ok(())
}
