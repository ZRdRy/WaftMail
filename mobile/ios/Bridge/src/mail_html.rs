//! A mail body made safe for a web view, by the native client's sanitizer (a port of the
//! desktop's `emailSanitizer.ts`).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::iter::successors;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde_json::{json, Value};

use crate::head_style;
use crate::native::sanitize::dom::{Dom, DOCUMENT};
use crate::native::sanitize::{sanitize_email_html, InlineAttachment, SanitizeOptions, SanitizedEmail};

/// How links leave the sanitizer: without `href`, for a reader that opens them itself.
const LINK_TARGET: &str = " data-waftmail-link=\"";

/// What stands before the names of the attributes that the sanitizer does not get to know.
const KEPT: &str = "data-waft-kept-";

/// What the reader's web view shows of `html`. Scripts, forms, styles that reach outside and
/// everything else a mail may not do are gone.
///
/// - Links keep an `href` to an `http`, `https` or `mailto` address only. The web view must hand
///   every tap to the app, which asks `link_warning` first.
/// - A remote image that may not load keeps its place and has no address left to load.
/// - A `cid:` image named in `inline_images` (Content-ID to `data:` URL) shows that picture. Any
///   other keeps its `cid:` address, for the web view's own handler of that scheme.
/// - Quoted history is in elements of the class `waftmail-quote-block`.
/// - `pageStyle` has the colours of the page the mail was written on, and `isStandard` tells its kind.
/// - The style sheets of its head stand in front of it, see [`head_style`].
/// - A `<font>` that has a size says so in `data-size`, from 1 to 7.
/// - A picture without a size that a sheet of the mail shows with one is no tracker.
///
/// `remoteImages` and `trackers` count what the mail wants to load, also when it may.
pub fn prepare(
    html: &str,
    show_remote_images: bool,
    block_trackers: bool,
    inline_images: BTreeMap<String, String>,
) -> Value {
    let html = with_font_sizes(html);
    let html = &with_phone_pictures(&html);
    let attachments: Vec<InlineAttachment> = inline_images
        .into_iter()
        .map(|(id, url)| InlineAttachment { content_id: Some(id), preview_data_url: Some(url) })
        .collect();
    let sanitize = |allow_remote_images, block_trackers| -> SanitizedEmail {
        sanitize_email_html(html, &SanitizeOptions { allow_remote_images, block_trackers, attachments: &attachments })
    };
    let mail = sanitize(show_remote_images, block_trackers);
    let (remote_images, trackers) = if show_remote_images || !block_trackers {
        let blocked = sanitize(false, true);
        (blocked.blocked_image_count, blocked.blocked_tracker_count)
    } else {
        (mail.blocked_image_count, mail.blocked_tracker_count)
    };
    let sheets = if mail.html.is_empty() { String::new() } else { head_style::of(html) };
    json!({
        // An attribute is the only place this can stand with the quote unescaped, but for text,
        // where the change does no harm.
        "html": sheets + &with_kept_sizes(&mail.html.replace(LINK_TARGET, " href=\"")),
        "pageStyle": page_style(html),
        "isStandard": is_standard(html),
        "remoteImages": remote_images,
        "trackers": trackers,
        "hasQuotes": mail.has_quotes,
        "declaresDarkScheme": mail.declares_dark_scheme,
    })
}

/// Finds the tags of one name with their attributes. What is in a comment or a style sheet is found
/// as well, without any.
fn tags(name: &str) -> Regex {
    // One that does not end takes in all that follows, as it does in the page.
    let skipped = r"<!--(?:-?>|.*?(?:-->|\z))|<(?:style|script|title)\b.*?(?:</(?:style|script|title)\s*>|\z)";
    Regex::new(&format!(r#"(?is){skipped}|<{name}\b((?:[^>"']|"[^"]*"|'[^']*')*)>"#)).unwrap()
}

static ATTRIBUTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)([\w-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#).unwrap());

/// Older mail has the size of its words in the `<font>` around them, which the sanitizer takes for the
/// page to leave aside. The page decides that by itself, so it is kept under another name.
fn with_font_sizes(html: &str) -> Cow<'_, str> {
    static FONT: LazyLock<Regex> = LazyLock::new(|| tags("font"));
    FONT.replace_all(html, |tag: &Captures| {
        let size = tag.get(1).and_then(|attributes| {
            let size =
                ATTRIBUTE.captures_iter(attributes.as_str()).find(|found| found[1].eq_ignore_ascii_case("size"))?;
            font_size(size.iter().skip(2).flatten().next()?.as_str())
        });
        match size {
            Some(size) => format!("<font data-size={size} {}>", &tag[1]),
            None => tag[0].to_owned(),
        }
    })
}

/// Finds the pictures.
static PICTURE: LazyLock<Regex> = LazyLock::new(|| tags("img"));

/// A picture for phones only often has no size in its element, so that no other program shows it. A
/// sheet of the mail does, on a phone. The sanitizer would take it for one that only tells that the
/// mail was opened, so it does not get to know the size. Among other pictures that a sheet has a size
/// for, one that is written a point high and wide does just that.
fn with_phone_pictures(html: &str) -> Cow<'_, str> {
    let names = LazyLock::new(|| names_with_a_width(html));
    let within = LazyLock::new(|| pictures_within(html, &names.around));
    let mut number = 0;
    PICTURE.replace_all(html, |tag: &Captures| {
        let Some(written) = tag.get(1).map(|attributes| attributes.as_str()) else {
            return tag[0].to_owned();
        };
        number += 1;
        let value = |name: &str| {
            let found = ATTRIBUTE.captures_iter(written).find(|found| found[1].eq_ignore_ascii_case(name))?;
            Some(found.iter().skip(2).flatten().next()?.as_str())
        };
        let sizes = ["width", "height"].map(|name| value(name).unwrap_or("none"));
        let is_hidden = sizes.iter().all(|size| is_nothing(size));
        let has_no_size = is_hidden && !sizes.concat().contains(['1', '2']);
        if !(is_hidden && is_named(value, &names.own) || has_no_size && within.contains(&number)) {
            return tag[0].to_owned();
        }
        let kept = ATTRIBUTE.replace_all(written, |attribute: &Captures| {
            let is_size = ["width", "height"].iter().any(|name| attribute[1].eq_ignore_ascii_case(name));
            format!("{}{}", if is_size { KEPT } else { "" }, &attribute[0])
        });
        format!("<img{kept}>")
    })
}

/// Whether a picture at this address only tells its sender that the mail was read. The sanitizer finds
/// those that stand in the mail itself, but its styles may ask for one as well.
pub fn is_tracker(url: &str) -> bool {
    let picture = format!("<img src=\"{}\">", url.replace('&', "&amp;").replace('"', "&quot;"));
    let options = SanitizeOptions { allow_remote_images: true, block_trackers: true, attachments: &[] };
    sanitize_email_html(&picture, &options).blocked_tracker_count > 0
}

/// Whether an element with these attributes has one of the names, `.class` or `#id`.
fn is_named<'a>(value: impl Fn(&str) -> Option<&'a str>, names: &HashSet<String>) -> bool {
    [(".", "class"), ("#", "id")].iter().any(|(mark, attribute)| {
        value(attribute).unwrap_or("").split_whitespace().any(|name| names.contains(&format!("{mark}{name}")))
    })
}

/// The pictures, by their number in the mail, that stand in a part with one of these names, and that
/// only a sheet can show.
fn pictures_within(html: &str, names: &HashSet<String>) -> HashSet<usize> {
    const NUMBER: &str = "data-waft-number";
    static HIDDEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bdisplay\s*:\s*none|\bmax-height\s*:\s*0(?:px)?\s*(?:[;!]|$)").unwrap());
    if names.is_empty() {
        return HashSet::new();
    }
    let mut count = 0;
    let numbered = PICTURE.replace_all(html, |tag: &Captures| match tag.get(1) {
        Some(written) => {
            count += 1;
            format!("<img {NUMBER}={count} {}>", written.as_str())
        }
        None => tag[0].to_owned(),
    });
    let dom = Dom::parse_document(&numbered);
    let around = |picture| successors(dom.parent(picture), |&part| dom.parent(part));
    dom.descendant_elements(DOCUMENT)
        .into_iter()
        .filter(|&element| dom.is_html(element, "img"))
        .filter(|&picture| around(picture).any(|part| is_named(|name| dom.get_attribute(part, name), names)))
        .filter(|&picture| around(picture).any(|part| HIDDEN.is_match(dom.get_attribute(part, "style").unwrap_or(""))))
        .filter_map(|picture| dom.get_attribute(picture, NUMBER)?.parse().ok())
        .collect()
}

/// Gives these pictures their sizes back, and nothing else its name: a mail may well have one like that
/// itself, to get a script or an address past the sanitizer.
fn with_kept_sizes(html: &str) -> Cow<'_, str> {
    static SIZE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r#" {KEPT}((?i:width|height)="\s*[\d.]{{1,8}}(?i:px|%|r?em|vw)?\s*")"#)).unwrap()
    });
    SIZE.replace_all(html, " $1")
}

/// So little that nothing can be seen: what the sanitizer goes by.
fn is_nothing(size: &str) -> bool {
    static NOTHING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^\s*0*[0-2](?:\.\d+)?(?:px|%|r?em|vw)?\s*$").unwrap());
    NOTHING.is_match(size)
}

/// The classes (`.name`) and ids (`#name`) by which the sheets of a mail give a picture a width one can see.
#[derive(Default)]
struct Names {
    /// Those of the picture itself.
    own: HashSet<String>,
    /// Those of a part it stands in, as in `.name img`.
    around: HashSet<String>,
}

fn names_with_a_width(html: &str) -> Names {
    static SHEET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<style\b[^>]*>(.*?)</style\s*>").unwrap());
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)/\*.*?\*/").unwrap());
    static RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([^{}]*)\{([^{}]*)\}").unwrap());
    static WIDTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[;\s])width\s*:([^;!]+)").unwrap());
    // `.name`, `#name`, and the older `[class="name"]`.
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)([.#])((?:[\w-]|[^\x00-\x7f]|\\.)+)|\[\s*(class|id)\s*=\s*["']?([\w-]+)["']?\s*\]"#).unwrap()
    });
    let names_in = |part: &str| -> Vec<String> {
        let name = |name: Captures| match (name.get(1), name.get(3)) {
            (Some(mark), _) => format!("{}{}", mark.as_str(), name[2].replace('\\', "")),
            (_, kind) => {
                let is_id = kind.is_some_and(|kind| kind.as_str().eq_ignore_ascii_case("id"));
                format!("{}{}", if is_id { "#" } else { "." }, &name[4])
            }
        };
        NAME.captures_iter(part).map(name).collect()
    };
    let mut found = Names::default();
    for sheet in SHEET.captures_iter(html) {
        for rule in RULE.captures_iter(&COMMENT.replace_all(&sheet[1], " ")) {
            if !WIDTH.captures_iter(&rule[2]).any(|width| !is_nothing(&width[1])) {
                continue;
            }
            for selector in rule[1].replace("~=", "=").split(',') {
                // What a rule is for stands last in it.
                let mut parts = selector.split([' ', '\t', '\r', '\n', '>', '+', '~']).filter(|part| !part.is_empty());
                let Some(last) = parts.next_back() else { continue };
                let own = names_in(last);
                if own.is_empty() && last.get(..3).is_some_and(|name| name.eq_ignore_ascii_case("img")) {
                    found.around.extend(parts.rev().map(names_in).find(|names| !names.is_empty()).unwrap_or_default());
                }
                found.own.extend(own);
            }
        }
    }
    found
}

/// A size from 1 to 7, as every browser reads it: 3 is that of any text, and `+1` is one more.
fn font_size(written: &str) -> Option<i64> {
    let written = written.trim_start();
    let digits = written.trim_start_matches(['+', '-']);
    let digits = &digits[..digits.find(|letter: char| !letter.is_ascii_digit()).unwrap_or(digits.len())];
    let size = digits.get(..digits.len().min(4))?.parse::<i64>().ok()?;
    let size = match written.as_bytes()[0] {
        b'+' => 3 + size,
        b'-' => 3 - size,
        _ => size,
    };
    Some(size.clamp(1, 7))
}

/// A colour as older mail has it in an attribute, where digits need no `#` and may be too few or too many.
fn old_colour(written: &str) -> Cow<'_, str> {
    let digits = written.trim().trim_start_matches('#');
    let is_short = digits.len() == 3 && written.contains('#');
    if digits.is_empty() || digits.len() > 24 || is_short || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return written.into();
    }
    let each = digits.len().div_ceil(3);
    let digits = format!("{digits:0<width$}", width = each * 3);
    let parts = [0, 1, 2].map(|part| &digits[part * each..][..each]);
    // The first two that say something.
    let empty =
        (0..each.saturating_sub(2)).take_while(|&n| parts.iter().all(|part| part.as_bytes()[n] == b'0')).count();
    let parts = parts.map(|part| format!("{:0>2}", &part[empty..(empty + 2).min(each)]));
    format!("#{}", parts.concat()).into()
}

/// Whether the mail is a page of the kind that browsers lay out by the standard, as most are today. In
/// any other, a line of small words is lower than its paragraph wants.
fn is_standard(html: &str) -> bool {
    static KIND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)^(?:[\s\u{feff}]|<!--.*?-->|<\?[^>]*>)*<!doctype\s+html\b([^>]*)>").unwrap()
    });
    let Some(kind) = KIND.captures(html).map(|found| found[1].to_ascii_lowercase()) else {
        return false;
    };
    !kind.contains("public")
        || ["xhtml 1.0 strict//", "xhtml 1.1//", "html 4.01//", "html 4.0//"].iter().any(|one| kind.contains(one))
}

/// The colours a mail gives its own `<body>`, as a style. The sanitizer hands out only what is
/// inside of that, and light words made for a dark page would be left without it.
fn page_style(html: &str) -> String {
    static BODY: LazyLock<Regex> = LazyLock::new(|| tags("body"));
    static LEFT_OUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)url\([^)]*\)|!\s*important").unwrap());
    // Words, numbers and colours: nothing that leads anywhere.
    static PLAIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(?:[#\w.%-]+|rgba?\([\d\s.,%/]+\)|\s+)+$").unwrap());

    let Some(body) = BODY.captures_iter(html).find_map(|tag| tag.get(1)) else {
        return String::new();
    };
    let attributes: Vec<(String, String)> = ATTRIBUTE
        .captures_iter(body.as_str())
        .map(|found| {
            let value = found.iter().skip(2).flatten().next().map_or("", |value| value.as_str());
            (found[1].to_ascii_lowercase(), value.replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&"))
        })
        .collect();
    let value = |wanted: &str| attributes.iter().find(|(name, _)| name == wanted).map_or("", |(_, value)| value);
    let [ground, ink] = ["bgcolor", "text"].map(|name| old_colour(value(name)));
    let written = [("background-color", &*ground), ("color", &*ink)]
        .into_iter()
        .chain(value("style").split(';').filter_map(|declaration| declaration.split_once(':')));
    let mut style = String::new();
    for (name, value) in written {
        let name = name.trim().to_ascii_lowercase();
        let value = LEFT_OUT.replace_all(value, "");
        let value = value.trim();
        if matches!(name.as_str(), "background" | "background-color" | "color") && PLAIN.is_match(value) {
            style += &format!("{name}:{value};");
        }
    }
    style
}

/// The plain text of a mail body, as the mail code makes it for mail without any.
pub fn text(html: &str) -> String {
    mail_parser::decoders::html::html_to_text(html)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepared(html: &str, show: bool, block: bool) -> Value {
        prepare(html, show, block, BTreeMap::new())
    }

    #[test]
    fn blocked_images_keep_their_place_without_an_address() {
        let mail = r#"<p>Hi</p><img src="https://images.example.test/a.png" width="300" height="200"><img src="https://images.example.test/open.gif" width="1" height="1">"#;
        let blocked = prepared(mail, false, true);
        assert_eq!((blocked["remoteImages"].as_u64(), blocked["trackers"].as_u64()), (Some(1), Some(1)));
        let html = blocked["html"].as_str().unwrap();
        assert!(html.contains("<img") && !html.contains(" src=\"https:"), "{html}");

        let shown = prepared(mail, true, true);
        let html = shown["html"].as_str().unwrap();
        assert!(html.contains("src=\"https://images.example.test/a.png\"") && !html.contains("open.gif"), "{html}");
        assert_eq!((shown["remoteImages"].as_u64(), shown["trackers"].as_u64()), (Some(1), Some(1)));
    }

    #[test]
    fn a_picture_that_a_phone_shows_is_no_tracker() {
        let of = |sheet: &str, picture: &str| {
            let mail = format!("<head><style>{sheet}</style></head><body><p>Hi</p><img src=\"https://images.example.test/a.png\" {picture}></body>");
            let shown = prepared(&mail, true, true);
            assert_eq!(
                shown["remoteImages"].as_u64().unwrap() + shown["trackers"].as_u64().unwrap(),
                1,
                "{sheet} {picture}"
            );
            (shown["trackers"] == 0).then(|| shown["html"].as_str().unwrap().rsplit("<img").next().unwrap().to_owned())
        };
        let phone = "@media (max-width:600px){ .wide{color:red} td .big, #top { display:block!important; WIDTH : 100% !important; height:auto } }";
        for (sheet, picture) in [
            (phone, "width=\"0\" height=\"0\" class=\"x big\" style=\"display:none\""),
            (phone, "id=top width='1' height=1px"),
            ("/* .a{width:0} */ *[class=\"big\"]{width:320px}", "class=big height=0 width=0"),
            (".sm\\:w-full{width:100%}", "class=\"sm:w-full\" height=0 width=0"),
        ] {
            let html = of(sheet, picture).unwrap_or_else(|| panic!("{sheet} {picture}"));
            assert!(
                html.contains("src=\"https://images.example.test/a.png\"")
                    && html.contains(" width=\"")
                    && html.contains(" height=\""),
                "{html}"
            );
            assert!(!html.contains("kept"), "{html}");
        }
        for (sheet, picture) in [
            (phone, "width=1 height=1"),
            (phone, "width=1 height=1 class=\"wide open\""),
            (phone, "width=1 height=1 class=\"td\" id=\"big\""),
            (".big{max-width:100%;height:auto} .big{width:1px} .big{min-width:0}", "width=1 height=1 class=big"),
            (".big p{width:100%}", "width=1 height=1 class=big"),
            ("/* .big{width:100%} */", "width=1 height=1 class=big"),
        ] {
            assert_eq!(of(sheet, picture), None, "{sheet} {picture}");
        }
        // One that is known to be for that stays one, whatever its sheet says.
        let known = "<style>.big{width:100%}</style><p>Hi</p><img class=big width=0 height=0 src=\"https://example.list-manage.com/track/open.php?u=1\">";
        assert_eq!(prepared(known, true, true)["trackers"], 1);
    }

    #[test]
    fn a_picture_in_a_part_that_only_a_phone_shows_is_no_tracker() {
        let is_shown = |sheet: &str, part: &str| {
            let picture = "<img src=\"https://images.example.test/a.png\" width=\"0\" height=\"0\">";
            let mail =
                format!("<head><style>{sheet}</style></head><body><p>Hi</p><div {part}><a>{picture}</a></div></body>");
            prepared(&mail, true, true)["trackers"] == 0
        };
        let hidden = "style=\"display:none;max-height:0\"";
        for sheet in [
            ".top img{width:100%}",
            "@media (max-width:600px){*[class~=\"top\"] img{width:320px!important}}",
            "#x, div[class=top] > a > img {width:100%}",
        ] {
            assert!(is_shown(sheet, &format!("class=\"top\" {hidden}")), "{sheet}");
            // In a part that is there for everyone, it shows nothing to anyone.
            assert!(!is_shown(sheet, "class=\"top\""), "{sheet}");
            assert!(!is_shown(sheet, &format!("class=\"foot\" {hidden}")), "{sheet}");
        }
        for sheet in [".top img{max-width:100%}", ".top img{width:1px}", ".top{width:100%}", ".top p{width:100%}"] {
            assert!(!is_shown(sheet, &format!("class=\"top\" {hidden}")), "{sheet}");
        }
        // With the words for the preview in a list of mail, many have one that only tells that they were read.
        for size in ["width=1 height=1", "width=0 height=1", "width=2px height=1px"] {
            let preview =
                format!("<div style=\"display:none\">Hi <img src=\"https://images.example.test/a.gif\" {size}></div>");
            let mail = format!("<head><style>.top img{{width:100%!important}}</style></head><body><div class=top>{preview}<p>Hi</p></div></body>");
            assert_eq!(prepared(&mail, true, true)["trackers"], 1, "{size}");
        }
    }

    #[test]
    fn the_known_trackers_are_known_by_their_address_alone() {
        for (url, is_known) in [
            ("https://example.list-manage.com/track/open.php?u=1&id=\"2\"", true),
            ("//example.list-manage.com/track/open.php", true),
            ("https://example.list-manage.com/images/a.png", false),
            ("https://images.example.test/open.gif", false),
            ("data:image/gif;base64,R0lGODlhAQABAAAAACw=", false),
            ("", false),
        ] {
            assert_eq!(is_tracker(url), is_known, "{url}");
        }
    }

    /// What is never closed was looked for up to the end of the mail, from every place where it begins.
    #[test]
    fn a_mail_full_of_open_comments_does_not_keep_the_phone_busy() {
        let began = std::time::Instant::now();
        for start in ["<!--<font size=2>", "<style><font size=2>", "<title><body bgcolor=red><img width=0 height=0>"] {
            prepared(&format!("<style>.a{{width:100%}}</style><p>Hi</p>{}", start.repeat(20_000)), true, true);
        }
        assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    }

    #[test]
    fn nothing_gets_past_the_sanitizer_under_the_name_of_a_kept_size() {
        for (name, value) in [
            ("onclick", "alert(1)"),
            ("onerror", "alert(1)"),
            ("href", "javascript:alert(1)"),
            ("src", "https://tracker.example.test/a.png"),
            ("style", "position:fixed"),
            ("width", "1 onclick=alert(1)"),
            ("srcset", "https://tracker.example.test/a.png 1x"),
        ] {
            let html = |start: &str| {
                let mail = format!(
                    "<head><style>.big{{width:100%}}</style></head><body><{start} {KEPT}{name}=\"{value}\">a</body>"
                );
                prepared(&mail, true, true)["html"].as_str().unwrap().to_owned()
            };
            for start in ["p", "a", "img", "img class=big width=0 height=0 src=\"https://images.example.test/a.png\""] {
                let html = html(start);
                assert!(!html.contains(&format!(" {name}=\"{value}")), "{html}");
            }
        }
    }

    #[test]
    fn links_keep_only_addresses_the_app_may_open() {
        let mail = r#"<a href="https://example.com/a?b=1&amp;c=2">one</a><a href="javascript:alert(1)">two</a><a href="mailto:hi@example.com">three</a><script>alert(1)</script>"#;
        let html = prepared(mail, false, true)["html"].as_str().unwrap().to_owned();
        assert!(html.contains(r#"href="https://example.com/a?b=1&amp;c=2""#), "{html}");
        assert!(html.contains(r#"href="mailto:hi@example.com""#), "{html}");
        assert!(
            !html.contains("javascript") && !html.contains("<script") && !html.contains("data-waftmail-link"),
            "{html}"
        );
    }

    #[test]
    fn inline_images_are_filled_in_or_left_to_the_web_view() {
        let mail = r#"<img src="cid:one@example.com"><img src="cid:two@example.com">"#;
        let picture = "data:image/png;base64,iVBORw0KGgo=";
        let images = BTreeMap::from([("<one@example.com>".to_owned(), picture.to_owned())]);
        let html = prepare(mail, false, true, images)["html"].as_str().unwrap().to_owned();
        assert!(html.contains(picture) && html.contains("cid:two@example.com") && !html.contains("cid:one"), "{html}");
    }

    #[test]
    fn the_style_sheets_of_the_head_stand_in_front_of_the_mail() {
        let mail = r#"<html><head><style>.a{color:red}</style></head><body class="b"><p class="a">Hi</p><style>.a{margin:0}</style></body></html>"#;
        for show in [false, true] {
            let html = prepared(mail, show, true)["html"].as_str().unwrap().to_owned();
            assert_eq!(
                html,
                r#"<style class="waft-sheet">.a{color:red}</style><style class="waft-sheet" data-body-class="b">body{}</style><p class="a">Hi</p><style>.a{margin:0}</style>"#
            );
        }
        assert_eq!(prepared("<body><p>Hi</p></body>", true, true)["html"], "<p>Hi</p>");
        // Without a mail there is nothing to look like anything.
        assert_eq!(prepared("<head><style>.a{color:red}</style></head><body></body>", true, true)["html"], "");
    }

    #[test]
    fn old_mail_keeps_the_size_of_its_words() {
        let sizes = |tag: &str| {
            let html =
                prepared(&format!("<body>{tag}Hi</font></body>"), true, true)["html"].as_str().unwrap().to_owned();
            html.split("data-size=\"").nth(1).map(|rest| rest[..1].to_owned())
        };
        for (tag, size) in [
            ("<font size=2>", "2"),
            ("<FONT color=red SIZE='4'>", "4"),
            ("<font face=\"a > b\" size = \"+1\">", "4"),
            ("<font size=-2>", "1"),
            ("<font size=\"12px\">", "7"),
            ("<font size=-9>", "1"),
            ("<!--><font size=6>", "6"),
            ("<font size=99999999999999999999>", "7"),
        ] {
            assert_eq!(sizes(tag).as_deref(), Some(size), "{tag}");
        }
        for tag in [
            "<font color=red>",
            "<font size=big>",
            "<font size=\"\">",
            "<font size=\"+\">",
            "<!--<font size=2>--><font>",
            "<font><!--<font size=2>",
            "<fonts size=2>",
        ] {
            assert_eq!(sizes(tag), None, "{tag}");
        }
        // Nothing else about the mail changes, also not where only its words look like such an element.
        let mail = r#"<body><p title="<font size=2>">a</p><font size=5 color="red">b</font></body>"#;
        let html = prepared(mail, true, true)["html"].as_str().unwrap().to_owned();
        assert!(
            html.ends_with(r#"<font data-size="5" color="red">b</font>"#) && html.matches("<p").count() == 1,
            "{html}"
        );
    }

    fn page(html: &str) -> String {
        prepared(html, true, true)["pageStyle"].as_str().unwrap().to_owned()
    }

    #[test]
    fn the_page_a_mail_was_written_on_keeps_its_colours() {
        assert_eq!(page("<p>Hi</p>"), "");
        assert_eq!(page("<html><body><p>Hi</p></body></html>"), "");
        assert_eq!(page(r##"<BODY bgcolor="#101820" text=white><p>Hi</p>"##), "background-color:#101820;color:white;");
        let styled = r##"<body class="a>b" style='margin:0; Background-Color: rgb(16, 24, 32) !important; color:#FFF; font-family:&quot;Arial&quot;'>"##;
        assert_eq!(page(styled), "background-color:rgb(16, 24, 32);color:#FFF;");
        // What comes later counts, as in any style.
        let twice = r##"<body bgcolor="#ffffff" style="background-color:#000">"##;
        assert_eq!(page(twice), "background-color:#ffffff;background-color:#000;");
        // Older programs count digits less strictly. A browser takes them like this.
        for (written, colour) in [
            ("1273CB", "#1273CB"),
            ("00000", "#000000"),
            ("#FFF", "#FFF"),
            ("fff", "#0f0f0f"),
            ("#ffffff00", "#ffff00"),
            ("#0012003400ff", "#1234ff"),
            ("navy", "navy"),
        ] {
            assert_eq!(
                page(&format!("<body bgcolor=\"{written}\">")),
                format!("background-color:{colour};"),
                "{written}"
            );
        }
    }

    #[test]
    fn a_mail_is_a_page_of_the_kind_it_says() {
        let is_standard = |start: &str| {
            prepared(&format!("{start}<html><body><p>Hi</p></body></html>"), true, true)["isStandard"] == true
        };
        for start in [
            "<!DOCTYPE html>",
            "\u{feff}\r\n<!-- made by hand --><!doctype HTML >",
            "<!DOCTYPE html SYSTEM \"about:legacy-compat\">",
            "<?xml version=\"1.0\"?><!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-strict.dtd\">",
            "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01//EN\">",
        ] {
            assert!(is_standard(start), "{start}");
        }
        for start in [
            "",
            "<p>&lt;!doctype html&gt;</p><!doctype html>",
            "<!-- <!doctype html> -->",
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">",
            "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\">",
            "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 3.2//EN\">",
        ] {
            assert!(!is_standard(start), "{start}");
        }
    }

    #[test]
    fn nothing_but_colours_comes_from_the_page() {
        let picture = r##"<body style="background:#000 url(&quot;https://images.example.test/a.png?b=1&amp;c=2&quot;) no-repeat top">"##;
        assert_eq!(page(picture), "background:#000  no-repeat top;");
        let others = [
            "url(https://images.example.test/a",
            "url(//images.example.test/a",
            "red\"onload=\"alert(1)",
            "red}*{color:blue",
            "image-set(\"a\" 1x)",
            "var(--ink)",
            "\\75rl(a)",
        ];
        for value in others {
            assert_eq!(page(&format!("<body style='background:{value}'>")), "", "{value}");
        }
        // Neither a comment nor a style sheet has a page.
        let head = r#"<!--[if mso]><body bgcolor="black"><![endif]--><style>/* <body bgcolor="navy"> */</style>"#;
        assert_eq!(page(head), "");
        assert_eq!(page(&format!(r#"{head}<body bgcolor="white">"#)), "background-color:white;");
    }

    #[test]
    fn plain_text_keeps_the_paragraphs() {
        assert_eq!(text("<p>Hello</p><p>World &amp; all</p>").trim(), "Hello\nWorld & all");
    }
}
