//! A WebDAV folder on 127.0.0.1 for the account sync end-to-end test, as a NAS at home serves
//! it: HTTPS with a certificate the device made for itself (which the person trusts once, by
//! its fingerprint), Basic authentication, and the requests the desktop app's sync makes:
//! `PROPFIND` (Depth 0) on the folder, `GET` with strong ETags and `If-None-Match`, `PUT` with
//! `If-Match` / `If-None-Match: *`, and `DELETE`. Files live in memory; every request is
//! logged (method, path, status and the request's headers and body, so a test can tell what
//! reached the server); a test can make chosen requests fail.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use base64::Engine;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::rustls;
use tokio_rustls::TlsAcceptor;

/// The folder the person created on the device.
pub const FOLDER: &str = "/dav/Waft/";

/// One request as the server saw it.
#[derive(Debug, Clone)]
pub struct Logged {
    pub method: String,
    pub path: String,
    pub status: u16,
    /// Every header line, as received.
    pub head: String,
    pub body: Vec<u8>,
}

/// Answers the `skip + 1`-th matching request (and the `times - 1` after it) with `status`.
#[derive(Debug, Clone)]
pub struct Fault {
    pub method: &'static str,
    /// The file name the request is for (`waftmail-accounts.v1.enc`), or `*` for any.
    pub file: &'static str,
    pub skip: usize,
    pub times: usize,
    pub status: u16,
}

#[derive(Default)]
pub struct DavState {
    pub username: String,
    pub password: String,
    /// Path -> (contents, ETag number).
    pub files: BTreeMap<String, (Vec<u8>, u64)>,
    next_tag: u64,
    pub log: Vec<Logged>,
    pub faults: Vec<Fault>,
    /// How long every answer takes (a slow NAS).
    pub delay: std::time::Duration,
    /// While set, requests wait at the server (read, not answered) until it is cleared: a
    /// sync that is surely still running, for as long as the test needs.
    pub held: bool,
    /// Requests waiting while `held`.
    pub waiting: usize,
}

impl DavState {
    pub fn file(&self, name: &str) -> Option<&Vec<u8>> {
        self.files.get(&format!("{FOLDER}{name}")).map(|(bytes, _)| bytes)
    }
}

pub struct MockWebDav {
    /// `https://127.0.0.1:<port>/dav/Waft/`
    pub url: String,
    /// SHA-256 of the device's certificate, lowercase hexadecimal: what 信任并连接 pins.
    pub fingerprint: String,
    pub state: Arc<Mutex<DavState>>,
}

impl MockWebDav {
    pub async fn start(username: &str, password: &str) -> Self {
        let (acceptor, der) = self_made_certificate();
        let fingerprint = Sha256::digest(&der).iter().map(|b| format!("{b:02x}")).collect();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(DavState {
            username: username.into(),
            password: password.into(),
            next_tag: 1,
            ..Default::default()
        }));
        let shared = state.clone();
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else { return };
                let acceptor = acceptor.clone();
                let state = shared.clone();
                tokio::spawn(async move {
                    // The certificate inspection ends its handshake on purpose.
                    let Ok(tls) = acceptor.accept(tcp).await else { return };
                    serve(tls, state).await;
                });
            }
        });
        Self { url: format!("https://127.0.0.1:{}{FOLDER}", addr.port()), fingerprint, state }
    }

    pub fn state(&self) -> std::sync::MutexGuard<'_, DavState> {
        self.state.lock().unwrap()
    }
}

/// A certificate the device made for itself, as a NAS does: self-signed, naming 127.0.0.1.
fn self_made_certificate() -> (TlsAcceptor, Vec<u8>) {
    use rcgen::{CertificateParams, DnType, KeyPair};
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec!["127.0.0.1".to_string()]).unwrap();
    params.distinguished_name.push(DnType::CommonName, "Waft Test NAS");
    let cert = params.self_signed(&key).unwrap();
    let der = cert.der().to_vec();
    #[allow(deprecated)] // As in the desktop's mail/tls.rs.
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.der().clone()], rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into()))
        .unwrap();
    (TlsAcceptor::from(Arc::new(config)), der)
}

/// One request per connection, as the desktop's own test server does.
async fn serve<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(mut stream: S, state: Arc<Mutex<DavState>>) {
    let mut reader = BufReader::new(&mut stream);
    let mut request = String::new();
    if reader.read_line(&mut request).await.unwrap_or(0) == 0 {
        return;
    }
    let mut head = String::new();
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        if line.trim().is_empty() {
            break;
        }
        head.push_str(&line);
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let size: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0; size];
    if reader.read_exact(&mut body).await.is_err() {
        return;
    }
    let mut parts = request.split_ascii_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();

    if state.lock().unwrap().held {
        state.lock().unwrap().waiting += 1;
        while state.lock().unwrap().held {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        state.lock().unwrap().waiting -= 1;
    }
    let delay = state.lock().unwrap().delay;
    tokio::time::sleep(delay).await;
    let (status, extra, reply) = {
        let mut state = state.lock().unwrap();
        let answer = answer(&mut state, &method, &path, &headers, &body);
        state.log.push(Logged { method: method.clone(), path: path.clone(), status: answer.0, head, body });
        answer
    };
    let reason = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        207 => "Multi-Status",
        304 => "Not Modified",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        412 => "Precondition Failed",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        reply.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.write_all(&reply).await;
    let _ = stream.flush().await;
}

fn answer(
    state: &mut DavState,
    method: &str,
    path: &str,
    headers: &BTreeMap<String, String>,
    body: &[u8],
) -> (u16, String, Vec<u8>) {
    let expected = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", state.username, state.password))
    );
    if headers.get("authorization") != Some(&expected) {
        return (401, "WWW-Authenticate: Basic realm=\"Waft Test NAS\"\r\n".into(), vec![]);
    }
    let file = path.strip_prefix(FOLDER).unwrap_or(path);
    if let Some(index) =
        state.faults.iter().position(|f| f.method == method && (f.file == "*" || f.file == file))
    {
        let fault = &mut state.faults[index];
        if fault.skip > 0 {
            fault.skip -= 1;
        } else {
            let status = fault.status;
            fault.times -= 1;
            if fault.times == 0 {
                state.faults.remove(index);
            }
            return (status, String::new(), vec![]);
        }
    }
    let etag = |n: u64| format!("\"waft-{n}\"");
    match method {
        "PROPFIND" if path == FOLDER => {
            assert_eq!(headers.get("depth").map(String::as_str), Some("0"));
            let xml = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>{FOLDER}</d:href>\
                 <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop>\
                 <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"
            );
            (207, "Content-Type: application/xml; charset=utf-8\r\n".into(), xml.into_bytes())
        }
        "PROPFIND" => (404, String::new(), vec![]),
        "GET" => match state.files.get(path) {
            Some((bytes, tag)) => {
                if headers.get("if-none-match") == Some(&etag(*tag)) {
                    (304, format!("ETag: {}\r\n", etag(*tag)), vec![])
                } else {
                    (200, format!("ETag: {}\r\n", etag(*tag)), bytes.clone())
                }
            }
            None => (404, String::new(), vec![]),
        },
        "PUT" if path.starts_with(FOLDER) => {
            let current = state.files.get(path).map(|(_, tag)| etag(*tag));
            let allowed = match (headers.get("if-match"), headers.get("if-none-match")) {
                (Some(tag), _) => current.as_ref() == Some(tag),
                (None, Some(star)) if star == "*" => current.is_none(),
                _ => true,
            };
            if !allowed {
                return (412, String::new(), vec![]);
            }
            let tag = state.next_tag;
            state.next_tag += 1;
            let created = state.files.insert(path.to_owned(), (body.to_vec(), tag)).is_none();
            (if created { 201 } else { 204 }, format!("ETag: {}\r\n", etag(tag)), vec![])
        }
        "DELETE" => {
            let current = state.files.get(path).map(|(_, tag)| etag(*tag));
            match (current, headers.get("if-match")) {
                (None, _) => (404, String::new(), vec![]),
                (Some(current), Some(tag)) if &current != tag => (412, String::new(), vec![]),
                _ => {
                    state.files.remove(path);
                    (204, String::new(), vec![])
                }
            }
        }
        _ => (405, String::new(), vec![]),
    }
}
