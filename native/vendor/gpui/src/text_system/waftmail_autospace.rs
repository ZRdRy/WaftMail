//! WAFTMAIL: `text-autospace: normal` for interface text, as WebKit applies it to the current
//! interface (index.css sets it on `html, body, #root`): 1/8 of an ideographic advance is
//! added between an ideograph (Han, Hiragana, Katakana, Bopomofo) and a non-ideographic letter
//! or decimal digit, in either order, so "18分钟前" reads "18 分钟前". As in WebKit
//! (`TextAutospace::textAutospaceSize`), the advance is that of "水" in the font of the
//! character after the boundary, or the font size when that font has no "水".
//!
//! It is off unless the application turns it on with [`set_text_autospace`]; mail bodies are
//! laid out elsewhere and never pass through here.
//!
//! Self-contained (no other GPUI items), so `scripts/test-vendor.sh` can test it on its own.

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Turns interface-wide `text-autospace: normal` on or off. Lines already laid out keep the
/// spacing they had until the text system's cache drops them.
pub fn set_text_autospace(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

pub(crate) fn text_autospace_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Ideograph,
    /// A non-ideographic letter or decimal digit.
    Alnum,
    Other,
}

fn class(c: char) -> Class {
    let u = c as u32;
    let ideograph = matches!(u,
        0x3040..=0x309F | 0x30A0..=0x30FF | 0x31F0..=0x31FF // Hiragana, Katakana
        | 0x3100..=0x312F | 0x31A0..=0x31BF // Bopomofo
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF // Han
        | 0x20000..=0x2FFFF | 0x30000..=0x3134F);
    if ideograph {
        // The prolonged sound mark and the middle dot are punctuation-like.
        return if matches!(u, 0x30FB | 0x30FC | 0x309B | 0x309C) { Class::Other } else { Class::Ideograph };
    }
    // Full-width forms are East Asian wide and take no extra space.
    if (0xFF00..=0xFFEF).contains(&u) {
        return Class::Other;
    }
    if c.is_alphabetic() || c.is_numeric() && c.to_digit(10).is_some() || c.is_ascii_digit() {
        Class::Alnum
    } else {
        Class::Other
    }
}

/// The byte offsets (of the second character) where spacing goes, in increasing order.
pub(crate) fn autospace_boundaries(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut prev = Class::Other;
    for (i, c) in text.char_indices() {
        let cur = class(c);
        if matches!((prev, cur), (Class::Ideograph, Class::Alnum) | (Class::Alnum, Class::Ideograph)) {
            out.push(i);
        }
        prev = cur;
    }
    out
}

/// How far right a glyph whose cluster starts at byte `index` moves: the gaps of the
/// boundaries at or before it (`gaps[i]` is the space at `boundaries[i]`).
pub(crate) fn autospace_shift(boundaries: &[usize], gaps: &[f32], index: usize) -> f32 {
    gaps[..boundaries.partition_point(|&b| b <= index)].iter().sum()
}

#[cfg(test)]
mod waftmail_autospace_tests {
    use super::*;

    #[test]
    fn spaces_between_han_and_digits_or_latin() {
        assert_eq!(autospace_boundaries("18分钟前"), vec![2]);
        assert_eq!(autospace_boundaries("12月10日 09:12"), vec![2, 5, 7]);
        assert_eq!(autospace_boundaries("收件人 Alex"), Vec::<usize>::new());
        assert_eq!(autospace_boundaries("Q1 发布计划"), Vec::<usize>::new());
        assert_eq!(autospace_boundaries("发布Q1计划"), vec![6, 8]);
    }

    #[test]
    fn no_space_next_to_punctuation_or_full_width_forms() {
        assert_eq!(autospace_boundaries("验证码：482"), Vec::<usize>::new());
        assert_eq!(autospace_boundaries("（示例）A"), Vec::<usize>::new());
        assert_eq!(autospace_boundaries("ＡＢ汉"), Vec::<usize>::new());
    }

    #[test]
    fn shift_adds_the_gaps_of_boundaries_up_to_the_glyph() {
        let b = autospace_boundaries("12月10日");
        let gaps = [2.0, 1.5, 2.0];
        assert_eq!(autospace_shift(&b, &gaps, 0), 0.0);
        assert_eq!(autospace_shift(&b, &gaps, 2), 2.0);
        assert_eq!(autospace_shift(&b, &gaps, 5), 3.5);
        assert_eq!(autospace_shift(&b, &gaps, 7), 5.5);
    }
}
