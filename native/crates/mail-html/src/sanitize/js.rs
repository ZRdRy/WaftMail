//! JavaScript string semantics the sanitizer depends on, where Rust's differ.

/// `WhiteSpace` and `LineTerminator` of ECMAScript: what `String.prototype.trim` strips and
/// what `\s` matches (unlike `char::is_whitespace`, it has U+FEFF and not U+0085).
pub(crate) fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}'
            | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// `String.prototype.trim`.
pub(crate) fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// `String.prototype.toLowerCase` (full Unicode mapping, final sigma included).
pub(crate) fn to_lower(s: &str) -> String {
    if s.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
        return s.to_owned();
    }
    s.to_lowercase()
}

/// Whether `s` starts with `prefix`, ASCII case-insensitively (a `/^prefix/i` test on an
/// ASCII prefix: non-Unicode JS regexps fold no other letters onto ASCII ones).
pub(crate) fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// The canonical form of a character under a non-Unicode `/i` JS RegExp: its upper case,
/// unless that is more than one character or maps a non-ASCII character onto ASCII.
fn canonicalize(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_uppercase();
    }
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) if !u.is_ascii() => u,
        _ => c,
    }
}

/// Whether `s` matches `^(alternatives)$` under the `/i` flag.
pub(crate) fn equals_any_ignore_case(s: &str, alternatives: &[&str]) -> bool {
    alternatives.iter().any(|alt| {
        s.chars().count() == alt.chars().count() && s.chars().zip(alt.chars()).all(|(a, b)| canonicalize(a) == canonicalize(b))
    })
}

/// `parseInt(s, 10) <= limit`, `None` when `parseInt` gives NaN.
pub(crate) fn parse_int_at_most(s: &str, limit: u64) -> Option<bool> {
    let s = s.trim_start_matches(is_space);
    let (negative, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let digits: &str = &digits[..digits.bytes().take_while(u8::is_ascii_digit).count()];
    if digits.is_empty() {
        return None;
    }
    if negative {
        return Some(true);
    }
    let significant = digits.trim_start_matches('0');
    if significant.len() > 18 {
        return Some(false);
    }
    Some(significant.parse::<u64>().unwrap_or(0) <= limit)
}

/// `parseFloat(s)`: the longest prefix (after leading white space) that is a decimal literal
/// or `Infinity`, NaN when there is none.
pub(crate) fn parse_float(s: &str) -> f64 {
    let s = s.trim_start_matches(is_space);
    let b = s.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i = 1;
    }
    if s[i..].starts_with("Infinity") {
        return if b.first() == Some(&b'-') { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - int_start;
    if i < b.len() && b[i] == b'.' {
        let frac_start = i + 1;
        let mut j = frac_start;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if digits > 0 || j > frac_start {
            digits += j - frac_start;
            i = j;
        }
    }
    if digits == 0 {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp_start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    let literal = &s[..i];
    // Rust reads "1." and ".5" too, and rounds correctly as JavaScript does.
    literal.parse::<f64>().unwrap_or(f64::NAN)
}

/// `Math.round`: halves round up (towards +∞).
pub(crate) fn round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    if x - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// `Math.min(a, b)`, NaN when either is.
pub(crate) fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// `Math.max(a, b)`, NaN when either is.
pub(crate) fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// `String(Number(x.toFixed(3)))` for `0 <= x < 1000`: three decimals, ties rounding up
/// (`toFixed` picks the larger of two equally near values), trailing zeros dropped.
pub(crate) fn fixed3(x: f64) -> String {
    // A tie at the third decimal is an exact multiple of 1/2000 that a double holds: j/16
    // with j odd. Rust's formatter rounds those to even, JavaScript up.
    let sixteenths = x * 16.0;
    let mut text = if sixteenths.fract() == 0.0 && (sixteenths as i64) % 2 == 1 {
        let thousandths = (x * 1000.0 + 0.5).floor();
        format!("{}.{:03}", (thousandths / 1000.0).floor() as i64, (thousandths as i64) % 1000)
    } else {
        format!("{x:.3}")
    };
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" {
        text = "0".to_owned();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_semantics() {
        assert_eq!(trim("\u{feff} a\u{a0}"), "a");
        assert_eq!(trim("\u{85}a"), "\u{85}a");
        assert!(equals_any_ignore_case("ENVOYÉ", &["envoyé"]));
        assert!(!equals_any_ignore_case("\u{17f}ubject", &["subject"]));
        assert!(!equals_any_ignore_case("\u{212a}", &["k"]));
        assert_eq!(parse_int_at_most(" 48px", 48), Some(true));
        assert_eq!(parse_int_at_most("49", 48), Some(false));
        assert_eq!(parse_int_at_most("-1", 48), Some(true));
        assert_eq!(parse_int_at_most("abc", 48), None);
        assert_eq!(parse_int_at_most("999999999999999999999999", 48), Some(false));
        assert_eq!(parse_int_at_most("0x10", 48), Some(true));
        assert_eq!(parse_int_at_most("\u{3000}20", 48), Some(true));
        assert_eq!(parse_float(" 50%"), 50.0);
        assert_eq!(parse_float(".5e1x"), 5.0);
        assert_eq!(parse_float("5.e"), 5.0);
        assert_eq!(parse_float("-Infinityx"), f64::NEG_INFINITY);
        assert!(parse_float(".").is_nan());
        assert!(parse_float("e5").is_nan());
        assert!(parse_float("").is_nan());
        assert_eq!(round(-0.5), 0.0);
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(0.49999999999999994), 0.0);
        assert_eq!(fixed3(0.0625), "0.063");
        assert_eq!(fixed3(0.1875), "0.188");
        assert_eq!(fixed3(0.14), "0.14");
        assert_eq!(fixed3(0.5), "0.5");
        assert_eq!(fixed3(36.0 / 255.0), "0.141");
        assert_eq!(fixed3(0.0), "0");
    }
}
