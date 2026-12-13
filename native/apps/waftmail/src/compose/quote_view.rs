//! The expanded reply quote (`.waftmail-reply-quote-preview`, index.css): the quote's sanitized
//! HTML drawn as blocks of styled text. Paragraphs get `margin: .35em 0`, nested quotes a 2px
//! bar, 10px indent, ink-3 text and 6px margins, lists 18px of indent with disc or decimal
//! markers, `pre` a washed box, links accent-coloured and underlined, table cells a 1px border
//! and 4px 8px padding. Everything else is as Tailwind's preflight leaves it: headings are
//! plain text, block margins zero. Vertical margins collapse between siblings and through
//! blocks without padding, as CSS does. Approximate: table columns are equal-width (no
//! auto table layout), `code` keeps the body size, text can't be selected.

use std::ops::Range;

use gpui::{div, prelude::*, px, AnyElement, FontStyle, FontWeight, Rgba, StrikethroughStyle, StyledText, TextRun, UnderlineStyle};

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

const SIZE: f32 = 12.5;
const LINE: f32 = 12.5 * 1.625;
/// `.35em` at 12.5px.
const P_MARGIN: f32 = 12.5 * 0.35;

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

fn build_children(nodes: &[QuoteNode], colors: &QuoteColors, ink: Rgba, mono: bool) -> (Vec<AnyElement>, f32, f32) {
    let built: Vec<Built> = nodes.iter().map(|n| build(n, colors, ink, mono)).collect();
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

fn build(node: &QuoteNode, colors: &QuoteColors, ink: Rgba, mono: bool) -> Built {
    match node {
        QuoteNode::Text(inline) => {
            let runs = runs_for(inline, ink, colors.accent_text, mono);
            let text = StyledText::new(inline.text.clone()).with_runs(runs);
            let mut d = div().text_color(ink);
            if mono {
                d = d.text_size(px(12.)).whitespace_nowrap();
            }
            Built { el: d.child(text).into_any_element(), mt: 0., mb: 0. }
        }
        QuoteNode::Block { kind, children } => {
            let child_ink = if *kind == Kind::Quote { colors.nested_ink } else { ink };
            let child_mono = mono || *kind == Kind::Pre;
            let (els, first_mt, last_mb) = build_children(children, colors, child_ink, child_mono);
            let column = || div().flex().flex_col().min_w_0();
            match kind {
                Kind::Paragraph => Built {
                    el: column().children(els).into_any_element(),
                    mt: P_MARGIN.max(first_mt),
                    mb: P_MARGIN.max(last_mb),
                },
                // Margins pass through blocks with no top or bottom border or padding.
                Kind::Plain | Kind::Row => {
                    let el = if *kind == Kind::Row { div().flex().w_full().children(els) } else { column().children(els) };
                    Built { el: el.into_any_element(), mt: first_mt, mb: last_mb }
                }
                Kind::Quote => Built {
                    el: column().border_l(px(2.)).border_color(colors.border_strong).pl(px(10.)).children(els).into_any_element(),
                    mt: 6f32.max(first_mt),
                    mb: 6f32.max(last_mb),
                },
                Kind::List { .. } => {
                    Built { el: column().pl(px(18.)).children(els).into_any_element(), mt: first_mt, mb: last_mb }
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
                                .left(px(-18.))
                                .w(px(14.))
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
    let (els, first_mt, last_mb) = build_children(nodes, colors, colors.ink, false);
    div()
        .flex()
        .flex_col()
        .text_size(px(SIZE))
        .line_height(px(LINE))
        .child(exact_gap(first_mt))
        .children(els)
        .child(exact_gap(last_mb))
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
