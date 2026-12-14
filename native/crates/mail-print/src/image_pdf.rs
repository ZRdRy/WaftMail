//! A PDF whose pages are pictures (`raster.rs`): what [`crate::write_pdf`] writes where there
//! is no Quartz, and the document Linux hands to the print portal. Each page is one opaque RGB
//! picture covering its whole sheet, Flate-compressed, in a PDF 1.4 file with the mail's
//! subject as its title.

use std::io::{BufWriter, Seek, Write};
use std::path::Path;

use flate2::write::ZlibEncoder;
use flate2::Compression;
use tiny_skia::Pixmap;

/// Writes the pages `pages` gives (a sheet's size in points and its picture), in order, to a
/// PDF at `out`. Returns the number of pages.
pub(crate) fn write(pages: impl Iterator<Item = Result<(f32, f32, Pixmap), String>>, title: &str, out: &Path) -> Result<usize, String> {
    let file = std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut pdf = Writer { out: BufWriter::new(file), offsets: Vec::new() };
    let failed = |e: std::io::Error| format!("{}: {e}", out.display());
    pdf.out.write_all(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n").map_err(failed)?;
    // 1: the catalog, 2: the page tree, 3: the document information; then three objects a page.
    pdf.offsets = vec![0; 3];
    let mut kids = Vec::new();
    for (index, page) in pages.enumerate() {
        let (width, height, pixmap) = page?;
        let first = 4 + 3 * index;
        let (image, content, page) = (first, first + 1, first + 2);
        let (w, h) = (pixmap.width(), pixmap.height());
        let mut rgb = ZlibEncoder::new(Vec::new(), Compression::new(6));
        let mut row = Vec::with_capacity(w as usize * 3);
        for line in pixmap.data().chunks_exact(w as usize * 4) {
            row.clear();
            // Opaque (drawn on white paper), so the premultiplied colour is the colour.
            for p in line.chunks_exact(4) {
                row.extend_from_slice(&p[..3]);
            }
            rgb.write_all(&row).map_err(failed)?;
        }
        let rgb = rgb.finish().map_err(failed)?;
        pdf.object(
            image,
            format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>", rgb.len()).as_bytes(),
            Some(&rgb),
        )
        .map_err(failed)?;
        let draw = format!("q {} 0 0 {} 0 0 cm /I Do Q\n", number(width), number(height));
        pdf.object(content, format!("<< /Length {} >>", draw.len()).as_bytes(), Some(draw.as_bytes())).map_err(failed)?;
        pdf.object(
            page,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /XObject << /I {image} 0 R >> >> /Contents {content} 0 R >>",
                number(width),
                number(height)
            )
            .as_bytes(),
            None,
        )
        .map_err(failed)?;
        kids.push(page);
    }
    if kids.is_empty() {
        return Err("nothing to print".into());
    }
    let list: Vec<String> = kids.iter().map(|k| format!("{k} 0 R")).collect();
    pdf.object(2, format!("<< /Type /Pages /Kids [{}] /Count {} >>", list.join(" "), kids.len()).as_bytes(), None).map_err(failed)?;
    pdf.object(1, b"<< /Type /Catalog /Pages 2 0 R >>", None).map_err(failed)?;
    pdf.object(3, format!("<< /Title {} /Creator (Waft) /Producer (Waft) >>", text_string(title)).as_bytes(), None).map_err(failed)?;
    pdf.finish().map_err(failed)?;
    Ok(kids.len())
}

/// The page count of a PDF [`write`] wrote (its page tree's `/Count`); `None` for anything else.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn page_count(path: &Path) -> Option<usize> {
    let bytes = std::fs::read(path).ok()?;
    if !bytes.starts_with(b"%PDF-") {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    let tree = &text[text.rfind("<< /Type /Pages /Kids [")?..];
    let count = &tree[tree.find("/Count ")? + "/Count ".len()..];
    count.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

struct Writer {
    out: BufWriter<std::fs::File>,
    /// Each object's offset, by number - 1.
    offsets: Vec<u64>,
}

impl Writer {
    fn object(&mut self, number: usize, dictionary: &[u8], stream: Option<&[u8]>) -> std::io::Result<()> {
        if self.offsets.len() < number {
            self.offsets.resize(number, 0);
        }
        self.offsets[number - 1] = self.out.stream_position()?;
        write!(self.out, "{number} 0 obj\n")?;
        self.out.write_all(dictionary)?;
        if let Some(stream) = stream {
            self.out.write_all(b"\nstream\n")?;
            self.out.write_all(stream)?;
            self.out.write_all(b"\nendstream")?;
        }
        self.out.write_all(b"\nendobj\n")
    }

    fn finish(mut self) -> std::io::Result<()> {
        let xref = self.out.stream_position()?;
        write!(self.out, "xref\n0 {}\n0000000000 65535 f \n", self.offsets.len() + 1)?;
        for offset in &self.offsets {
            write!(self.out, "{offset:010} 00000 n \n")?;
        }
        write!(self.out, "trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n", self.offsets.len() + 1)?;
        self.out.flush()
    }
}

/// A number as PDF writes one (no exponent, at most four decimals).
fn number(value: f32) -> String {
    let text = format!("{:.4}", value);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A text string: UTF-16BE with its byte order mark, in hex.
fn text_string(text: &str) -> String {
    let mut hex = String::from("<FEFF");
    for unit in text.encode_utf16() {
        hex.push_str(&format!("{unit:04X}"));
    }
    hex.push('>');
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_titles_are_written_as_pdf_wants_them() {
        assert_eq!(number(595.28), "595.28");
        assert_eq!(number(612.0), "612");
        assert_eq!(number(0.5), "0.5");
        assert_eq!(text_string("Hi 你好"), "<FEFF0048006900204F60597D>");
    }

    #[test]
    fn each_page_is_one_picture_covering_its_sheet() {
        let dir = std::env::temp_dir().join(format!("waft-image-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("two.pdf");
        let page = |shade: u8| {
            let mut p = Pixmap::new(30, 40).unwrap();
            p.fill(tiny_skia::Color::from_rgba8(shade, shade, shade, 255));
            Ok((300.0f32, 400.0f32, p))
        };
        assert_eq!(write([page(255), page(10)].into_iter(), "季度 export", &out), Ok(2));
        let bytes = std::fs::read(&out).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(bytes.starts_with(b"%PDF-1.4") && text.trim_end().ends_with("%%EOF"));
        assert_eq!(text.matches("/Type /Page ").count(), 2);
        assert!(text.contains("/MediaBox [0 0 300 400]") && text.contains("/Count 2") && text.contains("/Width 30 /Height 40"));
        // The cross-reference table points at each object.
        // (Read from the bytes: the compressed pictures aren't text.)
        let tail = String::from_utf8_lossy(&bytes[bytes.len() - 40..]).into_owned();
        let xref: usize = tail.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        let table = std::str::from_utf8(&bytes[xref..]).unwrap();
        assert!(table.starts_with("xref\n0 10\n0000000000 65535 f \n"), "{table}");
        for (number, line) in table.lines().skip(3).take(9).enumerate() {
            let offset: usize = line[..10].parse().unwrap();
            let object = format!("{} 0 obj", number + 1);
            assert!(bytes[offset..].starts_with(object.as_bytes()), "{object} at {offset}");
        }
        assert_eq!(page_count(&out), Some(2));
        std::fs::write(dir.join("other.pdf"), b"%PDF-1.7\n1 0 obj << /Type /Catalog >> endobj").unwrap();
        assert_eq!(page_count(&dir.join("other.pdf")), None);
        assert_eq!(page_count(&dir.join("missing.pdf")), None);
        assert_eq!(write(std::iter::empty(), "", &out), Err("nothing to print".to_owned()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
