//! The reader's mail security in the native window end to end (`--demo security-e2e`,
//! src/app/security/e2e.rs): four synthetic mails on a loopback IMAP server (a plain one, a
//! spoofed PayPal notice whose SPF, DKIM and DMARC failed, a sender whose domain imitates
//! apple with a Cyrillic letter, an invoice with a link to a bare IP address). The window
//! checks the list's shields, the card of each, the domain lookups, the decision model's
//! hints, the details, AI review with consent, and moving the notice to Junk and back with the
//! confirmation and the undo. This test then checks what left the app, and how.
//!
//! Nothing leaves the machine. Mail is on 127.0.0.1; the sender-domain lookups (DNS over
//! HTTPS, `cloudflare-dns.com`) and the AI service (`review.model.example`) are reached
//! through this test's proxy on 127.0.0.1 (HTTPS_PROXY), which answers for both names with a
//! certificate from an authority made for this run, trusted by this test build only
//! (SSL_CERT_FILE). So is the website icon the sidebar asks for the reader's own mail domain
//! (`loadDomainIcon` for a mailbox on its own domain, src/domain_icon.rs; the backend's
//! src-tauri/src/providers/domain_icon.rs reads the home page, then its icon): only the home
//! page and `/favicon.ico`, once each, and never any sender's domain. Every other CONNECT or
//! request is refused and listed, and the test fails if there was one. The window opens on the
//! screen for the length of the run.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader as AsyncBufReader};

/// On a mail domain of its own (no mail comes from it): its website icon is the only request
/// about a domain the app may make besides the senders' DNS lookups.
const USER: &str = "reader@reader-home.example";
/// The reader's own domain and its `www.`, where the backend looks for the website icon.
const ICON_HOSTS: [&str; 2] = ["reader-home.example", "www.reader-home.example"];
/// The senders' domains (and the bare IP addresses their links lead to): nothing may be
/// fetched from them, only their DNS records looked up.
const SENDER_HOSTS: [&str; 6] = ["example.test", "paypa1-security.example", "xn--pple-43d.example", "vendor.example", "45.83.12.7", "203.0.113.8"];
const PASSWORD: &str = "loopback-app-password";
const DOH: &str = "cloudflare-dns.com";
const AI: &str = "review.model.example";
const REVIEW_KEY: &str = "loopback-review-key";
/// The AI's opinion of the spoofed notice.
const NOTE: &str = "发件域名 paypa1-security.example 并非 PayPal 所有，邮件要求填写密码和验证码，应视为钓鱼邮件。";

#[derive(Default)]
struct Seen {
    /// Every CONNECT's target, also the refused ones.
    connects: Vec<String>,
    /// DNS over HTTPS: (name, type).
    dns: Vec<(String, String)>,
    /// The AI service: (path, Authorization, JSON body).
    ai: Vec<(String, String, serde_json::Value)>,
    /// The website icon: `scheme://host/path` of each request.
    icons: Vec<String>,
    /// Requests the stand-ins did not expect.
    problems: Vec<String>,
}

type Shared = Arc<Mutex<Seen>>;

fn json(status: &str, body: serde_json::Value) -> String {
    let body = body.to_string();
    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// What `cloudflare-dns.com` answers: the spoofed domain does not exist (NXDOMAIN), the
/// look-alike one has mail servers and SPF but no DMARC policy.
fn dns_answer(name: &str, rr: &str) -> serde_json::Value {
    let records: Vec<(u16, &str)> = match (name, rr) {
        ("xn--pple-43d.example", "MX") => vec![(15, "10 mx1.xn--pple-43d.example.")],
        ("xn--pple-43d.example", "TXT") => vec![(16, "\"v=spf1 ip4:198.51.100.7 -all\"")],
        _ => Vec::new(),
    };
    if records.is_empty() {
        return serde_json::json!({ "Status": 3, "TC": false, "RD": true, "RA": true, "Question": [{ "name": name, "type": 1 }] });
    }
    let answer: Vec<_> = records.iter().map(|(t, d)| serde_json::json!({ "name": name, "type": t, "TTL": 300, "data": d })).collect();
    serde_json::json!({ "Status": 0, "TC": false, "RD": true, "RA": true, "Answer": answer })
}

fn answer(seen: &Shared, host: &str, method: &str, path: &str, headers: &HashMap<String, String>, body: &str) -> String {
    let mut seen = seen.lock().unwrap();
    match (host, method, path.split('?').next().unwrap_or_default()) {
        (DOH, "GET", "/dns-query") => {
            let query: HashMap<String, String> =
                url::form_urlencoded::parse(path.split_once('?').map(|(_, q)| q).unwrap_or_default().as_bytes()).into_owned().collect();
            let (name, rr) = (query.get("name").cloned().unwrap_or_default(), query.get("type").cloned().unwrap_or_default());
            if headers.get("accept").map(String::as_str) != Some("application/dns-json") {
                seen.problems.push(format!("DNS over HTTPS without its Accept: {headers:?}"));
            }
            seen.dns.push((name.clone(), rr.clone()));
            json("200 OK", dns_answer(&name, &rr))
        }
        (AI, "POST", "/v1/chat/completions") => {
            let request: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
            seen.ai.push((path.to_owned(), headers.get("authorization").cloned().unwrap_or_default(), request));
            let content = serde_json::json!({ "note": NOTE }).to_string();
            json(
                "200 OK",
                serde_json::json!({
                    "id": "chatcmpl-loopback", "object": "chat.completion", "model": "review-model",
                    "choices": [{ "index": 0, "message": { "role": "assistant", "content": content }, "finish_reason": "stop" }],
                }),
            )
        }
        _ if ICON_HOSTS.contains(&host) => icon_answer(&mut seen, "https", host, method, path),
        _ => {
            seen.problems.push(format!("{host}: {method} {path}"));
            json("404 Not Found", serde_json::json!({ "error": "not here" }))
        }
    }
}

/// The reader's own site: a home page without icon links, and no `/favicon.ico` (the backend
/// then remembers the domain has no icon). Anything else there is a problem.
fn icon_answer(seen: &mut Seen, scheme: &str, host: &str, method: &str, path: &str) -> String {
    seen.icons.push(format!("{scheme}://{host}{path}"));
    match (method, path) {
        ("GET", "/") => {
            let page = "<!doctype html><html><head><title>Reader home</title></head><body></body></html>";
            format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len())
        }
        ("GET", "/favicon.ico") => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
        _ => {
            seen.problems.push(format!("{scheme}://{host}: {method} {path}"));
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
        }
    }
}

/// Reads one HTTP request (head and Content-Length body) from `stream`.
async fn read_request<S: tokio::io::AsyncRead + Unpin>(
    stream: &mut AsyncBufReader<S>,
) -> Option<(String, String, HashMap<String, String>, String)> {
    let mut first = String::new();
    if stream.read_line(&mut first).await.ok()? == 0 {
        return None;
    }
    let mut parts = first.split_whitespace();
    let (method, path) = (parts.next()?.to_owned(), parts.next()?.to_owned());
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        stream.read_line(&mut line).await.ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    let length = headers.get("content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.ok()?;
    Some((method, path, headers, String::from_utf8_lossy(&body).into_owned()))
}

async fn reply<S: AsyncWrite + Unpin>(stream: &mut S, text: &str) {
    let _ = stream.write_all(text.as_bytes()).await;
    let _ = stream.flush().await;
}

/// The proxy: CONNECT to the two names and the reader's own site is answered here over TLS,
/// a plain-HTTP request for the reader's own site too (the backend's fallback when HTTPS
/// fails); anything else is refused.
async fn proxy(tls: &TestTls, seen: Shared) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let acceptor = tls.acceptor_for(&[DOH, AI, ICON_HOSTS[0], ICON_HOSTS[1]]);
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { return };
            let (acceptor, seen) = (acceptor.clone(), seen.clone());
            tokio::spawn(async move {
                let mut tcp = AsyncBufReader::new(tcp);
                let Some((method, target, _, _)) = read_request(&mut tcp).await else { return };
                seen.lock().unwrap().connects.push(format!("{method} {target}"));
                if let Some(rest) = target.strip_prefix("http://") {
                    let (host, path) = rest.split_once('/').map(|(h, p)| (h.to_owned(), format!("/{p}"))).unwrap_or((rest.to_owned(), "/".into()));
                    let text = if ICON_HOSTS.contains(&host.as_str()) {
                        icon_answer(&mut seen.lock().unwrap(), "http", &host, &method, &path)
                    } else {
                        "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
                    };
                    reply(tcp.get_mut(), &text).await;
                    return;
                }
                let host = target.strip_suffix(":443").unwrap_or_default().to_owned();
                if method != "CONNECT" || (host != DOH && host != AI && !ICON_HOSTS.contains(&host.as_str())) {
                    reply(tcp.get_mut(), "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    return;
                }
                reply(tcp.get_mut(), "HTTP/1.1 200 Connection Established\r\n\r\n").await;
                let Ok(tls) = acceptor.accept(tcp.into_inner()).await else { return };
                let mut tls = AsyncBufReader::new(tls);
                if let Some((method, path, headers, body)) = read_request(&mut tls).await {
                    let text = answer(&seen, &host, &method, &path, &headers, &body);
                    reply(tls.get_mut(), &text).await;
                    let _ = tls.get_mut().shutdown().await;
                }
            });
        }
    });
    addr
}

fn mail(id: &str, from: &str, extra: &str, subject: &str, date: &str, html: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: Reader <{USER}>\r\n{extra}Subject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{html}\r\n"
    )
    .into_bytes()
}

#[test]
fn the_security_card_works_as_in_the_app() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("security-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();

    let now = chrono::Utc::now();
    let at = |minutes: i64| (now - chrono::Duration::minutes(minutes)).to_rfc2822();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 41),
        ImapFolder::new("Sent", r"\Sent", 42),
        ImapFolder::new("Drafts", r"\Drafts", 43),
        ImapFolder::new("Trash", r"\Trash", 44),
        ImapFolder::new("Junk", r"\Junk", 45),
    ];
    folders[0].add(
        mail(
            "statement@example.test",
            "Alice Chen <alice@example.test>",
            "",
            "Monthly statement ready",
            &at(40),
            "<p>Hi,</p><p>The statement for November is on the shared drive as usual. No action is needed.</p><p>Alice</p>",
        ),
        &[],
    );
    // Its sender's domain is not PayPal's, and the receiving server says so.
    folders[0].add(
        mail(
            "notice@paypa1-security.example",
            "PayPal Security <service@paypa1-security.example>",
            "Authentication-Results: mx.example.test; spf=fail smtp.mailfrom=paypa1-security.example; dkim=fail header.d=paypa1-security.example; dmarc=fail (p=NONE) header.from=paypa1-security.example\r\nReceived-SPF: fail (mx.example.test: domain of paypa1-security.example does not designate 203.0.113.50 as permitted sender)\r\n",
            "PayPal: unusual sign-in on your account",
            &at(30),
            "<p>Urgent: your account will be suspended within 24 hours. Please provide the following details to keep access.</p>\
             <p>Username:<br>Password:<br>Verification code:</p>\
             <p><a href=\"http://45.83.12.7/login\">Review sign-in activity</a></p>",
        ),
        &[],
    );
    // "аpple" with a Cyrillic а.
    folders[0].add(
        mail(
            "locked@xn--pple-43d.example",
            "Apple Support <support@\u{0430}pple.example>",
            "",
            "Apple ID locked",
            &at(20),
            "<p>Your Apple ID was locked for security reasons. Sign in to unlock it.</p>",
        ),
        &[],
    );
    folders[0].add(
        mail(
            "invoice-4471@vendor.example",
            "Billing <billing@vendor.example>",
            "",
            "Invoice 4471 question",
            &at(10),
            "<p>Your account will be suspended within 24 hours unless you confirm your password at \
             <a href=\"http://203.0.113.8/verify\">http://203.0.113.8/verify</a>.</p>",
        ),
        &[],
    );

    let servers = tokio::runtime::Runtime::new().unwrap();
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let seen: Shared = Default::default();
    let proxy_addr = servers.block_on(proxy(&tls, seen.clone()));
    let proxy_url = format!("http://{proxy_addr}");

    let mut command = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()));
    command
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--lang", "zh-CN", "--demo", &format!("security-e2e:{}:{}", imap.addr.port(), smtp.addr.port())])
        .env("SSL_CERT_FILE", &ca)
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    for name in ["ALL_PROXY", "all_proxy", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_DIR"] {
        command.env_remove(name);
    }
    command.env("HTTPS_PROXY", &proxy_url).env("HTTP_PROXY", &proxy_url).env("NO_PROXY", "127.0.0.1,localhost");
    let mut child = command.spawn().expect("start the app");
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader = {
        let (stdout, lines) = (child.stdout.take().unwrap(), lines.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                lines.lock().unwrap().push(line);
            }
        })
    };
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(300) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the app did not finish: {:?}", lines.lock().unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    reader.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    let seen = seen.lock().unwrap();
    println!("proxy CONNECTs: {:?}", seen.connects);
    println!("DNS over HTTPS: {:?}", seen.dns);
    println!("website icon: {:?}", seen.icons);
    assert!(status.success() && lines.iter().any(|l| l == "[security-e2e] PASS"), "{status}: {lines:#?}");

    // Only the names the test answers were asked for; nothing else tried to leave.
    for c in &seen.connects {
        let answered = [DOH, AI].iter().chain(ICON_HOSTS.iter()).any(|h| c == &format!("CONNECT {h}:443"))
            || ICON_HOSTS.iter().any(|h| c == &format!("GET http://{h}/") || c == &format!("GET http://{h}/favicon.ico"));
        assert!(answered, "unexpected: {c} ({:?})", seen.connects);
    }
    assert!(seen.problems.is_empty(), "{:?}", seen.problems);
    // No sender's domain (or the addresses their links lead to) was reached, over any scheme.
    for sender in SENDER_HOSTS {
        let reached: Vec<&String> = seen.connects.iter().filter(|c| c.split_whitespace().nth(1).is_some_and(|t| {
            let host = t.trim_start_matches("http://").trim_start_matches("https://");
            let host = host.split(['/', ':']).next().unwrap_or_default();
            host == sender || host.ends_with(&format!(".{sender}"))
        })).collect();
        assert!(reached.is_empty(), "{sender} was reached: {reached:?}");
    }
    // The website icon of the reader's own domain: its home page and its /favicon.ico, each at
    // most once (an answer is kept for the run, and the backend stops at the first site whose
    // home page loads).
    for icon in &seen.icons {
        let count = seen.icons.iter().filter(|i| *i == icon).count();
        assert_eq!(count, 1, "asked more than once: {icon} ({:?})", seen.icons);
        assert!(icon.ends_with('/') || icon.ends_with("/favicon.ico"), "{icon}");
    }
    // Each suspicious sender's three records asked once (the lookup pressed again in the
    // details is answered from the app's 10-minute cache); never the plain mail's sender.
    let asked = |name: &str| seen.dns.iter().filter(|(n, _)| n == name || n == &format!("_dmarc.{name}")).count();
    assert_eq!(asked("paypa1-security.example"), 3, "{:?}", seen.dns);
    assert_eq!(asked("xn--pple-43d.example"), 3, "{:?}", seen.dns);
    assert_eq!(asked("example.test"), 0, "{:?}", seen.dns);
    // The invoice, the newest mail, is looked up only if the list opened it by itself as the
    // window started (before the run selected another).
    assert!(matches!(asked("vendor.example"), 0 | 3), "{:?}", seen.dns);
    // The AI service: asked twice (after consent, then again), with its key, the masked
    // excerpt and none of the reader's own address.
    assert_eq!(seen.ai.len(), 2, "{:?}", seen.ai.iter().map(|a| &a.0).collect::<Vec<_>>());
    for (_, authorization, body) in &seen.ai {
        assert_eq!(authorization, &format!("Bearer {REVIEW_KEY}"));
        assert_eq!(body["model"], "review-model");
        let user = body["messages"].as_array().and_then(|m| m.iter().find(|m| m["role"] == "user")).and_then(|m| m["content"].as_str()).unwrap_or_default();
        assert!(!user.is_empty(), "{body}");
        assert!(!user.contains(USER), "the reader's address went to the AI service: {user}");
        assert!(!user.contains("http://45.83.12.7/login"), "the link went to the AI service unmasked: {user}");
    }
    // On the server: the move undone within its window never reached it; the second went to
    // Junk after the window, and 这封移回收件箱 brought it back. Nothing else moved.
    let state = imap.state.lock().unwrap();
    let moves: Vec<&String> = state.log.iter().filter(|l| l.contains("MOVE")).collect();
    println!("IMAP moves: {moves:?}");
    assert_eq!(moves.len(), 2, "{moves:?}");
    assert!(moves[0].contains("Junk"), "{moves:?}");
    assert!(moves[1].contains("INBOX"), "{moves:?}");
    let in_folder = |folder: &str| state.folder(folder).map(|f| f.messages.len()).unwrap_or_default();
    assert_eq!(in_folder("Junk"), 0, "{moves:?}");
    assert_eq!(in_folder("INBOX"), 4, "{moves:?}");
    let _ = std::fs::remove_dir_all(&root);
}
