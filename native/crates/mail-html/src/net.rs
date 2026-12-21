//! Resource loading for a mail body.
//!
//! A mail body may only reach three kinds of resources, as the reader frame's Content Security
//! Policy allows them (`default-src 'none'; img-src data: blob: https:; font-src data:`, see
//! [`crate::frame_document`]):
//! - `data:` URLs that are already inside the sanitized HTML,
//! - `cid:` parts of the same message, supplied by the caller,
//! - remote images over `https`, or over `http` (which the fetcher tries over `https` first),
//!   only when the caller allows remote images for this mail (`allowRemoteImages`), and only
//!   for image requests (`<img>`, `background-image`, SVG `<image>`): a remote font, stylesheet
//!   or `@import` stays refused, as `font-src data:` and `default-src 'none'` refuse them in
//!   WebKit. The frame's CSP refused `http:` pictures, which left mails that only link them
//!   (12306's notices among them) with empty boxes; mail apps that load pictures themselves
//!   (Apple Mail, Outlook) show them, as webmail shows them through its proxy.
//!
//! Anything else (`file:`, `javascript:`, custom schemes) is refused. Requests refused
//! while remote images are blocked are recorded, for the reader's "remote content blocked"
//! state.
//!
//! Remote bytes come from a [`RemoteFetcher`] the host supplies (the app's HTTP client). The
//! loader never blocks the thread that lays the body out: the fetcher answers later, from
//! another thread, and the image is decoded there too. When the document is dropped (a card
//! folded, another mail opened), its requests are cancelled: those not started yet are never
//! made, and a late answer is dropped before it is decoded.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use blitz_dom::broken_image::refusal;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};

/// What a mail body is allowed to load, and for which display.
#[derive(Clone, Default)]
pub struct ResourcePolicy {
    /// Inline parts keyed by Content-ID (without angle brackets, case-insensitive).
    pub cid_parts: HashMap<String, Bytes>,
    /// Whether remote images may be fetched for this mail.
    pub allow_remote: bool,
    /// The display's density (device pixels per CSS px, 2 on a Retina display) that `srcset`
    /// candidates are chosen for, as WebKit chooses for its screen; 0 for 1.
    pub display_density: f32,
    /// The reading column's width in CSS px, the frame's width in the app: `sizes` (`100vw` by
    /// default) and `<source media>` are evaluated against it when the pictures are chosen,
    /// before the body is laid out. 0 for [`DEFAULT_COLUMN_WIDTH`].
    pub column_width: f32,
}

/// The column width pictures are chosen for when the host gives none: the reader's width in
/// the comparison set (`scripts/compare.sh`).
pub const DEFAULT_COLUMN_WIDTH: f32 = 716.0;

/// The largest image, in pixels, that a remote answer may decode to: 16 megapixels, 64 MiB of
/// RGBA (a 12-megapixel phone photo fits). A small file can claim a huge size (a "decompression
/// bomb"); its header is read before anything is decoded, and a larger image is refused, so
/// one mail can't make the reader allocate gigabytes. WebKit has no such limit; mail pictures
/// are far smaller.
pub const MAX_REMOTE_IMAGE_PIXELS: u64 = 16 * 1024 * 1024;

/// Why a remote image URL is refused (see [`remote_image_allowed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Neither `https:` nor `http:`.
    Scheme,
    /// The URL carries a user name or password.
    Credentials,
    /// No host to connect to.
    NoHost,
    /// A name under a top-level domain reserved never to exist (`.test`, `.example`,
    /// `.invalid`; RFC 2606 and 6761).
    ReservedName,
}

impl Refusal {
    /// Whether WebKit refuses such a URL too, without any request (the frame's CSP allows no
    /// other scheme; a URL without a host is invalid): an `<img>` then shows only its alt text.
    /// It would request the others and fail, and show its broken-image icon too
    /// (blitz-dom `broken_image`).
    fn webkit_refuses(self) -> bool {
        matches!(self, Refusal::Scheme | Refusal::NoHost)
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refusal::Scheme => "remote images load over https or http only",
            Refusal::Credentials => "remote image URLs may not carry credentials",
            Refusal::NoHost => "remote image URL has no host",
            Refusal::ReservedName => "remote image host is a reserved name that never exists",
        })
    }
}

/// Whether a remote image may be requested from `url`, as the first request or after a
/// redirect: `https:` or `http:` (the fetcher tries an `http:` picture over `https` first, and
/// never follows a redirect from `https` down to `http`), and, stricter than WebKit, never a
/// URL with a user name or password in it (no credentials are ever sent with a mail's
/// pictures), nor a name under a top-level domain reserved never to exist: WebKit would ask
/// the DNS server about it and fail; refusing first fails the same way without telling the
/// DNS server which name a mail used (and keeps the synthetic fixture mails, whose pictures
/// are on `img.example.test`, off the network).
pub fn remote_image_allowed(url: &url::Url) -> Result<(), Refusal> {
    if !matches!(url.scheme(), "https" | "http") {
        return Err(Refusal::Scheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Refusal::Credentials);
    }
    let Some(host) = url.host_str().filter(|h| !h.is_empty()) else {
        return Err(Refusal::NoHost);
    };
    let tld = host.trim_end_matches('.').rsplit('.').next().unwrap_or_default();
    if ["test", "example", "invalid"].iter().any(|r| tld.eq_ignore_ascii_case(r)) {
        return Err(Refusal::ReservedName);
    }
    Ok(())
}

/// A remote image the policy allowed, handed to the [`RemoteFetcher`].
pub struct RemoteRequest {
    /// The image's URL. Every redirect target must pass [`remote_image_allowed`] too.
    pub url: url::Url,
    cancelled: Arc<AtomicBool>,
    done: Box<dyn FnOnce(Result<Bytes, String>) + Send>,
}

impl RemoteRequest {
    /// Whether the body that asked is gone: the fetcher should not start, or should stop.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// A flag that turns true when the body that asked is gone.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }

    /// Hands the answer over: the image is checked and decoded on the calling thread, so call
    /// it where blocking work is fine (not on the UI thread, nor on an async runtime's worker).
    /// Dropping the request without calling it leaves the picture unloaded.
    pub fn finish(self, result: Result<Bytes, String>) {
        (self.done)(result)
    }

    /// A request for tests and tools, whose answer goes to `done`.
    pub fn new(url: url::Url, done: impl FnOnce(Result<Bytes, String>) + Send + 'static) -> Self {
        Self { url, cancelled: Arc::new(AtomicBool::new(false)), done: Box::new(done) }
    }
}

/// Fetches remote images for allowed `https` URLs. It must return at once and answer later
/// with [`RemoteRequest::finish`], from another thread.
pub type RemoteFetcher = Arc<dyn Fn(RemoteRequest) + Send + Sync>;

pub struct MailNetProvider {
    policy: ResourcePolicy,
    fetcher: Option<RemoteFetcher>,
    blocked: Mutex<Vec<String>>,
    on_loaded: Arc<dyn Fn() + Send + Sync>,
    /// Set when the document goes: its remote requests are abandoned.
    cancelled: Arc<AtomicBool>,
    /// Resources answered so far (loaded or failed), so the document knows when to look.
    answered: Arc<AtomicUsize>,
    /// Remote image requests made (counted for tests and diagnostics).
    remote_requests: AtomicUsize,
    /// Remote image requests answered, loaded or failed.
    remote_answers: Arc<AtomicUsize>,
}

impl MailNetProvider {
    pub fn new(
        mut policy: ResourcePolicy,
        fetcher: Option<RemoteFetcher>,
        on_loaded: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        policy.cid_parts = policy
            .cid_parts
            .into_iter()
            .map(|(k, v)| (normalize_cid(&k), v))
            .collect();
        Self {
            policy,
            fetcher,
            blocked: Mutex::new(Vec::new()),
            on_loaded,
            cancelled: Arc::new(AtomicBool::new(false)),
            answered: Arc::new(AtomicUsize::new(0)),
            remote_requests: AtomicUsize::new(0),
            remote_answers: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Remote URLs this mail tried to load while remote content was blocked.
    pub fn blocked_urls(&self) -> Vec<String> {
        self.blocked.lock().map(|b| b.clone()).unwrap_or_default()
    }

    /// How many resources have been answered (loaded or failed).
    pub fn answered(&self) -> usize {
        self.answered.load(Ordering::Acquire)
    }

    /// How many remote images were handed to the fetcher.
    pub fn remote_requests(&self) -> usize {
        self.remote_requests.load(Ordering::Acquire)
    }

    /// How many of those have been answered (the picture, or why there is none).
    pub fn remote_answers(&self) -> usize {
        self.remote_answers.load(Ordering::Acquire)
    }

    /// Abandons every remote request still running or waiting.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Drop for MailNetProvider {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn normalize_cid(cid: &str) -> String {
    cid.trim().trim_start_matches('<').trim_end_matches('>').to_ascii_lowercase()
}

/// Whether the request is for an image (Blitz marks them with the image destination's
/// `Accept`, see `image_request` in vendor/blitz-dom/src/net.rs).
fn is_image_request(request: &Request) -> bool {
    request
        .headers
        .get("accept")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|accept| accept.starts_with("image/"))
}

/// Refuses an image whose header claims more than [`MAX_REMOTE_IMAGE_PIXELS`]. Images whose
/// size can't be read here (SVG, damaged files) go on to the decoder, which handles them.
fn check_image_size(bytes: &[u8]) -> Result<(), String> {
    // A PNG's size is the start of its first chunk (the decoder would want more than the
    // header before it says; a damaged file is still drawn from its header in Blitz).
    let png = (bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR").then(|| {
        let be = |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        (be(16), be(20))
    });
    let size = png.or_else(|| {
        let reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
        reader.format()?;
        reader.into_dimensions().ok()
    });
    match size {
        Some((w, h)) if (w as u64) * (h as u64) > MAX_REMOTE_IMAGE_PIXELS => {
            Err(format!("image too large to show ({w}×{h} pixels)"))
        }
        _ => Ok(()),
    }
}

impl NetProvider for MailNetProvider {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let is_image = is_image_request(&request);
        let url = request.url;
        let href = url.as_str().to_owned();
        let answered = || {
            self.answered.fetch_add(1, Ordering::AcqRel);
            (self.on_loaded)();
        };
        match url.scheme() {
            "data" => match data_url::DataUrl::process(&href) {
                Ok(data) => match data.decode_to_vec() {
                    Ok((body, _)) => {
                        handler.bytes(href, Bytes::from(body));
                        answered();
                    }
                    Err(_) => handler.error(href, "invalid data url body".into()),
                },
                Err(_) => handler.error(href, "invalid data url".into()),
            },
            "cid" => {
                let key = normalize_cid(
                    &percent_decode(url.path()).unwrap_or_else(|| url.path().to_owned()),
                );
                match self.policy.cid_parts.get(&key) {
                    Some(bytes) => {
                        handler.bytes(href, bytes.clone());
                        answered();
                    }
                    // The frame's CSP refuses a `cid:` URL React leaves unresolved.
                    None => handler.error(href, refusal("inline part not found")),
                }
            }
            "http" | "https" if self.policy.allow_remote => {
                if !is_image {
                    // `font-src data:` and `default-src 'none'` in the frame's CSP.
                    handler.error(href, refusal("only images may load from the network"));
                    return;
                }
                if let Err(refusal) = remote_image_allowed(&url) {
                    handler.error(
                        href,
                        if refusal.webkit_refuses() {
                            self::refusal(refusal)
                        } else {
                            refusal.to_string()
                        },
                    );
                    return;
                }
                let Some(fetcher) = self.fetcher.clone() else {
                    handler.error(href, refusal("no remote fetcher"));
                    return;
                };
                self.remote_requests.fetch_add(1, Ordering::AcqRel);
                let (cancelled, counter, on_loaded) =
                    (self.cancelled.clone(), self.answered.clone(), self.on_loaded.clone());
                let remote_answers = self.remote_answers.clone();
                let flag = cancelled.clone();
                let done = move |result: Result<Bytes, String>| {
                    // The body is gone: nothing to decode, nobody to tell.
                    if flag.load(Ordering::Acquire) {
                        return;
                    }
                    match result.and_then(|bytes| check_image_size(&bytes).map(|()| bytes)) {
                        Ok(bytes) => handler.bytes(href, bytes),
                        Err(e) => handler.error(href, e),
                    }
                    remote_answers.fetch_add(1, Ordering::AcqRel);
                    counter.fetch_add(1, Ordering::AcqRel);
                    on_loaded();
                };
                fetcher(RemoteRequest { url, cancelled, done: Box::new(done) });
            }
            "http" | "https" => {
                if let Ok(mut blocked) = self.blocked.lock() {
                    blocked.push(href.clone());
                }
                handler.error(href, refusal("remote content blocked"));
            }
            _ => handler.error(href, refusal("scheme not allowed in mail")),
        }
    }
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_without_credentials() {
        let ok = |s: &str| remote_image_allowed(&url::Url::parse(s).unwrap());
        assert_eq!(ok("https://cdn.example.com/a.png"), Ok(()));
        assert_eq!(ok("https://cdn.example.com:8443/a.png?x=1"), Ok(()));
        assert_eq!(ok("https://127.0.0.1:8443/a.png"), Ok(()));
        assert_eq!(ok("https://[::1]/a.png"), Ok(()));
        assert_eq!(ok("https://img.example.test/a.png"), Err(Refusal::ReservedName));
        assert_eq!(ok("https://IMG.EXAMPLE.TEST./a.png"), Err(Refusal::ReservedName));
        assert_eq!(ok("https://cdn.lumen.example/a.png"), Err(Refusal::ReservedName));
        assert_eq!(ok("https://x.invalid/a.png"), Err(Refusal::ReservedName));
        assert_eq!(ok("https://testing.com/a.test.png"), Ok(()));
        assert_eq!(ok("http://cdn.example.com/a.png"), Ok(()));
        assert_eq!(ok("http://cdn.example.com:8080/a.png"), Ok(()));
        assert_eq!(ok("http://cdn.example.test/a.png"), Err(Refusal::ReservedName));
        assert_eq!(ok("http://user:pw@cdn.example.com/a.png"), Err(Refusal::Credentials));
        assert_eq!(ok("ftp://cdn.example.com/f.png"), Err(Refusal::Scheme));
        assert_eq!(ok("file:///etc/passwd"), Err(Refusal::Scheme));
        assert_eq!(ok("data:image/png;base64,AA"), Err(Refusal::Scheme));
        assert_eq!(ok("https://user@cdn.example.test/a.png"), Err(Refusal::Credentials));
        assert_eq!(ok("https://user:pw@cdn.example.test/a.png"), Err(Refusal::Credentials));
    }


    /// The PNG chunk checksum (CRC-32), so the stand-in header is a valid one.
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }

    #[test]
    fn a_huge_image_is_refused_before_decoding() {
        // A PNG header claiming 20000×20000 pixels.
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
        png.extend_from_slice(&20000u32.to_be_bytes());
        png.extend_from_slice(&20000u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        let crc = crc32(&png[12..]);
        png.extend_from_slice(&crc.to_be_bytes());
        assert!(check_image_size(&png).unwrap_err().contains("20000×20000"));
        // A small one passes, and so does what isn't a raster image.
        let mut small = Vec::new();
        image::RgbaImage::new(4, 3).write_to(&mut Cursor::new(&mut small), image::ImageFormat::Png).unwrap();
        assert_eq!(check_image_size(&small), Ok(()));
        assert_eq!(check_image_size(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), Ok(()));
    }
}
