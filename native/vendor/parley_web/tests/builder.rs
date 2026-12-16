//! `InlineBuilder` driving Parley the way a document engine would.

use parley::{
    FontContext, InlineBox, Layout, LayoutContext, StyleProperty, TextStyle, TextWrapMode,
    WhiteSpaceCollapse,
};
use parley_web::{
    CaseTransform, InlineBuilder, InlineBuilderScratch, TextCase, TextOffsetMap, TextTransform,
};

fn build(
    root_transform: CaseTransform,
    f: impl FnOnce(&mut InlineBuilder<'_, (), u32>),
) -> (String, Layout<()>, TextOffsetMap<u32>) {
    let mut font_cx = FontContext::new();
    let mut layout_cx = LayoutContext::new();
    let mut scratch = InlineBuilderScratch::default();
    let runs = layout_cx.style_run_builder(&mut font_cx, 1.0, true);
    let mut builder =
        InlineBuilder::new(runs, &mut scratch, normal(), root_transform, String::new());
    f(&mut builder);
    let mut layout = Layout::new();
    let (text, map) = builder.build_into(&mut layout);
    (text, layout, map)
}

/// `white-space-collapse: collapse` (Parley's default preserves white space).
fn normal() -> TextStyle<'static, 'static, ()> {
    TextStyle {
        white_space_collapse: WhiteSpaceCollapse::Collapse,
        ..TextStyle::default()
    }
}

fn wrap_mode(wrap: TextWrapMode) -> TextStyle<'static, 'static, ()> {
    TextStyle {
        text_wrap_mode: wrap,
        ..normal()
    }
}

fn inline_box(id: u64) -> InlineBox {
    InlineBox {
        id,
        index: 0,
        width: 1.0,
        height: 1.0,
        baseline: None,
        vertical_align: Default::default(),
        glue: Default::default(),
    }
}

#[test]
fn white_space_collapses_across_spans() {
    // `a <b> b </b> c`
    let (text, _, map) = build(CaseTransform::NONE, |b| {
        b.push_text(1, "a ");
        b.push_span(normal(), CaseTransform::NONE);
        b.push_text(2, " b ");
        b.pop_span();
        b.push_text(3, " c ");
    });
    assert_eq!(text, "a b c");
    assert_eq!(map.layout_offset(2, 1), Some(2));
    assert_eq!(map.layout_offset(3, 1), Some(4));
}

#[test]
fn wrappable_space_after_nowrap_span() {
    // `<nobr>a<i> </i>b<i> </i>c</nobr>` with `i { white-space: normal }`: each kept space
    // starts in the `nobr` but wraps.
    let (text, mut layout, _) = build(CaseTransform::NONE, |b| {
        b.push_span(wrap_mode(TextWrapMode::NoWrap), CaseTransform::NONE);
        b.push_text(1, "a ");
        b.push_span(wrap_mode(TextWrapMode::Wrap), CaseTransform::NONE);
        b.push_text(2, " ");
        b.pop_span();
        b.push_text(3, "b ");
        b.push_span(wrap_mode(TextWrapMode::Wrap), CaseTransform::NONE);
        b.push_text(4, " ");
        b.pop_span();
        b.push_text(5, "c");
        b.pop_span();
    });
    assert_eq!(text, "a b c");
    // Root, `nobr`, two `i`s, and one wrappable copy of `nobr` shared by both spaces.
    assert_eq!(layout.styles().len(), 5);
    layout.break_all_lines(Some(0.0));
    assert_eq!(layout.len(), 3);
}

#[test]
fn pending_space_outlives_its_span() {
    // `<nobr>a </nobr>b`: the space is kept with the `nobr`'s style, so no line break.
    let (text, mut layout, map) = build(CaseTransform::NONE, |b| {
        b.push_span(wrap_mode(TextWrapMode::NoWrap), CaseTransform::NONE);
        b.push_text(1, "a ");
        b.pop_span();
        b.push_text(2, "b");
    });
    assert_eq!(text, "a b");
    assert_eq!(map.layout_offset(2, 0), Some(2));
    layout.break_all_lines(Some(0.0));
    assert_eq!(layout.len(), 1);
}

#[test]
fn pending_space_keeps_its_span_after_a_sibling_opens() {
    // `<nobr>a </nobr><i>b</i>`: the space keeps the `nobr`'s style, not the `i`'s.
    let (text, mut layout, _) = build(CaseTransform::NONE, |b| {
        b.push_span(wrap_mode(TextWrapMode::NoWrap), CaseTransform::NONE);
        b.push_text(1, "a ");
        b.pop_span();
        b.push_span(wrap_mode(TextWrapMode::Wrap), CaseTransform::NONE);
        b.push_text(2, "b");
        b.pop_span();
    });
    assert_eq!(text, "a b");
    layout.break_all_lines(Some(0.0));
    assert_eq!(layout.len(), 1);
}

#[test]
fn modified_span_white_space() {
    // `display: contents` with `white-space: pre` on its own text only.
    let (text, _, _) = build(CaseTransform::NONE, |b| {
        b.push_modified_span(
            [StyleProperty::WhiteSpaceCollapse(
                WhiteSpaceCollapse::Preserve,
            )],
            CaseTransform::NONE,
        );
        b.push_text(1, "a  b");
        b.pop_span();
        b.push_text(2, "  c");
    });
    assert_eq!(text, "a  b c");
}

#[test]
fn capitalize_restarts_after_inline_boxes() {
    let capitalize = CaseTransform::new(
        TextTransform {
            case: TextCase::Capitalize,
            ..TextTransform::NONE
        },
        WhiteSpaceCollapse::Collapse,
        "",
    );
    let (text, layout, map) = build(capitalize, |b| {
        b.push_text(1, "ab");
        let index = b.push_inline_box(2, inline_box(2));
        assert_eq!(index, 2);
        b.push_text(3, "cd");
    });
    assert_eq!(text, "Ab\u{FFFC}Cd");
    assert_eq!(map.layout_range(2), Some(2..5));
    assert_eq!(layout.inline_boxes().len(), 1);
}

/// WAFTMAIL: an inline box edge (margin, border and padding) glued to the content after it
/// (`start`) or before it.
fn edge(id: u64, start: bool) -> InlineBox {
    InlineBox {
        glue: if start {
            parley::InlineGlue::Next
        } else {
            parley::InlineGlue::Previous
        },
        width: 0.0,
        height: 0.0,
        ..inline_box(id)
    }
}

/// The ids of the inline boxes on each line.
fn boxes_per_line(layout: &Layout<()>) -> Vec<Vec<u64>> {
    layout
        .lines()
        .map(|line| {
            line.items()
                .filter_map(|item| match item {
                    parley::PositionedLayoutItem::InlineBox(ibox) => Some(ibox.id),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

#[test]
fn edges_are_transparent_to_white_space_collapsing() {
    // `a <span> b</span> c` with padding on the span: the space inside the span collapses
    // into the one before it, which stays outside the span's start edge.
    let (text, _, _) = build(CaseTransform::NONE, |b| {
        b.push_text(1, "a ");
        b.push_span(normal(), CaseTransform::NONE);
        b.push_edge(edge(10, true));
        b.push_text(2, " b");
        b.push_edge(edge(11, false));
        b.pop_span();
        b.push_text(3, " c");
    });
    assert_eq!(text, "a \u{FFFC}b\u{FFFC} c");
}

#[test]
fn edges_dont_keep_white_space_at_the_ends() {
    // `<span> a </span>`: leading and trailing white space is removed, edges are kept.
    let (text, _, _) = build(CaseTransform::NONE, |b| {
        b.push_span(normal(), CaseTransform::NONE);
        b.push_edge(edge(10, true));
        b.push_text(1, " a ");
        b.push_edge(edge(11, false));
        b.pop_span();
    });
    assert_eq!(text, "\u{FFFC}a\u{FFFC}");
}

#[test]
fn edges_dont_add_or_remove_line_breaks() {
    // `ab<span>cd</span>`: no opportunity around the span's edges.
    let (_, mut layout, _) = build(CaseTransform::NONE, |b| {
        b.push_text(1, "ab");
        b.push_span(normal(), CaseTransform::NONE);
        b.push_edge(edge(10, true));
        b.push_text(2, "cd");
        b.push_edge(edge(11, false));
        b.pop_span();
        b.push_text(3, "ef");
    });
    layout.break_all_lines(Some(0.0));
    assert_eq!(layout.len(), 1);

    // `ab <span>cd</span> ef`: the opportunities after the spaces remain, the start edge
    // goes to the next line with the span's content, and the end edge stays with it.
    let (_, mut layout, _) = build(CaseTransform::NONE, |b| {
        b.push_text(1, "ab ");
        b.push_span(normal(), CaseTransform::NONE);
        b.push_edge(edge(10, true));
        b.push_text(2, "cd");
        b.push_edge(edge(11, false));
        b.pop_span();
        b.push_text(3, " ef");
    });
    layout.break_all_lines(Some(0.0));
    assert_eq!(boxes_per_line(&layout), [vec![], vec![10, 11], vec![]]);
}

/// WAFTMAIL: the byte ranges of the layout's shaped runs, in order.
fn run_ranges(layout: &mut Layout<()>) -> Vec<core::ops::Range<usize>> {
    layout.break_all_lines(None);
    let mut ranges = Vec::new();
    for line in layout.lines() {
        for item in line.items() {
            if let parley::PositionedLayoutItem::GlyphRun(run) = item {
                ranges.push(run.run().text_range());
            }
        }
    }
    ranges
}

/// WAFTMAIL: a split asked for while white space is pending goes after the space it collapses
/// to, which belongs to the text before (`A <span>long</span>` shapes as `A ` and `long`).
#[test]
fn shaping_split_after_pending_white_space() {
    let (text, mut layout, _) = build(CaseTransform::NONE, |b| {
        b.push_text(1, "A ");
        b.push_shaping_split();
        b.push_span(normal(), CaseTransform::NONE);
        b.push_text(2, "long");
        b.pop_span();
    });
    assert_eq!(text, "A long");
    assert_eq!(run_ranges(&mut layout), [0..2, 2..6]);
}

/// WAFTMAIL: without pending white space the split is at the end of the text so far
/// (`<span>A</span> long` shapes as `A` and ` long`), and a split before collapsed-away white
/// space at the end of the text is dropped.
#[test]
fn shaping_split_without_pending_white_space() {
    let (text, mut layout, _) = build(CaseTransform::NONE, |b| {
        b.push_span(normal(), CaseTransform::NONE);
        b.push_text(1, "A");
        b.push_shaping_split();
        b.pop_span();
        b.push_text(2, " long  ");
        b.push_shaping_split();
    });
    assert_eq!(text, "A long");
    assert_eq!(run_ranges(&mut layout), [0..1, 1..6]);
}
