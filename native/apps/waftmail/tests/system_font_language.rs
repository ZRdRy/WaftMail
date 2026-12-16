//! The system UI font is made for the interface's language, as WebKit makes `-apple-system`
//! for the document's `lang` (see "The system UI font for the content language" under
//! gpui_platform_apple in vendor/WAFTMAIL-PATCHES.md). For Japanese, kana and kanji then fall
//! back to Hiragino's interface face (0.923em on macOS 27), not to the PingFang UI and CJK
//! Symbols Fallback faces of a Chinese system; for Traditional Chinese to PingFang UI TC; for
//! English and Spanish San Francisco draws `[ ] · “ ”` itself. WebKit's widths are measured on
//! the machine the test runs on (webkit_live): fonts and fallbacks differ between macOS
//! versions, and the native choice has to follow WebKit's on each.
#![cfg(target_os = "macos")]

mod webkit_live;

use std::sync::Arc;

use gpui::{font, px, FontWeight, TextRun, TextSystem, WindowTextSystem};
use gpui_platform_apple::AppleTextSystem;

/// `lang` and text. Each is a `white-space: pre` span in a block of its own with `lang` set,
/// in the interface's font list for the language and `text-autospace: normal`, at each size
/// and weight; the width is its `getBoundingClientRect().width`. Kana in a document that isn't
/// Japanese is drawn from Hiragino's interface face too, as WebKit draws it (see "Kana in the
/// Japanese UI font whatever the language").
const TEXTS: &[(&str, &str)] = &[
    ("ja", "テスト"),
    ("ja", "あ"),
    ("ja", "日本語"),
    ("ja", "あ1"),
    ("ja", "下書きを保存"),
    ("ja", "送信"),
    ("ja", "「引用」、。"),
    ("ja", "Hello"),
    ("ja", "件名：テスト（3）"),
    ("ja", "本文で添付に触れていますが、ファイルが添付されていません。"),
    ("ja", "·"),
    ("ja", "“Hi”"),
    ("zh-Hant", "這封郵件"),
    ("zh-Hant", "寄件者："),
    ("zh-Hant", "「引用」，。"),
    ("zh-Hant", "收件匣（12）"),
    ("zh-Hant", "··· 展開歷史引用"),
    ("zh-Hant", "Hello"),
    ("en", "["),
    ("en", "“Hello”"),
    ("en", "·"),
    ("en", "a·b"),
    ("en", "Re: [harborlabs/quayside] Fix the build (#123)"),
    ("en", "①"),
    ("en", "Hello, world"),
    ("es", "¿Enviar «borrador»? · [1]"),
    ("es", "Dirección"),
    ("zh-CN", "（支持中/英文）"),
    ("zh-CN", "··· 展开历史引用"),
    ("zh-CN", "Hello, world"),
    ("zh-CN", "“a"),
    ("zh-CN", "第①条"),
    ("zh-CN", "テスト"),
    ("zh-CN", "あ1"),
    ("zh-Hant", "テスト"),
    ("en", "テスト"),
    ("es", "ー"),
];

const SIZES: [f32; 5] = [11., 12.5, 13., 14., 16.];
const WEIGHTS: [f32; 4] = [400., 500., 600., 700.];

fn width(text_system: &WindowTextSystem, text: &str, size: f32, weight: f32) -> f32 {
    let mut system_font = font(".SystemUIFont");
    system_font.weight = FontWeight(weight);
    let run = TextRun {
        len: text.len(),
        letter_spacing: px(0.),
        font: system_font,
        color: Default::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(text_system.layout_line(text, px(size), &[run], None).width)
}

#[test]
fn system_font_is_made_for_the_interface_language() {
    let mut spans = Vec::new();
    let mut body = String::new();
    for &(lang, text) in TEXTS {
        for size in SIZES {
            for weight in WEIGHTS {
                spans.push((lang, text, size, weight));
                body.push_str(&format!(
                    "<div lang=\"{lang}\" style=\"{}\"><span style=\"font-size:{size}px;font-weight:{weight}\">{}</span></div>",
                    webkit_live::escape(&format!("font-family:{}", webkit_live::font_family(lang))),
                    webkit_live::escape(text)
                ));
            }
        }
    }
    let measure = "() => JSON.stringify([...document.querySelectorAll('span')]\
        .map(s => s.getBoundingClientRect().width))";
    let page = webkit_live::page("span{white-space:pre}", &body, measure);
    let webkit: Vec<f32> = serde_json::from_value(webkit_live::measure("font-language", &page)).expect("widths");
    assert_eq!(webkit.len(), spans.len());

    // The interface's `text-autospace: normal`, as the app turns it on.
    gpui::set_text_autospace(true);
    let mut failures = Vec::new();
    let mut current: Option<(&str, WindowTextSystem)> = None;
    for (&(lang, text, size, weight), webkit) in spans.iter().zip(webkit) {
        if current.as_ref().is_none_or(|(language, _)| *language != lang) {
            let system = Arc::new(TextSystem::new(Arc::new(AppleTextSystem::new())));
            system.set_language(Some(lang));
            current = Some((lang, WindowTextSystem::new(system)));
        }
        let gpui = width(&current.as_ref().unwrap().1, text, size, weight);
        if (gpui - webkit).abs() > 0.01 {
            failures.push(format!("{lang} {text:?} at {size}px, weight {weight}: {gpui:.4} (WebKit {webkit:.4})"));
        }
    }
    assert!(failures.is_empty(), "{} of {} widths differ from WebKit's:\n{}", failures.len(), spans.len(), failures.join("\n"));
}
