//! `--demo compose-edit-e2e:<imap>:<smtp>`: 再次编辑 (`openReply(msg, "editAsNew")`) end to
//! end, driven by tests/edit_as_new_e2e.rs against its loopback IMAP and SMTP servers, on a
//! new data directory. The run adds an account on those servers, whose Sent folder holds a
//! message the account sent (To, Cc, Bcc, an HTML body with a tracking picture and a file),
//! and works the reader and the compose windows as a person would:
//!
//! 1. A received mail in the Inbox: its card has no 再次编辑 (nor 继续编辑草稿).
//! 2. The sent message in 已发送: its card has 再次编辑, clicked with the pointer
//!    (`probe::click`); a compose window opens with a new draft: the same account, the To,
//!    Cc and Bcc recipients, the subject as it was, the body without the tracking picture, the
//!    file staged again for this draft; nothing ties it to the conversation (no thread,
//!    In-Reply-To or References).
//! 3. 再次编辑 clicked again, the button held down while the conversation is read again and
//!    drawn anew (a sync landing mid-click): a second window, a separate draft (another draft
//!    id), closed.
//! 4. The first copy edited and sent: `[edit-as-new-e2e] check sent`, and the test checks the
//!    SMTP server got exactly one new message, to all three recipients, with the file's bytes,
//!    and that the original in the server's Sent folder is untouched. The original stays in
//!    the database as it was (still sent, still with its file).
//!
//! Prints `[edit-as-new-e2e] PASS` and quits, or `… FAIL: …` and exits with status 1.

use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window, WindowHandle};
use waftmail_core::models::{AddPasswordAccountRequest, ComposeRequest, ProviderKind, ServerConfig};
use waftmail_core::{Core, ThreadQuery};

use crate::app::mail::probe;
use crate::app::settings::values::Change;
use crate::app::WaftApp;
use crate::compose::{self, ComposeWindow};

const PASSWORD: &str = "loopback-app-password";
/// The mailbox, as tests/edit_as_new_e2e.rs makes it.
const USER: &str = "sender@example.test";
/// The received mail in the Inbox and the sent one in Sent.
const RECEIVED: &str = "Budget question";
const SENT: &str = "Quarterly plan";

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

impl WaftApp {
    pub(in crate::app) fn edit_as_new_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ports: Vec<u16> = demo.split(':').skip(1).filter_map(|p| p.parse().ok()).collect();
        if ports.len() != 2 {
            println!("[edit-as-new-e2e] FAIL: usage --demo compose-edit-e2e:<imap port>:<smtp port>");
            std::process::exit(1);
        }
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[edit-as-new-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        if !self.mailbox.accounts.is_empty() {
            println!("[edit-as-new-e2e] FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        // Sending is allowed in this run only: its one account is on loopback servers.
        compose::LOOPBACK_SEND_RUN.store(true, std::sync::atomic::Ordering::SeqCst);
        probe::start();
        // Every toast the main window shows, as it comes (正在准备原附件… among them).
        cx.spawn(async move |this, cx| {
            let mut shown: Vec<String> = Vec::new();
            while let Ok(now) = this.update(cx, |app, _| app.toast_titles()) {
                for title in now.iter().filter(|t| !shown.contains(t)) {
                    println!("[edit-as-new-e2e] toast: {title}");
                }
                shown = now;
                cx.background_executor().timer(Duration::from_millis(20)).await;
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| match run(&this, core, &ports, cx).await {
            Ok(()) => {
                println!("[edit-as-new-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[edit-as-new-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Polls `check` every 50 ms for up to `seconds`.
async fn wait_until(cx: &mut AsyncWindowContext, what: &str, seconds: u64, mut check: impl FnMut(&mut AsyncWindowContext) -> Step<bool>) -> Step<()> {
    let started = Instant::now();
    loop {
        if check(cx)? {
            println!("[edit-as-new-e2e] {what}");
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("timed out waiting for: {what}"));
        }
        pause(cx, 50).await;
    }
}

/// Says the step is done and waits for the test's answer about the servers.
async fn checkpoint(cx: &mut AsyncWindowContext, step: &str) -> Step<()> {
    println!("[edit-as-new-e2e] check {step}");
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
        other => Err(format!("after {step} the servers are wrong: {other}")),
    }
}

fn windows(cx: &mut AsyncWindowContext) -> Step<Vec<WindowHandle<ComposeWindow>>> {
    cx.update(|_, cx| compose::open_windows(cx)).map_err(gone)
}

/// The compose window that opened after `before` (the windows open asynchronously).
async fn new_window(cx: &mut AsyncWindowContext, before: &[WindowHandle<ComposeWindow>], what: &str) -> Step<WindowHandle<ComposeWindow>> {
    let mut found = None;
    wait_until(cx, what, 20, |cx| {
        found = windows(cx)?.into_iter().find(|h| !before.iter().any(|b| b.window_id() == h.window_id()));
        Ok(found.is_some())
    })
    .await?;
    let handle = found.ok_or("no window")?;
    // Its first frame, so it has laid out and taken focus.
    pause(cx, 300).await;
    Ok(handle)
}

fn with<R>(
    cx: &mut AsyncWindowContext,
    handle: WindowHandle<ComposeWindow>,
    f: impl FnOnce(&mut ComposeWindow, &mut Window, &mut Context<ComposeWindow>) -> R,
) -> Step<R> {
    handle.update(cx, f).map_err(|_| "the compose window closed".to_owned())
}

fn is_open(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>) -> Step<bool> {
    Ok(windows(cx)?.iter().any(|h| h.window_id() == handle.window_id()))
}

/// Sends the window's message, accepting the confirmation if one comes up, and waits until
/// the window has closed (the message is in the outbox).
async fn send(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>) -> Step<()> {
    with(cx, handle, |view, window, cx| view.press_send(window, cx))?;
    wait_until(cx, "the decision check before sending answered", 20, |cx| {
        Ok(!is_open(cx, handle)? || !with(cx, handle, |view, _, _| view.is_checking())?)
    })
    .await?;
    pause(cx, 50).await;
    if is_open(cx, handle)? {
        if let Ok(Some(title)) = with(cx, handle, |view, _, _| view.confirm_title()) {
            println!("[edit-as-new-e2e] confirmed before sending: {title}");
            with(cx, handle, |view, window, cx| view.answer_confirm(true, window, cx))?;
        }
    }
    wait_until(cx, "the message is in the outbox and its window closed", 20, |cx| Ok(!is_open(cx, handle)?)).await
}

/// The conversation `subject` in the list shown, opened in the reader once it is listed; the
/// id of its card for `subject` once that card has its body.
async fn open_in_reader(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, subject: &str) -> Step<String> {
    let mut thread = None;
    wait_until(cx, &format!("{subject} is listed"), 60, |cx| {
        thread = this
            .update(cx, |app, _| app.list_settled().then(|| app.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())).flatten())
            .map_err(gone)?;
        Ok(thread.is_some())
    })
    .await?;
    let thread = thread.ok_or("not listed")?;
    this.update(cx, |app, cx| {
        app.select_thread(&thread);
        cx.notify();
    })
    .map_err(gone)?;
    let mut card = None;
    wait_until(cx, &format!("{subject} is shown in the reader"), 30, |cx| {
        card = this
            .update(cx, |app, _| {
                let view = app.reader.thread.as_ref()?;
                let card = view.cards.iter().find(|c| c.msg.subject == subject)?;
                let body = card.body.as_ref()?.borrow();
                (!body.doc.body_text_content().trim().is_empty()).then(|| card.msg.id.clone())
            })
            .map_err(gone)?;
        Ok(card.is_some())
    })
    .await?;
    card.ok_or_else(|| "no card".to_owned())
}

/// The reader settled on the conversation, and nothing over the window: a dialog there (as
/// 添加邮箱账号 was once, opened by itself on the new data directory and left open when the
/// account was added behind it) takes the press, and the button under it never gets it.
async fn ready_to_press(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    wait_until(cx, "the reader has settled", 20, |cx| {
        this.update(cx, |app, _| !app.reader_waits() && app.reader.pending.is_none() && app.list_settled()).map_err(gone)
    })
    .await?;
    if this.update(cx, |app, _| app.add_account_open()).map_err(gone)? {
        return Err("添加邮箱账号 is open over the window: a press would land on it".into());
    }
    Ok(())
}

/// 正在准备原附件… shown in the click's frame (the file is being staged again).
fn staging_shown(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, how: &str) -> Step<()> {
    let loading = this.update(cx, |app, _| app.toast_titles()).map_err(gone)?;
    if !loading.iter().any(|t| t == "正在准备原附件…") {
        return Err(format!("no 正在准备原附件… after one press on 再次编辑 {how}: {loading:?}"));
    }
    Ok(())
}

/// 再次编辑 clicked once with the pointer, after the reader has settled. One press must do
/// it: a press that reaches nothing fails the run.
async fn press_chip(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, chip: &str) -> Step<()> {
    ready_to_press(this, cx).await?;
    probe::click(cx, chip).await?;
    staging_shown(this, cx, "")
}

/// 再次编辑 pressed, and released only after the conversation was read again and drawn anew
/// (as a sync that lands while the button is held down does): the click still counts.
async fn press_chip_across_refresh(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, chip: &str) -> Step<()> {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    ready_to_press(this, cx).await?;
    let at = probe::bounds(cx, chip, 10).await?.center();
    let modifiers = Modifiers::default();
    let dispatch = |cx: &mut AsyncWindowContext, event: PlatformInput| cx.update(|window, cx| window.dispatch_event(event, cx)).map(|_| ()).map_err(gone);
    dispatch(cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }))?;
    pause(cx, 60).await;
    if probe::bounds(cx, chip, 10).await?.center() != at {
        return Err("再次编辑 moved as the pointer reached it".into());
    }
    let down = MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1, first_mouse: false };
    dispatch(cx, PlatformInput::MouseDown(down))?;
    // With the button down: the open conversation read again, as a refresh does, a little
    // later than at once (the read waits 200 ms).
    let spent = this
        .update(cx, |app, cx| {
            app.detail.delay = Some(Duration::from_millis(200));
            let spent = app.detail.stats.get().1;
            app.keep_open_at();
            app.load_thread();
            cx.notify();
            spent
        })
        .map_err(gone)?;
    wait_until(cx, "the conversation was read again", 10, |cx| this.update(cx, |app, _| app.detail.stats.get().1 != spent).map_err(gone)).await?;
    this.update(cx, |app, _| app.detail.delay = None).map_err(gone)?;
    // Drawn again since (with 再次编辑 where it was), then released.
    if probe::bounds(cx, chip, 10).await?.center() != at {
        return Err("再次编辑 moved when the conversation was read again".into());
    }
    dispatch(cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1 }))?;
    println!("[edit-as-new-e2e] 再次编辑 released after the conversation was read again");
    staging_shown(this, cx, "held while the conversation was read again")
}

/// What a new copy of the sent message must hold; the problems found.
fn copy_problems(request: &ComposeRequest, account: &str, original_staged: &[String]) -> Vec<String> {
    let mut wrong = Vec::new();
    if request.account_id != account {
        wrong.push(format!("account {}", request.account_id));
    }
    if request.to != ["lin@example.test"] || request.cc != ["cc@example.test"] || request.bcc != ["bcc@example.test"] {
        wrong.push(format!("recipients {:?} / {:?} / {:?}", request.to, request.cc, request.bcc));
    }
    if request.subject != SENT {
        wrong.push(format!("subject {:?}", request.subject));
    }
    if !request.html_body.contains("<strong>Original</strong> plan") || request.html_body.contains("tracker.example.test") || request.html_body.contains("<img") {
        wrong.push(format!("body {:?}", request.html_body));
    }
    if request.in_reply_to.is_some() || request.references.is_some() || request.thread_id.is_some() {
        wrong.push(format!("tied to the conversation: {:?} {:?} {:?}", request.in_reply_to, request.references, request.thread_id));
    }
    let files: Vec<(&str, &str, bool)> =
        request.attachments.iter().map(|a| (a.filename.as_str(), a.mime_type.as_str(), a.staged_id.is_some())).collect();
    if files != [("plan.pdf", "application/pdf", true)] {
        wrong.push(format!("attachments {files:?}"));
    }
    if request.attachments.iter().filter_map(|a| a.staged_id.as_ref()).any(|id| original_staged.contains(id)) {
        wrong.push("the copy shares a staged file with an earlier copy".into());
    }
    wrong
}

async fn run(this: &WeakEntity<WaftApp>, core: Core, ports: &[u16], cx: &mut AsyncWindowContext) -> Step<()> {
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(gone)
    };
    let account = core
        .add_password_account(AddPasswordAccountRequest {
            provider: ProviderKind::CustomImap,
            email: USER.into(),
            display_name: Some("Sender".into()),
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
                login_name: None,
            },
        })
        .await
        .map_err(|e| e.message().to_owned())?;
    let account_id = account.id.clone();
    update(cx, &mut |_, _, cx| WaftApp::forget_compose_accounts(cx))?;
    // Sent at once (no 撤销发送 wait).
    update(cx, &mut |app, _, cx| app.change_setting(Change::SendDelaySeconds(0), cx))?;

    // 1. A received mail: no 再次编辑.
    let received = open_in_reader(this, cx, RECEIVED).await?;
    let (sent_flag, draft_flag) = this
        .update(cx, |app, _| {
            let card = app.reader.thread.as_ref().and_then(|v| v.cards.iter().find(|c| c.msg.id == received));
            card.map(|c| (c.msg.is_sent, c.msg.is_draft)).unwrap_or_default()
        })
        .map_err(gone)?;
    if sent_flag || draft_flag {
        return Err(format!("the received mail reads as sent {sent_flag} / draft {draft_flag}"));
    }
    pause(cx, 300).await;
    if probe::bounds(cx, &format!("edit-as-new-{received}"), 1).await.is_ok() {
        return Err("a received mail offers 再次编辑".into());
    }
    println!("[edit-as-new-e2e] the received mail has no 再次编辑");

    // 2. The sent message: 再次编辑 opens a separate new draft from it.
    update(cx, &mut |app, _, cx| app.select_folder("sent", None, cx))?;
    let original = open_in_reader(this, cx, SENT).await?;
    let before_flags = this
        .update(cx, |app, _| {
            let card = app.reader.thread.as_ref().and_then(|v| v.cards.iter().find(|c| c.msg.id == original));
            card.map(|c| (c.msg.is_sent, c.msg.is_draft, c.msg.attachments.len()))
        })
        .map_err(gone)?;
    if before_flags != Some((true, false, 1)) {
        return Err(format!("the sent message reads as (sent, draft, files) {before_flags:?}"));
    }
    let chip = format!("edit-as-new-{original}");
    let before = windows(cx)?;
    // The click's own frame: the file is being staged again, and the window says so.
    press_chip(this, cx, &chip).await?;
    let first = new_window(cx, &before, "再次编辑 opened a compose window").await?;
    let after = this.update(cx, |app, _| app.toast_titles()).map_err(gone)?;
    if after.iter().any(|t| t == "正在准备原附件…") {
        return Err(format!("正在准备原附件… stayed after the window opened: {after:?}"));
    }
    wait_until(cx, "the copy's file is attached", 20, |cx| with(cx, first, |view, _, _| !view.attachment_list().is_empty())).await?;
    let (first_id, first_request) = with(cx, first, |view, _, cx| (view.draft_id().to_owned(), view.current_request(cx)))?;
    let wrong = copy_problems(&first_request, &account_id, &[]);
    if !wrong.is_empty() {
        return Err(format!("the first copy: {}", wrong.join("; ")));
    }
    if !first_id.starts_with("draft:") {
        return Err(format!("the copy's draft id is {first_id:?}"));
    }
    // gpui reads a window's title back on macOS only.
    if cfg!(target_os = "macos") {
        let title = with(cx, first, |_, window, _| window.window_title())?;
        if title != SENT {
            return Err(format!("the copy's window is called {title:?}"));
        }
    }
    println!("[edit-as-new-e2e] the copy holds the sent message's account, recipients, subject, body and file");

    // 3. Again, held down while the conversation is read again: another window, another draft.
    let before = windows(cx)?;
    press_chip_across_refresh(this, cx, &chip).await?;
    let second = new_window(cx, &before, "再次编辑 again opened a second window").await?;
    wait_until(cx, "the second copy's file is attached", 20, |cx| with(cx, second, |view, _, _| !view.attachment_list().is_empty())).await?;
    let (second_id, second_request) = with(cx, second, |view, _, cx| (view.draft_id().to_owned(), view.current_request(cx)))?;
    let first_staged: Vec<String> = first_request.attachments.iter().filter_map(|a| a.staged_id.clone()).collect();
    let wrong = copy_problems(&second_request, &account_id, &first_staged);
    if !wrong.is_empty() {
        return Err(format!("the second copy: {}", wrong.join("; ")));
    }
    if second_id == first_id {
        return Err("the second copy reused the first one's draft".into());
    }
    println!("[edit-as-new-e2e] a second copy is a separate draft");
    with(cx, second, |view, window, cx| view.press_discard(window, cx))?;
    wait_until(cx, "the second copy was thrown away", 10, |cx| Ok(!is_open(cx, second)?)).await?;

    // 4. The first copy edited and sent; the original stays as it was.
    with(cx, first, |view, window, cx| {
        let html = format!("<p>Revised figures.</p>{}", first_request.html_body);
        view.set_body(&html, window, cx);
    })?;
    send(cx, first).await?;
    // Delivered: no draft (queued or not) left with the copy's id or subject.
    let started = Instant::now();
    loop {
        let (left, stored) = {
            let (core, id) = (core.clone(), first_id.clone());
            cx.background_executor()
                .spawn(async move {
                    let threads = core.list_threads(&ThreadQuery::role("drafts")).map_err(|e| e.message().to_owned())?;
                    let left = threads.iter().filter(|t| t.subject == SENT).count();
                    let stored = core.draft_request(&id).map_err(|e| e.message().to_owned())?;
                    Ok::<_, String>((left, stored.is_some()))
                })
                .await?
        };
        if left == 0 && !stored {
            println!("[edit-as-new-e2e] the copy was delivered");
            break;
        }
        if started.elapsed() > Duration::from_secs(60) {
            return Err(format!("the copy was not delivered ({left} drafts left, stored {stored})"));
        }
        pause(cx, 100).await;
    }
    checkpoint(cx, "sent").await?;
    // The original, found again among the sent conversations.
    let detail = {
        let (core, original) = (core.clone(), original.clone());
        cx.background_executor()
            .spawn(async move {
                let threads = core.list_threads(&ThreadQuery::role("sent")).map_err(|e| e.message().to_owned())?;
                for thread in threads.iter().filter(|t| t.subject == SENT) {
                    let detail = core.get_thread_detail(&thread.id, false).map_err(|e| e.message().to_owned())?;
                    if let Some(m) = detail.and_then(|d| d.messages.into_iter().find(|m| m.id == original)) {
                        return Ok(Some(m));
                    }
                }
                Ok::<_, String>(None)
            })
            .await?
    };
    match detail.as_ref() {
        Some(m) if m.is_sent && !m.is_draft && m.subject == SENT && m.attachments.len() == 1 && m.bcc.iter().map(|p| p.email.as_str()).eq(["bcc@example.test"]) => {}
        other => return Err(format!("the original changed: {:?}", other.map(|m| (m.is_sent, m.is_draft, &m.subject, m.attachments.len(), &m.bcc)))),
    }
    println!("[edit-as-new-e2e] the original sent message is unchanged");
    Ok(())
}

