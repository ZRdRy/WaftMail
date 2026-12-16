//! Chinese characters and CJK punctuation in the system UI font take the font WebKit falls back
//! to at every size (see "CJK characters in the cascade font" under gpui_platform_apple in
//! vendor/WAFTMAIL-PATCHES.md). From 20pt CoreText falls back to PingFang's Display face, whose
//! ideographs are narrower than the interface Text face's that WebKit keeps (a 20px semibold
//! "您" 0.958em against 0.991em): the flow card's 20px subject came out 3.5px short. Below 20pt
//! both take the Text face, so those sizes are measured too. WebKit's widths are measured on the
//! machine the test runs on (webkit_live), as fonts and fallbacks differ between macOS versions.
#![cfg(target_os = "macos")]

mod webkit_live;

use std::sync::Arc;

use gpui::{font, px, FontWeight, TextRun, TextSystem, WindowTextSystem};
use gpui_platform_apple::AppleTextSystem;

/// `lang` and text, each a `white-space: pre` span in a block of its own with `lang` set, in
/// the interface's font list for the language and `text-autospace: normal`, at each size and
/// weight; the width is its `getBoundingClientRect().width`.
const TEXTS: &[(&str, &str)] = &[
    ("zh-CN", "您的验证码"),
    ("zh-CN", "Re: Q1 发布计划和评审时间"),
    ("zh-CN", "（支持中/英文），。：【引用】"),
    ("zh-CN", "ＡＢ１２"),
    ("zh-Hant", "這封郵件，寄件者：（12）"),
    ("en", "您的验证码 / Your code"),
    ("ja", "件名：テスト（3）日本語"),
];

const SIZES: [f32; 8] = [13., 17., 19., 20., 21., 22., 28., 40.];
const WEIGHTS: [f32; 2] = [400., 600.];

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
fn cjk_characters_fall_back_as_in_webkit_at_every_size() {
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
    let webkit: Vec<f32> =
        serde_json::from_value(webkit_live::measure("cjk-display-sizes", &page)).expect("widths");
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
