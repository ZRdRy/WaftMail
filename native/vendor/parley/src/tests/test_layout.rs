// Copyright 2026 the Parley Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::utils::{
    ColorBrush,
    fonts::{FONT_FAMILY_LIST, create_font_context},
};
use crate::{Alignment, AlignmentOptions, FontFamily, IndentOptions, Layout, LayoutContext};

#[test]
fn clear_resets_to_new() {
    let mut fcx = create_font_context();
    let mut lcx: LayoutContext<ColorBrush> = LayoutContext::new();

    static TEXT: &str = "Some text that will wrap across several lines.";

    let mut builder = lcx.ranged_builder(&mut fcx, TEXT, 1., false);
    builder.push_default(FontFamily::from(FONT_FAMILY_LIST));
    let mut layout = builder.build(TEXT);
    layout.set_text_indent(10., IndentOptions::default());
    layout.set_alignment(Alignment::Center, AlignmentOptions::default());
    layout.break_all_lines(Some(50.));
    assert!(layout.lines().len() > 1);
    assert!(layout.width() > 0.);
    assert!(layout.height() > 0.);

    layout.clear();

    assert_eq!(layout.data, Layout::new().data);
}

/// WAFTMAIL: a `word-break: break-all` word that overflows breaks inside, as WebKit's
/// `InlineContentBreaker` breaks it: at the last position that fits, never before punctuation,
/// even after an earlier soft wrap opportunity; its min-content is its widest character.
#[test]
fn break_all_breaks_words_inside_but_not_before_punctuation() {
    use crate::{FontContext, StyleProperty, WordBreak};

    let mut fcx = create_font_context();
    let mut lcx: LayoutContext<ColorBrush> = LayoutContext::new();
    let layout = |lcx: &mut LayoutContext<ColorBrush>,
                  fcx: &mut FontContext,
                  text: &str,
                  break_all: bool,
                  width: Option<f32>| {
        let mut builder = lcx.ranged_builder(fcx, text, 1., false);
        builder.push_default(FontFamily::from(FONT_FAMILY_LIST));
        builder.push_default(StyleProperty::FontSize(16.));
        if break_all {
            builder.push_default(StyleProperty::WordBreak(WordBreak::BreakAll));
        }
        let mut layout = builder.build(text);
        layout.break_all_lines(width);
        layout
    };
    let starts = |layout: &Layout<ColorBrush>| -> Vec<usize> {
        layout.lines().skip(1).map(|line| line.text_range().start).collect()
    };

    let text = "ab cdefghij.klmnopqrstuvwxyz";
    let whole = layout(&mut lcx, &mut fcx, text, true, None);
    let width = whole.width() / 3.;
    let normal = layout(&mut lcx, &mut fcx, text, false, Some(width));
    // Without break-all the long word moves to the next line and overflows it.
    assert_eq!(starts(&normal), [3]);
    let broken = layout(&mut lcx, &mut fcx, text, true, Some(width));
    let broken_starts = starts(&broken);
    // The word is broken on the first line, after "ab ".
    assert!(broken_starts.len() >= 2 && broken_starts[0] > 3, "{broken_starts:?}");
    for (line, start) in broken.lines().zip(broken_starts.iter()) {
        // Lines fit to within WebKit's 1/64px.
        assert!(line.metrics().advance <= width + 1. / 64. + 0.001, "{broken_starts:?}");
        // No line starts with the ".".
        assert_ne!(&text[*start..start + 1], ".", "{broken_starts:?}");
    }

    // On a line that starts with punctuation, the punctuation stays together up to the next
    // character that may start a line; a letter is followed by a break even before
    // punctuation (8-bit text).
    let letter = layout(&mut lcx, &mut fcx, "a", true, None).width();
    let parens = layout(&mut lcx, &mut fcx, "(((abc)))", true, Some(letter));
    assert_eq!(starts(&parens), [3, 4, 5, 6]);

    // Content fits a line up to 1/64px wider than it, as in WebKit.
    let ab = layout(&mut lcx, &mut fcx, "ab", true, None).width();
    let fits = layout(&mut lcx, &mut fcx, "ab", true, Some(ab - 1. / 64.));
    assert_eq!(starts(&fits), [] as [usize; 0]);
    let wraps = layout(&mut lcx, &mut fcx, "ab", true, Some(ab - 1. / 32.));
    assert_eq!(starts(&wraps), [1]);

    // Each character is a piece of the min-content.
    let widest = "abcdefghij"
        .chars()
        .map(|c| layout(&mut lcx, &mut fcx, &c.to_string(), true, None).width())
        .fold(0f32, f32::max);
    let widths = layout(&mut lcx, &mut fcx, "abcdefghij", true, None).calculate_content_widths();
    assert!((widths.min - widest).abs() < 0.5, "{} vs {widest}", widths.min);

    // Each measured alone, as WebKit measures them: the kerning between "A" and "V" in the
    // line doesn't narrow the pieces.
    let [a, v] = ["A", "V"].map(|c| layout(&mut lcx, &mut fcx, c, true, None).width());
    let alone = a.max(v);
    let kerned = layout(&mut lcx, &mut fcx, "AVAVAV", true, None);
    assert!(kerned.width() < 3. * (a + v) - 1., "the test font kerns \"AV\"");
    let widths = kerned.calculate_content_widths();
    assert!((widths.min - alone).abs() < 0.01, "{} vs {alone}", widths.min);
    assert!(widths.max < kerned.width() + 0.01);
}
