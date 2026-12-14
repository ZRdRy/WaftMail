// Copyright 2026 the Parley Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! WAFTMAIL: soft wrap opportunities as WebKit finds them.
//!
//! WebKit doesn't follow UAX #14 directly. `BreakablePositions::nextBreakablePosition` in
//! WebCore (rendering/BreakablePositions.h) decides most pairs of characters itself and asks
//! ICU only for the rest:
//! - a break before each breakable space (space, tab, newline, U+2028, U+2029);
//! - after `-` before a digit only when the `-` follows a letter or digit (`ABCD-1234`, not
//!   the minus in `x -5`);
//! - for two characters in `'!'..='\u{FF}'`, a table (`webkit_break_table.rs`), generated
//!   from ICU but tailored for compatibility with other browsers: `a-b` and `a?b` break,
//!   `-$` and `-)` break, `（` after `¥` breaks;
//! - for other pairs, shortcuts by coarse class: letters and digits never break between
//!   themselves, CJK ideographs always break, no break next to a no-break glue character or
//!   a quotation mark unless the mark faces an ideograph (`中“` and `”中` break), no break
//!   before a combining mark, no break before a closing or after an opening bracket, and a
//!   break between a bracket and an ideograph;
//! - otherwise ICU's line break iterator, whose rules (Apple's ICU, Unicode 16 and later)
//!   differ from ICU4X's: `）¥` and `，$` break, `¥（` breaks.
//!
//! On macOS this asks the system ICU (`libicucore`, which WebKit uses) for the last step, so
//! breaks match WebKit's; elsewhere ICU4X stands in.
//!
//! Positions are reported in Parley's convention: a soft wrap opportunity after a sequence of
//! breakable spaces, which hang at the end of a line, rather than WebKit's break before them.

use alloc::vec::Vec;
use core::ops::Range;

use parlance::{LineBreak, WordBreak};

use crate::analyzer::LineBreakConfig;
use crate::webkit_break_table::BREAK_TABLE;

/// WebKit's coarse break classes (`BreakablePositions::BreakClass`).
mod class {
    pub(super) const AL: u16 = 1;
    pub(super) const ID: u16 = 1 << 1;
    pub(super) const CM: u16 = 1 << 2;
    pub(super) const OP: u16 = 1 << 3;
    pub(super) const CP: u16 = 1 << 4;
    pub(super) const CL: u16 = 1 << 5;
    pub(super) const GL: u16 = 1 << 6;
    pub(super) const QU: u16 = 1 << 7;
    pub(super) const SP: u16 = 1 << 8;
    pub(super) const PI: u16 = 1 << 9;
    pub(super) const PF: u16 = 1 << 10;
    pub(super) const NU: u16 = AL;
    pub(super) const WEIRD: u16 = 1 << 15;
}
use class::*;

/// `BreakablePositions::isBreakableSpace` (with `NoBreakSpaceBehavior::Normal`).
fn is_breakable_space(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t' | '\u{2028}' | '\u{2029}')
}

/// `BreakablePositions::LineBreakTable::unsafeLookup`, for two characters in `'!'..='\u{FF}'`.
fn table_breaks(before: char, after: char) -> bool {
    let row = &BREAK_TABLE[before as usize - 0x21];
    let column = after as usize - 0x21;
    row[column / 8] & (1 << (column % 8)) != 0
}

/// `BreakablePositions::classify` (with `NoBreakSpaceBehavior::Normal`). WebKit classifies
/// UTF-16 code units, so a character outside the BMP (two surrogates) is `WEIRD`.
fn classify(c: char) -> u16 {
    let c = c as u32;
    if c > 0xFFFF {
        return WEIRD;
    }
    match c & !0x7F {
        0x0000 => match c & !0x0F {
            0x0000 => WEIRD,
            0x0010 => CM,
            0x0020 => match c {
                0x20 => SP,
                0x22 | 0x27 => QU,
                0x28 => OP,
                0x29 => CP,
                _ => WEIRD,
            },
            0x0030 => {
                if c <= 0x39 {
                    NU
                } else {
                    WEIRD
                }
            }
            0x0040 => AL,
            0x0050 => match c {
                ..=0x5A => AL,
                0x5B => OP,
                0x5D => CP,
                _ => WEIRD,
            },
            0x0060 => AL,
            0x0070 => match c {
                ..=0x7A => AL,
                0x7B => OP,
                0x7D => CL,
                _ => WEIRD,
            },
            _ => WEIRD,
        },
        0x0080 => match c {
            0xA0 => GL,
            0xA1 | 0xBF => OP,
            0xAB => QU | PI,
            0xBB => QU | PF,
            _ if c > 0xC0 => AL,
            _ => WEIRD,
        },
        0x0100 | 0x0180 | 0x0200 => AL,
        0x0280 => match c {
            0x02C8 | 0x02CC | 0x02DF => WEIRD,
            _ => AL,
        },
        0x0300 => {
            if c == 0x034F || (0x035C..=0x0362).contains(&c) {
                GL
            } else if c < 0x370 {
                CM
            } else if c == 0x037E {
                WEIRD
            } else {
                AL
            }
        }
        0x0380 | 0x0400 => AL,
        0x0480 => {
            if (0x0483..=0x0489).contains(&c) {
                CM
            } else {
                AL
            }
        }
        0x0500 => AL,
        0x0580 => {
            if c <= 0x0588 || 0x05C8 <= c {
                AL
            } else if (0x0591..=0x05BD).contains(&c) {
                CM
            } else if matches!(c, 0x05BF | 0x05C1 | 0x05C2 | 0x05C4 | 0x05C5 | 0x05C7) {
                CM
            } else {
                WEIRD
            }
        }
        0x0600..=0x0980 | 0x1000..=0x1980 => WEIRD,
        0x2000 => match c {
            0x2018 | 0x201C => QU | PI,
            0x2019 | 0x201D => QU | PF,
            _ => WEIRD,
        },
        _ => {
            if (0x2E80..=0xA4CF).contains(&c) {
                if c & !0xFF == 0x3000 {
                    if c <= 0x303F {
                        return match c & 0x1F {
                            0x01 | 0x02 | 0x09 | 0x0B | 0x0D | 0x0F | 0x11 | 0x15 | 0x17 | 0x19
                            | 0x1B | 0x1E | 0x1F => CL,
                            0x08 | 0x0A | 0x0C | 0x0E | 0x10 | 0x16 | 0x14 | 0x18 | 0x1A
                            | 0x1D => OP,
                            _ => WEIRD,
                        };
                    }
                    return WEIRD;
                }
                if c & !0x0F == 0x31F0 {
                    return WEIRD;
                }
                if c & !0x07 == 0x3248 {
                    return AL;
                }
                if c & !0x3F == 0x4DC0 {
                    return AL;
                }
                if c == 0xA015 {
                    return WEIRD;
                }
                return ID;
            }
            if (0xAC00..=0xD7AF).contains(&c) || (0xF900..=0xFAFF).contains(&c) {
                return ID;
            }
            WEIRD
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Words {
    Normal,
    BreakAll,
    KeepAll,
}

/// A character with its break class, computed on demand (`CharacterInfo`).
#[derive(Clone, Copy)]
struct Info {
    ch: char,
    class: u16,
}

impl Info {
    fn new(ch: char) -> Self {
        Self { ch, class: 0 }
    }
}

/// ICU's line boundaries of a range of the text, as char indices into the whole text.
struct IcuBoundaries {
    boundaries: Vec<usize>,
}

impl IcuBoundaries {
    /// `following(offset)`: the first boundary after `offset`.
    fn following(&self, offset: usize) -> Option<usize> {
        let index = self.boundaries.partition_point(|&b| b <= offset);
        self.boundaries.get(index).copied()
    }
}

/// `BreakablePositions::nextBreakablePosition`, over `chars[..end]` from `start`, with
/// `normal_rules` for `line-break: auto` (WebKit's `LineBreakRules::Normal`).
fn next_breakable_position(
    chars: &[char],
    start: usize,
    end: usize,
    normal_rules: bool,
    legacy_quotes: bool,
    words: Words,
    icu: &IcuBoundaries,
) -> usize {
    let mut start = start;
    // Don't break at the start of the paragraph.
    if start == 0 {
        if end <= 1 {
            return end;
        }
        start = 1;
    }
    let mut before_before = Info::new(if start > 1 { chars[start - 2] } else { '\0' });
    let mut before = Info::new(chars[start - 1]);
    let mut next_break: Option<usize> = None;
    let mut i = start;
    while i < end {
        let mut after = Info::new(chars[i]);
        'pair: {
            if is_breakable_space(after.ch) {
                return i;
            }
            if normal_rules {
                if before.ch == '-' && after.ch.is_ascii_digit() {
                    if before_before.ch.is_ascii_alphanumeric() {
                        return i;
                    }
                    break 'pair;
                }
                if before.ch as u32 <= 0xFF && after.ch as u32 <= 0xFF {
                    if before.ch >= '!' && after.ch >= '!' && table_breaks(before.ch, after.ch) {
                        return i;
                    }
                    break 'pair;
                }
            }

            if before.class == 0 {
                before.class = classify(before.ch);
            }
            after.class = classify(after.ch);
            let pair = before.class | after.class;
            if pair & !(SP | AL | QU | PI | PF) == 0 {
                if words == Words::BreakAll && pair == AL {
                    return i;
                }
                break 'pair;
            }
            if (pair | AL) == (ID | AL) {
                if words == Words::KeepAll {
                    break 'pair;
                }
                return i;
            }
            if pair & (GL | QU) != 0 && pair & WEIRD == 0 {
                if pair & ID != 0
                    && pair & QU != 0
                    && (after.class & PI != 0 || before.class & PF != 0)
                    // WebKit 21624 only allows this exception for double
                    // curly quotes. Single quotes and guillemets stay glued.
                    && (!legacy_quotes || after.ch == '“' || before.ch == '”')
                {
                    return i;
                }
                break 'pair;
            }
            if after.class == CM {
                after.class = before.class;
                break 'pair;
            }
            if normal_rules && pair & WEIRD == 0 && pair & (CL | CP | OP) != 0 {
                if after.class == CL || after.class == CP || before.class == OP {
                    break 'pair;
                }
                if pair & ID != 0 {
                    return i;
                }
            }

            if next_break.is_none_or(|next| next < i) {
                next_break = icu.following(i - 1);
            }
            // Fast forward while WebKit's behaviour matches ICU's.
            if let Some(next) = next_break
                && i < next
            {
                let max = next.min(end - 1);
                while i < max {
                    let lookahead = chars[i + 1];
                    if lookahead as u32 <= 0xFF && !lookahead.is_ascii_alphabetic() {
                        break;
                    }
                    // (WebKit also moves `beforeBefore` along, which nothing reads before
                    // the step below overwrites it.)
                    before = after;
                    after = Info::new(lookahead);
                    i += 1;
                }
            }
            if next_break == Some(i) && !is_breakable_space(before.ch) {
                return i;
            }
        }
        before_before = before;
        before = after;
        i += 1;
    }
    end
}

/// `BreakablePositions::nextBreakableSpace`, for `word-break: keep-all`.
fn next_breakable_space(chars: &[char], start: usize, end: usize) -> usize {
    for i in start..end {
        let c = chars[i];
        if is_breakable_space(c) || c == '\u{200B}' {
            return i;
        }
        if c == '\u{3000}' {
            return i + 1;
        }
    }
    end
}

/// The ICU line boundaries of `chars[context..end]` for `config`, as char indices.
fn icu_boundaries(
    chars: &[char],
    context: usize,
    end: usize,
    config: &LineBreakConfig,
    icu4x: &dyn Fn(&str, &LineBreakConfig, &mut Vec<usize>),
) -> IcuBoundaries {
    #[cfg(target_os = "macos")]
    if let Some(boundaries) = system_icu::boundaries(&chars[context..end], config) {
        return IcuBoundaries {
            boundaries: boundaries.into_iter().map(|b| b + context).collect(),
        };
    }
    let text: alloc::string::String = chars[context..end].iter().collect();
    let mut bytes = Vec::new();
    icu4x(&text, config, &mut bytes);
    let mut boundaries = Vec::with_capacity(bytes.len());
    let mut char_index = 0;
    let mut byte_index = 0;
    let mut iter = text.chars();
    for b in bytes {
        while byte_index < b {
            byte_index += iter.next().map_or(1, char::len_utf8);
            char_index += 1;
        }
        boundaries.push(context + char_index);
    }
    IcuBoundaries { boundaries }
}

/// Collects into `out` the byte positions of `text`'s soft wrap opportunities (neither 0 nor
/// `text.len()`), WebKit's way. `line_break` is as [`AnalysisOptions::line_break`]; `icu4x`
/// writes the byte positions of the UAX #14 line boundaries of a string, including its start
/// and end, under a configuration.
///
/// [`AnalysisOptions::line_break`]: crate::AnalysisOptions::line_break
pub(crate) fn line_breaks(
    text: &str,
    line_break: &[(Range<usize>, LineBreakConfig)],
    legacy_quotes: bool,
    icu4x: &dyn Fn(&str, &LineBreakConfig, &mut Vec<usize>),
    out: &mut Vec<usize>,
) {
    let chars: Vec<char> = text.chars().collect();
    let mut char_offsets: Vec<usize> = Vec::with_capacity(chars.len() + 1);
    let mut offset = 0;
    for c in &chars {
        char_offsets.push(offset);
        offset += c.len_utf8();
    }
    char_offsets.push(offset);
    let char_at = |byte: usize| char_offsets.partition_point(|&o| o < byte);

    // Dense segments of one configuration each, in char indices.
    let mut segments: Vec<(Range<usize>, LineBreakConfig)> = Vec::new();
    let mut cursor = 0;
    for (range, config) in line_break {
        if range.is_empty() {
            continue;
        }
        let (start, end) = (char_at(range.start), char_at(range.end));
        if cursor < start {
            segments.push((cursor..start, LineBreakConfig::default()));
        }
        segments.push((start..end, *config));
        cursor = end;
    }
    if cursor < chars.len() {
        segments.push((cursor..chars.len(), LineBreakConfig::default()));
    }

    let mut push = |position: usize| {
        if position > 0 && position < chars.len() {
            out.push(char_offsets[position]);
        }
    };
    for (range, config) in segments {
        if config.line_break == LineBreak::Anywhere {
            // Handled by the analysis, around every grapheme.
            continue;
        }
        let words = match config.word_break {
            WordBreak::Normal => Words::Normal,
            WordBreak::BreakAll => Words::BreakAll,
            WordBreak::KeepAll => Words::KeepAll,
        };
        // `line-break: auto` (Parley's `Strict`, which `strict` also maps to) takes WebKit's
        // fast path; `normal` and `loose` ask ICU for everything but spaces.
        let normal_rules = config.line_break == LineBreak::Strict;
        // WebKit's iterator sees the two characters before a text as context.
        let context = range.start.saturating_sub(2);
        let icu = if words == Words::KeepAll {
            IcuBoundaries {
                boundaries: Vec::new(),
            }
        } else {
            icu_boundaries(&chars, context, range.end, &config, icu4x)
        };
        let mut position = range.start;
        while position < range.end {
            let found = if words == Words::KeepAll {
                next_breakable_space(&chars, position, range.end)
            } else {
                next_breakable_position(&chars, position, range.end, normal_rules, legacy_quotes, words, &icu)
            };
            if found >= range.end {
                // An opportunity at the end of the range is the next range's to find.
                break;
            }
            if is_breakable_space(chars[found]) {
                // Parley's opportunity is after the spaces, which hang.
                let mut after = found;
                while after < range.end && is_breakable_space(chars[after]) {
                    after += 1;
                }
                if after < range.end {
                    push(after);
                }
                position = after;
            } else if words == Words::KeepAll && found > position && chars[found - 1] == '\u{3000}'
            {
                push(found);
                position = found;
            } else {
                push(found);
                position = found + 1;
            }
        }
    }
    out.sort_unstable();
    out.dedup();
}

/// The system ICU, `libicucore`, which WebKit uses on Apple platforms.
#[cfg(target_os = "macos")]
#[allow(unsafe_code, reason = "FFI to the system ICU")]
mod system_icu {
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::ffi::{c_char, c_void};

    use parlance::LineBreak;

    use crate::analyzer::LineBreakConfig;

    const UBRK_LINE: i32 = 2;
    const UBRK_DONE: i32 = -1;

    #[link(name = "icucore")]
    unsafe extern "C" {
        fn ubrk_open(
            kind: i32,
            locale: *const c_char,
            text: *const u16,
            text_length: i32,
            status: *mut i32,
        ) -> *mut c_void;
        fn ubrk_setText(iterator: *mut c_void, text: *const u16, length: i32, status: *mut i32);
        fn ubrk_close(iterator: *mut c_void);
        fn ubrk_first(iterator: *mut c_void) -> i32;
        fn ubrk_next(iterator: *mut c_void) -> i32;
    }

    struct Iterator(*mut c_void);

    impl Drop for Iterator {
        fn drop(&mut self) {
            // SAFETY: sole owner of a non-null handle returned by ubrk_open.
            unsafe { ubrk_close(self.0) };
        }
    }

    // Language tags come from arbitrary messages. Keep the most recently used
    // locales and close their ICU handles on eviction or worker exit.
    const MAX_ITERATORS: usize = 8;
    std::thread_local! {
        static ITERATORS: core::cell::RefCell<Vec<(String, Iterator)>> =
            const { core::cell::RefCell::new(Vec::new()) };
    }

    /// The ICU locale WebKit gives its line break iterator (`makeLocaleWithBreakKeyword`):
    /// the content language, with `@lb=` for `line-break: normal` and `loose`. An empty
    /// locale is ICU's default, the user's language, as in WebKit.
    fn locale(config: &LineBreakConfig) -> String {
        let mut locale: String = config
            .language
            .as_ref()
            .map(|language| language.as_str().replace('-', "_"))
            .unwrap_or_default();
        match config.line_break {
            LineBreak::Normal => locale.push_str("@lb=normal"),
            LineBreak::Loose => locale.push_str("@lb=loose"),
            _ => {}
        }
        locale
    }

    /// ICU's line boundaries of `chars`, as indices into `chars`, including 0 and the end.
    pub(super) fn boundaries(chars: &[char], config: &LineBreakConfig) -> Option<Vec<usize>> {
        let mut utf16: Vec<u16> = Vec::with_capacity(chars.len());
        // The char index of each UTF-16 code unit.
        let mut char_of: Vec<usize> = Vec::with_capacity(chars.len() + 1);
        for (index, c) in chars.iter().enumerate() {
            let mut buffer = [0_u16; 2];
            for unit in c.encode_utf16(&mut buffer) {
                utf16.push(*unit);
                char_of.push(index);
            }
        }
        char_of.push(chars.len());
        let length = i32::try_from(utf16.len()).ok()?;
        let locale = locale(config);
        ITERATORS.with(|iterators| {
            let mut iterators = iterators.borrow_mut();
            // A checked-out handle must be dropped before the text on any
            // error or panic. Cache it only after detaching the borrowed slice.
            let handle = match iterators.iter().position(|(key, _)| *key == locale) {
                Some(index) => iterators.remove(index).1,
                None => {
                    let mut name: Vec<u8> = locale.as_bytes().to_vec();
                    name.push(0);
                    let mut status = 0;
                    // SAFETY: a NUL-terminated locale and no text yet.
                    let iterator = unsafe {
                        ubrk_open(
                            UBRK_LINE,
                            name.as_ptr().cast(),
                            core::ptr::null(),
                            0,
                            &mut status,
                        )
                    };
                    if iterator.is_null() {
                        return None;
                    }
                    let handle = Iterator(iterator);
                    if status > 0 {
                        return None;
                    }
                    handle
                }
            };
            let iterator = handle.0;
            let mut status = 0;
            // SAFETY: `utf16` outlives the iteration below; the iterator is this thread's.
            unsafe { ubrk_setText(iterator, utf16.as_ptr(), length, &mut status) };
            if status > 0 {
                return None;
            }
            let mut boundaries = Vec::new();
            // SAFETY: as above.
            let mut boundary = unsafe { ubrk_first(iterator) };
            while boundary != UBRK_DONE {
                boundaries.push(char_of[boundary as usize]);
                // SAFETY: as above.
                boundary = unsafe { ubrk_next(iterator) };
            }
            // Don't leave a pointer to the freed text behind.
            static EMPTY: [u16; 1] = [0];
            // SAFETY: static storage remains valid between calls.
            unsafe { ubrk_setText(iterator, EMPTY.as_ptr(), 0, &mut status) };
            if status <= 0 {
                if iterators.len() == MAX_ITERATORS {
                    iterators.remove(0);
                }
                iterators.push((locale, handle));
            }
            Some(boundaries)
        })
    }

    #[test]
    fn language_churn_evicts_old_handles_and_preserves_character_indices() {
        std::thread::spawn(|| {
            let text = ['中', '🌊', '文'];
            for tag in ["zh", "fr", "es", "ar", "de", "th", "ja", "en", "ko", "zh"] {
                let config = LineBreakConfig {
                    language: Some(parlance::Language::parse(tag).unwrap()),
                    ..Default::default()
                };
                let split = boundaries(&text, &config).unwrap();
                assert_eq!(split.first(), Some(&0));
                assert_eq!(split.last(), Some(&text.len()));
                assert!(split.windows(2).all(|pair| pair[0] < pair[1]));
            }
            ITERATORS.with(|cache| {
                let cache = cache.borrow();
                assert_eq!(cache.len(), MAX_ITERATORS);
                assert_eq!(cache.last().unwrap().0, "zh");
                assert!(!cache.iter().any(|(name, _)| name == "fr"));
            });
        })
        .join()
        .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn breaks(text: &str) -> Vec<usize> {
        let mut out = Vec::new();
        line_breaks(text, &[], false, &|_, _, out| out.clear(), &mut out);
        out
    }

    #[test]
    fn spaces_break_after() {
        assert_eq!(breaks("ab cd"), [3]);
        assert_eq!(breaks("ab  ）"), [4]);
    }

    #[test]
    fn hyphen_digit_depends_on_the_character_before() {
        assert_eq!(breaks("LC-2026"), [3]);
        assert_eq!(breaks("x -5"), [2]);
    }

    #[test]
    fn webkit_table_breaks_after_hyphen_before_closing_punctuation() {
        assert_eq!(breaks("a-)"), [2]);
        assert_eq!(breaks("a-$"), [2]);
        assert_eq!(breaks("a.b"), Vec::<usize>::new());
    }

    #[test]
    fn ideographs_and_quotes() {
        // 中“ breaks (initial quote after an ideograph), a“ doesn't.
        assert_eq!(breaks("中“"), ["中".len()]);
        assert_eq!(breaks("a“"), Vec::<usize>::new());
        assert_eq!(breaks("中文"), ["中".len()]);
        // ”中 breaks after the final quote.
        assert_eq!(breaks("”中"), ["”".len()]);
    }
}
