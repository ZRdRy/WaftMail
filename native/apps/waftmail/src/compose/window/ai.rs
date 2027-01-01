//! The compose window's AI (ComposeWindow.tsx and AiDraftBar.tsx, with src/lib/aiDraft.ts):
//!
//! - the drawer under the body, `AI 协同整理与润色`: the quick polish chips, an instruction of
//!   the user's own, the rewrite shown as it is written with 停止, then a preview with
//!   换一版 / 追加到正文 / 采用替换; a failure in plain words; AiQuickSetup when AI isn't set
//!   up or the failure needs setup;
//! - on a reply AI wrote, AiDraftBar floating over the body: 换一版 / 更短 / 更长 write the
//!   reply again (the new version shown over the editor as it comes, AiDraftWriting), every
//!   version is kept, edits included, and ‹ n/m › steps between them.
//!
//! Requests go to the mail core (the desktop's `ai.rs` through `assistant.rs`). AI is set up
//! through the main window (`ai_ui::MainAi`), so both windows see the same service and key.
//! Without a core (the sample mailbox) a stand-in writes a short demo result.
//!
//! The preview uses the AI-specific quote and list metrics, native selection
//! menus and the same entrance as ComposeWindow's suggestion sheet.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use futures::FutureExt;
use gpui::{
    div, prelude::*, px, Animation, AnimationExt, AnyElement, App, Context, Entity, FontWeight, HighlightStyle, Rgba, ScrollHandle,
    StyledText, Subscription, Task, Transformation, Window,
};
use regex::Regex;
use waftmail_core::assistant::{AiFailure, AiFailureKind};
use waftmail_core::models::{AiConfig, AiPolishRequest, AiPolishResponse, AiReplyRequest, AiReplyResponse, AiTestResult, SaveAiConfigRequest};

use super::super::purify::{self, js_trim, Config, Dom};
use super::super::quote_view::{parse_quote, render_selectable_quote, QuoteColors, QuoteNode};
use super::super::reply::signature_html;
use super::super::toast::ToastKind;
use super::super::DraftStore;
use super::ComposeWindow;
use crate::app::ai_ui::{self, press_button, AiHost, QuickSetup, QuickSetupHost, Size, Variant};
use crate::app::settings::field::{Field, FieldEvent};
use crate::i18n::Lang;
use crate::theme::{shadows, Shadow, Theme};
use crate::widgets::{equal_buttons, icon, labels_width};

/// `AI_POLISH_ACTIONS`.
pub(crate) const POLISH_ACTIONS: [(&str, &str); 9] = [
    ("polish", "润色优化"),
    ("organize", "整理结构"),
    ("shorter", "更简洁"),
    ("longer", "更详尽"),
    ("formal", "更专业"),
    ("friendly", "更友好"),
    ("grammar", "纠错排版"),
    ("translate_en", "译英文"),
    ("translate_zh", "译中文"),
];

/// How an AI reply is written again (`Revision`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Revision {
    Different,
    Shorter,
    Longer,
}

impl Revision {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Revision::Different => "different",
            Revision::Shorter => "shorter",
            Revision::Longer => "longer",
        }
    }

    /// `WORKING`.
    fn working(self) -> &'static str {
        match self {
            Revision::Different => "正在换一版…",
            Revision::Shorter => "正在写短一些…",
            Revision::Longer => "正在写长一些…",
        }
    }
}

struct Preview {
    appeared: Instant,
    res: AiPolishResponse,
    nodes: Vec<QuoteNode>,
}

/// The AI state of one compose window.
#[derive(Default)]
pub(super) struct ComposeAi {
    /// The instruction field (`aiPrompt`), made when the drawer first shows.
    prompt: Option<Entity<Field>>,
    /// The body's `/` menu asked for the instruction field: it takes the focus once it is there.
    focus_prompt: bool,
    _prompt_subscription: Option<Subscription>,
    /// `aiBusy`, and the request on screen (`aiRunning`): pieces and results of any other
    /// are ignored.
    busy: bool,
    running: Option<String>,
    /// `aiWritten`: the revised draft as the model writes it.
    written: String,
    written_scroll: ScrollHandle,
    preview: Option<Preview>,
    preview_scroll: ScrollHandle,
    /// The preview's text selected (`.waftmail-ai-preview` is `waftmail-selectable`), and what
    /// a press on it focuses, so ⌘C copies the selection.
    preview_selection: super::super::quote_view::QuoteSelect,
    preview_focus: Option<gpui::FocusHandle>,
    failure: Option<AiFailure>,
    /// `aiFixing`: the failure is being fixed in the quick setup.
    fixing: bool,
    /// `aiLast`: the action and instruction last asked for.
    last: Option<(String, String)>,
    setup: Option<QuickSetup<ComposeWindow>>,
    /// The draft bar was put away (`aiDraftShown` false).
    draft_hidden: bool,
    /// `useAiDraftRedo`: the versions so far and the one on screen.
    versions: Vec<String>,
    at: usize,
    redo: Option<Revision>,
    redo_running: Option<String>,
    redo_written: String,
    redo_failure: Option<(AiFailure, Revision)>,
    /// The drawer opening or closing (`height: 0 ⇄ auto` with its opacity, 160ms
    /// EASE_APPLE), and its height when open, measured.
    drawer_motion: Option<crate::motion::Transition>,
    drawer_height: Rc<Cell<f32>>,
    /// AiDraftBar coming (true) or going, since when (its `initial`/`exit`).
    bar_motion: Cell<Option<(bool, Instant)>>,
    /// AiDraftBar's `layout`: its content's width as last drawn, and the bar's width springing
    /// (SPRING_GENTLE) to it when the content changes.
    bar_content_width: Rc<Cell<Option<f32>>>,
    bar_width: Cell<Option<crate::motion::Spring>>,
    /// AiDraftBar's `AnimatePresence mode="popLayout"`: the content shown, since when (none:
    /// there from the start, `initial={false}`), and the one leaving.
    bar_swap: RefCell<Option<BarSwap>>,
}

/// What the draft bar shows (its `data-state`), with what the row needs while it leaves.
#[derive(Clone)]
enum BarKind {
    Busy(Revision),
    Failed(AiFailure, Revision),
    Idle,
}

struct BarSwap {
    kind: BarKind,
    since: Option<Instant>,
    gone: Option<BarKind>,
}

/// `SWAP`'s `transition`: 140ms EASE_APPLE.
const SWAP: Duration = Duration::from_millis(140);
/// The version switcher's `transition`: 180ms EASE_APPLE.
const SWITCHER_IN: Duration = Duration::from_millis(180);

/// The drawer's `transition`.
const DRAWER: crate::motion::Tween = crate::motion::Tween { duration: Duration::from_millis(160), ease: crate::motion::EASE_APPLE };
/// Its exit: 150ms EASE_APPLE.
const BAR_OUT: Duration = Duration::from_millis(150);

/// What the AI parts of a compose window show, for the end-to-end runs.
#[derive(Clone, Debug, Default)]
pub(crate) struct AiShown {
    pub drawer: bool,
    pub setting_up: bool,
    pub busy: bool,
    pub written: String,
    /// The preview: the change summary, the suggested subject and the HTML.
    pub preview: Option<(String, Option<String>, String)>,
    pub failure: Option<AiFailureKind>,
    /// The draft bar: "idle", "busy" or "failed"; none when it isn't shown.
    pub bar: Option<&'static str>,
    pub bar_failure: Option<AiFailureKind>,
    pub redo_written: String,
    /// The version on screen (from 1) and how many there are.
    pub version: (usize, usize),
    pub body_html: String,
    pub subject: String,
}

// ---------------------------------------------------------------------------------------
// aiDraft.ts

const KEPT_TAGS: &[&str] = &["p", "br", "strong", "b", "em", "i", "u", "s", "a", "ul", "ol", "li", "blockquote", "h1", "h2", "h3", "span"];

/// `cleanRevisedHtml`: the tags the editor keeps, links that open a web page or a new message,
/// and text colour.
pub(crate) fn clean_revised_html(html: &str) -> String {
    let (mut dom, root) = purify::sanitize_to_fragment(html, Config { tags: KEPT_TAGS, attrs: &["href", "style"] });
    for node in dom.descendants(root) {
        if dom.local_name(node) == Some("a") {
            let href = dom.get_attribute(node, "href").map(|h| js_trim(h).to_owned()).unwrap_or_default();
            if !safe_href(&href) {
                dom.remove_attribute(node, "href");
            }
        }
        if let Some(style) = dom.get_attribute(node, "style").map(str::to_owned) {
            dom.remove_attribute(node, "style");
            if let Some(color) = style_color(&style).filter(|c| !c.to_ascii_lowercase().contains("url(")) {
                dom.set_attribute(node, "style", &format!("color: {color};"));
            }
        }
    }
    js_trim(&dom.inner_html(root)).to_owned()
}

/// `SAFE_HREF`: `/^(?:https?:|mailto:)/i`.
fn safe_href(href: &str) -> bool {
    let lower = href.to_ascii_lowercase();
    lower.starts_with("http:") || lower.starts_with("https:") || lower.starts_with("mailto:")
}

/// `element.style.color` as WebKit reads it back: the last valid `color` declaration, hex
/// written as `rgb()`/`rgba()`, functions with WebKit's spacing, keywords in lower case.
fn style_color(style: &str) -> Option<String> {
    let mut found = None;
    for declaration in style.split(';') {
        let Some((name, value)) = declaration.split_once(':') else { continue };
        if !name.trim().eq_ignore_ascii_case("color") {
            continue;
        }
        let value = value.trim();
        let value = match value.to_ascii_lowercase().rfind("!important") {
            Some(at) => value[..at].trim_end(),
            None => value,
        };
        if let Some(color) = css_color(value) {
            found = Some(color);
        }
    }
    found
}

fn css_color(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix('#') {
        let digits: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
        let channels: Vec<u8> = match digits.len() {
            3 | 4 => digits.iter().map(|d| d * 17).collect(),
            6 | 8 => digits.chunks(2).map(|p| p[0] * 16 + p[1]).collect(),
            _ => return None,
        };
        return Some(match channels.as_slice() {
            [r, g, b] | [r, g, b, 255] => format!("rgb({r}, {g}, {b})"),
            [r, g, b, a] => format!("rgba({r}, {g}, {b}, {})", (*a as f32 / 255. * 100.).round() / 100.),
            _ => return None,
        });
    }
    if let Some((func, rest)) = lower.split_once('(') {
        let inner = rest.strip_suffix(')')?;
        if !matches!(func.trim(), "rgb" | "rgba" | "hsl" | "hsla") {
            return None;
        }
        let parts: Vec<&str> = inner.split(|c: char| c == ',' || c.is_whitespace() || c == '/').filter(|p| !p.is_empty()).collect();
        if parts.len() < 3 {
            return None;
        }
        let name = if parts.len() == 4 { format!("{}a", func.trim().trim_end_matches('a')) } else { func.trim().trim_end_matches('a').to_owned() };
        return Some(format!("{name}({})", parts.join(", ")));
    }
    (!lower.is_empty() && lower.chars().all(|c| c.is_ascii_alphabetic())).then_some(lower)
}

/// `partialHtmlText`: readable text of HTML that may stop partway.
pub(crate) fn partial_html_text(html: &str) -> String {
    static PATTERNS: OnceLock<[Regex; 5]> = OnceLock::new();
    let [breaks, items, tags, open_tag, open_entity] = PATTERNS.get_or_init(|| {
        [
            Regex::new(r"(?i)<(?:br|/p|/li|/h[1-6]|/blockquote|/ul|/ol)\b[^>]*>").unwrap(),
            Regex::new(r"(?i)<li\b[^>]*>").unwrap(),
            Regex::new(r"<[^>]*>").unwrap(),
            // A tag still being written.
            Regex::new(r"<[^>]*$").unwrap(),
            // An entity still being written.
            Regex::new(r"(?i)&[#a-z0-9]{0,10}$").unwrap(),
        ]
    });
    let text = breaks.replace_all(html, "\n");
    let text = items.replace_all(&text, "• ");
    let text = tags.replace_all(&text, "");
    let text = open_tag.replace_all(&text, "");
    let text = open_entity.replace_all(&text, "").into_owned();
    // `textarea.innerHTML = text; textarea.value`: the entities decoded.
    let decoded = if text.contains('&') {
        let dom = Dom::parse_document(&text);
        purify::document_body(&dom).map(|body| dom.text_content(body)).unwrap_or(text)
    } else {
        text
    };
    let mut out = String::with_capacity(decoded.len());
    let mut newlines = 0;
    for c in decoded.chars() {
        if c == '\n' {
            newlines += 1;
            if newlines > 2 {
                continue;
            }
        } else {
            newlines = 0;
        }
        out.push(c);
    }
    out.trim_start().to_owned()
}

// ---------------------------------------------------------------------------------------
// Setting AI up, through the main window

impl ComposeWindow {
    pub(super) fn refresh_ai_prompt_theme(&self, t: &Theme, cx: &mut Context<Self>) {
        if let Some(prompt) = &self.ai.prompt {
            prompt.update(cx, |field, cx| {
                field.style = ai_ui::field_style(t, 12., 18., t.ink_3);
                cx.notify();
            });
        }
    }

    /// The mail core this window's drafts go to; none for the sample mailbox.
    fn ai_core(&self) -> Option<waftmail_core::Core> {
        match &self.env.store {
            DraftStore::Core(core) => Some(core.clone()),
            DraftStore::Memory(_) => None,
        }
    }
}

impl AiHost for ComposeWindow {
    fn ai_theme(&self) -> &'static Theme {
        self.theme()
    }

    fn ai_lang(&self) -> Lang {
        self.lang()
    }

    fn host_ai_config(&mut self, cx: &mut Context<Self>) -> AiConfig {
        match ai_ui::main_app(cx) {
            Some(main) => main.update(cx, |app, cx| app.host_ai_config(cx)),
            None => self.ai_core().and_then(|core| core.ai_config().ok()).unwrap_or_default(),
        }
    }

    fn host_ai_test(&mut self, req: SaveAiConfigRequest, cx: &mut Context<Self>) -> BoxFuture<'static, Result<AiTestResult, String>> {
        match (ai_ui::main_app(cx), self.ai_core()) {
            (Some(main), _) => main.update(cx, |app, cx| app.host_ai_test(req, cx)),
            (None, Some(core)) => core.test_ai_connection(req).map(|r| r.map_err(|e| e.to_string())).boxed(),
            (None, None) => futures::future::ready(Err("AI 服务未配置".to_owned())).boxed(),
        }
    }

    fn host_ai_save(&mut self, req: SaveAiConfigRequest, cx: &mut Context<Self>) -> Task<Result<AiConfig, String>> {
        match (ai_ui::main_app(cx), self.ai_core()) {
            (Some(main), _) => main.update(cx, |app, cx| app.host_ai_save(req, cx)),
            (None, Some(core)) => cx.background_spawn(crate::app::saves::guarded(async move { core.save_ai_config(req).map_err(|e| e.to_string()) })),
            (None, None) => Task::ready(Err("AI 服务未配置".to_owned())),
        }
    }

    fn host_ai_saved(&mut self, cfg: AiConfig, cx: &mut Context<Self>) {
        if let Some(main) = ai_ui::main_app(cx) {
            main.update(cx, |app, cx| app.host_ai_saved(cfg, cx));
        }
        cx.notify();
    }
}

fn compose_setup(view: &mut ComposeWindow) -> Option<&mut QuickSetup<ComposeWindow>> {
    view.ai.setup.as_mut()
}

/// `onReady`: the setup goes, and a request that failed for want of it is tried again.
fn compose_setup_ready(view: &mut ComposeWindow, window: &mut Window, cx: &mut Context<ComposeWindow>) {
    view.ai.fixing = false;
    view.ai.setup = None;
    if view.ai.failure.is_some() {
        view.retry_ai_polish(false, window, cx);
    }
    cx.notify();
}

// ---------------------------------------------------------------------------------------
// The drawer: polishing the draft

impl ComposeWindow {
    /// `runAiPolish`.
    pub(crate) fn run_ai_polish(&mut self, action: &str, instruction: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai.busy {
            return;
        }
        let lang = self.lang();
        let (draft_text, draft_html) = {
            let editor = self.editor.read(cx);
            (js_trim(&editor.text()).to_owned(), editor.html())
        };
        if draft_text.is_empty() && js_trim(&instruction).is_empty() {
            self.toast(ToastKind::Info, lang.t("请先输入几句想法，或直接在下方输入 AI 协作指令"), cx);
            return;
        }
        let id = ai_ui::request_id();
        let ai = &mut self.ai;
        ai.last = Some((action.to_owned(), instruction.clone()));
        ai.failure = None;
        ai.preview = None;
        ai.written.clear();
        if ai.prompt.as_ref().is_some_and(|p| p.read(cx).is_focused(window)) {
            window.focus(&self.focus, cx);
        }
        ai.busy = true;
        ai.running = Some(id.clone());
        let req = AiPolishRequest {
            subject: self.subject.read(cx).text().to_owned(),
            draft_html: if draft_text.is_empty() { String::new() } else { draft_html.clone() },
            draft_text,
            action: action.to_owned(),
            custom_instruction: js_trim(&instruction).to_owned(),
            tone: "professional".into(),
        };
        let core = self.ai_core();
        let executor = cx.background_executor().clone();
        let sample_note = lang.t("（示例邮箱没有连接 AI 服务，这是演示结果。）");
        let sample_html = if draft_html.is_empty() || js_trim(&req.draft_text).is_empty() {
            format!("<p>{}</p>", super::super::reply::escape_text(js_trim(&instruction)))
        } else {
            draft_html
        };
        let job = id.clone();
        let (piece_id, done_id) = (id.clone(), id);
        ai_ui::stream_in(
            window,
            cx,
            move |on_text| -> BoxFuture<'static, Result<AiPolishResponse, AiFailure>> {
                match core {
                    Some(core) => core.ai_polish_draft(req, job, move |s| on_text(s)).boxed(),
                    None => ai_ui::sample_answer(executor, job, sample_html, move |s| on_text(s))
                        .map(move |done| {
                            done.map(|html| AiPolishResponse {
                                revised_subject: None,
                                revised_text: partial_html_text(&html),
                                revised_html: html,
                                change_summary: sample_note,
                            })
                        })
                        .boxed(),
                }
            },
            move |view: &mut ComposeWindow, piece, cx| {
                if view.ai.running.as_deref() == Some(piece_id.as_str()) {
                    view.ai.written.push_str(piece);
                    // The newest words stay in view while the draft is rewritten.
                    view.ai.written_scroll.scroll_to_bottom();
                    cx.notify();
                }
            },
            move |view, result, _, cx| {
                if view.ai.running.as_deref() != Some(done_id.as_str()) {
                    return;
                }
                view.ai.running = None;
                view.ai.busy = false;
                view.ai.written.clear();
                match result {
                    Ok(res) => {
                        let html = clean_revised_html(&res.revised_html);
                        let nodes = parse_quote(&html);
                        view.ai.preview_scroll = ScrollHandle::new();
                        view.ai.preview = Some(Preview { appeared: Instant::now(), res: AiPolishResponse { revised_html: html, ..res }, nodes });
                        view.ai.preview_selection.borrow_mut().clear();
                    }
                    Err(failure) if failure.kind != AiFailureKind::Cancelled => view.ai.failure = Some(failure),
                    Err(_) => {}
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// `stopAiPolish`.
    pub(crate) fn stop_ai_polish(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.ai.running.take() {
            ai_ui::stop(&id);
        }
        self.ai.busy = false;
        self.ai.written.clear();
        cx.notify();
    }

    /// `retryAiPolish`: the last request again; `differently` asks for another wording when
    /// there was no instruction.
    pub(crate) fn retry_ai_polish(&mut self, differently: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((action, instruction)) = self.ai.last.clone() else { return };
        let instruction =
            if differently && js_trim(&instruction).is_empty() { self.lang().t("再换个说法润色") } else { instruction };
        self.run_ai_polish(&action, instruction, window, cx);
    }

    /// `applyAiPreview`: the preview replaces the draft (and the subject, when one is
    /// suggested), or is added after it.
    pub(crate) fn apply_ai_preview(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = self.ai.preview.take() else { return };
        let res = preview.res;
        if replace {
            if let Some(subject) = res.revised_subject.as_ref() {
                self.subject.update(cx, |input, cx| input.set_text(subject, cx));
            }
            self.editor.update(cx, |editor, cx| editor.set_html(&res.revised_html, window, cx));
        } else {
            let current = self.editor.read(cx).html();
            self.editor.update(cx, |editor, cx| editor.set_html(&format!("{current}{}", res.revised_html), window, cx));
        }
        if let Some(prompt) = self.ai.prompt.clone() {
            prompt.update(cx, |f, cx| f.set_text("", cx));
        }
        let lang = self.lang();
        self.toast(ToastKind::Success, lang.t(if replace { "已应用 AI 优化结果" } else { "已追加到正文末尾" }), cx);
        cx.notify();
    }

    /// The drawer (`aiOpen`), and the service select's menu over the window while it is
    /// open.
    pub(super) fn render_ai(&mut self, t: &'static Theme, window: &mut Window, cx: &mut Context<Self>) -> (Option<AnyElement>, Option<AnyElement>) {
        // `AnimatePresence initial={false}`: opened and closed with its height and opacity.
        let now = Instant::now();
        let want = if self.ai_open { 1. } else { 0. };
        let motion = self.ai.drawer_motion.get_or_insert_with(|| crate::motion::Transition::at_rest(DRAWER, 0.));
        motion.animate(want, now);
        let (shown, settled) = motion.sample(now);
        if !self.ai_open && settled {
            // AiQuickSetup goes with the drawer.
            self.ai.setup = None;
            return (None, None);
        }
        if !settled {
            window.request_animation_frame();
        }
        let lang = self.lang();
        let cfg = self.host_ai_config(cx);
        let usable = ai_ui::ready(&cfg);
        let setting_up = !usable || self.ai.fixing;
        if setting_up && self.ai.setup.is_none() {
            let intro = match (&self.ai.failure, self.ai.fixing) {
                (Some(failure), true) => lang.diagnostic(&failure.message),
                _ => lang.t("选一个 AI 服务，粘贴它的密钥，就能一起整理和润色这封信。"),
            };
            let setup = self.new_quick_setup("compose-ai", Some(intro), compose_setup, compose_setup_ready, window, cx);
            self.ai.setup = Some(setup);
        } else if !setting_up {
            self.ai.setup = None;
        }
        if self.ai.prompt.is_none() {
            let style = ai_ui::field_style(t, 12., 18., t.ink_3);
            let placeholder = lang.t("告诉 AI 怎么一起改写，例如：语气更委婉，加上周五前给答复…");
            let prompt = cx.new(|cx| Field::new(placeholder, false, style, window, cx));
            self.ai._prompt_subscription = Some(cx.subscribe_in(&prompt, window, |view, field, event: &FieldEvent, window, cx| {
                match event {
                    // A disabled submit button takes no implicit submission.
                    FieldEvent::Submitted => {
                        let text = field.read(cx).text().to_owned();
                        if !view.ai.busy && !js_trim(&text).is_empty() {
                            view.run_ai_polish("custom", text, window, cx);
                        }
                    }
                    FieldEvent::Changed => cx.notify(),
                    _ => {}
                }
            }));
            self.ai.prompt = Some(prompt);
        }
        if std::mem::take(&mut self.ai.focus_prompt) && !setting_up {
            if let Some(prompt) = self.ai.prompt.as_ref() {
                window.focus(&gpui::Focusable::focus_handle(prompt.read(cx), cx), cx);
            }
        }

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.ink)
                    .child(icon("sparkles", 14., t.accent))
                    .child(lang.t("AI 协同整理与润色")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .id("compose-ai-model")
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink_3)
                            .hover(|s| s.text_color(t.ink))
                            .child(if usable { cfg.model.clone() } else { lang.t("未配置") })
                            .on_click(cx.listener(|_, _, _, cx| ai_ui::open_ai_settings(cx))),
                    )
                    // The drawer is opened from the body's `/` menu and closed here.
                    .child(
                        div()
                            .id("compose-ai-close")
                            .size(px(20.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(t.wash))
                            .child(icon("x", 13., t.ink_3))
                            .tooltip(crate::compose::tooltip::tip(lang.t("关闭 AI 面板"), t, t.dark))
                            .tooltip_show_delay(crate::compose::tooltip::DELAY)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.ai_open = false;
                                cx.notify();
                            })),
                    ),
            );

        let mut content = div().flex().flex_col().gap(px(10.));
        let menu = if setting_up {
            content = content.children(self.render_quick_setup(compose_setup, window, cx));
            self.render_quick_setup_menu(compose_setup, window, cx)
        } else {
            content = content.child(self.render_ai_chips(t, cx)).child(self.render_ai_form(t, cx));
            if let Some(failure) = self.ai.failure.as_ref().filter(|_| !self.ai.busy) {
                let retry: Box<dyn Fn(&mut ComposeWindow, &mut Window, &mut Context<ComposeWindow>)> =
                    Box::new(|view, window, cx| view.retry_ai_polish(false, window, cx));
                let setup: Box<dyn Fn(&mut ComposeWindow, &mut Window, &mut Context<ComposeWindow>)> = Box::new(|view, _, cx| {
                    view.ai.fixing = true;
                    cx.notify();
                });
                content = content.children(ai_ui::failure_notice(t, lang, "compose-ai-failure", failure, Some(retry), Some(setup), cx));
            }
            if self.ai.busy {
                content = content.child(self.render_ai_written(t, cx));
            }
            content = content.children(self.render_ai_preview(t, window, cx));
            None
        };
        let measured = self.ai.drawer_height.clone();
        let drawer = div()
            .flex_none()
            .relative()
            .border_t_1()
            .border_color(t.border_subtle)
            .bg(t.list_bg)
            .child(div().px(px(14.)).py(px(10.)).flex().flex_col().gap(px(10.)).child(header).child(content))
            .child(gpui::canvas(move |b, _, _| measured.set(f32::from(b.size.height)), |_, _, _, _| {}).absolute().size_full());
        let drawer = if settled {
            drawer.into_any_element()
        } else {
            // Under Reduce Motion the height (a positional value) goes at once; the opacity
            // still fades.
            let height = if crate::motion::reduced_motion() { want } else { shown } * self.ai.drawer_height.get();
            div().flex().flex_col().overflow_hidden().h(px(height)).opacity(shown).child(drawer).into_any_element()
        };
        (Some(drawer), menu)
    }

    /// The quick polish chips.
    fn render_ai_chips(&self, t: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let busy = self.ai.busy;
        div().flex().flex_wrap().gap(px(4.)).children(POLISH_ACTIONS.iter().enumerate().map(|(ix, (id, label))| {
            let id = *id;
            div()
                .id(("compose-ai-chip", ix))
                .rounded_full()
                .border_1()
                .border_color(t.border_subtle)
                .bg(t.surface)
                .px(px(10.))
                .py(px(2.))
                .text_size(px(12.))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink_2)
                .when(busy, |d| d.opacity(0.5))
                .when(!busy, |d| {
                    d.hover(|s| s.bg(t.wash_strong).text_color(t.ink))
                        .on_click(cx.listener(move |view, _, window, cx| view.run_ai_polish(id, String::new(), window, cx)))
                })
                .child(lang.t(label))
        }))
    }

    /// The instruction and 执行.
    fn render_ai_form(&self, t: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let prompt = self.ai.prompt.clone().expect("made before the drawer is drawn");
        let typed = !js_trim(prompt.read(cx).text()).is_empty();
        let enabled = !self.ai.busy && typed;
        // Keep the draft and cursor in the original field. A disabled input
        // must stay out of the tab order and cannot accept paste or IME edits.
        let field = if self.ai.busy {
            let input = prompt.read(cx);
            let text = if typed { input.text() } else { input.placeholder() };
            div().truncate().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink_3).child(text.to_owned()).into_any_element()
        } else {
            prompt.into_any_element()
        };
        let button = press_button(
            t,
            "compose-ai-run",
            lang.t(if self.ai.busy { "生成中…" } else { "执行" }),
            None,
            Variant::Primary,
            Size::Sm,
            false,
            None,
            !enabled,
        )
        .h(px(28.))
        .text_size(px(12.))
        .line_height(px(18.))
        .when(enabled, |d| {
            d.on_click(cx.listener(|view, _, window, cx| {
                let Some(prompt) = view.ai.prompt.clone() else { return };
                let text = prompt.read(cx).text().to_owned();
                view.run_ai_polish("custom", text, window, cx);
            }))
        });
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.border)
            .bg(t.paper)
            .px(px(10.))
            .py(px(4.))
            .child(div().flex_none().child(icon("wand-2", 14., t.ink_3)))
            .child(div().flex_1().min_w_0().child(field))
            .child(button)
    }

    /// The rewrite as it is written, and 停止.
    fn render_ai_written(&self, t: &'static Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = self.lang();
        let text = partial_html_text(&self.ai.written);
        let body: AnyElement = if text.is_empty() {
            div()
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(t.accent_text)
                .child(lang.t("AI 正在改写…"))
                // `animate-pulse`, at rest under Reduce Motion (index.css's rule).
                .with_animation("compose-ai-pulse", Animation::new(Duration::from_secs(2)).repeat(), |d, delta| {
                    d.opacity(if crate::motion::reduced_motion() { 1. } else { pulse(delta, 0.5) })
                })
                .into_any_element()
        } else {
            div().child(text).into_any_element()
        };
        let stop = press_button(
            t,
            "compose-ai-stop",
            lang.t("停止"),
            Some(div().size(px(9.)).rounded(px(1.5)).bg(t.ink).into_any_element()),
            Variant::Subtle,
            Size::Sm,
            false,
            None,
            false,
        )
        .on_click(cx.listener(|view, _, _, cx| view.stop_ai_polish(cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .id("compose-ai-written")
                    .max_h(px(144.))
                    .overflow_y_scroll()
                    .track_scroll(&self.ai.written_scroll)
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.border_subtle)
                    .bg(t.paper)
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(px(13.))
                    .line_height(px(13. * 1.625))
                    .text_color(t.ink)
                    .child(body),
            )
            .child(div().flex().justify_end().child(stop))
    }

    /// The preview of the rewrite.
    fn render_ai_preview(&mut self, t: &'static Theme, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let focus = self.ai.preview_focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let preview = self.ai.preview.as_ref()?;
        let progress = ease_from(preview.appeared, crate::motion::TRANSITION_FAST.duration, Instant::now());
        if progress < 1. {
            window.request_animation_frame();
        }
        let lang = self.lang();
        let busy = self.ai.busy;
        let colors = QuoteColors { ink: t.ink, nested_ink: t.ink_2, ..QuoteColors::from_theme(t) };
        let subject = preview.res.revised_subject.as_ref().map(|s| {
            div()
                .text_size(px(12.))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink)
                .bg(t.wash)
                .rounded(px(6.))
                .px(px(8.))
                .py(px(4.))
                .child(lang.tf("建议主题：{0}", &[s.as_str()]))
        });
        let redo = press_button(
            t,
            "compose-ai-again",
            lang.t("换一版"),
            Some(icon("rotate-ccw", 12., t.ink_2).into_any_element()),
            Variant::Ghost,
            Size::Sm,
            false,
            None,
            busy,
        )
        .when(!busy, |d| d.on_click(cx.listener(|view, _, window, cx| view.retry_ai_polish(true, window, cx))));
        // Around a label: the icon and its gap, the padding and the border.
        let least = px(labels_width(window, &[&lang.t("追加到正文"), &lang.t("采用替换")], 13., FontWeight::MEDIUM) + 40.);
        let append = press_button(t, "compose-ai-append", lang.t("追加到正文"), None, Variant::Subtle, Size::Sm, false, None, false)
            .min_w(least)
            .on_click(cx.listener(|view, _, window, cx| view.apply_ai_preview(false, window, cx)));
        let replace = press_button(
            t,
            "compose-ai-replace",
            lang.t("采用替换"),
            Some(icon("check", 12., gpui::white().into()).into_any_element()),
            Variant::Primary,
            Size::Sm,
            false,
            None,
            false,
        )
        .min_w(least)
        .on_click(cx.listener(|view, _, window, cx| view.apply_ai_preview(true, window, cx)));
        Some(
            div()
                .opacity(progress)
                .relative()
                .top(px(if crate::motion::reduced_motion() { 0. } else { 4. * (1. - progress) }))
                .rounded(px(12.))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.paper)
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .shadow(shadows(&t.shadow_sm))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .child(div().font_weight(FontWeight::MEDIUM).text_color(t.accent_text).child(preview.res.change_summary.clone()))
                        .child(
                            div()
                                .id("compose-ai-close-preview")
                                .flex_none()
                                .text_color(t.ink_3)
                                .hover(|s| s.text_color(t.ink))
                                .child(lang.t("关闭预览"))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.ai.preview = None;
                                    cx.notify();
                                })),
                        ),
                )
                .children(subject)
                .child(
                    div()
                        .id("compose-ai-preview")
                        .max_h(px(144.))
                        .overflow_y_scroll()
                        .track_scroll(&self.ai.preview_scroll)
                        .track_focus(&focus)
                        // ⌘C copies what is selected in it; a press elsewhere ends the selection.
                        .on_action(cx.listener(|view, _: &crate::app::Copy, _, cx| {
                            if let Some(text) = view.ai.preview_selection.borrow().selected() {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                            }
                        }))
                        // A secondary click on the selection: WebKit's menu for selected page text
                        // (Look Up, Translate, Search, Copy, Share…, Speech), as the desktop's
                        // compose window, which keeps WebKit's own menu, shows it.
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(|view, e: &gpui::MouseDownEvent, window, cx| {
                                let (text, bounds) = {
                                    let selection = view.ai.preview_selection.borrow();
                                    if !selection.selected_at(e.position) {
                                        return;
                                    }
                                    (selection.selected().unwrap_or_default(), selection.selection_bounds())
                                };
                                cx.stop_propagation();
                                // The native menu may return after focus or selection changed.
                                let copy = text.clone();
                                let request = crate::text_menu::Request {
                                    at: e.position,
                                    selected: 0..text.len(),
                                    text,
                                    kind: crate::text_menu::FieldKind::ReadOnly,
                                    selection_bounds: bounds.unwrap_or_default(),
                                    font_size: super::super::quote_view::SIZE,
                                    marks: [false; 3],
                                    spellcheck: false,
                                    can_undo: false,
                                    can_redo: false,
                                };
                                crate::text_menu::open(request, window, cx, move |_, choice, _, cx| {
                                    if choice == crate::text_menu::Choice::Command(crate::text_menu::Command::Copy) {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy));
                                    }
                                });
                            }),
                        )
                        .on_mouse_down_out({
                            let selection = self.ai.preview_selection.clone();
                            move |_, window, _| {
                                if selection.borrow().selected().is_some() {
                                    selection.borrow_mut().clear();
                                    window.refresh();
                                }
                            }
                        })
                        .child(render_selectable_quote(
                            "compose-ai-preview-text",
                            &preview.nodes,
                            &colors,
                            &self.ai.preview_selection,
                            &focus,
                            crate::app::selectable::selection_colors(t),
                            window,
                        )),
                )
                .child(div().flex().items_center().justify_end().gap(px(6.)).pt(px(4.)).child(redo).child(equal_buttons(2, 6.).child(append).child(replace))),
        )
    }
}

// ---------------------------------------------------------------------------------------
// AiDraftBar: writing an AI reply again

impl ComposeWindow {
    fn ai_signature(&self) -> String {
        self.env.accounts.iter().find(|a| a.id == self.compose.account_id).map(|a| a.signature.clone()).unwrap_or_default()
    }

    /// `bodyText`: the words of the reply, without the signature placed under it.
    fn ai_body_text(&self, cx: &App) -> String {
        let text = self.editor.read(cx).text();
        let text = js_trim(&text);
        let signature = self.ai_signature();
        let signature = js_trim(&signature);
        match text.strip_suffix(signature) {
            Some(body) if !signature.is_empty() => js_trim(body).to_owned(),
            _ => text.to_owned(),
        }
    }

    /// `kept`: the versions so far, with the one on screen as it now reads.
    fn ai_kept_versions(&self, cx: &App) -> Vec<String> {
        let current = self.editor.read(cx).html();
        if self.ai.versions.is_empty() {
            return vec![current];
        }
        self.ai.versions.iter().enumerate().map(|(i, v)| if i == self.ai.at { current.clone() } else { v.clone() }).collect()
    }

    /// `showDraftBar`.
    pub(super) fn ai_draft_bar_shown(&self) -> bool {
        self.compose.ai_reply.is_some() && !self.ai.draft_hidden
    }

    /// `redo`: the reply written again.
    pub(crate) fn redo_ai_draft(&mut self, revision: Revision, window: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self.compose.ai_reply.clone() else { return };
        if self.ai.redo_running.is_some() {
            return;
        }
        let previous = self.ai_body_text(cx);
        let list = self.ai_kept_versions(cx);
        let id = ai_ui::request_id();
        self.ai.redo_running = Some(id.clone());
        self.ai.redo_failure = None;
        self.ai.redo_written.clear();
        self.ai.redo = Some(revision);
        // `setEditable(false)`: nothing typed goes into the draft while it is rewritten.
        window.focus(&self.focus, cx);
        let req = AiReplyRequest { previous_version: previous, revision: revision.id().to_owned(), ..request };
        let core = self.ai_core();
        let executor = cx.background_executor().clone();
        let sample = self.lang().t("（示例邮箱没有连接 AI 服务，这是演示草稿。）");
        let signature = self.ai_signature();
        let job = id.clone();
        let (piece_id, done_id) = (id.clone(), id);
        ai_ui::stream_in(
            window,
            cx,
            move |on_text| -> BoxFuture<'static, Result<AiReplyResponse, AiFailure>> {
                match core {
                    Some(core) => core.ai_generate_reply(req, job, move |s| on_text(s)).boxed(),
                    None => ai_ui::sample_answer(executor, job, sample, move |s| on_text(s))
                        .map(|done| {
                            done.map(|text| AiReplyResponse {
                                subject: String::new(),
                                html_body: format!("<p>{}</p>", super::super::reply::escape_text(&text)),
                                text_body: text,
                            })
                        })
                        .boxed(),
                }
            },
            move |view: &mut ComposeWindow, piece, cx| {
                if view.ai.redo_running.as_deref() == Some(piece_id.as_str()) {
                    view.ai.redo_written.push_str(piece);
                    cx.notify();
                }
            },
            move |view, result, window, cx| {
                if view.ai.redo_running.as_deref() != Some(done_id.as_str()) {
                    return;
                }
                view.ai.redo_running = None;
                view.ai.redo = None;
                view.ai.redo_written.clear();
                match result {
                    Ok(res) => {
                        let html = format!("{}{}", res.html_body, signature_html(&signature));
                        view.editor.update(cx, |editor, cx| editor.set_html(&html, window, cx));
                        let mut next = list;
                        next.push(view.editor.read(cx).html());
                        view.ai.at = next.len() - 1;
                        view.ai.versions = next;
                    }
                    Err(failure) if failure.kind != AiFailureKind::Cancelled => view.ai.redo_failure = Some((failure, revision)),
                    Err(_) => {}
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// The bar's 停止.
    pub(crate) fn stop_ai_draft(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.ai.redo_running.take() {
            ai_ui::stop(&id);
        }
        self.ai.redo = None;
        self.ai.redo_written.clear();
        cx.notify();
    }

    /// `step`: the version before or after the one on screen.
    pub(crate) fn step_ai_draft(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai.redo.is_some() {
            return;
        }
        let list = self.ai_kept_versions(cx);
        let to = self.ai.at as isize + by;
        if to < 0 || to as usize >= list.len() {
            return;
        }
        let html = list[to as usize].clone();
        self.ai.versions = list;
        self.ai.at = to as usize;
        self.editor.update(cx, |editor, cx| editor.set_html(&html, window, cx));
        cx.notify();
    }

    /// Whether the new version is being written over the editor (the editor hidden).
    pub(super) fn ai_draft_writing(&self) -> bool {
        self.ai.redo.is_some()
    }

    /// `AiDraftWriting`: the new version as it is written, over the editor in its own type.
    pub(super) fn render_ai_draft_writing(&self, t: &'static Theme) -> Option<AnyElement> {
        self.ai.redo?;
        let text = self.ai.redo_written.clone();
        let base = div()
            .id("compose-ai-draft-writing")
            .absolute()
            .left_0()
            .right_0()
            .top_0()
            .min_h(gpui::relative(1.))
            .occlude()
            .bg(t.paper)
            .text_size(px(14.))
            .line_height(px(14. * 1.65))
            .text_color(t.ink);
        if text.is_empty() {
            let accent = t.wash_strong;
            return Some(
                base.child(div().pt(px(6.)).flex().flex_col().gap(px(10.)).children([88., 72., 80., 46.].into_iter().enumerate().map(
                    move |(i, width)| {
                        div().h(px(12.)).w(gpui::relative(width / 100.)).rounded_full().bg(accent).with_animation(
                            ("compose-ai-skeleton", i),
                            Animation::new(Duration::from_millis(1400)).repeat(),
                            // `.waftmail-ai-skeleton`'s animation is off under Reduce Motion.
                            move |d, delta| {
                                d.opacity(if crate::motion::reduced_motion() { 1. } else { pulse((delta - i as f32 * 90. / 1400.).rem_euclid(1.), 0.45) })
                            },
                        )
                    },
                )))
                .into_any_element(),
            );
        }
        // Paragraphs sit as close as the editor sets them, so nothing moves when the draft lands.
        static GAPS: OnceLock<Regex> = OnceLock::new();
        let text = GAPS.get_or_init(|| Regex::new(r"\n{2,}").unwrap()).replace_all(&text, "\n").into_owned();
        let accent = t.accent;
        // A soft caret after the last word (`.waftmail-ai-caret`).
        let full = format!("{text}\u{2009}\u{258F}");
        let caret = text.len()..full.len();
        Some(
            base.child(div().with_animation("compose-ai-caret", Animation::new(Duration::from_secs(1)).repeat(), move |d, delta| {
                // `.waftmail-ai-caret`'s blink is off under Reduce Motion.
                let color = Rgba { a: if crate::motion::reduced_motion() { 1. } else { pulse(delta, 0.2) }, ..accent };
                d.child(StyledText::new(full.clone()).with_highlights([(caret.clone(), HighlightStyle { color: Some(color.into()), ..Default::default() })]))
            }))
            .into_any_element(),
        )
    }

    /// `AiDraftBar`, centred 12px above the bottom of the body.
    pub(super) fn render_ai_draft_bar(&self, t: &'static Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // `AnimatePresence`: it comes in on a spring and goes in 150ms.
        let shown = self.ai_draft_bar_shown();
        let now = Instant::now();
        let since = match self.ai.bar_motion.get() {
            Some((was, since)) if was == shown => since,
            None if !shown => return None,
            _ => {
                self.ai.bar_motion.set(Some((shown, now)));
                now
            }
        };
        if !shown && now.duration_since(since) >= BAR_OUT {
            // The next bar comes at its own width.
            self.ai.bar_width.set(None);
            self.ai.bar_content_width.set(None);
            self.ai.bar_swap.borrow_mut().take();
            return None;
        }
        let kind = match (self.ai.redo, self.ai.redo_failure.clone()) {
            (Some(revision), _) => BarKind::Busy(revision),
            (None, Some((failure, revision))) => BarKind::Failed(failure, revision),
            (None, None) => BarKind::Idle,
        };
        let (swapped, gone) = {
            let mut swap = self.ai.bar_swap.borrow_mut();
            let swap = swap.get_or_insert_with(|| BarSwap { kind: kind.clone(), since: None, gone: None });
            if std::mem::discriminant(&swap.kind) != std::mem::discriminant(&kind) {
                swap.gone = Some(std::mem::replace(&mut swap.kind, kind.clone()));
                swap.since = Some(now);
            } else {
                swap.kind = kind.clone();
            }
            let k = swap.since.map_or(1., |since| ease_from(since, SWAP, now));
            if k >= 1. {
                swap.gone = None;
            }
            (swap.since, swap.gone.clone())
        };
        let k = swapped.map_or(1., |since| ease_from(since, SWAP, now));
        // The switcher comes in with the idle row (not on the bar's first showing).
        let switcher = swapped.map_or(1., |since| ease_from(since, SWITCHER_IN, now));
        if k < 1. || switcher < 1. {
            window.request_animation_frame();
        }
        let still = crate::motion::reduced_motion();
        let lift = |y: f32| if still { 0. } else { y };
        // `SWAP`: the new row rises 4px into place as it fades in, at its own place (`layout=
        // "position"`: it goes where the bar's edge takes it); the old one, out of the layout
        // (`popLayout`), rises 4px more as it fades out.
        let inner = div()
            .relative()
            .opacity(k)
            .top(px(lift(4. * (1. - k))))
            .child(self.bar_content(&kind, switcher, t, cx));
        let leaving = gone.map(|gone| {
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .opacity(1. - k)
                .child(div().relative().top(px(lift(-4. * k))).child(self.bar_content(&gone, 1., t, cx)))
        });
        // `layout`: the bar's width follows its content's on a spring. The content is measured
        // where it is drawn (at its own width, the bar clipping it), so the bar starts from the
        // width it had and moves to the new one from the next frame.
        let content_width = self.ai.bar_content_width.clone();
        let inner = div()
            .flex_none()
            .relative()
            .child(inner)
            .children(leaving)
            .child(
                gpui::canvas(
                    move |b, window, _| {
                        let w = f32::from(b.size.width);
                        if content_width.get().is_none_or(|was| (was - w).abs() > 0.25) {
                            content_width.set(Some(w));
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );
        // `pl-2.5 pr-1` and the 1px border on each side.
        let chrome = 10. + 4. + 2.;
        let width = self.ai.bar_content_width.get().map(|content| {
            let mut spring = self.ai.bar_width.get().unwrap_or_else(|| crate::motion::Spring::at_rest(crate::motion::SPRING_GENTLE, content));
            if spring.target() != content {
                if crate::motion::reduced_motion() {
                    spring = crate::motion::Spring::at_rest(crate::motion::SPRING_GENTLE, content);
                } else {
                    spring.retarget(content, now);
                }
            }
            self.ai.bar_width.set(Some(spring));
            let (w, _, rest) = spring.sample(now);
            if !rest {
                window.request_animation_frame();
            }
            w + chrome
        });
        let (pose, moving) = bar_pose(shown, since, now);
        if moving {
            window.request_animation_frame();
        }
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(12.))
                .flex()
                .justify_center()
                .child(bar_motion(
                    pose,
                    div()
                        .id("compose-ai-draft-bar")
                        .when_some(width, |d, w| d.w(px(w)))
                        .when(shown, |d| d.occlude())
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .overflow_hidden()
                        .rounded_full()
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.surface_elevated)
                        .pl(px(10.))
                        .pr(px(4.))
                        .shadow(shadows(&shadow_md(t)))
                        .child(inner),
                ))
                .into_any_element(),
        )
    }

    /// The bar's row for `kind`: busy, failed or idle; `switcher` how far the version
    /// switcher has come in.
    fn bar_content(&self, kind: &BarKind, switcher: f32, t: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.lang();
        let bar_button = |id: &'static str| {
            div()
                .id(id)
                .flex_none()
                .h(px(28.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded_full()
                .px(px(8.))
                .text_size(px(12.))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink_2)
        };
        let divider = |mx: (f32, f32)| div().flex_none().ml(px(mx.0)).mr(px(mx.1)).h(px(14.)).w(px(1.)).bg(t.border);
        match kind {
            BarKind::Busy(revision) => {
                let revision = *revision;
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .child(div().flex_none().with_animation("compose-ai-breathe", Animation::new(Duration::from_millis(1600)).repeat(), {
                    let accent = t.accent;
                    move |d, delta| {
                        // `.waftmail-ai-breathe` is off under Reduce Motion.
                        let k = if crate::motion::reduced_motion() { 0. } else { 1. - pulse(delta, 0.) };
                        let scale = 1. - 0.12 * k;
                        d.opacity(1. - 0.45 * k).child(icon("sparkles", 14., accent).with_transformation(Transformation::scale(gpui::size(scale, scale))))
                    }
                }))
                .child(shimmer("compose-ai-shimmer", lang.t(revision.working()), t))
                .child(
                    bar_button("compose-ai-draft-stop")
                        .ml(px(4.))
                        .hover(|s| s.bg(t.wash_strong).text_color(t.ink))
                        .child(div().size(px(8.)).rounded(px(1.)).bg(t.ink_2))
                        .child(lang.t("停止"))
                        .on_click(cx.listener(|view, _, _, cx| view.stop_ai_draft(cx))),
                )
                .into_any_element()
            }
            BarKind::Failed(failure, revision) => {
                let (failure, revision) = (failure.clone(), *revision);
            let setup = ai_ui::needs_setup(failure.kind);
            let retry = !setup && ai_ui::worth_retrying(failure.kind);
            let red = t.red;
            let red_button = |id: &'static str, label: String| {
                bar_button(id).text_color(red).hover(|s| s.bg(t.wash_strong).text_color(red)).child(label)
            };
            div()
                .id("compose-ai-draft-failure")
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .text_color(red)
                // `title={failure.detail || undefined}`: the system's tool tip.
                .when(!failure.detail.is_empty(), |d| crate::app::title_tip::title(d, failure.detail.clone().into(), t))
                .child(div().flex_none().child(icon("alert-circle", 14., red)))
                .child(div().min_w_0().max_w(px(300.)).overflow_hidden().text_ellipsis().text_size(px(12.)).child(lang.diagnostic(&failure.message)))
                .when(setup, |d| {
                    let label = lang.t(if failure.kind == AiFailureKind::Key { "更新密钥" } else { "修改 AI 设置" });
                    d.child(red_button("compose-ai-draft-setup", label).on_click(cx.listener(|view, _, _, cx| {
                        view.ai.redo_failure = None;
                        view.ai_open = true;
                        view.ai.fixing = true;
                        cx.notify();
                    })))
                })
                .when(retry, |d| {
                    d.child(
                        red_button("compose-ai-draft-retry", lang.t("重试"))
                            .on_click(cx.listener(move |view, _, window, cx| view.redo_ai_draft(revision, window, cx))),
                    )
                })
                .child(
                    bar_button("compose-ai-draft-dismiss-failure")
                        // `title={label}` (BarButton): the system's tool tip.
                        .map(|d| crate::app::title_tip::title(d, lang.t("关闭").into(), t))
                        .w(px(24.))
                        .px_0()
                        .justify_center()
                        .hover(|s| s.bg(t.wash_strong))
                        .child(icon("x", 12., t.ink_2))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.ai.redo_failure = None;
                            cx.notify();
                        })),
                )
                .into_any_element()
            }
            BarKind::Idle => {
            let count = self.ai.versions.len();
            let at = self.ai.at;
            let redo = |id: &'static str, revision: Revision, label: String, leading: Option<AnyElement>, cx: &mut Context<Self>| {
                bar_button(id)
                    .hover(|s| s.bg(t.wash_strong).text_color(t.ink))
                    .children(leading)
                    .child(label)
                    .on_click(cx.listener(move |view, _, window, cx| view.redo_ai_draft(revision, window, cx)))
            };
            let step = |id: &'static str, name: &'static str, by: isize, enabled: bool, cx: &mut Context<Self>| {
                bar_button(id)
                    // `title={label}` (BarButton): the system's tool tip.
                    .map(|d| crate::app::title_tip::title(d, lang.t(if by < 0 { "上一版" } else { "下一版" }).into(), t))
                    .w(px(24.))
                    .px_0()
                    .justify_center()
                    .child(icon(name, 14., t.ink_2))
                    .when(!enabled, |d| d.opacity(0.4))
                    .when(enabled, |d| {
                        d.hover(|s| s.bg(t.wash_strong)).on_click(cx.listener(move |view, _, window, cx| view.step_ai_draft(by, window, cx)))
                    })
            };
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .whitespace_nowrap()
                .child(div().flex_none().child(icon("sparkles", 14., t.accent)))
                .child(
                    div()
                        .ml(px(4.))
                        .mr(px(6.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.ink_3)
                        .child(lang.t("AI 草稿")),
                )
                .child(divider((0., 4.)))
                .child(redo("compose-ai-draft-different", Revision::Different, lang.t("换一版"), Some(icon("rotate-ccw", 12., t.ink_2).into_any_element()), cx))
                .child(redo("compose-ai-draft-shorter", Revision::Shorter, lang.t("更短"), None, cx))
                .child(redo("compose-ai-draft-longer", Revision::Longer, lang.t("更长"), None, cx))
                .when(count > 1, |d| {
                    d.child(
                        div()
                            .ml(px(2.))
                            // `initial={{ opacity: 0, x: -4 }}` over 180ms EASE_APPLE.
                            .relative()
                            .opacity(switcher)
                            .left(px(if crate::motion::reduced_motion() { 0. } else { -4. * (1. - switcher) }))
                            .flex()
                            .items_center()
                            .child(divider((0., 2.)))
                            .child(step("compose-ai-draft-previous", "chevron-left", -1, at > 0, cx))
                            .child(
                                div()
                                    .min_w(px(36.))
                                    .flex()
                                    .justify_center()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(t.ink_3)
                                    .child(format!("{}/{}", at + 1, count)),
                            )
                            .child(step("compose-ai-draft-next", "chevron-right", 1, at + 1 < count, cx)),
                    )
                })
                .child(divider((2., 2.)))
                .child(
                    bar_button("compose-ai-draft-dismiss")
                        // `title={label}` (BarButton): the system's tool tip.
                        .map(|d| crate::app::title_tip::title(d, lang.t("收起").into(), t))
                        .w(px(24.))
                        .px_0()
                        .justify_center()
                        .hover(|s| s.bg(t.wash_strong))
                        .child(icon("x", 12., t.ink_3))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.ai.draft_hidden = true;
                            cx.notify();
                        })),
                )
                .into_any_element()
        }
        }
    }
}

/// How far an EASE_APPLE move of `duration` begun at `since` has come.
fn ease_from(since: Instant, duration: Duration, now: Instant) -> f32 {
    use crate::motion::{Transition, Tween, EASE_APPLE};
    let mut t = Transition::at_rest(Tween { duration, ease: EASE_APPLE }, 0.);
    t.animate(1., since);
    t.sample(now).0
}

/// AiDraftBar's `initial={{ opacity: 0, y: 10, scale: 0.97 }}` sprung (SPRING_GENTLE) to rest
/// from `since`, or its `exit` (opacity 0, y 8, scale 0.97 in 150ms EASE_APPLE): its opacity,
/// y and scale now, and whether it is still moving. Under Reduce Motion y and scale jump.
fn bar_pose(shown: bool, since: Instant, now: Instant) -> ((f32, f32, f32), bool) {
    use crate::motion::{reduced_motion, Spring, Transition, Tween, EASE_APPLE, SPRING_GENTLE};
    let still = reduced_motion();
    if shown {
        let mut fade = Spring::at_rest(SPRING_GENTLE, 0.).fading();
        fade.retarget(1., since);
        let mut rise = Spring::at_rest(SPRING_GENTLE, 10.);
        rise.retarget(0., since);
        let mut grow = Spring::at_rest(SPRING_GENTLE, 0.97);
        grow.retarget(1., since);
        let ((o, _, a), (y, _, b), (s, _, c)) = (fade.sample(now), rise.sample(now), grow.sample(now));
        let (y, s) = if still { (0., 1.) } else { (y, s) };
        ((o.clamp(0., 1.), y, s), !(a && (still || b && c)))
    } else {
        let mut out = Transition::at_rest(Tween { duration: BAR_OUT, ease: EASE_APPLE }, 1.);
        out.animate(0., since);
        let (k, done) = out.sample(now);
        let (y, s) = if still { (0., 1.) } else { (8. * (1. - k), 0.97 + 0.03 * k) };
        ((k, y, s), !done)
    }
}

/// The bar drawn at `pose` (opacity, y, scale about its centre; its layout place unchanged).
fn bar_motion((opacity, y, scale): (f32, f32, f32), bar: gpui::Stateful<gpui::Div>) -> AnyElement {
    gpui::scaled(scale, bar.opacity(opacity).relative().top(px(y))).into_any_element()
}

/// `--waftmail-shadow-md` (index.css).
fn shadow_md(t: &Theme) -> [Shadow; 2] {
    let rgba = |r: f32, g: f32, b: f32, a| Rgba { r: r / 255., g: g / 255., b: b / 255., a };
    if t.dark {
        [Shadow(0., 10., 28., 0., rgba(0., 0., 0., 0.40), false), Shadow(0., 0., 0., 0.5, rgba(255., 255., 255., 0.08), true)]
    } else {
        [Shadow(0., 8., 24., 0., rgba(15., 18., 28., 0.08), false), Shadow(0., 0., 0., 0.5, rgba(15., 18., 28., 0.06), false)]
    }
}

/// An ease-in-out pulse: 1 at the ends of the cycle, `low` halfway.
fn pulse(delta: f32, low: f32) -> f32 {
    let x = if delta < 0.5 { delta * 2. } else { (1. - delta) * 2. };
    // cubic-bezier(0.42, 0, 0.58, 1), near enough.
    let eased = x * x * (3. - 2. * x);
    1. - (1. - low) * eased
}

/// `.waftmail-ai-shimmer`: the words in ink-3 with a band of accent-text sweeping across them
/// every 1.8s (the gradient is 250% wide; its middle runs from -25% to 125% of the text).
fn shimmer(id: &'static str, text: String, t: &Theme) -> impl IntoElement {
    let (base, lit) = (t.ink_3, t.accent_text);
    div().text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).with_animation(
        id,
        Animation::new(Duration::from_millis(1800)).repeat(),
        move |d, delta| {
            let peak = -0.25 + 1.5 * delta;
            let n = text.chars().count().max(1) as f32;
            let highlights: Vec<_> = text
                .char_indices()
                .enumerate()
                .map(|(i, (start, c))| {
                    let x = (i as f32 + 0.5) / n;
                    // Under Reduce Motion the words are all accent-text, without the sweep.
                    let k = if crate::motion::reduced_motion() { 1. } else { (1. - ((x - peak) / 0.375).abs()).max(0.) };
                    let mix = Rgba { r: base.r + (lit.r - base.r) * k, g: base.g + (lit.g - base.g) * k, b: base.b + (lit.b - base.b) * k, a: base.a + (lit.a - base.a) * k };
                    (start..start + c.len_utf8(), HighlightStyle { color: Some(mix.into()), ..Default::default() })
                })
                .collect();
            d.child(StyledText::new(text.clone()).with_highlights(highlights))
        },
    )
}

// ---------------------------------------------------------------------------------------
// For the screenshots and the end-to-end runs

impl ComposeWindow {
    /// The AI states for screenshots (`--demo compose:filled+ai-drawer`, `--select t03 --demo
    /// compose-reply:ai-bar`; ui-reference/compose-window.tsx's `ai`): "ai-setup" the drawer
    /// without AI set up, "ai-drawer" set up, "ai-preview" 润色优化's preview, "ai-bar" a reply
    /// AI wrote with AI 草稿, "ai-bar-versions" that bar after 换一版. AI is "set up" in the
    /// main window's settings as the reference's is (DeepSeek, a key saved); the sample
    /// mailbox's stand-in answers.
    pub(super) fn run_ai_demo(&mut self, part: &str, window: &mut Window, cx: &mut Context<Self>) {
        // After the window is built: setting AI up goes through the main window's app.
        let part = part.to_owned();
        cx.defer_in(window, move |view, window, cx| view.run_ai_demo_now(&part, window, cx));
    }

    fn run_ai_demo_now(&mut self, part: &str, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(part, "ai-drawer" | "ai-preview" | "ai-bar" | "ai-bar-versions") {
            let cfg = AiConfig {
                enabled: true,
                provider_preset: "deepseek".into(),
                base_url: "https://api.deepseek.com/v1".into(),
                model: "deepseek-flash".into(),
                auto_analyze_phishing: false,
                has_api_key: true,
                ..Default::default()
            };
            self.host_ai_saved(cfg, cx);
        }
        match part {
            "ai-setup" | "ai-drawer" => self.ai_open = true,
            "ai-preview" => {
                self.ai_open = true;
                // The drawer's field exists once it is drawn; 润色优化 needs none.
                self.run_ai_polish("polish", String::new(), window, cx);
            }
            "ai-bar" | "ai-bar-versions" => {
                self.compose.ai_reply = Some(AiReplyRequest {
                    thread_id: self.compose.thread_id.clone().unwrap_or_default(),
                    intent: "confirm".into(),
                    tone: "professional".into(),
                    custom_instruction: String::new(),
                    intent_prompt: String::new(),
                    tone_prompt: String::new(),
                    guidance: String::new(),
                    audience: Vec::new(),
                    previous_version: String::new(),
                    revision: String::new(),
                });
                if part == "ai-bar-versions" {
                    self.redo_ai_draft(Revision::Different, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// The preview's selection, for the end-to-end test.
    pub(crate) fn ai_preview_selection(&self) -> super::super::quote_view::QuoteSelect {
        self.ai.preview_selection.clone()
    }

    pub(crate) fn ai_shown(&self, cx: &App) -> AiShown {
        AiShown {
            drawer: self.ai_open,
            setting_up: self.ai.setup.is_some(),
            busy: self.ai.busy,
            written: partial_html_text(&self.ai.written),
            preview: self.ai.preview.as_ref().map(|p| (p.res.change_summary.clone(), p.res.revised_subject.clone(), p.res.revised_html.clone())),
            failure: self.ai.failure.as_ref().map(|f| f.kind),
            bar: self.ai_draft_bar_shown().then(|| if self.ai.redo.is_some() { "busy" } else if self.ai.redo_failure.is_some() { "failed" } else { "idle" }),
            bar_failure: self.ai.redo_failure.as_ref().map(|f| f.0.kind),
            redo_written: self.ai.redo_written.clone(),
            version: (self.ai.at + 1, self.ai.versions.len().max(1)),
            body_html: self.editor.read(cx).html(),
            subject: self.subject.read(cx).text().to_owned(),
        }
    }

    /// AI 帮我写 in the body's `/` menu: the drawer opens with the caret in its instruction.
    pub(super) fn ai_focus_prompt(&mut self) {
        self.ai.focus_prompt = true;
    }

    /// Opens or closes the AI drawer, as the `/` menu's AI rows and the drawer's × do.
    pub(crate) fn press_ai_button(&mut self, cx: &mut Context<Self>) {
        self.ai_open = !self.ai_open;
        cx.notify();
    }

    /// AI 草稿's 换一版 ("different"), 更短 ("shorter") or 更长 ("longer").
    pub(crate) fn press_ai_redo(&mut self, revision: &str, window: &mut Window, cx: &mut Context<Self>) {
        let revision = match revision {
            "shorter" => Revision::Shorter,
            "longer" => Revision::Longer,
            _ => Revision::Different,
        };
        self.redo_ai_draft(revision, window, cx);
    }

    /// The instruction typed and submitted, as Return does.
    pub(crate) fn submit_ai_instruction(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(prompt) = self.ai.prompt.clone() {
            prompt.update(cx, |f, cx| f.set_text(text, cx));
        }
        if !self.ai.busy && !js_trim(text).is_empty() {
            self.run_ai_polish("custom", text.to_owned(), window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revised_html_keeps_what_the_editor_keeps() {
        let dirty = r#"<h1>Hi</h1><p onclick="x()">A <a href="javascript:alert(1)">bad</a> and <a href="https://ok.example/a">good</a> <a href="mailto:a@b.example">mail</a></p><img src="x"><script>x()</script><p style="color:#ff0000; font-size: 40px">red</p><table><tr><td>cell</td></tr></table>"#;
        assert_eq!(
            clean_revised_html(dirty),
            r#"<h1>Hi</h1><p>A <a>bad</a> and <a href="https://ok.example/a">good</a> <a href="mailto:a@b.example">mail</a></p><p style="color: rgb(255, 0, 0);">red</p>cell"#
        );
    }

    #[test]
    fn style_keeps_only_the_colour() {
        assert_eq!(style_color("font-weight: bold; color: RED !important"), Some("red".into()));
        assert_eq!(style_color("color:#0f08"), Some("rgba(0, 255, 0, 0.53)".into()));
        assert_eq!(style_color("color: rgb(1,2,3)"), Some("rgb(1, 2, 3)".into()));
        assert_eq!(style_color("background: url(x); color: url(evil)"), None);
        assert_eq!(style_color("font-size: 12px"), None);
    }

    #[test]
    fn partial_html_reads_as_text() {
        assert_eq!(partial_html_text("<p>Hello &amp; welcome</p><ul><li>one</li><li>tw"), "Hello & welcome\n• one\n• tw");
        assert_eq!(partial_html_text("<p>Cut &am"), "Cut ");
        assert_eq!(partial_html_text("<p>Half a <stro"), "Half a ");
        assert_eq!(partial_html_text("<p>a</p><p></p><p></p><p>b</p>"), "a\n\nb\n");
        assert_eq!(partial_html_text(""), "");
    }
}
