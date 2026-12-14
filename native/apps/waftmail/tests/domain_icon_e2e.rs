//! The website icons of mailboxes on their own domain (`DomainIcon`, src/lib/domainIcon.ts,
//! the desktop's `get_domain_icon` compiled into waftmail-core, src/domain_icon.rs), fetched
//! as the desktop fetches them, against a stand-in for the web on this computer.
//!
//! A data directory holds three 自定义 IMAP mailboxes (`Core::insert_account_for_test`):
//! one whose site has an icon, one whose site has none, and one whose site can't be reached.
//! The app (`--demo domain-icon-e2e`) reaches the web only through this test's proxy on
//! 127.0.0.1 (HTTP_PROXY, HTTPS_PROXY), which refuses every HTTPS tunnel (so the desktop's
//! http:// fallback is taken) and answers plain HTTP for the first two sites only. The test
//! checks what each mailbox shows (the icon, or the letter), the cache the desktop keeps
//! (`<data>/domain-icons/v1/<domain>.png` 64px, `<domain>.miss` for a site without an icon, nothing
//! for one not reached), that each site's page was asked for once in the run, with the
//! desktop's user agent, and that a second run takes the icon and the miss from the cache and
//! asks again only for the site it couldn't reach.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use waftmail_core::models::{Account, AuthMethod, ProviderKind, ServerConfig};

const ICON: &str = "owner@icon.example";
const PLAIN: &str = "owner@plain.example";
const GONE: &str = "owner@gone.example";
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Waft";

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A 32×32 opaque PNG in one colour, its pixels stored without compression.
fn solid_png(rgb: [u8; 3]) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..32 {
        raw.push(0);
        for _ in 0..32 {
            raw.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    let mut zlib = vec![0x78, 0x01, 0x01];
    let len = raw.len() as u16;
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let chunk = |kind: &[u8], data: &[u8]| {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
        out
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&32u32.to_be_bytes());
    ihdr.extend_from_slice(&32u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(b"IHDR", &ihdr));
    png.extend(chunk(b"IDAT", &zlib));
    png.extend(chunk(b"IEND", &[]));
    png
}

/// What the proxy was asked: `CONNECT host:port` or `GET <absolute url>`, with the user agent.
type Log = Arc<Mutex<Vec<(String, String)>>>;

fn respond(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8]) {
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn serve(mut stream: TcpStream, log: Log, icon_png: &[u8]) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let mut agent = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("user-agent:").map(|_| line[11..].trim().to_owned()) {
            agent = value;
        }
    }
    let mut parts = request.split_whitespace();
    let (method, target) = (parts.next().unwrap_or("").to_owned(), parts.next().unwrap_or("").to_owned());
    log.lock().unwrap().push((format!("{method} {target}"), agent));
    if method == "CONNECT" {
        // No tunnels: every https:// attempt fails here, as on a network without TLS out.
        respond(&mut stream, "502 Bad Gateway", "text/plain", b"");
        return;
    }
    match target.as_str() {
        "http://icon.example/" => respond(
            &mut stream,
            "200 OK",
            "text/html",
            br#"<html><head><title>Icon</title><link rel="icon" href="/brand.png" sizes="32x32"></head><body>hi</body></html>"#,
        ),
        "http://icon.example/brand.png" => respond(&mut stream, "200 OK", "image/png", icon_png),
        "http://plain.example/" => respond(&mut stream, "200 OK", "text/html", b"<html><head><title>Plain</title></head><body>no icon</body></html>"),
        url if url.starts_with("http://icon.example/") || url.starts_with("http://plain.example/") => {
            respond(&mut stream, "404 Not Found", "text/plain", b"")
        }
        // Any other site: not reached.
        _ => respond(&mut stream, "502 Bad Gateway", "text/plain", b""),
    }
    let mut rest = Vec::new();
    let _ = reader.read_to_end(&mut rest);
}

fn proxy(log: Log) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let png = Arc::new(solid_png([0x2a, 0x6d, 0xf4]));
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let (log, png) = (log.clone(), png.clone());
            std::thread::spawn(move || serve(stream, log, &png));
        }
    });
    addr
}

fn run_app(data: &std::path::Path, proxy_url: &str) -> String {
    let mut command = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()));
    command
        .arg("--data-dir")
        .arg(data)
        .args(["--lang", "en", "--theme", "light", "--demo", "domain-icon-e2e"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in ["ALL_PROXY", "all_proxy", "http_proxy", "https_proxy", "no_proxy"] {
        command.env_remove(name);
    }
    command.env("HTTPS_PROXY", proxy_url).env("HTTP_PROXY", proxy_url).env("NO_PROXY", "127.0.0.1,localhost").env("WAFT_DOMAIN_ICON_LOG", "1");
    let mut child = command.spawn().expect("start the app");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            panic!("--demo domain-icon-e2e did not finish in 120s");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    println!("{out}");
    eprintln!("{err}");
    assert!(status.success(), "the client failed: {status}");
    out
}

fn account(id: &str, email: &str, color: &str) -> Account {
    Account {
        id: id.into(),
        email: email.into(),
        display_name: "Owner".into(),
        provider: ProviderKind::CustomImap,
        auth_method: AuthMethod::Password,
        color: color.into(),
        signature: String::new(),
        server_config: ServerConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: 9,
            imap_tls: true,
            smtp_host: "127.0.0.1".into(),
            smtp_port: 9,
            smtp_tls: "tls".into(),
            ..Default::default()
        },
        capabilities: waftmail_core::Core::provider_presets()
            .into_iter()
            .find(|p| p.id == ProviderKind::CustomImap)
            .expect("the 自定义 IMAP preset")
            .capabilities,
        // No credentials: the mailboxes wait for 重新授权 and never try their servers.
        needs_reauth: true,
        last_synced_at: None,
        unread_count: 0,
        created_at: 0,
    }
}

fn requests(log: &Log) -> Vec<String> {
    log.lock().unwrap().iter().map(|(request, _)| request.clone()).collect()
}

#[test]
fn mailboxes_on_their_own_domain_show_the_sites_icon_or_their_letter_as_the_desktop_does() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("domain-icon-e2e-{}", uuid::Uuid::new_v4()));
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    {
        let core = waftmail_core::Core::open(&data).unwrap();
        core.insert_account_for_test(&account("acc-icon", ICON, "#e8590c")).unwrap();
        core.insert_account_for_test(&account("acc-plain", PLAIN, "#0d9488")).unwrap();
        core.insert_account_for_test(&account("acc-gone", GONE, "#8e4ec6")).unwrap();
    }
    let log: Log = Default::default();
    let proxy_url = format!("http://{}", proxy(log.clone()));

    let out = run_app(&data, &proxy_url);
    assert!(out.contains(&format!("[domain-icon] {ICON}: icon")), "the site's icon isn't shown");
    assert!(out.contains(&format!("[domain-icon] {PLAIN}: letter")), "a site without an icon shows the letter");
    assert!(out.contains(&format!("[domain-icon] {GONE}: letter")), "a site not reached shows the letter");

    // The desktop's cache, `domain-icons/` and its CACHE_VERSION (providers/domain_icon.rs).
    let cache = data.join("domain-icons").join("v1");
    let png = std::fs::read(cache.join("icon.example.png")).expect("the icon is kept");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!((u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap())), (64, 64));
    assert!(cache.join("plain.example.miss").exists(), "a site without an icon is remembered");
    assert!(!cache.join("gone.example.miss").exists() && !cache.join("gone.example.png").exists(), "a site not reached is tried again");

    let first = requests(&log);
    println!("[domain-icon test] asked: {first:#?}");
    let count = |request: &str| first.iter().filter(|r| *r == request).count();
    // https first, then http, once per site in the run.
    assert_eq!(count("CONNECT icon.example:443"), 1);
    assert_eq!(count("GET http://icon.example/"), 1);
    assert_eq!(count("GET http://icon.example/brand.png"), 1);
    assert_eq!(count("GET http://plain.example/"), 1);
    assert_eq!(count("GET http://plain.example/favicon.ico"), 1);
    assert_eq!(count("GET http://www.plain.example/"), 1);
    assert_eq!(count("GET http://gone.example/"), 1);
    assert_eq!(count("GET http://www.gone.example/"), 1);
    let hosts = ["icon.example", "plain.example", "www.plain.example", "gone.example", "www.gone.example", "www.icon.example"];
    assert!(
        first.iter().all(|r| hosts.iter().any(|h| r == &format!("CONNECT {h}:443") || r.starts_with(&format!("GET http://{h}/")))),
        "something else was asked: {first:?}"
    );
    assert!(log.lock().unwrap().iter().filter(|(r, _)| r.starts_with("GET")).all(|(_, agent)| agent == USER_AGENT), "the user agent isn't the desktop's");

    // A second run: the icon and the miss come from the cache; only the site not reached is
    // asked again.
    log.lock().unwrap().clear();
    let out = run_app(&data, &proxy_url);
    assert!(out.contains(&format!("[domain-icon] {ICON}: icon")) && out.contains(&format!("[domain-icon] {PLAIN}: letter")));
    let second = requests(&log);
    println!("[domain-icon test] asked again: {second:#?}");
    assert!(second.iter().all(|r| r.contains("gone.example")), "the cache wasn't used: {second:?}");
    assert!(second.iter().any(|r| r == "GET http://gone.example/"));
}
