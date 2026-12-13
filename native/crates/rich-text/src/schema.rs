//! The compose editor's schema, exactly as TipTap 3.35.1 builds it from the compose window's
//! extensions (StarterKit without link/underline, Underline, Link, TextStyle, Color, TextAlign
//! for headings and paragraphs). Node and mark order is the schema order TipTap produces
//! (recorded in `tests/tiptap/import_expected.webkit.json`); it decides default block types,
//! wrapping choices and mark nesting.

/// Node types in schema order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum NodeType {
    Paragraph,
    Blockquote,
    BulletList,
    CodeBlock,
    Doc,
    HardBreak,
    Heading,
    HorizontalRule,
    ListItem,
    OrderedList,
    Text,
}

pub const ALL_NODE_TYPES: [NodeType; 11] = [
    NodeType::Paragraph,
    NodeType::Blockquote,
    NodeType::BulletList,
    NodeType::CodeBlock,
    NodeType::Doc,
    NodeType::HardBreak,
    NodeType::Heading,
    NodeType::HorizontalRule,
    NodeType::ListItem,
    NodeType::OrderedList,
    NodeType::Text,
];

/// Members of the `block` group, in schema order.
pub const BLOCK_TYPES: [NodeType; 7] = [
    NodeType::Paragraph,
    NodeType::Blockquote,
    NodeType::BulletList,
    NodeType::CodeBlock,
    NodeType::Heading,
    NodeType::HorizontalRule,
    NodeType::OrderedList,
];

const INLINE_TYPES: [NodeType; 2] = [NodeType::HardBreak, NodeType::Text];
const TEXT_ONLY: [NodeType; 1] = [NodeType::Text];
const LIST_ITEM_ONLY: [NodeType; 1] = [NodeType::ListItem];
const PARAGRAPH_ONLY: [NodeType; 1] = [NodeType::Paragraph];

/// The content expressions used by this schema.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Expr {
    /// `block+` (doc, blockquote)
    BlockPlus,
    /// `inline*` (paragraph, heading)
    InlineStar,
    /// `text*` (codeBlock)
    TextStar,
    /// `listItem+` (bulletList, orderedList)
    ListItemPlus,
    /// `paragraph block*` (listItem)
    ParagraphBlockStar,
    /// leaf nodes
    Empty,
}

/// A state in a node type's content automaton (ProseMirror's `ContentMatch`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct ContentMatch {
    pub expr: Expr,
    pub state: u8,
}

impl ContentMatch {
    pub fn edges(&self) -> &'static [NodeType] {
        match (self.expr, self.state) {
            (Expr::BlockPlus, _) => &BLOCK_TYPES,
            (Expr::InlineStar, _) => &INLINE_TYPES,
            (Expr::TextStar, _) => &TEXT_ONLY,
            (Expr::ListItemPlus, _) => &LIST_ITEM_ONLY,
            (Expr::ParagraphBlockStar, 0) => &PARAGRAPH_ONLY,
            (Expr::ParagraphBlockStar, _) => &BLOCK_TYPES,
            (Expr::Empty, _) => &[],
        }
    }

    fn next_state(&self) -> ContentMatch {
        match self.expr {
            Expr::InlineStar | Expr::TextStar | Expr::Empty => *self,
            _ => ContentMatch { expr: self.expr, state: 1 },
        }
    }

    pub fn valid_end(&self) -> bool {
        match self.expr {
            Expr::BlockPlus | Expr::ListItemPlus | Expr::ParagraphBlockStar => self.state == 1,
            _ => true,
        }
    }

    pub fn match_type(&self, t: NodeType) -> Option<ContentMatch> {
        if self.edges().contains(&t) {
            Some(self.next_state())
        } else {
            None
        }
    }

    pub fn match_fragment(&self, frag: &crate::model::Fragment, start: usize, end: usize) -> Option<ContentMatch> {
        let mut cur = *self;
        for i in start..end {
            cur = cur.match_type(frag.child(i).node_type())?;
        }
        Some(cur)
    }

    pub fn match_fragment_all(&self, frag: &crate::model::Fragment) -> Option<ContentMatch> {
        self.match_fragment(frag, 0, frag.child_count())
    }

    pub fn inline_content(&self) -> bool {
        self.edges().first().is_some_and(|t| t.is_inline())
    }

    /// The first type that can be created here without attributes (not text).
    pub fn default_type(&self) -> Option<NodeType> {
        self.edges().iter().copied().find(|t| !t.is_text())
    }

    pub fn compatible(&self, other: &ContentMatch) -> bool {
        self.edges().iter().any(|t| other.edges().contains(t))
    }

    /// ProseMirror's `ContentMatch.fillBefore`.
    pub fn fill_before(&self, after: &crate::model::Fragment, to_end: bool, start_index: usize) -> Option<crate::model::Fragment> {
        use crate::model::{Fragment, Node};
        let mut seen: Vec<ContentMatch> = vec![*self];
        fn search(
            m: ContentMatch,
            types: Vec<NodeType>,
            after: &Fragment,
            to_end: bool,
            start_index: usize,
            seen: &mut Vec<ContentMatch>,
        ) -> Option<Fragment> {
            if let Some(finished) = m.match_fragment(after, start_index, after.child_count()) {
                if !to_end || finished.valid_end() {
                    let nodes: Vec<Node> = types.iter().map(|t| Node::create_and_fill(*t)).collect();
                    return Some(Fragment::from_vec(nodes));
                }
            }
            for &t in m.edges() {
                let next = m.match_type(t).unwrap();
                if !t.is_text() && !seen.contains(&next) {
                    seen.push(next);
                    let mut tys = types.clone();
                    tys.push(t);
                    if let Some(found) = search(next, tys, after, to_end, start_index, seen) {
                        return Some(found);
                    }
                }
            }
            None
        }
        search(*self, Vec::new(), after, to_end, start_index, &mut seen)
    }

    /// ProseMirror's `ContentMatch.findWrapping`: the node types to wrap `target` in so that it
    /// can be placed here.
    pub fn find_wrapping(&self, target: NodeType) -> Option<Vec<NodeType>> {
        struct Active {
            m: ContentMatch,
            ty: Option<NodeType>,
            via: Option<usize>,
        }
        let mut seen: Vec<NodeType> = Vec::new();
        let mut active: Vec<Active> = vec![Active { m: *self, ty: None, via: None }];
        let mut head = 0;
        while head < active.len() {
            let cur_idx = head;
            head += 1;
            let m = active[cur_idx].m;
            if m.match_type(target).is_some() {
                let mut result = Vec::new();
                let mut obj = cur_idx;
                while let Some(t) = active[obj].ty {
                    result.push(t);
                    obj = active[obj].via.unwrap();
                }
                result.reverse();
                return Some(result);
            }
            for &t in m.edges() {
                let next = m.match_type(t).unwrap();
                if !t.is_leaf() && !seen.contains(&t) && (active[cur_idx].ty.is_none() || next.valid_end()) {
                    active.push(Active { m: t.content_match(), ty: Some(t), via: Some(cur_idx) });
                    seen.push(t);
                }
            }
        }
        None
    }
}

impl NodeType {
    pub fn name(self) -> &'static str {
        match self {
            NodeType::Paragraph => "paragraph",
            NodeType::Blockquote => "blockquote",
            NodeType::BulletList => "bulletList",
            NodeType::CodeBlock => "codeBlock",
            NodeType::Doc => "doc",
            NodeType::HardBreak => "hardBreak",
            NodeType::Heading => "heading",
            NodeType::HorizontalRule => "horizontalRule",
            NodeType::ListItem => "listItem",
            NodeType::OrderedList => "orderedList",
            NodeType::Text => "text",
        }
    }

    pub fn from_name(name: &str) -> Option<NodeType> {
        ALL_NODE_TYPES.iter().copied().find(|t| t.name() == name)
    }

    pub fn content_match(self) -> ContentMatch {
        let expr = match self {
            NodeType::Doc | NodeType::Blockquote => Expr::BlockPlus,
            NodeType::Paragraph | NodeType::Heading => Expr::InlineStar,
            NodeType::CodeBlock => Expr::TextStar,
            NodeType::BulletList | NodeType::OrderedList => Expr::ListItemPlus,
            NodeType::ListItem => Expr::ParagraphBlockStar,
            NodeType::HardBreak | NodeType::HorizontalRule | NodeType::Text => Expr::Empty,
        };
        ContentMatch { expr, state: 0 }
    }

    pub fn is_text(self) -> bool {
        self == NodeType::Text
    }
    pub fn is_inline(self) -> bool {
        matches!(self, NodeType::Text | NodeType::HardBreak)
    }
    pub fn is_block(self) -> bool {
        !self.is_inline()
    }
    pub fn is_leaf(self) -> bool {
        self.content_match().expr == Expr::Empty
    }
    pub fn is_atom(self) -> bool {
        self.is_leaf()
    }
    pub fn inline_content(self) -> bool {
        self.content_match().inline_content()
    }
    pub fn is_textblock(self) -> bool {
        self.is_block() && self.inline_content()
    }
    pub fn is_in_group(self, group: &str) -> bool {
        match group {
            "block" => BLOCK_TYPES.contains(&self),
            "inline" => self.is_inline(),
            "list" => matches!(self, NodeType::BulletList | NodeType::OrderedList),
            _ => false,
        }
    }
    pub fn is_list(self) -> bool {
        matches!(self, NodeType::BulletList | NodeType::OrderedList)
    }
    pub fn defining(self) -> bool {
        matches!(self, NodeType::Blockquote | NodeType::CodeBlock | NodeType::Heading | NodeType::ListItem)
    }
    pub fn isolating(self) -> bool {
        false
    }
    pub fn is_code(self) -> bool {
        self == NodeType::CodeBlock
    }
    pub fn whitespace_pre(self) -> bool {
        self == NodeType::CodeBlock
    }
    pub fn selectable(self) -> bool {
        self != NodeType::HardBreak
    }
    /// `NodeType.allowsMarkType`: only inline-content nodes other than the code block take marks.
    pub fn allows_marks(self) -> bool {
        matches!(self, NodeType::Paragraph | NodeType::Heading)
    }
    pub fn allows_mark_type(self, _m: MarkType) -> bool {
        self.allows_marks()
    }
    pub fn compatible_content(self, other: NodeType) -> bool {
        self == other || self.content_match().compatible(&other.content_match())
    }
    pub fn valid_content(self, frag: &crate::model::Fragment) -> bool {
        let Some(result) = self.content_match().match_fragment_all(frag) else { return false };
        if !result.valid_end() {
            return false;
        }
        if !self.allows_marks() {
            for i in 0..frag.child_count() {
                if !frag.child(i).marks().is_empty() {
                    return false;
                }
            }
        }
        true
    }
}

/// Mark types in rank order (outermost first when serialized).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum MarkType {
    Link,
    TextStyle,
    Bold,
    Code,
    Italic,
    Strike,
    Underline,
}

pub const ALL_MARK_TYPES: [MarkType; 7] = [
    MarkType::Link,
    MarkType::TextStyle,
    MarkType::Bold,
    MarkType::Code,
    MarkType::Italic,
    MarkType::Strike,
    MarkType::Underline,
];

impl MarkType {
    pub fn name(self) -> &'static str {
        match self {
            MarkType::Link => "link",
            MarkType::TextStyle => "textStyle",
            MarkType::Bold => "bold",
            MarkType::Code => "code",
            MarkType::Italic => "italic",
            MarkType::Strike => "strike",
            MarkType::Underline => "underline",
        }
    }
    pub fn from_name(name: &str) -> Option<MarkType> {
        ALL_MARK_TYPES.iter().copied().find(|t| t.name() == name)
    }
    pub fn rank(self) -> usize {
        self as usize
    }
    /// `MarkType.excludes`: code excludes every mark (`excludes: '_'`); the others only
    /// themselves.
    pub fn excludes(self, other: MarkType) -> bool {
        self == MarkType::Code || self == other
    }
    /// All marks of this schema are inclusive (Link sets `inclusive` to `autolink`, true here).
    pub fn inclusive(self) -> bool {
        true
    }
    /// TipTap's `keepOnSplit` (splittable marks): every mark except the link.
    pub fn keep_on_split(self) -> bool {
        self != MarkType::Link
    }
}
