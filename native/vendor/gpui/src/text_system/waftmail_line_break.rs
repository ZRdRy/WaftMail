//! WAFTMAIL: where interface text wraps, as WebKit wraps the interface it has to match.
//!
//! Upstream GPUI wraps a shaped line at UAX #14 opportunities (ICU4X) and counts the white
//! space at the end of a line towards its width, so "… aún no se" in a 378px box went to
//! three lines where WebKit's has two: "… aún no" is 374.88px and fits, and the space after
//! it (3.79px) hangs past the edge, as CSS `white-space: normal` makes it. It also broke any
//! word too long for its line at the glyph that overflowed, which CSS does only under
//! `overflow-wrap: break-word` or `anywhere`.
//!
//! Here a line is filled as WebKit's inline layout fills it (`LineBuilder`,
//! `InlineContentBreaker`):
//! - soft wrap opportunities are WebKit's (`BreakablePositions`, then ICU: the system's on
//!   macOS, which WebKit uses), for the content language set with
//!   [`TextSystem::set_language`](crate::TextSystem::set_language), CSS `word-break` and
//!   `line-break: auto` (parley_engine's `webkit_soft_wrap_opportunities`, shared with the
//!   mail reader). Kinsoku, CJK and punctuation follow from them;
//! - widths are the shaped line's own glyph positions, kerning, letter spacing and
//!   `text-autospace` included, so a line wraps exactly where its drawn text overflows. An
//!   autospace gap goes with the text after it and is dropped at a line break, as WebKit's
//!   `trimmableTextSpacings` are: "Q a中" whose "Q a" just fits keeps "a" on the line, without the
//!   1.75px before "中";
//! - breakable spaces at the end of a line hang (unless `white-space: break-spaces`);
//! - content fits when it is no wider than the line plus 1/64px, WebKit's
//!   `LayoutUnit::epsilon()` allowance for the rounding between intrinsic widths and floats:
//!   "Hello world" (72.338px at 14px) stays on one line in a 72.328125px box, as in WebKit;
//! - a piece of text too wide for a line on its own stays whole and overflows
//!   (`overflow-wrap: normal`), or is broken where it overflows (`break-word`, `anywhere`;
//!   `InlineContentBreaker`'s `AtArbitraryPosition`, with `TextUtil::breakWord`'s search);
//! - under `word-break: break-all` a word that overflows is broken inside, before any character
//!   but punctuation (`AtArbitraryPositionWithinWords`): see [`break_all`].
//!
//! The rules are those of WebKit 625.1.21 (macOS 27) and later, on every system: an older
//! WebKit (macOS 26) breaks a line that fits nothing after its first character even before a
//! character that can't start a line, and breaks around curly and angle quotation marks
//! otherwise. Both were fixes in WebKit, so the newer behaviour is kept (an accepted
//! difference on older macOS; text_wrap_webkit.rs reports those cases apart).

use parking_lot::RwLock;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use unicode_segmentation::UnicodeSegmentation;

/// CSS `word-break`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum WordBreak {
    /// `normal`: words break only at their usual opportunities.
    #[default]
    Normal,
    /// `break-all`: letters of a word may be broken between (Tailwind `break-all`).
    BreakAll,
    /// `keep-all`: CJK text breaks only at spaces.
    KeepAll,
}

/// CSS `overflow-wrap`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum OverflowWrap {
    /// `normal`: a word too wide for its line overflows it.
    #[default]
    Normal,
    /// `break-word`: such a word is broken where it overflows (Tailwind `break-words`).
    BreakWord,
    /// `anywhere`: as `break-word`, and its pieces count for the min-content width.
    Anywhere,
}

/// WAFTMAIL: how a line of text wraps, as CSS decides it. The default is CSS's initial
/// `white-space: normal; word-break: normal; overflow-wrap: normal`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WrapOptions {
    /// CSS `word-break`.
    pub word_break: WordBreak,
    /// CSS `overflow-wrap`.
    pub overflow_wrap: OverflowWrap,
    /// CSS `white-space: break-spaces` (ProseMirror's editor): spaces at the end of a line take
    /// up room rather than hang.
    pub break_spaces: bool,
}

/// WebKit's `LayoutUnit::epsilon()`, which its line builder adds to the room a line has.
const FIT_TOLERANCE: f32 = 1.0 / 64.0;

static LANGUAGE: RwLock<Option<String>> = RwLock::new(None);

/// Sets the content language soft wrap opportunities are found for (see
/// [`TextSystem::set_language`](crate::TextSystem::set_language)). Process-wide: an app shows
/// one interface language.
pub(crate) fn set_text_language(language: Option<&str>) {
    let mut current = LANGUAGE.write();
    if current.as_deref() != language {
        *current = language.map(str::to_owned);
    }
}

/// The byte positions of `text`'s soft wrap opportunities, as WebKit finds them, neither 0 nor
/// `text.len()`. An opportunity after spaces is after them.
pub(crate) fn soft_wrap_opportunities(text: &str, word_break: WordBreak, out: &mut Vec<usize>) {
    // `word-break: break-all` adds no opportunity here: WebKit's `TextUtil::
    // findNextBreakablePosition` finds the `normal` ones for it, and `InlineContentBreaker`
    // breaks inside a word only when the word overflows (see [`break_all`]).
    let word_break = match word_break {
        WordBreak::Normal | WordBreak::BreakAll => parley_engine::WordBreak::Normal,
        WordBreak::KeepAll => parley_engine::WordBreak::KeepAll,
    };
    let language = LANGUAGE.read();
    parley_engine::webkit_soft_wrap_opportunities(text, language.as_deref(), word_break, out);
}

/// `BreakablePositions::isBreakableSpace`: the spaces that hang at the end of a line.
fn is_breakable_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{2028}' | '\u{2029}')
}

/// The end of `text[start..end]` without the breakable spaces it ends with.
fn without_hanging_spaces(text: &str, start: usize, end: usize) -> usize {
    let trimmed = text[start..end].trim_end_matches(is_breakable_space);
    start + trimmed.len()
}

/// Where each line after the first starts, for `text` laid out in one line whose cluster
/// starting at (or first after) byte `b` is at `x_at(b)` (the line's width at `text.len()`),
/// wrapped to `wrap_width` with the soft wrap `opportunities` (sorted byte positions).
/// A line ending before byte `b` ends at `x_end(b)`: `x_at(b)` less the autospace gap before
/// `b`, which a line break drops. At most `max_lines` lines.
pub(crate) fn line_starts(
    text: &str,
    x_at: impl Fn(usize) -> f32,
    x_end: impl Fn(usize) -> f32,
    opportunities: &[usize],
    wrap_width: f32,
    options: WrapOptions,
    max_lines: Option<usize>,
) -> SmallVec<[usize; 1]> {
    let len = text.len();
    let room = wrap_width + FIT_TOLERANCE;
    let kind = TextKind::of(text);
    let mut starts = SmallVec::new();
    let mut start = 0;
    let mut next = 0;
    loop {
        if max_lines.is_some_and(|max| starts.len() + 1 >= max) {
            return starts;
        }
        let x0 = x_at(start);
        while next < opportunities.len() && opportunities[next] <= start {
            next += 1;
        }
        // The furthest opportunity the line can end at with something on it, then the first
        // end that doesn't fit, and where the piece of text that doesn't fit starts.
        let mut fitting = None;
        let mut piece = start;
        let mut candidate = next;
        let overflowing = loop {
            let end = opportunities.get(candidate).copied().unwrap_or(len);
            let content_end = if options.break_spaces {
                end
            } else {
                without_hanging_spaces(text, start, end)
            };
            if x_end(content_end) - x0 <= room {
                if end >= len {
                    return starts;
                }
                if content_end > start {
                    fitting = Some(end);
                }
                piece = end;
                candidate += 1;
            } else {
                break end;
            }
        };
        let overflow = Overflow {
            text,
            kind: &kind,
            x_at: &x_at,
            x_end: &x_end,
            start: piece,
            word_end: if options.break_spaces {
                overflowing
            } else {
                without_hanging_spaces(text, piece, overflowing)
            },
            end: overflowing,
            room: x0 + room - x_at(piece),
            line_has_content: fitting.is_some(),
        };
        let line_end = match (options.word_break, fitting, options.overflow_wrap) {
            (WordBreak::BreakAll, ..) => break_all(&overflow),
            (_, Some(end), _) => end,
            // Too wide for a line of its own: it overflows.
            (_, None, OverflowWrap::Normal) => overflowing,
            (_, None, OverflowWrap::BreakWord | OverflowWrap::Anywhere) => {
                break_anywhere(&overflow)
            }
        };
        if line_end >= len {
            return starts;
        }
        starts.push(line_end);
        start = line_end;
    }
}

/// What a text is made of, for WebKit's arbitrary breaks.
struct TextKind {
    /// Latin-1 only: WebKit keeps it in an 8-bit string, and a broken word's first character
    /// then starts a line even before punctuation.
    eight_bit: bool,
    /// `FontCascade::characterRangeCodePath` is `Simple`: `breakWord` then searches code
    /// points (estimate, then bisection) rather than walking grapheme clusters.
    simple: bool,
}

impl TextKind {
    fn of(text: &str) -> Self {
        Self {
            eight_bit: text.chars().all(|c| (c as u32) <= 0xFF),
            simple: !text.chars().any(needs_complex_code_path),
        }
    }
}

/// `FontCascade::characterRangeCodePath`'s `Complex` characters (combining marks, scripts that
/// need shaping, emoji sequences).
fn needs_complex_code_path(c: char) -> bool {
    let c = c as u32;
    matches!(c,
        0x02E5..=0x02E9 | 0x0300..=0x036F | 0x0591..=0x05BD | 0x05BF..=0x05CF | 0x0600..=0x109F
        | 0x1100..=0x11FF | 0x135D..=0x135F | 0x1700..=0x18AF | 0x1900..=0x194F
        | 0x1980..=0x19DF | 0x1A00..=0x1CFF | 0x1DC0..=0x1DFF | 0x200D | 0x20D0..=0x20FF
        | 0x26F9 | 0x2CEF..=0x2CF1 | 0x302A..=0x302F | 0x3099..=0x309C | 0xA67C..=0xA67D
        | 0xA6F0..=0xA6F1 | 0xA800..=0xABFF | 0xD7B0..=0xD7FF | 0xFE00..=0xFE0F
        | 0xFE20..=0xFE2F | 0x10A00..=0x10A5F | 0x11000..=0x110CF | 0x11100..=0x111DF
        | 0x11200..=0x1124F | 0x112B0..=0x1137F | 0x11400..=0x114DF | 0x11580..=0x1165F
        | 0x11680..=0x116CF | 0x11700..=0x11CBF | 0x16B00..=0x16B8F | 0x1E900..=0x1E95F
        | 0x1F1E6..=0x1F1FF | 0x1F3FB..=0x1F3FF | 0xE0100..=0xE01EF)
}

/// `InlineContentBreaker`'s `canBreakBefore`: a broken word's pieces don't start with
/// punctuation (see parley_engine's `webkit_can_break_before`).
fn can_break_before(c: char) -> bool {
    parley_engine::webkit_can_break_before(c)
}

/// The piece of text that overflows its line, from `start` (a soft wrap opportunity or the
/// line's start) to `end` (the next), and the line it overflows.
struct Overflow<'a, X, E> {
    text: &'a str,
    kind: &'a TextKind,
    x_at: &'a X,
    x_end: &'a E,
    start: usize,
    /// `end` without its hanging spaces: the word WebKit's `InlineTextItem` holds.
    word_end: usize,
    end: usize,
    /// The room left on the line for the piece (WebKit's `availableWidth`).
    room: f32,
    /// The line has something before the piece (it ends at a soft wrap opportunity).
    line_has_content: bool,
}

impl<X: Fn(usize) -> f32, E: Fn(usize) -> f32> Overflow<'_, X, E> {
    /// The width of `from..to` on a line that ends at `to`.
    fn width(&self, from: usize, to: usize) -> f32 {
        (self.x_end)(to) - (self.x_at)(from)
    }

    fn char_at(&self, index: usize) -> char {
        self.text[index..].chars().next().unwrap_or('\0')
    }

    fn next_char(&self, index: usize) -> usize {
        index + self.char_at(index).len_utf8()
    }

    /// `TextUtil::breakWord`: the length of the piece's longest start that fits `room`, as
    /// WebKit searches for it (which may stop short of the longest).
    fn break_word(&self) -> usize {
        let (start, end) = (self.start, self.word_end);
        let room = self.room;
        let text_width = self.width(start, end);
        if text_width <= 0.0 || start >= end {
            return 0;
        }
        if !self.kind.simple {
            let mut fitting = 0;
            for (offset, grapheme) in self.text[start..end].grapheme_indices(true) {
                let boundary = offset + grapheme.len();
                if self.width(start, start + boundary) > room {
                    break;
                }
                fitting = boundary;
            }
            return fitting;
        }
        // Code point starts as (UTF-16 offset, byte offset) from `start`, then the end.
        let mut points: SmallVec<[(usize, usize); 64]> = SmallVec::new();
        let mut units = 0;
        for (offset, c) in self.text[start..end].char_indices() {
            points.push((units, offset));
            units += c.len_utf16();
        }
        points.push((units, end - start));
        let length = units;
        // `userPerceivedCharacterBoundaryAlignedIndex`: the code point an offset is in.
        let align = |unit: usize| points[points.partition_point(|p| p.0 <= unit) - 1].0;
        let byte = |unit: usize| points[points.partition_point(|p| p.0 < unit)].1;
        let next = |unit: usize| points[points.partition_point(|p| p.0 <= unit)].0;
        let width = |unit: usize| self.width(start, start + byte(unit));

        let average = text_width / length as f32;
        let candidate_end = align((room / average) as usize);
        if candidate_end > 0 && candidate_end < length {
            let candidate_width = width(candidate_end);
            if candidate_width == room {
                return byte(candidate_end);
            }
            if candidate_width > room {
                let adjusted = align(candidate_end - 1);
                if adjusted > 0 && width(adjusted) <= room {
                    return byte(adjusted);
                }
            } else {
                let adjusted = align(candidate_end + 1);
                if adjusted < length {
                    let adjusted_width = width(adjusted);
                    if adjusted_width > room {
                        return byte(candidate_end);
                    }
                    if adjusted_width == room {
                        return byte(adjusted);
                    }
                }
            }
        }
        let mut left = 0;
        let start_offset = (2.0 * room / average) as usize;
        let mut right = align(start_offset.min(length - 1));
        while left < right {
            let middle = align(left + (right - left) / 2);
            let end_of_middle = next(middle);
            let middle_width = width(end_of_middle);
            if middle_width < room {
                left = end_of_middle;
            } else if middle_width > room {
                right = middle;
            } else {
                right = end_of_middle;
                break;
            }
        }
        byte(right)
    }

    /// `firstCharacterBreakRespectingLineStartProhibitions`: after the first character, and
    /// (unless the text is 8-bit) after what can't start a line following it.
    fn first_character_break(&self) -> usize {
        let first = if self.kind.eight_bit || self.kind.simple {
            self.next_char(self.start)
        } else {
            self.start
                + self.text[self.start..self.word_end]
                    .graphemes(true)
                    .next()
                    .map_or(0, str::len)
        };
        if self.kind.eight_bit {
            return first;
        }
        let mut position = first;
        while position < self.word_end && !can_break_before(self.char_at(position)) {
            position = self.next_char(position);
        }
        position
    }

    /// Where the line ends when the piece is kept whole on a line of its own.
    fn kept(&self) -> usize {
        self.end
    }
}

/// `word-break: break-all` (`InlineContentBreaker`'s `AtArbitraryPositionWithinWords`): where
/// the line ends when `overflow` doesn't fit. Measured in WebKit: "a.b.c.d" breaks before a
/// letter, never before the "." (punctuation doesn't start the piece after a break), and a
/// word after a space breaks inside only where its longest fitting start ends before
/// something other than punctuation; otherwise it moves to the next line whole.
fn break_all<X: Fn(usize) -> f32, E: Fn(usize) -> f32>(overflow: &Overflow<'_, X, E>) -> usize {
    if overflow.word_end <= overflow.start {
        return overflow.kept();
    }
    // `midWordBreak`: the longest start that fits, back to before a character that can start a
    // line.
    if overflow.room > 0.0 {
        let length = overflow.break_word();
        if length > 0 && overflow.start + length < overflow.word_end {
            let mut right = overflow.start + length;
            while right > overflow.start && !can_break_before(overflow.char_at(right)) {
                right = overflow.text[..right]
                    .char_indices()
                    .next_back()
                    .map_or(overflow.start, |(index, _)| index);
            }
            if right > overflow.start {
                return right;
            }
        }
    }
    if overflow.line_has_content {
        return overflow.start;
    }
    if can_break_before(overflow.char_at(overflow.start)) {
        let first = overflow.first_character_break();
        return if first < overflow.word_end { first } else { overflow.kept() };
    }
    // Punctuation first: the first character that can start a line.
    let mut position = overflow.next_char(overflow.start);
    while position < overflow.word_end {
        if can_break_before(overflow.char_at(position)) {
            return position;
        }
        position = overflow.next_char(position);
    }
    overflow.kept()
}

/// `overflow-wrap: break-word` or `anywhere` on a line with no soft wrap opportunity before
/// `overflow` (`AtArbitraryPosition`): the longest start that fits as `breakWord` finds it, or
/// else the first character.
fn break_anywhere<X: Fn(usize) -> f32, E: Fn(usize) -> f32>(
    overflow: &Overflow<'_, X, E>,
) -> usize {
    if overflow.word_end <= overflow.start {
        return overflow.kept();
    }
    if overflow.room > 0.0 {
        let length = overflow.break_word();
        if length > 0 {
            return overflow.start + length;
        }
    }
    let first = overflow.first_character_break();
    if first < overflow.word_end { first } else { overflow.kept() }
}

/// The min-content width of `text` (the widest piece between soft wrap opportunities, its
/// hanging spaces left out; each grapheme cluster under `overflow-wrap: anywhere` or
/// `word-break: break-all`), for a
/// line whose clusters are at `x_at` and whose lines end at `x_end`, as in [`line_starts`].
pub(crate) fn min_content_width(
    text: &str,
    x_at: impl Fn(usize) -> f32,
    x_end: impl Fn(usize) -> f32,
    opportunities: &[usize],
    options: WrapOptions,
) -> f32 {
    let len = text.len();
    let mut widest = 0f32;
    let mut measure = |start: usize, end: usize| {
        let content_end = if options.break_spaces {
            end
        } else {
            without_hanging_spaces(text, start, end)
        };
        widest = widest.max(x_end(content_end) - x_at(start));
    };
    // `simplifiedMinimumIntrinsicWidthBreak`: each character on a line of its own.
    if options.overflow_wrap == OverflowWrap::Anywhere || options.word_break == WordBreak::BreakAll
    {
        let mut start = 0;
        for (offset, grapheme) in text.grapheme_indices(true) {
            measure(start, offset + grapheme.len());
            start = offset + grapheme.len();
        }
        return widest;
    }
    let mut start = 0;
    for &opportunity in opportunities.iter().chain(std::iter::once(&len)) {
        if opportunity > start {
            measure(start, opportunity);
            start = opportunity;
        }
    }
    widest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each character 10px wide, a space 4px.
    fn x_at(text: &str) -> impl Fn(usize) -> f32 + '_ {
        move |byte| {
            text[..byte.min(text.len())]
                .chars()
                .map(|c| if c == ' ' { 4.0 } else { 10.0 })
                .sum()
        }
    }

    fn opportunities(text: &str) -> Vec<usize> {
        let mut out = Vec::new();
        soft_wrap_opportunities(text, WordBreak::Normal, &mut out);
        out
    }

    fn wrap(text: &str, width: f32, options: WrapOptions) -> Vec<usize> {
        line_starts(text, x_at(text), x_at(text), &opportunities(text), width, options, None).to_vec()
    }

    #[test]
    fn trailing_spaces_hang() {
        // "ab cd" is 44px; "ab" 20px, "ab " 24px.
        assert_eq!(wrap("ab cd", 20.0, WrapOptions::default()), [3]);
        assert_eq!(wrap("ab cd ef", 44.0, WrapOptions::default()), [6]);
        // With `break-spaces` the space takes room, so "ab " needs 24px.
        let break_spaces = WrapOptions { break_spaces: true, ..Default::default() };
        assert_eq!(wrap("ab cd ef", 44.0, break_spaces), [3]);
    }

    #[test]
    fn fits_within_a_layout_unit() {
        assert!(wrap("ab cd", 44.0 - 1.0 / 128.0, WrapOptions::default()).is_empty());
        assert_eq!(wrap("ab cd", 44.0 - 1.0 / 32.0, WrapOptions::default()), [3]);
    }

    #[test]
    fn long_words_overflow_unless_allowed_to_break() {
        assert_eq!(wrap("abcdef gh", 30.0, WrapOptions::default()), [7]);
        assert!(wrap("abcdef", 30.0, WrapOptions::default()).is_empty());
        let break_word = WrapOptions { overflow_wrap: OverflowWrap::BreakWord, ..Default::default() };
        assert_eq!(wrap("abcdef gh", 30.0, break_word), [3, 7]);
        // A word after others moves to the next line before it is broken.
        assert_eq!(wrap("ab abcdef", 30.0, break_word), [3, 6]);
        // At least one cluster per line.
        assert_eq!(wrap("abc", 5.0, break_word), [1, 2]);
    }

    #[test]
    fn break_all_breaks_overflowing_words_before_letters() {
        let break_all = WrapOptions { word_break: WordBreak::BreakAll, ..Default::default() };
        // "cd" fits after "ab ", but "." can't start a line: "c" stays.
        assert_eq!(wrap("ab cd.ef", 50.0, break_all), [4]);
        // Nothing fits: the first character, in an 8-bit text even before punctuation.
        assert_eq!(wrap("a)bc", 5.0, break_all), [1, 2, 3]);
        // In a 16-bit one the punctuation stays with it.
        assert_eq!(wrap("a)bc\u{2019}", 5.0, break_all), [2, 3]);
        // A word after a space whose fitting start ends before punctuation moves down whole.
        assert_eq!(wrap("ab c.", 30.0, break_all), [3]);
        // No opportunity of its own between letters.
        assert_eq!(opportunities("abc def"), [4]);
    }

    #[test]
    fn min_content_is_the_widest_piece() {
        let text = "ab abcd e";
        let options = WrapOptions::default();
        assert_eq!(min_content_width(text, x_at(text), x_at(text), &opportunities(text), options), 40.0);
        let anywhere = WrapOptions { overflow_wrap: OverflowWrap::Anywhere, ..options };
        assert_eq!(
            min_content_width(text, x_at(text), x_at(text), &opportunities(text), anywhere),
            10.0
        );
    }

    /// "abcd", each letter 10px, with a 2px gap before "c" as `text-autospace` puts one between
    /// a letter and an ideograph.
    fn gapped_x_at(byte: usize) -> f32 {
        [0.0, 10.0, 22.0, 32.0, 42.0][byte.min(4)]
    }

    fn gapped_x_end(byte: usize) -> f32 {
        gapped_x_at(byte) - if byte == 2 { 2.0 } else { 0.0 }
    }

    #[test]
    fn autospace_gaps_drop_at_line_breaks() {
        let wrap = |opportunities: &[usize], width: f32, options: WrapOptions| {
            line_starts("abcd", gapped_x_at, gapped_x_end, opportunities, width, options, None)
                .to_vec()
        };
        // "ab" fits 20px without the gap after it, and "cd" starts its line without the one
        // before it.
        assert_eq!(wrap(&[2], 20.0, WrapOptions::default()), [2]);
        let break_all = WrapOptions { word_break: WordBreak::BreakAll, ..Default::default() };
        assert_eq!(wrap(&[2], 20.0, break_all), [2]);
        // Inside a line the gap takes room: "abc" is 32px.
        assert_eq!(wrap(&[2, 3], 31.0, WrapOptions::default()), [2]);
        assert_eq!(wrap(&[2, 3], 32.0, WrapOptions::default()), [3]);
        assert_eq!(
            min_content_width("abcd", gapped_x_at, gapped_x_end, &[2], WrapOptions::default()),
            20.0
        );
    }

    #[test]
    fn line_starts_respect_max_lines() {
        let text = "ab cd ef gh";
        let starts = line_starts(
            text,
            x_at(text),
            x_at(text),
            &opportunities(text),
            20.0,
            WrapOptions::default(),
            Some(2),
        );
        assert_eq!(starts.as_slice(), [3]);
    }
}
