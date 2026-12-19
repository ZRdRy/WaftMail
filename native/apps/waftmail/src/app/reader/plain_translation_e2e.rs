//! `--demo translate-plain-e2e:<imap>:<smtp>:<model>`: a plain-text mail translated end to
//! end, driven by tests/plain_text_translation_e2e.rs. On a new data directory the window adds
//! an account on the test's loopback IMAP/SMTP servers, sets the custom OpenAI-compatible engine
//! to the test's loopback model, and on the plain-text mail "Plain migration notes":
//!
//! 1. translates it (the toolbar's button): the paragraphs change, the quoted lines and the
//!    signature don't, and the body grows or shrinks with the text;
//! 2. shows the original: the same nodes in the same places, the same text and height;
//! 3. translates it again (the test checks the model wasn't asked: the cache) and shows the
//!    original;
//! 4. translates it into Japanese while the model refuses: the error toast, and the original
//!    back;
//! 5. with 自动翻译外语邮件 on, opens another mail and this one again: it is translated by
//!    itself.
//!
//! Each step prints `[plain-e2e] mark <step>` once done, which the test reads against what the
//! model had been asked by then.

use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};
use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, SaveTranslationConfigRequest, ServerConfig};

use super::Status;
use crate::app::WaftApp;

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";
const SUBJECT: &str = "Plain migration notes";
const OTHER: &str = "本周进展";

/// What the plain-text mail's card shows.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    fingerprint: String,
    text: String,
    height: f32,
    translated: bool,
}

fn shown(app: &WaftApp) -> Option<Shown> {
    let card = app.reader.thread.as_ref()?.cards.first().filter(|c| c.msg.subject == SUBJECT)?;
    let body = card.body.as_ref()?.borrow();
    if body.doc.needs_layout() || body.doc.reader_layout().column_width < 1. {
        return None;
    }
    Some(Shown {
        fingerprint: body.doc.body_fingerprint(),
        text: body.doc.body_text_content(),
        height: body.doc.reader_layout().frame_height,
        translated: body.doc.is_translated(),
    })
}

fn thread_by_subject(app: &WaftApp, subject: &str) -> Option<String> {
    app.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
}

/// Polls `check` every 50 ms for up to `seconds`, the window drawn in between (a body is laid
/// out when drawn; a covered window draws nothing, so the body is laid out here then).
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
            .update_in(cx, |app, window, cx| {
                cx.notify();
                if !window.is_visible() {
                    for card in app.reader.thread.iter().flat_map(|v| v.cards.iter()) {
                        if let Some(body) = &card.body {
                            let mut body = body.borrow_mut();
                            let column = body.doc.reader_layout().column_width;
                            if body.doc.needs_layout() && column > 0. {
                                body.doc.layout(column);
                            }
                        }
                    }
                }
                check(app)
            })
            .map_err(|_| "the window closed".to_owned())?;
        if let Some(found) = found {
            println!("[plain-e2e] {what}");
            return Ok(found);
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("timed out waiting for: {what}"));
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
}

/// The translation finished (or failed) and the body was laid out since.
async fn finished(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str) -> Result<(Option<Status>, Shown), String> {
    let status = wait_for(this, cx, what, 30, |app| {
        let summary = app.translation_summary().map(|s| s.status);
        (summary != Some(Status::Working)).then_some(summary)
    })
    .await?;
    // A frame or two for the last paragraph's layout.
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let now = wait_for(this, cx, "laid out", 10, |app| shown(app)).await?;
    Ok((status, now))
}

fn save_engine(core: &waftmail_core::Core, url: &str, auto: &str) -> Result<(), String> {
    core.save_translation_config(SaveTranslationConfigRequest {
        provider: "custom_llm".into(),
        target_language: String::new(),
        auto_translate: auto.into(),
        deepl_endpoint: String::new(),
        microsoft_region: "global".into(),
        custom_base_url: url.into(),
        custom_model: "mock-translate".into(),
        api_key: None,
    })
    .map(|_| ())
    .map_err(|e| e.to_string())
}

impl WaftApp {
    pub(crate) fn plain_translation_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut ports = demo.split(':').skip(1).map(|p| p.parse::<u16>().ok());
        let (Some(Some(imap)), Some(Some(smtp)), Some(Some(model))) = (ports.next(), ports.next(), ports.next()) else {
            println!("[plain-e2e] FAIL: usage --demo translate-plain-e2e:<imap port>:<smtp port>:<model port>");
            std::process::exit(1);
        };
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[plain-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        cx.spawn_in(window, async move |this, cx| match run(&this, core, imap, smtp, model, cx).await {
            Ok(()) => {
                println!("[plain-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[plain-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

async fn run(this: &WeakEntity<WaftApp>, core: waftmail_core::Core, imap: u16, smtp: u16, model: u16, cx: &mut AsyncWindowContext) -> Result<(), String> {
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(|_| "the window closed".to_owned())
    };
    let select = |cx: &mut AsyncWindowContext, subject: &str| {
        update(cx, &mut |app, _, cx| {
            if let Some(id) = thread_by_subject(app, subject) {
                app.select_thread(&id);
                cx.notify();
            }
        })
    };
    let url = format!("http://127.0.0.1:{model}/v1");
    // The engine first, through the core as Settings › 翻译 saves it; the reader reads it again.
    let saved = cx.background_executor().spawn({
        let (core, url) = (core.clone(), url.clone());
        async move { save_engine(&core, &url, "manual") }
    });
    saved.await?;
    update(cx, &mut |app, _, _| app.reader.translation.config = None)?;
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
    wait_for(this, cx, "both mails are listed", 60, |app| {
        [SUBJECT, OTHER].iter().all(|s| thread_by_subject(app, s).is_some()).then_some(())
    })
    .await?;
    select(cx, SUBJECT)?;
    let original = wait_for(this, cx, "the plain-text mail is shown", 30, |app| shown(app)).await?;
    if !original.text.contains("> Can we move the cluster this weekend?") || !original.text.contains("-- \nBob Example") {
        return Err(format!("the mail's text is not as sent: {:?}", original.text));
    }

    // 1. Translated.
    update(cx, &mut |app, _, cx| app.toggle_mail_translation(cx))?;
    let (status, translated) = finished(this, cx, "the translation finished").await?;
    let subject = update_get(this, cx, |app| app.selected_thread().map(|t| app.display_subject(t)))?.unwrap_or_default();
    println!("[plain-e2e] translated: status {status:?} subject {subject:?} height {} -> {}", original.height, translated.height);
    println!("[plain-e2e] translated text: {:?}", translated.text);
    let kept = [
        "\n> Can we move the cluster this weekend?\n> The window is short.\n\n-- \nBob Example\nPlatform team, Example Ltd",
        "\n\n",
    ];
    if status != Some(Status::Done) || subject == SUBJECT || !translated.translated {
        return Err(format!("the mail was not translated: {status:?} {subject:?}"));
    }
    if translated.text.contains("Thanks for the update") || translated.text.contains("Hi Lumen") || !kept.iter().all(|k| translated.text.contains(k)) {
        return Err(format!("paragraphs, quotes or signature not as expected: {:?}", translated.text));
    }
    // The list kept its line breaks: three lines, the first one translated.
    if !translated.text.contains("\n- ") {
        return Err(format!("the list lost its line breaks: {:?}", translated.text));
    }
    println!("[plain-e2e] mark translated");

    // 2. The original again.
    update(cx, &mut |app, _, cx| app.show_original(cx))?;
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let restored = wait_for(this, cx, "the original is shown", 10, |app| shown(app).filter(|s| !s.translated)).await?;
    println!(
        "[plain-e2e] restored: dom-identical {} text-identical {} height {} -> {}",
        restored.fingerprint == original.fingerprint,
        restored.text == original.text,
        translated.height,
        restored.height
    );
    if restored != original {
        return Err("the original did not come back as it was".into());
    }

    // 3. Translated again: the model's answers are cached.
    update(cx, &mut |app, _, cx| app.toggle_mail_translation(cx))?;
    let (status, again) = finished(this, cx, "translated again").await?;
    if status != Some(Status::Done) || again.text != translated.text {
        return Err(format!("translating again differed: {status:?}"));
    }
    println!("[plain-e2e] mark translated again");
    update(cx, &mut |app, _, cx| app.show_original(cx))?;
    wait_for(this, cx, "the original again", 10, |app| shown(app).filter(|s| !s.translated)).await?;

    // 4. Into Japanese (not cached) while the model refuses.
    println!("[plain-e2e] refuse requests now");
    cx.background_executor().timer(Duration::from_millis(400)).await;
    update(cx, &mut |app, _, cx| app.start_translate("ja".into(), false, cx))?;
    let (status, failed) = finished(this, cx, "the refused translation ended").await?;
    let toasts = update_get(this, cx, |app| app.toast_titles())?;
    println!("[plain-e2e] refused: status {status:?} toasts {toasts:?} translated {}", failed.translated);
    if failed != original || toasts.is_empty() {
        return Err(format!("a refused translation should leave the original and say why: {toasts:?}"));
    }
    println!("[plain-e2e] mark refused");
    println!("[plain-e2e] answer requests again");
    cx.background_executor().timer(Duration::from_millis(400)).await;

    // 5. 自动翻译外语邮件: another mail, then this one again.
    let saved = cx.background_executor().spawn({
        let (core, url) = (core.clone(), url.clone());
        async move { save_engine(&core, &url, "always") }
    });
    saved.await?;
    update(cx, &mut |app, _, _| app.reader.translation.config = None)?;
    select(cx, OTHER)?;
    wait_for(this, cx, "the other mail is open", 20, |app| {
        app.reader.thread.as_ref().and_then(|v| v.cards.first()).filter(|c| c.msg.subject == OTHER).map(|_| ())
    })
    .await?;
    let other_translated = update_get(this, cx, |app| app.translation_target().is_some())?;
    select(cx, SUBJECT)?;
    let auto = wait_for(this, cx, "the plain-text mail translated by itself", 30, |app| {
        (app.translation_summary().map(|s| s.status) == Some(Status::Done)).then(|| shown(app)).flatten().filter(|s| s.translated)
    })
    .await?;
    println!("[plain-e2e] auto: the Chinese mail translated {other_translated}, the plain-text mail translated {}", auto.translated);
    if other_translated || auto.text != translated.text {
        return Err("自动翻译 should leave the Chinese mail and translate the plain-text one".into());
    }
    println!("[plain-e2e] mark auto");
    Ok(())
}

fn update_get<T>(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, f: impl FnOnce(&mut WaftApp) -> T) -> Result<T, String> {
    this.update(cx, |app, _| f(app)).map_err(|_| "the window closed".to_owned())
}
