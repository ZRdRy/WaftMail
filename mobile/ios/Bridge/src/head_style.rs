//! The style sheets in the head of a mail.
//!
//! Most mail that a program made says there how it looks, and how its columns go below each other on
//! a phone. The sanitizer hands out only what is in the `<body>`, so they are put in front of that.
//! The web view reads them as it reads any other, and the page keeps them within the mail
//! (mail-style.js). Its policy lets nothing in them load.

use std::fmt::Display;

use crate::native::sanitize::dom::{document_body, Dom, NodeId, DOCUMENT};

/// More than any mail has. What comes after that is left out.
const LONGEST: usize = 512 << 10;

/// So many attributes of a `<body>` are looked at.
const MOST_NAMES: usize = 40;

/// The style sheets in the head of `html`, and as the last one what its `<body>` says about itself, with
/// the names rules may call that by, and its margins.
pub fn of(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    if !lower.contains("<style") && !lower.contains("<body") {
        return String::new();
    }
    let dom = Dom::parse_document(html);
    let named = |parent: NodeId, name: &str| dom.children(parent).find(|&node| dom.is_html(node, name));
    let head = named(DOCUMENT, "html").and_then(|root| named(root, "head"));
    let mut sheets = String::new();
    for sheet in dom.descendant_elements(DOCUMENT).into_iter().filter(|&node| dom.is_html(node, "style")) {
        let css = dom.text_content(sheet);
        // One among the words of the mail stays there, but for those the sanitizer takes for more than a style.
        if dom.parent(sheet) != head && !looks_like_elements(&css) {
            continue;
        }
        // Nothing in a style begins like an element, but for one that tries to be more than that.
        if css.trim().is_empty() || css.contains("</") || sheets.len() + css.len() > LONGEST {
            continue;
        }
        let media = dom.get_attribute(sheet, "media").map(str::trim).filter(|media| !media.is_empty());
        sheets += &element(&Vec::from_iter(media.map(|media| ("media", media))), &css);
    }
    let Some(body) = document_body(&dom) else {
        return sheets;
    };
    let style = dom.get_attribute(body, "style").filter(|style| !style.contains(['{', '}', '<', '@'])).unwrap_or("");
    // Rules for one program only ask for an attribute that no other leaves the page: `body[yahoo] .a`.
    let names: Vec<(String, &str)> = dom
        .element(body)
        .into_iter()
        .flat_map(|body| &body.attrs)
        .take(MOST_NAMES)
        .map(|attribute| (&*attribute.name.local, attribute.value.trim()))
        .filter(|&(name, value)| match name {
            "class" | "id" | "dir" | "leftmargin" | "marginwidth" => !value.is_empty(),
            "style" => false,
            _ => is_plain(name) && asks_for(html, name),
        })
        .map(|(name, value)| (format!("data-body-{name}"), value))
        .collect();
    if !style.trim().is_empty() || !names.is_empty() {
        sheets += &element(&names, &format!("body{{{style}}}"));
    }
    sheets
}

/// Whether this can be the name of any attribute but one that runs something.
fn is_plain(name: &str) -> bool {
    !name.starts_with("on") && name.bytes().all(|letter| letter.is_ascii_alphanumeric() || b"-_".contains(&letter))
}

/// Whether a rule in the mail finds what it is for by this attribute.
fn asks_for(html: &str, name: &str) -> bool {
    let is_name =
        |rest: &str| rest.trim_start().get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name));
    html.split('[').skip(1).any(is_name)
}

/// Whether something in it begins like an element or a comment. Older programs put a whole style into one.
fn looks_like_elements(css: &str) -> bool {
    css.split('<').skip(1).any(|rest| {
        rest.starts_with(|letter: char| {
            letter == '/' || letter == '!' || letter == '_' || letter.is_ascii_alphanumeric()
        })
    })
}

fn element(attributes: &[(impl Display, &str)], css: &str) -> String {
    let mut tag = String::from("<style class=\"waft-sheet\"");
    for (name, value) in attributes {
        let value = value.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
        tag += &format!(" {name}=\"{value}\"");
    }
    format!("{tag}>{css}</style>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sheet_in_the_head_comes_along() {
        let html = "<html><head><style type=\"text/css\">p{color:red}</style><style media=\"screen and (max-width:600px)\">p{color:blue}</style></head><body><p>Hi</p></body></html>";
        assert_eq!(of(html), "<style class=\"waft-sheet\">p{color:red}</style><style class=\"waft-sheet\" media=\"screen and (max-width:600px)\">p{color:blue}</style>");
        // A style before any word of the mail is in its head, with or without one.
        assert_eq!(of("<STYLE>p{color:red}</STYLE><p>Hi</p>"), "<style class=\"waft-sheet\">p{color:red}</style>");
        // One among its words is there already, unless it stands in a comment, as in older mail.
        assert_eq!(of("<p>Hi</p><style>p{color:red}</style>"), "");
        assert_eq!(
            of("<body><p>Hi</p><style><!-- p{color:red} --></style></body>"),
            "<style class=\"waft-sheet\"><!-- p{color:red} --></style>"
        );
        // One in a comment itself is for another program.
        assert_eq!(
            of("<head><!--[if mso]><style>p{color:red}</style><![endif]--></head><body><p>&lt;style></p></body>"),
            ""
        );
    }

    #[test]
    fn the_page_of_the_mail_comes_last_with_its_names() {
        let html = "<style>.a{margin:0}</style><body class=\"a &quot;b\" id=main dir=rtl style=\"font-family:&quot;Arial&quot;;margin:0\"><p>Hi</p></body>";
        assert_eq!(
            of(html),
            "<style class=\"waft-sheet\">.a{margin:0}</style>\
             <style class=\"waft-sheet\" data-body-class=\"a &quot;b\" data-body-id=\"main\" data-body-dir=\"rtl\">body{font-family:\"Arial\";margin:0}</style>"
        );
        assert_eq!(of("<body bgcolor=white class=\" \" style=\" \"><p>Hi</p>"), "");
        // Nothing gets out of its rule.
        for style in ["color:red}p{color:blue", "@import url(a)", "</style><b>"] {
            assert_eq!(of(&format!("<body style=\"{style}\"><p>Hi</p>")), "", "{style}");
        }
    }

    #[test]
    fn a_rule_for_one_program_finds_the_page_it_asks_for() {
        let names = |sheet: &str| {
            let body = "<body yahoo=\"fix\" bgcolor=\"white\" leftmargin=0 marginwidth=\"8\" onload=\"alert(1)\" data-x='\"><b>'>";
            let sheets = of(&format!("<style>{sheet}</style>{body}<p>Hi</p>"));
            sheets.rsplit("<style class=\"waft-sheet\"").next().unwrap().split(">body{").next().unwrap().to_owned()
        };
        let margins = " data-body-leftmargin=\"0\" data-body-marginwidth=\"8\"";
        assert_eq!(names("p{color:red}"), margins);
        assert_eq!(names("body[yahoo] .a{color:red}"), format!(" data-body-yahoo=\"fix\"{margins}"));
        assert_eq!(
            names("BODY[ Yahoo=fix ] .a, [bgcolor] p{color:red}"),
            format!(" data-body-yahoo=\"fix\" data-body-bgcolor=\"white\"{margins}")
        );
        // What would run never comes along, and nothing gets out of its place.
        assert_eq!(names("[onload] p, [style] p{color:red}"), margins);
        assert_eq!(names("[data-x] p{color:red}"), format!("{margins} data-body-data-x=\"&quot;>&lt;b>\""));
    }

    #[test]
    fn nothing_gets_out_of_a_sheet() {
        assert_eq!(of("<head><style>p{color:red}</b><img src=x></style></head><p>Hi</p>"), "");
        assert_eq!(of("<head><style>p{}</style><style media='a\"><b>'>p{color:red}</style></head>"), "<style class=\"waft-sheet\">p{}</style><style class=\"waft-sheet\" media=\"a&quot;>&lt;b>\">p{color:red}</style>");
        let long = format!("<head><style>{}</style><style>p{{}}</style></head>", "p{}".repeat(LONGEST / 3 + 1));
        assert_eq!(of(&long), "<style class=\"waft-sheet\">p{}</style>");
    }
}
