//! The reader's file actions (ThreadReader.tsx), on the conversation's newest message
//! (`lastMessage`), as the 更多操作 menu offers them:
//!
//! - 下载邮件正文 (.eml): `export_message_eml` writes it to Downloads; the toast shows the
//!   desktop's own words for it, as they are (`toast.success(res)`);
//! - 查看导出正文: `get_message_raw_source` in a modal (`rawSource`), with 复制源码 (已复制 for
//!   1.5 s), 下载 .eml and ✕; a press on the backdrop closes it. Like the app's, the modal has no
//!   key of its own (no Escape);
//! - 导出为 PDF / 打印: the print document (`reader/print.rs`) laid out by the reader's renderer
//!   (crates/mail-print): on macOS written as a PDF, which the system's print panel prints or
//!   saves; on Windows the system's print dialog, then the pages sent to the printer chosen; on
//!   Linux the print portal's dialog, then a PDF of the pages printed through it (without a
//!   portal, that PDF opened with the system's viewer). Only the newest message, without remote
//!   pictures;
//! - 退订 (`handleUnsubscribe`), on the newest message that says how to leave its list: one
//!   RFC 8058 request, sent only once a dialog was answered because it can't be taken back,
//!   then archived with 撤销; or a message to the list prepared. The desktop app has it as a
//!   chip beside the sender, where it was pressed by accident;
//! - 打开退订页面 (when the List-Unsubscribe header has an https address): through the link
//!   check (`openMailLink`, app/links.rs).
//!
//! Attachments (`AttachmentList`, the image preview, saving and 在访达中显示) are in
//! `reader/attachments.rs`.
//!
//! The end-to-end runs record what would be opened or shown in Finder ([`capture_opens`])
//! instead of opening it, and write the PDF to a file instead of showing the print panel.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui::{deferred, div, prelude::*, px, ClipboardItem, Context, FocusHandle, FontWeight, MouseButton, ScrollHandle, SharedString, Window};
use waftmail_core::models::{AttachmentInfo, MessageDetail};
use waftmail_core::{UnsubscribeOutcome, UnsubscribeWay};
use waftmail_mail_html::{sanitize_email_html, InlineAttachment, LinkHit, SanitizeOptions};

use super::super::confirm::ConfirmState;
use super::super::mail::controls::{press_button, Size, Variant};
use super::super::menu::{Entry, Item};
use super::super::toast::ToastKind;
use super::super::{MenuAction, WaftApp, MONO};
use super::print;
use crate::app::selectable::{selectable, selectable_text, Selectable};
use crate::model::{BodySource, ThreadAction};
use crate::motion::{Spring, Transition, SPRING_GENTLE, TRANSITION_FAST};
use crate::scrollbar::{scrollbar, Source};
use crate::theme::shadows;
use crate::widgets::{equal_buttons, icon, labels_width};

/// What the reader's file actions do (one menu action for all of them).
#[derive(Clone, Debug)]
pub(crate) enum FileAction {
    /// 下载邮件正文 (.eml), and 下载 .eml in the preview.
    DownloadEml,
    /// 查看导出正文.
    ViewSource,
    /// The preview's ✕ or a press on its backdrop.
    CloseSource,
    /// The preview's 复制源码.
    CopySource,
    /// 导出为 PDF / 打印.
    Print,
    /// 打开退订页面.
    OpenUnsubscribePage,
    /// 退订 on this message, which asks first ([`Self::Unsubscribe`] once answered).
    AskUnsubscribe(String),
    /// Leaves the list that sent this message.
    Unsubscribe(String),
    /// A click on an attachment: the image preview for a picture, else open it (`from_preview`:
    /// the preview's 打开文件). `confirmed` once the risk question was answered.
    OpenAttachment { attachment: AttachmentInfo, confirmed: bool, from_preview: bool },
    /// The preview's 关闭, or a press on its backdrop.
    ClosePreview,
    /// 保存至下载 / 全部保存 (`from_preview`: the preview's 保存至下载).
    SaveAttachments { attachments: Vec<AttachmentInfo>, from_preview: bool },
    /// The saved toast's 在访达中显示: the files selected in the file manager.
    Reveal(Vec<PathBuf>),
}

/// The reader's file state.
#[derive(Default)]
pub(crate) struct FilesState {
    /// 查看导出正文's modal (`rawSource`).
    pub source: Option<SourceView>,
    /// The image preview (`previewAttachment`, reader/attachments.rs).
    pub preview: Option<super::attachments::PreviewView>,
    /// The attachments a list is opening or saving (`busy` in AttachmentList).
    pub busy: std::collections::HashSet<String>,
    /// The preview's 保存至下载 or 打开文件 running (`attBusy`).
    pub preview_busy: bool,
    /// The message 退订 is working on (`unsubscribingId`).
    pub unsubscribing: Option<String>,
    /// End-to-end runs: 打印 writes the PDF here instead of showing the print panel.
    pub print_to: Option<PathBuf>,
    /// End-to-end runs: what the last print wrote (pages), or why it failed.
    pub printed: Option<Result<usize, String>>,
}

/// 查看导出正文's modal.
pub(crate) struct SourceView {
    /// The conversation it was opened in; it closes when another one is opened.
    pub thread_id: String,
    pub text: String,
    /// The text as drawn (`whitespace-pre-wrap`; lines broken with `break-all`).
    shown: SharedString,
    /// 已复制 since then (`rawCopied`, 1.5 s).
    copied: Option<Instant>,
    scroll: ScrollHandle,
    /// The selection over [`Self::shown`] (the end-to-end run selects and copies it).
    pub(super) selection: Selectable,
    focus: FocusHandle,
    opened: Instant,
    /// Leaving (its exit playing) since then.
    closed: Option<Instant>,
}

// ---- What would be opened, in end-to-end runs ---------------------------------------------

/// While on, links, files and Finder selections are recorded here instead of opened.
static CAPTURED: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// End-to-end runs: record what would be opened from now on (`open: <url>`, `reveal: <paths>`).
pub(crate) fn capture_opens() {
    *CAPTURED.lock().unwrap() = Some(Vec::new());
}

/// What was recorded since [`capture_opens`].
pub(crate) fn captured_opens() -> Vec<String> {
    CAPTURED.lock().unwrap().clone().unwrap_or_default()
}

/// Records `what` while recording (and says so on stdout); `false` when not recording.
pub(super) fn captured(what: String) -> bool {
    match CAPTURED.lock().unwrap().as_mut() {
        Some(list) => {
            println!("[reader-files] would {what}");
            list.push(what);
            true
        }
        None => false,
    }
}

/// Opens a web page or mail link with the system (`openUrl`), unless recording.
pub(crate) fn open_url(url: &str, cx: &mut gpui::App) {
    if !captured(format!("open: {url}")) {
        cx.open_url(url);
    }
}

/// `revealItemInDir(paths)`: every file selected in Finder, Explorer or the file manager
/// (`reader/reveal.rs`), unless recording.
#[path = "reveal.rs"]
mod reveal;
pub(crate) use reveal::reveal;

/// `lastMessage.listUnsubscribe.match(/https:\/\/[^\s<>,]+/i)?.[0]`.
pub(crate) fn unsubscribe_url(message: &MessageDetail) -> Option<String> {
    use std::sync::LazyLock;
    static HTTPS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)https://[^\s<>,]+").unwrap());
    HTTPS.find(message.list_unsubscribe.as_deref()?).map(|m| m.as_str().to_owned())
}

/// The text as the `<pre>` shows it: each CRLF one line break, nothing added (the lines are
/// broken by the `break_all()` style).
fn pre_text(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The modals in `AnimatePresence`: the backdrop fades in and out over `TRANSITION_FAST`, the
/// sheet comes in on `SPRING_GENTLE` from opacity 0 and 8px down and leaves to opacity 0 and
/// 6px down, an exit taking over from wherever the entrance had got to. With Reduce Motion the
/// offset jumps and the opacities still move (`reducedMotion="user"`). The backdrop's and the
/// sheet's opacity, the sheet's offset, and whether anything is still moving. (The sheet's
/// scale, 0.96 ↔ 1, is left out: GPUI can't scale an element with its contents.)
pub(super) fn presence(opened: Instant, closed: Option<Instant>, now: Instant) -> (f32, f32, f32, bool) {
    let mut fade = Transition::at_rest(TRANSITION_FAST, 0.);
    fade.animate(1., opened);
    let mut opacity = Spring::at_rest(SPRING_GENTLE, 0.).fading();
    opacity.retarget(1., opened);
    let mut rise = Spring::at_rest(SPRING_GENTLE, 8.);
    rise.retarget(0., opened);
    if let Some(closed) = closed {
        fade.animate(0., closed);
        opacity.retarget(0., closed);
        rise.retarget(6., closed);
    }
    let (backdrop, faded) = fade.sample(now);
    let (o, _, o_done) = opacity.sample(now);
    let (y, _, y_done) = rise.sample(now);
    (backdrop, o.clamp(0., 1.), y, !(faded && o_done && y_done))
}

/// Drops a closed modal once its exit has played (`remove` checks it is still the one that
/// closed then).
pub(super) fn after_exit(opened: Instant, closed: Instant, remove: impl FnOnce(&mut WaftApp) + 'static, cx: &mut Context<WaftApp>) {
    cx.spawn(async move |this, cx| {
        while presence(opened, Some(closed), Instant::now()).3 {
            cx.background_executor().timer(Duration::from_millis(16)).await;
        }
        let _ = this.update(cx, |app, cx| {
            remove(app);
            cx.notify();
        });
    })
    .detach();
}

/// `bg-black/40 backdrop-blur-xs`.
pub(super) const SCRIM: gpui::Rgba = gpui::Rgba { r: 0., g: 0., b: 0., a: 0.4 };

impl WaftApp {
    /// `lastMessage`: the newest message of the conversation the reader shows.
    pub(crate) fn last_message(&self) -> Option<&MessageDetail> {
        let view = self.reader.thread.as_ref().filter(|v| Some(&v.thread_id) == self.selected.as_ref())?;
        view.cards.last().map(|c| &c.msg)
    }

    /// The newest message of the conversation that says how to leave its list, and how 退订
    /// would do it. A reply written to the list since doesn't hide it.
    pub(crate) fn unsubscribe_target(&self) -> Option<(&MessageDetail, UnsubscribeWay)> {
        let view = self.reader.thread.as_ref().filter(|v| Some(&v.thread_id) == self.selected.as_ref())?;
        view.cards.iter().rev().find_map(|c| Some((&c.msg, waftmail_core::unsubscribe_way(&c.msg)?)))
    }

    /// The menu's last entries, after 深色模式下调暗邮件: 退订 where Waft can do it (one request,
    /// or a message to the list) and 打开退订页面 with an https unsubscribe address. Junk is never
    /// answered: it only has the page, as before.
    pub(crate) fn unsubscribe_menu_entries(&self) -> Vec<Entry> {
        let Some((message, way)) = self.unsubscribe_target() else { return Vec::new() };
        let junk = message.is_spam || self.selected_thread().is_some_and(|t| t.folder == "spam");
        let ink = self.theme().ink;
        let entry = |icon: &'static str, label: &str, action: FileAction| {
            Entry::Item(Item {
                icon: Some((icon, ink)),
                label: self.lang.t(label),
                hint: None,
                danger: false,
                action: MenuAction::ReaderFile(action),
                submenu: None,
            })
        };
        let leave = match way {
            _ if junk => None,
            UnsubscribeWay::OneClick => Some(FileAction::AskUnsubscribe(message.id.clone())),
            UnsubscribeWay::Mail => Some(FileAction::Unsubscribe(message.id.clone())),
            UnsubscribeWay::Page => None,
        };
        let page = unsubscribe_url(message).map(|_| FileAction::OpenUnsubscribePage);
        let page_icon = if leave.is_some() { "external-link" } else { "bell-off" };
        leave
            .map(|action| entry("bell-off", "退订", action))
            .into_iter()
            .chain(page.map(|action| entry(page_icon, "打开退订页面", action)))
            .collect()
    }

    /// 退订's question. The request leaves at once and can't be taken back (撤销 only returns the
    /// mail to its folder), so 取消 has the focus.
    fn ask_unsubscribe(&mut self, message_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((message, _)) = self.unsubscribe_target().filter(|(m, _)| m.id == message_id) else { return };
        let lang = self.lang;
        let from = &message.from;
        let sender = if from.name.is_empty() { from.email.clone() } else { format!("{} <{}>", from.name, from.email) };
        let state = ConfirmState {
            title: lang.t("退订这个发件人的邮件？"),
            reason: lang.t("Waft 会立即通知发件方停止发送，退订后不能撤销。这封邮件会移到归档。"),
            rows: vec![(lang.t("发件人"), sender)],
            cancel: lang.t("取消"),
            accept: lang.t("退订"),
            on_accept: MenuAction::ReaderFile(FileAction::Unsubscribe(message_id)),
            focused: 0,
            keyboard: false,
            focus: cx.focus_handle(),
        };
        self.ask(state, window, cx);
    }

    pub(crate) fn run_file_action(&mut self, action: FileAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            FileAction::DownloadEml => self.download_eml(cx),
            FileAction::ViewSource => self.view_source(window, cx),
            FileAction::CloseSource => {
                let Some(source) = self.reader.files.source.as_mut().filter(|s| s.closed.is_none()) else { return };
                let (opened, closed) = (source.opened, Instant::now());
                source.closed = Some(closed);
                after_exit(opened, closed, move |app| {
                    if app.reader.files.source.as_ref().is_some_and(|s| s.closed == Some(closed)) {
                        app.reader.files.source = None;
                    }
                }, cx);
                window.focus(&self.focus, cx);
                cx.notify();
            }
            FileAction::CopySource => self.copy_source(cx),
            FileAction::Print => self.print_last_message(window, cx),
            FileAction::OpenUnsubscribePage => {
                let Some((message, _)) = self.unsubscribe_target() else { return };
                let Some(url) = unsubscribe_url(message) else { return };
                // `openMailLink(lastMessage.id, unsubUrl, uiText("退订"))`.
                self.reader.link_source = Some(message.id.clone());
                let label = self.lang.t("退订");
                self.activate_link(LinkHit { href: url, label }, window, cx);
            }
            FileAction::AskUnsubscribe(message_id) => self.ask_unsubscribe(message_id, window, cx),
            FileAction::Unsubscribe(message_id) => self.unsubscribe(message_id, window, cx),
            FileAction::OpenAttachment { attachment, confirmed, from_preview } => {
                self.open_attachment(attachment, confirmed, from_preview, window, cx)
            }
            FileAction::ClosePreview => self.close_preview(cx),
            FileAction::SaveAttachments { attachments, from_preview } => self.save_attachments(attachments, from_preview, cx),
            FileAction::Reveal(paths) => reveal(&paths, cx),
        }
    }

    /// `handleDownloadEml`: written to Downloads, and the desktop's words for it shown as they
    /// are (`toast.success(res)`, in Chinese whatever the interface language, as in the app).
    fn download_eml(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.last_message().map(|m| m.id.clone()) else { return };
        let Some(core) = self.mailbox.core.clone() else {
            // The sample mailbox stores nothing to export (the desktop's answer for that).
            let text = self.lang.diagnostic("未找到该邮件记录");
            return self.toast(ToastKind::Error, text, None, cx);
        };
        let export = cx.background_executor().spawn(async move { core.export_message_eml(&id).map_err(|e| e.message().to_owned()) });
        cx.spawn(async move |this, cx| {
            let result = export.await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(text) => app.toast(ToastKind::Success, text, None, cx),
                Err(e) => {
                    let text = app.lang.diagnostic(&e);
                    app.toast(ToastKind::Error, text, None, cx)
                }
            });
        })
        .detach();
    }

    /// `handleViewRawSource`.
    fn view_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(message) = self.last_message().cloned() else { return };
        let Some(thread) = self.selected_thread().cloned() else { return };
        let text = match &self.mailbox.core {
            Some(core) => core.message_raw_source(&message.id).map_err(|e| e.message().to_owned()),
            // The sample mailbox: the message as ui-reference serves it (its fixture body).
            None => {
                let mut message = message.clone();
                if let crate::model::BodyRead::Ready(html) = self.mailbox.read_message_body(&thread, &message) {
                    message.html_body = html;
                }
                Ok(waftmail_core::message_eml(&message))
            }
        };
        match text {
            Ok(text) => {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                self.reader.files.source = Some(SourceView {
                    thread_id: thread.id.clone(),
                    shown: pre_text(&text).into(),
                    text,
                    copied: None,
                    scroll: ScrollHandle::new(),
                    selection: selectable(),
                    focus,
                    opened: Instant::now(),
                    closed: None,
                });
                cx.notify();
            }
            Err(e) => {
                let text = self.lang.diagnostic(&e);
                self.toast(ToastKind::Error, text, None, cx);
            }
        }
    }

    /// 复制源码: on the clipboard, 已复制 for 1.5 s, and "已复制导出正文".
    fn copy_source(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.reader.files.source.as_mut() else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(source.text.clone()));
        let at = Instant::now();
        source.copied = Some(at);
        let title = self.lang.t("已复制导出正文");
        self.toast(ToastKind::Success, title, None, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            let _ = this.update(cx, |app, cx| {
                if let Some(source) = app.reader.files.source.as_mut().filter(|s| s.copied == Some(at)) {
                    source.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// ⌘C in the preview: the selected source, as shown.
    fn copy_source_selection(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.reader.files.source.as_ref() else { return };
        if let Some(text) = source.selection.borrow().selected() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// `handlePrintOrPdf`: the newest message read again (with its pictures' previews), the
    /// print document made from it, written as a PDF in the background and handed to the print
    /// panel (in end-to-end runs, written to the file they asked for).
    fn print_last_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(message) = self.last_message().cloned() else { return };
        let Some(thread) = self.selected_thread().cloned() else { return };
        if !cfg!(any(target_os = "macos", windows, target_os = "linux")) && self.reader.files.print_to.is_none() {
            // No print path on this system.
            return self.run_menu_action(MenuAction::Pending("print"), window, cx);
        }
        let read = self.print_body(&thread, &message);
        cx.spawn_in(window, async move |this, cx| {
            let body = read.await;
            let _ = this.update_in(cx, |app, window, cx| {
                // The conversation changed while its body was read: nothing is printed.
                if app.selected.as_deref() != Some(thread.id.as_str()) {
                    return;
                }
                match body {
                    Ok((html, previews)) => app.print_document(&thread.subject, &message, &html, &previews, window, cx),
                    Err(e) => {
                        let text = app.lang.diagnostic(&e);
                        app.toast(ToastKind::Error, text, None, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// `readMessageBody(lastMessage)`: the body as stored and the pictures' previews by
    /// attachment (`inlinePreviews`); a body storage cleanup removed is downloaded again while
    /// the mail code runs, as the reader does.
    fn print_body(
        &self,
        thread: &crate::model::Thread,
        message: &MessageDetail,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(String, std::collections::HashMap<String, String>), String>>>> {
        let shown = |html: String, text: String| if html.is_empty() { text } else { html };
        let core = match (&thread.body, &self.mailbox.core) {
            // Sample mode: the conversation's fixture file.
            (BodySource::File(path), _) => {
                let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
                return Box::pin(async move { read.map(|html| (html, Default::default())) });
            }
            (_, None) => return Box::pin(async { Err("no mail core".to_owned()) }),
            (_, Some(core)) => core.clone(),
        };
        let Some(version) = message.body_version else {
            let html = shown(message.html_body.clone(), message.text_body.clone());
            return Box::pin(async move { Ok((html, Default::default())) });
        };
        let id = message.id.clone();
        Box::pin(async move {
            let body = if core.mail_started() {
                core.load_message_body(&id, version).await
            } else {
                core.get_message_body(&id, version)
            };
            match body {
                Ok(Some(body)) => Ok((shown(body.html_body, body.text_body), body.inline_previews)),
                Ok(None) => Err("邮件内容已更新，请刷新后重试".to_owned()),
                Err(e) => Err(e.message().to_owned()),
            }
        })
    }

    /// The print document for `message`, written as a PDF off the main thread, then printed.
    fn print_document(
        &mut self,
        subject: &str,
        message: &MessageDetail,
        html: &str,
        previews: &std::collections::HashMap<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // `sanitizeMessageHtml(withBody, { allowRemoteImages: false, blockTrackers })`, with the
        // attachments' previews for `cid:` pictures.
        let attachments: Vec<InlineAttachment> = message
            .attachments
            .iter()
            .map(|a| InlineAttachment {
                content_id: a.content_id.clone(),
                preview_data_url: previews.get(&a.id).cloned().or_else(|| a.preview_data_url.clone()),
            })
            .collect();
        let sanitized = sanitize_email_html(
            html,
            &SanitizeOptions { allow_remote_images: false, block_trackers: self.settings.values.block_trackers, attachments: &attachments },
        );
        let document = print::print_document(self.lang, subject, message, &sanitized.html);
        let title = print::print_title(subject);
        let test_out = self.reader.files.print_to.clone();
        #[cfg(any(windows, target_os = "linux"))]
        if test_out.is_none() {
            return self.print_with_dialog(document, title, window, cx);
        }
        // The paper and margins the system prints with (read on the main thread).
        let setup = waftmail_mail_print::PageSetup::system();
        let out = test_out.clone().unwrap_or_else(print_file);
        let written = {
            let (out, title) = (out.clone(), title.clone());
            cx.background_executor().spawn(async move { waftmail_mail_print::write_pdf(&document, &setup, &title, &out) })
        };
        let _ = window;
        cx.spawn(async move |this, cx| {
            let written = written.await;
            let _ = this.update(cx, |app, cx| {
                match (&written, test_out) {
                    (Ok(printed), Some(_)) => {
                        println!("[reader-files] printed {} page(s) to {}", printed.pages, out.display());
                        app.reader.files.printed = Some(Ok(printed.pages));
                    }
                    (Err(e), Some(_)) => app.reader.files.printed = Some(Err(e.clone())),
                    (Ok(_), None) => {
                        #[cfg(target_os = "macos")]
                        if let Err(e) = waftmail_mail_print::show_print_panel(&out, &title) {
                            let text = app.lang.diagnostic(&e);
                            app.toast(ToastKind::Error, text, None, cx);
                        }
                    }
                    (Err(e), None) => {
                        let text = app.lang.diagnostic(e);
                        app.toast(ToastKind::Error, text, None, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Windows and Linux: the system's print dialog, then the pages sent to the printer chosen
    /// (crates/mail-print), on a thread of its own so the window keeps answering while the
    /// dialog is up. Cancelling prints nothing; a failure is a toast. Linux without a print
    /// portal: the pages written as a PDF and opened with the system's viewer, to print there.
    #[cfg(any(windows, target_os = "linux"))]
    fn print_with_dialog(&mut self, document: String, title: String, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        let job = {
            let owner = crate::system::window::native_hwnd(window);
            move || waftmail_mail_print::windows::print(owner, &document, &title).map(|_| None)
        };
        #[cfg(target_os = "linux")]
        let job = {
            use waftmail_mail_print::linux::Outcome;
            let parent = x11_window(window);
            move || {
                let pdf = print_file();
                match futures::executor::block_on(waftmail_mail_print::linux::print(&document, &title, &pdf, parent))? {
                    Outcome::Printed(_) | Outcome::Cancelled => Ok(None),
                    Outcome::NoPortal(why) => {
                        eprintln!("[print] {why}; opening the PDF instead");
                        waftmail_mail_print::write_pdf(&document, &waftmail_mail_print::PageSetup::a4(), &title, &pdf).map(|_| Some(pdf))
                    }
                }
            }
        };
        let (sender, receiver) = futures::channel::oneshot::channel::<Result<Option<PathBuf>, String>>();
        let spawned = std::thread::Builder::new().name("print".into()).spawn(move || {
            let _ = sender.send(job());
        });
        if let Err(e) = spawned {
            let text = self.lang.diagnostic(&e.to_string());
            return self.toast(ToastKind::Error, text, None, cx);
        }
        cx.spawn(async move |this, cx| {
            let Ok(done) = receiver.await else { return };
            let _ = this.update(cx, |app, cx| match done {
                Ok(None) => {}
                Ok(Some(pdf)) => {
                    if !captured(format!("open: {}", pdf.display())) {
                        cx.open_with_system(&pdf);
                    }
                }
                Err(e) => {
                    let text = app.lang.diagnostic(&e);
                    app.toast(ToastKind::Error, text, None, cx);
                }
            });
        })
        .detach();
    }

    /// `handleUnsubscribe`. While a request is on its way a toast says so (正在退订…), and what
    /// came of it takes that toast's place.
    fn unsubscribe(&mut self, message_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.reader.files.unsubscribing.is_some() {
            return;
        }
        let Some(thread_id) = self.selected.clone() else { return };
        let message = self.reader.thread.as_ref().and_then(|v| v.cards.iter().find(|c| c.msg.id == message_id)).map(|c| c.msg.clone());
        let Some(message) = message else { return };
        let Some(core) = self.mailbox.core.clone() else {
            let text = self.lang.diagnostic("找不到原邮件");
            return self.toast(ToastKind::Error, text, None, cx);
        };
        self.reader.files.unsubscribing = Some(message_id.clone());
        let key = format!("unsubscribe:{message_id}");
        if waftmail_core::unsubscribe_way(&message) == Some(UnsubscribeWay::OneClick) {
            self.toast_keyed(&key, ToastKind::Loading, self.lang.t("正在退订…"), None, cx);
        }
        cx.notify();
        let task = core.unsubscribe_message(&message_id);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.reader.files.unsubscribing = None;
                let lang = app.lang;
                match outcome {
                    Ok(UnsubscribeOutcome::Unsubscribed) => {
                        // `mutateThreads([threadId], "archive", { silent: true })`.
                        let archived = app.apply_quietly(vec![thread_id.clone()], ThreadAction::Archive, cx);
                        let title = lang.t(if archived { "已退订，邮件已归档" } else { "已退订" });
                        let undo = archived.then(|| (lang.t("撤销"), MenuAction::Undo(vec![thread_id], ThreadAction::Unarchive)));
                        app.settle_toast_with(Some(&key), ToastKind::Success, title, None, undo, cx);
                    }
                    Ok(UnsubscribeOutcome::OpenPage { url, one_click_failed }) => {
                        if one_click_failed {
                            app.settle_toast(&key, ToastKind::Info, lang.t("未能直接退订，已改为打开退订页面"), cx);
                        } else {
                            app.dismiss_toast(&key, cx);
                        }
                        app.reader.link_source = Some(message.id.clone());
                        app.activate_link(LinkHit { href: url, label: lang.t("退订") }, window, cx);
                    }
                    Ok(UnsubscribeOutcome::ComposeMail { to, subject, body }) => {
                        app.dismiss_toast(&key, cx);
                        let partial = crate::compose::ComposePartial {
                            mode: Some(crate::compose::ComposeMode::New),
                            account_id: Some(message.account_id.clone()),
                            to: Some(to),
                            subject: Some(subject),
                            html_body: Some(crate::compose::reply::escape_text(&body).replace('\n', "<br/>")),
                            ..Default::default()
                        };
                        app.open_compose(partial, None, window, cx);
                    }
                    Err(e) => {
                        let text = lang.diagnostic(e.message());
                        app.settle_toast(&key, ToastKind::Error, text, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether 退订 is working on this message (`unsubscribing`).
    pub(crate) fn unsubscribing(&self, message_id: &str) -> bool {
        self.reader.files.unsubscribing.as_deref() == Some(message_id)
    }

    /// 查看导出正文's modal, while its conversation is open.
    pub(crate) fn render_source_modal(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let source = self.reader.files.source.as_ref().filter(|s| Some(&s.thread_id) == self.selected.as_ref())?;
        let t = self.theme();
        let lang = self.lang;
        let now = Instant::now();
        let (backdrop, opacity, rise, moving) = presence(source.opened, source.closed, now);
        if moving {
            window.request_animation_frame();
        }
        let viewport = window.viewport_size();
        // `p-6` around `w-full max-w-[740px] max-h-[82vh]`.
        let width = (f32::from(viewport.width) - 48.).min(740.);
        let max_height = f32::from(viewport.height) * 0.82;
        let copied = source.copied.is_some();
        let copy_icon = if copied { icon("check", 14., t.green) } else { icon("copy", 14., t.ink) };
        // Both as wide as the widest label either shows (已复制 too), an icon and its gap, the
        // padding and the border: copying changes no sizes. The title wraps instead of them.
        let least = px(labels_width(window, &[&lang.t("复制源码"), &lang.t("已复制"), &lang.t("下载 .eml")], 12., FontWeight::MEDIUM) + 42.);
        let header = div()
            .h(px(48.))
            .flex_none()
            .px(px(16.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.ink)
                    .child(icon("file-code2", 16., t.accent))
                    .child(div().min_w_0().child(lang.t("邮件正文导出预览（不含附件和原始投递头）"))),
            )
            .child(
                div()
                    .flex_none()
                    .ml(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        equal_buttons(2, 6.)
                            .child(
                                press_button(t, "source-copy", lang.t(if copied { "已复制" } else { "复制源码" }), Some(copy_icon.into_any_element()), Variant::Subtle, Size::Sm, false, None, false)
                                    .min_w(least)
                                    .on_click(cx.listener(|app, _, _, cx| app.copy_source(cx))),
                            )
                            .child(
                                press_button(t, "source-download", lang.t("下载 .eml"), Some(icon("file-down", 14., t.ink).into_any_element()), Variant::Subtle, Size::Sm, false, None, false)
                                    .min_w(least)
                                    .on_click(cx.listener(|app, _, _, cx| app.download_eml(cx))),
                            ),
                    )
                    .child(
                        // `PressButton size="icon"` (ghost) with X.
                        div()
                            .id("source-close")
                            .flex_none()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .hover(|s| s.bg(t.wash))
                            .child(icon("x", 16., t.ink_2))
                            .on_click(cx.listener(|app, _, window, cx| app.run_file_action(FileAction::CloseSource, window, cx))),
                    ),
            );
        let scroll = Source::Div(&source.scroll);
        let pre = div()
            .relative()
            .flex_shrink_1()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .bg(t.list_bg)
            .child(
                div()
                    .id("source-text")
                    .flex_shrink_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .track_scroll(&source.scroll)
                    .pt(px(16.))
                    .pb(px(16.))
                    // `p-4`. WebKit breaks the lines as if the 10px scrollbar weren't there (its
                    // 99-character lines are 703.8px in a 696px box), so the gutter isn't taken
                    // off; the scrollbar is drawn over the padding.
                    .pl(px(16.))
                    .pr(px(16.))
                    .font_family(MONO)
                    .text_size(px(11.5))
                    // `leading-[1.6]`: 18.4px as WebKit keeps it, in 1/64 px units rounded down
                    // (LayoutUnit), 18.390625. With 18.4 every line sat 0.009px lower than
                    // WebKit's, and from the ninth line on some rounded to the next pixel row.
                    .line_height(px((11.5 * 1.6 * 64f32).floor() / 64.))
                    .text_color(t.ink_2)
                    .break_all()
                    .child(selectable_text("source-selectable", &source.selection, source.shown.clone(), &source.focus, t, window)),
            )
            .children(scrollbar(t, scroll, 0.));
        let sheet = div()
            .id("source-sheet")
            .relative()
            .top(px(rise))
            .opacity(opacity)
            .w(px(width))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .shadow(shadows(&t.modal_shadow))
            // `onClick={(e) => e.stopPropagation()}`: presses inside don't reach the backdrop.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(pre);
        Some(
            deferred(
                div()
                    .id("source-layer")
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(24.))
                    .opacity(backdrop)
                    .bg(SCRIM)
                    .backdrop_blur(px(4.))
                    .occlude()
                    .track_focus(&source.focus)
                    .on_action(cx.listener(|app, _: &super::super::Copy, _, cx| app.copy_source_selection(cx)))
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _, window, cx| app.run_file_action(FileAction::CloseSource, window, cx)))
                    .child(sheet),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

/// The app's X11 window, which the print portal's dialog is put over (none on Wayland).
#[cfg(target_os = "linux")]
fn x11_window(window: &Window) -> Option<u64> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Xlib(handle)) => Some(handle.window as u64),
        Ok(RawWindowHandle::Xcb(handle)) => Some(handle.window.get() as u64),
        _ => None,
    }
}

/// Where a print's PDF goes until the print panel is done with it: the system's temporary
/// folder, the files of earlier prints removed once they are an hour old.
fn print_file() -> PathBuf {
    let dir = std::env::temp_dir().join("waftmail-print");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(3600));
            if old {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    dir.join(format!("{}.pdf", uuid::Uuid::new_v4()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modals_come_in_and_leave_as_animate_presence_plays_them() {
        let at = |ms: u64, from: Instant| from + Duration::from_millis(ms);
        let t0 = Instant::now();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        // In: from nothing and 8px down, settled after a while.
        let (backdrop, opacity, rise, moving) = presence(t0, None, t0);
        assert!(near(backdrop, 0.) && near(opacity, 0.) && near(rise, 8.) && moving);
        let (backdrop, opacity, rise, _) = presence(t0, None, at(70, t0));
        assert!(backdrop > 0. && backdrop < 1. && opacity > 0. && opacity < 1. && rise > 0. && rise < 8., "{backdrop} {opacity} {rise}");
        assert_eq!(presence(t0, None, at(2000, t0)), (1., 1., 0., false));
        // Out: to nothing and 6px down.
        let closed = at(2000, t0);
        let (backdrop, opacity, rise, moving) = presence(t0, Some(closed), at(70, closed));
        assert!(backdrop < 1. && opacity < 1. && rise > 0. && rise < 6. && moving, "{backdrop} {opacity} {rise}");
        assert_eq!(presence(t0, Some(closed), at(2000, closed)), (0., 0., 6., false));
        // Closed halfway in: it turns back from where it was, not from the open state.
        let early = at(40, t0);
        let (_, was, _, _) = presence(t0, None, early);
        let (_, opacity, _, _) = presence(t0, Some(early), at(16, early));
        assert!(opacity < 1. && opacity < was + 0.2, "{was} {opacity}");
        // Reduce Motion: the offset jumps, the opacities still move.
        crate::motion::with_reduced_motion(true, || {
            let (backdrop, opacity, rise, moving) = presence(t0, None, at(40, t0));
            assert!(near(rise, 0.) && backdrop > 0. && backdrop < 1. && opacity > 0. && opacity < 1. && moving, "{backdrop} {opacity} {rise}");
            let (_, opacity, rise, _) = presence(t0, Some(closed), at(40, closed));
            assert!(near(rise, 6.) && opacity > 0. && opacity < 1., "{opacity} {rise}");
        });
    }

    #[test]
    fn only_https_unsubscribe_pages_are_offered() {
        let mut m = waftmail_core::models::MessageDetail {
            id: String::new(),
            thread_id: String::new(),
            account_id: String::new(),
            remote_uid: None,
            rfc_message_id: String::new(),
            subject: String::new(),
            snippet: String::new(),
            from: waftmail_core::models::Participant { name: String::new(), email: String::new() },
            reply_to: None,
            security_analysis: None,
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            date: 0,
            is_unread: false,
            is_starred: false,
            is_answered: false,
            is_sent: false,
            is_draft: false,
            is_spam: false,
            body_version: None,
            html_body: String::new(),
            text_body: String::new(),
            tracker_count: 0,
            tracker_vendors: Vec::new(),
            otp_code: None,
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            attachments: Vec::new(),
            local_state: None,
        };
        let url = |m: &mut waftmail_core::models::MessageDetail, header: &str| {
            m.list_unsubscribe = Some(header.to_owned());
            unsubscribe_url(m)
        };
        assert_eq!(url(&mut m, "<mailto:leave@x.test>, <HTTPS://x.test/u?a=1>").as_deref(), Some("HTTPS://x.test/u?a=1"));
        assert_eq!(url(&mut m, "<https://x.test/u>,<https://y.test/>").as_deref(), Some("https://x.test/u"));
        assert_eq!(url(&mut m, "<http://x.test/u>, <mailto:leave@x.test>"), None);
        m.list_unsubscribe = None;
        assert_eq!(unsubscribe_url(&m), None);
    }

    #[test]
    fn the_source_shows_each_crlf_as_one_line_break_and_nothing_else() {
        assert_eq!(pre_text("From: a\r\n\r\n中文\r\n"), "From: a\n\n中文\n");
        // No break characters of its own (`break-all` is the style's), and a mail's own
        // zero-width space stays, to be copied as WebKit copies it.
        assert_eq!(pre_text("ab\u{200B}c"), "ab\u{200B}c");
    }
}
