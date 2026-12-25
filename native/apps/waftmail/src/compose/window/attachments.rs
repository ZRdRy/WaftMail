//! Attachments as ComposeWindow.tsx takes them (`handleAttachFiles`): from the file picker,
//! files pasted into the body (documents as well as pictures: `onPasteCapture`), and files
//! dropped anywhere on the window (`onDropCapture`). A file over 20 MB is refused with a
//! toast. The rest are read one at a time, only one file's bytes in memory at once (the
//! app's `attachmentQueue`), each handed over once to staging (`stage_attachment`) so the
//! draft only carries its token; if staging fails the bytes travel inline. While files are
//! being read the window can't be closed, sent, saved or discarded.
//!
//! A drop on the body, the address fields or anywhere else attaches the files as the picker
//! would; nothing of them goes into the text.
//!
//! A folder, and what Explorer's 用 Waft 发送 asks to be compressed, is packed first
//! (compose/pack.rs) in its turn in the same queue. The strip says 正在压缩 with a × that gives
//! it up, since a large folder can take a while.

use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use base64::Engine as _;
use gpui::{div, prelude::*, px, AnyElement, Context, Div, ExternalPaths, PathPromptOptions, SharedString, Stateful, Window};
use waftmail_core::models::ComposeAttachment;
use waftmail_rich_text::PastedFile;

use super::super::pack::{self, Format, PackError};
use super::super::reply::ui_text;
use super::super::toast::ToastKind;
use super::super::tooltip::{self, tip};
use super::{mime_for, ComposeWindow, MAX_ATTACHMENT};
use crate::scrollbar::{self, gutter_px};
use crate::theme::Theme;
use crate::widgets::icon;

/// A file waiting to be read.
pub(super) struct Incoming {
    filename: String,
    mime: String,
    source: Source,
}

enum Source {
    Path(PathBuf),
    Data(Vec<u8>),
    Pack(Format, Vec<PathBuf>, Cancel),
}

/// Gives up an archive being packed or waiting to be, also when its window goes.
#[derive(Clone)]
struct Cancel(Arc<AtomicBool>);

/// The archive being packed: its name, and how to give it up.
pub(super) struct Packing {
    filename: String,
    cancel: Cancel,
}

impl Drop for Packing {
    fn drop(&mut self) {
        self.cancel.0.store(true, Ordering::Relaxed);
    }
}

/// Why a file was not attached.
enum Problem {
    TooLarge,
    PackedTooLarge,
    /// This file, or this one of those being packed, can't be read.
    Unreadable(String),
    NotPacked,
    /// It can't be handed over to the draft, or has no name to give.
    Unknown,
    Cancelled,
}

impl From<PackError> for Problem {
    fn from(error: PackError) -> Self {
        match error {
            PackError::TooLarge => Problem::PackedTooLarge,
            PackError::Cancelled => Problem::Cancelled,
            PackError::Unreadable(name) => Problem::Unreadable(name),
            PackError::Failed(why) => {
                eprintln!("[waftmail-native] could not pack the attachment: {why}");
                Problem::NotPacked
            }
        }
    }
}

/// The file may have grown while it was waiting in the queue. Read at most one
/// extra byte to distinguish a file exactly at the limit from an oversized one.
fn read_bounded(source: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    source.take(limit + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl ComposeWindow {
    /// 添加附件: the system's file dialog, several files at once.
    pub(super) fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let _ = this.update(cx, |view, cx| view.attach_paths(paths, cx));
        })
        .detach();
    }

    /// Files dropped on the window.
    pub(super) fn drop_files(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        self.attach_paths(paths.paths().to_vec(), cx);
    }

    /// 用 Waft 发送 in Explorer's menu: the files as they are, or as one archive.
    pub(crate) fn attach_as(&mut self, format: Format, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        match format {
            Format::Attach => self.attach_paths(paths, cx),
            _ if paths.is_empty() => {}
            _ => self.attach(vec![(Self::packed(format, paths), 0)], cx),
        }
    }

    fn packed(format: Format, paths: Vec<PathBuf>) -> Incoming {
        Incoming {
            filename: pack::archive_name(format, &paths),
            mime: format.mime().to_owned(),
            source: Source::Pack(format, paths, Cancel(Arc::default())),
        }
    }

    pub(crate) fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let files = paths
            .into_iter()
            .map(|path| {
                // A folder can't be attached: it goes as a ZIP.
                if path.is_dir() {
                    return (Self::packed(Format::Zip, vec![path]), 0);
                }
                let filename = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                (Incoming { filename, mime: mime_for(&path), source: Source::Path(path) }, size)
            })
            .collect();
        self.attach(files, cx);
    }

    /// Pasted files (`onPasteCapture`): image data from the clipboard is named `image.<type>`,
    /// as WebKit names it; a file copied in the Finder or Explorer keeps its name.
    pub(crate) fn attach_pasted(&mut self, files: Vec<PastedFile>, cx: &mut Context<Self>) {
        let files = files
            .into_iter()
            .map(|file| match file {
                PastedFile::File(path) => {
                    let filename = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    (Incoming { filename, mime: mime_for(&path), source: Source::Path(path) }, size)
                }
                PastedFile::Data(image) => {
                    let size = image.bytes.len() as u64;
                    let incoming = Incoming {
                        filename: format!("image.{}", image.format.extension()),
                        mime: image.format.mime_type().to_owned(),
                        source: Source::Data(image.bytes),
                    };
                    (incoming, size)
                }
            })
            .collect();
        self.attach(files, cx);
    }

    fn attach(&mut self, files: Vec<(Incoming, u64)>, cx: &mut Context<Self>) {
        if self.submitting || files.is_empty() {
            return;
        }
        self.attachment_revision += 1;
        for (file, size) in files {
            if size > MAX_ATTACHMENT {
                let text = ui_text(self.lang(), "附件 {0} 超过 20 MB 限制", &[&file.filename]);
                self.toast(ToastKind::Error, text, cx);
                continue;
            }
            self.reading_files += 1;
            self.incoming.push_back(file);
        }
        cx.notify();
        self.read_next(cx);
    }

    /// Reads and stages the next waiting file, unless one is being read.
    fn read_next(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            return;
        }
        let Some(file) = self.incoming.pop_front() else { return };
        let store = self.env.store.clone();
        let Incoming { filename, mime, source } = file;
        let mime_type = if mime.is_empty() { "application/octet-stream".to_owned() } else { mime };
        self.reading = true;
        if let Source::Pack(_, _, cancel) = &source {
            self.packing = Some(Packing { filename: filename.clone(), cancel: cancel.clone() });
        }
        cx.spawn(async move |this, cx| {
            let bytes = match source {
                Source::Data(bytes) => Ok(bytes),
                Source::Path(path) => {
                    let name = filename.clone();
                    cx.background_spawn(async move {
                        match std::fs::File::open(path).and_then(|file| read_bounded(file, MAX_ATTACHMENT)) {
                            Ok(bytes) if bytes.len() as u64 > MAX_ATTACHMENT => Err(Problem::TooLarge),
                            Ok(bytes) => Ok(bytes),
                            Err(_) => Err(Problem::Unreadable(name)),
                        }
                    }).await
                }
                Source::Pack(format, paths, cancel) => {
                    cx.background_spawn(async move {
                        pack::pack(format, &paths, MAX_ATTACHMENT, &cancel.0).map_err(Problem::from)
                    }).await
                }
            };
            let name = filename.clone();
            let attachment = match bytes {
                Ok(bytes) => match store.stage(bytes).await {
                    Ok((staged_id, size)) => Ok(ComposeAttachment {
                        filename,
                        mime_type,
                        data_base64: String::new(),
                        staged_id: Some(staged_id),
                        size: Some(size),
                    }),
                    // Staging is an optimisation; the attachment still travels inline without it.
                    Err(Some(bytes)) => Ok(ComposeAttachment {
                        filename,
                        mime_type,
                        data_base64: cx.background_spawn(async move {
                            base64::engine::general_purpose::STANDARD.encode(bytes)
                        }).await,
                        staged_id: None,
                        size: None,
                    }),
                    Err(None) => Err(Problem::Unknown),
                },
                Err(problem) => Err(problem),
            };
            let _ = this.update(cx, |view, cx| {
                // Given up while its bytes were already on their way to the draft.
                let cancelled = view.packing.take().is_some_and(|p| p.cancel.0.load(Ordering::Relaxed));
                view.reading = false;
                view.reading_files = view.reading_files.saturating_sub(1);
                match attachment {
                    Ok(_) if cancelled => {}
                    Ok(attachment) => {
                        view.attachments.push(attachment);
                        view.changed(cx);
                    }
                    Err(problem) => view.not_attached(&name, problem, cx),
                }
                view.read_next(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn not_attached(&mut self, name: &str, problem: Problem, cx: &mut Context<Self>) {
        let lang = self.lang();
        let text = match problem {
            Problem::Cancelled => return,
            Problem::TooLarge => ui_text(lang, "附件 {0} 超过 20 MB 限制", &[name]),
            Problem::PackedTooLarge => ui_text(lang, "{0} 压缩后仍超过 20 MB，没有添加", &[name]),
            Problem::Unreadable(file) => ui_text(lang, "无法读取 {0}，附件没有添加", &[&file]),
            Problem::NotPacked => ui_text(lang, "压缩 {0} 时出错，附件没有添加", &[name]),
            Problem::Unknown => lang.t("附件读取失败，请重新选择"),
        };
        self.toast(ToastKind::Error, text, cx);
    }

    /// The archives being packed and waiting for it, in turn.
    pub(super) fn packing_names(&self) -> Vec<String> {
        let waiting = self.incoming.iter().filter(|i| matches!(i.source, Source::Pack(..))).map(|i| i.filename.clone());
        self.packing.iter().map(|p| p.filename.clone()).chain(waiting).collect()
    }

    /// The chip of an archive being packed, as it stands (screenshots).
    pub(super) fn show_packing(&mut self, filename: &str) {
        self.packing = Some(Packing { filename: filename.into(), cancel: Cancel(Arc::default()) });
        self.reading_files = 1;
    }

    /// × on 正在压缩: the `at`th of [`Self::packing_names`].
    pub(super) fn cancel_packing(&mut self, at: usize, cx: &mut Context<Self>) {
        let at = match &self.packing {
            // Its turn ends once the packing has noticed.
            Some(packing) if at == 0 => return packing.cancel.0.store(true, Ordering::Relaxed),
            Some(_) => at - 1,
            None => at,
        };
        let waiting = self.incoming.iter().enumerate().filter(|(_, i)| matches!(i.source, Source::Pack(..))).nth(at).map(|(i, _)| i);
        if let Some(i) = waiting {
            self.incoming.remove(i);
            self.reading_files = self.reading_files.saturating_sub(1);
            cx.notify();
        }
    }

    pub(crate) fn remove_attachment(&mut self, at: usize, cx: &mut Context<Self>) {
        if at < self.attachments.len() {
            self.attachment_revision += 1;
            self.attachments.remove(at);
            self.changed(cx);
        }
    }

    /// The strip of attachment chips above the toolbar: a paperclip, the file's name (cut short
    /// with its whole name on hover) and ×. At most a quarter of the window tall (`max-h-[25vh]`);
    /// more chips scroll, with the app's scrollbar.
    pub(super) fn render_attachments(&self, t: &'static Theme, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let packing = self.packing_names();
        if self.attachments.is_empty() && packing.is_empty() {
            return None;
        }
        let lang = self.lang();
        let max_height = f32::from(window.viewport_size().height) * 0.25;
        let gutter = gutter_px(&scrollbar::Source::Div(&self.attachments_scroll));
        let dark = self.dark;
        Some(
            div().relative().border_t_1().border_color(t.border_subtle).child(
                div()
                    .id("attachments")
                    .max_h(px(max_height))
                    .overflow_y_scroll()
                    .track_scroll(&self.attachments_scroll)
                    .pl(px(16.))
                    .pr(px(16.) + gutter)
                    .py(px(6.))
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(self.attachments.iter().enumerate().map(|(i, a)| {
                        chip(t, a.filename.clone(), &format!("attachment-name-{i}"), icon("paperclip", 13., t.ink).into_any_element())
                            .child(chip_button(t, format!("attachment-x-{i}"), lang.t("移除附件"), dark).on_click(cx.listener(move |view, _, _, cx| view.remove_attachment(i, cx))))
                    }))
                    .children(packing.into_iter().enumerate().map(|(i, name)| {
                        let label = lang.tf("正在压缩 {0}…", &[&name]);
                        chip(t, label, &format!("packing-name-{i}"), crate::app::ai_ui::spinner("packing-spinner", 13., t.ink_2))
                            .text_color(t.ink_2)
                            .child(chip_button(t, format!("packing-x-{i}"), lang.t("取消压缩"), dark).on_click(cx.listener(move |view, _, _, cx| view.cancel_packing(i, cx))))
                    })),
            )
            .children(scrollbar::scrollbar(t, scrollbar::Source::Div(&self.attachments_scroll), 0.)),
        )
    }
}

/// A file of the strip: its glyph and its name, cut short with the whole of it on hover.
fn chip(t: &'static Theme, name: String, id: &str, glyph: AnyElement) -> Div {
    div()
        .max_w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.border)
        .bg(t.wash)
        .pl(px(8.))
        .pr(px(3.))
        .py(px(3.))
        .text_size(px(13.))
        .line_height(px(20.8))
        .child(div().flex_none().child(glyph))
        .child(
            div()
                .id(SharedString::from(id.to_owned()))
                .min_w_0()
                .truncate()
                .child(name.clone())
                // `title={att.filename}`: the system's tool tip.
                .map(|d| crate::app::title_tip::title(d, name.into(), t)),
        )
}

/// Its ×, large enough to hit.
fn chip_button(t: &'static Theme, id: String, label: String, dark: bool) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .flex_none()
        .size(px(20.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|s| s.bg(t.wash_strong))
        .child(icon("x", 12., t.ink_2))
        .tooltip(tip(label, t, dark))
        .tooltip_show_delay(tooltip::DELAY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_files_are_bounded_even_if_their_size_changes() {
        assert_eq!(read_bounded(&b"abcd"[..], 4).unwrap(), b"abcd");
        let mut changed = &b"abcdefghi"[..];
        assert_eq!(read_bounded(&mut changed, 4).unwrap(), b"abcde");
        assert_eq!(changed, b"fghi");
    }
}
