//! Text that can be selected and copied, as the app's `waftmail-selectable` text is in WebKit
//! (`user-select: text` in a window that is otherwise `user-select: none`): a drag selects, a
//! double click a word, a triple click the whole text, Shift extends, and ⌘C copies (the
//! window's Copy asks [`SelectableText::selected`]). The selection is drawn in the system's
//! highlight colour while its owner has focus and in the inactive grey otherwise, and the
//! pointer is the I-beam over it.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, ElementId, FocusHandle, HighlightStyle, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, SharedString, Stateful, Div, StyledText, TextLayout, Window,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::Theme;

/// One selectable text and its selection (byte offsets; `anchor` where the drag began).
#[derive(Default)]
pub(crate) struct SelectableText {
    text: SharedString,
    anchor: usize,
    head: usize,
    dragging: bool,
    /// What a drag extends by: characters, words (double click) or everything (triple).
    unit: Unit,
    /// The word a double click took, which a drag keeps.
    origin: Range<usize>,
    layout: Option<TextLayout>,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Unit {
    #[default]
    Char,
    Word,
    All,
}

pub(crate) type Selectable = Rc<RefCell<SelectableText>>;

pub(crate) fn selectable() -> Selectable {
    Rc::new(RefCell::new(SelectableText::default()))
}

impl SelectableText {
    /// The text shown; a different text ends the selection.
    pub fn set_text(&mut self, text: impl Into<SharedString>) {
        let text = text.into();
        if text != self.text {
            self.text = text;
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        self.anchor = 0;
        self.head = 0;
        self.dragging = false;
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    /// The selected text, if any.
    pub fn selected(&self) -> Option<String> {
        let range = self.range();
        (!range.is_empty()).then(|| self.text[range].to_owned())
    }

    /// Selects `range` (byte offsets, kept on character boundaries).
    pub fn select(&mut self, range: Range<usize>) {
        let end = floor_boundary(&self.text, range.end.min(self.text.len()));
        self.anchor = floor_boundary(&self.text, range.start.min(end));
        self.head = end;
    }

    /// The character boundary nearest `position`, or the text's end below it.
    fn offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let bounds = layout.bounds();
        if bounds.size.width <= px(0.) {
            return None;
        }
        Some(match layout.index_for_position(position) {
            Err(ix) => floor_boundary(&self.text, ix.min(self.text.len())),
            Ok(ix) => {
                let ix = floor_boundary(&self.text, ix.min(self.text.len()));
                let next = self.text[ix..].chars().next().map_or(ix, |c| ix + c.len_utf8());
                match (layout.position_for_index(ix), layout.position_for_index(next)) {
                    (Some(a), Some(b)) if (a.y - b.y).abs() < px(1.) && position.x > (a.x + b.x) / 2. => next,
                    _ => ix,
                }
            }
        })
    }

    fn word_at(&self, offset: usize) -> Range<usize> {
        let mut found = offset..offset;
        for (start, word) in self.text.split_word_bound_indices() {
            let end = start + word.len();
            if start <= offset && offset < end {
                found = start..end;
                break;
            }
            if end == offset && end == self.text.len() {
                found = start..end;
            }
        }
        found
    }

    fn press(&mut self, offset: usize, clicks: usize, shift: bool) {
        self.dragging = true;
        if shift && clicks == 1 {
            self.head = offset;
            return;
        }
        match clicks {
            0 | 1 => {
                self.unit = Unit::Char;
                self.anchor = offset;
                self.head = offset;
            }
            2 => {
                self.unit = Unit::Word;
                let word = self.word_at(offset);
                self.anchor = word.start;
                self.head = word.end;
                self.origin = word;
            }
            _ => {
                self.unit = Unit::All;
                self.anchor = 0;
                self.head = self.text.len();
            }
        }
    }

    fn drag(&mut self, offset: usize) {
        match self.unit {
            Unit::Char => self.head = offset,
            Unit::Word => {
                let word = self.word_at(offset);
                if word.start < self.origin.start {
                    self.anchor = self.origin.end;
                    self.head = word.start;
                } else {
                    self.anchor = self.origin.start;
                    self.head = word.end.max(self.origin.end);
                }
            }
            Unit::All => {}
        }
    }
}

fn floor_boundary(text: &str, mut ix: usize) -> usize {
    while ix > 0 && !text.is_char_boundary(ix) {
        ix -= 1;
    }
    ix
}

/// WebKit's selection colours on macOS: the accent highlight, and grey while the window or
/// the text's owner doesn't have focus.
pub(crate) fn selection_colors(t: &Theme) -> (Hsla, Hsla) {
    if t.dark {
        (gpui::rgb(0x3f638b).into(), gpui::rgb(0x464646).into())
    } else {
        (gpui::rgb(0xb3d7ff).into(), gpui::rgb(0xdcdcdc).into())
    }
}

/// `text` in `state`, selectable. `focus` is what a press on it focuses (the panel or dialog
/// it is in), and whose focus draws the selection as active. Size, colour and line height
/// come from the parent.
pub(crate) fn selectable_text(
    id: impl Into<ElementId>,
    state: &Selectable,
    text: impl Into<SharedString>,
    focus: &FocusHandle,
    t: &Theme,
    window: &Window,
) -> Stateful<Div> {
    selectable_text_drawn(id, state, text, focus, t, focus.is_focused(window) && window.is_window_active())
}

/// The same where the window isn't at hand while drawing: `active` is whether `focus` has the
/// focus in an active window, as its owner read it for this frame.
pub(crate) fn selectable_text_drawn(
    id: impl Into<ElementId>,
    state: &Selectable,
    text: impl Into<SharedString>,
    focus: &FocusHandle,
    t: &Theme,
    is_active: bool,
) -> Stateful<Div> {
    let text = text.into();
    let (active, inactive) = selection_colors(t);
    let mut st = state.borrow_mut();
    st.set_text(text.clone());
    let range = st.range();
    let color = if is_active { active } else { inactive };
    let styled = if range.is_empty() {
        StyledText::new(text)
    } else {
        StyledText::new(text).with_highlights([(range, HighlightStyle { background_color: Some(color), ..Default::default() })])
    };
    st.layout = Some(styled.layout().clone());
    drop(st);

    let down = state.clone();
    let moved = state.clone();
    let up = state.clone();
    let focus = focus.clone();
    div()
        .id(id)
        .cursor_text()
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
            let mut st = down.borrow_mut();
            if let Some(offset) = st.offset_at(e.position) {
                st.press(offset, e.click_count, e.modifiers.shift);
                window.focus(&focus, cx);
                window.refresh();
            }
        })
        .on_mouse_move(move |e: &MouseMoveEvent, window, _| {
            let mut st = moved.borrow_mut();
            if !st.dragging {
                return;
            }
            if e.pressed_button != Some(MouseButton::Left) {
                st.dragging = false;
                return;
            }
            if let Some(offset) = st.offset_at(e.position) {
                st.drag(offset);
                window.refresh();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _, _| up.borrow_mut().dragging = false)
        .on_mouse_up_out(MouseButton::Left, {
            let state = state.clone();
            move |_: &MouseUpEvent, _, _| state.borrow_mut().dragging = false
        })
        .child(styled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> SelectableText {
        let mut t = SelectableText::default();
        t.set_text(s.to_owned());
        t
    }

    #[test]
    fn a_double_click_takes_the_word_and_a_drag_extends_by_words() {
        let mut t = text("Hello brave new world");
        t.press(8, 2, false);
        assert_eq!(t.selected().as_deref(), Some("brave"));
        t.drag(13);
        assert_eq!(t.selected().as_deref(), Some("brave new"));
        t.drag(1);
        assert_eq!(t.selected().as_deref(), Some("Hello brave"));
    }

    #[test]
    fn a_triple_click_takes_everything_and_shift_extends() {
        let mut t = text("第一行\n第二行");
        t.press(3, 3, false);
        assert_eq!(t.selected().as_deref(), Some("第一行\n第二行"));
        t.press(0, 1, false);
        assert_eq!(t.selected(), None);
        t.press(9, 1, true);
        assert_eq!(t.selected().as_deref(), Some("第一行"));
    }

    #[test]
    fn new_text_ends_the_selection_and_ranges_stay_on_characters() {
        let mut t = text("翻译结果");
        t.select(4..7);
        assert_eq!(t.selected().as_deref(), Some("译"));
        t.set_text("别的");
        assert_eq!(t.selected(), None);
    }
}
