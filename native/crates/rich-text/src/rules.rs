//! StarterKit's input rules and paste rules (TipTap `InputRule`/`PasteRule`), with the regular
//! expressions written out as matchers (the patterns use look-ahead, which Rust's regex crates
//! either lack or would be a new dependency for).

use crate::commands::AttrsArg;
use crate::html::dom::is_js_space;
use crate::model::{Attrs, Fragment, Mark, Node, ResolvedPos};
use crate::schema::{MarkType, NodeType};
use crate::state::Transaction;
use crate::transform::{can_join, find_wrapping};

/// A rule match: `full` is `match[0]`, `groups` the capture groups (`match[1..]`, `None` for
/// groups that did not take part), `index` the byte offset of the match in the text.
#[derive(Clone, Debug)]
pub struct RuleMatch {
    pub full: String,
    pub groups: Vec<Option<String>>,
    pub index: usize,
    /// Extra data (the link's href for the URL paste rule).
    pub href: Option<String>,
}

impl RuleMatch {
    fn last_group(&self) -> Option<&str> {
        self.groups.last().and_then(|g| g.as_deref())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputRule {
    Heading(u8),
    Blockquote,
    BulletList,
    OrderedList,
    CodeBlockBacktick,
    CodeBlockTilde,
    HorizontalRule,
    BoldStar,
    BoldUnderscore,
    ItalicStar,
    ItalicUnderscore,
    Strike,
    Code,
}

/// The rules in the order TipTap's input-rule plugin tries them.
pub const INPUT_RULES: &[InputRule] = &[
    InputRule::Strike,
    InputRule::OrderedList,
    InputRule::ItalicStar,
    InputRule::ItalicUnderscore,
    InputRule::HorizontalRule,
    InputRule::Heading(1),
    InputRule::Heading(2),
    InputRule::Heading(3),
    InputRule::Heading(4),
    InputRule::Heading(5),
    InputRule::Heading(6),
    InputRule::CodeBlockBacktick,
    InputRule::CodeBlockTilde,
    InputRule::Code,
    InputRule::BulletList,
    InputRule::Blockquote,
    InputRule::BoldStar,
    InputRule::BoldUnderscore,
];

fn is_s(c: char) -> bool {
    is_js_space(c)
}

/// `^\s*X\s$`-style: optional leading whitespace, a body, one whitespace at the end.
fn whole(text: &str) -> Option<RuleMatch> {
    Some(RuleMatch { full: text.to_string(), groups: Vec::new(), index: 0, href: None })
}

/// `(?:^|\s)(D(?!\s+D)((?:[^C]+))D(?!\s+D))$` — the bold/italic/strike input rules.
fn delimited_at_end(text: &str, delim: &str) -> Option<RuleMatch> {
    let dc = delim.chars().next().unwrap();
    if !text.ends_with(delim) {
        return None;
    }
    let body_end = text.len() - delim.len();
    let before = &text[..body_end];
    let inner_start = before.rfind(dc).map(|i| i + dc.len_utf8()).unwrap_or(0);
    let inner = &before[inner_start..];
    if inner.is_empty() || inner.chars().all(is_s) {
        return None;
    }
    if !before[..inner_start].ends_with(delim) {
        return None;
    }
    let open = inner_start - delim.len();
    let lead = before[..open].chars().next_back();
    let start = match lead {
        None => open,
        Some(c) if is_s(c) => open - c.len_utf8(),
        Some(_) => return None,
    };
    Some(RuleMatch {
        full: text[start..].to_string(),
        groups: vec![Some(text[open..].to_string()), Some(inner.to_string())],
        index: start,
        href: None,
    })
}

impl InputRule {
    pub fn find(self, text: &str) -> Option<RuleMatch> {
        match self {
            InputRule::Heading(level) => {
                let hashes = text.chars().take_while(|c| *c == '#').count();
                let rest = &text[hashes..];
                let mut rc = rest.chars();
                let ok = (1..=level as usize).contains(&hashes) && rc.next().is_some_and(is_s) && rc.next().is_none();
                if !ok {
                    return None;
                }
                Some(RuleMatch { full: text.to_string(), groups: vec![Some("#".repeat(hashes))], index: 0, href: None })
            }
            InputRule::Blockquote => {
                let t = text.trim_start_matches(is_s);
                let mut c = t.chars();
                if c.next() == Some('>') && c.next().is_some_and(is_s) && c.next().is_none() {
                    whole(text)
                } else {
                    None
                }
            }
            InputRule::BulletList => {
                let t = text.trim_start_matches(is_s);
                let mut c = t.chars();
                let m = c.next();
                if matches!(m, Some('-' | '+' | '*')) && c.next().is_some_and(is_s) && c.next().is_none() {
                    Some(RuleMatch { full: text.to_string(), groups: vec![m.map(|c| c.to_string())], index: 0, href: None })
                } else {
                    None
                }
            }
            InputRule::OrderedList => {
                let digits = text.chars().take_while(|c| c.is_ascii_digit()).count();
                if digits == 0 {
                    return None;
                }
                let mut c = text[digits..].chars();
                if c.next() == Some('.') && c.next().is_some_and(is_s) && c.next().is_none() {
                    Some(RuleMatch { full: text.to_string(), groups: vec![Some(text[..digits].to_string())], index: 0, href: None })
                } else {
                    None
                }
            }
            InputRule::CodeBlockBacktick | InputRule::CodeBlockTilde => {
                let fence = if self == InputRule::CodeBlockBacktick { "```" } else { "~~~" };
                let rest = text.strip_prefix(fence)?;
                let lang_len = rest.chars().take_while(|c| c.is_ascii_lowercase()).count();
                let mut c = rest[lang_len..].chars();
                if c.next().is_some_and(|ch| is_s(ch) || ch == '\n') && c.next().is_none() {
                    let lang = if lang_len > 0 { Some(rest[..lang_len].to_string()) } else { None };
                    Some(RuleMatch { full: text.to_string(), groups: vec![lang], index: 0, href: None })
                } else {
                    None
                }
            }
            InputRule::HorizontalRule => {
                let ok = text == "---" || text == "—-" || {
                    let mut c = text.chars();
                    let a: String = c.by_ref().take(3).collect();
                    (a == "___" || a == "***") && c.next().is_some_and(is_s) && c.next().is_none()
                };
                if ok {
                    whole(text)
                } else {
                    None
                }
            }
            InputRule::BoldStar => delimited_at_end(text, "**"),
            InputRule::BoldUnderscore => delimited_at_end(text, "__"),
            InputRule::ItalicStar => delimited_at_end(text, "*"),
            InputRule::ItalicUnderscore => delimited_at_end(text, "_"),
            InputRule::Strike => delimited_at_end(text, "~~"),
            InputRule::Code => {
                // `([^`]+)`(?!`)$, not preceded by another backtick.
                if !text.ends_with('`') {
                    return None;
                }
                let before = &text[..text.len() - 1];
                let open = before.rfind('`')?;
                let inner = &before[open + 1..];
                if inner.is_empty() {
                    return None;
                }
                if open > 0 && text.as_bytes()[open - 1] == b'`' {
                    return None;
                }
                Some(RuleMatch {
                    full: text[open..].to_string(),
                    groups: vec![Some(inner.to_string())],
                    index: open,
                    href: None,
                })
            }
        }
    }

    /// The rule's handler, run on the rule transaction. `false` means `null` (rule declined).
    pub fn handle(self, tr: &mut Transaction, from: usize, to: usize, m: &RuleMatch) -> bool {
        match self {
            InputRule::Heading(level) => textblock_type_rule(tr, from, to, NodeType::Heading, AttrsArg::empty().level(level)),
            InputRule::CodeBlockBacktick | InputRule::CodeBlockTilde => {
                let lang = m.groups.first().cloned().flatten();
                textblock_type_rule(tr, from, to, NodeType::CodeBlock, AttrsArg::empty().language(lang))
            }
            InputRule::Blockquote => wrapping_rule(tr, from, to, NodeType::Blockquote, Attrs::default(), None),
            InputRule::BulletList => wrapping_rule(tr, from, to, NodeType::BulletList, Attrs::default(), None),
            InputRule::OrderedList => {
                let n: f64 = m.groups[0].as_deref().unwrap_or("1").parse().unwrap_or(f64::NAN);
                let attrs = Attrs { start: n, ..Attrs::default() };
                wrapping_rule(tr, from, to, NodeType::OrderedList, attrs, Some(n))
            }
            InputRule::HorizontalRule => {
                let start = from;
                let end = to;
                let insertion_start = start - 1;
                let map_from = tr.steps.len();
                tr.insert(insertion_start, Fragment::from_node(Node::leaf(NodeType::HorizontalRule)));
                let mapping = tr.mapping.slice(map_from);
                let (a, b) = (mapping.map(start, 1), mapping.map(end, 1));
                tr.delete(a, b);
                true
            }
            InputRule::BoldStar | InputRule::BoldUnderscore => mark_rule(tr, from, to, m, Mark::new(MarkType::Bold)),
            InputRule::ItalicStar | InputRule::ItalicUnderscore => mark_rule(tr, from, to, m, Mark::new(MarkType::Italic)),
            InputRule::Strike => mark_rule(tr, from, to, m, Mark::new(MarkType::Strike)),
            InputRule::Code => mark_rule(tr, from, to, m, Mark::new(MarkType::Code)),
        }
    }
}

fn textblock_type_rule(tr: &mut Transaction, from: usize, to: usize, t: NodeType, attrs: AttrsArg) -> bool {
    let rstart = tr.doc.resolve(from);
    let d = rstart.depth;
    if d == 0 || !rstart.node(d - 1).can_replace_with(rstart.index(d - 1), rstart.index_after(d - 1), t, None) {
        return false;
    }
    tr.delete(from, to);
    // `setBlockType(from, from, type, attrs)`.
    let doc = tr.doc.clone();
    let mut targets = Vec::new();
    doc.nodes_between(from, from, &mut |node, pos, _, _| {
        if node.is_textblock() {
            targets.push((node.clone(), pos));
            return false;
        }
        true
    });
    for (node, pos) in targets {
        if attrs.has_markup(&node, t) {
            continue;
        }
        let rpos = tr.doc.resolve(pos);
        let index = rpos.index_here();
        if !rpos.parent().can_replace_with(index, index + 1, t, None) {
            continue;
        }
        let created = attrs.create(t);
        crate::commands::set_block_type_at(tr, pos, &node, t, created);
    }
    true
}

fn wrapping_rule(tr: &mut Transaction, from: usize, to: usize, t: NodeType, attrs: Attrs, ordered_start: Option<f64>) -> bool {
    tr.delete(from, to);
    let rstart = tr.doc.resolve(from);
    let Some(range) = rstart.block_range(None, None) else { return false };
    let Some(wrapping) = find_wrapping(&range, t, attrs, None) else { return false };
    tr.wrap(&range, &wrapping);
    let before = tr.doc.resolve(from - 1).node_before();
    if let Some(before) = before {
        if before.node_type() == t && can_join(&tr.doc, from - 1) {
            let pred_ok = match ordered_start {
                None => true,
                Some(n) => before.child_count() as f64 + before.attrs().start == n,
            };
            if pred_ok {
                tr.join(from - 1, 1);
            }
        }
    }
    true
}

/// `getMarksBetween(from, to, doc)` as (mark, from, to).
pub fn marks_between(doc: &Node, from: usize, to: usize) -> Vec<(Mark, usize, usize)> {
    let mut out = Vec::new();
    if from == to {
        let r = doc.resolve(from);
        for m in r.marks() {
            let range = mark_range(&r, m.kind, &m);
            if let Some((f, t)) = range {
                out.push((m.clone(), f, t));
            }
        }
    } else {
        doc.nodes_between(from, to, &mut |node, pos, _, _| {
            if node.is_text() || node.is_inline() {
                for m in node.marks() {
                    out.push((m.clone(), pos, pos + node.node_size()));
                }
            }
            true
        });
    }
    out
}

/// TipTap's `getMarkRange($pos, type, attrs)`.
fn mark_range(rpos: &ResolvedPos, kind: MarkType, mark: &Mark) -> Option<(usize, usize)> {
    let parent = rpos.parent();
    let start = parent.child_after(rpos.parent_offset);
    let mut start_node = start.0.clone();
    let mut start_index = start.1;
    let mut start_offset = start.2;
    if start_node.as_ref().is_none_or(|n| !n.marks().iter().any(|m| m.kind == kind)) {
        let before = parent.child_before(rpos.parent_offset);
        start_node = before.0;
        start_index = before.1;
        start_offset = before.2;
    }
    let node = start_node?;
    if !node.marks().iter().any(|m| m.kind == kind && m == mark) {
        return None;
    }
    let mut start_pos = rpos.start(rpos.depth) + start_offset;
    let mut end_index = start_index + 1;
    let mut end_pos = start_pos + node.node_size();
    while start_index > 0 && parent.child(start_index - 1).marks().contains(mark) {
        start_index -= 1;
        start_pos -= parent.child(start_index).node_size();
    }
    while end_index < parent.child_count() && parent.child(end_index).marks().contains(mark) {
        end_pos += parent.child(end_index).node_size();
        end_index += 1;
    }
    Some((start_pos, end_pos))
}

fn mark_rule(tr: &mut Transaction, from: usize, to: usize, m: &RuleMatch, mark: Mark) -> bool {
    let Some(capture) = m.last_group().map(str::to_string) else { return true };
    let full = &m.full;
    let start_spaces = full.char_indices().find(|(_, c)| !is_s(*c)).map(|(i, _)| i).unwrap_or(0);
    let text_start = from + full.find(capture.as_str()).unwrap_or(0);
    let text_end = text_start + capture.len();
    let excluded = marks_between(&tr.doc, from, to)
        .into_iter()
        .filter(|(mk, _, _)| mk.kind != mark.kind && mk.kind.excludes(mark.kind))
        .any(|(_, _, t)| t > text_start);
    if excluded {
        return false;
    }
    if text_end < to {
        tr.delete(text_end, to);
    }
    if text_start > from {
        tr.delete(from + start_spaces, text_start);
    }
    let mark_end = from + start_spaces + capture.len();
    tr.add_mark(from + start_spaces, mark_end, mark.clone());
    tr.remove_stored_mark(mark.kind);
    true
}

/// `getTextContentFromNodes($from)`: the textblock's text before the position.
pub fn text_before(rpos: &ResolvedPos) -> String {
    let mut out = String::new();
    let end = rpos.parent_offset;
    let start = end.saturating_sub(500);
    rpos.parent().nodes_between(start, end, &mut |node, pos, _, _| {
        if node.is_text() {
            let take = end.saturating_sub(pos).min(node.text_str().len());
            let mut cut = take;
            while !node.text_str().is_char_boundary(cut) {
                cut -= 1;
            }
            out.push_str(&node.text_str()[..cut]);
        } else if node.is_atom() {
            let t = node.text_content();
            out.push_str(if t.is_empty() { "%leaf%" } else { &t });
        } else {
            let t = node.text_content();
            let take = end.saturating_sub(pos).min(t.len());
            out.push_str(&t[..take]);
        }
        true
    });
    out
}

/// `matchesDocument($from, match, text)`.
pub fn matches_document(rpos: &ResolvedPos, m: &RuleMatch, text: &str) -> bool {
    let doc_len = m.full.len() as isize - text.len() as isize;
    if doc_len <= 0 {
        return true;
    }
    let doc_len = doc_len as usize;
    if rpos.parent_offset < doc_len {
        return false;
    }
    let start = rpos.parent_offset - doc_len;
    if clamp_boundary(rpos.parent(), start) != start {
        return false;
    }
    let between = rpos.parent().text_between(start, rpos.parent_offset, None, None);
    m.full.get(..doc_len).is_some_and(|prefix| between == prefix)
}

// ---------------------------------------------------------------------------------------------
// Paste rules

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PasteRule {
    Url,
    Strike,
    ItalicStar,
    ItalicUnderscore,
    Code,
    BoldStar,
    BoldUnderscore,
}

pub const PASTE_RULES: &[PasteRule] = &[
    PasteRule::Url,
    PasteRule::Strike,
    PasteRule::ItalicStar,
    PasteRule::ItalicUnderscore,
    PasteRule::Code,
    PasteRule::BoldStar,
    PasteRule::BoldUnderscore,
];

/// Global matches of `(?:^|\s)(D(?!\s+D)((?:[^C]+))D(?!\s+D))`.
fn delimited_all(text: &str, delim: &str) -> Vec<RuleMatch> {
    let dc = delim.chars().next().unwrap();
    let mut out = Vec::new();
    let mut search = 0;
    'outer: while search <= text.len() {
        // Find the leftmost position where the pattern matches.
        let mut i = search;
        while i <= text.len() {
            if !text.is_char_boundary(i) {
                i += 1;
                continue;
            }
            // Leading (?:^|\s).
            let (open, start) = if i == 0 && text.starts_with(delim) {
                (0, 0)
            } else {
                let Some(c) = text[i..].chars().next() else { break };
                if !is_s(c) || !text[i + c.len_utf8()..].starts_with(delim) {
                    i += text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                    continue;
                }
                (i + c.len_utf8(), i)
            };
            let inner_start = open + delim.len();
            let inner_len = text[inner_start..].find(dc).unwrap_or(text.len() - inner_start);
            let inner = &text[inner_start..inner_start + inner_len];
            let close = inner_start + inner_len;
            let ok = !inner.is_empty() && !inner.chars().all(is_s) && text[close..].starts_with(delim) && {
                // (?!\s+D) after the closing delimiter.
                let after = &text[close + delim.len()..];
                let ws = after.chars().take_while(|c| is_s(*c)).map(|c| c.len_utf8()).sum::<usize>();
                !(ws > 0 && after[ws..].starts_with(delim))
            };
            if ok {
                let end = close + delim.len();
                out.push(RuleMatch {
                    full: text[start..end].to_string(),
                    groups: vec![Some(text[open..end].to_string()), Some(inner.to_string())],
                    index: start,
                    href: None,
                });
                search = end;
                continue 'outer;
            }
            i += text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        }
        break;
    }
    out
}

impl PasteRule {
    pub fn find_all(self, text: &str) -> Vec<RuleMatch> {
        match self {
            PasteRule::Url => crate::linkify::find(text)
                .into_iter()
                .filter(|l| crate::html::parse::is_allowed_uri(&l.value))
                .filter(|l| crate::linkify::should_auto_link(&l.value))
                .map(|l| RuleMatch { full: l.value.clone(), groups: Vec::new(), index: l.start, href: Some(l.href) })
                .collect(),
            PasteRule::Strike => delimited_all(text, "~~"),
            PasteRule::ItalicStar => delimited_all(text, "*"),
            PasteRule::ItalicUnderscore => delimited_all(text, "_"),
            PasteRule::BoldStar => delimited_all(text, "**"),
            PasteRule::BoldUnderscore => delimited_all(text, "__"),
            PasteRule::Code => {
                let mut out = Vec::new();
                let b = text.as_bytes();
                let mut i = 0;
                while i < b.len() {
                    if b[i] == b'`' {
                        if let Some(rel) = text[i + 1..].find('`') {
                            let close = i + 1 + rel;
                            let inner = &text[i + 1..close];
                            let next_is_tick = b.get(close + 1) == Some(&b'`');
                            if !inner.is_empty() && !next_is_tick {
                                if !(i > 0 && b[i - 1] == b'`') {
                                    out.push(RuleMatch {
                                        full: text[i..=close].to_string(),
                                        groups: vec![Some(inner.to_string())],
                                        index: i,
                                        href: None,
                                    });
                                }
                                i = close + 1;
                                continue;
                            }
                        }
                    }
                    i += 1;
                }
                out
            }
        }
    }

    fn mark(self, m: &RuleMatch) -> Mark {
        match self {
            PasteRule::Url => Mark::link(crate::model::LinkAttrs::new(m.href.clone().unwrap_or_default())),
            PasteRule::Strike => Mark::new(MarkType::Strike),
            PasteRule::ItalicStar | PasteRule::ItalicUnderscore => Mark::new(MarkType::Italic),
            PasteRule::Code => Mark::new(MarkType::Code),
            PasteRule::BoldStar | PasteRule::BoldUnderscore => Mark::new(MarkType::Bold),
        }
    }

    /// TipTap's paste-rule `run` over `from..to` of `tr.doc`; `false` if a handler declined.
    pub fn run(self, tr: &mut Transaction, from: usize, to: usize) -> bool {
        let doc = tr.doc.clone();
        let mut jobs: Vec<(usize, usize, RuleMatch, String)> = Vec::new();
        doc.nodes_between(from, to, &mut |node, pos, _, _| {
            if node.node_type().is_code() || !(node.is_text() || node.is_textblock() || node.is_inline()) {
                return true;
            }
            let content_size = node.content().size();
            let resolved_from = from.max(pos);
            let resolved_to = to.min(pos + content_size);
            if resolved_from >= resolved_to {
                return true;
            }
            let text = if node.is_text() {
                node.text_str().to_string()
            } else {
                let a = clamp_boundary(node, resolved_from - pos);
                let b = clamp_boundary(node, resolved_to - pos);
                node.text_between(a, b.max(a), None, Some("\u{fffc}"))
            };
            for m in self.find_all(&text) {
                let start = resolved_from + m.index + 1;
                let end = start + m.full.len();
                jobs.push((start, end, m, text.clone()));
            }
            true
        });
        let mut ok = true;
        let map_from = tr.steps.len();
        for (start, end, m, input) in jobs {
            let mapping = tr.mapping.slice(map_from);
            let range = (mapping.map(start, 1), mapping.map(end, 1));
            if !self.handle(tr, range.0, range.1, &m, &input) {
                ok = false;
            }
        }
        ok
    }

    /// `markPasteRule`'s handler.
    fn handle(self, tr: &mut Transaction, from: usize, to: usize, m: &RuleMatch, input: &str) -> bool {
        let mark = self.mark(m);
        let capture = match self {
            PasteRule::Url => Some(m.full.clone()),
            _ => m.groups.last().cloned().flatten(),
        };
        let Some(capture) = capture else { return true };
        let full = &m.full;
        let start_spaces = full.char_indices().find(|(_, c)| !is_s(*c)).map(|(i, _)| i).unwrap_or(0);
        let text_start = from + full.find(capture.as_str()).unwrap_or(0);
        let text_end = text_start + capture.len();
        let excluded = marks_between(&tr.doc, from, to)
            .into_iter()
            .filter(|(mk, _, _)| mk.kind != mark.kind && mk.kind.excludes(mark.kind))
            .any(|(_, _, t)| t > text_start);
        if excluded {
            return false;
        }
        if text_end < to {
            tr.delete(text_end, to);
        }
        if text_start > from {
            tr.delete(from + start_spaces, text_start);
        }
        let mark_end = from + start_spaces + capture.len();
        tr.add_mark(from + start_spaces, mark_end, mark.clone());
        let at_end = m.index + m.full.len() >= input.len();
        if !at_end {
            tr.remove_stored_mark(mark.kind);
        }
        true
    }
}

/// Clamps a content offset of a textblock to a character boundary of the text it falls in.
fn clamp_boundary(node: &Node, offset: usize) -> usize {
    let mut pos = 0;
    for child in node.content().nodes() {
        let size = child.node_size();
        if offset < pos + size {
            if child.is_text() {
                let mut o = offset - pos;
                while !child.text_str().is_char_boundary(o) {
                    o -= 1;
                }
                return pos + o;
            }
            return offset;
        }
        pos += size;
    }
    offset.min(node.content().size())
}
