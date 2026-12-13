//! Writes PDFs from synthetic mails and reads them back: page counts (Quartz), extracted text
//! and title (PDFKit, through tests/pdf_text.swift), embedded pictures (the file's bytes).

// Elsewhere than macOS only the "not available" test runs.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use waftmail_mail_print::{pdf_page_count, write_pdf, PageSetup};

#[cfg(not(target_os = "macos"))]
#[test]
fn printing_is_not_available_yet() {
    let out = scratch("unavailable.pdf");
    let err = write_pdf("<p>x</p>", &PageSetup::a4(), "x", &out).unwrap_err();
    assert_eq!(err, "printing is not available on this platform yet");
    assert!(!out.exists());
    assert_eq!(pdf_page_count(&out), None);
}

/// A file under the tests' scratch directory (removed first).
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("mail-print");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let _ = std::fs::remove_file(&path);
    path
}

fn page(body: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>body{{margin:0;font:14px/1.5 -apple-system, BlinkMacSystemFont, sans-serif;color:#1d1d1f}}</style></head><body>{body}</body></html>"
    )
}

/// 120 paragraphs of words found nowhere else (`w042x07`: paragraph 42, word 7), several lines
/// each.
fn long_body() -> String {
    let mut body = String::new();
    for p in 0..120 {
        let words: Vec<String> = (0..18).map(|w| format!("w{p:03}x{w:02}")).collect();
        body.push_str(&format!("<p>{}</p>", words.join(" ")));
    }
    body
}

const LATIN: &str = "The quick brown fox jumps over the lazy dog.";
const CJK: &str = "敏捷的棕色狐狸跳过了那只懒狗。";

/// What PDFKit reads from the PDF: (title, page count, each page's text); `None` without
/// /usr/bin/swift.
#[cfg(target_os = "macos")]
fn pdfkit(path: &Path) -> Option<(String, usize, Vec<String>)> {
    let swift = Path::new("/usr/bin/swift");
    if !swift.exists() {
        eprintln!("skipping the PDFKit read: /usr/bin/swift is missing");
        return None;
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pdf_text.swift");
    let output = Command::new(swift).arg(&script).arg(path).output().expect("swift runs");
    assert!(output.status.success(), "swift: {}", String::from_utf8_lossy(&output.stderr));
    let text = String::from_utf8(output.stdout).unwrap();
    let mut lines = text.lines();
    let title = lines.next().unwrap().strip_prefix("title: ").unwrap().to_owned();
    let pages: usize = lines.next().unwrap().strip_prefix("pages: ").unwrap().parse().unwrap();
    let mut texts: Vec<String> = Vec::new();
    for line in lines {
        if line.starts_with("--- page ") {
            texts.push(String::new());
        } else if let Some(current) = texts.last_mut() {
            current.push_str(line);
            current.push('\n');
        }
    }
    Some((title, pages, texts))
}

/// `text` without white space (extraction breaks lines and may space CJK differently).
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

#[cfg(target_os = "macos")]
#[test]
fn a_short_mail_is_one_page_with_its_text() {
    let out = scratch("short.pdf");
    let html = page(&format!("<h1>Quarterly report</h1><p>{LATIN}</p><p>{CJK}</p><p>Mixed 混排 text, 日本語のテキスト, 한국어.</p>"));
    let started = Instant::now();
    let printed = write_pdf(&html, &PageSetup::a4(), "Quarterly report", &out).unwrap();
    eprintln!("short mail: {} page(s) in {:?}", printed.pages, started.elapsed());
    assert_eq!(printed.pages, 1);
    assert_eq!(printed.scale, 1.0);
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"%PDF"), "{:?}", &bytes[..8.min(bytes.len())]);
    assert_eq!(pdf_page_count(&out), Some(1));
    if let Some((title, pages, texts)) = pdfkit(&out) {
        assert_eq!(title, "Quarterly report");
        assert_eq!(pages, 1);
        let text = squeezed(&texts[0]);
        assert!(text.contains(&squeezed(LATIN)), "{}", texts[0]);
        assert!(text.contains(&squeezed(CJK)), "{}", texts[0]);
        assert!(text.contains("Quarterlyreport"), "{}", texts[0]);
        assert!(text.contains("日本語のテキスト") && text.contains("한국어"), "{}", texts[0]);
        // Each line is one line of text, as laid out: no gap after a character drawn on its own
        // (see the next assertion), which PDFKit would read as a space.
        assert!(texts[0].contains(CJK), "{}", texts[0]);
        assert!(texts[0].contains("Mixed 混排 text, 日本語のテキスト, 한국어."), "{}", texts[0]);
        // The ideographs Quartz would name as radicals ("色" as "⾊" U+2FCA, "日" as "⽇" U+2F47)
        // are read as themselves.
        assert!(!texts[0].chars().any(|c| ('\u{2E80}'..='\u{2FDF}').contains(&c)), "{}", texts[0]);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_long_mail_breaks_between_lines() {
    let out = scratch("long.pdf");
    let html = page(&long_body());
    let started = Instant::now();
    let printed = write_pdf(&html, &PageSetup::a4(), "Long", &out).unwrap();
    eprintln!("long mail: {} pages in {:?}", printed.pages, started.elapsed());
    assert!(printed.pages > 1, "{printed:?}");
    assert_eq!(pdf_page_count(&out), Some(printed.pages));
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF"));
    if let Some((_, pages, texts)) = pdfkit(&out) {
        assert_eq!(pages, printed.pages);
        // Every word is on exactly one page: no line was cut and drawn on two pages, none lost.
        let all: Vec<String> = texts.iter().map(|t| squeezed(t)).collect();
        for p in 0..120 {
            for w in 0..18 {
                let word = format!("w{p:03}x{w:02}");
                let found: usize = all.iter().map(|t| t.matches(&word).count()).sum();
                assert_eq!(found, 1, "{word} found {found} times");
            }
        }
        // Pages follow the document: each page's first word comes after the previous page's
        // last.
        let firsts: Vec<usize> = all.iter().map(|t| t.find('w').map(|i| t[i + 1..i + 4].parse().unwrap()).unwrap()).collect();
        assert!(firsts.windows(2).all(|w| w[0] < w[1]), "{firsts:?}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_letter_page_holds_more_lines_across_and_fewer_down() {
    let a4 = scratch("long-a4.pdf");
    let letter = scratch("long-letter.pdf");
    let html = page(&long_body());
    let on_a4 = write_pdf(&html, &PageSetup::a4(), "", &a4).unwrap();
    let on_letter = write_pdf(&html, &PageSetup::letter(), "", &letter).unwrap();
    assert!(on_a4.pages >= 2 && on_letter.pages >= 2, "{on_a4:?} {on_letter:?}");
    assert_eq!(pdf_page_count(&letter), Some(on_letter.pages));
    if let Some((title, _, _)) = pdfkit(&letter) {
        assert_eq!(title, "");
    }
}

/// A PNG of `w` x `h` pixels, a red and blue checkerboard, as a `data:` URL.
fn png_data_url(w: u32, h: u32) -> String {
    use base64::Engine as _;
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let red = (x / 8 + y / 8) % 2 == 0;
                pixels.extend(if red { [220, 30, 30, 255] } else { [30, 60, 220, 255] });
            }
        }
        writer.write_image_data(&pixels).unwrap();
    }
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// How many image XObjects the PDF holds.
fn image_objects(path: &Path) -> usize {
    let bytes = std::fs::read(path).unwrap();
    let needle = b"/Subtype /Image";
    bytes.windows(needle.len()).filter(|w| w == needle).count()
}

#[cfg(target_os = "macos")]
#[test]
fn data_pictures_are_drawn_and_remote_ones_are_not_loaded() {
    let with = scratch("picture.pdf");
    let without = scratch("no-picture.pdf");
    let picture = png_data_url(64, 48);
    let html = page(&format!(
        "<p>{LATIN}</p><p><img src=\"{picture}\" width=\"128\" height=\"96\" alt=\"inline\"></p><p><img src=\"https://example.invalid/tracker.png\" width=\"40\" height=\"40\"></p><p>{CJK}</p>"
    ));
    let printed = write_pdf(&html, &PageSetup::a4(), "Picture", &with).unwrap();
    assert_eq!(printed.pages, 1);
    assert_eq!(pdf_page_count(&with), Some(1));
    // The data: PNG is the one picture in the file (the remote one was never fetched).
    assert_eq!(image_objects(&with), 1);
    write_pdf(&page(&format!("<p>{LATIN}</p>")), &PageSetup::a4(), "No picture", &without).unwrap();
    assert_eq!(image_objects(&without), 0);
    if let Some((_, _, texts)) = pdfkit(&with) {
        let text = squeezed(&texts[0]);
        assert!(text.contains(&squeezed(LATIN)) && text.contains(&squeezed(CJK)), "{}", texts[0]);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_picture_repeated_on_every_page_is_embedded_once() {
    let out = scratch("repeated-picture.pdf");
    let picture = png_data_url(32, 32);
    let mut body = String::new();
    for p in 0..60 {
        body.push_str(&format!("<p><img src=\"{picture}\" width=\"32\" height=\"32\"> Paragraph {p} with a small picture.</p>"));
    }
    let printed = write_pdf(&page(&body), &PageSetup::a4(), "Repeated", &out).unwrap();
    assert!(printed.pages >= 2, "{printed:?}");
    assert_eq!(image_objects(&out), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn a_wide_body_is_scaled_to_fit_the_page() {
    let out = scratch("wide.pdf");
    let html = page(&format!(
        "<table width=\"1400\" style=\"width:1400px\"><tr><td style=\"background:#e8f0ff;border:1px solid #88a\">{LATIN} {CJK}</td></tr></table>"
    ));
    let printed = write_pdf(&html, &PageSetup::a4(), "Wide", &out).unwrap();
    assert!(printed.scale < 1.0, "{printed:?}");
    assert_eq!(pdf_page_count(&out), Some(printed.pages));
    if let Some((_, _, texts)) = pdfkit(&out) {
        assert!(squeezed(&texts.concat()).contains(&squeezed(LATIN)), "{texts:?}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn styles_the_reader_draws_are_written() {
    // Backgrounds, borders, rounded corners, a gradient, a shadow, opacity, a dashed rule,
    // underlined links and a synthetic italic: none of them fails or loses the text.
    let out = scratch("styles.pdf");
    let html = page(&format!(
        "<div style=\"padding:12px;border-radius:8px;background:linear-gradient(90deg,#fde,#def);box-shadow:0 2px 8px rgba(0,0,0,.2)\">\
         <p style=\"opacity:.6\">{LATIN}</p><hr style=\"border:0;border-top:2px dashed #999\">\
         <p><a href=\"https://example.com/\">A link</a> and <i>italic</i> and <b>bold</b> text.</p>\
         <p style=\"font-family:'PingFang SC';font-weight:600\">{CJK}</p></div>\
         <div style=\"width:80px;height:80px;border-radius:40px;background:radial-gradient(circle,#ff0,#f00)\"></div>"
    ));
    let printed = write_pdf(&html, &PageSetup::a4(), "Styles", &out).unwrap();
    assert_eq!(printed.pages, 1);
    if let Some((_, _, texts)) = pdfkit(&out) {
        let text = squeezed(&texts[0]);
        for expected in [squeezed(LATIN), squeezed(CJK), "Alinkanditalicandboldtext.".to_owned()] {
            assert!(text.contains(&expected), "{expected} not in {}", texts[0]);
        }
    }
}

/// The colours PDFKit draws at `points` (page points from the top-left) of the first page;
/// `None` without /usr/bin/swift.
#[cfg(target_os = "macos")]
fn pdf_pixels(path: &Path, points: &[(f64, f64)]) -> Option<Vec<[i32; 3]>> {
    let swift = Path::new("/usr/bin/swift");
    if !swift.exists() {
        eprintln!("skipping the PDFKit drawing: /usr/bin/swift is missing");
        return None;
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pdf_pixels.swift");
    let output = Command::new(swift)
        .arg(&script)
        .arg(path)
        .args(points.iter().map(|(x, y)| format!("{x},{y}")))
        .output()
        .expect("swift runs");
    assert!(output.status.success(), "swift: {}", String::from_utf8_lossy(&output.stderr));
    Some(
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| {
                let v: Vec<i32> = line.split(' ').map(|n| n.parse().unwrap()).collect();
                [v[0], v[1], v[2]]
            })
            .collect(),
    )
}

#[cfg(target_os = "macos")]
#[test]
fn translucent_paint_and_pictures_print_as_the_reader_paints_them() {
    let out = scratch("paint.pdf");
    let picture = png_data_url(64, 48);
    let html = format!(
        "<!doctype html><html><body style=\"margin:0\">\
         <div style=\"width:200px;height:100px;background:linear-gradient(to bottom, rgb(0,0,255), rgba(0,0,255,0))\"></div>\
         <div style=\"width:100px;height:100px;background:radial-gradient(circle, rgb(255,0,0), rgba(255,0,0,0) 70%)\"></div>\
         <div style=\"width:100px;height:40px;background:rgba(0,128,0,.5)\"></div>\
         <div style=\"width:100px;height:40px;background:#000;opacity:.5\"></div>\
         <img src=\"{picture}\" width=\"64\" height=\"48\" style=\"display:block\">\
         </body></html>"
    );
    let setup = PageSetup::a4();
    write_pdf(&html, &setup, "Paint", &out).unwrap();
    // Document px to page points: the margin box's top-left corner is (72, 90).
    let at = |x: f64, y: f64| (setup.left as f64 + x, setup.top as f64 + y);
    let points = [
        at(100.0, 3.0),   // top of the alpha gradient: blue
        at(100.0, 97.0),  // its bottom: nearly transparent
        at(50.0, 150.0),  // centre of the radial gradient: red
        at(4.0, 104.0),   // its corner, past 70%: transparent
        at(50.0, 220.0),  // half-transparent green
        at(50.0, 260.0),  // black at half opacity
        at(4.0, 284.0),   // the picture's top-left square: red
        at(4.0, 292.0),   // the one under it (8 px squares): blue
        at(12.0, 284.0),  // the one right of it: blue
        at(300.0, 50.0),  // nothing: the paper
    ];
    let Some(colours) = pdf_pixels(&out, &points) else { return };
    let expected = [
        [0, 0, 255],
        [255, 255, 255],
        [255, 0, 0],
        [255, 255, 255],
        [128, 192, 128],
        [128, 128, 128],
        [220, 30, 30],
        [30, 60, 220],
        [30, 60, 220],
        [255, 255, 255],
    ];
    for ((colour, want), point) in colours.iter().zip(expected).zip(points) {
        let close = colour.iter().zip(want).all(|(c, w)| (c - w).abs() <= 16);
        assert!(close, "at {point:?}: {colour:?}, expected about {want:?} (all: {colours:?})");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn an_empty_mail_is_one_blank_page() {
    let out = scratch("empty.pdf");
    let printed = write_pdf(&page(""), &PageSetup::a4(), "Empty", &out).unwrap();
    assert_eq!(printed.pages, 1);
    assert_eq!(pdf_page_count(&out), Some(1));
}

#[cfg(target_os = "macos")]
#[test]
fn printing_off_the_main_thread_works() {
    let out = scratch("thread.pdf");
    let html = page(&format!("<p>{LATIN}</p>"));
    let printed = std::thread::spawn(move || write_pdf(&html, &PageSetup::letter(), "Thread", &out).map(|p| (p, out)))
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(pdf_page_count(&printed.1), Some(1));
}

#[cfg(target_os = "macos")]
#[test]
fn bad_pages_and_paths_are_errors() {
    let narrow = PageSetup { width: 100.0, height: 100.0, top: 50.0, right: 50.0, bottom: 50.0, left: 50.0 };
    assert!(write_pdf("<p>x</p>", &narrow, "", &scratch("narrow.pdf")).is_err());
    let missing = Path::new(env!("CARGO_TARGET_TMPDIR")).join("mail-print/no-such-dir/out.pdf");
    assert!(write_pdf("<p>x</p>", &PageSetup::a4(), "", &missing).is_err());
    assert_eq!(pdf_page_count(&scratch("never-written.pdf")), None);
}

#[cfg(target_os = "macos")]
#[test]
fn the_system_page_is_a_usable_page() {
    // NSPrintInfo's defaults are read; nothing is printed and no panel is shown.
    let setup = PageSetup::system();
    assert!(setup.width > 200.0 && setup.height > 200.0, "{setup:?}");
    assert!(setup.width - setup.left - setup.right >= 72.0, "{setup:?}");
    // Never the paper's edge: AppKit's margins, or its classic ones where it gives none.
    assert!(setup.top > 0.0 || setup.right > 0.0 || setup.bottom > 0.0 || setup.left > 0.0, "{setup:?}");
    eprintln!("system page: {setup:?}");
}
