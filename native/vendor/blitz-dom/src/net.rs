use blitz_traits::node_id::NodeId;
use selectors::context::QuirksMode;
use std::sync::atomic::Ordering as Ao;
use std::{
    io::Cursor,
    sync::{Arc, Mutex, atomic::AtomicUsize, mpsc::Sender},
};
use style::{
    font_face::{FontFaceSourceFormat, FontFaceSourceFormatKeyword, Source, SourceList},
    media_queries::MediaList,
    servo_arc::Arc as ServoArc,
    shared_lock::SharedRwLock,
    shared_lock::{Locked, SharedRwLockReadGuard},
    stylesheets::{
        CssRule, DocumentStyleSheet, ImportRule, Origin, Stylesheet, StylesheetInDocument,
        StylesheetLoader as ServoStylesheetLoader, UrlExtraData,
        import_rule::{ImportLayer, ImportSheet, ImportSupportsCondition},
    },
    values::{CssUrl, SourceLocation},
};

use blitz_traits::net::{AbortSignal, Bytes, NetHandler, NetProvider, Request};
use blitz_traits::shell::ShellProvider;

use parley::FontContext;
use url::Url;

use crate::text::FaceDescriptors;
pub use crate::text::FontFaceOverrides;
use crate::{document::DocumentEvent, util::ImageType};

pub(crate) fn stamped_request(url: Url, signal: Option<&AbortSignal>) -> Request {
    let mut req = Request::get(url);
    if let Some(sig) = signal {
        req = req.signal(sig.clone());
    }
    req
}

pub(crate) fn stylesheet_request(mut request: Request) -> Request {
    // Fetch's default Accept value for a request with the "style" destination.
    request
        .headers
        .insert("accept", "text/css,*/*;q=0.1".parse().unwrap());
    request
}

/// WAFTMAIL: Fetch's default Accept value for a request with the "image" destination, on
/// every image request (`<img>`, SVG `<image>`, `background-image` and `mask-image` layers).
/// A net provider can then tell an image from a font or a stylesheet, as a Content Security
/// Policy's `img-src` does: the mail reader lets remote images load and nothing else.
pub(crate) fn image_request(mut request: Request) -> Request {
    request.headers.insert(
        "accept",
        "image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5".parse().unwrap(),
    );
    request
}

#[derive(Clone, Debug)]
pub enum Resource {
    Image(ImageType, u32, u32, Arc<Vec<u8>>),
    #[cfg(feature = "svg")]
    Svg(ImageType, crate::node::SvgImageData),
    Css(DocumentStyleSheet),
    /// Stylesheet loaded for an `@import` rule, to be attached to the rule on the document thread
    ImportedCss(ServoArc<Locked<ImportRule>>, ServoArc<Stylesheet>),
    Font(Bytes, FontFaceOverrides),
    /// HTML fetched for an `<iframe>` element's `src`
    DocumentSrc(String),
    None,
}

pub(crate) struct ResourceHandler<T: Send + Sync + 'static> {
    doc_id: usize,
    request_id: usize,
    node_id: Option<NodeId>,
    tx: Sender<DocumentEvent>,
    shell_provider: Arc<dyn ShellProvider>,
    data: T,
}

impl<T: Send + Sync + 'static> ResourceHandler<T> {
    pub(crate) fn new(
        tx: Sender<DocumentEvent>,
        doc_id: usize,
        node_id: Option<NodeId>,
        shell_provider: Arc<dyn ShellProvider>,
        data: T,
    ) -> Self {
        static REQUEST_ID_COUNTER: AtomicUsize = AtomicUsize::new(0);
        Self {
            request_id: REQUEST_ID_COUNTER.fetch_add(1, Ao::Relaxed),
            doc_id,
            node_id,
            tx,
            shell_provider,
            data,
        }
    }

    pub(crate) fn boxed(
        tx: Sender<DocumentEvent>,
        doc_id: usize,
        node_id: Option<NodeId>,
        shell_provider: Arc<dyn ShellProvider>,
        data: T,
    ) -> Box<dyn NetHandler>
    where
        ResourceHandler<T>: NetHandler,
    {
        Box::new(Self::new(tx, doc_id, node_id, shell_provider, data)) as _
    }

    pub(crate) fn request_id(&self) -> usize {
        self.request_id
    }

    fn respond(&self, resolved_url: String, result: Result<Resource, String>) {
        let response = ResourceLoadResponse {
            request_id: self.request_id,
            node_id: self.node_id,
            resolved_url: Some(resolved_url),
            result,
        };
        let _ = self.tx.send(DocumentEvent::ResourceLoad(response));
        self.shell_provider.request_redraw();
    }
}

#[allow(unused)]
pub struct ResourceLoadResponse {
    pub request_id: usize,
    pub node_id: Option<NodeId>,
    pub resolved_url: Option<String>,
    pub result: Result<Resource, String>,
}

pub struct StylesheetHandler {
    pub source_url: Url,
    pub guard: SharedRwLock,
    pub net_provider: Arc<dyn NetProvider>,
    pub abort_signal: Option<AbortSignal>,
}

impl NetHandler for ResourceHandler<StylesheetHandler> {
    fn error(self: Box<Self>, url: String, error: String) {
        self.respond(url, Err(error));
    }

    fn bytes(self: Box<Self>, resolved_url: String, bytes: Bytes) {
        // NOTE(Nico): I don't *think* external stylesheets should have HTML entities escaped
        // let escaped_css = html_escape::decode_html_entities(css);

        let sheet = Stylesheet::from_bytes(
            &bytes,
            self.data.source_url.clone().into(),
            None,
            None,
            Origin::Author,
            ServoArc::new(self.data.guard.wrap(MediaList::empty())),
            self.data.guard.clone(),
            Some(&StylesheetLoader {
                tx: self.tx.clone(),
                doc_id: self.doc_id,
                net_provider: self.data.net_provider.clone(),
                shell_provider: self.shell_provider.clone(),
                abort_signal: self.data.abort_signal.clone(),
                import_depth: 0,
            }),
            None, // error_reporter
            QuirksMode::NoQuirks,
        );

        self.respond(
            resolved_url,
            Ok(Resource::Css(DocumentStyleSheet(ServoArc::new(sheet)))),
        );
    }
}

/// Maximum depth of nested `@import` rules. Imports nested deeper than this
/// are refused, preventing unbounded recursion (e.g. a stylesheet whose
/// resolved `@import` URL yields another stylesheet importing in turn, with
/// the URL growing geometrically at each level).
const MAX_IMPORT_DEPTH: usize = 16;

#[derive(Clone)]
pub(crate) struct StylesheetLoader {
    pub(crate) tx: Sender<DocumentEvent>,
    pub(crate) doc_id: usize,
    pub(crate) net_provider: Arc<dyn NetProvider>,
    pub(crate) shell_provider: Arc<dyn ShellProvider>,
    pub(crate) abort_signal: Option<AbortSignal>,
    /// Depth of `@import` nesting for the stylesheet this loader is parsing
    /// (0 for a top-level stylesheet)
    pub(crate) import_depth: usize,
}
impl ServoStylesheetLoader for StylesheetLoader {
    fn request_stylesheet(
        &self,
        url: CssUrl,
        location: SourceLocation,
        lock: &SharedRwLock,
        media: ServoArc<Locked<MediaList>>,
        supports: Option<ImportSupportsCondition>,
        layer: ImportLayer,
    ) -> ServoArc<Locked<ImportRule>> {
        // An `@import` whose URL does not parse (`url("http://[::1")`) has
        // nothing to fetch.
        let resolved = url.url().cloned();
        if self.import_depth >= MAX_IMPORT_DEPTH
            || !supports.as_ref().is_none_or(|s| s.enabled)
            || resolved.is_none()
        {
            return ServoArc::new(lock.wrap(ImportRule {
                url,
                stylesheet: ImportSheet::new_refused(),
                supports,
                layer,
                source_location: location,
            }));
        }

        let import = ImportRule {
            url,
            stylesheet: ImportSheet::new_pending(),
            supports,
            layer,
            source_location: location,
        };

        let url = resolved.expect("checked above");
        let import = ServoArc::new(lock.wrap(import));
        self.net_provider.fetch(
            self.doc_id,
            stylesheet_request(stamped_request(
                url.as_ref().clone(),
                self.abort_signal.as_ref(),
            )),
            ResourceHandler::boxed(
                self.tx.clone(),
                self.doc_id,
                None, // node_id
                self.shell_provider.clone(),
                NestedStylesheetHandler {
                    url: url.clone(),
                    loader: StylesheetLoader {
                        import_depth: self.import_depth + 1,
                        ..self.clone()
                    },
                    lock: lock.clone(),
                    media,
                    import_rule: import.clone(),
                    net_provider: self.net_provider.clone(),
                },
            ),
        );

        import
    }
}

struct NestedStylesheetHandler {
    loader: StylesheetLoader,
    lock: SharedRwLock,
    url: ServoArc<Url>,
    media: ServoArc<Locked<MediaList>>,
    import_rule: ServoArc<Locked<ImportRule>>,
    net_provider: Arc<dyn NetProvider>,
}

impl NetHandler for ResourceHandler<NestedStylesheetHandler> {
    fn bytes(self: Box<Self>, resolved_url: String, bytes: Bytes) {
        // NOTE(Nico): I don't *think* external stylesheets should have HTML entities escaped
        // let escaped_css = html_escape::decode_html_entities(css);

        let sheet = ServoArc::new(Stylesheet::from_bytes(
            &bytes,
            UrlExtraData(self.data.url.clone()),
            None,
            None,
            Origin::Author,
            self.data.media.clone(),
            self.data.lock.clone(),
            Some(&self.data.loader),
            None, // error_reporter
            QuirksMode::NoQuirks,
        ));

        // Fetch @font-face fonts
        fetch_font_face(
            self.tx.clone(),
            self.doc_id,
            self.node_id,
            &sheet,
            &self.data.net_provider,
            &self.shell_provider,
            &self.data.lock.read(),
            self.data.loader.abort_signal.as_ref(),
        );

        let import_rule = self.data.import_rule.clone();
        self.respond(resolved_url, Ok(Resource::ImportedCss(import_rule, sheet)))
    }
}

struct FontFaceHandler {
    format: FontFaceSourceFormatKeyword,
    overrides: FontFaceOverrides,
}
impl NetHandler for ResourceHandler<FontFaceHandler> {
    fn bytes(mut self: Box<Self>, resolved_url: String, bytes: Bytes) {
        let result = self.data.parse(bytes);
        self.respond(resolved_url, result)
    }
}
impl FontFaceHandler {
    fn parse(&mut self, bytes: Bytes) -> Result<Resource, String> {
        if self.format == FontFaceSourceFormatKeyword::None && bytes.len() >= 4 {
            self.format = match &bytes.as_ref()[0..4] {
                // WOFF (v1) files begin with 0x774F4646 ('wOFF' in ascii)
                // See: <https://w3c.github.io/woff/woff1/spec/Overview.html#WOFFHeader>
                #[cfg(feature = "woff")]
                b"wOFF" => FontFaceSourceFormatKeyword::Woff,
                // WOFF2 files begin with 0x774F4632 ('wOF2' in ascii)
                // See: <https://w3c.github.io/woff/woff2/#woff20Header>
                #[cfg(feature = "woff")]
                b"wOF2" => FontFaceSourceFormatKeyword::Woff2,
                // Opentype fonts with CFF data begin with 0x4F54544F ('OTTO' in ascii)
                // See: <https://learn.microsoft.com/en-us/typography/opentype/spec/otff#organization-of-an-opentype-font>
                b"OTTO" => FontFaceSourceFormatKeyword::Opentype,
                // Opentype fonts truetype outlines begin with 0x00010000
                // See: <https://learn.microsoft.com/en-us/typography/opentype/spec/otff#organization-of-an-opentype-font>
                &[0x00, 0x01, 0x00, 0x00] => FontFaceSourceFormatKeyword::Truetype,
                // Truetype fonts begin with 0x74727565 ('true' in ascii)
                // See: <https://developer.apple.com/fonts/TrueType-Reference-Manual/RM06/Chap6.html#ScalerTypeNote>
                b"true" => FontFaceSourceFormatKeyword::Truetype,
                _ => FontFaceSourceFormatKeyword::None,
            }
        }

        // Satisfy rustc's mutability linting with woff feature both enabled/disabled
        #[cfg(feature = "woff")]
        let mut bytes = bytes;

        match self.format {
            #[cfg(feature = "woff")]
            FontFaceSourceFormatKeyword::Woff => {
                #[cfg(feature = "tracing")]
                tracing::info!("Decompressing woff1 font");

                // Use wuff crate to decompress font
                let decompressed = wuff::decompress_woff1(&bytes).ok();

                if let Some(decompressed) = decompressed {
                    bytes = Bytes::from(decompressed);
                } else {
                    #[cfg(feature = "tracing")]
                    tracing::warn!("Failed to decompress woff1 font");
                }
            }
            #[cfg(feature = "woff")]
            FontFaceSourceFormatKeyword::Woff2 => {
                #[cfg(feature = "tracing")]
                tracing::info!("Decompressing woff2 font");

                // Use wuff crate to decompress font
                let decompressed = wuff::decompress_woff2(&bytes).ok();

                if let Some(decompressed) = decompressed {
                    bytes = Bytes::from(decompressed);
                } else {
                    #[cfg(feature = "tracing")]
                    tracing::warn!("Failed to decompress woff2 font");
                }
            }
            FontFaceSourceFormatKeyword::None => {
                // Should this be an error?
                return Ok(Resource::None);
            }
            _ => {}
        }

        Ok(Resource::Font(bytes, std::mem::take(&mut self.overrides)))
    }
}

/// Fetch the fonts of all `@font-face` rules in `sheet`
#[allow(clippy::too_many_arguments)]
pub(crate) fn fetch_font_face(
    tx: Sender<DocumentEvent>,
    doc_id: usize,
    node_id: Option<NodeId>,
    sheet: &Stylesheet,
    network_provider: &Arc<dyn NetProvider>,
    shell_provider: &Arc<dyn ShellProvider>,
    read_guard: &SharedRwLockReadGuard,
    abort_signal: Option<&AbortSignal>,
) {
    fetch_font_face_rules(
        sheet.contents(read_guard).rules(read_guard).iter(),
        tx,
        doc_id,
        node_id,
        network_provider,
        shell_provider,
        read_guard,
        abort_signal,
    )
}

/// Fetch the fonts of the `@font-face` rules among `rules`
#[allow(clippy::too_many_arguments)]
pub(crate) fn fetch_font_face_rules<'a>(
    rules: impl Iterator<Item = &'a CssRule>,
    tx: Sender<DocumentEvent>,
    doc_id: usize,
    node_id: Option<NodeId>,
    network_provider: &Arc<dyn NetProvider>,
    shell_provider: &Arc<dyn ShellProvider>,
    read_guard: &SharedRwLockReadGuard,
    abort_signal: Option<&AbortSignal>,
) {
    rules
        .filter_map(|rule| match rule {
            CssRule::FontFace(font_face) => {
                let descriptor = &font_face.read_with(read_guard).descriptors;
                let family = descriptor.font_family.as_ref()?;
                let src = descriptor.src.as_ref()?;
                // Capture the @font-face descriptors so the text backend can
                // register the font under the CSS-declared family name (and
                // weight / style) rather than whatever metadata the TTF reports.
                let overrides = FontFaceOverrides {
                    family_name: Some(family.name.to_string()),
                    descriptors: FaceDescriptors::from_rule(descriptor),
                };
                Some((src, overrides))
            }
            _ => None,
        })
        .for_each(|(source_list, overrides)| {
            if let Some((url, format)) = preferred_font_source(source_list) {
                network_provider.fetch(
                    doc_id,
                    stamped_request(url, abort_signal),
                    ResourceHandler::boxed(
                        tx.clone(),
                        doc_id,
                        node_id,
                        shell_provider.clone(),
                        FontFaceHandler { format, overrides },
                    ),
                );
            }
        })
}

/// The first source in an `@font-face` `src` list that is in a format we
/// support, with its resolved url and format.
fn preferred_font_source(source_list: &SourceList) -> Option<(Url, FontFaceSourceFormatKeyword)> {
    source_list.0.iter().find_map(|source| {
        let url_source = match source {
            Source::Url(url_source) => url_source,
            // TODO: support local fonts in @font-face
            Source::Local(_) => return None,
        };

        // A relative url with no base url to resolve against
        // yields None; skip the source instead of panicking
        let Some(url) = url_source.url.url() else {
            #[cfg(feature = "tracing")]
            tracing::warn!("Skipping @font-face source with unresolvable url");
            return None;
        };

        let format = match &url_source.format_hint {
            Some(FontFaceSourceFormat::Keyword(keyword)) => *keyword,
            Some(FontFaceSourceFormat::String(string)) => font_format_from_string(string),
            None => font_format_from_extension(url),
        };

        let supported = match format {
            FontFaceSourceFormatKeyword::None
            | FontFaceSourceFormatKeyword::Collection
            | FontFaceSourceFormatKeyword::Opentype
            | FontFaceSourceFormatKeyword::Truetype => true,
            FontFaceSourceFormatKeyword::Woff | FontFaceSourceFormatKeyword::Woff2 => {
                cfg!(feature = "woff")
            }
            FontFaceSourceFormatKeyword::EmbeddedOpentype
            | FontFaceSourceFormatKeyword::Svg
            | FontFaceSourceFormatKeyword::Unknown => false,
        };
        if !supported {
            #[cfg(feature = "tracing")]
            tracing::warn!("Skipping unsupported font of type {:?}", format);
            return None;
        }

        Some((url.as_ref().clone(), format))
    })
}

/// Map a `format("...")` string hint to a format. Besides the keywords, this
/// accepts the legacy `-variations` strings and the `ttf`/`otf` extensions.
fn font_format_from_string(format: &str) -> FontFaceSourceFormatKeyword {
    const FORMATS: &[(&str, FontFaceSourceFormatKeyword)] = &[
        ("collection", FontFaceSourceFormatKeyword::Collection),
        (
            "embedded-opentype",
            FontFaceSourceFormatKeyword::EmbeddedOpentype,
        ),
        ("opentype", FontFaceSourceFormatKeyword::Opentype),
        ("opentype-variations", FontFaceSourceFormatKeyword::Opentype),
        ("otf", FontFaceSourceFormatKeyword::Opentype),
        ("svg", FontFaceSourceFormatKeyword::Svg),
        ("truetype", FontFaceSourceFormatKeyword::Truetype),
        ("truetype-variations", FontFaceSourceFormatKeyword::Truetype),
        ("ttf", FontFaceSourceFormatKeyword::Truetype),
        ("woff", FontFaceSourceFormatKeyword::Woff),
        ("woff-variations", FontFaceSourceFormatKeyword::Woff),
        ("woff2", FontFaceSourceFormatKeyword::Woff2),
        ("woff2-variations", FontFaceSourceFormatKeyword::Woff2),
    ];
    FORMATS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(format))
        .map_or(FontFaceSourceFormatKeyword::Unknown, |(_, format)| *format)
}

/// Guess a font's format from the file extension of its url's path. Urls
/// with no known extension, such as `data:` urls, get
/// `FontFaceSourceFormatKeyword::None` and are sniffed from their bytes once
/// fetched.
fn font_format_from_extension(url: &Url) -> FontFaceSourceFormatKeyword {
    const EXTENSIONS: &[(&str, FontFaceSourceFormatKeyword)] = &[
        ("eot", FontFaceSourceFormatKeyword::EmbeddedOpentype),
        ("otf", FontFaceSourceFormatKeyword::Opentype),
        ("svg", FontFaceSourceFormatKeyword::Svg),
        ("ttc", FontFaceSourceFormatKeyword::Collection),
        ("ttf", FontFaceSourceFormatKeyword::Truetype),
        ("woff", FontFaceSourceFormatKeyword::Woff),
        ("woff2", FontFaceSourceFormatKeyword::Woff2),
    ];
    if url.cannot_be_a_base() {
        return FontFaceSourceFormatKeyword::None;
    }
    let file_name = url.path().rsplit('/').next().unwrap_or_default();
    let Some((_, extension)) = file_name.rsplit_once('.') else {
        return FontFaceSourceFormatKeyword::None;
    };
    EXTENSIONS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(extension))
        .map_or(FontFaceSourceFormatKeyword::None, |(_, format)| *format)
}

/// Handles HTML fetched for an `<iframe>` element's `src`
pub(crate) struct DocumentSrcHandler;

impl NetHandler for ResourceHandler<DocumentSrcHandler> {
    fn bytes(self: Box<Self>, resolved_url: String, bytes: Bytes) {
        let html = String::from_utf8_lossy(&bytes).into_owned();
        self.respond(resolved_url, Ok(Resource::DocumentSrc(html)));
    }
}

/// WAFTMAIL: the largest blank stand-in made for an undecodable image (64 MiB of RGBA).
const MAX_PLACEHOLDER_BYTES: usize = 64 << 20;

/// WAFTMAIL: the rows of a damaged PNG that decode, as RGBA with the rest transparent.
/// Interlaced PNGs come back blank at their real size, since their passes don't map to
/// whole rows.
fn partial_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    use png::{ColorType, Transformations};
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(
        Transformations::EXPAND | Transformations::STRIP_16 | Transformations::ALPHA,
    );
    decoder.ignore_checksums(true);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width, reader.info().height);
    let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if len == 0 || len > MAX_PLACEHOLDER_BYTES {
        return None;
    }
    let mut rgba = vec![0u8; len];
    if reader.info().interlaced {
        return Some((width, height, rgba));
    }
    let (color, _) = reader.output_color_type();
    let stride = width as usize * 4;
    let mut y = 0usize;
    while y < height as usize {
        let Ok(Some(row)) = reader.next_row() else { break };
        let out = &mut rgba[y * stride..(y + 1) * stride];
        match color {
            ColorType::Rgba => out.copy_from_slice(&row.data()[..stride]),
            ColorType::GrayscaleAlpha => {
                for (pixel, gray) in out.chunks_exact_mut(4).zip(row.data().chunks_exact(2)) {
                    pixel.copy_from_slice(&[gray[0], gray[0], gray[0], gray[1]]);
                }
            }
            _ => break,
        }
        y += 1;
    }
    Some((width, height, rgba))
}

pub struct ImageHandler {
    kind: ImageType,
    /// The document's font context, which SVG text uses
    #[cfg_attr(not(feature = "svg"), allow(dead_code))]
    font_ctx: Arc<Mutex<FontContext>>,
}
impl ImageHandler {
    pub fn new(kind: ImageType, font_ctx: Arc<Mutex<FontContext>>) -> Self {
        Self { kind, font_ctx }
    }
}

impl NetHandler for ResourceHandler<ImageHandler> {
    fn bytes(self: Box<Self>, resolved_url: String, bytes: Bytes) {
        let result = self.data.parse(bytes);
        self.respond(resolved_url, result)
    }

    /// WAFTMAIL: the document hears of a picture that failed to load, and shows the `<img>` as
    /// WebKit does (`broken_image`); upstream dropped the error, so it waited for ever.
    fn error(self: Box<Self>, url: String, error: String) {
        self.respond(url, Err(error));
    }
}

/// WAFTMAIL: the pixels of every picture decoded from the same bytes while one of them is
/// still shown, so documents showing the same picture (the cards of a conversation from one
/// sender, each a document) share one decoded copy. A document asks once per address anyway
/// (`pending_images`). It keeps nothing alive: an entry goes once no document holds its
/// pixels.
pub mod shared_decodes {
    use super::Bytes;
    use std::collections::HashMap;
    use std::hash::{BuildHasher, RandomState};
    use std::sync::{Arc, LazyLock, Mutex, Weak};

    /// Two 64-bit hashes with keys made for this run, so no picture can be made to look like
    /// another, and the length.
    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    pub struct Key(u64, u64, usize);

    static HASHERS: LazyLock<(RandomState, RandomState)> =
        LazyLock::new(|| (RandomState::new(), RandomState::new()));
    type Live = HashMap<Key, (u32, u32, Weak<Vec<u8>>)>;
    static LIVE: LazyLock<Mutex<Live>> = LazyLock::new(|| Mutex::new(HashMap::new()));

    impl Key {
        pub fn of(bytes: &Bytes) -> Key {
            let (a, b) = &*HASHERS;
            Key(a.hash_one(&bytes[..]), b.hash_one(&bytes[..]), bytes.len())
        }
    }

    /// The pixels already decoded from these bytes, while some document still shows them.
    pub fn find(key: &Key) -> Option<(u32, u32, Arc<Vec<u8>>)> {
        let live = LIVE.lock().ok()?;
        let (width, height, pixels) = live.get(key)?;
        Some((*width, *height, pixels.upgrade()?))
    }

    /// Remembers pixels just decoded, and forgets those no document shows any more.
    pub fn keep(key: Key, width: u32, height: u32, pixels: &Arc<Vec<u8>>) {
        if let Ok(mut live) = LIVE.lock() {
            live.retain(|_, (_, _, p)| p.strong_count() > 0);
            live.insert(key, (width, height, Arc::downgrade(pixels)));
        }
    }

    /// How many decoded pictures are shown now (for tests).
    pub fn live() -> usize {
        LIVE.lock().map_or(0, |live| live.values().filter(|(_, _, p)| p.strong_count() > 0).count())
    }
}

impl ImageHandler {
    fn parse(&self, bytes: Bytes) -> Result<Resource, String> {
        // WAFTMAIL: decoded once while shown (`shared_decodes`).
        let key = shared_decodes::Key::of(&bytes);
        if let Some((width, height, pixels)) = shared_decodes::find(&key) {
            return Ok(Resource::Image(self.kind, width, height, pixels));
        }
        let image_err = match image::ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .expect("IO errors impossible with Cursor")
            .decode()
        {
            Ok(image) => {
                let width = image.width();
                let height = image.height();
                let raw_rgba8_data = Arc::new(image.into_rgba8().into_raw());
                shared_decodes::keep(key, width, height, &raw_rgba8_data);
                return Ok(Resource::Image(self.kind, width, height, raw_rgba8_data));
            }
            Err(e) => e.to_string(),
        };

        // WAFTMAIL: browsers draw whatever part of a damaged image decodes and size it from
        // its header; mail is full of truncated and damaged images. Keep the decoded rows
        // of a damaged PNG, and give any other image whose header is readable its real
        // size with nothing drawn, so the layout matches WebKit's.
        if let Some((width, height, data)) = partial_png(&bytes).or_else(|| {
            let (width, height) = image::ImageReader::new(Cursor::new(&bytes))
                .with_guessed_format()
                .ok()?
                .into_dimensions()
                .ok()?;
            let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
            (len > 0 && len <= MAX_PLACEHOLDER_BYTES).then(|| (width, height, vec![0u8; len]))
        }) {
            return Ok(Resource::Image(self.kind, width, height, Arc::new(data)));
        }

        #[cfg(feature = "svg")]
        let svg_err = {
            use crate::util::parse_svg;
            match parse_svg(&bytes, &self.font_ctx, None) {
                Ok(svg) => return Ok(Resource::Svg(self.kind, svg)),
                Err(e) => e.to_string(),
            }
        };
        #[cfg(not(feature = "svg"))]
        let svg_err = "svg feature disabled";

        Err(format!(
            "Could not parse image ({} bytes): image-crate error: {image_err}; svg fallback error: {svg_err}",
            bytes.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use style::stylesheets::AllowImportRules;

    /// The source picked from the `src` list of each `@font-face` rule in `css`
    fn preferred_sources(css: &str) -> Vec<Option<(String, FontFaceSourceFormatKeyword)>> {
        let lock = SharedRwLock::new();
        let base_url = Url::parse("https://example.com/css/style.css").unwrap();
        let sheet = Stylesheet::from_str(
            css,
            UrlExtraData(ServoArc::new(base_url)),
            Origin::Author,
            ServoArc::new(lock.wrap(MediaList::empty())),
            lock.clone(),
            None,
            None,
            QuirksMode::NoQuirks,
            AllowImportRules::No,
        );
        let guard = lock.read();
        sheet
            .contents(&guard)
            .rules(&guard)
            .iter()
            .filter_map(|rule| match rule {
                CssRule::FontFace(font_face) => font_face.read_with(&guard).descriptors.src.clone(),
                _ => None,
            })
            .map(|src| preferred_font_source(&src).map(|(url, format)| (url.to_string(), format)))
            .collect()
    }

    /// Counts the requests it is asked to make, and makes none.
    #[derive(Default)]
    struct CountingNetProvider(AtomicUsize);
    impl NetProvider for CountingNetProvider {
        fn fetch(&self, _doc_id: usize, _request: Request, _handler: Box<dyn NetHandler>) {
            self.0.fetch_add(1, Ao::SeqCst);
        }
    }

    #[test]
    fn linked_and_imported_stylesheets_advertise_css() {
        use crate::{Attribute, BaseDocument, DocumentConfig, qual_name};
        use std::sync::Mutex;

        #[derive(Default)]
        struct RecordingNetProvider(Mutex<Vec<Request>>);

        impl NetProvider for RecordingNetProvider {
            fn fetch(&self, _doc_id: usize, request: Request, _handler: Box<dyn NetHandler>) {
                self.0.lock().unwrap().push(request);
            }
        }

        let net = Arc::new(RecordingNetProvider::default());
        let mut doc = BaseDocument::new(DocumentConfig {
            base_url: Some("https://example.com/".into()),
            net_provider: Some(net.clone()),
            ..Default::default()
        });
        let root = doc.root_node().id;
        {
            let mut mutator = doc.mutate();
            let html = mutator.create_element(qual_name!("html", html), vec![]);
            let link = mutator.create_element(
                qual_name!("link", html),
                vec![
                    Attribute {
                        name: qual_name!("rel"),
                        value: "stylesheet".into(),
                    },
                    Attribute {
                        name: qual_name!("href"),
                        value: "linked.css".into(),
                    },
                ],
            );
            mutator.append_children(root, &[html]);
            mutator.append_children(html, &[link]);
        }
        doc.make_stylesheet(r#"@import "imported.css";"#, Origin::Author);

        let requests = net.0.lock().unwrap();
        assert_eq!(requests.len(), 2);
        for (request, path) in requests.iter().zip(["/linked.css", "/imported.css"]) {
            assert_eq!(request.url.path(), path);
            assert_eq!(
                request
                    .headers
                    .get("accept")
                    .map(|value| value.to_str().unwrap()),
                Some("text/css,*/*;q=0.1"),
            );
        }
    }

    /// WAFTMAIL: image requests carry the image destination's Accept (`image_request`), so a
    /// net provider can let images load and refuse fonts and stylesheets.
    #[test]
    fn image_requests_advertise_images() {
        use crate::{Attribute, BaseDocument, DocumentConfig, qual_name};
        use blitz_traits::shell::{ColorScheme, Viewport};
        use std::sync::Mutex;

        #[derive(Default)]
        struct RecordingNetProvider(Mutex<Vec<Request>>);

        impl NetProvider for RecordingNetProvider {
            fn fetch(&self, _doc_id: usize, request: Request, _handler: Box<dyn NetHandler>) {
                self.0.lock().unwrap().push(request);
            }
        }

        let net = Arc::new(RecordingNetProvider::default());
        let mut doc = BaseDocument::new(DocumentConfig {
            base_url: Some("https://example.com/".into()),
            net_provider: Some(net.clone()),
            viewport: Some(Viewport::new(400, 300, 1.0, ColorScheme::Light)),
            ..Default::default()
        });
        let root = doc.root_node().id;
        let style = {
            let mut mutator = doc.mutate();
            let html = mutator.create_element(qual_name!("html", html), vec![]);
            let body = mutator.create_element(qual_name!("body", html), vec![]);
            let style = mutator.create_element(qual_name!("style", html), vec![]);
            let img = mutator.create_element(
                qual_name!("img", html),
                vec![Attribute {
                    name: qual_name!("src"),
                    value: "picture.png".into(),
                }],
            );
            let div = mutator.create_element(
                qual_name!("div", html),
                vec![Attribute {
                    name: qual_name!("style"),
                    value: "background-image: url(back.png); width: 10px; height: 10px".into(),
                }],
            );
            mutator.append_children(root, &[html]);
            mutator.append_children(html, &[body]);
            mutator.append_children(body, &[style, img, div]);
            style
        };
        let sheet = doc.make_stylesheet(
            r#"@font-face { font-family: Web; src: url(web.woff2) format("woff2"); } body { font-family: Web; }"#,
            Origin::Author,
        );
        doc.add_stylesheet_for_node(sheet, style);
        doc.resolve_at_time_origin();

        let requests = net.0.lock().unwrap();
        let accept = |path: &str| {
            let request = requests.iter().find(|r| r.url.path() == path)?;
            Some(
                request
                    .headers
                    .get("accept")
                    .map(|value| value.to_str().unwrap().to_owned()),
            )
        };
        let image = Some(Some("image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5".to_owned()));
        assert_eq!(accept("/picture.png"), image);
        assert_eq!(accept("/back.png"), image);
        let font = accept("/web.woff2");
        assert!(font.is_some(), "the font is requested: {requests:?}");
        assert!(
            !font.flatten().is_some_and(|a| a.starts_with("image/")),
            "a font is not an image request"
        );
    }

    #[test]
    fn import_with_unparsable_url_is_refused() {
        // `http://[::1` does not parse, so the rule has no resolved URL.
        let net = Arc::new(CountingNetProvider::default());
        let (tx, _rx) = std::sync::mpsc::channel();
        let loader = StylesheetLoader {
            tx,
            doc_id: 0,
            net_provider: net.clone(),
            shell_provider: Arc::new(blitz_traits::shell::DummyShellProvider),
            abort_signal: None,
            import_depth: 0,
        };
        let lock = SharedRwLock::new();
        let base_url = Url::parse("https://example.com/style.css").unwrap();
        Stylesheet::from_str(
            r#"@import url("http://[::1"); @import "ok.css";"#,
            UrlExtraData(ServoArc::new(base_url)),
            Origin::Author,
            ServoArc::new(lock.wrap(MediaList::empty())),
            lock.clone(),
            Some(&loader),
            None,
            QuirksMode::NoQuirks,
            AllowImportRules::Yes,
        );
        assert_eq!(
            net.0.load(Ao::SeqCst),
            1,
            "only the valid import is fetched"
        );
    }

    #[test]
    fn bootstrap_glyphicons_skip_eot_source() {
        let sources = preferred_sources(
            "@font-face {
                font-family: 'Glyphicons Halflings';
                src: url('../fonts/glyphicons-halflings-regular.eot');
                src: url('../fonts/glyphicons-halflings-regular.eot?#iefix') format('embedded-opentype'),
                    url('../fonts/glyphicons-halflings-regular.woff2') format('woff2'),
                    url('../fonts/glyphicons-halflings-regular.woff') format('woff'),
                    url('../fonts/glyphicons-halflings-regular.ttf') format('truetype'),
                    url('../fonts/glyphicons-halflings-regular.svg#glyphicons_halflingsregular') format('svg');
            }",
        );
        let expected = if cfg!(feature = "woff") {
            (
                "https://example.com/fonts/glyphicons-halflings-regular.woff2",
                FontFaceSourceFormatKeyword::Woff2,
            )
        } else {
            (
                "https://example.com/fonts/glyphicons-halflings-regular.ttf",
                FontFaceSourceFormatKeyword::Truetype,
            )
        };
        assert_eq!(sources, [Some((expected.0.to_string(), expected.1))]);
    }

    #[test]
    fn format_strings_map_to_formats() {
        use FontFaceSourceFormatKeyword as Kw;
        for (string, format) in [
            ("collection", Kw::Collection),
            ("embedded-opentype", Kw::EmbeddedOpentype),
            ("opentype", Kw::Opentype),
            ("OpenType", Kw::Opentype),
            ("opentype-variations", Kw::Opentype),
            ("otf", Kw::Opentype),
            ("svg", Kw::Svg),
            ("truetype", Kw::Truetype),
            ("truetype-variations", Kw::Truetype),
            ("ttf", Kw::Truetype),
            ("woff", Kw::Woff),
            ("woff-variations", Kw::Woff),
            ("woff2", Kw::Woff2),
            ("woff2-variations", Kw::Woff2),
            ("x-unknown", Kw::Unknown),
        ] {
            assert_eq!(font_format_from_string(string), format, "{string}");
        }
    }

    /// WAFTMAIL: the same picture shown twice is decoded once while shown, and its pixels go
    /// with the last document holding them (`shared_decodes`).
    #[test]
    fn equal_pictures_share_their_pixels_while_shown() {
        let png = |shade: u8| {
            let mut out = Vec::new();
            let mut encoder = png::Encoder::new(&mut out, 3, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[shade; 3 * 2 * 4]).unwrap();
            writer.finish().unwrap();
            Bytes::from(out)
        };
        let handler = ImageHandler::new(ImageType::Image, Arc::new(Mutex::new(FontContext::new())));
        let pixels = |bytes: &Bytes| match handler.parse(bytes.clone()) {
            Ok(Resource::Image(_, 3, 2, pixels)) => pixels,
            _ => panic!("a 3×2 picture"),
        };
        let (a, b) = (png(7), png(9));
        let first = pixels(&a);
        let again = pixels(&Bytes::from(a.to_vec()));
        assert!(Arc::ptr_eq(&first, &again), "decoded once");
        let other = pixels(&b);
        assert!(!Arc::ptr_eq(&first, &other));
        assert_eq!(other[0], 9);
        let weak = Arc::downgrade(&first);
        drop((first, again));
        assert!(weak.upgrade().is_none(), "nothing keeps the pixels once no document shows them");
        assert_eq!(pixels(&a)[0], 7, "decoded again when shown again");
    }

    #[test]
    fn extension_ignores_query_and_fragment() {
        use FontFaceSourceFormatKeyword as Kw;
        for (url, format) in [
            ("https://example.com/a.eot?#iefix", Kw::EmbeddedOpentype),
            ("https://example.com/a.svg#font", Kw::Svg),
            ("https://example.com/a.TTF?v=4.7.0", Kw::Truetype),
            ("https://example.com/a.otf", Kw::Opentype),
            ("https://example.com/a.woff2?v=1#x", Kw::Woff2),
            ("https://example.com/fonts.v2/font", Kw::None),
            ("https://example.com/font?name=a.ttf", Kw::None),
            ("data:font/ttf;base64,AAEAAA.ttf", Kw::None),
        ] {
            let url = Url::parse(url).unwrap();
            assert_eq!(font_format_from_extension(&url), format, "{url}");
        }
    }

    #[test]
    fn unsupported_sources_are_skipped() {
        use FontFaceSourceFormatKeyword as Kw;
        let sources = preferred_sources(
            "@font-face { font-family: a; src: url(a.ttf) format('x-unknown'), url(a.otf); }
            @font-face { font-family: b; src: url(b.svg#b), url(b.eot), url(b.ttf?v=1#x); }
            @font-face { font-family: c; src: url(c.eot) format(embedded-opentype); }
            @font-face { font-family: d; src: url(d.eot) format(truetype); }",
        );
        assert_eq!(
            sources,
            [
                Some(("https://example.com/css/a.otf".to_string(), Kw::Opentype)),
                Some((
                    "https://example.com/css/b.ttf?v=1#x".to_string(),
                    Kw::Truetype
                )),
                None,
                Some(("https://example.com/css/d.eot".to_string(), Kw::Truetype)),
            ]
        );
    }
}
