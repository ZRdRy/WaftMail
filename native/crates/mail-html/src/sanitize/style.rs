//! What WebKit does to an `<img style>` attribute when the sanitizer runs
//! `img.style.maxWidth = "100%"; img.style.height = "auto"; img.style.borderRadius = "6px"`.
//!
//! WebKit parses the attribute into a declaration block (longhands only, invalid and
//! unsupported declarations dropped, later duplicates winning, `!important` ones moved to
//! the end), applies each setter (a longhand that is already identical is left alone, a
//! different one is replaced where it stands, a new one is appended) and, if anything
//! changed, rewrites the whole attribute from the block (`cssText`): values in WebKit's
//! canonical form, longhands folded back into shorthands where all of them are present.
//!
//! This module reproduces that for the properties and values mail actually puts on images
//! (box sizes, margins, borders, outlines, backgrounds, colours, fonts, text decoration,
//! shadows, display and friends). Values of other known properties are kept with a generic
//! token normalisation; unknown properties are dropped as WebKit drops them. The property
//! list and every rule here were read off the WebKit build the app's tests use
//! (Playwright WebKit 2388); the equivalence test compares the result with that engine.

use std::collections::{HashMap, HashSet};

use super::style_props::{ALIASES, KNOWN_PROPERTIES};

/// Applies `edits` (property, value) as CSSOM setters to the style attribute `existing` and
/// returns the new attribute value, or `None` when WebKit would leave the attribute alone.
pub(crate) fn set_inline_properties(existing: Option<&str>, edits: &[(&str, &str)], quirks: bool) -> Option<String> {
    let mut style = InlineStyle::parse(existing, quirks);
    for (name, value) in edits {
        style.set(name, value, false);
    }
    style.changed().then(|| style.css_text())
}

/// An element's inline style declaration block (`element.style`) as WebKit keeps it.
///
/// `quirks` is WebKit's parser mode for the element: quirks for HTML elements of a quirks
/// mode document, and for every non-HTML (SVG, MathML) element whatever the document's mode.
#[derive(Clone, Debug)]
pub(crate) struct InlineStyle {
    block: Vec<Prop>,
    quirks: bool,
    changed: bool,
}

impl InlineStyle {
    /// The block of a `style` attribute (`None` when there is none).
    pub fn parse(attribute: Option<&str>, quirks: bool) -> InlineStyle {
        InlineStyle { block: parse_block(attribute.unwrap_or(""), quirks), quirks, changed: false }
    }

    /// `style.getPropertyValue(name)` (what `style.backgroundColor` and friends return):
    /// a longhand's value, a shorthand's value when all its longhands allow one, else "".
    pub fn get(&self, name: &str) -> String {
        let written = lower(name);
        let name = ALIASES.iter().find(|(alias, _)| *alias == written).map_or(written.as_str(), |(_, to)| *to);
        if let Some(sh) = shorthand_id(name) {
            let list = longhands_of(sh);
            let props: Option<Vec<&Prop>> = list.iter().map(|l| self.block.iter().find(|p| p.name == *l)).collect();
            let Some(props) = props else { return String::new() };
            if props.iter().any(|p| p.pending.is_some()) {
                // A `var()` shorthand: its text, when every longhand came from it.
                let first = &props[0].pending;
                let same = props.iter().all(|p| p.pending == *first && p.important == props[0].important);
                return match first {
                    Some((from, text)) if same && *from == sh => text.clone(),
                    _ => String::new(),
                };
            }
            let index: HashMap<&str, usize> = self.block.iter().enumerate().map(|(i, p)| (p.name.as_str(), i)).collect();
            return serialize_shorthand(sh, &self.block, &index).unwrap_or_default();
        }
        match self.block.iter().find(|p| p.name == name) {
            Some(p) if p.pending.is_none() => p.value.clone(),
            _ => String::new(),
        }
    }

    /// `style.setProperty(name, value, important ? "important" : "")`, which is also what
    /// `style.backgroundColor = value` does (not important). An invalid value changes nothing;
    /// a longhand that is already identical is left alone, a different one is replaced where it
    /// stands and a new one is appended. Returns whether the block changed.
    pub fn set(&mut self, name: &str, value: &str, important: bool) -> bool {
        let source = format!("{name}: {value}{}", if important { " !important" } else { "" });
        let toks = tokenize(&source);
        let tree = build(&toks);
        let Some(decl) = parse_declaration(&tree, &source_chars(&source), self.quirks) else { return false };
        let mut changed = false;
        for prop in decl {
            match self.block.iter_mut().find(|p| p.name == prop.name) {
                Some(slot) if *slot == prop => {}
                Some(slot) => {
                    *slot = prop;
                    changed = true;
                }
                None => {
                    self.block.push(prop);
                    changed = true;
                }
            }
        }
        self.changed |= changed;
        changed
    }

    /// Whether a setter changed the block since it was parsed (WebKit then rewrites the
    /// attribute from the block; otherwise the attribute keeps its text).
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// `style.cssText`: the block written out as WebKit writes the attribute.
    pub fn css_text(&self) -> String {
        serialize_block(&self.block)
    }
}

// ----- tokens ----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
struct Num {
    value: f64,
    integer: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Function(String),
    AtKeyword(String),
    Hash(String),
    Str(String),
    BadStr,
    Url(String),
    BadUrl,
    Delim(char),
    Number(Num, String),
    Percentage(Num),
    Dimension(Num, String, String),
    Ws,
    Colon,
    Semicolon,
    Comma,
    Open(char),
    Close(char),
    Cdo,
    Cdc,
}

fn source_chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

struct Lexer {
    c: Vec<char>,
    i: usize,
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

impl Lexer {
    fn at(&self, k: usize) -> Option<char> {
        self.c.get(self.i + k).copied()
    }

    fn valid_escape(&self, k: usize) -> bool {
        self.at(k) == Some('\\') && !matches!(self.at(k + 1), Some('\n' | '\r' | '\u{c}') | None)
    }

    fn starts_ident(&self, k: usize) -> bool {
        match self.at(k) {
            Some('-') => matches!(self.at(k + 1), Some(c) if is_name_start(c) || c == '-') || self.valid_escape(k + 1),
            Some('\\') => self.valid_escape(k),
            Some(c) => is_name_start(c),
            None => false,
        }
    }

    fn starts_number(&self, k: usize) -> bool {
        match self.at(k) {
            Some('+' | '-') => {
                matches!(self.at(k + 1), Some(c) if c.is_ascii_digit())
                    || (self.at(k + 1) == Some('.') && matches!(self.at(k + 2), Some(c) if c.is_ascii_digit()))
            }
            Some('.') => matches!(self.at(k + 1), Some(c) if c.is_ascii_digit()),
            Some(c) => c.is_ascii_digit(),
            None => false,
        }
    }

    fn escape(&mut self) -> char {
        // Called after the backslash.
        let Some(c) = self.at(0) else { return '\u{fffd}' };
        if c.is_ascii_hexdigit() {
            let mut v = 0u32;
            let mut n = 0;
            while n < 6 {
                match self.at(0) {
                    Some(h) if h.is_ascii_hexdigit() => {
                        v = v * 16 + h.to_digit(16).unwrap();
                        self.i += 1;
                        n += 1;
                    }
                    _ => break,
                }
            }
            if matches!(self.at(0), Some(w) if is_ws(w)) {
                self.i += 1;
            }
            return match char::from_u32(v) {
                Some(ch) if v != 0 => ch,
                _ => '\u{fffd}',
            };
        }
        self.i += 1;
        c
    }

    fn name(&mut self) -> String {
        let mut s = String::new();
        loop {
            match self.at(0) {
                Some(c) if is_name(c) => {
                    s.push(c);
                    self.i += 1;
                }
                Some('\\') if self.valid_escape(0) => {
                    self.i += 1;
                    s.push(self.escape());
                }
                _ => return s,
            }
        }
    }

    fn number(&mut self) -> (Num, String) {
        let mut repr = String::new();
        let mut integer = true;
        if let Some(c @ ('+' | '-')) = self.at(0) {
            repr.push(c);
            self.i += 1;
        }
        while let Some(c) = self.at(0).filter(char::is_ascii_digit) {
            repr.push(c);
            self.i += 1;
        }
        if self.at(0) == Some('.') && matches!(self.at(1), Some(c) if c.is_ascii_digit()) {
            integer = false;
            repr.push('.');
            self.i += 1;
            while let Some(c) = self.at(0).filter(char::is_ascii_digit) {
                repr.push(c);
                self.i += 1;
            }
        }
        if matches!(self.at(0), Some('e' | 'E')) {
            let digit_at = if matches!(self.at(1), Some('+' | '-')) { 2 } else { 1 };
            if matches!(self.at(digit_at), Some(c) if c.is_ascii_digit()) {
                integer = false;
                for _ in 0..digit_at {
                    repr.push(self.at(0).unwrap());
                    self.i += 1;
                }
                while let Some(c) = self.at(0).filter(char::is_ascii_digit) {
                    repr.push(c);
                    self.i += 1;
                }
            }
        }
        let value = repr.parse::<f64>().unwrap_or(0.0);
        (Num { value, integer }, repr)
    }

    fn string(&mut self, quote: char) -> Tok {
        let mut s = String::new();
        loop {
            match self.at(0) {
                None => return Tok::Str(s),
                Some(c) if c == quote => {
                    self.i += 1;
                    return Tok::Str(s);
                }
                Some('\n' | '\r' | '\u{c}') => return Tok::BadStr,
                Some('\\') => match self.at(1) {
                    None => self.i += 1,
                    Some('\n' | '\r' | '\u{c}') => self.i += 2,
                    Some(_) => {
                        self.i += 1;
                        s.push(self.escape());
                    }
                },
                Some(c) => {
                    s.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn url(&mut self) -> Tok {
        let mut s = String::new();
        while matches!(self.at(0), Some(c) if is_ws(c)) {
            self.i += 1;
        }
        loop {
            match self.at(0) {
                None => return Tok::Url(s),
                Some(')') => {
                    self.i += 1;
                    return Tok::Url(s);
                }
                Some(c) if is_ws(c) => {
                    while matches!(self.at(0), Some(c) if is_ws(c)) {
                        self.i += 1;
                    }
                    match self.at(0) {
                        None => return Tok::Url(s),
                        Some(')') => {
                            self.i += 1;
                            return Tok::Url(s);
                        }
                        _ => return self.bad_url(),
                    }
                }
                Some('"' | '\'' | '(') => return self.bad_url(),
                Some(c) if (c as u32) < 0x20 && c != '\t' || c == '\u{7f}' => return self.bad_url(),
                Some('\\') => {
                    if self.valid_escape(0) {
                        self.i += 1;
                        s.push(self.escape());
                    } else {
                        return self.bad_url();
                    }
                }
                Some(c) => {
                    s.push(c);
                    self.i += 1;
                }
            }
        }
    }

    fn bad_url(&mut self) -> Tok {
        loop {
            match self.at(0) {
                None => return Tok::BadUrl,
                Some(')') => {
                    self.i += 1;
                    return Tok::BadUrl;
                }
                Some('\\') if self.valid_escape(0) => {
                    self.i += 1;
                    self.escape();
                }
                Some(_) => self.i += 1,
            }
        }
    }

    fn ident_like(&mut self) -> Tok {
        let name = self.name();
        if self.at(0) == Some('(') {
            self.i += 1;
            if name.eq_ignore_ascii_case("url") {
                let mut k = 0;
                while matches!(self.at(k), Some(c) if is_ws(c)) {
                    k += 1;
                }
                if matches!(self.at(k), Some('"' | '\'')) {
                    return Tok::Function(name);
                }
                return self.url();
            }
            return Tok::Function(name);
        }
        Tok::Ident(name)
    }

    fn numeric(&mut self) -> Tok {
        let (num, repr) = self.number();
        if self.starts_ident(0) {
            let unit = self.name();
            return Tok::Dimension(num, unit, repr);
        }
        if self.at(0) == Some('%') {
            self.i += 1;
            return Tok::Percentage(num);
        }
        Tok::Number(num, repr)
    }

    /// The next token with its start and end offsets, `None` at the end.
    fn next(&mut self) -> Option<(Tok, usize, usize)> {
        loop {
            if self.at(0) == Some('/') && self.at(1) == Some('*') {
                self.i += 2;
                while self.at(0).is_some() && !(self.at(0) == Some('*') && self.at(1) == Some('/')) {
                    self.i += 1;
                }
                self.i = (self.i + 2).min(self.c.len());
                continue;
            }
            break;
        }
        let start = self.i;
        let c = self.at(0)?;
        let tok = if is_ws(c) {
            while matches!(self.at(0), Some(c) if is_ws(c)) {
                self.i += 1;
            }
            Tok::Ws
        } else {
            match c {
                '"' | '\'' => {
                    self.i += 1;
                    self.string(c)
                }
                '#' => {
                    if matches!(self.at(1), Some(c) if is_name(c)) || self.valid_escape(1) {
                        self.i += 1;
                        Tok::Hash(self.name())
                    } else {
                        self.i += 1;
                        Tok::Delim('#')
                    }
                }
                '(' | '[' | '{' => {
                    self.i += 1;
                    Tok::Open(c)
                }
                ')' | ']' | '}' => {
                    self.i += 1;
                    Tok::Close(c)
                }
                ',' => {
                    self.i += 1;
                    Tok::Comma
                }
                ':' => {
                    self.i += 1;
                    Tok::Colon
                }
                ';' => {
                    self.i += 1;
                    Tok::Semicolon
                }
                '+' | '.' if self.starts_number(0) => self.numeric(),
                '-' if self.starts_number(0) => self.numeric(),
                '-' if self.at(1) == Some('-') && self.at(2) == Some('>') => {
                    self.i += 3;
                    Tok::Cdc
                }
                '-' if self.starts_ident(0) => self.ident_like(),
                '<' if self.at(1) == Some('!') && self.at(2) == Some('-') && self.at(3) == Some('-') => {
                    self.i += 4;
                    Tok::Cdo
                }
                '@' if self.starts_ident(1) => {
                    self.i += 1;
                    Tok::AtKeyword(self.name())
                }
                '\\' if self.valid_escape(0) => self.ident_like(),
                c if c.is_ascii_digit() => self.numeric(),
                c if is_name_start(c) => self.ident_like(),
                c => {
                    self.i += 1;
                    Tok::Delim(c)
                }
            }
        };
        Some((tok, start, self.i))
    }
}

fn tokenize(s: &str) -> Vec<(Tok, usize, usize)> {
    let c: Vec<char> = s.replace("\r\n", "\n").replace('\0', "\u{fffd}").chars().collect();
    let mut lexer = Lexer { c, i: 0 };
    let mut out = Vec::new();
    while let Some(t) = lexer.next() {
        out.push(t);
    }
    out
}

// ----- component values --------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Cv {
    T(Tok),
    /// A function: lower-cased name as written (case kept) and its arguments.
    F(String, Vec<Cv>),
    B(char, Vec<Cv>),
}

/// A top-level component value with its character span in the source.
struct Top {
    cv: Cv,
    start: usize,
    end: usize,
}

fn build(toks: &[(Tok, usize, usize)]) -> Vec<Top> {
    fn nested(toks: &[(Tok, usize, usize)], i: &mut usize, close: char) -> (Vec<Cv>, usize) {
        let mut out = Vec::new();
        while *i < toks.len() {
            let (t, _, end) = &toks[*i];
            *i += 1;
            match t {
                Tok::Close(c) if *c == close => return (out, *end),
                _ => out.push(one(toks, i, t.clone())),
            }
        }
        (out, toks.last().map_or(0, |t| t.2))
    }
    fn one(toks: &[(Tok, usize, usize)], i: &mut usize, t: Tok) -> Cv {
        match t {
            Tok::Function(name) => Cv::F(name, nested(toks, i, ')').0),
            Tok::Open(c) => {
                let close = match c {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                Cv::B(c, nested(toks, i, close).0)
            }
            t => Cv::T(t),
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let (t, start, _) = toks[i].clone();
        i += 1;
        let cv = one(toks, &mut i, t);
        let end = if i == 0 { start } else { toks[i - 1].2 };
        out.push(Top { cv, start, end });
    }
    out
}

fn is_ws_cv(cv: &Cv) -> bool {
    matches!(cv, Cv::T(Tok::Ws))
}

// ----- declaration block -----------------------------------------------------------------------

/// One stored longhand (or a custom property, or a property this module keeps whole).
#[derive(Clone, Debug, PartialEq)]
struct Prop {
    name: String,
    value: String,
    important: bool,
    /// The shorthand that set it (WebKit keeps this and compares it).
    shorthand: Option<&'static str>,
    implicit: bool,
    /// A shorthand value WebKit keeps as written (`var()` in it, or a `border-image` this
    /// module does not take apart): the shorthand and its text.
    pending: Option<(&'static str, String)>,
    /// Background longhands: each layer's value and whether the shorthand left it out.
    layers: Vec<(String, bool)>,
}

impl Prop {
    fn new(name: &str, value: String) -> Prop {
        Prop { name: name.to_owned(), value, important: false, shorthand: None, implicit: false, pending: None, layers: Vec::new() }
    }
}

fn parse_block(source: &str, quirks: bool) -> Vec<Prop> {
    let chars = source_chars(&source.replace("\r\n", "\n").replace('\0', "\u{fffd}"));
    let tree = build(&tokenize(source));
    let mut parsed: Vec<Prop> = Vec::new();
    let mut i = 0;
    while i < tree.len() {
        match &tree[i].cv {
            Cv::T(Tok::Ws | Tok::Semicolon) => i += 1,
            Cv::T(Tok::AtKeyword(_)) => {
                // An at-rule ends at `;` or after its `{}` block.
                while i < tree.len() {
                    let cv = &tree[i].cv;
                    i += 1;
                    if matches!(cv, Cv::T(Tok::Semicolon) | Cv::B('{', _)) {
                        break;
                    }
                }
            }
            _ => {
                let start = i;
                while i < tree.len() && !matches!(tree[i].cv, Cv::T(Tok::Semicolon)) {
                    i += 1;
                }
                if let Some(props) = parse_declaration(&tree[start..i], &chars, quirks) {
                    parsed.extend(props);
                }
            }
        }
    }
    // Later declarations win, `!important` ones over normal ones; normal ones come first.
    let mut out: Vec<Option<Prop>> = vec![None; parsed.len()];
    let mut seen: HashSet<String> = HashSet::new();
    let mut slot = parsed.len();
    for important in [true, false] {
        for prop in parsed.iter().rev() {
            if prop.important != important || !seen.insert(prop.name.clone()) {
                continue;
            }
            slot -= 1;
            out[slot] = Some(prop.clone());
        }
    }
    out.into_iter().flatten().collect()
}

const CSS_WIDE: &[&str] = &["inherit", "initial", "revert", "revert-layer", "unset"];

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn has_var(cvs: &[Cv]) -> bool {
    cvs.iter().any(|cv| match cv {
        Cv::F(name, args) => name.eq_ignore_ascii_case("var") || name.eq_ignore_ascii_case("env") || has_var(args),
        Cv::B(_, inner) => has_var(inner),
        _ => false,
    })
}

/// Parses `name: value [!important]` into the longhands it sets.
fn parse_declaration(decl: &[Top], chars: &[char], quirks: bool) -> Option<Vec<Prop>> {
    let mut k = 0;
    while k < decl.len() && is_ws_cv(&decl[k].cv) {
        k += 1;
    }
    let Cv::T(Tok::Ident(raw_name)) = &decl.get(k)?.cv else { return None };
    k += 1;
    while k < decl.len() && is_ws_cv(&decl[k].cv) {
        k += 1;
    }
    if !matches!(decl.get(k)?.cv, Cv::T(Tok::Colon)) {
        return None;
    }
    k += 1;
    let mut value: Vec<&Top> = decl[k..].iter().collect();
    let trim = |v: &mut Vec<&Top>| {
        while v.first().is_some_and(|t| is_ws_cv(&t.cv)) {
            v.remove(0);
        }
        while v.last().is_some_and(|t| is_ws_cv(&t.cv)) {
            v.pop();
        }
    };
    trim(&mut value);
    let mut important = false;
    if let Some(Top { cv: Cv::T(Tok::Ident(word)), .. }) = value.last() {
        if word.eq_ignore_ascii_case("important") {
            let mut j = value.len() - 1;
            while j > 0 && is_ws_cv(&value[j - 1].cv) {
                j -= 1;
            }
            if j > 0 && matches!(value[j - 1].cv, Cv::T(Tok::Delim('!'))) {
                important = true;
                value.truncate(j - 1);
                trim(&mut value);
            }
        }
    }
    if value.is_empty() {
        return None;
    }
    let raw: String = chars[value[0].start..value[value.len() - 1].end].iter().collect();
    let items: Vec<Cv> = value.iter().map(|t| t.cv.clone()).collect();

    if raw_name.starts_with("--") {
        let mut p = Prop::new(raw_name, raw.trim().to_owned());
        p.important = important;
        return Some(vec![p]);
    }
    let written = lower(raw_name);
    let name = ALIASES.iter().find(|(alias, _)| *alias == written).map_or(written.as_str(), |(_, to)| *to).to_owned();
    if KNOWN_PROPERTIES.binary_search(&name.as_str()).is_err() {
        return None;
    }
    let comps: Vec<&Cv> = items.iter().filter(|cv| !is_ws_cv(cv)).collect();
    let mut props = parse_property(&name, &written, &items, &comps, &raw, quirks)?;
    for p in &mut props {
        p.important = important;
    }
    Some(props)
}

fn shorthand_id(name: &str) -> Option<&'static str> {
    SHORTHANDS.iter().find(|(s, _)| *s == name).map(|(s, _)| *s)
}

fn parse_property(name: &str, written: &str, items: &[Cv], comps: &[&Cv], raw: &str, quirks: bool) -> Option<Vec<Prop>> {
    let shorthand = if written == "-webkit-border-radius" { Some("-webkit-border-radius") } else { shorthand_id(name) };
    let longhands = shorthand.map(|s| longhands_of(if s == "-webkit-border-radius" { "border-radius" } else { s }));
    let make = |l: &str, value: String| {
        let mut p = Prop::new(l, value);
        p.shorthand = shorthand;
        p
    };
    // CSS-wide keywords.
    if let [Cv::T(Tok::Ident(word))] = comps {
        let word = lower(word);
        if CSS_WIDE.contains(&word.as_str()) {
            return Some(match longhands {
                Some(list) => list.iter().map(|l| make(l, word.clone())).collect(),
                None => vec![Prop::new(name, word)],
            });
        }
    }
    // Values with `var()` are kept as written; so is a `border-image` other than `none`.
    let pending = has_var(items)
        || (name == "border-image" && !matches!(comps, [one] if ident(one).as_deref() == Some("none")));
    if pending {
        let text = if has_var(items) { raw.trim().to_owned() } else { generic(items, false)? };
        return Some(match (shorthand, longhands) {
            (Some(sh), Some(list)) => list
                .iter()
                .map(|l| {
                    let mut p = make(l, String::new());
                    p.pending = Some((sh, text.clone()));
                    p
                })
                .collect(),
            _ => vec![Prop::new(name, text)],
        });
    }
    if let Some(sh) = shorthand {
        let parts = parse_shorthand(sh, items, comps, quirks)?;
        return Some(
            parts
                .into_iter()
                .map(|part| {
                    let mut p = make(part.name, part.value);
                    p.implicit = part.implicit;
                    p.layers = part.layers;
                    p
                })
                .collect(),
        );
    }
    let value = parse_longhand(name, items, comps, quirks)?;
    let mut p = Prop::new(name, value);
    if BACKGROUND.contains(&name) && name != "background-color" {
        p.layers = split_layers(&p.value).into_iter().map(|v| (v, false)).collect();
    }
    Some(vec![p])
}

// ----- numbers, lengths, colours -------------------------------------------------------------

/// WebKit's number serialisation: up to six decimals, no trailing zeros, no `-0`.
fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_owned();
    }
    let mut s = format!("{v:.6}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".to_owned();
    }
    s
}

const LENGTH_UNITS: &[&str] = &[
    "cap", "ch", "cm", "cqb", "cqh", "cqi", "cqmax", "cqmin", "cqw", "dvb", "dvh", "dvi", "dvmax", "dvmin", "dvw", "em", "ex", "ic",
    "in", "lh", "lvb", "lvh", "lvi", "lvmax", "lvmin", "lvw", "mm", "pc", "pt", "px", "q", "rcap", "rch", "rem", "rex", "ric",
    "rlh", "svb", "svh", "svi", "svmax", "svmin", "svw", "vb", "vh", "vi", "vmax", "vmin", "vw",
];
const OTHER_UNITS: &[&str] = &["deg", "dpcm", "dpi", "dppx", "fr", "grad", "hz", "khz", "ms", "rad", "s", "turn", "x"];

fn is_length_unit(u: &str) -> bool {
    LENGTH_UNITS.contains(&lower(u).as_str())
}

/// What a length-taking property accepts.
#[derive(Clone, Copy)]
struct L {
    negative: bool,
    percent: bool,
    /// The quirks-mode unitless length quirk (only in quirks documents).
    unitless: bool,
}

const LP: L = L { negative: true, percent: true, unitless: false };
const LP_POS: L = L { negative: false, percent: true, unitless: false };

fn length(cv: &Cv, l: L) -> Option<String> {
    match cv {
        Cv::T(Tok::Dimension(n, unit, _)) if is_length_unit(unit) => {
            (l.negative || n.value >= 0.0).then(|| format!("{}{}", fmt_num(n.value), lower(unit)))
        }
        Cv::T(Tok::Number(n, _)) if n.value == 0.0 => Some("0px".to_owned()),
        Cv::T(Tok::Number(n, _)) if l.unitless => (l.negative || n.value >= 0.0).then(|| format!("{}px", fmt_num(n.value))),
        Cv::T(Tok::Percentage(n)) if l.percent => (l.negative || n.value >= 0.0).then(|| format!("{}%", fmt_num(n.value))),
        Cv::F(name, args) => {
            let lname = lower(name);
            match lname.as_str() {
                "calc" | "-webkit-calc" => calc(args, l.percent),
                "min" | "max" | "clamp" => generic_fn(&lname, args, false),
                _ => None,
            }
        }
        _ => None,
    }
}

fn number(cv: &Cv) -> Option<f64> {
    match cv {
        Cv::T(Tok::Number(n, _)) => Some(n.value),
        _ => None,
    }
}

fn ident(cv: &Cv) -> Option<String> {
    match cv {
        Cv::T(Tok::Ident(s)) => Some(lower(s)),
        _ => None,
    }
}

fn keyword(cv: &Cv, list: &[&str]) -> Option<String> {
    ident(cv).filter(|w| list.contains(&w.as_str()))
}

/// `calc()`: sums of like terms, numbers first, then percentages, then units in order.
fn calc(args: &[Cv], percent: bool) -> Option<String> {
    type Terms = Vec<(String, f64)>;
    fn add(a: &mut Terms, b: Terms, sign: f64) {
        for (u, v) in b {
            match a.iter_mut().find(|(au, _)| *au == u) {
                Some(t) => t.1 += sign * v,
                None => a.push((u, sign * v)),
            }
        }
    }
    fn unit(cvs: &[&Cv], i: &mut usize) -> Option<Terms> {
        let cv = cvs.get(*i)?;
        *i += 1;
        match cv {
            Cv::T(Tok::Number(n, _)) => Some(vec![(String::new(), n.value)]),
            Cv::T(Tok::Percentage(n)) => Some(vec![("%".to_owned(), n.value)]),
            Cv::T(Tok::Dimension(n, u, _)) if is_length_unit(u) => Some(vec![(lower(u), n.value)]),
            Cv::B('(', inner) => sum_of(inner),
            Cv::F(name, inner) if name.eq_ignore_ascii_case("calc") => sum_of(inner),
            _ => None,
        }
    }
    fn product(cvs: &[&Cv], i: &mut usize) -> Option<Terms> {
        let mut acc = unit(cvs, i)?;
        while let Some(Cv::T(Tok::Delim(op @ ('*' | '/')))) = cvs.get(*i) {
            *i += 1;
            let rhs = unit(cvs, i)?;
            let scalar = |t: &Terms| (t.len() == 1 && t[0].0.is_empty()).then(|| t[0].1);
            if *op == '*' {
                if let Some(s) = scalar(&rhs) {
                    acc.iter_mut().for_each(|t| t.1 *= s);
                } else {
                    let s = scalar(&acc)?;
                    acc = rhs.into_iter().map(|(u, v)| (u, v * s)).collect();
                }
            } else {
                let s = scalar(&rhs)?;
                if s == 0.0 {
                    return None;
                }
                acc.iter_mut().for_each(|t| t.1 /= s);
            }
        }
        Some(acc)
    }
    fn sum_of(cvs: &[Cv]) -> Option<Terms> {
        let comps: Vec<&Cv> = cvs.iter().filter(|c| !is_ws_cv(c)).collect();
        let mut i = 0;
        let mut acc = product(&comps, &mut i)?;
        while i < comps.len() {
            let sign = match comps[i] {
                Cv::T(Tok::Delim('+')) => 1.0,
                Cv::T(Tok::Delim('-')) => -1.0,
                _ => return None,
            };
            i += 1;
            let rhs = product(&comps, &mut i)?;
            add(&mut acc, rhs, sign);
        }
        Some(acc)
    }
    let mut terms = sum_of(args)?;
    if terms.iter().any(|(u, _)| u.is_empty()) || (!percent && terms.iter().any(|(u, _)| u == "%")) {
        return None;
    }
    terms.sort_by(|a, b| {
        let rank = |u: &str| if u == "%" { 0 } else { 1 };
        rank(&a.0).cmp(&rank(&b.0)).then(a.0.cmp(&b.0))
    });
    let mut out = String::from("calc(");
    for (k, (u, v)) in terms.iter().enumerate() {
        if k == 0 {
            out.push_str(&format!("{}{u}", fmt_num(*v)));
        } else if *v < 0.0 {
            out.push_str(&format!(" - {}{u}", fmt_num(-v)));
        } else {
            out.push_str(&format!(" + {}{u}", fmt_num(*v)));
        }
    }
    out.push(')');
    Some(out)
}

const NAMED_COLORS: &[&str] = &[
    "aliceblue", "antiquewhite", "aqua", "aquamarine", "azure", "beige", "bisque", "black", "blanchedalmond", "blue", "blueviolet",
    "brown", "burlywood", "cadetblue", "chartreuse", "chocolate", "coral", "cornflowerblue", "cornsilk", "crimson", "cyan",
    "darkblue", "darkcyan", "darkgoldenrod", "darkgray", "darkgreen", "darkgrey", "darkkhaki", "darkmagenta", "darkolivegreen",
    "darkorange", "darkorchid", "darkred", "darksalmon", "darkseagreen", "darkslateblue", "darkslategray", "darkslategrey",
    "darkturquoise", "darkviolet", "deeppink", "deepskyblue", "dimgray", "dimgrey", "dodgerblue", "firebrick", "floralwhite",
    "forestgreen", "fuchsia", "gainsboro", "ghostwhite", "gold", "goldenrod", "gray", "green", "greenyellow", "grey", "honeydew",
    "hotpink", "indianred", "indigo", "ivory", "khaki", "lavender", "lavenderblush", "lawngreen", "lemonchiffon", "lightblue",
    "lightcoral", "lightcyan", "lightgoldenrodyellow", "lightgray", "lightgreen", "lightgrey", "lightpink", "lightsalmon",
    "lightseagreen", "lightskyblue", "lightslategray", "lightslategrey", "lightsteelblue", "lightyellow", "lime", "limegreen",
    "linen", "magenta", "maroon", "mediumaquamarine", "mediumblue", "mediumorchid", "mediumpurple", "mediumseagreen",
    "mediumslateblue", "mediumspringgreen", "mediumturquoise", "mediumvioletred", "midnightblue", "mintcream", "mistyrose",
    "moccasin", "navajowhite", "navy", "oldlace", "olive", "olivedrab", "orange", "orangered", "orchid", "palegoldenrod",
    "palegreen", "paleturquoise", "palevioletred", "papayawhip", "peachpuff", "peru", "pink", "plum", "powderblue", "purple",
    "rebeccapurple", "red", "rosybrown", "royalblue", "saddlebrown", "salmon", "sandybrown", "seagreen", "seashell", "sienna",
    "silver", "skyblue", "slateblue", "slategray", "slategrey", "snow", "springgreen", "steelblue", "tan", "teal", "thistle",
    "tomato", "turquoise", "violet", "wheat", "white", "whitesmoke", "yellow", "yellowgreen",
];

const SYSTEM_COLORS: &[&str] = &[
    "-webkit-activelink", "-webkit-focus-ring-color", "-webkit-link", "-webkit-text", "accentcolor", "accentcolortext",
    "activeborder", "activebuttontext", "activecaption", "activetext", "appworkspace", "background", "buttonborder", "buttonface",
    "buttonhighlight", "buttonshadow", "buttontext", "canvas", "canvastext", "captiontext", "currentcolor", "field", "fieldtext",
    "graytext", "highlight", "highlighttext", "inactiveborder", "inactivecaption", "inactivecaptiontext", "infobackground",
    "infotext", "linktext", "mark", "marktext", "menu", "menutext", "scrollbar", "selecteditem", "selecteditemtext",
    "threeddarkshadow", "threedface", "threedhighlight", "threedlightshadow", "threedshadow", "transparent", "visitedtext",
    "window", "windowframe", "windowtext",
];

fn rgba_string(r: u8, g: u8, b: u8, a: u8) -> String {
    if a == 255 {
        format!("rgb({r}, {g}, {b})")
    } else {
        let alpha = a as f64 / 255.0;
        let two = (alpha * 100.0).round() / 100.0;
        let text = if ((two * 255.0) + 0.5).floor() as i64 == a as i64 { two } else { (alpha * 1000.0).round() / 1000.0 };
        format!("rgba({r}, {g}, {b}, {})", fmt_num(text))
    }
}

fn hex_color(h: &str) -> Option<String> {
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let d: Vec<u8> = h.chars().map(|c| c.to_digit(16).unwrap() as u8).collect();
    let (r, g, b, a) = match d.len() {
        3 => (d[0] * 17, d[1] * 17, d[2] * 17, 255),
        4 => (d[0] * 17, d[1] * 17, d[2] * 17, d[3] * 17),
        6 => (d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5], 255),
        8 => (d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5], d[6] * 16 + d[7]),
        _ => return None,
    };
    Some(rgba_string(r, g, b, a))
}

fn channel(v: f64) -> u8 {
    (v.clamp(0.0, 255.0) + 0.5).floor() as u8
}

/// `rgb()`, `rgba()`, `hsl()`, `hsla()` in WebKit's resolved form.
fn color_function(name: &str, args: &[Cv]) -> Option<String> {
    let comps: Vec<&Cv> = args.iter().filter(|c| !is_ws_cv(c)).collect();
    let legacy = comps.iter().any(|c| matches!(c, Cv::T(Tok::Comma)));
    let (values, alpha): (Vec<&Cv>, Option<&Cv>) = if legacy {
        let parts: Vec<&Cv> = comps.iter().copied().filter(|c| !matches!(c, Cv::T(Tok::Comma))).collect();
        let commas = comps.len() - parts.len();
        if commas + 1 != parts.len() || !(3..=4).contains(&parts.len()) {
            return None;
        }
        // Commas must separate exactly one value each.
        for (k, c) in comps.iter().enumerate() {
            if (k % 2 == 1) != matches!(c, Cv::T(Tok::Comma)) {
                return None;
            }
        }
        (parts[..3].to_vec(), parts.get(3).copied())
    } else {
        match comps.as_slice() {
            [a, b, c] => (vec![*a, *b, *c], None),
            [a, b, c, Cv::T(Tok::Delim('/')), d] => (vec![*a, *b, *c], Some(*d)),
            _ => return None,
        }
    };
    let alpha = match alpha {
        None => 255,
        Some(Cv::T(Tok::Number(n, _))) => channel(n.value.clamp(0.0, 1.0) * 255.0),
        Some(Cv::T(Tok::Percentage(n))) => channel(n.value.clamp(0.0, 100.0) / 100.0 * 255.0),
        Some(Cv::T(Tok::Ident(w))) if !legacy && w.eq_ignore_ascii_case("none") => 0,
        _ => return None,
    };
    if name.starts_with("rgb") {
        let mut out = [0u8; 3];
        let percents = values.iter().filter(|c| matches!(c, Cv::T(Tok::Percentage(_)))).count();
        if legacy && percents != 0 && percents != 3 {
            return None;
        }
        for (k, c) in values.iter().enumerate() {
            out[k] = match c {
                Cv::T(Tok::Number(n, _)) => channel(n.value),
                Cv::T(Tok::Percentage(n)) => channel(n.value / 100.0 * 255.0),
                Cv::T(Tok::Ident(w)) if !legacy && w.eq_ignore_ascii_case("none") => 0,
                _ => return None,
            };
        }
        return Some(rgba_string(out[0], out[1], out[2], alpha));
    }
    let hue = match values[0] {
        Cv::T(Tok::Number(n, _)) => n.value,
        Cv::T(Tok::Dimension(n, unit, _)) => match lower(unit).as_str() {
            "deg" => n.value,
            "rad" => n.value.to_degrees(),
            "grad" => n.value * 0.9,
            "turn" => n.value * 360.0,
            _ => return None,
        },
        _ => return None,
    };
    let pct = |c: &Cv| -> Option<f64> {
        match c {
            Cv::T(Tok::Percentage(n)) => Some(n.value),
            Cv::T(Tok::Number(n, _)) if !legacy => Some(n.value),
            _ => None,
        }
    };
    // WebKit converts in single precision, with percentages scaled by 0.01f (so 10% is
    // 0.099999994 and `hsl(0 0% 10%)` is rgb(25, 25, 25), where `rgb(10% 10% 10%)` gives 26).
    // Saturation is not clamped (`hsla(-30, 150%, 40%)` is rgb(255, 0, 102) in WebKit).
    let s = (pct(values[1])? as f32) * 0.01f32;
    let l = ((pct(values[2])? as f32) * 0.01f32).clamp(0.0, 1.0);
    let mut h = (hue as f32) % 360.0;
    if h < 0.0 {
        h += 360.0;
    }
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        let a = s * l.min(1.0 - l);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    let byte = |x: f32| (x * 255.0).round().clamp(0.0, 255.0) as u8;
    Some(rgba_string(byte(f(0.0)), byte(f(8.0)), byte(f(4.0)), alpha))
}

/// A `<color>`; `hashless` allows quirks-mode `color: ffffff`.
fn color(cv: &Cv, hashless: bool) -> Option<String> {
    match cv {
        Cv::T(Tok::Hash(h)) => hex_color(h),
        Cv::T(Tok::Ident(w)) => {
            let w = lower(w);
            if NAMED_COLORS.binary_search(&w.as_str()).is_ok() || SYSTEM_COLORS.contains(&w.as_str()) || w.starts_with("-apple-system-")
            {
                Some(w)
            } else if hashless && (w.len() == 3 || w.len() == 6) {
                hex_color(&w)
            } else {
                None
            }
        }
        Cv::T(Tok::Number(n, repr)) if hashless && n.integer && n.value >= 0.0 => {
            let digits = repr.trim_start_matches('+');
            (digits.len() <= 6).then(|| hex_color(&format!("{digits:0>6}"))).flatten()
        }
        Cv::T(Tok::Dimension(n, unit, repr)) if hashless && n.integer && n.value >= 0.0 => {
            let text = format!("{}{unit}", repr.trim_start_matches('+'));
            (text.len() <= 6).then(|| hex_color(&format!("{text:0>6}"))).flatten()
        }
        Cv::F(name, args) => {
            let lname = lower(name);
            match lname.as_str() {
                "rgb" | "rgba" | "hsl" | "hsla" => color_function(&lname, args),
                "hwb" | "lab" | "lch" | "oklab" | "oklch" | "color" | "color-mix" | "light-dark" => generic_fn(&lname, args, false),
                _ => None,
            }
        }
        _ => None,
    }
}

// ----- generic values ----------------------------------------------------------------------

const FUNCTIONS: &[&str] = &[
    "-webkit-cross-fade", "-webkit-gradient", "-webkit-image-set", "-webkit-linear-gradient", "-webkit-radial-gradient",
    "-webkit-repeating-linear-gradient", "-webkit-repeating-radial-gradient", "attr", "blur", "brightness", "circle", "clamp",
    "conic-gradient", "contrast", "counter", "counters", "cross-fade", "cubic-bezier", "drop-shadow", "ellipse", "env",
    "fit-content", "format", "grayscale", "hue-rotate", "image", "image-set", "inset", "invert", "linear", "linear-gradient",
    "local", "matrix", "matrix3d", "max", "min", "minmax", "opacity", "path", "perspective", "polygon", "radial-gradient", "rect",
    "repeat", "repeating-conic-gradient", "repeating-linear-gradient", "repeating-radial-gradient", "rotate", "rotate3d",
    "rotatex", "rotatey", "rotatez", "saturate", "scale", "scale3d", "scalex", "scaley", "scalez", "sepia", "skew", "skewx",
    "skewy", "steps", "translate", "translate3d", "translatex", "translatey", "translatez", "url", "var", "xywh",
];

fn canonical_function_name(lname: &str) -> String {
    match lname {
        "translatex" => "translateX",
        "translatey" => "translateY",
        "translatez" => "translateZ",
        "scalex" => "scaleX",
        "scaley" => "scaleY",
        "scalez" => "scaleZ",
        "rotatex" => "rotateX",
        "rotatey" => "rotateY",
        "rotatez" => "rotateZ",
        "skewx" => "skewX",
        "skewy" => "skewY",
        other => other,
    }
    .to_owned()
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => out.push_str(&format!("\\{:x} ", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn url_string(s: &str) -> String {
    format!("url({})", quote(s))
}

fn generic_fn(lname: &str, args: &[Cv], keep_case: bool) -> Option<String> {
    Some(format!("{}({})", canonical_function_name(lname), generic(args, keep_case)?))
}

/// Token-level normalisation for values this module does not model.
fn generic(items: &[Cv], keep_case: bool) -> Option<String> {
    let mut out = String::new();
    for cv in items {
        let piece = match cv {
            Cv::T(Tok::Ws) => continue,
            Cv::T(Tok::Comma) => {
                out.push_str(", ");
                continue;
            }
            Cv::T(Tok::Ident(w)) => {
                if keep_case {
                    w.clone()
                } else {
                    lower(w)
                }
            }
            Cv::T(Tok::Number(n, _)) => fmt_num(n.value),
            Cv::T(Tok::Percentage(n)) => format!("{}%", fmt_num(n.value)),
            Cv::T(Tok::Dimension(n, unit, _)) => {
                let u = lower(unit);
                if !LENGTH_UNITS.contains(&u.as_str()) && !OTHER_UNITS.contains(&u.as_str()) {
                    return None;
                }
                format!("{}{u}", fmt_num(n.value))
            }
            Cv::T(Tok::Hash(h)) => hex_color(h).unwrap_or_else(|| format!("#{h}")),
            Cv::T(Tok::Str(s)) => quote(s),
            Cv::T(Tok::Url(u)) => url_string(u),
            Cv::T(Tok::Delim('/')) => "/".to_owned(),
            Cv::F(name, args) => {
                let lname = lower(name);
                match lname.as_str() {
                    "rgb" | "rgba" | "hsl" | "hsla" => color_function(&lname, args)?,
                    "calc" | "-webkit-calc" => calc(args, true).or_else(|| generic_fn("calc", args, keep_case))?,
                    "url" => match args.iter().find(|c| !is_ws_cv(c)) {
                        Some(Cv::T(Tok::Str(s))) => url_string(s),
                        _ => return None,
                    },
                    "var" | "env" => {
                        format!("{lname}({})", generic(args, true)?)
                    }
                    _ if FUNCTIONS.binary_search(&lname.as_str()).is_ok() => generic_fn(&lname, args, keep_case)?,
                    _ if lname.starts_with("-apple-") => generic_fn(&lname, args, keep_case)?,
                    _ => return None,
                }
            }
            Cv::B('[', inner) => format!("[{}]", generic(inner, true)?),
            _ => return None,
        };
        if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push_str(&piece);
    }
    let out = out.trim().to_owned();
    (!out.is_empty()).then_some(out)
}

// ----- longhands -------------------------------------------------------------------------------

const SIZE_KEYWORDS: &[&str] = &[
    "-webkit-fill-available", "-webkit-fit-content", "-webkit-max-content", "-webkit-min-content", "fit-content", "intrinsic",
    "max-content", "min-content", "min-intrinsic", "stretch",
];
const LINE_STYLES: &[&str] = &["dashed", "dotted", "double", "groove", "hidden", "inset", "none", "outset", "ridge", "solid"];
const LINE_WIDTHS: &[&str] = &["medium", "thick", "thin"];
const FONT_SIZE_KEYWORDS: &[&str] =
    &["-webkit-xxx-large", "large", "larger", "medium", "small", "smaller", "x-large", "x-small", "xx-large", "xx-small", "xxx-large"];
const GENERIC_FAMILIES: &[&str] = &[
    "-webkit-body", "-webkit-pictograph", "cursive", "emoji", "fangsong", "fantasy", "math", "monospace", "sans-serif", "serif",
    "system-ui", "ui-monospace", "ui-rounded", "ui-sans-serif", "ui-serif",
];
const FONT_WIDTHS: &[&str] = &[
    "condensed", "expanded", "extra-condensed", "extra-expanded", "normal", "semi-condensed", "semi-expanded", "ultra-condensed",
    "ultra-expanded",
];
const DISPLAY_SINGLE: &[&str] = &[
    "-webkit-box", "-webkit-inline-box", "block", "contents", "flex", "flow-root", "grid", "inline", "inline-block", "inline-flex",
    "inline-grid", "inline-table", "list-item", "none", "ruby", "ruby-base", "ruby-text", "table", "table-caption", "table-cell",
    "table-column", "table-column-group", "table-footer-group", "table-header-group", "table-row", "table-row-group",
];

/// Properties whose identifiers are names, not keywords (their case is kept).
const CASE_KEPT: &[&str] = &[
    "anchor-name", "animation", "animation-name", "container", "container-name", "counter-increment", "counter-reset",
    "counter-set", "font-feature-settings", "font-palette", "font-variation-settings", "grid-area", "grid-column",
    "grid-column-end", "grid-column-start", "grid-row", "grid-row-end", "grid-row-start", "grid-template", "grid-template-areas",
    "list-style-type", "page", "position-anchor", "transition", "transition-property", "view-transition-name", "will-change",
];

fn quirk(quirks: bool, name: &str) -> bool {
    quirks
        && matches!(
            name,
            "background-position-x"
                | "background-position-y"
                | "border-spacing"
                | "border-top-width"
                | "border-right-width"
                | "border-bottom-width"
                | "border-left-width"
                | "bottom"
                | "font-size"
                | "height"
                | "left"
                | "letter-spacing"
                | "margin-top"
                | "margin-right"
                | "margin-bottom"
                | "margin-left"
                | "max-height"
                | "max-width"
                | "min-height"
                | "min-width"
                | "padding-top"
                | "padding-right"
                | "padding-bottom"
                | "padding-left"
                | "right"
                | "text-indent"
                | "top"
                | "vertical-align"
                | "width"
                | "word-spacing"
        )
}

fn single<'a>(comps: &[&'a Cv]) -> Option<&'a Cv> {
    match comps {
        [one] => Some(*one),
        _ => None,
    }
}

fn parse_longhand(name: &str, items: &[Cv], comps: &[&Cv], quirks: bool) -> Option<String> {
    let unitless = quirk(quirks, name);
    match name {
        "width" | "height" | "min-width" | "min-height" | "inline-size" | "block-size" | "min-inline-size" | "min-block-size" => {
            let cv = single(comps)?;
            keyword(cv, &["auto"])
                .or_else(|| keyword(cv, SIZE_KEYWORDS))
                .or_else(|| length(cv, L { negative: false, percent: true, unitless }))
        }
        "max-width" | "max-height" | "max-inline-size" | "max-block-size" => {
            let cv = single(comps)?;
            keyword(cv, &["none"])
                .or_else(|| keyword(cv, SIZE_KEYWORDS))
                .or_else(|| length(cv, L { negative: false, percent: true, unitless }))
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "top" | "right" | "bottom" | "left" => {
            let cv = single(comps)?;
            keyword(cv, &["auto"]).or_else(|| length(cv, L { negative: true, percent: true, unitless }))
        }
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            length(single(comps)?, L { negative: false, percent: true, unitless })
        }
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" | "outline-width" => {
            let cv = single(comps)?;
            keyword(cv, LINE_WIDTHS).or_else(|| length(cv, L { negative: false, percent: false, unitless }))
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => keyword(single(comps)?, LINE_STYLES),
        "outline-style" => {
            let cv = single(comps)?;
            keyword(cv, LINE_STYLES).or_else(|| keyword(cv, &["auto"]))
        }
        "color" | "background-color" | "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            color(single(comps)?, quirks)
        }
        "outline-color" | "text-decoration-color" | "column-rule-color" => color(single(comps)?, false),
        "border-top-left-radius" | "border-top-right-radius" | "border-bottom-right-radius" | "border-bottom-left-radius" => {
            let values = comps.iter().map(|cv| length(cv, LP_POS)).collect::<Option<Vec<_>>>()?;
            match values.as_slice() {
                [h] => Some(h.clone()),
                [h, v] if h == v => Some(h.clone()),
                [h, v] => Some(format!("{h} {v}")),
                _ => None,
            }
        }
        "line-height" => {
            let cv = single(comps)?;
            keyword(cv, &["normal"])
                .or_else(|| number(cv).filter(|v| *v >= 0.0).map(fmt_num))
                .or_else(|| length(cv, LP_POS))
        }
        "font-size" => {
            let cv = single(comps)?;
            keyword(cv, FONT_SIZE_KEYWORDS).or_else(|| length(cv, L { negative: false, percent: true, unitless }))
        }
        "font-weight" => {
            let cv = single(comps)?;
            keyword(cv, &["bold", "bolder", "lighter", "normal"])
                .or_else(|| number(cv).filter(|v| (1.0..=1000.0).contains(v)).map(fmt_num))
        }
        "font-style" => keyword(single(comps)?, &["italic", "normal", "oblique"]),
        "font-family" => font_family(items),
        "font-width" => {
            let cv = single(comps)?;
            keyword(cv, FONT_WIDTHS).or_else(|| match cv {
                Cv::T(Tok::Percentage(n)) if n.value >= 0.0 => Some(format!("{}%", fmt_num(n.value))),
                _ => None,
            })
        }
        "opacity" | "fill-opacity" | "stroke-opacity" | "flood-opacity" | "stop-opacity" => match single(comps)? {
            Cv::T(Tok::Number(n, _)) => Some(fmt_num(n.value)),
            Cv::T(Tok::Percentage(n)) => Some(fmt_num(n.value / 100.0)),
            _ => None,
        },
        "z-index" => match single(comps)? {
            Cv::T(Tok::Number(n, _)) if n.integer => Some(fmt_num(n.value)),
            cv => keyword(cv, &["auto"]),
        },
        "vertical-align" => {
            let cv = single(comps)?;
            keyword(
                cv,
                &["-webkit-baseline-middle", "baseline", "bottom", "middle", "sub", "super", "text-bottom", "text-top", "top"],
            )
            .or_else(|| length(cv, L { negative: true, percent: true, unitless }))
        }
        "letter-spacing" | "word-spacing" => {
            let cv = single(comps)?;
            keyword(cv, &["normal"]).or_else(|| length(cv, L { negative: true, percent: true, unitless }))
        }
        "text-indent" if comps.len() == 1 => length(comps[0], L { negative: true, percent: true, unitless }),
        // SVG geometry properties.
        "x" | "y" | "cx" | "cy" => length(single(comps)?, LP),
        "r" => length(single(comps)?, LP_POS),
        "rx" | "ry" => {
            let cv = single(comps)?;
            keyword(cv, &["auto"]).or_else(|| length(cv, LP_POS))
        }
        "display" => display(comps),
        "float" => keyword(single(comps)?, &["inline-end", "inline-start", "left", "none", "right"]),
        "clear" => keyword(single(comps)?, &["both", "inline-end", "inline-start", "left", "none", "right"]),
        "position" => keyword(single(comps)?, &["-webkit-sticky", "absolute", "fixed", "relative", "static", "sticky"]),
        "visibility" => keyword(single(comps)?, &["collapse", "hidden", "visible"]),
        "overflow-x" | "overflow-y" => keyword(single(comps)?, &["auto", "clip", "hidden", "overlay", "scroll", "visible"]),
        "object-fit" => keyword(single(comps)?, &["contain", "cover", "fill", "none", "scale-down"]),
        "box-sizing" => keyword(single(comps)?, &["border-box", "content-box"]),
        "text-align" => keyword(
            single(comps)?,
            &[
                "-webkit-center", "-webkit-left", "-webkit-match-parent", "-webkit-right", "center", "end", "justify", "left",
                "match-parent", "right", "start",
            ],
        ),
        "box-shadow" | "-webkit-box-shadow" => shadows(items),
        "background-image" => layers_of(items, |c| image(c.first().copied()?).filter(|_| c.len() == 1)),
        "background-position-x" | "background-position-y" => layers_of(items, |c| {
            let unitless = quirk(quirks, name);
            match c {
                [one] => keyword(one, &["center", "left", "right", "top", "bottom"])
                    .filter(|k| {
                        if name.ends_with('x') {
                            !matches!(k.as_str(), "top" | "bottom")
                        } else {
                            !matches!(k.as_str(), "left" | "right")
                        }
                    })
                    .or_else(|| length(one, L { negative: true, percent: true, unitless })),
                _ => None,
            }
        }),
        "background-size" => layers_of(items, |c| bg_size(c).filter(|(_, used)| *used == c.len()).map(|(t, _)| t)),
        "background-repeat" => layers_of(items, |c| repeat(c).filter(|(_, used)| *used == c.len()).map(|(t, _)| t)),
        "background-attachment" => layers_of(items, |c| keyword(single(c)?, &["fixed", "local", "scroll"])),
        "background-origin" | "background-clip" => {
            layers_of(items, |c| keyword(single(c)?, &["border-box", "content-box", "padding-box", "text", "border-area"]))
        }
        "text-decoration-line" => decoration_line(comps),
        "text-decoration-style" => keyword(single(comps)?, &["dashed", "dotted", "double", "solid", "wavy"]),
        "text-decoration-thickness" => {
            let cv = single(comps)?;
            keyword(cv, &["auto", "from-font"]).or_else(|| length(cv, LP))
        }
        _ => generic(items, CASE_KEPT.contains(&name)),
    }
}

fn split_commas(items: &[Cv]) -> Vec<Vec<&Cv>> {
    let mut out = vec![Vec::new()];
    for cv in items {
        match cv {
            Cv::T(Tok::Comma) => out.push(Vec::new()),
            Cv::T(Tok::Ws) => {}
            cv => out.last_mut().unwrap().push(cv),
        }
    }
    out
}

fn split_layers(value: &str) -> Vec<String> {
    // Values here are already serialised; commas inside functions are not layer breaks.
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    let mut in_str = false;
    let mut prev = '\0';
    for c in value.chars() {
        if in_str {
            cur.push(c);
            if c == '"' && prev != '\\' {
                in_str = false;
            }
        } else {
            match c {
                '"' => {
                    in_str = true;
                    cur.push(c);
                }
                '(' => {
                    depth += 1;
                    cur.push(c);
                }
                ')' => {
                    depth -= 1;
                    cur.push(c);
                }
                ',' if depth == 0 => {
                    out.push(cur.trim().to_owned());
                    cur.clear();
                }
                c => cur.push(c),
            }
        }
        prev = c;
    }
    out.push(cur.trim().to_owned());
    out
}

fn layers_of(items: &[Cv], f: impl Fn(&[&Cv]) -> Option<String>) -> Option<String> {
    let parts = split_commas(items);
    let values = parts.iter().map(|p| if p.is_empty() { None } else { f(p) }).collect::<Option<Vec<_>>>()?;
    Some(values.join(", "))
}

fn display(comps: &[&Cv]) -> Option<String> {
    match comps {
        [one] => {
            let w = ident(one)?;
            match w.as_str() {
                "-webkit-flex" => Some("flex".to_owned()),
                "-webkit-inline-flex" => Some("inline-flex".to_owned()),
                _ => DISPLAY_SINGLE.contains(&w.as_str()).then_some(w),
            }
        }
        [a, b] => {
            let (a, b) = (ident(a)?, ident(b)?);
            let (outer, inner) = if matches!(a.as_str(), "block" | "inline" | "run-in") { (a, b) } else { (b, a) };
            let out = match (outer.as_str(), inner.as_str()) {
                ("block", "flow") => "block",
                ("block", "flow-root") => "flow-root",
                ("inline", "flow") => "inline",
                ("inline", "flow-root") => "inline-block",
                ("block", "flex") => "flex",
                ("inline", "flex") => "inline-flex",
                ("block", "grid") => "grid",
                ("inline", "grid") => "inline-grid",
                ("block", "table") => "table",
                ("inline", "table") => "inline-table",
                ("inline", "ruby") => "ruby",
                _ => return None,
            };
            Some(out.to_owned())
        }
        _ => None,
    }
}

fn is_identifier(word: &str) -> bool {
    let mut chars = word.chars();
    let first = match chars.next() {
        Some(c) => c,
        None => return false,
    };
    let rest_ok = |s: &str| s.chars().all(is_name);
    if first == '-' {
        match word[1..].chars().next() {
            Some(c) if is_name_start(c) || c == '-' => rest_ok(&word[1..]),
            _ => false,
        }
    } else {
        is_name_start(first) && rest_ok(&word[first.len_utf8()..])
    }
}

fn family_name(name: &str) -> String {
    let words: Vec<&str> = name.split(' ').collect();
    let plain = words.iter().all(|w| is_identifier(w))
        && !(words.len() == 1
            && (GENERIC_FAMILIES.contains(&lower(name).as_str())
                || CSS_WIDE.contains(&lower(name).as_str())
                || lower(name) == "default"));
    if plain {
        name.to_owned()
    } else {
        quote(name)
    }
}

fn font_family(items: &[Cv]) -> Option<String> {
    let mut out = Vec::new();
    for part in split_commas(items) {
        match part.as_slice() {
            [] => return None,
            [Cv::T(Tok::Str(s))] => out.push(family_name(s)),
            words => {
                let words = words.iter().map(|cv| match cv {
                    Cv::T(Tok::Ident(w)) => Some(w.clone()),
                    _ => None,
                });
                let words = words.collect::<Option<Vec<_>>>()?;
                if words.len() == 1 {
                    let l = lower(&words[0]);
                    if GENERIC_FAMILIES.contains(&l.as_str()) {
                        out.push(l);
                        continue;
                    }
                    if CSS_WIDE.contains(&l.as_str()) || l == "default" {
                        return None;
                    }
                }
                out.push(family_name(&words.join(" ")));
            }
        }
    }
    Some(out.join(", "))
}

fn decoration_line(comps: &[&Cv]) -> Option<String> {
    if let [one] = comps {
        if ident(one).as_deref() == Some("none") {
            return Some("none".to_owned());
        }
    }
    let order = ["underline", "overline", "line-through", "blink"];
    let mut seen = [false; 4];
    for cv in comps {
        let w = ident(cv)?;
        let k = order.iter().position(|o| *o == w)?;
        if seen[k] {
            return None;
        }
        seen[k] = true;
    }
    let words: Vec<&str> = order.iter().zip(seen).filter(|(_, s)| *s).map(|(o, _)| *o).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

fn shadows(items: &[Cv]) -> Option<String> {
    let parts = split_commas(items);
    if let [part] = parts.as_slice() {
        if let [one] = part.as_slice() {
            if ident(one).as_deref() == Some("none") {
                return Some("none".to_owned());
            }
        }
    }
    let mut out = Vec::new();
    for part in parts {
        let mut inset = false;
        let mut col: Option<String> = None;
        let mut lengths: Vec<String> = Vec::new();
        let mut lengths_done = false;
        for cv in part {
            if ident(cv).as_deref() == Some("inset") && !inset {
                inset = true;
                if !lengths.is_empty() {
                    lengths_done = true;
                }
                continue;
            }
            if let Some(l) = length(cv, L { negative: true, percent: false, unitless: false }) {
                if lengths_done || lengths.len() == 4 {
                    return None;
                }
                if lengths.len() == 2 && l.starts_with('-') {
                    return None;
                }
                lengths.push(l);
                continue;
            }
            if col.is_none() {
                if let Some(c) = color(cv, false) {
                    col = Some(c);
                    if !lengths.is_empty() {
                        lengths_done = true;
                    }
                    continue;
                }
            }
            return None;
        }
        if lengths.len() < 2 {
            return None;
        }
        let mut s = String::new();
        if let Some(c) = col {
            s.push_str(&c);
            s.push(' ');
        }
        s.push_str(&lengths.join(" "));
        if inset {
            s.push_str(" inset");
        }
        out.push(s);
    }
    Some(out.join(", "))
}

fn image(cv: &Cv) -> Option<String> {
    match cv {
        Cv::T(Tok::Ident(w)) if w.eq_ignore_ascii_case("none") => Some("none".to_owned()),
        Cv::T(Tok::Url(u)) => Some(url_string(u)),
        Cv::F(name, args) => {
            let lname = lower(name);
            if lname == "url" {
                return match args.iter().find(|c| !is_ws_cv(c)) {
                    Some(Cv::T(Tok::Str(s))) => Some(url_string(s)),
                    _ => None,
                };
            }
            (lname.contains("gradient") || lname.contains("image-set") || lname.contains("cross-fade") || lname == "image")
                .then(|| generic_fn(&lname, args, false))
                .flatten()
        }
        _ => None,
    }
}

// ----- shorthands ------------------------------------------------------------------------------

const MARGIN: &[&str] = &["margin-top", "margin-right", "margin-bottom", "margin-left"];
const PADDING: &[&str] = &["padding-top", "padding-right", "padding-bottom", "padding-left"];
const INSET: &[&str] = &["top", "right", "bottom", "left"];
const BORDER_WIDTH: &[&str] = &["border-top-width", "border-right-width", "border-bottom-width", "border-left-width"];
const BORDER_STYLE: &[&str] = &["border-top-style", "border-right-style", "border-bottom-style", "border-left-style"];
const BORDER_COLOR: &[&str] = &["border-top-color", "border-right-color", "border-bottom-color", "border-left-color"];
const BORDER_TOP: &[&str] = &["border-top-width", "border-top-style", "border-top-color"];
const BORDER_RIGHT: &[&str] = &["border-right-width", "border-right-style", "border-right-color"];
const BORDER_BOTTOM: &[&str] = &["border-bottom-width", "border-bottom-style", "border-bottom-color"];
const BORDER_LEFT: &[&str] = &["border-left-width", "border-left-style", "border-left-color"];
const BORDER_IMAGE: &[&str] =
    &["border-image-source", "border-image-slice", "border-image-width", "border-image-outset", "border-image-repeat"];
const BORDER_IMAGE_INITIAL: &[&str] = &["none", "100%", "1", "0", "stretch"];
const BORDER: &[&str] = &[
    "border-top-width", "border-right-width", "border-bottom-width", "border-left-width", "border-top-style",
    "border-right-style", "border-bottom-style", "border-left-style", "border-top-color", "border-right-color",
    "border-bottom-color", "border-left-color", "border-image-source", "border-image-slice", "border-image-width",
    "border-image-outset", "border-image-repeat",
];
const BORDER_RADIUS: &[&str] =
    &["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"];
const OUTLINE: &[&str] = &["outline-width", "outline-style", "outline-color"];
const BACKGROUND: &[&str] = &[
    "background-image", "background-position-x", "background-position-y", "background-size", "background-repeat",
    "background-attachment", "background-origin", "background-clip", "background-color",
];
const BACKGROUND_POSITION: &[&str] = &["background-position-x", "background-position-y"];
const TEXT_DECORATION: &[&str] =
    &["text-decoration-line", "text-decoration-thickness", "text-decoration-style", "text-decoration-color"];
const OVERFLOW: &[&str] = &["overflow-x", "overflow-y"];
const FONT: &[&str] = &[
    "font-style", "font-variant-caps", "font-weight", "font-width", "font-size", "line-height", "font-family",
    "font-size-adjust", "font-kerning", "font-variant-alternates", "font-variant-ligatures", "font-variant-numeric",
    "font-variant-east-asian", "font-variant-position", "font-variant-emoji", "font-feature-settings", "font-optical-sizing",
    "font-variation-settings",
];
const FONT_INITIAL: &[&str] =
    &["none", "auto", "normal", "normal", "normal", "normal", "normal", "normal", "normal", "auto", "normal"];

const SHORTHANDS: &[(&str, &[&str])] = &[
    ("background", BACKGROUND),
    ("background-position", BACKGROUND_POSITION),
    ("border", BORDER),
    ("border-bottom", BORDER_BOTTOM),
    ("border-color", BORDER_COLOR),
    ("border-image", BORDER_IMAGE),
    ("border-left", BORDER_LEFT),
    ("border-radius", BORDER_RADIUS),
    ("border-right", BORDER_RIGHT),
    ("border-style", BORDER_STYLE),
    ("border-top", BORDER_TOP),
    ("border-width", BORDER_WIDTH),
    ("font", FONT),
    ("inset", INSET),
    ("margin", MARGIN),
    ("outline", OUTLINE),
    ("overflow", OVERFLOW),
    ("padding", PADDING),
    ("text-decoration", TEXT_DECORATION),
];

fn longhands_of(shorthand: &str) -> &'static [&'static str] {
    SHORTHANDS.iter().find(|(s, _)| *s == shorthand).map_or(&[], |(_, l)| l)
}

/// The shorthands WebKit tries, in order, when it meets a longhand while serialising.
fn shorthands_for(longhand: &str) -> &'static [&'static str] {
    match longhand {
        "border-top-width" => &["border", "border-width", "border-top"],
        "border-right-width" => &["border", "border-width", "border-right"],
        "border-bottom-width" => &["border", "border-width", "border-bottom"],
        "border-left-width" => &["border", "border-width", "border-left"],
        "border-top-style" => &["border", "border-style", "border-top"],
        "border-right-style" => &["border", "border-style", "border-right"],
        "border-bottom-style" => &["border", "border-style", "border-bottom"],
        "border-left-style" => &["border", "border-style", "border-left"],
        "border-top-color" => &["border", "border-color", "border-top"],
        "border-right-color" => &["border", "border-color", "border-right"],
        "border-bottom-color" => &["border", "border-color", "border-bottom"],
        "border-left-color" => &["border", "border-color", "border-left"],
        l if BORDER_IMAGE.contains(&l) => &["border", "border-image"],
        l if MARGIN.contains(&l) => &["margin"],
        l if PADDING.contains(&l) => &["padding"],
        l if INSET.contains(&l) => &["inset"],
        l if BORDER_RADIUS.contains(&l) => &["border-radius"],
        l if OUTLINE.contains(&l) => &["outline"],
        l if BACKGROUND_POSITION.contains(&l) => &["background", "background-position"],
        l if BACKGROUND.contains(&l) => &["background"],
        l if TEXT_DECORATION.contains(&l) => &["text-decoration"],
        l if OVERFLOW.contains(&l) => &["overflow"],
        _ => &[],
    }
}

/// A longhand a shorthand sets: name, value, whether the shorthand left it out, and for
/// background longhands the per-layer values and flags.
struct Part {
    name: &'static str,
    value: String,
    implicit: bool,
    layers: Vec<(String, bool)>,
}

fn part(name: &'static str, value: String, implicit: bool) -> Part {
    Part { name, value, implicit, layers: Vec::new() }
}

type Pairs = Vec<Part>;

fn four(list: &'static [&'static str], comps: &[&Cv], f: impl Fn(&Cv) -> Option<String>) -> Option<Pairs> {
    let v = comps.iter().map(|cv| f(cv)).collect::<Option<Vec<_>>>()?;
    let (t, r, b, l) = match v.len() {
        1 => (0, 0, 0, 0),
        2 => (0, 1, 0, 1),
        3 => (0, 1, 2, 1),
        4 => (0, 1, 2, 3),
        _ => return None,
    };
    Some(vec![
        part(list[0], v[t].clone(), false),
        part(list[1], v[r].clone(), false),
        part(list[2], v[b].clone(), false),
        part(list[3], v[l].clone(), false),
    ])
}

/// `<line-width> || <line-style> || <color>` for `border*` and `outline`.
fn line(comps: &[&Cv], outline: bool) -> Option<(String, String, String, [bool; 3])> {
    let (mut w, mut s, mut c) = (None, None, None);
    for cv in comps {
        if w.is_none() {
            if let Some(v) = keyword(cv, LINE_WIDTHS).or_else(|| length(cv, L { negative: false, percent: false, unitless: false })) {
                w = Some(v);
                continue;
            }
        }
        if s.is_none() {
            if let Some(v) = keyword(cv, LINE_STYLES).or_else(|| if outline { keyword(cv, &["auto"]) } else { None }) {
                s = Some(v);
                continue;
            }
        }
        if c.is_none() {
            if let Some(v) = color(cv, false) {
                c = Some(v);
                continue;
            }
        }
        return None;
    }
    if comps.is_empty() {
        return None;
    }
    let implicit = [w.is_none(), s.is_none(), c.is_none()];
    Some((
        w.unwrap_or_else(|| "medium".to_owned()),
        s.unwrap_or_else(|| "none".to_owned()),
        c.unwrap_or_else(|| "currentcolor".to_owned()),
        implicit,
    ))
}

fn parse_shorthand(sh: &'static str, items: &[Cv], comps: &[&Cv], quirks: bool) -> Option<Pairs> {
    match sh {
        "margin" => four(MARGIN, comps, |cv| {
            keyword(cv, &["auto"]).or_else(|| length(cv, L { negative: true, percent: true, unitless: quirks }))
        }),
        "padding" => four(PADDING, comps, |cv| length(cv, L { negative: false, percent: true, unitless: quirks })),
        "inset" => four(INSET, comps, |cv| keyword(cv, &["auto"]).or_else(|| length(cv, LP))),
        "border-width" => four(BORDER_WIDTH, comps, |cv| {
            keyword(cv, LINE_WIDTHS).or_else(|| length(cv, L { negative: false, percent: false, unitless: quirks }))
        }),
        "border-style" => four(BORDER_STYLE, comps, |cv| keyword(cv, LINE_STYLES)),
        "border-color" => four(BORDER_COLOR, comps, |cv| color(cv, quirks)),
        "border-top" | "border-right" | "border-bottom" | "border-left" | "outline" => {
            let (w, s, c, imp) = line(comps, sh == "outline")?;
            let list = longhands_of(sh);
            Some(vec![part(list[0], w, imp[0]), part(list[1], s, imp[1]), part(list[2], c, imp[2])])
        }
        "border" => {
            let (w, s, c, imp) = line(comps, false)?;
            let mut out = Vec::new();
            for l in BORDER_WIDTH {
                out.push(part(l, w.clone(), imp[0]));
            }
            for l in BORDER_STYLE {
                out.push(part(l, s.clone(), imp[1]));
            }
            for l in BORDER_COLOR {
                out.push(part(l, c.clone(), imp[2]));
            }
            for (l, v) in BORDER_IMAGE.iter().zip(BORDER_IMAGE_INITIAL) {
                out.push(part(l, (*v).to_owned(), true));
            }
            Some(out)
        }
        "border-image" => {
            // Only `none` is taken apart; any other value is kept as written (see caller).
            match comps {
                [one] if ident(one).as_deref() == Some("none") => {
                    Some(BORDER_IMAGE.iter().zip(BORDER_IMAGE_INITIAL).map(|(l, v)| part(l, (*v).to_owned(), false)).collect())
                }
                _ => None,
            }
        }
        "border-radius" | "-webkit-border-radius" => {
            let slash = comps.iter().position(|cv| matches!(cv, Cv::T(Tok::Delim('/'))));
            let (h, v) = match slash {
                Some(k) => (&comps[..k], &comps[k + 1..]),
                None => (comps, &comps[comps.len()..]),
            };
            let parse = |list: &[&Cv]| -> Option<Vec<String>> {
                let vals = list.iter().map(|cv| length(cv, LP_POS)).collect::<Option<Vec<_>>>()?;
                let (a, b, c, d) = match vals.len() {
                    1 => (0, 0, 0, 0),
                    2 => (0, 1, 0, 1),
                    3 => (0, 1, 2, 1),
                    4 => (0, 1, 2, 3),
                    _ => return None,
                };
                Some(vec![vals[a].clone(), vals[b].clone(), vals[c].clone(), vals[d].clone()])
            };
            let (hs, vs) = if slash.is_none() && h.len() == 2 && sh == "-webkit-border-radius" {
                let a = length(h[0], LP_POS)?;
                let b = length(h[1], LP_POS)?;
                (vec![a.clone(); 4], vec![b; 4])
            } else {
                let hs = parse(h)?;
                let vs = if slash.is_some() { parse(v)? } else { hs.clone() };
                (hs, vs)
            };
            Some(
                BORDER_RADIUS
                    .iter()
                    .zip(hs.iter().zip(vs.iter()))
                    .map(|(l, (a, b))| part(l, if a == b { a.clone() } else { format!("{a} {b}") }, false))
                    .collect(),
            )
        }
        "overflow" => {
            let kws = &["auto", "clip", "hidden", "overlay", "scroll", "visible"];
            match comps {
                [a] => {
                    let a = keyword(a, kws)?;
                    Some(vec![part("overflow-x", a.clone(), false), part("overflow-y", a, false)])
                }
                [a, b] => Some(vec![part("overflow-x", keyword(a, kws)?, false), part("overflow-y", keyword(b, kws)?, false)]),
                _ => None,
            }
        }
        "text-decoration" => {
            let (mut line_kw, mut thick, mut style, mut col): (Vec<&Cv>, Option<String>, Option<String>, Option<String>) =
                (Vec::new(), None, None, None);
            let lines = ["none", "underline", "overline", "line-through", "blink"];
            for cv in comps {
                if keyword(cv, &lines).is_some() {
                    line_kw.push(cv);
                    continue;
                }
                if style.is_none() {
                    if let Some(s) = keyword(cv, &["dashed", "dotted", "double", "solid", "wavy"]) {
                        style = Some(s);
                        continue;
                    }
                }
                if thick.is_none() {
                    if let Some(t) = keyword(cv, &["auto", "from-font"]).or_else(|| length(cv, LP)) {
                        thick = Some(t);
                        continue;
                    }
                }
                if col.is_none() {
                    if let Some(c) = color(cv, false) {
                        col = Some(c);
                        continue;
                    }
                }
                return None;
            }
            let line_value = if line_kw.is_empty() { None } else { Some(decoration_line(&line_kw)?) };
            Some(vec![
                part("text-decoration-line", line_value.clone().unwrap_or_else(|| "none".to_owned()), line_value.is_none()),
                part("text-decoration-thickness", thick.clone().unwrap_or_else(|| "auto".to_owned()), thick.is_none()),
                part("text-decoration-style", style.clone().unwrap_or_else(|| "solid".to_owned()), style.is_none()),
                part("text-decoration-color", col.clone().unwrap_or_else(|| "currentcolor".to_owned()), col.is_none()),
            ])
        }
        "font" => font_shorthand(items, comps, quirks),
        "background-position" => {
            let mut xs = Vec::new();
            let mut ys = Vec::new();
            for part in split_commas(items) {
                let (x, y, used) = position(&part, quirks)?;
                if used != part.len() {
                    return None;
                }
                xs.push(x);
                ys.push(y);
            }
            Some(vec![part("background-position-x", xs.join(", "), false), part("background-position-y", ys.join(", "), false)])
        }
        "background" => background(items),
        _ => None,
    }
}

fn font_shorthand(items: &[Cv], comps: &[&Cv], quirks: bool) -> Option<Pairs> {
    if let [one] = comps {
        if let Some(k) = keyword(one, &["caption", "icon", "menu", "message-box", "small-caption", "status-bar"]) {
            return Some(FONT.iter().map(|l| part(l, k.clone(), false)).collect());
        }
    }
    let (mut style, mut variant, mut weight, mut width) = (None, None, None, None);
    let mut normals = 0;
    let mut k = 0;
    while k < comps.len() && normals + [&style, &variant, &weight, &width].iter().filter(|o| o.is_some()).count() < 4 {
        let cv = comps[k];
        if ident(cv).as_deref() == Some("normal") {
            normals += 1;
        } else if let Some(s) = style.is_none().then(|| keyword(cv, &["italic", "oblique"])).flatten() {
            style = Some(s);
        } else if let Some(v) = variant.is_none().then(|| keyword(cv, &["small-caps"])).flatten() {
            variant = Some(v);
        } else if let Some(w) = weight
            .is_none()
            .then(|| {
                keyword(cv, &["bold", "bolder", "lighter"])
                    .or_else(|| number(cv).filter(|v| (1.0..=1000.0).contains(v)).map(fmt_num))
            })
            .flatten()
        {
            weight = Some(w);
        } else if let Some(w) = width
            .is_none()
            .then(|| keyword(cv, FONT_WIDTHS).filter(|w| w != "normal"))
            .flatten()
        {
            width = Some(w);
        } else {
            break;
        }
        k += 1;
    }
    let size = keyword(comps.get(k)?, FONT_SIZE_KEYWORDS)
        .or_else(|| length(comps[k], L { negative: false, percent: true, unitless: quirks }))?;
    k += 1;
    let mut line_height = None;
    if matches!(comps.get(k), Some(Cv::T(Tok::Delim('/')))) {
        let cv = comps.get(k + 1)?;
        line_height = Some(
            keyword(cv, &["normal"])
                .or_else(|| number(cv).filter(|v| *v >= 0.0).map(fmt_num))
                .or_else(|| length(cv, LP_POS))?,
        );
        k += 2;
    }
    // The family list is the rest of the value, commas included.
    let mut seen = 0;
    let mut start = items.len();
    for (i, cv) in items.iter().enumerate() {
        if is_ws_cv(cv) {
            continue;
        }
        if seen == k {
            start = i;
            break;
        }
        seen += 1;
    }
    let family = font_family(&items[start..])?;
    let n = "normal".to_owned();
    let mut out: Pairs = vec![
        part("font-style", style.unwrap_or_else(|| n.clone()), false),
        part("font-variant-caps", variant.unwrap_or_else(|| n.clone()), false),
        part("font-weight", weight.unwrap_or_else(|| n.clone()), false),
        part("font-width", width.unwrap_or_else(|| n.clone()), false),
        part("font-size", size, false),
        part("line-height", line_height.unwrap_or_else(|| n.clone()), false),
        part("font-family", family, false),
    ];
    for (l, v) in FONT[7..].iter().zip(FONT_INITIAL) {
        out.push(part(l, (*v).to_owned(), true));
    }
    Some(out)
}

fn is_position_part(cv: &Cv) -> bool {
    keyword(cv, &["bottom", "center", "left", "right", "top"]).is_some() || length(cv, LP).is_some()
}

/// `<bg-position>` at the start of `comps`: (x, y, values used).
fn position(comps: &[&Cv], quirks: bool) -> Option<(String, String, usize)> {
    let unitless = L { negative: true, percent: true, unitless: quirks };
    let n = comps.iter().take(4).take_while(|cv| is_position_part(cv) || length(cv, unitless).is_some()).count();
    if n == 0 {
        return None;
    }
    let kw = |cv: &Cv| keyword(cv, &["bottom", "center", "left", "right", "top"]);
    let lp = |cv: &Cv| length(cv, unitless);
    match n {
        1 => {
            let a = comps[0];
            match kw(a).as_deref() {
                Some(k @ ("top" | "bottom")) => Some(("center".to_owned(), k.to_owned(), 1)),
                Some(k) => Some((k.to_owned(), "center".to_owned(), 1)),
                None => Some((lp(a)?, "center".to_owned(), 1)),
            }
        }
        2 => {
            let (a, b) = (comps[0], comps[1]);
            let (ka, kb) = (kw(a), kw(b));
            let x_ok = |k: &Option<String>, cv: &Cv| match k.as_deref() {
                Some("left" | "right" | "center") => true,
                Some(_) => false,
                None => lp(cv).is_some(),
            };
            let y_ok = |k: &Option<String>, cv: &Cv| match k.as_deref() {
                Some("top" | "bottom" | "center") => true,
                Some(_) => false,
                None => lp(cv).is_some(),
            };
            let text = |k: Option<String>, cv: &Cv| k.or_else(|| lp(cv)).unwrap();
            if x_ok(&ka, a) && y_ok(&kb, b) {
                Some((text(ka, a), text(kb, b), 2))
            } else if ka.is_some() && kb.is_some() && y_ok(&ka, a) && x_ok(&kb, b) {
                Some((kb.unwrap(), ka.unwrap(), 2))
            } else {
                None
            }
        }
        _ => {
            // Edge-offset forms: `right 5px bottom`, `left 10px top 5px`.
            let mut groups: Vec<(String, Option<String>)> = Vec::new();
            let mut i = 0;
            while i < n {
                let k = kw(comps[i])?;
                i += 1;
                let mut offset = None;
                if i < n && kw(comps[i]).is_none() {
                    if k == "center" {
                        return None;
                    }
                    offset = Some(lp(comps[i])?);
                    i += 1;
                }
                groups.push((k, offset));
            }
            if groups.len() != 2 {
                return None;
            }
            let horizontal = |k: &str| matches!(k, "left" | "right");
            let vertical = |k: &str| matches!(k, "top" | "bottom");
            let (g0, g1) = (&groups[0], &groups[1]);
            let (x, y) = if (horizontal(&g0.0) || g0.0 == "center") && (vertical(&g1.0) || g1.0 == "center") && !(g0.0 == "center" && g1.0 == "center") {
                (g0, g1)
            } else if (vertical(&g0.0) || g0.0 == "center") && (horizontal(&g1.0) || g1.0 == "center") {
                (g1, g0)
            } else {
                return None;
            };
            let s = |g: &(String, Option<String>)| match &g.1 {
                Some(o) => format!("{} {o}", g.0),
                None => g.0.clone(),
            };
            Some((s(x), s(y), n))
        }
    }
}

fn bg_size(comps: &[&Cv]) -> Option<(String, usize)> {
    let first = comps.first()?;
    if let Some(k) = keyword(first, &["contain", "cover"]) {
        return Some((k, 1));
    }
    let one = |cv: &Cv| keyword(cv, &["auto"]).or_else(|| length(cv, LP_POS));
    let a = one(first)?;
    match comps.get(1).and_then(|cv| one(cv)) {
        Some(b) => Some((if a == "auto" && b == "auto" { a } else { format!("{a} {b}") }, 2)),
        None => Some((if a == "auto" { a } else { format!("{a} auto") }, 1)),
    }
}

fn repeat(comps: &[&Cv]) -> Option<(String, usize)> {
    let first = comps.first()?;
    if let Some(k) = keyword(first, &["repeat-x", "repeat-y"]) {
        return Some((k, 1));
    }
    let kws = &["no-repeat", "repeat", "round", "space"];
    let a = keyword(first, kws)?;
    match comps.get(1).and_then(|cv| keyword(cv, kws)) {
        Some(b) => Some((
            match (a.as_str(), b.as_str()) {
                _ if a == b => a,
                ("repeat", "no-repeat") => "repeat-x".to_owned(),
                ("no-repeat", "repeat") => "repeat-y".to_owned(),
                _ => format!("{a} {b}"),
            },
            2,
        )),
        None => Some((a, 1)),
    }
}

/// The `background` shorthand, layer by layer.
fn background(items: &[Cv]) -> Option<Pairs> {
    let parts = split_commas(items);
    let count = parts.len();
    // Per longhand: per layer (value, implicit).
    let mut cols: Vec<Vec<(String, bool)>> = vec![Vec::new(); 9];
    for (li, comps) in parts.iter().enumerate() {
        if comps.is_empty() {
            return None;
        }
        let last = li + 1 == count;
        let (mut img, mut pos, mut size, mut rep, mut att, mut origin, mut clip, mut col) =
            (None, None::<(String, String)>, None, None, None, None, None::<String>, None);
        let mut k = 0;
        while k < comps.len() {
            let cv = comps[k];
            if img.is_none() {
                if let Some(v) = image(cv) {
                    img = Some(v);
                    k += 1;
                    continue;
                }
            }
            if pos.is_none() {
                if let Some((x, y, used)) = position(&comps[k..], false) {
                    pos = Some((x, y));
                    k += used;
                    if matches!(comps.get(k), Some(Cv::T(Tok::Delim('/')))) {
                        let (s, used) = bg_size(&comps[k + 1..])?;
                        size = Some(s);
                        k += 1 + used;
                    }
                    continue;
                }
            }
            if rep.is_none() {
                if let Some((r, used)) = repeat(&comps[k..]) {
                    rep = Some(r);
                    k += used;
                    continue;
                }
            }
            if att.is_none() {
                if let Some(a) = keyword(cv, &["fixed", "local", "scroll"]) {
                    att = Some(a);
                    k += 1;
                    continue;
                }
            }
            if let Some(b) = keyword(cv, &["border-box", "content-box", "padding-box"]) {
                if origin.is_none() {
                    origin = Some(b);
                } else if clip.is_none() {
                    clip = Some(b);
                } else {
                    return None;
                }
                k += 1;
                continue;
            }
            if last && col.is_none() {
                if let Some(c) = color(cv, false) {
                    col = Some(c);
                    k += 1;
                    continue;
                }
            }
            return None;
        }
        if clip.is_none() {
            clip = origin.clone();
        }
        let (px, py) = match pos {
            Some((x, y)) => (Some(x), Some(y)),
            None => (None, None),
        };
        let values = [
            (img, "none"),
            (px, "0%"),
            (py, "0%"),
            (size, "auto"),
            (rep, "repeat"),
            (att, "scroll"),
            (origin, "padding-box"),
            (clip, "border-box"),
        ];
        for (c, (v, initial)) in values.into_iter().enumerate() {
            let implicit = v.is_none();
            cols[c].push((v.unwrap_or_else(|| initial.to_owned()), implicit));
        }
        if last {
            let implicit = col.is_none();
            cols[8].push((col.unwrap_or_else(|| "transparent".to_owned()), implicit));
        }
    }
    Some(
        BACKGROUND
            .iter()
            .zip(cols)
            .map(|(l, layers)| Part {
                name: l,
                value: layers.iter().map(|(v, _)| v.as_str()).collect::<Vec<_>>().join(", "),
                implicit: layers.iter().all(|(_, i)| *i),
                // The colour has one value; the other longhands keep their layers.
                layers: if *l == "background-color" { Vec::new() } else { layers },
            })
            .collect(),
    )
}

// ----- serialisation ---------------------------------------------------------------------------

fn serialize_block(block: &[Prop]) -> String {
    let index: HashMap<&str, usize> = block.iter().enumerate().map(|(i, p)| (p.name.as_str(), i)).collect();
    let mut used: Vec<&str> = Vec::new();
    let mut appeared: Vec<&str> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let emit = |out: &mut Vec<String>, name: &str, value: &str, important: bool| {
        out.push(format!("{name}: {value}{};", if important { " !important" } else { "" }));
    };
    'props: for p in block {
        if let Some((sh, text)) = &p.pending {
            // The `var()` shorthand as written while all its longhands still hold it; once a
            // setter replaced one, each remaining longhand is written with an empty value.
            let whole = longhands_of(sh).iter().all(|l| {
                index.get(l).is_some_and(|&i| block[i].pending == p.pending && block[i].important == p.important)
            });
            if !whole {
                emit(&mut out, &p.name, "", p.important);
            } else if !used.contains(sh) {
                used.push(sh);
                emit(&mut out, sh, text, p.important);
            }
            continue;
        }
        for sh in shorthands_for(&p.name) {
            if used.contains(sh) {
                continue 'props;
            }
            if appeared.contains(sh) {
                continue;
            }
            appeared.push(sh);
            if let Some(value) = serialize_shorthand(sh, block, &index) {
                used.push(sh);
                emit(&mut out, sh, &value, p.important);
                continue 'props;
            }
        }
        emit(&mut out, &p.name, &p.value, p.important);
    }
    out.join(" ")
}

fn collapse4(v: [&str; 4]) -> String {
    let [t, r, b, l] = v;
    if l == r {
        if b == t {
            if r == t {
                t.to_owned()
            } else {
                format!("{t} {r}")
            }
        } else {
            format!("{t} {r} {b}")
        }
    } else {
        format!("{t} {r} {b} {l}")
    }
}

fn serialize_shorthand(sh: &str, block: &[Prop], index: &HashMap<&str, usize>) -> Option<String> {
    let list = longhands_of(sh);
    let props: Vec<&Prop> = list.iter().map(|l| index.get(l).map(|&i| &block[i])).collect::<Option<Vec<_>>>()?;
    if props.iter().any(|p| p.important != props[0].important || p.pending.is_some()) {
        return None;
    }
    let wide: Vec<&str> = props.iter().map(|p| p.value.as_str()).filter(|v| CSS_WIDE.contains(v)).collect();
    if !wide.is_empty() {
        return (wide.len() == props.len() && wide.iter().all(|w| *w == wide[0])).then(|| wide[0].to_owned());
    }
    let v = |i: usize| props[i].value.as_str();
    match sh {
        "margin" | "padding" | "inset" | "border-width" | "border-style" | "border-color" => Some(collapse4([v(0), v(1), v(2), v(3)])),
        "border-top" | "border-right" | "border-bottom" | "border-left" | "outline" => Some(line_text(v(0), v(1), v(2))),
        "border" => {
            let same = |r: std::ops::Range<usize>| r.clone().all(|i| v(i) == v(r.start));
            if !(same(0..4) && same(4..8) && same(8..12)) {
                return None;
            }
            if (12..17).any(|i| v(i) != BORDER_IMAGE_INITIAL[i - 12]) {
                return None;
            }
            Some(line_text(v(0), v(4), v(8)))
        }
        "border-image" => (0..5).all(|i| v(i) == BORDER_IMAGE_INITIAL[i]).then(|| "none".to_owned()),
        "border-radius" => {
            let split = |s: &str| -> (String, String) {
                match s.split_once(' ') {
                    Some((a, b)) => (a.to_owned(), b.to_owned()),
                    None => (s.to_owned(), s.to_owned()),
                }
            };
            let corners: Vec<(String, String)> = (0..4).map(|i| split(v(i))).collect();
            let h = collapse4([&corners[0].0, &corners[1].0, &corners[2].0, &corners[3].0]);
            let vv = collapse4([&corners[0].1, &corners[1].1, &corners[2].1, &corners[3].1]);
            Some(if corners.iter().all(|(a, b)| a == b) { h } else { format!("{h} / {vv}") })
        }
        "overflow" => Some(if v(0) == v(1) { v(0).to_owned() } else { format!("{} {}", v(0), v(1)) }),
        "text-decoration" => {
            let initial = ["none", "auto", "solid", "currentcolor"];
            let parts: Vec<&str> = (0..4).filter(|&i| v(i) != initial[i]).map(v).collect();
            Some(if parts.is_empty() { "none".to_owned() } else { parts.join(" ") })
        }
        "background-position" => {
            let xs = layer_values(props[0]);
            let ys = layer_values(props[1]);
            (xs.len() == ys.len()).then(|| xs.iter().zip(&ys).map(|(x, y)| format!("{} {}", x.0, y.0)).collect::<Vec<_>>().join(", "))
        }
        "background" => serialize_background(&props),
        _ => None,
    }
}

fn line_text(w: &str, s: &str, c: &str) -> String {
    let parts: Vec<&str> = [(w, "medium"), (s, "none"), (c, "currentcolor")].iter().filter(|(v, i)| v != i).map(|(v, _)| *v).collect();
    if parts.is_empty() {
        w.to_owned()
    } else {
        parts.join(" ")
    }
}

fn layer_values(p: &Prop) -> Vec<(String, bool)> {
    if p.layers.is_empty() {
        split_layers(&p.value).into_iter().map(|v| (v, p.implicit)).collect()
    } else {
        p.layers.clone()
    }
}

// Each layer reads one entry from every column, so the loop indexes them.
#[allow(clippy::needless_range_loop)]
fn serialize_background(props: &[&Prop]) -> Option<String> {
    let cols: Vec<Vec<(String, bool)>> = props[..8].iter().map(|p| layer_values(p)).collect();
    let n = cols[0].len();
    if cols.iter().any(|c| c.len() != n) {
        return None;
    }
    let color = (props[8].value.clone(), props[8].implicit);
    let mut layers = Vec::new();
    for i in 0..n {
        let get = |c: usize| &cols[c][i];
        let mut parts: Vec<String> = Vec::new();
        let (img, img_i) = get(0);
        if !img_i && img != "none" {
            parts.push(img.clone());
        }
        let (size, size_i) = get(3);
        let size_printed = !size_i && size != "auto";
        let (px, px_i) = get(1);
        let (py, py_i) = get(2);
        if !(*px_i && *py_i) || size_printed {
            parts.push(format!("{px} {py}"));
            if size_printed {
                parts.push(format!("/ {size}"));
            }
        }
        let (rep, rep_i) = get(4);
        if !rep_i {
            parts.push(rep.clone());
        }
        let (att, att_i) = get(5);
        if !att_i && att != "scroll" {
            parts.push(att.clone());
        }
        let (origin, _) = get(6);
        let (clip, _) = get(7);
        if !(origin == "padding-box" && clip == "border-box") {
            if origin == clip {
                parts.push(origin.clone());
            } else {
                parts.push(origin.clone());
                parts.push(clip.clone());
            }
        }
        if i + 1 == n && !color.1 && color.0 != "transparent" {
            parts.push(color.0.clone());
        }
        layers.push(if parts.is_empty() { "none".to_owned() } else { parts.join(" ") });
    }
    Some(layers.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDITS: [(&str, &str); 3] = [("max-width", "100%"), ("height", "auto"), ("border-radius", "6px")];

    fn run(style: &str) -> String {
        set_inline_properties(Some(style), &EDITS, true).unwrap_or_else(|| style.to_owned())
    }

    #[test]
    fn hsl_converts_like_webkit() {
        let color_of = |v: &str| InlineStyle::parse(Some(&format!("color: {v}")), false).get("color");
        for (input, expected) in [
            ("hsla(210, 50%, 20%, .8)", "rgba(25, 51, 76, 0.8)"),
            ("hsl(210 50% 20%)", "rgb(25, 51, 76)"),
            ("hsl(120deg, 40%, 30%)", "rgb(46, 107, 46)"),
            ("hsla(-30, 150%, 40%, 1.5)", "rgb(255, 0, 102)"),
            ("hsl(45 100% 90% / 50%)", "rgba(255, 242, 204, 0.5)"),
            ("hsl(0, 0%, 100%)", "rgb(255, 255, 255)"),
            ("hsl(200, 33%, 47%)", "rgb(80, 133, 159)"),
            ("hsl(17.5, 61.3%, 42.1%)", "rgb(173, 80, 42)"),
            ("hsl(300, 80%, 25%)", "rgb(115, 13, 115)"),
            ("hsl(1e1, 1e1%, 1e1%)", "rgb(28, 24, 23)"),
            ("hsl(30, 50%, 20%)", "rgb(76, 51, 25)"),
            ("hsl(90, 50%, 20%)", "rgb(51, 76, 25)"),
            ("hsl(0, 50%, 20%)", "rgb(76, 25, 25)"),
            ("hsl(0, 100%, 10%)", "rgb(51, 0, 0)"),
            ("hsl(60, 100%, 30%)", "rgb(153, 153, 0)"),
            ("hsl(210, 50%, 60%)", "rgb(102, 153, 204)"),
            ("hsl(0, 0%, 10%)", "rgb(25, 25, 25)"),
            ("hsl(0, 0%, 30%)", "rgb(76, 76, 76)"),
            ("hsl(0, 0%, 50%)", "rgb(128, 128, 128)"),
            ("hsl(0, 0%, 70%)", "rgb(179, 179, 179)"),
            ("hsl(0, 0%, 90%)", "rgb(230, 230, 230)"),
            ("hsl(0, 0%, 10.000001%)", "rgb(26, 26, 26)"),
            ("hsl(0, 0%, 49.999%)", "rgb(127, 127, 127)"),
            ("rgb(10%, 0%, 0%)", "rgb(26, 0, 0)"),
        ] {
            assert_eq!(color_of(input), expected, "{input}");
        }
        // A `var()` shorthand with one longhand replaced by a setter.
        let mut style = InlineStyle::parse(Some("background: var(--x) #fff; color: var(--y)"), false);
        style.set("background-color", "rgb(26, 26, 26)", false);
        assert_eq!(
            style.css_text(),
            "background-image: ; background-position-x: ; background-position-y: ; background-size: ; \
             background-repeat: ; background-attachment: ; background-origin: ; background-clip: ; \
             background-color: rgb(26, 26, 26); color: var(--y);"
        );
    }

    #[test]
    fn matches_webkit_on_common_image_styles() {
        let tail = " max-width: 100%; height: auto; border-radius: 6px;";
        for (input, expected) in [
            ("display:block", "display: block;"),
            ("DISPLAY:BLOCK", "display: block;"),
            ("border:0", "border: 0px;"),
            ("border:none", "border: medium;"),
            ("border: 1px solid #ccc", "border: 1px solid rgb(204, 204, 204);"),
            ("outline:none;text-decoration:none", "outline: medium; text-decoration: none;"),
            ("margin:0 auto", "margin: 0px auto;"),
            ("width:50", "width: 50px;"),
            ("color:rgba(0,0,0,0.1234)", "color: rgba(0, 0, 0, 0.12);"),
            ("color:#f008", "color: rgba(255, 0, 0, 0.533);"),
            ("color:123", "color: rgb(0, 1, 35);"),
            ("background:#fff url(x.png) repeat-x top left", "background: url(\"x.png\") left top repeat-x rgb(255, 255, 255);"),
            ("background:transparent", "background: none;"),
            ("font-family:'Helvetica Neue',Arial", "font-family: Helvetica Neue, Arial;"),
            ("box-shadow:0 1px 2px rgba(0,0,0,0.2)", "box-shadow: rgba(0, 0, 0, 0.2) 0px 1px 2px;"),
            ("width: calc(10px + 5%)", "width: calc(5% + 10px);"),
            ("width:0.0000123px", "width: 0.000012px;"),
        ] {
            assert_eq!(run(input), format!("{expected}{tail}"), "{input}");
        }
        assert_eq!(run("max-width:100%;height:auto;border-radius:6px"), "max-width:100%;height:auto;border-radius:6px");
        assert_eq!(run("border-top-left-radius:3px"), "border-radius: 6px; max-width: 100%; height: auto;");
        assert_eq!(run("height: 10px !important; height: 20px"), "height: auto; max-width: 100%; border-radius: 6px;");
        assert_eq!(run("color:red !important; width:1px"), "width: 1px; color: red !important;".to_owned() + tail);
        assert_eq!(
            run("border:1px solid red;border-left:0"),
            "border-width: 1px 1px 1px 0px; border-style: solid solid solid none; border-color: red red red currentcolor; border-image: none;"
                .to_owned()
                + tail
        );
        assert_eq!(run("x:y"), tail.trim_start());
    }
}
