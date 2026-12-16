//! The reader's own interactions around the mail body, as the WebView reader has them:
//!
//! - the text menu: 复制 / 翻译 / 问 AI / 复制并打开必应翻译 for the selected text, opened by a
//!   right click (or Control-click) on the selection, the ContextMenu key or Shift+F10 in the
//!   body. 复制 copies, 翻译 and 问 AI open the selection's panel (`reader/translation_panel.rs`);
//! - the keys of the focused body (the frame's `keydown` listener in SandboxedEmailFrame.tsx):
//!   `t` translates the selection, ⌘A selects the whole body; the window's single-key shortcuts
//!   don't reach a focused body, as they don't reach the frame;
//! - the toggle for quoted history ("··· 展开历史引用" / "收起引用内容") below the body.
//!
//! A conversation shows a body per expanded message (`app/thread_reader.rs`); each keeps its own
//! selection, as the frames do, and these work on the body they were used in.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gpui::{
    actions, deferred, div, point, prelude::*, px, AnyElement, App, ClipboardItem, Context, FocusHandle,
    FontWeight, KeyBinding, KeyDownEvent, Pixels, Point, SharedString, Size, TextRun, Window,
};
use waftmail_mail_view::{LinkEvent, MailBodyState, TextEvent};

use super::{toast, WaftApp};

pub(crate) mod find;
mod find_e2e;
mod keys_e2e;
// The 更多 menu's export, print and unsubscribe actions, the 退订 chip, and attachments.
pub(crate) mod attachments;
mod export_demo;
pub(crate) mod export;
mod print;
pub(crate) mod translation;
mod translation_panel;
use crate::theme::shadows;
use crate::widgets::icon;

actions!(reader, [SelectAllInBody, OpenTextMenu, TranslateSelection, ToggleTranslate]);

/// The toolbar's `transition-all duration-200` (Tailwind's default timing function).
const TOOLBAR_FADE: crate::motion::Tween =
    crate::motion::Tween { duration: std::time::Duration::from_millis(200), ease: crate::motion::EASE_TAILWIND };

/// The key context of the focused mail body.
pub const BODY: &str = "MailBody";

/// The reader's keys. `list` is where the window's single-key shortcuts apply.
pub(crate) fn bind_keys(cx: &mut App, list: &str) {
    cx.bind_keys([
        // The frame's own keys while it has the focus.
        KeyBinding::new(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" }, SelectAllInBody, Some(BODY)),
        KeyBinding::new("shift-f10", OpenTextMenu, Some(BODY)),
        KeyBinding::new("t", TranslateSelection, Some(BODY)),
        // useHotkeys.ts: T (any case) toggles the translation of the open mail.
        KeyBinding::new("t", ToggleTranslate, Some(list)),
        KeyBinding::new("shift-t", ToggleTranslate, Some(list)),
        // useHotkeys.ts: I opens AiReplyPopover for the open conversation.
        KeyBinding::new("i", super::ai_reply::AiReply, Some(list)),
    ]);
    // ⌘F, ⌘G and ⇧⌘G: find in the open mail (reader/find.rs).
    find::bind_keys(cx);
}

pub(crate) struct ReaderState {
    pub text_menu: Option<TextMenu>,
    /// AiReplyPopover (app/ai_reply.rs).
    pub ai_reply: super::ai_reply::AiReplyState,
    /// The open conversation's messages and bodies (`app/thread_reader.rs`).
    pub thread: Option<super::thread_reader::ThreadView>,
    /// The message the next conversation opened is opened at (a search result's).
    pub open_at: Option<String>,
    /// The message whose body the last link event came from, which the link check reads.
    pub link_source: Option<String>,
    /// The message whose recipient details are open, and the width of their label column.
    pub recipients: Option<(String, f32)>,
    /// The press that closed recipient details, so the same press on their button doesn't
    /// open them again.
    pub recipients_closed: Option<(String, Point<Pixels>)>,
    /// The message whose one-time code was just copied.
    pub copied_code: Option<String>,
    /// Its 复制 / 已复制 swap, while it moves (`thread_reader::CodeSwap`).
    pub code_swap: Option<(String, super::thread_reader::CodeSwap)>,
    /// The toolbar's glass (0 paper, 1 glass), on `transition-all duration-200`.
    pub toolbar_glass: std::cell::Cell<(crate::motion::Transition, u32)>,
    /// The mail's translation and the selection's translation panel (`reader/translation.rs`).
    pub translation: translation::TranslationState,
    /// The find bar, while it is open (`reader/find.rs`).
    pub find: Option<find::FindBar>,
    /// 查看导出正文, the image preview, and the attachments and 退订 at work (`reader/export.rs`).
    pub files: export::FilesState,
    /// A conversation opened after the skeleton, kept back until its bodies are made
    /// (`thread_reader::PendingView`).
    pub pending: Option<super::thread_reader::PendingView>,
    /// Bodies to make on the background thread, and the number of the last one asked for.
    pub body_jobs: futures::channel::mpsc::UnboundedSender<super::thread_reader::BodyJob>,
    pub builds: std::cell::Cell<u64>,
    /// Bodies laid out lately, kept to be shown again (`thread_reader/kept_bodies.rs`).
    pub kept_bodies: std::rc::Rc<std::cell::RefCell<super::thread_reader::KeptBodies>>,
    /// The link in a body the keyboard focus is on (`app/link_focus.rs`).
    pub link_focus: Option<super::link_focus::LinkFocus>,
    /// The widths the last bodies were shown at (in a card, flat), which the next is laid out
    /// for while it is made.
    pub body_widths: std::cell::Cell<[f32; 2]>,
    /// The same while the column was widened for a wide body (`data-mail-wide`).
    pub body_wide_widths: std::cell::Cell<[f32; 2]>,
}

impl ReaderState {
    pub fn new(cx: &mut Context<WaftApp>) -> Self {
        ReaderState {
            pending: None,
            body_jobs: super::thread_reader::body_maker(cx),
            builds: std::cell::Cell::new(0),
            kept_bodies: Default::default(),
            link_focus: None,
            body_widths: std::cell::Cell::new([0.0; 2]),
            body_wide_widths: std::cell::Cell::new([0.0; 2]),
            text_menu: None,
            ai_reply: Default::default(),
            thread: None,
            open_at: None,
            link_source: None,
            recipients: None,
            recipients_closed: None,
            copied_code: None,
            code_swap: None,
            translation: Default::default(),
            files: Default::default(),
            toolbar_glass: std::cell::Cell::new((crate::motion::Transition::at_rest(TOOLBAR_FADE, 0.), 0)),
            find: None,
        }
    }
}

/// The open text menu.
pub(crate) struct TextMenu {
    /// The selected text when it opened (`selection.toString()`), which 复制 copies.
    text: String,
    /// The body it was opened on; it closes when that body's selection changes or it goes.
    source: Weak<RefCell<MailBodyState>>,
    /// The selection's anchor in the window (x, top, bottom), where 翻译 opens its panel.
    anchor: (f32, f32, f32),
    /// The panel's top-left corner in the window, and its width.
    origin: Point<Pixels>,
    width: f32,
    /// The item with the focus, and whether the focus shows (`:focus-visible`, after keys).
    focused: usize,
    focus_visible: bool,
    focus: FocusHandle,
    /// What dismisses it when it changes: the reader's scroll position and the window size.
    scroll: Point<Pixels>,
    viewport: Size<Pixels>,
}

impl TextMenu {
    /// The text it was opened for.
    pub fn text(&self) -> &str {
        &self.text
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextAction {
    Copy,
    Translate,
    AskAi,
    CopyAndOpenBing,
}

const ITEMS: [(TextAction, &str, &str); 4] = [
    (TextAction::Copy, "copy", "复制"),
    (TextAction::Translate, "languages", "翻译"),
    (TextAction::AskAi, "sparkles", "问 AI"),
    (TextAction::CopyAndOpenBing, "external-link", "复制并打开必应翻译"),
];
// Keep the selection out of URLs, browser history and automatic provider requests.
// Only the user can paste the copied text into the external translator.
const BING_TRANSLATOR: &str = "https://www.bing.com/translator";
/// `min-w-32`.
const MENU_MIN_W: f32 = 128.;
/// 1px border and `p-1` on each side.
const MENU_CHROME: f32 = 10.;
/// `min-h-8` items with a `gap-0.5` between them.
const ITEM_H: f32 = 32.;
const ITEM_GAP: f32 = 2.;

fn menu_height() -> f32 {
    MENU_CHROME + ITEMS.len() as f32 * ITEM_H + (ITEMS.len() - 1) as f32 * ITEM_GAP
}

/// Radix Popover's placement of the menu (`side="bottom" align="start" sideOffset={6}`,
/// `collisionPadding={8}` inside the reader): below a one-pixel-wide anchor at `x` spanning
/// `top..bottom`, above it when it doesn't fit below (floating-ui's `flip`, keeping the side
/// that overflows less when neither fits), moved sideways back inside the reader (`shift`)
/// but not off the anchor (`limitShift`), and rounded to device pixels.
fn place(x: f32, top: f32, bottom: f32, size: (f32, f32), reader: (f32, f32, f32, f32), scale: f32) -> (f32, f32) {
    let (w, h) = size;
    let (l, t, r, b) = (reader.0 + 8., reader.1 + 8., reader.2 - 8., reader.3 - 8.);
    let below = bottom + 6.;
    let above = top - 6. - h;
    let over_below = below + h - b;
    let over_above = t - above;
    let y = if over_below <= 0. || (over_above > 0. && over_below <= over_above) { below } else { above };
    let x = x.min(r - w).max(l).max(x - w).min(x + 1.);
    let round = |v: f32| (v * scale).round() / scale;
    (round(x), round(y))
}

pub(super) fn text_width(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    let mut font = gpui::font(".SystemUIFont");
    font.weight = weight;
    let run = TextRun { len: text.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None, letter_spacing: Default::default() };
    f32::from(window.text_system().shape_line(SharedString::from(text.to_string()), px(size), &[run], None).width)
}

/// The ContextMenu key (the Application key of PC keyboards; AppKit's `NSMenuFunctionKey`).
fn is_context_menu_key(event: &KeyDownEvent) -> bool {
    let m = &event.keystroke.modifiers;
    !m.alt && !m.control && !m.platform && matches!(event.keystroke.key.as_str(), "menu" | "contextmenu" | "apps" | "\u{f735}")
}

/// Windows drag regions use the window surface (the paper there). On Linux the
/// wgpu backend also lacks backdrop blur, so keep text behind the toolbar covered.
fn toolbar_background(t: &crate::theme::Theme, glass: f32, can_blur: bool) -> gpui::Rgba {
    if !can_blur || glass <= 0. {
        return t.paper;
    }
    if glass >= 1. {
        return t.glass;
    }
    // Interpolate premultiplied colours as CSS does.
    let (a, b) = (t.paper, t.glass);
    let alpha = a.a + (b.a - a.a) * glass;
    let channel = |x: f32, y: f32| (x * a.a + (y * b.a - x * a.a) * glass) / alpha;
    gpui::Rgba { r: channel(a.r, b.r), g: channel(a.g, b.g), b: channel(a.b, b.b), a: alpha }
}

impl WaftApp {
    /// The reader's toolbar: on the paper (`bg-paper border-transparent`) until the reader has
    /// scrolled more than 16px, then glass (`waftmail-glass border-b border-border`: 84% paper,
    /// blur 22px, saturate 165%), fading between the two over 200 ms as WebKit transitions the
    /// background, border colour and backdrop filter (a change back half way takes the time it
    /// had covered).
    pub(super) fn toolbar_glass(&self, toolbar: gpui::Div, scrolled: bool) -> AnyElement {
        let t = self.theme();
        let now = std::time::Instant::now();
        let (mut fade, mut generation) = self.reader.toolbar_glass.get();
        let target = if scrolled { 1. } else { 0. };
        if fade.target() != target {
            fade.retarget(target, now);
            generation += 1;
            self.reader.toolbar_glass.set((fade, generation));
        }
        let style = move |d: gpui::Div, glass: f32| {
            let can_blur = cfg!(target_os = "macos");
            let glass = glass.clamp(0., 1.);
            let d = d.border_color(crate::theme::Theme::alpha(t.border, glass)).bg(toolbar_background(t, glass, can_blur));
            if can_blur && glass > 0. {
                d.backdrop_blur(px(22. * glass)).backdrop_saturate(1. + 0.65 * glass)
            } else {
                d
            }
        };
        let (value, done) = fade.sample(now);
        if done {
            return style(toolbar, value).into_any_element();
        }
        // Frames until it comes to rest, and one more to draw it there: the whole transition,
        // not the time left (see `Spring::span`).
        let left = fade.span() + std::time::Duration::from_millis(8);
        gpui::AnimationExt::with_animation(
            toolbar,
            SharedString::from(format!("toolbar-glass-{generation}")),
            gpui::Animation::new(left),
            move |d, _| style(d, fade.sample(std::time::Instant::now()).0),
        )
        .into_any_element()
    }

    /// Routes a new body's secondary clicks here, and gives the link buttons the window's
    /// focus. (An open text menu closes at the next frame, the selection being gone.)
    pub(super) fn attach_reader(&self, state: &mut MailBodyState) {
        let me = self.me.clone();
        state.on_text = Some(std::rc::Rc::new(move |event, window, cx| {
            if let Some(view) = me.upgrade() {
                view.update(cx, |app, cx| app.on_text_event(event, window, cx));
            }
        }));
        state.link_focus = Some(self.focus.clone());
        // The wide body's scroll row in the theme's colours (bodies are made again when it
        // changes).
        let t = self.theme();
        state.slider = waftmail_mail_view::SliderColors { track: t.wash_strong, thumb: t.scroll_thumb_hover, icon: t.ink_3 };
    }

    /// `__waftContextMenu` for the reader: the text menu when the selection is under the
    /// pointer, otherwise the link menu on a link, otherwise nothing.
    fn on_text_event(&mut self, event: TextEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            TextEvent::SecondaryClick { position, link } => {
                if self.open_text_menu(Some(position), false, window, cx) {
                    return;
                }
                if let Some(hit) = link {
                    self.on_link_event(LinkEvent::Menu(hit, position), window, cx);
                }
            }
        }
    }

    /// `readMailTextSelection` in the window: the selected text, the anchor (x, top, bottom)
    /// in window coordinates, when it is within the reader's height, and the body it is in.
    /// At a pointer position, the body whose selection is under it; from the keyboard, the
    /// focused body.
    fn text_selection(&self, at: Option<Point<Pixels>>, window: &Window) -> Option<(String, f32, f32, f32, Weak<RefCell<MailBodyState>>)> {
        let bodies: Vec<Rc<RefCell<MailBodyState>>> = match at {
            Some(_) => self.reader_bodies().cloned().collect(),
            None => self.focused_card(window).and_then(|c| c.body.clone()).into_iter().collect(),
        };
        bodies.iter().find_map(|rc| {
            let body = rc.borrow();
            let doc_point = match at {
                Some(p) => Some(body.from_window(p)?),
                None => None,
            };
            let selection = body.doc.text_action_selection(doc_point)?;
            let (x, top, bottom) = match at {
                Some(p) => (f32::from(p.x), f32::from(p.y), f32::from(p.y)),
                None => {
                    let origin = body.to_window(0., 0.)?;
                    let (ox, oy) = (f32::from(origin.x), f32::from(origin.y));
                    (ox + selection.x, oy + selection.top, oy + selection.bottom)
                }
            };
            // The reader section spans the window's height.
            let height = f32::from(window.viewport_size().height);
            (bottom > 0. && top < height).then(|| (selection.text, x, top, bottom, Rc::downgrade(rc)))
        })
    }

    /// Opens the text menu for the selection (at a pointer position, or below the end of the
    /// selection from the keyboard). Without a selection there it closes an open one.
    pub(super) fn open_text_menu(&mut self, at: Option<Point<Pixels>>, keyboard: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((text, x, top, bottom, source)) = self.text_selection(at, window) else {
            self.close_text_menu(false, window, cx);
            return false;
        };
        let lang = self.lang;
        let widest = ITEMS.iter().map(|(_, _, label)| text_width(window, &lang.t(label), 12., FontWeight::MEDIUM)).fold(0f32, f32::max);
        // Items: `px-2`, a 14px icon and a `gap-1.5` before the label.
        let width = (MENU_CHROME + 16. + 14. + 6. + widest).max(MENU_MIN_W);
        let viewport = window.viewport_size();
        let reader = (self.reader_left(), 0., f32::from(viewport.width), f32::from(viewport.height));
        let (mx, my) = place(x, top, bottom, (width, menu_height()), reader, window.scale_factor());
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.reader.translation.panel = None;
        self.reader.text_menu = Some(TextMenu {
            text,
            source,
            anchor: (x, top, bottom),
            origin: point(px(mx), px(my)),
            width,
            focused: 0,
            focus_visible: keyboard,
            focus,
            scroll: self.reader_scroll.offset(),
            viewport,
        });
        cx.notify();
        true
    }

    fn close_text_menu(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.reader.text_menu.take() {
            if refocus || menu.focus.is_focused(window) {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    fn run_text_action(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(&(action, _, _)) = ITEMS.get(index) else { return };
        let Some(menu) = self.reader.text_menu.as_ref() else { return };
        let text = menu.text.clone();
        let (anchor, source) = (menu.anchor, menu.source.clone());
        // Escape and 复制 give the focus back to the reader; the panels take it in the app.
        self.close_text_menu(true, window, cx);
        match action {
            TextAction::Copy | TextAction::CopyAndOpenBing => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let title = self.lang.t("已复制");
                self.toast_for(toast::ToastKind::Success, title, None, std::time::Duration::from_millis(1000), cx);
                if action == TextAction::CopyAndOpenBing {
                    cx.open_url(BING_TRANSLATOR);
                }
            }
            TextAction::Translate => self.open_translation_panel(text, anchor, &source, window, cx),
            TextAction::AskAi => self.open_text_panel(translation_panel::PanelKind::Ai, text, anchor, &source, window, cx),
        }
    }

    fn text_menu_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.reader.text_menu.as_mut() else { return };
        let n = ITEMS.len();
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        match key {
            "escape" => {
                cx.stop_propagation();
                self.close_text_menu(true, window, cx);
                return;
            }
            "down" | "up" | "home" | "end" => {
                menu.focused = match key {
                    "home" => 0,
                    "end" => n - 1,
                    "up" => (menu.focused + n - 1) % n,
                    _ => (menu.focused + 1) % n,
                };
            }
            // Tab moves between the buttons; past either end the focus leaves the popover,
            // which closes it.
            "tab" => {
                if (shift && menu.focused == 0) || (!shift && menu.focused + 1 == n) {
                    self.close_text_menu(true, window, cx);
                    return;
                }
                menu.focused = if shift { menu.focused - 1 } else { menu.focused + 1 };
            }
            "enter" | "space" => {
                let index = menu.focused;
                cx.stop_propagation();
                self.run_text_action(index, window, cx);
                return;
            }
            _ => return,
        }
        menu.focus_visible = true;
        cx.stop_propagation();
        cx.notify();
    }

    /// Closes the text menu when what it was opened for changed (the selection, which the
    /// app polls every 120ms; the reader's scroll position; the window size), then draws it.
    /// Without a menu, the selection's translation panel when it is open (the same popover in
    /// the app).
    pub(super) fn render_text_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(menu) = self.reader.text_menu.as_ref() else { return self.render_translation_panel(window, cx) };
        let selection = menu.source.upgrade().and_then(|b| b.borrow().doc.selection_string());
        if selection.as_deref() != Some(menu.text.as_str())
            || self.reader_scroll.offset() != menu.scroll
            || window.viewport_size() != menu.viewport
        {
            self.close_text_menu(false, window, cx);
            return None;
        }
        let menu = self.reader.text_menu.as_ref()?;
        let t = self.theme();
        let lang = self.lang;
        let items = ITEMS.iter().enumerate().map(|(ix, (_, name, label))| {
            let lit = menu.focus_visible && menu.focused == ix;
            div()
                .id(("text-menu-item", ix))
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(ITEM_H))
                .px(px(8.))
                .rounded(px(6.))
                .text_size(px(12.))
                .line_height(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink)
                .when(lit, |d| d.bg(t.wash_strong))
                .hover(|s| s.bg(t.wash_strong))
                .child(icon(name, 14., t.ink_2))
                .child(lang.t(label))
                .on_click(cx.listener(move |app, _, window, cx| app.run_text_action(ix, window, cx)))
        });
        let panel = div()
            .id("text-menu")
            .occlude()
            .track_focus(&menu.focus)
            .key_context("Menu")
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.text_menu_key_down(e, window, cx)))
            // A press anywhere else closes it (Radix's DismissableLayer), and still reaches
            // what is under it.
            .on_mouse_down_out(cx.listener(|app, _, window, cx| app.close_text_menu(false, window, cx)))
            .absolute()
            .left(menu.origin.x)
            .top(menu.origin.y)
            .w(px(menu.width))
            .flex()
            .flex_col()
            .gap(px(ITEM_GAP))
            .p(px(4.))
            .border_1()
            .border_color(t.border)
            .rounded(px(8.))
            .bg(t.surface_elevated)
            .shadow(shadows(&t.menu_shadow))
            .text_color(t.ink)
            .children(items);
        // No opening animation: the panel has none of the pop-in classes.
        Some(deferred(div().absolute().size_full().child(panel)).with_priority(3).into_any_element())
    }

    /// A body inside its focus and key context (the frame's `keydown` listener).
    pub(super) fn reader_body(
        &self,
        focus: &FocusHandle,
        state: &Rc<RefCell<MailBodyState>>,
        ix: usize,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = Rc::downgrade(state);
        div()
            .id(("mail-body", ix))
            .track_focus(focus)
            .key_context(BODY)
            .on_action(cx.listener(move |_, _: &SelectAllInBody, _, cx| {
                if let Some(body) = state.upgrade() {
                    if body.borrow_mut().doc.select_all() {
                        cx.notify();
                    }
                }
            }))
            .on_action(cx.listener(|app, _: &OpenTextMenu, window, cx| {
                app.open_text_menu(None, true, window, cx);
            }))
            // Enter or Space on the link Tab is on; a press in the body takes the focus off it
            // (app/link_focus.rs).
            .on_action(cx.listener(|app, _: &super::link_focus::OpenFocusedLink, window, cx| {
                app.open_focused_link(window, cx);
            }))
            .capture_any_mouse_down(cx.listener(|app, _: &gpui::MouseDownEvent, _, cx| {
                if app.reader.link_focus.is_some() {
                    app.clear_link_focus();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|app, _: &TranslateSelection, window, cx| {
                app.translate_selection(window, cx);
            }))
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| {
                if is_context_menu_key(e) {
                    cx.stop_propagation();
                    app.open_text_menu(None, true, window, cx);
                }
            }))
            .child(body)
    }

    /// `t` in the body, or the toolbar's translate button while the body keeps the focus:
    /// the selection's translation panel.
    fn translate_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((text, x, top, bottom, source)) = self.text_selection(None, window) else {
            return false;
        };
        self.close_text_menu(false, window, cx);
        self.open_translation_panel(text, (x, top, bottom), &source, window, cx);
        true
    }

    /// ThreadReader's `toggleHandler` (T, the toolbar's translate button): the selection when
    /// the body has the focus, otherwise the whole mail.
    pub(super) fn toggle_translate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_thread().is_none() {
            return;
        }
        if self.focused_card(window).is_some() && self.translate_selection(window, cx) {
            return;
        }
        self.toggle_mail_translation(cx);
    }

    /// SandboxedEmailFrame's quoted-history button, below a body when it has quoted history.
    pub(super) fn quote_toggle(&self, state: &Rc<RefCell<MailBodyState>>, ix: usize, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let open = {
            let body = state.borrow();
            if !body.doc.has_quote_marker() {
                return None;
            }
            body.doc.quotes_open()
        };
        let t = self.theme();
        let label = self.lang.t(if open { "收起引用内容" } else { "··· 展开历史引用" });
        Some(
            // `mt-2 inline-flex`: on its own line, as wide as its text.
            div().mt(px(8.)).flex().child(
                div()
                    .id(("quote-toggle", ix))
                    .relative()
                    .children(super::mail::probe::probe("reader-quote-toggle"))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .rounded(px(9999.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.wash)
                    .px(px(10.))
                    .py(px(2.))
                    .text_size(px(11.))
                    .line_height(px(16.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink_2)
                    .hover(|s| s.bg(t.wash_strong))
                    .child(label)
                    // A button outside the frame: pressing it takes the focus from the body.
                    .on_click({
                        let state = Rc::downgrade(state);
                        cx.listener(move |app, _, _, cx| app.toggle_quotes(&state, cx))
                    }),
            ),
        )
    }

    fn toggle_quotes(&mut self, state: &Weak<RefCell<MailBodyState>>, cx: &mut Context<Self>) {
        if let Some(body) = state.upgrade() {
            let mut body = body.borrow_mut();
            let open = body.doc.quotes_open();
            body.doc.set_quotes_open(!open);
        }
        cx.notify();
    }

    /// `--demo reader-…` for screenshots, several joined with `+`: `reader-text-menu[@x,y]`
    /// (the word at a window point selected with a double click, then the menu opened by a
    /// right click there), `reader-text-menu-key[@x,y]` (the same, opened with the ContextMenu
    /// key), `reader-select-all` (⌘A in the body), `reader-quotes-open`, `reader-bottom` (the
    /// reader scrolled to its end), `reader-translate` (the toolbar's translate button) and
    /// `reader-translate-selection[@x,y]` (the word there selected, then the translate button
    /// with the body focused, which opens the panel `t` opens). They work on the
    /// newest body shown.
    pub(super) fn reader_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let steps: Vec<(String, Option<(f32, f32)>)> = demo
            .split('+')
            .map(|step| match step.split_once('@') {
                Some((name, at)) => (name.to_owned(), at.split_once(',').and_then(|(x, y)| Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?)))),
                None => (step.to_owned(), None),
            })
            .collect();
        // After the start-up appearance change has reloaded the body and it has been painted.
        cx.spawn_in(window, async move |this, cx| {
            for (name, at) in steps {
                cx.background_executor().timer(std::time::Duration::from_millis(if name == "reader-bottom" { 400 } else { 1500 })).await;
                let _ = this.update_in(cx, |app, window, cx| {
                    let Some((body, focus)) = app.primary_card().and_then(|c| Some((c.body.clone()?, c.focus.clone()?))) else { return };
                    match name.as_str() {
                        "reader-text-menu" | "reader-text-menu-key" => {
                            let (x, y) = at.unwrap_or((891., 419.25));
                            let p = point(px(x), px(y));
                            window.focus(&focus, cx);
                            {
                                let mut body = body.borrow_mut();
                                let Some((dx, dy)) = body.from_window(p) else { return };
                                body.doc.select_at(dx, dy, waftmail_mail_html::Granularity::Word);
                            }
                            let keyboard = name == "reader-text-menu-key";
                            app.open_text_menu((!keyboard).then_some(p), keyboard, window, cx);
                        }
                        "reader-select-all" => {
                            window.focus(&focus, cx);
                            body.borrow_mut().doc.select_all();
                        }
                        "reader-keys-e2e" => app.reader_keys_e2e(window, cx),
                        "reader-link-tab-e2e" => app.reader_link_tab_e2e(window, cx),
                        "reader-find-e2e" => app.reader_find_e2e(window, cx),
                        "reader-quotes-open" => app.toggle_quotes(&Rc::downgrade(&body), cx),
                        "reader-translate" => app.translation_demo(cx),
                        "reader-translate-auto" => app.translation_auto_demo(window, cx),
                        e2e if e2e.starts_with("reader-translate-e2e") => {
                            app.translation_e2e(e2e.split_once(':').map(|(_, url)| url.to_owned()), window, cx)
                        }
                        "reader-translate-selection" => app.translate_selection_demo(point(px(at.map_or(700., |a| a.0)), px(at.map_or(300., |a| a.1))), window, cx),
                        "reader-translate-result-select" => app.select_panel_result_demo(window, cx),
                        ask if ask.starts_with("reader-ask-ai") => app.ask_ai_demo(ask, at, window, cx),
                        // AI 智能回复 as the I key opens it (scripts/compare-ai-reply.sh).
                        "reader-ai-reply" => app.toggle_ai_reply(window, cx),
                        "reader-bottom" => {
                            let max = app.reader_scroll.max_offset();
                            app.reader_scroll.set_offset(point(px(0.), -max.y));
                        }
                        _ => {}
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{place, toolbar_background};

    #[test]
    fn bing_requires_its_own_action_and_opens_a_blank_translator() {
        use super::{TextAction, BING_TRANSLATOR, ITEMS};
        use crate::i18n::Lang;
        assert_eq!(ITEMS.map(|entry| entry.0), [
            TextAction::Copy, TextAction::Translate, TextAction::AskAi, TextAction::CopyAndOpenBing,
        ]);
        let url = url::Url::parse(BING_TRANSLATOR).unwrap();
        assert_eq!(url.origin().ascii_serialization(), "https://www.bing.com");
        assert_eq!(url.path(), "/translator");
        assert!(url.query().is_none() && url.fragment().is_none());
        for lang in [Lang::En, Lang::ZhHant, Lang::Es, Lang::Fr, Lang::Ja] {
            assert_ne!(lang.t(ITEMS[3].2), ITEMS[3].2);
        }
    }

    #[test]
    fn toolbar_stays_opaque_without_blur_and_fades_to_glass_with_blur() {
        for theme in [crate::theme::LIGHT, crate::theme::DARK] {
            for progress in [0., 0.25, 0.5, 0.75, 1.] {
                let paper = toolbar_background(&theme, progress, false);
                assert_eq!(paper, theme.paper);
                assert_eq!(paper.a, 1.);
            }
            assert_eq!(toolbar_background(&theme, 0., true), theme.paper);
            assert_eq!(toolbar_background(&theme, 1., true), theme.glass);
            let half = toolbar_background(&theme, 0.5, true);
            assert!((half.a - (theme.paper.a + theme.glass.a) * 0.5).abs() < 1e-6);
            assert!(theme.glass.a < half.a && half.a < 1.);
        }
    }

    // Measured in the React reader (WebKit, 1x, 1280×820 window, reader from x 588): a right
    // click at (891, 419.25) puts the 128×110 menu at (891, 425); the ContextMenu key with the
    // last rect at x 859 ending at y 427.78 puts it at (859, 434).
    #[test]
    fn placement_matches_radix() {
        let reader = (588., 0., 1280., 820.);
        assert_eq!(place(891., 419.25, 419.25, (128., 110.), reader, 1.), (891., 425.));
        assert_eq!(place(859., 410.719, 427.782, (128., 110.), reader, 1.), (859., 434.));
        // Too low for below: above the anchor.
        assert_eq!(place(891., 760., 760., (128., 110.), reader, 1.), (891., 644.));
        // At the right edge: moved left inside the 8px padding.
        assert_eq!(place(1250., 300., 300., (128., 110.), reader, 1.), (1144., 306.));
        // Neither side fits: the side that overflows less.
        assert_eq!(place(700., 100., 120., (128., 700.), reader, 1.), (700., 126.));
    }
}
