//! A picture server on 127.0.0.1 for tests and the local fixture check: HTTPS with a
//! certificate authority made for the run (only clients given `ca_pem` trust it), plus a plain
//! HTTP listener with the same paths, which records what reaches it apart. Nothing leaves the
//! machine.
//!
//! Paths (any query string is ignored unless named):
//! - `/http-only/<path>` 404 over HTTPS; `<path>` over plain HTTP
//! - `/https-page/<path>` a web page over HTTPS; `<path>` over plain HTTP
//! - `/https-stall/<path>` no answer over HTTPS; `<path>` over plain HTTP
//! - `/png/<w>x<h>[/<anything>]` a PNG of that size (`?hold=<key>` waits until the test calls
//!   `release(<key>)`; `?delay=<ms>` waits first; `?cache=<v>`
//!   sends `Cache-Control: <v>`, percent-decoded; `?etag=<t>` sends `ETag: "<t>"` and answers
//!   `304 Not Modified` to a request whose `If-None-Match` is that tag)
//! - `/status/<code>` that status, with a PNG body
//! - `/huge-length` a `Content-Length` of 100 MiB, then nothing
//! - `/huge-stream` 20 MiB with no `Content-Length`
//! - `/stall` reads the request and never answers
//! - `/slow-body` headers and the first bytes, then nothing
//! - `/redirect?to=<url>` a 302 to `<url>`
//! - `/loop/<n>` a 302 to `/loop/<n+1>`
//! - `/cookie` a PNG with `Set-Cookie`
//! - `/bomb` a PNG header claiming 20000×20000 pixels

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio_rustls::TlsAcceptor;

/// One request the server saw.
#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    /// Header names in lower case, with their values.
    pub headers: Vec<(String, String)>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

pub struct ImageServer {
    pub addr: SocketAddr,
    /// The plain-HTTP listener's address (a redirect from https to it must never be followed).
    pub plain_addr: SocketAddr,
    pub ca_pem: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
    /// The connections the plain listener took, and the requests it answered.
    pub plain_hits: Arc<Mutex<usize>>,
    pub plain_seen: Arc<Mutex<Vec<Seen>>>,
    /// The most requests being answered at the same time.
    pub peak: Arc<AtomicUsize>,
    holds: Arc<Holds>,
}

/// The `?hold=` keys released so far, and a wake-up for the answers waiting on one.
#[derive(Default)]
struct Holds {
    released: Mutex<HashSet<String>>,
    changed: Notify,
}

impl ImageServer {
    /// Starts both listeners on the current tokio runtime.
    pub async fn start() -> ImageServer {
        let (ca_pem, acceptor) = tls();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let peak = Arc::new(AtomicUsize::new(0));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let holds = Arc::new(Holds::default());
        {
            let (seen, peak, holds) = (seen.clone(), peak.clone(), holds.clone());
            tokio::spawn(async move {
                loop {
                    let Ok((socket, _)) = listener.accept().await else { return };
                    let (acceptor, seen, peak, in_flight, holds) =
                        (acceptor.clone(), seen.clone(), peak.clone(), in_flight.clone(), holds.clone());
                    tokio::spawn(async move {
                        if let Ok(stream) = acceptor.accept(socket).await {
                            let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                            peak.fetch_max(now, Ordering::SeqCst);
                            serve(stream, addr, seen, holds, true).await;
                            in_flight.fetch_sub(1, Ordering::SeqCst);
                        }
                    });
                }
            });
        }
        let plain = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let plain_addr = plain.local_addr().unwrap();
        let plain_hits = Arc::new(Mutex::new(0));
        let plain_seen = Arc::new(Mutex::new(Vec::new()));
        {
            let (hits, seen, holds) = (plain_hits.clone(), plain_seen.clone(), holds.clone());
            tokio::spawn(async move {
                loop {
                    let Ok((socket, _)) = plain.accept().await else { return };
                    *hits.lock().unwrap() += 1;
                    tokio::spawn(serve(socket, addr, seen.clone(), holds.clone(), false));
                }
            });
        }
        ImageServer { addr, plain_addr, ca_pem, seen, plain_hits, plain_seen, peak, holds }
    }

    /// Lets the answers held by `?hold=<key>` go, and any asked for later.
    #[allow(dead_code)]
    pub fn release(&self, key: &str) {
        self.holds.released.lock().unwrap().insert(key.to_owned());
        self.holds.changed.notify_waiters();
    }

    pub fn url(&self, path: &str) -> url::Url {
        url::Url::parse(&format!("https://{}{path}", self.addr)).unwrap()
    }

    /// `path` on the plain-HTTP listener.
    #[allow(dead_code)]
    pub fn plain_url(&self, path: &str) -> url::Url {
        url::Url::parse(&format!("http://{}{path}", self.plain_addr)).unwrap()
    }

    #[allow(dead_code)]
    pub fn plain_seen(&self) -> Vec<Seen> {
        self.plain_seen.lock().unwrap().clone()
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

/// A PNG of `w`×`h` pixels, a gradient so it isn't trivially compressible.
pub fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

fn bomb() -> Vec<u8> {
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    png.extend_from_slice(&20000u32.to_be_bytes());
    png.extend_from_slice(&20000u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    let crc = crc32(&png[12..]);
    png.extend_from_slice(&crc.to_be_bytes());
    png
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

fn tls() -> (String, TlsAcceptor) {
    use rcgen::{BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose};
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.distinguished_name.push(DnType::CommonName, "Waft picture test CA");
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    let ca_cert = ca.self_signed(&ca_key).unwrap();
    let issuer = Issuer::new(ca, ca_key);
    let server_key = KeyPair::generate().unwrap();
    let mut server = CertificateParams::new(vec!["127.0.0.1".to_string(), "localhost".to_string()]).unwrap();
    server.distinguished_name.push(DnType::CommonName, "127.0.0.1");
    server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let server_cert = server.signed_by(&server_key, &issuer).unwrap();
    #[allow(deprecated)] // As in the desktop's mail/tls.rs.
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![server_cert.der().clone()],
            rustls::pki_types::PrivateKeyDer::Pkcs8(server_key.serialize_der().into()),
        )
        .unwrap();
    (ca_cert.pem(), TlsAcceptor::from(Arc::new(config)))
}

async fn read_request<S: AsyncRead + Unpin>(stream: &mut S) -> Option<Seen> {
    let mut data = Vec::new();
    let mut buf = [0u8; 2048];
    while !data.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
    }
    let head = String::from_utf8_lossy(&data).into_owned();
    let mut lines = head.split("\r\n");
    let path = lines.next()?.split(' ').nth(1)?.to_owned();
    let headers = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    Some(Seen { path, headers })
}

async fn respond<S: AsyncWrite + Unpin>(stream: &mut S, status: &str, extra: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.flush().await;
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    holds: Arc<Holds>,
    secure: bool,
) {
    let Some(request) = read_request(&mut stream).await else { return };
    seen.lock().unwrap().push(request.clone());
    let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
    // The paths whose HTTPS answer differs from their plain one.
    let mut path = path;
    for prefix in ["/http-only", "/https-page", "/https-stall"] {
        let Some(rest) = path.strip_prefix(prefix) else { continue };
        if !secure {
            path = rest;
            break;
        }
        match prefix {
            "/http-only" => respond(&mut stream, "404 Not Found", "", b"").await,
            "/https-page" => {
                let body = b"<!doctype html><title>Welcome</title>";
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(body).await;
            }
            _ => tokio::time::sleep(Duration::from_secs(60)).await,
        }
        return;
    }
    let param = |name: &str| {
        query.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.to_owned()))
    };
    if let Some(size) = path.strip_prefix("/png/") {
        let size = size.split('/').next().unwrap_or("");
        let (w, h) = size.split_once('x').map(|(w, h)| (w.parse().unwrap_or(1), h.parse().unwrap_or(1))).unwrap_or((1, 1));
        if let Some(key) = param("hold") {
            loop {
                // Made before the check, so a release between the two still wakes it.
                let changed = holds.changed.notified();
                if holds.released.lock().unwrap().contains(&key) {
                    break;
                }
                changed.await;
            }
        }
        if let Some(ms) = param("delay").and_then(|d| d.parse::<u64>().ok()) {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
        let mut extra = String::new();
        if let Some(cache) = param("cache") {
            extra += &format!("Cache-Control: {}\r\n", percent_decode(&cache));
        }
        if let Some(tag) = param("etag") {
            let tag = format!("\"{tag}\"");
            extra += &format!("ETag: {tag}\r\n");
            if request.header("if-none-match") == Some(tag.as_str()) {
                respond(&mut stream, "304 Not Modified", &extra, b"").await;
                return;
            }
        }
        respond(&mut stream, "200 OK", &extra, &png(w, h)).await;
    } else if let Some(code) = path.strip_prefix("/status/") {
        respond(&mut stream, &format!("{code} Status"), "", &png(2, 2)).await;
    } else if path == "/huge-length" {
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 104857600\r\nConnection: close\r\n\r\n")
            .await;
        tokio::time::sleep(Duration::from_secs(5)).await;
    } else if path == "/huge-stream" {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nConnection: close\r\n\r\n").await;
        let chunk = vec![0u8; 64 * 1024];
        for _ in 0..320 {
            if stream.write_all(&chunk).await.is_err() {
                return;
            }
        }
    } else if path == "/stall" {
        tokio::time::sleep(Duration::from_secs(60)).await;
    } else if path == "/slow-body" {
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n\x89PNG")
            .await;
        let _ = stream.flush().await;
        tokio::time::sleep(Duration::from_secs(60)).await;
    } else if path == "/redirect" {
        let to = param("to").map(|t| percent_decode(&t)).unwrap_or_default();
        respond(&mut stream, "302 Found", &format!("Location: {to}\r\n"), b"").await;
    } else if let Some(n) = path.strip_prefix("/loop/") {
        let n: u32 = n.parse().unwrap_or(0);
        respond(&mut stream, "302 Found", &format!("Location: https://{addr}/loop/{}\r\n", n + 1), b"").await;
    } else if path == "/cookie" {
        respond(&mut stream, "200 OK", "Set-Cookie: tracker=abc123; Path=/; Secure\r\n", &png(3, 3)).await;
    } else if path == "/bomb" {
        respond(&mut stream, "200 OK", "", &bomb()).await;
    } else {
        respond(&mut stream, "404 Not Found", "", b"").await;
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Percent-encodes a URL to pass it in `?to=`.
pub fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}
