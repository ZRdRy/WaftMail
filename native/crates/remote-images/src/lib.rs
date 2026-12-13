//! Remote pictures for the native reader.
//!
//! In the shipping app WebKit loads a mail's remote images itself, inside a frame whose
//! Content Security Policy is `img-src data: blob: https:` (only when remote images are allowed
//! for that mail, see `src/lib/messageBody.ts` and `SandboxedEmailFrame.tsx`), with
//! `<meta name="referrer" content="no-referrer">` and `referrerpolicy="no-referrer"` on every
//! remote `<img>`. The native reader lays the body out itself
//! (`waftmail-mail-html`), which asks a [`RemoteFetcher`] for the bytes of every remote image it
//! is allowed to show. This crate is that fetcher. What it sends and accepts, and why:
//!
//! | | WebKit in the app | here |
//! |---|---|---|
//! | schemes | `https:` (CSP) | `https:` only, checked before the request and again on every redirect ([`remote_image_allowed`]); the client refuses plain `http` too (`https_only`) |
//! | hosts | any; a name under `.test`/`.example`/`.invalid` is looked up in DNS and fails | the same hosts, except those reserved names, refused without a DNS query |
//! | redirects | up to 20, each checked against the CSP | at most [`Limits::max_redirects`] (5), each checked |
//! | cookies | the WebView's cookie store (sent with, and set by, image responses) | none: no cookie store, `Cookie` never sent, `Set-Cookie` ignored |
//! | Referer | none (`no-referrer`) | none, on the request and on redirects (`referer(false)`) |
//! | credentials | an `https://user:pass@` URL's credentials, HTTP auth challenges | none: such URLs are refused, `Authorization` is never sent, no client certificates |
//! | User-Agent | WKWebView's (`Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)`) | the same string, so a mail's server learns nothing it didn't learn from the app |
//! | Accept-Language | the system languages | not sent |
//! | Accept | images | images the reader can decode ([`ACCEPT`]) |
//! | time | WebKit's 60 s request timeout | 10 s to connect, 30 s for the whole picture ([`Limits`]) |
//! | size | none | 16 MiB of (decompressed) data per picture, and 16 megapixels once decoded (`MAX_REMOTE_IMAGE_PIXELS` in waftmail-mail-html), checked before decoding |
//! | at once | 6 connections per host | 6 pictures at a time over all mails; the rest wait their turn |
//! | cache | WebKit's memory and disk caches | none: nothing is written to disk, and a body's pictures go when the body goes |
//! | trust | the system's trust settings | the Mozilla root store, as the app's own HTTP clients (`src-tauri/src/http.rs`) |
//! | proxy | the system's proxy settings | `HTTPS_PROXY`/`ALL_PROXY` from the environment only, as the app's own HTTP clients |
//!
//! Requests run on the mail runtime (the desktop code's process-wide tokio runtime), never on the
//! UI thread; a picture is decoded on a blocking-pool thread once its bytes are in. When the body
//! that asked is dropped, requests still waiting are never made, and a running one is stopped
//! within 50 ms.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::redirect::Policy;
use tokio::sync::Semaphore;
use waftmail_mail_html::{remote_image_allowed, RemoteFetcher, RemoteRequest};

/// WKWebView's User-Agent on macOS, which the app's frames send with every picture. Every
/// WKWebView app on every recent Mac sends exactly this (Apple froze it), so it says nothing
/// about the user, the app or the system version.
pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)";

/// The formats the reader decodes (PNG, JPEG, GIF, WebP, BMP, ICO, SVG), preferred to others a
/// server could pick by content negotiation (such as AVIF, which it can't show).
pub const ACCEPT: &str = "image/webp,image/png,image/jpeg,image/gif,image/svg+xml,image/*;q=0.8,*/*;q=0.5";

/// The bounds every picture is fetched within.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Largest body accepted, after decompression.
    pub max_bytes: usize,
    /// Redirects followed before giving up.
    pub max_redirects: usize,
    /// Time to open the connection (TCP and TLS).
    pub connect_timeout: Duration,
    /// Time for the whole picture, from the request to its last byte.
    pub timeout: Duration,
    /// Pictures downloaded (and decoded) at the same time, over all mails.
    pub max_concurrent: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_bytes: 16 * 1024 * 1024,
            max_redirects: 5,
            connect_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(30),
            max_concurrent: 6,
        }
    }
}

/// How often a running request looks whether its body is gone.
const CANCEL_POLL: Duration = Duration::from_millis(50);

/// Servers close idle connections on their own schedule; let go of ours well before that
/// (`IDLE` in src-tauri/src/http.rs).
const IDLE: Duration = Duration::from_secs(30);

/// The HTTP client for remote pictures.
pub struct RemoteImages {
    client: reqwest::Client,
    limits: Limits,
    permits: Arc<Semaphore>,
}

impl RemoteImages {
    /// A client with these limits.
    pub fn new(limits: Limits) -> Result<Self, String> {
        Self::build(limits, &[])
    }

    /// A client that also trusts the certificates in `extra_roots_pem`: a local test server's,
    /// for tests and the local fixture check. The app never calls it.
    pub fn with_roots(limits: Limits, extra_roots_pem: &[u8]) -> Result<Self, String> {
        Self::build(limits, &[extra_roots_pem])
    }

    fn build(limits: Limits, extra_roots: &[&[u8]]) -> Result<Self, String> {
        let max_redirects = limits.max_redirects;
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT, HeaderValue::from_static(ACCEPT));
        #[allow(unused_mut)]
        let mut builder = reqwest::Client::builder()
            .pool_idle_timeout(IDLE)
            .user_agent(USER_AGENT)
            .default_headers(headers)
            .referer(false)
            .https_only(true)
            .connect_timeout(limits.connect_timeout)
            .redirect(Policy::custom(move |attempt| {
                // `previous` holds every address asked so far, the first one included.
                if attempt.previous().len() > max_redirects {
                    return attempt.error(format!("more than {max_redirects} redirects"));
                }
                match remote_image_allowed(attempt.url()) {
                    Ok(()) => attempt.follow(),
                    Err(refusal) => attempt.error(format!("redirected to a refused address: {refusal}")),
                }
            }));
        for pem in extra_roots {
            for cert in reqwest::Certificate::from_pem_bundle(pem).map_err(|e| e.to_string())? {
                builder = builder.add_root_certificate(cert);
            }
        }
        #[cfg(feature = "test-roots")]
        if let Some(file) = std::env::var_os("SSL_CERT_FILE") {
            let pem = std::fs::read(&file).map_err(|e| format!("SSL_CERT_FILE: {e}"))?;
            for cert in reqwest::Certificate::from_pem_bundle(&pem).map_err(|e| e.to_string())? {
                builder = builder.add_root_certificate(cert);
            }
        }
        let client = builder.build().map_err(|e| e.to_string())?;
        Ok(RemoteImages { client, limits, permits: Arc::new(Semaphore::new(limits.max_concurrent.max(1))) })
    }

    /// The process-wide client with the default limits, made on first use.
    pub fn shared() -> Result<Arc<RemoteImages>, String> {
        static SHARED: LazyLock<Result<Arc<RemoteImages>, String>> =
            LazyLock::new(|| RemoteImages::new(Limits::default()).map(Arc::new));
        SHARED.clone()
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Downloads one picture's bytes, within the limits. Stops early, with an error, once
    /// `cancelled` turns true.
    pub async fn fetch(&self, url: url::Url, cancelled: &AtomicBool) -> Result<Bytes, String> {
        remote_image_allowed(&url).map_err(|r| r.to_string())?;
        let download = async {
            let mut response = self.client.get(url).send().await.map_err(describe)?;
            let status = response.status();
            if !status.is_success() {
                return Err(format!("HTTP {status}"));
            }
            let max = self.limits.max_bytes;
            if response.content_length().is_some_and(|len| len > max as u64) {
                return Err(format!("picture larger than {max} bytes"));
            }
            let mut body = BytesMut::with_capacity(response.content_length().map_or(0, |n| n as usize).min(max));
            while let Some(chunk) = response.chunk().await.map_err(describe)? {
                if body.len() + chunk.len() > max {
                    return Err(format!("picture larger than {max} bytes"));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(body.freeze())
        };
        let watch = async {
            while !cancelled.load(Ordering::Acquire) {
                tokio::time::sleep(CANCEL_POLL).await;
            }
        };
        tokio::select! {
            result = tokio::time::timeout(self.limits.timeout, download) => {
                result.unwrap_or_else(|_| Err(format!("no answer within {:?}", self.limits.timeout)))
            }
            () = watch => Err("cancelled".to_owned()),
        }
    }

    /// The fetcher for `waftmail-mail-html`: each picture is downloaded on the mail runtime,
    /// at most [`Limits::max_concurrent`] at a time, then decoded on a blocking-pool thread.
    pub fn fetcher(self: &Arc<Self>) -> RemoteFetcher {
        let me = self.clone();
        Arc::new(move |request: RemoteRequest| {
            let me = me.clone();
            waftmail_host::async_runtime::spawn(async move {
                let Ok(permit) = me.permits.clone().acquire_owned().await else { return };
                if request.is_cancelled() {
                    return;
                }
                let cancelled = request.cancel_flag();
                let result = me.fetch(request.url.clone(), &cancelled).await;
                if request.is_cancelled() {
                    return;
                }
                // The permit is held while the picture is decoded too, so no more than
                // `max_concurrent` pictures are in memory undecoded at once.
                let _ = tokio::task::spawn_blocking(move || {
                    request.finish(result);
                    drop(permit);
                })
                .await;
            });
        })
    }
}

/// A short reason for the log, without the URL (which reqwest puts in its messages).
fn describe(error: reqwest::Error) -> String {
    let kind = if error.is_connect() && error.is_timeout() {
        // Windows tries a refused connection again for about two seconds, so the connect
        // timeout ends it there: still a connection that could not be made.
        "could not connect in time"
    } else if error.is_timeout() {
        "timed out"
    } else if error.is_redirect() {
        "redirect refused"
    } else if error.is_connect() {
        "could not connect"
    } else if error.is_decode() || error.is_body() {
        "bad response body"
    } else {
        "request failed"
    };
    let mut detail = String::new();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        detail = cause.to_string();
        source = cause.source();
    }
    if detail.is_empty() { kind.to_owned() } else { format!("{kind}: {detail}") }
}
