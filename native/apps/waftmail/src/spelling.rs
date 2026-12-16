//! Spelling and substitutions in the native text fields, as WebKit does them in the desktop's
//! WKWebView on macOS.
//!
//! React leaves `spellcheck` on everywhere but the fields it marks `spellCheck={false}` (and
//! `MACHINE_TEXT`), and WebKit checks neither those nor password, email and URL inputs. In
//! the fields it checks, WebKit (read from a WKWebView with the system's settings):
//!
//! - Substitutes as you type, with the checks the menu's Substitutions ▸ has on (smart quotes,
//!   smart dashes and text replacement start as the system's Keyboard settings have them):
//!   once the caret moves into a new word, the paragraph up to the caret is checked and a
//!   substitution ending at the caret, or just before the character typed, is made (`say "`
//!   → `say “`, `a --` → `a —`, `omw ` → `On my way! `).
//! - Underlines misspelt words only while Spelling and Grammar ▸ Check Spelling While Typing
//!   is on, which it isn't at first (`WebContinuousSpellCheckingEnabled`, kept in the app's
//!   defaults as WebKit keeps it). A word is checked once it is done: when typing moves on to
//!   the next word, and when the selection leaves it (the caret goes elsewhere, the field
//!   loses the focus). Nothing is checked when the field is filled in or merely focused.
//!   Turning the check off takes every underline away.
//! - Offers the spelling checker's guesses, Ignore Spelling and Learn Spelling at the top of
//!   the menu of a misspelt word, whether or not it checks while typing.
//! - Never corrected a word by itself here: with Correct Spelling Automatically on, the
//!   system's checker gives no corrections for these fields (NSSpellChecker answers `teh` and
//!   `wrold` with no correction result), and WebKit only asks while checking spelling.
//!
//! The underline is WebKit's (TextBoxPainter, GraphicsContextCocoa): dots as wide as 0.13247
//! of the text size (clamped to 10…40px), spaced 9.457/13.247 of that, as many whole dots as
//! fit the word, centred under it, their top 0.11035 of the size below the text's rounded
//! ascent; red, 75% opaque in light, pink at 85% in dark (green for grammar).
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::ops::Range;

use gpui::{point, px, size, Bounds, Pixels, Rgba};

use crate::text_menu::Checks;

/// What a check found, as NSTextCheckingResult types it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Spelling,
    Grammar,
    Quote,
    Dash,
    Replacement,
    Correction,
}

impl Kind {
    /// The bit text_menu.m reads.
    pub const fn bit(self) -> u32 {
        match self {
            Kind::Spelling => 1,
            Kind::Grammar => 2,
            Kind::Quote => 4,
            Kind::Dash => 8,
            Kind::Replacement => 16,
            Kind::Correction => 32,
        }
    }

    fn from_letter(c: char) -> Option<Kind> {
        Some(match c {
            'S' => Kind::Spelling,
            'G' => Kind::Grammar,
            'Q' => Kind::Quote,
            'D' => Kind::Dash,
            'R' => Kind::Replacement,
            'C' => Kind::Correction,
            _ => return None,
        })
    }
}

/// One finding: where (byte offsets in the text checked) and what would replace it.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub kind: Kind,
    pub range: Range<usize>,
    pub replacement: String,
}

/// The checker: the text and the kinds (bits) to look for.
pub type Check<'a> = &'a dyn Fn(&str, u32) -> Vec<Found>;

/// What typing asks the checker for, from the menu's checks: spelling (and grammar, and
/// corrections) only while checking spelling as you type.
pub fn typing_kinds(checks: &Checks) -> u32 {
    let mut kinds = 0;
    if checks.while_typing {
        kinds |= Kind::Spelling.bit();
        if checks.grammar {
            kinds |= Kind::Grammar.bit();
        }
        if checks.autocorrect {
            kinds |= Kind::Correction.bit();
        }
    }
    if checks.quotes {
        kinds |= Kind::Quote.bit();
    }
    if checks.dashes {
        kinds |= Kind::Dash.bit();
    }
    if checks.replacement {
        kinds |= Kind::Replacement.bit();
    }
    kinds
}

/// A word underlined: spelling (red) or grammar (green).
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub range: Range<usize>,
    pub grammar: bool,
}

/// A field's underlines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub marks: Vec<Mark>,
}

/// The start of the segment (word, run of spaces, punctuation mark) that holds the character
/// before `at`: WebKit's `startOfWord(at, LeftWordIfOnBoundary)`.
fn word_start(text: &str, at: usize) -> usize {
    if at == 0 {
        return 0;
    }
    waftmail_rich_text::words::segments(text).into_iter().find(|s| s.start < at && at <= s.end).map_or(0, |s| s.start)
}

/// The words `range` touches, whole: a caret's word, or a selection's words.
pub fn words_over(text: &str, range: &Range<usize>) -> Range<usize> {
    let segments = waftmail_rich_text::words::segments(text);
    let start = segments.iter().find(|s| s.start <= range.start && range.start <= s.end && s.word_like).map_or(range.start, |s| s.start);
    let end = segments.iter().rev().find(|s| s.start <= range.end && range.end <= s.end && s.word_like).map_or(range.end, |s| s.end);
    start.min(range.start)..end.max(range.end)
}

/// The paragraph `at` is in (a field's line, a text area's paragraph).
fn paragraph_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

impl Marks {
    /// The text changed: `removed` (offsets before the change) became `inserted`. The marks
    /// whose word the change touches go, as WebKit drops a marker whose text changes (a space
    /// typed or deleted next to a word leaves it); later ones move with the text.
    pub fn edited(&mut self, removed: Range<usize>, inserted: &str) {
        let delta = inserted.len() as isize - removed.len() as isize;
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '\'' || c == '’');
        let (joins_left, joins_right) = (word(inserted.chars().next()), word(inserted.chars().next_back()));
        self.marks.retain_mut(|mark| {
            if mark.range.end < removed.start || (mark.range.end == removed.start && !joins_left) {
                return true;
            }
            if mark.range.start > removed.end || (mark.range.start == removed.end && !joins_right) {
                mark.range = (mark.range.start as isize + delta) as usize..(mark.range.end as isize + delta) as usize;
                return true;
            }
            false
        });
    }

    pub fn clear(&mut self) {
        self.marks.clear();
    }

    /// The marks over `range` go (Ignore Spelling, Learn Spelling, a guess chosen).
    pub fn remove(&mut self, range: &Range<usize>) {
        self.marks.retain(|m| m.range.end <= range.start || m.range.start >= range.end);
    }

    /// The words `range` covers are checked again: their marks go and what the checker finds
    /// misspelt (or ungrammatical, with `grammar`) in them is marked.
    pub fn check(&mut self, text: &str, range: Range<usize>, grammar: bool, check: Check) {
        let words = words_over(text, &range);
        if words.is_empty() {
            return;
        }
        self.remove(&words);
        let kinds = Kind::Spelling.bit() | if grammar { Kind::Grammar.bit() } else { 0 };
        let start = paragraph_start(text, words.start);
        let end = text[words.end..].find('\n').map_or(text.len(), |i| words.end + i);
        for found in check(&text[start..end], kinds) {
            let range = found.range.start + start..found.range.end + start;
            let inside = match found.kind {
                Kind::Spelling => range.start >= words.start && range.end <= words.end,
                Kind::Grammar => range.start < words.end && range.end > words.start,
                _ => false,
            };
            if inside && !range.is_empty() {
                self.add(Mark { range, grammar: found.kind == Kind::Grammar });
            }
        }
    }

    fn add(&mut self, mark: Mark) {
        if !self.marks.contains(&mark) {
            let at = self.marks.partition_point(|m| m.range.start < mark.range.start);
            self.marks.insert(at, mark);
        }
    }
}

/// After typing ended at `caret` (`typed` bytes just typed): WebKit's
/// `markMisspellingsAfterTyping`. When the caret has moved into a new word, the paragraph up to
/// the caret is checked: the word left behind is marked if it is misspelt (while checking
/// spelling as you type), and the substitution that ends at the caret, or just before the
/// character typed, comes back to be made (its range in the text, and its text).
pub fn after_typing(marks: &mut Marks, text: &str, caret: usize, typed: usize, kinds: u32, check: Check) -> Option<(Range<usize>, String)> {
    if typed == 0 || caret == 0 || kinds == 0 || caret > text.len() {
        return None;
    }
    let last = text[..caret].chars().next_back()?;
    let previous = caret - last.len_utf8();
    let (p1, p2) = (word_start(text, previous), word_start(text, caret));
    // The paragraph the typed character ends (a line break typed ends the one before it).
    let start = paragraph_start(text, previous);
    // Typing within a word checks nothing, but a paragraph's first character is checked (a
    // quote opening it becomes “ at once, as WebKit's does).
    if p1 == p2 && previous != start {
        return None;
    }
    let found = check(&text[start..caret], kinds);
    // The word typing left: the segment ending where the typed character starts.
    let left = word_start(text, previous)..previous;
    if kinds & Kind::Spelling.bit() != 0 && !left.is_empty() {
        marks.remove(&left);
        for f in &found {
            let range = f.range.start + start..f.range.end + start;
            let marked = match f.kind {
                Kind::Spelling => range.start >= left.start && range.end <= left.end,
                Kind::Grammar => range.start < left.end && range.end > left.start,
                _ => false,
            };
            if marked && !range.is_empty() {
                marks.add(Mark { range, grammar: f.kind == Kind::Grammar });
            }
        }
    }
    // A boundary typed after the word (a space, a punctuation mark) leaves it ambiguous where
    // the substitution should end: at the caret or before the boundary.
    let boundary = !(last.is_alphanumeric() || last == '\'' || last == '’');
    found
        .into_iter()
        .filter(|f| matches!(f.kind, Kind::Quote | Kind::Dash | Kind::Replacement | Kind::Correction))
        .map(|f| (f.range.start + start..f.range.end + start, f.replacement))
        .filter(|(range, _)| range.end == caret || (boundary && range.end == previous))
        .filter(|(range, replacement)| text.get(range.clone()) != Some(replacement.as_str()))
        .last()
}

/// The next misspelt word after `from`, wrapping round (Check Document Now).
pub fn next_misspelling(text: &str, from: usize, check: Check) -> Option<Range<usize>> {
    let found: Vec<Range<usize>> = check(text, Kind::Spelling.bit()).into_iter().filter(|f| f.kind == Kind::Spelling).map(|f| f.range).collect();
    found.iter().find(|r| r.start >= from).or_else(|| found.first()).cloned()
}

/// Reads text_menu.m's findings: `<kind letter>\t<start>\t<length>\t<replacement>` a line, the
/// offsets in UTF-16 units of `text`.
pub fn parse_found(text: &str, out: &str) -> Vec<Found> {
    let mut units = Vec::with_capacity(text.len() + 1);
    for (i, c) in text.char_indices() {
        for _ in 0..c.len_utf16() {
            units.push(i);
        }
    }
    units.push(text.len());
    let byte = |unit: usize| units.get(unit).copied().unwrap_or(text.len());
    out.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            let kind = Kind::from_letter(parts.next()?.chars().next()?)?;
            let start: usize = parts.next()?.parse().ok()?;
            let len: usize = parts.next()?.parse().ok()?;
            let replacement = parts.next().unwrap_or("").to_owned();
            Some(Found { kind, range: byte(start)..byte(start + len), replacement })
        })
        .collect()
}

/// Where WebKit draws a mark's dots for text `font_size` big from `x0` to `x1`, on a line
/// whose text box starts at `text_top` (its baseline less its ascent) with ascent `ascent`.
pub fn dots(x0: Pixels, x1: Pixels, text_top: Pixels, ascent: Pixels, font_size: f32) -> Vec<Bounds<Pixels>> {
    let s = font_size.clamp(10., 40.);
    let diameter = 0.13247 * s;
    let gap = diameter * 9.457 / 13.247;
    let width = f32::from(x1 - x0);
    if width <= 0. {
        return Vec::new();
    }
    let count = ((width + gap) / (diameter + gap)).floor() as usize;
    if count == 0 {
        return Vec::new();
    }
    let offset = (width - (diameter * count as f32 + gap * (count as f32 - 1.))) / 2.;
    let top = f32::from(text_top) + f32::from(ascent).round() + 0.11035 * s;
    (0..count)
        .map(|i| Bounds::new(point(x0 + px(offset + i as f32 * (diameter + gap)), px(top)), size(px(diameter), px(diameter))))
        .collect()
}

/// WebKit's colours (RenderThemeCocoa): spelling red, grammar green; the dark look's own.
pub fn color(grammar: bool, dark: bool) -> Rgba {
    let (r, g, b, a) = match (grammar, dark) {
        (false, false) => (255, 59, 48, 191),
        (false, true) => (255, 140, 140, 217),
        (true, false) => (25, 175, 50, 191),
        (true, true) => (50, 215, 75, 217),
    };
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: a as f32 / 255. }
}

/// Whether text drawn in `ink` is on a dark page (light ink).
pub fn dark_ink(ink: Rgba) -> bool {
    0.2126 * ink.r + 0.7152 * ink.g + 0.0722 * ink.b > 0.5
}

/// The dots as round quads.
pub fn paint(window: &mut gpui::Window, dots: &[(Bounds<Pixels>, Rgba)]) {
    for (bounds, color) in dots {
        window.paint_quad(gpui::fill(*bounds, *color).corner_radii(bounds.size.width / 2.));
    }
}

/// The checker for the fields of `window`, with its own spelling document (what Ignore
/// Spelling ignores), as WebKit keeps one per page.
pub fn checker(window: gpui::WindowId) -> impl Fn(&str, u32) -> Vec<Found> {
    move |text: &str, kinds: u32| {
        #[cfg(target_os = "macos")]
        {
            mac::check(text, kinds, mac::tag(window))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, text, kinds);
            Vec::new()
        }
    }
}

/// The guesses for `word` when it is misspelt (the text around it as the context), None when
/// it isn't: what the menu of a misspelt word starts with.
pub fn guesses(window: gpui::WindowId, word: &str, context: &str) -> Option<Vec<String>> {
    #[cfg(target_os = "macos")]
    {
        let tag = mac::tag(window);
        if word.trim().is_empty() || !mac::misspelled(word, tag) {
            return None;
        }
        Some(mac::guesses(word, context, tag))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, word, context);
        None
    }
}

/// Ignore Spelling: the word is left alone in this window's fields.
pub fn ignore(window: gpui::WindowId, word: &str) {
    #[cfg(target_os = "macos")]
    mac::ignore(word, mac::tag(window));
    #[cfg(not(target_os = "macos"))]
    let _ = (window, word);
}

/// Learn Spelling: the word goes into the user's dictionary.
pub fn learn(word: &str) {
    #[cfg(target_os = "macos")]
    mac::learn(word);
    #[cfg(not(target_os = "macos"))]
    let _ = word;
}

#[cfg(target_os = "macos")]
pub mod mac {
    //! text_menu.m's NSSpellChecker calls.
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ffi::{c_char, CStr, CString};

    unsafe extern "C" {
        fn waft_spell_tag() -> i64;
        fn waft_spell_check(text: *const c_char, kinds: u32, tag: i64) -> *mut c_char;
        fn waft_spell_misspelled(word: *const c_char, tag: i64) -> bool;
        fn waft_spell_guesses(word: *const c_char, context: *const c_char, tag: i64) -> *mut c_char;
        fn waft_spell_ignore(word: *const c_char, tag: i64);
        fn waft_spell_learn(word: *const c_char);
        fn waft_spell_default(key: *const c_char) -> i32;
        fn waft_spell_set_default(key: *const c_char, on: bool);
        fn waft_text_menu_free(text: *mut c_char);
    }

    thread_local! {
        static TAGS: RefCell<HashMap<gpui::WindowId, i64>> = RefCell::new(HashMap::new());
    }

    fn c(text: &str) -> CString {
        CString::new(text.replace('\0', "")).unwrap_or_default()
    }

    fn take(text: *mut c_char) -> String {
        if text.is_null() {
            return String::new();
        }
        // SAFETY: a string text_menu.m made with strdup, freed here once.
        let out = unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned();
        unsafe { waft_text_menu_free(text) };
        out
    }

    /// The window's spelling document tag.
    pub fn tag(window: gpui::WindowId) -> i64 {
        // SAFETY: no arguments.
        TAGS.with(|tags| *tags.borrow_mut().entry(window).or_insert_with(|| unsafe { waft_spell_tag() }))
    }

    pub fn check(text: &str, kinds: u32, tag: i64) -> Vec<super::Found> {
        if text.is_empty() || kinds == 0 {
            return Vec::new();
        }
        let s = c(text);
        // SAFETY: a C string for the call; the result is ours to free.
        let out = take(unsafe { waft_spell_check(s.as_ptr(), kinds, tag) });
        super::parse_found(text, &out)
    }

    pub fn misspelled(word: &str, tag: i64) -> bool {
        let s = c(word);
        // SAFETY: as in `check`.
        unsafe { waft_spell_misspelled(s.as_ptr(), tag) }
    }

    pub fn guesses(word: &str, context: &str, tag: i64) -> Vec<String> {
        let (w, ctx) = (c(word), c(context));
        // SAFETY: as in `check`.
        take(unsafe { waft_spell_guesses(w.as_ptr(), ctx.as_ptr(), tag) }).lines().map(str::to_owned).collect()
    }

    pub fn ignore(word: &str, tag: i64) {
        let s = c(word);
        // SAFETY: as in `check`.
        unsafe { waft_spell_ignore(s.as_ptr(), tag) }
    }

    pub fn learn(word: &str) {
        let s = c(word);
        // SAFETY: as in `check`.
        unsafe { waft_spell_learn(s.as_ptr()) }
    }

    /// A check as the app's defaults keep it (WebKit's keys): None when never set.
    pub fn stored(key: &str) -> Option<bool> {
        let s = c(key);
        // SAFETY: as in `check`.
        match unsafe { waft_spell_default(s.as_ptr()) } {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    pub fn store(key: &str, on: bool) {
        let s = c(key);
        // SAFETY: as in `check`.
        unsafe { waft_spell_set_default(s.as_ptr(), on) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A checker that finds what NSSpellChecker found for these texts (probed in a script):
    /// `wrold` misspelt, `"` and `'` quotes, `--` a dash, `omw` a replacement.
    fn fake(text: &str, kinds: u32) -> Vec<Found> {
        let mut out = Vec::new();
        let mut push = |kind: Kind, range: Range<usize>, replacement: &str| {
            if kinds & kind.bit() != 0 {
                out.push(Found { kind, range, replacement: replacement.into() });
            }
        };
        for (i, _) in text.match_indices("wrold") {
            push(Kind::Spelling, i..i + 5, "");
        }
        for (i, _) in text.match_indices("xyzzq") {
            push(Kind::Spelling, i..i + 5, "");
        }
        // A quote after a space (or at the start) opens, else it closes.
        for (i, c) in text.char_indices() {
            let after_space = text[..i].chars().next_back().is_none_or(char::is_whitespace);
            match c {
                '"' => push(Kind::Quote, i..i + 1, if after_space { "“" } else { "”" }),
                '\'' => push(Kind::Quote, i..i + 1, if after_space { "‘" } else { "’" }),
                _ => {}
            }
        }
        for (i, _) in text.match_indices("--") {
            push(Kind::Dash, i..i + 2, "—");
        }
        for (i, _) in text.match_indices("omw") {
            push(Kind::Replacement, i..i + 3, "On my way!");
        }
        out
    }

    /// Types `typed` a character at a time, making the substitutions WebKit makes.
    fn type_out(typed: &str, kinds: u32) -> (String, Marks) {
        let mut text = String::new();
        let mut marks = Marks::default();
        for c in typed.chars() {
            let at = text.len();
            text.push(c);
            marks.edited(at..at, c.encode_utf8(&mut [0; 4]));
            let caret = text.len();
            if let Some((range, with)) = after_typing(&mut marks, &text, caret, c.len_utf8(), kinds, &fake) {
                marks.edited(range.clone(), &with);
                text.replace_range(range, &with);
            }
        }
        (text, marks)
    }

    fn substitutions() -> u32 {
        Kind::Quote.bit() | Kind::Dash.bit() | Kind::Replacement.bit()
    }

    #[test]
    fn typing_substitutes_as_webkit_did_in_the_probe() {
        // WebKit's field after typing `say "hi" a -- it's x--y omw ` key by key.
        let (text, marks) = type_out("say \"hi\" a -- it's x--y omw ", substitutions());
        assert_eq!(text, "say “hi” a — it’s x—y On my way! ");
        assert!(marks.marks.is_empty());
        // A quote opening the text, as WebKit's body did with `"so" `.
        assert_eq!(type_out("\"so\" wrold ", substitutions()).0, "“so” wrold ");
        // Without the checks, as typed.
        assert_eq!(type_out("say \"hi\" -- omw ", 0).0, "say \"hi\" -- omw ");
    }

    #[test]
    fn only_finished_words_are_marked_while_typing() {
        let kinds = substitutions() | Kind::Spelling.bit();
        let (text, marks) = type_out("wrold xyzzq wrold", kinds);
        assert_eq!(text, "wrold xyzzq wrold");
        assert_eq!(marks.marks, vec![Mark { range: 0..5, grammar: false }, Mark { range: 6..11, grammar: false }]);
        // Checking spelling off: nothing marked.
        assert!(type_out("wrold xyzzq ", substitutions()).1.marks.is_empty());
    }

    #[test]
    fn leaving_a_word_checks_it_and_edits_move_or_drop_marks() {
        let text = "helo wrold xyzzq";
        let mut marks = Marks::default();
        // The caret in "xyzzq" leaves it.
        marks.check(text, 13..13, false, &fake);
        assert_eq!(marks.marks, vec![Mark { range: 11..16, grammar: false }]);
        // A selection of everything leaves every word checked.
        marks.check(text, 0..text.len(), false, &fake);
        assert_eq!(marks.marks.iter().map(|m| m.range.clone()).collect::<Vec<_>>(), vec![5..10, 11..16]);
        // Typing at the start moves them; typing in a marked word drops its mark.
        marks.edited(0..0, "xx");
        assert_eq!(marks.marks.iter().map(|m| m.range.clone()).collect::<Vec<_>>(), vec![7..12, 13..18]);
        marks.edited(9..9, "a");
        // A space typed after a marked word, or deleted after it, leaves the mark.
        marks.edited(19..19, " ");
        marks.edited(19..20, "");
        assert_eq!(marks.marks.iter().map(|m| m.range.clone()).collect::<Vec<_>>(), vec![14..19]);
        assert_eq!(words_over("helo wrold", &(7..7)), 5..10);
        assert_eq!(words_over("helo wrold", &(4..6)), 0..10);
    }

    #[test]
    fn utf16_offsets_come_back_as_bytes() {
        let text = "“hi” wrold";
        let found = parse_found(text, "S\t5\t5\t\nQ\t0\t1\t\"\n");
        assert_eq!(found[0].range, text.find("wrold").unwrap()..text.len());
        assert_eq!(found[1], Found { kind: Kind::Quote, range: 0..3, replacement: "\"".into() });
    }

    #[test]
    fn dots_fit_and_sit_where_webkit_draws_them() {
        // WebKit at 13px under "xyzzq" (37px wide, text box top 6.34375, ascent 12.5625): 12
        // dots of 1.722px from x 0.6 in, their centres 2.733px below the baseline.
        let dots = dots(px(0.), px(37.), px(6.34375), px(12.5625), 13.);
        assert_eq!(dots.len(), 12);
        let d = f32::from(dots[0].size.width);
        assert!((d - 1.72211).abs() < 1e-4);
        let centre = f32::from(dots[0].origin.y) + d / 2. - (6.34375 + 12.5625);
        assert!((centre - 2.733).abs() < 0.01, "{centre}");
        let first = f32::from(dots[0].origin.x);
        let last = f32::from(dots[11].origin.x + dots[11].size.width);
        assert!((first - (37. - last)).abs() < 1e-3, "centred: {first} {last}");
        // 40px: 10 dots under "wrold" (94px wide), as WebKit drew them.
        assert_eq!(super::dots(px(0.), px(94.), px(0.), px(38.672), 40.).len(), 10);
        // Sizes clamp to 10…40.
        assert_eq!(super::dots(px(0.), px(20.), px(0.), px(8.), 9.)[0].size.width, px(1.3247));
    }

    #[test]
    fn webkits_marker_colours() {
        let red = color(false, false);
        assert_eq!((red.r * 255., red.g * 255., red.b * 255., (red.a * 255.).round()), (255., 59., 48., 191.));
        assert_eq!((color(false, true).a * 255.).round(), 217.);
        assert!(dark_ink(Rgba { r: 0.93, g: 0.93, b: 0.95, a: 1. }) && !dark_ink(Rgba { r: 0.1, g: 0.1, b: 0.1, a: 1. }));
    }

    #[test]
    fn typing_kinds_follow_the_menus_checks() {
        let mut checks = Checks::default();
        assert_eq!(typing_kinds(&checks), Kind::Quote.bit() | Kind::Dash.bit() | Kind::Replacement.bit());
        checks.while_typing = true;
        assert_eq!(typing_kinds(&checks) & 0b111, Kind::Spelling.bit() | Kind::Grammar.bit() | Kind::Quote.bit());
        checks.quotes = false;
        assert_eq!(typing_kinds(&checks) & Kind::Quote.bit(), 0);
    }

    #[test]
    fn check_document_now_finds_the_next_misspelling_round_the_end() {
        assert_eq!(next_misspelling("wrold ok xyzzq", 3, &fake), Some(9..14));
        assert_eq!(next_misspelling("wrold ok xyzzq", 12, &fake), Some(0..5));
        assert_eq!(next_misspelling("all fine", 0, &fake), None);
    }
}
