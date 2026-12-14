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
//!   `text-autospace` included, so a line wraps exactly where its drawn text overflows;
//! - breakable spaces at the end of a line hang (unless `white-space: break-spaces`);
//! - content fits when it is no wider than the line plus 1/64px, WebKit's
//!   `LayoutUnit::epsilon()` allowance for the rounding between intrinsic widths and floats:
//!   "Hello world" (72.338px at 14px) stays on one line in a 72.328125px box, as in WebKit;
//! - a piece of text too wide for a line on its own stays whole and overflows
//!   (`overflow-wrap: normal`), or is broken between grapheme clusters where it overflows
//!   (`break-word`, `anywhere`).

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
    let break_all = word_break == WordBreak::BreakAll;
    let word_break = match word_break {
        WordBreak::Normal => parley_engine::WordBreak::Normal,
        WordBreak::BreakAll => parley_engine::WordBreak::BreakAll,
        WordBreak::KeepAll => parley_engine::WordBreak::KeepAll,
    };
    let language = LANGUAGE.read();
    parley_engine::webkit_soft_wrap_opportunities(text, language.as_deref(), word_break, out);
    drop(language);
    // `word-break: break-all`: WebKit splits a run of text that overflows its line at any
    // grapheme cluster (`InlineContentBreaker`'s `WordBreakRule::AtArbitraryPosition`), between
    // two letters, two digits, before "-" or after ".", where `BreakablePositions` (above) has
    // no opportunity; only spaces stay where they are. Every cluster boundary inside a word is
    // an opportunity, so a line is filled up to where it overflows.
    if break_all {
        let mut after_space = true;
        for (index, grapheme) in text.grapheme_indices(true) {
            let space = grapheme.starts_with(is_breakable_space);
            if !after_space && !space {
                out.push(index);
            }
            after_space = grapheme.ends_with(is_breakable_space);
        }
        out.sort_unstable();
        out.dedup();
    }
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
/// At most `max_lines` lines.
pub(crate) fn line_starts(
    text: &str,
    x_at: impl Fn(usize) -> f32,
    opportunities: &[usize],
    wrap_width: f32,
    options: WrapOptions,
    max_lines: Option<usize>,
) -> SmallVec<[usize; 1]> {
    let len = text.len();
    let room = wrap_width + FIT_TOLERANCE;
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
        // end that doesn't fit.
        let mut fitting = None;
        let mut candidate = next;
        let overflowing = loop {
            let end = opportunities.get(candidate).copied().unwrap_or(len);
            let content_end = if options.break_spaces {
                end
            } else {
                without_hanging_spaces(text, start, end)
            };
            if x_at(content_end) - x0 <= room {
                if end >= len {
                    return starts;
                }
                if content_end > start {
                    fitting = Some(end);
                }
                candidate += 1;
            } else {
                break end;
            }
        };
        let line_end = match (fitting, options.overflow_wrap) {
            (Some(end), _) => end,
            // Too wide for a line of its own: it overflows.
            (None, OverflowWrap::Normal) => overflowing,
            (None, OverflowWrap::BreakWord | OverflowWrap::Anywhere) => {
                emergency_break(text, &x_at, start, overflowing, x0 + room)
            }
        };
        if line_end >= len {
            return starts;
        }
        starts.push(line_end);
        start = line_end;
    }
}

/// `overflow-wrap: break-word`: the last grapheme boundary in `start..end` up to which the
/// text fits in `limit`, after at least one grapheme cluster.
fn emergency_break(
    text: &str,
    x_at: &impl Fn(usize) -> f32,
    start: usize,
    end: usize,
    limit: f32,
) -> usize {
    let mut graphemes = text[start..end]
        .grapheme_indices(true)
        .map(|(offset, grapheme)| start + offset + grapheme.len());
    let mut fitting = graphemes.next().unwrap_or(end);
    for boundary in graphemes {
        if x_at(boundary) > limit {
            break;
        }
        fitting = boundary;
    }
    fitting
}

/// The min-content width of `text` (the widest piece between soft wrap opportunities, its
/// hanging spaces left out; each grapheme cluster under `overflow-wrap: anywhere`), for a
/// line whose clusters are at `x_at` as in [`line_starts`].
pub(crate) fn min_content_width(
    text: &str,
    x_at: impl Fn(usize) -> f32,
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
        widest = widest.max(x_at(content_end) - x_at(start));
    };
    if options.overflow_wrap == OverflowWrap::Anywhere {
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
        line_starts(text, x_at(text), &opportunities(text), width, options, None).to_vec()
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
    fn min_content_is_the_widest_piece() {
        let text = "ab abcd e";
        let options = WrapOptions::default();
        assert_eq!(min_content_width(text, x_at(text), &opportunities(text), options), 40.0);
        let anywhere = WrapOptions { overflow_wrap: OverflowWrap::Anywhere, ..options };
        assert_eq!(min_content_width(text, x_at(text), &opportunities(text), anywhere), 10.0);
    }

    #[test]
    fn line_starts_respect_max_lines() {
        let text = "ab cd ef gh";
        let starts = line_starts(text, x_at(text), &opportunities(text), 20.0, WrapOptions::default(), Some(2));
        assert_eq!(starts.as_slice(), [3]);
    }
}
