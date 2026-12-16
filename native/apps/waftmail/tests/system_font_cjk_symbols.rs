//! The interface's system font draws `[ ] · ‚ “ ” „`, ①–⑨ ⓪, ❶–❾ and ➊–➒ as WebKit does
//! (see "CJK symbols in the system UI font" under gpui_platform_apple in
//! vendor/WAFTMAIL-PATCHES.md). Made for Chinese or Japanese, the system UI font has no glyph
//! for them and CoreText falls back to the hidden CJK Symbols Fallback face ("·" is 0.48em
//! there). WebKit gets the UI font itself only at weights 400 and 700; at any other weight
//! its font is San Francisco at that weight, which has them ("·" is 0.32em at 500).
#![cfg(target_os = "macos")]

use gpui::{font, px, FontRun, FontWeight, PlatformTextSystem};
use gpui_platform_apple::AppleTextSystem;

/// Widths in WebKit (`WKWebView`, `font-family: -apple-system`, `lang="zh-CN"`, macOS 27.0.1
/// with zh-Hans as the first language): font size, text, and widths at weights 400, 500, 600
/// and 700. Each text is a `white-space: pre` span; the width is its
/// `getBoundingClientRect().width`.
const WEBKIT: &[(f32, &str, [f32; 4])] = &[
    (11., "·", [5.2804, 3.5163, 3.7025, 5.2804]),
    (11., "[", [3.6700, 4.4365, 4.6084, 3.9642]),
    (11., "①", [10.4497, 10.3367, 10.4307, 10.4497]),
    (11., "❶", [10.4497, 10.3367, 10.4307, 10.4497]),
    (11., "a·b", [18.2355, 16.7462, 17.2071, 19.0599]),
    (11., "··· 展开历史引用", [84.6142, 79.2359, 79.7085, 84.3564]),
    (11., "收件箱 · 12", [56.2743, 54.6588, 54.9935, 56.7201]),
    (13., "·", [6.2285, 4.0033, 4.2233, 6.2285]),
    (13., "[", [4.3254, 5.0908, 5.2939, 4.6730]),
    (13., "①", [12.3378, 12.0637, 12.1748, 12.3378]),
    (13., "❶", [12.3378, 12.0637, 12.1748, 12.3378]),
    (13., "a·b", [21.2344, 19.3340, 19.8787, 22.2088]),
    (13., "··· 展开历史引用", [99.6587, 92.8813, 93.4398, 99.3540]),
    (13., "收件箱 · 12", [65.8088, 63.7592, 64.1548, 66.3357]),
];

const WEIGHTS: [f32; 4] = [400., 500., 600., 700.];

fn width(text_system: &AppleTextSystem, text: &str, size: f32, weight: f32) -> f32 {
    let mut system_font = font(".SystemUIFont");
    system_font.weight = FontWeight(weight);
    let font_id = text_system.font_id(&system_font).unwrap();
    let layout = text_system.layout_line(
        text,
        px(size),
        &[FontRun { len: text.len(), font_id, letter_spacing: Default::default() }],
    );
    f32::from(layout.width)
}

/// Whether the user's first language is Simplified Chinese, which the system UI font is made
/// for and which the WebKit widths were recorded with.
fn first_language_is_simplified_chinese() -> bool {
    let Ok(output) = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output()
    else {
        return false;
    };
    let languages = String::from_utf8_lossy(&output.stdout);
    let first = languages
        .split(|c: char| c == '(' || c == ',' || c == ')')
        .map(|entry| entry.trim().trim_matches('"'))
        .find(|entry| !entry.is_empty())
        .unwrap_or("");
    first.starts_with("zh-Hans") || first == "zh-CN" || first == "zh-SG"
}

#[test]
fn system_font_cjk_symbols_match_webkit() {
    let text_system = AppleTextSystem::new();
    // At 400 and 700 the font is the UI font for the user's language, and CJK text falls back
    // per language: those widths, and the CJK strings', hold for the language they were
    // recorded with. San Francisco at 500 and 600 draws the symbols the same in any language.
    let recorded_language = first_language_is_simplified_chinese();
    if !recorded_language {
        eprintln!("first language isn't Simplified Chinese: checking only weights 500 and 600 without CJK text");
    }
    let mut failures = Vec::new();
    for &(size, text, widths) in WEBKIT {
        for (weight, webkit) in WEIGHTS.into_iter().zip(widths) {
            let language_independent = (weight == 500. || weight == 600.)
                && !text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
            if !recorded_language && !language_independent {
                continue;
            }
            let gpui = width(&text_system, text, size, weight);
            if (gpui - webkit).abs() > 0.01 {
                failures.push(format!("{text:?} at {size}px, weight {weight}: {gpui:.4} (WebKit {webkit:.4})"));
            }
        }
    }
    assert!(failures.is_empty(), "widths differ from WebKit's:\n{}", failures.join("\n"));
}
