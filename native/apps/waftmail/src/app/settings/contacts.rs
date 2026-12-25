//! 联系人 (`ContactSettings.tsx`): import contacts from a CSV file after a preview of what it
//! adds, and export them to the Downloads folder.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use gpui::{div, prelude::*, px, Context, Div, PathPromptOptions, Window};
use waftmail_core::ContactImport;

use super::view::{card, Press};
use super::WaftApp;
use crate::app::toast::ToastKind;
use crate::app::MenuAction;

/// The largest file `readCsv` reads.
const MAX_CSV_BYTES: usize = 5 * 1024 * 1024;

/// What the page shows besides its buttons.
#[derive(Default)]
pub struct ContactsState {
    /// Reading, previewing, importing or exporting: the buttons wait.
    pub busy: bool,
    /// The file read and what importing it would do (`preview`).
    pub preview: Option<(String, ContactImport)>,
}

/// `readCsv`: the file's text, read as UTF-16 when it starts with that byte order mark and as
/// UTF-8 otherwise, refusing anything else (`TextDecoder` with `fatal: true`, which drops the
/// mark).
pub fn decode_csv(bytes: &[u8]) -> Result<String, &'static str> {
    if bytes.len() > MAX_CSV_BYTES {
        return Err("联系人 CSV 文件太大");
    }
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        if rest.len() % 2 != 0 {
            return None;
        }
        char::decode_utf16(rest.chunks_exact(2).map(|c| unit([c[0], c[1]]))).collect::<Result<String, _>>().ok()
    };
    let text = match bytes {
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).ok().map(str::to_owned),
    };
    text.ok_or("请选择 UTF-8 或 UTF-16 编码的 CSV 文件")
}

/// `files::write_new`: `name` in `dir`, or `name (1)`, `name (2)`… when taken.
pub fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let base = Path::new(name);
    let stem = base.file_stem().and_then(|s| s.to_str()).unwrap_or("attachment");
    let ext = base.extension().and_then(|s| s.to_str()).map(|s| format!(".{s}")).unwrap_or_default();
    for seq in 0_u32.. {
        let target = dir.join(if seq == 0 { name.to_owned() } else { format!("{stem} ({seq}){ext}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
                    let _ = std::fs::remove_file(&target);
                    return Err(e);
                }
                return Ok(target);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!("a free name is found")
}

/// The file's text and what importing it would add.
pub fn read_preview(core: &waftmail_core::Core, path: &Path) -> Result<(String, ContactImport), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let content = decode_csv(&bytes).map_err(str::to_owned)?;
    let summary = core.preview_contact_import(&content).map_err(|e| e.message().to_owned())?;
    Ok((content, summary))
}

/// The Downloads folder the app saves to (`download_dir`, else `~/Downloads`).
fn downloads() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Downloads"))
}

impl WaftApp {
    /// 导入联系人: the system's open panel, then the preview of the file chosen.
    fn pick_contacts_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.contacts.busy {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |app, cx| app.preview_contacts_file(path, cx));
        })
        .detach();
    }

    /// `previewFile`: reads the file and counts what importing it would add.
    pub(super) fn preview_contacts_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else {
            return self.contacts_without_database(cx);
        };
        self.settings.contacts.preview = None;
        self.settings.contacts.busy = true;
        cx.notify();
        let read = cx.background_spawn(async move { read_preview(&core, &path) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |app, cx| app.show_contacts_preview(result, cx));
        })
        .detach();
    }

    /// The preview, or what went wrong reading the file.
    pub(super) fn show_contacts_preview(&mut self, result: Result<(String, ContactImport), String>, cx: &mut Context<Self>) {
        self.settings.contacts.busy = false;
        match result {
            Ok(preview) => self.settings.contacts.preview = Some(preview),
            Err(e) => {
                let text = self.lang.diagnostic(&e);
                self.toast(ToastKind::Error, text, None, cx);
            }
        }
        cx.notify();
    }

    /// `importContacts`: adds what the preview counted.
    pub(super) fn import_contacts(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.contacts;
        let (Some((content, _)), false) = (state.preview.as_ref(), state.busy) else { return };
        let Some(core) = self.mailbox.core.clone() else {
            return self.contacts_without_database(cx);
        };
        match core.import_contacts_csv(content) {
            Ok(result) => {
                self.settings.contacts.preview = None;
                let text = self.lang.tf("已导入 {0} 位联系人", &[&result.added.to_string()]);
                self.toast(ToastKind::Success, text, None, cx);
            }
            Err(e) => {
                let text = self.lang.diagnostic(e.message());
                self.toast(ToastKind::Error, text, None, cx);
            }
        }
        cx.notify();
    }

    /// `exportContacts`: the CSV saved as `Waft Contacts.csv` (or the next free name) in
    /// `dir`, the Downloads folder unless given, with 在文件夹中显示 on its toast.
    pub(super) fn export_contacts(&mut self, dir: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.settings.contacts.busy {
            return;
        }
        let Some(core) = self.mailbox.core.clone() else {
            return self.contacts_without_database(cx);
        };
        let saved = core
            .export_contacts_csv()
            .map_err(|e| e.message().to_owned())
            .and_then(|csv| {
                let dir = dir.or_else(downloads).ok_or_else(|| "找不到下载文件夹".to_owned())?;
                write_new(&dir, "Waft Contacts.csv", &csv).map_err(|e| e.to_string())
            });
        match saved {
            Ok(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let text = self.lang.tf("已保存到下载文件夹：{0}", &[&name]);
                let reveal = (self.lang.t("在文件夹中显示"), MenuAction::RevealFile(path));
                self.toast(ToastKind::Success, text, Some(reveal), cx);
            }
            Err(e) => {
                let text = self.lang.diagnostic(&e);
                self.toast(ToastKind::Error, text, None, cx);
            }
        }
        cx.notify();
    }

    /// The sample mailbox has no contacts to import into or export.
    fn contacts_without_database(&mut self, cx: &mut Context<Self>) {
        self.settings.contacts = ContactsState::default();
        eprintln!("[waftmail-native] not available yet: contacts without the mail database");
        let text = self.lang.t("原生版暂未接入这项功能");
        self.toast(ToastKind::Info, text, None, cx);
        cx.notify();
    }

    pub(super) fn contacts_page(&self, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let state = &self.settings.contacts;
        let busy = state.busy;
        let preview = state.preview.as_ref().map(|(_, summary)| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .border_t_1()
                .border_color(t.border)
                .pt(px(12.))
                .child(
                    div().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink_2).child(lang.tf(
                        "将导入 {0} 位，重复 {1} 位，无效 {2} 项",
                        &[&summary.added.to_string(), &summary.duplicates.to_string(), &summary.invalid.to_string()],
                    )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(self.press_button_as("contacts-cancel", lang.t("取消"), Press::Ghost, busy, window).on_click(cx.listener(
                            |app, _, _, cx| {
                                if !app.settings.contacts.busy {
                                    app.settings.contacts.preview = None;
                                    cx.notify();
                                }
                            },
                        )))
                        .child(
                            self.press_button("contacts-import", lang.t("确认导入"), true, busy || summary.added == 0, window)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    if app.settings.contacts.preview.as_ref().is_some_and(|(_, s)| s.added > 0) {
                                        app.import_contacts(cx);
                                    }
                                })),
                        ),
                )
        });
        vec![card(
            t,
            p,
            vec![Some(
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(17.875))
                            .text_color(t.ink_2)
                            .child(lang.t("CSV 文件须包含邮箱列，可以包含姓名列。导出包含已导入及往来联系人。")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(
                                self.press_button("contacts-pick", lang.t("导入联系人"), false, busy, window)
                                    .on_click(cx.listener(|app, _, window, cx| app.pick_contacts_file(window, cx))),
                            )
                            .child(
                                self.press_button("contacts-export", lang.t("导出联系人"), false, busy, window)
                                    .on_click(cx.listener(|app, _, _, cx| app.export_contacts(None, cx))),
                            ),
                    )
                    .children(preview)
                    .into_any_element(),
            )],
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_files_read_as_the_app_reads_them() {
        assert_eq!(decode_csv("Email\na@example.test\n".as_bytes()).unwrap(), "Email\na@example.test\n");
        // The UTF-8 mark goes, as TextDecoder drops it.
        assert_eq!(decode_csv(b"\xef\xbb\xbfEmail\n").unwrap(), "Email\n");
        let le: Vec<u8> = [0xff, 0xfe].into_iter().chain("姓名,Email".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode_csv(&le).unwrap(), "姓名,Email");
        let be: Vec<u8> = [0xfe, 0xff].into_iter().chain("Email".encode_utf16().flat_map(u16::to_be_bytes)).collect();
        assert_eq!(decode_csv(&be).unwrap(), "Email");
        // GBK, a cut UTF-16 file and a lone surrogate are refused.
        assert_eq!(decode_csv(&[0xd0, 0xd5, 0xc3, 0xfb]).unwrap_err(), "请选择 UTF-8 或 UTF-16 编码的 CSV 文件");
        assert!(decode_csv(&[0xff, 0xfe, 0x41]).is_err());
        assert!(decode_csv(&[0xff, 0xfe, 0x00, 0xd8]).is_err());
        assert_eq!(decode_csv(&vec![b'a'; MAX_CSV_BYTES + 1]).unwrap_err(), "联系人 CSV 文件太大");
    }

    #[test]
    fn an_export_never_replaces_a_file() {
        let dir = std::env::temp_dir().join(format!("waft-contacts-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = write_new(&dir, "Waft Contacts.csv", b"one").unwrap();
        let second = write_new(&dir, "Waft Contacts.csv", b"two").unwrap();
        assert_eq!(first.file_name().unwrap(), "Waft Contacts.csv");
        assert_eq!(second.file_name().unwrap(), "Waft Contacts (1).csv");
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
