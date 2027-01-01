//! `--demo security-e2e:<imap>:<smtp>`: the reader's mail security end to end, driven by
//! tests/security_e2e.rs. On a new data directory the window adds an account on the test's
//! loopback IMAP/SMTP servers, whose four synthetic mails are a plain one, a spoofed PayPal
//! notice with failing SPF/DKIM/DMARC headers, a look-alike (Cyrillic) Apple sender and an
//! invoice with a link to a bare IP address. Lookups and the AI service go through the test's
//! loopback proxy (HTTPS_PROXY), which answers `cloudflare-dns.com` and `review.model.example`
//! itself and refuses everything else.
//!
//! 1. The list's shields, as the database flags the conversations.
//! 2. The plain mail: the quiet pill, no lookup, no sender check (a password account), its
//!    hints read twice (once, then once more 4 s later) and never again.
//! 3. The PayPal notice: the alert bar (高风险), its domain records looked up once by
//!    themselves, and the decision model's hints shown after the 4-second retry.
//! 4. Its details: hints shown; Tab and Shift-Tab go round its buttons without leaving it,
//!    Enter on 查询域名记录 asks again (answered from the 10-minute cache); Escape closes it.
//! 5. AI review: the consent question cancelled (nothing asked), then accepted (asked once,
//!    the service remembered in the UI-values store), then asked again without a question.
//! 6. Junk: the confirmation cancelled, then accepted and undone from the toast; moved again
//!    and the toast left to close after 7 s; 撤销 pressed too late is refused; 这封移回收件箱
//!    from Junk.
//! 7. The look-alike sender: flagged, its punycode shown, its records looked up once.
//!
//! The test then checks what the proxy and the IMAP server were asked.

use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, Keystroke, WeakEntity, Window};
use waftmail_core::decision_model::PhishingSignals;
use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, SaveAiConfigRequest, ServerConfig};

use super::text::{self, Control, Look};
use super::WaftApp;

/// On a mail domain of its own (no mail comes from it), so the website icon the sidebar asks
/// for (src/domain_icon.rs) is told apart from any request about a sender in
/// tests/security_e2e.rs.
const USER: &str = "reader@reader-home.example";
const PASSWORD: &str = "loopback-app-password";
/// The AI service, reached through the test's proxy (not on this computer, so consent is asked).
pub(crate) const REVIEW_SERVICE: &str = "https://review.model.example/v1";
const REVIEW_KEY: &str = "loopback-review-key";

pub(crate) const PLAIN: &str = "Monthly statement ready";
pub(crate) const SPOOFED: &str = "PayPal: unusual sign-in on your account";
pub(crate) const LOOKALIKE: &str = "Apple ID locked";
pub(crate) const INVOICE: &str = "Invoice 4471 question";

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

macro_rules! say {
    ($($t:tt)*) => { println!("[security-e2e] {}", format!($($t)*)) };
}

impl WaftApp {
    pub(super) fn security_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut ports = demo.split(':').skip(1).map(|p| p.parse::<u16>().ok());
        let (Some(Some(imap)), Some(Some(smtp))) = (ports.next(), ports.next()) else {
            say!("FAIL: usage --demo security-e2e:<imap port>:<smtp port>");
            std::process::exit(1);
        };
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            say!("FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        if !self.mailbox.accounts.is_empty() {
            say!("FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        cx.spawn_in(window, async move |this, cx| match run(&this, core, imap, smtp, cx).await {
            Ok(()) => {
                say!("PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                say!("FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Polls `check` every 50 ms for up to `seconds`, the window drawn in between.
async fn wait_for<T>(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    seconds: u64,
    mut check: impl FnMut(&mut WaftApp) -> Option<T>,
) -> Step<T> {
    let started = Instant::now();
    loop {
        let found = this
            .update(cx, |app, cx| {
                cx.notify();
                check(app)
            })
            .map_err(gone)?;
        if let Some(found) = found {
            say!("{what}");
            return Ok(found);
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("timed out waiting for: {what}"));
        }
        pause(cx, 50).await;
    }
}

/// Keys pressed in the window, as the keyboard would (not inside an update of the app, whose
/// handlers take it).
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

fn thread_by_subject(app: &WaftApp, subject: &str) -> Option<String> {
    app.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
}

/// The open conversation's card for `subject`, as last drawn: (message id, what it shows).
fn card(app: &WaftApp, subject: &str) -> Option<(String, super::CardModel)> {
    let view = app.reader.thread.as_ref()?;
    let msg = &view.cards.iter().find(|c| c.msg.subject == subject)?.msg;
    let mount = app.mount_of(&msg.id)?;
    Some((msg.id.clone(), app.card_model(mount)))
}

fn expect<T: PartialEq + std::fmt::Debug>(what: &str, got: T, want: T) -> Step<()> {
    if got == want {
        Ok(())
    } else {
        Err(format!("{what}: got {got:?}, expected {want:?}"))
    }
}

fn count(list: &[String], id: &str) -> usize {
    list.iter().filter(|x| *x == id).count()
}

/// When a message's hints were read, in order (the app's own clock, not when this run noticed).
fn reads_of(calls: &super::Calls, id: &str) -> Vec<Instant> {
    calls.triage_reads.iter().zip(&calls.triage_read_at).filter(|(x, _)| *x == id).map(|(_, at)| *at).collect()
}

/// The second read came at least 4 s after the first (`setTimeout(…, 4000)`).
fn retried_after_four_seconds(calls: &super::Calls, id: &str) -> Step<Duration> {
    let at = reads_of(calls, id);
    let [first, second] = at[..] else { return Err(format!("{id}: {} reads of its hints", at.len())) };
    let gap = second.duration_since(first);
    if gap < text::HINT_RETRY {
        return Err(format!("{id}: its hints were read again after only {gap:?}"));
    }
    Ok(gap)
}

async fn open(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, subject: &str) -> Step<(String, super::CardModel)> {
    this.update(cx, |app, cx| {
        if let Some(id) = thread_by_subject(app, subject) {
            app.select_thread(&id);
            cx.notify();
        }
    })
    .map_err(gone)?;
    wait_for(this, cx, &format!("{subject}: its card is checked"), 30, |app| {
        card(app, subject).filter(|(_, m)| !m.loading && m.analysis.is_some())
    })
    .await
}

/// A Junk-move confirmation: its title and rows, then cancelled (Escape) or accepted (Tab to
/// 移入垃圾邮件, Enter).
async fn answer_confirm(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, accept: bool) -> Step<(String, Vec<(String, String)>)> {
    let asked = wait_for(this, cx, "a confirmation is shown", 10, |app| {
        app.confirm.as_ref().map(|c| (c.title.clone(), c.rows.clone(), c.cancel.clone(), c.accept.clone()))
    })
    .await?;
    say!("asked: {} {:?} [{} | {}]", asked.0, asked.1, asked.2, asked.3);
    keys(cx, if accept { &["tab", "enter"] } else { &["escape"] }).await?;
    let open = this.update(cx, |app, _| app.confirm.is_some()).map_err(gone)?;
    expect("the confirmation closed", open, false)?;
    Ok((asked.0, asked.1))
}

fn toasts(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<Vec<String>> {
    this.update(cx, |app, _| app.toast_titles()).map_err(gone)
}

/// Waits until no operation waits for the mail server any more (moves are sent after their undo
/// window).
async fn settled_on_server(core: &waftmail_core::Core, cx: &mut AsyncWindowContext) -> Step<()> {
    let started = Instant::now();
    loop {
        let pending = core.count_pending_ops(None).map_err(|e| e.message().to_owned())?;
        if pending == 0 {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(60) {
            return Err(format!("{pending} operations still wait for the server after 60 s"));
        }
        pause(cx, 100).await;
    }
}

async fn run(this: &WeakEntity<WaftApp>, core: waftmail_core::Core, imap: u16, smtp: u16, cx: &mut AsyncWindowContext) -> Step<()> {
    // The decision model on (phishing only), at a loopback address where nothing listens: the
    // hints come from what is stored for a message, as the model's pass would have stored them.
    let mut decision = super::demo::demo_decision();
    decision.base_url = "http://127.0.0.1:9/v1".into();
    core.save_decision_config_for_test(&decision).map_err(|e| e.message().to_owned())?;
    this.update(cx, |app, _| app.security.decision = None).map_err(gone)?;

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
        [PLAIN, SPOOFED, LOOKALIKE, INVOICE].iter().all(|s| thread_by_subject(app, s).is_some()).then_some(())
    })
    .await?;

    // 1. The list's shields: the conversations' stored verdicts.
    let risks = this
        .update(cx, |app, _| {
            [PLAIN, SPOOFED, LOOKALIKE, INVOICE].map(|s| app.mailbox.threads.iter().find(|t| t.subject == s).and_then(|t| t.security_risk.clone()))
        })
        .map_err(gone)?;
    say!("list risks (plain, spoofed, look-alike, invoice): {risks:?}");
    expect("the spoofed notice is flagged 高风险 in the list", risks[1].as_deref(), Some("danger"))?;
    if !matches!(risks[2].as_deref(), Some("danger" | "caution")) {
        return Err(format!("the look-alike sender should be flagged in the list: {risks:?}"));
    }
    expect("the invoice is flagged 谨慎 in the list", risks[3].as_deref(), Some("caution"))?;
    if matches!(risks[0].as_deref(), Some("danger" | "caution")) {
        return Err(format!("the plain mail should have no shield: {risks:?}"));
    }

    // 2. The plain mail: the quiet pill, nothing looked up, its hints read once and again.
    let (plain, model) = open(this, cx, PLAIN).await?;
    expect("the plain mail's card", model.look(), Look::Pill)?;
    expect("its verdict", model.analysis.as_ref().map(|a| a.risk_level.as_str()), Some("safe"))?;
    expect("can a password account's sender be verified", model.can_verify, false)?;
    // Nothing stored for it: read once more 4 s later, then never again.
    wait_for(this, cx, "the plain mail's hints were read again", 10, |app| {
        (count(&app.security.calls.triage_reads, &plain) == 2).then_some(())
    })
    .await?;
    let calls = this.update(cx, |app, _| app.security.calls.clone()).map_err(gone)?;
    let again = retried_after_four_seconds(&calls, &plain)?;
    pause(cx, 1_500).await;
    let reads = this.update(cx, |app, _| app.security.calls.triage_reads.clone()).map_err(gone)?;
    expect("the plain mail's hints read in all", count(&reads, &plain), 2)?;
    say!("STEP plain (hints read again after {again:?})");

    // 3. The spoofed notice. Its hints are read when it opens (none stored yet), then stored,
    //    then read again 4 s later and shown.
    let (spoofed, model) = open(this, cx, SPOOFED).await?;
    say!("spoofed: risk {} score {} findings {:?}", model.analysis.as_ref().unwrap().risk_level, model.analysis.as_ref().unwrap().score, model.analysis.as_ref().unwrap().findings.iter().map(|f| f.id.as_str()).collect::<Vec<_>>());
    expect("the spoofed notice's card", model.look(), Look::Danger)?;
    expect("no hints before the model looked", model.hints.clone(), Vec::<&str>::new())?;
    let reads = this.update(cx, |app, _| app.security.calls.triage_reads.clone()).map_err(gone)?;
    expect("the spoofed notice's hints read when it opened", count(&reads, &spoofed), 1)?;
    let body_version = this
        .update(cx, |app, _| {
            let view = app.reader.thread.as_ref()?;
            view.cards.iter().find(|c| c.msg.id == spoofed).and_then(|c| c.msg.body_version)
        })
        .map_err(gone)?
        .ok_or("the spoofed notice has no body version")?;
    let stored = core
        .store_phishing_signals_for_test(&spoofed, body_version, PhishingSignals { urgent: 0.9, credentials: 0.8, impersonation: 0.3 })
        .map_err(|e| e.message().to_owned())?;
    expect("the signals were stored", stored, true)?;
    // Looked up by itself, once, without a toast.
    let health = wait_for(this, cx, "the spoofed sender's domain records were looked up", 20, |app| {
        card(app, SPOOFED).and_then(|(_, m)| m.analysis.filter(|a| a.domain_health.checked_live && !m.loading)).map(|a| a.domain_health)
    })
    .await?;
    say!("spoofed domain: {health:?}");
    let cells = this.update(cx, |app, _| card(app, SPOOFED).map(|(_, m)| text::domain_cells(app.lang, m.analysis.as_ref()))).map_err(gone)?;
    let cells = cells.ok_or("the spoofed card is gone")?;
    expect(
        "the three domain cells",
        cells.iter().map(|c| (c.1.clone(), c.2)).collect::<Vec<_>>(),
        vec![("缺失".to_owned(), text::Tone::Bad), ("缺失".to_owned(), text::Tone::Bad), ("缺失".to_owned(), text::Tone::Bad)],
    )?;
    let hints = wait_for(this, cx, "the decision model's hints are shown after the retry", 10, |app| {
        card(app, SPOOFED).map(|(_, m)| m.hints).filter(|h| !h.is_empty())
    })
    .await?;
    let calls = this.update(cx, |app, _| app.security.calls.clone()).map_err(gone)?;
    let waited = retried_after_four_seconds(&calls, &spoofed)?;
    say!("hints read again after {waited:?}: {hints:?}");
    expect("hints, most likely first, from 0.75", hints, vec!["催促你立刻操作", "索要密码、验证码或付款"])?;
    expect("lookups of the spoofed sender", count(&calls.lookups, &spoofed), 1)?;
    expect("lookups of the plain mail's sender", count(&calls.lookups, &plain), 0)?;
    expect("sender checks (password account)", calls.verifies.len(), 0)?;
    expect("the spoofed notice's hints read", count(&calls.triage_reads, &spoofed), 2)?;
    expect("toasts after the quiet lookup", toasts(this, cx)?, Vec::<String>::new())?;

    // 4. Its details.
    this.update_in(cx, |app, window, cx| {
        if let Some(mount) = app.mount_of(&spoofed) {
            app.open_security_modal(mount, window, cx);
        }
    })
    .map_err(gone)?;
    wait_for(this, cx, "the details are open", 5, |app| app.security.modal.as_ref().filter(|m| m.id == spoofed).map(|_| ())).await?;
    // The keyboard stays in the dialog (Radix's trapped focus): ✕ has it first; Shift-Tab goes
    // round to the last button, Tab on past ✕; Enter presses the one it is on (查询域名记录).
    let focus = |app: &WaftApp| app.security.modal.as_ref().map(|m| (m.focused, m.keyboard));
    expect("the focus when the details open", this.update(cx, |app, _| focus(app)).map_err(gone)?, Some((Control::Close, false)))?;
    keys(cx, &["shift-tab"]).await?;
    expect("Shift-Tab from ✕", this.update(cx, |app, _| focus(app)).map_err(gone)?, Some((Control::Spam, true)))?;
    keys(cx, &["tab", "tab"]).await?;
    expect("Tab twice from the last button", this.update(cx, |app, _| focus(app)).map_err(gone)?, Some((Control::Lookup, true)))?;
    keys(cx, &["enter"]).await?;
    wait_for(this, cx, "查询域名记录 answered", 10, |app| app.toast_titles().iter().any(|t| t == "已查询发件域名记录").then_some(())).await?;
    keys(cx, &["escape"]).await?;
    let open_after = this.update(cx, |app, _| app.security.modal.is_some()).map_err(gone)?;
    expect("Escape closes the details", open_after, false)?;
    let calls = this.update(cx, |app, _| app.security.calls.clone()).map_err(gone)?;
    expect("lookups of the spoofed sender, with 查询域名记录", count(&calls.lookups, &spoofed), 2)?;
    // The plain mail's hints: read when it opened and once more 4 s later, then never again.
    expect("the plain mail's hints read in all", count(&calls.triage_reads, &plain), 2)?;
    say!("STEP details");

    // 5. AI review. AI set up with a service elsewhere (through the proxy) and its key.
    let save = this
        .update(cx, |app, cx| {
            app.ai_save_request(
                SaveAiConfigRequest {
                    enabled: true,
                    provider_preset: "custom".into(),
                    base_url: REVIEW_SERVICE.into(),
                    model: "review-model".into(),
                    auto_analyze_phishing: false,
                    api_key: Some(REVIEW_KEY.into()),
                    extra_body: None,
                    thinking_enabled: Some(false),
                },
                cx,
            )
        })
        .map_err(gone)?;
    let saved = save.await?;
    this.update(cx, |app, cx| {
        app.settings.ai.config = Some(saved);
        cx.notify();
    })
    .map_err(gone)?;
    pause(cx, 300).await;
    let stored = core.ui_value(text::CONSENT_KEY).map_err(|e| e.message().to_owned())?;
    expect("no consent stored yet", stored, None)?;
    this.update_in(cx, |app, window, cx| app.review_with_ai(&spoofed, window, cx)).map_err(gone)?;
    let (title, rows) = answer_confirm(this, cx, false).await?;
    expect("the consent question", title.as_str(), "将脱敏摘录用于 AI 复核？")?;
    expect("its rows", rows, vec![("服务".to_owned(), REVIEW_SERVICE.to_owned()), ("模型".to_owned(), "review-model".to_owned())])?;
    pause(cx, 500).await;
    let calls = this.update(cx, |app, _| app.security.calls.reviews).map_err(gone)?;
    expect("reviews asked after 返回邮件", calls, 0)?;
    expect("consent after 返回邮件", core.ui_value(text::CONSENT_KEY).map_err(|e| e.message().to_owned())?, None)?;
    this.update_in(cx, |app, window, cx| app.review_with_ai(&spoofed, window, cx)).map_err(gone)?;
    answer_confirm(this, cx, true).await?;
    let note = wait_for(this, cx, "the AI's opinion is shown", 20, |app| {
        card(app, SPOOFED).filter(|(_, m)| !m.ai_loading).and_then(|(_, m)| m.analysis.and_then(|a| a.ai_review)).map(|r| (r.note, r.language))
    })
    .await?;
    say!("AI opinion: {note:?}");
    expect("the opinion's language", note.1.as_str(), "zh-CN")?;
    let note_shown = this.update(cx, |app, _| card(app, SPOOFED).and_then(|(_, m)| text::ai_review_note(app.lang, m.analysis.as_ref()))).map_err(gone)?;
    expect("the opinion as shown", note_shown, Some(note.0.clone()))?;
    let consent = core.ui_value(text::CONSENT_KEY).map_err(|e| e.message().to_owned())?;
    expect("consent stored for the service", consent.as_deref(), Some(r#"["https://review.model.example/v1"]"#))?;
    // Agreed once: asked again without the question.
    this.update_in(cx, |app, window, cx| app.review_with_ai(&spoofed, window, cx)).map_err(gone)?;
    let asked = this.update(cx, |app, _| app.confirm.is_some()).map_err(gone)?;
    expect("asked again after consent", asked, false)?;
    wait_for(this, cx, "the second review is in", 20, |app| {
        (app.security.calls.reviews == 2 && card(app, SPOOFED).is_some_and(|(_, m)| !m.ai_loading)).then_some(())
    })
    .await?;
    say!("STEP ai-review");

    // 6. Junk. Cancelled first.
    let mount = this.update(cx, |app, _| app.mount_of(&spoofed)).map_err(gone)?.ok_or("the spoofed card is gone")?;
    this.update_in(cx, |app, window, cx| app.handle_spam(&mount, true, window, cx)).map_err(gone)?;
    let (title, rows) = answer_confirm(this, cx, false).await?;
    expect("the Junk question", title.as_str(), "将这封邮件移入垃圾邮件？")?;
    expect("its rows", rows, vec![("主题".to_owned(), SPOOFED.to_owned()), ("发件人".to_owned(), "service@paypa1-security.example".to_owned())])?;
    pause(cx, 400).await;
    let spam = core.message_in_junk_for_test(&spoofed).map_err(|e| e.message().to_owned())?;
    expect("in Junk after 返回邮件", spam, Some(false))?;
    say!("STEP spam-cancelled");
    // Accepted, then undone from the toast.
    this.update_in(cx, |app, window, cx| app.handle_spam(&mount, true, window, cx)).map_err(gone)?;
    answer_confirm(this, cx, true).await?;
    wait_for(this, cx, "已将这封邮件移入垃圾邮件 with 撤销", 20, |app| {
        app.toast_titles().iter().any(|t| t == "已将这封邮件移入垃圾邮件").then_some(())
    })
    .await?;
    say!("STEP spam-moved");
    let label = this.update_in(cx, |app, window, cx| app.press_newest_toast_action(window, cx)).map_err(gone)?;
    expect("the toast's button", label.as_deref(), Some("撤销"))?;
    wait_for(this, cx, "已恢复原位置「收件箱」", 20, |app| app.toast_titles().iter().any(|t| t == "已恢复原位置「收件箱」").then_some(())).await?;
    let spam = core.message_in_junk_for_test(&spoofed).map_err(|e| e.message().to_owned())?;
    expect("in Junk after 撤销", spam, Some(false))?;
    say!("STEP spam-undone");
    // Moved again; the toast closes after 7 s; 撤销 after the 8-second window is refused.
    wait_for(this, cx, "the spoofed notice is listed again", 20, |app| thread_by_subject(app, SPOOFED)).await?;
    let (_, _) = open(this, cx, SPOOFED).await?;
    let mount = this.update(cx, |app, _| app.mount_of(&spoofed)).map_err(gone)?.ok_or("the spoofed card is gone")?;
    this.update_in(cx, |app, window, cx| app.handle_spam(&mount, true, window, cx)).map_err(gone)?;
    answer_confirm(this, cx, true).await?;
    wait_for(this, cx, "moved to Junk again", 20, |app| app.toast_titles().iter().any(|t| t == "已将这封邮件移入垃圾邮件").then_some(())).await?;
    // From the moment the app showed it: shown for 7 s, gone by 8 s (sonner's `duration: 7000`
    // and its exit).
    let shown_at = this.update(cx, |app, _| app.security.calls.spam_toasts.last().copied()).map_err(gone)?.ok_or("no Junk toast was recorded")?;
    let closed = loop {
        let shown = toasts(this, cx)?.iter().any(|t| t == "已将这封邮件移入垃圾邮件");
        let at = shown_at.elapsed();
        if !shown {
            break at;
        }
        if at > Duration::from_secs(8) {
            let timing = this.update(cx, |app, _| app.toast_timing("已将这封邮件移入垃圾邮件")).map_err(gone)?;
            return Err(format!("the Junk toast was still shown after {at:?} ({timing})"));
        }
        pause(cx, 25).await;
    };
    say!("the Junk toast closed after {closed:?}");
    if closed < Duration::from_secs(7) {
        return Err(format!("the Junk toast closed after only {closed:?}"));
    }
    // 撤销 pressed after the 8-second undo window (`SPAM_UNDO_MS`, counted from the move, which
    // came before the toast).
    pause(cx, 8_600u64.saturating_sub(shown_at.elapsed().as_millis() as u64)).await;
    this.update(cx, |app, cx| app.undo_spam(spoofed.clone(), cx)).map_err(gone)?;
    wait_for(this, cx, "a late 撤销 is refused", 10, |app| {
        app.toast_titles().iter().any(|t| t == "撤销期已结束，可在垃圾邮件中恢复这封邮件。").then_some(())
    })
    .await?;
    // Once moved on the server, the message is read again from Junk (under another id).
    let spam = core.message_in_junk_for_test(&spoofed).map_err(|e| e.message().to_owned())?;
    if !matches!(spam, Some(true) | None) {
        return Err(format!("the late 撤销 should leave the notice in Junk: {spam:?}"));
    }
    say!("STEP spam-kept ({})", if spam.is_some() { "same message" } else { "read again from Junk" });
    // 这封移回收件箱, from Junk, once its move has reached the server (until then the app
    // refuses: 此邮件正在同步。…).
    settled_on_server(&core, cx).await?;
    say!("the move reached the server");
    this.update(cx, |app, cx| app.select_folder("spam", None, cx)).map_err(gone)?;
    wait_for(this, cx, "the notice is listed in Junk", 20, |app| (app.folder == "spam").then(|| thread_by_subject(app, SPOOFED)).flatten()).await?;
    let (_, model) = open(this, cx, SPOOFED).await?;
    expect("the card knows it is in Junk", model.mount.is_spam, true)?;
    let mount = model.mount.clone();
    this.update_in(cx, |app, window, cx| app.handle_spam(&mount, false, window, cx)).map_err(gone)?;
    let asked = this.update(cx, |app, _| app.confirm.is_some()).map_err(gone)?;
    expect("这封移回收件箱 asks nothing", asked, false)?;
    wait_for(this, cx, "已恢复原位置「收件箱」", 20, |app| app.toast_titles().iter().any(|t| t == "已恢复原位置「收件箱」").then_some(())).await?;
    // Out of Junk: the same message, or (when a sync has already caught the server's move, as
    // on a fast machine, CI run 49243933301) gone from Junk and read again in the Inbox, which
    // is checked below.
    let spam = core.message_in_junk_for_test(&mount.id).map_err(|e| e.message().to_owned())?;
    if !matches!(spam, Some(false) | None) {
        return Err(format!("in Junk after 这封移回收件箱: got {spam:?}, expected Some(false) or None"));
    }
    // The test checks the server: the move back has to reach it before the window closes.
    settled_on_server(&core, cx).await?;
    say!("the move back reached the server");
    this.update(cx, |app, cx| app.select_folder("inbox", None, cx)).map_err(gone)?;
    wait_for(this, cx, "the notice is listed in the Inbox again", 20, |app| {
        (app.folder == "inbox").then(|| thread_by_subject(app, SPOOFED)).flatten()
    })
    .await?;
    say!("STEP spam-restored ({})", if spam.is_some() { "same message" } else { "read again in the Inbox" });

    // 7. The look-alike sender.
    wait_for(this, cx, "the Inbox is listed", 20, |app| thread_by_subject(app, LOOKALIKE)).await?;
    let (lookalike, model) = open(this, cx, LOOKALIKE).await?;
    let a = model.analysis.clone().ok_or("no verdict")?;
    say!("look-alike: risk {} score {} findings {:?}", a.risk_level, a.score, a.findings.iter().map(|f| f.id.as_str()).collect::<Vec<_>>());
    if !matches!(model.look(), Look::Danger | Look::Caution) {
        return Err(format!("the look-alike sender should be flagged: {:?}", model.look()));
    }
    if !a.findings.iter().any(|f| f.id == "homoglyph-email") {
        return Err("the look-alike sender's letters should be pointed out".into());
    }
    let health = wait_for(this, cx, "the look-alike domain's records were looked up", 20, |app| {
        card(app, LOOKALIKE).and_then(|(_, m)| m.analysis.filter(|a| a.domain_health.checked_live && !m.loading)).map(|a| a.domain_health)
    })
    .await?;
    expect("its punycode", health.punycode.as_deref(), Some("xn--pple-43d.example"))?;
    let cells = this.update(cx, |app, _| card(app, LOOKALIKE).map(|(_, m)| text::domain_cells(app.lang, m.analysis.as_ref()))).map_err(gone)?;
    let cells = cells.ok_or("the look-alike card is gone")?;
    expect(
        "its domain cells",
        cells.iter().map(|c| (c.1.clone(), c.2)).collect::<Vec<_>>(),
        vec![("正常".to_owned(), text::Tone::Ok), ("已设".to_owned(), text::Tone::Ok), ("缺失".to_owned(), text::Tone::Bad)],
    )?;
    let calls = this.update(cx, |app, _| app.security.calls.clone()).map_err(gone)?;
    expect("lookups of the look-alike sender", count(&calls.lookups, &lookalike), 1)?;
    say!("calls: lookups {} verifies {} triage reads {} reviews {}", calls.lookups.len(), calls.verifies.len(), calls.triage_reads.len(), calls.reviews);
    say!("STEP lookalike");
    Ok(())
}
