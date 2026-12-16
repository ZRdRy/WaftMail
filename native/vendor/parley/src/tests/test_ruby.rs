// Copyright 2026 the Parley Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! WAFTMAIL: what WaftMail's ruby layout (`ruby-position: over`, `ruby-align: space-around`)
//! needs from Parley: line growth for annotations over inline boxes, and spreading a one-line
//! layout over a wider run.

use alloc::vec::Vec;

use super::utils::ColorBrush;
use super::utils::fonts::{FONT_FAMILY_LIST, create_font_context};
use crate::{FontFamily, InlineBox, Layout, LayoutContext, LineHeight, TextStyle, VerticalAlign};

fn root_style() -> TextStyle<'static, 'static, ColorBrush> {
    TextStyle {
        font_family: FontFamily::from(FONT_FAMILY_LIST),
        font_size: 20.,
        line_height: LineHeight::Absolute(30.),
        ..TextStyle::default()
    }
}

/// `text`, then a 10px box standing on the baseline (as a ruby's base line is placed) with an
/// annotation reaching `annotation` above its top.
fn boxed_layout(text: &str, annotation: Option<f32>) -> Layout<ColorBrush> {
    let mut fcx = create_font_context();
    let mut lcx: LayoutContext<ColorBrush> = LayoutContext::new();
    let root = root_style();
    let mut builder = lcx.tree_builder(&mut fcx, 1., true, &root);
    builder.push_text(text);
    builder.push_inline_box(InlineBox {
        id: 0,
        index: text.len(),
        width: 10.,
        height: 10.,
        baseline: Some(10.),
        vertical_align: VerticalAlign::BASELINE,
        glue: Default::default(),
    });
    let (mut layout, _) = builder.build();
    if let Some(over) = annotation {
        layout.set_inline_box_annotation(0, over);
    }
    layout.break_all_lines(None);
    layout
}

fn floor_64(value: f32) -> f32 {
    (value * 64.).floor() / 64.
}

#[test]
fn annotation_inside_the_leading_keeps_the_first_line() {
    let plain = boxed_layout("a", None);
    let line = plain.lines().next().unwrap().metrics().clone();
    // The box's top is 10px above the baseline: the annotation may use what is above it
    let room = line.baseline - line.block_min_coord - 10.;
    assert!(room > 2., "{line:?}");
    let layout = boxed_layout("a", Some(room - 1.));
    let grown = layout.lines().next().unwrap().metrics();
    assert_eq!(grown.line_height, line.line_height);
    assert_eq!(grown.baseline, line.baseline);
}

#[test]
fn annotation_grows_the_first_line_past_the_line_top() {
    let plain = boxed_layout("a", None);
    let line = plain.lines().next().unwrap().metrics().clone();
    let room = line.baseline - line.block_min_coord - 10.;
    let annotation = room + 5.3;
    let layout = boxed_layout("a", Some(annotation));
    let grown = layout.lines().next().unwrap().metrics();
    let grow = floor_64(annotation - room);
    assert!((grown.line_height - (line.line_height + grow)).abs() < 1e-4, "{grown:?}");
    assert!((grown.baseline - (line.baseline + grow)).abs() < 1e-4, "{grown:?}");
    assert!((layout.height() - (plain.height() + grow)).abs() < 1e-3);
}

#[test]
fn annotation_on_a_later_line_reaches_up_to_the_previous_line_content() {
    let plain = boxed_layout("a\n", None);
    let lines: Vec<_> = plain.lines().map(|line| line.metrics().clone()).collect();
    assert_eq!(lines.len(), 2);
    let (first, second) = (&lines[0], &lines[1]);
    // The annotation may reach the higher of the previous line's content bottom and this line's
    // content top
    let limit = first
        .content_block_max_coord
        .min(second.content_block_min_coord);
    let room = second.baseline - 10. - limit;
    // More room than on a first line: the leading below the previous line's content is usable
    // too (a 15px line of 25.5px grows by 4.94px for a 9.6px annotation first, 0.29px after)
    assert!(room > second.baseline - second.block_min_coord - 10. + 1.);
    for extra in [-1., 0.3, 7.] {
        let annotation = room + extra;
        let layout = boxed_layout("a\n", Some(annotation));
        let grown: Vec<_> = layout.lines().map(|line| line.metrics().clone()).collect();
        assert_eq!(grown[0].line_height, first.line_height, "the first line is left alone");
        let grow = if extra > 0. { floor_64(extra) } else { 0. };
        assert!(
            (grown[1].line_height - (second.line_height + grow)).abs() < 1e-4,
            "{extra}: {:?}",
            grown[1]
        );
        assert!((grown[1].baseline - (second.baseline + grow)).abs() < 1e-4);
    }
}

/// The x of each glyph in a one-line layout of `text`, spread over `width` when given.
fn glyph_xs(text: &str, width: Option<f32>) -> (Vec<f32>, f32) {
    let mut fcx = create_font_context();
    let mut lcx: LayoutContext<ColorBrush> = LayoutContext::new();
    let root = root_style();
    let mut builder = lcx.tree_builder(&mut fcx, 1., true, &root);
    builder.push_text(text);
    let (mut layout, _) = builder.build();
    layout.break_all_lines(None);
    let advance = layout.lines().next().unwrap().metrics().advance;
    if let Some(width) = width {
        layout.distribute_space_around(width);
    }
    let line = layout.lines().next().unwrap();
    let xs = line
        .items()
        .filter_map(|item| match item {
            crate::PositionedLayoutItem::GlyphRun(run) => Some(run),
            _ => None,
        })
        .flat_map(|run| run.positioned_glyphs().map(|glyph| glyph.x).collect::<Vec<_>>())
        .collect();
    (xs, advance)
}

#[test]
fn space_around_centres_content_without_opportunities() {
    let (plain, advance) = glyph_xs("abcd", None);
    let (spread, _) = glyph_xs("abcd", Some(advance + 12.));
    assert_eq!(plain.len(), 4);
    for (before, after) in plain.iter().zip(&spread) {
        assert!((after - before - 6.).abs() < 1e-4, "{plain:?} {spread:?}");
    }
}

#[test]
fn space_around_shares_free_space_at_word_separators() {
    let (plain, advance) = glyph_xs("ab cd", None);
    let free = 12.;
    let (spread, _) = glyph_xs("ab cd", Some(advance + free));
    assert_eq!(plain.len(), 5);
    // One opportunity (the space): a share after it, half a share at each end
    let share = free / 2.;
    let expected = [0.5, 0.5, 0.5, 1.5, 1.5].map(|shares| shares * share);
    for ((before, after), shift) in plain.iter().zip(&spread).zip(expected) {
        assert!((after - before - shift).abs() < 1e-4, "{plain:?} {spread:?}");
    }
}

#[test]
fn space_around_leaves_content_wider_than_the_run_alone() {
    let (plain, advance) = glyph_xs("ab cd", None);
    let (spread, _) = glyph_xs("ab cd", Some(advance - 4.));
    assert_eq!(plain, spread);
}
