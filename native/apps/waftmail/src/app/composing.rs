//! The main window's side of the compose window: `openCompose`, `openReply`, editing and
//! discarding a saved draft (`handleEditDraft`, `discardDraft`) and `finishCompose`, as the
//! app's store and reader do them. The compose window itself is `crate::compose`. The
//! compose windows' end-to-end run (`--demo compose-e2e:…`) is in compose_e2e.rs, 再次编辑's
//! (`--demo compose-edit-e2e:…`) in edit_as_new_e2e.rs.

#[path = "compose_e2e.rs"]
mod e2e;
#[path = "edit_as_new_e2e.rs"]
mod edit_as_new_e2e;

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{div, prelude::*, px, App, Context, Div, FontWeight, Global, MouseButton, Window};
use waftmail_core::models::{ContactSuggestion, MessageDetail, Participant};

use super::released::ViewMode;
use super::toast::ToastKind;
use super::{MenuAction, WaftApp};
use crate::compose::{
    self, reply, ComposeAccount, ComposeEnv, ComposePartial, ComposeWindow, DraftStore, Finished, ForwardMail, MemoryDrafts, NewMail, ReplyAllMail,
    ReplyMail, ReplyMode,
};
use crate::model::{BodySource, Thread};
use crate::widgets::icon;

/// What a menu item, toast button or reader chip asks of the compose window.
#[derive(Clone, Debug)]
pub(crate) enum ComposeAction {
    New,
    /// Reply to, reply to all or forward a conversation (`openReply(threadId, mode)`).
    Reply(String, ReplyMode),
    /// 继续编辑草稿: the draft message.
    EditDraft(String),
    /// 再次编辑 on a sent message (`openReply(msg, "editAsNew")`): a separate new draft from it.
    EditAsNew(String),
    /// 舍弃 on a draft in the reader.
    DiscardDraft(String),
    /// The 撤销 of 已舍弃草稿 (`undoDiscard`).
    UndoDiscard(compose::Discarded),
}

impl ComposeAction {
    /// The row menu's 回复邮件, for the conversation it was opened on.
    pub(crate) fn reply(ids: &[String]) -> MenuAction {
        MenuAction::Compose(ComposeAction::Reply(ids.first().cloned().unwrap_or_default(), ReplyMode::Reply))
    }
}

/// The compose windows' shared state: accounts, where drafts go and the language.
struct ComposeHost {
    env: Rc<ComposeEnv>,
}

impl Global for ComposeHost {}

const ATTACHMENT_PROGRESS: &str = "compose-attachments";

/// The context checked by the desktop store's `openReply` after staging attachments.
/// A flow card can advance before the reader switches its selection.
#[derive(Debug, PartialEq, Eq)]
struct PendingCompose {
    intent: u64,
    mode: ViewMode,
    selected: Option<String>,
    flow_thread: Option<String>,
}

impl PendingCompose {
    fn capture(intent: u64, mode: ViewMode, selected: Option<&str>, flow_thread: Option<&str>) -> Self {
        Self {
            intent,
            mode,
            selected: selected.map(str::to_owned),
            flow_thread: flow_thread.filter(|_| mode == ViewMode::Flow).map(str::to_owned),
        }
    }
}

/// Who the sample mailbox corresponds with, for recipient suggestions in sample mode.
fn sample_contacts(app: &WaftApp) -> Vec<ContactSuggestion> {
    let mut contacts: Vec<ContactSuggestion> = Vec::new();
    for t in &app.mailbox.sample {
        match contacts.iter_mut().find(|c| c.email.eq_ignore_ascii_case(&t.sender_email)) {
            Some(c) => c.score += 1,
            None => contacts.push(ContactSuggestion { email: t.sender_email.clone(), name: t.sender_name.clone(), score: 1 }),
        }
    }
    contacts
}

impl WaftApp {
    fn begin_compose_intent(&mut self, cx: &mut Context<Self>) {
        self.compose_intent = self.compose_intent.wrapping_add(1);
        self.dismiss_toast(ATTACHMENT_PROGRESS, cx);
    }

    fn pending_compose(&self) -> PendingCompose {
        let flow_thread = self.mailbox.threads.get(self.flow_place().0).map(|thread| thread.id.as_str());
        PendingCompose::capture(self.compose_intent, self.view_mode(), self.selected.as_deref(), flow_thread)
    }

    /// A stale task must not dismiss a newer request's spinner or report its own error.
    fn finish_staging(&mut self, pending: &PendingCompose, cx: &mut Context<Self>) -> bool {
        if pending.intent != self.compose_intent {
            return false;
        }
        self.dismiss_toast(ATTACHMENT_PROGRESS, cx);
        self.pending_compose() == *pending
    }

    fn compose_env(&self, cx: &mut App) -> Rc<ComposeEnv> {
        if let Some(host) = cx.try_global::<ComposeHost>() {
            return host.env.clone();
        }
        let core_accounts = self.mailbox.core.as_ref().and_then(|core| core.list_accounts().ok());
        let accounts: Vec<ComposeAccount> = match core_accounts {
            Some(list) => list
                .into_iter()
                .map(|a| ComposeAccount {
                    provider: serde_json::to_value(&a.provider).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
                    id: a.id,
                    email: a.email,
                    display_name: a.display_name,
                    color: a.color,
                    signature: a.signature,
                    receive_only: a.server_config.receive_only,
                    created_at: a.created_at,
                })
                .collect(),
            None => self
                .mailbox
                .accounts
                .iter()
                .map(|a| ComposeAccount {
                    id: a.id.clone(),
                    email: a.email.clone(),
                    display_name: a.display_name.clone(),
                    provider: a.provider.clone(),
                    color: a.color.clone(),
                    signature: String::new(),
                    receive_only: self.mail.sample_servers.receive_only.contains(&a.id),
                    created_at: 0,
                })
                .collect(),
        };
        let store = match &self.mailbox.core {
            Some(core) => DraftStore::Core(core.clone()),
            None => DraftStore::Memory(Rc::new(RefCell::new(MemoryDrafts { contacts: sample_contacts(self), ..Default::default() }))),
        };
        let me = self.me.clone();
        let env = Rc::new(ComposeEnv {
            lang: self.lang,
            accounts,
            store,
            on_finished: Rc::new(move |finished, cx: &mut App| {
                let _ = me.update(cx, |app, cx| app.compose_finished(finished, cx));
            }),
            enable_sending: Rc::new(|account, from, cx: &mut App| {
                // The compose window keeps the main window from being let go in the background
                // (system/release.rs), so it is there to be shown.
                crate::system::show_main(cx);
                cx.defer(move |cx| {
                    let Some(main) = crate::system::main_window(cx) else { return };
                    let _ = main.handle.update(cx, |app, window, cx| {
                        window.activate_window();
                        app.enable_sending(&account, from, window, cx);
                    });
                });
            }),
            demo: None,
            // `decision_check_draft`: the core answers `None` while the decision model or
            // 发送前检查附件 is off, and when the service doesn't answer in time.
            decision_check: self.mailbox.core.clone().map(|core| -> compose::DecisionCheck {
                Rc::new(move |subject: String, text: String| {
                    use futures::FutureExt;
                    let asked = core.decision_check_draft(subject, text);
                    async move { asked.await.ok().flatten() }.boxed_local()
                })
            }),
        });
        cx.set_global(ComposeHost { env: env.clone() });
        env
    }

    /// `openCompose(partial)`: a compose window over this one.
    pub(super) fn open_compose(&mut self, partial: ComposePartial, demo: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_compose_then(partial, demo, |_, _, _| {}, window, cx);
    }

    /// The same, and `then` in the window once it is open.
    pub(super) fn open_compose_then(
        &mut self,
        partial: ComposePartial,
        demo: Option<String>,
        then: impl FnOnce(&mut ComposeWindow, &mut Window, &mut Context<ComposeWindow>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // From a conversation's own window the main window opens it: the compose window
        // reports to the app that opened it, which must outlive it (app/reader_window.rs).
        if self.own_window {
            return self.in_main_window(cx, move |app, window, cx| app.open_compose_then(partial, demo, then, window, cx));
        }
        self.begin_compose_intent(cx);
        // The compose window's AI goes through this window's settings.
        cx.set_global(super::ai_ui::MainAi(cx.entity().downgrade()));
        let mut env = self.compose_env(cx);
        if demo.is_some() {
            env = Rc::new(ComposeEnv { demo, ..(*env).clone() });
        }
        // `openCompose`: from the mailbox shown, if one is (`activeAccountId`).
        let draft = compose::open_compose_draft(partial, &env.accounts, self.sidebar.active_account.as_deref());
        compose::open_window(draft, env, Some(crate::system::window::placement_of(window, cx)), then, cx);
    }

    /// The message a reply answers and the address it was received at (`openReply`).
    pub(super) fn reply_source(&self, thread: &Thread) -> Result<(MessageDetail, String), String> {
        let lang = self.lang;
        let own_of = |account_id: &str| self.mailbox.account(account_id).map(|a| a.email.clone());
        let Some(core) = &self.mailbox.core else {
            // Sample mode: the conversation's one message, as ui-reference serves it.
            let account = self.mailbox.account(&thread.account_id).ok_or_else(|| lang.t("找不到要回复或转发的原邮件"))?;
            let html = match &thread.body {
                BodySource::File(path) => std::fs::read_to_string(path).unwrap_or_default(),
                BodySource::Stored => String::new(),
            };
            let msg = MessageDetail {
                id: format!("{}-m1", thread.id),
                thread_id: thread.id.clone(),
                account_id: account.id.clone(),
                remote_uid: None,
                rfc_message_id: format!("{}@example.test", thread.id),
                subject: thread.subject.clone(),
                snippet: thread.snippet.clone(),
                from: Participant { name: thread.sender_name.clone(), email: thread.sender_email.clone() },
                reply_to: None,
                security_analysis: None,
                to: vec![Participant { name: account.display_name.clone(), email: account.email.clone() }],
                cc: Vec::new(),
                bcc: Vec::new(),
                date: thread.date_ms,
                is_unread: thread.unread,
                is_starred: thread.starred,
                is_answered: false,
                is_sent: false,
                is_draft: false,
                is_spam: false,
                body_version: Some(1),
                html_body: html,
                text_body: thread.snippet.clone(),
                tracker_count: 0,
                tracker_vendors: Vec::new(),
                otp_code: thread.otp.clone(),
                list_unsubscribe: None,
                list_unsubscribe_post: None,
                attachments: Vec::new(),
                local_state: None,
            };
            return Ok((msg, account.email.clone()));
        };
        let detail = core
            .get_thread_detail(&thread.id, thread.folder == "spam")
            .map_err(|e| e.message().to_owned())?
            .ok_or_else(|| lang.t("找不到要回复或转发的原邮件"))?;
        let mut msg = reply::latest_reply_message(&detail.messages).cloned().ok_or_else(|| lang.t("找不到要回复或转发的原邮件"))?;
        // `readMessageBody`: the body is kept apart from the message list.
        if let Some(version) = msg.body_version {
            if let Some(body) = core.get_message_body(&msg.id, version).map_err(|e| e.message().to_owned())? {
                msg.html_body = body.html_body;
                msg.text_body = body.text_body;
            }
        }
        let own = own_of(&msg.account_id).unwrap_or(detail.summary.account_email.clone());
        Ok((msg, own))
    }

    /// `openReply(source, mode)`.
    fn open_reply(&mut self, thread_id: &str, mode: ReplyMode, demo: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_compose_intent(cx);
        let lang = self.lang;
        let Some(thread) = self.mailbox.thread(thread_id).cloned() else { return };
        let (msg, own) = match self.reply_source(&thread) {
            Ok(found) => found,
            Err(e) => {
                self.toast(ToastKind::Error, lang.diagnostic(&e), None, cx);
                return;
            }
        };
        if mode != ReplyMode::Forward && own.is_empty() {
            self.toast(ToastKind::Error, lang.t("找不到原邮件的发件账号，请刷新后重试"), None, cx);
            return;
        }
        let fields = reply::reply_fields(&msg, mode, &own, true, lang, &reply::local_time);
        self.open_reply_compose(&msg, mode, fields, demo, window, cx);
    }

    /// The compose window for a reply or forward. Forwarding brings the original's
    /// attachments (`prepare_forward_attachments`: each is read from the server if it isn't
    /// kept here, and staged for the new message), with 正在准备转发的原附件… while that runs;
    /// the window opens once they are ready, unless another conversation was opened meanwhile
    /// (`composeIntent`). Without the mail code (the sample mailbox) a forward has none.
    fn open_reply_compose(
        &mut self,
        msg: &MessageDetail,
        mode: ReplyMode,
        fields: reply::ReplyFields,
        demo: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // In the main window, which has the mail code a forward's attachments are read with
        // (app/reader_window.rs).
        if self.own_window {
            let msg = msg.clone();
            return self.in_main_window(cx, move |app, window, cx| app.open_reply_compose(&msg, mode, fields, demo, window, cx));
        }
        let core = self.mail_running().filter(|_| mode == ReplyMode::Forward);
        let Some(core) = core else {
            return self.open_compose(ComposePartial::from_reply(fields, Vec::new()), demo, window, cx);
        };
        let lang = self.lang;
        if !msg.attachments.is_empty() {
            self.toast_keyed(ATTACHMENT_PROGRESS, ToastKind::Loading, lang.t("正在准备转发的原附件…"), None, cx);
        }
        let pending = self.pending_compose();
        let task = core.prepare_forward_attachments(&msg.id);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                if !app.finish_staging(&pending, cx) {
                    return;
                }
                match result {
                    Ok(attachments) => app.open_compose(ComposePartial::from_reply(fields, attachments), demo, window, cx),
                    Err(e) => {
                        let text = app.lang.diagnostic(e.message());
                        app.toast(ToastKind::Error, text, None, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// `openReply(msg, mode)` with the message itself: the reader's 回复 / 全部回复 / 转发这封邮件
    /// on one message of a conversation. `html` is the body the reader shows, used where the
    /// mail core has none (sample mode).
    pub(super) fn reply_to_message(&mut self, mut msg: MessageDetail, html: Option<String>, mode: ReplyMode, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_compose_intent(cx);
        let lang = self.lang;
        // `readMessageBody`: the body is kept apart from the message list.
        match (&self.mailbox.core, msg.body_version) {
            (Some(core), Some(version)) => match core.get_message_body(&msg.id, version) {
                Ok(Some(body)) => {
                    msg.html_body = body.html_body;
                    msg.text_body = body.text_body;
                }
                Ok(None) => {}
                Err(e) => return self.toast(ToastKind::Error, lang.diagnostic(e.message()), None, cx),
            },
            _ => {
                if let Some(html) = html {
                    msg.html_body = html;
                }
            }
        }
        let own = self.mailbox.account(&msg.account_id).map(|a| a.email.clone()).unwrap_or_default();
        if mode != ReplyMode::Forward && own.is_empty() {
            self.toast(ToastKind::Error, lang.t("找不到原邮件的发件账号，请刷新后重试"), None, cx);
            return;
        }
        let fields = reply::reply_fields(&msg, mode, &own, true, lang, &reply::local_time);
        self.open_reply_compose(&msg, mode, fields, None, window, cx);
    }

    /// `openReply(msg, "editAsNew")` (再次编辑): a sent message, never a draft, copied into a
    /// separate new draft (`editAsNewFields`): its account, To, Cc and Bcc, subject, body and
    /// attachments, and nothing tying it to the conversation. The attachments are staged again
    /// (`prepare_forward_attachments`) with 正在准备原附件… while that runs; the window opens
    /// once they are ready, unless another conversation was opened meanwhile (`composeIntent`).
    /// The original stays as it was; each press makes another draft.
    fn edit_as_new(&mut self, message_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_compose_intent(cx);
        let lang = self.lang;
        let card = self.reader.thread.as_ref().and_then(|v| v.cards.iter().find(|c| c.msg.id == message_id));
        let Some(card) = card else {
            return self.toast(ToastKind::Error, lang.t("找不到要回复或转发的原邮件"), None, cx);
        };
        if !card.msg.is_sent || card.msg.is_draft {
            return;
        }
        let (mut msg, html) = (card.msg.clone(), card.html.clone());
        let own = self
            .mailbox
            .account(&msg.account_id)
            .map(|a| a.email.clone())
            .or_else(|| self.mailbox.thread(&msg.thread_id).and_then(|t| self.mailbox.account(&t.account_id)).map(|a| a.email.clone()))
            .unwrap_or_default();
        if own.is_empty() {
            return self.toast(ToastKind::Error, lang.t("找不到原邮件的发件账号，请刷新后重试"), None, cx);
        }
        // `readMessageBody`: the body is kept apart from the message list.
        match (&self.mailbox.core, msg.body_version) {
            (Some(core), Some(version)) => match core.get_message_body(&msg.id, version) {
                Ok(Some(body)) => {
                    msg.html_body = body.html_body;
                    msg.text_body = body.text_body;
                }
                Ok(None) => {}
                Err(e) => return self.toast(ToastKind::Error, lang.diagnostic(e.message()), None, cx),
            },
            _ => {
                if let Some(html) = html {
                    msg.html_body = html;
                }
            }
        }
        let fields = reply::edit_as_new_fields(&msg);
        let partial = move |attachments| ComposePartial {
            attachments: Some(attachments),
            mode: Some(compose::ComposeMode::New),
            account_id: Some(fields.account_id),
            to: Some(fields.to),
            cc: Some(fields.cc),
            bcc: Some(fields.bcc),
            subject: Some(fields.subject),
            html_body: Some(fields.html_body),
            ..ComposePartial::default()
        };
        // Without the mail code (the sample mailbox) there are no files to copy.
        let core = self.mail_running().filter(|_| !msg.attachments.is_empty());
        let Some(core) = core else {
            return self.open_compose(partial(Vec::new()), None, window, cx);
        };
        self.toast_keyed(ATTACHMENT_PROGRESS, ToastKind::Loading, lang.t("正在准备原附件…"), None, cx);
        let pending = self.pending_compose();
        let task = core.prepare_forward_attachments(&msg.id);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                if !app.finish_staging(&pending, cx) {
                    return;
                }
                match result {
                    Ok(attachments) => app.open_compose(partial(attachments), None, window, cx),
                    Err(e) => {
                        let text = app.lang.diagnostic(e.message());
                        app.toast(ToastKind::Error, text, None, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// `handleEditDraft`: a saved draft opened again in a compose window. A message whose
    /// last delivery has an unknown outcome (it may have been sent) is edited only after the
    /// user confirms having checked Sent (`window.confirm` in the app).
    fn edit_draft(&mut self, message_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let uncertain = self
            .reader
            .thread
            .as_ref()
            .and_then(|v| v.cards.iter().find(|c| c.msg.id == message_id))
            .is_some_and(|c| c.msg.local_state.as_deref() == Some("uncertain"));
        if !uncertain {
            return self.open_saved_draft(message_id, false, window, cx);
        }
        // The end-to-end run answers for the user (`window.confirm`).
        if let Some(answer) = compose::scripted_answer() {
            if answer {
                self.open_saved_draft(message_id, true, window, cx);
            }
            return;
        }
        let lang = self.lang;
        let (ok, cancel) = (lang.t("确定"), lang.t("取消"));
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &lang.t("上次投递结果未知。已核对已发送邮件，仍要编辑并重新发送吗？"),
            None,
            &[ok.as_str(), cancel.as_str()],
            cx,
        );
        let id = message_id.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |app, window, cx| app.open_saved_draft(&id, true, window, cx));
            }
        })
        .detach();
    }

    /// `editLocalDraft(id, confirmUncertain)`, then the compose window with the draft; a draft
    /// kept only on the server opens from the message itself (`mode: "new"`). The draft is
    /// read off the window's thread, after any save still on its way.
    fn open_saved_draft(&mut self, message_id: &str, confirm_uncertain: bool, window: &mut Window, cx: &mut Context<Self>) {
        let env = self.compose_env(cx);
        let saved = env.store.edit(message_id, confirm_uncertain);
        let id = message_id.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            let _ = this.update_in(cx, |app, window, cx| app.open_edited_draft(&id, saved, window, cx));
        })
        .detach();
    }

    fn open_edited_draft(
        &mut self,
        message_id: &str,
        saved: Result<Option<waftmail_core::models::ComposeRequest>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang;
        match saved {
            Ok(Some(request)) => self.open_compose(ComposePartial::from_request(request), None, window, cx),
            Ok(None) => {
                let card = self.reader.thread.as_ref().and_then(|v| v.cards.iter().find(|c| c.msg.id == message_id));
                let Some(card) = card else {
                    return self.toast(ToastKind::Error, lang.t("找不到要回复或转发的原邮件"), None, cx);
                };
                let msg = &card.msg;
                let emails = |people: &[Participant]| people.iter().map(|p| p.email.clone()).filter(|e| !e.is_empty()).collect();
                let partial = ComposePartial {
                    mode: Some(compose::ComposeMode::New),
                    account_id: Some(msg.account_id.clone()),
                    to: Some(emails(&msg.to)),
                    cc: Some(emails(&msg.cc)),
                    bcc: Some(emails(&msg.bcc)),
                    subject: Some(msg.subject.clone()),
                    html_body: Some(card.html.clone().unwrap_or_else(|| msg.html_body.clone())),
                    thread_id: Some(msg.thread_id.clone()),
                    draft_id: msg.id.contains(":draft:").then(|| msg.id.clone()),
                    ..ComposePartial::default()
                };
                self.open_compose(partial, None, window, cx)
            }
            Err(e) => self.toast(ToastKind::Error, lang.diagnostic(&e), None, cx),
        }
    }

    /// Sending was turned on or off for a mailbox: the compose windows already open follow,
    /// and new ones read the mailboxes again.
    pub(super) fn refresh_compose_accounts(&mut self, cx: &mut Context<Self>) {
        Self::forget_compose_accounts(cx);
        let open = compose::open_windows(cx);
        if open.is_empty() {
            return;
        }
        let receiving: Vec<(String, bool)> = self.mail.details.iter().map(|a| (a.id.clone(), a.receive_only)).collect();
        cx.defer(move |cx| {
            for handle in open {
                let _ = handle.update(cx, |view, _, cx| view.follow_receive_only(&receiving, cx));
            }
        });
    }

    /// New compose windows read the mailboxes again (one was added, removed or renamed).
    pub(super) fn forget_compose_accounts(cx: &mut App) {
        if cx.has_global::<ComposeHost>() {
            cx.remove_global::<ComposeHost>();
        }
    }

    /// `discardDraft(messageId)`: after the saves still on their way (the compose windows'
    /// writes go in order), off the window's thread.
    fn discard_draft(&mut self, message_id: &str, cx: &mut Context<Self>) {
        let env = self.compose_env(cx);
        let discarded = env.store.discard(message_id);
        cx.spawn(async move |this, cx| {
            let done = discarded.await;
            let _ = this.update(cx, |app, cx| {
                app.reload_drafts(cx);
                app.drafts_discarded(done, cx);
            });
        })
        .detach();
    }

    /// 已舍弃草稿 with 撤销, or why it didn't work.
    fn drafts_discarded(&mut self, done: Result<compose::Discarded, String>, cx: &mut Context<Self>) {
        let lang = self.lang;
        match done {
            Ok(done) if done.anything() => {
                let undo = MenuAction::Compose(ComposeAction::UndoDiscard(done));
                // A draft written here is gone for good once the notice leaves, so it stays
                // twice as long as the others (`discardedToast`).
                let lifetime = std::time::Duration::from_millis(8000);
                self.toast_for(ToastKind::Success, lang.t("已舍弃草稿"), Some((lang.t("撤销"), undo)), lifetime, cx);
            }
            Ok(_) => {}
            Err(e) => self.toast(ToastKind::Error, reply::ui_text(lang, "操作未完成：{0}", &[&e]), None, cx),
        }
    }

    /// Delete in Drafts (`mutateThreads` "trash" when `discardsDrafts`): the drafts of these
    /// conversations go and the mail they answer stays; the open one gives way to the next,
    /// then 已舍弃草稿 with 撤销.
    pub(super) fn discard_threads(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        // `mutateThreads` clears the ticked conversations (app/multiselect.rs).
        self.clear_selection();
        let before = self.visible_ids();
        let current = self.selected.clone();
        let env = self.compose_env(cx);
        let discarded = env.store.discard_threads(&ids);
        cx.spawn(async move |this, cx| {
            let done = discarded.await;
            let _ = this.update(cx, |app, cx| {
                if done.is_ok() {
                    // Deleting in Drafts takes them out of the list (`mutateThreads`).
                    app.list_changed(&ids, true, &before, current, cx);
                    cx.notify();
                }
                app.drafts_discarded(done, cx);
            });
        })
        .detach();
    }

    /// The lists again after drafts changed (`refreshAll`; sample drafts are not listed).
    fn reload_drafts(&mut self, cx: &mut Context<Self>) {
        if self.mailbox.core.is_some() {
            self.refresh_all(None, cx);
        }
        cx.notify();
    }

    /// `finishCompose`: what a compose window reports when it closes.
    fn compose_finished(&mut self, finished: Finished, cx: &mut Context<Self>) {
        match finished {
            Finished::Saved => {
                self.reload_drafts(cx);
                let text = self.lang.t("已保存至草稿箱");
                self.toast(ToastKind::Success, text, None, cx);
            }
            Finished::Changed => self.reload_drafts(cx),
            Finished::Discarded(id) => self.discard_draft(&id, cx),
            // 撤销发送 and the rest of `finishCompose` (app/mail.rs).
            Finished::Queued(queued) => self.with_main_window(cx, move |app, window, cx| app.delivery_queued(queued, window, cx)),
        }
    }

    pub(super) fn run_compose_action(&mut self, action: ComposeAction, window: &mut Window, cx: &mut Context<Self>) {
        // A draft opened, edited again or discarded from a conversation's own window: in the
        // main window, which the drafts report to (app/reader_window.rs). A reply is read
        // here, from the conversation this window shows, and its compose window opened there.
        if self.own_window && !matches!(action, ComposeAction::Reply(..)) {
            return self.in_main_window(cx, move |app, window, cx| app.run_compose_action(action, window, cx));
        }
        match action {
            ComposeAction::New => self.open_compose(ComposePartial::default(), None, window, cx),
            ComposeAction::Reply(id, mode) => self.open_reply(&id, mode, None, window, cx),
            ComposeAction::EditDraft(id) => self.edit_draft(&id, window, cx),
            ComposeAction::EditAsNew(id) => self.edit_as_new(&id, window, cx),
            ComposeAction::DiscardDraft(id) => self.discard_draft(&id, cx),
            ComposeAction::UndoDiscard(done) => {
                let env = self.compose_env(cx);
                let undone = env.store.undo_discard(done);
                cx.spawn(async move |this, cx| {
                    let undone = undone.await;
                    let _ = this.update(cx, |app, cx| {
                        if let Err(e) = undone {
                            let text = reply::ui_text(app.lang, "操作未完成：{0}", &[&e]);
                            app.toast(ToastKind::Error, text, None, cx);
                        }
                        app.reload_drafts(cx);
                    });
                })
                .detach();
            }
        }
    }

    /// R, ⇧R, F: the open conversation (only when one is open, as `activeDetail` requires).
    pub(super) fn reply_to_selected(&mut self, mode: ReplyMode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.open_reply(&id, mode, None, window, cx);
        }
    }

    /// The shortcuts that open a compose window, on the main window's root.
    pub(super) fn with_compose_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|app, _: &NewMail, window, cx| app.run_compose_action(ComposeAction::New, window, cx)))
            .on_action(cx.listener(|app, _: &ReplyMail, window, cx| app.reply_to_selected(ReplyMode::Reply, window, cx)))
            .on_action(cx.listener(|app, _: &ReplyAllMail, window, cx| app.reply_to_selected(ReplyMode::ReplyAll, window, cx)))
            .on_action(cx.listener(|app, _: &ForwardMail, window, cx| app.reply_to_selected(ReplyMode::Forward, window, cx)))
    }

    /// `--demo compose…`: a compose window at startup, for screenshots. `compose` is a new
    /// message; `compose-reply`, `compose-reply-all` and `compose-forward` answer the selected
    /// conversation (`--select`); a further `:quote`, `:cc`, `:from` or `:ai` opens that part,
    /// `:filled`, `:attachments`, `:suggest` and `:invalid` show those states, `:check-subject`,
    /// `:check-attachment` and `:check-reply` the confirmation before sending (compose/window/
    /// demo.rs), `:receive-only` (and `-all`) what 发送 says for a 仅收信 mailbox, and `:type`, `:send` or `:send-empty` exercise the draft and send checks. A
    /// `+min` after the part opens the window at its smallest.
    /// `compose-edit` reopens the draft of the selected conversation (with `--data-dir`).
    pub(super) fn compose_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The compose windows against loopback servers (compose_e2e.rs).
        if demo.starts_with("compose-e2e") {
            return self.compose_e2e(demo, window, cx);
        }
        // 再次编辑 against loopback servers (edit_as_new_e2e.rs).
        if demo.starts_with("compose-edit-e2e") {
            return self.edit_as_new_e2e(demo, window, cx);
        }
        let (what, part) = demo.split_once(':').map_or((demo, None), |(w, p)| (w, Some(p.to_owned())));
        let mode = match what {
            "compose-reply" => Some(ReplyMode::Reply),
            "compose-reply-all" => Some(ReplyMode::ReplyAll),
            "compose-forward" => Some(ReplyMode::Forward),
            _ => None,
        };
        if what == "compose-edit" {
            // 继续编辑草稿 on the selected conversation's draft.
            let draft = self.selected.clone().and_then(|id| {
                let core = self.mailbox.core.as_ref()?;
                let detail = core.get_thread_detail(&id, false).ok().flatten()?;
                detail.messages.iter().rev().find(|m| m.is_draft).map(|m| m.id.clone())
            });
            match draft {
                Some(id) => self.edit_draft(&id, window, cx),
                None => eprintln!("[waftmail-native] {demo} needs --data-dir and --select on a conversation with a draft"),
            }
            return;
        }
        // A mail written from a 仅收信 mailbox, and what 发送 says then (`receive-only`), where
        // no mailbox can send at all (`receive-only-all`).
        if let Some(only) = part.as_deref().filter(|p| p.starts_with("receive-only")) {
            let ids: Vec<String> = self.mailbox.accounts.iter().filter(|a| a.auth_method == "password").map(|a| a.id.clone()).collect();
            let from = ids.first().cloned();
            let all = only.starts_with("receive-only-all");
            let receiving: Vec<String> = if all { self.mailbox.accounts.iter().map(|a| a.id.clone()).collect() } else { from.iter().cloned().collect() };
            for id in receiving {
                self.receive_only_sample(&id, false);
            }
            let partial = ComposePartial { account_id: from, ..compose::demo_partial(Some("filled")) };
            return self.open_compose(partial, part, window, cx);
        }
        match (mode, self.selected.clone()) {
            (Some(mode), Some(id)) => self.open_reply(&id, mode, part, window, cx),
            (Some(_), None) => eprintln!("[waftmail-native] {demo} needs --select THREAD_ID"),
            (None, _) => self.open_compose(compose::demo_partial(part.as_deref()), part, window, cx),
        }
    }

    /// The reader's 继续编辑草稿 and 舍弃 chips beside a draft's sender (`MessageBodyBlock`), on
    /// whichever message of the conversation is the draft, and 再次编辑 beside a sent message's.
    /// Each chip keeps the press, so the card's header doesn't fold.
    pub(super) fn draft_chips(&self, draft: &MessageDetail, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        // A sent message (not a draft) offers 再次编辑 alone (`isSent && !isDraft`).
        let sent = draft.is_sent && !draft.is_draft;
        if !draft.is_draft && !sent {
            return None;
        }
        let t = self.theme();
        let lang = self.lang;
        let in_trash = self.mailbox.thread(&draft.thread_id).is_some_and(|thread| thread.folder == "trash");
        let thread_id = draft.thread_id.clone();
        let (edit_id, discard_id) = (draft.id.clone(), draft.id.clone());
        let (wash, red) = (t.wash, t.red);
        let offers_discard = draft.is_draft && !matches!(draft.local_state.as_deref(), Some("queued" | "uncertain"));
        let chip = |id: &'static str| {
            div()
                .id(id)
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
                .whitespace_nowrap()
                .rounded(px(9999.))
                .px(px(8.))
                .py(px(2.))
                .text_size(px(11.5))
                .line_height(px(17.25))
                .font_weight(FontWeight::MEDIUM)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    chip(if sent { "edit-as-new" } else { "edit-draft" })
                        .relative()
                        .bg(t.accent_soft)
                        .text_color(t.accent_text)
                        .child(icon("square-pen", 12., t.accent_text))
                        .child(lang.t(if sent { "再次编辑" } else { "继续编辑草稿" }))
                        .children(sent.then(|| super::mail::probe::probe(format!("edit-as-new-{}", draft.id))).flatten())
                        .on_click(cx.listener(move |app, _, window, cx| {
                            let action = if sent { ComposeAction::EditAsNew(edit_id.clone()) } else { ComposeAction::EditDraft(edit_id.clone()) };
                            app.run_compose_action(action, window, cx)
                        })),
                )
                .when(offers_discard, |d| {
                    d.child(
                        chip("discard-draft")
                            .border_1()
                            .border_color(t.border)
                            .text_color(t.ink_2)
                            .hover(move |s| s.bg(wash).text_color(red))
                            .child(icon("trash2", 12., t.ink_2))
                            .child(lang.t(if in_trash { "彻底舍弃" } else { "舍弃" }))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if in_trash {
                                    app.confirm_purge(std::slice::from_ref(&thread_id), Some(&discard_id), window, cx);
                                } else {
                                    app.run_compose_action(ComposeAction::DiscardDraft(discard_id.clone()), window, cx);
                                }
                            })),
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{PendingCompose, ViewMode};

    #[test]
    fn staged_attachments_require_the_latest_compose_intent_and_reader() {
        let inbox = |intent, selected| PendingCompose::capture(intent, ViewMode::Inbox, selected, Some("unrelated"));
        let pending = inbox(7, Some("sent"));
        assert_ne!(pending, inbox(8, Some("sent")), "a newer compose on the same message takes priority");
        assert_ne!(pending, inbox(7, Some("other")));
        assert_ne!(pending, inbox(7, None));
        assert_ne!(pending, PendingCompose::capture(7, ViewMode::Todos, Some("sent"), None));
        assert_eq!(pending, PendingCompose::capture(7, ViewMode::Inbox, Some("sent"), Some("updated-list")));
    }

    #[test]
    fn a_flow_advance_invalidates_staging_before_the_reader_catches_up() {
        let flow = |card| PendingCompose::capture(7, ViewMode::Flow, Some("selected"), card);
        let pending = flow(Some("first"));
        assert_eq!(pending, flow(Some("first")));
        assert_ne!(pending, flow(Some("next")));
        assert_ne!(pending, flow(None));
    }
}
