//! Whether WebKit's fast-path HTML parser takes a `DOMParser` input.
//!
//! WebKit first tries a restricted parser (`HTMLDocumentParserFastPath`, after Blink's) on
//! `parseFromString(html, "text/html")`. It accepts markup made only of a few tags with
//! well-formed nesting, and when it does the document is built without the tree builder, so it
//! stays in no-quirks mode even without a doctype. Anything else goes through the full parser,
//! where a missing doctype means quirks mode. Quirks mode matters to the sanitizer: `#id` and
//! `.class` selectors of the quote markers match case-insensitively, and inline styles accept
//! unitless lengths and hashless colours.
//!
//! The rules below were read off the engine the app's tests run (Playwright WebKit 2388) by
//! parsing probe strings and reading `document.compatMode`: the tags, their content models,
//! the attribute and text syntax, the nesting depth and the text length it gives up on.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tag {
    Body,
    A,
    B,
    Br,
    Button,
    Div,
    Footer,
    I,
    Input,
    Label,
    Li,
    Ol,
    Option,
    P,
    Select,
    Span,
    Strong,
    Ul,
}

fn tag(name: &[u8]) -> Option<Tag> {
    let lower = name.to_ascii_lowercase();
    Some(match lower.as_slice() {
        b"a" => Tag::A,
        b"b" => Tag::B,
        b"br" => Tag::Br,
        b"button" => Tag::Button,
        b"div" => Tag::Div,
        b"footer" => Tag::Footer,
        b"i" => Tag::I,
        b"input" => Tag::Input,
        b"label" => Tag::Label,
        b"li" => Tag::Li,
        b"ol" => Tag::Ol,
        b"option" => Tag::Option,
        b"p" => Tag::P,
        b"select" => Tag::Select,
        b"span" => Tag::Span,
        b"strong" => Tag::Strong,
        b"ul" => Tag::Ul,
        _ => return None,
    })
}

/// Where the parser is: inside phrasing content, inside an `<a>`, inside an `<li>` (not
/// reset by a list).
#[derive(Clone, Copy)]
struct Ctx {
    phrasing: bool,
    in_a: bool,
    in_li: bool,
}

/// Elements nested this deep make the fast path give up.
const MAX_DEPTH: usize = 512;

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(is_space) {
            self.i += 1;
        }
    }

    fn tag_name(&mut self) -> Option<&[u8]> {
        let start = self.i;
        while self.peek().is_some_and(|b| b.is_ascii_alphanumeric()) {
            self.i += 1;
        }
        (self.i > start).then(|| &self.s[start..self.i])
    }

    /// The attributes up to `>`; `None` when the fast path would give up.
    fn attributes(&mut self, void: bool) -> Option<()> {
        loop {
            self.skip_space();
            match self.peek()? {
                b'>' => {
                    self.i += 1;
                    return Some(());
                }
                b'/' => {
                    self.i += 1;
                    self.skip_space();
                    if self.peek()? != b'>' || !void {
                        return None;
                    }
                    self.i += 1;
                    return Some(());
                }
                _ => {}
            }
            let start = self.i;
            while self.peek().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                self.i += 1;
            }
            let name = &self.s[start..self.i];
            if name.is_empty() || (name.len() > 2 && name[..2].eq_ignore_ascii_case(b"on")) {
                return None;
            }
            self.skip_space();
            if self.peek() != Some(b'=') {
                continue;
            }
            self.i += 1;
            self.skip_space();
            match self.peek()? {
                quote @ (b'"' | b'\'') => {
                    self.i += 1;
                    loop {
                        match self.peek()? {
                            0 => return None,
                            b if b == quote => break,
                            _ => self.i += 1,
                        }
                    }
                    self.i += 1;
                    // `<b id='1'/>` is taken as an ordinary start tag.
                    if self.peek() == Some(b'/') && self.s.get(self.i + 1) == Some(&b'>') {
                        self.i += 2;
                        return Some(());
                    }
                }
                _ => {
                    while self.peek().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                        self.i += 1;
                    }
                    if !self.peek().is_some_and(|b| is_space(b) || b == b'>') {
                        return None;
                    }
                }
            }
        }
    }

    fn allowed(parent: Tag, child: Tag, ctx: Ctx) -> bool {
        match parent {
            Tag::Ul | Tag::Ol => child == Tag::Li,
            Tag::Select => child == Tag::Option,
            Tag::Option => false,
            _ => {
                if child == Tag::Option || (child == Tag::A && ctx.in_a) || (child == Tag::Li && ctx.in_li) {
                    return false;
                }
                !ctx.phrasing
                    || matches!(
                        child,
                        Tag::Span | Tag::A | Tag::B | Tag::I | Tag::Strong | Tag::Label | Tag::Button | Tag::Br | Tag::Input | Tag::Select
                    )
            }
        }
    }

    /// The children of `parent` up to its end tag (or the end of input for the body).
    fn children(&mut self, parent: Tag, ctx: Ctx, depth: usize) -> Option<()> {
        loop {
            while let Some(b) = self.peek() {
                match b {
                    b'<' => break,
                    0 => return None,
                    _ => self.i += 1,
                }
            }
            if self.peek().is_none() {
                return (parent == Tag::Body).then_some(());
            }
            self.i += 1;
            if self.peek() == Some(b'/') {
                self.i += 1;
                let name = tag(self.tag_name()?);
                self.skip_space();
                if self.peek()? != b'>' || parent == Tag::Body || name != Some(parent) {
                    return None;
                }
                self.i += 1;
                return Some(());
            }
            let child = tag(self.tag_name()?)?;
            if !Self::allowed(parent, child, ctx) || depth + 1 >= MAX_DEPTH {
                return None;
            }
            let void = matches!(child, Tag::Br | Tag::Input);
            self.attributes(void)?;
            if void {
                continue;
            }
            let child_ctx = Ctx {
                phrasing: match child {
                    Tag::P | Tag::Span | Tag::B | Tag::I | Tag::Strong | Tag::Label | Tag::Button => true,
                    Tag::A => ctx.phrasing,
                    _ => false,
                },
                in_a: ctx.in_a || child == Tag::A,
                in_li: match child {
                    Tag::Li => true,
                    Tag::Ul | Tag::Ol => false,
                    _ => ctx.in_li,
                },
            };
            self.children(child, child_ctx, depth + 1)?;
        }
    }
}

/// Whether the fast path accepts `html` as far as its markup goes. The caller also checks
/// the text: the fast path gives up on a text node of 65536 UTF-16 units or more.
pub(crate) fn accepts_markup(html: &str) -> bool {
    let mut parser = Parser { s: html.as_bytes(), i: 0 };
    parser.children(Tag::Body, Ctx { phrasing: false, in_a: false, in_li: false }, 0).is_some()
}

#[cfg(test)]
mod tests {
    use super::accepts_markup;

    #[test]
    fn matches_webkit_probes() {
        for ok in [
            "",
            "x",
            "<p>Hello, <b>world</b></p>",
            "<div><p>a</p><ul><li>x</li></ul></div>",
            "<a href=\"https://x.test/?a=1&b=2\">x</a>",
            "<span style=\"color:red\">x</span>",
            "<br/><br />",
            "<p\n>x</p >",
            "<li>x</li>",
            "<div><li>x</li></div>",
            "<ul><li><ul><li>x</li></ul></li></ul>",
            "<select><option>a</option>b</select>",
            "<b id='1'/>x</b>",
            "<span a b=c>x</span>",
            "a &amp; b &#0; &bogus;",
        ] {
            assert!(accepts_markup(ok), "{ok}");
        }
        for no in [
            "<!--c-->x",
            "<img src=x>",
            "<p>x",
            "<p>a<p>b</p></p>",
            "<p><div>x</div></p>",
            "<span onclick=x>x</span>",
            "<span a=x:y>x</span>",
            "<span a:b=1>x</span>",
            "a < b",
            "a\0b",
            "<p/>x",
            "</p>",
            "<a><span><a>x</a></span></a>",
            "<ul><li><div><li>x</li></div></li></ul>",
            "<option>x</option>",
            "<table><tr><td>x</td></tr></table>",
        ] {
            assert!(!accepts_markup(no), "{no}");
        }
        assert!(accepts_markup(&("<div>".repeat(511) + &"</div>".repeat(511))));
        assert!(!accepts_markup(&("<div>".repeat(512) + &"</div>".repeat(512))));
    }
}
