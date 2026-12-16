//! WAFTMAIL: choosing an `<img>`'s source from `srcset`, `sizes` and `<picture>`'s `<source>`s,
//! as WebKit does (`HTMLImageElement::selectImageSource`, `HTMLSrcsetParser.cpp`).
//!
//! Upstream Blitz loads `src` only, so a mail offering a 2x picture through `srcset` was drawn
//! from its 1x one on a Retina display, where WebKit shows the 2x one.
//!
//! - Candidates are parsed as the HTML standard says ("parse a srcset attribute"), with WebKit's
//!   treatment of `src`: it is one more candidate at density 1, ignored when any candidate has
//!   a width descriptor.
//! - A width descriptor's density is its width over the source size, from `sizes` (the first
//!   entry whose media condition matches, else its last length, else `100vw`).
//! - The candidates are sorted by density; the first at least as dense as the display wins
//!   (else the densest), and among equally dense ones the first given.
//! - In a `<picture>`, the `<source>`s before the `<img>` are tried in order: one is skipped
//!   when it has no `srcset`, a `type` this build can't decode, or a `media` that doesn't match.
//!   The first that yields a candidate is used; otherwise the `<img>`'s own attributes are.
//!
//! The chosen density is kept on the element ([`ElementData::image_density`]); the image's
//! natural size is divided by it for layout (WebKit's `imageDevicePixelRatio`), so a 2x picture
//! takes the room of its 1x size. The display's density comes from
//! [`DocumentConfig::image_pixel_density`](crate::DocumentConfig::image_pixel_density); `vw`
//! and media conditions are evaluated against the document's viewport, so a host should give
//! the document its real width before parsing, as a browser frame has.
//!
//! [`ElementData::image_density`]: crate::node::ElementData::image_density

use cssparser::Parser;
use markup5ever::local_name;
use style::stylesheets::CssRuleType;
use style::values::specified::source_size_list::SourceSizeList;

use crate::BaseDocument;
use blitz_traits::node_id::NodeId;

/// A candidate's descriptor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Descriptor {
    /// `2x`
    Density(f32),
    /// `640w`
    Width(u32),
    /// None given (density 1).
    None,
}

/// One candidate of a `srcset`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candidate {
    pub url: String,
    pub descriptor: Descriptor,
}

fn is_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{c}' | '\r' | ' ')
}

/// "Parse a srcset attribute" (HTML standard, 4.8.4.3.10); invalid candidates are dropped.
pub(crate) fn parse_srcset(input: &str) -> Vec<Candidate> {
    let chars: Vec<char> = input.chars().collect();
    let mut position = 0;
    let mut candidates = Vec::new();
    loop {
        // Splitting loop.
        while position < chars.len() && (is_space(chars[position]) || chars[position] == ',') {
            position += 1;
        }
        if position >= chars.len() {
            return candidates;
        }
        let start = position;
        while position < chars.len() && !is_space(chars[position]) {
            position += 1;
        }
        let mut url: String = chars[start..position].iter().collect();
        let mut descriptors = Vec::new();
        if url.ends_with(',') {
            while url.ends_with(',') {
                url.pop();
            }
        } else {
            // Descriptor tokenizer.
            while position < chars.len() && is_space(chars[position]) {
                position += 1;
            }
            #[derive(PartialEq)]
            enum State {
                InDescriptor,
                InParens,
                AfterDescriptor,
            }
            let mut state = State::InDescriptor;
            let mut current = String::new();
            loop {
                let c = chars.get(position).copied();
                match state {
                    State::InDescriptor => match c {
                        Some(c) if is_space(c) => {
                            if !current.is_empty() {
                                descriptors.push(std::mem::take(&mut current));
                                state = State::AfterDescriptor;
                            }
                        }
                        Some(',') => {
                            position += 1;
                            if !current.is_empty() {
                                descriptors.push(std::mem::take(&mut current));
                            }
                            break;
                        }
                        Some('(') => {
                            current.push('(');
                            state = State::InParens;
                        }
                        None => {
                            if !current.is_empty() {
                                descriptors.push(std::mem::take(&mut current));
                            }
                            break;
                        }
                        Some(c) => current.push(c),
                    },
                    State::InParens => match c {
                        Some(')') => {
                            current.push(')');
                            state = State::InDescriptor;
                        }
                        None => {
                            descriptors.push(std::mem::take(&mut current));
                            break;
                        }
                        Some(c) => current.push(c),
                    },
                    State::AfterDescriptor => match c {
                        Some(c) if is_space(c) => {}
                        None => break,
                        Some(_) => {
                            state = State::InDescriptor;
                            continue; // reconsume
                        }
                    },
                }
                position += 1;
            }
        }
        if let Some(descriptor) = parse_descriptors(&descriptors) {
            candidates.push(Candidate { url, descriptor });
        }
    }
}

/// The descriptor parser: `None` when the candidate is invalid.
fn parse_descriptors(descriptors: &[String]) -> Option<Descriptor> {
    let (mut width, mut density, mut height) = (None, None, None);
    for descriptor in descriptors {
        let (value, last) = descriptor.split_at(descriptor.len() - descriptor.chars().last()?.len_utf8());
        match last {
            "w" => {
                if width.is_some() || density.is_some() {
                    return None;
                }
                width = Some(non_negative_integer(value).filter(|w| *w > 0)?);
            }
            "x" => {
                if width.is_some() || density.is_some() || height.is_some() {
                    return None;
                }
                density = Some(floating_point_number(value).filter(|d| *d >= 0.)?);
            }
            "h" => {
                if height.is_some() || density.is_some() {
                    return None;
                }
                height = Some(non_negative_integer(value).filter(|h| *h > 0)?);
            }
            _ => return None,
        }
    }
    if height.is_some() && width.is_none() {
        return None;
    }
    Some(match (width, density) {
        (Some(w), _) => Descriptor::Width(w.min(u32::MAX as u64) as u32),
        (None, Some(d)) => Descriptor::Density(d as f32),
        (None, None) => Descriptor::None,
    })
}

/// A valid non-negative integer: ASCII digits only.
fn non_negative_integer(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(s.parse::<u64>().unwrap_or(u64::MAX))
}

/// A valid floating-point number: `-? (digits ('.' digits)? | '.' digits) ([eE] [+-]? digits)?`.
fn floating_point_number(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    if b.get(i) == Some(&b'-') {
        i += 1;
    }
    let digits = |i: &mut usize| {
        let start = *i;
        while b.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
        *i > start
    };
    let whole = digits(&mut i);
    if b.get(i) == Some(&b'.') {
        i += 1;
        if !digits(&mut i) {
            return None;
        }
    } else if !whole {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if !digits(&mut i) {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// WebKit's `pickBestImageCandidate`, with `src` (if any) as the last candidate: the URL and
/// density chosen for a display of `device_scale`, `source_size` CSS px being the slot's width.
pub(crate) fn pick(mut candidates: Vec<Candidate>, src: Option<&str>, device_scale: f32, source_size: f32) -> Option<(String, f32)> {
    struct Entry {
        url: String,
        density: f32,
        from_src: bool,
    }
    let ignore_src = candidates.iter().any(|c| matches!(c.descriptor, Descriptor::Width(_)));
    if let Some(src) = src.filter(|s| !s.is_empty()) {
        candidates.push(Candidate { url: src.to_owned(), descriptor: Descriptor::None });
    }
    let n = candidates.len();
    let mut entries: Vec<Entry> = candidates
        .into_iter()
        .enumerate()
        .map(|(ix, c)| Entry {
            density: match c.descriptor {
                Descriptor::Width(w) => w as f32 / source_size,
                Descriptor::Density(d) => d,
                Descriptor::None => 1.,
            },
            from_src: src.is_some_and(|s| !s.is_empty()) && ix + 1 == n,
            url: c.url,
        })
        .collect();
    if entries.is_empty() {
        return None;
    }
    entries.sort_by(|a, b| a.density.partial_cmp(&b.density).unwrap_or(std::cmp::Ordering::Equal));
    let mut i = 0;
    while i + 1 < entries.len() {
        if entries[i].density >= device_scale && (!ignore_src || !entries[i].from_src) {
            break;
        }
        i += 1;
    }
    if entries[i].from_src && ignore_src {
        if i == 0 {
            return None;
        }
        i -= 1;
    }
    let winning = entries[i].density;
    let mut winner = i;
    while i > 0 {
        i -= 1;
        if entries[i].density != winning {
            break;
        }
        winner = i;
    }
    let entry = &entries[winner];
    Some((entry.url.clone(), entry.density))
}

/// Whether this build can decode pictures of this MIME type (`<source type>`).
fn supported_type(mime: &str) -> bool {
    let mime = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    mime.is_empty()
        || matches!(
            mime.as_str(),
            "image/png"
                | "image/apng"
                | "image/jpeg"
                | "image/jpg"
                | "image/pjpeg"
                | "image/gif"
                | "image/webp"
                | "image/bmp"
                | "image/x-bmp"
                | "image/x-ms-bmp"
                | "image/x-icon"
                | "image/vnd.microsoft.icon"
        )
        || (cfg!(feature = "svg") && mime == "image/svg+xml")
}

impl BaseDocument {
    /// The source size `sizes` gives, in CSS px (`100vw` when it gives none).
    fn source_size(&mut self, sizes: Option<&str>) -> f32 {
        let list = {
            let context = self.stylo_parser_context(CssRuleType::Style);
            match sizes {
                Some(sizes) => SourceSizeList::parse(&context, &mut Parser::new(sizes)),
                None => SourceSizeList::empty(),
            }
        };
        let quirks = self.stylist.quirks_mode();
        let device = self.stylist_device();
        list.evaluate(device, quirks).to_f32_px()
    }

    /// The URL (unresolved) and density an HTML `<img>` loads, or `None` for none.
    pub(crate) fn select_image_source(&mut self, img: NodeId) -> Option<(String, f32)> {
        let scale = self.image_pixel_density;
        // A `<picture>` parent's `<source>`s, up to the image.
        if let Some(parent) = self.nodes[img].parent {
            let is_picture = self.nodes[parent]
                .element_data()
                .is_some_and(|e| e.name.local == local_name!("picture"));
            if is_picture {
                let children = self.nodes[parent].children.clone();
                for child in children {
                    if child == img {
                        break;
                    }
                    let Some(source) = self.nodes[child].element_data() else { continue };
                    if source.name.local != local_name!("source") {
                        continue;
                    }
                    let srcset = source.attr(local_name!("srcset")).unwrap_or("").to_owned();
                    if srcset.is_empty() {
                        continue;
                    }
                    if !source.attr(local_name!("type")).is_none_or(supported_type) {
                        continue;
                    }
                    let media = source.attr(local_name!("media")).map(str::to_owned);
                    let sizes = source.attr(local_name!("sizes")).map(str::to_owned);
                    if media.is_some_and(|m| !m.trim().is_empty() && !self.media_matches(&m)) {
                        continue;
                    }
                    let size = self.source_size(sizes.as_deref());
                    if let Some(found) = pick(parse_srcset(&srcset), None, scale, size) {
                        return Some(found);
                    }
                }
            }
        }
        let element = self.nodes[img].element_data()?;
        let src = element.attr(local_name!("src")).map(str::to_owned);
        let Some(srcset) = element.attr(local_name!("srcset")).map(str::to_owned) else {
            return src.filter(|s| !s.is_empty()).map(|s| (s, 1.));
        };
        let sizes = element.attr(local_name!("sizes")).map(str::to_owned);
        let size = self.source_size(sizes.as_deref());
        pick(parse_srcset(&srcset), src.as_deref(), scale, size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(url: &str, descriptor: Descriptor) -> Candidate {
        Candidate { url: url.into(), descriptor }
    }

    #[test]
    fn srcset_parses_as_the_standard_says() {
        use Descriptor::*;
        assert_eq!(
            parse_srcset("a.png 1x, b.png 2x"),
            vec![c("a.png", Density(1.)), c("b.png", Density(2.))]
        );
        assert_eq!(
            parse_srcset(" small.jpg 320w ,large.jpg   1280w"),
            vec![c("small.jpg", Width(320)), c("large.jpg", Width(1280))]
        );
        // A URL ending in commas has no descriptors; commas inside a URL are kept.
        assert_eq!(parse_srcset("a.png,, b.png 2x"), vec![c("a.png", None), c("b.png", Density(2.))]);
        assert_eq!(parse_srcset("data:image/png;base64,AAAA 2x"), vec![c("data:image/png;base64,AAAA", Density(2.))]);
        // Invalid descriptors drop the candidate only.
        assert_eq!(parse_srcset("a.png 2x 3x, b.png 0w, c.png 1.x, d.png +2x, e.png 2q, f.png 1.5x"), vec![c("f.png", Density(1.5))]);
        assert_eq!(parse_srcset("a.png 100h, b.png 100w 50h"), vec![c("b.png", Width(100))]);
        // Parentheses keep spaces and commas inside one (invalid) descriptor.
        assert_eq!(parse_srcset("a.png (1, 2) 2x, b.png 1x"), vec![c("b.png", Density(1.))]);
        assert_eq!(parse_srcset("  ,  "), vec![]);
    }

    #[test]
    fn the_candidate_is_picked_as_webkit_picks_it() {
        use Descriptor::{Density, Width};
        let x = vec![c("a1.png", Density(1.)), c("a2.png", Density(2.)), c("a3.png", Density(3.))];
        assert_eq!(pick(x.clone(), None, 1., 700.), Some(("a1.png".into(), 1.)));
        assert_eq!(pick(x.clone(), None, 2., 700.), Some(("a2.png".into(), 2.)));
        assert_eq!(pick(x.clone(), None, 1.5, 700.), Some(("a2.png".into(), 2.)));
        assert_eq!(pick(x, None, 4., 700.), Some(("a3.png".into(), 3.)));
        // `src` is a 1x candidate, after those given; the first of equal densities wins.
        assert_eq!(pick(vec![c("b2.png", Density(2.))], Some("b1.png"), 1., 700.), Some(("b1.png".into(), 1.)));
        assert_eq!(pick(vec![c("b2.png", Density(2.))], Some("b1.png"), 2., 700.), Some(("b2.png".into(), 2.)));
        assert_eq!(pick(vec![c("one.png", Density(1.))], Some("src.png"), 1., 700.), Some(("one.png".into(), 1.)));
        // Widths over the slot: 600px wide at 2x needs 1200 device pixels.
        let w = vec![c("s.jpg", Width(400)), c("m.jpg", Width(800)), c("l.jpg", Width(1600))];
        assert_eq!(pick(w.clone(), Some("src.jpg"), 2., 600.), Some(("l.jpg".into(), 1600. / 600.)));
        assert_eq!(pick(w.clone(), Some("src.jpg"), 1., 600.), Some(("m.jpg".into(), 800. / 600.)));
        assert_eq!(pick(w.clone(), Some("src.jpg"), 1., 300.), Some(("s.jpg".into(), 400. / 300.)));
        // With widths, `src` is never chosen, even when nothing is dense enough.
        assert_eq!(pick(w, Some("src.jpg"), 2., 2000.), Some(("l.jpg".into(), 0.8)));
        assert_eq!(pick(vec![], Some("src.jpg"), 2., 600.), Some(("src.jpg".into(), 1.)));
        assert_eq!(pick(vec![], None, 2., 600.), None);
    }

    #[test]
    fn source_types_this_build_decodes() {
        assert!(supported_type("image/webp"));
        assert!(supported_type(" IMAGE/PNG ; foo=bar"));
        assert!(supported_type(""));
        assert!(!supported_type("image/avif"));
        assert!(!supported_type("image/jxl"));
    }
}
