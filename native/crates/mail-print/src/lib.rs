//! Prints a mail: a complete HTML document (the print document the reader builds for its
//! 打印 / PDF action) laid out by the native reader's renderer and written as a paginated, vector
//! PDF, without a WebView or a browser.
//!
//! # How
//!
//! 1. **Layout.** The document is laid out by [`MailDocument`] (the reader's Blitz layout) as one
//!    column as wide as the page's margin box, in the light appearance, with remote content
//!    blocked (no fetcher): `data:` pictures and fonts load, nothing else. A body wider than the
//!    column even after the reader's own zoom-to-fit is scaled down to fit the page width, so
//!    nothing is cut off at the right edge. One CSS px is one PDF point, as WebKit prints at
//!    100%.
//! 2. **Paging.** The recorded scene is cut into pages of the margin box's height. A page ends
//!    at the lowest position above its bottom edge that no line of text crosses (each glyph run
//!    is a line, from its font's ascent to its descent); pictures are kept whole too while that
//!    leaves the page at least half full (see `paginate.rs`).
//! 3. **Drawing** (macOS). Each page is a CoreGraphics PDF page of the full paper size; the
//!    commands that reach into the page are replayed in its margin box, clipped to it. Fills,
//!    strokes, clips and layers (opacity, blend modes) are Quartz paths and transparency
//!    groups, pictures are Quartz images (each embedded once, whatever the number of pages
//!    showing it), gradients Quartz gradients. Text is drawn by CoreText with the very faces
//!    the layout used (the same font file, the face of a collection the layout picked, at the
//!    layout's variation coordinates), so Quartz embeds font subsets with their character maps
//!    and the text can be selected, searched and copied (see `macos/fonts.rs`).
//!
//! What the PDF draws differently from the reader:
//! - a gradient with transparency keeps vector colours but its alpha is a soft-mask picture
//!   (Quartz drops a gradient's alpha in a PDF); a conic gradient is its first colour;
//! - an outer `box-shadow` is a Quartz shadow (which Quartz stores as a picture); an inset one
//!   is not drawn;
//! - a mask layer clips by its shape only, and CSS `filter` / `backdrop-filter` are ignored;
//! - links are not clickable (the layout gives no link rectangles to annotate);
//! - SVG pictures are vector shapes, which pages cut like backgrounds.
//!
//! The document is created and dropped inside [`write_pdf`], so it can run on any thread.
//!
//! # Windows and Linux
//!
//! Without Quartz the pages are drawn as pictures (`raster.rs`, tiny-skia), at the printer's
//! resolution (at most [`PRINT_DPI`]) from the same layout and paging:
//! - Windows ([`windows`]): the system's print dialog (`PrintDlgEx`), then the pages are laid
//!   out on the chosen printer's paper and sent to it through GDI, as WebView2's `print()`
//!   prints;
//! - Linux ([`linux`]): the print portal's dialog (`org.freedesktop.portal.Print`,
//!   `PreparePrint`: the GTK print dialog WebKitGTK shows), then a PDF of the pages on the
//!   chosen paper, handed to the portal's `Print`;
//! - [`write_pdf`] writes such a PDF of pictures ([`write_image_pdf`]).
//!
//! Text printed that way is pictures of its glyphs: as sharp as the printer prints, but a PDF
//! saved from the dialog has no text to select.

mod image_pdf;
mod paginate;
mod raster;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
pub mod windows;

use std::path::Path;
use std::sync::Arc;

use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, ResourcePolicy};

/// The highest resolution pages are drawn at for a printer, in dots per inch (A4 at 300 dpi is
/// a 2480 × 3508 picture, 35 MB while it is drawn).
pub const PRINT_DPI: f32 = 300.0;

/// A page in PDF points (1 CSS px of the document = 1 pt, as WebKit prints at 100%).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSetup {
    pub width: f32,
    pub height: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl PageSetup {
    /// A4 with AppKit's default margins (`NSPrintInfo`: 72 pt left and right, 90 pt top and
    /// bottom).
    pub fn a4() -> Self {
        Self { width: 595.28, height: 841.89, top: 90.0, right: 72.0, bottom: 90.0, left: 72.0 }
    }

    /// US Letter with AppKit's default margins.
    pub fn letter() -> Self {
        Self { width: 612.0, height: 792.0, top: 90.0, right: 72.0, bottom: 90.0, left: 72.0 }
    }

    /// macOS: `NSPrintInfo.sharedPrintInfo`'s paper size and its four margins (the default
    /// printer's paper, or the one the user last chose). Margins that are all 0 (what macOS 27
    /// gives without a printer set up) are replaced by AppKit's classic ones, those of
    /// [`a4`](Self::a4). A4 when it gives no usable page (less than an inch either way inside
    /// the margins). Elsewhere [`a4`](Self::a4).
    pub fn system() -> Self {
        #[cfg(target_os = "macos")]
        if let Some(setup) = macos::system_page_setup() {
            return setup;
        }
        Self::a4()
    }

    /// The margin box's width and height.
    fn content_size(&self) -> (f32, f32) {
        (self.width - self.left - self.right, self.height - self.top - self.bottom)
    }

    /// The paper `width` × `height` points (a printer's), with [`a4`](Self::a4)'s margins, but
    /// never less than `least` on any side (what the printer can't print on).
    pub fn paper(width: f32, height: f32, least: [f32; 4]) -> Self {
        let a4 = Self::a4();
        Self {
            width,
            height,
            top: a4.top.max(least[0]),
            right: a4.right.max(least[1]),
            bottom: a4.bottom.max(least[2]),
            left: a4.left.max(least[3]),
        }
    }
}

/// What [`write_pdf`] wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Printed {
    pub pages: usize,
    /// The scale the document was printed at (document px to points): [`Rendering::shrink`]'s,
    /// or less when its body is wider than that (it is then scaled down to fit).
    pub scale: f32,
}

/// How the mail is put on paper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rendering {
    /// Backgrounds (colours and pictures) printed, and text in its own colour. Without them
    /// the text too light to read on white paper is darkened, as WebKit does
    /// (`adjustColorForVisibilityOnBackground` in its economy print mode).
    pub backgrounds: bool,
    /// The document is laid out this many times as wide as the margin box and printed scaled
    /// down by as much (WebKit's `printingMinimumShrinkFactor`, 1.25: a mail prints at 80%).
    pub shrink: f64,
    /// A wider body is scaled down until this many times (WebKit's
    /// `printingMaximumShrinkFactor`, 2); what is wider still is cut at the margin.
    pub max_shrink: f64,
}

impl Rendering {
    /// What WebKit prints when a page calls `print()` (React's 打印 / PDF): at 80%, without
    /// backgrounds, light text darkened. What [`write_pdf`] prints.
    pub const WEBKIT: Rendering = Rendering { backgrounds: false, shrink: 1.25, max_shrink: 2.0 };
    /// As the reader shows the mail: at 100% (scaled down only to fit), backgrounds and all.
    pub const AS_SHOWN: Rendering = Rendering { backgrounds: true, shrink: 1.0, max_shrink: f64::INFINITY };
}

/// Lays `html` out on `setup`'s pages and writes them to a PDF at `out` (replacing any file
/// there), with `title` as the document's title.
///
/// The document is the complete print document: its own `<style>`, its pictures inlined as
/// `data:` URLs. Remote content is never loaded. Takes as long as laying the mail out in the
/// reader plus writing the pages; call it off the main thread.
///
/// macOS writes a vector PDF; elsewhere it is a PDF of page pictures at [`PRINT_DPI`]
/// ([`write_image_pdf`]). Printed as [`Rendering::WEBKIT`].
pub fn write_pdf(html: &str, setup: &PageSetup, title: &str, out: &Path) -> Result<Printed, String> {
    write_pdf_as(html, setup, Rendering::WEBKIT, title, out)
}

/// [`write_pdf`], put on paper as `rendering` says.
pub fn write_pdf_as(html: &str, setup: &PageSetup, rendering: Rendering, title: &str, out: &Path) -> Result<Printed, String> {
    #[cfg(target_os = "macos")]
    {
        let paged = Paged::new(html, setup, rendering)?;
        macos::write_pdf(&paged.laid.scene, &paged.extents, &paged.ends, paged.fit, setup, title, out)?;
        Ok(paged.printed())
    }
    #[cfg(not(target_os = "macos"))]
    write_image_pdf_as(html, setup, rendering, title, out, PRINT_DPI)
}

/// Lays `html` out on `setup`'s pages and writes them to a PDF at `out` as pictures drawn at
/// `dpi` dots per inch (`raster.rs`), with `title` as the document's title. What Linux hands
/// to the print portal, and [`write_pdf`] elsewhere than macOS. Printed as
/// [`Rendering::WEBKIT`].
pub fn write_image_pdf(html: &str, setup: &PageSetup, title: &str, out: &Path, dpi: f32) -> Result<Printed, String> {
    write_image_pdf_as(html, setup, Rendering::WEBKIT, title, out, dpi)
}

/// [`write_image_pdf`], put on paper as `rendering` says.
pub fn write_image_pdf_as(html: &str, setup: &PageSetup, rendering: Rendering, title: &str, out: &Path, dpi: f32) -> Result<Printed, String> {
    let paged = Paged::new(html, setup, rendering)?;
    let pages = paged.pictures(setup, dpi).map(|page| page.map(|picture| (setup.width, setup.height, picture)));
    image_pdf::write(pages, title, out)?;
    Ok(paged.printed())
}

/// A document laid out and cut into pages.
struct Paged {
    laid: Laid,
    extents: Vec<Option<paginate::Band>>,
    /// Where each page ends in the document (its px).
    ends: Vec<f64>,
    /// The scale it prints at (see [`Printed::scale`]).
    fit: f64,
}

impl Paged {
    fn new(html: &str, setup: &PageSetup, rendering: Rendering) -> Result<Paged, String> {
        let (width, height) = setup.content_size();
        if !(width >= 1.0 && height >= 1.0 && setup.width.is_finite() && setup.height.is_finite()) {
            return Err(format!("the page {setup:?} leaves no room inside its margins"));
        }
        let column = width as f64 * rendering.shrink.max(1.0);
        let laid = lay_out(html, column as f32, rendering.backgrounds);
        // A body wider than the column is scaled down to fit the page, up to the limit.
        let widest = if laid.width > column + 0.5 { laid.width.min(width as f64 * rendering.max_shrink.max(1.0)) } else { column };
        let fit = width as f64 / widest;
        let extents = paginate::extents(&laid.scene);
        let ends = paginate::page_ends(&paginate::bands(&extents), laid.height, height as f64 / fit);
        Ok(Paged { laid, extents, ends, fit })
    }

    fn printed(&self) -> Printed {
        Printed { pages: self.ends.len(), scale: self.fit as f32 }
    }

    /// Each page drawn as a picture of the whole sheet at `dpi`, one after another (each is
    /// dropped before the next is drawn when the caller drops it).
    fn pictures<'a>(&'a self, setup: &'a PageSetup, dpi: f32) -> impl Iterator<Item = Result<tiny_skia::Pixmap, String>> + 'a {
        let mut cache = raster::Cache::default();
        let dots = dpi as f64 / 72.0;
        let mut top = 0.0;
        self.ends.iter().map(move |&end| {
            let page = raster::draw_page(&self.laid.scene, &self.extents, top, end, self.fit, setup, dots, &mut cache);
            top = end;
            page.ok_or_else(|| format!("a page of {setup:?} at {dpi} dpi is too large to draw"))
        })
    }
}

/// The number of pages of the PDF at `path`; `None` when it can't be read as a PDF. Elsewhere
/// than macOS only a PDF of pictures this crate wrote is read (its page tree's count).
pub fn pdf_page_count(path: &Path) -> Option<usize> {
    #[cfg(target_os = "macos")]
    return macos::pdf_page_count(path);
    #[cfg(not(target_os = "macos"))]
    image_pdf::page_count(path)
}

/// Shows the system print panel for the PDF at `pdf` (as written by [`write_pdf`]: each page a
/// whole sheet with its margins), printed at 100% and turned to fit the paper, with
/// `job_title` as the job's name. It is a sheet on the key window (or the main window), else an
/// application-modal panel. Call it on the main thread, in an app that runs AppKit; it returns
/// once the sheet is shown (or, without a window, once the modal panel is dismissed). The file
/// must stay until then.
#[cfg(target_os = "macos")]
pub fn show_print_panel(pdf: &Path, job_title: &str) -> Result<(), String> {
    macos::show_print_panel(pdf, job_title)
}

/// A document laid out for printing.
struct Laid {
    scene: Arc<waftmail_mail_html::Scene>,
    /// The painted content's size, in the document's px.
    width: f64,
    height: f64,
}

/// Lays `html` out in a column `width` px wide, light, without remote content; without
/// `backgrounds`, none are drawn and text too light for white paper is darkened.
fn lay_out(html: &str, width: f32, backgrounds: bool) -> Laid {
    let html = if backgrounds { std::borrow::Cow::Borrowed(html) } else { std::borrow::Cow::Owned(without_backgrounds(html)) };
    let html = html.as_ref();
    let policy = ResourcePolicy {
        allow_remote: false,
        column_width: width,
        // `srcset` candidates for a printer: the sharpest of those a display of twice the
        // density gets, as WebKit picks for a Retina screen.
        display_density: 2.0,
        ..Default::default()
    };
    let mut document = MailDocument::new(
        html,
        MailDocumentOptions { appearance: Appearance::Light, policy, fetcher: None, on_resource: Arc::new(|| {}) },
    );
    // `data:` resources are answered while the document is parsed; a picture or font applied
    // can only add more (a font's own `data:` URL), so this settles in a few rounds.
    let mut layout = document.layout(width);
    for _ in 0..4 {
        if !document.poll_resources() {
            break;
        }
        layout = document.layout(width);
    }
    let mut scene = document.scene();
    if !backgrounds {
        let mut legible = (*scene).clone();
        for command in &mut legible.commands {
            if let waftmail_mail_html::RenderCommand::GlyphRun(run) = command {
                if let waftmail_mail_html::Paint::Solid(colour) = &mut run.brush {
                    *colour = legible_on_paper(*colour);
                }
            }
        }
        scene = Arc::new(legible);
    }
    Laid { scene, width: layout.content_width as f64, height: layout.content_height as f64 }
}

/// WebKit's print without backgrounds: a stylesheet that takes every element's background
/// colour and pictures away (put first in the document's head, `!important` over the mail's
/// own and inline styles).
fn without_backgrounds(html: &str) -> String {
    const STYLE: &str = "<style>*,*::before,*::after{background-color:transparent!important;background-image:none!important}</style>";
    let lower = html.to_ascii_lowercase();
    let at = lower
        .find("<head")
        .and_then(|head| lower[head..].find('>').map(|end| head + end + 1))
        .or_else(|| lower.find("<body"))
        .or_else(|| lower.find("<!doctype").and_then(|d| lower[d..].find('>').map(|end| d + end + 1)))
        .unwrap_or(0);
    format!("{}{STYLE}{}", &html[..at], &html[at..])
}

/// WebKit's `adjustColorForVisibilityOnBackground` against white paper: a text colour within
/// 255 (the squared distance of its sRGB bytes, 65025) of white is darkened (`Color::darkened`:
/// each channel times (v - 0.33) / v, v the largest).
fn legible_on_paper(colour: waftmail_mail_html::peniko::Color) -> waftmail_mail_html::peniko::Color {
    let [r, g, b, a] = colour.components;
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as i32;
    let distance = |x: i32, y: i32, z: i32| x * x + y * y + z * z;
    let (rb, gb, bb) = (byte(r), byte(g), byte(b));
    let from_white = distance(255 - rb, 255 - gb, 255 - bb);
    if from_white > 65025 || from_white >= distance(rb, gb, bb) {
        return colour;
    }
    let v = r.max(g).max(b);
    let multiplier = if v > 0.0 { ((v - 0.33) / v).max(0.0) } else { 0.0 };
    // As WebKit stores the result: sRGB bytes.
    let quantised = |c: f32| (c * multiplier * 255.0).round() / 255.0;
    waftmail_mail_html::peniko::Color::new([quantised(r), quantised(g), quantised(b), a])
}

#[cfg(test)]
mod print_like_webkit {
    use super::*;
    use waftmail_mail_html::peniko::Color;

    fn bytes(c: Color) -> [u8; 3] {
        let [r, g, b, _] = c.components;
        [(r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8]
    }

    #[test]
    fn text_too_light_for_paper_is_darkened_as_webkit_does() {
        let rgb = |r: u8, g: u8, b: u8| Color::from_rgb8(r, g, b);
        // #8a8f98 (within 255 of white): times (0.596 - 0.33) / 0.596.
        assert_eq!(bytes(legible_on_paper(rgb(0x8a, 0x8f, 0x98))), [62, 64, 68]);
        assert_eq!(bytes(legible_on_paper(rgb(255, 255, 255))), [171, 171, 171]);
        // Dark enough already: as it is.
        for c in [rgb(0x55, 0x58, 0x63), rgb(0x18, 0x18, 0x1c), rgb(0, 0, 238), rgb(255, 0, 0)] {
            assert_eq!(legible_on_paper(c), c);
        }
        // Its alpha kept.
        assert_eq!(legible_on_paper(Color::new([1.0, 1.0, 1.0, 0.5])).components[3], 0.5);
    }

    #[test]
    fn the_backgrounds_rule_goes_first_in_the_head() {
        let rule = "<style>*,*::before,*::after{background-color:transparent!important;background-image:none!important}</style>";
        assert_eq!(
            without_backgrounds("<!doctype html><html lang=\"en\"><HEAD><title>x</title></HEAD><body>y</body></html>"),
            format!("<!doctype html><html lang=\"en\"><HEAD>{rule}<title>x</title></HEAD><body>y</body></html>")
        );
        assert_eq!(without_backgrounds("<!doctype html><body>y</body>"), format!("<!doctype html>{rule}<body>y</body>"));
        assert_eq!(without_backgrounds("<p>y</p>"), format!("{rule}<p>y</p>"));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// The long document of the integration tests, laid out: every page end leaves its lines
    /// whole, and each page but the last is at least half full.
    #[test]
    fn long_mail_pages_end_between_lines() {
        let html = long_mail();
        let setup = PageSetup::a4();
        let (width, height) = setup.content_size();
        let laid = lay_out(&html, width, true);
        assert!(laid.height > 3.0 * height as f64, "{}", laid.height);
        let extents = paginate::extents(&laid.scene);
        let bands = paginate::bands(&extents);
        let lines: Vec<_> = bands.iter().filter(|b| b.holds == paginate::Holds::Text).collect();
        assert!(lines.len() > 120, "{} lines", lines.len());
        let ends = paginate::page_ends(&bands, laid.height, height as f64);
        assert!(ends.len() >= 4, "{ends:?}");
        let mut top = 0.0;
        for end in &ends[..ends.len() - 1] {
            assert!(end - top <= height as f64 + 0.01 && end - top >= height as f64 / 2.0, "{ends:?}");
            for line in &lines {
                assert!(line.bottom <= end + 0.01 || line.top >= end - 0.01, "{line:?} cut at {end}");
            }
            top = *end;
        }
    }

    fn long_mail() -> String {
        let mut body = String::new();
        for p in 0..120 {
            let words: Vec<String> = (0..18).map(|w| format!("w{p:03}x{w:02}")).collect();
            body.push_str(&format!("<p>{}</p>", words.join(" ")));
        }
        format!("<!doctype html><html><body style=\"margin:0;font:14px/1.5 -apple-system, sans-serif\">{body}</body></html>")
    }
}
