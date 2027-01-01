//! `--demo reader-export-*`: the 更多 menu's export actions and the attachment sheets.
//!
//! The screenshot demos open t01 with what fixtures/ui/reader-export.json adds to its message
//! (a List-Unsubscribe header, a picture and a program attached), as
//! ui-reference/reader-export-demos.ts does in the React window, then:
//! - `reader-export-menu`: the 更多操作 menu, 下载邮件正文 (.eml) highlighted (打开退订页面 last);
//! - `reader-export-source`: 查看导出正文;
//! - `reader-export-preview`: the picture's card clicked (the image preview);
//! - `reader-export-risk`: the program's card clicked ("用系统应用打开附件？").
//!
//! `reader-export-e2e:<imap>:<smtp>` is driven by tests/reader_export_e2e.rs: on a new data
//! directory the window adds an account on the test's loopback servers and goes through every
//! action on a conversation of two whose newest message has a picture, a program and a PDF
//! attached, a `cid:` picture, a remote picture and a List-Unsubscribe header, then presses the
//! 退订 chip of a newsletter with one-click (answered by the test's loopback server) and of one
//! that is left by mail (a message to the list prepared, then discarded). Nothing leaves
//! the window: what would be opened or shown in Finder is recorded and printed
//! (`[reader-files] would …`), files are saved under the data directory, and 打印 writes its PDF
//! there instead of showing the print panel.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, ClipboardItem, Context, WeakEntity, Window};
use waftmail_core::models::AttachmentInfo;

use super::super::menu::{Entry, Item};
use super::super::settings::values::Change;
use super::super::{MenuAction, WaftApp};
use super::export::{captured, captured_opens, capture_opens, FileAction};

/// fixtures/ui/reader-export.json.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    list_unsubscribe: String,
    attachments: Vec<FixtureFile>,
    photo: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureFile {
    filename: String,
    mime_type: String,
    size: i64,
    photo: bool,
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("../../../../../fixtures/ui/reader-export.json")).expect("fixtures/ui/reader-export.json")
}

impl WaftApp {
    pub(in crate::app) fn reader_export_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo.starts_with("reader-export-e2e") {
            return self.reader_export_e2e(demo, window, cx);
        }
        let demo = demo.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            // After the start-up appearance change has reloaded the body (as `reader_demo`).
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.show_export_fixture();
                cx.notify();
            });
            cx.background_executor().timer(Duration::from_millis(700)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let attachment = |photo: bool| {
                    let fx = fixture();
                    let n = fx.attachments.iter().position(|f| f.photo == photo)?;
                    app.last_message()?.attachments.get(n).cloned()
                };
                match demo.as_str() {
                    "reader-export-menu" => {
                        app.open_more_menu(window, cx);
                        if let Some(menu) = app.menu.as_mut() {
                            menu.highlighted = menu.entries.iter().position(|e| {
                                matches!(e, Entry::Item(Item { action: MenuAction::ReaderFile(FileAction::DownloadEml), .. }))
                            });
                        }
                    }
                    "reader-export-source" => app.run_file_action(FileAction::ViewSource, window, cx),
                    "reader-export-preview" | "reader-export-risk" => {
                        if let Some(attachment) = attachment(demo == "reader-export-preview") {
                            let action = FileAction::OpenAttachment { attachment, confirmed: false, from_preview: false };
                            app.run_file_action(action, window, cx);
                        }
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The open sample conversation's message with the fixture's header and attachments.
    fn show_export_fixture(&mut self) {
        let Some(thread) = self.selected_thread().cloned() else { return };
        let Some(mut message) = self.mailbox.sample_message(&thread) else { return };
        let fx = fixture();
        message.list_unsubscribe = Some(fx.list_unsubscribe.clone());
        message.attachments = fx
            .attachments
            .iter()
            .enumerate()
            .map(|(n, f)| AttachmentInfo {
                id: format!("{}:att:{n}", message.id),
                message_id: message.id.clone(),
                filename: f.filename.clone(),
                mime_type: f.mime_type.clone(),
                size: f.size,
                is_inline: false,
                content_id: None,
                local_path: None,
                preview_data_url: f.photo.then(|| fx.photo.clone()),
            })
            .collect();
        self.show_messages(thread, None, vec![message]);
    }

    fn reader_export_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut ports = demo.split(':').skip(1).map(|p| p.parse::<u16>().ok());
        let (Some(Some(imap)), Some(Some(smtp))) = (ports.next(), ports.next()) else {
            println!("[reader-export-e2e] FAIL: usage --demo reader-export-e2e:<imap port>:<smtp port>");
            std::process::exit(1);
        };
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[reader-export-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        if !self.mailbox.accounts.is_empty() {
            println!("[reader-export-e2e] FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        // Links, files and Finder selections recorded instead of opened; Downloads and the PDF
        // under the data directory.
        capture_opens();
        let scratch = core.data_dir().join("reader-export-e2e");
        let downloads = scratch.join("downloads");
        if let Err(e) = std::fs::create_dir_all(&downloads) {
            println!("[reader-export-e2e] FAIL: {}: {e}", downloads.display());
            std::process::exit(1);
        }
        core.set_downloads_dir(Some(downloads.clone()));
        core.set_file_opener(Some(Arc::new(|path: &Path| {
            captured(format!("open-file: {}", path.display()));
            Ok(())
        })));
        self.reader.files.print_to = Some(scratch.join("print.pdf"));
        println!("[reader-export-e2e] downloads: {}", downloads.display());
        cx.spawn_in(window, async move |this, cx| match run(&this, core, downloads, imap, smtp, cx).await {
            Ok(()) => {
                println!("[reader-export-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[reader-export-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";
/// tests/reader_export_e2e.rs's conversation.
const SUBJECT: &str = "Quarterly export check";
const UNSUBSCRIBE: &str = "https://lumen-news.example/unsubscribe?u=42";
/// tests/reader_export_e2e.rs's newsletter with one-click (`List-Unsubscribe-Post`), whose
/// request the test's loopback server answers.
const ONE_CLICK_SUBJECT: &str = "Lumen weekly digest";
/// tests/reader_export_e2e.rs's newsletter that leaves its list by mail (a `mailto:` only).
const MAILTO_SUBJECT: &str = "Lumen product notes";
const MAILTO_TO: &str = "leave-notes@lumen-news.example";

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

/// Polls `check` every 50 ms for up to `seconds`, the window drawn in between.
async fn wait_for<T>(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    seconds: u64,
    mut check: impl FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>) -> Option<T>,
) -> Step<T> {
    let started = Instant::now();
    loop {
        let found = this
            .update_in(cx, |app, window, cx| {
                cx.notify();
                check(app, window, cx)
            })
            .map_err(gone)?;
        if let Some(found) = found {
            println!("[reader-export-e2e] {what}");
            return Ok(found);
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("timed out waiting for: {what}"));
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
}

/// A modal just closed plays its exit (it is still there) and is then dropped.
async fn leaves(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, shown: fn(&WaftApp) -> bool) -> Step<()> {
    if !this.update(cx, |app, _| shown(app)).map_err(gone)? {
        return Err(format!("{what} went without its exit"));
    }
    wait_for(this, cx, &format!("{what} has left"), 5, |app, _, _| (!shown(app)).then_some(())).await
}

fn act(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, action: FileAction) -> Step<()> {
    this.update_in(cx, |app, window, cx| app.run_menu_action(MenuAction::ReaderFile(action), window, cx)).map_err(gone)
}

/// The confirmation's 继续打开 (`finish_confirm(true)`), when one is asked.
fn accept_confirm(app: &mut WaftApp, window: &mut Window, cx: &mut Context<WaftApp>) -> Option<String> {
    let state = app.confirm.take()?;
    window.focus(&app.focus, cx);
    let title = state.title.clone();
    app.run_menu_action(state.on_accept, window, cx);
    cx.notify();
    Some(title)
}

fn count(prefix: &str) -> usize {
    captured_opens().iter().filter(|l| l.starts_with(prefix)).count()
}

fn newest_toast(app: &WaftApp, starts: &str) -> Option<String> {
    app.toast_titles().into_iter().rev().find(|t| t.starts_with(starts))
}

/// The labels of 更多's unsubscribe entries, as the menu lists them.
fn unsubscribe_labels(app: &WaftApp) -> Vec<String> {
    app.unsubscribe_menu_entries()
        .iter()
        .filter_map(|e| if let Entry::Item(i) = e { Some(i.label.clone()) } else { None })
        .collect()
}

/// Waits for the test to say what its mail server has done (a file it leaves beside the
/// downloads): the window can't see the server.
async fn server_did(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, scratch: &Path, what: &str) -> Step<()> {
    let note = scratch.join(what);
    wait_for(this, cx, &format!("the server says: {what}"), 60, |_, _, _| note.exists().then_some(())).await
}

/// The newest message of the open conversation, once both are shown, it has its security
/// verdict, and its body is laid out with the remote pictures it asked for answered (laid out
/// without a frame while the window is covered). With how many it asked for.
fn painted(app: &WaftApp, window: &Window) -> Option<(waftmail_core::MessageDetail, usize)> {
    let view = app.reader.thread.as_ref()?;
    let card = view.cards.last().filter(|c| view.cards.len() == 2 && c.msg.subject == SUBJECT)?;
    card.msg.security_analysis.as_ref()?;
    let body = card.body.clone()?;
    let mut body = body.borrow_mut();
    if body.doc.needs_layout() && !window.is_visible() {
        let column = body.doc.reader_layout().column_width;
        if column > 0. {
            body.doc.layout(column);
        }
    }
    if body.doc.needs_layout() {
        return None;
    }
    let (asked, answered) = (body.doc.remote_image_requests(), body.doc.remote_image_answers());
    // Shown: wait for the picture. Blocked (a mail checked as dangerous): nothing is asked for.
    let done = if card.remote_images { asked > 0 && answered == asked } else { asked == 0 };
    done.then(|| (card.msg.clone(), asked))
}

/// Opens the conversation `subject` and waits until its newest message is shown with its
/// security verdict (what decides whether one-click may be used).
async fn show(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, subject: &str) -> Step<waftmail_core::MessageDetail> {
    let id = wait_for(this, cx, &format!("{subject} is listed"), 60, |app, _, _| {
        app.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
    })
    .await?;
    this.update(cx, |app, cx| {
        app.select_thread(&id);
        cx.notify();
    })
    .map_err(gone)?;
    wait_for(this, cx, &format!("{subject} is shown"), 30, |app, _, _| {
        let card = app.reader.thread.as_ref()?.cards.last().filter(|c| c.msg.subject == subject)?;
        card.msg.security_analysis.as_ref()?;
        Some(card.msg.clone())
    })
    .await
}

fn listed(app: &WaftApp, subject: &str) -> bool {
    app.mailbox.threads.iter().any(|t| t.subject == subject)
}

fn attachment(message: &waftmail_core::MessageDetail, name: &str) -> Step<AttachmentInfo> {
    message.attachments.iter().find(|a| a.filename == name).cloned().ok_or_else(|| format!("{name} is not attached: {:?}", message.attachments))
}

async fn run(this: &WeakEntity<WaftApp>, core: waftmail_core::Core, downloads: PathBuf, imap: u16, smtp: u16, cx: &mut AsyncWindowContext) -> Step<()> {
    use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};
    // Remote pictures shown in the reader, so that leaving them out of the print means something.
    this.update(cx, |app, cx| app.change_setting(Change::BlockRemoteImages(false), cx)).map_err(gone)?;
    core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: USER.into(),
        display_name: Some("Reader".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: ServerConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: imap,
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "127.0.0.1".into(),
            smtp_port: smtp,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
            login_name: None,
        },
    })
    .await
    .map_err(|e| e.message().to_owned())?;
    let id = wait_for(this, cx, "the conversation is listed", 60, |app, _, _| {
        app.mailbox.threads.iter().find(|t| t.subject == SUBJECT && t.message_count >= 2).map(|t| t.id.clone())
    })
    .await?;
    this.update(cx, |app, cx| {
        app.select_thread(&id);
        cx.notify();
    })
    .map_err(gone)?;
    let (last, asked) = wait_for(this, cx, "both messages are shown, the newest laid out", 60, |app, window, _| painted(app, window)).await?;
    let names: Vec<_> = last.attachments.iter().map(|a| (a.filename.as_str(), a.is_inline)).collect();
    let verdict = last.security_analysis.as_ref().map(|a| a.risk_level.clone()).unwrap_or_default();
    println!("[reader-export-e2e] newest message {} ({verdict}): attachments {names:?}", last.id);
    // The test compares this with what its picture server saw: the print asks for nothing more.
    println!("[reader-export-e2e] the reader asked for {asked} remote picture(s)");
    let (photo, program, statement) = (attachment(&last, "coast-photo.png")?, attachment(&last, "LumenSetup.exe")?, attachment(&last, "statement.pdf")?);
    if !last.attachments.iter().any(|a| a.is_inline && a.content_id.is_some()) {
        return Err("the cid: picture is not among the attachments".into());
    }

    // 1. 下载邮件正文 (.eml): the stored message's export, in Downloads, the desktop's words.
    let raw = core.message_raw_source(&last.id).map_err(|e| e.message().to_owned())?;
    act(this, cx, FileAction::DownloadEml)?;
    let said = wait_for(this, cx, "the .eml toast", 20, |app, _, _| newest_toast(app, "已下载邮件到下载文件夹：")).await?;
    let path = PathBuf::from(said.trim_start_matches("已下载邮件到下载文件夹："));
    if path.parent() != Some(downloads.as_path()) {
        return Err(format!("the .eml went to {}", path.display()));
    }
    let written = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if written != raw.as_bytes() {
        return Err(format!("{} is not the stored message's export ({} bytes, {} expected)", path.display(), written.len(), raw.len()));
    }
    println!("[reader-export-e2e] eml: {}", path.display());

    // 2. 查看导出正文: the same text; 复制源码 puts it on the clipboard (put back afterwards).
    act(this, cx, FileAction::ViewSource)?;
    let shown = this.update(cx, |app, _| app.reader.files.source.as_ref().map(|s| s.text.clone())).map_err(gone)?;
    if shown.as_deref() != Some(raw.as_str()) {
        return Err("查看导出正文 does not show the export".into());
    }
    let clipboard = this.update(cx, |_, cx| cx.read_from_clipboard()).map_err(gone)?;
    act(this, cx, FileAction::CopySource)?;
    let copied = this.update(cx, |_, cx| cx.read_from_clipboard().and_then(|c| c.text())).map_err(gone)?;
    this.update(cx, |_, cx| {
        if let Some(previous) = clipboard {
            cx.write_to_clipboard(previous);
        } else {
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
        }
    })
    .map_err(gone)?;
    // On Windows the clipboard holds the export with CRLF line ends, as Windows apps expect, and
    // gpui reads it back with LF ones (gpui_platform_windows clipboard.rs, CI run 49206621589).
    let expected = if cfg!(windows) { raw.replace("\r\n", "\n") } else { raw.clone() };
    if copied.as_deref() != Some(expected.as_str()) {
        return Err("复制源码 did not copy the export".into());
    }
    wait_for(this, cx, "已复制导出正文", 5, |app, _, _| newest_toast(app, "已复制导出正文")).await?;
    // The text selected and copied with ⌘C: as shown (each CRLF one line break, as WebKit copies
    // a <pre>), nothing added by the way its lines are broken (no zero-width spaces).
    wait_for(this, cx, "the source is selectable", 5, |app, _, _| {
        let source = app.reader.files.source.as_ref()?;
        let mut selection = source.selection.borrow_mut();
        selection.select(0..usize::MAX);
        selection.selected().map(drop)
    })
    .await?;
    let clipboard = this.update(cx, |_, cx| cx.read_from_clipboard()).map_err(gone)?;
    this.update_in(cx, |_, window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
        window.dispatch_action(Box::new(super::super::Copy), cx);
    })
    .map_err(gone)?;
    let selected = wait_for(this, cx, "the selection is copied", 5, |_, _, cx| {
        cx.read_from_clipboard().and_then(|c| c.text()).filter(|text| !text.is_empty())
    })
    .await;
    this.update(cx, |_, cx| cx.write_to_clipboard(clipboard.unwrap_or_else(|| ClipboardItem::new_string(String::new()))))
        .map_err(gone)?;
    let selected = selected?;
    if selected.contains('\u{200B}') {
        return Err("⌘C put zero-width spaces the export doesn't have on the clipboard".into());
    }
    if selected != raw.replace("\r\n", "\n") {
        return Err(format!("⌘C copied {} bytes, not the source as shown ({} bytes)", selected.len(), raw.replace("\r\n", "\n").len()));
    }
    println!("[reader-export-e2e] ⌘C on the selection: {} bytes, no zero-width spaces", selected.len());
    act(this, cx, FileAction::CloseSource)?;
    leaves(this, cx, "the source", |app| app.reader.files.source.is_some()).await?;
    println!("[reader-export-e2e] source: {} bytes, copied", raw.len());

    // 3. 导出为 PDF / 打印: written to the data directory instead of the print panel or dialog
    //    (macOS: the vector PDF; elsewhere the PDF of page pictures Linux prints through).
    act(this, cx, FileAction::Print)?;
    let printed = wait_for(this, cx, "the print is written", 60, |app, _, _| app.reader.files.printed.clone()).await?;
    match printed {
        Ok(pages) => println!("[reader-export-e2e] print: {pages} page(s)"),
        Err(e) => return Err(format!("the print failed: {e}")),
    }

    // 4. The picture: the preview (decoded from the body's preview), 保存至下载 there, and the
    //    toast's 在访达中显示 (recorded).
    act(this, cx, FileAction::OpenAttachment { attachment: photo.clone(), confirmed: false, from_preview: false })?;
    let size = wait_for(this, cx, "the image preview", 20, |app, _, _| app.reader.files.preview.as_ref().and_then(|p| p.picture_size())).await?;
    println!("[reader-export-e2e] preview: {} {}x{}", photo.filename, size.0, size.1);
    // AVIF previews decode in a child of this executable (attachments.rs): a picture comes
    // back, and a damaged one (on which the decoder aborts its process) ends only the child.
    {
        use base64::Engine as _;
        let avif = include_bytes!("../../../../../crates/avif/tests/fixtures/gradient-8bit-420.avif");
        let url = |bytes: &[u8]| format!("data:image/avif;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
        let picture = super::attachments::decode_avif(&url(avif)).ok_or("the AVIF didn't decode in the child")?;
        let mut damaged = avif.to_vec();
        let n = damaged.len();
        for b in &mut damaged[n - 200..n - 100] {
            *b ^= 0x5a;
        }
        let survived = super::attachments::decode_avif(&url(&damaged)).is_none();
        println!("[reader-export-e2e] avif in a child: {}x{}, damaged one refused: {survived}", picture.width, picture.height);
    }
    if count("open-file:") != 0 {
        return Err(format!("a picture was handed to the system: {:?}", captured_opens()));
    }
    act(this, cx, FileAction::SaveAttachments { attachments: vec![photo.clone()], from_preview: true })?;
    wait_for(this, cx, "the picture is saved", 20, |app, _, _| newest_toast(app, "已保存到下载文件夹：coast-photo")).await?;
    let label = this.update_in(cx, |app, window, cx| app.press_newest_toast_action(window, cx)).map_err(gone)?;
    println!("[reader-export-e2e] saved, pressed {label:?}");
    if count("reveal: ") != 1 {
        return Err(format!("在访达中显示 selected nothing: {:?}", captured_opens()));
    }
    act(this, cx, FileAction::ClosePreview)?;
    leaves(this, cx, "the preview", |app| app.reader.files.preview.is_some()).await?;

    // 5. The program: asked first, the card working meanwhile; opened only once accepted.
    act(this, cx, FileAction::OpenAttachment { attachment: program.clone(), confirmed: false, from_preview: false })?;
    let (title, reason, busy) = wait_for(this, cx, "the risk question", 20, |app, _, _| {
        let c = app.confirm.as_ref()?;
        Some((c.title.clone(), c.reason.clone(), app.attachment_busy(&program.id)))
    })
    .await?;
    println!("[reader-export-e2e] risk asked: {title} / {reason} (card working: {busy})");
    if title != "用系统应用打开附件？" || !busy || count("open-file:") != 0 {
        return Err(format!("the program was not asked about first: {title} {busy} {:?}", captured_opens()));
    }
    this.update_in(cx, |app, window, cx| accept_confirm(app, window, cx)).map_err(gone)?;
    wait_for(this, cx, "the program is handed over", 20, |_, _, _| (count("open-file:") == 1).then_some(())).await?;
    wait_for(this, cx, "已交给系统应用打开", 5, |app, _, _| newest_toast(app, "已交给系统应用打开")).await?;

    // 6. The PDF: handed over without a question.
    act(this, cx, FileAction::OpenAttachment { attachment: statement.clone(), confirmed: false, from_preview: false })?;
    wait_for(this, cx, "the PDF is handed over without a question", 20, |app, _, _| {
        // The system records the open before the UI callback re-enables 全部保存.
        (count("open-file:") == 2 && app.confirm.is_none() && !app.attachment_busy(&statement.id)).then_some(())
    })
    .await?;

    // 7. 全部保存: 正在保存 3 个附件… replaced by one toast whose button selects all three.
    let files = vec![photo.clone(), program.clone(), statement.clone()];
    act(this, cx, FileAction::SaveAttachments { attachments: files, from_preview: false })?;
    let loading = this.update(cx, |app, _| newest_toast(app, "正在保存 3 个附件")).map_err(gone)?;
    if loading.is_none() {
        return Err("no 正在保存 3 个附件… while saving".into());
    }
    wait_for(this, cx, "the three are saved", 20, |app, _, _| newest_toast(app, "已保存 3 个附件到下载文件夹")).await?;
    this.update_in(cx, |app, window, cx| app.press_newest_toast_action(window, cx)).map_err(gone)?;
    let selected = captured_opens().into_iter().filter(|l| l.starts_with("reveal: ")).last().unwrap_or_default();
    if selected.split(" | ").count() != 3 {
        return Err(format!("在访达中显示 should select the three files: {selected}"));
    }

    // 8. A list with a page only: 更多 offers 打开退订页面 and no 退订. The page, from the menu or
    //    as 退订's answer (when the stored verdict rules one-click out), goes through the link
    //    check.
    let offered = this.update(cx, |app, _| unsubscribe_labels(app)).map_err(gone)?;
    if offered != ["打开退订页面"] {
        return Err(format!("a list with a page only is offered {offered:?}"));
    }
    let page = format!("open: {UNSUBSCRIBE}");
    act(this, cx, FileAction::OpenUnsubscribePage)?;
    wait_for(this, cx, "the unsubscribe page is opened", 20, |app, window, cx| {
        if let Some(title) = accept_confirm(app, window, cx) {
            println!("[reader-export-e2e] the link check asked: {title}");
        }
        (count(&page) == 1).then_some(())
    })
    .await?;
    act(this, cx, FileAction::Unsubscribe(last.id.clone()))?;
    let working = this.update(cx, |app, _| app.unsubscribing(&last.id)).map_err(gone)?;
    println!("[reader-export-e2e] 退订 working at once: {working}");
    wait_for(this, cx, "退订 opens the page", 30, |app, window, cx| {
        if let Some(title) = accept_confirm(app, window, cx) {
            println!("[reader-export-e2e] the link check asked: {title}");
        }
        (count(&page) == 2 && !app.unsubscribing(&last.id)).then_some(())
    })
    .await?;
    if !working {
        return Err("退订 was not at work".into());
    }

    // 9. 退订 with one-click (RFC 8058): asked first, 取消 focused, and nothing sent by asking.
    //    Once answered, one POST to the list's site (the test's loopback server, which checks
    //    there was only one), then the conversation archived and 已退订，邮件已归档 with 撤销. The
    //    mail server has moved the message by the time 撤销 is pressed (#115), and moves it back.
    //    Nothing is opened.
    let digest = show(this, cx, ONE_CLICK_SUBJECT).await?;
    let verdict = digest.security_analysis.as_ref().map(|a| a.risk_level.clone()).unwrap_or_default();
    println!("[reader-export-e2e] {ONE_CLICK_SUBJECT} ({verdict}): one-click {:?}", digest.list_unsubscribe_post);
    let opened_before = captured_opens().len();
    let offered = this.update(cx, |app, _| unsubscribe_labels(app)).map_err(gone)?;
    if offered != ["退订", "打开退订页面"] {
        return Err(format!("a one-click list is offered {offered:?}"));
    }
    act(this, cx, FileAction::AskUnsubscribe(digest.id.clone()))?;
    let asked = this
        .update(cx, |app, cx| {
            cx.notify();
            app.confirm.take().map(|c| (c.title, c.focused, c.rows))
        })
        .map_err(gone)?;
    let Some((question, 0, rows)) = asked else { return Err(format!("退订 did not ask with 取消 focused: {asked:?}")) };
    if this.update(cx, |app, _| app.unsubscribing(&digest.id)).map_err(gone)? {
        return Err("退订 was at work before it was answered".into());
    }
    println!("[reader-export-e2e] unsubscribe asked: {question} {rows:?}");
    act(this, cx, FileAction::AskUnsubscribe(digest.id.clone()))?;
    let (accepted, working) = this
        .update_in(cx, |app, window, cx| {
            let accepted = accept_confirm(app, window, cx).is_some();
            (accepted, app.unsubscribing(&digest.id) && newest_toast(app, "正在退订…").is_some())
        })
        .map_err(gone)?;
    if !accepted {
        return Err("退订 did not ask again".into());
    }
    // Whatever it ends in: a toast of its own, or a page opened (not one-click after all).
    let title = wait_for(this, cx, "已退订", 30, |app, _, _| {
        let opened = (captured_opens().len() > opened_before).then(|| format!("{:?}", &captured_opens()[opened_before..]));
        newest_toast(app, "已退订").or_else(|| newest_toast(app, "未能直接退订")).or(opened).filter(|_| !app.unsubscribing(&digest.id))
    })
    .await?;
    if title != "已退订，邮件已归档" || !working {
        return Err(format!("one-click ended in {title:?} (working at once: {working}), not 已退订，邮件已归档"));
    }
    if this.update(cx, |app, _| newest_toast(app, "正在退订…").is_some()).map_err(gone)? {
        return Err("正在退订… stayed beside its outcome".into());
    }
    wait_for(this, cx, "the digest is archived", 10, |app, _, _| (!listed(app, ONE_CLICK_SUBJECT)).then_some(())).await?;
    // The toast is held, as by a pointer over it, until the server has moved the message.
    let scratch = core.data_dir().join("reader-export-e2e");
    this.update(cx, |app, cx| app.set_toasts_hovered(true, cx)).map_err(gone)?;
    server_did(this, cx, &scratch, "archived-on-server").await?;
    let label = this
        .update_in(cx, |app, window, cx| {
            let label = app.press_newest_toast_action(window, cx);
            app.set_toasts_hovered(false, cx);
            label
        })
        .map_err(gone)?;
    if label.as_deref() != Some("撤销") {
        return Err(format!("the toast's button is {label:?}, not 撤销"));
    }
    wait_for(this, cx, "撤销 brings the digest back", 20, |app, _, _| listed(app, ONE_CLICK_SUBJECT).then_some(())).await?;
    server_did(this, cx, &scratch, "back-on-server").await?;
    if captured_opens().len() != opened_before {
        return Err(format!("one-click opened something: {:?}", &captured_opens()[opened_before..]));
    }
    println!("[reader-export-e2e] one-click: {title}, pressed {label:?}, back in the inbox");

    // 10. 退订 of a list that is left by mail: a new message from the receiving account
    //     to the list's address, with its subject and body (`openCompose`), nothing sent.
    let notes = show(this, cx, MAILTO_SUBJECT).await?;
    let offered = this.update(cx, |app, _| unsubscribe_labels(app)).map_err(gone)?;
    if offered != ["退订"] {
        return Err(format!("a list left by mail is offered {offered:?}"));
    }
    let before = this.update(cx, |_, cx| crate::compose::open_windows(cx)).map_err(gone)?;
    act(this, cx, FileAction::Unsubscribe(notes.id.clone()))?;
    let handle = wait_for(this, cx, "退订 opens a message to the list", 20, |_, _, cx| {
        crate::compose::open_windows(cx).into_iter().find(|h| !before.iter().any(|b| b.window_id() == h.window_id()))
    })
    .await?;
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let request = handle.update(cx, |view, _, cx| view.current_request(cx)).map_err(|_| "the message window closed".to_owned())?;
    println!(
        "[reader-export-e2e] mailto: to {:?} subject {:?} body {:?} from the receiving account: {}",
        request.to,
        request.subject,
        request.html_body,
        request.account_id == notes.account_id
    );
    if request.to != [MAILTO_TO] || request.subject != "Unsubscribe notes" || !request.html_body.contains("Please remove reader@example.test")
        || request.account_id != notes.account_id || !request.cc.is_empty() || !request.bcc.is_empty()
    {
        return Err(format!("退订 prepared the wrong message: {request:?}"));
    }
    handle.update(cx, |view, window, cx| view.press_discard(window, cx)).map_err(|_| "the message window closed".to_owned())?;
    wait_for(this, cx, "the message is discarded", 10, |_, _, cx| {
        (!crate::compose::open_windows(cx).iter().any(|h| h.window_id() == handle.window_id())).then_some(())
    })
    .await?;
    if captured_opens().len() != opened_before {
        return Err(format!("退订 by mail opened something: {:?}", &captured_opens()[opened_before..]));
    }

    println!("[reader-export-e2e] recorded: {:?}", captured_opens());
    Ok(())
}
