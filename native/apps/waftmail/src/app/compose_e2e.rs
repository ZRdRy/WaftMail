//! `--demo compose-e2e:<imap>:<smtp>`: the compose windows end to end, driven by
//! tests/compose_e2e.rs against its loopback IMAP and SMTP servers, on a new data directory.
//! The run adds an account on those servers, then works the compose windows as a person
//! would, through the windows' own code (typing, 添加附件's files, a pasted picture, 发送, ⌘W,
//! 继续编辑草稿, the `window.confirm` of an unconfirmed send). After each step it prints
//! `[compose-e2e] check <step>` and waits for the test, which looks at what the servers hold,
//! to answer `ok` on stdin:
//!
//! 1. `draft-saved`: ten local autosaves of one message leave just the last version on IMAP.
//! 2. `draft-sent`: closed with ⌘W (saved, no second draft), reopened from Drafts with its
//!    recipients, subject, text and attachment, edited and sent: delivered once, the
//!    draft gone.
//! 3. `attachments`: a file from the picker's path, one over 20 MB (refused), one removed
//!    after closing was refused while it was read, and a pasted picture; sent: the bytes
//!    arrive exactly.
//! 4. `lose-reply` / `uncertain`: the server takes a message but its reply is lost: the send
//!    is unconfirmed; editing it is refused, then asked (`window.confirm`): no keeps it,
//!    yes opens it, and sending again delivers it once more, nothing on its own.
//! 5. `forward-saved`: a forward keeps the quoted message without reply headers. Discard it,
//!    then `archived`: a reply with 回复后归档 on: delivered, the conversation archived.
//! 6. `reject-next` / `retried`: the server refuses a message: the send failed; 发送 pressed
//!    again on the reopened draft while the first press is still asking the decision model,
//!    and once more on its way to the outbox: delivered exactly once.
//! 7. `windows`: two windows at once, and closing them all (as before an update) keeps the
//!    one with text as a draft and leaves none for the empty one.
//! 8. `saved-and-discarded`: 存草稿 stores the draft and says so; 舍弃 takes a saved draft
//!    out of Drafts (its conversation to the Trash) with 已舍弃草稿, and 撤销 brings it back.
//! 9. `receive-only`: a second, 仅收信 account (same mailbox, no outgoing server): a window
//!    sending from it has 发送 dimmed; 发送 and ⌘↩ / Ctrl+Enter (from the subject and the
//!    body) only ask 这个邮箱还没有开启发信; 去开启发信 opens its 收发服务器 in the main
//!    window's Settings, and once the SMTP server is saved the open window can send, and can't
//!    once sending is off again. The From picker's focus starts on and stays with the account
//!    that can send, and Enter picks it. A new mail in 全部邮箱 or with the 仅收信 mailbox
//!    shown is written from that account too. Nothing is sent.
//! 10. `documents`: in that window, a document pasted (as the Finder copies one: its path and
//!    its name as text) and two dropped through the window's own file-drop events, one on the
//!    To field and one on the body, are attached and nothing of them lands in the text; sent:
//!    the bytes arrive exactly.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{
    AsyncWindowContext, ClipboardEntry, ClipboardItem, ClipboardString, Context, ExternalPaths, FileDropEvent, Image, ImageFormat,
    InputEvent as _, Keystroke, Pixels, Point, WeakEntity, Window, WindowHandle,
};
use waftmail_core::models::{ComposeRequest, MessageDetail};
use waftmail_core::{Core, ThreadQuery};

use super::super::settings::values::{theme_value, Change};
use super::super::mail::probe;
use super::super::WaftApp;
use super::ComposeAction;
use crate::compose::{self, ComposePartial, ComposeWindow, ReplyMode};
use waftmail_rich_text::PastedFile;

const PASSWORD: &str = "loopback-app-password";
/// The mailbox, as tests/compose_e2e.rs makes it.
const USER: &str = "writer@example.test";

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

impl WaftApp {
    pub(in crate::app) fn compose_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ports: Vec<u16> = demo.split(':').skip(1).filter_map(|p| p.parse().ok()).collect();
        if ports.len() != 2 {
            println!("[compose-e2e] FAIL: usage --demo compose-e2e:<imap port>:<smtp port>");
            std::process::exit(1);
        }
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[compose-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        if !self.mailbox.accounts.is_empty() {
            println!("[compose-e2e] FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        // Sending is allowed in this run only: its one account is on loopback servers.
        compose::LOOPBACK_SEND_RUN.store(true, std::sync::atomic::Ordering::SeqCst);
        cx.spawn_in(window, async move |this, cx| match run(&this, core, &ports, cx).await {
            Ok(()) => {
                println!("[compose-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[compose-e2e] FAIL: {e}");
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
            println!("[compose-e2e] {what}");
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
    println!("[compose-e2e] check {step}");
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
    wait_until(cx, what, 10, |cx| {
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

/// The conversations of one folder role with this subject, and their draft messages.
async fn drafts_titled(core: &Core, cx: &mut AsyncWindowContext, subject: &str) -> Step<Vec<MessageDetail>> {
    let (core, subject) = (core.clone(), subject.to_owned());
    cx.background_executor().spawn(async move {
        let threads = core.list_threads(&ThreadQuery::role("drafts")).map_err(|e| e.message().to_owned())?;
        let mut drafts = Vec::new();
        for thread in threads.iter().filter(|t| t.subject == subject) {
            if let Some(detail) = core.get_thread_detail(&thread.id, false).map_err(|e| e.message().to_owned())? {
                drafts.extend(detail.messages.into_iter().filter(|m| m.is_draft));
            }
        }
        Ok(drafts)
    })
    .await
}

async fn subjects_in(core: &Core, cx: &mut AsyncWindowContext, role: &str) -> Step<Vec<String>> {
    let (core, role) = (core.clone(), role.to_owned());
    cx.background_executor().spawn(async move {
        let threads = core.list_threads(&ThreadQuery::role(role)).map_err(|e| e.message().to_owned())?;
        Ok(threads.into_iter().map(|t| t.subject).collect())
    })
    .await
}

async fn stored(core: &Core, cx: &mut AsyncWindowContext, draft_id: &str) -> Step<Option<ComposeRequest>> {
    let (core, id) = (core.clone(), draft_id.to_owned());
    cx.background_executor().spawn(async move { core.draft_request(&id).map_err(|e| e.message().to_owned()) }).await
}

/// Check every persisted field, including empty lists and the token of the exact staged file.
async fn wait_stored(core: &Core, cx: &mut AsyncWindowContext, expected: &ComposeRequest) -> Step<()> {
    let id = expected.draft_id.as_deref().ok_or("missing draft id")?;
    let wanted = serde_json::to_value(expected).map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        let saved = stored(core, cx, id).await?;
        if serde_json::to_value(&saved).map_err(|e| e.to_string())? == wanted {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("expected {expected:?}, stored {saved:?}"));
        }
        pause(cx, 50).await;
    }
}

/// The send of the draft `subject` ended: delivered (its draft gone), or the draft says how.
async fn wait_delivery(core: &Core, cx: &mut AsyncWindowContext, subject: &str, outcome: &str) -> Step<()> {
    let started = Instant::now();
    loop {
        let drafts = drafts_titled(core, cx, subject).await?;
        let state = drafts.first().and_then(|d| d.local_state.clone());
        let done = match outcome {
            "sent" => drafts.is_empty(),
            other => state.as_deref() == Some(other),
        };
        if done {
            println!("[compose-e2e] {subject}: {outcome}");
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(60) {
            return Err(format!("{subject}: no {outcome} delivery (drafts {}, state {state:?})", drafts.len()));
        }
        pause(cx, 100).await;
    }
}

/// Sends the window's message, accepting the confirmation if one comes up, and waits until
/// the window has closed (the message is in the outbox).
async fn send(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>) -> Step<()> {
    with(cx, handle, |view, window, cx| view.press_send(window, cx))?;
    // With the mail code running, Send first asks the decision model (`decision_check_draft`,
    // no answer while it is off); the confirmation, if any, comes once it has answered.
    wait_until(cx, "the decision check before sending answered", 20, |cx| {
        Ok(!is_open(cx, handle)? || !with(cx, handle, |view, _, _| view.is_checking())?)
    })
    .await?;
    pause(cx, 50).await;
    if is_open(cx, handle)? {
        if let Ok(Some(title)) = with(cx, handle, |view, _, _| view.confirm_title()) {
            println!("[compose-e2e] confirmed before sending: {title}");
            with(cx, handle, |view, window, cx| view.answer_confirm(true, window, cx))?;
        }
    }
    wait_until(cx, "the message is in the outbox and its window closed", 20, |cx| Ok(!is_open(cx, handle)?)).await
}

/// The files the test made for the run, beside the data directory.
fn test_file(core: &Core, name: &str) -> PathBuf {
    core.data_dir().parent().unwrap_or(core.data_dir()).join("files").join(name)
}

/// 去开启发信 in the 仅收信 account's window `w`: 收发服务器 in the main window's Settings,
/// verified and saved there; the open window can send then. Sending is switched off again
/// after, and the window follows.
async fn sending_turned_on(this: &WeakEntity<WaftApp>, w: WindowHandle<ComposeWindow>, account: &str, smtp: u16, cx: &mut AsyncWindowContext) -> Step<()> {
    let form = |app: &WaftApp| app.mail.accounts_page.servers.as_ref().filter(|f| !f.closing).map(|f| (f.account.clone(), f.sending));
    with(cx, w, |view, window, cx| {
        view.press_send(window, cx);
        view.answer_confirm(true, window, cx);
    })?;
    wait_until(cx, "去开启发信 opened 收发服务器", 10, |cx| {
        this.update(cx, |app, _| app.settings.open && form(app) == Some((account.to_owned(), true))).map_err(gone)
    })
    .await?;
    if with(cx, w, |view, _, _| (view.confirm_title(), view.receive_only()))? != (None, true) {
        return Err("去开启发信 left its question open, or turned sending on by itself".into());
    }
    this.update_in(cx, |app, window, cx| {
        if let Some(form) = app.mail.accounts_page.servers.as_ref() {
            form.port.clone().update(cx, |f, cx| f.set_text(&smtp.to_string(), cx));
        }
        app.submit_servers_form(window, cx);
    })
    .map_err(gone)?;
    wait_until(cx, "验证并保存 let the open window send", 60, |cx| with(cx, w, |view, _, _| !view.receive_only() && !view.send_disabled())).await?;
    println!("[compose-e2e] 去开启发信 led to 收发服务器, and the open window can send");
    wait_until(cx, "收发服务器 closed", 10, |cx| this.update(cx, |app, _| app.mail.accounts_page.servers.is_none()).map_err(gone)).await?;
    this.update_in(cx, |app, window, cx| {
        app.open_servers_form(account, false, None, window, cx);
        app.set_servers_sending(false, cx);
        app.submit_servers_form(window, cx);
    })
    .map_err(gone)?;
    wait_until(cx, "turning sending off reached the open window", 30, |cx| with(cx, w, |view, _, _| view.receive_only() && view.send_disabled())).await?;
    this.update_in(cx, |app, window, cx| app.close_settings(window, cx)).map_err(gone)?;
    println!("[compose-e2e] sending off again: the open window is 仅收信 again");
    Ok(())
}

async fn run(this: &WeakEntity<WaftApp>, core: Core, ports: &[u16], cx: &mut AsyncWindowContext) -> Step<()> {
    use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(gone)
    };
    let account = core
        .add_password_account(AddPasswordAccountRequest {
            provider: ProviderKind::CustomImap,
            email: USER.into(),
            display_name: Some("Writer".into()),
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
    // New compose windows read the mailboxes again.
    update(cx, &mut |_, _, cx| WaftApp::forget_compose_accounts(cx))?;
    wait_until(cx, "the Inbox is listed", 60, |cx| {
        this.update(cx, |app, _| app.list_settled() && app.mailbox.threads.iter().any(|t| t.subject == "Budget question")).map_err(gone)
    })
    .await?;
    // Sent at once (no 撤销发送 wait), and 回复后归档 off until step 5.
    update(cx, &mut |app, _, cx| {
        app.change_setting(Change::SendDelaySeconds(0), cx);
        app.change_setting(Change::ArchiveAfterReply(false), cx);
    })?;

    // 1. A new message, typed, then edited: the autosave keeps one draft, replaced each time.
    let before = windows(cx)?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::New, window, cx))?;
    let w = new_window(cx, &before, "a compose window opened").await?;
    // gpui reads a window's title back on macOS only.
    let titles = cfg!(target_os = "macos");
    let title = with(cx, w, |_, window, _| window.window_title())?;
    if titles && title != "新邮件" {
        return Err(format!("a new message's window is called {title:?}"));
    }
    let draft_id = with(cx, w, |view, _, _| view.draft_id().to_owned())?;
    let png = std::fs::read(test_file(&core, "pasted.png")).map_err(|e| e.to_string())?;
    // Let each edit reach the database so every revision starts its own upload timer.
    // Clear the recipients, then the subject and body, then the attachment. Replace a
    // pasted image with a binary file on the last edit.
    for revision in 1..=10 {
        let subject = if revision == 6 { String::new() } else { format!("Draft lifecycle {revision}") };
        let text = if revision == 6 { String::new() } else { format!("Revision {revision}. 草稿 ✉ & <ok>") };
        let html = format!("<p>{}</p>", compose::reply::escape_text(&text));
        let addresses = ["to", "cc", "bcc"].map(|field| {
            if revision == 4 { String::new() } else { format!("{field}-{revision}@example.test") }
        });
        let filename = format!("revision-{revision}.bin");
        with(cx, w, |view, window, cx| {
            view.replace_recipients(addresses.each_ref().map(String::as_str), window, cx);
            view.type_message(&[], &subject, &html, window, cx);
            if !view.attachment_list().is_empty() {
                view.remove_attachment(0, cx);
            }
            match revision {
                8 => (),
                9 => view.attach_pasted(vec![PastedFile::Data(Image::from_bytes(ImageFormat::Png, png.clone()))], cx),
                _ => view.attach_paths(vec![test_file(&core, &filename)], cx),
            }
        })?;
        wait_until(cx, "draft file reads finished", 10, |cx| with(cx, w, |view, _, _| view.files_being_read() == 0)).await?;
        let req = with(cx, w, |view, _, cx| view.current_request(cx))?;
        let recipients = [&req.to, &req.cc, &req.bcc];
        let addresses_match = recipients.into_iter().zip(&addresses).all(|(list, address)| {
            if address.is_empty() { list.is_empty() } else { list.as_slice() == [address.as_str()] }
        });
        let file_matches = match req.attachments.as_slice() {
            [] => revision == 8,
            [file] if file.staged_id.is_some() && file.data_base64.is_empty() => match revision {
                9 => file.filename == "image.png" && file.mime_type == "image/png" && file.size == Some(png.len() as i64),
                _ => revision != 8 && file.filename == filename && file.mime_type == "application/octet-stream" && file.size == Some(128),
            },
            _ => false,
        };
        if req.account_id != account_id || req.draft_id.as_ref() != Some(&draft_id)
            || req.thread_id.is_some() || req.in_reply_to.is_some() || req.references.is_some()
            || req.subject != subject || req.text_body != text || req.html_body != html || !addresses_match || !file_matches
        {
            return Err(format!("wrong window contents for revision {revision}: {req:?}"));
        }
        wait_stored(&core, cx, &req).await?;
    }
    println!("[compose-e2e] the autosave stored the draft");
    let subject = "Draft lifecycle 10";
    wait_until(cx, "the window took the subject as its title", 5, |cx| {
        with(cx, w, |_, window, _| !titles || window.window_title() == subject)
    })
    .await?;
    let drafts = drafts_titled(&core, cx, subject).await?;
    if subjects_in(&core, cx, "drafts").await? != [subject] || drafts.len() != 1 || drafts[0].id != draft_id {
        return Err(format!("expected one draft {draft_id}, found {:?}", drafts.iter().map(|d| &d.id).collect::<Vec<_>>()));
    }
    checkpoint(cx, "draft-saved").await?;

    // 2. ⌘W keeps it (the same draft, not a second one); 继续编辑草稿 brings it back.
    let closing = with(cx, w, |view, window, cx| {
        view.set_body("<p>Revision 11.</p>", window, cx);
        let req = view.current_request(cx);
        view.close(window, cx);
        req
    })?;
    wait_until(cx, "⌘W saved the draft and closed the window", 10, |cx| Ok(!is_open(cx, w)?)).await?;
    let drafts = drafts_titled(&core, cx, subject).await?;
    if drafts.len() != 1 || closing.text_body != "Revision 11." || closing.html_body != "<p>Revision 11.</p>" {
        return Err(format!("closing left {} drafts, saved as {closing:?}", drafts.len()));
    }
    wait_stored(&core, cx, &closing).await?;
    let before = windows(cx)?;
    let id = draft_id.clone();
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::EditDraft(id.clone()), window, cx))?;
    let w = new_window(cx, &before, "继续编辑草稿 opened the draft").await?;
    let reopened = with(cx, w, |view, _, cx| view.current_request(cx))?;
    if serde_json::to_value(&reopened).unwrap() != serde_json::to_value(&closing).unwrap() {
        return Err(format!("the draft came back as {reopened:?}"));
    }
    let continued = with(cx, w, |view, window, cx| {
        view.type_body(" continued", window, cx);
        view.current_request(cx).text_body
    })?;
    if continued.trim_end() != "Revision 11. continued" {
        return Err(format!("continuing the draft inserted at the wrong caret position: {continued:?}"));
    }
    // The same draft asked for again: its window comes forward, no second one.
    let id = draft_id.clone();
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::EditDraft(id.clone()), window, cx))?;
    pause(cx, 600).await;
    if windows(cx)?.len() != 1 {
        return Err("the same draft opened in a second window".into());
    }
    with(cx, w, |view, window, cx| view.set_body("<p>Final version.</p>", window, cx))?;
    send(cx, w).await?;
    wait_delivery(&core, cx, subject, "sent").await?;
    if stored(&core, cx, &draft_id).await?.is_some() {
        return Err("the sent draft is still stored".into());
    }
    checkpoint(cx, "draft-sent").await?;

    // 3. Attachments: the picker's files (one too large), one removed, a pasted picture.
    let before = windows(cx)?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::New, window, cx))?;
    let w = new_window(cx, &before, "a second compose window opened").await?;
    let (report, huge, big) = (test_file(&core, "report.bin"), test_file(&core, "huge.bin"), test_file(&core, "big.bin"));
    let refused = with(cx, w, |view, window, cx| {
        view.type_message(&["erin@example.test"], "Attachment bytes", "<p>Two files.</p>", window, cx);
        view.attach_paths(vec![report.clone(), huge.clone()], cx);
        // A file still being read: the window won't close yet.
        view.attach_paths(vec![big.clone()], cx);
        view.close(window, cx);
        view.toast_list()
    })?;
    if !refused.iter().any(|t| t.contains("huge.bin") && t.contains("20 MB")) {
        return Err(format!("the file over 20 MB was not refused: {refused:?}"));
    }
    if !refused.iter().any(|t| t == "附件正在读取，请稍后关闭窗口") {
        return Err(format!("closing while a file was read was not refused: {refused:?}"));
    }
    wait_until(cx, "the picked files were read", 20, |cx| with(cx, w, |view, _, _| view.files_being_read() == 0)).await?;
    let names = with(cx, w, |view, _, _| view.attachment_list().iter().map(|a| a.filename.clone()).collect::<Vec<_>>())?;
    if names != ["report.bin", "big.bin"] {
        return Err(format!("attached {names:?}"));
    }
    with(cx, w, |view, _, cx| {
        view.remove_attachment(1, cx);
        view.attach_pasted(vec![PastedFile::Data(Image::from_bytes(ImageFormat::Png, png.clone()))], cx);
    })?;
    wait_until(cx, "the pasted picture was attached", 20, |cx| {
        with(cx, w, |view, _, _| view.files_being_read() == 0 && view.attachment_list().len() == 2)
    })
    .await?;
    let attached = with(cx, w, |view, _, _| view.attachment_list().to_vec())?;
    if attached.iter().map(|a| a.filename.as_str()).collect::<Vec<_>>() != ["report.bin", "image.png"]
        || attached[1].mime_type != "image/png"
        || attached.iter().any(|a| a.staged_id.is_none())
    {
        return Err(format!("attachments: {:?}", attached.iter().map(|a| (&a.filename, &a.mime_type, &a.staged_id)).collect::<Vec<_>>()));
    }
    send(cx, w).await?;
    wait_delivery(&core, cx, "Attachment bytes", "sent").await?;
    checkpoint(cx, "attachments").await?;

    // 4. A send whose outcome is unknown, then editing it only after the user says so.
    checkpoint(cx, "lose-reply").await?;
    let before = windows(cx)?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::New, window, cx))?;
    let w = new_window(cx, &before, "a compose window for the unconfirmed send").await?;
    let draft_id = with(cx, w, |view, window, cx| {
        view.type_message(&["frank@example.test"], "Unconfirmed send", "<p>Did this arrive?</p>", window, cx);
        view.draft_id().to_owned()
    })?;
    send(cx, w).await?;
    wait_delivery(&core, cx, "Unconfirmed send", "uncertain").await?;
    let refused = {
        let (core, id) = (core.clone(), draft_id.clone());
        cx.background_executor().spawn(async move { core.edit_draft_with_attachments(&id, false).await }).await
    };
    match refused {
        Err(e) if e.message() == "请先在已发送中核对这封邮件" => println!("[compose-e2e] editing without the check was refused"),
        other => return Err(format!("editing the unconfirmed send without the check: {other:?}")),
    }
    // In the reader, the draft shows its state; 继续编辑草稿 asks first.
    let thread_id = drafts_titled(&core, cx, "Unconfirmed send").await?.first().map(|d| d.thread_id.clone()).ok_or("no draft")?;
    let t = thread_id.clone();
    update(cx, &mut |app, _, cx| {
        app.select_thread(&t);
        cx.notify();
    })?;
    let (t, d) = (thread_id.clone(), draft_id.clone());
    wait_until(cx, "the reader shows the unconfirmed draft", 20, |cx| {
        this.update(cx, |app, _| {
            app.reader.thread.as_ref().is_some_and(|v| {
                v.thread_id == t && v.cards.iter().any(|c| c.msg.id == d && c.msg.local_state.as_deref() == Some("uncertain"))
            })
        })
        .map_err(gone)
    })
    .await?;
    compose::SCRIPTED_ANSWERS.lock().map_err(|e| e.to_string())?.push_back(false);
    let before = windows(cx)?;
    let id = draft_id.clone();
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::EditDraft(id.clone()), window, cx))?;
    pause(cx, 800).await;
    if windows(cx)?.len() != before.len() {
        return Err("the draft opened although the confirmation was declined".into());
    }
    compose::SCRIPTED_ANSWERS.lock().map_err(|e| e.to_string())?.push_back(true);
    let id = draft_id.clone();
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::EditDraft(id.clone()), window, cx))?;
    let w = new_window(cx, &before, "the confirmed edit opened the draft").await?;
    let reopened = with(cx, w, |view, _, cx| (view.draft_id().to_owned(), view.current_request(cx).html_body))?;
    if reopened.0 != draft_id || !reopened.1.contains("Did this arrive?") {
        return Err(format!("the unconfirmed draft came back as {reopened:?}"));
    }
    send(cx, w).await?;
    wait_delivery(&core, cx, "Unconfirmed send", "sent").await?;
    // Nothing is sent again by itself.
    pause(cx, 3000).await;
    checkpoint(cx, "uncertain").await?;

    // 5. Forward and reply to the same original. Only the reply should carry reply headers.
    update(cx, &mut |app, _, cx| app.change_setting(Change::ArchiveAfterReply(true), cx))?;
    let thread = this
        .update(cx, |app, _| app.mailbox.threads.iter().find(|t| t.subject == "Budget question").map(|t| t.id.clone()))
        .map_err(gone)?
        .ok_or("no Budget question in the Inbox")?;
    let before = windows(cx)?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::Reply(thread.clone(), ReplyMode::Forward), window, cx))?;
    let w = new_window(cx, &before, "the forward window opened").await?;
    let forward = with(cx, w, |view, window, cx| {
        view.type_body("For review.", window, cx);
        view.current_request(cx)
    })?;
    if forward.account_id != account_id || forward.thread_id.as_ref() != Some(&thread)
        || forward.subject != "Fwd: Budget question" || forward.in_reply_to.is_some() || forward.references.is_some()
        || !forward.to.is_empty() || !forward.cc.is_empty() || !forward.bcc.is_empty()
        || !forward.html_body.contains("<blockquote>") || !forward.text_body.contains("Can we go ahead?")
    {
        return Err(format!("wrong forward: {forward:?}"));
    }
    wait_stored(&core, cx, &forward).await?;
    with(cx, w, |view, window, cx| view.close(window, cx))?;
    wait_until(cx, "the forward was saved and closed", 10, |cx| Ok(!is_open(cx, w)?)).await?;
    checkpoint(cx, "forward-saved").await?;
    let id = forward.draft_id.as_ref().ok_or("missing forward draft id")?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::EditDraft(id.clone()), window, cx))?;
    let w = new_window(cx, &before, "the forward reopened").await?;
    let reopened = with(cx, w, |view, _, cx| view.current_request(cx))?;
    if serde_json::to_value(&reopened).unwrap() != serde_json::to_value(&forward).unwrap() {
        return Err(format!("the forward changed on reopening: {reopened:?}"));
    }
    with(cx, w, |view, window, cx| view.press_discard(window, cx))?;
    wait_until(cx, "the discarded forward closed", 10, |cx| Ok(!is_open(cx, w)?)).await?;
    checkpoint(cx, "forward-discarded").await?;

    // 回复后归档: the reply is sent and its conversation leaves the Inbox.
    let before = windows(cx)?;
    let t = thread.clone();
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::Reply(t.clone(), ReplyMode::Reply), window, cx))?;
    let w = new_window(cx, &before, "the reply window opened").await?;
    let reply = with(cx, w, |view, window, cx| {
        view.set_body("<p>Approved, go ahead.</p>", window, cx);
        view.current_request(cx)
    })?;
    if reply.to != ["owner@example.test"] || reply.account_id != account_id || reply.thread_id.as_ref() != Some(&thread)
        || reply.subject != "Re: Budget question" || reply.in_reply_to.as_deref() != Some("<budget@example.test>")
        || reply.references != reply.in_reply_to
    {
        return Err(format!("wrong reply: {reply:?}"));
    }
    wait_stored(&core, cx, &reply).await?;
    send(cx, w).await?;
    wait_until(cx, "the replied conversation left the Inbox", 30, |cx| {
        this.update(cx, |app, _| !app.mailbox.threads.iter().any(|t| t.id == thread)).map_err(gone)
    })
    .await?;
    let started = Instant::now();
    loop {
        let left = {
            let core = core.clone();
            let account = account_id.clone();
            cx.background_executor().spawn(async move { core.count_pending_ops(Some(&account)) }).await.map_err(|e| e.message().to_owned())?
        };
        let inbox = subjects_in(&core, cx, "inbox").await?;
        let archive = subjects_in(&core, cx, "archive").await?;
        if left == 0 && !inbox.iter().any(|s| s == "Budget question") && archive.iter().any(|s| s == "Budget question") {
            break;
        }
        if started.elapsed() > Duration::from_secs(60) {
            // What the conversation holds now (an Inbox sync drops the moved original until the
            // Archive's copy is read) and how the account's last sync went.
            let (core2, t) = (core.clone(), thread.clone());
            let held = cx
                .background_executor()
                .spawn(async move { core2.get_thread_detail(&t, false) })
                .await
                .map_err(|e| e.message().to_owned())?
                .map(|d| {
                    d.messages
                        .iter()
                        .map(|m| format!("{} [{}] uid {:?} sent {} draft {} {:?}", m.subject, m.id, m.remote_uid, m.is_sent, m.is_draft, m.local_state))
                        .collect::<Vec<_>>()
                });
            let status = core
                .sync_statuses()
                .into_iter()
                .find(|s| s.account_id == account_id)
                .map(|s| format!("{} {:?} ({} waiting)", s.state, s.detail, s.pending_ops_count));
            return Err(format!(
                "the archive did not reach the server: {left} waiting, inbox {inbox:?}, archive {archive:?}; the conversation holds {held:?}; sync {status:?}"
            ));
        }
        pause(cx, 100).await;
    }
    checkpoint(cx, "archived").await?;
    update(cx, &mut |app, _, cx| app.change_setting(Change::ArchiveAfterReply(false), cx))?;

    // 6. The server refuses a message: the send failed and the draft stays; sent again from
    // the draft (发送 pressed twice): delivered once.
    checkpoint(cx, "reject-next").await?;
    let before = windows(cx)?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::New, window, cx))?;
    let w = new_window(cx, &before, "a compose window for the refused send").await?;
    let draft_id = with(cx, w, |view, window, cx| {
        view.type_message(&["grace@example.test"], "Retry after failure", "<p>Second try.</p>", window, cx);
        view.draft_id().to_owned()
    })?;
    send(cx, w).await?;
    wait_delivery(&core, cx, "Retry after failure", "failed").await?;
    let before = windows(cx)?;
    let id = draft_id.clone();
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::EditDraft(id.clone()), window, cx))?;
    let w = new_window(cx, &before, "the failed draft opened").await?;
    // The first press starts the send: the decision check (`checkingDraft`), then the outbox
    // (`submitting`). A second press while either is under way does nothing.
    let pressed = with(cx, w, |view, window, cx| {
        view.press_send(window, cx);
        let first = view.is_checking() || view.is_submitting();
        view.press_send(window, cx);
        (first, view.confirm_title())
    })?;
    match pressed {
        (false, _) => return Err("发送 did not start".into()),
        (true, Some(title)) => return Err(format!("the second 发送 asked again: {title}")),
        (true, None) => {}
    }
    wait_until(cx, "the retried message went on to the outbox", 20, |cx| {
        Ok(!is_open(cx, w)? || with(cx, w, |view, _, _| view.is_submitting())?)
    })
    .await?;
    if is_open(cx, w)? {
        // And once it is on its way to the outbox.
        with(cx, w, |view, window, cx| view.press_send(window, cx))?;
    }
    wait_until(cx, "the retried message is in the outbox", 20, |cx| Ok(!is_open(cx, w)?)).await?;
    wait_delivery(&core, cx, "Retry after failure", "sent").await?;
    pause(cx, 3000).await;
    checkpoint(cx, "retried").await?;

    // 7. Two windows at once; closing all of them (as before an update) keeps the one with
    // text and leaves no draft for the empty one.
    let before = windows(cx)?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::New, window, cx))?;
    let a = new_window(cx, &before, "window A opened").await?;
    with(cx, a, |view, window, cx| view.type_message(&["heidi@example.test"], "Kept on close", "<p>Unsent.</p>", window, cx))?;
    let original = this.update(cx, |app, _| theme_value(app.theme_choice)).map_err(gone)?;
    update(cx, &mut |app, _, cx| app.change_setting(Change::Theme("dark".into()), cx))?;
    wait_until(cx, "the open draft switched to dark", 5, |cx| with(cx, a, |view, _, _| view.dark_theme())).await?;
    let before = windows(cx)?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::New, window, cx))?;
    let b = new_window(cx, &before, "window B opened").await?;
    if !with(cx, b, |view, _, _| view.dark_theme())? {
        return Err("the new compose window opened with the old theme".into());
    }
    update(cx, &mut |app, _, cx| app.change_setting(Change::Theme("light".into()), cx))?;
    for window in [a, b] {
        wait_until(cx, "both compose windows switched to light", 5, |cx| with(cx, window, |view, _, _| !view.dark_theme())).await?;
    }
    update(cx, &mut |app, _, cx| app.change_setting(Change::Theme(original.into()), cx))?;
    let (id_a, id_b) = (with(cx, a, |v, _, _| v.draft_id().to_owned())?, with(cx, b, |v, _, _| v.draft_id().to_owned())?);
    if id_a == id_b {
        return Err("two windows share a draft".into());
    }
    let closing = cx.update(|_, cx| compose::close_all_windows(cx)).map_err(gone)?;
    if !closing.await {
        return Err("the compose windows did not all close".into());
    }
    if stored(&core, cx, &id_a).await?.is_none_or(|r| r.subject != "Kept on close") {
        return Err("closing the window lost its text".into());
    }
    if stored(&core, cx, &id_b).await?.is_some() {
        return Err("closing the empty window saved a draft".into());
    }
    checkpoint(cx, "windows").await?;

    // 8. 存草稿 stores it and says so; 舍弃 throws a saved draft away, with 撤销 in the main
    // window bringing it back.
    let before = windows(cx)?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::New, window, cx))?;
    let w = new_window(cx, &before, "a window for 存草稿").await?;
    let saved_id = with(cx, w, |view, window, cx| {
        view.type_message(&["ivan@example.test"], "Saved by the button", "<p>Kept.</p>", window, cx);
        view.press_save(window, cx);
        view.draft_id().to_owned()
    })?;
    wait_until(cx, "存草稿 closed the window", 10, |cx| Ok(!is_open(cx, w)?)).await?;
    wait_until(cx, "已保存至草稿箱 is shown", 10, |cx| {
        this.update(cx, |app, _| app.toast_titles().iter().any(|t| t == "已保存至草稿箱")).map_err(gone)
    })
    .await?;
    if stored(&core, cx, &saved_id).await?.is_none_or(|r| r.subject != "Saved by the button") {
        return Err("存草稿 did not store the draft".into());
    }
    let before = windows(cx)?;
    update(cx, &mut |app, window, cx| app.run_compose_action(ComposeAction::New, window, cx))?;
    let w = new_window(cx, &before, "a window for 舍弃").await?;
    let discarded_id = with(cx, w, |view, window, cx| {
        view.type_message(&["judy@example.test"], "Thrown away", "<p>Gone.</p>", window, cx);
        view.draft_id().to_owned()
    })?;
    let started = Instant::now();
    while stored(&core, cx, &discarded_id).await?.is_none_or(|r| r.subject != "Thrown away") {
        if started.elapsed() > Duration::from_secs(10) {
            return Err("the autosave did not store the draft to discard".into());
        }
        pause(cx, 50).await;
    }
    // The notice of the forward discarded above can still be up, because notices wait while the
    // window is covered. This discard has one of its own.
    let earlier = this.update(cx, |app, _| app.success_toast_times("已舍弃草稿").map(|(id, ..)| id)).map_err(gone)?;
    with(cx, w, |view, window, cx| view.press_discard(window, cx))?;
    wait_until(cx, "舍弃 closed the window", 10, |cx| Ok(!is_open(cx, w)?)).await?;
    wait_until(cx, "已舍弃草稿 with 撤销 is shown", 10, |cx| {
        this.update(cx, |app, _| app.success_toast_times("已舍弃草稿").is_some_and(|(id, ..)| Some(id) != earlier)).map_err(gone)
    })
    .await?;
    // A conversation that is only this draft goes to the Trash whole (`discard_drafts`), so
    // 撤销 can restore it; it is no longer in Drafts.
    if !drafts_titled(&core, cx, "Thrown away").await?.is_empty() {
        return Err("舍弃 left the draft in Drafts".into());
    }
    if !subjects_in(&core, cx, "trash").await?.iter().any(|s| s == "Thrown away") {
        return Err("the discarded conversation is not in the Trash".into());
    }
    let pressed = this.update_in(cx, |app, window, cx| app.press_newest_toast_action(window, cx)).map_err(gone)?;
    if pressed.as_deref() != Some("撤销") {
        return Err(format!("the toast's button was {pressed:?}, not 撤销"));
    }
    let started = Instant::now();
    while drafts_titled(&core, cx, "Thrown away").await?.len() != 1 {
        if started.elapsed() > Duration::from_secs(10) {
            return Err("撤销 did not bring the draft back to Drafts".into());
        }
        pause(cx, 50).await;
    }
    println!("[compose-e2e] 撤销 brought the discarded draft back");
    checkpoint(cx, "saved-and-discarded").await?;

    // The restored draft has the same discard shortcut in the menu and toolbar.
    update(cx, &mut |app, _, cx| app.select_folder("drafts", None, cx))?;
    wait_until(cx, "the restored draft in the list", 10, |cx| {
        this.update(cx, |app, _| app.list_settled() && app.mailbox.threads.iter().any(|t| t.subject == "Thrown away")).map_err(gone)
    }).await?;
    let shortcut = this.update(cx, |app, _| {
        use super::super::menu::{Entry, Hint};
        let thread = app.mailbox.threads.iter().find(|t| t.subject == "Thrown away")?;
        app.thread_menu_entries(vec![thread.id.clone()]).into_iter().find_map(|entry| match entry {
            Entry::Item(item) if item.label == "舍弃草稿" => match item.hint {
                Some(Hint::Key(key)) => Some(key),
                _ => None,
            },
            _ => None,
        })
    }).map_err(gone)?;
    if shortcut.as_deref() != Some(super::super::batch_bar::DELETE_KEY) {
        return Err(format!("unexpected discard shortcut {shortcut:?}"));
    }
    // A restored draft can be discarded again, then permanently removed from the Trash.
    let thrown = core.discard_drafts(&[], Some(&discarded_id)).map_err(|e| e.message().to_owned())?;
    update(cx, &mut |app, _, cx| app.select_folder("trash", None, cx))?;
    wait_until(cx, "the discarded draft in the Trash", 10, |cx| {
        this.update(cx, |app, _| app.list_settled() && app.mailbox.threads.iter().any(|t| t.subject == "Thrown away")).map_err(gone)
    }).await?;
    update(cx, &mut |app, window, cx| app.confirm_purge(&thrown.trashed_threads, Some(&discarded_id), window, cx))?;
    let asked = this.update(cx, |app, _| app.confirm.as_ref().is_some_and(|state| state.accept == "彻底舍弃")).map_err(gone)?;
    if !asked || stored(&core, cx, &discarded_id).await?.is_none() {
        return Err("the draft should still exist until permanent discard is confirmed".into());
    }
    update(cx, &mut |app, window, cx| app.finish_confirm(true, window, cx))?;
    wait_until(cx, "permanent discard", 10, |cx| {
        this.update(cx, |app, _| app.toast_titles().iter().any(|t| t == "已彻底舍弃")).map_err(gone)
    }).await?;
    if stored(&core, cx, &discarded_id).await?.is_some() || subjects_in(&core, cx, "trash").await?.iter().any(|s| s == "Thrown away") {
        return Err("permanent discard left the draft in the mailbox".into());
    }

    wait_until(cx, "the discarded draft leaves the list", 10, |cx| {
        this.update(cx, |app, _| app.list_settled() && !app.mailbox.threads.iter().any(|t| t.subject == "Thrown away")).map_err(gone)
    }).await?;
    update(cx, &mut |app, _, cx| app.select_folder("inbox", None, cx))?;

    // 9. 仅收信: the same mailbox added again, receiving only. A window sending from it can't send.
    let receive_only = core
        .add_password_account(AddPasswordAccountRequest {
            provider: ProviderKind::CustomImap,
            email: USER.into(),
            display_name: Some("Inbox only".into()),
            password: PASSWORD.into(),
            color: None,
            server_config: ServerConfig {
                imap_host: "127.0.0.1".into(),
                imap_port: ports[0],
                imap_tls: true,
                pop3: None,
                receive_only: true,
                smtp_host: String::new(),
                smtp_port: 0,
                smtp_tls: String::new(),
                needs_imap_id: false,
                oauth_client_id: None,
                login_name: None,
            },
        })
        .await
        .map_err(|e| e.message().to_owned())?;
    if !receive_only.server_config.receive_only {
        return Err("the 仅收信 account was stored as one that sends".into());
    }
    let receive_only = receive_only.id;
    update(cx, &mut |_, _, cx| WaftApp::forget_compose_accounts(cx))?;
    let before = windows(cx)?;
    let from = receive_only.clone();
    update(cx, &mut |app, window, cx| {
        let partial = ComposePartial { account_id: Some(from.clone()), ..Default::default() };
        app.open_compose(partial, None, window, cx);
    })?;
    let w = new_window(cx, &before, "a window sending from the 仅收信 account").await?;
    let shortcut = if cfg!(target_os = "macos") { "cmd-enter" } else { "ctrl-enter" };
    core.import_contacts_csv("Name,E-mail Address\n林晓雨,rain@example.test\n林晓月,moon@example.test\n")
        .map_err(|e| e.message().to_owned())?;
    if core.suggest_contacts("林晓").map_err(|e| e.message().to_owned())?.len() != 2 {
        return Err("the address book did not return both imported contacts".into());
    }
    with(cx, w, |view, window, cx| view.type_contact(true, window, cx))?;
    press(cx, w, "enter")?;
    press(cx, w, shortcut)?;
    if !with(cx, w, |view, _, cx| view.contact_ime_active(cx))? {
        return Err("Enter committed an unfinished contact or tried to send during composition".into());
    }
    with(cx, w, |view, window, cx| view.type_contact(false, window, cx))?;
    wait_until(cx, "the two Chinese contact suggestions appeared", 10, |cx| {
        with(cx, w, |view, _, cx| view.contact_choices(cx).len() == 2)
    }).await?;
    let choices = with(cx, w, |view, _, cx| view.contact_choices(cx))?;
    // Up from the first row and Down from the last clamp at the ends. Start with Up to
    // select the last, then exercise both directions before committing the selection.
    for key in ["up", "up", "down", "enter"] {
        press(cx, w, key)?;
    }
    let selected = with(cx, w, |view, _, cx| view.current_request(cx).to)?;
    if selected != [choices[1].clone()] {
        return Err(format!("To after navigating {choices:?}: {selected:?}"));
    }
    with(cx, w, |view, _, cx| view.paste_addresses(cx))?;
    let pasted = with(cx, w, |view, _, cx| view.current_request(cx).to)?;
    if pasted != [choices[1].as_str(), "kim@example.test", "ops@example.test"] {
        return Err(format!("To after pasting a list over a selection: {pasted:?}"));
    }
    with(cx, w, |view, window, cx| {
        view.remove_to(2, window, cx);
        view.remove_to(0, window, cx);
    })?;
    println!("[compose-e2e] contact composition, keyboard choice and address-list paste passed");
    #[cfg(all(target_os = "macos", feature = "e2e-drivers"))]
    match std::env::var("WAFT_COMPOSE_APPKIT_IME").as_deref() {
        Ok("1") => appkit_input(cx, w, false).await?,
        Ok("pinyin") => appkit_input(cx, w, true).await?,
        Ok(_) => return Err("WAFT_COMPOSE_APPKIT_IME must be 1 or pinyin".into()),
        Err(_) => {}
    }
    let state = with(cx, w, |view, window, cx| {
        view.type_message(&[], "Dropped documents", "<p>Three documents.</p>", window, cx);
        (view.sender_id().to_owned(), view.receive_only(), view.send_disabled())
    })?;
    if state != (receive_only.clone(), true, true) {
        return Err(format!("the 仅收信 account's window: (sender, 仅收信, 发送 disabled) {state:?}"));
    }
    with(cx, w, |view, window, cx| view.focus_subject(window, cx))?;
    pause(cx, 150).await;
    let (select, cut, undo) = if cfg!(target_os = "macos") { ("cmd-a", "cmd-x", "cmd-z") } else { ("ctrl-a", "ctrl-x", "ctrl-z") };
    let clipboard = cx.update(|_, cx| cx.read_from_clipboard()).map_err(gone)?;
    press(cx, w, select)?;
    press(cx, w, cut)?;
    let empty = with(cx, w, |view, _, cx| view.current_request(cx).subject.is_empty())?;
    press(cx, w, undo)?;
    let restored = with(cx, w, |view, _, cx| view.current_request(cx).subject == "Dropped documents")?;
    cx.update(|_, cx| cx.write_to_clipboard(clipboard.unwrap_or_else(|| gpui::ClipboardItem::new_string(String::new())))).map_err(gone)?;
    if !empty || !restored {
        return Err("cut and undo did not restore the draft subject".into());
    }
    // Undo restores the selection. Collapse it before starting a fresh IME candidate.
    press(cx, w, "right")?;
    // A shortcut while an input method is composing must not even attempt delivery.
    with(cx, w, |view, window, cx| view.mark_subject_candidate(true, window, cx))?;
    press(cx, w, shortcut)?;
    let attempted = with(cx, w, |view, window, cx| {
        view.mark_subject_candidate(false, window, cx);
        view.confirm_title().is_some()
    })?;
    if attempted {
        return Err("the subject's marked text did not keep Enter from sending".into());
    }
    // The same shortcut must work once the marked text is gone, both here and in the body.
    probe::start();
    for way in ["发送", "the shortcut in the subject", "the shortcut in the body"] {
        match way {
            "发送" => with(cx, w, |view, window, cx| view.press_send(window, cx))?,
            "the shortcut in the subject" => {
                with(cx, w, |view, window, cx| view.focus_subject(window, cx))?;
                pause(cx, 150).await;
                press(cx, w, shortcut)?;
            }
            _ => {
                with(cx, w, |view, window, cx| view.focus_body(window, cx))?;
                pause(cx, 150).await;
                press(cx, w, shortcut)?;
            }
        }
        pause(cx, 200).await;
        let (title, reason, busy) = with(cx, w, |view, _, _| (view.confirm_title(), view.confirm_reason(), view.is_checking() || view.is_submitting()))?;
        if title.as_deref() != Some("这个邮箱还没有开启发信") || !reason.as_ref().is_some_and(|r| r.contains(USER) && r.contains("换一个邮箱")) || busy {
            return Err(format!("{way} from the 仅收信 account asked {title:?} {reason:?}, still sending {busy}"));
        }
        // Its two buttons are the same size, and stay so while Tab moves between them.
        let sizes = || ["confirm-cancel", "confirm-accept"].map(|id| probe::last(id).map(|b| (b.size.width, b.size.height)));
        let first = sizes();
        press(cx, w, "tab")?;
        pause(cx, 200).await;
        if first[0].is_none() || first[0] != first[1] || sizes() != first {
            return Err(format!("the question's buttons (cancel, accept) are {first:?}, after Tab {:?}", sizes()));
        }
        with(cx, w, |view, window, cx| view.answer_confirm(false, window, cx))?;
    }
    println!("[compose-e2e] the question's two buttons are the same size");
    if !drafts_titled(&core, cx, "Dropped documents").await?.iter().all(|d| d.local_state.is_none()) {
        return Err("the refused send went on to the outbox".into());
    }
    let before_switch = with(cx, w, |view, _, cx| view.current_request(cx))?;
    wait_stored(&core, cx, &before_switch).await?;
    checkpoint(cx, "receive-only").await?;
    sending_turned_on(this, w, &receive_only, ports[1], cx).await?;
    // A new mail takes the account that can send, whichever mailbox is shown.
    for shown in [None, Some(receive_only.clone())] {
        let before = windows(cx)?;
        update(cx, &mut |app, window, cx| {
            app.sidebar.active_account = shown.clone();
            app.open_compose(ComposePartial::default(), None, window, cx);
            app.sidebar.active_account = None;
        })?;
        let new = new_window(cx, &before, "a new mail").await?;
        let sender = with(cx, new, |view, _, _| (view.sender_id().to_owned(), view.send_disabled()))?;
        if sender != (account_id.clone(), false) {
            return Err(format!("a new mail with {shown:?} shown is written from (sender, 发送 disabled) {sender:?}"));
        }
        with(cx, new, |view, window, cx| view.press_discard(window, cx))?;
        wait_until(cx, "the empty new mail closed", 10, |cx| Ok(!windows(cx)?.contains(&new))).await?;
    }
    println!("[compose-e2e] a new mail is written from the account that can send");
    // The picker: its focus starts on the account that can send and stays there (the 仅收信
    // one is disabled); Enter picks it, and 发送 is enabled.
    with(cx, w, |view, window, cx| view.open_from_picker(window, cx))?;
    pause(cx, 300).await;
    let mut seen = vec![with(cx, w, |view, _, _| view.from_picker_focus())?];
    for key in ["tab", "tab", "shift-tab"] {
        press(cx, w, key)?;
        seen.push(with(cx, w, |view, _, _| view.from_picker_focus())?);
    }
    if seen.iter().any(|focus| focus.as_deref() != Some(account_id.as_str())) {
        return Err(format!("the From picker's focus went to {seen:?}, not only {account_id}"));
    }
    press(cx, w, "enter")?;
    let state = with(cx, w, |view, _, _| (view.sender_id().to_owned(), view.receive_only(), view.send_disabled()))?;
    if state != (account_id.clone(), false, false) {
        return Err(format!("Enter in the From picker left (sender, 仅收信, 发送 disabled) {state:?}"));
    }
    println!("[compose-e2e] the From picker passed the 仅收信 account by");

    // 10. Documents: one pasted as the Finder copies it (its path, and its name as text), two
    // dropped on the To field and on the body. All three attached, none of it in the text.
    let (brief, plan, table) = (test_file(&core, "brief.pdf"), test_file(&core, "plan.docx"), test_file(&core, "table.xlsx"));
    let typed = with(cx, w, |view, _, cx| view.current_request(cx))?;
    if typed.draft_id != before_switch.draft_id || typed.account_id != account_id || before_switch.account_id != receive_only {
        return Err("switching senders lost the draft identity or kept the old account".into());
    }
    wait_stored(&core, cx, &typed).await?;
    with(cx, w, |view, window, cx| {
        let item = ClipboardItem {
            entries: vec![
                ClipboardEntry::ExternalPaths(ExternalPaths(vec![brief.clone()].into())),
                ClipboardEntry::String(ClipboardString::new("brief.pdf".into())),
            ],
        };
        view.body_editor().update(cx, |editor, cx| editor.paste_item(&item, window, cx));
    })?;
    wait_until(cx, "the pasted document was attached", 20, |cx| {
        with(cx, w, |view, _, _| view.files_being_read() == 0 && view.attachment_list().len() == 1)
    })
    .await?;
    let [on_to, on_body] = with(cx, w, |view, _, cx| view.drop_points(cx))?.ok_or("the To field and the body are not drawn")?;
    drop_files(cx, w, on_to, vec![plan.clone()])?;
    pause(cx, 100).await;
    drop_files(cx, w, on_body, vec![table.clone()])?;
    wait_until(cx, "the dropped documents were attached", 20, |cx| {
        with(cx, w, |view, _, _| view.files_being_read() == 0 && view.attachment_list().len() == 3)
    })
    .await?;
    let (attached, now) = with(cx, w, |view, _, cx| {
        let files: Vec<(String, String)> = view.attachment_list().iter().map(|a| (a.filename.clone(), a.mime_type.clone())).collect();
        (files, view.current_request(cx))
    })?;
    let names: Vec<&str> = attached.iter().map(|(n, _)| n.as_str()).collect();
    if names != ["brief.pdf", "plan.docx", "table.xlsx"] || attached[0].1 != "application/pdf" {
        return Err(format!("pasted and dropped: {attached:?}"));
    }
    if (&now.to, &now.cc, &now.subject, &now.html_body, &now.text_body) != (&typed.to, &typed.cc, &typed.subject, &typed.html_body, &typed.text_body) {
        return Err(format!("pasting or dropping changed the text: {:?} {:?} {:?}", now.to, now.subject, now.html_body));
    }
    // Text that starts with an empty line (#137: the app went down): pasted into an empty body,
    // in the middle of a line and over a selection, in this window.
    for (text, keys) in [("\n\nFirst\nSecond", &[][..]), ("\nThird", &["left"][..]), ("\r\n\r\nFourth\r\n", &["shift-left", "shift-left"][..])] {
        with(cx, w, |view, window, cx| view.focus_body(window, cx))?;
        for key in keys {
            press(cx, w, key)?;
        }
        with(cx, w, |view, window, cx| {
            let item = ClipboardItem::new_string(text.to_owned());
            view.body_editor().update(cx, |editor, cx| editor.paste_item(&item, window, cx));
        })?;
        pause(cx, 100).await;
        let body = with(cx, w, |view, _, cx| view.current_request(cx).text_body)?;
        if !text.split_whitespace().all(|word| body.contains(word)) {
            return Err(format!("after pasting {text:?}: {body:?}"));
        }
    }
    println!("[compose-e2e] text starting with an empty line was pasted");
    // An asynchronous draft edit while the missing-subject confirmation is on screen
    // must invalidate it. The server still sees one delivery with the original documents.
    let stopped = with(cx, w, |view, window, cx| {
        view.type_message(&[], "", "<p>Three documents.</p>", window, cx);
        view.press_send(window, cx);
        if view.confirm_title().is_none() {
            return false;
        }
        view.set_body("<p>Changed during confirmation.</p>", window, cx);
        view.answer_confirm(true, window, cx);
        !view.is_submitting() && view.toast_list().iter().any(|t| t == "草稿已更改，请核对后重新发送。")
    })?;
    if !stopped {
        return Err("the stale confirmation did not stop a changed draft".into());
    }
    with(cx, w, |view, window, cx| view.type_message(&[], "Dropped documents", "<p>Three documents.</p>", window, cx))?;
    send(cx, w).await?;
    wait_delivery(&core, cx, "Dropped documents", "sent").await?;
    checkpoint(cx, "documents").await?;
    Ok(())
}

/// A key pressed in the compose window, to whatever has the focus.
fn press(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, key: &'static str) -> Step<()> {
    let stroke = Keystroke::parse(key).map_err(|e| format!("{key}: {e:?}"))?;
    // The window itself, not its view: the key's listeners update the view.
    gpui::AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
        window.dispatch_keystroke(stroke, cx);
    })
    .map_err(gone)
}

/// WAFT_COMPOSE_APPKIT_IME=1 scripts/e2e.sh compose_e2e -- --nocapture
/// Runs in a foreground session on the receive-only test account. Calls AppKit outside
/// GPUI updates since the platform immediately calls the focused input handler back.
#[cfg(all(target_os = "macos", feature = "e2e-drivers"))]
async fn appkit_input(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, live: bool) -> Step<()> {
    unsafe extern "C" {
        fn waft_compose_ime_step(expected: usize, step: i32, live: i32) -> *const std::ffi::c_char;
    }
    if !with(cx, handle, |view, _, _| view.receive_only())? {
        return Err("AppKit input test requires the receive-only test account".into());
    }
    for field in ["To", "Subject", "Body"] {
        // The real IME chooses a word according to the user's dictionary. Never put it
        // into the address list, which is also used for the next SMTP assertion.
        if live && field == "To" {
            continue;
        }
        let expected = with(cx, handle, |view, window, cx| {
            match field {
                "Subject" => view.focus_subject(window, cx),
                "Body" => view.focus_body(window, cx),
                _ => {}
            }
            crate::system::window::native_view(window)
        })?;
        pause(cx, 180).await;
        let steps = if live { 7 } else { 3 };
        for step in 0..steps {
            // The bridge checks the pointer against the app's own first responder.
            // Its errors are static strings. A stale handle cannot redirect the test.
            let error = unsafe { waft_compose_ime_step(expected, step, i32::from(live)) };
            if !error.is_null() {
                let reason = unsafe { std::ffi::CStr::from_ptr(error) }.to_string_lossy();
                return Err(format!("AppKit {field} step {step}: {reason}"));
            }
            pause(cx, if live && matches!(step, 4 | 5) { 350 } else { 90 }).await;
            let valid = with(cx, handle, |view, _, cx| {
                let draft = view.current_request(cx);
                let text = match field {
                    "Subject" => draft.subject,
                    "Body" => draft.text_body,
                    _ => draft.to.last().cloned().unwrap_or_default(),
                };
                let input_ok = if live {
                    // Never log candidate text. The user's first suggestion may differ.
                    step < 6 || (!text.is_empty() && text.chars().all(|c| ('一'..='鿿').contains(&c)))
                } else {
                    text == if step < 2 { "林xiao" } else { "林晓" }
                };
                input_ok && !view.is_checking() && !view.is_submitting() && view.toast_list().is_empty()
            })?;
            if !valid {
                return Err(format!("AppKit {field} step {step}: draft or send state changed unexpectedly"));
            }
        }
        if field == "To" {
            wait_until(cx, "AppKit committed the contact name and both suggestions opened", 10, |cx| {
                with(cx, handle, |view, _, cx| view.contact_choices(cx).len() == 2)
            }).await?;
            press(cx, handle, "up")?;
            press(cx, handle, "enter")?;
            with(cx, handle, |view, window, cx| view.remove_to(1, window, cx))?;
        }
        if live {
            println!("[compose-e2e] Apple Pinyin {field}: live marked text, candidate anchor, Space and Chinese commit passed");
        } else {
            println!("[compose-e2e] AppKit {field}: context, marked text, anchor, Command-Return guard and Chinese commit passed");
        }
    }
    Ok(())
}

/// Files dragged from the Finder or Explorer and dropped at `position`, as the platform
/// reports it (entered, moved, dropped, left, ended).
fn drop_files(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, position: Point<Pixels>, paths: Vec<PathBuf>) -> Step<()> {
    gpui::AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
        let paths = ExternalPaths(paths.into());
        for event in [
            FileDropEvent::Entered { position, paths },
            FileDropEvent::Pending { position },
            FileDropEvent::Submit { position },
            FileDropEvent::Exited,
            FileDropEvent::Ended,
        ] {
            window.dispatch_event(event.to_platform_input(), cx);
        }
    })
    .map_err(gone)
}
