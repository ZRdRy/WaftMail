//! A one-line text field: the compose window's `<input>`s (recipients, subject). Typing goes
//! through the platform input handler, so input methods (Pinyin, Japanese), dictation and
//! press-and-hold accents work; editing keys are handled here, as WebKit handles them in a
//! text field on macOS. Based on GPUI's `examples/input.rs`.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    div, fill, point, prelude::*, px, size, App, Bounds, ClipboardItem, Context, CursorStyle, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontWeight,
    GlobalElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Rgba, ShapedLine, SharedString, Style, Task, TextRun, UTF16Selection, UnderlineStyle, Window,
};
use unicode_segmentation::UnicodeSegmentation;

/// What a field tells the window.
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    Changed,
    Focused,
    Blurred,
    /// Return (without Command).
    Enter,
    /// A separator typed into a recipient field (`,` `;` `，` `；`).
    Separator,
    /// Backspace in an empty field.
    BackspaceEmpty,
    Up,
    Down,
    Escape,
    /// Tab, with Shift or not.
    Tab(bool),
    /// Command-V into a recipient field: the text, and the selection it replaces.
    Paste(String, Range<usize>),
}

#[derive(Clone, Copy, PartialEq)]
pub struct InputStyle {
    pub size: f32,
    pub line_height: f32,
    pub weight: FontWeight,
    pub color: Rgba,
    pub placeholder: Rgba,
    pub selection: Rgba,
    pub selection_inactive: Rgba,
}

pub struct TextInput {
    focus: FocusHandle,
    content: String,
    placeholder: SharedString,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    selecting: bool,
    /// How far the text is scrolled left to keep the caret in view.
    scroll_x: Pixels,
    pub style: InputStyle,
    /// A recipient field: separators and pasted lists go to the window.
    pub recipients: bool,
    /// A password field (`type="password"`): each character is drawn as a bullet, and the
    /// text can't be copied or cut by default.
    pub secret: bool,
    pub allow_secret_copy: bool,
    history: crate::text_history::History,
    /// The placeholder's own weight, where it is lighter than the text (the to-do fields'
    /// placeholder is normal, their text medium).
    pub placeholder_weight: Option<FontWeight>,
    /// Whether WebKit checks the field's spelling and substitutes as you type in it: not where
    /// React says `spellCheck={false}` (MACHINE_TEXT) or the input is an email or URL one.
    pub spellcheck: bool,
    /// The misspelt words underlined (spelling.rs).
    spelling: crate::spelling::Marks,
    /// The selection the underlines last followed: words it leaves are checked.
    spell_selection: Range<usize>,
    /// `text_menu::typing_flips` when the underlines were last kept.
    spell_flips: u64,
    window_id: gpui::WindowId,
    caret_on: bool,
    blink: Option<Task<()>>,
}

impl EventEmitter<InputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

const SEPARATORS: [&str; 4] = [",", ";", "，", "；"];

thread_local! {
    /// Every field made, with the window it was made in (src/system/release.rs asks whether
    /// the main window holds typed text, as releasedView.ts's `pageHasTypedText` does).
    static FIELDS: std::cell::RefCell<Vec<(gpui::WindowId, gpui::WeakEntity<TextInput>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether a field of `window` holds text somebody typed (`pageHasTypedText`).
pub fn typed_in(window: gpui::WindowId, cx: &App) -> bool {
    FIELDS.with(|fields| {
        fields.borrow().iter().any(|(id, field)| *id == window && field.upgrade().is_some_and(|f| !f.read(cx).content.trim().is_empty()))
    })
}

/// The field of `window` that has the focus (the e2e demos).
#[allow(dead_code)]
pub fn focused(window: &Window, cx: &App) -> Option<Entity<TextInput>> {
    let id = window.window_handle().window_id();
    FIELDS.with(|fields| {
        fields
            .borrow()
            .iter()
            .filter(|(w, _)| *w == id)
            .filter_map(|(_, field)| field.upgrade())
            .find(|field| field.read(cx).focus.is_focused(window))
    })
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, style: InputStyle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        FIELDS.with(|fields| {
            let mut fields = fields.borrow_mut();
            fields.retain(|(_, field)| field.upgrade().is_some());
            fields.push((window.window_handle().window_id(), cx.weak_entity()));
        });
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |this, _, cx| {
            this.restart_blink(cx);
            cx.emit(InputEvent::Focused);
        })
        .detach();
        cx.on_blur(&focus, window, |this, _, cx| {
            this.blink = None;
            this.selecting = false;
            // Leaving the field leaves the selection's words: WebKit checks them.
            this.check_words(this.selected.clone());
            cx.emit(InputEvent::Blurred);
            cx.notify();
        })
        .detach();
        TextInput {
            focus,
            content: String::new(),
            placeholder: placeholder.into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            last_layout: None,
            last_bounds: None,
            selecting: false,
            scroll_x: px(0.),
            style,
            recipients: false,
            secret: false,
            allow_secret_copy: false,
            history: Default::default(),
            placeholder_weight: None,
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
        self.spellcheck && !self.secret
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

    /// A new placeholder, as the command palette's move page shows.
    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>) {
        self.placeholder = placeholder.into();
    }

    /// The selection (byte offsets), for the e2e demos.
    #[allow(dead_code)]
    pub fn selected_range(&self) -> Range<usize> {
        self.selected.clone()
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// An input method is composing (`isComposing`): its keys are its own.
    pub fn composing(&self) -> bool {
        self.marked.is_some()
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.history = Default::default();
        self.normalize_edit(text, cx);
    }

    /// Apply a length limit or other normalization as part of the current edit.
    pub(crate) fn normalize_edit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = text.to_owned();
        self.spelling.clear();
        self.selected = self.content.len()..self.content.len();
        self.spell_selection = self.selected.clone();
        self.reversed = false;
        self.marked = None;
        self.scroll_x = px(0.);
        cx.notify();
    }

    /// Selects the whole text, as a field does when it opens with a name to edit.
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        cx.notify();
    }

    /// Where the text was last drawn (window coordinates).
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.last_bounds
    }

    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_on = true;
        self.blink = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            if this
                .update(cx, |input, cx| {
                    input.caret_on = !input.caret_on;
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        }));
        cx.notify();
    }

    /// Where `offset` (in the text) falls in what is drawn: a password field draws a bullet
    /// (3 bytes) per character.
    fn shown_offset(&self, offset: usize) -> usize {
        if !self.secret {
            return offset;
        }
        password::shown_offset(&self.content, offset)
    }

    /// The text offset of a place in what is drawn.
    fn text_offset(&self, shown: usize) -> usize {
        if !self.secret {
            return shown;
        }
        password::text_offset(&self.content, shown)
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

    /// Option-Left: the start of the word before `offset`.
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

    /// Option-Right: the end of the word after `offset`.
    fn next_word(&self, offset: usize) -> usize {
        for (i, word) in self.content.split_word_bound_indices() {
            let end = i + word.len();
            if end > offset && word.chars().any(char::is_alphanumeric) {
                return end;
            }
        }
        self.content.len()
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if self.marked.is_none() && &self.content[range.clone()] != text {
            self.history.record(&self.content, &self.selected, self.reversed);
        }
        self.spelling.edited(range.clone(), text);
        self.content.replace_range(range.clone(), text);
        let at = range.start + text.len();
        self.selected = at..at;
        self.spell_selection = self.selected.clone();
        self.reversed = false;
        self.marked = None;
        self.restart_blink(cx);
        cx.emit(InputEvent::Changed);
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
        self.restart_blink(cx);
        cx.emit(InputEvent::Changed);
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        let ks = &event.keystroke;
        let m = ks.modifiers;
        let pc_control = !cfg!(target_os = "macos") && m.control && !m.alt;
        let primary = m.platform || pc_control;
        let word = m.alt || pc_control;
        let mut handled = true;
        match ks.key.as_str() {
            "enter" if m.platform || m.control => handled = false,
            "enter" => cx.emit(InputEvent::Enter),
            "escape" => cx.emit(InputEvent::Escape),
            "tab" => cx.emit(InputEvent::Tab(m.shift)),
            "up" if !m.shift => cx.emit(InputEvent::Up),
            "down" if !m.shift => cx.emit(InputEvent::Down),
            "up" | "home" => {
                if m.shift { self.select_to(0, cx) } else { self.move_to(0, cx) }
            }
            "down" | "end" => {
                let end = self.content.len();
                if m.shift { self.select_to(end, cx) } else { self.move_to(end, cx) }
            }
            "left" => {
                let target = if m.platform {
                    0
                } else if word {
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
                    self.content.len()
                } else if word {
                    self.next_word(self.cursor())
                } else if !m.shift && !self.selected.is_empty() {
                    self.selected.end
                } else {
                    self.next_boundary(self.cursor())
                };
                if m.shift { self.select_to(target, cx) } else { self.move_to(target, cx) }
            }
            "backspace" => {
                if self.content.is_empty() {
                    cx.emit(InputEvent::BackspaceEmpty);
                } else if !self.selected.is_empty() {
                    self.replace(self.selected.clone(), "", cx);
                } else {
                    let at = self.cursor();
                    let from = if m.platform {
                        0
                    } else if word {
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
                    let to = if word { self.next_word(at) } else { self.next_boundary(at) };
                    if to > at {
                        self.replace(at..to, "", cx);
                    }
                }
            }
            "a" if primary => self.select_all(cx),
            "c" if primary => self.copy_selection(cx),
            "z" if primary && !m.shift => self.undo(cx),
            "x" if primary => self.cut_selection(cx),
            "v" if primary => self.paste_clipboard(cx),
            _ => handled = false,
        }
        if handled {
            cx.stop_propagation();
            window.prevent_default();
        }
    }

    /// ⌘C and Copy: the selection of the focused field.
    fn can_copy_selection(&self) -> bool {
        !self.selected.is_empty() && (!self.secret || self.allow_secret_copy)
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

    /// ⌘V and Paste.
    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste_text(text, cx);
        }
    }

    /// The plain-text part of a paste, also used with an in-memory paste in the window test.
    pub(super) fn paste_text(&mut self, text: String, cx: &mut Context<Self>) {
        // A pasted list of addresses (separators or white space inside) goes to the
        // window to become chips; anything else is typed in.
        let list = text.trim().chars().any(|c| matches!(c, ',' | ';' | '，' | '；') || c.is_whitespace());
        if self.recipients && list {
            cx.emit(InputEvent::Paste(text, self.selected.clone()));
        } else {
            // A text field keeps one line: line breaks are dropped, as WebKit does.
            let line: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
            let start = self.selected.start;
            self.replace(self.selected.clone(), &line, cx);
            // WebKit checks what was pasted.
            self.check_words(start..start + line.len());
        }
    }

    /// The character under `x` (window coordinates), None past the end of the text.
    fn char_at_x(&self, x: Pixels) -> Option<usize> {
        let (bounds, line) = (self.last_bounds.as_ref()?, self.last_layout.as_ref()?);
        let shown = line.index_for_x((x - bounds.left() + self.scroll_x).max(px(0.)))?;
        Some(self.text_offset(shown))
    }

    /// Where the selection is drawn (window coordinates).
    fn selection_bounds(&self) -> Bounds<Pixels> {
        let (Some(bounds), Some(line)) = (self.last_bounds, self.last_layout.as_ref()) else { return Bounds::default() };
        let x = |offset: usize| bounds.left() - self.scroll_x + line.x_for_index(self.shown_offset(offset));
        let (left, right) = (x(self.selected.start), x(self.selected.end));
        Bounds { origin: gpui::point(left, bounds.top()), size: gpui::size(right - left, bounds.size.height) }
    }

    /// A secondary click: WebKit's editing menu (text_menu.rs), after selecting what WebKit
    /// selects.
    fn on_secondary_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        use crate::text_menu::{self, FieldKind};
        window.focus(&self.focus, cx);
        let kind = if self.secret { FieldKind::Password } else { FieldKind::Text };
        let pressed = if text_menu::engine() == text_menu::Engine::WebKitMac {
            text_menu::contextual_selection(&self.content, &self.selected, self.char_at_x(event.position.x), kind)
        } else {
            text_menu::press_selection(&self.selected, self.char_at_x(event.position.x), self.index_for_x(event.position.x))
        };
        if let Some(selected) = pressed {
            self.selected = selected;
            self.reversed = false;
        }
        self.selecting = false;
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
        text_menu::open(request, window, cx, |input, choice, _, cx| input.menu_command(choice, cx));
        cx.stop_propagation();
    }

    /// What the menu's Cut, Copy, Paste, transformations and spelling items do here.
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
            Command::Cut => self.cut_selection(cx),
            Command::Copy => self.copy_selection(cx),
            Command::Paste | Command::PasteAsPlainText => self.paste_clipboard(cx),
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

    fn index_for_x(&self, x: Pixels) -> usize {
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref()) else { return 0 };
        if self.content.is_empty() {
            return 0;
        }
        self.text_offset(line.closest_index_for_x(x - bounds.left() + self.scroll_x))
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let at = self.index_for_x(event.position.x);
        if event.click_count >= 2 {
            self.selected = 0..self.content.len();
            // A password field selects all of it: its words are hidden.
            if event.click_count == 2 && !self.secret {
                // The word under the pointer.
                for (i, word) in self.content.split_word_bound_indices() {
                    if at >= i && at <= i + word.len() && word.chars().any(char::is_alphanumeric) {
                        self.selected = i..i + word.len();
                        break;
                    }
                }
            }
            self.reversed = false;
            cx.notify();
            return;
        }
        self.selecting = true;
        if event.modifiers.shift { self.select_to(at, cx) } else { self.move_to(at, cx) }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            let at = self.index_for_x(event.position.x);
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

impl EntityInputHandler for TextInput {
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
        if self.recipients && !composing && SEPARATORS.contains(&text) {
            cx.emit(InputEvent::Separator);
            return;
        }
        let line: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        // An Enter handled by an IME can still reach the input handler as a newline.
        // Dropping it must not turn into deleting the marked candidate. A genuine
        // empty replacement, on the other hand, is how the IME cancels composition.
        if composing && !text.is_empty() && line.is_empty() {
            return;
        }
        self.replace(range, &line, cx);
        if !composing {
            self.after_typing(line.len());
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
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(&mut self, range: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range);
        let (start, end) = (self.shown_offset(range.start), self.shown_offset(range.end));
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(start) - self.scroll_x, bounds.top()),
            point(bounds.left() + line.x_for_index(end) - self.scroll_x, bounds.bottom()),
        ))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let local = self.last_bounds?.localize(&p)?;
        let line = self.last_layout.as_ref()?;
        Some(self.offset_to_utf16(self.text_offset(line.closest_index_for_x(local.x + self.scroll_x))))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

/// The text drawn by a GPUI text element, which paints from the field's exact (unsnapped)
/// origin as WebKit does; a field painting a shaped line itself would start from its
/// pixel-snapped bounds, up to half a pixel off.
struct Layout {
    text: gpui::AnyElement,
}

struct Prepaint {
    line: ShapedLine,
    scroll_x: Pixels,
    caret: Option<gpui::PaintQuad>,
    selection: Option<gpui::PaintQuad>,
    /// A password's dots (`password::dots`): centre and radius.
    dots: Vec<(gpui::Point<Pixels>, Pixels)>,
    dot_color: gpui::Hsla,
    /// The spelling marks' dots.
    spell: Vec<(Bounds<Pixels>, Rgba)>,
}

fn text_run(len: usize, style: &InputStyle, color: Rgba) -> TextRun {
    let mut font = gpui::font(".SystemUIFont");
    font.weight = style.weight;
    TextRun {
        len,
        letter_spacing: px(0.),
        font,
        color: color.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// A password field's dots as WebKit draws them on macOS, for this field and the settings
/// field (app/settings/field.rs): what is laid out for the characters, where the caret's
/// offsets fall in it, and the dots painted over it.
pub(crate) mod password {
    use gpui::{point, px, Hsla, Pixels, Point, Window};

    /// What is laid out for each character: Z notation spot (U+2981), as far apart as WebKit's
    /// dots on macOS (8.11px at 13px; the bullet, U+2022, is 6px). The glyph itself is drawn
    /// clear and a dot of WebKit's size painted on it (`DOT`), since this font's spot is
    /// smaller than WebKit's.
    pub const BULLET: &str = "\u{2981}";
    /// WebKit's password dot at 13px, measured in the app's capture (add-account-result): its
    /// diameter (from its ink, 23.5 px² a dot) and how far its centre is below the line's
    /// middle, scaled with the text size. Drawn as an antialiased circle where it falls, as
    /// WebKit draws it (a rounded quad would be put on whole pixels).
    const DOT: f32 = 5.5 / 13.;
    const DOT_DROP: f32 = 0.4 / 13.;

    /// What is laid out for `text`: a spot per character.
    pub fn masked(text: &str) -> String {
        BULLET.repeat(text.chars().count())
    }

    /// Where `offset` (in `text`) falls in what is laid out.
    pub fn shown_offset(text: &str, offset: usize) -> usize {
        text[..offset.min(text.len())].chars().count() * BULLET.len()
    }

    /// The offset in `text` of a place in what is laid out.
    pub fn text_offset(text: &str, shown: usize) -> usize {
        text.char_indices().nth(shown / BULLET.len()).map_or(text.len(), |(i, _)| i)
    }

    /// The dots of `count` characters laid out on a line whose text starts at `left` and whose
    /// middle is at `middle` (`x_for_index`: the x of an offset in what is laid out, from
    /// `left`), for text `size` high: centre and radius.
    pub fn dots(count: usize, x_for_index: impl Fn(usize) -> Pixels, left: Pixels, middle: Pixels, size: f32) -> Vec<(Point<Pixels>, Pixels)> {
        let y = middle + px(DOT_DROP * size);
        (0..count)
            .map(|i| {
                let centre = left + (x_for_index(i * BULLET.len()) + x_for_index((i + 1) * BULLET.len())) / 2.;
                (point(centre, y), px(DOT * size / 2.))
            })
            .collect()
    }

    /// Paints the dots, antialiased circles.
    pub fn paint(window: &mut Window, dots: &[(Point<Pixels>, Pixels)], color: Hsla) {
        for &(centre, radius) in dots {
            let points: Vec<_> = (0..32)
                .map(|k| {
                    let a = std::f32::consts::TAU * k as f32 / 32.;
                    centre + point(radius * a.cos(), radius * a.sin())
                })
                .collect();
            let mut path = gpui::PathBuilder::fill();
            path.add_polygon(&points, true);
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn offsets_go_through_the_spots_and_back() {
            // Characters of one, two and three bytes; each spot is three.
            let text = "pß你d";
            assert_eq!(BULLET.len(), 3);
            assert_eq!(masked(text), BULLET.repeat(4));
            let shown: Vec<usize> = [0, 1, 3, 6, 7].iter().map(|&o| shown_offset(text, o)).collect();
            assert_eq!(shown, [0, 3, 6, 9, 12]);
            for (offset, spot) in [(0, 0), (1, 3), (3, 6), (6, 9), (7, 12)] {
                assert_eq!(text_offset(text, spot), offset);
            }
            // Inside a spot: the character it stands for; past the end: the end.
            assert_eq!(text_offset(text, 7), 3);
            assert_eq!(text_offset(text, 40), text.len());
        }

        #[test]
        fn the_dots_sit_mid_spot_at_webkits_size() {
            // Spots 8.11 px apart at 13 px, as WebKit's.
            let dots = dots(3, |i| px(i as f32 / 3. * 8.11), px(10.), px(20.), 13.);
            let xs: Vec<f32> = dots.iter().map(|(c, _)| f32::from(c.x)).collect();
            assert!((xs[0] - (10. + 8.11 / 2.)).abs() < 1e-3 && (xs[2] - xs[1] - 8.11).abs() < 1e-3, "{xs:?}");
            assert!(dots.iter().all(|(c, r)| (f32::from(c.y) - 20.4).abs() < 1e-3 && (f32::from(*r) - 2.75).abs() < 1e-3));
        }
    }
}

/// What the field shows (its text or placeholder) and how.
fn shown(input: &TextInput) -> (String, Vec<TextRun>) {
    let mut style = input.style;
    let (text, color) = if input.content.is_empty() {
        if let Some(weight) = input.placeholder_weight {
            style.weight = weight;
        }
        (input.placeholder.to_string(), style.placeholder)
    } else if input.secret {
        (password::masked(&input.content), Rgba { a: 0., ..style.color })
    } else {
        (input.content.clone(), style.color)
    };
    let base = text_run(text.len(), &style, color);
    let marked = input.marked.clone().map(|m| input.shown_offset(m.start)..input.shown_offset(m.end));
    let runs: Vec<TextRun> = match marked.filter(|_| !input.content.is_empty()) {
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

impl Element for TextElement {
    type RequestLayoutState = Layout;
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, Layout) {
        let input = self.input.read(cx);
        let style = input.style;
        let (text, runs) = shown(input);
        // The line's height comes from the text element, so it stays exact (18.75px); a stated
        // height would be rounded to a device pixel.
        let mut text = div()
            .text_size(px(style.size))
            .line_height(px(style.line_height))
            .whitespace_nowrap()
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
        let input = self.input.read(cx);
        let style = input.style;
        let (text, runs) = shown(input);
        let line = window.text_system().shape_line(text.into(), px(style.size), &runs, None);
        // A Mac text field in a window that isn't active shows no caret and a grey selection.
        let focused = input.focus.is_focused(window) && window.is_window_active();
        let caret_x = if input.content.is_empty() { px(0.) } else { line.x_for_index(input.shown_offset(input.cursor())) };
        // Keep the caret inside the field.
        let mut scroll_x = input.scroll_x;
        let width = bounds.size.width;
        if caret_x - scroll_x > width - px(1.) {
            scroll_x = caret_x - width + px(1.);
        } else if caret_x < scroll_x {
            scroll_x = caret_x;
        }
        if line.width <= width {
            scroll_x = px(0.);
        }
        let left = bounds.left() - scroll_x;
        let (selection, caret) = if input.selected.is_empty() || input.content.is_empty() {
            let caret = (focused && input.caret_on).then(|| {
                fill(
                    Bounds::new(point(left + caret_x, bounds.top()), size(px(2.), bounds.size.height)),
                    gpui::Hsla::from(style.color),
                )
            });
            (None, caret)
        } else {
            let color = if focused { style.selection } else { style.selection_inactive };
            let sel = fill(
                Bounds::from_corners(
                    point(left + line.x_for_index(input.shown_offset(input.selected.start)), bounds.top()),
                    point(left + line.x_for_index(input.shown_offset(input.selected.end)), bounds.bottom()),
                ),
                gpui::Hsla::from(color),
            );
            (Some(sel), None)
        };
        let dots = if input.secret && !input.content.is_empty() {
            let middle = bounds.top() + bounds.size.height / 2.;
            password::dots(input.content.chars().count(), |i| line.x_for_index(i), left, middle, style.size)
        } else {
            Vec::new()
        };
        // The misspelt words' dots, as WebKit draws them under the text box.
        let mut spell = Vec::new();
        if crate::text_menu::checks().while_typing && !input.secret && !input.content.is_empty() {
            let text_top = bounds.top() + (px(style.line_height) - line.ascent - line.descent) / 2.;
            let dark = crate::spelling::dark_ink(style.color);
            for mark in &input.spelling.marks {
                let x = |offset: usize| left + line.x_for_index(offset.min(input.content.len()));
                let color = crate::spelling::color(mark.grammar, dark);
                for dot in crate::spelling::dots(x(mark.range.start), x(mark.range.end), text_top, line.ascent, style.size) {
                    spell.push((dot, color));
                }
            }
        }
        window.with_element_offset(point(-scroll_x, px(0.)), |window| layout.text.prepaint(window, cx));
        Prepaint { line, scroll_x, caret, selection, dots, dot_color: gpui::Hsla::from(style.color), spell }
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
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if let Some(sel) = prepaint.selection.take() {
                window.paint_quad(sel);
            }
            layout.text.paint(window, cx);
            crate::spelling::paint(window, &prepaint.spell);
            password::paint(window, &prepaint.dots, prepaint.dot_color);
            if let Some(caret) = prepaint.caret.take() {
                window.paint_quad(caret);
            }
        });
        let line = prepaint.line.clone();
        let scroll_x = prepaint.scroll_x;
        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll_x;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_selection();
        div()
            .w_full()
            .track_focus(&self.focus)
            .key_context("ComposeInput")
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|field, _: &crate::app::Copy, _, cx| field.copy_selection(cx)))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_secondary_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(TextElement { input: cx.entity() })
    }
}
