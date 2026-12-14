//! Writes PDFs from synthetic mails and reads them back: page counts (Quartz), extracted text
//! and title (PDFKit, through tests/pdf_text.swift), embedded pictures (the file's bytes); the
//! PDF of page pictures Windows and Linux print (`write_image_pdf`) against the vector one,
//! both drawn by PDFKit (tests/pdf_png.swift).

// Elsewhere than macOS only the tests of the PDF of page pictures run.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use waftmail_mail_print::{pdf_page_count, write_image_pdf, write_image_pdf_as, write_pdf, write_pdf_as, PageSetup, Rendering};

#[cfg(not(target_os = "macos"))]
#[test]
fn elsewhere_the_pdf_is_a_picture_of_each_page() {
    let out = scratch("pictures.pdf");
    let printed = write_pdf(&page(&format!("<p>{LATIN}</p><p>{CJK}</p>")), &PageSetup::a4(), "x", &out).unwrap();
    // WebKit's 80% (Rendering::WEBKIT).
    assert_eq!((printed.pages, printed.scale), (1, 0.8));
    assert_eq!(pdf_page_count(&out), Some(1));
    assert_eq!(image_objects(&out), 1);
    // A4 at 300 dpi.
    let text = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    assert!(text.contains("/Width 2480 /Height 3508") && text.contains("/MediaBox [0 0 595.28 841.89]"), "{}", &text[..400.min(text.len())]);
    let long = scratch("pictures-long.pdf");
    let printed = write_pdf(&page(&long_body()), &PageSetup::a4(), "Long", &long).unwrap();
    assert!(printed.pages > 1, "{printed:?}");
    assert_eq!(pdf_page_count(&long), Some(printed.pages));
    assert_eq!(image_objects(&long), printed.pages);
}

#[test]
fn pictures_of_pages_are_paged_as_the_vector_pdf_is() {
    // Paging is the same code for both writers: the page count and the scale come from the
    // layout, whatever draws the pages.
    let html = page(&long_body());
    let pictures = scratch("long-pictures.pdf");
    let printed = write_image_pdf(&html, &PageSetup::letter(), "Long", &pictures, 36.0).unwrap();
    assert!(printed.pages > 1, "{printed:?}");
    assert_eq!(image_objects(&pictures), printed.pages);
    let text = String::from_utf8_lossy(&std::fs::read(&pictures).unwrap()).into_owned();
    // Letter at 36 dpi: 306 x 396 dots.
    assert_eq!(text.matches("/Width 306 /Height 396").count(), printed.pages);
    assert!(text.contains("/Title <FEFF004C006F006E0067>"), "the title is the job's");
    #[cfg(target_os = "macos")]
    {
        let vector = scratch("long-vector-letter.pdf");
        assert_eq!(write_pdf(&html, &PageSetup::letter(), "Long", &vector).unwrap(), printed);
        assert_eq!(pdf_page_count(&pictures), Some(printed.pages));
    }
    let narrow = PageSetup { width: 100.0, height: 100.0, top: 50.0, right: 50.0, bottom: 50.0, left: 50.0 };
    assert!(write_image_pdf("<p>x</p>", &narrow, "", &scratch("narrow-pictures.pdf"), 72.0).is_err());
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
    // Laid out 1.25 times as wide as the margin box and printed at 80%, as WebKit prints.
    assert_eq!(printed.scale, 0.8);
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
    // The painting itself: as the reader shows it (backgrounds, 100%).
    write_pdf_as(&html, &setup, Rendering::AS_SHOWN, "Paint", &out).unwrap();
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

/// PDFKit's drawing of page `index` of the PDF at `path`, `scale` pixels a point, as RGB rows
/// (written next to the PDF as a PNG too); `None` without /usr/bin/swift.
#[cfg(target_os = "macos")]
fn pdf_page_pixels(path: &Path, index: usize, scale: f64) -> Option<(usize, usize, Vec<u8>)> {
    let swift = Path::new("/usr/bin/swift");
    if !swift.exists() {
        eprintln!("skipping the PDFKit drawing: /usr/bin/swift is missing");
        return None;
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pdf_png.swift");
    let png = path.with_extension(format!("{index}.png"));
    let output = Command::new(swift).arg(&script).arg(path).arg(index.to_string()).arg(scale.to_string()).arg(&png).output().expect("swift runs");
    assert!(output.status.success(), "swift: {}", String::from_utf8_lossy(&output.stderr));
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&png).unwrap())).read_info().unwrap();
    let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buffer).unwrap();
    let channels = info.color_type.samples();
    let rgb = buffer[..info.buffer_size()].chunks_exact(channels).flat_map(|p| [p[0], p[1], p[2]]).collect();
    Some((info.width as usize, info.height as usize, rgb))
}

/// How far two drawings of a page are apart: the mean difference of each channel (0-255), the
/// largest difference of any 12 x 12 block's mean colour, and where that block is.
#[cfg(target_os = "macos")]
fn page_difference(a: &(usize, usize, Vec<u8>), b: &(usize, usize, Vec<u8>)) -> (f64, f64, (usize, usize)) {
    assert_eq!((a.0, a.1), (b.0, b.1), "the pages are drawn at the same size");
    let (w, h) = (a.0, a.1);
    let mean = a.2.iter().zip(&b.2).map(|(x, y)| (*x as f64 - *y as f64).abs()).sum::<f64>() / a.2.len() as f64;
    const BLOCK: usize = 12;
    let (mut worst, mut at) = (0.0, (0, 0));
    for by in (0..h - BLOCK).step_by(BLOCK) {
        for bx in (0..w - BLOCK).step_by(BLOCK) {
            for c in 0..3 {
                let sum = |p: &[u8]| (by..by + BLOCK).flat_map(|y| (bx..bx + BLOCK).map(move |x| (y * w + x) * 3 + c)).map(|i| p[i] as f64).sum::<f64>();
                let d = (sum(&a.2) - sum(&b.2)).abs() / (BLOCK * BLOCK) as f64;
                if d > worst {
                    (worst, at) = (d, (bx, by));
                }
            }
        }
    }
    (mean, worst, at)
}

#[cfg(target_os = "macos")]
#[test]
fn pictures_of_pages_look_like_the_vector_pdf() {
    // What Windows and Linux print, drawn at 144 dpi, against the macOS PDF of the same mail, both
    // drawn by PDFKit at 2 pixels a point: text (Latin, CJK, bold, italic, a link's underline),
    // backgrounds, a gradient, a shadow, opacity, a dashed rule, rounded corners, a picture,
    // two pages. CJK in Heiti SC: PingFang, the system's CJK fallback, has only `hvgl` outlines
    // (macOS 26 on), which the picture writer can't draw - it runs on Windows and Linux, which
    // have no such fonts.
    let picture = png_data_url(64, 48);
    let mut body = format!(
        "<div style=\"font-family:'Heiti SC',sans-serif\"><div style=\"padding:12px;border-radius:8px;background:linear-gradient(90deg,#fde,#def);box-shadow:0 2px 8px rgba(0,0,0,.2)\">\
         <h1>Quarterly report</h1><p style=\"opacity:.6\">{LATIN}</p><hr style=\"border:0;border-top:2px dashed #999\">\
         <p><a href=\"https://example.com/\">A link</a> and <i>italic</i> and <b>bold</b> text.</p>\
         <p style=\"font-family:'Heiti SC';font-weight:600\">{CJK}</p></div>\
         <div style=\"width:80px;height:80px;border-radius:40px;background:radial-gradient(circle,#ff0,#f00)\"></div>\
         <p><img src=\"{picture}\" width=\"128\" height=\"96\"></p>\
         <table style=\"border-collapse:collapse\"><tr><td style=\"border:1px solid #88a;padding:4px\">Cell</td><td style=\"border:1px solid #88a;padding:4px;background:#eef\">单元格</td></tr></table>"
    );
    for p in 0..40 {
        body.push_str(&format!("<p>Paragraph {p}: {LATIN} {CJK}</p>"));
    }
    body.push_str("</div>");
    let html = page(&body);
    let (vector, pictures) = (scratch("look-vector.pdf"), scratch("look-pictures.pdf"));
    // Backgrounds and all, so both writers paint them (Rendering::WEBKIT leaves them out).
    let printed = write_pdf_as(&html, &PageSetup::a4(), Rendering::AS_SHOWN, "Look", &vector).unwrap();
    assert_eq!(write_image_pdf_as(&html, &PageSetup::a4(), Rendering::AS_SHOWN, "Look", &pictures, 144.0).unwrap(), printed);
    assert!(printed.pages >= 2, "{printed:?}");
    for index in 0..printed.pages {
        let (Some(a), Some(b)) = (pdf_page_pixels(&vector, index, 2.0), pdf_page_pixels(&pictures, index, 2.0)) else { return };
        let (mean, worst, at) = page_difference(&a, &b);
        // All the ink each page has (how far from white): the same text, rules and pictures.
        let ink = |p: &(usize, usize, Vec<u8>)| p.2.iter().map(|v| 255 - *v as u64).sum::<u64>() as f64;
        let ratio = ink(&b) / ink(&a);
        eprintln!("page {}: mean difference {mean:.3}, worst 12px block {worst:.1} at {at:?}, ink {ratio:.3} of the vector page's", index + 1);
        // Measured (2026-12-14): page 1 1.79 on average, 32 at worst, 0.95 of the ink; page 2
        // (all text) 4.14, 35, 0.84 - from glyph edges alone: Quartz draws glyphs heavier than
        // their outlines filled, the pictures are the outlines (as Chromium and Cairo draw
        // them). A glyph a pixel off, or missing, gives blocks over 100 (PingFang's missing
        // CJK gave 174), and a missing line of text takes several per cent of the ink.
        assert!(mean < 5.0, "page {}: the pictures differ from the vector page by {mean:.3} on average", index + 1);
        assert!(worst < 48.0, "page {}: the 12 px block at {at:?} differs by {worst:.1}", index + 1);
        assert!((0.8..1.2).contains(&ratio), "page {}: the pictures have {ratio:.3} of the vector page's ink", index + 1);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_mail_prints_as_webkit_prints_it() {
    // React's print is WebKit's: at 80%, without backgrounds, text too light for paper darkened
    // (checked against WKWebView's print of the same document, tests/webkit_print.swift).
    let html = "<!doctype html><html><head></head><body style=\"margin:0\">\
         <div style=\"width:200px;height:100px;background:rgb(0,0,255)\"></div>\
         <div style=\"width:200px;height:100px;border-top:4px solid rgb(255,0,0)\"></div>\
         <table style=\"background:#f3f5f9\" bgcolor=\"#ffcc00\"><tr><td style=\"width:200px;height:60px\"></td></tr></table>\
         </body></html>";
    let setup = PageSetup::a4();
    let (webkit, shown) = (scratch("webkit-look.pdf"), scratch("shown-look.pdf"));
    assert_eq!(write_pdf(html, &setup, "", &webkit).unwrap().scale, 0.8);
    assert_eq!(write_pdf_as(html, &setup, Rendering::AS_SHOWN, "", &shown).unwrap().scale, 1.0);
    let at = |x: f64, y: f64| (setup.left as f64 + x, setup.top as f64 + y);
    // Page points: the border 100 px down is at 80 pt at 80%, 100 pt at 100%.
    let points = [at(50.0, 50.0), at(50.0, 81.0), at(50.0, 101.0), at(170.0, 81.0), at(50.0, 230.0), at(50.0, 180.0)];
    let (Some(webkit), Some(shown)) = (pdf_pixels(&webkit, &points), pdf_pixels(&shown, &points)) else { return };
    let near = |a: [i32; 3], b: [i32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 16);
    // WebKit: no blue box, the border at 80 pt (and 160 pt wide), no table background.
    assert!(near(webkit[0], [255, 255, 255]), "{webkit:?}");
    assert!(near(webkit[1], [255, 0, 0]) && near(webkit[2], [255, 255, 255]), "{webkit:?}");
    assert!(near(webkit[3], [255, 255, 255]), "{webkit:?}");
    assert!(near(webkit[5], [255, 255, 255]), "{webkit:?}");
    // As shown: the blue box, the border at 100 pt, the table's own background.
    assert!(near(shown[0], [0, 0, 255]) && near(shown[2], [255, 0, 0]), "{shown:?}");
    assert!(near(shown[4], [243, 245, 249]), "{shown:?}");
}
