//! 发送 (`handleSend` in ComposeWindow.tsx): refused for a 仅收信 account (it has no outgoing
//! server; the core refuses it too), the addresses checked, then the checks before
//! sending (`sendWarnings`, and with a decision model the question whether the draft speaks
//! of an attachment), one confirmation at most (MailConfirmation's 写信发送前检查), and the
//! message put in the outbox (`queue_delivery`) after the saves before it. The main window
//! then offers 撤销发送 and archives the conversation if asked.
//!
//! A message is never queued twice from one window: a second press while the checks run, the
//! dialog is open or the outbox is being written does nothing, and the window closes once the
//! message is in the outbox. If queueing is refused (a message whose last delivery is
//! unconfirmed, say) the window says so and stays.

use gpui::{Context, Window};
use waftmail_core::models::ComposeRequest;

use super::super::checks::{concerns_recipients, send_warnings, unsendable_address, Opened, SendWarning, Sending};
use super::super::reply::ui_text;
use super::super::toast::ToastKind;
use super::super::{Finished, Queued, LOOPBACK_SEND_RUN};
use super::{fingerprint, native_text, ComposeWindow, Confirm, ConfirmAction};
use crate::i18n::Lang;

/// `ATTACHMENT_THRESHOLD` (lib/triage.ts).
const ATTACHMENT_THRESHOLD: f64 = 0.7;

/// What was checked before waiting for a model answer or a confirmation. Starting a
/// file read invalidates it even if the draft still has the same list of attachments.
pub(super) struct SendCheck {
    draft: String,
    attachment_revision: u64,
}

impl SendCheck {
    fn still_current(&self, draft: &str, revision: u64, reading: usize) -> bool {
        reading == 0 && self.attachment_revision == revision && self.draft == draft
    }
}

/// `modelFlagsMissingAttachment`: the decision model thinks an attachment is spoken of, none
/// is attached and the keyword check didn't say so already.
pub(super) fn model_flags_missing_attachment(probability: Option<f64>, attachment_count: usize, already_warned: bool) -> bool {
    attachment_count == 0 && !already_warned && probability.is_some_and(|p| p.is_finite() && p >= ATTACHMENT_THRESHOLD)
}

/// The dialog's words for the warnings, one line each.
fn reason(lang: Lang, warnings: &[SendWarning]) -> String {
    warnings
        .iter()
        .map(|w| match w {
            SendWarning::ReplyNotice { text } => text.clone(),
            SendWarning::AccountChanged { from, to } => ui_text(lang, "发件账号从 {0} 改成了 {1}。", &[from, to]),
            SendWarning::Lookalike { address, similar_to } => {
                ui_text(lang, "{0} 和这封邮件里的 {1} 很像，请确认没有输错。", &[address, similar_to])
            }
            SendWarning::MissingAttachment => lang.t("正文提到了附件，但还没有添加文件。"),
            SendWarning::EmptySubject => lang.t("邮件主题是空的。"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl ComposeWindow {
    /// 发送 (or ⌘↩) from a 仅收信 account: why it can't, with 去开启发信 to Settings.
    fn explain_receive_only(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang();
        let email = self.account_email(&self.account_id);
        let others = self.env.accounts.iter().any(|a| !a.receive_only);
        let reason = if others {
            "{0} 目前只收信。你可以去设置里开启发信，也可以在“发件人”处换一个邮箱。草稿会保留。"
        } else {
            "{0} 目前只收信。去设置里填好发信服务器（SMTP）后就能发送，草稿会保留。"
        };
        self.ask(
            Confirm {
                title: lang.t("这个邮箱还没有开启发信"),
                reason: lang.tf(reason, &[&email]),
                rows: Vec::new(),
                cancel: Some(lang.t("返回编辑")),
                accept: lang.t("去开启发信"),
                on_accept: ConfirmAction::EnableSending,
                focused: 1,
                keyboard: false,
                focus: cx.focus_handle(),
            },
            window,
            cx,
        );
    }

    fn account_email(&self, id: &str) -> String {
        self.env.accounts.iter().find(|a| a.id == id).map(|a| a.email.clone()).unwrap_or_else(|| id.to_owned())
    }

    /// `handleSend`.
    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || self.checking || self.reading_files > 0 || self.confirm.is_some() {
            return;
        }
        let lang = self.lang();
        if self.receive_only() {
            return self.explain_receive_only(window, cx);
        }
        let request = self.request_fields(cx);
        let everyone: Vec<&String> = request.to.iter().chain(&request.cc).chain(&request.bcc).collect();
        // Incomplete, or a domain without its suffix (`name@example`): nothing is sent.
        if let Some(bad) = everyone.iter().find(|a| unsendable_address(a)) {
            let text = ui_text(lang, "请核对收件地址「{0}」", &[bad]);
            self.toast(ToastKind::Error, text, cx);
            return;
        }
        if everyone.is_empty() {
            self.toast(ToastKind::Error, lang.t("请至少填写一位收件人"), cx);
            return;
        }
        let authored = self.editor.read(cx).text();
        let subject = self.subject.read(cx).text().to_owned();
        // One confirmation at most, and only when something is worth a second look; a plain
        // reply goes straight into the undo-send window.
        let warnings = send_warnings(
            &Opened {
                account_id: self.compose.account_id.clone(),
                to: self.compose.to.clone(),
                cc: self.compose.cc.clone(),
                bcc: self.compose.bcc.clone(),
                reply_notice: self.compose.reply_notice.clone(),
                is_reply: self.compose.mode.is_reply() || self.compose.in_reply_to.is_some(),
            },
            &Sending {
                account_id: request.account_id.clone(),
                to: request.to.clone(),
                cc: request.cc.clone(),
                bcc: request.bcc.clone(),
                subject: subject.clone(),
                text: authored.clone(),
                attachment_count: self.attachments.len(),
            },
            &|id: &str| self.account_email(id),
        );
        // The keyword check only knows a few words for "attached". With a decision model
        // turned on, it is asked whether the draft speaks of an attachment at all. It answers
        // within moments or not at all, and no answer never holds the message back.
        let already_warned = warnings.contains(&SendWarning::MissingAttachment);
        let check = self.env.decision_check.clone();
        if let Some(check) = check.filter(|_| self.attachments.is_empty() && !already_warned && !authored.trim().is_empty()) {
            let snapshot = self.send_check(&request);
            self.checking = true;
            let asked = check(subject, authored);
            cx.spawn_in(window, async move |this, cx| {
                let probability = asked.await;
                let _ = this.update_in(cx, |view, window, cx| {
                    view.checking = false;
                    if view.submitting {
                        return;
                    }
                    let Some(request) = view.checked_request(snapshot, cx) else { return };
                    let mut warnings = warnings;
                    if model_flags_missing_attachment(probability, view.attachments.len(), already_warned) {
                        warnings.push(SendWarning::MissingAttachment);
                    }
                    view.confirm_then_send(request, warnings, window, cx);
                });
            })
            .detach();
            return;
        }
        self.confirm_then_send(request, warnings, window, cx);
    }

    fn send_check(&self, request: &ComposeRequest) -> SendCheck {
        SendCheck { draft: fingerprint(request, &self.attachments), attachment_revision: self.attachment_revision }
    }

    fn checked_request(&mut self, check: SendCheck, cx: &mut Context<Self>) -> Option<ComposeRequest> {
        let request = self.request_fields(cx);
        if check.still_current(&fingerprint(&request, &self.attachments), self.attachment_revision, self.reading_files) {
            Some(request)
        } else {
            self.toast(ToastKind::Info, self.lang().t("草稿已更改，请核对后重新发送。"), cx);
            None
        }
    }

    pub(super) fn send_confirmed(&mut self, check: SendCheck, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(request) = self.checked_request(check, cx) {
            self.queue_send(request, window, cx);
        }
    }

    /// The confirmation, if anything is worth a second look, then the outbox.
    fn confirm_then_send(&mut self, request: ComposeRequest, warnings: Vec<SendWarning>, window: &mut Window, cx: &mut Context<Self>) {
        if warnings.is_empty() {
            return self.queue_send(request, window, cx);
        }
        let lang = self.lang();
        let rows: Vec<(String, String)> = [
            (lang.t("发件账号"), self.account_email(&request.account_id)),
            (lang.t("收件人"), request.to.join("\n")),
            (lang.t("抄送"), request.cc.join("\n")),
            (lang.t("密送"), request.bcc.join("\n")),
        ]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();
        let title = if concerns_recipients(&warnings) { lang.t("确认回复收件人") } else { lang.t("确认发送这封邮件？") };
        self.ask(
            Confirm {
                title,
                reason: reason(lang, &warnings),
                rows,
                cancel: Some(lang.t("返回编辑")),
                accept: lang.t("确认发送"),
                on_accept: ConfirmAction::Send(self.send_check(&request)),
                focused: 0,
                keyboard: false,
                focus: cx.focus_handle(),
            },
            window,
            cx,
        );
    }

    /// Once the checks passed: `queue_delivery` with the 撤销发送延迟 setting, the subject
    /// trimmed (or 无主题), after the saves still on their way; the main window then offers
    /// 撤销发送 and archives the conversation if asked (`reportComposeFinished` "queued"), and
    /// this window closes. Without the mail code running (sample mode) nothing can be sent,
    /// and the window says so.
    fn queue_send(&mut self, mut request: ComposeRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || self.send_disabled() {
            return;
        }
        if !self.env.store.mail_started() {
            return self.stop_before_sending(window, cx);
        }
        // A screenshot demo never sends; the end-to-end runs' parts send only in those runs,
        // whose accounts are on loopback servers.
        let e2e = LOOPBACK_SEND_RUN.load(std::sync::atomic::Ordering::SeqCst);
        if self.env.demo.as_deref().is_some_and(|d| !(e2e && (d.starts_with("e2e-") || d == "send-as-is"))) {
            return self.stop_before_sending(window, cx);
        }
        let lang = self.lang();
        self.submitting = true;
        self.saving = true;
        self.autosave = None;
        cx.notify();
        request.attachments = self.attachments.clone();
        let subject = request.subject.trim().to_owned();
        request.subject = if subject.is_empty() { lang.t("(无主题)") } else { subject };
        let thread_id = request.thread_id.clone();
        let is_reply = self.compose.mode.is_reply();
        let queued = self.env.store.queue(request);
        cx.spawn_in(window, async move |this, cx| {
            let queued = queued.await;
            let _ = this.update_in(cx, |view, window, cx| match queued {
                Ok(out) => {
                    let queued = Queued { delivery_id: out.delivery_id, send_at: out.send_at, is_reply, thread_id };
                    (view.env.on_finished)(Finished::Queued(queued), cx);
                    view.closing = true;
                    window.remove_window();
                }
                Err(e) => {
                    let message = view.lang().diagnostic(&e);
                    view.toast(ToastKind::Error, message, cx);
                    view.submitting = false;
                    view.saving = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Sample mode: there is no mail code to send with. The draft is kept, and nothing leaves
    /// the machine.
    fn stop_before_sending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.autosave = None;
        let save = self.persist(true, cx);
        cx.spawn_in(window, async move |this, cx| {
            let saved = save.await.is_ok();
            let _ = this.update_in(cx, |view, window, cx| {
                let lang = view.lang();
                let reason = if saved {
                    native_text(
                        lang,
                        "原生客户端还没有接入邮件发送，这封邮件没有发出。内容已保存在草稿箱。",
                        "The native client can't send mail yet, so this message was not sent. It is saved in Drafts.",
                    )
                } else {
                    native_text(lang, "原生客户端还没有接入邮件发送，这封邮件没有发出。", "The native client can't send mail yet, so this message was not sent.")
                };
                view.ask(
                    Confirm {
                        title: native_text(lang, "此版本暂不能发送邮件", "Sending isn't available in this build"),
                        reason,
                        rows: Vec::new(),
                        cancel: None,
                        accept: native_text(lang, "知道了", "OK"),
                        on_accept: ConfirmAction::Dismiss,
                        focused: 1,
                        keyboard: false,
                        focus: cx.focus_handle(),
                    },
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_a_draft_or_starting_a_file_read_invalidates_the_pending_send() {
        let check = SendCheck { draft: "first".into(), attachment_revision: 3 };
        assert!(check.still_current("first", 3, 0));
        assert!(!check.still_current("edited", 3, 0));
        assert!(!check.still_current("first", 3, 1));
        // Reading failed or a different file of the same name and length was added.
        assert!(!check.still_current("first", 4, 0));
    }

    #[test]
    fn the_model_flags_an_attachment_as_the_app_does() {
        // lib/triage.ts `modelFlagsMissingAttachment`.
        assert!(model_flags_missing_attachment(Some(0.7), 0, false));
        assert!(model_flags_missing_attachment(Some(0.93), 0, false));
        assert!(!model_flags_missing_attachment(Some(0.69), 0, false));
        assert!(!model_flags_missing_attachment(Some(0.9), 1, false));
        assert!(!model_flags_missing_attachment(Some(0.9), 0, true));
        assert!(!model_flags_missing_attachment(None, 0, false));
        assert!(!model_flags_missing_attachment(Some(f64::NAN), 0, false));
        assert!(!model_flags_missing_attachment(Some(f64::INFINITY), 0, false));
    }
}
