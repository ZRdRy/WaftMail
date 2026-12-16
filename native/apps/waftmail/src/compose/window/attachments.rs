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

use std::io::{self, Read};
use std::path::PathBuf;

use base64::Engine as _;
use gpui::{div, prelude::*, px, Context, ExternalPaths, PathPromptOptions, Window};
use waftmail_core::models::ComposeAttachment;
use waftmail_rich_text::PastedFile;

use super::super::reply::ui_text;
use super::super::toast::ToastKind;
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

    pub(crate) fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let files = paths
            .into_iter()
            .map(|path| {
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
        cx.spawn(async move |this, cx| {
            let bytes = match source {
                Source::Data(bytes) => Ok(bytes),
                Source::Path(path) => cx.background_spawn(async move {
                    read_bounded(std::fs::File::open(path)?, MAX_ATTACHMENT)
                }).await,
            };
            let too_large = bytes.as_ref().is_ok_and(|b| b.len() as u64 > MAX_ATTACHMENT);
            let oversized = too_large.then(|| filename.clone());
            let attachment = match bytes {
                Ok(_) if too_large => None,
                Ok(bytes) => match store.stage(bytes).await {
                    Ok((staged_id, size)) => Some(ComposeAttachment {
                        filename,
                        mime_type,
                        data_base64: String::new(),
                        staged_id: Some(staged_id),
                        size: Some(size),
                    }),
                    // Staging is an optimisation; the attachment still travels inline without it.
                    Err(Some(bytes)) => Some(ComposeAttachment {
                        filename,
                        mime_type,
                        data_base64: cx.background_spawn(async move {
                            base64::engine::general_purpose::STANDARD.encode(bytes)
                        }).await,
                        staged_id: None,
                        size: None,
                    }),
                    Err(None) => None,
                },
                Err(_) => None,
            };
            let _ = this.update(cx, |view, cx| {
                view.reading = false;
                view.reading_files = view.reading_files.saturating_sub(1);
                match attachment {
                    Some(attachment) => {
                        view.attachments.push(attachment);
                        view.changed(cx);
                    }
                    None => {
                        let text = match oversized {
                            Some(name) => ui_text(view.lang(), "附件 {0} 超过 20 MB 限制", &[&name]),
                            None => view.lang().t("附件读取失败，请重新选择"),
                        };
                        view.toast(ToastKind::Error, text, cx);
                    }
                }
                view.read_next(cx);
                cx.notify();
            });
        })
        .detach();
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
        if self.attachments.is_empty() {
            return None;
        }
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
                            .px(px(8.))
                            .py(px(4.))
                            .text_size(px(11.5))
                            .line_height(px(17.25))
                            .child(div().flex_none().child(icon("paperclip", 12., t.ink)))
                            .child(
                                div()
                                    .id(gpui::SharedString::from(format!("attachment-name-{i}")))
                                    .min_w_0()
                                    .truncate()
                                    .child(a.filename.clone())
                                    // `title={att.filename}`: the system's tool tip.
                                    .map(|d| crate::app::title_tip::title(d, a.filename.clone().into(), t)),
                            )
                            .child(
                                div()
                                    .id(gpui::SharedString::from(format!("attachment-x-{i}")))
                                    .flex_none()
                                    .child("×")
                                    .on_click(cx.listener(move |view, _, _, cx| view.remove_attachment(i, cx))),
                            )
                    })),
            )
            .children(scrollbar::scrollbar(t, scrollbar::Source::Div(&self.attachments_scroll), 0.)),
        )
    }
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
