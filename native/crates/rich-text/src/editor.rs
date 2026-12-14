//! The headless editor: the TipTap editor of the compose window without a view. It owns the
//! state and reproduces what TipTap 3.35.1 does around it — the plugin pipeline
//! (`appendTransaction`: paste rules, autolink, trailing node, clear document), input rules,
//! undo history, the extensions' keymaps in their real order, the native fallbacks for keys
//! the keymaps leave alone, paste and copy.
//!
//! Every public operation mirrors one user action (a key, typed text, a paste) or one host call
//! (`editor.chain().focus().toggleBold().run()`, `getHTML()`, …).

use std::time::{SystemTime, UNIX_EPOCH};

use unicode_segmentation::UnicodeSegmentation;

use crate::clipboard::{parse_from_clipboard, serialize_for_clipboard, ClipboardData};
use crate::commands::{self as cmds, AttrsArg};
use crate::html::{parse_slice, to_html, to_text, ParseOptions};
use crate::model::{Fragment, LinkAttrs, Mark, Node, Slice};
use crate::rules::{self, InputRule, PasteRule, INPUT_RULES};
use crate::schema::{MarkType, NodeType};
use crate::state::{EditorState, InputRuleUndo, Meta, Selection, Transaction};
use crate::transform::{Mapping, Step, Transform};

/// prosemirror-history's `newGroupDelay`.
const NEW_GROUP_DELAY: u64 = 500;
/// prosemirror-history's `depth`.
const HISTORY_DEPTH: usize = 100;

/// A formatting the host can query and toggle (the compose toolbar's buttons and more).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Link,
    BulletList,
    OrderedList,
    Blockquote,
    CodeBlock,
    Heading(u8),
    Paragraph,
}

/// What a key press did: `handled` when the editor consumed it (the browser's
/// `defaultPrevented`), `emulated` names the native editing the platform would do otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyOutcome {
    pub handled: bool,
    pub emulated: Option<&'static str>,
}

/// A key press, described like a DOM `KeyboardEvent` on macOS (US layout).
#[derive(Clone, Debug, PartialEq)]
pub struct KeyEvent {
    /// `event.key`: what the key produces with the modifiers held.
    pub key: String,
    /// `w3c-keyname`'s `base[keyCode]`: the key's unshifted name.
    pub code_base: String,
    /// `w3c-keyname`'s `shift[keyCode]`: the key's shifted name.
    pub code_shift: String,
    pub meta: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

const NAMED_KEYS: &[&str] = &[
    "Enter", "Backspace", "Delete", "Tab", "Escape", "ArrowLeft", "ArrowUp", "ArrowRight", "ArrowDown", "Home", "End", "PageUp", "PageDown",
];

fn shifted_digit(d: char) -> char {
    match d {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        _ => ')',
    }
}

/// What macOS (US layout) reports as `key` with Option held.
fn option_char(c: char) -> Option<&'static str> {
    Some(match c {
        '0' => "º",
        '1' => "¡",
        '2' => "™",
        '3' => "£",
        '4' => "¢",
        '5' => "∞",
        '6' => "§",
        '7' => "¶",
        '8' => "•",
        '9' => "ª",
        'a' => "å",
        'b' => "∫",
        'c' => "ç",
        'd' => "∂",
        'e' => "Dead",
        'f' => "ƒ",
        'z' => "Ω",
        'h' => "˙",
        'k' => "˚",
        'l' => "¬",
        'r' => "®",
        's' => "ß",
        'j' => "∆",
        _ => return None,
    })
}

impl KeyEvent {
    /// Builds the event for a spec like `"Mod-Shift-7"`, `"Backspace"` or `"Alt-Backspace"`
    /// (`Mod` is Command, as on macOS).
    pub fn from_spec(spec: &str) -> KeyEvent {
        let mut parts: Vec<&str> = spec.split('-').collect();
        let mut base = parts.pop().unwrap_or("").to_string();
        if base.is_empty() && parts.last() == Some(&"") {
            parts.pop();
            base = "-".into();
        }
        let mods: Vec<String> = parts.iter().map(|p| p.to_ascii_lowercase()).collect();
        let has = |m: &str| mods.iter().any(|x| x == m);
        let meta = has("mod") || has("meta") || has("cmd");
        let ctrl = has("ctrl");
        let alt = has("alt");
        let shift = has("shift");
        let (key, code_base, code_shift);
        if base == "Space" {
            key = " ".to_string();
            code_base = " ".to_string();
            code_shift = " ".to_string();
        } else if NAMED_KEYS.contains(&base.as_str()) {
            key = base.clone();
            code_base = base.clone();
            code_shift = base.clone();
        } else {
            let c = base.chars().next().unwrap_or(' ');
            if c.is_ascii_alphabetic() {
                let lower = c.to_ascii_lowercase();
                code_base = lower.to_string();
                code_shift = lower.to_ascii_uppercase().to_string();
                key = if alt {
                    option_char(lower).map(str::to_string).unwrap_or(lower.to_string())
                } else if shift {
                    code_shift.clone()
                } else {
                    code_base.clone()
                };
            } else if c.is_ascii_digit() {
                code_base = c.to_string();
                code_shift = shifted_digit(c).to_string();
                key = if alt {
                    option_char(c).map(str::to_string).unwrap_or(c.to_string())
                } else if shift {
                    code_shift.clone()
                } else {
                    code_base.clone()
                };
            } else {
                key = base.clone();
                code_base = base.clone();
                code_shift = base.clone();
            }
        }
        KeyEvent { key, code_base, code_shift, meta, ctrl, alt, shift }
    }

    /// `w3c-keyname`'s `keyName(event)` on macOS.
    fn name(&self) -> String {
        let ignore_key = self.meta && self.shift && !self.ctrl && !self.alt || self.key == "Unidentified" || self.key.is_empty();
        if !ignore_key {
            return self.key.clone();
        }
        let from_code = if self.shift { &self.code_shift } else { &self.code_base };
        if from_code.is_empty() {
            self.key.clone()
        } else {
            from_code.clone()
        }
    }

    fn modifiers(&self, name: &str, with_shift: bool) -> String {
        let mut n = name.to_string();
        if self.alt {
            n = format!("Alt-{n}");
        }
        if self.ctrl {
            n = format!("Ctrl-{n}");
        }
        if self.meta {
            n = format!("Meta-{n}");
        }
        if with_shift && self.shift {
            n = format!("Shift-{n}");
        }
        n
    }

    /// The binding names prosemirror-keymap tries for this event, in order.
    fn candidates(&self) -> Vec<String> {
        let name = self.name();
        let mut out = vec![self.modifiers(&name, true)];
        if name.chars().count() == 1 && name != " " {
            if self.shift {
                out.push(self.modifiers(&name, false));
            }
            if (self.alt || self.meta || self.ctrl) && !self.code_base.is_empty() && self.code_base != name {
                out.push(self.modifiers(&self.code_base, true));
            }
        }
        out
    }

    fn base_key(&self) -> &str {
        &self.code_base
    }
}

/// prosemirror-keymap's `normalizeKeyName` with `Mod` = Meta (macOS).
fn normalize_key_name(name: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    // split(/-(?!$)/)
    let mut start = 0;
    let bytes = name.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'-' && i + 1 < bytes.len() && i >= start {
            parts.push(&name[start..i]);
            start = i + 1;
        }
    }
    parts.push(&name[start..]);
    let mut result = parts.pop().unwrap_or("").to_string();
    if result == "Space" {
        result = " ".into();
    }
    let (mut alt, mut ctrl, mut shift, mut meta) = (false, false, false, false);
    for m in parts {
        match m.to_ascii_lowercase().as_str() {
            "cmd" | "meta" | "m" | "mod" => meta = true,
            "a" | "alt" => alt = true,
            "c" | "ctrl" | "control" => ctrl = true,
            "s" | "shift" => shift = true,
            _ => {}
        }
    }
    if alt {
        result = format!("Alt-{result}");
    }
    if ctrl {
        result = format!("Ctrl-{result}");
    }
    if meta {
        result = format!("Meta-{result}");
    }
    if shift {
        result = format!("Shift-{result}");
    }
    result
}

/// The handlers the extensions bind to keys.
#[derive(Clone, Copy, Debug, PartialEq)]
enum KeyCmd {
    BranchingDelete,
    TextAlign(&'static str),
    ToggleMark(MarkType),
    SetParagraph,
    ToggleOrderedList,
    ToggleBulletList,
    ListKeymapDelete,
    ListKeymapBackspace,
    ListKeymapTab,
    SplitListItem,
    SinkListItem,
    LiftListItem,
    Undo,
    Redo,
    ToggleHeading(u8),
    SetHardBreak,
    ToggleCodeBlock,
    CodeBlockBackspace,
    CodeBlockTab,
    CodeBlockEnter,
    CodeBlockArrowUp,
    CodeBlockArrowDown,
    ToggleBlockquote,
    BlockquoteBackspace,
    CoreEnter,
    CoreExitCode,
    CoreBackspace,
    CoreDelete,
    SelectAll,
    SelectTextblockStart,
    SelectTextblockEnd,
}

/// The keymaps in the order TipTap registers their plugins for the compose editor's
/// extensions (priority, then reversed configuration order; the core keymap last).
fn keymaps() -> Vec<Vec<(String, KeyCmd)>> {
    use KeyCmd::*;
    let km = |items: &[(&str, KeyCmd)]| items.iter().map(|(k, c)| (normalize_key_name(k), *c)).collect::<Vec<_>>();
    let mut heading: Vec<(String, KeyCmd)> = Vec::new();
    for l in 1..=6u8 {
        heading.push((normalize_key_name(&format!("Mod-Alt-{l}")), ToggleHeading(l)));
    }
    vec![
        // ListItem's branching-delete keymap (priority 101).
        km(&[("Delete", BranchingDelete), ("Mod-Delete", BranchingDelete)]),
        km(&[("Mod-Shift-l", TextAlign("left")), ("Mod-Shift-e", TextAlign("center")), ("Mod-Shift-r", TextAlign("right")), ("Mod-Shift-j", TextAlign("justify"))]),
        km(&[("Mod-u", ToggleMark(MarkType::Underline)), ("Mod-U", ToggleMark(MarkType::Underline))]),
        km(&[("Mod-Shift-s", ToggleMark(MarkType::Strike))]),
        km(&[("Mod-Alt-0", SetParagraph)]),
        km(&[("Mod-Shift-7", ToggleOrderedList)]),
        km(&[("Delete", ListKeymapDelete), ("Mod-Delete", ListKeymapDelete), ("Backspace", ListKeymapBackspace), ("Mod-Backspace", ListKeymapBackspace), ("Tab", ListKeymapTab)]),
        km(&[("Enter", SplitListItem), ("Tab", SinkListItem), ("Shift-Tab", LiftListItem)]),
        km(&[("Mod-i", ToggleMark(MarkType::Italic)), ("Mod-I", ToggleMark(MarkType::Italic))]),
        km(&[("Mod-z", Undo), ("Shift-Mod-z", Redo), ("Mod-y", Redo), ("Mod-я", Undo), ("Shift-Mod-я", Redo)]),
        heading,
        km(&[("Mod-Enter", SetHardBreak), ("Shift-Enter", SetHardBreak)]),
        km(&[
            ("Mod-Alt-c", ToggleCodeBlock),
            ("Backspace", CodeBlockBackspace),
            ("Tab", CodeBlockTab),
            ("Shift-Tab", CodeBlockTab),
            ("Enter", CodeBlockEnter),
            ("ArrowUp", CodeBlockArrowUp),
            ("ArrowDown", CodeBlockArrowDown),
        ]),
        km(&[("Mod-e", ToggleMark(MarkType::Code))]),
        km(&[("Mod-Shift-8", ToggleBulletList)]),
        km(&[("Mod-Shift-b", ToggleBlockquote), ("Backspace", BlockquoteBackspace)]),
        km(&[("Mod-b", ToggleMark(MarkType::Bold)), ("Mod-B", ToggleMark(MarkType::Bold))]),
        km(&[
            ("Enter", CoreEnter),
            ("Mod-Enter", CoreExitCode),
            ("Backspace", CoreBackspace),
            ("Mod-Backspace", CoreBackspace),
            ("Shift-Backspace", CoreBackspace),
            ("Delete", CoreDelete),
            ("Mod-Delete", CoreDelete),
            ("Mod-a", SelectAll),
            ("Ctrl-h", CoreBackspace),
            ("Alt-Backspace", CoreBackspace),
            ("Ctrl-d", CoreDelete),
            ("Ctrl-Alt-Backspace", CoreDelete),
            ("Alt-Delete", CoreDelete),
            ("Alt-d", CoreDelete),
            ("Ctrl-a", SelectTextblockStart),
            ("Ctrl-e", SelectTextblockEnd),
        ]),
    ]
}

// ---------------------------------------------------------------------------------------------
// History

#[derive(Clone, Debug)]
struct HistItem {
    step: Step,
    doc: Node,
}

#[derive(Clone, Debug)]
struct HistEvent {
    items: Vec<HistItem>,
    /// The selection before the event (the bookmark ProseMirror restores on undo).
    selection: Selection,
}

#[derive(Clone, Debug)]
struct History {
    done: Vec<HistEvent>,
    undone: Vec<HistEvent>,
    prev_ranges: Option<Vec<usize>>,
    prev_time: u64,
    prev_composition: i64,
}

impl Default for History {
    fn default() -> Self {
        History { done: Vec::new(), undone: Vec::new(), prev_ranges: None, prev_time: 0, prev_composition: -1 }
    }
}

fn add_to_branch(branch: &mut Vec<HistEvent>, tr: &Transaction, selection: Option<Selection>, fallback: &Selection) {
    let items: Vec<HistItem> = tr.steps.iter().zip(tr.docs.iter()).map(|(s, d)| HistItem { step: s.clone(), doc: d.clone() }).collect();
    match (selection, branch.last_mut()) {
        (None, Some(ev)) => ev.items.extend(items),
        (sel, _) => branch.push(HistEvent { items, selection: sel.unwrap_or_else(|| fallback.clone()) }),
    }
    if branch.len() > HISTORY_DEPTH {
        branch.remove(0);
    }
}

fn ranges_for(mapping: &Mapping) -> Vec<usize> {
    let mut result = Vec::new();
    for map in mapping.maps.iter().rev() {
        map.for_each(|_, _, from, to| {
            result.push(from);
            result.push(to);
        });
        if !result.is_empty() {
            break;
        }
    }
    result
}

fn map_ranges(ranges: &Option<Vec<usize>>, mapping: &Mapping) -> Option<Vec<usize>> {
    let ranges = ranges.as_ref()?;
    let mut result = Vec::new();
    for pair in ranges.chunks(2) {
        let from = mapping.map(pair[0], 1);
        let to = mapping.map(pair[1], -1);
        if from <= to {
            result.push(from);
            result.push(to);
        }
    }
    Some(result)
}

fn is_adjacent_to(tr: &Transaction, prev_ranges: &Option<Vec<usize>>) -> bool {
    let Some(prev) = prev_ranges else { return false };
    if !tr.doc_changed() {
        return true;
    }
    let mut adjacent = false;
    tr.mapping.maps[0].for_each(|start, end, _, _| {
        for pair in prev.chunks(2) {
            if start <= pair[1] && end >= pair[0] {
                adjacent = true;
            }
        }
    });
    adjacent
}

fn resolve_bookmark(sel: &Selection, doc: &Node) -> Selection {
    let size = doc.content().size();
    match sel {
        Selection::Text { anchor, head } => Selection::between(doc, (*anchor).min(size), (*head).min(size), None),
        Selection::Node { pos } => {
            let p = (*pos).min(size);
            let r = doc.resolve(p);
            match r.node_after() {
                Some(n) if Selection::is_selectable(&n) => Selection::Node { pos: p },
                _ => Selection::near(&r, 1),
            }
        }
        Selection::All => Selection::All,
    }
}

// ---------------------------------------------------------------------------------------------
// The editor

#[derive(Clone, Copy, Debug, PartialEq)]
enum AppendPlugin {
    Paste(PasteRule),
    Autolink,
    TrailingNode,
    ClearDocument,
}

/// The plugins with `appendTransaction`, in plugin order: the paste-rule plugins come right
/// after the input-rule plugin, then Link (priority 1000), TrailingNode, and the core keymap.
const APPEND_PLUGINS: [AppendPlugin; 10] = [
    AppendPlugin::Paste(PasteRule::Url),
    AppendPlugin::Paste(PasteRule::Strike),
    AppendPlugin::Paste(PasteRule::ItalicStar),
    AppendPlugin::Paste(PasteRule::ItalicUnderscore),
    AppendPlugin::Paste(PasteRule::Code),
    AppendPlugin::Paste(PasteRule::BoldStar),
    AppendPlugin::Paste(PasteRule::BoldUnderscore),
    AppendPlugin::Autolink,
    AppendPlugin::TrailingNode,
    AppendPlugin::ClearDocument,
];

#[derive(Clone, Debug)]
enum Clock {
    Real,
    Fixed(u64),
}

/// The editor model behind the GPUI view (and the headless tests).
#[derive(Clone, Debug)]
pub struct Editor {
    state: EditorState,
    history: History,
    input_rule: Option<InputRuleUndo>,
    trailing: bool,
    clock: Clock,
    composition: Option<u32>,
    next_composition: u32,
    pasted_from_editor: bool,
    keymaps: Vec<Vec<(String, KeyCmd)>>,
    version: u64,
}

fn is_ws(c: char) -> bool {
    // [\u0000-   ᠎ -  　]
    matches!(c, '\u{0}'..='\u{20}' | '\u{a0}' | '\u{1680}' | '\u{180e}' | '\u{2000}'..='\u{2029}' | '\u{205f}' | '\u{3000}')
}

impl Editor {
    /// An editor with `html` as content, like `new Editor({ content: html })`.
    pub fn new(html: &str) -> Editor {
        let doc = crate::html::parse_html(html);
        let trailing = doc.last_child().is_none_or(|n| n.node_type() != NodeType::Paragraph);
        Editor {
            state: EditorState::new(doc),
            history: History::default(),
            input_rule: None,
            trailing,
            clock: Clock::Real,
            composition: None,
            next_composition: 1,
            pasted_from_editor: false,
            keymaps: keymaps(),
            version: 0,
        }
    }

    /// Uses a controllable clock (milliseconds) instead of the system clock.
    pub fn set_fixed_clock(&mut self, now: u64) {
        self.clock = Clock::Fixed(now);
    }

    /// Advances a fixed clock.
    pub fn tick(&mut self, ms: u64) {
        if let Clock::Fixed(t) = &mut self.clock {
            *t += ms;
        }
    }

    fn now(&self) -> u64 {
        match self.clock {
            Clock::Fixed(t) => t,
            Clock::Real => SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(1),
        }
    }

    pub fn state(&self) -> &EditorState {
        &self.state
    }

    pub fn doc(&self) -> &Node {
        &self.state.doc
    }

    pub fn selection(&self) -> &Selection {
        &self.state.selection
    }

    /// Increments whenever the document changes.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// `editor.getHTML()`.
    pub fn html(&self) -> String {
        to_html(&self.state.doc)
    }

    /// `editor.getText()`.
    pub fn text(&self) -> String {
        to_text(&self.state.doc)
    }

    /// `editor.isEmpty`.
    pub fn is_empty(&self) -> bool {
        cmds::is_node_empty(&self.state.doc)
    }

    /// A new transaction on the current state.
    pub fn tr(&self) -> Transaction {
        self.state.tr(self.now())
    }

    // -----------------------------------------------------------------------------------------
    // Dispatch

    /// `view.dispatch(tr)`: applies the transaction and the transactions the plugins append.
    pub fn dispatch(&mut self, tr: Transaction) {
        let root = tr.meta.clone();
        let before = self.state.clone();
        self.apply_one(&tr, None);
        let mut trs = vec![tr];
        let mut seen: Option<Vec<(EditorState, usize)>> = None;
        loop {
            let mut have_new = false;
            for (i, plugin) in APPEND_PLUGINS.iter().enumerate() {
                let (n, old) = match &seen {
                    Some(s) => (s[i].1, s[i].0.clone()),
                    None => (0, before.clone()),
                };
                if n < trs.len() {
                    if let Some(mut atr) = self.append_transaction(*plugin, &trs[n..], &old) {
                        atr.meta.appended = true;
                        if seen.is_none() {
                            seen = Some(
                                (0..APPEND_PLUGINS.len())
                                    .map(|j| if j < i { (self.state.clone(), trs.len()) } else { (before.clone(), 0) })
                                    .collect(),
                            );
                        }
                        self.apply_one(&atr, Some(&root));
                        trs.push(atr);
                        have_new = true;
                    }
                }
                if let Some(s) = seen.as_mut() {
                    s[i] = (self.state.clone(), trs.len());
                }
            }
            if !have_new {
                break;
            }
        }
        if self.state.doc != before.doc {
            self.version += 1;
        }
    }

    fn apply_one(&mut self, tr: &Transaction, root: Option<&Meta>) {
        let old = self.state.clone();
        self.state = old.apply(tr);
        // The input-rule plugin's state.
        if let Some(u) = &tr.meta.input_rule {
            self.input_rule = Some(u.clone());
        } else if let Some(u) = self.input_rule.as_mut().filter(|_| root.is_some_and(|r| r.input_rule.is_some())) {
            u.steps.extend(tr.steps.iter().cloned());
            u.docs.extend(tr.docs.iter().cloned());
        } else if tr.selection_set || tr.doc_changed() {
            self.input_rule = None;
        }
        // TrailingNode's state.
        if tr.doc_changed() {
            self.trailing = tr.doc.last_child().is_none_or(|n| n.node_type() != NodeType::Paragraph);
        }
        self.apply_history(tr, &old, root);
    }

    fn apply_history(&mut self, tr: &Transaction, old: &EditorState, root: Option<&Meta>) {
        if tr.meta.history.is_some() {
            return;
        }
        let h = &mut self.history;
        if tr.meta.close_history {
            h.prev_ranges = None;
            h.prev_time = 0;
            h.prev_composition = -1;
        }
        if tr.steps.is_empty() {
            return;
        }
        if let Some(redo) = root.and_then(|r| r.history) {
            if redo {
                add_to_branch(&mut h.done, tr, None, &old.selection);
                h.prev_ranges = Some(ranges_for(&tr.mapping));
            } else {
                add_to_branch(&mut h.undone, tr, None, &old.selection);
                h.prev_ranges = None;
            }
            return;
        }
        if tr.meta.add_to_history && !root.is_some_and(|r| !r.add_to_history) {
            let composition = tr.meta.composition.map(i64::from);
            let new_group = h.prev_time == 0
                || (root.is_none()
                    && composition != Some(h.prev_composition)
                    && (h.prev_time + NEW_GROUP_DELAY < tr.time || !is_adjacent_to(tr, &h.prev_ranges)));
            h.prev_ranges = if root.is_some() { map_ranges(&h.prev_ranges, &tr.mapping) } else { Some(ranges_for(&tr.mapping)) };
            add_to_branch(&mut h.done, tr, new_group.then(|| old.selection.clone()), &old.selection);
            h.undone.clear();
            h.prev_time = tr.time;
            if let Some(c) = composition {
                h.prev_composition = c;
            }
        } else {
            // A change outside the history. ProseMirror rebases the stored steps over it; this
            // port keeps no stale steps instead.
            h.prev_ranges = map_ranges(&h.prev_ranges, &tr.mapping);
            h.done.clear();
            h.undone.clear();
        }
    }

    fn append_transaction(&mut self, plugin: AppendPlugin, trs: &[Transaction], old: &EditorState) -> Option<Transaction> {
        match plugin {
            AppendPlugin::Paste(rule) => {
                let first = &trs[0];
                if !first.meta.paste || self.pasted_from_editor {
                    return None;
                }
                let (a, b) = (old.doc.content(), self.state.doc.content());
                let from = a.find_diff_start(b, 0)?;
                let to = a.find_diff_end(b, a.size(), b.size())?;
                if from == to.1 || to.1 == 0 {
                    return None;
                }
                let mut tr = self.tr();
                let ok = rule.run(&mut tr, from.saturating_sub(1), to.1 - 1);
                if !ok || tr.steps.is_empty() {
                    return None;
                }
                Some(tr)
            }
            AppendPlugin::Autolink => self.autolink(trs, old),
            AppendPlugin::TrailingNode => {
                if !self.trailing {
                    return None;
                }
                let mut tr = self.tr();
                let end = tr.doc.content().size();
                tr.insert(end, Fragment::from_node(Node::create_and_fill(NodeType::Paragraph)));
                Some(tr)
            }
            AppendPlugin::ClearDocument => {
                if trs.iter().any(|t| t.meta.composition.is_some()) {
                    return None;
                }
                let doc_changes = trs.iter().any(|t| t.doc_changed()) && old.doc != self.state.doc;
                if !doc_changes || trs.iter().any(|t| t.meta.prevent_clear_document) {
                    return None;
                }
                let sel = &old.selection;
                let whole = !sel.empty(&old.doc)
                    && sel.from(&old.doc) == Selection::at_start(&old.doc).from(&old.doc)
                    && sel.to(&old.doc) == Selection::at_end(&old.doc).to(&old.doc);
                if !whole || !cmds::is_node_empty(&self.state.doc) {
                    return None;
                }
                let mut tr = self.tr();
                cmds::clear_nodes(&mut tr);
                if tr.steps.is_empty() && self.state.stored_marks.is_none() {
                    return None;
                }
                tr.set_stored_marks(None);
                Some(tr)
            }
        }
    }

    /// The Link extension's autolink plugin.
    fn autolink(&self, trs: &[Transaction], old: &EditorState) -> Option<Transaction> {
        let new_doc = self.state.doc.clone();
        let doc_changes = trs.iter().any(|t| t.doc_changed()) && old.doc != new_doc;
        if !doc_changes || trs.iter().any(|t| t.meta.prevent_autolink) {
            return None;
        }
        let mut tr = self.tr();
        let mut transform = Transform::new(old.doc.clone());
        for t in trs {
            for s in &t.steps {
                transform.step(s.clone());
            }
        }
        if !trs.iter().any(|t| t.meta.history.is_some()) {
            let mut inserted: Vec<(usize, usize)> = Vec::new();
            for (index, step) in transform.steps.iter().enumerate() {
                let Step::Replace { from, slice, .. } = step else { continue };
                if slice.size() == 0 {
                    continue;
                }
                let mapping = transform.mapping.slice(index + 1);
                let f = mapping.map(*from, 1);
                let t = mapping.map(from + slice.size(), -1);
                if f < t {
                    inserted.push((f, t));
                }
            }
            inserted.sort_by_key(|r| std::cmp::Reverse(r.1));
            for r in inserted {
                unlink_trailing_whitespace(&mut tr, r);
            }
        }
        for (_, (nfrom, nto)) in changed_ranges(&transform) {
            let mut blocks: Vec<(Node, usize)> = Vec::new();
            new_doc.nodes_between(nfrom, nto, &mut |node, pos, _, _| {
                if node.is_textblock() {
                    blocks.push((node.clone(), pos));
                }
                true
            });
            let (block, text) = if blocks.len() > 1 {
                let (n, p) = blocks[0].clone();
                let t = new_doc.text_between(p, p + n.node_size(), None, Some(" "));
                (Some((n, p)), t)
            } else if blocks.len() == 1 {
                let end_text = new_doc.text_between(nfrom, nto, Some(" "), Some(" "));
                if !end_text.chars().last().is_some_and(is_ws) {
                    continue;
                }
                let (n, p) = blocks[0].clone();
                let t = new_doc.text_between(p, nto, None, Some(" "));
                (Some((n, p)), t)
            } else {
                (None, String::new())
            };
            let Some((_, block_pos)) = block else { continue };
            if text.is_empty() {
                continue;
            }
            let words: Vec<&str> = text.split(is_ws).filter(|w| !w.is_empty()).collect();
            let Some(last_word) = words.last() else { continue };
            let offset = block_pos + text.rfind(last_word).unwrap_or(0);
            let tokens = crate::linkify::tokenize(last_word);
            let valid = match tokens.len() {
                1 => tokens[0].is_link,
                3 => tokens[1].is_link && ["()", "[]"].contains(&format!("{}{}", tokens[0].value, tokens[2].value).as_str()),
                _ => false,
            };
            if !valid {
                continue;
            }
            for link in tokens.iter().filter(|t| t.is_link) {
                let from = offset + link.start + 1;
                let to = offset + link.end + 1;
                if new_doc.range_has_mark(from, to, MarkType::Code) {
                    continue;
                }
                if !crate::html::parse::is_allowed_uri(&link.value) || !crate::linkify::should_auto_link(&link.value) {
                    continue;
                }
                if rules::marks_between(&new_doc, from, to).iter().any(|(m, _, _)| m.kind == MarkType::Link) {
                    continue;
                }
                tr.add_mark(from, to, Mark::link(LinkAttrs::new(link.href.clone().unwrap_or_default())));
            }
        }
        if tr.steps.is_empty() {
            None
        } else {
            Some(tr)
        }
    }

    // -----------------------------------------------------------------------------------------
    // Commands

    /// Runs a command on a fresh transaction and dispatches it, like `editor.commands.x()`
    /// (which dispatches even when the command returns false).
    fn command(&mut self, f: impl FnOnce(&mut Transaction, &EditorState, &Editor) -> bool) -> bool {
        let mut tr = self.tr();
        let state = self.state.clone();
        let ok = f(&mut tr, &state, self);
        self.dispatch(tr);
        ok
    }

    fn undo_input_rule(&self, tr: &mut Transaction) -> bool {
        let Some(u) = &self.input_rule else { return false };
        for j in (0..u.steps.len()).rev() {
            tr.step(u.steps[j].invert(&u.docs[j]));
        }
        if !u.text.is_empty() {
            let marks = tr.doc.resolve(u.from).marks();
            tr.replace_with(u.from, u.to, Fragment::from_node(Node::text(u.text.as_str(), marks)));
        } else {
            tr.delete(u.from, u.to);
        }
        true
    }

    /// `editor.isActive(format)`.
    pub fn is_active(&self, format: Format) -> bool {
        let (doc, sel, stored) = (&self.state.doc, &self.state.selection, self.state.stored_marks.as_ref());
        match format {
            Format::Bold => cmds::is_mark_active(doc, sel, stored, MarkType::Bold),
            Format::Italic => cmds::is_mark_active(doc, sel, stored, MarkType::Italic),
            Format::Underline => cmds::is_mark_active(doc, sel, stored, MarkType::Underline),
            Format::Strike => cmds::is_mark_active(doc, sel, stored, MarkType::Strike),
            Format::Code => cmds::is_mark_active(doc, sel, stored, MarkType::Code),
            Format::Link => cmds::is_mark_active(doc, sel, stored, MarkType::Link),
            Format::BulletList => cmds::is_node_active(doc, sel, Some(NodeType::BulletList), None),
            Format::OrderedList => cmds::is_node_active(doc, sel, Some(NodeType::OrderedList), None),
            Format::Blockquote => cmds::is_node_active(doc, sel, Some(NodeType::Blockquote), None),
            Format::CodeBlock => cmds::is_node_active(doc, sel, Some(NodeType::CodeBlock), None),
            Format::Paragraph => cmds::is_node_active(doc, sel, Some(NodeType::Paragraph), None),
            Format::Heading(l) => cmds::is_node_active(doc, sel, Some(NodeType::Heading), Some(&|n: &Node| n.attrs().level == l)),
        }
    }

    /// `editor.chain().focus().toggleX().run()`.
    pub fn toggle(&mut self, format: Format) -> bool {
        self.command(|tr, _, _| toggle_on(tr, format))
    }

    /// `setColor(color)` (`None`: `unsetColor`).
    pub fn set_color(&mut self, color: Option<&str>) -> bool {
        match color {
            Some(c) => self.command(|tr, _, _| cmds::set_mark(tr, Mark::color(Some(c.to_string())))),
            None => self.command(|tr, _, _| {
                let a = cmds::set_mark(tr, Mark::color(None));
                let b = cmds::remove_empty_text_style(tr);
                a && b
            }),
        }
    }

    /// `setTextAlign(alignment)`.
    pub fn set_text_align(&mut self, align: &str) -> bool {
        self.command(|tr, _, _| cmds::set_text_align(tr, align))
    }

    /// `setLink({ href })` / `unsetLink()`.
    pub fn set_link(&mut self, href: Option<&str>) -> bool {
        self.command(|tr, _, _| {
            tr.meta.prevent_autolink = true;
            match href {
                Some(h) if crate::html::parse::is_allowed_uri(h) => cmds::set_mark(tr, Mark::link(LinkAttrs::new(h))),
                Some(_) => false,
                None => cmds::unset_mark(tr, MarkType::Link),
            }
        })
    }

    /// Runs a TipTap command by name, as the reference harness does
    /// (`editor.chain().focus()[name](...args).run()`).
    pub fn run_command(&mut self, name: &str, args: &[String]) -> bool {
        let arg = args.first().map(String::as_str);
        match name {
            "toggleBold" => self.toggle(Format::Bold),
            "toggleItalic" => self.toggle(Format::Italic),
            "toggleUnderline" => self.toggle(Format::Underline),
            "toggleStrike" => self.toggle(Format::Strike),
            "toggleCode" => self.toggle(Format::Code),
            "toggleBulletList" => self.toggle(Format::BulletList),
            "toggleOrderedList" => self.toggle(Format::OrderedList),
            "toggleBlockquote" => self.toggle(Format::Blockquote),
            "toggleCodeBlock" => self.toggle(Format::CodeBlock),
            "setParagraph" => self.toggle(Format::Paragraph),
            "setTextAlign" => self.set_text_align(arg.unwrap_or("left")),
            "setColor" => self.set_color(arg),
            "unsetColor" => self.set_color(None),
            "setLink" => self.set_link(arg),
            "unsetLink" => self.set_link(None),
            "undo" => self.undo(),
            "redo" => self.redo(),
            "selectAll" => self.command(|tr, _, _| cmds::select_all(tr)),
            _ => false,
        }
    }

    /// `editor.commands.setContent(html)`.
    pub fn set_html(&mut self, html: &str) {
        let (mut dom, body) = crate::html::dom::parse_body(html);
        let slice = parse_slice(&mut dom, body, ParseOptions::default());
        let mut tr = self.tr();
        let size = tr.doc.content().size();
        tr.replace_with(0, size, slice.content);
        self.dispatch(tr);
    }

    /// Replaces the selection (`setTextSelection` / a click).
    pub fn set_selection(&mut self, sel: Selection) {
        let mut tr = self.tr();
        tr.set_selection(sel);
        self.dispatch(tr);
    }

    // -----------------------------------------------------------------------------------------
    // History

    /// Undo (`Mod-z`). False when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        self.hist_transaction(false)
    }

    /// Redo (`Mod-Shift-z`, `Mod-y`).
    pub fn redo(&mut self) -> bool {
        self.hist_transaction(true)
    }

    pub fn can_undo(&self) -> bool {
        !self.history.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.undone.is_empty()
    }

    fn hist_transaction(&mut self, redo: bool) -> bool {
        let branch = if redo { &self.history.undone } else { &self.history.done };
        let Some(ev) = branch.last().cloned() else { return false };
        let mut tr = self.tr();
        for item in ev.items.iter().rev() {
            tr.step(item.step.invert(&item.doc));
        }
        let sel = resolve_bookmark(&ev.selection, &tr.doc);
        let opposite = HistEvent {
            items: tr.steps.iter().zip(tr.docs.iter()).map(|(s, d)| HistItem { step: s.clone(), doc: d.clone() }).collect(),
            selection: self.state.selection.clone(),
        };
        let mut h = self.history.clone();
        if redo {
            h.undone.pop();
            h.done.push(opposite);
        } else {
            h.done.pop();
            h.undone.push(opposite);
        }
        h.prev_ranges = None;
        h.prev_time = 0;
        h.prev_composition = -1;
        tr.set_selection(sel);
        tr.meta.history = Some(redo);
        self.history = h;
        self.dispatch(tr);
        true
    }

    // -----------------------------------------------------------------------------------------
    // Text input and input rules

    /// Types `text` character by character, as the user typing on a keyboard.
    pub fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            let s = ch.to_string();
            let (from, to) = (self.state.selection.from(&self.state.doc), self.state.selection.to(&self.state.doc));
            self.text_input(from, to, &s);
        }
    }

    /// Inserts `text` over `from..to` the way ProseMirror handles text input: input rules first
    /// (`handleTextInput`), else a plain `insertText`.
    pub fn text_input(&mut self, from: usize, to: usize, text: &str) {
        if self.run_input_rules(from, to, text, true) {
            return;
        }
        let mut tr = self.tr();
        tr.insert_text(text, Some((from, to)));
        if !tr.selection().is_text() {
            let p = tr.mapping.map(to, 1);
            let r = tr.doc.resolve(p.min(tr.doc.content().size()));
            tr.set_selection(Selection::near(&r, -1));
        }
        tr.meta.composition = self.composition;
        self.dispatch(tr);
    }

    fn run_input_rules(&mut self, from: usize, to: usize, text: &str, insert_text: bool) -> bool {
        if self.composition.is_some() {
            return false;
        }
        let doc = self.state.doc.clone();
        if from > doc.content().size() {
            return false;
        }
        let rfrom = doc.resolve(from);
        if rfrom.parent().node_type().is_code() {
            return false;
        }
        let near = rfrom.node_before().or_else(|| rfrom.node_after());
        if near.is_some_and(|n| n.marks().iter().any(|m| m.kind == MarkType::Code)) {
            return false;
        }
        if !rfrom.parent().inline_content() {
            return false;
        }
        let text_before = rules::text_before(&rfrom) + text;
        for rule in INPUT_RULES {
            let Some(m) = rule.find(&text_before) else { continue };
            if !rules::matches_document(&rfrom, &m, text) {
                continue;
            }
            if self.apply_rule(from, to, text, *rule, &m, insert_text) {
                return true;
            }
        }
        false
    }

    fn apply_rule(&mut self, from: usize, to: usize, text: &str, rule: InputRule, m: &rules::RuleMatch, insert_text: bool) -> bool {
        let now = self.now();
        let (input_tr, mut tr) = if insert_text {
            let mut itr = self.state.tr(now);
            itr.insert_text(text, Some((from, to)));
            let input_state = EditorState { doc: itr.doc.clone(), selection: itr.selection(), stored_marks: itr.stored_marks().cloned() };
            let rtr = input_state.tr(now);
            (Some(itr), rtr)
        } else {
            (None, self.state.tr(now))
        };
        let input_end = if input_tr.is_some() { from + text.len() } else { to };
        let matched_doc = m.full.len().saturating_sub(text.len());
        let range_from = from.saturating_sub(matched_doc);
        if !rule.handle(&mut tr, range_from, input_end, m) || tr.steps.is_empty() {
            return false;
        }
        if let Some(itr) = input_tr {
            let input_doc = itr.doc.clone();
            self.dispatch(itr);
            if self.state.doc != input_doc {
                return true;
            }
        }
        tr.meta.close_history = true;
        tr.meta.is_input_rule = true;
        tr.meta.input_rule = Some(InputRuleUndo { steps: tr.steps.clone(), docs: tr.docs.clone(), from, to: input_end, text: text.to_string() });
        self.dispatch(tr);
        true
    }

    // -----------------------------------------------------------------------------------------
    // IME composition

    /// Whether an IME composition is in progress.
    pub fn is_composing(&self) -> bool {
        self.composition.is_some()
    }

    /// Replaces `from..to` with the IME's marked (composing) text.
    pub fn compose(&mut self, from: usize, to: usize, text: &str) {
        if self.composition.is_none() {
            self.composition = Some(self.next_composition);
            self.next_composition += 1;
        }
        let mut tr = self.tr();
        if text.is_empty() {
            tr.delete(from, to);
        } else {
            tr.insert_text(text, Some((from, to)));
        }
        if !tr.selection().is_text() {
            let p = tr.mapping.map(to, 1);
            let r = tr.doc.resolve(p.min(tr.doc.content().size()));
            tr.set_selection(Selection::near(&r, -1));
        }
        tr.meta.composition = self.composition;
        self.dispatch(tr);
    }

    /// Ends the composition (`compositionend`): the input rules then get a chance to run on
    /// the committed text.
    pub fn end_composition(&mut self) {
        if self.composition.take().is_none() {
            return;
        }
        if let Some(pos) = self.state.selection.cursor_pos() {
            self.run_input_rules(pos, pos, "", false);
        }
    }

    // -----------------------------------------------------------------------------------------
    // Keys

    /// Handles a key press like the browser + ProseMirror + TipTap would, for a spec such as
    /// `"Mod-b"` or `"Shift-Enter"`.
    pub fn key(&mut self, spec: &str) -> KeyOutcome {
        self.key_event(&KeyEvent::from_spec(spec), None)
    }

    /// Handles a key event. `line_bounds` gives the visual line around the caret (for
    /// Command-Backspace/Delete); without it the textblock's bounds are used.
    pub fn key_event(&mut self, ev: &KeyEvent, line_bounds: Option<(usize, usize)>) -> KeyOutcome {
        if self.composition.is_some() {
            return KeyOutcome { handled: false, emulated: None };
        }
        // The input-rule plugin's handleKeyDown (Enter only).
        if ev.key == "Enter" {
            if let Some(pos) = self.state.selection.cursor_pos() {
                if self.run_input_rules(pos, pos, "\n", false) {
                    return KeyOutcome { handled: true, emulated: None };
                }
            }
        }
        let candidates = ev.candidates();
        let maps = self.keymaps.clone();
        for map in &maps {
            for name in &candidates {
                if let Some((_, cmd)) = map.iter().find(|(k, _)| k == name) {
                    if self.run_key_cmd(*cmd) {
                        return KeyOutcome { handled: true, emulated: None };
                    }
                }
            }
        }
        if self.capture_key_down(ev) {
            return KeyOutcome { handled: true, emulated: None };
        }
        let emulated = self.emulate_native(ev, line_bounds);
        KeyOutcome { handled: false, emulated }
    }

    fn run_key_cmd(&mut self, cmd: KeyCmd) -> bool {
        use KeyCmd::*;
        match cmd {
            BranchingDelete => self.branching_delete(),
            TextAlign(a) => self.command(|tr, _, _| cmds::set_text_align(tr, a)),
            ToggleMark(kind) => self.command(|tr, _, _| cmds::toggle_mark(tr, Mark::new(kind))),
            SetParagraph => self.toggle(Format::Paragraph),
            ToggleOrderedList => self.toggle(Format::OrderedList),
            ToggleBulletList => self.toggle(Format::BulletList),
            ListKeymapDelete => self.list_keymap_delete(),
            ListKeymapBackspace => self.list_keymap_backspace(),
            ListKeymapTab => self.list_keymap_tab(),
            SplitListItem => self.command(|tr, st, _| cmds::split_list_item(tr, st.stored_marks.as_ref())),
            SinkListItem => self.command(|tr, _, _| cmds::sink_list_item(tr, true)),
            LiftListItem => self.command(|tr, _, _| cmds::lift_list_item(tr, true)),
            Undo | Redo => {
                // The history transaction is the command's own transaction in TipTap; with
                // nothing to undo the (empty) command transaction is still dispatched.
                if self.hist_transaction(cmd == Redo) {
                    return true;
                }
                self.command(|_, _, _| false)
            }
            ToggleHeading(l) => self.toggle(Format::Heading(l)),
            SetHardBreak => self.command(|tr, st, _| cmds::set_hard_break(tr, st.stored_marks.as_ref())),
            ToggleCodeBlock => self.toggle(Format::CodeBlock),
            CodeBlockBackspace => {
                let sel = self.state.selection.clone();
                let doc = &self.state.doc;
                let anchor = sel.ranchor(doc);
                if !sel.empty(doc) || anchor.parent().node_type() != NodeType::CodeBlock {
                    return false;
                }
                if anchor.pos == 1 || anchor.parent().text_content().is_empty() {
                    return self.command(|tr, _, _| cmds::clear_nodes(tr));
                }
                false
            }
            CodeBlockTab => false,
            CodeBlockEnter => {
                let sel = self.state.selection.clone();
                let doc = self.state.doc.clone();
                let from = sel.rfrom(&doc);
                if !sel.empty(&doc) || from.parent().node_type() != NodeType::CodeBlock {
                    return false;
                }
                let at_end = from.parent_offset == from.parent().node_size() - 2;
                if !at_end || !from.parent().text_content().ends_with("\n\n") {
                    return false;
                }
                let pos = from.pos;
                self.command(|tr, _, _| {
                    tr.delete(pos - 2, pos);
                    let a = true;
                    let b = cmds::exit_code(tr);
                    a && b
                })
            }
            CodeBlockArrowUp => {
                let sel = self.state.selection.clone();
                let doc = self.state.doc.clone();
                let from = sel.rfrom(&doc);
                if !sel.empty(&doc) || from.parent().node_type() != NodeType::CodeBlock || from.parent_offset != 0 {
                    return false;
                }
                let before = from.before(from.depth);
                if before > 0 {
                    return false;
                }
                self.command(|tr, _, _| {
                    let p = tr.doc.resolve(before);
                    let m = p.parent().content_match_at(p.index_here());
                    let Some(t) = m.default_type() else { return false };
                    let node = Node::create_and_fill(t);
                    let len = tr.steps.len();
                    tr.insert(before, Fragment::from_node(node));
                    cmds::selection_to_insertion_end(tr, len, -1);
                    true
                })
            }
            CodeBlockArrowDown => {
                let sel = self.state.selection.clone();
                let doc = self.state.doc.clone();
                let from = sel.rfrom(&doc);
                if !sel.empty(&doc) || from.parent().node_type() != NodeType::CodeBlock {
                    return false;
                }
                if from.parent_offset != from.parent().node_size() - 2 {
                    return false;
                }
                let after = from.after(from.depth);
                if doc.node_at(after).is_some() {
                    self.command(|tr, _, _| {
                        let s = Selection::near(&doc.resolve(after), 1);
                        tr.set_selection(s);
                        true
                    })
                } else {
                    self.command(|tr, _, _| cmds::exit_code(tr))
                }
            }
            ToggleBlockquote => self.toggle(Format::Blockquote),
            BlockquoteBackspace => self.blockquote_backspace(),
            CoreEnter => self.command(|tr, st, _| {
                cmds::newline_in_code(tr) || cmds::create_paragraph_near(tr) || cmds::lift_empty_block(tr) || cmds::split_block(tr, st.stored_marks.as_ref())
            }),
            CoreExitCode => self.command(|tr, _, _| cmds::exit_code(tr)),
            CoreBackspace => self.command(|tr, _, ed| {
                ed.undo_input_rule(tr) || core_clear_at_start(tr) || cmds::delete_selection(tr) || cmds::join_backward(tr) || cmds::select_node_backward(tr)
            }),
            CoreDelete => self.command(|tr, _, _| {
                cmds::delete_selection(tr) || cmds::delete_current_node(tr) || cmds::join_forward(tr) || cmds::select_node_forward(tr)
            }),
            SelectAll => self.command(|tr, _, _| cmds::select_all(tr)),
            SelectTextblockStart => self.command(|tr, _, _| cmds::select_textblock_side(tr, -1)),
            SelectTextblockEnd => self.command(|tr, _, _| cmds::select_textblock_side(tr, 1)),
        }
    }

    /// The ListItem extension's branching-delete keymap (`hoistBranchingNestedList`).
    fn branching_delete(&mut self) -> bool {
        let doc = self.state.doc.clone();
        let sel = self.state.selection.clone();
        if !sel.empty(&doc) {
            return false;
        }
        let from = sel.rfrom(&doc);
        if !from.parent().is_textblock() || from.parent_offset != from.parent().content().size() {
            return false;
        }
        let mut item_depth = None;
        let mut d = from.depth;
        while d > 0 {
            if from.node(d).node_type() == NodeType::ListItem {
                item_depth = Some(d);
                break;
            }
            d -= 1;
        }
        let Some(item_depth) = item_depth else { return false };
        let item = from.node(item_depth).clone();
        let index = from.index(item_depth);
        if index + 1 >= item.child_count() {
            return false;
        }
        let next = item.child(index + 1);
        if !next.node_type().is_list() {
            return false;
        }
        if !next.content().nodes().iter().any(|c| c.node_type() == NodeType::ListItem && c.child_count() > 1) {
            return false;
        }
        let nested_pos = from.after(from.depth);
        let Some(nested) = doc.resolve(nested_pos).node_after() else { return false };
        if !nested.node_type().is_list() || nested.child_count() == 0 {
            return false;
        }
        let insert_pos = from.after(item_depth);
        let mut tr = self.tr();
        tr.delete(nested_pos, nested_pos + nested.node_size());
        let mapped = tr.mapping.map(insert_pos, 1);
        tr.insert(mapped, nested.content().clone());
        let s = sel.map(&tr.doc, &tr.mapping);
        tr.set_selection(s);
        self.dispatch(tr);
        true
    }

    fn list_keymap_backspace(&mut self) -> bool {
        if self.command(|tr, _, ed| ed.undo_input_rule(tr)) {
            return true;
        }
        let doc = self.state.doc.clone();
        let sel = self.state.selection.clone();
        if sel.from(&doc) != sel.to(&doc) {
            return false;
        }
        let active = cmds::is_node_active(&doc, &sel, Some(NodeType::ListItem), None);
        let anchor = sel.ranchor(&doc);
        let has_list_before = {
            let p = anchor.pos.saturating_sub(2);
            doc.resolve(p).parent().node_type().is_list()
        };
        if !active && has_list_before {
            if anchor.depth == 0 {
                return false;
            }
            let before = anchor.before(anchor.depth);
            let list_pos = doc.resolve(before - 1);
            let list_node = list_pos.parent().clone();
            let mut last: Option<usize> = None;
            list_node.descendants(&mut |node, pos, _, _| {
                if node.node_type() == NodeType::ListItem {
                    last = Some(pos);
                }
                true
            });
            let Some(last_pos) = last else { return false };
            let last_item = doc.resolve(list_pos.start(list_pos.depth) + last_pos + 1);
            let target = last_item.end(last_item.depth);
            let after = anchor.after(anchor.depth);
            let block = anchor.parent().clone();
            return self.command(|tr, _, _| {
                tr.delete(before, after);
                tr.insert(target, Fragment::from_node(block));
                let s = Selection::cursor(target + 1);
                tr.set_selection(s);
                cmds::join_textblock_backward(tr);
                true
            });
        }
        if !active {
            return false;
        }
        let from = sel.rfrom(&doc);
        if from.parent_offset > 0 || sel.from(&doc) != sel.to(&doc) {
            return false;
        }
        if from.depth < 1 {
            return false;
        }
        let item_depth = from.depth - 1;
        if from.node(item_depth).node_type() != NodeType::ListItem || from.index(item_depth) != 0 {
            return false;
        }
        self.command(|tr, _, _| cmds::lift_list_item(tr, true))
    }

    fn list_keymap_delete(&mut self) -> bool {
        let doc = self.state.doc.clone();
        let sel = self.state.selection.clone();
        if !cmds::is_node_active(&doc, &sel, Some(NodeType::ListItem), None) {
            return false;
        }
        // isAtEndOfNode(state, 'listItem')
        let Some(item) = cmds::find_parent_node(&doc, &sel, |n| n.node_type() == NodeType::ListItem) else { return false };
        let rp = doc.resolve(item.pos + 1);
        if sel.anchor(&doc) + 1 != rp.end(rp.depth) {
            return false;
        }
        if !sel.empty(&doc) {
            return false;
        }
        let from = sel.rfrom(&doc);
        // findListItemPos + getNextListDepth
        let mut depth = from.depth;
        let mut cur_pos = from.pos;
        let mut target = None;
        while depth > 0 && target.is_none() {
            if from.node(depth).node_type() == NodeType::ListItem {
                target = Some(depth);
            } else {
                depth -= 1;
                cur_pos -= 1;
            }
        }
        let Some(item_depth) = target else { return false };
        let probe = (cur_pos + 4).min(doc.content().size());
        let rprobe = doc.resolve(probe);
        let mut d = rprobe.depth.min(20);
        let mut found = false;
        while d > 0 {
            if rprobe.node(d).node_type() == NodeType::ListItem {
                found = true;
                break;
            }
            d -= 1;
        }
        let next_depth = if found { d } else { 0 };
        if next_depth != 0 && next_depth > item_depth {
            let pos = sel.from(&doc) + 4;
            return self.command(|tr, _, _| {
                let size = tr.doc.content().size();
                let min = Selection::at_start(&tr.doc).from(&tr.doc);
                let max = Selection::at_end(&tr.doc).to(&tr.doc);
                let p = pos.clamp(min, max.min(size));
                if tr.selection() != Selection::cursor(p) {
                    tr.set_selection(Selection::cursor(p));
                }
                let a = cmds::lift_type(tr, NodeType::ListItem);
                let b = cmds::join_backward(tr);
                a && b
            });
        }
        if next_depth != 0 && next_depth < item_depth {
            return self.command(|tr, _, _| cmds::join_textblock_forward(tr));
        }
        self.command(|tr, _, _| cmds::join_item(tr, 1))
    }

    fn list_keymap_tab(&mut self) -> bool {
        let doc = self.state.doc.clone();
        let sel = self.state.selection.clone();
        if !sel.empty(&doc) {
            return false;
        }
        let from = sel.rfrom(&doc);
        if from.parent_offset != 0 || !from.parent().is_textblock() {
            return false;
        }
        if cmds::is_node_active(&doc, &sel, Some(NodeType::ListItem), None) {
            return false;
        }
        let Some(previous) = cmds::previous_block_sibling(&from) else { return false };
        if !previous.node_type().is_list() {
            return false;
        }
        let Some(last_item) = previous.last_child().cloned() else { return false };
        if last_item.node_type() != NodeType::ListItem {
            return false;
        }
        let block = from.parent().clone();
        let n = last_item.child_count();
        if !last_item.can_replace(n, n, &Fragment::from_node(block.clone()), 0, None) {
            return false;
        }
        let block_start = from.before(from.depth);
        let block_end = from.after(from.depth);
        let inside = block_start - 2;
        self.command(|tr, _, _| {
            tr.delete(block_start, block_end);
            tr.insert(inside, Fragment::from_node(block));
            tr.set_selection(Selection::cursor(inside + 1));
            true
        })
    }

    fn blockquote_backspace(&mut self) -> bool {
        let doc = self.state.doc.clone();
        let sel = self.state.selection.clone();
        if !sel.empty(&doc) {
            return false;
        }
        let from = sel.rfrom(&doc);
        if from.parent_offset != 0 || from.depth < 1 {
            return false;
        }
        let parent_depth = from.depth - 1;
        let parent = from.node(parent_depth).clone();
        let index = from.index(parent_depth);
        if index == 0 {
            return false;
        }
        if parent.node_type() == NodeType::Blockquote {
            return self.command(|tr, _, _| cmds::lift_type(tr, NodeType::Blockquote));
        }
        let previous = parent.child(index - 1);
        if previous.node_type() != NodeType::Blockquote || !previous.last_child().is_some_and(|c| c.is_textblock()) {
            return false;
        }
        let block_start = from.before(from.depth);
        let target = block_start - 2;
        let after = from.after(from.depth);
        let content = from.parent().content().clone();
        self.command(|tr, _, _| {
            tr.replace(target, after, Slice::new(content, 0, 0));
            tr.set_selection(Selection::cursor(target));
            true
        })
    }

    /// ProseMirror view's `captureKeyDown` for the keys that matter to the document.
    fn capture_key_down(&mut self, ev: &KeyEvent) -> bool {
        let base = ev.base_key();
        let ctrl_only = ev.ctrl && !ev.meta && !ev.alt && !ev.shift;
        if base == "Backspace" || (ctrl_only && base == "h") {
            return self.stop_native_horizontal_delete(-1);
        }
        if (base == "Delete" && !ev.shift) || (ctrl_only && base == "d") {
            return self.stop_native_horizontal_delete(1);
        }
        if base == "Enter" || base == "Escape" {
            return true;
        }
        let meta_only = ev.meta && !ev.ctrl && !ev.alt && !ev.shift;
        meta_only && ["b", "i", "y", "z"].contains(&base)
    }

    fn stop_native_horizontal_delete(&mut self, dir: i32) -> bool {
        let doc = self.state.doc.clone();
        let Selection::Text { anchor, head } = self.state.selection.clone() else { return true };
        let rhead = doc.resolve(head);
        let ranchor = doc.resolve(anchor);
        if !rhead.same_parent(&ranchor) {
            return true;
        }
        if anchor != head {
            return false;
        }
        let at_end = if dir > 0 { rhead.parent_offset == rhead.parent().content().size() } else { rhead.parent_offset == 0 };
        if at_end {
            return true;
        }
        let next = if rhead.text_offset() == 0 {
            if dir < 0 {
                rhead.node_before()
            } else {
                rhead.node_after()
            }
        } else {
            None
        };
        if let Some(n) = next.filter(|n| !n.is_text()) {
            let mut tr = self.tr();
            if dir < 0 {
                tr.delete(head - n.node_size(), head);
            } else {
                tr.delete(head, head + n.node_size());
            }
            self.dispatch(tr);
            return true;
        }
        false
    }

    /// What the platform does with a Backspace/Delete the editor leaves alone.
    fn emulate_native(&mut self, ev: &KeyEvent, line_bounds: Option<(usize, usize)>) -> Option<&'static str> {
        let base = ev.base_key().to_string();
        if base != "Backspace" && base != "Delete" {
            return None;
        }
        let doc = self.state.doc.clone();
        let sel = self.state.selection.clone();
        if !sel.empty(&doc) {
            let mut tr = self.tr();
            tr.delete_selection();
            self.dispatch(tr);
            return Some("deleteSelection");
        }
        let rpos = sel.rfrom(&doc);
        if !rpos.parent().inline_content() {
            return Some("nothing");
        }
        let start = rpos.start(rpos.depth);
        let offset = rpos.parent_offset;
        let size = rpos.parent().content().size();
        // One byte per leaf so text offsets stay document offsets.
        let text = rpos.parent().text_between(0, size, None, Some("\u{1}"));
        let (mut from, mut to) = (rpos.pos, rpos.pos);
        let kind;
        if base == "Backspace" {
            if offset == 0 {
                return Some("nothing");
            }
            if ev.meta {
                from = line_bounds.map(|(s, _)| s).filter(|s| *s < rpos.pos && *s >= start).unwrap_or(start);
                kind = "deleteToLineStart";
            } else if ev.alt {
                from = start + crate::words::word_start_before(&text, offset).unwrap_or(0);
                kind = "deleteWordBackward";
            } else {
                let last = text[..offset].grapheme_indices(true).next_back().map(|(i, _)| i).unwrap_or(0);
                from = start + last;
                kind = "deleteGraphemeBackward";
            }
        } else {
            if offset == size {
                return Some("nothing");
            }
            let rest = &text[offset..];
            if ev.meta {
                to = line_bounds.map(|(_, e)| e).filter(|e| *e > rpos.pos && *e <= start + size).unwrap_or(start + size);
                kind = "deleteToLineEnd";
            } else if ev.alt {
                let end = crate::words::word_end_after(rest, 0).unwrap_or(rest.len());
                to = rpos.pos + end;
                kind = "deleteWordForward";
            } else {
                let first = rest.graphemes(true).next().map(str::len).unwrap_or(1);
                to = rpos.pos + first;
                kind = "deleteGraphemeForward";
            }
        }
        let mut tr = self.tr();
        tr.delete(from, to);
        self.dispatch(tr);
        Some(kind)
    }

    /// Make Upper Case, Make Lower Case or Capitalize (`change`) over the selection, as
    /// WebKit changes a contenteditable's: the selection's text changes as one string (blocks
    /// on lines of their own), each text node keeps its marks, and what changed stays
    /// selected. Where the change alters the number of characters (ß to SS), each node's text
    /// changes on its own.
    pub fn change_selected_text(&mut self, change: impl Fn(&str) -> String) {
        let doc = self.state.doc.clone();
        let (from, to) = (self.state.selection.from(&doc), self.state.selection.to(&doc));
        if from >= to {
            return;
        }
        // The text nodes' parts in the selection: (from, to, their text, the block's start).
        let mut runs: Vec<(usize, usize, String, usize)> = Vec::new();
        let mut block = 0;
        doc.nodes_between(from, to, &mut |node, pos, _, _| {
            if node.is_textblock() {
                block = pos;
            } else if node.is_text() {
                let (a, b) = (pos.max(from), (pos + node.node_size()).min(to));
                if a < b {
                    runs.push((a, b, node.text_str()[a - pos..b - pos].to_owned(), block));
                }
            }
            true
        });
        let mut joined = String::new();
        for (i, run) in runs.iter().enumerate() {
            if i > 0 && runs[i - 1].3 != run.3 {
                joined.push('\n');
            }
            joined.push_str(&run.2);
        }
        let changed = change(&joined);
        let mut news: Vec<String> = Vec::new();
        if changed.chars().count() == joined.chars().count() {
            let mut chars = changed.chars();
            for (i, run) in runs.iter().enumerate() {
                if i > 0 && runs[i - 1].3 != run.3 {
                    chars.next();
                }
                news.push(chars.by_ref().take(run.2.chars().count()).collect());
            }
        } else {
            news = runs.iter().map(|run| change(&run.2)).collect();
        }
        let mut tr = self.tr();
        tr.set_stored_marks(None);
        for (run, new) in runs.iter().zip(&news).rev() {
            if *new != run.2 && !new.is_empty() {
                tr.insert_text(new, Some((run.0, run.1)));
            }
        }
        let end = tr.mapping.map(to, -1);
        let sel = Selection::between(&tr.doc, from, end, None);
        tr.set_selection(sel);
        self.dispatch(tr);
    }

    // -----------------------------------------------------------------------------------------
    // Clipboard

    /// What copying the selection puts on the clipboard (`None` for an empty selection).
    pub fn copy(&self) -> Option<ClipboardData> {
        let doc = &self.state.doc;
        let sel = &self.state.selection;
        if sel.empty(doc) {
            return None;
        }
        Some(serialize_for_clipboard(doc, sel.from(doc), sel.to(doc)))
    }

    /// Cut: copies, then deletes the selection.
    pub fn cut(&mut self) -> Option<ClipboardData> {
        let data = self.copy()?;
        let mut tr = self.tr();
        tr.delete_selection();
        self.dispatch(tr);
        Some(data)
    }

    /// A paste from the system clipboard (a DOM `paste` event): HTML is preferred over plain
    /// text unless `plain` (Shift held). Returns whether anything was pasted.
    pub fn paste(&mut self, text: Option<&str>, html: Option<&str>, plain: bool) -> bool {
        self.pasted_from_editor = html.is_some_and(|h| h.contains("data-pm-slice"));
        self.do_paste(text, html, plain)
    }

    /// `view.pasteHTML(html)` (as the reference harness calls it).
    pub fn paste_html(&mut self, html: &str) -> bool {
        self.do_paste(None, Some(html), false)
    }

    /// `view.pasteText(text)`.
    pub fn paste_text(&mut self, text: &str) -> bool {
        self.do_paste(Some(text), None, true)
    }

    fn do_paste(&mut self, text: Option<&str>, html: Option<&str>, prefer_plain: bool) -> bool {
        let doc = self.state.doc.clone();
        let rfrom = self.state.selection.rfrom(&doc);
        let (slice, _) = parse_from_clipboard(text, html, prefer_plain, &rfrom);
        // The Link extension's paste handler: a URL pasted over a selection links it.
        if !self.state.selection.empty(&doc) {
            let s = slice.clone().unwrap_or_default();
            let text_content: String = s.content.nodes().iter().map(|n| n.text_content()).collect();
            if !text_content.is_empty() {
                let link = crate::linkify::find(&text_content).into_iter().find(|l| l.value == text_content);
                if let Some(l) = link {
                    if crate::linkify::should_auto_link(&l.value) {
                        let href = l.href.clone();
                        return self.command(|tr, _, _| cmds::set_mark(tr, Mark::link(LinkAttrs::new(href))));
                    }
                }
            }
        }
        let Some(slice) = slice else { return false };
        let mut tr = self.tr();
        let single = if slice.open_start == 0 && slice.open_end == 0 && slice.content.child_count() == 1 { slice.content.first_child().cloned() } else { None };
        match single {
            Some(node) => tr.replace_selection_with(node, prefer_plain),
            None => tr.replace_selection(slice),
        }
        tr.meta.paste = true;
        self.dispatch(tr);
        true
    }
}

/// The second command of the core Backspace handler: clears a non-paragraph empty textblock
/// at the start of the document.
fn core_clear_at_start(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let anchor = sel.ranchor(&doc);
    let parent = anchor.parent().clone();
    let is_at_start = Selection::at_start(&doc).from(&doc) == anchor.pos;
    if !sel.empty(&doc) || !parent.is_textblock() || !parent.text_content().is_empty() || !is_at_start || parent.node_type() == NodeType::Paragraph {
        return false;
    }
    cmds::clear_nodes(tr)
}

fn toggle_on(tr: &mut Transaction, format: Format) -> bool {
    match format {
        Format::Bold => cmds::toggle_mark(tr, Mark::new(MarkType::Bold)),
        Format::Italic => cmds::toggle_mark(tr, Mark::new(MarkType::Italic)),
        Format::Underline => cmds::toggle_mark(tr, Mark::new(MarkType::Underline)),
        Format::Strike => cmds::toggle_mark(tr, Mark::new(MarkType::Strike)),
        Format::Code => cmds::toggle_mark(tr, Mark::new(MarkType::Code)),
        Format::Link => cmds::unset_mark(tr, MarkType::Link),
        Format::BulletList => cmds::toggle_list(tr, NodeType::BulletList),
        Format::OrderedList => cmds::toggle_list(tr, NodeType::OrderedList),
        Format::Blockquote => cmds::toggle_wrap(tr, NodeType::Blockquote),
        Format::CodeBlock => cmds::toggle_node(tr, NodeType::CodeBlock, NodeType::Paragraph, |a| a, None),
        Format::Paragraph => cmds::set_node(tr, NodeType::Paragraph, |a| a),
        Format::Heading(l) => cmds::toggle_node(tr, NodeType::Heading, NodeType::Paragraph, move |a: AttrsArg| a.level(l), Some(&move |n: &Node| n.attrs().level == l)),
    }
}

/// `unlinkTrailingWhitespace(tr, range, link)`.
fn unlink_trailing_whitespace(tr: &mut Transaction, range: (usize, usize)) {
    let (rfrom, rto) = range;
    if rto > tr.doc.content().size() {
        return;
    }
    let end = tr.doc.resolve(rto);
    if !end.node_before().is_some_and(|n| n.is_text()) {
        return;
    }
    let inserted = tr.doc.text_between(rfrom, rto, Some("\u{fffc}"), Some("\u{fffc}"));
    let trailing: usize = inserted.chars().rev().take_while(|c| is_ws(*c)).map(char::len_utf8).sum();
    if trailing == 0 {
        return;
    }
    let ws_from = rto.saturating_sub(trailing);
    let links: Vec<Mark> = rules::marks_between(&tr.doc, ws_from, rto).into_iter().filter(|(m, _, _)| m.kind == MarkType::Link).map(|(m, _, _)| m).collect();
    if links.is_empty() {
        return;
    }
    if let Some(after) = end.node_after() {
        if links.iter().any(|m| m.is_in_set(after.marks())) {
            return;
        }
    }
    let stored = tr.stored_marks().cloned();
    tr.remove_mark(ws_from, rto, Some(MarkType::Link));
    tr.set_stored_marks(stored);
    let sel = tr.selection();
    if sel.empty(&tr.doc) && sel.from(&tr.doc) == rto {
        tr.remove_stored_mark(MarkType::Link);
    }
}

/// TipTap's `getChangedRanges(transform)`: `(old range, new range)` pairs.
fn changed_ranges(transform: &Transform) -> Vec<((usize, usize), (usize, usize))> {
    let mapping = &transform.mapping;
    let inverted = invert_mapping(mapping);
    let mut changes: Vec<((usize, usize), (usize, usize))> = Vec::new();
    for (index, map) in mapping.maps.iter().enumerate() {
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        if map.ranges.is_empty() {
            match &transform.steps[index] {
                Step::AddMark { from, to, .. } | Step::RemoveMark { from, to, .. } => ranges.push((*from, *to)),
                _ => continue,
            }
        } else {
            map.for_each(|from, to, _, _| ranges.push((from, to)));
        }
        let rest = mapping.slice(index);
        for (from, to) in ranges {
            let new_start = rest.map(from, -1);
            let new_end = rest.map(to, 1);
            let old_start = inverted.map(new_start, -1);
            let old_end = inverted.map(new_end, 1);
            changes.push(((old_start, old_end), (new_start, new_end)));
        }
    }
    // simplifyChangedRanges
    let mut unique: Vec<((usize, usize), (usize, usize))> = Vec::new();
    for c in changes {
        if !unique.contains(&c) {
            unique.push(c);
        }
    }
    if unique.len() == 1 {
        return unique;
    }
    unique
        .iter()
        .enumerate()
        .filter(|(i, c)| {
            !unique.iter().enumerate().any(|(j, o)| {
                j != *i && c.0 .0 >= o.0 .0 && c.0 .1 <= o.0 .1 && c.1 .0 >= o.1 .0 && c.1 .1 <= o.1 .1
            })
        })
        .map(|(_, c)| *c)
        .collect()
}

fn invert_mapping(mapping: &Mapping) -> Mapping {
    use crate::transform::StepMap;
    let maps = mapping
        .maps
        .iter()
        .rev()
        .map(|m| {
            let mut diff: isize = 0;
            let ranges = m
                .ranges
                .iter()
                .map(|&(start, old, new)| {
                    let r = ((start as isize + diff) as usize, new, old);
                    diff += new as isize - old as isize;
                    r
                })
                .collect();
            StepMap { ranges }
        })
        .collect();
    Mapping { maps }
}
