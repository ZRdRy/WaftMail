//! Presentational hints: the style that legacy HTML and SVG attributes such as `bgcolor`,
//! `width` or `cellpadding` map to.
//! <https://html.spec.whatwg.org/multipage/rendering.html#presentational-hints>

use markup5ever::{local_name, ns};
use selectors::sink::Push;
use style::Atom;
use style::applicable_declarations::ApplicableDeclarationBlock;
use style::properties::{Importance, PropertyDeclaration, PropertyDeclarationBlock};
use style::rule_tree::{CascadeLevel, CascadeOrigin, StyleSourceBorrow};
use style::servo_arc::Arc as ServoArc;
use style::shared_lock::Locked;
use style::stylesheets::layer_rule::LayerOrder;
use style::values::computed::text::TextAlign as StyloTextAlign;
use style::values::generics::{NonNegative, length::Size};
use style::values::specified::{
    BorderSideWidth, LengthPercentage, Margin, NoCalcLength, NoCalcPercentage, XLang,
};

use crate::node::{ElementData, Node};

/// Whether the local name `$tag` is one of the listed names.
macro_rules! matches_tag {
    ($tag:expr, $($name:tt)|+) => {
        matches!(*$tag, $(local_name!($name))|+)
    };
}

/// One declaration per listed longhand, each set to `value`.
macro_rules! apply_to_all {
    ($value:expr => $($property:ident),+ $(,)?) => {{
        let value = $value;
        [$(PropertyDeclaration::$property(value.clone())),+]
    }};
}

/// A length of `px` CSS pixels.
fn px(px: f32) -> LengthPercentage {
    LengthPercentage::Length(NoCalcLength::from_px(px))
}

/// The value of a `width`/`height` property for a `<length-percentage>`.
fn size(length: LengthPercentage) -> Size<NonNegative<LengthPercentage>> {
    Size::LengthPercentage(NonNegative(length))
}

/// The HTML "rules for parsing non-negative integers", which most pixel-valued attributes use.
fn parse_pixels(value: &str) -> Option<u32> {
    style::servo::attr::parse_unsigned_integer(value.chars()).ok()
}

/// The declaration block that collects an element's hints.
struct Hints(PropertyDeclarationBlock);

impl Hints {
    fn push(&mut self, declaration: PropertyDeclaration) {
        self.0.push(declaration, Importance::Normal);
    }

    fn extend(&mut self, declarations: impl IntoIterator<Item = PropertyDeclaration>) {
        for declaration in declarations {
            self.push(declaration);
        }
    }
}

/// The declaration blocks an element's presentational attributes map to.
#[derive(Default)]
pub(crate) struct PresentationalHints {
    /// The hints for the element itself.
    pub own: Option<ServoArc<Locked<PropertyDeclarationBlock>>>,
    /// For a table, the padding its `cellpadding` attribute gives its cells. Kept on the table
    /// so that the cells' hints don't depend on their ancestors.
    pub cell_padding: Option<ServoArc<Locked<PropertyDeclarationBlock>>>,
    /// WAFTMAIL: for a table, the borders its `border`/`rules` attributes give its
    /// cells (WebKit's `HTMLTableElement::createSharedCellStyle`).
    pub cell_border: Option<ServoArc<Locked<PropertyDeclarationBlock>>>,
    /// WAFTMAIL: for a table with `rules="groups"`, the borders its row groups take
    /// (WebKit's `HTMLTableElement::additionalGroupStyle`).
    pub row_group_border: Option<ServoArc<Locked<PropertyDeclarationBlock>>>,
}

/// Push the declaration blocks of the node's presentational hints into `hints`.
pub(crate) fn synthesize<'a, V>(node: &'a Node, hints: &mut V)
where
    V: Push<ApplicableDeclarationBlock<'a>>,
{
    let Some(elem) = node.data.downcast_element() else {
        return;
    };
    let element_hints = presentational_hints(node, elem);
    let table_hints = if matches_tag!(&elem.name.local, "td" | "th") {
        table_of_cell(node)
            .and_then(|table| Some(presentational_hints(table, table.data.downcast_element()?)))
    } else {
        None
    };
    let cell_padding = table_hints.and_then(|table| table.cell_padding.as_ref());
    let cell_border = table_hints.and_then(|table| table.cell_border.as_ref());
    // WAFTMAIL: a row group takes its table's `rules="groups"` borders
    let row_group_border = if matches_tag!(&elem.name.local, "thead" | "tbody" | "tfoot") {
        node.parent_node()
            .and_then(|table| {
                let table_elem = table.data.downcast_element()?;
                (table_elem.name.local == local_name!("table"))
                    .then(|| presentational_hints(table, table_elem))
            })
            .and_then(|table| table.row_group_border.as_ref())
    } else {
        None
    };
    for block in [element_hints.own.as_ref(), cell_padding, cell_border, row_group_border]
        .into_iter()
        .flatten()
    {
        hints.push(ApplicableDeclarationBlock::from_declarations(
            StyleSourceBorrow::from_declarations(block.borrow_arc()),
            CascadeLevel::new(CascadeOrigin::PresHints),
            LayerOrder::root(),
        ));
    }
}

/// WAFTMAIL: a table's `border` attribute as WebKit's `parseBorderWidthAttribute` reads it:
/// absent is 0, an empty or unparsable value is 1.
fn table_border_width(elem: &ElementData) -> u32 {
    match elem.attr(local_name!("border")) {
        None => 0,
        Some(value) => parse_pixels(value).unwrap_or(1),
    }
}

/// WAFTMAIL: the sides a table's `frame` attribute borders (top, right, bottom, left), or
/// `None` for a value WebKit doesn't know, which it ignores. ASCII case-insensitive.
fn table_frame_sides(value: &str) -> Option<[bool; 4]> {
    let value = value.to_ascii_lowercase();
    Some(match value.as_str() {
        "void" => [false, false, false, false],
        "above" => [true, false, false, false],
        "below" => [false, false, true, false],
        "hsides" => [true, false, true, false],
        "lhs" => [false, false, false, true],
        "rhs" => [false, true, false, false],
        "vsides" => [false, true, false, true],
        "box" | "border" => [true, true, true, true],
        _ => return None,
    })
}

/// WAFTMAIL: a table's `rules` attribute, or `None` for a value WebKit doesn't know,
/// which it ignores. ASCII case-insensitive.
#[derive(Clone, Copy, PartialEq)]
enum TableRules {
    None,
    Groups,
    Rows,
    Cols,
    All,
}

fn table_rules(elem: &ElementData) -> Option<TableRules> {
    let value = elem.attr(local_name!("rules"))?.to_ascii_lowercase();
    Some(match value.as_str() {
        "none" => TableRules::None,
        "groups" => TableRules::Groups,
        "rows" => TableRules::Rows,
        "cols" => TableRules::Cols,
        "all" => TableRules::All,
        _ => return None,
    })
}

/// The element's presentational hints, built on first use.
fn presentational_hints<'a>(node: &'a Node, elem: &'a ElementData) -> &'a PresentationalHints {
    elem.presentational_hints
        .get_or_init(|| compute_presentational_hints(node, elem))
}

/// The table whose `cellpadding` applies to a cell: its first ancestor that isn't a row or row
/// group, if that is a `table`.
/// https://html.spec.whatwg.org/multipage/rendering.html#tables-2
fn table_of_cell(cell: &Node) -> Option<&Node> {
    let mut ancestor = cell.parent_node();
    while let Some(node) = ancestor {
        let name = &node.data.downcast_element()?.name.local;
        if !matches_tag!(name, "tr" | "tbody" | "thead" | "tfoot") {
            return (*name == local_name!("table")).then_some(node);
        }
        ancestor = node.parent_node();
    }
    None
}

fn compute_presentational_hints(node: &Node, elem: &ElementData) -> PresentationalHints {
    let tag = &elem.name.local;

    let mut hints = Hints(PropertyDeclarationBlock::new());

    /// The HTML "rules for parsing dimension values" -- Stylo's
    /// implementation of them -- packaged as a specified
    /// `<length-percentage>`. `ignoring_zero` selects the spec's separate
    /// "maps to the dimension property (ignoring zero)" mapping, where a
    /// zero value is dropped rather than honoured.
    ///
    /// https://html.spec.whatwg.org/multipage/common-microsyntaxes.html#rules-for-parsing-dimension-values
    fn parse_size_attr(value: &str, ignoring_zero: bool) -> Option<LengthPercentage> {
        use style::servo::attr::{LengthOrPercentageOrAuto, parse_length, parse_nonzero_length};
        let parsed = if ignoring_zero {
            parse_nonzero_length(value)
        } else {
            parse_length(value)
        };
        match parsed {
            LengthOrPercentageOrAuto::Length(length) => Some(px(length.to_f32_px())),
            LengthOrPercentageOrAuto::Percentage(fraction) => Some(LengthPercentage::Percentage(
                NoCalcPercentage::new(fraction),
            )),
            LengthOrPercentageOrAuto::Auto => None,
        }
    }

    /// Parse the value of an SVG `width`/`height` presentation attribute.
    /// Unlike the legacy HTML dimension attributes, these accept any CSS
    /// <length-percentage> (e.g. `1em`), and a unitless number means user
    /// units, which map to CSS px.
    fn parse_svg_size_attr(value: &str) -> Option<LengthPercentage> {
        use style_traits::ParsingMode;

        let value = value.trim();
        if let Some(number) = value.strip_suffix('%') {
            let val: f32 = number.trim().parse().ok()?;
            return (val >= 0.0)
                .then(|| LengthPercentage::Percentage(NoCalcPercentage::new(val / 100.0)));
        }

        // Split into number and unit: the unit is the trailing run of
        // ASCII alphabetic characters (this never eats into a scientific
        // exponent such as `1e3`, which ends in a digit).
        let number_len = value
            .trim_end_matches(|c: char| c.is_ascii_alphabetic())
            .len();
        let (number, unit) = value.split_at(number_len);
        let val: f32 = number.trim().parse().ok().filter(|v| *v >= 0.0)?;
        let length = if unit.is_empty() {
            NoCalcLength::from_px(val)
        } else {
            NoCalcLength::parse_dimension_with_flags(ParsingMode::DEFAULT, false, val, unit).ok()?
        };
        Some(LengthPercentage::Length(length))
    }

    /// The rules for parsing a legacy font size: an integer from 1 to 7, either
    /// absolute or relative (`+n`, `-n`) to the default size 3.
    ///
    /// https://html.spec.whatwg.org/multipage/rendering.html#rules-for-parsing-a-legacy-font-size
    fn parse_legacy_font_size(value: &str) -> Option<u8> {
        use style::str::{HTML_SPACE_CHARACTERS, read_numbers};

        let mut chars = value
            .trim_start_matches(HTML_SPACE_CHARACTERS)
            .chars()
            .peekable();
        let sign = chars.next_if(|&c| matches!(c, '+' | '-'));
        let number = match read_numbers(chars) {
            (Some(number), _) => number,
            // No digits
            (None, 0) => return None,
            // Too many digits for an i64, but every number above 7 gives the same size
            (None, _) => i64::MAX,
        };
        let size = match sign {
            Some('+') => number.saturating_add(3),
            Some('-') => 3 - number,
            _ => number,
        };
        Some(size.clamp(1, 7) as u8)
    }

    /// `value` parsed as a declaration of `property`, as an author style would be.
    fn parse_declaration(property: &str, value: &str) -> Option<PropertyDeclaration> {
        use style::properties::{
            PropertyId, SourcePropertyDeclaration, parse_one_declaration_into,
        };
        use style::stylesheets::{CssRuleType, Origin};
        use style_traits::ParsingMode;

        let property = PropertyId::parse_enabled_for_all_content(property).ok()?;
        let mut declarations = SourcePropertyDeclaration::default();
        parse_one_declaration_into(
            &mut declarations,
            property,
            value,
            Origin::Author,
            &crate::url::DocumentUrl::default().url_extra_data(),
            None,
            ParsingMode::DEFAULT,
            style::context::QuirksMode::NoQuirks,
            CssRuleType::Style,
        )
        .ok()?;
        declarations.drain().declarations.next()
    }

    /// WAFTMAIL: `value` parsed as `property` (shorthands included), every longhand it sets.
    fn parse_declarations(property: &str, value: &str) -> Vec<PropertyDeclaration> {
        use style::properties::{
            PropertyId, SourcePropertyDeclaration, parse_one_declaration_into,
        };
        use style::stylesheets::{CssRuleType, Origin};
        use style_traits::ParsingMode;

        let Ok(property) = PropertyId::parse_enabled_for_all_content(property) else {
            return Vec::new();
        };
        let mut declarations = SourcePropertyDeclaration::default();
        if parse_one_declaration_into(
            &mut declarations,
            property,
            value,
            Origin::Author,
            &crate::url::DocumentUrl::default().url_extra_data(),
            None,
            ParsingMode::DEFAULT,
            style::context::QuirksMode::NoQuirks,
            CssRuleType::Style,
        )
        .is_err()
        {
            return Vec::new();
        }
        declarations.drain().declarations.collect()
    }

    /// WAFTMAIL: the HTML "rules for parsing a legacy colour value", which `bgcolor`,
    /// `color`, `text` and `bordercolor` use in WebKit. Unlike the CSS parser it accepts
    /// named colours, hex without `#` and the junk old mail templates contain.
    ///
    /// A value of nothing but whitespace is black, as the rules and WebKit make it: Stylo's
    /// parser indexes the stripped value and panics when nothing is left, which took the
    /// reader down on `<font color=" ">`.
    fn legacy_color(value: &str) -> Option<style::values::specified::Color> {
        if !value.is_empty() && value.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\x0C' | '\r')) {
            return Some(style::values::specified::Color::from_absolute_color(
                style::color::AbsoluteColor::BLACK,
            ));
        }
        style::servo::attr::parse_legacy_color(value)
            .ok()
            .map(style::values::specified::Color::from_absolute_color)
    }

    /// WAFTMAIL: a `url()` token for an attribute value, quoted so any character survives.
    fn css_url(value: &str) -> Option<String> {
        let value = value.trim_matches(|c: char| c.is_ascii_whitespace());
        if value.is_empty() {
            return None;
        }
        let mut quoted = String::with_capacity(value.len() + 7);
        quoted.push_str("url(\"");
        for c in value.chars() {
            match c {
                '"' | '\\' => {
                    quoted.push('\\');
                    quoted.push(c);
                }
                '\n' | '\r' | '\t' => {}
                _ => quoted.push(c),
            }
        }
        quoted.push_str("\")");
        Some(quoted)
    }

    /// The `face` attribute's value parsed as a `font-family` list, as Gecko and
    /// Blink parse it: CSS-wide keywords and `var()` are not family lists.
    fn parse_font_face_attr(value: &str) -> Option<PropertyDeclaration> {
        parse_declaration("font-family", value)
            .filter(|declaration| matches!(declaration, PropertyDeclaration::FontFamily(_)))
    }

    /// An SVG `transform` attribute (SVG transform-list syntax, e.g. unitless
    /// `translate(20, 30)`) as a CSS `transform` declaration. Translations are
    /// written as `px` lengths so that `zoom` scales them as it would CSS ones.
    #[cfg(feature = "svg")]
    fn parse_svg_transform_attr(value: &str) -> Option<PropertyDeclaration> {
        use std::fmt::Write;
        use svgtypes::{TransformListParser, TransformListToken as Token};

        let mut css = String::new();
        for token in TransformListParser::from(value) {
            match token.ok()? {
                Token::Matrix { a, b, c, d, e, f } => {
                    write!(
                        css,
                        "translate({e}px, {f}px) matrix({a}, {b}, {c}, {d}, 0, 0) "
                    )
                }
                Token::Translate { tx, ty } => write!(css, "translate({tx}px, {ty}px) "),
                Token::Scale { sx, sy } => write!(css, "scale({sx}, {sy}) "),
                Token::Rotate { angle } => write!(css, "rotate({angle}deg) "),
                Token::SkewX { angle } => write!(css, "skewX({angle}deg) "),
                Token::SkewY { angle } => write!(css, "skewY({angle}deg) "),
            }
            .ok()?;
        }
        if css.is_empty() {
            return None;
        }
        parse_declaration("transform", &css)
    }

    // The outermost `<svg>` is a CSS box, so its `transform` attribute transforms
    // the box like the CSS `transform` property it maps to.
    // https://svgwg.org/svg2-draft/coords.html#TransformProperty
    #[cfg(feature = "svg")]
    let is_outermost_svg = *tag == local_name!("svg")
        && elem.name.ns == ns!(svg)
        && node
            .parent_node()
            .and_then(|parent| parent.data.downcast_element())
            .is_none_or(|parent| parent.name.ns != ns!(svg));

    // `<input type=image>` is the only input type that is replaced
    // content, and it is the only one that takes the embedded-content
    // presentational attributes. The type attribute is matched ASCII
    // case-insensitively, as attribute keywords always are.
    let is_image_input = *tag == local_name!("input")
        && elem.attrs().iter().any(|attr| {
            attr.name.local == local_name!("type") && attr.value.eq_ignore_ascii_case("image")
        });

    // https://html.spec.whatwg.org/multipage/#the-lang-and-xml:lang-attributes
    let accepts_lang = elem.name.ns == ns!(html) || elem.name.ns == ns!(svg);
    let mut lang = None;

    #[cfg(feature = "svg")]
    let svg_url_data =
        (elem.name.ns == ns!(svg)).then(|| crate::url::DocumentUrl::default().url_extra_data());
    // Stack buffer large enough for one declaration (or one expanded
    // shorthand), reused for every presentation attribute on the element.
    #[cfg(feature = "svg")]
    let mut svg_hint = style::properties::SourcePropertyDeclaration::default();

    for attr in elem.attrs() {
        let name = &attr.name.local;
        let value = attr.value.as_str();

        if *name == local_name!("lang") {
            if attr.name.ns == ns!(xml) {
                lang = Some(value);
            } else if attr.name.ns == ns!() && accepts_lang {
                lang = lang.or(Some(value));
            }
        }

        // Presentation attributes are unqualified. xml:lang is handled above.
        if attr.name.ns != ns!() {
            continue;
        }

        // A `font` element's `face` sets `font-family` to the attribute's value, and
        // its `size` maps to a font size keyword.
        // https://html.spec.whatwg.org/multipage/rendering.html#phrasing-content-3
        // WAFTMAIL: legacy attributes WebKit maps and real-world mail depends on.
        if elem.name.ns == ns!(html) {
            match (&**tag, &**name) {
                // `font color` and `body text` set the text colour.
                ("font", "color") | ("body", "text") => {
                    if let Some(color) = legacy_color(value) {
                        hints.push(PropertyDeclaration::Color(
                            style::values::specified::ColorPropertyValue(color),
                        ));
                    }
                }
                // `background` is an image URL on the page and the table parts.
                (
                    "body" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th",
                    "background",
                ) => {
                    if let Some(url) = css_url(value) {
                        hints.extend(parse_declarations("background-image", &url));
                    }
                }
                // A table's `border` is its border width (an empty or invalid value is 1),
                // drawn `outset`, or `solid` when `bordercolor` is given; a non-empty
                // `bordercolor` alone still gives a solid border, as in WebKit.
                ("table", "border") => {
                    let width = table_border_width(elem);
                    hints.extend(parse_declarations("border-width", &format!("{width}px")));
                }
                // WAFTMAIL: a known `frame` gives the table a thin border, solid on the
                // sides it names and hidden on the others. Like `border`, it sets the
                // width, so whichever of the two comes later wins (as in WebKit, which
                // maps attributes in order): `border="3" frame="box"` is 1px wide,
                // `frame="box" border="3"` 3px.
                ("table", "frame") => {
                    if let Some(sides) = table_frame_sides(value) {
                        // Use a CSS length so frame borders participate in document zoom.
                        hints.extend(parse_declarations("border-width", "1px"));
                        let names = ["top", "right", "bottom", "left"];
                        for (name, on) in names.into_iter().zip(sides) {
                            let style = if on { "solid" } else { "hidden" };
                            hints.extend(parse_declarations(&format!("border-{name}-style"), style));
                        }
                    }
                }
                // WAFTMAIL: a known `rules` collapses the table's borders
                ("table", "rules") => {
                    if table_rules(elem).is_some() {
                        hints.extend(parse_declarations("border-collapse", "collapse"));
                    }
                }
                ("table", "bordercolor") => {
                    if let Some(color) = legacy_color(value) {
                        for declaration in parse_declarations("border-color", "currentcolor") {
                            let id = declaration.id().as_longhand();
                            hints.push(match id {
                                Some(style::properties::LonghandId::BorderTopColor) => {
                                    PropertyDeclaration::BorderTopColor(color.clone())
                                }
                                Some(style::properties::LonghandId::BorderRightColor) => {
                                    PropertyDeclaration::BorderRightColor(color.clone())
                                }
                                Some(style::properties::LonghandId::BorderBottomColor) => {
                                    PropertyDeclaration::BorderBottomColor(color.clone())
                                }
                                _ => PropertyDeclaration::BorderLeftColor(color.clone()),
                            });
                        }
                    }
                }
                // List marker types.
                ("ol", "type") => {
                    let style = match value {
                        "1" => Some("decimal"),
                        "a" => Some("lower-alpha"),
                        "A" => Some("upper-alpha"),
                        "i" => Some("lower-roman"),
                        "I" => Some("upper-roman"),
                        _ => None,
                    };
                    if let Some(style) = style {
                        hints.extend(parse_declarations("list-style-type", style));
                    }
                }
                ("ul" | "li", "type") => {
                    let lower = value.trim().to_ascii_lowercase();
                    let style = match lower.as_str() {
                        "disc" | "circle" | "square" | "none" => Some(lower.as_str()),
                        "1" => Some("decimal"),
                        _ => None,
                    };
                    if let Some(style) = style {
                        hints.extend(parse_declarations("list-style-type", style));
                    }
                }
                _ => {}
            }
        }

        if *tag == local_name!("font") && elem.name.ns == ns!(html) {
            if *name == local_name!("face")
                && let Some(family) = parse_font_face_attr(value)
            {
                hints.push(family);
            } else if *name == local_name!("size")
                && let Some(size) = parse_legacy_font_size(value)
            {
                hints.push(PropertyDeclaration::FontSize(
                    style::values::specified::FontSize::from_html_size(size),
                ));
            }
        }

        // WAFTMAIL: `align` means different things per element, as in WebKit: tables
        // float or centre themselves, images float or set vertical-align, rules set their
        // margins, and everything else aligns its text.
        if *name == local_name!("align") && elem.name.ns == ns!(html) {
            use style::values::specified::TextAlign;
            let lower = value.trim().to_ascii_lowercase();
            if *tag == local_name!("table") {
                match lower.as_str() {
                    "center" => {
                        hints.extend(parse_declarations("margin-left", "auto"));
                        hints.extend(parse_declarations("margin-right", "auto"));
                    }
                    "left" | "right" => hints.extend(parse_declarations("float", &lower)),
                    _ => {}
                }
            } else if is_image_input
                || matches_tag!(tag, "img" | "object" | "embed" | "iframe")
            {
                let (float, vertical) = match lower.as_str() {
                    "absmiddle" | "abscenter" | "center" | "middle" => (None, Some("middle")),
                    "absbottom" => (None, Some("bottom")),
                    "left" => (Some("left"), Some("top")),
                    "right" => (Some("right"), Some("top")),
                    "top" => (None, Some("top")),
                    "bottom" | "baseline" => (None, Some("baseline")),
                    "texttop" => (None, Some("text-top")),
                    _ => (None, None),
                };
                if let Some(float) = float {
                    hints.extend(parse_declarations("float", float));
                }
                if let Some(vertical) = vertical {
                    hints.extend(parse_declarations("vertical-align", vertical));
                }
            } else if *tag == local_name!("caption") {
                // A caption's `align` sets `caption-side` (WebKit's
                // `HTMLTableCaptionElement::collectPresentationalHintsForAttribute`), and
                // never its text alignment: WebKit lays out any side but the bottom on top
                if matches!(lower.as_str(), "top" | "bottom") {
                    hints.extend(parse_declarations("caption-side", &lower));
                }
            } else if *tag == local_name!("hr") {
                let (left, right) = match lower.as_str() {
                    "left" => ("0", "auto"),
                    "right" => ("auto", "0"),
                    _ => ("auto", "auto"),
                };
                hints.extend(parse_declarations("margin-left", left));
                hints.extend(parse_declarations("margin-right", right));
            } else {
                let keyword = match lower.as_str() {
                    "left" => Some(StyloTextAlign::MozLeft),
                    "right" => Some(StyloTextAlign::MozRight),
                    "center" | "middle" => Some(StyloTextAlign::MozCenter),
                    "justify" => Some(StyloTextAlign::Justify),
                    _ => None,
                };
                if let Some(keyword) = keyword {
                    hints.push(PropertyDeclaration::TextAlign(TextAlign::Keyword(keyword)));
                }
            }
        }

        // `valign` on HTML table row groups, rows and cells maps to
        // `vertical-align`, matched ASCII case-insensitively. `vertical-align`
        // is a shorthand in Stylo, so push the three longhands each keyword
        // expands to (as `shorthands::vertical_align::parse_value` does).
        // https://html.spec.whatwg.org/multipage/rendering.html#tables-2
        if *name == local_name!("valign")
            && elem.name.ns == ns!(html)
            && matches_tag!(tag, "thead" | "tbody" | "tfoot" | "tr" | "td" | "th")
        {
            use style::values::generics::box_::BaselineShiftKeyword;
            use style::values::specified::{AlignmentBaseline, BaselineShift, BaselineSource};
            let longhands = if value.eq_ignore_ascii_case("top") {
                Some((
                    AlignmentBaseline::Baseline,
                    BaselineShift::Keyword(BaselineShiftKeyword::Top),
                ))
            } else if value.eq_ignore_ascii_case("middle") {
                Some((AlignmentBaseline::Middle, BaselineShift::zero()))
            } else if value.eq_ignore_ascii_case("bottom") {
                Some((
                    AlignmentBaseline::Baseline,
                    BaselineShift::Keyword(BaselineShiftKeyword::Bottom),
                ))
            } else if value.eq_ignore_ascii_case("baseline") {
                Some((AlignmentBaseline::Baseline, BaselineShift::zero()))
            } else {
                None
            };

            if let Some((alignment_baseline, baseline_shift)) = longhands {
                hints.push(PropertyDeclaration::BaselineSource(BaselineSource::Auto));
                hints.push(PropertyDeclaration::AlignmentBaseline(alignment_baseline));
                hints.push(PropertyDeclaration::BaselineShift(baseline_shift));
            }
        }

        // The width/height attributes on these elements map to the
        // corresponding dimension properties (percentages allowed):
        // https://html.spec.whatwg.org/multipage/rendering.html#dimRendering
        // https://html.spec.whatwg.org/multipage/rendering.html#attributes-for-embedded-content-and-images
        let is_width = *name == local_name!("width");
        let is_height = *name == local_name!("height");
        // The elements whose width/height attributes map to the dimension
        // properties. `input` only joins them as type=image, which is the
        // one replaced input type.
        let is_embedded = is_image_input
            || matches_tag!(
                tag,
                "iframe" | "embed" | "video" | "object" | "img" | "marquee"
            );
        let maps_to_dimension = if is_width {
            is_embedded
                || matches_tag!(
                    tag,
                    "table" | "col" | "colgroup" | "tr" | "td" | "th" | "hr"
                )
        } else if is_height {
            is_embedded
                || matches_tag!(
                    tag,
                    "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
                )
        } else {
            false
        };
        if maps_to_dimension {
            // Three of these use the "(ignoring zero)" variant of the
            // mapping, where a zero is dropped instead of honoured:
            // `table width`, and `td`/`th` in both axes.
            let is_cell = matches_tag!(tag, "td" | "th");
            let ignoring_zero = is_cell || (is_width && *tag == local_name!("table"));
            if let Some(length) = parse_size_attr(value, ignoring_zero) {
                hints.push(if is_width {
                    PropertyDeclaration::Width(size(length))
                } else {
                    PropertyDeclaration::Height(size(length))
                });
            }
        }

        // hspace/vspace map to the horizontal and vertical margins as
        // dimension properties. This is a *smaller* set than the one that
        // takes width/height: `iframe` and `video` take width and height
        // but not hspace/vspace, and html/rendering/unmapped-attributes
        // checks exactly that -- browsers have got it wrong before.
        let takes_spacing =
            is_image_input || matches_tag!(tag, "embed" | "img" | "object" | "marquee");
        if takes_spacing
            && matches_tag!(name, "hspace" | "vspace")
            && let Some(length) = parse_size_attr(value, false)
        {
            let margin = Margin::LengthPercentage(length);
            if *name == local_name!("hspace") {
                hints.extend(apply_to_all!(margin => MarginLeft, MarginRight));
            } else {
                hints.extend(apply_to_all!(margin => MarginTop, MarginBottom));
            }
        }

        // `hr`'s `color` maps to `color` as a legacy colour value, and its
        // `size` to the height. The solid border style that `color` and
        // `noshade` also ask for is a UA rule in default.css.
        // https://html.spec.whatwg.org/multipage/rendering.html#the-hr-element-2
        // WAFTMAIL: `size` as WebKit's `HTMLHRElement` maps it, measured against WebKit:
        // the height is the size less the 1px borders, with `color` or `noshade` too (the
        // spec's halved border widths rounded `size="3"` down to two 1px borders), and a
        // size of 1 or less, or one that doesn't parse, drops the bottom border.
        if *tag == local_name!("hr") {
            if *name == local_name!("color") {
                use style::values::specified::ColorPropertyValue;
                if let Some(color) = legacy_color(value) {
                    hints.push(PropertyDeclaration::Color(ColorPropertyValue(color)));
                }
            }
            if *name == local_name!("size") {
                let hr_size = parse_pixels(value).unwrap_or(0);
                if hr_size <= 1 {
                    hints.push(PropertyDeclaration::BorderBottomWidth(
                        BorderSideWidth::from_px(0.0),
                    ));
                } else {
                    hints.push(PropertyDeclaration::Height(size(px((hr_size - 2) as f32))));
                }
            }
        }

        // https://svgwg.org/svg2-draft/geometry.html#Sizing
        // The `width` and `height` attributes on an `<svg>` element are
        // presentation attributes that map to the CSS `width`/`height`
        // properties, so e.g. `width="1em"` must resolve against the
        // element's font-size like any other CSS length.
        let is_svg_root_size = *tag == local_name!("svg")
            && (*name == local_name!("width") || *name == local_name!("height"));
        if is_svg_root_size {
            if let Some(length) = parse_svg_size_attr(value) {
                hints.push(if *name == local_name!("width") {
                    PropertyDeclaration::Width(size(length))
                } else {
                    PropertyDeclaration::Height(size(length))
                });
            }
        }

        // usvg paints the outermost `<svg>`'s `transform`, `opacity`, `filter`,
        // `clip-path` and `mask` attributes itself, so mapping them onto its
        // CSS box as well would apply them twice. Its `transform` is still
        // mapped below, for the box: the serialized source drops it.
        #[cfg(feature = "svg")]
        if let Some(url_data) = &svg_url_data
            && !is_svg_root_size
            && !(is_outermost_svg
                && matches!(
                    name.as_ref(),
                    "transform" | "opacity" | "filter" | "clip-path" | "mask"
                ))
        {
            super::svg_attrs::svg_presentation_hint(tag, name, value, url_data, &mut svg_hint);
            hints.extend(svg_hint.drain().declarations);
        }

        #[cfg(feature = "svg")]
        if is_outermost_svg
            && *name == local_name!("transform")
            && let Some(transform) = parse_svg_transform_attr(value)
        {
            hints.push(transform);
        }

        // The `border` attribute maps to the four border widths as a
        // pixel length, plus the four border styles as `solid` -- width
        // alone would compute back to zero against the default
        // border-style of `none`. It is only these three elements:
        // `embed`, `iframe`, `marquee` and non-image `input` all have a
        // `border` attribute that must stay unmapped.
        if *name == local_name!("border")
            && (is_image_input || matches_tag!(tag, "img" | "object"))
            && let Some(width) = parse_pixels(value)
        {
            use style::values::specified::BorderStyle;
            hints.extend(apply_to_all!(BorderSideWidth::from_px(width as f32) =>
                BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth,
            ));
            hints.extend(apply_to_all!(BorderStyle::Solid =>
                BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle,
            ));
        }

        // `body` carries four legacy margin attributes, as pixel lengths:
        // marginwidth and marginheight set both sides of an axis, and
        // leftmargin and topmargin set one side each.
        //
        // There is deliberately no `rightmargin` or `bottommargin`. They
        // look like the obvious counterparts to the two that exist, but
        // the spec does not define them and browsers ignore them in both
        // standards and quirks mode -- body-margin-3a/3b assert exactly
        // that.
        if *tag == local_name!("body") {
            // Matched as strings: these are not in the static atom set,
            // so `local_name!` will not compile for them.
            let margin =
                || parse_pixels(value).map(|margin| Margin::LengthPercentage(px(margin as f32)));
            match &**name {
                "marginwidth" => {
                    if let Some(margin) = margin() {
                        hints.extend(apply_to_all!(margin => MarginLeft, MarginRight));
                    }
                }
                "marginheight" => {
                    if let Some(margin) = margin() {
                        hints.extend(apply_to_all!(margin => MarginTop, MarginBottom));
                    }
                }
                "leftmargin" => {
                    if let Some(margin) = margin() {
                        hints.push(PropertyDeclaration::MarginLeft(margin));
                    }
                }
                "topmargin" => {
                    if let Some(margin) = margin() {
                        hints.push(PropertyDeclaration::MarginTop(margin));
                    }
                }
                _ => {}
            }
        }

        // https://html.spec.whatwg.org/multipage/rendering.html#tables-2
        if *name == local_name!("cellspacing")
            && *tag == local_name!("table")
            && let Some(spacing) = parse_pixels(value)
        {
            use style::values::specified::{BorderSpacing, NonNegativeLength};
            let spacing = NonNegativeLength::from_px(spacing as f32);
            hints.push(PropertyDeclaration::BorderSpacing(BorderSpacing::new(
                spacing.clone(),
                spacing,
            )));
        }

        // WAFTMAIL: legacy colour parsing (named colours, hex without `#`), as WebKit, and
        // only on the elements WebKit maps `bgcolor` for (`HTMLBodyElement`,
        // `HTMLTableElement`, `HTMLTablePartElement`, `HTMLMarqueeElement`): a `<div>` or
        // `<ul>` with `bgcolor` keeps a transparent background.
        if *name == local_name!("bgcolor")
            && matches!(
                &*elem.name.local,
                "body" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" | "col"
                    | "colgroup" | "marquee"
            )
        {
            if let Some(color) = legacy_color(value) {
                hints.push(PropertyDeclaration::BackgroundColor(color));
            }
        }

        if *name == local_name!("hidden") {
            use style::values::specified::Display;
            hints.push(PropertyDeclaration::Display(Display::None));
        }
    }

    if let Some(lang) = lang {
        hints.push(PropertyDeclaration::XLang(XLang(Atom::from(lang))));
    }

    let wrap = |block: PropertyDeclarationBlock| {
        (!block.is_empty()).then(|| ServoArc::new(node.guard().wrap(block)))
    };

    // A table's `cellpadding` attribute maps to the padding of its cells (not
    // those of nested tables), as a pixel length.
    // https://html.spec.whatwg.org/multipage/rendering.html#tables-2
    let cell_padding = (*tag == local_name!("table"))
        .then(|| elem.attr(local_name!("cellpadding")))
        .flatten()
        .and_then(parse_pixels)
        .and_then(|padding| {
            let mut block = Hints(PropertyDeclarationBlock::new());
            block.extend(apply_to_all!(NonNegative(px(padding as f32)) =>
                PaddingTop, PaddingRight, PaddingBottom, PaddingLeft,
            ));
            wrap(block.0)
        });

    // WAFTMAIL: the border style a table's attributes give it, and the borders they give
    // its cells and row groups, as WebKit's `HTMLTableElement` does
    // (`additionalPresentationalHintStyle`, `cellBorders`, `additionalGroupStyle`),
    // measured against WebKit on this machine:
    // * A known `frame` styles the table's border itself (above), so nothing more.
    //   Otherwise a non-zero `border` draws it `outset`; a known `rules` alone hides it,
    //   so that it wins over the cells' borders at the table's edges.
    // * `bordercolor` only colours the borders: alone it draws none, and with `border`
    //   the table is still `outset` and the cells `inset`.
    // * A known `rules` decides the cells' borders (`all` on every side, `rows` above and
    //   below, `cols` left and right, `groups` and `none` none); without one, a non-zero
    //   `border` gives every cell a 1px `inset` border, `frame` or not.
    let mut cell_border = None;
    let mut row_group_border = None;
    if *tag == local_name!("table") {
        let width = table_border_width(elem);
        let rules = table_rules(elem);
        let has_frame = elem
            .attr(local_name!("frame"))
            .and_then(table_frame_sides)
            .is_some();
        if !has_frame {
            if width > 0 {
                hints.extend(parse_declarations("border-style", "outset"));
            } else if rules.is_some() {
                hints.extend(parse_declarations("border-style", "hidden"));
            }
        }

        let cell_sides: Option<(&[&str], &str)> = match rules {
            Some(TableRules::All) => Some((&["top", "right", "bottom", "left"], "solid")),
            Some(TableRules::Rows) => Some((&["top", "bottom"], "solid")),
            Some(TableRules::Cols) => Some((&["left", "right"], "solid")),
            Some(TableRules::None | TableRules::Groups) => None,
            None if width > 0 => Some((&["top", "right", "bottom", "left"], "inset")),
            None => None,
        };
        if let Some((sides, style)) = cell_sides {
            let mut block = Hints(PropertyDeclarationBlock::new());
            for side in sides {
                block.extend(parse_declarations(&format!("border-{side}-width"), "1px"));
                block.extend(parse_declarations(&format!("border-{side}-style"), style));
            }
            block.extend(parse_declarations("border-color", "inherit"));
            cell_border = wrap(block.0);
        }

        if rules == Some(TableRules::Groups) {
            let mut block = Hints(PropertyDeclarationBlock::new());
            for side in ["top", "bottom"] {
                block.extend(parse_declarations(&format!("border-{side}-width"), "thin"));
                block.extend(parse_declarations(&format!("border-{side}-style"), "solid"));
            }
            row_group_border = wrap(block.0);
        }
    }

    PresentationalHints {
        own: wrap(hints.0),
        cell_padding,
        cell_border,
        row_group_border,
    }
}
