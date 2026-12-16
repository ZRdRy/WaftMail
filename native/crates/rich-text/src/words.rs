//! Word boundaries as the browser finds them for Option-Arrow, Option-Backspace/Delete and
//! double click: ICU's word break rules, with its dictionaries for Chinese and Japanese (so
//! "你好世界" is two words, not four characters).

use icu_segmenter::options::WordBreakInvariantOptions;
use icu_segmenter::WordSegmenter;

/// A word segment: byte range and whether it is a word (letters, numbers, ideographs) rather
/// than spaces or punctuation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub start: usize,
    pub end: usize,
    pub word_like: bool,
}

/// The segments covering `text`, in order.
pub fn segments(text: &str) -> Vec<Segment> {
    let segmenter = WordSegmenter::new_auto(WordBreakInvariantOptions::default());
    let mut out = Vec::new();
    let mut prev = 0;
    for (i, kind) in segmenter.segment_str(text).iter_with_word_type() {
        if i > prev {
            out.push(Segment { start: prev, end: i, word_like: kind.is_word_like() });
        }
        prev = i;
    }
    out
}

/// The start of the last word before `offset` (Option-Left, Option-Backspace).
pub fn word_start_before(text: &str, offset: usize) -> Option<usize> {
    segments(&text[..offset]).into_iter().rev().find(|s| s.word_like).map(|s| s.start)
}

/// The end of the first word after `offset` (Option-Right, Option-Delete).
pub fn word_end_after(text: &str, offset: usize) -> Option<usize> {
    segments(&text[offset..]).into_iter().find(|s| s.word_like).map(|s| offset + s.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_words() {
        let text = "Hello, 你好世界 can't 42!";
        let words: Vec<&str> = segments(text).iter().filter(|s| s.word_like).map(|s| &text[s.start..s.end]).collect();
        assert_eq!(words, ["Hello", "你好", "世界", "can't", "42"]);
        assert_eq!(word_start_before(text, text.len()), Some(text.find("42").unwrap()));
        assert_eq!(word_end_after(text, 0), Some(5));
        assert_eq!(word_end_after(text, 5), Some(7 + "你好".len()));
    }
}
