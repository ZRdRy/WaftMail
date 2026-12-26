//! The text fields of the 撰写与签名 page: the sender name (`<input>`) and the signature
//! (`<textarea rows={3}>`, plain text with line breaks). Typing goes through the platform
//! input handler, so input methods (Pinyin, Japanese), dictation and press-and-hold accents
//! work; editing keys are handled here as WebKit handles them in a text field on macOS.
//! Written after `compose::input::TextInput`, with wrapped lines, Return and vertical moves
//! for the multi-line field. The focused field handles the window's Copy action directly.
//!
//! The native rich-text editor (`crates/rich-text`) isn't used for the signature: it edits an
//! HTML document at a fixed 14px with the reply body's line height, where this is a 12.5px
//! plain-text box whose value is saved as typed.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    div, fill, point, prelude::*, px, size, App, Bounds, ClipboardItem, Context, CursorStyle, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyDownEvent,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba, SharedString, Style, Task,
    TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::compose::input::password;

/// What a field tells the dialog.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldEvent {
    Changed,
    /// Return in a one-line field (the 翻译 page saves the field then).
    Submitted,
    /// The field lost the focus.
    Blurred,
    /// ⌘V put text in (a key field checks it then).
    Pasted,
}

#[derive(Clone, Copy, PartialEq)]
pub struct FieldStyle {
    pub size: f32,
    pub line_height: f32,
    pub color: Rgba,
    pub placeholder: Rgba,
    pub selection: Rgba,
    pub selection_inactive: Rgba,
}

/// A textarea's `overflow-wrap: break-word` (WebKit's user agent stylesheet).
const TEXTAREA_WRAP: gpui::WrapOptions = gpui::WrapOptions {
    word_break: gpui::WordBreak::Normal,
    overflow_wrap: gpui::OverflowWrap::BreakWord,
    break_spaces: false,
};

pub struct Field {
    focus: FocusHandle,
    content: String,
    placeholder: SharedString,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    /// Line breaks are kept (a `<textarea>`), else dropped as an `<input>` drops them.
    multiline: bool,
    /// A password field: every character shown as a dot.
    pub secure: bool,
    /// Only for user-entered replacement keys, never a stored credential.
    pub allow_secret_copy: bool,
    history: crate::text_history::History,
    /// `maxLength`, in UTF-16 units as WebKit counts: what is typed, pasted or composed is cut
    /// to the room left before it goes in.
    pub max_len: Option<usize>,
    /// A stop of the settings dialog's Tab order (WebKit with full keyboard access off still
    /// tabs between text fields): drawn, it joins [`tab_order`].
    pub tab_stop: bool,
    pub style: FieldStyle,
    /// The lines as last laid out (one per paragraph, wrapped), with where each starts.
    lines: Vec<(usize, WrappedLine)>,
    last_bounds: Option<Bounds<Pixels>>,
    /// How far the text is scrolled to keep the caret in view (left for one line, up for many).
    scroll: Point<Pixels>,
    /// Where the caret wants to be across vertical moves.
    goal_x: Option<Pixels>,
    selecting: bool,
    /// Whether WebKit checks the field's spelling and substitutes as you type in it: not where
    /// React says `spellCheck={false}` (MACHINE_TEXT) or the input is an email or URL one.
    pub spellcheck: bool,
    /// The misspelt words underlined (spelling.rs), and the selection they last followed.
    spelling: crate::spelling::Marks,
    spell_selection: Range<usize>,
    /// `text_menu::typing_flips` when the underlines were last kept.
    spell_flips: u64,
    window_id: gpui::WindowId,
    caret_on: bool,
    blink: Option<Task<()>>,
}

impl EventEmitter<FieldEvent> for Field {}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

thread_local! {
    /// The Tab stops drawn in the frame being made, in document order.
    static TAB_ORDER: std::cell::RefCell<Vec<gpui::WeakEntity<Field>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A new frame of the settings dialog: its fields join the Tab order as they are drawn.
pub fn begin_tab_order() {
    TAB_ORDER.with(|o| o.borrow_mut().clear());
}

/// The fields that are Tab stops, in the order the last frame drew them.
pub fn tab_order() -> Vec<Entity<Field>> {
    TAB_ORDER.with(|o| o.borrow().iter().filter_map(|f| f.upgrade()).collect())
}

/// The field Tab (or Shift-Tab, `back`) moves to from `focused`, as WebKit moves between a
/// modal dialog's text fields: the next in document order, none past either end (the dialog
/// keeps focus where it was), the first (or last) when none of them has focus.
pub fn tab_target(count: usize, focused: Option<usize>, back: bool) -> Option<usize> {
    match (focused, back) {
        _ if count == 0 => None,
        (None, false) => Some(0),
        (None, true) => Some(count - 1),
        (Some(ix), false) => (ix + 1 < count).then_some(ix + 1),
        (Some(ix), true) => ix.checked_sub(1),
    }
}

/// Tab stops in document order, by where they were last drawn: top to bottom, then left to
/// right on one line (a stop not drawn yet goes last, in the order given).
pub fn document_order(drawn: &[Option<Bounds<Pixels>>]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..drawn.len()).collect();
    let key = |ix: &usize| drawn[*ix].map(|b| ((f32::from(b.top()) * 2.).round() as i64, (f32::from(b.left()) * 2.).round() as i64)).unwrap_or((i64::MAX, i64::MAX));
    order.sort_by_key(key);
    order
}

/// The first characters of `text` that fit in `room` UTF-16 units (a character never split).
pub fn fitting(text: &str, room: usize) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= room
        })
        .collect()
}

/// `text` as a field of this kind keeps it.
pub fn accepted_text(text: &str, multiline: bool) -> String {
    if multiline {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.chars().filter(|c| *c != '\n' && *c != '\r').collect()
    }
}

impl Field {
    pub fn new(
        placeholder: impl Into<SharedString>,
        multiline: bool,
        style: FieldStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |this, _, cx| this.restart_blink(cx)).detach();
        cx.on_blur(&focus, window, |this, _, cx| {
            this.blink = None;
            this.selecting = false;
            // Leaving the field leaves the selection's words: WebKit checks them.
            this.check_words(this.selected.clone());
            cx.emit(FieldEvent::Blurred);
            cx.notify();
        })
        .detach();
        Field {
            focus,
            content: String::new(),
            placeholder: placeholder.into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            multiline,
            secure: false,
            allow_secret_copy: false,
            history: Default::default(),
            max_len: None,
            tab_stop: false,
            style,
            lines: Vec::new(),
            last_bounds: None,
            scroll: Point::default(),
            goal_x: None,
            selecting: false,
            spellcheck: true,
            spelling: Default::default(),
            spell_selection: 0..0,
            spell_flips: crate::text_menu::typing_flips(),
            window_id: window.window_handle().window_id(),
            caret_on: true,
            blink: None,
        }
    }

    /// Whether this field's spelling is checked (spellcheck on, not a password).
    fn checks_spelling(&self) -> bool {
        self.spellcheck && !self.secure
    }

    /// The misspelt words underlined now, for the e2e demo.
    #[allow(dead_code)]
    pub fn spelling_marks(&self) -> Vec<Range<usize>> {
        self.spelling.marks.iter().map(|m| m.range.clone()).collect()
    }

    /// Checks the words `range` covers while checking spelling as you type.
    fn check_words(&mut self, range: Range<usize>) {
        let checks = crate::text_menu::checks();
        if !checks.while_typing || !self.checks_spelling() || range.end > self.content.len() {
            return;
        }
        let check = crate::spelling::checker(self.window_id);
        self.spelling.check(&self.content, range, checks.grammar, &check);
    }

    /// Follows the selection: when it leaves a word, the word is checked; with spelling not
    /// checked as you type, the underlines go.
    fn follow_selection(&mut self) {
        // Turning Check Spelling While Typing off removes the underlines; turning it on
        // marks nothing until a word is left.
        let flips = crate::text_menu::typing_flips();
        if !crate::text_menu::checks().while_typing || self.spell_flips != flips {
            self.spelling.clear();
            self.spell_flips = flips;
        }
        if self.selected == self.spell_selection {
            return;
        }
        let old = std::mem::replace(&mut self.spell_selection, self.selected.clone());
        if old.end > self.content.len() {
            return;
        }
        let (was, now) = (crate::spelling::words_over(&self.content, &old), crate::spelling::words_over(&self.content, &self.selected));
        if was != now {
            self.check_words(old);
        }
    }

    /// After typing `typed` bytes that end at the caret: WebKit's substitutions and the word
    /// left behind checked (spelling.rs).
    fn after_typing(&mut self, typed: usize) {
        if self.checks_spelling() {
            let checks = crate::text_menu::checks();
            let caret = self.selected.end;
            let check = crate::spelling::checker(self.window_id);
            let kinds = crate::spelling::typing_kinds(&checks);
            if let Some((range, with)) = crate::spelling::after_typing(&mut self.spelling, &self.content, caret, typed, kinds, &check) {
                self.spelling.edited(range.clone(), &with);
                self.content.replace_range(range.clone(), &with);
                let at = (caret + with.len()).saturating_sub(range.len()).min(self.content.len());
                self.selected = at..at;
            }
        }
        self.spell_selection = self.selected.clone();
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.history = Default::default();
        self.normalize_edit(text, cx);
    }

    /// Adjust the current edit (e.g. a length limit) without losing its undo point.
    pub(super) fn normalize_edit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = accepted_text(text, self.multiline);
        self.spelling.clear();
        self.selected = 0..0;
        self.spell_selection = 0..0;
        self.reversed = false;
        self.marked = None;
        self.scroll = Point::default();
        cx.notify();
    }

    /// The caret after the last character (a value chosen from suggestions, as WebKit leaves it).
    pub fn move_to_end(&mut self, cx: &mut Context<Self>) {
        let end = self.content.len();
        self.move_to(end, cx);
        cx.notify();
    }

    /// Everything selected (`select()`, as `onFocus={(e) => e.currentTarget.select()}` does).
    /// Where the field was last drawn, in the window.
    pub fn drawn_bounds(&self) -> Option<Bounds<Pixels>> {
        self.last_bounds
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        cx.notify();
    }

    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// The text as laid out: a password field's as WebKit's dots (`password`, shared with
    /// the compose window's fields).
    fn display(&self) -> String {
        if self.secure { password::masked(&self.content) } else { self.content.clone() }
    }

    /// An offset in the text as an offset in what is laid out, and back.
    fn to_display(&self, offset: usize) -> usize {
        if self.secure { password::shown_offset(&self.content, offset) } else { offset }
    }

    fn from_display(&self, offset: usize) -> usize {
        if self.secure { password::text_offset(&self.content, offset) } else { offset }
    }

    fn can_copy_selection(&self) -> bool {
        !self.selected.is_empty() && (!self.secure || self.allow_secret_copy)
    }

    fn copy_selection(&self, cx: &mut Context<Self>) {
        if self.can_copy_selection() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_owned()));
        }
    }

    fn cut_selection(&mut self, cx: &mut Context<Self>) {
        if self.can_copy_selection() {
            self.copy_selection(cx);
            self.replace(self.selected.clone(), "", cx);
        }
    }

    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_on = true;
        self.blink = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            if this
                .update(cx, |field, cx| {
                    field.caret_on = !field.caret_on;
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        }));
        cx.notify();
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        self.restart_blink(cx);
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        self.restart_blink(cx);
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.content.len())
    }

    fn previous_word(&self, offset: usize) -> usize {
        let mut start = 0;
        for (i, word) in self.content.split_word_bound_indices() {
            if i >= offset {
                break;
            }
            if word.chars().any(char::is_alphanumeric) {
                start = i;
            }
        }
        start
    }

    fn next_word(&self, offset: usize) -> usize {
        for (i, word) in self.content.split_word_bound_indices() {
            let end = i + word.len();
            if end > offset && word.chars().any(char::is_alphanumeric) {
                return end;
            }
        }
        self.content.len()
    }

    /// The start and end of the hard line holding `offset` (⌘← and ⌘→ in a textarea).
    fn line_start(&self, offset: usize) -> usize {
        self.content[..offset].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, offset: usize) -> usize {
        self.content[offset..].find('\n').map_or(self.content.len(), |i| offset + i)
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let mut text = accepted_text(text, self.multiline);
        if let Some(limit) = self.max_len {
            let kept = self.content.encode_utf16().count() - self.content[range.clone()].encode_utf16().count();
            text = fitting(&text, limit.saturating_sub(kept));
        }
        if self.marked.is_none() && self.content[range.clone()] != text {
            self.history.record(&self.content, &self.selected, self.reversed);
        }
        self.spelling.edited(range.clone(), &text);
        self.content.replace_range(range.clone(), &text);
        let at = range.start + text.len();
        self.selected = at..at;
        self.spell_selection = self.selected.clone();
        self.reversed = false;
        self.marked = None;
        self.goal_x = None;
        self.restart_blink(cx);
        cx.emit(FieldEvent::Changed);
    }

    /// Where `offset` is drawn, from the text's top left (before scrolling).
    fn position_of(&self, offset: usize) -> Point<Pixels> {
        let offset = self.to_display(offset);
        let line_height = px(self.style.line_height);
        let mut y = px(0.);
        for (start, line) in &self.lines {
            let end = start + line.len();
            if offset <= end {
                let p = line.position_for_index(offset - start, line_height).unwrap_or_default();
                return point(p.x, y + p.y);
            }
            y += line_height * (line.wrap_boundaries().len() + 1) as f32;
        }
        point(px(0.), y)
    }

    /// The offset nearest to `p`, from the text's top left (before scrolling).
    fn offset_at(&self, p: Point<Pixels>) -> usize {
        let line_height = px(self.style.line_height);
        let mut y = px(0.);
        for (ix, (start, line)) in self.lines.iter().enumerate() {
            let h = line_height * (line.wrap_boundaries().len() + 1) as f32;
            if p.y < y + h || ix + 1 == self.lines.len() {
                let local = point(p.x.max(px(0.)), (p.y - y).max(px(0.)).min(h - px(1.)));
                let at = match line.closest_index_for_position(local, line_height) {
                    Ok(i) | Err(i) => i,
                };
                return self.from_display(start + at.min(line.len()));
            }
            y += h;
        }
        0
    }

    /// The caret one visual line up or down, keeping its column.
    fn vertical(&mut self, down: bool) -> usize {
        let at = self.position_of(self.cursor());
        let x = *self.goal_x.get_or_insert(at.x);
        let line_height = px(self.style.line_height);
        let y = if down { at.y + line_height * 1.5 } else { at.y - line_height * 0.5 };
        if y < px(0.) {
            return 0;
        }
        let total: f32 = self.lines.iter().map(|(_, l)| (l.wrap_boundaries().len() + 1) as f32).sum();
        if y >= line_height * total {
            return self.content.len();
        }
        self.offset_at(point(x, y))
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        let Some(edit) = self.history.undo(&self.content) else { return };
        self.content = edit.text;
        self.selected = edit.selected;
        self.reversed = edit.reversed;
        self.spelling.clear();
        self.spell_selection = self.selected.clone();
        self.goal_x = None;
        self.restart_blink(cx);
        cx.emit(FieldEvent::Changed);
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        let ks = &event.keystroke;
        let m = ks.modifiers;
        let pc_control = !cfg!(target_os = "macos") && m.control && !m.alt;
        let primary = m.platform || pc_control;
        let mut handled = true;
        let keep_goal = matches!(ks.key.as_str(), "up" | "down");
        match ks.key.as_str() {
            // Escape and Tab belong to the dialog.
            "escape" | "tab" => handled = false,
            "enter" if m.platform || m.control => handled = false,
            "enter" if self.multiline => self.replace(self.selected.clone(), "\n", cx),
            "enter" => cx.emit(FieldEvent::Submitted),
            "up" | "down" if self.multiline && !m.platform => {
                let target = self.vertical(ks.key == "down");
                if m.shift { self.select_to(target, cx) } else { self.move_to(target, cx) }
            }
            "up" | "home" => {
                if m.shift { self.select_to(0, cx) } else { self.move_to(0, cx) }
            }
            "down" | "end" => {
                let end = self.content.len();
                if m.shift { self.select_to(end, cx) } else { self.move_to(end, cx) }
            }
            "left" => {
                let target = if m.platform {
                    self.line_start(self.cursor())
                } else if m.alt {
                    self.previous_word(self.cursor())
                } else if !m.shift && !self.selected.is_empty() {
                    self.selected.start
                } else {
                    self.previous_boundary(self.cursor())
                };
                if m.shift { self.select_to(target, cx) } else { self.move_to(target, cx) }
            }
            "right" => {
                let target = if m.platform {
                    self.line_end(self.cursor())
                } else if m.alt {
                    self.next_word(self.cursor())
                } else if !m.shift && !self.selected.is_empty() {
                    self.selected.end
                } else {
                    self.next_boundary(self.cursor())
                };
                if m.shift { self.select_to(target, cx) } else { self.move_to(target, cx) }
            }
            "backspace" => {
                if !self.selected.is_empty() {
                    self.replace(self.selected.clone(), "", cx);
                } else {
                    let at = self.cursor();
                    let from = if m.platform {
                        self.line_start(at)
                    } else if m.alt {
                        self.previous_word(at)
                    } else {
                        self.previous_boundary(at)
                    };
                    if from < at {
                        self.replace(from..at, "", cx);
                    }
                }
            }
            "delete" => {
                if !self.selected.is_empty() {
                    self.replace(self.selected.clone(), "", cx);
                } else {
                    let at = self.cursor();
                    let to = if m.alt { self.next_word(at) } else { self.next_boundary(at) };
                    if to > at {
                        self.replace(at..to, "", cx);
                    }
                }
            }
            "a" if primary => self.select_all(cx),
            "c" if primary => self.copy_selection(cx),
            "z" if primary && !m.shift => self.undo(cx),
            "x" if primary => self.cut_selection(cx),
            "v" if primary => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace(self.selected.clone(), &text, cx);
                    cx.emit(FieldEvent::Pasted);
                }
            }
            _ => handled = false,
        }
        if !keep_goal && handled {
            self.goal_x = None;
        }
        if handled {
            cx.stop_propagation();
            window.prevent_default();
        }
    }

    fn local(&self, p: Point<Pixels>) -> Point<Pixels> {
        let Some(bounds) = self.last_bounds else { return Point::default() };
        point(p.x - bounds.left() + self.scroll.x, p.y - bounds.top() + self.scroll.y)
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let at = self.offset_at(self.local(event.position));
        self.goal_x = None;
        if event.click_count >= 2 {
            self.selected = 0..self.content.len();
            if event.click_count == 2 {
                for (i, word) in self.content.split_word_bound_indices() {
                    if at >= i && at <= i + word.len() && word.chars().any(char::is_alphanumeric) {
                        self.selected = i..i + word.len();
                        break;
                    }
                }
            } else if self.multiline {
                self.selected = self.line_start(at)..self.line_end(at);
            }
            self.reversed = false;
            cx.notify();
            return;
        }
        self.selecting = true;
        if event.modifiers.shift { self.select_to(at, cx) } else { self.move_to(at, cx) }
    }

    /// The character under `p` (window coordinates), None past the end of the text.
    fn char_at(&self, p: Point<Pixels>) -> Option<usize> {
        let local = self.local(p);
        let at = self.offset_at(local);
        let drawn = self.position_of(at);
        let same_line = (local.y - drawn.y).abs() < px(self.style.line_height);
        if local.x < drawn.x && same_line && at > 0 {
            Some(self.previous_boundary(at))
        } else if at >= self.content.len() {
            None
        } else {
            Some(at)
        }
    }

    /// Where the selection starts to be drawn, one line high (window coordinates).
    fn selection_bounds(&self) -> Bounds<Pixels> {
        let Some(bounds) = self.last_bounds else { return Bounds::default() };
        let (start, end) = (self.position_of(self.selected.start), self.position_of(self.selected.end));
        let width = if (end.y - start.y).abs() < px(1.) { end.x - start.x } else { bounds.size.width - start.x };
        Bounds {
            origin: point(bounds.left() + start.x - self.scroll.x, bounds.top() + start.y - self.scroll.y),
            size: size(width.max(px(0.)), px(self.style.line_height)),
        }
    }

    /// A secondary click: WebKit's editing menu (src/text_menu.rs), after selecting what
    /// WebKit selects.
    fn on_secondary_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        use crate::text_menu::{self, FieldKind};
        window.focus(&self.focus, cx);
        let kind = if self.secure { FieldKind::Password } else { FieldKind::Text };
        let pressed = if text_menu::engine() == text_menu::Engine::WebKitMac {
            text_menu::contextual_selection(&self.content, &self.selected, self.char_at(event.position), kind)
        } else {
            text_menu::press_selection(&self.selected, self.char_at(event.position), self.offset_at(self.local(event.position)))
        };
        if let Some(selected) = pressed {
            self.selected = selected;
            self.reversed = false;
        }
        self.selecting = false;
        self.goal_x = None;
        cx.notify();
        let request = text_menu::Request {
            at: event.position,
            text: self.content.clone(),
            selected: self.selected.clone(),
            kind,
            selection_bounds: self.selection_bounds(),
            font_size: self.style.size,
            marks: [false; 3],
            spellcheck: self.checks_spelling(),
            can_undo: self.history.can_undo(&self.content),
            can_redo: false,
        };
        text_menu::open(request, window, cx, |field, choice, _, cx| field.menu_command(choice, cx));
        cx.stop_propagation();
    }

    /// What the menu's Cut, Copy, Paste, transformations and spelling items do here (as ⌘X,
    /// ⌘C, ⌘V).
    fn menu_command(&mut self, choice: crate::text_menu::Choice, cx: &mut Context<Self>) {
        use crate::text_menu::{Choice, Command};
        let command = match choice {
            Choice::Command(command) => command,
            Choice::Guess(guess) => {
                // The guess takes the misspelt word's place, as WebKit's replaces the selection.
                let range = self.selected.clone();
                self.replace(range, &guess, cx);
                cx.notify();
                return;
            }
        };
        match command {
            Command::IgnoreSpelling | Command::LearnSpelling => {
                let word = self.content[self.selected.clone()].to_owned();
                if command == Command::IgnoreSpelling {
                    crate::spelling::ignore(self.window_id, &word);
                } else {
                    crate::spelling::learn(&word);
                }
                self.spelling.remove(&self.selected.clone());
            }
            Command::CheckDocument => {
                // The next misspelt word after the selection is selected and marked.
                let check = crate::spelling::checker(self.window_id);
                if let Some(range) = crate::spelling::next_misspelling(&self.content, self.selected.end, &check) {
                    self.selected = range.clone();
                    self.reversed = false;
                    self.spell_selection = range.clone();
                    let grammar = crate::text_menu::checks().grammar;
                    self.spelling.check(&self.content, range, grammar, &check);
                }
            }
            Command::Copy => self.copy_selection(cx),
            Command::Cut => self.cut_selection(cx),
            Command::Delete => {
                if !self.selected.is_empty() {
                    self.replace(self.selected.clone(), "", cx);
                }
            }
            Command::SelectAll => {
                self.selected = 0..self.content.len();
                self.reversed = false;
            }
            Command::Undo => self.undo(cx),
            Command::Redo => {}
            _ if command.control_char().is_some() => {
                let c = command.control_char().unwrap_or_default();
                self.replace(self.selected.clone(), c.encode_utf8(&mut [0; 4]), cx);
            }
            Command::Paste | Command::PasteAsPlainText => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let start = self.selected.start;
                    self.replace(self.selected.clone(), &text, cx);
                    // WebKit checks what was pasted.
                    self.check_words(start..self.selected.end);
                    cx.emit(FieldEvent::Pasted);
                }
            }
            _ => {
                let range = self.selected.clone();
                if let Some(text) = crate::text_menu::transform(command, &self.content[range.clone()]) {
                    // The changed text stays selected, as in WebKit.
                    self.replace(range.clone(), &text, cx);
                    self.selected = range.start..range.start + text.len();
                }
            }
        }
        cx.notify();
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            let at = self.offset_at(self.local(event.position));
            self.select_to(at, cx);
        }
    }

    fn utf16_to_offset(&self, utf16: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.content.char_indices() {
            if units >= utf16 {
                return i;
            }
            units += c.len_utf16();
        }
        self.content.len()
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.content[..offset.min(self.content.len())].encode_utf16().count()
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.utf16_to_offset(r.start)..self.utf16_to_offset(r.end)
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(&mut self, range: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = range
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let composing = self.marked.is_some();
        self.replace(range, text, cx);
        if !composing {
            self.after_typing(accepted_text(text, self.multiline).len());
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        new_selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        if self.marked.is_none() {
            self.history.record(&self.content, &self.selected, self.reversed);
        }
        self.spelling.edited(range.clone(), text);
        self.content.replace_range(range.clone(), text);
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        let start16 = self.offset_to_utf16(range.start);
        let len16 = text.encode_utf16().count();
        self.selected = new_selected
            .map(|s| self.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        self.reversed = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(&mut self, range: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let (a, b) = (self.position_of(range.start), self.position_of(range.end));
        let origin = bounds.origin - self.scroll;
        Some(Bounds::from_corners(origin + a, origin + point(b.x, b.y + px(self.style.line_height))))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        self.last_bounds?;
        Some(self.offset_to_utf16(self.offset_at(self.local(p))))
    }
}

fn text_run(len: usize, color: Rgba) -> TextRun {
    TextRun {
        len,
        letter_spacing: px(0.),
        font: gpui::font(".SystemUIFont"),
        color: color.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// What the field shows (its text or placeholder), and how.
fn shown(field: &Field) -> (String, Vec<TextRun>) {
    let style = field.style;
    let (text, color) = if field.content.is_empty() {
        (field.placeholder.to_string(), style.placeholder)
    } else if field.secure {
        // The spots are drawn clear, WebKit's dots painted over them.
        (field.display(), Rgba { a: 0., ..style.color })
    } else {
        (field.display(), style.color)
    };
    let base = text_run(text.len(), color);
    let marked = field.marked.clone().map(|m| field.to_display(m.start)..field.to_display(m.end));
    let runs: Vec<TextRun> = match marked.filter(|_| !field.content.is_empty()) {
        Some(m) => [
            TextRun { len: m.start, ..base.clone() },
            TextRun {
                len: m.end - m.start,
                underline: Some(UnderlineStyle { color: Some(color.into()), thickness: px(1.), wavy: false }),
                ..base.clone()
            },
            TextRun { len: text.len() - m.end, ..base },
        ]
        .into_iter()
        .filter(|r| r.len > 0)
        .collect(),
        None => vec![base],
    };
    (text, runs)
}

struct FieldElement {
    field: Entity<Field>,
}

/// The text is drawn by a GPUI text element, which paints from the field's exact origin as
/// WebKit does (the bounds an element gets are snapped to device pixels).
struct Layout {
    text: gpui::AnyElement,
}

struct Prepaint {
    lines: Vec<(usize, WrappedLine)>,
    scroll: Point<Pixels>,
    quads: Vec<gpui::PaintQuad>,
    caret: Option<gpui::PaintQuad>,
    /// A password's dots (`password::dots`) and their colour.
    dots: Vec<(Point<Pixels>, Pixels)>,
    dot_color: gpui::Hsla,
    /// The spelling marks' dots.
    spell: Vec<(Bounds<Pixels>, Rgba)>,
}

impl Element for FieldElement {
    type RequestLayoutState = Layout;
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, Layout) {
        let field = self.field.read(cx);
        let style = field.style;
        let (text, runs) = shown(field);
        let mut text = div()
            .w_full()
            .text_size(px(style.size))
            .line_height(px(style.line_height))
            .when(!field.multiline, |d| d.whitespace_nowrap())
            // A textarea's `overflow-wrap: break-word` (WebKit's user agent stylesheet).
            .when(field.multiline, |d| d.break_words())
            .child(gpui::StyledText::new(text).with_runs(runs))
            .into_any_element();
        let child = text.request_layout(window, cx);
        let mut layout = Style::default();
        layout.size.width = gpui::relative(1.).into();
        (window.request_layout(layout, [child], cx), Layout { text })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Layout,
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let field = self.field.read(cx);
        let style = field.style;
        let line_height = px(style.line_height);
        // The field's own lines, shaped as the text element wraps them, for the caret and the
        // selection (the placeholder's when empty: the caret then sits at its start).
        let content = if field.content.is_empty() { String::new() } else { field.display() };
        let runs = [text_run(content.len(), style.color)];
        let wrap = field.multiline.then_some(bounds.size.width);
        let shaped = window
            .text_system()
            .shape_text_with_options(content.clone().into(), px(style.size), &runs, wrap, None, TEXTAREA_WRAP)
            .map(|lines| lines.into_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        let mut lines = Vec::new();
        let mut start = 0;
        for line in shaped {
            let len = line.len();
            lines.push((start, line));
            start += len + 1;
        }
        // Positions through the shaped lines (as `position_of`, without a borrow of the field).
        let position = |offset: usize| -> Point<Pixels> {
            let mut y = px(0.);
            for (start, line) in &lines {
                if offset <= start + line.len() {
                    let p = line.position_for_index(offset - start, line_height).unwrap_or_default();
                    return point(p.x, y + p.y);
                }
                y += line_height * (line.wrap_boundaries().len() + 1) as f32;
            }
            point(px(0.), y)
        };
        let focused = field.focus.is_focused(window);
        let caret_at = position(field.to_display(field.cursor()));
        // Keep the caret inside the field.
        let mut scroll = field.scroll;
        if field.multiline {
            let height = bounds.size.height;
            if caret_at.y + line_height - scroll.y > height {
                scroll.y = caret_at.y + line_height - height;
            } else if caret_at.y < scroll.y {
                scroll.y = caret_at.y;
            }
            let total: f32 = lines.iter().map(|(_, l)| (l.wrap_boundaries().len() + 1) as f32).sum();
            scroll.y = scroll.y.min((line_height * total - height).max(px(0.))).max(px(0.));
            scroll.x = px(0.);
        } else {
            let width = bounds.size.width;
            if caret_at.x - scroll.x > width - px(1.) {
                scroll.x = caret_at.x - width + px(1.);
            } else if caret_at.x < scroll.x {
                scroll.x = caret_at.x;
            }
            let full = lines.first().map_or(px(0.), |(_, l)| l.width());
            if full <= width {
                scroll.x = px(0.);
            }
            scroll.y = px(0.);
        }
        let origin = bounds.origin - scroll;
        let mut quads = Vec::new();
        let mut caret = None;
        if field.selected.is_empty() || field.content.is_empty() {
            if focused && field.caret_on {
                caret = Some(fill(
                    Bounds::new(origin + caret_at, size(px(2.), line_height)),
                    gpui::Hsla::from(style.color),
                ));
            }
        } else {
            let color = gpui::Hsla::from(if focused { style.selection } else { style.selection_inactive });
            let (a, b) = (position(field.to_display(field.selected.start)), position(field.to_display(field.selected.end)));
            if a.y == b.y {
                quads.push(fill(Bounds::from_corners(origin + a, origin + point(b.x, b.y + line_height)), color));
            } else {
                // First row to the field's edge, whole rows between, the last row to the end.
                let right = bounds.size.width + scroll.x;
                quads.push(fill(Bounds::from_corners(origin + a, origin + point(right, a.y + line_height)), color));
                if b.y > a.y + line_height {
                    quads.push(fill(
                        Bounds::from_corners(origin + point(px(0.), a.y + line_height), origin + point(right, b.y)),
                        color,
                    ));
                }
                quads.push(fill(Bounds::from_corners(origin + point(px(0.), b.y), origin + point(b.x, b.y + line_height)), color));
            }
        }
        let dots = if field.secure && !field.content.is_empty() {
            let middle = origin.y + line_height / 2.;
            password::dots(field.content.chars().count(), |i| position(i).x, origin.x, middle, style.size)
        } else {
            Vec::new()
        };
        // The misspelt words' dots, a run per row a word spans, as WebKit draws them under each
        // text box.
        let mut spell = Vec::new();
        if crate::text_menu::checks().while_typing && !field.secure && !field.content.is_empty() {
            let dark = crate::spelling::dark_ink(style.color);
            let (ascent, descent) = lines.first().map_or((px(0.), px(0.)), |(_, l)| (l.unwrapped_layout.ascent, l.unwrapped_layout.descent));
            for mark in &field.spelling.marks {
                let color = crate::spelling::color(mark.grammar, dark);
                let mut rows: Vec<(Pixels, Pixels, Pixels)> = Vec::new();
                let ends = field.content[mark.range.clone()].char_indices().map(|(i, _)| mark.range.start + i).chain([mark.range.end]);
                for offset in ends {
                    let p = position(field.to_display(offset));
                    match rows.last_mut() {
                        Some(row) if row.0 == p.y => row.2 = p.x,
                        _ => rows.push((p.y, p.x, p.x)),
                    }
                }
                for (y, x0, x1) in rows {
                    let text_top = origin.y + y + (line_height - ascent - descent) / 2.;
                    for dot in crate::spelling::dots(origin.x + x0, origin.x + x1, text_top, ascent, style.size) {
                        spell.push((dot, color));
                    }
                }
            }
        }
        window.with_element_offset(point(-scroll.x, -scroll.y), |window| layout.text.prepaint(window, cx));
        Prepaint { lines, scroll, quads, caret, dots, dot_color: gpui::Hsla::from(style.color), spell }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Layout,
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.field.clone()), cx);
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for quad in prepaint.quads.drain(..) {
                window.paint_quad(quad);
            }
            layout.text.paint(window, cx);
            crate::spelling::paint(window, &prepaint.spell);
            password::paint(window, &prepaint.dots, prepaint.dot_color);
            if let Some(caret) = prepaint.caret.take() {
                window.paint_quad(caret);
            }
        });
        let lines = std::mem::take(&mut prepaint.lines);
        let scroll = prepaint.scroll;
        self.field.update(cx, |field, _| {
            field.lines = lines;
            field.last_bounds = Some(bounds);
            field.scroll = scroll;
        });
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_selection();
        if self.tab_stop {
            TAB_ORDER.with(|o| o.borrow_mut().push(cx.entity().downgrade()));
        }
        // One line is as tall as its text, centred by its box; many fill theirs.
        div()
            .w_full()
            .when(self.multiline, |d| d.h_full())
            .track_focus(&self.focus)
            .key_context("SettingsField")
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|field, _: &crate::app::Copy, _, cx| field.copy_selection(cx)))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_secondary_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(FieldElement { field: cx.entity() })
    }
}

#[cfg(test)]
mod tests {
    use super::{accepted_text, document_order, fitting, tab_target};

    #[test]
    fn line_breaks_stay_only_in_the_signature() {
        assert_eq!(accepted_text("此致\r\nAlex\rChen", true), "此致\nAlex\nChen");
        assert_eq!(accepted_text("Alex\nChen", false), "AlexChen");
    }

    #[test]
    fn selects_and_fields_take_their_turns_down_the_page() {
        let at = |x: f32, y: f32| Some(gpui::Bounds::new(gpui::point(gpui::px(x), gpui::px(y)), gpui::size(gpui::px(100.), gpui::px(28.))));
        // Fields (drawn after the selects) then selects, as `settings_tab` gathers them.
        let drawn = [at(20., 300.), at(20., 120.), at(500., 80.), None, at(500., 200.), at(400., 120.)];
        assert_eq!(document_order(&drawn), vec![2, 1, 5, 4, 0, 3]);
    }

    #[test]
    fn tab_moves_through_the_fields_and_stops_at_either_end() {
        assert_eq!(tab_target(3, None, false), Some(0));
        assert_eq!(tab_target(3, None, true), Some(2));
        assert_eq!(tab_target(3, Some(0), false), Some(1));
        assert_eq!(tab_target(3, Some(2), false), None);
        assert_eq!(tab_target(3, Some(0), true), None);
        assert_eq!(tab_target(3, Some(2), true), Some(1));
        assert_eq!(tab_target(0, None, false), None);
    }

    #[test]
    fn max_length_cuts_what_goes_in_to_the_room_left() {
        assert_eq!(fitting("礼貌确认收到", 4), "礼貌确认");
        assert_eq!(fitting("ab😀c", 3), "ab");
        assert_eq!(fitting("abc", 0), "");
        assert_eq!(fitting("abc", 9), "abc");
    }
}
