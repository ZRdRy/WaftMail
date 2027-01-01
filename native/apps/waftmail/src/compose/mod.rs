//! The compose window (new mail, reply, reply-all, forward): `src/components/ComposeWindow.tsx`,
//! the store code that opens it (`openCompose`, `openReply` in `useWaftmailStore.ts`) and the
//! backend's window handling (`src-tauri/src/compose_window.rs`).
//!
//! Each message being written has its own window, 720×640 (at least 520×420), placed over the
//! main window and cascaded 26px per open window; opening a draft that already has a window
//! brings that window forward. Drafts are saved as the app saves them: through the app's own
//! `persist_draft` (via `waftmail-core`) with `--data-dir`, or in memory in sample mode, on a
//! thread of their own and in order (store.rs). With the mail code running, Send queues the
//! message as the app does (`queue_delivery`, then 撤销发送 in the main window); in sample mode
//! the checks before sending run, then the window says nothing can be sent.

use std::rc::Rc;

use gpui::{actions, point, px, size, App, AppContext, Bounds, Context, Global, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions};
use waftmail_core::models::{ComposeAttachment, ComposeRequest};

use crate::i18n::Lang;

mod checks;
pub(crate) mod exact;
pub(crate) mod input;
mod pack;
mod purify;
mod quote_view;
pub(crate) mod reply;
mod store;
mod toast;
pub(crate) mod tooltip;
mod window;

#[cfg(test)]
mod tests;

pub use pack::Format as SendFormat;
pub use reply::{QuotedReply, ReplyMode};
pub use window::ComposeWindow;
pub(crate) use window::{demo_partial, domain_icon, forget_templates, mailbox_icon, template_names};

// The main window's shortcuts that open a compose window (useHotkeys.ts): ⌘N and C write a new
// message; R, ⇧R and F reply, reply to all and forward the open conversation.
actions!(compose, [NewMail, ReplyMail, ReplyAllMail, ForwardMail]);

pub const WIDTH: f32 = 720.;
pub const HEIGHT: f32 = 640.;
pub const MIN_WIDTH: f32 = 520.;
pub const MIN_HEIGHT: f32 = 420.;
const CASCADE: f32 = 26.;

/// `ComposeDraft["mode"]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposeMode {
    New,
    Reply,
    ReplyAll,
    Forward,
}

impl ComposeMode {
    pub fn is_reply(self) -> bool {
        matches!(self, ComposeMode::Reply | ComposeMode::ReplyAll)
    }
}

impl From<ReplyMode> for ComposeMode {
    fn from(mode: ReplyMode) -> Self {
        match mode {
            ReplyMode::Reply => ComposeMode::Reply,
            ReplyMode::ReplyAll => ComposeMode::ReplyAll,
            ReplyMode::Forward => ComposeMode::Forward,
        }
    }
}

/// `composeWindowTitle`.
pub fn compose_window_title(mode: ComposeMode, lang: Lang) -> String {
    lang.t(match mode {
        ComposeMode::Forward => "转发邮件",
        ComposeMode::New => "新邮件",
        _ => "回复邮件",
    })
}

/// `ComposeDraft`: what a compose window opens with.
#[derive(Clone, Debug)]
pub struct ComposeDraft {
    pub attachments: Vec<ComposeAttachment>,
    pub mode: ComposeMode,
    pub reply_notice: Option<String>,
    pub account_id: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub html_body: String,
    pub quoted_reply: Option<QuotedReply>,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub thread_id: Option<String>,
    pub draft_id: String,
    pub start_at_end: bool,
    /// The request an AI-written reply came from (`aiReply`), so it can be written again.
    pub ai_reply: Option<waftmail_core::models::AiReplyRequest>,
}

/// `Partial<ComposeDraft>`, as `openCompose` takes it.
#[derive(Clone, Debug, Default)]
pub struct ComposePartial {
    pub attachments: Option<Vec<ComposeAttachment>>,
    pub mode: Option<ComposeMode>,
    pub reply_notice: Option<String>,
    pub account_id: Option<String>,
    pub to: Option<Vec<String>>,
    pub cc: Option<Vec<String>>,
    pub bcc: Option<Vec<String>>,
    pub subject: Option<String>,
    pub html_body: Option<String>,
    pub quoted_reply: Option<QuotedReply>,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub thread_id: Option<String>,
    pub draft_id: Option<String>,
    pub start_at_end: bool,
    pub ai_reply: Option<waftmail_core::models::AiReplyRequest>,
}

impl ComposePartial {
    /// `{ ...replyFields(original, mode, own), attachments }`.
    pub fn from_reply(fields: reply::ReplyFields, attachments: Vec<ComposeAttachment>) -> Self {
        ComposePartial {
            attachments: Some(attachments),
            mode: Some(fields.mode.into()),
            // `replyNotice: ""` is falsy: no notice line.
            reply_notice: Some(fields.reply_notice).filter(|n| !n.is_empty()),
            account_id: Some(fields.account_id),
            to: Some(fields.to),
            cc: Some(fields.cc),
            bcc: None,
            subject: Some(fields.subject),
            html_body: Some(fields.html_body),
            quoted_reply: fields.quoted_reply,
            in_reply_to: fields.in_reply_to,
            references: fields.references,
            thread_id: Some(fields.thread_id),
            draft_id: None,
            start_at_end: false,
            ai_reply: None,
        }
    }

    /// A saved draft opened again (`openCompose(saved)` with the stored `ComposeRequest`).
    pub fn from_request(req: ComposeRequest) -> Self {
        ComposePartial {
            attachments: Some(req.attachments),
            mode: None,
            reply_notice: None,
            account_id: Some(req.account_id),
            to: Some(req.to),
            cc: Some(req.cc),
            bcc: Some(req.bcc),
            subject: Some(req.subject),
            html_body: Some(req.html_body),
            quoted_reply: None,
            in_reply_to: req.in_reply_to,
            references: req.references,
            thread_id: req.thread_id,
            draft_id: req.draft_id,
            start_at_end: true,
            ai_reply: None,
        }
    }
}

/// An account as the compose window shows and uses it.
#[derive(Clone, Debug, Default)]
pub struct ComposeAccount {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub provider: String,
    pub color: String,
    pub signature: String,
    /// 仅收信 (`serverConfig.receiveOnly`): the account has no outgoing server, so it can't send.
    pub receive_only: bool,
    /// When it was added here (`createdAt`).
    pub created_at: i64,
}

/// The account a new mail is written from when nothing names one: the mailbox shown, else the
/// user's own that was added first, else the first sample. Putting the mailboxes in another order
/// doesn't change it. A 仅收信 mailbox is passed over while another one can send.
fn default_sender<'a>(accounts: &'a [ComposeAccount], active_account: Option<&'a str>) -> Option<&'a str> {
    let own = |a: &&ComposeAccount| a.provider != "demo";
    let sends = |id: &str| accounts.iter().any(|a| a.id == id && !a.receive_only);
    let added = |a: &&ComposeAccount| a.created_at;
    active_account
        .filter(|id| sends(id))
        .or_else(|| accounts.iter().filter(own).filter(|a| !a.receive_only).min_by_key(added).map(|a| a.id.as_str()))
        .or(active_account)
        .or_else(|| accounts.iter().filter(own).min_by_key(added).or(accounts.iter().min_by_key(added)).map(|a| a.id.as_str()))
}

/// `openCompose(partial)`: the draft a new compose window gets.
pub fn open_compose_draft(partial: ComposePartial, accounts: &[ComposeAccount], active_account: Option<&str>) -> ComposeDraft {
    let default_account = partial
        .account_id
        .clone()
        .filter(|id| !id.is_empty())
        .or_else(|| default_sender(accounts, active_account).map(str::to_owned))
        .unwrap_or_default();
    let signature = accounts.iter().find(|a| a.id == default_account).map(|a| a.signature.as_str()).unwrap_or("");
    let sig_html = reply::signature_html(signature);
    let mode = partial.mode.unwrap_or(if partial.in_reply_to.is_some() { ComposeMode::Reply } else { ComposeMode::New });
    let new_reply = mode.is_reply() && partial.draft_id.is_none();
    let html_body = if new_reply {
        partial.html_body.clone().unwrap_or_default() + &sig_html
    } else {
        partial.html_body.clone().unwrap_or(sig_html)
    };
    ComposeDraft {
        attachments: partial.attachments.unwrap_or_default(),
        mode,
        reply_notice: partial.reply_notice,
        account_id: default_account,
        to: partial.to.unwrap_or_default(),
        cc: partial.cc.unwrap_or_default(),
        bcc: partial.bcc.unwrap_or_default(),
        subject: partial.subject.unwrap_or_default(),
        html_body,
        quoted_reply: partial.quoted_reply,
        in_reply_to: partial.in_reply_to,
        references: partial.references,
        thread_id: partial.thread_id,
        draft_id: partial.draft_id.unwrap_or_else(|| format!("draft:{}", uuid::Uuid::new_v4())),
        start_at_end: partial.start_at_end,
        ai_reply: partial.ai_reply,
    }
}

pub use store::{Discarded, DraftStore, MemoryDrafts};

/// How a compose window ended, for the main window (`ComposeFinished`).
#[derive(Clone, Debug)]
pub enum Finished {
    /// 存草稿: saved, the window closed (the main window says so).
    Saved,
    /// 舍弃: the main window removes the draft and offers the undo.
    Discarded(String),
    /// The window closed with its draft saved, or a draft changed: lists may need reloading.
    Changed,
    /// 发送: the message is in the outbox (`queue_delivery`); the main window offers 撤销发送
    /// until it goes out.
    Queued(Queued),
}

/// Set by the app's end-to-end run against loopback mail servers (`--demo mail-e2e`,
/// app/mail.rs): only then do the compose demo parts that press Send queue the message.
pub(crate) static LOOPBACK_SEND_RUN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A message put in the outbox (`ComposeFinished` "queued").
#[derive(Clone, Debug)]
pub struct Queued {
    /// The draft that holds it, for `undo_scheduled_delivery`.
    pub delivery_id: String,
    /// When it goes out, in milliseconds since the epoch.
    pub send_at: i64,
    pub is_reply: bool,
    pub thread_id: Option<String>,
}

/// What every compose window shares with the main window.
#[derive(Clone)]
pub struct ComposeEnv {
    pub lang: Lang,
    pub accounts: Vec<ComposeAccount>,
    pub store: DraftStore,
    pub on_finished: Rc<dyn Fn(Finished, &mut App)>,
    /// 去开启发信: opens Settings on the servers of an account that only receives. Given the
    /// account and the window that asks.
    pub enable_sending: Rc<dyn Fn(String, gpui::AnyWindowHandle, &mut App)>,
    /// Opens a startup demo in the new window (`--demo compose…`), for screenshots.
    pub demo: Option<String>,
    /// `decision_check_draft(subject, text)`: how likely the decision model finds it that the
    /// draft speaks of an attachment, or `None` (off, or no answer in time). `None` here when
    /// this build has no decision model; Send then goes on with the keyword check alone, as
    /// the app does when the model is off.
    pub decision_check: Option<DecisionCheck>,
}

/// See [`ComposeEnv::decision_check`].
pub type DecisionCheck = Rc<dyn Fn(String, String) -> futures::future::LocalBoxFuture<'static, Option<f64>>>;

/// Answers for the questions a run against loopback servers can't click (the
/// `window.confirm` before editing a draft whose delivery is unknown): taken in order while
/// any are left, instead of asking. Only the end-to-end runs put answers here.
pub(crate) static SCRIPTED_ANSWERS: std::sync::Mutex<std::collections::VecDeque<bool>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

/// The next scripted answer, if a run left one (see [`SCRIPTED_ANSWERS`]).
pub(crate) fn scripted_answer() -> Option<bool> {
    SCRIPTED_ANSWERS.lock().ok()?.pop_front()
}

/// The open compose windows by draft id (`ComposeWindows` in compose_window.rs).
#[derive(Default)]
struct ComposeWindows {
    open: Vec<(String, WindowHandle<ComposeWindow>)>,
    /// Draft ids whose windows are being opened.
    pending: Vec<String>,
}

impl Global for ComposeWindows {}

/// `open_compose_window`: a window for `draft`, or the one already editing it brought forward.
/// `main` is the main window's frame and screen; the new window is centred over it, on that
/// screen.
/// `then` runs in the new window once it is open.
pub fn open_window(
    draft: ComposeDraft,
    env: Rc<ComposeEnv>,
    main: Option<crate::system::window::Placement>,
    then: impl FnOnce(&mut ComposeWindow, &mut Window, &mut Context<ComposeWindow>) + 'static,
    cx: &mut App,
) {
    if !cx.has_global::<ComposeWindows>() {
        cx.set_global(ComposeWindows::default());
    }
    // Forget windows that are gone.
    let live: Vec<_> = cx.windows().into_iter().map(|w| w.window_id()).collect();
    cx.global_mut::<ComposeWindows>().open.retain(|(_, h)| live.contains(&h.window_id()));
    let existing = cx.global::<ComposeWindows>().open.iter().find(|(id, _)| *id == draft.draft_id).map(|(_, h)| *h);
    if let Some(handle) = existing {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }
    // Windows still being opened count too (the app keeps their drafts from the start).
    let windows = cx.global::<ComposeWindows>();
    let cascade = ((windows.open.len() + windows.pending.len()) % 8) as f32 * CASCADE;
    // `--demo compose…+min`: the smallest the window can be, for screenshots.
    let smallest = env.demo.as_deref().is_some_and(|d| d.split('+').any(|p| p == "min"));
    let window_size = if smallest { size(px(MIN_WIDTH), px(MIN_HEIGHT)) } else { size(px(WIDTH), px(HEIGHT)) };
    let display_id = main.and_then(|m| m.display);
    let bounds = match main.map(|m| m.bounds.get_bounds()) {
        Some(m) => Bounds::new(
            point(
                m.origin.x + px(((f32::from(m.size.width) - WIDTH) / 2.).max(24.) + cascade),
                m.origin.y + px(((f32::from(m.size.height) - HEIGHT) / 2.).max(36.) + cascade),
            ),
            window_size,
        ),
        None => Bounds::centered(None, window_size, cx),
    };
    let title = if draft.subject.trim().is_empty() {
        compose_window_title(draft.mode, env.lang)
    } else {
        draft.subject.trim().to_owned()
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        // The main window's screen: GPUI would put the frame on the main screen.
        display_id,
        // The system's own title bar on Windows and Linux, as for the main window (main.rs).
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(16.), px(20.))),
        }),
        window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
        app_id: Some(crate::identity::IDENTIFIER.into()),
        ..Default::default()
    };
    let draft_id = draft.draft_id.clone();
    // Opening is asynchronous: a second request for the same draft meanwhile does nothing.
    if cx.global::<ComposeWindows>().pending.contains(&draft_id) {
        return;
    }
    cx.global_mut::<ComposeWindows>().pending.push(draft_id.clone());
    // The local Agent bridge never rewrites a draft a compose window is editing (`is_editing`
    // in the desktop's compose_window.rs): it counts as edited from now until the window is gone.
    let editing = match &env.store {
        DraftStore::Core(core) => Some(core.editing_draft(&draft_id)),
        DraftStore::Memory(_) => None,
    };
    let opening = cx.open_window(options, move |window, cx| cx.new(|cx| ComposeWindow::new(draft, env, window, cx)));
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            cx.global_mut::<ComposeWindows>().pending.retain(|id| *id != draft_id);
            match opened {
                Ok(handle) => {
                    cx.global_mut::<ComposeWindows>().open.push((draft_id, handle));
                    if let (Some(editing), Ok(view)) = (editing, handle.entity(&*cx)) {
                        cx.observe_release(&view, move |_, _| drop(editing)).detach();
                    }
                    let _ = handle.update(cx, |view, window, cx| {
                        window.activate_window();
                        then(view, window, cx);
                    });
                }
                Err(e) => eprintln!("[waftmail-native] 无法打开写信窗口: {e:#}"),
            }
        })
    })
    .detach();
}

/// The compose windows still open, oldest first.
pub(crate) fn open_windows(cx: &App) -> Vec<WindowHandle<ComposeWindow>> {
    let live: Vec<_> = cx.windows().into_iter().map(|w| w.window_id()).collect();
    cx.try_global::<ComposeWindows>()
        .map(|w| w.open.iter().map(|(_, h)| *h).filter(|h| live.contains(&h.window_id())).collect())
        .unwrap_or_default()
}

/// `closeComposeWindows`: asks every compose window to close the way the user would (each
/// saves its draft first). True once all of them are gone, false if one is still open after
/// six seconds (a file still being read, or a save that failed). The app does this before
/// installing an update.
pub fn close_all_windows(cx: &mut App) -> gpui::Task<bool> {
    for handle in open_windows(cx) {
        let _ = handle.update(cx, |view, window, cx| view.close(window, cx));
    }
    cx.spawn(async move |cx| {
        for _ in 0..40 {
            if cx.update(|cx| open_windows(cx).is_empty()) {
                return true;
            }
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
        }
        false
    })
}
