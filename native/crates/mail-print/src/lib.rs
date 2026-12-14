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
    /// The scale the document was printed at: 1, or less when its body is wider than the page
    /// (it is then scaled down to fit).
    pub scale: f32,
}

/// Lays `html` out on `setup`'s pages and writes them to a PDF at `out` (replacing any file
/// there), with `title` as the document's title.
///
/// The document is the complete print document: its own `<style>`, its pictures inlined as
/// `data:` URLs. Remote content is never loaded. Takes as long as laying the mail out in the
/// reader plus writing the pages; call it off the main thread.
///
/// macOS writes a vector PDF; elsewhere it is a PDF of page pictures at [`PRINT_DPI`]
/// ([`write_image_pdf`]).
pub fn write_pdf(html: &str, setup: &PageSetup, title: &str, out: &Path) -> Result<Printed, String> {
    #[cfg(target_os = "macos")]
    {
        let paged = Paged::new(html, setup)?;
        macos::write_pdf(&paged.laid.scene, &paged.extents, &paged.ends, paged.fit, setup, title, out)?;
        Ok(paged.printed())
    }
    #[cfg(not(target_os = "macos"))]
    write_image_pdf(html, setup, title, out, PRINT_DPI)
}

/// Lays `html` out on `setup`'s pages and writes them to a PDF at `out` as pictures drawn at
/// `dpi` dots per inch (`raster.rs`), with `title` as the document's title. What Linux hands
/// to the print portal, and [`write_pdf`] elsewhere than macOS.
pub fn write_image_pdf(html: &str, setup: &PageSetup, title: &str, out: &Path, dpi: f32) -> Result<Printed, String> {
    let paged = Paged::new(html, setup)?;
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
    fn new(html: &str, setup: &PageSetup) -> Result<Paged, String> {
        let (width, height) = setup.content_size();
        if !(width >= 1.0 && height >= 1.0 && setup.width.is_finite() && setup.height.is_finite()) {
            return Err(format!("the page {setup:?} leaves no room inside its margins"));
        }
        let laid = lay_out(html, width);
        // A body wider than the page is scaled down to fit it.
        let fit = if laid.width > width as f64 + 0.5 { width as f64 / laid.width } else { 1.0 };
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

/// Lays `html` out in a column `width` px wide, light, without remote content.
fn lay_out(html: &str, width: f32) -> Laid {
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
    Laid { scene: document.scene(), width: layout.content_width as f64, height: layout.content_height as f64 }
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
        let laid = lay_out(&html, width);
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
