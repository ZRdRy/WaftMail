//! The compose window's view (`ComposeWindow` in `src/components/ComposeWindow.tsx`, with
//! `RecipientField.tsx`), laid out to the WebKit rendering of the current app at 720×640:
//! the 52px title bar, the optional reply notice, the address rows (From 35.75, To 35.75,
//! Subject 31.5), the scrolling body (editor at least 240px, 140px above a reply quote), the
//! attachment strip, the AI drawer and the 49px toolbar.
//!
//! The draft (autosave, 存草稿, 舍弃, closing) is in `saving`, attachments in `attachments`,
//! 发送 and its checks in `sending`, and the startup states for screenshots and the
//! end-to-end runs in `demo`.

mod ai;
mod attachments;
mod demo;
mod saving;
mod sending;
mod slash;
mod spelling;

pub(crate) use demo::demo_partial;
pub(crate) use slash::{forget_templates, template_names};

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gpui::{
    anchored, deferred, div, img, point, prelude::*, px, AnyElement, App, Context, Entity, ExternalPaths, FocusHandle, Focusable,
    FontWeight, Image, ImageFormat, KeyDownEvent, MouseButton, Pixels, Point, ScrollHandle, Subscription, Task, Window,
    WindowAppearance,
};
use waftmail_core::models::{ComposeAttachment, ComposeRequest, ContactSuggestion};
use waftmail_rich_text::{EditorTheme, Format, RichTextEditor, RichTextEvent};

use super::exact::{exact_gap, exact_text, exact_truncated};
use super::checks::{address_domain, domain_completions, domain_lacks_suffix, incomplete_address, typed_domain, unsendable_address, with_pending_addresses};
use super::input::{InputEvent, InputStyle, TextInput};
use super::quote_view::{parse_quote, render_quote, QuoteColors, QuoteNode};
use super::reply::{append_quoted_html, append_quoted_text, extract_compose_quoted_reply, quote_to_inline_editor_html, ui_text, QuotedReply};
use super::toast::Toasts;
use super::tooltip::{self, tip};
use super::{compose_window_title, ComposeAccount, ComposeDraft, ComposeEnv};
use crate::app::ThemeChoice;
use crate::i18n::Lang;
use crate::scrollbar::{gutter_px, scrollbar, Source};
use crate::theme::{parse_hex, shadows, Shadow, Theme, DARK, LIGHT};
use crate::widgets::{dialog_button, equal_buttons, icon, DialogButton};

/// `SEND_SHORTCUT` (src/components/KeyCap.tsx), shared by the button and placeholder.
const SEND_SHORTCUT: &str = if cfg!(target_os = "macos") { "⌘↩" } else { "Ctrl+Enter" };
/// The largest file the window takes (`handleAttachFiles`).
const MAX_ATTACHMENT: u64 = 20 * 1024 * 1024;
/// `8ch` of the 13px interface font.
const EIGHT_CH: f32 = 8. * 7.53;

const ADDRESS_TEXT: f32 = 13.;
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
    scroll: ScrollHandle,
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
enum ConfirmAction {
    /// Verify that the message being approved is still the one that was checked.
    Send(sending::SendCheck),
    /// 去开启发信: the account it is written from gets an SMTP server in Settings.
    EnableSending,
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
    /// The account picker's keyboard focus: the account it is on, and whether Tab moved it
    /// there (the focus ring shows only then, as `:focus-visible`).
    from_key: (usize, bool),
    from_focus: FocusHandle,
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
    /// The drawer's and AI 草稿's state (`ai`).
    ai: ai::ComposeAi,
    saving: bool,
    submitting: bool,
    /// The decision model is being asked about the draft before sending; Send waits.
    checking: bool,
    /// The draft is stored (or thrown away) and the window is on its way out.
    closing: bool,
    /// Files picked, pasted or dropped and not yet attached, the one being read included.
    reading_files: usize,
    /// Includes files that are still being read, or failed to stage during a pending send.
    attachment_revision: u64,
    /// Those waiting to be read, one after another (`attachmentQueue`).
    incoming: VecDeque<attachments::Incoming>,
    /// A file is being read and staged.
    reading: bool,
    /// The archive being packed, when that file is one.
    packing: Option<attachments::Packing>,
    revision: u64,
    /// The draft's fingerprint when the window opened.
    initial: Option<String>,
    dirty: bool,
    autosave: Option<Task<()>>,
    title_task: Option<Task<()>>,
    /// The app is locked and the window shows the lock's notice (`app/lock.rs`).
    locked: bool,
    pub(super) toasts: Toasts,
    confirm: Option<Confirm>,
    body_scroll: ScrollHandle,
    /// The attachment strip, which scrolls past a quarter of the window's height.
    attachments_scroll: ScrollHandle,
    focus: FocusHandle,
    dark: bool,
    /// The body's spelling underlines (window/spelling.rs).
    body_spelling: spelling::BodySpelling,
    /// The body's `/` menu while it shows (window/slash.rs).
    slash: Option<slash::Slash>,
    _subscriptions: Vec<Subscription>,
}

fn is_dark(window: &Window, cx: &App) -> bool {
    let system_dark = matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
    cx.global::<ThemeChoice>().is_dark(system_dark)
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
fn fingerprint(req: &ComposeRequest, attachments: &[ComposeAttachment]) -> String {
    let attachments: Vec<serde_json::Value> = attachments
        .iter()
        .map(|a| {
            let token = match &a.staged_id {
                Some(id) => serde_json::json!(id),
                None => serde_json::json!(a.data_base64.len()),
            };
            serde_json::json!([a.filename, token])
        })
        .collect();
    serde_json::to_string(&(&req.account_id, &req.to, &req.cc, &req.bcc, &req.subject, &req.html_body, attachments))
        .expect("the draft fingerprint contains only strings and numbers")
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
    /// Whether the body has something to undo and to redo (the Edit menu enables Undo and Redo
    /// by it, src/system/menu.rs).
    pub(crate) fn body_history(&self, cx: &gpui::App) -> (bool, bool) {
        let editor = self.editor.read(cx).editor();
        (editor.can_undo(), editor.can_redo())
    }

    /// Puts the focus in the body (the Edit menu's test types there).
    /// The body's editor (the e2e demos: app/text_menu_e2e.rs, and app/compose_e2e.rs's
    /// document paste on every system).
    pub(crate) fn body_editor(&self) -> Entity<RichTextEditor> {
        self.editor.clone()
    }

    pub(crate) fn focus_body(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.focus(window, cx));
    }

    pub fn new(mut draft: ComposeDraft, env: Rc<ComposeEnv>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lang = env.lang;
        let dark = is_dark(window, cx);
        let t: &Theme = if dark { &DARK } else { &LIGHT };
        let (editor_html, quote) = extract_compose_quoted_reply(&draft.html_body, draft.quoted_reply.as_ref());
        let body_scroll = ScrollHandle::new();
        let placeholder = ui_text(lang, "输入正文，或输入 / 唤出命令…（支持 {0} 发送）", &[SEND_SHORTCUT]);
        let editor = cx.new(|cx| {
            let mut editor = RichTextEditor::new(&editor_html, placeholder, window, cx);
            editor.set_theme(Some(if dark { EditorTheme::dark() } else { EditorTheme::light() }), cx);
            editor.set_min_height(px(if quote.is_some() { 140. } else { 240. }), cx);
            editor.set_scroll_handle(Some(body_scroll.clone()));
            editor.set_secondary_click_selects_word(crate::text_menu::engine() == crate::text_menu::Engine::WebKitMac);
            editor
        });
        let recipient_style = input_style(t, ADDRESS_TEXT, ADDRESS_LINE, FontWeight::NORMAL);
        let make_field = |list: &[String], window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| {
                let mut input = TextInput::new(lang.t("邮箱地址"), recipient_style, window, cx);
                input.recipients = true;
                // RecipientField's `spellCheck={false}`.
                input.spellcheck = false;
                input
            });
            Field {
                list: list.to_vec(),
                input,
                focused: false,
                needs_address: false,
                matches: None,
                highlighted: None,
                scroll: ScrollHandle::new(),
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
        subscriptions.push(cx.observe_global_in::<ThemeChoice>(window, Self::refresh_theme));
        subscriptions.push(cx.observe_window_appearance(window, Self::refresh_theme));
        // Toasts stop counting down while the window isn't shown (sonner's visibilitychange).
        subscriptions.push(cx.observe_window_visibility(window, |view, visibility, _, cx| view.set_toasts_hidden(!visibility.is_visible(), cx)));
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
            from_key: (0, false),
            from_focus: cx.focus_handle(),
            show_cc: !draft.cc.is_empty(),
            show_bcc: !draft.bcc.is_empty(),
            attachments: std::mem::take(&mut draft.attachments),
            fields,
            subject,
            editor,
            quote,
            quote_nodes,
            quote_expanded: false,
            ai_open: false,
            ai: Default::default(),
            saving: false,
            submitting: false,
            checking: false,
            closing: false,
            reading_files: 0,
            packing: None,
            attachment_revision: 0,
            incoming: VecDeque::new(),
            reading: false,
            revision: 0,
            initial: None,
            dirty: false,
            autosave: None,
            title_task: None,
            locked: false,
            toasts: Toasts::shown_in(window),
            confirm: None,
            body_scroll,
            attachments_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            dark,
            env,
            compose: draft,
            body_spelling: Default::default(),
            slash: None,
            _subscriptions: subscriptions,
        };
        view.initial = Some(view.draft_fingerprint(cx));
        // With recipients filled in (a reply) the caret starts in the body; otherwise in To.
        if view.compose.to.is_empty() && !view.compose.start_at_end {
            let handle = view.fields[0].input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        } else {
            let editor = view.editor.clone();
            let start_at_end = view.compose.start_at_end;
            editor.update(cx, |e, cx| {
                if start_at_end {
                    let (text, _) = e.input_text();
                    let end = text.len();
                    e.select_input_range(end..end, window, cx);
                }
                e.focus(window, cx);
            });
        }
        // Not in packaged builds (the `e2e-drivers` feature, Cargo.toml).
        #[cfg(feature = "e2e-drivers")]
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

    fn refresh_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = is_dark(window, cx);
        if self.dark == dark {
            return;
        }
        self.dark = dark;
        let t = self.theme();
        self.refresh_ai_prompt_theme(t, cx);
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

    // ------------------------------------------------------------------ the draft

    /// `receiveOnly`: the account chosen to send from only receives mail.
    pub(crate) fn receive_only(&self) -> bool {
        self.account(&self.account_id).is_some_and(|a| a.receive_only)
    }

    /// Which accounts only receive, after one was changed in Settings (or by account sync).
    pub(crate) fn follow_receive_only(&mut self, receiving: &[(String, bool)], cx: &mut Context<Self>) {
        let mut accounts = self.env.accounts.clone();
        for account in &mut accounts {
            if let Some((_, receive_only)) = receiving.iter().find(|(id, _)| *id == account.id) {
                account.receive_only = *receive_only;
            }
        }
        self.env = Rc::new(ComposeEnv { accounts, ..(*self.env).clone() });
        // The question about an account that can send by now has nothing left to ask.
        if !self.receive_only() && self.confirm.as_ref().is_some_and(|c| matches!(c.on_accept, ConfirmAction::EnableSending)) {
            self.confirm = None;
        }
        cx.notify();
    }

    /// Whether 发送 is dimmed: the account only receives (a click then says so and how to change
    /// it), or files are still being read.
    pub(crate) fn send_disabled(&self) -> bool {
        self.receive_only() || self.reading_files > 0
    }

    fn account(&self, id: &str) -> Option<&ComposeAccount> {
        self.env.accounts.iter().find(|a| a.id == id)
    }

    /// Only copy an inline attachment's base64 when handing off to the store. A draft
    /// comparison needs the filename and token (or length) alone.
    fn draft_fingerprint(&self, cx: &App) -> String {
        fingerprint(&self.request_fields(cx), &self.attachments)
    }

    /// `buildRequest`.
    fn build_request(&self, cx: &App) -> ComposeRequest {
        ComposeRequest { attachments: self.attachments.clone(), ..self.request_fields(cx) }
    }

    fn request_fields(&self, cx: &App) -> ComposeRequest {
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
            attachments: Vec::new(),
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
        field.lookup = None;
        field.scroll.set_offset(Default::default());
        field.input.update(cx, |i, cx| i.set_text("", cx));
        self.changed(cx);
    }

    fn finish_input(&mut self, ix: usize, cx: &mut Context<Self>) {
        let input = self.fields[ix].input.read(cx).text().to_owned();
        // `name@example` stays to be completed too: mail to it only comes back.
        if !input.trim().is_empty() && (incomplete_address(input.trim()) || domain_lacks_suffix(&input)) {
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
        // With a domain being typed (`name@exam`), the domains this window already knows:
        // the addresses in its fields and in the mail it answers, then the mailboxes' own.
        let own_domains: Vec<String> = typed_domain(&query).map_or_else(Vec::new, |_| self.known_domains());
        self.fields[ix].lookup = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(80)).await;
            let mut items = store.suggest(&query).await;
            // The domain completed from the ones known and the contacts' (`name@example.com`),
            // after the contacts that match as typed.
            if let Some((_, partial)) = typed_domain(&query) {
                let contacts = store.suggest(&format!("@{partial}")).await;
                let domains = own_domains.iter().map(String::as_str).chain(contacts.iter().filter_map(|c| address_domain(&c.email)));
                for email in domain_completions(&query, domains, 3) {
                    if !items.iter().any(|item| item.email.eq_ignore_ascii_case(&email)) {
                        items.push(ContactSuggestion { email, name: String::new(), score: 0 });
                    }
                }
            }
            let _ = this.update(cx, |view, cx| {
                // Typed on meanwhile: the next lookup answers.
                if view.fields[ix].query(cx) != query {
                    return;
                }
                let field = &mut view.fields[ix];
                field.scroll.set_offset(Default::default());
                field.matches = Some((query, items));
                field.highlighted = None;
                cx.notify();
            });
        }));
    }

    /// The domains of the addresses in this window: its recipients, those of the mail it
    /// answers, and the mailboxes that can send it.
    fn known_domains(&self) -> Vec<String> {
        let compose = &self.compose;
        let mut domains: Vec<String> = Vec::new();
        let addresses = self
            .fields
            .iter()
            .flat_map(|field| field.list.iter())
            .chain(compose.to.iter().chain(&compose.cc).chain(&compose.bcc))
            .map(String::as_str)
            .chain(self.env.accounts.iter().map(|account| account.email.as_str()));
        for address in addresses {
            if let Some(domain) = address_domain(address) {
                if !domains.iter().any(|known| known.eq_ignore_ascii_case(domain)) {
                    domains.push(domain.to_owned());
                }
            }
        }
        domains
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
                // A new window may focus To before the first frame attaches the focus
                // listener. Use the actual focus on input, including the first IME edit.
                field.focused = field.input.read(cx).focus_handle(cx).is_focused(window);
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
                if unsendable_address(&input) && suggestions.len() == 1 {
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
                    let next = match (field.highlighted, event) {
                        (None, InputEvent::Down) => 0,
                        (None, _) => count - 1,
                        (Some(h), InputEvent::Down) => (h + 1).min(count - 1),
                        (Some(h), _) => h.saturating_sub(1),
                    };
                    field.highlighted = Some(next);
                    field.scroll.scroll_to_item(next);
                    cx.notify();
                }
            }
            InputEvent::Escape => {
                let field = &mut self.fields[ix];
                field.lookup = None;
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
                let typed = self.body_spelling_update(window, cx);
                self.slash_update(typed.as_deref(), cx);
            }
            RichTextEvent::SelectionChanged => {
                self.body_spelling_update(window, cx);
                self.slash_update(None, cx);
                cx.notify();
            }
            RichTextEvent::Blurred => {
                self.body_spelling_blurred(window, cx);
                self.slash_close(cx);
                cx.notify();
            }
            RichTextEvent::Send => self.send(window, cx),
            RichTextEvent::PastedFiles(files) => self.attach_pasted(files.clone(), cx),
            RichTextEvent::SecondaryClick(click) => self.editor_menu(click.clone(), window, cx),
            _ => cx.notify(),
        }
    }

    /// The body's menu (WebKit's for a contenteditable, src/text_menu.rs): its own commands
    /// go back to the editor.
    fn editor_menu(&mut self, click: waftmail_rich_text::SecondaryClick, window: &mut Window, cx: &mut Context<Self>) {
        use crate::text_menu::{Choice, Command};
        let word = click.text.get(click.selected.clone()).unwrap_or("").to_owned();
        let selected = click.selected.clone();
        let request = crate::text_menu::Request {
            at: click.position,
            text: click.text,
            selected: click.selected,
            kind: crate::text_menu::FieldKind::Rich,
            selection_bounds: click.selection_bounds,
            font_size: waftmail_rich_text::view::FONT_SIZE,
            marks: click.marks,
            // TipTap's contenteditable keeps WebKit's spellcheck.
            spellcheck: true,
            can_undo: click.can_undo,
            can_redo: click.can_redo,
        };
        let window_id = window.window_handle().window_id();
        crate::text_menu::open(request, window, cx, move |view: &mut Self, choice, window, cx| {
            let command = match choice {
                Choice::Command(command) => command,
                // The guess takes the misspelt word's place.
                Choice::Guess(guess) => {
                    view.editor.update(cx, |editor, cx| editor.transform_selection(|_| guess.clone(), window, cx));
                    return;
                }
            };
            match command {
                Command::IgnoreSpelling => crate::spelling::ignore(window_id, &word),
                Command::LearnSpelling => crate::spelling::learn(&word),
                Command::CheckDocument => return view.body_check_document(window, cx),
                _ => {}
            }
            if matches!(command, Command::IgnoreSpelling | Command::LearnSpelling) {
                view.body_spelling_forget(selected.clone(), cx);
            }
            view.editor.update(cx, |editor, cx| match command {
                Command::Cut => editor.cut_selection(window, cx),
                Command::Copy => editor.copy_selection(cx),
                Command::Paste => editor.paste_clipboard(window, cx),
                Command::PasteAsPlainText => editor.paste_clipboard_as_plain_text(window, cx),
                Command::Undo => _ = editor.update_editor(window, cx, |e| e.undo()),
                Command::Redo => _ = editor.update_editor(window, cx, |e| e.redo()),
                Command::SelectAll => _ = editor.update_editor(window, cx, |e| e.run_command("selectAll", &[])),
                Command::Delete => {
                    let selected = editor.input_text().1;
                    if !selected.is_empty() {
                        editor.replace_input_range(selected, "", window, cx);
                    }
                }
                _ if command.control_char().is_some() => {
                    let c = command.control_char().unwrap_or_default();
                    let selected = editor.input_text().1;
                    editor.replace_input_range(selected, c.encode_utf8(&mut [0; 4]), window, cx);
                }
                Command::UpperCase | Command::LowerCase | Command::Capitalize => editor.transform_selection(
                    |text| crate::text_menu::transform(command, text).unwrap_or_else(|| text.to_owned()),
                    window,
                    cx,
                ),
                Command::Bold => _ = editor.toggle(Format::Bold, window, cx),
                Command::Italic => _ = editor.toggle(Format::Italic, window, cx),
                Command::Underline => _ = editor.toggle(Format::Underline, window, cx),
                _ => {}
            })
        });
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

    // ------------------------------------------------------------------ confirmations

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
            match confirm.on_accept {
                ConfirmAction::Send(check) => self.send_confirmed(check, window, cx),
                ConfirmAction::EnableSending => (self.env.enable_sending)(self.account_id.clone(), window.window_handle(), cx),
                ConfirmAction::Dismiss => {}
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
            // Input methods may use the same key to commit a candidate in the subject or
            // an address field. Keep this guard in the window so the field stays editable.
            if super::input::focused(window, cx).is_some_and(|field| field.read(cx).composing()) {
                return;
            }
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
/// website icon, or its initial on the account colour (`DomainIcon`, src/domain_icon.rs).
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
    domain_icon(email, color, size, t)
}

/// `DomainIcon`: the website icon of the address's domain, drawn over the whole box (it comes
/// fitted to the logos' visible box), or while it loads and when there is none, the domain's
/// initial on `color` (src/domain_icon.rs).
pub(crate) fn domain_icon(email: &str, color: &str, size: f32, t: &Theme) -> AnyElement {
    if let Some(image) = crate::domain_icon::icon(email) {
        return div().size(px(size)).flex_none().child(img(image).size(px(size))).into_any_element();
    }
    let initial = crate::domain_icon::initial(email);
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
        .size(px(32.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .text_color(ink2)
        .when(pressed, |d| d.bg(t.wash_strong))
        .when(!pressed, move |d| d.hover(move |s| s.bg(wash).text_color(ink)))
        .child(gpui::svg().path(format!("icons/{name}.svg")).size(px(16.)).flex_none().text_color(ink2))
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
        // `activeAccount`: the account chosen, or none (选择发件账号) when it is gone.
        let active = self.account(&self.account_id).cloned();
        let receive_only = active.as_ref().is_some_and(|a| a.receive_only);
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
                            .child(div().min_w_0().truncate().text_color(t.ink).child(name))
                            .when(receive_only, |d| d.child(div().flex_none().text_color(t.amber).child(self.lang().t("仅收信")))),
                    )
                    .child(icon("chevron-down", 14., t.ink_3))
                    .on_click(cx.listener(|view, _, window, cx| {
                        if view.from_open {
                            view.from_open = false;
                        } else {
                            view.open_from(window, cx);
                        }
                        cx.notify();
                    })),
            )
    }

    /// The account picker opens with the focus on its first account (Radix's
    /// `onOpenAutoFocus`), without a ring until the keyboard moves it.
    fn open_from(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.from_open = true;
        self.from_key = (first_pickable(&self.env.accounts).unwrap_or(0), false);
        window.focus(&self.from_focus, cx);
        cx.notify();
    }

    fn pick_from(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A 仅收信 account's button is `disabled`.
        let Some(account) = self.env.accounts.get(at).filter(|a| !a.receive_only) else { return };
        self.account_id = account.id.clone();
        self.from_open = false;
        self.editor.update(cx, |e, cx| e.focus(window, cx));
        self.changed(cx);
    }

    /// The picker's keys (a Radix popover of buttons): Tab and Shift+Tab move between the
    /// accounts that can send (a 仅收信 one's button is disabled, so the focus passes it by),
    /// Enter or Space picks the focused one, Escape closes it.
    fn on_from_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => {
                self.from_open = false;
                self.editor.update(cx, |e, cx| e.focus(window, cx));
            }
            "tab" if first_pickable(&self.env.accounts).is_some() => {
                let (at, _) = self.from_key;
                let next = step_pickable(&self.env.accounts, at, event.keystroke.modifiers.shift).unwrap_or(at);
                self.from_key = (next, true);
            }
            "enter" | "space" => {
                let at = self.from_key.0;
                self.pick_from(at, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_recipient_row(&self, ix: usize, last: bool, t: &Theme, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = &self.fields[ix];
        let label = ["收件人", "抄送", "密送"][ix];
        let has_error = field.needs_address || field.list.iter().any(|a| unsendable_address(a));
        let chip_focused = field.chips_focus.is_focused(window);
        let chips = field.list.iter().enumerate().map(|(i, address)| {
            let incomplete = unsendable_address(address);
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
                .text_size(px(12.))
                .line_height(px(18.))
                .bg(bg)
                .text_color(fg)
                .when(ring, |d| d.border_2().border_color(fg).px(px(6.)).py(px(0.)))
                .child(exact_truncated(window, address.clone(), 12., 18.))
                .child(
                    div()
                        .id(gpui::SharedString::from(format!("chip-x-{ix}-{i}")))
                        .flex_none()
                        .px(px(2.))
                        .child(exact_text(window, "×", 12., FontWeight::NORMAL))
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
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(ink3)
                .when(!self.show_cc, |d| {
                    d.child(
                        div()
                            .id("show-cc")
                            .hover(move |s| s.text_color(ink))
                            .child(exact_text(window, self.lang().t("抄送"), 12., FontWeight::NORMAL))
                            .on_click(cx.listener(|view, _, window, cx| view.show_field(1, window, cx))),
                    )
                })
                .when(!self.show_bcc, |d| {
                    d.child(
                        div()
                            .id("show-bcc")
                            .hover(move |s| s.text_color(ink))
                            .child(exact_text(window, self.lang().t("密送"), 12., FontWeight::NORMAL))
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
                        .text_size(px(13.))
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
                .text_size(px(12.))
                .line_height(px(18.))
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
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink_2)
                                .child(icon("more-horizontal", 14., t.ink_3))
                                .child(exact_text(window, lang.t(if self.quote_expanded { "收起引用原文" } else { "展开引用原文" }), 12., FontWeight::MEDIUM))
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
                                        .child(exact_text(window, lang.t("移入正文编辑"), 12., FontWeight::NORMAL))
                                        .on_click(cx.listener(|view, _, window, cx| view.inline_quote(window, cx))),
                                )
                                .child(
                                    small_button("quote-remove")
                                        .child(icon("trash2", 12., t.ink_3))
                                        .child(exact_text(window, lang.t("移除引用"), 12., FontWeight::NORMAL))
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
                            .text_size(px(13.))
                            .line_height(px(13. * 1.625))
                            .text_color(t.ink_2)
                            .when(!quote.attribution.is_empty(), |d| {
                                d.child(
                                    div()
                                        .mb(px(6.))
                                        .text_size(px(12.))
                                        .line_height(px(12. * 1.625))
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
        // Hidden while AI writes the reply again over it.
        let editor = if self.ai_draft_writing() {
            div().opacity(0.).child(self.editor.clone()).into_any_element()
        } else {
            self.editor.clone().into_any_element()
        };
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
                    .pt(px(12.))
                    // `pb-14` while AI 草稿 floats over the bottom.
                    .pb(px(if self.ai_draft_bar_shown() { 56. } else { 12. }))
                    .bg(t.paper)
                    .child(div().relative().child(editor).children(self.render_ai_draft_writing(self.theme())))
                    .children(self.render_quote(t, window, cx)),
            )
            .children(scrollbar(t, Source::Div(&self.body_scroll), 0.))
            .children(self.render_ai_draft_bar(self.theme(), window, cx))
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
        let send_disabled = self.send_disabled();
        let (wash, ink, red) = (t.wash, t.ink, t.red);
        let pill = |id: &'static str| {
            div()
                .id(id)
                .h(px(32.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(9999.))
                .text_size(px(13.))
                .line_height(px(19.5))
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
                    ),
                // AI is in the body's `/` menu (window/slash.rs); its drawer closes itself.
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
                            .child(exact_text(window, lang.t("舍弃"), 13., FontWeight::MEDIUM))
                            .on_click(cx.listener(|view, _, window, cx| view.discard(window, cx))),
                    )
                    .child(
                        pill("save")
                            .when(!busy, |d| d.hover(move |s| s.bg(wash).text_color(ink)))
                            .tooltip(tip(lang.t("保存草稿"), t, dark))
                            .tooltip_show_delay(tooltip::DELAY)
                            .child(icon("save", 14., t.ink_2))
                            .child(exact_text(window, lang.t(if self.saving { "保存中…" } else { "存草稿" }), 13., FontWeight::MEDIUM))
                            .on_click(cx.listener(|view, _, window, cx| view.save_and_close(window, cx))),
                    )
                    .child(
                        div()
                            .id("send")
                            .h(px(34.))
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
                            .when(send_disabled, |d| d.opacity(0.45))
                            // Dimmed for a 仅收信 account it still answers: why, and where to change it.
                            .when(self.receive_only(), |d| {
                                d.tooltip(tip(lang.t("这个邮箱仅收信，点击查看如何开启发信"), t, dark)).tooltip_show_delay(tooltip::DELAY)
                            })
                            .child(icon("send", 14., gpui::white().into()))
                            .child(exact_text(window, ui_text(lang, "发送 ({0})", &[SEND_SHORTCUT]), 13., FontWeight::MEDIUM))
                            .when(self.reading_files == 0, |d| d.on_click(cx.listener(|view, _, window, cx| view.send(window, cx)))),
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
        let receive_only = self.lang().t("仅收信");
        let items = self.env.accounts.iter().enumerate().map(|(at, a)| {
            let active = a.id == self.account_id;
            let ring = self.from_key == (at, true) && !a.receive_only;
            // `disabled={a.serverConfig?.receiveOnly}`: the button takes no click; nothing in
            // the app's styles dims it.
            let name = if a.receive_only { format!("{} · {receive_only}", a.display_name) } else { a.display_name.clone() };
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
                .when(ring, |d| d.border_2().border_color(t.accent).px(px(8.)).py(px(4.)))
                .child(account_icon(a, 15., t))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.))
                                .line_height(px(19.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink)
                                .child(name),
                        )
                        .child(div().truncate().text_size(px(12.)).line_height(px(18.)).text_color(t.ink_3).child(a.email.clone())),
                )
                .when(active, |d| d.child(icon("check", 14., t.accent)))
                .when(!a.receive_only, |d| d.on_click(cx.listener(move |view, _, window, cx| view.pick_from(at, window, cx))))
        });
        Some(
            deferred(
                anchored().position(point(px(66.), px(top))).snap_to_window_with_margin(px(8.)).child(
                    div()
                        .id("from-popover")
                        .track_focus(&self.from_focus)
                        .on_key_down(cx.listener(Self::on_from_key))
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
        // 4px under the combo box (its bottom is the input's 2px padding below the text line).
        // Measured against WebKit, the list's border is at y=126 in a new message, a pixel
        // above the text line's bottom + 6 here; so 5, down to the whole pixel.
        let origin: Point<Pixels> = point(bounds.left(), (bounds.bottom() + px(5.)).floor());
        // react-aria keeps the list under the field and makes it no taller than the space
        // down to 12px above the window's edge (`containerPadding`); the rest scrolls.
        let max_height = (f32::from(viewport.height) - f32::from(origin.y) - 12.).max(48.);
        let items = suggestions.into_iter().enumerate().map(|(i, s)| {
            let email = s.email.clone();
            div()
                .id(gpui::SharedString::from(format!("suggestion-{i}")))
                .flex()
                .flex_col()
                .rounded(px(8.))
                .px(px(10.))
                .py(px(6.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .when(field.highlighted == Some(i), |d| d.bg(t.wash))
                .when(!s.name.is_empty(), |d| d.child(div().font_weight(FontWeight::MEDIUM).text_color(t.ink).child(s.name.clone())))
                .child(div().break_all().text_color(t.ink_2).child(s.email.clone()))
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
                        .track_scroll(&field.scroll)
                        .occlude()
                        .w(px(width))
                        .max_h(px(max_height))
                        .overflow_y_scroll()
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
            let accept = ix == 1;
            let (id, kind) = if accept { ("confirm-accept", DialogButton::Main) } else { ("confirm-cancel", DialogButton::Cancel) };
            dialog_button(t, id, label.to_owned(), kind, confirm.keyboard && confirm.focused == ix, window)
                .on_click(cx.listener(move |view, _, window, cx| view.finish_confirm(accept, window, cx)))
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
                                                .child(div().text_size(px(13.)).line_height(px(TEXT_XS_LINE)).text_color(t.ink_3).child(label.clone()))
                                                .children(value.split('\n').map(|line| div().child(line.to_owned())))
                                        })),
                                )
                            })
                            .child(
                                div().mt(px(16.)).flex().justify_end().child(
                                    equal_buttons(if confirm.cancel.is_some() { 2 } else { 1 }, 8.)
                                        .children(confirm.cancel.as_ref().map(|c| button(0, c)))
                                        .child(button(1, &confirm.accept)),
                                ),
                            ),
                    ),
            )
            .with_priority(4),
        )
    }
}

impl Render for ComposeWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // `AppErrorBoundary` wraps the compose window's root too (src/main.tsx): a window that
        // fails to draw shows the error card with 重新加载 (startup.rs).
        let (lang, t) = (self.lang(), self.theme());
        crate::system::windows_appearance::apply(window, t.dark);
        crate::startup::guard_render(self, lang, t, window, cx, |view, window, cx| {
            // 应用锁: a locked app shows no draft, and the window is not named after one
            // (app/lock.rs). The draft itself stays as it is, for when it is unlocked.
            let locked = crate::app::lock::locked(cx);
            if locked != view.locked {
                view.locked = locked;
                if locked {
                    view.title_task = None;
                    window.set_window_title("Waft");
                } else {
                    view.schedule_title(window, cx);
                }
            }
            if locked {
                return crate::app::lock::compose_notice(t, lang);
            }
            div().size_full().child(view.render_compose(window, cx)).child(crate::app::lock::activity_probe()).into_any_element()
        })
    }
}

impl ComposeWindow {
    fn render_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let notice = self.compose.reply_notice.clone().filter(|n| !n.is_empty());
        let from_popover = self.render_from_popover(t, cx);
        let suggestions = self.render_suggestions(t, window, cx);
        let confirm = self.render_confirm(t, window, cx);
        let toasts = self.render_toasts(window, cx);
        let (ai_drawer, ai_menu) = self.render_ai(t, window, cx);
        let slash = self.render_slash(t, window, cx);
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
            // The `/` menu's keys, before the body's own.
            .capture_key_down(cx.listener(Self::slash_key))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| view.drop_files(paths, cx)))
            .child(self.render_title_bar(t))
            .children(notice.map(|n| {
                div().px(px(16.)).pt(px(8.)).text_size(px(13.)).line_height(px(TEXT_XS_LINE)).text_color(t.amber).child(n)
            }))
            .child(self.render_address(t, window, cx))
            .child(self.render_body(t, window, cx))
            .children(self.render_attachments(t, window, cx))
            .children(ai_drawer)
            .child(self.render_toolbar(t, window, cx))
            .children(from_popover)
            .children(suggestions)
            .children(toasts)
            .children(confirm)
            .children(ai_menu)
            .children(slash)
            // Last: the `title`s drawn this frame to the system's tool tips (app/title_tip.rs).
            .child(crate::app::title_tip::apply())
    }
}

/// The first account the From picker can focus and pick (`onOpenAutoFocus` lands on the first
/// button that isn't disabled; a 仅收信 account's is).
fn first_pickable(accounts: &[ComposeAccount]) -> Option<usize> {
    accounts.iter().position(|a| !a.receive_only)
}

/// Where Tab (or Shift+Tab, `back`) moves the picker's focus from `at`: the next account that
/// can send, round the list.
fn step_pickable(accounts: &[ComposeAccount], at: usize, back: bool) -> Option<usize> {
    let count = accounts.len();
    (1..=count)
        .map(|step| if back { (at + count * 2 - step) % count } else { (at + step) % count })
        .find(|&i| !accounts[i].receive_only)
}

#[cfg(test)]
mod from_picker_tests {
    use super::*;

    fn account(id: &str, receive_only: bool) -> ComposeAccount {
        ComposeAccount {
            id: id.into(),
            email: format!("{id}@example.test"),
            display_name: id.into(),
            provider: "customImap".into(),
            color: String::new(),
            signature: String::new(),
            receive_only,
            created_at: 0,
        }
    }

    /// tests/browser/mail-interactions: a 仅收信 account's button is disabled, so the picker's
    /// focus starts at and moves between the accounts that can send.
    #[test]
    fn the_picker_passes_receive_only_accounts_by() {
        let accounts = [account("inbox", true), account("work", false), account("archive", true), account("home", false)];
        assert_eq!(first_pickable(&accounts), Some(1));
        assert_eq!(step_pickable(&accounts, 1, false), Some(3));
        assert_eq!(step_pickable(&accounts, 3, false), Some(1));
        assert_eq!(step_pickable(&accounts, 1, true), Some(3));
        assert_eq!(step_pickable(&accounts, 3, true), Some(1));
        let only = [account("inbox", true)];
        assert_eq!((first_pickable(&only), step_pickable(&only, 0, false)), (None, None));
        let one = [account("work", false)];
        assert_eq!(step_pickable(&one, 0, false), Some(0));
    }
}
