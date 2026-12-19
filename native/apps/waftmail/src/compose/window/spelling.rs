//! Spelling in the compose body, as WebKit checks TipTap's contenteditable (which keeps the
//! default `spellcheck`): the same checks as the window's text fields (spelling.rs), over the
//! body as the platform's text input sees it (`RichTextEditor::input_text`, blocks on lines of
//! their own). Typing past a word checks it and applies the substitutions the menu's ticks
//! allow; a selection leaving words checks them; edits carry the underlines along or drop
//! the ones they touch; the editor draws them with WebKit's dots.

use std::ops::Range;
use std::rc::Rc;

use gpui::{Context, Window, WindowId};
use waftmail_rich_text::{SpellPainter, SpellRun};

use super::ComposeWindow;
use crate::spelling::{self, Marks};

/// The body's underlines and what they were last measured against.
#[derive(Default)]
pub(super) struct BodySpelling {
    marks: Marks,
    /// The body's text and selection (byte offsets) when last seen.
    text: String,
    selection: Range<usize>,
    /// `text_menu::typing_flips` when the underlines were last kept.
    flips: u64,
}

/// The one replaced stretch that turns `old` into `new`: (removed range in `old`, inserted
/// text), from their common start and end.
fn edit_between<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    let prefix = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let mut prefix = prefix;
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let room = old.len().min(new.len()) - prefix;
    let mut suffix = old.bytes().rev().zip(new.bytes().rev()).take(room).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    (prefix..old.len() - suffix, &new[prefix..new.len() - suffix])
}

impl BodySpelling {

    fn check_words(&mut self, range: Range<usize>, window_id: WindowId) {
        let checks = crate::text_menu::checks();
        if !checks.while_typing || range.end > self.text.len() {
            return;
        }
        let check = spelling::checker(window_id);
        self.marks.check(&self.text, range, checks.grammar, &check);
    }
}

impl ComposeWindow {
    /// The subject field, for the spelling e2e demo.
    #[allow(dead_code)]
    pub(crate) fn subject_input(&self) -> gpui::Entity<crate::compose::input::TextInput> {
        self.subject.clone()
    }

    /// The body's underlined stretches (byte offsets in its text), for the spelling e2e demo.
    #[allow(dead_code)]
    pub(crate) fn body_spelling_marked(&self) -> Vec<Range<usize>> {
        self.body_spelling.marks.marks.iter().map(|m| m.range.clone()).collect()
    }

    /// After the body changed or its selection moved: the underlines follow the edit, typing
    /// is checked (a substitution goes in as an edit of its own) and a selection leaving words
    /// checks them. Then the editor gets the underlines to draw.
    /// Returns the text typed since the last time, for what else reads the typing (`slash`).
    pub(super) fn body_spelling_update(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let window_id = window.window_handle().window_id();
        let (text, selection, typed) = self.editor.update(cx, |editor, _| {
            let (text, selection) = editor.input_text();
            (text, selection, editor.take_typed())
        });
        let just_typed = typed.clone();
        let state = &mut self.body_spelling;
        let edited = text != state.text;
        if edited {
            let (removed, inserted) = edit_between(&state.text, &text);
            state.marks.edited(removed, inserted);
            state.text = text;
        }
        let checks = crate::text_menu::checks();
        // Turning Check Spelling While Typing off removes the underlines; turning it on
        // marks nothing until a word is left.
        let flips = crate::text_menu::typing_flips();
        if !checks.while_typing || state.flips != flips {
            state.marks.clear();
            state.flips = flips;
        }
        let mut substitution = None;
        match typed {
            Some(typed) if selection.is_empty() && typed.len() <= selection.end => {
                let check = spelling::checker(window_id);
                let kinds = spelling::typing_kinds(&checks);
                substitution = spelling::after_typing(&mut state.marks, &state.text, selection.end, typed.len(), kinds, &check);
            }
            // An edit isn't the selection leaving a word (as in the text fields).
            _ if !edited && selection != state.selection && state.selection.end <= state.text.len() => {
                let old = state.selection.clone();
                if spelling::words_over(&state.text, &old) != spelling::words_over(&state.text, &selection) {
                    state.check_words(old, window_id);
                }
            }
            _ => {}
        }
        state.selection = selection;
        if let Some((range, with)) = substitution {
            // The editor's change comes back here and moves the underlines along.
            self.editor.update(cx, |editor, cx| editor.replace_input_range(range, &with, window, cx));
        }
        self.body_spelling_show(cx);
        just_typed
    }

    /// Leaving the body checks the words the selection is in.
    pub(super) fn body_spelling_blurred(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let window_id = window.window_handle().window_id();
        let state = &mut self.body_spelling;
        let selection = state.selection.clone();
        state.check_words(selection, window_id);
        self.body_spelling_show(cx);
    }

    /// Ignore Spelling or Learn Spelling took `range`'s word off the list: its underline goes.
    pub(super) fn body_spelling_forget(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.body_spelling.marks.remove(&range);
        self.body_spelling_show(cx);
    }

    /// Check Document Now: the next misspelt word after the selection (round the end) is
    /// selected and underlined, as WebKit's `advanceToNextMisspelling` does.
    pub(super) fn body_check_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let window_id = window.window_handle().window_id();
        let (text, selection) = self.editor.update(cx, |editor, _| editor.input_text());
        let check = spelling::checker(window_id);
        let Some(found) = spelling::next_misspelling(&text, selection.end, &check) else { return };
        let state = &mut self.body_spelling;
        state.text = text;
        state.marks.check(&state.text, found.clone(), false, &check);
        self.editor.update(cx, |editor, cx| editor.select_input_range(found, window, cx));
        self.body_spelling_show(cx);
    }

    fn body_spelling_show(&mut self, cx: &mut Context<Self>) {
        let dark = self.dark;
        let flips = self.body_spelling.flips;
        let marks: Vec<(Range<usize>, bool)> = self.body_spelling.marks.marks.iter().map(|m| (m.range.clone(), m.grammar)).collect();
        let painter: Option<SpellPainter> = crate::text_menu::checks().while_typing.then(|| {
            Rc::new(move |window: &mut Window, run: SpellRun| {
                // A flip of Check Spelling While Typing since: these underlines are gone.
                if crate::text_menu::typing_flips() != flips || !crate::text_menu::checks().while_typing {
                    return;
                }
                let color = spelling::color(run.grammar, dark);
                let dots: Vec<_> =
                    spelling::dots(run.x0, run.x1, run.text_top, run.ascent, f32::from(run.font_size)).into_iter().map(|d| (d, color)).collect();
                spelling::paint(window, &dots);
            }) as SpellPainter
        });
        self.editor.update(cx, |editor, cx| editor.set_spelling(&marks, painter, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::edit_between;

    #[test]
    fn an_edit_is_the_stretch_between_the_common_ends() {
        assert_eq!(edit_between("hello world", "hello, world"), (5..5, ","));
        assert_eq!(edit_between("hello world", "hello"), (5..11, ""));
        assert_eq!(edit_between("teh cat", "the cat"), (1..3, "he"));
        assert_eq!(edit_between("aaa", "aaaa"), (3..3, "a"));
        assert_eq!(edit_between("", "x"), (0..0, "x"));
        // Never inside a character.
        assert_eq!(edit_between("a“b", "a”b"), (1..4, "”"));
    }
}
