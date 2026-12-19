//! The icon of a file by its kind: a page in the kind's colour with the type written on it
//! (PDF, XLSX, ZIP…), for the reader's attachment rows and the compose window's chips. Drawn
//! from boxes and text: no image is decoded or kept for it.

use gpui::{div, prelude::*, px, Div, FontWeight, Rgba, SharedString};

/// What a file is, as far as its colour goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Pdf,
    Document,
    Sheet,
    Slides,
    Image,
    Archive,
    Audio,
    Video,
    Code,
    Text,
    Mail,
    Calendar,
    Program,
    Other,
}

impl Kind {
    /// The page's colour, the same on light and dark windows (the label on it is white).
    pub(crate) fn color(self) -> Rgba {
        let hex = match self {
            Kind::Pdf => 0xE5484D,
            Kind::Document => 0x2B7CD3,
            Kind::Sheet => 0x1F9D55,
            Kind::Slides => 0xE8762B,
            Kind::Image => 0x8E5BD9,
            Kind::Archive => 0xB7791F,
            Kind::Audio => 0xD6409F,
            Kind::Video => 0x5B5BD6,
            Kind::Code => 0x0F9B8E,
            Kind::Text => 0x6B7280,
            Kind::Mail => 0x3E63DD,
            Kind::Calendar => 0xD9480F,
            Kind::Program => 0x475569,
            Kind::Other => 0x64748B,
        };
        gpui::rgb(hex)
    }
}

fn kind_of_extension(ext: &str) -> Option<Kind> {
    Some(match ext {
        "pdf" | "ofd" | "xps" => Kind::Pdf,
        "doc" | "docx" | "docm" | "dot" | "dotx" | "rtf" | "odt" | "pages" | "wps" => Kind::Document,
        "xls" | "xlsx" | "xlsm" | "xlsb" | "csv" | "tsv" | "ods" | "numbers" | "et" => Kind::Sheet,
        "ppt" | "pptx" | "pps" | "ppsx" | "odp" | "key" | "dps" => Kind::Slides,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "bmp" | "tif" | "tiff" | "svg" | "ico" | "avif" | "psd" | "ai" => {
            Kind::Image
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "iso" => Kind::Archive,
        "mp3" | "wav" | "m4a" | "flac" | "aac" | "ogg" | "opus" | "wma" | "amr" => Kind::Audio,
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "wmv" | "flv" | "m4v" => Kind::Video,
        "xml" | "json" | "html" | "htm" | "yaml" | "yml" | "toml" | "js" | "ts" | "jsx" | "tsx" | "py" | "rs" | "go" | "java"
        | "c" | "h" | "cpp" | "cs" | "php" | "rb" | "swift" | "kt" | "sql" | "css" | "sh" | "bat" | "ps1" => Kind::Code,
        "txt" | "md" | "log" | "ini" | "conf" => Kind::Text,
        "eml" | "msg" | "mbox" => Kind::Mail,
        "ics" | "vcs" | "vcf" => Kind::Calendar,
        "exe" | "msi" | "dmg" | "pkg" | "apk" | "ipa" | "deb" | "rpm" | "appimage" | "jar" => Kind::Program,
        _ => return None,
    })
}

fn kind_of_mime(mime: &str) -> Option<(Kind, &'static str)> {
    let mime = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    Some(match mime.as_str() {
        "application/pdf" => (Kind::Pdf, "PDF"),
        "application/msword" => (Kind::Document, "DOC"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => (Kind::Document, "DOCX"),
        "application/vnd.ms-excel" => (Kind::Sheet, "XLS"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => (Kind::Sheet, "XLSX"),
        "application/vnd.ms-powerpoint" => (Kind::Slides, "PPT"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => (Kind::Slides, "PPTX"),
        "application/zip" | "application/x-zip-compressed" => (Kind::Archive, "ZIP"),
        "application/json" => (Kind::Code, "JSON"),
        "application/xml" | "text/xml" => (Kind::Code, "XML"),
        "text/html" => (Kind::Code, "HTML"),
        "text/csv" => (Kind::Sheet, "CSV"),
        "text/calendar" => (Kind::Calendar, "ICS"),
        "message/rfc822" => (Kind::Mail, "EML"),
        _ if mime.starts_with("image/") => (Kind::Image, "IMG"),
        _ if mime.starts_with("audio/") => (Kind::Audio, "AUD"),
        _ if mime.starts_with("video/") => (Kind::Video, "VID"),
        _ if mime.starts_with("text/") => (Kind::Text, "TXT"),
        _ => return None,
    })
}

/// The file's kind and the type written on its icon: its extension (four letters at most),
/// or what its media type says when the name has none, or `FILE`.
pub(crate) fn describe(filename: &str, mime: &str) -> (Kind, String) {
    let ext = filename
        .rsplit_once('.')
        .map(|(stem, ext)| (stem, ext.trim()))
        .filter(|(stem, ext)| !stem.is_empty() && (1..=8).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(|(_, ext)| ext.to_ascii_lowercase());
    match ext {
        Some(ext) => {
            let kind = kind_of_extension(&ext).or_else(|| kind_of_mime(mime).map(|(k, _)| k)).unwrap_or(Kind::Other);
            (kind, ext.chars().take(4).collect::<String>().to_ascii_uppercase())
        }
        None => match kind_of_mime(mime) {
            Some((kind, label)) => (kind, label.to_owned()),
            None => (Kind::Other, "FILE".to_owned()),
        },
    }
}

/// The icon, `height` tall: a page with a folded corner and the type along its foot.
pub(crate) fn file_icon(filename: &str, mime: &str, height: f32) -> Div {
    let (kind, label) = describe(filename, mime);
    let width = (height * 0.82).round();
    let fold = (height * 0.28).round();
    // Four letters fit the page's width; fewer are set a little larger.
    let size = (height * if label.chars().count() >= 4 { 0.235 } else { 0.27 }).max(6.);
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .rounded(px((height * 0.16).round()))
        .overflow_hidden()
        .bg(kind.color())
        .child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .size(px(fold))
                .rounded_bl(px((fold * 0.4).round()))
                .bg(gpui::rgba(0xffffff66)),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px((height * 0.14).round()))
                .flex()
                .justify_center()
                .text_size(px(size))
                .line_height(px((size * 1.2).round()))
                .font_weight(FontWeight::BOLD)
                .text_color(gpui::white())
                .child(SharedString::from(label)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_by_its_extension_then_its_media_type() {
        let d = |name: &str, mime: &str| describe(name, mime);
        assert_eq!(d("发票_26327000001.pdf", ""), (Kind::Pdf, "PDF".into()));
        assert_eq!(d("发票.OFD", "application/octet-stream"), (Kind::Pdf, "OFD".into()));
        assert_eq!(d("invoice.xml", "text/plain"), (Kind::Code, "XML".into()));
        assert_eq!(d("plan.final.XLSX", ""), (Kind::Sheet, "XLSX".into()));
        assert_eq!(d("photo.jpeg", ""), (Kind::Image, "JPEG".into()));
        assert_eq!(d("budget.numbers", ""), (Kind::Sheet, "NUMB".into()));
        // An extension nobody knows keeps its letters, coloured by the media type if that says more.
        assert_eq!(d("model.gltf", ""), (Kind::Other, "GLTF".into()));
        assert_eq!(d("scan.jfif", "image/jpeg"), (Kind::Image, "JFIF".into()));
        // No usable extension: the media type, or FILE.
        assert_eq!(d("README", "text/plain; charset=utf-8"), (Kind::Text, "TXT".into()));
        assert_eq!(d("报告", "application/pdf"), (Kind::Pdf, "PDF".into()));
        assert_eq!(d(".gitignore", ""), (Kind::Other, "FILE".into()));
        assert_eq!(d("v1.2 final copy", ""), (Kind::Other, "FILE".into()));
        assert_eq!(d("", ""), (Kind::Other, "FILE".into()));
    }
}
