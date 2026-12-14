//! Interface text wraps where WebKit wraps it (see "Line breaking as WebKit" under gpui in
//! vendor/WAFTMAIL-PATCHES.md): at the soft wrap opportunities WebKit finds for the
//! document's `lang` (UAX #14 as WebKit tailors it, with CJK punctuation kept off line starts),
//! deciding from the widths of the shaped line (kerning, `text-autospace`), with spaces at the
//! end of a line hanging, and a line fitting when it is at most 1/64px wider than its box.
//! Upstream GPUI summed each character's advance on its own and counted a line's last space,
//! so it wrapped Latin text with kerning pairs, and lines that end just before a space, a word
//! early. WebKit's line starts are measured on the machine the test runs on (webkit_live).
#![cfg(target_os = "macos")]

mod webkit_live;

use std::sync::Arc;

use gpui::{font, px, FontWeight, TextRun, TextSystem, WindowTextSystem, WordBreak, WrapOptions};
use gpui_platform_apple::AppleTextSystem;

/// The texts, each at 14px in a block of its own `width` with `lang` set, at the weight, in
/// the interface's font list for the language, `line-height: 20px`, `text-autospace: normal`
/// and `white-space`, `word-break` and `overflow-wrap` left `normal`. They avoid "4", which
/// the interface's `cv02`–`cv11` features make 0.53px narrower in WebKit and which the native
/// client doesn't set, and the page leaves those features out.
const TEXTS: &[(&str, f32, &str)] = &[
    ("en", 400., "WAVE Today: Your VAT AWAY Tokyo Avenue LTV Typography, Yvonne."),
    ("en", 500., "Try Wave Tools: AVATAR Yoga Tower, Vault Away, Lyft Taxi Yard."),
    ("es", 400., "La dirección de respuesta de este mensaje antiguo aún no se ha sincronizado. Comprueba los destinatarios reales."),
    ("ja", 400., "本文で添付に触れていますが、ファイルが添付されていません。"),
    ("ja", 400., "「下書き」を保存しました。メールは送信トレイに入っています（３件）。"),
    ("zh-CN", 400., "已将 3 封邮件移到「归档」，你可以在设置中撤销这项操作。"),
    ("zh-CN", 400., "Waft 已同步 iCloud 邮箱（2,356 封），最近更新于 10:38。"),
    ("zh-Hant", 400., "這封郵件來自「未驗證」的寄件者，請勿點擊其中的連結。"),
];

/// Each text is wrapped at every whole width from 40 to 399px, and at these: on each side of
/// every change in WebKit on macOS 27 to 1/16px (the text's index in `TEXTS`, widths), where a
/// width off by a kerning pair, an autospace gap or WebKit's 1/64px fit tolerance shows.
const EDGES: &[(usize, &[f32])] = &[
    (0, &[58.1875, 58.25, 75.5, 75.5625, 75.625, 75.6875, 84.9375, 85.0, 100.4375, 100.5, 107.8125, 107.875, 117.5, 117.5625, 117.9375, 118.0, 135.0625, 135.125, 146.9375, 147.0, 159.75, 159.8125, 189.1875, 189.25, 200.875, 200.9375, 231.1875, 231.25, 282.1875, 282.25, 310.5, 310.5625, 393.875, 393.9375]),
    (1, &[54.8125, 54.875, 60.4375, 60.5, 66.5625, 66.625, 75.0, 75.0625, 79.125, 79.1875, 88.4375, 88.5, 95.0, 95.0625, 103.3125, 103.375, 121.5625, 121.625, 135.0, 135.0625, 159.1875, 159.25, 186.5625, 186.625, 195.5, 195.5625, 217.75, 217.8125, 242.0625, 242.125, 279.1875, 279.25, 320.75, 320.8125, 349.5, 349.5625, 379.3125, 379.375]),
    (2, &[43.5, 43.5625, 47.6875, 47.75, 62.3125, 62.375, 75.6875, 75.75, 78.5, 78.5625, 83.9375, 84.0, 95.625, 95.6875, 97.9375, 98.0, 98.625, 98.6875, 114.4375, 114.5, 115.3125, 115.375, 130.125, 130.1875, 133.3125, 133.375, 144.1875, 144.25, 153.25, 153.3125, 166.25, 166.3125, 171.5625, 171.625, 184.8125, 184.875, 185.25, 185.3125, 186.375, 186.4375, 203.4375, 203.5, 207.1875, 207.25, 217.75, 217.8125, 275.0625, 275.125, 275.375, 275.4375, 303.0, 303.0625, 325.4375, 325.5, 327.5, 327.5625, 354.875, 354.9375, 374.8125, 374.875, 393.625, 393.6875]),
    (3, &[51.6875, 51.75, 64.5625, 64.625, 77.5, 77.5625, 90.4375, 90.5, 103.375, 103.4375, 116.3125, 116.375, 129.25, 129.3125, 142.125, 142.1875, 155.0625, 155.125, 168.0, 168.0625, 180.9375, 181.0, 193.875, 193.9375, 206.8125, 206.875, 219.6875, 219.75, 232.625, 232.6875, 245.5625, 245.625, 258.5, 258.5625, 271.4375, 271.5, 284.375, 284.4375, 297.25, 297.3125, 310.1875, 310.25, 323.125, 323.1875, 336.0625, 336.125, 349.0, 349.0625, 374.8125, 374.875]),
    (4, &[51.6875, 51.75, 64.5625, 64.625, 77.5, 77.5625, 90.4375, 90.5, 103.375, 103.4375, 116.3125, 116.375, 129.25, 129.3125, 142.125, 142.1875, 155.0625, 155.125, 168.0, 168.0625, 180.9375, 181.0, 193.875, 193.9375, 206.8125, 206.875, 219.6875, 219.75, 232.625, 232.6875, 245.5625, 245.625, 258.5, 258.5625, 271.4375, 271.5, 284.375, 284.4375, 297.25, 297.3125, 310.1875, 310.25, 323.125, 323.1875, 336.0625, 336.125, 349.0, 349.0625, 361.9375, 362.0, 374.8125, 374.875]),
    (5, &[40.125, 40.1875, 41.625, 41.6875, 55.5, 55.5625, 57.8125, 57.875, 69.4375, 69.5, 71.6875, 71.75, 83.3125, 83.375, 85.625, 85.6875, 97.1875, 97.25, 99.5, 99.5625, 111.0625, 111.125, 113.375, 113.4375, 125.0, 125.0625, 138.875, 138.9375, 141.1875, 141.25, 152.75, 152.8125, 166.625, 166.6875, 180.5625, 180.625, 182.875, 182.9375, 194.4375, 194.5, 196.75, 196.8125, 210.625, 210.6875, 224.5, 224.5625, 238.4375, 238.5, 252.3125, 252.375, 266.1875, 266.25, 280.0625, 280.125, 294.0, 294.0625, 307.875, 307.9375, 321.75, 321.8125, 335.625, 335.6875, 349.5625, 349.625, 377.3125, 377.375]),
    (6, &[41.625, 41.6875, 47.75, 47.8125, 55.5, 55.5625, 58.8125, 58.875, 61.6875, 61.75, 69.4375, 69.5, 75.5625, 75.625, 83.3125, 83.375, 96.875, 96.9375, 110.75, 110.8125, 120.5, 120.5625, 124.6875, 124.75, 138.1875, 138.25, 138.5625, 138.625, 152.0625, 152.125, 152.4375, 152.5, 166.3125, 166.375, 203.5625, 203.625, 249.0, 249.0625, 262.875, 262.9375, 276.8125, 276.875, 290.6875, 290.75, 304.5625, 304.625, 318.4375, 318.5, 372.5, 372.5625]),
    (7, &[41.625, 41.6875, 55.5, 55.5625, 69.4375, 69.5, 83.3125, 83.375, 97.1875, 97.25, 111.0625, 111.125, 125.0, 125.0625, 138.875, 138.9375, 152.75, 152.8125, 166.625, 166.6875, 180.5625, 180.625, 194.4375, 194.5, 222.1875, 222.25, 236.125, 236.1875, 250.0, 250.0625, 263.875, 263.9375, 277.75, 277.8125, 291.6875, 291.75, 305.5625, 305.625, 319.4375, 319.5, 333.3125, 333.375, 361.125, 361.1875]),
];

/// With `word-break: break-all` and `lang="en"`, at 14px and weight 400, at 37, 50, 61, 83
/// and 120px: WebKit breaks a word that overflows inside, between letters, digits, before "-",
/// but not before punctuation, filling the line as far as its search for the break gets.
const BREAK_ALL: &[&str] = &[
    "abcdefghijklmnopqrstuvwxyz",
    "12345678901234567890123",
    "a1b2c3d4e5f6g7h8i9j0k1",
    "ab cdefghijklmnopqrstuvwxyz",
    "unsubscribe@lumen-cloud.example <mailto:unsubscribe@lumen-cloud.example>",
    "a.b.c.d.e.f.g.h.i.j.k.l.m.n",
    "a-b-c-d-e-f-g-h-i-j-k",
    "éèêëàâäôöûüçñ ÀÉÎÕÜ éèêëàâäôö",
    "https://example.com/path/to/file_name.tar.gz?x=1&y=2",
    "ﬁ ab—cd…ef“gh”ij",
];
const BREAK_ALL_WIDTHS: [f32; 5] = [37., 50., 61., 83., 120.];

/// Under `word-break: break-all`, every pair of these, alone in a 1px block (a line's first
/// piece breaks after its first character unless punctuation follows in a 16-bit text), and
/// after "Q " in a block 0.3px wider than "Q " and the first (the pair breaks inside only
/// before what isn't punctuation; otherwise it moves down whole).
const PAIR_CHARACTERS: &str = "aZé1.,:;!?-/@=&_()[]\"'+*#%$~<>{}|\\^`’—…“”中あ、。「」ーﬁ\u{a0}·€°";

/// The interface's line layout as the app sets it up for `lang`.
fn text_system(lang: &str) -> WindowTextSystem {
    let text_system = Arc::new(TextSystem::new(Arc::new(AppleTextSystem::new())));
    text_system.set_language(Some(lang));
    WindowTextSystem::new(text_system)
}

/// `text` in the interface's font at `weight`.
fn run(text: &str, weight: f32) -> TextRun {
    let mut system_font = font(".SystemUIFont");
    system_font.weight = FontWeight(weight);
    TextRun {
        len: text.len(),
        letter_spacing: px(0.),
        font: system_font,
        color: Default::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// Where the lines after the first start when `text` wraps at `width`.
fn line_starts(
    text_system: &WindowTextSystem,
    text: &str,
    weight: f32,
    width: f32,
    options: WrapOptions,
) -> Vec<usize> {
    let lines = text_system
        .shape_text_with_options(text.to_owned().into(), px(14.), &[run(text, weight)], Some(px(width)), None, options)
        .expect("the text shapes");
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    line.wrap_boundaries
        .iter()
        .map(|boundary| line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index)
        .collect()
}

struct Block {
    lang: &'static str,
    weight: f32,
    text: String,
    width: f32,
    break_all: bool,
}

/// Line starts in WebKit, as byte offsets: the first character of each line after the first,
/// the first whose `Range` rect is on a lower line.
fn webkit_line_starts(blocks: &[Block]) -> Vec<Vec<usize>> {
    let mut body = String::new();
    for block in blocks {
        body.push_str(&format!(
            "<div lang=\"{}\" class=\"c\" style=\"{}\">{}</div>",
            block.lang,
            webkit_live::escape(&format!(
                "width:{}px;font-weight:{};font-family:{};{}",
                block.width,
                block.weight,
                webkit_live::font_family(block.lang),
                if block.break_all { "word-break:break-all" } else { "" }
            )),
            webkit_live::escape(&block.text)
        ));
    }
    let measure = "() => JSON.stringify([...document.querySelectorAll('.c')].map(d => { \
        const t = d.firstChild, r = document.createRange(), starts = []; let top = null; \
        for (let i = 0; i < t.length; i++) { r.setStart(t, i); r.setEnd(t, i + 1); \
          const rects = r.getClientRects(); if (!rects.length) continue; \
          const y = rects[rects.length - 1].top; \
          if (top !== null && y > top + 1) starts.push(i); \
          if (top === null || y > top + 1) top = y; } \
        return starts; }))";
    let page = webkit_live::page(".c{font-size:14px;line-height:20px}", &body, measure);
    let measured = webkit_live::measure("wrap", &page);
    let measured: Vec<Vec<usize>> = serde_json::from_value(measured).expect("line starts");
    assert_eq!(measured.len(), blocks.len());
    blocks
        .iter()
        .zip(measured)
        .map(|(block, starts)| {
            // UTF-16 offsets to byte offsets.
            let mut utf16 = 0;
            let mut bytes = Vec::new();
            for (byte, c) in block.text.char_indices() {
                bytes.push((utf16, byte));
                utf16 += c.len_utf16();
            }
            starts
                .into_iter()
                .map(|start| bytes.iter().find(|(u, _)| *u == start).expect("a character start").1)
                .collect()
        })
        .collect()
}

#[test]
fn interface_text_wraps_where_webkit_wraps_it() {
    let mut blocks = Vec::new();
    for (i, &(lang, weight, text)) in TEXTS.iter().enumerate() {
        let edges = EDGES.iter().filter(|(case, _)| *case == i).flat_map(|(_, widths)| widths.iter().copied());
        for width in (40..400).map(|w| w as f32).chain(edges) {
            blocks.push(Block { lang, weight, text: text.to_owned(), width, break_all: false });
        }
    }
    for &text in BREAK_ALL {
        for width in BREAK_ALL_WIDTHS {
            blocks.push(Block { lang: "en", weight: 400., text: text.to_owned(), width, break_all: true });
        }
    }
    let en = text_system("en");
    for a in PAIR_CHARACTERS.chars() {
        let first = format!("Q {a}");
        let first_width = f32::from(en.layout_line(first.clone(), px(14.), &[run(&first, 400.)], None).width);
        for b in PAIR_CHARACTERS.chars() {
            let pair = format!("{a}{b}");
            blocks.push(Block { lang: "en", weight: 400., text: pair.clone(), width: 1., break_all: true });
            blocks.push(Block {
                lang: "en",
                weight: 400.,
                text: format!("Q {pair}"),
                width: first_width + 0.3,
                break_all: true,
            });
        }
    }
    let webkit = webkit_line_starts(&blocks);

    // The interface's `text-autospace: normal`, as the app turns it on.
    gpui::set_text_autospace(true);
    let mut failures = Vec::new();
    // One language at a time: the language line breaking follows is the process's.
    let mut current: Option<(&str, WindowTextSystem)> = None;
    for (block, webkit) in blocks.iter().zip(&webkit) {
        if current.as_ref().is_none_or(|(lang, _)| *lang != block.lang) {
            current = Some((block.lang, text_system(block.lang)));
        }
        let text_system = &current.as_ref().unwrap().1;
        let options = WrapOptions {
            word_break: if block.break_all { WordBreak::BreakAll } else { WordBreak::Normal },
            ..WrapOptions::default()
        };
        let gpui = line_starts(text_system, &block.text, block.weight, block.width, options);
        if &gpui != webkit {
            failures.push(format!(
                "{} {:?} at {}px, weight {}{}: lines start at {gpui:?} (WebKit {webkit:?})",
                block.lang,
                block.text,
                block.width,
                block.weight,
                if block.break_all { ", break-all" } else { "" }
            ));
        }
    }
    assert!(blocks.len() > 8900);
    assert!(
        failures.is_empty(),
        "{} of {} wraps differ from WebKit's:\n{}",
        failures.len(),
        blocks.len(),
        failures.join("\n")
    );
}
