//! Interface text with CJK punctuation is laid out as WebKit lays it out (see "No CJK
//! composition" under gpui_platform_apple and "Interface `text-autospace`" under gpui in
//! vendor/WAFTMAIL-PATCHES.md). Left to itself, CoreText composes a line for its language
//! (the user's first one when the line has none). For Chinese it draws full-width punctuation
//! in half-width forms and spaces it itself ("（" or "。" at either end of a line is about half
//! as wide, "（" after an ideograph 0.82em, "，" mid-line 1.006em), adds up to 1/8em between
//! an ideograph and a letter, a digit, "/" or "①", and about 0.11em before "“".
//! WebKit turns that off and adds only CSS `text-autospace`, whose space is 1/8 of the
//! ideographic advance ("水") of the font after the boundary, not of the font size.
#![cfg(target_os = "macos")]

use std::sync::Arc;

use gpui::{font, px, FontWeight, TextRun, TextSystem, WindowTextSystem};
use gpui_platform_apple::AppleTextSystem;

/// Widths in WebKit (`WKWebView`, `font-family: -apple-system`, `lang="zh-CN"`,
/// `text-autospace: normal` on `html` and `body` as the interface sets it, macOS 27.0.1 with
/// zh-Hans as the first language): font size, text, and widths at weights 400, 500, 600 and
/// 700. Each text is a `white-space: pre` span in a block of its own; the width is its
/// `getBoundingClientRect().width`. The interface's whole font list (`-apple-system, …,
/// "PingFang SC", …`) gives the same widths.
const WEBKIT: &[(f32, &str, [f32; 4])] = &[
    (11., "（", [10.9358, 10.9358, 10.9358, 10.9358]),
    (11., "）", [10.9358, 10.9358, 10.9358, 10.9358]),
    (11., "/", [3.4160, 3.5252, 3.6344, 3.7437]),
    (11., "文（支", [32.8074, 32.8074, 32.8074, 32.8074]),
    (11., "中/英", [25.2876, 25.3968, 25.5060, 25.6152]),
    (11., "）或", [21.8716, 21.8716, 21.8716, 21.8716]),
    (11., "（支持中/英文）", [79.9666, 80.0758, 80.1850, 80.2942]),
    (11., "，。、：；！？", [76.5506, 76.5506, 76.5506, 76.5506]),
    (11., "「」『』【】《》〈〉", [109.3580, 109.3580, 109.3580, 109.3580]),
    (11., "“”‘’…—", [33.4988, 35.2427, 37.0979, 38.4894]),
    (11., "你好，世界。", [65.6148, 65.6148, 65.6148, 65.6148]),
    (11., "收件箱（12）", [66.5491, 66.8696, 67.1900, 67.5105]),
    (11., "他说：“你好。”", [75.9535, 76.5325, 77.2234, 77.4501]),
    (11., "“a", [11.3031, 11.4629, 12.0007, 12.4677]),
    (11., "第①条", [32.3213, 32.2083, 32.3022, 32.3213]),
    (11., "账户/设置", [47.1592, 47.2684, 47.3776, 47.4868]),
    (11., "1、2、3", [40.7027, 41.1772, 41.6515, 42.1260]),
    (11., "A（示例）", [51.2198, 51.4346, 51.6494, 51.8643]),
    (11., "18分钟前", [46.4312, 46.8090, 47.1867, 47.5645]),
    (11., "12月10日 09:12", [82.4307, 83.8936, 85.3560, 86.8189]),
    (11., "发布Q1计划", [60.2029, 60.4330, 60.6630, 60.8931]),
    (11., "Hello, world", [62.0684, 63.6754, 65.2819, 66.8889]),
    (11., "Re: [harborlabs/quayside] Fix the build (#123)", [238.3508, 245.3263, 251.1105, 255.2646]),
    (12.5, "（", [12.4027, 12.4027, 12.4027, 12.4027]),
    (12.5, "）", [12.4027, 12.4027, 12.4027, 12.4027]),
    (12.5, "/", [3.7720, 3.8961, 4.0202, 4.1443]),
    (12.5, "文（支", [37.2082, 37.2082, 37.2082, 37.2082]),
    (12.5, "中/英", [28.5774, 28.7015, 28.8256, 28.9497]),
    (12.5, "）或", [24.8054, 24.8054, 24.8054, 24.8054]),
    (12.5, "（支持中/英文）", [90.5910, 90.7151, 90.8392, 90.9633]),
    (12.5, "，。、：；！？", [86.8191, 86.8191, 86.8191, 86.8191]),
    (12.5, "「」『』【】《》〈〉", [124.0272, 124.0272, 124.0272, 124.0272]),
    (12.5, "“”‘’…—", [37.6045, 39.3893, 41.4975, 43.2756]),
    (12.5, "你好，世界。", [74.4163, 74.4163, 74.4163, 74.4163]),
    (12.5, "收件箱（12）", [75.2827, 75.6469, 76.0110, 76.3752]),
    (12.5, "他说：“你好。”", [86.1419, 86.6031, 87.3882, 87.8427]),
    (12.5, "“a", [12.7231, 12.8063, 13.4175, 14.0465]),
    (12.5, "第①条", [36.6687, 36.4418, 36.5486, 36.6687]),
    (12.5, "账户/设置", [53.3829, 53.5070, 53.6311, 53.7552]),
    (12.5, "1、2、3", [45.8748, 46.4140, 46.9530, 47.4922]),
    (12.5, "A（示例）", [57.9971, 58.2413, 58.4854, 58.7295]),
    (12.5, "18分钟前", [52.4670, 52.8963, 53.3255, 53.7549]),
    (12.5, "12月10日 09:12", [92.5179, 94.1803, 95.8421, 97.5045]),
    (12.5, "发布Q1计划", [68.0924, 68.3539, 68.6152, 68.8767]),
    (12.5, "Hello, world", [69.2139, 71.0401, 72.8656, 74.6918]),
    (12.5, "Re: [harborlabs/quayside] Fix the build (#123)", [265.9963, 273.7262, 280.2991, 285.2165]),
    (13., "（", [12.8988, 12.8988, 12.8988, 12.8988]),
    (13., "）", [12.8988, 12.8988, 12.8988, 12.8988]),
    (13., "/", [3.8848, 4.0139, 4.1429, 4.2720]),
    (13., "文（支", [38.6965, 38.6965, 38.6965, 38.6965]),
    (13., "中/英", [29.6824, 29.8115, 29.9406, 30.0696]),
    (13., "）或", [25.7977, 25.7977, 25.7977, 25.7977]),
    (13., "（支持中/英文）", [94.1766, 94.3057, 94.4347, 94.5638]),
    (13., "，。、：；！？", [90.2918, 90.2918, 90.2918, 90.2918]),
    (13., "「」『』【】《》〈〉", [128.9883, 128.9883, 128.9883, 128.9883]),
    (13., "“”‘’…—", [38.9563, 40.7364, 42.9289, 44.8543]),
    (13., "你好，世界。", [77.3930, 77.3930, 77.3930, 77.3930]),
    (13., "收件箱（12）", [78.2178, 78.5966, 78.9752, 79.3540]),
    (13., "他说：“你好。”", [89.5876, 89.9911, 90.8076, 91.3564]),
    (13., "“a", [13.1940, 13.2423, 13.8780, 14.5703]),
    (13., "第①条", [38.1354, 37.8614, 37.9725, 38.1354]),
    (13., "账户/设置", [55.4801, 55.6092, 55.7382, 55.8673]),
    (13., "1、2、3", [47.5955, 48.1563, 48.7169, 49.2776]),
    (13., "A（示例）", [60.2789, 60.5329, 60.7867, 61.0406]),
    (13., "18分钟前", [54.4895, 54.9360, 55.3824, 55.8289]),
    (13., "12月10日 09:12", [95.8378, 97.5667, 99.2950, 101.0238]),
    (13., "发布Q1计划", [70.7399, 71.0118, 71.2837, 71.5556]),
    (13., "Hello, world", [71.5254, 73.4246, 75.3232, 77.2224]),
    (13., "Re: [harborlabs/quayside] Fix the build (#123)", [274.9603, 282.9233, 289.7591, 294.9493]),
    (14., "（", [13.8911, 13.8911, 13.8911, 13.8911]),
    (14., "）", [13.8911, 13.8911, 13.8911, 13.8911]),
    (14., "/", [4.1152, 4.2542, 4.3932, 4.5322]),
    (14., "文（支", [41.6731, 41.6731, 41.6731, 41.6731]),
    (14., "中/英", [31.8973, 32.0363, 32.1753, 32.3143]),
    (14., "）或", [27.7821, 27.7821, 27.7821, 27.7821]),
    (14., "（支持中/英文）", [101.3526, 101.4916, 101.6306, 101.7696]),
    (14., "，。、：；！？", [97.2374, 97.2374, 97.2374, 97.2374]),
    (14., "「」『』【】《》〈〉", [138.9105, 138.9105, 138.9105, 138.9105]),
    (14., "“”‘’…—", [41.6795, 43.4598, 45.8210, 48.0311]),
    (14., "你好，世界。", [83.3463, 83.3463, 83.3463, 83.3463]),
    (14., "收件箱（12）", [84.0978, 84.5058, 84.9135, 85.3215]),
    (14., "他说：“你好。”", [96.4789, 96.7767, 97.6561, 98.3838]),
    (14., "“a", [14.1405, 14.1243, 14.8088, 15.6228]),
    (14., "第①条", [41.0689, 40.7055, 40.8251, 41.0689]),
    (14., "账户/设置", [59.6794, 59.8185, 59.9574, 60.0964]),
    (14., "1、2、3", [51.0516, 51.6555, 52.2592, 52.8632]),
    (14., "A（示例）", [64.8474, 65.1209, 65.3942, 65.6677]),
    (14., "18分钟前", [58.5443, 59.0252, 59.5058, 59.9867]),
    (14., "12月10日 09:12", [102.5264, 104.3882, 106.2494, 108.1113]),
    (14., "发布Q1计划", [76.0447, 76.3376, 76.6303, 76.9231]),
    (14., "Hello, world", [76.2070, 78.2524, 80.2970, 82.3423]),
    (14., "Re: [harborlabs/quayside] Fix the build (#123)", [293.1033, 301.5421, 308.9037, 314.6299]),
    (16., "（", [15.8755, 15.8755, 15.8755, 15.8755]),
    (16., "）", [15.8755, 15.8755, 15.8755, 15.8755]),
    (16., "/", [4.5625, 4.7214, 4.8802, 5.0391]),
    (16., "文（支", [47.6265, 47.6265, 47.6265, 47.6265]),
    (16., "中/英", [36.3135, 36.4723, 36.6312, 36.7900]),
    (16., "）或", [31.7510, 31.7510, 31.7510, 31.7510]),
    (16., "（支持中/英文）", [115.6909, 115.8498, 116.0086, 116.1675]),
    (16., "，。、：；！？", [111.1284, 111.1284, 111.1284, 111.1284]),
    (16., "「」『』【】《》〈〉", [158.7549, 158.7549, 158.7549, 158.7549]),
    (16., "“”‘’…—", [47.0712, 48.8246, 51.5231, 54.3302]),
    (16., "你好，世界。", [95.2529, 95.2529, 95.2529, 95.2529]),
    (16., "收件箱（12）", [95.8306, 96.2968, 96.7628, 97.2290]),
    (16., "他说：“你好。”", [110.2616, 110.3207, 111.3257, 112.4386]),
    (16., "“a", [16.0200, 15.8608, 16.6431, 17.7139]),
    (16., "第①条", [46.9359, 46.3799, 46.5166, 46.9359]),
    (16., "账户/设置", [68.0644, 68.2233, 68.3821, 68.5410]),
    (16., "1、2、3", [57.9228, 58.6130, 59.3030, 59.9932]),
    (16., "A（示例）", [73.9707, 74.2832, 74.5957, 74.9082]),
    (16., "18分钟前", [66.6265, 67.1761, 67.7254, 68.2750]),
    (16., "12月10日 09:12", [115.7667, 117.8946, 120.0217, 122.1495]),
    (16., "发布Q1计划", [86.6270, 86.9617, 87.2962, 87.6309]),
    (16., "Hello, world", [85.4063, 87.7438, 90.0804, 92.4180]),
    (16., "Re: [harborlabs/quayside] Fix the build (#123)", [328.7877, 338.1508, 346.5641, 353.3896]),
];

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

/// Whether the user's first language is Simplified Chinese, which the system UI font and its
/// CJK fallback are made for and which the WebKit widths were recorded with.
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
fn system_font_cjk_punctuation_matches_webkit() {
    // The interface's line layout, with `text-autospace: normal` as the app turns it on.
    gpui::set_text_autospace(true);
    let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(AppleTextSystem::new()))));
    // CJK text falls back to the font for the user's language, and at 400 and 700 the font is
    // the UI font for that language: those widths hold for the language they were recorded
    // with. San Francisco at 500 and 600 draws Latin text and these symbols the same in any.
    let recorded_language = first_language_is_simplified_chinese();
    if !recorded_language {
        eprintln!("first language isn't Simplified Chinese: checking only weights 500 and 600 without CJK text");
    }
    let mut failures = Vec::new();
    for &(size, text, widths) in WEBKIT {
        for (weight, webkit) in WEIGHTS.into_iter().zip(widths) {
            let language_independent =
                (weight == 500. || weight == 600.) && text.chars().all(|c| (c as u32) < 0x2460);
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
