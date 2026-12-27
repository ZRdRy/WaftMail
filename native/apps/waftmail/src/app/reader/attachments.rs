//! What the reader does with attachments (`AttachmentList` in ThreadReader.tsx,
//! lib/attachmentActions.ts, `openMailAttachment` in lib/mailConfirmation.ts):
//!
//! - a click on a card opens a raster picture (PNG, JPEG, GIF, WebP, AVIF data URL, as
//!   `canPreviewImage` decides; AVIF decoded by crates/avif) in the preview modal, and hands any other file to the system's
//!   app (`open_attachment`), asking first when the desktop gives a reason ("用系统应用打开附件？");
//!   then "已交给系统应用打开";
//! - 保存至下载 (a card's hover button, the preview's) and 全部保存 save copies in Downloads one
//!   after another (`save_attachment_to_downloads`), with "正在保存 {0} 个附件…" while several
//!   are saved, then one toast offering 在访达中显示 (在资源管理器中显示 on Windows, 在文件夹中
//!   显示 elsewhere), which selects the saved files;
//! - a card works one thing at a time (`busy`: a spinner in its icon, its save button hidden,
//!   全部保存 dimmed), the preview's two buttons too (`attBusy`), including while the risk
//!   question is asked.
//!
//! The preview modal (`previewAttachment`): the name, `{mime} · {size}`, the picture (at most
//! 340px tall, `object-contain`), 保存至下载 and 打开文件; a press on the backdrop or 关闭 closes
//! it. Like the app's, it has no key of its own (no Escape).

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use gpui::{deferred, div, img, prelude::*, px, Context, FontWeight, ImageFormat, MouseButton, ObjectFit, Window};
use waftmail_core::models::AttachmentInfo;

use super::super::confirm::ConfirmState;
use super::super::mail::controls::{press_button, Size, Variant};
use super::super::thread_reader::format_bytes;
use super::super::toast::ToastKind;
use super::super::{MenuAction, WaftApp};
use super::export::{presence, FileAction, SCRIM};
use crate::theme::shadows;
use crate::widgets::{equal_buttons, icon, labels_width};

/// Behind a picture in the dark. It only shows through the holes of one that has any, such as a
/// logo drawn for light paper: both black and white can be seen on it.
const BEHIND_PICTURE: gpui::Rgba = gpui::Rgba { r: 0.557, g: 0.557, b: 0.576, a: 1. };

/// The image preview.
pub(crate) struct PreviewView {
    /// The conversation it was opened in; it closes when another one is opened.
    pub thread_id: String,
    /// The attachment, with its preview (`previewDataUrl`).
    pub attachment: AttachmentInfo,
    /// The picture, decoded from the preview, and its size in pixels (an AVIF one once it has
    /// been decoded, off the main thread).
    picture: Option<(gpui::ImageSource, (f32, f32))>,
    opened: Instant,
    /// Leaving (its exit playing) since then.
    closed: Option<Instant>,
}

impl PreviewView {
    /// The picture's size in pixels, once decoded.
    pub(crate) fn picture_size(&self) -> Option<(f32, f32)> {
        self.picture.as_ref().map(|p| p.1)
    }
}

/// `canPreviewImage`: a raster picture's data URL (`/^data:image\/(?:png|jpe?g|gif|webp|avif);base64,/i`).
pub(crate) fn can_preview_image(data_url: &str) -> bool {
    picture_format(data_url).is_some()
}

/// The picture type of a previewable data URL, and where its base64 starts.
fn picture_format(data_url: &str) -> Option<(&'static str, usize)> {
    let head = data_url.get(..data_url.find(',')? + 1)?.to_ascii_lowercase();
    let kind = head.strip_prefix("data:image/")?.strip_suffix(";base64,")?;
    let format = match kind {
        "png" => "png",
        "jpg" | "jpeg" => "jpeg",
        "gif" => "gif",
        "webp" => "webp",
        "avif" => "avif",
        _ => return None,
    };
    Some((format, head.len()))
}

/// The bytes of a previewable data URL, and its picture type.
fn picture_bytes(data_url: &str) -> Option<(&'static str, Vec<u8>)> {
    use base64::Engine;
    let (kind, start) = picture_format(data_url)?;
    Some((kind, base64::engine::general_purpose::STANDARD.decode(data_url[start..].trim()).ok()?))
}

/// The picture of a previewable data URL, for GPUI, with its size: PNG, JPEG, GIF and WebP,
/// which GPUI decodes as it draws them. AVIF is decoded here ([`decode_avif`]), off the main
/// thread.
fn decode_picture(data_url: &str) -> Option<(gpui::ImageSource, (f32, f32))> {
    let (kind, bytes) = picture_bytes(data_url)?;
    let format = match kind {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        _ => return None,
    };
    let size = picture_size(&bytes)?;
    Some((Arc::new(gpui::Image::from_bytes(format, bytes)).into(), size))
}

/// An AVIF data URL's picture (WebKit and WebView2 show them; GPUI doesn't read AVIF), as
/// straight-alpha RGBA, with its size. `None` when it isn't one or doesn't decode. Decoded in
/// a child process (this executable with `waftmail_avif::CHILD_ARG`, see main.rs): the AV1
/// decoder can abort its process on a damaged file.
pub(super) fn decode_avif(data_url: &str) -> Option<waftmail_avif::Picture> {
    let me = std::env::current_exe().ok()?;
    decode_avif_with(data_url, |bytes| waftmail_avif::decode_in_child(bytes, &me, &[waftmail_avif::CHILD_ARG]))
}

fn decode_avif_with(
    data_url: &str,
    decode: impl FnOnce(&[u8]) -> Result<waftmail_avif::Picture, waftmail_avif::Error>,
) -> Option<waftmail_avif::Picture> {
    let (kind, bytes) = picture_bytes(data_url)?;
    if kind != "avif" {
        return None;
    }
    decode(&bytes).map_err(|e| eprintln!("[preview] {e}")).ok()
}

/// A decoded AVIF picture, for GPUI.
fn avif_image(picture: waftmail_avif::Picture) -> Option<(gpui::ImageSource, (f32, f32))> {
    let size = (picture.width as f32, picture.height as f32);
    let pixels = gpui::SharedPixels::new(picture.width, picture.height, Arc::new(picture.rgba), gpui::ChannelOrder::Rgba, false)?;
    Some((Arc::new(gpui::RenderImage::from_shared(pixels)).into(), size))
}

/// A PNG's, GIF's, JPEG's or WebP's width and height, from its header.
fn picture_size(b: &[u8]) -> Option<(f32, f32)> {
    let be16 = |i: usize| Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as f32);
    let le16 = |i: usize| Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as f32);
    let be32 = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as f32);
    let le24 = |i: usize| Some((*b.get(i)? as u32 | (*b.get(i + 1)? as u32) << 8 | (*b.get(i + 2)? as u32) << 16) as f32);
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((be32(16)?, be32(20)?));
    }
    if b.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?));
    }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        return match b.get(12..16)? {
            b"VP8X" => Some((le24(24)? + 1., le24(27)? + 1.)),
            b"VP8L" => {
                let bits = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
                Some(((bits & 0x3fff) as f32 + 1., ((bits >> 14) & 0x3fff) as f32 + 1.))
            }
            b"VP8 " => Some(((le16(26)? as u32 & 0x3fff) as f32, (le16(28)? as u32 & 0x3fff) as f32)),
            _ => None,
        };
    }
    if b.starts_with(&[0xff, 0xd8]) {
        let mut i = 2;
        while i + 9 < b.len() {
            if b[i] != 0xff {
                i += 1;
                continue;
            }
            let marker = b[i + 1];
            // The start of frame markers (not DHT, JPG, DAC) hold the height, then the width.
            if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                return Some((be16(i + 7)?, be16(i + 5)?));
            }
            i += 2 + be16(i + 2)? as usize;
        }
    }
    None
}

/// Each system names its file manager differently (`revealLabel`).
fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "在访达中显示"
    } else if cfg!(target_os = "windows") {
        "在资源管理器中显示"
    } else {
        "在文件夹中显示"
    }
}

type PreviewRead = Pin<Box<dyn Future<Output = Option<String>>>>;

impl WaftApp {
    /// The attachment open waiting on the risk question, and whether it came from the preview.
    fn asked_open(&self) -> Option<(&AttachmentInfo, bool)> {
        match &self.confirm.as_ref()?.on_accept {
            MenuAction::ReaderFile(FileAction::OpenAttachment { attachment, confirmed: true, from_preview }) => Some((attachment, *from_preview)),
            _ => None,
        }
    }

    /// Whether a card of the attachment list is working (`busy.has(att.id)`).
    pub(crate) fn attachment_busy(&self, id: &str) -> bool {
        self.reader.files.busy.contains(id) || self.asked_open().is_some_and(|(a, from_preview)| !from_preview && a.id == id)
    }

    /// The preview's buttons are disabled (`attBusy`).
    fn preview_busy(&self) -> bool {
        self.reader.files.preview_busy || self.asked_open().is_some_and(|(_, from_preview)| from_preview)
    }

    /// The previews the body of the attachment's message comes with (`inlinePreviews`), as the
    /// reader reads it; `None` when it has none for this attachment.
    fn read_preview(&self, attachment: &AttachmentInfo) -> PreviewRead {
        if let Some(url) = attachment.preview_data_url.clone() {
            return Box::pin(async move { Some(url) });
        }
        let message = self
            .reader
            .thread
            .as_ref()
            .and_then(|v| v.cards.iter().find(|c| c.msg.attachments.iter().any(|a| a.id == attachment.id)))
            .map(|c| (c.msg.id.clone(), c.msg.body_version));
        let (Some(core), Some((message_id, Some(version)))) = (self.mailbox.core.clone(), message) else {
            return Box::pin(async { None });
        };
        let id = attachment.id.clone();
        Box::pin(async move {
            let body = if core.mail_started() {
                core.load_message_body(&message_id, version).await
            } else {
                core.get_message_body(&message_id, version)
            };
            body.ok().flatten().and_then(|mut b: waftmail_core::MessageBody| b.inline_previews.remove(&id))
        })
    }

    /// A card's click, the preview's 打开文件, or the confirmed open.
    pub(super) fn open_attachment(&mut self, attachment: AttachmentInfo, confirmed: bool, from_preview: bool, window: &mut Window, cx: &mut Context<Self>) {
        if from_preview && self.preview_busy() && !confirmed {
            return;
        }
        if !from_preview && !confirmed {
            if self.attachment_busy(&attachment.id) {
                return;
            }
            // A picture opens in the preview (`canPreviewImage(att) ? onPreview(att) : …`).
            let read = self.read_preview(&attachment);
            cx.spawn_in(window, async move |this, cx| {
                let url = read.await;
                let _ = this.update_in(cx, |app, window, cx| match url.filter(|u| can_preview_image(u)) {
                    Some(url) => app.show_preview(attachment, url, cx),
                    None => app.hand_to_system(attachment, false, false, window, cx),
                });
            })
            .detach();
            return;
        }
        self.hand_to_system(attachment, confirmed, from_preview, window, cx);
    }

    /// The backdrop clicked or ✕: the preview leaves, and is dropped once its exit has played
    /// (unless another one was opened meanwhile).
    pub(super) fn close_preview(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.reader.files.preview.as_mut().filter(|p| p.closed.is_none()) else { return };
        let (opened, closed) = (preview.opened, Instant::now());
        preview.closed = Some(closed);
        super::export::after_exit(opened, closed, move |app| {
            if app.reader.files.preview.as_ref().is_some_and(|p| p.closed == Some(closed)) {
                app.reader.files.preview = None;
            }
        }, cx);
        cx.notify();
    }

    fn show_preview(&mut self, mut attachment: AttachmentInfo, url: String, cx: &mut Context<Self>) {
        let Some(thread_id) = self.selected.clone() else { return };
        let picture = decode_picture(&url);
        let avif = (picture.is_none() && picture_format(&url).is_some_and(|(kind, _)| kind == "avif")).then(|| url.clone());
        attachment.preview_data_url = Some(url);
        let opened = Instant::now();
        self.reader.files.preview = Some(PreviewView { thread_id, attachment, picture, opened, closed: None });
        // An AVIF picture comes in once decoded, as a browser shows an <img> once it has it.
        if let Some(url) = avif {
            let decoding = cx.background_spawn(async move { decode_avif(&url) });
            cx.spawn(async move |this, cx| {
                let Some(picture) = decoding.await else { return };
                let _ = this.update(cx, |app, cx| {
                    if let Some(preview) = app.reader.files.preview.as_mut().filter(|p| p.opened == opened && p.picture.is_none()) {
                        preview.picture = avif_image(picture);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn set_open_busy(&mut self, id: &str, from_preview: bool, busy: bool) {
        let files = &mut self.reader.files;
        match (from_preview, busy) {
            (true, b) => files.preview_busy = b,
            (false, true) => {
                files.busy.insert(id.to_owned());
            }
            (false, false) => {
                files.busy.remove(id);
            }
        }
    }

    /// `openMailAttachment`: the desktop's risk check first; with a reason, the question, and
    /// only then the file handed to the system's app.
    fn hand_to_system(&mut self, attachment: AttachmentInfo, confirmed: bool, from_preview: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang;
        let Some(core) = self.mailbox.core.clone() else {
            // The sample mailbox: the desktop's reasons for the name and type, and nothing to open.
            match waftmail_core::attachment_open_warning(&attachment.filename, &attachment.mime_type).filter(|_| !confirmed) {
                Some(reason) => self.ask_to_open(attachment, reason.to_owned(), from_preview, window, cx),
                None => self.toast(ToastKind::Info, lang.diagnostic("未找到该附件记录"), None, cx),
            }
            return;
        };
        self.set_open_busy(&attachment.id, from_preview, true);
        cx.notify();
        let open = core.open_attachment(&attachment.id, confirmed);
        cx.spawn_in(window, async move |this, cx| {
            let result = open.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.set_open_busy(&attachment.id, from_preview, false);
                match result {
                    Ok(Some(reason)) => app.ask_to_open(attachment, reason, from_preview, window, cx),
                    Ok(None) => app.toast(ToastKind::Success, lang.t("已交给系统应用打开"), None, cx),
                    Err(e) => {
                        let text = lang.diagnostic(e.message());
                        app.toast(ToastKind::Info, text, None, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "用系统应用打开附件？" with the reason, the file's name and type.
    fn ask_to_open(&mut self, attachment: AttachmentInfo, reason: String, from_preview: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang;
        let state = ConfirmState {
            title: lang.t("用系统应用打开附件？"),
            reason: lang.diagnostic(&reason),
            rows: vec![(lang.t("文件名"), attachment.filename.clone()), (lang.t("文件类型"), attachment.mime_type.clone())],
            cancel: lang.t("返回邮件"),
            accept: lang.t("继续打开"),
            on_accept: MenuAction::ReaderFile(FileAction::OpenAttachment { attachment, confirmed: true, from_preview }),
            focused: 0,
            keyboard: false,
            focus: cx.focus_handle(),
        };
        self.ask(state, window, cx);
    }

    /// `saveAttachments`: one after another, then one toast (`toast.loading` first for several,
    /// replaced in place).
    pub(super) fn save_attachments(&mut self, attachments: Vec<AttachmentInfo>, from_preview: bool, cx: &mut Context<Self>) {
        if attachments.is_empty() {
            return;
        }
        let busy = if from_preview { self.preview_busy() } else { attachments.iter().any(|a| self.attachment_busy(&a.id)) };
        if busy {
            return;
        }
        let lang = self.lang;
        let ids: Vec<String> = attachments.iter().map(|a| a.id.clone()).collect();
        if from_preview {
            self.reader.files.preview_busy = true;
        } else {
            self.reader.files.busy.extend(ids.iter().cloned());
        }
        let many = attachments.len() > 1;
        let key = format!("save-attachments-{}", ids.join(","));
        if many {
            let title = lang.tf("正在保存 {0} 个附件…", &[&attachments.len().to_string()]);
            self.toast_keyed(&key, ToastKind::Loading, title, None, cx);
        }
        cx.notify();
        let core = self.mailbox.core.clone();
        cx.spawn(async move |this, cx| {
            let mut saved: Vec<(PathBuf, String)> = Vec::new();
            let mut failure: Option<String> = None;
            let mut failed = 0;
            for attachment in &attachments {
                let result = match &core {
                    Some(core) => core.save_attachment_to_downloads(&attachment.id).await.map_err(|e| e.message().to_owned()),
                    // The sample mailbox keeps no files (the desktop's answer for that).
                    None => Err("未找到该附件记录".to_owned()),
                };
                match result {
                    Ok(file) => saved.push((PathBuf::from(file.path), file.name)),
                    Err(e) => {
                        failed += 1;
                        failure = Some(e);
                    }
                }
            }
            let _ = this.update(cx, |app, cx| {
                if from_preview {
                    app.reader.files.preview_busy = false;
                } else {
                    for id in &ids {
                        app.reader.files.busy.remove(id);
                    }
                }
                let reveal = (!saved.is_empty())
                    .then(|| (lang.t(reveal_label()), MenuAction::ReaderFile(FileAction::Reveal(saved.iter().map(|(p, _)| p.clone()).collect()))));
                let progress = many.then_some(key.as_str());
                let failure = failure.map(|e| lang.diagnostic(&e)).unwrap_or_default();
                if failed == 0 {
                    let title = if many {
                        lang.tf("已保存 {0} 个附件到下载文件夹", &[&saved.len().to_string()])
                    } else {
                        lang.tf("已保存到下载文件夹：{0}", &[&saved[0].1])
                    };
                    app.settle_toast_with(progress, ToastKind::Success, title, None, reveal, cx);
                } else if !saved.is_empty() {
                    let title = lang.tf("已保存 {0} 个附件，{1} 个未能保存", &[&saved.len().to_string(), &failed.to_string()]);
                    app.settle_toast_with(progress, ToastKind::Warning, title, Some(failure), reveal, cx);
                } else {
                    app.settle_toast_with(progress, ToastKind::Info, failure, None, None, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The image preview, while its conversation is open.
    pub(crate) fn render_attachment_preview(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let preview = self.reader.files.preview.as_ref().filter(|p| Some(&p.thread_id) == self.selected.as_ref())?;
        let t = self.theme();
        let lang = self.lang;
        let (backdrop, opacity, rise, moving) = presence(preview.opened, preview.closed, Instant::now());
        if moving {
            window.request_animation_frame();
        }
        let viewport = window.viewport_size();
        // `p-6` around `w-full max-w-[460px]`, `p-5` and a 1px border inside it.
        let width = (f32::from(viewport.width) - 48.).min(460.);
        let inner = width - 2. - 40.;
        let busy = self.preview_busy();
        let attachment = preview.attachment.clone();
        let picture = preview.picture.as_ref().map(|(image, (w, h))| {
            // `w-full max-h-[340px] object-contain`: as wide as the sheet, as tall as the
            // picture at that width, at most 340px.
            let height = (inner * h / w.max(1.)).min(340.);
            let ground = t.dark.then(|| {
                // As large as the picture is shown, less a hair, so that no edge of it is seen.
                let width = (height * w / h.max(1.)).min(inner);
                div()
                    .absolute()
                    .top(px(1.))
                    .left(px((inner - width) / 2. + 1.))
                    .w(px((width - 2.).max(0.)))
                    .h(px((height - 2.).max(0.)))
                    .rounded(px(11.))
                    .bg(BEHIND_PICTURE)
            });
            div()
                .relative()
                .w(px(inner))
                .h(px(height))
                .rounded(px(12.))
                .bg(gpui::Rgba { r: 0., g: 0., b: 0., a: 0.05 })
                .children(ground)
                .child(img(image.clone()).w(px(inner)).h(px(height)).rounded(px(12.)).object_fit(ObjectFit::Contain))
        });
        let close = press_button(t, "preview-close", lang.t("关闭"), None, Variant::Ghost, Size::Sm, false, None, false)
            .on_click(cx.listener(|app, _, window, cx| app.run_file_action(FileAction::ClosePreview, window, cx)));
        // Around a label: the icon and its gap, the padding and the border.
        let least = px(labels_width(window, &[&lang.t("保存至下载"), &lang.t("打开文件")], 13., FontWeight::MEDIUM) + 42.);
        let save = {
            let attachment = attachment.clone();
            press_button(t, "preview-save", lang.t("保存至下载"), Some(icon("download", 14., t.ink).into_any_element()), Variant::Subtle, Size::Sm, false, None, busy)
                .min_w(least)
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |app, _, window, cx| {
                        let action = FileAction::SaveAttachments { attachments: vec![attachment.clone()], from_preview: true };
                        app.run_file_action(action, window, cx)
                    }))
                })
        };
        let open = {
            let attachment = attachment.clone();
            press_button(t, "preview-open", lang.t("打开文件"), Some(icon("external-link", 14., gpui::rgba(0xffffffff)).into_any_element()), Variant::Primary, Size::Sm, false, None, busy)
                .min_w(least)
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |app, _, window, cx| {
                        let action = FileAction::OpenAttachment { attachment: attachment.clone(), confirmed: false, from_preview: true };
                        app.run_file_action(action, window, cx)
                    }))
                })
        };
        let sheet = div()
            .id("preview-sheet")
            .relative()
            .top(px(rise))
            .opacity(opacity)
            .w(px(width))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(16.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .p(px(20.))
            .shadow(shadows(&t.modal_shadow))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .min_w(px(0.))
                            .text_size(px(14.))
                            .line_height(px(21.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .truncate()
                            .child(attachment.filename.clone()),
                    )
                    .child(close),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .text_color(t.ink_3)
                    .child(format!("{} · {}", attachment.mime_type, format_bytes(attachment.size))),
            )
            .children(picture)
            .child(div().pt(px(4.)).flex().justify_end().child(equal_buttons(2, 8.).child(save).child(open)));
        Some(
            deferred(
                div()
                    .id("preview-layer")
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
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _, window, cx| app.run_file_action(FileAction::ClosePreview, window, cx)))
                    .child(sheet),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    /// The reader's file modals (查看导出正文, the image preview), drawn under the toasts.
    pub(crate) fn render_reader_files(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut layers = Vec::new();
        layers.extend(self.render_source_modal(window, cx));
        layers.extend(self.render_attachment_preview(window, cx));
        layers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_raster_data_urls_preview() {
        for url in ["data:image/png;base64,AAAA", "DATA:IMAGE/JPEG;BASE64,AA", "data:image/jpg;base64,", "data:image/gif;base64,R0", "data:image/webp;base64,", "data:image/avif;base64,"] {
            assert!(can_preview_image(url), "{url}");
        }
        for url in ["data:image/svg+xml;base64,PHN2Zz4=", "data:image/png,raw", "data:image/bmp;base64,Qk0=", "https://example.test/a.png", "data:text/html;base64,AA", ""] {
            assert!(!can_preview_image(url), "{url}");
        }
    }

    #[test]
    fn picture_sizes_come_from_their_headers() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("../../../../../fixtures/ui/reader-export.json")).unwrap();
        let photo = fixture["photo"].as_str().unwrap();
        let (_, size) = decode_picture(photo).expect("the demo photo decodes");
        assert_eq!(size, (480., 300.));
        // A GIF and a baseline JPEG's start of frame.
        assert_eq!(picture_size(b"GIF89a\x10\x00\x20\x00"), Some((16., 32.)));
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x00, 0x00, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x01, 0x2c, 0x01, 0xe0, 0x03, 0x00, 0x00];
        assert_eq!(picture_size(&jpeg), Some((480., 300.)));
        assert_eq!(picture_size(b"not a picture"), None);
    }

    #[test]
    fn an_avif_preview_is_decoded_to_its_pixels() {
        use base64::Engine;
        let bytes = include_bytes!("../../../../../crates/avif/tests/fixtures/gradient-alpha-10bit-444.avif");
        let url = format!("data:image/avif;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
        assert!(can_preview_image(&url));
        // Not one GPUI draws from its bytes: decoded here, with its transparency.
        assert!(decode_picture(&url).is_none());
        // In this process: the unit tests' executable isn't the app's, which serves the child.
        let picture = decode_avif_with(&url, waftmail_avif::decode).expect("the AVIF decodes");
        assert_eq!((picture.width, picture.height), (96, 64));
        assert!(picture.rgba.chunks_exact(4).any(|p| p[3] == 0) && picture.rgba.chunks_exact(4).any(|p| p[3] == 255));
        let (_, size) = avif_image(picture).expect("a picture for GPUI");
        assert_eq!(size, (96., 64.));
        assert!(decode_avif_with("data:image/avif;base64,AAAA", waftmail_avif::decode).is_none());
        assert!(decode_avif_with("data:image/png;base64,AAAA", |_| unreachable!("not an AVIF")).is_none());
    }

    #[test]
    fn the_demo_risk_is_the_desktops() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("../../../../../fixtures/ui/reader-export.json")).unwrap();
        let exe = &fixture["attachments"][1];
        assert_eq!(
            waftmail_core::attachment_open_warning(exe["filename"].as_str().unwrap(), exe["mimeType"].as_str().unwrap()),
            fixture["risk"].as_str()
        );
        assert_eq!(waftmail_core::attachment_open_warning("coast-sunset.png", "image/png"), None);
    }
}
