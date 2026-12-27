//! Lays the document out the way the compose window's CSS lays the TipTap editor out
//! (`src/styles/index.css` `.tiptap.ProseMirror …` over Tailwind's preflight): 14px text with a
//! 1.65 line height, paragraphs and headings without margins and at the body size, lists
//! indented 20px with outside disc or decimal markers, block quotes with an 8px margin, a 2.5px
//! bar and 12px padding in `ink-2`, code in the monospace font at 1em, rules as a 1px line.
//!
//! Every textblock becomes one string (hard breaks as `"\n"`, so byte offsets in it are
//! document offsets from the block's content start) shaped by GPUI and wrapped at the block's
//! width; the layout keeps the visual rows for caret placement, hit testing and selection.

use std::ops::Range;
use std::sync::Arc;

use gpui::{
    point, px, size, Bounds, Font, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, Point, ShapedLine, SharedString,
    StrikethroughStyle, TextAlign, TextRun, UnderlineStyle, Window, WrappedLine,
};

use crate::model::{Mark, Node};
use crate::schema::{MarkType, NodeType};

use super::theme::{parse_css_color, EditorTheme};

pub const FONT_SIZE: f32 = 14.0;
pub const LINE_HEIGHT: f32 = 14.0 * 1.65;
/// ProseMirror's `word-wrap: break-word; white-space: break-spaces` (prosemirror.css): spaces
/// at the end of a line take room, and a word too long for a line is broken.
const PROSEMIRROR_WRAP: gpui::WrapOptions = gpui::WrapOptions {
    word_break: gpui::WordBreak::Normal,
    overflow_wrap: gpui::OverflowWrap::BreakWord,
    break_spaces: true,
};
const QUOTE_MARGIN: f32 = 8.0;
const QUOTE_BAR: f32 = 2.5;
const QUOTE_PADDING: f32 = 12.0;
const LIST_PADDING: f32 = 20.0;

/// A border width as WebKit uses it: widths of 1px and more are rounded down to whole device
/// pixels (`floorToDevicePixel`), thinner ones drawn one device pixel wide. The quote's 2.5px
/// bar is 2px wide at 1x, so its text starts 14px in, and 2.5px at 2x.
fn border_width(css: f32, scale: f32) -> f32 {
    if css <= 0.0 {
        return 0.0;
    }
    let device = css * scale;
    if device < 1.0 { 1.0 / scale } else { device.floor() / scale }
}

/// `-apple-system` / `ui-monospace` (SF Pro and SF Mono; CoreText falls back to PingFang for
/// Chinese as WebKit does).
pub const SANS: &str = ".SystemUIFont";
pub const MONO: &str = ".AppleSystemUIFontMonospaced";

pub fn line_height() -> Pixels {
    px(LINE_HEIGHT)
}

/// TipTap's injected style turns ligatures off (`font-variant-ligatures: none`). Its
/// `font-feature-settings: "liga" 0` also replaces the interface's inherited
/// `"cv02", "cv03", "cv04", "cv11"` (index.css), so the editor has the closed "4" and the
/// others: naming them off keeps GPUI's interface defaults (`set_default_font_features`) out.
fn features() -> FontFeatures {
    FontFeatures(Arc::new(vec![
        ("liga".into(), 0),
        ("clig".into(), 0),
        ("calt".into(), 0),
        ("cv02".into(), 0),
        ("cv03".into(), 0),
        ("cv04".into(), 0),
        ("cv11".into(), 0),
    ]))
}

fn font(mono: bool, bold: bool, italic: bool) -> Font {
    Font {
        family: SharedString::new_static(if mono { MONO } else { SANS }),
        features: features(),
        fallbacks: None,
        weight: if bold { FontWeight::BOLD } else { FontWeight::NORMAL },
        style: if italic { FontStyle::Italic } else { FontStyle::Normal },
    }
}

/// One visual row of a textblock. Offsets are bytes in the block's text.
#[derive(Clone, Debug)]
pub struct Row {
    /// The `"\n"`-separated segment (one GPUI `WrappedLine`) the row belongs to.
    pub seg: usize,
    pub start: usize,
    pub end: usize,
    /// Top of the row, from the top of the block.
    pub y: Pixels,
    /// Where the row starts, from the block's left edge (non-zero for centred or right text).
    pub offset_x: Pixels,
    /// The x of the row's first glyph in the unwrapped line.
    pub start_x: Pixels,
}

pub struct TextBox {
    /// Document position of the block's content start.
    pub content_start: usize,
    pub text: String,
    /// Top-left of the content box, relative to the editor.
    pub origin: Point<Pixels>,
    pub width: Pixels,
    pub height: Pixels,
    pub align: TextAlign,
    /// The text colour the block inherits (the caret's colour).
    pub color: Hsla,
    pub lines: Vec<WrappedLine>,
    pub seg_starts: Vec<usize>,
    pub rows: Vec<Row>,
    /// A list marker, with its top-left.
    pub marker: Option<(ShapedLine, Point<Pixels>)>,
}

pub struct RuleBox {
    /// Document position before the rule.
    pub pos: usize,
    pub bounds: Bounds<Pixels>,
    pub color: Hsla,
}

pub enum BlockBox {
    Text(Box<TextBox>),
    Rule(RuleBox),
}

impl BlockBox {
    fn y_range(&self) -> (Pixels, Pixels) {
        match self {
            BlockBox::Text(t) => (t.origin.y, t.origin.y + t.height),
            BlockBox::Rule(r) => (r.bounds.origin.y, r.bounds.origin.y + r.bounds.size.height),
        }
    }
}

pub struct DocLayout {
    pub height: Pixels,
    pub blocks: Vec<BlockBox>,
    /// Block quote bars and their colour.
    pub bars: Vec<(Bounds<Pixels>, Hsla)>,
    /// The placeholder, laid out in the first paragraph.
    pub placeholder: Option<(Vec<WrappedLine>, Point<Pixels>, Pixels)>,
}

/// Where a point lands in the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// A text position; `upstream` when it is the end of a soft-wrapped row.
    Text { pos: usize, upstream: bool },
    /// A horizontal rule (selected as a node).
    Rule { pos: usize },
}

/// The style of a run of text, from its marks and the block around it.
fn run_for(len: usize, marks: &[Mark], base: Hsla, code_block: bool, theme: &EditorTheme) -> TextRun {
    let has = |k: MarkType| marks.iter().any(|m| m.kind == k);
    let mono = code_block || has(MarkType::Code);
    let mut color = base;
    let mut underline_color = None;
    // Marks nest in schema order: link, textStyle, bold, code, italic, strike, underline — so a
    // colour span inside a link wins over the link colour, but the link's underline keeps it.
    if has(MarkType::Link) {
        color = theme.accent_text;
        underline_color = Some(theme.accent_text);
    }
    if let Some(c) = marks.iter().find(|m| m.kind == MarkType::TextStyle).and_then(|m| m.color_attr()).and_then(parse_css_color) {
        color = theme.shown(c);
    }
    if has(MarkType::Underline) {
        underline_color = Some(color);
    }
    TextRun {
        len,
        font: font(mono, has(MarkType::Bold), has(MarkType::Italic)),
        color,
        background_color: None,
        underline: underline_color.map(|c| UnderlineStyle { thickness: px(1.0), color: Some(c), wavy: false }),
        strikethrough: has(MarkType::Strike).then_some(StrikethroughStyle { thickness: px(1.0), color: Some(color) }),
        letter_spacing: Default::default(),
    }
}

/// The text of a textblock and its runs; `marked` (offsets in the block) is underlined, as
/// browsers show IME composition text.
fn textblock_runs(node: &Node, base: Hsla, theme: &EditorTheme, marked: Option<Range<usize>>) -> (String, Vec<TextRun>) {
    let code_block = node.node_type() == NodeType::CodeBlock;
    let mut text = String::new();
    let mut runs: Vec<TextRun> = Vec::new();
    for child in node.content().nodes() {
        let start = text.len();
        if child.is_text() {
            text.push_str(child.text_str());
        } else {
            // A hard break: its "\n" ends the segment and must be covered by a run.
            text.push('\n');
        }
        runs.push(run_for(text.len() - start, child.marks(), base, code_block, theme));
    }
    let Some(marked) = marked.filter(|m| m.end > m.start) else { return (text, runs) };
    let mut out = Vec::with_capacity(runs.len() + 2);
    let mut at = 0;
    for run in runs {
        let (start, end) = (at, at + run.len);
        at = end;
        let cuts = [start, marked.start.clamp(start, end), marked.end.clamp(start, end), end];
        for w in cuts.windows(2) {
            if w[1] > w[0] {
                let mut piece = run.clone();
                piece.len = w[1] - w[0];
                if w[0] >= marked.start && w[1] <= marked.end {
                    piece.underline = Some(UnderlineStyle { thickness: px(1.0), color: Some(run.color), wavy: false });
                }
                out.push(piece);
            }
        }
    }
    (text, out)
}

fn align_of(node: &Node) -> TextAlign {
    match node.attrs().text_align.as_deref() {
        Some("center") if node.node_type() != NodeType::CodeBlock => TextAlign::Center,
        Some("right") if node.node_type() != NodeType::CodeBlock => TextAlign::Right,
        // GPUI has no justification; justified text is laid out flush left.
        _ => TextAlign::Left,
    }
}

struct Builder<'a> {
    window: &'a mut Window,
    theme: EditorTheme,
    marked: Option<Range<usize>>,
    y: Pixels,
    pending_margin: Pixels,
    open_bars: Vec<(Pixels, Option<Pixels>)>,
    blocks: Vec<BlockBox>,
    bars: Vec<(Bounds<Pixels>, Hsla)>,
}

impl Builder<'_> {
    /// Starts content: the collapsed margins above it are spent, and block quotes opened just
    /// before start their bar here.
    fn place(&mut self) -> Pixels {
        self.y += self.pending_margin;
        self.pending_margin = px(0.);
        for bar in &mut self.open_bars {
            if bar.1.is_none() {
                bar.1 = Some(self.y);
            }
        }
        self.y
    }

    fn margin(&mut self, m: f32) {
        self.pending_margin = self.pending_margin.max(px(m));
    }

    fn children(&mut self, parent: &Node, content_start: usize, x: Pixels, width: Pixels, quote: bool, mut marker: Option<String>) {
        let mut pos = content_start;
        for child in parent.content().nodes() {
            match child.node_type() {
                NodeType::Paragraph | NodeType::Heading | NodeType::CodeBlock => {
                    self.textblock(child, pos, x, width, quote, marker.take());
                }
                NodeType::HorizontalRule => {
                    marker = None;
                    let top = self.place();
                    let color = if quote { self.theme.ink_2 } else { self.theme.ink };
                    self.blocks.push(BlockBox::Rule(RuleBox { pos, bounds: Bounds::new(point(x, top), size(width, px(1.))), color }));
                    self.y = top + px(1.);
                }
                NodeType::Blockquote => {
                    self.margin(QUOTE_MARGIN);
                    self.open_bars.push((x, None));
                    let bar = border_width(QUOTE_BAR, self.window.scale_factor());
                    let inset = px(bar + QUOTE_PADDING);
                    self.children(child, pos + 1, x + inset, (width - inset).max(px(1.)), true, marker.take());
                    let (bar_x, top) = self.open_bars.pop().unwrap_or((x, None));
                    let top = top.unwrap_or(self.y);
                    self.bars.push((Bounds::new(point(bar_x, top), size(px(bar), self.y - top)), self.theme.border_strong));
                    self.margin(QUOTE_MARGIN);
                }
                NodeType::BulletList | NodeType::OrderedList => {
                    marker = None;
                    let ordered = child.node_type() == NodeType::OrderedList;
                    let start = child.attrs().start;
                    let start = if start.is_finite() { start.trunc() as i64 } else { 1 };
                    let mut item_pos = pos + 1;
                    for (i, item) in child.content().nodes().iter().enumerate() {
                        let m = if ordered { format!("{}. ", start + i as i64) } else { "• ".to_string() };
                        let inset = px(LIST_PADDING);
                        self.children(item, item_pos + 1, x + inset, (width - inset).max(px(1.)), quote, Some(m));
                        item_pos += item.node_size();
                    }
                }
                _ => {}
            }
            pos += child.node_size();
        }
    }

    fn textblock(&mut self, node: &Node, pos: usize, x: Pixels, width: Pixels, quote: bool, marker: Option<String>) {
        let top = self.place();
        let base = if quote { self.theme.ink_2 } else { self.theme.ink };
        let content_start = pos + 1;
        let size_ = node.content().size();
        let marked = self.marked.as_ref().and_then(|m| {
            (m.start >= content_start && m.end <= content_start + size_).then(|| m.start - content_start..m.end - content_start)
        });
        let (text, runs) = textblock_runs(node, base, &self.theme, marked);
        let lines: Vec<WrappedLine> = self
            .window
            .text_system()
            .shape_text_with_options(SharedString::from(text.clone()), px(FONT_SIZE), &runs, Some(width), None, PROSEMIRROR_WRAP)
            .map(|l| l.into_vec())
            .unwrap_or_default();
        let align = align_of(node);
        let lh = line_height();
        let mut seg_starts = Vec::with_capacity(lines.len());
        let mut rows = Vec::new();
        let mut seg_start = 0;
        let mut y = px(0.);
        for (seg, line) in lines.iter().enumerate() {
            seg_starts.push(seg_start);
            let layout = &line.unwrapped_layout;
            let boundaries: Vec<(usize, Pixels)> = line
                .wrap_boundaries
                .iter()
                .map(|b| {
                    let g = &layout.runs[b.run_ix].glyphs[b.glyph_ix];
                    (g.index, g.position.x)
                })
                .collect();
            let len = layout.len;
            let mut row_start = (0, px(0.));
            for i in 0..=boundaries.len() {
                let row_end = boundaries.get(i).copied().unwrap_or((len, layout.width));
                let line_width = row_end.1 - row_start.1;
                let offset_x = match align {
                    TextAlign::Left => px(0.),
                    TextAlign::Center => (width - line_width) / 2.,
                    TextAlign::Right => width - line_width,
                };
                rows.push(Row { seg, start: seg_start + row_start.0, end: seg_start + row_end.0, y, offset_x, start_x: row_start.1 });
                y += lh;
                row_start = row_end;
            }
            seg_start += len + 1;
        }
        if rows.is_empty() {
            seg_starts.push(0);
            rows.push(Row { seg: 0, start: 0, end: 0, y: px(0.), offset_x: px(0.), start_x: px(0.) });
            y = lh;
        }
        let marker = marker.map(|m| {
            let run = TextRun {
                len: m.len(),
                font: font(false, false, false),
                color: base,
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: Default::default(),
            };
            let shaped = self.window.text_system().shape_line(SharedString::from(m), px(FONT_SIZE), &[run], None);
            let at = point(x - shaped.width, top);
            (shaped, at)
        });
        self.blocks.push(BlockBox::Text(Box::new(TextBox {
            content_start,
            text,
            origin: point(x, top),
            width,
            height: y,
            align,
            color: base,
            lines,
            seg_starts,
            rows,
            marker,
        })));
        self.y = top + y;
    }
}

impl DocLayout {
    /// Lays out `doc` at `width`. `placeholder` is drawn in the first paragraph when given.
    pub fn build(
        doc: &Node,
        width: Pixels,
        theme: EditorTheme,
        marked: Option<Range<usize>>,
        placeholder: Option<&str>,
        window: &mut Window,
    ) -> DocLayout {
        let width = width.max(px(1.));
        let mut b = Builder {
            window,
            theme,
            marked,
            y: px(0.),
            pending_margin: px(0.),
            open_bars: Vec::new(),
            blocks: Vec::new(),
            bars: Vec::new(),
        };
        b.children(doc, 0, px(0.), width, false, None);
        let height = b.y + b.pending_margin;
        let placeholder = placeholder.filter(|p| !p.is_empty()).and_then(|text| {
            let Some(BlockBox::Text(first)) = b.blocks.first() else { return None };
            let (origin, w) = (first.origin, first.width);
            let run = TextRun {
                len: text.len(),
                font: font(false, false, false),
                color: theme.ink_3,
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: Default::default(),
            };
            let lines = b.window.text_system().shape_text_with_options(SharedString::from(text.to_string()), px(FONT_SIZE), &[run], Some(w), None, PROSEMIRROR_WRAP).ok()?;
            Some((lines.into_vec(), origin, w))
        });
        DocLayout { height, blocks: b.blocks, bars: b.bars, placeholder }
    }

    /// The textblock holding a document position.
    pub fn text_box_at(&self, pos: usize) -> Option<(usize, &TextBox)> {
        self.blocks.iter().enumerate().find_map(|(i, b)| match b {
            BlockBox::Text(t) if pos >= t.content_start && pos <= t.content_end() => Some((i, &**t)),
            _ => None,
        })
    }

    /// The caret's rectangle (relative to the editor) for a document position.
    pub fn caret_bounds(&self, pos: usize, upstream: bool) -> Option<Bounds<Pixels>> {
        let (_, t) = self.text_box_at(pos)?;
        let off = pos - t.content_start;
        let row = t.row_for(off, upstream);
        let x = t.x_for(&t.rows[row], off);
        Some(Bounds::new(point(x, t.origin.y + t.rows[row].y), size(px(0.), line_height())))
    }

    /// The textblock row a position sits on, as (block index, row index).
    pub fn row_at(&self, pos: usize, upstream: bool) -> Option<(usize, usize)> {
        let (i, t) = self.text_box_at(pos)?;
        Some((i, t.row_for(pos - t.content_start, upstream)))
    }

    /// What is under a point relative to the editor.
    pub fn hit(&self, p: Point<Pixels>) -> Option<Hit> {
        let mut best: Option<(usize, Pixels)> = None;
        for (i, b) in self.blocks.iter().enumerate() {
            let (top, bottom) = b.y_range();
            let d = if p.y < top {
                top - p.y
            } else if p.y >= bottom {
                p.y - bottom
            } else {
                px(0.)
            };
            if let BlockBox::Rule(_) = b {
                // A rule is one pixel tall; it takes clicks within a few pixels of it.
                if d > px(3.) {
                    continue;
                }
                return Some(Hit::Rule { pos: match b { BlockBox::Rule(r) => r.pos, _ => unreachable!() } });
            }
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
            if top > p.y {
                break;
            }
        }
        let (i, _) = best?;
        let BlockBox::Text(t) = &self.blocks[i] else { return None };
        let row = ((p.y - t.origin.y) / line_height()).floor().max(0.) as usize;
        let row = row.min(t.rows.len() - 1);
        let (off, upstream) = t.offset_for_x(row, p.x);
        Some(Hit::Text { pos: t.content_start + off, upstream })
    }
}

impl DocLayout {
    /// The character under a point relative to the editor, as its document position; None off
    /// the text (past the end of a row, beside a block, on a rule). A secondary click selects
    /// the word there.
    pub fn char_at(&self, p: Point<Pixels>) -> Option<usize> {
        let Hit::Text { pos, upstream } = self.hit(p)? else { return None };
        let (_, t) = self.text_box_at(pos)?;
        let row = &t.rows[t.row_for(pos - t.content_start, upstream)];
        let line = t.lines.get(row.seg)?;
        let ux = p.x - t.origin.x - row.offset_x + row.start_x;
        if ux < row.start_x {
            return None;
        }
        let idx = line.unwrapped_layout.index_for_x(ux)? + t.seg_starts[row.seg];
        (idx >= row.start && idx < row.end).then(|| t.content_start + floor_char_boundary(&t.text, idx))
    }
}

impl TextBox {
    pub fn content_end(&self) -> usize {
        self.content_start + self.text.len()
    }

    /// The row an offset is on; at a soft wrap, `upstream` picks the earlier row.
    pub fn row_for(&self, off: usize, upstream: bool) -> usize {
        for (i, r) in self.rows.iter().enumerate() {
            if off >= r.start && off <= r.end {
                // At a soft wrap the offset both ends this row and starts the next one.
                let wraps_here = off == r.end && self.rows.get(i + 1).is_some_and(|n| n.seg == r.seg && n.start == off);
                return if wraps_here && !upstream { i + 1 } else { i };
            }
        }
        self.rows.len() - 1
    }

    /// The x (relative to the editor) of an offset on a row.
    pub fn x_for(&self, row: &Row, off: usize) -> Pixels {
        let line = &self.lines.get(row.seg);
        let seg_start = self.seg_starts.get(row.seg).copied().unwrap_or(0);
        let ux = line.map(|l| l.unwrapped_layout.x_for_index(off.saturating_sub(seg_start))).unwrap_or(px(0.));
        self.origin.x + row.offset_x + ux - row.start_x
    }

    /// The offset closest to `x` (relative to the editor) on a row.
    pub fn offset_for_x(&self, row_ix: usize, x: Pixels) -> (usize, bool) {
        let row = &self.rows[row_ix];
        let Some(line) = self.lines.get(row.seg) else { return (row.start, false) };
        let seg_start = self.seg_starts[row.seg];
        let ux = x - self.origin.x - row.offset_x + row.start_x;
        let idx = if ux <= row.start_x {
            row.start
        } else {
            (line.unwrapped_layout.closest_index_for_x(ux) + seg_start).clamp(row.start, row.end)
        };
        let idx = floor_char_boundary(&self.text, idx);
        let soft_wrapped = self.rows.get(row_ix + 1).is_some_and(|n| n.seg == row.seg);
        (idx, idx == row.end && soft_wrapped && row.end > row.start)
    }
}

pub fn floor_char_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::border_width;
    use crate::model::Mark;
    use crate::view::theme::{parse_css_color, EditorTheme};

    /// Black words pasted into a letter are written in the ink in the dark, and black by day.
    #[test]
    fn the_colours_of_the_letter_are_shown_so_that_they_can_be_read() {
        let black = [Mark::color(Some("#000000".to_string()))];
        let (day, dark) = (EditorTheme::light(), EditorTheme::dark());
        assert_eq!(super::run_for(4, &black, dark.ink_2, false, &dark).color, dark.ink);
        assert_eq!(Some(super::run_for(4, &black, day.ink_2, false, &day).color), parse_css_color("#000000"));
    }

    /// `convertLineWidth`: thinner than a device pixel is one device pixel, else whole device
    /// pixels, rounded down.
    #[test]
    fn border_widths_snap_to_device_pixels_as_in_webkit() {
        assert_eq!(border_width(2.5, 1.0), 2.0);
        assert_eq!(border_width(2.5, 2.0), 2.5);
        assert_eq!(border_width(2.75, 2.0), 2.5);
        assert_eq!(border_width(0.5, 1.0), 1.0);
        assert_eq!(border_width(0.5, 2.0), 0.5);
        assert_eq!(border_width(0.25, 2.0), 0.5);
        assert_eq!(border_width(0.0, 2.0), 0.0);
    }

    /// Every feature the interface stylesheet sets on the document is named off in the editor,
    /// as TipTap's `font-feature-settings: "liga" 0` replaces it there.
    #[test]
    fn the_interface_features_are_off_in_the_editor() {
        let css = include_str!("../../../../../src/styles/index.css");
        let line = css.lines().find(|line| line.contains("font-feature-settings:")).expect("the interface's features");
        let tags: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        assert!(!tags.is_empty());
        let features = super::features();
        for tag in tags {
            assert!(features.tag_value_list().iter().any(|(t, v)| t == tag && *v == 0), "{tag} is not off");
        }
    }
}
