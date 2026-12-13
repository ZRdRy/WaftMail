//! Inline `style` handling as a browser's CSSOM does it, for the few properties the compose
//! schema reads (`element.style.getPropertyValue`) or writes (`element.style.cssText`).

/// A parsed `style` attribute: valid declarations only, with the cascade inside one block
/// applied (the last declaration wins unless an earlier one is `!important`).
#[derive(Debug, Default, Clone)]
pub struct StyleDecl {
    decls: Vec<(String, String, bool)>,
}

impl StyleDecl {
    pub fn parse(style: &str) -> StyleDecl {
        let mut out = StyleDecl::default();
        for raw in split_declarations(style) {
            let Some(colon) = raw.find(':') else { continue };
            let name = raw[..colon].trim();
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                continue;
            }
            let name = name.to_ascii_lowercase();
            let mut value = raw[colon + 1..].trim().to_string();
            let mut important = false;
            if let Some(stripped) = strip_important(&value) {
                value = stripped;
                important = true;
            }
            if value.is_empty() {
                continue;
            }
            if name == "font" {
                if let Some((style, weight)) = parse_font_shorthand(&value) {
                    out.set("font-style", style, important);
                    out.set("font-weight", weight, important);
                }
                continue;
            }
            if let Some(v) = normalize_property(&name, &value) {
                out.set(&name, v, important);
            }
        }
        out
    }

    fn set(&mut self, name: &str, value: String, important: bool) {
        if let Some(existing) = self.decls.iter_mut().find(|(n, _, _)| n == name) {
            if existing.2 && !important {
                return;
            }
            existing.1 = value;
            existing.2 = important;
        } else {
            self.decls.push((name.to_string(), value, important));
        }
    }

    /// `style.getPropertyValue(name)` ("" when unset).
    pub fn get(&self, name: &str) -> &str {
        self.decls.iter().find(|(n, _, _)| n == name).map(|(_, v, _)| v.as_str()).unwrap_or("")
    }

    pub fn is_empty(&self) -> bool {
        self.decls.is_empty()
    }
}

fn strip_important(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let trimmed = lower.trim_end();
    if !trimmed.ends_with("important") {
        return None;
    }
    let before = trimmed[..trimmed.len() - "important".len()].trim_end();
    if !before.ends_with('!') {
        return None;
    }
    let cut = before.len() - 1;
    Some(value[..cut].trim().to_string())
}

/// Splits a declaration list at top-level semicolons (outside strings and parentheses),
/// dropping comments.
fn split_declarations(style: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut chars = style.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            cur.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut prev = ' ';
                for n in chars.by_ref() {
                    if prev == '*' && n == '/' {
                        break;
                    }
                    prev = n;
                }
            }
            '"' | '\'' => {
                quote = Some(c);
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
            ';' if depth <= 0 => {
                out.push(std::mem::take(&mut cur));
                depth = 0;
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

const GLOBAL_KEYWORDS: [&str; 5] = ["inherit", "initial", "unset", "revert", "revert-layer"];

fn global_keyword(v: &str) -> Option<String> {
    let l = v.to_ascii_lowercase();
    GLOBAL_KEYWORDS.contains(&l.as_str()).then_some(l)
}

fn normalize_property(name: &str, value: &str) -> Option<String> {
    if let Some(g) = global_keyword(value) {
        return Some(g);
    }
    match name {
        "color" => normalize_color(value),
        "text-align" => {
            let l = value.to_ascii_lowercase();
            const OK: [&str; 13] = [
                "left", "right", "center", "justify", "start", "end", "match-parent", "justify-all",
                "-webkit-left", "-webkit-right", "-webkit-center", "-webkit-match-parent", "-internal-center",
            ];
            OK.contains(&l.as_str()).then_some(l)
        }
        "font-weight" => normalize_font_weight(value),
        "font-style" => normalize_font_style(value),
        "text-decoration" => normalize_text_decoration(value),
        "white-space" => {
            let l = value.to_ascii_lowercase();
            const OK: [&str; 6] = ["normal", "pre", "nowrap", "pre-wrap", "pre-line", "break-spaces"];
            OK.contains(&l.as_str()).then_some(l)
        }
        // Properties the schema never reads are kept as given; only their presence matters.
        _ => Some(value.to_string()),
    }
}

fn normalize_font_weight(value: &str) -> Option<String> {
    let l = value.to_ascii_lowercase();
    if ["normal", "bold", "bolder", "lighter"].contains(&l.as_str()) {
        return Some(l);
    }
    let n = parse_css_number(&l)?;
    if (1.0..=1000.0).contains(&n) {
        Some(format_css_number(n))
    } else {
        None
    }
}

fn normalize_font_style(value: &str) -> Option<String> {
    let l = value.to_ascii_lowercase();
    if l == "normal" || l == "italic" || l == "oblique" {
        return Some(l);
    }
    if let Some(rest) = l.strip_prefix("oblique") {
        let rest = rest.trim();
        if rest.ends_with("deg") && parse_css_number(&rest[..rest.len() - 3]).is_some() {
            return Some(format!("oblique {rest}"));
        }
    }
    None
}

fn normalize_text_decoration(value: &str) -> Option<String> {
    let l = value.to_ascii_lowercase();
    let mut tokens = Vec::new();
    for tok in split_tokens(&l) {
        let known = [
            "none", "underline", "overline", "line-through", "blink", "solid", "double", "dotted", "dashed", "wavy",
            "auto", "from-font", "spelling-error", "grammar-error",
        ];
        if known.contains(&tok.as_str()) || normalize_color(&tok).is_some() || is_length(&tok) {
            tokens.push(tok);
        } else {
            return None;
        }
    }
    if tokens.is_empty() {
        return None;
    }
    Some(tokens.join(" "))
}

fn is_length(tok: &str) -> bool {
    let units = ["px", "em", "rem", "pt", "%", "ex", "ch", "vh", "vw", "cm", "mm", "in", "pc"];
    if tok == "0" {
        return true;
    }
    units.iter().any(|u| tok.strip_suffix(u).is_some_and(|n| parse_css_number(n).is_some()))
}

/// Splits on whitespace outside parentheses.
fn split_tokens(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    for c in v.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c)
            }
            ')' => {
                depth -= 1;
                cur.push(c)
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The `font` shorthand: returns (font-style, font-weight) when the shorthand is valid.
fn parse_font_shorthand(value: &str) -> Option<(String, String)> {
    let l = value.to_ascii_lowercase();
    let tokens = split_tokens(&l);
    let mut style = "normal".to_string();
    let mut weight = "normal".to_string();
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i].as_str();
        if t == "italic" || t == "oblique" {
            style = t.to_string();
        } else if ["bold", "bolder", "lighter"].contains(&t) {
            weight = t.to_string();
        } else if t == "normal" || t == "small-caps" || t.ends_with("condensed") || t.ends_with("expanded") {
        } else if let Some(w) = parse_css_number(t).filter(|n| (1.0..=1000.0).contains(n)) {
            weight = format_css_number(w);
        } else {
            break;
        }
        i += 1;
    }
    // A size (optionally `/line-height`) and a family must follow.
    let size_tok = tokens.get(i)?;
    let size = size_tok.split('/').next().unwrap_or("");
    let size_ok = is_length(size)
        || ["xx-small", "x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large", "larger", "smaller"]
            .contains(&size);
    if (!size_ok || i + 1 >= tokens.len() && !size_tok.contains('/')) && tokens.len() <= i + 1 {
        return None;
    }
    if !size_ok {
        return None;
    }
    Some((style, weight))
}

pub fn parse_css_number(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let ok = s.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '+' || c == '-' || c == 'e' || c == 'E');
    if !ok {
        return None;
    }
    s.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn format_css_number(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        let s = format!("{:.6}", n);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

// ---------------------------------------------------------------------------------------------
// Colors

/// The value `element.style.color` reports for a declared `color`, or `None` if the browser
/// would drop the declaration.
pub fn normalize_color(value: &str) -> Option<String> {
    let v = value.trim();
    let l = v.to_ascii_lowercase();
    if let Some(g) = global_keyword(&l) {
        return Some(g);
    }
    if l == "transparent" || l == "currentcolor" {
        return Some(l);
    }
    if NAMED_COLORS.contains(&l.as_str()) || SYSTEM_COLORS.contains(&l.as_str()) {
        return Some(l);
    }
    if let Some(hex) = l.strip_prefix('#') {
        return parse_hex(hex).map(serialize_rgba);
    }
    if let Some(open) = l.find('(') {
        if !l.ends_with(')') {
            return None;
        }
        let func = &l[..open];
        let args = &l[open + 1..l.len() - 1];
        return match func {
            "rgb" | "rgba" => parse_rgb_args(args).map(serialize_rgba),
            "hsl" | "hsla" => parse_hsl_args(args).map(serialize_rgba),
            _ => None,
        };
    }
    None
}

type Rgba = (u8, u8, u8, f64);

fn parse_hex(hex: &str) -> Option<Rgba> {
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let d = |c: char| c.to_digit(16).unwrap() as u8;
    let cs: Vec<char> = hex.chars().collect();
    match cs.len() {
        3 | 4 => {
            let r = d(cs[0]) * 17;
            let g = d(cs[1]) * 17;
            let b = d(cs[2]) * 17;
            let a = if cs.len() == 4 { (d(cs[3]) * 17) as f64 / 255.0 } else { 1.0 };
            Some((r, g, b, a))
        }
        6 | 8 => {
            let byte = |i: usize| d(cs[i]) * 16 + d(cs[i + 1]);
            let a = if cs.len() == 8 { byte(6) as f64 / 255.0 } else { 1.0 };
            Some((byte(0), byte(2), byte(4), a))
        }
        _ => None,
    }
}

/// Arguments of rgb()/hsl(): either legacy comma syntax or the space syntax with `/ alpha`.
fn split_color_args(args: &str) -> Option<(Vec<String>, Option<String>)> {
    if args.contains(',') {
        let parts: Vec<String> = args.split(',').map(|s| s.trim().to_string()).collect();
        if parts.iter().any(|p| p.is_empty()) {
            return None;
        }
        match parts.len() {
            3 => Some((parts, None)),
            4 => {
                let mut p = parts;
                let a = p.pop();
                Some((p, a))
            }
            _ => None,
        }
    } else {
        let (main, alpha) = match args.split_once('/') {
            Some((m, a)) => (m, Some(a.trim().to_string())),
            None => (args, None),
        };
        let parts: Vec<String> = main.split_whitespace().map(|s| s.to_string()).collect();
        if parts.len() != 3 {
            return None;
        }
        Some((parts, alpha))
    }
}

fn parse_alpha(a: Option<String>) -> Option<f64> {
    match a {
        None => Some(1.0),
        Some(a) => {
            if let Some(p) = a.strip_suffix('%') {
                Some((parse_css_number(p)? / 100.0).clamp(0.0, 1.0))
            } else {
                Some(parse_css_number(&a)?.clamp(0.0, 1.0))
            }
        }
    }
}

fn parse_rgb_args(args: &str) -> Option<Rgba> {
    let (parts, alpha) = split_color_args(args)?;
    let pct = parts.iter().filter(|p| p.ends_with('%')).count();
    if pct != 0 && pct != 3 {
        return None;
    }
    let mut ch = [0u8; 3];
    for (i, p) in parts.iter().enumerate() {
        let v = if let Some(n) = p.strip_suffix('%') {
            parse_css_number(n)? * 2.55
        } else {
            parse_css_number(p)?
        };
        ch[i] = v.round().clamp(0.0, 255.0) as u8;
    }
    Some((ch[0], ch[1], ch[2], parse_alpha(alpha)?))
}

fn parse_hsl_args(args: &str) -> Option<Rgba> {
    let (parts, alpha) = split_color_args(args)?;
    let h = parts[0].strip_suffix("deg").unwrap_or(&parts[0]);
    let h = parse_css_number(h)?;
    let s = parse_css_number(parts[1].strip_suffix('%')?)?.clamp(0.0, 100.0) / 100.0;
    let l = parse_css_number(parts[2].strip_suffix('%')?)?.clamp(0.0, 100.0) / 100.0;
    let h = ((h % 360.0) + 360.0) % 360.0 / 360.0;
    let t2 = if l <= 0.5 { l * (s + 1.0) } else { l + s - l * s };
    let t1 = l * 2.0 - t2;
    let hue = |mut h: f64| {
        if h < 0.0 {
            h += 1.0;
        }
        if h > 1.0 {
            h -= 1.0;
        }
        if h * 6.0 < 1.0 {
            t1 + (t2 - t1) * h * 6.0
        } else if h * 2.0 < 1.0 {
            t2
        } else if h * 3.0 < 2.0 {
            t1 + (t2 - t1) * (2.0 / 3.0 - h) * 6.0
        } else {
            t1
        }
    };
    let to = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    Some((to(hue(h + 1.0 / 3.0)), to(hue(h)), to(hue(h - 1.0 / 3.0)), parse_alpha(alpha)?))
}

fn serialize_rgba((r, g, b, a): Rgba) -> String {
    // Legacy colours keep an 8-bit alpha; it is written with the fewest decimals that map back
    // to the same byte.
    let byte = (a * 255.0).round() as u32;
    if byte >= 255 {
        return format!("rgb({r}, {g}, {b})");
    }
    let alpha = byte as f64 / 255.0;
    let two = (alpha * 100.0).round() / 100.0;
    let text = if ((two * 255.0).round() as u32) == byte {
        format_css_number(two)
    } else {
        format_css_number((alpha * 1000.0).round() / 1000.0)
    };
    format!("rgba({r}, {g}, {b}, {text})")
}

/// `element.style.cssText = "color: X"` read back through `getAttribute('style')`.
pub fn serialize_color_style(raw: &str) -> String {
    let v = raw.trim();
    let (value, important) = match strip_important(v) {
        Some(s) => (s, true),
        None => (v.to_string(), false),
    };
    match normalize_color(&value) {
        Some(c) => format!("color: {c}{};", if important { " !important" } else { "" }),
        None => String::new(),
    }
}

/// `element.style.cssText = "text-align: X"` read back.
pub fn serialize_text_align_style(value: &str) -> String {
    match normalize_property("text-align", value) {
        Some(v) => format!("text-align: {v};"),
        None => String::new(),
    }
}

const SYSTEM_COLORS: [&str; 19] = [
    "canvas", "canvastext", "linktext", "visitedtext", "activetext", "buttonface", "buttontext", "buttonborder",
    "field", "fieldtext", "highlight", "highlighttext", "selecteditem", "selecteditemtext", "mark", "marktext",
    "graytext", "accentcolor", "accentcolortext",
];

const NAMED_COLORS: [&str; 148] = [
    "aliceblue", "antiquewhite", "aqua", "aquamarine", "azure", "beige", "bisque", "black", "blanchedalmond", "blue",
    "blueviolet", "brown", "burlywood", "cadetblue", "chartreuse", "chocolate", "coral", "cornflowerblue", "cornsilk",
    "crimson", "cyan", "darkblue", "darkcyan", "darkgoldenrod", "darkgray", "darkgreen", "darkgrey", "darkkhaki",
    "darkmagenta", "darkolivegreen", "darkorange", "darkorchid", "darkred", "darksalmon", "darkseagreen",
    "darkslateblue", "darkslategray", "darkslategrey", "darkturquoise", "darkviolet", "deeppink", "deepskyblue",
    "dimgray", "dimgrey", "dodgerblue", "firebrick", "floralwhite", "forestgreen", "fuchsia", "gainsboro",
    "ghostwhite", "gold", "goldenrod", "gray", "green", "greenyellow", "grey", "honeydew", "hotpink", "indianred",
    "indigo", "ivory", "khaki", "lavender", "lavenderblush", "lawngreen", "lemonchiffon", "lightblue", "lightcoral",
    "lightcyan", "lightgoldenrodyellow", "lightgray", "lightgreen", "lightgrey", "lightpink", "lightsalmon",
    "lightseagreen", "lightskyblue", "lightslategray", "lightslategrey", "lightsteelblue", "lightyellow", "lime",
    "limegreen", "linen", "magenta", "maroon", "mediumaquamarine", "mediumblue", "mediumorchid", "mediumpurple",
    "mediumseagreen", "mediumslateblue", "mediumspringgreen", "mediumturquoise", "mediumvioletred", "midnightblue",
    "mintcream", "mistyrose", "moccasin", "navajowhite", "navy", "oldlace", "olive", "olivedrab", "orange",
    "orangered", "orchid", "palegoldenrod", "palegreen", "paleturquoise", "palevioletred", "papayawhip",
    "peachpuff", "peru", "pink", "plum", "powderblue", "purple", "rebeccapurple", "red", "rosybrown", "royalblue",
    "saddlebrown", "salmon", "sandybrown", "seagreen", "seashell", "sienna", "silver", "skyblue", "slateblue",
    "slategray", "slategrey", "snow", "springgreen", "steelblue", "tan", "teal", "thistle", "tomato", "turquoise",
    "violet", "wheat", "white", "whitesmoke", "yellow", "yellowgreen",
];

/// Resolves a CSS colour (as stored in a textStyle mark) to RGBA for painting.
pub fn color_to_rgba(value: &str) -> Option<(u8, u8, u8, f32)> {
    let v = strip_important(value.trim()).unwrap_or_else(|| value.trim().to_string());
    let l = v.to_ascii_lowercase();
    if let Some(hex) = l.strip_prefix('#') {
        return parse_hex(hex).map(|(r, g, b, a)| (r, g, b, a as f32));
    }
    if let Some(open) = l.find('(') {
        let func = &l[..open];
        let args = l[open + 1..].trim_end_matches(')');
        let c = match func {
            "rgb" | "rgba" => parse_rgb_args(args),
            "hsl" | "hsla" => parse_hsl_args(args),
            _ => None,
        };
        return c.map(|(r, g, b, a)| (r, g, b, a as f32));
    }
    named_color_rgb(&l).map(|(r, g, b)| (r, g, b, 1.0))
}

fn named_color_rgb(name: &str) -> Option<(u8, u8, u8)> {
    // The colours people actually pick; others fall back to the text colour.
    Some(match name {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "orange" => (255, 165, 0),
        "purple" => (128, 0, 128),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "maroon" => (128, 0, 0),
        "navy" => (0, 0, 128),
        "teal" => (0, 128, 128),
        "olive" => (128, 128, 0),
        "lime" => (0, 255, 0),
        "aqua" | "cyan" => (0, 255, 255),
        "fuchsia" | "magenta" => (255, 0, 255),
        "brown" => (165, 42, 42),
        "pink" => (255, 192, 203),
        "darkred" => (139, 0, 0),
        "darkgreen" => (0, 100, 0),
        "darkblue" => (0, 0, 139),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "gold" => (255, 215, 0),
        "crimson" => (220, 20, 60),
        "tomato" => (255, 99, 71),
        "coral" => (255, 127, 80),
        "indigo" => (75, 0, 130),
        "violet" => (238, 130, 238),
        "royalblue" => (65, 105, 225),
        "steelblue" => (70, 130, 180),
        "dodgerblue" => (30, 144, 255),
        "forestgreen" => (34, 139, 34),
        "seagreen" => (46, 139, 87),
        "rebeccapurple" => (102, 51, 153),
        "dimgray" | "dimgrey" => (105, 105, 105),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_serialize_like_cssom() {
        assert_eq!(normalize_color("#F00").as_deref(), Some("rgb(255, 0, 0)"));
        assert_eq!(normalize_color("#ff000080").as_deref(), Some("rgba(255, 0, 0, 0.5)"));
        assert_eq!(normalize_color("RED").as_deref(), Some("red"));
        assert_eq!(normalize_color("hsl(120, 100%, 25%)").as_deref(), Some("rgb(0, 128, 0)"));
        assert_eq!(normalize_color("rgb(10 20 30 / 50%)").as_deref(), Some("rgba(10, 20, 30, 0.5)"));
        assert_eq!(normalize_color("notacolor"), None);
        assert_eq!(serialize_color_style("red !important"), "color: red !important;");
    }

    #[test]
    fn cascade_inside_one_style_attribute() {
        let s = StyleDecl::parse("text-align: center; text-align: foo; font-weight: 700");
        assert_eq!(s.get("text-align"), "center");
        assert_eq!(s.get("font-weight"), "700");
        let s = StyleDecl::parse("font-weight: bold !important; font-weight: normal");
        assert_eq!(s.get("font-weight"), "bold");
    }
}
