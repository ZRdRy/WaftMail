//! The compose window (new mail, reply, reply-all, forward): `src/components/ComposeWindow.tsx`,
//! the store code that opens it (`openCompose`, `openReply` in `useWaftmailStore.ts`) and the
//! backend's window handling (`src-tauri/src/compose_window.rs`).
//!
//! Each message being written has its own window, 720×640 (at least 520×420), placed over the
//! main window and cascaded 26px per open window; opening a draft that already has a window
//! brings that window forward. Drafts are saved as the app saves them: through the app's own
//! `persist_draft` (via `waftmail-core`) with `--data-dir`, or in memory in sample mode.
//! Sending is not available in this build: the checks before sending run, then the window
//! says so and nothing is sent.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{actions, point, px, size, App, AppContext, Bounds, Global, Pixels, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions};
use waftmail_core::models::{ComposeAttachment, ComposeRequest, ContactSuggestion};

use crate::app::ThemeChoice;
use crate::i18n::Lang;

mod checks;
pub(crate) mod exact;
pub(crate) mod input;
mod purify;
mod quote_view;
pub(crate) mod reply;
mod toast;
pub(crate) mod tooltip;
mod window;

#[cfg(test)]
mod tests;

pub use reply::{QuotedReply, ReplyMode};
pub use window::ComposeWindow;
pub(crate) use window::mailbox_icon;

// The main window's shortcuts that open a compose window (useHotkeys.ts): ⌘N and C write a new
// message; R, ⇧R and F reply, reply to all and forward the open conversation.
actions!(compose, [NewMail, ReplyMail, ReplyAllMail, ForwardMail]);

pub const WIDTH: f32 = 720.;
pub const HEIGHT: f32 = 640.;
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
        }
    }
}

/// An account as the compose window shows and uses it.
#[derive(Clone, Debug)]
pub struct ComposeAccount {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub provider: String,
    pub color: String,
    pub signature: String,
}

/// `openCompose(partial)`: the draft a new compose window gets.
pub fn open_compose_draft(partial: ComposePartial, accounts: &[ComposeAccount], active_account: Option<&str>) -> ComposeDraft {
    let default_account = partial
        .account_id
        .clone()
        .filter(|id| !id.is_empty())
        .or_else(|| active_account.map(str::to_owned))
        .or_else(|| accounts.iter().find(|a| a.provider != "demo").map(|a| a.id.clone()))
        .or_else(|| accounts.first().map(|a| a.id.clone()))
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
    }
}

/// Where drafts go: the app's database through the mail core, or (sample mode) this process's
/// memory, gone when it quits.
#[derive(Clone)]
pub enum DraftStore {
    Core(waftmail_core::Core),
    Memory(Rc<RefCell<MemoryDrafts>>),
}

#[derive(Default)]
pub struct MemoryDrafts {
    pub drafts: HashMap<String, ComposeRequest>,
    pub staged: HashMap<String, Vec<u8>>,
    /// Who the sample mailbox has written with, for recipient suggestions.
    pub contacts: Vec<ContactSuggestion>,
}

/// What discarding a draft did (`DiscardedDrafts`), kept for the toast's undo.
#[derive(Clone, Debug, Default)]
pub struct Discarded {
    /// Drafts written here, deleted; saving them again brings them back.
    pub requests: Vec<ComposeRequest>,
    /// Server drafts moved to the Trash on their own.
    pub trashed_messages: Vec<String>,
    /// Conversations that held only drafts, moved to the Trash whole.
    pub trashed_threads: Vec<String>,
}

impl Discarded {
    pub fn anything(&self) -> bool {
        !self.requests.is_empty() || !self.trashed_messages.is_empty() || !self.trashed_threads.is_empty()
    }
}

impl DraftStore {
    /// `save_draft`: the id the draft is stored under.
    pub fn save(&self, req: ComposeRequest) -> Result<String, String> {
        match self {
            DraftStore::Core(core) => core.save_draft(req).map_err(|e| e.message().to_owned()),
            DraftStore::Memory(memory) => {
                // `persist_draft_checked`'s id rule for drafts written here.
                let id = match req.draft_id.as_deref() {
                    Some(id) if id.starts_with("draft:") => id.to_owned(),
                    _ => format!("draft:{}", uuid::Uuid::new_v4()),
                };
                let mut req = req;
                req.draft_id = Some(id.clone());
                memory.borrow_mut().drafts.insert(id.clone(), req);
                Ok(id)
            }
        }
    }

    /// `discard_drafts([], draftId)`.
    pub fn discard(&self, draft_id: &str) -> Result<Discarded, String> {
        match self {
            DraftStore::Core(core) => core
                .discard_drafts(&[], Some(draft_id))
                .map(|d| Discarded { requests: d.requests, trashed_messages: d.trashed_messages, trashed_threads: d.trashed_threads })
                .map_err(|e| e.message().to_owned()),
            DraftStore::Memory(memory) => {
                Ok(Discarded { requests: memory.borrow_mut().drafts.remove(draft_id).into_iter().collect(), ..Default::default() })
            }
        }
    }

    /// `discard_drafts(threadIds)`: the drafts of these conversations (deleting in Drafts).
    pub fn discard_threads(&self, thread_ids: &[String]) -> Result<Discarded, String> {
        match self {
            DraftStore::Core(core) => core
                .discard_drafts(thread_ids, None)
                .map(|d| Discarded { requests: d.requests, trashed_messages: d.trashed_messages, trashed_threads: d.trashed_threads })
                .map_err(|e| e.message().to_owned()),
            // The sample mailbox lists no drafts, so there is no conversation to discard.
            DraftStore::Memory(_) => Ok(Discarded::default()),
        }
    }

    /// `undoDiscard`: the drafts saved again, the trashed ones restored.
    pub fn undo_discard(&self, done: Discarded) -> Result<(), String> {
        for request in done.requests {
            self.save(request)?;
        }
        if let DraftStore::Core(core) = self {
            if !done.trashed_messages.is_empty() {
                core.restore_messages(&done.trashed_messages).map_err(|e| e.message().to_owned())?;
            }
            if !done.trashed_threads.is_empty() {
                core.mutate_threads(&done.trashed_threads, waftmail_core::ThreadChange::Restore, false)
                    .map_err(|e| e.message().to_owned())?;
            }
        }
        Ok(())
    }

    /// `stage_attachment`: the file kept once, referred to by token from then on.
    pub fn stage(&self, bytes: Vec<u8>) -> Result<(String, i64), String> {
        match self {
            DraftStore::Core(core) => core.stage_attachment(&bytes).map(|s| (s.staged_id, s.size)).map_err(|e| e.message().to_owned()),
            DraftStore::Memory(memory) => {
                let id = uuid::Uuid::new_v4().as_hyphenated().to_string();
                let size = bytes.len() as i64;
                memory.borrow_mut().staged.insert(id.clone(), bytes);
                Ok((id, size))
            }
        }
    }

    /// `suggest_contacts(query)`.
    pub fn suggest(&self, query: &str) -> Vec<ContactSuggestion> {
        match self {
            DraftStore::Core(core) => core.suggest_contacts(query).unwrap_or_default(),
            DraftStore::Memory(memory) => {
                // The database's rule: the query anywhere in the address or the name.
                let q = query.trim().to_lowercase();
                let mut found: Vec<ContactSuggestion> = memory
                    .borrow()
                    .contacts
                    .iter()
                    .filter(|c| c.email.to_lowercase().contains(&q) || c.name.to_lowercase().contains(&q))
                    .cloned()
                    .collect();
                found.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.email.cmp(&b.email)));
                found.truncate(8);
                found
            }
        }
    }
}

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
    pub theme: ThemeChoice,
    pub accounts: Vec<ComposeAccount>,
    pub store: DraftStore,
    pub on_finished: Rc<dyn Fn(Finished, &mut App)>,
    /// Opens a startup demo in the new window (`--demo compose…`), for screenshots.
    pub demo: Option<String>,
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
/// `main` is the main window's frame, which the new window is centred over.
pub fn open_window(draft: ComposeDraft, env: Rc<ComposeEnv>, main: Option<Bounds<Pixels>>, cx: &mut App) {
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
    let cascade = (cx.global::<ComposeWindows>().open.len() % 8) as f32 * CASCADE;
    let window_size = size(px(WIDTH), px(HEIGHT));
    let bounds = match main {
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
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.), px(20.))),
        }),
        window_min_size: Some(size(px(520.), px(420.))),
        app_id: Some("app.waft.native".into()),
        ..Default::default()
    };
    let draft_id = draft.draft_id.clone();
    // Opening is asynchronous: a second request for the same draft meanwhile does nothing.
    if cx.global::<ComposeWindows>().pending.contains(&draft_id) {
        return;
    }
    cx.global_mut::<ComposeWindows>().pending.push(draft_id.clone());
    let opening = cx.open_window(options, move |window, cx| cx.new(|cx| ComposeWindow::new(draft, env, window, cx)));
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            cx.global_mut::<ComposeWindows>().pending.retain(|id| *id != draft_id);
            match opened {
                Ok(handle) => {
                    cx.global_mut::<ComposeWindows>().open.push((draft_id, handle));
                    let _ = handle.update(cx, |_, window, _| window.activate_window());
                }
                Err(e) => eprintln!("[waftmail-native] 无法打开写信窗口: {e:#}"),
            }
        })
    })
    .detach();
}
