//! The compose window's view (`ComposeWindow` in `src/components/ComposeWindow.tsx`, with
//! `RecipientField.tsx`), laid out to the WebKit rendering of the current app at 720×640:
//! the 52px title bar, the optional reply notice, the address rows (From 35.75, To 35.75,
//! Subject 31.5), the scrolling body (editor at least 240px, 140px above a reply quote), the
//! attachment strip, the AI drawer and the 49px toolbar.

use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use gpui::{
    anchored, deferred, div, img, point, prelude::*, px, AnyElement, App, Context, Entity, FocusHandle, Focusable, FontWeight, Image,
    ImageFormat, KeyDownEvent, MouseButton, PathPromptOptions, Pixels, Point, ScrollHandle, Subscription, Task, Window,
    WindowAppearance,
};
use waftmail_core::models::{ComposeAttachment, ComposeRequest, ContactSuggestion};
use waftmail_rich_text::{EditorTheme, Format, PastedImage, RichTextEditor, RichTextEvent};

use super::exact::{exact_gap, exact_text, exact_truncated};
use super::checks::{concerns_recipients, incomplete_address, send_warnings, with_pending_addresses, Opened, SendWarning, Sending};
use super::input::{InputEvent, InputStyle, TextInput};
use super::quote_view::{parse_quote, render_quote, QuoteColors, QuoteNode};
use super::reply::{append_quoted_html, append_quoted_text, extract_compose_quoted_reply, quote_to_inline_editor_html, ui_text, QuotedReply};
use super::toast::{ToastKind, Toasts};
use super::tooltip::{self, tip};
use super::{compose_window_title, ComposeAccount, ComposeDraft, ComposeEnv, DraftStore, Finished, Queued};
use crate::app::ThemeChoice;
use crate::i18n::Lang;
use crate::scrollbar::{gutter_px, scrollbar, Source};
use crate::theme::{parse_hex, shadows, Shadow, Theme, DARK, LIGHT};
use crate::widgets::icon;

/// `SEND_SHORTCUT` on a Mac.
const SEND_SHORTCUT: &str = "⌘↩";
/// The largest file the window takes (`handleAttachFiles`).
const MAX_ATTACHMENT: u64 = 20 * 1024 * 1024;
/// `8ch` of the 12.5px interface font.
const EIGHT_CH: f32 = 8. * 7.53;

const ADDRESS_TEXT: f32 = 12.5;
const ADDRESS_LINE: f32 = 18.75;
/// Tailwind's `text-xs` line height, `calc(1 / 0.75)` of 12px, as WebKit lays it out:
/// 15.984375px (1023/64), so the reply notice is 23.98px tall.
const TEXT_XS_LINE: f32 = 15.984375;

/// One recipient row (To, Cc or Bcc): its chips, what is typed, and the suggestions for it.
pub struct Field {
    list: Vec<String>,
    input: Entity<TextInput>,
    focused: bool,
    needs_address: bool,
    matches: Option<(String, Vec<ContactSuggestion>)>,
    highlighted: Option<usize>,
    /// The chip the keyboard is on (Backspace in an empty field moves there).
    chip: Option<usize>,
    chips_focus: FocusHandle,
    lookup: Option<Task<()>>,
}

impl Field {
    fn query(&self, cx: &App) -> String {
        if self.focused { self.input.read(cx).text().trim().to_owned() } else { String::new() }
    }

    fn suggestions(&self, cx: &App) -> Vec<ContactSuggestion> {
        let query = self.query(cx);
        match &self.matches {
            Some((q, items)) if !query.is_empty() && *q == query => items.clone(),
            _ => Vec::new(),
        }
    }
}

/// What a confirmation does when accepted.
#[derive(Clone)]
enum ConfirmAction {
    /// The checks before sending were confirmed: go on to (not) sending.
    Send,
    /// Only closes the dialog.
    Dismiss,
}

struct Confirm {
    title: String,
    reason: String,
    rows: Vec<(String, String)>,
    cancel: Option<String>,
    accept: String,
    on_accept: ConfirmAction,
    focused: usize,
    keyboard: bool,
    focus: FocusHandle,
}

pub struct ComposeWindow {
    env: Rc<ComposeEnv>,
    /// The draft the window opened with (`compose`).
    compose: ComposeDraft,
    account_id: String,
    from_open: bool,
    fields: [Field; 3],
    show_cc: bool,
    show_bcc: bool,
    subject: Entity<TextInput>,
    editor: Entity<RichTextEditor>,
    quote: Option<QuotedReply>,
    quote_nodes: Vec<QuoteNode>,
    quote_expanded: bool,
    attachments: Vec<ComposeAttachment>,
    ai_open: bool,
    saving: bool,
    submitting: bool,
    reading_files: usize,
    revision: u64,
    /// The draft's fingerprint when the window opened.
    initial: Option<String>,
    dirty: bool,
    autosave: Option<Task<()>>,
    title_task: Option<Task<()>>,
    pub(super) toasts: Toasts,
    confirm: Option<Confirm>,
    body_scroll: ScrollHandle,
    focus: FocusHandle,
    dark: bool,
    _subscriptions: Vec<Subscription>,
}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

fn input_style(t: &Theme, size: f32, line: f32, weight: FontWeight) -> InputStyle {
    let editor = if t.dark { EditorTheme::dark() } else { EditorTheme::light() };
    InputStyle {
        size,
        line_height: line,
        weight,
        color: t.ink,
        // Tailwind's preflight: the placeholder is the text colour at 50%.
        placeholder: Theme::alpha(t.ink, 0.5),
        selection: editor.selection.into(),
        selection_inactive: editor.selection_inactive.into(),
    }
}

/// `draftFingerprint`.
pub fn fingerprint(req: &ComposeRequest) -> String {
    let attachments: Vec<serde_json::Value> = req
        .attachments
        .iter()
        .map(|a| {
            let token = match &a.staged_id {
                Some(id) => serde_json::json!(id),
                None => serde_json::json!(a.data_base64.len()),
            };
            serde_json::json!([a.filename, token])
        })
        .collect();
    serde_json::json!([req.account_id, req.to, req.cc, req.bcc, req.subject, req.html_body, attachments]).to_string()
}

/// The type a browser gives a picked file (`File.type`), by its extension.
fn mime_for(path: &std::path::Path) -> String {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "md" => "text/markdown",
        "json" => "application/json",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        _ => "",
    }
    .to_owned()
}

/// Text this build adds (the "not available" state), in the interface language.
fn native_text(lang: Lang, zh: &'static str, en: &'static str) -> String {
    match lang {
        Lang::ZhCn | Lang::ZhHant | Lang::Ja => zh.to_owned(),
        _ => en.to_owned(),
    }
}

impl ComposeWindow {
    pub fn new(draft: ComposeDraft, env: Rc<ComposeEnv>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lang = env.lang;
        let dark = match env.theme {
            ThemeChoice::System => is_dark(window.appearance()),
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
        };
        let t: &Theme = if dark { &DARK } else { &LIGHT };
        let (editor_html, quote) = extract_compose_quoted_reply(&draft.html_body, draft.quoted_reply.as_ref());
        let body_scroll = ScrollHandle::new();
        let placeholder = ui_text(lang, "输入正文内容…（支持 {0} 发送）", &[SEND_SHORTCUT]);
        let editor = cx.new(|cx| {
            let mut editor = RichTextEditor::new(&editor_html, placeholder, window, cx);
            editor.set_theme(Some(if dark { EditorTheme::dark() } else { EditorTheme::light() }), cx);
            editor.set_min_height(px(if quote.is_some() { 140. } else { 240. }), cx);
            editor.set_scroll_handle(Some(body_scroll.clone()));
            editor
        });
        let recipient_style = input_style(t, ADDRESS_TEXT, ADDRESS_LINE, FontWeight::NORMAL);
        let make_field = |list: &[String], window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| {
                let mut input = TextInput::new(lang.t("邮箱地址"), recipient_style, window, cx);
                input.recipients = true;
                input
            });
            Field {
                list: list.to_vec(),
                input,
                focused: false,
                needs_address: false,
                matches: None,
                highlighted: None,
                chip: None,
                chips_focus: cx.focus_handle(),
                lookup: None,
            }
        };
        let fields = [
            make_field(&draft.to, window, cx),
            make_field(&draft.cc, window, cx),
            make_field(&draft.bcc, window, cx),
        ];
        let subject = cx.new(|cx| {
            let mut input = TextInput::new(lang.t("邮件主题"), input_style(t, 13., 19.5, FontWeight::MEDIUM), window, cx);
            input.set_text(&draft.subject, cx);
            input
        });

        let mut subscriptions = Vec::new();
        for ix in 0..3 {
            let input = fields[ix].input.clone();
            subscriptions.push(cx.subscribe_in(&input, window, move |view, _, event: &InputEvent, window, cx| {
                view.on_field_event(ix, event, window, cx)
            }));
        }
        subscriptions.push(cx.subscribe_in(&subject, window, |view, _, event: &InputEvent, window, cx| {
            view.on_subject_event(event, window, cx)
        }));
        subscriptions.push(cx.subscribe_in(&editor, window, |view, _, event: &RichTextEvent, window, cx| {
            view.on_editor_event(event, window, cx)
        }));
        subscriptions.push(cx.observe(&editor, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe_window_appearance(window, |view, window, cx| {
            if view.env.theme == ThemeChoice::System {
                view.set_dark(is_dark(window.appearance()), cx);
            }
        }));
        // Quitting keeps what was written, as closing does.
        subscriptions.push(cx.on_app_quit(|view, cx| {
            view.save_if_changed(cx);
            async {}
        }));
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |view, cx| view.should_close(window, cx)).unwrap_or(true)
        });

        let quote_nodes = quote.as_ref().map(|q| parse_quote(&q.html)).unwrap_or_default();
        let mut view = ComposeWindow {
            account_id: draft.account_id.clone(),
            from_open: false,
            show_cc: !draft.cc.is_empty(),
            show_bcc: !draft.bcc.is_empty(),
            attachments: draft.attachments.clone(),
            fields,
            subject,
            editor,
            quote,
            quote_nodes,
            quote_expanded: false,
            ai_open: false,
            saving: false,
            submitting: false,
            reading_files: 0,
            revision: 0,
            initial: None,
            dirty: false,
            autosave: None,
            title_task: None,
            toasts: Toasts::default(),
            confirm: None,
            body_scroll,
            focus: cx.focus_handle(),
            dark,
            env,
            compose: draft,
            _subscriptions: subscriptions,
        };
        view.initial = Some(fingerprint(&view.build_request(cx)));
        // With recipients filled in (a reply) the caret starts in the body; otherwise in To.
        if view.compose.to.is_empty() {
            let handle = view.fields[0].input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        } else {
            let editor = view.editor.clone();
            editor.update(cx, |e, cx| e.focus(window, cx));
        }
        if let Some(demo) = view.env.demo.clone() {
            view.run_demo(&demo, window, cx);
        }
        view
    }

    fn theme(&self) -> &'static Theme {
        if self.dark { &DARK } else { &LIGHT }
    }

    fn lang(&self) -> Lang {
        self.env.lang
    }

    fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        if self.dark == dark {
            return;
        }
        self.dark = dark;
        let t = self.theme();
        self.editor.update(cx, |e, cx| e.set_theme(Some(if dark { EditorTheme::dark() } else { EditorTheme::light() }), cx));
        let recipient = input_style(t, ADDRESS_TEXT, ADDRESS_LINE, FontWeight::NORMAL);
        for field in &self.fields {
            field.input.update(cx, |i, cx| {
                i.style = recipient;
                cx.notify();
            });
        }
        let subject = input_style(t, 13., 19.5, FontWeight::MEDIUM);
        self.subject.update(cx, |i, cx| {
            i.style = subject;
            cx.notify();
        });
        cx.notify();
    }

    /// Startup states for screenshots (`--demo compose-…`).
    fn run_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        match demo {
            "quote" => self.quote_expanded = true,
            "cc" => {
                self.show_field(1, window, cx);
                self.show_field(2, window, cx);
            }
            "from" => self.from_open = true,
            "ai" => self.ai_open = true,
            // Checks of the draft and send paths: `type` fills the window as typing would (the
            // autosave then stores it), `send` also presses Send, `send-empty` presses Send on
            // an empty window. Synthetic addresses only; nothing is ever sent.
            "type" | "send" => {
                self.fields[0].input.update(cx, |i, cx| i.set_text("draft-check@example.test", cx));
                self.subject.update(cx, |i, cx| i.set_text("Native draft check", cx));
                self.editor.update(cx, |e, cx| e.set_html("<p>Saved by the native compose window.</p>", window, cx));
                self.changed(cx);
                if demo == "send" {
                    self.send(window, cx);
                }
            }
            "send-empty" => self.send(window, cx),
            // The app's end-to-end run (app/mail.rs `mail-e2e`): a reply with Cc, Bcc and an
            // attachment, sent with any warning accepted; `send-as-is` sends what the window
            // opened with (a draft back from 撤销发送).
            "e2e-reply" => {
                self.show_field(1, window, cx);
                self.show_field(2, window, cx);
                self.fields[1].input.update(cx, |i, cx| i.set_text("carol@example.test", cx));
                self.fields[2].input.update(cx, |i, cx| i.set_text("dave@example.test", cx));
                self.editor.update(cx, |e, cx| e.set_html("<p>Thanks, the figures are attached.</p>", window, cx));
                let data = b"year,total\n2024,42\n";
                self.attachments.push(ComposeAttachment {
                    filename: "figures.csv".into(),
                    mime_type: "text/csv".into(),
                    data_base64: base64::engine::general_purpose::STANDARD.encode(data),
                    staged_id: None,
                    size: Some(data.len() as i64),
                });
                self.changed(cx);
                self.send(window, cx);
                if self.confirm.is_some() {
                    self.finish_confirm(true, window, cx);
                }
            }
            // The same run's forward: the original's attachment came with the window.
            "e2e-forward" => {
                self.fields[0].input.update(cx, |i, cx| i.set_text("erin@example.test", cx));
                self.editor.update(cx, |e, cx| e.set_html("<p>Forwarding the budget.</p>", window, cx));
                self.changed(cx);
                self.send(window, cx);
                if self.confirm.is_some() {
                    self.finish_confirm(true, window, cx);
                }
            }
            "send-as-is" => {
                self.send(window, cx);
                if self.confirm.is_some() {
                    self.finish_confirm(true, window, cx);
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ the draft

    fn account(&self, id: &str) -> Option<&ComposeAccount> {
        self.env.accounts.iter().find(|a| a.id == id)
    }

    /// `buildRequest`.
    fn build_request(&self, cx: &App) -> ComposeRequest {
        let editor = self.editor.read(cx);
        let pending = |ix: usize| with_pending_addresses(&self.fields[ix].list, self.fields[ix].input.read(cx).text());
        ComposeRequest {
            account_id: self.account_id.clone(),
            to: pending(0),
            cc: pending(1),
            bcc: pending(2),
            subject: self.subject.read(cx).text().to_owned(),
            html_body: append_quoted_html(&editor.html(), self.quote.as_ref()),
            text_body: append_quoted_text(&editor.text(), self.quote.as_ref()),
            in_reply_to: self.compose.in_reply_to.clone(),
            references: self.compose.references.clone(),
            thread_id: self.compose.thread_id.clone(),
            draft_id: Some(self.compose.draft_id.clone()),
            attachments: self.attachments.clone(),
        }
    }

    /// Something in the draft changed: save it after a pause in typing (the autosave effect).
    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(initial) = &self.initial else { return };
        if self.submitting {
            return;
        }
        if !self.dirty && self.revision == 0 && fingerprint(&self.build_request(cx)) == *initial {
            return;
        }
        self.dirty = true;
        // Each save ships the attachments along; give large ones a longer quiet period.
        let inline: usize = self.attachments.iter().map(|a| a.data_base64.len()).sum();
        let delay = Duration::from_millis(if inline > 1_000_000 { 1500 } else { 350 });
        self.autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |view, cx| {
                if let Err(e) = view.persist(false, cx) {
                    let message = view.lang().diagnostic(&e);
                    view.toast(ToastKind::Error, message, cx);
                }
            });
        }));
    }

    /// `persist(notify)`: `save_draft` with what the window holds now.
    fn persist(&mut self, notify: bool, cx: &mut Context<Self>) -> Result<String, String> {
        let request = self.build_request(cx);
        let saved = self.env.store.save(request)?;
        if notify {
            (self.env.on_finished)(Finished::Changed, cx);
        }
        Ok(saved)
    }

    /// `changed()`: anything typed since the window opened.
    fn has_changes(&self, cx: &App) -> bool {
        self.dirty || self.initial.as_ref().is_some_and(|i| fingerprint(&self.build_request(cx)) != *i)
    }

    /// Closing the window (its close button, ⌘W) keeps what was written.
    fn should_close(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.reading_files > 0 {
            let text = self.lang().t("附件正在读取，请稍后关闭窗口");
            self.toast(ToastKind::Info, text, cx);
            return false;
        }
        if self.submitting {
            return false;
        }
        if !self.has_changes(cx) {
            return true;
        }
        self.submitting = true;
        self.autosave = None;
        match self.persist(true, cx) {
            Ok(_) => true,
            Err(e) => {
                let message = self.lang().diagnostic(&e);
                self.toast(ToastKind::Error, message, cx);
                self.submitting = false;
                false
            }
        }
    }

    /// Before the app quits.
    pub fn save_if_changed(&mut self, cx: &mut Context<Self>) {
        if self.submitting || !self.has_changes(cx) {
            return;
        }
        self.submitting = true;
        self.autosave = None;
        if let Err(e) = self.persist(true, cx) {
            eprintln!("[waftmail-native] 草稿未能保存: {e}");
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.should_close(window, cx) {
            window.remove_window();
        }
    }

    // ------------------------------------------------------------------ recipients

    fn show_field(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix == 1 {
            self.show_cc = true;
        } else {
            self.show_bcc = true;
        }
        // `autoFocus={compose.cc.length === 0}`.
        let opened_empty = if ix == 1 { self.compose.cc.is_empty() } else { self.compose.bcc.is_empty() };
        if opened_empty {
            let handle = self.fields[ix].input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    fn commit(&mut self, ix: usize, raw: &str, cx: &mut Context<Self>) {
        let field = &mut self.fields[ix];
        if !raw.trim().is_empty() {
            field.list = with_pending_addresses(&field.list, raw);
        }
        field.needs_address = false;
        field.highlighted = None;
        field.input.update(cx, |i, cx| i.set_text("", cx));
        self.changed(cx);
    }

    fn finish_input(&mut self, ix: usize, cx: &mut Context<Self>) {
        let input = self.fields[ix].input.read(cx).text().to_owned();
        if !input.trim().is_empty() && incomplete_address(input.trim()) {
            self.fields[ix].needs_address = true;
            cx.notify();
        } else {
            self.commit(ix, &input, cx);
        }
    }

    fn lookup(&mut self, ix: usize, cx: &mut Context<Self>) {
        let query = self.fields[ix].query(cx);
        if query.is_empty() {
            self.fields[ix].lookup = None;
            return;
        }
        if self.fields[ix].matches.as_ref().is_some_and(|(q, _)| *q == query) {
            return;
        }
        let store = self.env.store.clone();
        self.fields[ix].lookup = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(80)).await;
            let _ = this.update(cx, |view, cx| {
                let items = store.suggest(&query);
                let field = &mut view.fields[ix];
                field.matches = Some((query, items));
                field.highlighted = None;
                cx.notify();
            });
        }));
    }

    fn focus_field(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.fields[ix].input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    /// Tab order: To, Cc, Bcc (when shown), Subject, the body.
    fn tab(&mut self, from: usize, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        // 0..=2 fields, 3 subject, 4 editor.
        let shown = |i: usize| match i {
            1 => self.show_cc,
            2 => self.show_bcc,
            _ => true,
        };
        let mut i = from as isize;
        loop {
            i += if back { -1 } else { 1 };
            if !(0..=4).contains(&i) {
                return;
            }
            if shown(i as usize) {
                break;
            }
        }
        match i {
            0..=2 => self.focus_field(i as usize, window, cx),
            3 => {
                let handle = self.subject.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }
            _ => self.editor.update(cx, |e, cx| e.focus(window, cx)),
        }
    }

    fn on_field_event(&mut self, ix: usize, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => {
                let field = &mut self.fields[ix];
                field.needs_address = false;
                field.highlighted = None;
                self.lookup(ix, cx);
                self.changed(cx);
            }
            InputEvent::Focused => {
                self.fields[ix].focused = true;
                self.fields[ix].chip = None;
                self.lookup(ix, cx);
                cx.notify();
            }
            InputEvent::Blurred => {
                self.fields[ix].focused = false;
                self.fields[ix].lookup = None;
                self.finish_input(ix, cx);
            }
            InputEvent::Enter => {
                let suggestions = self.fields[ix].suggestions(cx);
                if let Some(pick) = self.fields[ix].highlighted.and_then(|h| suggestions.get(h)) {
                    let email = pick.email.clone();
                    self.commit(ix, &email, cx);
                    return;
                }
                let input = self.fields[ix].input.read(cx).text().to_owned();
                if incomplete_address(&input) && suggestions.len() == 1 {
                    let email = suggestions[0].email.clone();
                    self.commit(ix, &email, cx);
                } else {
                    self.finish_input(ix, cx);
                }
            }
            InputEvent::Separator => self.finish_input(ix, cx),
            InputEvent::BackspaceEmpty => {
                if !self.fields[ix].list.is_empty() {
                    let last = self.fields[ix].list.len() - 1;
                    self.fields[ix].chip = Some(last);
                    let handle = self.fields[ix].chips_focus.clone();
                    window.focus(&handle, cx);
                    cx.notify();
                }
            }
            InputEvent::Down | InputEvent::Up => {
                let count = self.fields[ix].suggestions(cx).len();
                if count > 0 {
                    let field = &mut self.fields[ix];
                    field.highlighted = Some(match (field.highlighted, event) {
                        (None, InputEvent::Down) => 0,
                        (None, _) => count - 1,
                        (Some(h), InputEvent::Down) => (h + 1).min(count - 1),
                        (Some(h), _) => h.saturating_sub(1),
                    });
                    cx.notify();
                }
            }
            InputEvent::Escape => {
                let field = &mut self.fields[ix];
                field.matches = None;
                field.highlighted = None;
                cx.notify();
            }
            InputEvent::Tab(back) => self.tab(ix, *back, window, cx),
            InputEvent::Paste(pasted, selection) => {
                let input = self.fields[ix].input.read(cx).text().to_owned();
                let start = selection.start.min(input.len());
                let end = selection.end.min(input.len()).max(start);
                let combined = format!("{}{}{}", &input[..start], pasted, &input[end..]);
                self.commit(ix, &combined, cx);
            }
        }
    }

    fn remove_chip(&mut self, ix: usize, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let field = &mut self.fields[ix];
        if at >= field.list.len() {
            return;
        }
        field.list.remove(at);
        if field.list.is_empty() {
            field.chip = None;
            self.focus_field(ix, window, cx);
        } else if let Some(chip) = field.chip {
            field.chip = Some(chip.min(field.list.len() - 1));
        }
        self.changed(cx);
    }

    fn on_chips_key(&mut self, ix: usize, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chip) = self.fields[ix].chip else { return };
        let len = self.fields[ix].list.len();
        match event.keystroke.key.as_str() {
            "backspace" | "delete" => self.remove_chip(ix, chip, window, cx),
            "left" => self.fields[ix].chip = Some(chip.saturating_sub(1)),
            "right" if chip + 1 < len => self.fields[ix].chip = Some(chip + 1),
            "right" | "escape" => {
                self.fields[ix].chip = None;
                self.focus_field(ix, window, cx);
            }
            "tab" => {
                self.fields[ix].chip = None;
                self.tab(ix, event.keystroke.modifiers.shift, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    // ------------------------------------------------------------------ subject, body

    fn on_subject_event(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => {
                self.schedule_title(window, cx);
                self.changed(cx);
            }
            InputEvent::Tab(back) => self.tab(3, *back, window, cx),
            _ => {}
        }
    }

    /// The window is named after the message after a 250ms pause.
    fn schedule_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject.read(cx).text().trim().to_owned();
        let title = if subject.is_empty() { compose_window_title(self.compose.mode, self.lang()) } else { subject };
        self.title_task = Some(cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let _ = cx.update(|window, _| window.set_window_title(&title));
        }));
    }

    fn on_editor_event(&mut self, event: &RichTextEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            RichTextEvent::Changed => {
                self.revision += 1;
                self.changed(cx);
            }
            RichTextEvent::Send => self.send(window, cx),
            RichTextEvent::PastedImages(images) => self.attach_pasted(images.clone(), window, cx),
            _ => cx.notify(),
        }
    }

    fn toggle_format(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| {
            e.focus(window, cx);
            e.toggle(format, window, cx);
        });
    }

    fn inline_quote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(quote) = self.quote.take() else { return };
        let html = quote_to_inline_editor_html(&quote);
        self.editor.update(cx, |e, cx| {
            let current = e.html();
            e.set_html(&format!("{current}{html}"), window, cx);
            e.set_min_height(px(240.), cx);
            e.focus(window, cx);
        });
        self.quote_nodes.clear();
        self.quote_expanded = false;
        self.changed(cx);
    }

    fn remove_quote(&mut self, cx: &mut Context<Self>) {
        self.quote = None;
        self.quote_nodes.clear();
        self.quote_expanded = false;
        self.editor.update(cx, |e, cx| e.set_min_height(px(240.), cx));
        self.changed(cx);
    }

    // ------------------------------------------------------------------ attachments

    fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let _ = this.update(cx, |view, cx| {
                for path in paths {
                    view.attach_path(path, cx);
                }
            });
        })
        .detach();
    }

    fn attach_path(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let filename = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if size > MAX_ATTACHMENT {
            let text = ui_text(self.lang(), "附件 {0} 超过 20 MB 限制", &[&filename]);
            self.toast(ToastKind::Error, text, cx);
            return;
        }
        let mime = mime_for(&path);
        self.reading_files += 1;
        cx.notify();
        let read = cx.background_spawn(async move { std::fs::read(&path) });
        cx.spawn(async move |this, cx| {
            let bytes = read.await;
            let _ = this.update(cx, |view, cx| {
                view.reading_files -= 1;
                match bytes {
                    Ok(bytes) => view.add_attachment(filename, mime, bytes, cx),
                    Err(_) => {
                        let text = view.lang().t("附件读取失败，请重新选择");
                        view.toast(ToastKind::Error, text, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn attach_pasted(&mut self, images: Vec<PastedImage>, _window: &mut Window, cx: &mut Context<Self>) {
        for image in images {
            match image {
                PastedImage::File(path) => self.attach_path(path, cx),
                PastedImage::Data(image) => {
                    let filename = format!("image.{}", image.format.extension());
                    if image.bytes.len() as u64 > MAX_ATTACHMENT {
                        let text = ui_text(self.lang(), "附件 {0} 超过 20 MB 限制", &[&filename]);
                        self.toast(ToastKind::Error, text, cx);
                        continue;
                    }
                    self.add_attachment(filename, image.format.mime_type().to_owned(), image.bytes, cx);
                }
            }
        }
    }

    /// The file is handed over once (`stage_attachment`); the draft then only carries its
    /// token. Without staging the bytes travel inline.
    fn add_attachment(&mut self, filename: String, mime: String, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let mime_type = if mime.is_empty() { "application/octet-stream".to_owned() } else { mime };
        let attachment = match self.env.store.stage(bytes.clone()) {
            Ok((staged_id, size)) => {
                ComposeAttachment { filename, mime_type, data_base64: String::new(), staged_id: Some(staged_id), size: Some(size) }
            }
            Err(_) => ComposeAttachment {
                filename,
                mime_type,
                data_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                staged_id: None,
                size: None,
            },
        };
        self.attachments.push(attachment);
        self.changed(cx);
    }

    // ------------------------------------------------------------------ discard, save, send

    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || self.reading_files > 0 {
            return;
        }
        self.submitting = true;
        self.saving = true;
        self.autosave = None;
        (self.env.on_finished)(Finished::Discarded(self.compose.draft_id.clone()), cx);
        window.remove_window();
    }

    fn save_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || self.reading_files > 0 {
            return;
        }
        self.submitting = true;
        self.saving = true;
        self.autosave = None;
        cx.notify();
        match self.persist(false, cx) {
            Ok(_) => {
                (self.env.on_finished)(Finished::Saved, cx);
                window.remove_window();
            }
            Err(e) => {
                let message = self.lang().diagnostic(&e);
                self.toast(ToastKind::Error, message, cx);
                self.submitting = false;
                self.saving = false;
            }
        }
    }

    /// `handleSend` up to the point where the app queues the delivery.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || self.reading_files > 0 || self.confirm.is_some() {
            return;
        }
        let lang = self.lang();
        let request = self.build_request(cx);
        let everyone: Vec<&String> = request.to.iter().chain(&request.cc).chain(&request.bcc).collect();
        if let Some(bad) = everyone.iter().find(|a| incomplete_address(a)) {
            let text = ui_text(lang, "请核对收件地址「{0}」", &[bad]);
            self.toast(ToastKind::Error, text, cx);
            return;
        }
        if everyone.is_empty() {
            self.toast(ToastKind::Error, lang.t("请至少填写一位收件人"), cx);
            return;
        }
        let authored = self.editor.read(cx).text();
        let accounts = self.env.accounts.clone();
        let account_email =
            move |id: &str| accounts.iter().find(|a| a.id == id).map(|a| a.email.clone()).unwrap_or_else(|| id.to_owned());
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
                subject: self.subject.read(cx).text().to_owned(),
                text: authored,
                attachment_count: self.attachments.len(),
            },
            &account_email,
        );
        if warnings.is_empty() {
            self.queue_send(window, cx);
            return;
        }
        let rows: Vec<(String, String)> = [
            (lang.t("发件账号"), account_email(&request.account_id)),
            (lang.t("收件人"), request.to.join("\n")),
            (lang.t("抄送"), request.cc.join("\n")),
            (lang.t("密送"), request.bcc.join("\n")),
        ]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();
        let reason = warnings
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
            .join("\n");
        let title = if concerns_recipients(&warnings) { lang.t("确认回复收件人") } else { lang.t("确认发送这封邮件？") };
        self.ask(
            Confirm {
                title,
                reason,
                rows,
                cancel: Some(lang.t("返回编辑")),
                accept: lang.t("确认发送"),
                on_accept: ConfirmAction::Send,
                focused: 0,
                keyboard: false,
                focus: cx.focus_handle(),
            },
            window,
            cx,
        );
    }

    /// `handleSend` once the checks passed: `queue_delivery` with the 撤销发送延迟 setting
    /// (`sendDelaySeconds`), the subject trimmed (or 无主题); the main window then offers
    /// 撤销发送 and archives the conversation if asked (`reportComposeFinished` "queued"), and
    /// this window closes. A refusal (a message whose last delivery is unconfirmed, say) is a
    /// toast and the window stays. Without the mail code running (sample mode) nothing can be
    /// sent, and the window says so.
    fn queue_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = match &self.env.store {
            DraftStore::Core(core) if core.mail_started() => core.clone(),
            _ => return self.stop_before_sending(window, cx),
        };
        // A screenshot demo never sends; the end-to-end run's parts send only in that run,
        // whose account is on loopback servers.
        let e2e = super::LOOPBACK_SEND_RUN.load(std::sync::atomic::Ordering::SeqCst);
        if self.env.demo.as_deref().is_some_and(|d| !(e2e && matches!(d, "e2e-reply" | "e2e-forward" | "send-as-is"))) {
            return self.stop_before_sending(window, cx);
        }
        let lang = self.lang();
        self.submitting = true;
        self.saving = true;
        self.autosave = None;
        cx.notify();
        let mut request = self.build_request(cx);
        let subject = request.subject.trim().to_owned();
        request.subject = if subject.is_empty() { lang.t("(无主题)") } else { subject };
        let thread_id = request.thread_id.clone();
        let delay = core.settings().map(|s| u32::try_from(s.send_delay_seconds.max(0)).unwrap_or(u32::MAX)).unwrap_or(0);
        match core.queue_delivery(request, delay) {
            Ok(queued) => {
                let queued = Queued {
                    delivery_id: queued.delivery_id,
                    send_at: queued.send_at,
                    is_reply: self.compose.mode.is_reply(),
                    thread_id,
                };
                (self.env.on_finished)(Finished::Queued(queued), cx);
                window.remove_window();
            }
            Err(e) => {
                let message = lang.diagnostic(e.message());
                self.toast(ToastKind::Error, message, cx);
                self.submitting = false;
                self.saving = false;
                cx.notify();
            }
        }
    }

    /// Sample mode: there is no mail code to send with. The draft is kept, and nothing leaves
    /// the machine.
    fn stop_before_sending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang();
        self.autosave = None;
        let saved = self.persist(true, cx).is_ok();
        let reason = if saved {
            native_text(
                lang,
                "原生客户端还没有接入邮件发送，这封邮件没有发出。内容已保存在草稿箱。",
                "The native client can't send mail yet, so this message was not sent. It is saved in Drafts.",
            )
        } else {
            native_text(lang, "原生客户端还没有接入邮件发送，这封邮件没有发出。", "The native client can't send mail yet, so this message was not sent.")
        };
        self.ask(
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
    }

    fn ask(&mut self, confirm: Confirm, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&confirm.focus, cx);
        self.confirm = Some(confirm);
        cx.notify();
    }

    fn finish_confirm(&mut self, accepted: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.take() else { return };
        self.editor.update(cx, |e, cx| e.focus(window, cx));
        cx.notify();
        if accepted {
            if let ConfirmAction::Send = confirm.on_accept {
                self.queue_send(window, cx);
            }
        }
    }

    fn confirm_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.as_mut() else { return };
        cx.stop_propagation();
        match event.keystroke.key.as_str() {
            "escape" => self.finish_confirm(false, window, cx),
            "enter" | "space" => {
                let accepted = confirm.focused == 1;
                self.finish_confirm(accepted, window, cx);
            }
            "tab" if confirm.cancel.is_some() => {
                confirm.focused = 1 - confirm.focused;
                confirm.keyboard = true;
                cx.notify();
            }
            _ => {}
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = ks.modifiers;
        if (m.platform || m.control) && ks.key == "enter" && !self.editor.read(cx).is_focused(window) {
            cx.stop_propagation();
            self.send(window, cx);
        } else if m.platform && !m.shift && ks.key == "w" {
            cx.stop_propagation();
            self.close(window, cx);
        }
    }
}

// ---------------------------------------------------------------------- rendering

/// The provider artwork (`src/assets/providers`), drawn as images.
fn provider_image(provider: &str) -> Option<(Arc<Image>, f32)> {
    static IMAGES: OnceLock<Vec<(&'static str, Arc<Image>, f32)>> = OnceLock::new();
    let images = IMAGES.get_or_init(|| {
        let svg = |bytes: &'static [u8]| Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()));
        let share = 20. / 24.;
        vec![
            ("gmail", svg(include_bytes!("../../../../../src/assets/providers/gmail.svg")), 1.),
            ("outlook", svg(include_bytes!("../../../../../src/assets/providers/outlook.svg")), 1.),
            ("icloud", svg(include_bytes!("../../../../../src/assets/providers/icloud.svg")), 1.),
            ("qq", svg(include_bytes!("../../../../../src/assets/providers/qq.svg")), share),
            ("netease163", svg(include_bytes!("../../../../../src/assets/providers/netease163.svg")), 1.),
            ("netease126", svg(include_bytes!("../../../../../src/assets/providers/netease126.svg")), 1.),
            ("fastmail", svg(include_bytes!("../../../../../src/assets/providers/fastmail.svg")), 1.),
            ("yahoo", svg(include_bytes!("../../../../../src/assets/providers/yahoo.svg")), 1.),
            ("zoho", svg(include_bytes!("../../../../../src/assets/providers/zoho.svg")), 1.),
            ("exmailQq", svg(include_bytes!("../../../../../src/assets/providers/exmail.svg")), 1.),
            ("aliyunQiye", svg(include_bytes!("../../../../../src/assets/providers/aliyun.svg")), 1.),
            ("feishu", svg(include_bytes!("../../../../../src/assets/providers/feishu.svg")), 1.),
            (
                "demo",
                Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../../../../src/assets/providers/waft.png").to_vec())),
                share / (112. / 128.),
            ),
        ]
    });
    images.iter().find(|(p, _, _)| *p == provider).map(|(_, image, scale)| (image.clone(), *scale))
}

/// `AccountIcon`: the provider's logo, or for an account on its own domain the domain's
/// initial on the account colour (the website icon the app fetches is not fetched here).
fn account_icon(account: &ComposeAccount, size: f32, t: &Theme) -> AnyElement {
    mailbox_icon(&account.provider, &account.email, &account.color, size, t)
}

/// `AccountIcon` for any mailbox (the sidebar's too): its provider, address and colour.
pub(crate) fn mailbox_icon(provider: &str, email: &str, color: &str, size: f32, t: &Theme) -> AnyElement {
    if provider != "customImap" {
        if let Some((image, scale)) = provider_image(provider) {
            let drawn = size * scale;
            return div()
                .size(px(size))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(img(image).size(px(drawn)))
                .into_any_element();
        }
        return icon("mail-w1_75", size, t.ink_2).into_any_element();
    }
    let domain = email.rsplit_once('@').map(|(_, d)| d.to_lowercase()).filter(|d| !d.is_empty());
    let source = domain.clone().unwrap_or_else(|| email.to_owned());
    let stripped = source.strip_prefix("www.").or_else(|| source.strip_prefix("mail.")).unwrap_or(&source);
    let initial = stripped.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_else(|| "@".into());
    // `Math.round(size * 20 / 24)`.
    let tile = (size * 20. / 24. + 0.5).floor();
    let color = parse_hex(color).unwrap_or(parse_hex("#64748B").unwrap_or(t.ink_3));
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .size(px(tile))
                .rounded(px((tile * 0.22).max(2.)))
                .bg(color)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px((tile * 0.6).max(7.)))
                .line_height(px((tile * 0.6).max(7.)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(gpui::white())
                .child(initial),
        )
        .into_any_element()
}

/// A `PressButton`'s pressed look and hover for toolbar icons.
fn icon_button(t: &Theme, id: &'static str, name: &'static str, pressed: bool) -> gpui::Stateful<gpui::Div> {
    let (wash, ink, ink2) = (t.wash, t.ink, t.ink_2);
    div()
        .id(id)
        .size(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .text_color(ink2)
        .when(pressed, |d| d.bg(t.wash_strong))
        .when(!pressed, move |d| d.hover(move |s| s.bg(wash).text_color(ink)))
        .child(gpui::svg().path(format!("icons/{name}.svg")).size(px(14.)).flex_none().text_color(ink2))
}

impl ComposeWindow {
    fn render_title_bar(&self, t: &Theme) -> impl IntoElement {
        div()
            .h(px(52.))
            .flex_none()
            .pl(px(84.))
            .pr(px(16.))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(t.border_subtle)
            .bg(t.list_bg)
            .on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count >= 2 { window.titlebar_double_click() } else { window.start_window_move() }
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.ink)
                    .child(compose_window_title(self.compose.mode, self.lang())),
            )
    }

    fn label(&self, t: &Theme, text: &str) -> gpui::Div {
        div().w(px(48.)).flex_none().text_color(t.ink_3).child(self.lang().t(text))
    }

    fn render_from_row(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.account(&self.account_id).or_else(|| self.env.accounts.first()).cloned();
        let wash = t.wash;
        let name = match &active {
            Some(a) => format!("{} <{}>", a.display_name, a.email),
            None => self.lang().t("选择发件账号"),
        };
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .py(px(6.))
            .border_b_1()
            .border_color(t.border_subtle)
            .child(self.label(t, "发件人"))
            .child(
                div()
                    .id("from")
                    .flex_1()
                    .min_w_0()
                    .ml(px(-6.))
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .hover(move |s| s.bg(wash))
                    .when(self.from_open, |d| d.bg(wash))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_w_0()
                            .children(active.as_ref().map(|a| account_icon(a, 14., t)))
                            .child(div().min_w_0().truncate().text_color(t.ink).child(name)),
                    )
                    .child(icon("chevron-down", 14., t.ink_3))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.from_open = !view.from_open;
                        cx.notify();
                    })),
            )
    }

    fn render_recipient_row(&self, ix: usize, last: bool, t: &Theme, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = &self.fields[ix];
        let label = ["收件人", "抄送", "密送"][ix];
        let has_error = field.needs_address || field.list.iter().any(|a| incomplete_address(a));
        let chip_focused = field.chips_focus.is_focused(window);
        let chips = field.list.iter().enumerate().map(|(i, address)| {
            let incomplete = incomplete_address(address);
            let (bg, fg) = if incomplete { (t.wash, t.red) } else { (t.accent_soft, t.accent_text) };
            let ring = chip_focused && field.chip == Some(i);
            div()
                .id(gpui::SharedString::from(format!("chip-{ix}-{i}")))
                .max_w_full()
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(9999.))
                .px(px(8.))
                .py(px(2.))
                .text_size(px(11.5))
                .line_height(px(17.25))
                .bg(bg)
                .text_color(fg)
                .when(ring, |d| d.border_2().border_color(fg).px(px(6.)).py(px(0.)))
                .child(exact_truncated(window, address.clone(), 11.5, 17.25))
                .child(
                    div()
                        .id(gpui::SharedString::from(format!("chip-x-{ix}-{i}")))
                        .flex_none()
                        .px(px(2.))
                        .child(exact_text(window, "×", 11.5, FontWeight::NORMAL))
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |view, _, window, cx| view.remove_chip(ix, i, window, cx))),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.fields[ix].chip = Some(i);
                    let handle = view.fields[ix].chips_focus.clone();
                    window.focus(&handle, cx);
                    cx.notify();
                }))
        });
        let chips: Vec<_> = chips.collect();
        let ink3 = t.ink_3;
        let ink = t.ink;
        let toggles = (ix == 0 && (!self.show_cc || !self.show_bcc)).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_none()
                .text_size(px(11.5))
                .line_height(px(17.25))
                .text_color(ink3)
                .when(!self.show_cc, |d| {
                    d.child(
                        div()
                            .id("show-cc")
                            .hover(move |s| s.text_color(ink))
                            .child(exact_text(window, self.lang().t("抄送"), 11.5, FontWeight::NORMAL))
                            .on_click(cx.listener(|view, _, window, cx| view.show_field(1, window, cx))),
                    )
                })
                .when(!self.show_bcc, |d| {
                    d.child(
                        div()
                            .id("show-bcc")
                            .hover(move |s| s.text_color(ink))
                            .child(exact_text(window, self.lang().t("密送"), 11.5, FontWeight::NORMAL))
                            .on_click(cx.listener(|view, _, window, cx| view.show_field(2, window, cx))),
                    )
                })
        });
        div()
            .py(px(6.))
            .when(!last, |d| d.border_b_1().border_color(t.border_subtle))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    // `items-baseline`: the label sits on the first chip's baseline, or the input's.
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .child(exact_gap(if chips.is_empty() { 2. } else { 1.625 }))
                            .child(self.label(t, label)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.))
                            .when(!chips.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id(gpui::SharedString::from(format!("chips-{ix}")))
                                        .min_w_0()
                                        .max_w_full()
                                        .flex()
                                        .flex_wrap()
                                        .gap(px(4.))
                                        .track_focus(&field.chips_focus)
                                        .on_key_down(cx.listener(move |view, e: &KeyDownEvent, window, cx| {
                                            view.on_chips_key(ix, e, window, cx)
                                        }))
                                        .children(chips),
                                )
                            })
                            .child(div().min_w(px(EIGHT_CH)).flex_1().py(px(2.)).child(field.input.clone())),
                    )
                    // On the input's baseline (`items-baseline`).
                    .children(toggles.map(|row| div().flex_none().flex().flex_col().child(exact_gap(2.75)).child(row))),
            )
            .when(has_error, |d| {
                d.child(
                    div()
                        .ml(px(56.))
                        .mt(px(4.))
                        .text_size(px(12.))
                        .line_height(px(TEXT_XS_LINE))
                        .text_color(t.red)
                        .child(self.lang().t("请补全收件地址，或从候选联系人中选择。")),
                )
            })
    }

    fn render_address(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = div()
            .id("address")
            .flex_none()
            .max_h(px(f32::from(window.viewport_size().height) * 0.48))
            .overflow_y_scroll()
            .px(px(16.))
            .py(px(6.))
            .border_b_1()
            .border_color(t.border_subtle)
            .text_size(px(ADDRESS_TEXT))
            .line_height(px(ADDRESS_LINE))
            .child(self.render_from_row(t, cx))
            .child(self.render_recipient_row(0, false, t, window, cx));
        if self.show_cc {
            rows = rows.child(self.render_recipient_row(1, false, t, window, cx));
        }
        if self.show_bcc {
            rows = rows.child(self.render_recipient_row(2, false, t, window, cx));
        }
        rows.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(6.))
                .child(self.label(t, "主题"))
                .child(div().flex_1().min_w_0().child(self.subject.clone())),
        )
    }

    fn render_quote(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let quote = self.quote.as_ref()?;
        let (wash, wash_strong, ink) = (t.wash, t.wash_strong, t.ink);
        let small_button = |id: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(6.))
                .px(px(8.))
                .py(px(2.))
                .text_size(px(11.))
                .line_height(px(16.5))
                .text_color(t.ink_3)
                .hover(move |s| s.bg(wash).text_color(ink))
        };
        let lang = self.lang();
        Some(
            div()
                .mt(px(12.))
                .pt(px(10.))
                .border_t_1()
                .border_color(t.border_subtle)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .id("quote-toggle")
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .rounded(px(9999.))
                                .border_1()
                                .border_color(t.border)
                                .bg(t.wash)
                                .hover(move |s| s.bg(wash_strong))
                                .px(px(10.))
                                .py(px(2.))
                                .text_size(px(11.5))
                                .line_height(px(17.25))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink_2)
                                .child(icon("more-horizontal", 14., t.ink_3))
                                .child(exact_text(window, lang.t(if self.quote_expanded { "收起引用原文" } else { "展开引用原文" }), 11.5, FontWeight::MEDIUM))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.quote_expanded = !view.quote_expanded;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .ml_auto()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    small_button("quote-inline")
                                        .child(exact_text(window, lang.t("移入正文编辑"), 11., FontWeight::NORMAL))
                                        .on_click(cx.listener(|view, _, window, cx| view.inline_quote(window, cx))),
                                )
                                .child(
                                    small_button("quote-remove")
                                        .child(icon("trash2", 12., t.ink_3))
                                        .child(exact_text(window, lang.t("移除引用"), 11., FontWeight::NORMAL))
                                        .on_click(cx.listener(|view, _, _, cx| view.remove_quote(cx))),
                                ),
                        ),
                )
                .when(self.quote_expanded, |d| {
                    d.child(
                        div()
                            .mt(px(10.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(t.border_subtle)
                            .bg(t.surface)
                            .px(px(12.))
                            .py(px(10.))
                            .text_size(px(12.5))
                            .line_height(px(12.5 * 1.625))
                            .text_color(t.ink_2)
                            .when(!quote.attribution.is_empty(), |d| {
                                d.child(
                                    div()
                                        .mb(px(6.))
                                        .text_size(px(11.5))
                                        .line_height(px(11.5 * 1.625))
                                        .text_color(t.ink_3)
                                        .child(quote.attribution.clone()),
                                )
                            })
                            .child(
                                div()
                                    .border_l_2()
                                    .border_color(t.border_strong)
                                    .pl(px(12.))
                                    .overflow_hidden()
                                    .child(render_quote(&self.quote_nodes, &QuoteColors::from_theme(t))),
                            ),
                    )
                }),
        )
    }

    fn render_body(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gutter = gutter_px(&Source::Div(&self.body_scroll));
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("compose-body")
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.body_scroll)
                    .pl(px(16.))
                    .pr(px(16.) + gutter)
                    .py(px(12.))
                    .bg(t.paper)
                    .child(div().relative().child(self.editor.clone()))
                    .children(self.render_quote(t, window, cx)),
            )
            .children(scrollbar(t, Source::Div(&self.body_scroll), 0.))
    }

    fn render_attachments(&self, t: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.attachments.is_empty() {
            return None;
        }
        Some(
            div().border_t_1().border_color(t.border_subtle).child(
                div().px(px(16.)).py(px(6.)).flex().flex_wrap().gap(px(6.)).children(self.attachments.iter().enumerate().map(
                    |(i, a)| {
                        div()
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
                            .child(icon("paperclip", 12., t.ink))
                            .child(a.filename.clone())
                            .child(
                                div()
                                    .id(gpui::SharedString::from(format!("attachment-x-{i}")))
                                    .child("×")
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        if i < view.attachments.len() {
                                            view.attachments.remove(i);
                                            view.changed(cx);
                                        }
                                    })),
                            )
                    },
                )),
            ),
        )
    }

    /// The AI drawer as the app shows it without an AI service set up. This build has no AI
    /// service, so it stays at that state.
    fn render_ai_drawer(&self, t: &Theme) -> Option<impl IntoElement> {
        if !self.ai_open {
            return None;
        }
        let lang = self.lang();
        Some(
            div().border_t_1().border_color(t.border_subtle).bg(t.list_bg).child(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .text_size(px(11.5))
                                    .line_height(px(17.25))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.ink)
                                    .child(icon("sparkles", 14., t.accent))
                                    .child(lang.t("AI 协同整理与润色")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(16.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink_3)
                                    .child(lang.t("未配置")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(17.25))
                            .text_color(t.ink_2)
                            .child(lang.t("选一个 AI 服务，粘贴它的密钥，就能一起整理和润色这封信。")),
                    )
                    .child(div().text_size(px(11.)).line_height(px(16.5)).text_color(t.ink_3).child(native_text(
                        lang,
                        "此版本的原生客户端暂不支持 AI 服务。",
                        "AI services aren't available in this build of the native client.",
                    ))),
            ),
        )
    }

    fn render_toolbar(&self, t: &'static Theme, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let formats = [Format::Bold, Format::Italic, Format::Underline, Format::BulletList, Format::OrderedList];
        let active: Vec<bool> = formats.iter().map(|f| editor.is_active(*f)).collect();
        let lang = self.lang();
        let dark = self.dark;
        let format_button = |id: &'static str, name: &'static str, format: Format, cx: &mut Context<Self>| {
            let pressed = formats.iter().position(|f| *f == format).is_some_and(|i| active[i]);
            let label = match format {
                Format::Bold => "粗体",
                Format::Italic => "斜体",
                Format::Underline => "下划线",
                Format::BulletList => "项目符号列表",
                _ => "编号列表",
            };
            icon_button(t, id, name, pressed)
                .tooltip(tip(lang.t(label), t, dark))
                .tooltip_show_delay(tooltip::DELAY)
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |view, _, window, cx| view.toggle_format(format, window, cx)))
        };
        let busy = self.saving || self.reading_files > 0;
        let (wash, ink, red) = (t.wash, t.ink, t.red);
        let pill = |id: &'static str| {
            div()
                .id(id)
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(9999.))
                .text_size(px(12.))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink_2)
                .when(busy, |d| d.opacity(0.45))
        };
        div()
            .flex_none()
            .px(px(12.))
            .py(px(8.))
            .border_t_1()
            .border_color(t.border_subtle)
            .bg(t.list_bg)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(format_button("bold", "bold", Format::Bold, cx))
                    .child(format_button("italic", "italic", Format::Italic, cx))
                    .child(format_button("underline", "underline", Format::Underline, cx))
                    .child(format_button("bullet-list", "list", Format::BulletList, cx))
                    .child(format_button("ordered-list", "list-ordered", Format::OrderedList, cx))
                    .child(
                        icon_button(t, "attach", "paperclip", false)
                            .tooltip(tip(lang.t("添加附件"), t, dark))
                            .tooltip_show_delay(tooltip::DELAY)
                            .on_click(cx.listener(|view, _, window, cx| view.pick_files(window, cx))),
                    )
                    .child(div().mx(px(4.)).h(px(14.)).w(px(1.)).bg(t.border))
                    .child(
                        div()
                            .id("ai")
                            .h(px(28.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(9999.))
                            .text_size(px(11.5))
                            .line_height(px(17.25))
                            .font_weight(FontWeight::MEDIUM)
                            .map(|d| {
                                if self.ai_open {
                                    d.bg(t.accent_soft).text_color(t.accent_text).hover(move |s| s.bg(wash))
                                } else {
                                    d.text_color(t.ink_2).hover(move |s| s.bg(wash).text_color(ink))
                                }
                            })
                            .child(icon("sparkles", 14., if self.ai_open { t.accent_text } else { t.ink_2 }))
                            .child(exact_text(window, lang.t("AI 润色整理"), 11.5, FontWeight::MEDIUM))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.ai_open = !view.ai_open;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        pill("discard")
                            .when(!busy, |d| d.hover(move |s| s.bg(wash).text_color(red)))
                            .tooltip(tip(lang.t("舍弃草稿"), t, dark))
                            .tooltip_show_delay(tooltip::DELAY)
                            .child(icon("trash2", 14., t.ink_2))
                            .child(exact_text(window, lang.t("舍弃"), 12., FontWeight::MEDIUM))
                            .on_click(cx.listener(|view, _, window, cx| view.discard(window, cx))),
                    )
                    .child(
                        pill("save")
                            .when(!busy, |d| d.hover(move |s| s.bg(wash).text_color(ink)))
                            .tooltip(tip(lang.t("保存草稿"), t, dark))
                            .tooltip_show_delay(tooltip::DELAY)
                            .child(icon("save", 14., t.ink_2))
                            .child(exact_text(window, lang.t(if self.saving { "保存中…" } else { "存草稿" }), 12., FontWeight::MEDIUM))
                            .on_click(cx.listener(|view, _, window, cx| view.save_and_close(window, cx))),
                    )
                    .child(
                        div()
                            .id("send")
                            .h(px(32.))
                            .px(px(16.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(9999.))
                            .bg(t.accent)
                            .text_color(gpui::white())
                            .text_size(px(13.))
                            .line_height(px(19.5))
                            .font_weight(FontWeight::MEDIUM)
                            .shadow(shadows(&t.shadow_sm))
                            .child(icon("send", 14., gpui::white().into()))
                            .child(exact_text(window, ui_text(lang, "发送 ({0})", &[SEND_SHORTCUT]), 13., FontWeight::MEDIUM))
                            .on_click(cx.listener(|view, _, window, cx| view.send(window, cx))),
                    ),
            )
    }

    /// The From picker (Radix popover, `align="start"`, 4px below the button).
    fn render_from_popover(&self, t: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.from_open {
            return None;
        }
        let notice = if self.compose.reply_notice.is_some() { 24. } else { 0. };
        let top = 52. + notice + 6. + 6. + 22.75 + 4.;
        let wash = t.wash;
        let items = self.env.accounts.iter().map(|a| {
            let id = a.id.clone();
            let active = a.id == self.account_id;
            div()
                .id(gpui::SharedString::from(format!("from-{}", a.id)))
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .px(px(10.))
                .py(px(6.))
                .hover(move |s| s.bg(wash))
                .child(account_icon(a, 15., t))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink)
                                .child(a.display_name.clone()),
                        )
                        .child(div().truncate().text_size(px(11.)).line_height(px(16.5)).text_color(t.ink_3).child(a.email.clone())),
                )
                .when(active, |d| d.child(icon("check", 14., t.accent)))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.account_id = id.clone();
                    view.from_open = false;
                    view.changed(cx);
                }))
        });
        Some(
            deferred(
                anchored().position(point(px(66.), px(top))).snap_to_window_with_margin(px(8.)).child(
                    div()
                        .id("from-popover")
                        .occlude()
                        .w(px(288.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.surface_elevated)
                        .p(px(4.))
                        .shadow(shadows(&t.modal_shadow))
                        .children(items)
                        .on_mouse_down_out(cx.listener(|view, _, _, cx| {
                            view.from_open = false;
                            cx.notify();
                        })),
                ),
            )
            .with_priority(2),
        )
    }

    /// The suggestion list under the field being typed in (`placement="bottom start"`,
    /// 4px away).
    fn render_suggestions(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (ix, field) = self.fields.iter().enumerate().find(|(_, f)| f.focused)?;
        let suggestions = field.suggestions(cx);
        if suggestions.is_empty() {
            return None;
        }
        let bounds = field.input.read(cx).bounds()?;
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 32.).min(320.);
        let origin: Point<Pixels> = point(bounds.left(), bounds.bottom() + px(2. + 4.));
        let items = suggestions.into_iter().enumerate().map(|(i, s)| {
            let email = s.email.clone();
            div()
                .id(gpui::SharedString::from(format!("suggestion-{i}")))
                .flex()
                .flex_col()
                .rounded(px(8.))
                .px(px(10.))
                .py(px(6.))
                .text_size(px(12.))
                .line_height(px(18.))
                .when(field.highlighted == Some(i), |d| d.bg(t.wash))
                .when(!s.name.is_empty(), |d| d.child(div().font_weight(FontWeight::MEDIUM).text_color(t.ink).child(s.name.clone())))
                .child(div().text_color(t.ink_2).child(s.email.clone()))
                .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
                    if *hovered {
                        view.fields[ix].highlighted = Some(i);
                        cx.notify();
                    }
                }))
                // The field keeps the focus, as the list box's options don't take it.
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |view, _, _, cx| view.commit(ix, &email, cx)))
        });
        Some(
            deferred(
                anchored().position(origin).snap_to_window_with_margin(px(12.)).child(
                    div()
                        .id("suggestions")
                        .occlude()
                        .w(px(width))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.surface_elevated)
                        .p(px(4.))
                        .shadow(shadows(&t.modal_shadow))
                        .children(items),
                ),
            )
            .with_priority(2),
        )
    }

    fn render_confirm(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let confirm = self.confirm.as_ref()?;
        let width = (f32::from(window.viewport_size().width) * 0.92).min(420.);
        let button = |ix: usize, label: &str| {
            let primary = ix == 1;
            let ring = confirm.keyboard && confirm.focused == ix;
            div()
                .id(if primary { "confirm-accept" } else { "confirm-cancel" })
                .rounded(px(8.))
                .px(px(12.))
                .py(px(6.))
                .when(!primary, |d| d.border_1().border_color(t.border))
                .when(primary, |d| d.bg(t.wash))
                .when(ring, |d| d.border_2().border_color(t.accent))
                .child(label.to_owned())
                .on_click(cx.listener(move |view, _, window, cx| view.finish_confirm(primary, window, cx)))
        };
        const SHADOW_XL: [Shadow; 2] = [
            Shadow(0., 20., 25., -5., gpui::Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false),
            Shadow(0., 8., 10., -6., gpui::Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false),
        ];
        Some(
            deferred(
                div()
                    .id("compose-confirm")
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::rgba(0x00000059))
                    .occlude()
                    .key_context("Confirm")
                    .track_focus(&confirm.focus)
                    .on_key_down(cx.listener(|view, e: &KeyDownEvent, window, cx| view.confirm_key(e, window, cx)))
                    .child(
                        div()
                            .w(px(width))
                            .rounded(px(16.))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface_elevated)
                            .p(px(20.))
                            .text_color(t.ink)
                            .shadow(shadows(&SHADOW_XL))
                            .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(confirm.title.clone()))
                            .child(
                                div()
                                    .mt(px(8.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(t.ink_2)
                                    .children(confirm.reason.split('\n').map(|line| div().child(line.to_owned()))),
                            )
                            .when(!confirm.rows.is_empty(), |d| {
                                d.child(
                                    div()
                                        .mt(px(16.))
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.))
                                        .rounded(px(8.))
                                        .bg(t.wash)
                                        .p(px(12.))
                                        .text_size(px(14.))
                                        .line_height(px(20.))
                                        .children(confirm.rows.iter().map(|(label, value)| {
                                            div()
                                                .child(div().text_size(px(12.)).line_height(px(TEXT_XS_LINE)).text_color(t.ink_3).child(label.clone()))
                                                .children(value.split('\n').map(|line| div().child(line.to_owned())))
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .mt(px(16.))
                                    .flex()
                                    .flex_wrap()
                                    .justify_end()
                                    .gap(px(8.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .children(confirm.cancel.as_ref().map(|c| button(0, c)))
                                    .child(button(1, &confirm.accept)),
                            ),
                    ),
            )
            .with_priority(4),
        )
    }
}

impl Render for ComposeWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let notice = self.compose.reply_notice.clone().filter(|n| !n.is_empty());
        let from_popover = self.render_from_popover(t, cx);
        let suggestions = self.render_suggestions(t, window, cx);
        let confirm = self.render_confirm(t, window, cx);
        let toasts = self.render_toasts(window, cx);
        div()
            .id("compose-window")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family(".SystemUIFont")
            .bg(t.surface_elevated)
            .text_color(t.ink)
            .key_context("ComposeWindow")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(self.render_title_bar(t))
            .children(notice.map(|n| {
                div().px(px(16.)).pt(px(8.)).text_size(px(12.)).line_height(px(TEXT_XS_LINE)).text_color(t.amber).child(n)
            }))
            .child(self.render_address(t, window, cx))
            .child(self.render_body(t, window, cx))
            .children(self.render_attachments(t, cx))
            .children(self.render_ai_drawer(t))
            .child(self.render_toolbar(t, window, cx))
            .children(from_popover)
            .children(suggestions)
            .children(toasts)
            .children(confirm)
    }
}
