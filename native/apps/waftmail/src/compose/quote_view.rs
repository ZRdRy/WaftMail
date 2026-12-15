//! The expanded reply quote (`.waftmail-reply-quote-preview`, index.css): the quote's sanitized
//! HTML drawn as blocks of styled text. Paragraphs get `margin: .35em 0`, nested quotes a 2px
//! bar, 10px indent, ink-3 text and 6px margins, lists 18px of indent with disc or decimal
//! markers, `pre` a washed box, links accent-coloured and underlined, table cells a 1px border
//! and 4px 8px padding. Everything else is as Tailwind's preflight leaves it: headings are
//! plain text, block margins zero. Vertical margins collapse between siblings and through
//! blocks without padding, as CSS does. Approximate: table columns are equal-width (no
//! auto table layout), `code` keeps the body size. The reply quote's text can't be selected;
//! [`render_selectable_quote`] (the AI preview, `.waftmail-ai-preview` being
//! `waftmail-selectable`) lets a drag select across its blocks, a double click a word, a
//! triple click a block, Shift extend, and [`QuoteSelection::selected`] give the text for ⌘C.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, FocusHandle, FontStyle, FontWeight, HighlightStyle, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Rgba, StrikethroughStyle, StyledText, TextLayout, TextRun, UnderlineStyle, Window,
};
use unicode_segmentation::UnicodeSegmentation;

use super::exact::exact_gap;
use super::purify::{Data, Dom, NodeId};
use crate::app::MONO;
use crate::theme::Theme;

#[derive(Clone, Copy, Default, PartialEq)]
struct Marks {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    link: bool,
    code: bool,
}

/// A run of inline content: its text and the marks on each range.
#[derive(Clone, Default)]
pub struct Inline {
    text: String,
    runs: Vec<(Range<usize>, Marks)>,
}

impl Inline {
    fn push(&mut self, s: &str, marks: Marks) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        match self.runs.last_mut() {
            Some((r, m)) if *m == marks && r.end == start => r.end = self.text.len(),
            _ => self.runs.push((start..self.text.len(), marks)),
        }
    }

    /// CSS `white-space: normal` at the edges of a line box: leading and trailing spaces go,
    /// and so do spaces next to a forced break.
    fn finish(mut self) -> Option<Inline> {
        let mut keep = vec![true; self.text.len()];
        let bytes = self.text.as_bytes().to_vec();
        let mut at_line_start = true;
        for i in 0..bytes.len() {
            if bytes[i] == b' ' && at_line_start {
                keep[i] = false;
            } else {
                at_line_start = bytes[i] == b'\n';
            }
        }
        let mut at_line_end = true;
        for i in (0..bytes.len()).rev() {
            if bytes[i] == b' ' && at_line_end {
                keep[i] = false;
            } else {
                at_line_end = bytes[i] == b'\n';
            }
        }
        // Only single-byte spaces are dropped, so the kept bytes are still UTF-8.
        let mut text = Vec::with_capacity(bytes.len());
        let mut runs: Vec<(Range<usize>, Marks)> = Vec::new();
        for (range, marks) in std::mem::take(&mut self.runs) {
            let start = text.len();
            text.extend(range.filter(|&i| keep[i]).map(|i| bytes[i]));
            if text.len() > start {
                runs.push((start..text.len(), marks));
            }
        }
        let mut text = String::from_utf8(text).unwrap_or_default();
        let breaks = text.contains('\n');
        if !breaks && text.trim_matches(' ').is_empty() {
            return None;
        }
        // A break ends its line; the last one opens no new line, but a block holding nothing
        // but a break is one empty line.
        if text.ends_with('\n') {
            text.pop();
            if let Some((r, _)) = runs.last_mut() {
                r.end -= 1;
            }
            runs.retain(|(r, _)| r.start < r.end);
        }
        if text.is_empty() {
            text.push(' ');
            runs = vec![(0..1, Marks::default())];
        }
        Some(Inline { text, runs })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Plain,
    Paragraph,
    Quote,
    List { ordered: bool },
    Item { marker: Option<usize> },
    Pre,
    Table,
    Row,
    Cell { header: bool },
    Rule,
}

/// A block of the quote.
#[derive(Clone)]
pub enum QuoteNode {
    Text(Inline),
    Block { kind: Kind, children: Vec<QuoteNode> },
}

const BLOCKS: &[&str] = &[
    "p", "div", "blockquote", "ul", "ol", "li", "pre", "table", "thead", "tbody", "tfoot", "tr", "td", "th", "h1", "h2", "h3",
    "h4", "h5", "h6", "hr",
];

/// The quote's HTML as blocks.
pub fn parse_quote(html: &str) -> Vec<QuoteNode> {
    let (dom, root) = Dom::parse_template(html);
    let mut out = Vec::new();
    collect(&dom, root, Marks::default(), false, &mut out);
    out
}

fn collect(dom: &Dom, parent: NodeId, marks: Marks, pre: bool, out: &mut Vec<QuoteNode>) {
    let mut inline = Inline::default();
    let mut counter = 0usize;
    let parent_is_ol = dom.is_html(parent, "ol");
    collect_into(dom, parent, marks, pre, out, &mut inline, &mut counter, parent_is_ol);
    flush(&mut inline, pre, out);
}

fn flush(inline: &mut Inline, pre: bool, out: &mut Vec<QuoteNode>) {
    let taken = std::mem::take(inline);
    if pre {
        if !taken.text.is_empty() {
            out.push(QuoteNode::Text(taken));
        }
    } else if let Some(done) = taken.finish() {
        out.push(QuoteNode::Text(done));
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_into(
    dom: &Dom,
    parent: NodeId,
    marks: Marks,
    pre: bool,
    out: &mut Vec<QuoteNode>,
    inline: &mut Inline,
    counter: &mut usize,
    ordered: bool,
) {
    for child in dom.child_vec(parent) {
        match &dom.nodes[child].data {
            Data::Text(text) => {
                if pre {
                    inline.push(text, marks);
                } else {
                    // Collapse white space; a space after a space (or a line start) goes later.
                    let mut collapsed = String::with_capacity(text.len());
                    let mut last_space = inline.text.ends_with(' ') || inline.text.ends_with('\n');
                    for c in text.chars() {
                        if matches!(c, ' ' | '\n' | '\t' | '\r' | '\x0c') {
                            if !last_space {
                                collapsed.push(' ');
                            }
                            last_space = true;
                        } else {
                            collapsed.push(c);
                            last_space = false;
                        }
                    }
                    inline.push(&collapsed, marks);
                }
            }
            Data::Element(_) => {
                let name = dom.local_name(child).unwrap_or("").to_owned();
                if name == "br" {
                    if inline.text.ends_with(' ') {
                        // The space before a break is not drawn.
                        inline.text.pop();
                        if let Some((r, _)) = inline.runs.last_mut() {
                            r.end -= 1;
                            if r.start == r.end {
                                inline.runs.pop();
                            }
                        }
                    }
                    inline.push("\n", marks);
                    continue;
                }
                if BLOCKS.contains(&name.as_str()) {
                    flush(inline, pre, out);
                    let kind = match name.as_str() {
                        "p" => Kind::Paragraph,
                        "blockquote" => Kind::Quote,
                        "ul" => Kind::List { ordered: false },
                        "ol" => Kind::List { ordered: true },
                        "li" => {
                            *counter += 1;
                            Kind::Item { marker: ordered.then_some(*counter) }
                        }
                        "pre" => Kind::Pre,
                        "table" => Kind::Table,
                        "tr" => Kind::Row,
                        "td" => Kind::Cell { header: false },
                        "th" => Kind::Cell { header: true },
                        "hr" => Kind::Rule,
                        _ => Kind::Plain,
                    };
                    let mut children = Vec::new();
                    let child_marks = if let Kind::Cell { header: true } = kind { Marks { bold: true, ..marks } } else { marks };
                    collect(dom, child, child_marks, pre || kind == Kind::Pre, &mut children);
                    // Table sections only group rows.
                    if matches!(name.as_str(), "thead" | "tbody" | "tfoot") {
                        out.extend(children);
                    } else {
                        out.push(QuoteNode::Block { kind, children });
                    }
                    continue;
                }
                let mut m = marks;
                match name.as_str() {
                    "strong" | "b" => m.bold = true,
                    "em" | "i" => m.italic = true,
                    "u" => m.underline = true,
                    "s" | "del" => m.strike = true,
                    "a" => m.link = true,
                    "code" => m.code = true,
                    _ => {}
                }
                collect_into(dom, child, m, pre, out, inline, counter, ordered);
            }
            _ => {}
        }
    }
}

/// Colours the preview uses.
#[derive(Clone, Copy)]
pub struct QuoteColors {
    pub ink: Rgba,
    pub accent_text: Rgba,
    pub border_subtle: Rgba,
    pub border_strong: Rgba,
    pub wash: Rgba,
    pub nested_ink: Rgba,
}

impl QuoteColors {
    pub fn from_theme(t: &Theme) -> Self {
        QuoteColors {
            ink: t.ink_2,
            accent_text: t.accent_text,
            border_subtle: t.border_subtle,
            border_strong: t.border_strong,
            wash: t.wash,
            nested_ink: t.ink_3,
        }
    }
}

pub(crate) const SIZE: f32 = 12.5;
const LINE: f32 = 12.5 * 1.625;
/// `.35em` at 12.5px.
const P_MARGIN: f32 = 12.5 * 0.35;

/// CSS metrics of the selectable AI preview and the reply history.
#[derive(Clone, Copy)]
struct BlockStyle {
    paragraph: f32,
    border: f32,
    indent: f32,
    margin: f32,
    list: f32,
}

const AI_PREVIEW: BlockStyle = BlockStyle { paragraph: 0., border: 2.5, indent: 12., margin: 8., list: 20. };
const REPLY_HISTORY: BlockStyle = BlockStyle { paragraph: P_MARGIN, border: 2., indent: 10., margin: 6., list: 18. };

struct Built {
    el: AnyElement,
    mt: f32,
    mb: f32,
}

fn runs_for(inline: &Inline, color: Rgba, link: Rgba, mono: bool) -> Vec<TextRun> {
    inline
        .runs
        .iter()
        .map(|(range, m)| {
            let mut font = gpui::font(if mono || m.code { MONO } else { ".SystemUIFont" });
            font.weight = if m.bold { FontWeight::BOLD } else { FontWeight::NORMAL };
            font.style = if m.italic { FontStyle::Italic } else { FontStyle::Normal };
            let c = if m.link { link } else { color };
            TextRun {
                len: range.end - range.start,
                letter_spacing: px(0.),
                font,
                color: c.into(),
                background_color: None,
                underline: (m.underline || m.link).then(|| UnderlineStyle { color: Some(c.into()), thickness: px(1.), wavy: false }),
                strikethrough: m.strike.then(|| StrikethroughStyle { color: Some(c.into()), thickness: px(1.) }),
            }
        })
        .collect()
}

fn build_children(nodes: &[QuoteNode], colors: &QuoteColors, ink: Rgba, mono: bool, sel: Option<&Sel>) -> (Vec<AnyElement>, f32, f32) {
    let built: Vec<Built> = nodes.iter().map(|n| build(n, colors, ink, mono, sel)).collect();
    let mut out = Vec::new();
    let first_mt = built.first().map_or(0., |b| b.mt);
    let last_mb = built.last().map_or(0., |b| b.mb);
    let mut prev_mb: Option<f32> = None;
    for b in built {
        if let Some(mb) = prev_mb {
            let gap = mb.max(b.mt);
            if gap > 0. {
                // An exact gap: GPUI would round a stated 4.375px height to 4.
                out.push(exact_gap(gap).into_any_element());
            }
        }
        prev_mb = Some(b.mb);
        out.push(b.el);
    }
    (out, first_mt, last_mb)
}

fn build(node: &QuoteNode, colors: &QuoteColors, ink: Rgba, mono: bool, sel: Option<&Sel>) -> Built {
    match node {
        QuoteNode::Text(inline) => {
            let runs = runs_for(inline, ink, colors.accent_text, mono);
            let mut text = StyledText::new(inline.text.clone()).with_runs(runs);
            if let Some(sel) = sel {
                // Each text block in document order, with its part of the selection drawn.
                let mut state = sel.state.borrow_mut();
                let ix = state.blocks.len();
                let range = state.range_in(ix, inline.text.len());
                if !range.is_empty() {
                    text = text.with_highlights([(range, HighlightStyle { background_color: Some(sel.color), ..Default::default() })]);
                }
                state.blocks.push((inline.text.clone(), Some(text.layout().clone())));
            }
            let mut d = div().text_color(ink);
            if mono {
                d = d.text_size(px(12.)).whitespace_nowrap();
            }
            Built { el: d.child(text).into_any_element(), mt: 0., mb: 0. }
        }
        QuoteNode::Block { kind, children } => {
            let style = if sel.is_some() { AI_PREVIEW } else { REPLY_HISTORY };
            let child_ink = if *kind == Kind::Quote { colors.nested_ink } else { ink };
            let child_mono = mono || *kind == Kind::Pre;
            let (els, first_mt, last_mb) = build_children(children, colors, child_ink, child_mono, sel);
            let column = || div().flex().flex_col().min_w_0();
            match kind {
                Kind::Paragraph => Built {
                    el: column().children(els).into_any_element(),
                    mt: style.paragraph.max(first_mt),
                    mb: style.paragraph.max(last_mb),
                },
                // Margins pass through blocks with no top or bottom border or padding.
                Kind::Plain | Kind::Row => {
                    let el = if *kind == Kind::Row { div().flex().w_full().children(els) } else { column().children(els) };
                    Built { el: el.into_any_element(), mt: first_mt, mb: last_mb }
                }
                Kind::Quote => Built {
                    el: column().border_l(px(style.border)).border_color(colors.border_strong).pl(px(style.indent)).children(els).into_any_element(),
                    mt: style.margin.max(first_mt),
                    mb: style.margin.max(last_mb),
                },
                Kind::List { .. } => {
                    Built { el: column().pl(px(style.list)).children(els).into_any_element(), mt: first_mt, mb: last_mb }
                }
                Kind::Item { marker } => {
                    let label = match marker {
                        Some(n) => format!("{n}."),
                        None => "•".to_owned(),
                    };
                    let el = div()
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left(px(-style.list))
                                .w(px(style.list - 4.))
                                .flex()
                                .justify_end()
                                .text_color(ink)
                                .child(label),
                        )
                        .child(column().children(els));
                    Built { el: el.into_any_element(), mt: first_mt, mb: last_mb }
                }
                Kind::Pre => Built {
                    el: column()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .bg(colors.wash)
                        .font_family(MONO)
                        .text_size(px(12.))
                        .overflow_hidden()
                        .children(els)
                        .into_any_element(),
                    mt: 0.,
                    mb: 0.,
                },
                Kind::Table => Built {
                    el: column().max_w_full().children(els).into_any_element(),
                    mt: 6.,
                    mb: 6.,
                },
                Kind::Cell { .. } => Built {
                    el: column()
                        .flex_1()
                        .border_1()
                        .border_color(colors.border_subtle)
                        .px(px(8.))
                        .py(px(4.))
                        .children(els)
                        .into_any_element(),
                    mt: 0.,
                    mb: 0.,
                },
                Kind::Rule => Built {
                    el: div().h(px(0.)).border_t_1().border_color(colors.border_subtle).into_any_element(),
                    mt: 0.,
                    mb: 0.,
                },
            }
        }
    }
}

/// The preview's content: the blocks with their margins applied inside the box (the box's
/// padding keeps the first and last margins in).
pub fn render_quote(nodes: &[QuoteNode], colors: &QuoteColors) -> impl IntoElement {
    quote_column(nodes, colors, None)
}

fn quote_column(nodes: &[QuoteNode], colors: &QuoteColors, sel: Option<&Sel>) -> gpui::Div {
    let (els, first_mt, last_mb) = build_children(nodes, colors, colors.ink, false, sel);
    div()
        .flex()
        .flex_col()
        .text_size(px(SIZE))
        .line_height(px(LINE))
        .child(exact_gap(first_mt))
        .children(els)
        .child(exact_gap(last_mb))
}

/// Where in the quote's text: a text block (in document order) and a byte offset in it.
type Spot = (usize, usize);

#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Unit {
    #[default]
    Char,
    Word,
    Block,
}

/// The selection in a selectable quote, and its text blocks as last drawn.
#[derive(Default)]
pub struct QuoteSelection {
    blocks: Vec<(String, Option<TextLayout>)>,
    anchor: Spot,
    head: Spot,
    dragging: bool,
    unit: Unit,
    /// The word or block a double or triple click took, which a drag keeps.
    origin: (Spot, Spot),
}

pub type QuoteSelect = Rc<RefCell<QuoteSelection>>;

struct Sel {
    state: QuoteSelect,
    color: Hsla,
}

impl QuoteSelection {
    fn ordered(&self) -> (Spot, Spot) {
        if self.anchor <= self.head { (self.anchor, self.head) } else { (self.head, self.anchor) }
    }

    /// The selected part of block `ix`, `len` bytes long.
    fn range_in(&self, ix: usize, len: usize) -> Range<usize> {
        let (start, end) = self.ordered();
        if start == end || ix < start.0 || ix > end.0 {
            return 0..0;
        }
        let from = if ix == start.0 { start.1.min(len) } else { 0 };
        let to = if ix == end.0 { end.1.min(len) } else { len };
        from..to.max(from)
    }

    /// The selected text, blocks on lines of their own, if any.
    pub fn selected(&self) -> Option<String> {
        let (start, end) = self.ordered();
        if start == end {
            return None;
        }
        let parts: Vec<&str> = (start.0..=end.0.min(self.blocks.len().saturating_sub(1)))
            .filter_map(|ix| {
                let text = &self.blocks.get(ix)?.0;
                text.get(self.range_in(ix, text.len()))
            })
            .collect();
        let text = parts.join("\n");
        (!text.is_empty()).then_some(text)
    }

    /// Where character `offset` of text block `block` was drawn (its top left, in the window),
    /// and the block's line height, as last drawn.
    pub fn point_at(&self, block: usize, offset: usize) -> Option<(Point<Pixels>, Pixels)> {
        let layout = self.blocks.get(block)?.1.as_ref()?;
        Some((layout.position_for_index(offset)?, layout.line_height()))
    }

    /// Whether `position` is over selected text (where a secondary click opens WebKit's
    /// selection menu: `HitTestResult::isSelected`).
    pub fn selected_at(&self, position: Point<Pixels>) -> bool {
        let (start, end) = self.ordered();
        start != end
            && self.blocks.iter().enumerate().any(|(ix, (text, layout))| {
                let Some(layout) = layout else { return false };
                let Ok(mut at) = layout.index_for_position(position) else { return false };
                while at > 0 && !text.is_char_boundary(at.min(text.len())) {
                    at -= 1;
                }
                self.range_in(ix, text.len()).contains(&at)
            })
    }

    /// Where the selection starts to be drawn, to its end on that line (what Look Up,
    /// Translate and Share… point at).
    pub fn selection_bounds(&self) -> Option<gpui::Bounds<Pixels>> {
        let (start, end) = self.ordered();
        let layout = self.blocks.get(start.0)?.1.as_ref()?;
        let (from, height) = self.point_at(start.0, start.1)?;
        let to = match self.point_at(end.0, end.1) {
            Some((to, _)) if end.0 == start.0 && (to.y - from.y).abs() < px(1.) => to.x,
            _ => layout.bounds().right(),
        };
        Some(gpui::Bounds::new(from, gpui::size((to - from.x).max(px(1.)), height)))
    }

    /// How many text blocks were drawn, with each one's length.
    pub fn block_lengths(&self) -> Vec<usize> {
        self.blocks.iter().map(|b| b.0.len()).collect()
    }

    pub fn clear(&mut self) {
        self.anchor = (0, 0);
        self.head = (0, 0);
        self.dragging = false;
    }

    /// The spot nearest `position`: in the block under it, else the one below it starts,
    /// else the last ends.
    fn spot_at(&self, position: Point<Pixels>) -> Option<Spot> {
        let mut last = None;
        let mut below: Option<(usize, Pixels)> = None;
        for (ix, (text, layout)) in self.blocks.iter().enumerate() {
            let Some(layout) = layout else { continue };
            let bounds = layout.bounds();
            if bounds.size.width <= px(0.) {
                continue;
            }
            last = Some((ix, text.len()));
            let (top, bottom) = (bounds.top(), bounds.bottom());
            if position.y >= top && position.y < bottom {
                if position.x >= bounds.left() && position.x < bounds.right() || below.is_none() {
                    return Some((ix, offset_in(text, layout, position)));
                }
            } else if position.y < top && below.is_none_or(|(_, t)| top < t) {
                below = Some((ix, top));
            }
        }
        below.map(|(ix, _)| (ix, 0)).or(last)
    }

    fn word_at(&self, (ix, offset): Spot) -> (Spot, Spot) {
        let Some((text, _)) = self.blocks.get(ix) else { return ((ix, offset), (ix, offset)) };
        let mut found = offset..offset;
        for (start, word) in text.split_word_bound_indices() {
            let end = start + word.len();
            if start <= offset && offset < end || end == offset && end == text.len() {
                found = start..end;
                break;
            }
        }
        ((ix, found.start), (ix, found.end))
    }

    fn block_at(&self, (ix, _): Spot) -> (Spot, Spot) {
        ((ix, 0), (ix, self.blocks.get(ix).map_or(0, |b| b.0.len())))
    }

    fn press(&mut self, spot: Spot, clicks: usize, shift: bool) {
        self.dragging = true;
        if shift && clicks == 1 {
            self.head = spot;
            return;
        }
        let (unit, taken) = match clicks {
            0 | 1 => (Unit::Char, (spot, spot)),
            2 => (Unit::Word, self.word_at(spot)),
            _ => (Unit::Block, self.block_at(spot)),
        };
        self.unit = unit;
        self.origin = taken;
        (self.anchor, self.head) = taken;
    }

    fn drag(&mut self, spot: Spot) {
        let taken = match self.unit {
            Unit::Char => return self.head = spot,
            Unit::Word => self.word_at(spot),
            Unit::Block => self.block_at(spot),
        };
        if taken.0 < self.origin.0 {
            (self.anchor, self.head) = (self.origin.1, taken.0);
        } else {
            (self.anchor, self.head) = (self.origin.0, taken.1.max(self.origin.1));
        }
    }
}

/// The character boundary in `text` nearest `position`.
fn offset_in(text: &str, layout: &TextLayout, position: Point<Pixels>) -> usize {
    let floor = |mut ix: usize| {
        ix = ix.min(text.len());
        while ix > 0 && !text.is_char_boundary(ix) {
            ix -= 1;
        }
        ix
    };
    match layout.index_for_position(position) {
        Err(ix) => floor(ix),
        Ok(ix) => {
            let ix = floor(ix);
            let next = text[ix..].chars().next().map_or(ix, |c| ix + c.len_utf8());
            match (layout.position_for_index(ix), layout.position_for_index(next)) {
                (Some(a), Some(b)) if (a.y - b.y).abs() < px(1.) && position.x > (a.x + b.x) / 2. => next,
                _ => ix,
            }
        }
    }
}

/// The quote with its text selectable (`waftmail-selectable`): `focus` is what a press focuses
/// and whose focus draws the selection in `colors.0` (else the inactive `colors.1`).
pub fn render_selectable_quote(
    id: impl Into<gpui::ElementId>,
    nodes: &[QuoteNode],
    colors: &QuoteColors,
    state: &QuoteSelect,
    focus: &FocusHandle,
    selection: (Hsla, Hsla),
    window: &Window,
) -> gpui::Stateful<gpui::Div> {
    let color = if focus.is_focused(window) && window.is_window_active() { selection.0 } else { selection.1 };
    state.borrow_mut().blocks.clear();
    let column = quote_column(nodes, colors, Some(&Sel { state: state.clone(), color }));
    let (down, moved, up, out, focus) = (state.clone(), state.clone(), state.clone(), state.clone(), focus.clone());
    column
        .id(id)
        .cursor_text()
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
            let mut st = down.borrow_mut();
            if let Some(spot) = st.spot_at(e.position) {
                st.press(spot, e.click_count, e.modifiers.shift);
                window.focus(&focus, cx);
                window.refresh();
            }
        })
        .on_mouse_move(move |e: &MouseMoveEvent, window, _| {
            let mut st = moved.borrow_mut();
            if !st.dragging {
                return;
            }
            if e.pressed_button != Some(MouseButton::Left) {
                st.dragging = false;
                return;
            }
            if let Some(spot) = st.spot_at(e.position) {
                st.drag(spot);
                window.refresh();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _, _| up.borrow_mut().dragging = false)
        .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, _, _| out.borrow_mut().dragging = false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(nodes: &[QuoteNode], out: &mut Vec<String>) {
        for n in nodes {
            match n {
                QuoteNode::Text(i) => out.push(i.text.clone()),
                QuoteNode::Block { children, .. } => texts(children, out),
            }
        }
    }

    fn selection(blocks: &[&str]) -> QuoteSelection {
        QuoteSelection { blocks: blocks.iter().map(|b| (b.to_string(), None)).collect(), ..Default::default() }
    }

    #[test]
    fn a_drag_selects_across_blocks_and_copies_them_on_lines_of_their_own() {
        let mut s = selection(&["Hello brave world", "第二段", "third"]);
        s.press((0, 6), 1, false);
        s.drag((2, 3));
        assert_eq!(s.selected().as_deref(), Some("brave world\n第二段\nthi"));
        assert_eq!(s.range_in(1, "第二段".len()), 0.."第二段".len());
        // Backwards from where it began, then Shift extends the head.
        s.drag((0, 0));
        assert_eq!(s.selected().as_deref(), Some("Hello "));
        s.press((1, 3), 1, true);
        assert_eq!(s.selected().as_deref(), Some("brave world\n第"));
    }

    #[test]
    fn double_and_triple_clicks_take_words_and_blocks() {
        let mut s = selection(&["Hello brave world", "next block"]);
        s.press((0, 8), 2, false);
        assert_eq!(s.selected().as_deref(), Some("brave"));
        s.drag((1, 1));
        assert_eq!(s.selected().as_deref(), Some("brave world\nnext"));
        s.press((1, 2), 3, false);
        assert_eq!(s.selected().as_deref(), Some("next block"));
        s.press((0, 3), 1, false);
        assert_eq!(s.selected(), None);
    }

    #[test]
    fn quote_blocks_collapse_white_space() {
        let nodes = parse_quote("<p>  Hello <b>big</b>\n world <br> again </p><ul><li>一</li><li>二</li></ul>");
        let mut out = Vec::new();
        texts(&nodes, &mut out);
        assert_eq!(out, vec!["Hello big world\nagain", "一", "二"]);
        let mut out = Vec::new();
        texts(&parse_quote("<div><span><br></span></div><div>a<br></div>"), &mut out);
        assert_eq!(out, vec![" ", "a"]);
    }
}
