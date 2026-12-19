//! The GPUI editor: [`RichTextEditor`], an entity that draws the document like the compose
//! window's TipTap editor and turns the platform's keyboard, mouse, IME and clipboard input
//! into [`Editor`] operations.
//!
//! What the browser did natively in TipTap's `contenteditable` — caret movement, selection by
//! mouse, the text input client — is done here; everything ProseMirror and TipTap did
//! (keymaps, input rules, history, paste parsing) is the headless [`Editor`]'s.

mod element;
mod layout;
mod pasteboard;
mod theme;

use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, px, size, App, Bounds, ClipboardEntry, ClipboardItem, Context, CursorStyle, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, Image, InteractiveElement, IntoElement, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, ScrollHandle, SharedString, Styled, Subscription, Task, UTF16Selection, Window,
    WindowAppearance,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::editor::{Editor, Format, KeyEvent};
use crate::flat::FlatText;
use crate::state::Selection;

pub use layout::FONT_SIZE;
pub use theme::{parse_css_color, EditorTheme};

use element::EditorElement;
use layout::{line_height, BlockBox, DocLayout, Hit};

/// A file the user pasted. In the compose window these become attachments: the compose
/// window's `onPasteCapture` hands every file on the clipboard to `handleAttachFiles` instead
/// of letting the editor insert it.
#[derive(Clone, Debug)]
pub enum PastedFile {
    /// Image data from the clipboard (a screenshot, an image copied in an app).
    Data(Image),
    /// A file of any kind copied in the Finder or Explorer (a document as much as a picture).
    File(PathBuf),
}

impl PastedFile {
    /// `file.type.startsWith("image/")`.
    pub fn is_image(&self) -> bool {
        match self {
            PastedFile::Data(_) => true,
            PastedFile::File(path) => is_image_path(path),
        }
    }
}

/// What a paste of `item` does (`onPasteCapture` in ComposeWindow.tsx): the files it attaches,
/// then the text and HTML the editor still pastes. A copied file's text is its name or path,
/// which the browser never exposes (it shows only the file), so a file copy pastes no text.
/// Any other text pastes beside the files only when every file is an image (rich text with
/// embedded pictures); otherwise the paste is the files alone. `system_html` is the pasteboard's
/// HTML flavour, asked for when the item carries none.
pub fn paste_parts(item: &ClipboardItem, system_html: impl FnOnce() -> Option<String>) -> (Vec<PastedFile>, Option<String>, Option<String>) {
    let mut text = None;
    let mut html = None;
    let mut files = Vec::new();
    let mut file_copy = false;
    for entry in item.entries() {
        match entry {
            ClipboardEntry::String(s) => {
                text = Some(s.text.clone());
                if let Some(meta) = &s.metadata {
                    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(meta) {
                        if let Some(serde_json::Value::String(h)) = map.get(CLIPBOARD_HTML_KEY) {
                            html = Some(h.clone());
                        }
                    }
                }
            }
            ClipboardEntry::Image(image) => files.push(PastedFile::Data(image.clone())),
            ClipboardEntry::ExternalPaths(paths) => {
                file_copy |= !paths.paths().is_empty();
                files.extend(paths.paths().iter().cloned().map(PastedFile::File));
            }
        }
    }
    if file_copy {
        text = None;
        html = None;
    } else if html.is_none() {
        html = system_html();
    }
    if !files.is_empty() && !(files.iter().all(PastedFile::is_image) && (text.is_some() || html.is_some())) {
        text = None;
        html = None;
    }
    (files, text, html)
}

/// A stretch of a spelling (or grammar) mark on one row, for the host's painter: the text's
/// left and right edges, the top of its glyph box and its ascent (window coordinates).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpellRun {
    pub x0: Pixels,
    pub x1: Pixels,
    pub text_top: Pixels,
    pub ascent: Pixels,
    pub font_size: Pixels,
    pub grammar: bool,
}

/// Draws a [`SpellRun`] (the host's marker: WebKit's dots on the Mac).
pub type SpellPainter = Rc<dyn Fn(&mut Window, SpellRun)>;

/// What the editor tells its host.
#[derive(Clone, Debug)]
pub enum RichTextEvent {
    /// The document changed (TipTap's `onUpdate`).
    Changed,
    /// The selection moved, or the marks the next typed text gets changed (Command-B at a
    /// caret), without the document changing: the toolbar's active states may have changed.
    SelectionChanged,
    /// Files were pasted (`paste_parts`); the paste goes on only if they are all images and the
    /// clipboard also had text or HTML.
    PastedFiles(Vec<PastedFile>),
    /// Command-Enter: send the message.
    Send,
    Focused,
    Blurred,
    /// A secondary click, after it selected what WebKit selects before showing a
    /// contenteditable's menu: the host shows the menu.
    SecondaryClick(SecondaryClick),
}

/// What a secondary click left selected, for the host's menu.
#[derive(Clone, Debug)]
pub struct SecondaryClick {
    /// The pointer, in the window.
    pub position: Point<Pixels>,
    /// The document as the platform's text input sees it (blocks on lines of their own), and
    /// the selection in it (byte offsets).
    pub text: String,
    pub selected: Range<usize>,
    /// Where the selection starts, drawn (window coordinates), one line high and as wide as
    /// the selection on that line.
    pub selection_bounds: Bounds<Pixels>,
    /// Bold, italic and underline at the selection.
    pub marks: [bool; 3],
    /// Whether there is something to undo and to redo.
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Granularity {
    Char,
    Word,
    Block,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    granularity: Granularity,
    /// The unit selected by the click that started the drag.
    origin: (usize, usize),
}

#[derive(Clone, PartialEq)]
struct LayoutKey {
    version: u64,
    width: Pixels,
    marked: Option<Range<usize>>,
    theme: EditorTheme,
    placeholder: bool,
}

/// The compose window's rich-text editor.
pub struct RichTextEditor {
    editor: Editor,
    focus_handle: FocusHandle,
    placeholder: SharedString,
    theme: Option<EditorTheme>,
    min_height: Pixels,
    /// The IME's marked (composing) text, in document positions.
    marked: Option<Range<usize>>,
    /// At a soft wrap, whether the caret shows at the end of the upper row.
    upstream: bool,
    /// The x the caret keeps over Up/Down presses.
    goal_x: Option<Pixels>,
    drag: Option<Drag>,
    caret_visible: bool,
    blink_epoch: usize,
    blink_task: Option<Task<()>>,
    layout_cache: Option<(LayoutKey, Rc<DocLayout>)>,
    /// The element's bounds when it was last painted (window coordinates).
    last_bounds: Option<Bounds<Pixels>>,
    flat_cache: Option<(u64, Rc<FlatText>)>,
    scroll_handle: Option<ScrollHandle>,
    autoscroll: bool,
    seen_version: u64,
    seen_selection: Selection,
    seen_stored_marks: Option<Vec<crate::Mark>>,
    /// Text typed (or committed by an input method) since the host last asked
    /// ([`RichTextEditor::take_typed`]).
    typed: Option<String>,
    /// The host's spelling marks, in document positions, and how it draws them.
    spelling: Vec<(Range<usize>, bool)>,
    spell_painter: Option<SpellPainter>,
    /// Whether a secondary click selects the word under it (WebKit on the Mac) or only moves
    /// the caret there (WebView2, WebKitGTK).
    secondary_click_selects_word: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<RichTextEvent> for RichTextEditor {}

impl Focusable for RichTextEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// `RICH_TEXT_TRACE_IME=1` logs every call the platform's text input makes (for debugging
/// input methods).
fn trace_ime() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RICH_TEXT_TRACE_IME").is_some())
}

macro_rules! ime_log {
    ($($arg:tt)*) => {
        if trace_ime() {
            eprintln!("[ime] {}", format!($($arg)*));
        }
    };
}

const BLINK_INTERVAL: Duration = Duration::from_millis(500);
const CARET_WIDTH: f32 = 2.0;

fn is_image_path(p: &std::path::Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "svg" | "ico" | "avif")
}

/// The editor models WebKit's Mac keymap. Windows and Linux use Ctrl for commands and
/// for word navigation, and Ctrl+Home/End for the document edges. Leave AltGr alone.
fn editing_key(ks: &Keystroke, mac: bool) -> std::borrow::Cow<'_, Keystroke> {
    let m = ks.modifiers;
    if mac || !m.control || m.alt || m.platform {
        return std::borrow::Cow::Borrowed(ks);
    }
    let mut key = ks.clone();
    key.modifiers.control = false;
    match ks.key.as_str() {
        "left" | "right" | "up" | "down" | "backspace" | "delete" => key.modifiers.alt = true,
        "home" | "end" => {
            key.key = if ks.key == "home" { "up" } else { "down" }.into();
            key.modifiers.platform = true;
        }
        _ => key.modifiers.platform = true,
    }
    std::borrow::Cow::Owned(key)
}

/// The DOM `KeyboardEvent` a GPUI keystroke corresponds to on macOS (US layout).
fn key_event_for(ks: &Keystroke) -> Option<KeyEvent> {
    let m = &ks.modifiers;
    let mut shift = m.shift;
    let named = match ks.key.as_str() {
        "enter" => Some("Enter"),
        "backspace" => Some("Backspace"),
        "delete" => Some("Delete"),
        "tab" => Some("Tab"),
        "escape" => Some("Escape"),
        "space" => Some("Space"),
        "left" => Some("ArrowLeft"),
        "right" => Some("ArrowRight"),
        "up" => Some("ArrowUp"),
        "down" => Some("ArrowDown"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "pageup" => Some("PageUp"),
        "pagedown" => Some("PageDown"),
        _ => None,
    };
    let base = if let Some(n) = named {
        n.to_string()
    } else {
        let mut chars = ks.key.chars();
        let c = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        // GPUI reports Command-Shift-7 as "&" without Shift: undo that for the keymaps.
        const SHIFTED: &str = "!@#$%^&*()_+{}|:\"<>?~";
        const UNSHIFTED: &str = "1234567890-=[]\\;',./`";
        if let Some(i) = SHIFTED.find(c) {
            shift = true;
            UNSHIFTED[i..].chars().next()?.to_string()
        } else {
            c.to_string()
        }
    };
    let mut spec = String::new();
    if m.platform {
        spec.push_str("Meta-");
    }
    if m.control {
        spec.push_str("Ctrl-");
    }
    if m.alt {
        spec.push_str("Alt-");
    }
    if shift {
        spec.push_str("Shift-");
    }
    spec.push_str(&base);
    let mut ev = KeyEvent::from_spec(&spec);
    if named.is_none() && !m.platform && !m.control {
        if let Some(kc) = &ks.key_char {
            ev.key = kc.clone();
        }
    }
    Some(ev)
}

impl RichTextEditor {
    /// An editor holding `initial_html` (parsed as TipTap's `content` option), showing
    /// `placeholder` while empty.
    pub fn new(initial_html: &str, placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let editor = Editor::new(initial_html);
        let subscriptions = vec![
            cx.on_focus(&focus_handle, window, |this, _window, cx| {
                this.restart_blink(cx);
                cx.emit(RichTextEvent::Focused);
                cx.notify();
            }),
            cx.on_blur(&focus_handle, window, |this, _window, cx| {
                this.blink_task = None;
                this.drag = None;
                if this.marked.take().is_some() {
                    this.editor.end_composition();
                }
                cx.emit(RichTextEvent::Blurred);
                cx.notify();
            }),
        ];
        let seen_version = editor.version();
        let seen_selection = editor.selection().clone();
        let seen_stored_marks = editor.state().stored_marks.clone();
        RichTextEditor {
            editor,
            focus_handle,
            placeholder: placeholder.into(),
            theme: None,
            min_height: px(240.),
            marked: None,
            upstream: false,
            goal_x: None,
            drag: None,
            caret_visible: true,
            blink_epoch: 0,
            blink_task: None,
            layout_cache: None,
            last_bounds: None,
            flat_cache: None,
            scroll_handle: None,
            autoscroll: false,
            seen_version,
            seen_selection,
            seen_stored_marks,
            typed: None,
            spelling: Vec::new(),
            spell_painter: None,
            secondary_click_selects_word: cfg!(target_os = "macos"),
            _subscriptions: subscriptions,
        }
    }

    // -----------------------------------------------------------------------------------------
    // Host API

    /// `editor.getHTML()`.
    pub fn html(&self) -> String {
        self.editor.html()
    }

    /// `editor.getText()`.
    pub fn text(&self) -> String {
        self.editor.text()
    }

    /// `editor.isEmpty`.
    pub fn is_empty(&self) -> bool {
        self.editor.is_empty()
    }

    /// `editor.isActive(…)`, for the toolbar.
    pub fn is_active(&self, format: Format) -> bool {
        self.editor.is_active(format)
    }

    /// `editor.chain().focus().toggleX().run()`.
    pub fn toggle(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.focus(window, cx);
        let done = self.editor.toggle(format);
        self.sync(window, cx);
        done
    }

    /// `editor.commands.setContent(html)`.
    pub fn set_html(&mut self, html: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        self.editor.set_html(html);
        self.sync(window, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    /// The headless editor, for reading the document and selection.
    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    /// Runs an operation on the headless editor (`set_color`, `set_link`, `undo`, …) and
    /// updates the view.
    pub fn update_editor<R>(&mut self, window: &mut Window, cx: &mut Context<Self>, f: impl FnOnce(&mut Editor) -> R) -> R {
        let r = f(&mut self.editor);
        self.sync(window, cx);
        r
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    /// Fixes the colours (`None` follows the window's appearance).
    pub fn set_theme(&mut self, theme: Option<EditorTheme>, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// The editor's minimum height (`.tiptap.ProseMirror { min-height: 240px }`, 140px with a
    /// reply quote).
    pub fn set_min_height(&mut self, min_height: Pixels, cx: &mut Context<Self>) {
        self.min_height = min_height;
        cx.notify();
    }

    /// The scroll container the editor sits in, so the caret is kept in view.
    pub fn set_scroll_handle(&mut self, handle: Option<ScrollHandle>) {
        self.scroll_handle = handle;
    }

    // -----------------------------------------------------------------------------------------
    // State upkeep

    fn theme_for(&self, window: &Window) -> EditorTheme {
        self.theme.unwrap_or_else(|| match window.appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => EditorTheme::dark(),
            _ => EditorTheme::light(),
        })
    }

    /// TipTap's placeholder: shown in an empty document's first paragraph while the anchor is
    /// in it (`p.is-editor-empty:first-child::before`).
    fn placeholder_visible(&self) -> bool {
        if self.placeholder.is_empty() || !self.editor.is_empty() {
            return false;
        }
        let doc = self.editor.doc();
        let anchor = self.editor.selection().anchor(doc);
        let r = doc.resolve(anchor);
        let (node, index) = if r.depth > 0 { (Some(r.node(1).clone()), r.index(0)) } else { (r.node_after(), r.index(0)) };
        node.is_some_and(|n| n.node_type() == crate::NodeType::Paragraph && n.content().size() == 0) && index == 0
    }

    fn layout_for(&mut self, width: Pixels, window: &mut Window) -> Rc<DocLayout> {
        let key = LayoutKey {
            version: self.editor.version(),
            width,
            marked: self.marked.clone(),
            theme: self.theme_for(window),
            placeholder: self.placeholder_visible(),
        };
        if let Some((k, layout)) = &self.layout_cache {
            if *k == key {
                return layout.clone();
            }
        }
        let placeholder = key.placeholder.then(|| self.placeholder.to_string());
        let layout = Rc::new(DocLayout::build(self.editor.doc(), width, key.theme, key.marked.clone(), placeholder.as_deref(), window));
        self.layout_cache = Some((key, layout.clone()));
        layout
    }

    /// The layout for the current document at the last painted width.
    fn current_layout(&mut self, window: &mut Window) -> Option<Rc<DocLayout>> {
        let width = self.last_bounds?.size.width;
        Some(self.layout_for(width, window))
    }

    fn flat(&mut self) -> Rc<FlatText> {
        let version = self.editor.version();
        if let Some((v, flat)) = &self.flat_cache {
            if *v == version {
                return flat.clone();
            }
        }
        let flat = Rc::new(FlatText::new(self.editor.doc()));
        self.flat_cache = Some((version, flat.clone()));
        flat
    }

    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.blink_epoch += 1;
        let epoch = self.blink_epoch;
        self.blink_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(BLINK_INTERVAL).await;
            let alive = this
                .update(cx, |this, cx| {
                    if this.blink_epoch != epoch {
                        return false;
                    }
                    this.caret_visible = !this.caret_visible;
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !alive {
                break;
            }
        }));
    }

    /// After any operation: tell the host what changed, keep the caret solid and in view.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let version = self.editor.version();
        let selection = self.editor.selection().clone();
        let doc_changed = version != self.seen_version;
        let selection_changed = selection != self.seen_selection;
        if doc_changed {
            self.seen_version = version;
            cx.emit(RichTextEvent::Changed);
        }
        let stored_marks = self.editor.state().stored_marks.clone();
        let marks_changed = stored_marks != self.seen_stored_marks;
        self.seen_stored_marks = stored_marks;
        if selection_changed {
            self.seen_selection = selection;
        }
        if (selection_changed || marks_changed) && !doc_changed {
            cx.emit(RichTextEvent::SelectionChanged);
        }
        if doc_changed || selection_changed {
            self.autoscroll = true;
            if self.focus_handle.is_focused(window) {
                self.restart_blink(cx);
            }
            window.invalidate_character_coordinates();
        }
        cx.notify();
    }

    fn set_selection(&mut self, sel: Selection, upstream: bool) {
        self.upstream = upstream;
        if *self.editor.selection() != sel {
            self.editor.set_selection(sel);
        }
    }

    fn text_selection(&self, anchor: usize, head: usize) -> Selection {
        Selection::between(self.editor.doc(), anchor, head, None)
    }

    // -----------------------------------------------------------------------------------------
    // Typing

    /// Typed or committed text over `from..to` (ProseMirror's `handleTextInput`, so input
    /// rules run). Newlines (from dictation or the character viewer) split blocks like Enter.
    fn insert_typed(&mut self, from: usize, to: usize, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut range = (from, to);
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                self.editor.key("Enter");
                let p = self.editor.selection().from(self.editor.doc());
                range = (p, p);
            }
            if !line.is_empty() {
                self.editor.text_input(range.0, range.1, line);
                let p = self.editor.selection().from(self.editor.doc());
                range = (p, p);
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Keyboard

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        ime_log!("key_down {:?} marked={:?}", ev.keystroke, self.marked);
        if self.marked.is_some() {
            return;
        }
        let key = editing_key(&ev.keystroke, cfg!(target_os = "macos"));
        let ks = key.as_ref();
        let m = ks.modifiers;
        if ks.key == "enter" && (m.platform || m.control) && !m.alt {
            cx.stop_propagation();
            cx.emit(RichTextEvent::Send);
            return;
        }
        if m.platform && !m.control {
            match ks.key.as_str() {
                "c" if !m.shift && !m.alt => {
                    cx.stop_propagation();
                    if let Some(data) = self.editor.copy() {
                        write_clipboard(&data, cx);
                    }
                    return;
                }
                "x" if !m.shift && !m.alt => {
                    cx.stop_propagation();
                    if let Some(data) = self.editor.cut() {
                        write_clipboard(&data, cx);
                    }
                    self.sync(window, cx);
                    return;
                }
                "v" => {
                    cx.stop_propagation();
                    self.paste(m.shift, window, cx);
                    return;
                }
                _ => {}
            }
        }
        if self.move_by_key(ks, window, cx) {
            cx.stop_propagation();
            return;
        }
        // Printable keys reach the editor through the platform's text input (`insertText:`).
        let printable = ks.key_char.as_ref().is_some_and(|c| !c.is_empty() && !c.chars().any(char::is_control));
        if printable && !m.platform && !m.control {
            return;
        }
        let Some(event) = key_event_for(ks) else { return };
        let line_bounds = self.visual_line_bounds(window);
        let outcome = self.editor.key_event(&event, line_bounds);
        if outcome.handled || outcome.emulated.is_some() {
            cx.stop_propagation();
            self.goal_x = None;
            self.sync(window, cx);
            return;
        }
        match ks.key.as_str() {
            // The browser moves focus on a Tab the editor leaves alone.
            "tab" if !m.platform && !m.control && !m.alt => {
                cx.stop_propagation();
                if m.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
            }
            // Never let the text input insert a raw newline.
            "enter" => cx.stop_propagation(),
            _ => {}
        }
        self.sync(window, cx);
    }

    /// The document range of the visual row around the caret (for Command-Backspace).
    fn visual_line_bounds(&mut self, window: &mut Window) -> Option<(usize, usize)> {
        let layout = self.current_layout(window)?;
        let head = self.editor.selection().cursor_pos()?;
        let (i, row) = layout.row_at(head, self.upstream)?;
        let BlockBox::Text(t) = &layout.blocks[i] else { return None };
        let r = &t.rows[row];
        Some((t.content_start + r.start, t.content_start + r.end))
    }

    /// Caret movement and selection keys, which the browser handled natively.
    fn move_by_key(&mut self, ks: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = ks.key.as_str();
        if !matches!(key, "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown") {
            return false;
        }
        let m = ks.modifiers;
        if m.control {
            return false;
        }
        let Some(layout) = self.current_layout(window) else { return true };
        let doc = self.editor.doc().clone();
        let sel = self.editor.selection().clone();
        let extend = m.shift;
        let vertical = matches!(key, "up" | "down" | "pageup" | "pagedown") && !m.platform && !m.alt;
        if !vertical {
            self.goal_x = None;
        }
        let (anchor, head, from, to) = (sel.anchor(&doc), sel.head(&doc), sel.from(&doc), sel.to(&doc));
        let backward = matches!(key, "left" | "up" | "home" | "pageup");

        if let Selection::Node { pos } = sel {
            if !extend {
                let size = doc.node_at(pos).map(|n| n.node_size()).unwrap_or(1);
                let target = if backward { Selection::near(&doc.resolve(pos), -1) } else { Selection::near(&doc.resolve(pos + size), 1) };
                self.set_selection(target, false);
                self.sync(window, cx);
                return true;
            }
        }
        if !extend && from != to && !m.platform && (key == "left" || key == "right") && !m.alt {
            let p = if backward { from } else { to };
            self.set_selection(self.text_selection(p, p), false);
            self.sync(window, cx);
            return true;
        }
        let start = if extend { head } else if backward { from } else { to };
        let nav = Nav { layout: &layout };
        let target = match key {
            "left" | "right" => {
                if m.platform {
                    nav.line_edge(start, self.upstream, backward)
                } else if m.alt {
                    nav.word(start, backward)
                } else {
                    nav.char(start, backward, extend)
                }
            }
            "home" | "end" => nav.line_edge(start, self.upstream, backward),
            _ => {
                if m.platform {
                    nav.doc_edge(backward)
                } else if m.alt {
                    nav.paragraph(start, backward)
                } else {
                    let rows = if key.starts_with("page") {
                        let h = self.scroll_handle.as_ref().map(|s| s.bounds().size.height).filter(|h| *h > px(0.)).unwrap_or(px(400.));
                        ((h / line_height()).floor() as usize).max(1)
                    } else {
                        1
                    };
                    let goal = self.goal_x.or_else(|| layout.caret_bounds(start, self.upstream).map(|b| b.origin.x));
                    self.goal_x = goal;
                    nav.vertical(start, self.upstream, backward, rows, goal.unwrap_or(px(0.)), extend)
                }
            }
        };
        let Some(target) = target else { return true };
        match target {
            Target::Node(pos) => self.set_selection(Selection::Node { pos }, false),
            Target::Text(pos, upstream) => {
                let sel = if extend { self.text_selection(anchor, pos) } else { self.text_selection(pos, pos) };
                self.set_selection(sel, upstream);
            }
        }
        self.sync(window, cx);
        true
    }

    // -----------------------------------------------------------------------------------------
    // Clipboard

    fn paste(&mut self, plain: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        self.paste_from(&item, pasteboard::read_html, plain, window, cx);
    }

    /// A paste of `item` as Command-V pastes the clipboard's, without the system pasteboard
    /// (the end-to-end runs hand the editor what a copy in the Finder or Explorer leaves).
    pub fn paste_item(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_from(item, || None, false, window, cx);
    }

    /// `system_html`: the pasteboard's HTML flavour, read when the item carries none.
    fn paste_from(
        &mut self,
        item: &ClipboardItem,
        system_html: impl FnOnce() -> Option<String>,
        plain: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (files, text, html) = paste_parts(item, system_html);
        if !files.is_empty() {
            cx.emit(RichTextEvent::PastedFiles(files));
        }
        if text.is_none() && html.is_none() {
            return;
        }
        self.marked = None;
        self.editor.paste(text.as_deref(), html.as_deref(), plain);
        self.goal_x = None;
        self.sync(window, cx);
    }

    // -----------------------------------------------------------------------------------------
    // The host's menu (a secondary click)

    /// Where the editor was last drawn (window coordinates).
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.last_bounds
    }

    /// Copy, as Command-C copies.
    pub fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(data) = self.editor.copy() {
            write_clipboard(&data, cx);
        }
    }

    /// Cut, as Command-X cuts.
    pub fn cut_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(data) = self.editor.cut() {
            write_clipboard(&data, cx);
        }
        self.sync(window, cx);
    }

    /// Paste, as Command-V pastes.
    pub fn paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste(false, window, cx);
    }

    /// Whether a secondary click selects the word under it (on by default on the Mac only).
    pub fn set_secondary_click_selects_word(&mut self, on: bool) {
        self.secondary_click_selects_word = on;
    }

    /// Paste as plain text (WebView2's and WebKitGTK's menu item), as Shift-Command-V pastes.
    pub fn paste_clipboard_as_plain_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste(true, window, cx);
    }

    /// Make Upper Case, Make Lower Case or Capitalize (`change`) over the selection
    /// (`Editor::change_selected_text`).
    pub fn transform_selection(&mut self, change: impl Fn(&str) -> String, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.change_selected_text(change);
        self.sync(window, cx);
    }

    /// The text typed (or committed by an input method) since the last call, for the host's
    /// spelling checks, which run on typing and not on pasting.
    pub fn take_typed(&mut self) -> Option<String> {
        self.typed.take()
    }

    /// The document as the platform's text input sees it (blocks on lines of their own), and
    /// the selection in it (byte offsets).
    pub fn input_text(&mut self) -> (String, Range<usize>) {
        let doc = self.editor.doc().clone();
        let (from, to) = (self.editor.selection().from(&doc), self.editor.selection().to(&doc));
        let flat = self.flat();
        let byte = |pos: usize| flat.byte_for_utf16(flat.utf16_for_pos(pos));
        (flat.text.clone(), byte(from)..byte(to))
    }

    /// Whether an input method is composing (its marked text is in the document).
    pub fn is_composing(&self) -> bool {
        self.marked.is_some()
    }

    /// The caret's line up to the caret, and where that text starts in [`Self::input_text`]
    /// (a byte offset). Nothing while text is selected. For what a host reads as it is typed
    /// (a `/` command), without copying the whole document.
    pub fn line_before_caret(&mut self) -> Option<(String, usize)> {
        let doc = self.editor.doc().clone();
        let (from, to) = (self.editor.selection().from(&doc), self.editor.selection().to(&doc));
        if from != to {
            return None;
        }
        let flat = self.flat();
        let byte = flat.byte_for_utf16(flat.utf16_for_pos(from));
        let start = flat.text[..byte].rfind('\n').map_or(0, |i| i + 1);
        Some((flat.text[start..byte].to_owned(), start))
    }

    /// Where the character at `byte` of [`Self::input_text`] starts, in the window, as the
    /// editor was last painted: what a host anchors a popup to.
    pub fn input_byte_bounds(&mut self, byte: usize, window: &mut Window) -> Option<Bounds<Pixels>> {
        let origin = self.last_bounds?.origin;
        let flat = self.flat();
        let pos = Self::pos_for_input_byte(&flat, byte);
        let layout = self.current_layout(window)?;
        let caret = layout.caret_bounds(pos, false)?;
        Some(Bounds::new(origin + caret.origin, caret.size))
    }

    /// Puts `html` in place of the selection, as a paste of it does.
    pub fn insert_html(&mut self, html: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let done = self.editor.paste_html(html);
        self.sync(window, cx);
        done
    }

    fn pos_for_input_byte(flat: &FlatText, byte: usize) -> usize {
        let byte = layout::floor_char_boundary(&flat.text, byte.min(flat.text.len()));
        flat.pos_for_utf16(flat.text[..byte].encode_utf16().count())
    }

    /// Puts `text` over `range` (byte offsets in [`Self::input_text`]) as one plain edit, with
    /// a caret at its end staying after it: a spelling guess or a substitution.
    pub fn replace_input_range(&mut self, range: Range<usize>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let flat = self.flat();
        let (from, to) = (Self::pos_for_input_byte(&flat, range.start), Self::pos_for_input_byte(&flat, range.end));
        let mut tr = self.editor.tr();
        tr.insert_text(text, Some((from, to)));
        self.editor.dispatch(tr);
        self.sync(window, cx);
    }

    /// Selects `range` (byte offsets in [`Self::input_text`]): Check Document Now's word.
    pub fn select_input_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let flat = self.flat();
        let (from, to) = (Self::pos_for_input_byte(&flat, range.start), Self::pos_for_input_byte(&flat, range.end));
        let sel = self.text_selection(from, to);
        self.set_selection(sel, false);
        self.sync(window, cx);
    }

    /// The host's spelling marks (byte ranges in [`Self::input_text`], each with whether it
    /// marks grammar) and what draws them; no painter draws none.
    pub fn set_spelling(&mut self, marks: &[(Range<usize>, bool)], painter: Option<SpellPainter>, cx: &mut Context<Self>) {
        let flat = self.flat();
        let spelling: Vec<(Range<usize>, bool)> = marks
            .iter()
            .map(|(r, grammar)| (Self::pos_for_input_byte(&flat, r.start)..Self::pos_for_input_byte(&flat, r.end), *grammar))
            .filter(|(r, _)| r.start < r.end)
            .collect();
        if spelling != self.spelling || painter.is_some() != self.spell_painter.is_some() {
            cx.notify();
        }
        self.spelling = spelling;
        self.spell_painter = painter;
    }

    /// A secondary click at `position` (window coordinates), as WebKit takes one in a
    /// contenteditable before it shows the menu: the editor takes focus; a click inside the
    /// selection keeps it; one on a character selects the word, run of spaces or punctuation
    /// there (as a double click does); anywhere else the caret goes where a click puts it.
    pub fn secondary_click(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Option<SecondaryClick> {
        window.focus(&self.focus_handle, cx);
        let (layout, bounds) = (self.current_layout(window)?, self.last_bounds?);
        let local = position - bounds.origin;
        let doc = self.editor.doc().clone();
        let (from, to) = (self.editor.selection().from(&doc), self.editor.selection().to(&doc));
        let at = layout.char_at(local);
        if !(from < to && at.is_some_and(|at| at >= from && at < to)) {
            self.drag = None;
            self.goal_x = None;
            // WebKit on the Mac selects the word under the pointer; WebView2 and WebKitGTK
            // only move the caret there.
            let word = if self.secondary_click_selects_word { at } else { None };
            match (word, layout.hit(local)) {
                (Some(at), _) => {
                    let (a, b) = word_range(&layout, at);
                    let sel = self.text_selection(a, b);
                    self.set_selection(sel, false);
                }
                (None, Some(Hit::Text { pos, upstream })) => {
                    let sel = self.text_selection(pos, pos);
                    self.set_selection(sel, upstream);
                }
                (None, Some(Hit::Rule { pos })) => self.set_selection(Selection::Node { pos }, false),
                (None, None) => {}
            }
            self.sync(window, cx);
        }
        let doc = self.editor.doc().clone();
        let (from, to) = (self.editor.selection().from(&doc), self.editor.selection().to(&doc));
        let flat = self.flat();
        let byte = |pos: usize| flat.byte_for_utf16(flat.utf16_for_pos(pos));
        let start = layout.caret_bounds(from, false).unwrap_or_default();
        let width = layout.caret_bounds(to, true).filter(|end| end.origin.y == start.origin.y).map_or(px(0.), |end| end.origin.x - start.origin.x);
        let selection_bounds = Bounds::new(start.origin + bounds.origin, size(width, start.size.height));
        Some(SecondaryClick {
            position,
            text: flat.text.clone(),
            selected: byte(from)..byte(to),
            selection_bounds,
            marks: [self.is_active(Format::Bold), self.is_active(Format::Italic), self.is_active(Format::Underline)],
            can_undo: self.editor.can_undo(),
            can_redo: self.editor.can_redo(),
        })
    }

    fn on_secondary_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if let Some(click) = self.secondary_click(ev.position, window, cx) {
            cx.emit(RichTextEvent::SecondaryClick(click));
        }
    }

    // -----------------------------------------------------------------------------------------
    // Mouse

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        ime_log!("mouse_down click_count={} shift={}", ev.click_count, ev.modifiers.shift);
        window.focus(&self.focus_handle, cx);
        let (Some(layout), Some(bounds)) = (self.current_layout(window), self.last_bounds) else { return };
        let local = ev.position - bounds.origin;
        let Some(hit) = layout.hit(local) else { return };
        self.goal_x = None;
        match hit {
            Hit::Rule { pos } => {
                self.drag = None;
                self.set_selection(Selection::Node { pos }, false);
            }
            Hit::Text { pos, upstream } => {
                let doc = self.editor.doc().clone();
                if ev.modifiers.shift && ev.click_count == 1 {
                    let anchor = self.editor.selection().anchor(&doc);
                    self.drag = Some(Drag { granularity: Granularity::Char, origin: (anchor, anchor) });
                    let sel = self.text_selection(anchor, pos);
                    self.set_selection(sel, upstream);
                } else {
                    let (granularity, range) = match ev.click_count {
                        0 | 1 => (Granularity::Char, (pos, pos)),
                        2 => (Granularity::Word, word_range(&layout, pos)),
                        _ => (Granularity::Block, block_range(&layout, pos)),
                    };
                    self.drag = Some(Drag { granularity, origin: range });
                    let sel = self.text_selection(range.0, range.1);
                    self.set_selection(sel, upstream && range.0 == range.1);
                }
            }
        }
        self.sync(window, cx);
    }

    fn drag_to(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else { return };
        let (Some(layout), Some(bounds)) = (self.current_layout(window), self.last_bounds) else { return };
        let Some(hit) = layout.hit(position - bounds.origin) else { return };
        let (pos, upstream) = match hit {
            Hit::Text { pos, upstream } => (pos, upstream),
            Hit::Rule { pos } => (pos, false),
        };
        let (o0, o1) = drag.origin;
        let (anchor, head) = match drag.granularity {
            Granularity::Char => (o0, pos),
            Granularity::Word | Granularity::Block => {
                let unit = if drag.granularity == Granularity::Word { word_range(&layout, pos) } else { block_range(&layout, pos) };
                if pos < o0 {
                    (o1, unit.0)
                } else {
                    (o0, unit.1.max(o1))
                }
            }
        };
        let sel = self.text_selection(anchor, head);
        if sel != *self.editor.selection() {
            self.set_selection(sel, upstream);
            self.sync(window, cx);
        }
    }
}

const CLIPBOARD_HTML_KEY: &str = "waftmail_rich_text_html";

fn write_clipboard(data: &crate::clipboard::ClipboardData, cx: &mut App) {
    let meta = serde_json::json!({ CLIPBOARD_HTML_KEY: data.html });
    cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(data.text.clone(), meta.to_string()));
    pasteboard::add_html(&data.html);
}

/// The word around a position, as a browser's double click selects it (spaces and
/// punctuation select as their own runs).
fn word_range(layout: &DocLayout, pos: usize) -> (usize, usize) {
    let Some((_, t)) = layout.text_box_at(pos) else { return (pos, pos) };
    let off = pos - t.content_start;
    let segments = crate::words::segments(&t.text);
    let found = segments.iter().find(|s| off >= s.start && off < s.end).or_else(|| segments.iter().rev().find(|s| s.end == off));
    match found {
        Some(s) if &t.text[s.start..s.end] != "\n" => (t.content_start + s.start, t.content_start + s.end),
        _ => (pos, pos),
    }
}

/// The textblock around a position, as a triple click selects it.
fn block_range(layout: &DocLayout, pos: usize) -> (usize, usize) {
    match layout.text_box_at(pos) {
        Some((_, t)) => (t.content_start, t.content_end()),
        None => (pos, pos),
    }
}

enum Target {
    Text(usize, bool),
    Node(usize),
}

/// Caret movement over the laid-out document.
struct Nav<'a> {
    layout: &'a DocLayout,
}

impl Nav<'_> {
    fn block_index(&self, pos: usize) -> Option<usize> {
        self.layout.text_box_at(pos).map(|(i, _)| i)
    }

    /// One grapheme, crossing into the neighbouring textblock (or selecting a rule there).
    fn char(&self, pos: usize, backward: bool, extend: bool) -> Option<Target> {
        let i = self.block_index(pos)?;
        let BlockBox::Text(t) = &self.layout.blocks[i] else { return None };
        let off = pos - t.content_start;
        if backward && off > 0 {
            let prev = t.text[..off].grapheme_indices(true).next_back().map(|(j, _)| j).unwrap_or(0);
            return Some(Target::Text(t.content_start + prev, false));
        }
        if !backward && off < t.text.len() {
            let next = t.text[off..].graphemes(true).next().map(str::len).unwrap_or(1);
            return Some(Target::Text(pos + next, false));
        }
        self.neighbour(i, backward, extend, |t| if backward { t.content_end() } else { t.content_start })
    }

    /// The next textblock in a direction (a rule there is selected as a node unless the
    /// selection is being extended).
    fn neighbour(&self, i: usize, backward: bool, extend: bool, at: impl Fn(&layout::TextBox) -> usize) -> Option<Target> {
        let mut j = i;
        loop {
            j = if backward { j.checked_sub(1)? } else { j + 1 };
            match self.layout.blocks.get(j)? {
                BlockBox::Rule(r) if !extend => return Some(Target::Node(r.pos)),
                BlockBox::Rule(_) => continue,
                BlockBox::Text(t) => return Some(Target::Text(at(t), false)),
            }
        }
    }

    /// Option-Left/Right: to the start of this or the previous word, the end of this or the
    /// next word, across textblocks.
    fn word(&self, pos: usize, backward: bool) -> Option<Target> {
        let mut i = self.block_index(pos)?;
        let mut off = match &self.layout.blocks[i] {
            BlockBox::Text(t) => pos - t.content_start,
            _ => return None,
        };
        loop {
            let BlockBox::Text(t) = &self.layout.blocks[i] else { return None };
            let found = if backward { crate::words::word_start_before(&t.text, off) } else { crate::words::word_end_after(&t.text, off) };
            if let Some(p) = found {
                return Some(Target::Text(t.content_start + p, false));
            }
            // No word left in this block: carry on in the next textblock.
            let mut j = i;
            let next = loop {
                j = if backward { j.checked_sub(1) } else { Some(j + 1) }?;
                match self.layout.blocks.get(j) {
                    Some(BlockBox::Text(_)) => break Some(j),
                    Some(_) => continue,
                    None => break None,
                }
            };
            match next {
                Some(j) => {
                    i = j;
                    let BlockBox::Text(t) = &self.layout.blocks[i] else { return None };
                    off = if backward { t.text.len() } else { 0 };
                }
                None => {
                    let BlockBox::Text(t) = &self.layout.blocks[i] else { return None };
                    return Some(Target::Text(if backward { t.content_start } else { t.content_end() }, false));
                }
            }
        }
    }

    /// Command-Left/Right, Home/End: the start or end of the visual row.
    fn line_edge(&self, pos: usize, upstream: bool, backward: bool) -> Option<Target> {
        let (i, row) = self.layout.row_at(pos, upstream)?;
        let BlockBox::Text(t) = &self.layout.blocks[i] else { return None };
        let r = &t.rows[row];
        if backward {
            Some(Target::Text(t.content_start + r.start, false))
        } else {
            let soft = t.rows.get(row + 1).is_some_and(|n| n.seg == r.seg);
            Some(Target::Text(t.content_start + r.end, soft))
        }
    }

    /// Option-Up/Down: the start or end of the paragraph, then of the previous or next one.
    fn paragraph(&self, pos: usize, backward: bool) -> Option<Target> {
        let i = self.block_index(pos)?;
        let BlockBox::Text(t) = &self.layout.blocks[i] else { return None };
        if backward && pos > t.content_start {
            return Some(Target::Text(t.content_start, false));
        }
        if !backward && pos < t.content_end() {
            return Some(Target::Text(t.content_end(), false));
        }
        self.neighbour(i, backward, true, |t| if backward { t.content_start } else { t.content_end() })
    }

    /// Command-Up/Down.
    fn doc_edge(&self, backward: bool) -> Option<Target> {
        let mut texts = self.layout.blocks.iter().filter_map(|b| match b {
            BlockBox::Text(t) => Some(t),
            _ => None,
        });
        let t = if backward { texts.next()? } else { texts.next_back()? };
        Some(Target::Text(if backward { t.content_start } else { t.content_end() }, false))
    }

    /// Up/Down by `rows` visual rows, keeping the caret near `goal_x`; past the first or last
    /// row the caret goes to the start or end of the document, as on macOS.
    fn vertical(&self, pos: usize, upstream: bool, backward: bool, rows: usize, goal_x: Pixels, extend: bool) -> Option<Target> {
        let (mut i, mut row) = self.layout.row_at(pos, upstream)?;
        for _ in 0..rows {
            let BlockBox::Text(t) = &self.layout.blocks[i] else { return None };
            if backward && row > 0 {
                row -= 1;
                continue;
            }
            if !backward && row + 1 < t.rows.len() {
                row += 1;
                continue;
            }
            let mut j = i;
            loop {
                let next = if backward { j.checked_sub(1) } else { Some(j + 1).filter(|j| *j < self.layout.blocks.len()) };
                let Some(n) = next else {
                    return self.doc_edge(backward);
                };
                j = n;
                match &self.layout.blocks[j] {
                    BlockBox::Rule(r) if !extend && rows == 1 => return Some(Target::Node(r.pos)),
                    BlockBox::Rule(_) => continue,
                    BlockBox::Text(nt) => {
                        i = j;
                        row = if backward { nt.rows.len() - 1 } else { 0 };
                        break;
                    }
                }
            }
        }
        let BlockBox::Text(t) = &self.layout.blocks[i] else { return None };
        let (off, upstream) = t.offset_for_x(row, goal_x);
        Some(Target::Text(t.content_start + off, upstream))
    }
}

impl Render for RichTextEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus_handle)
            .key_context("RichTextEditor")
            .cursor(CursorStyle::IBeam)
            .w_full()
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_secondary_down))
            .child(EditorElement::new(cx.entity()))
    }
}

// ---------------------------------------------------------------------------------------------
// The platform text input (IME, dictation, press-and-hold accents)

impl EntityInputHandler for RichTextEditor {
    fn text_for_range(&mut self, range: Range<usize>, adjusted: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let flat = self.flat();
        let (text, real) = flat.text_for_utf16_range(range.start, range.end);
        ime_log!("text_for_range({range:?}) -> {text:?} {real:?}");
        *adjusted = Some(real);
        Some(text)
    }

    fn selected_text_range(&mut self, _ignore_disabled: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let flat = self.flat();
        let doc = self.editor.doc();
        let sel = self.editor.selection();
        let (anchor, head) = (flat.utf16_for_pos(sel.anchor(doc)), flat.utf16_for_pos(sel.head(doc)));
        ime_log!("selected_text_range -> {:?}", anchor.min(head)..anchor.max(head));
        Some(UTF16Selection { range: anchor.min(head)..anchor.max(head), reversed: head < anchor })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.marked.clone()?;
        // `&self`: compute without the cache.
        let flat = match &self.flat_cache {
            Some((v, f)) if *v == self.editor.version() => f.clone(),
            _ => Rc::new(FlatText::new(self.editor.doc())),
        };
        let r = flat.utf16_for_pos(marked.start)..flat.utf16_for_pos(marked.end);
        ime_log!("marked_text_range -> {r:?}");
        Some(r)
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ime_log!("unmark_text");
        if self.marked.take().is_some() {
            self.editor.end_composition();
            self.sync(window, cx);
        }
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        ime_log!("replace_text_in_range({range:?}, {text:?}) marked={:?}", self.marked);
        let (from, to) = self.input_range(range);
        self.typed.get_or_insert_with(String::new).push_str(text);
        if self.marked.take().is_some() || self.editor.is_composing() {
            // The composition is committed: its text replaces the marked text, then the input
            // rules get their chance (`compositionend`).
            self.editor.compose(from, to, text);
            self.editor.end_composition();
        } else {
            self.insert_typed(from, to, text);
        }
        self.goal_x = None;
        self.sync(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        ime_log!("replace_and_mark_text_in_range({range:?}, {new_text:?}, {new_selected_range:?}) marked={:?}", self.marked);
        let (from, to) = self.input_range(range);
        if new_text.is_empty() {
            if from != to || self.marked.is_some() {
                self.editor.compose(from, to, "");
            }
            self.marked = None;
            self.editor.end_composition();
        } else {
            self.editor.compose(from, to, new_text);
            self.marked = Some(from..from + new_text.len());
            if let Some(sel) = new_selected_range {
                let byte = |u: usize| {
                    let mut units = 0;
                    for (b, ch) in new_text.char_indices() {
                        if units >= u {
                            return b;
                        }
                        units += ch.len_utf16();
                    }
                    new_text.len()
                };
                let (a, b) = (from + byte(sel.start), from + byte(sel.end));
                let doc_size = self.editor.doc().content().size();
                if b <= doc_size {
                    self.editor.set_selection(Selection::text(a, b));
                }
            }
        }
        self.goal_x = None;
        self.sync(window, cx);
    }

    fn bounds_for_range(&mut self, range: Range<usize>, element_bounds: Bounds<Pixels>, window: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let flat = self.flat();
        let (start, end) = (flat.pos_for_utf16(range.start), flat.pos_for_utf16(range.end));
        let layout = self.layout_for(element_bounds.size.width, window);
        let a = layout.caret_bounds(start, false)?;
        let width = layout
            .caret_bounds(end, true)
            .filter(|b| b.origin.y == a.origin.y && b.origin.x > a.origin.x)
            .map(|b| b.origin.x - a.origin.x)
            .unwrap_or(px(0.));
        let b = Bounds::new(element_bounds.origin + a.origin, size(width, a.size.height));
        ime_log!("bounds_for_range({range:?}) -> {b:?}");
        Some(b)
    }

    fn character_index_for_point(&mut self, point: Point<Pixels>, window: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let bounds = self.last_bounds?;
        let layout = self.current_layout(window)?;
        let pos = match layout.hit(point - bounds.origin)? {
            Hit::Text { pos, .. } | Hit::Rule { pos } => pos,
        };
        Some(self.flat().utf16_for_pos(pos))
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.flat().len_utf16())
    }
}

impl RichTextEditor {
    /// The document range a text input call replaces: the given UTF-16 range, else the
    /// marked text, else the selection.
    fn input_range(&mut self, range: Option<Range<usize>>) -> (usize, usize) {
        if let Some(r) = range {
            let flat = self.flat();
            let (a, b) = (flat.pos_for_utf16(r.start), flat.pos_for_utf16(r.end));
            return (a.min(b), a.max(b));
        }
        if let Some(m) = &self.marked {
            return (m.start, m.end);
        }
        let doc = self.editor.doc();
        let sel = self.editor.selection();
        (sel.from(doc), sel.to(doc))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Modifiers;

    fn keystroke(key: &str, modifiers: Modifiers, key_char: Option<&str>) -> Keystroke {
        Keystroke { modifiers, key: key.into(), key_char: key_char.map(Into::into) }
    }

    fn cmd() -> Modifiers {
        Modifiers { platform: true, ..Default::default() }
    }

    #[test]
    fn pc_keyboard_uses_ctrl_for_the_same_editing_commands() {
        let ctrl = Modifiers { control: true, ..Default::default() };
        let mut e = Editor::new("<p>draft</p>");
        e.set_selection(Selection::text(1, 6));
        let bold = keystroke("b", ctrl, None);
        let ev = key_event_for(&editing_key(&bold, false)).unwrap();
        assert!(e.key_event(&ev, None).handled);
        assert_eq!(e.html(), "<p><strong>draft</strong></p>");
        let undo = keystroke("z", ctrl, None);
        assert!(e.key_event(&key_event_for(&editing_key(&undo, false)).unwrap(), None).handled);
        assert_eq!(e.html(), "<p>draft</p>");
        for key in ["enter", "c", "v", "x", "a"] {
            let stroke = keystroke(key, ctrl, None);
            assert_eq!(editing_key(&stroke, false).modifiers, cmd());
            assert_eq!(editing_key(&stroke, true).modifiers, ctrl);
        }
        let altgr = keystroke("q", Modifiers { alt: true, ..ctrl }, Some("@"));
        assert_eq!(editing_key(&altgr, false).modifiers, altgr.modifiers);
        assert!(editing_key(&keystroke("left", ctrl, None), false).modifiers.alt);
        assert_eq!(editing_key(&keystroke("end", ctrl, None), false).key, "down");
    }

    #[test]
    fn gpui_keystrokes_reach_the_tiptap_keymaps() {
        let mut e = Editor::new("<p>a</p>");
        e.set_fixed_clock(10_000);
        e.set_selection(Selection::text(1, 2));
        // GPUI reports Command-Shift-7 as "&" without Shift; the keymap wants Mod-Shift-7.
        let ev = key_event_for(&keystroke("&", cmd(), None)).unwrap();
        assert!(e.key_event(&ev, None).handled);
        assert_eq!(e.html(), "<ol><li><p>a</p></li></ol><p></p>");
        e.tick(1000);
        let ev = key_event_for(&keystroke("*", cmd(), None)).unwrap();
        assert!(e.key_event(&ev, None).handled);
        assert_eq!(e.html(), "<ul><li><p>a</p></li></ul><p></p>");
        // Command-Shift-Z redoes what Command-Z undid.
        let ev = key_event_for(&keystroke("z", cmd(), None)).unwrap();
        assert!(e.key_event(&ev, None).handled);
        assert_eq!(e.html(), "<ol><li><p>a</p></li></ol><p></p>");
        let ev = key_event_for(&keystroke("z", Modifiers { shift: true, ..cmd() }, None)).unwrap();
        assert!(e.key_event(&ev, None).handled);
        assert_eq!(e.html(), "<ul><li><p>a</p></li></ul><p></p>");
        // Command-Option-2: heading 2 (and the trailing paragraph TipTap keeps after it).
        let mut e = Editor::new("<p>a</p>");
        let ev = key_event_for(&keystroke("2", Modifiers { alt: true, ..cmd() }, None)).unwrap();
        assert!(e.key_event(&ev, None).handled);
        assert_eq!(e.html(), "<h2>a</h2><p></p>");
    }

    fn files(paths: &[&str]) -> ClipboardEntry {
        ClipboardEntry::ExternalPaths(gpui::ExternalPaths(paths.iter().map(PathBuf::from).collect()))
    }

    fn string(t: &str) -> ClipboardEntry {
        ClipboardEntry::String(gpui::ClipboardString::new(t.to_owned()))
    }

    fn png() -> ClipboardEntry {
        ClipboardEntry::Image(Image::from_bytes(gpui::ImageFormat::Png, vec![0x89, b'P', b'N', b'G']))
    }

    fn names(files: &[PastedFile]) -> Vec<String> {
        files
            .iter()
            .map(|f| match f {
                PastedFile::Data(_) => "<image data>".to_owned(),
                PastedFile::File(p) => p.display().to_string(),
            })
            .collect()
    }

    /// ComposeWindow.tsx `onPasteCapture` and tests/browser/community-feedback.test.mjs: every
    /// file attaches; a file copy never pastes its name or path; text pastes beside the files
    /// only when they are all images.
    #[test]
    fn a_paste_hands_every_file_over_and_keeps_text_only_beside_images() {
        let item = |entries: Vec<ClipboardEntry>| ClipboardItem { entries };
        // Documents copied in the Finder (its text is the names) or Explorer: attached, no text.
        let (got, text, html) = paste_parts(&item(vec![files(&["/f/报告.pdf", "/f/计划.docx"]), string("报告.pdf\r计划.docx")]), || {
            Some("<p>stale</p>".into())
        });
        assert_eq!(names(&got), ["/f/报告.pdf", "/f/计划.docx"]);
        assert_eq!((text, html), (None, None));
        // A picture file copied in the Finder: attached, its name not pasted either.
        let (got, text, html) = paste_parts(&item(vec![files(&["/f/photo.JPG"]), string("photo.JPG")]), || None);
        assert_eq!(names(&got), ["/f/photo.JPG"]);
        assert!(got[0].is_image());
        assert_eq!((text, html), (None, None));
        // A picture with text beside it (rich text with an embedded image): both.
        let (got, text, _) = paste_parts(&item(vec![png(), string("caption")]), || None);
        assert_eq!(names(&got), ["<image data>"]);
        assert_eq!(text.as_deref(), Some("caption"));
        // A picture with only the pasteboard's HTML: both.
        let (_, text, html) = paste_parts(&item(vec![png()]), || Some("<p><b>caption</b></p>".into()));
        assert_eq!((text, html.as_deref()), (None, Some("<p><b>caption</b></p>")));
        // A picture alone: the file, nothing else.
        let (got, text, html) = paste_parts(&item(vec![png()]), || None);
        assert_eq!((got.len(), text, html), (1, None, None));
        // Plain text: no files, the text and the pasteboard's HTML.
        let (got, text, html) = paste_parts(&item(vec![string("hello")]), || Some("<p>hello</p>".into()));
        assert!(got.is_empty());
        assert_eq!((text.as_deref(), html.as_deref()), (Some("hello"), Some("<p>hello</p>")));
        assert!(!PastedFile::File("/f/计划.docx".into()).is_image());
    }

    #[test]
    fn named_and_option_keys() {
        let ev = key_event_for(&keystroke("backspace", Modifiers { alt: true, ..Default::default() }, None)).unwrap();
        assert_eq!((ev.key.as_str(), ev.alt), ("Backspace", true));
        let ev = key_event_for(&keystroke("a", Modifiers { alt: true, ..Default::default() }, Some("å"))).unwrap();
        assert_eq!(ev.key, "å");
        let ev = key_event_for(&keystroke("enter", Modifiers { shift: true, ..Default::default() }, Some("\n"))).unwrap();
        assert_eq!((ev.key.as_str(), ev.shift), ("Enter", true));
        assert!(key_event_for(&keystroke("f13", Modifiers::default(), None)).is_none());
    }
}
