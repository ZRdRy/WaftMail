//! Microsoft sign-in end to end with the window (`--demo mail-oauth-e2e`, see
//! src/app/mail/oauth_e2e.rs), against stand-ins on this computer. Never contacts Microsoft:
//!
//! - the data directory is made here with one Outlook mailbox stored as a sign-in would have,
//!   waiting for 重新授权, without credentials (`Core::insert_account_for_test`);
//! - the sign-in page goes to this test, which plays the browser: it reads the page's address
//!   from the app (`[oauth-e2e] open …`), checks it, and calls the app's loopback callback as
//!   the browser would after the user declined or signed in;
//! - the app reaches `login.microsoftonline.com` and `graph.microsoft.com` through this test's
//!   proxy on 127.0.0.1 (HTTPS_PROXY), which answers for both with a certificate from an
//!   authority made for this run, trusted by this test build only (SSL_CERT_FILE); any other
//!   name is refused there. The token endpoint checks the code, the client id, the redirect
//!   address and the PKCE verifier against what the browser saw. The owner's access token
//!   expires immediately. Its first renewal omits a usable replacement refresh token.
//!   Only a second renewal with the retained token can read the synthetic inbox delta.
//!
//! Without a Microsoft client id in the build (as in this repository), 添加邮箱账号 › Outlook
//! must say sign-in is off; with one (`WAFT_OUTLOOK_CLIENT_ID` at build time), it adds a second
//! mailbox through the same stand-ins. The window opens on the screen for the length of the run.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use mock_servers::TestTls;
use sha2::Digest;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader as AsyncBufReader};
use waftmail_core::models::{Account, AuthMethod, ProviderKind, ServerConfig};

const OWNER: &str = "owner@example.test";
const NEW: &str = "new@example.test";
/// The client id saved with the stored mailbox (a reauthorization uses it).
const CLIENT_ID: &str = "loopback-client";
const LOGIN: &str = "login.microsoftonline.com";
const GRAPH: &str = "graph.microsoft.com";
const INBOX: &str = "AQMkADAwATM0MDAAInbox";

/// A sign-in the browser finished: what the token endpoint must be shown for its code.
#[derive(Clone, Debug)]
struct Grant {
    email: String,
    client_id: String,
    redirect_uri: String,
    challenge: String,
}

#[derive(Default)]
struct Microsoft {
    grants: HashMap<String, Grant>,
    /// Record routes, never the authorization codes, verifiers or token request bodies.
    requests: Vec<(String, String, String)>,
    exchanges: usize,
    owner_refreshes: usize,
    owner_delta: bool,
    /// Every CONNECT's host and port, also the refused ones.
    connects: Vec<String>,
    /// Problems the stand-in saw (a wrong verifier, client id, redirect address…).
    problems: Vec<String>,
}

type Shared = Arc<Mutex<Microsoft>>;

fn json(status: &str, body: serde_json::Value) -> String {
    let body = body.to_string();
    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// The answer of `login.microsoftonline.com` or `graph.microsoft.com` to one request.
fn answer(ms: &Shared, host: &str, method: &str, path: &str, headers: &HashMap<String, String>, body: &str) -> String {
    let mut ms = ms.lock().unwrap();
    let route = path.split('?').next().unwrap_or_default();
    ms.requests.push((host.to_owned(), method.to_owned(), route.to_owned()));
    let bearer = headers.get("authorization").and_then(|v| v.strip_prefix("Bearer ")).unwrap_or_default().to_owned();
    let signed_in = bearer.strip_prefix("access-").map(str::to_owned);
    match (host, method, route) {
        (LOGIN, "POST", "/common/oauth2/v2.0/token") => {
            let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes()).into_owned().collect();
            let field = |k: &str| form.get(k).cloned().unwrap_or_default();
            match field("grant_type").as_str() {
                "authorization_code" => {
                    ms.exchanges += 1;
                    let Some(grant) = ms.grants.remove(&field("code")) else {
                        ms.problems.push("token asked for an unknown or used code".into());
                        return json("400 Bad Request", serde_json::json!({ "error": "invalid_grant" }));
                    };
                    let verifier = field("code_verifier");
                    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()));
                    let mut wrong = Vec::new();
                    if challenge != grant.challenge {
                        wrong.push("the PKCE verifier does not match the challenge");
                    }
                    if field("client_id") != grant.client_id {
                        wrong.push("another client id");
                    }
                    if field("redirect_uri") != grant.redirect_uri {
                        wrong.push("another redirect address");
                    }
                    if !wrong.is_empty() {
                        ms.problems.push(format!("token request: {}", wrong.join(", ")));
                        return json("400 Bad Request", serde_json::json!({ "error": "invalid_grant" }));
                    }
                    json(
                        "200 OK",
                        serde_json::json!({
                            "access_token": format!("access-{}", grant.email),
                            "refresh_token": format!("refresh-{}", grant.email),
                            "expires_in": if grant.email == OWNER { 0 } else { 3600 },
                            "token_type": "Bearer",
                        }),
                    )
                }
                "refresh_token" => {
                    if field("refresh_token") != format!("refresh-{OWNER}") || field("client_id") != CLIENT_ID {
                        ms.problems.push("refresh does not match the stored mailbox and client".into());
                        return json("400 Bad Request", serde_json::json!({ "error": "invalid_grant" }));
                    }
                    ms.owner_refreshes += 1;
                    // Sync checks access before draining writes, then before the Graph
                    // read. The first grant remains inside the proactive renewal window.
                    // A client that saved the blank refresh token cannot get the second.
                    if ms.owner_refreshes == 1 {
                        return json("200 OK", serde_json::json!({
                            "access_token": "short-lived", "refresh_token": "", "expires_in": 60, "token_type": "Bearer"
                        }));
                    }
                    json(
                        "200 OK",
                        serde_json::json!({ "access_token": "renewed-owner", "refresh_token": "rotated", "expires_in": 3600, "token_type": "Bearer" }),
                    )
                }
                other => {
                    ms.problems.push(format!("token request with grant_type {other:?}"));
                    json("400 Bad Request", serde_json::json!({ "error": "unsupported_grant_type" }))
                }
            }
        }
        (GRAPH, "GET", "/v1.0/me") => match signed_in {
            Some(email) => {
                // A linked sign-in address can differ from the Outlook mailbox.
                // Only return proxyAddresses when the client actually requested it.
                let mut profile = serde_json::json!({
                    "mail": "linked@example.test",
                    "userPrincipalName": "login@example.test",
                    "displayName": if email == OWNER { "Owner" } else { "linked@example.test" },
                });
                let query = path.split_once('?').map(|(_, q)| q).unwrap_or_default();
                if url::form_urlencoded::parse(query.as_bytes())
                    .any(|(key, fields)| key == "$select" && fields.split(',').any(|f| f == "proxyAddresses"))
                {
                    profile["proxyAddresses"] = serde_json::json!(["smtp:linked@example.test", format!("SMTP:{email}")]);
                }
                json("200 OK", profile)
            }
            None => json("401 Unauthorized", serde_json::json!({ "error": { "code": "InvalidAuthenticationToken" } })),
        },
        (GRAPH, "GET", "/v1.0/me/mailFolders/inbox") if signed_in.is_some() || bearer == "renewed-owner" => {
            json("200 OK", serde_json::json!({ "id": INBOX, "displayName": "Inbox" }))
        }
        (GRAPH, "GET", "/v1.0/me/mailFolders") if bearer == "renewed-owner" => {
            json("200 OK", serde_json::json!({ "value": [{ "id": INBOX, "displayName": "Inbox", "childFolderCount": 0 }] }))
        }
        (GRAPH, "GET", p) if bearer == "renewed-owner" && p == format!("/v1.0/me/mailFolders/{INBOX}/messages/delta") => {
            ms.owner_delta = true;
            json("200 OK", serde_json::json!({
                "value": [{
                    "id": "fixture-refresh", "conversationId": "fixture-refresh",
                    "subject": "Synthetic renewal", "isRead": false, "hasAttachments": false,
                    "body": { "contentType": "text", "content": "Synthetic renewal" }
                }],
                "@odata.deltaLink": format!("https://{GRAPH}{p}?cursor=1")
            }))
        }
        // This mailbox has no other well-known Graph folders.
        (GRAPH, "GET", p) if bearer == "renewed-owner" && p.starts_with("/v1.0/me/mailFolders/") => {
            json("404 Not Found", serde_json::json!({}))
        }
        _ => json("503 Service Unavailable", serde_json::json!({ "error": { "code": "ServiceUnavailable" } })),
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

/// The proxy: CONNECT to Microsoft's two names is answered here over TLS; anything else is
/// refused.
async fn proxy(tls: &TestTls, ms: Shared) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let acceptor = tls.acceptor_for(&[LOGIN, GRAPH]);
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { return };
            let (acceptor, ms) = (acceptor.clone(), ms.clone());
            tokio::spawn(async move {
                let mut tcp = AsyncBufReader::new(tcp);
                let Some((method, target, _, _)) = read_request(&mut tcp).await else { return };
                ms.lock().unwrap().connects.push(format!("{method} {target}"));
                let host = target.strip_suffix(":443").unwrap_or_default().to_owned();
                if method != "CONNECT" || (host != LOGIN && host != GRAPH) {
                    reply(tcp.get_mut(), "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    return;
                }
                reply(tcp.get_mut(), "HTTP/1.1 200 Connection Established\r\n\r\n").await;
                let Ok(tls) = acceptor.accept(tcp.into_inner()).await else { return };
                let mut tls = AsyncBufReader::new(tls);
                if let Some((method, path, headers, body)) = read_request(&mut tls).await {
                    let text = answer(&ms, &host, &method, &path, &headers, &body);
                    reply(tls.get_mut(), &text).await;
                    let _ = tls.get_mut().shutdown().await;
                }
            });
        }
    });
    addr
}

/// What the browser does with a sign-in page: checks it, then calls the app's callback.
/// Returns the callback's HTTP status line.
fn browse(page: &str, next: &str, expected_client: &str, ms: &Shared) -> Result<String, String> {
    let url = url::Url::parse(page).map_err(|e| format!("invalid authorization URL: {e}"))?;
    let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
    let get = |k: &str| query.get(k).cloned().unwrap_or_default();
    let mut wrong = Vec::new();
    if url.scheme() != "https" || url.host_str() != Some(LOGIN) || url.path() != "/common/oauth2/v2.0/authorize" {
        wrong.push("unexpected authorization endpoint".to_owned());
    }
    for (k, v) in [("response_type", "code"), ("code_challenge_method", "S256"), ("client_id", expected_client)] {
        if get(k) != v {
            wrong.push(format!("unexpected {k}"));
        }
    }
    if !get("scope").contains("offline_access") {
        wrong.push("no offline_access".to_owned());
    }
    let reauthorizing = !next.ends_with(NEW);
    if reauthorizing && get("login_hint") != OWNER {
        wrong.push("unexpected login_hint".to_owned());
    }
    let callback = url::Url::parse(&get("redirect_uri")).map_err(|e| format!("redirect_uri: {e}"))?;
    if callback.scheme() != "http" || !matches!(callback.host_str(), Some("127.0.0.1" | "localhost")) || callback.path() != "/oauth/callback" {
        wrong.push("unexpected redirect_uri".to_owned());
    }
    if get("state").is_empty() || get("code_challenge").len() != 43 {
        wrong.push("no state or challenge".into());
    }
    if !wrong.is_empty() {
        return Err(format!("sign-in page: {}", wrong.join("; ")));
    }
    let state = get("state");
    let path = if next == "decline" {
        format!("/oauth/callback?error=access_denied&error_description=declined&state={state}")
    } else {
        let email = next.strip_prefix("sign in as ").ok_or(format!("unknown step {next:?}"))?;
        let code = format!("code-{}", uuid::Uuid::new_v4());
        let grant = Grant { email: email.to_owned(), client_id: get("client_id"), redirect_uri: get("redirect_uri"), challenge: get("code_challenge") };
        ms.lock().unwrap().grants.insert(code.clone(), grant);
        format!("/oauth/callback?code={code}&state={state}")
    };
    let mut browser = std::net::TcpStream::connect(("127.0.0.1", callback.port().unwrap_or(80))).map_err(|e| format!("the callback: {e}"))?;
    browser.set_read_timeout(Some(Duration::from_secs(20))).ok();
    // In one write, as a browser sends it: the app reads the callback with a single `read`
    // (`oauth.rs`), and `write!` on a socket would send the request in pieces.
    let request = format!("GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n", callback.host_str().unwrap_or_default());
    browser.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
    let mut answer = String::new();
    let _ = browser.read_to_string(&mut answer);
    Ok(answer.lines().next().unwrap_or_default().to_owned())
}

#[test]
fn microsoft_sign_in_through_the_window_against_stand_ins() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("oauth-e2e-{}", uuid::Uuid::new_v4()));
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();

    // The mailbox, as a sign-in stored it, now waiting for 重新授权; no credentials.
    {
        let core = waftmail_core::Core::open(&data).unwrap();
        let outlook = waftmail_core::Core::provider_presets().into_iter().find(|p| p.id == ProviderKind::Outlook).unwrap();
        let configured = outlook.oauth_configured;
        println!("[oauth-e2e test] this build has a Microsoft client id: {configured}");
        core.insert_account_for_test(&Account {
            id: "acc-oauth-owner".into(),
            email: OWNER.into(),
            display_name: "Owner".into(),
            provider: ProviderKind::Outlook,
            auth_method: AuthMethod::Oauth,
            color: "#0090FF".into(),
            signature: String::new(),
            server_config: ServerConfig { oauth_client_id: Some(CLIENT_ID.into()), ..Default::default() },
            capabilities: outlook.capabilities,
            needs_reauth: true,
            last_synced_at: None,
            unread_count: 0,
            created_at: 0,
        })
        .unwrap();
    }

    let ms: Shared = Default::default();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let proxy_addr = runtime.block_on(proxy(&tls, ms.clone()));
    let proxy_url = format!("http://{proxy_addr}");

    let mut command = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()));
    command
        .arg("--data-dir")
        .arg(&data)
        .args(["--lang", "zh-CN", "--demo", "mail-oauth-e2e"])
        .env("SSL_CERT_FILE", &ca)
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    for name in ["ALL_PROXY", "all_proxy", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_DIR"] {
        command.env_remove(name);
    }
    command.env("HTTPS_PROXY", &proxy_url).env("HTTP_PROXY", &proxy_url).env("NO_PROXY", "127.0.0.1,localhost");
    let mut child = command.spawn().expect("start the app");
    let (lines_tx, lines_rx) = mpsc::channel::<String>();
    let reader = {
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if !line.starts_with("[oauth-e2e] open ") {
                    println!("{line}");
                }
                if lines_tx.send(line).is_err() {
                    break;
                }
            }
        })
    };

    let mut log = Vec::new();
    let mut callbacks = Vec::new();
    let mut next: Option<String> = None;
    let mut available = None;
    let outcome = loop {
        let line = match lines_rx.recv_timeout(Duration::from_secs(120)) {
            Ok(line) => line,
            Err(e) => {
                let _ = child.kill();
                break Err(format!("no word from the app: {e}"));
            }
        };
        if !line.starts_with("[oauth-e2e] open ") {
            log.push(line.clone());
        }
        if line == "[oauth-e2e] PASS" {
            break Ok(());
        }
        if line.starts_with("[oauth-e2e] FAIL") {
            break Err(line);
        }
        if let Some(value) = line.strip_prefix("[oauth-e2e] Outlook sign-in available: ") {
            available = Some(value == "true");
        }
        if let Some(step) = line.strip_prefix("[oauth-e2e] next ") {
            next = Some(step.to_owned());
        }
        if let Some(page) = line.strip_prefix("[oauth-e2e] open ") {
            let Some(step) = next.take() else {
                let _ = child.kill();
                break Err("a sign-in page opened unasked".to_owned());
            };
            // A new sign-in uses the build's client id; a reauthorization the saved one.
            let expected_client = if step.ends_with(NEW) {
                url::Url::parse(page).ok().and_then(|u| u.query_pairs().find(|(k, _)| k == "client_id").map(|(_, v)| v.into_owned())).unwrap_or_default()
            } else {
                CLIENT_ID.to_owned()
            };
            match browse(page, &step, &expected_client, &ms) {
                Ok(status) => callbacks.push((step, status)),
                Err(e) => {
                    let _ = child.kill();
                    break Err(e);
                }
            }
        }
    };
    let status = child.wait().unwrap();
    reader.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
    let ms = ms.lock().unwrap();
    println!("[oauth-e2e test] owner refreshes={} renewed delta={}", ms.owner_refreshes, ms.owner_delta);
    if let Err(e) = outcome {
        panic!(
            "{e}\n{log:#?}\nthe browser's callbacks: {callbacks:#?}\nproxy: {:#?}\nrequests: {:#?}\nproblems: {:#?}",
            ms.connects, ms.requests, ms.problems
        );
    }
    assert!(status.success(), "{status}: {log:#?}");

    assert!(ms.problems.is_empty(), "{:#?}", ms.problems);
    let available = available.expect("the run said whether Outlook sign-in is available");
    // The browser's callback: declined (400), then signed in (200); before them a new mailbox
    // when the build can sign in.
    let mut expected = vec![("decline".to_owned(), "HTTP/1.1 400 Bad Request".to_owned()), (format!("sign in as {OWNER}"), "HTTP/1.1 200 OK".to_owned())];
    if available {
        expected.insert(0, (format!("sign in as {NEW}"), "HTTP/1.1 200 OK".to_owned()));
    }
    assert_eq!(callbacks, expected, "{log:#?}");
    // One code exchanged per sign-in (none for the declined one), each used.
    assert_eq!(ms.exchanges, if available { 2 } else { 1 }, "{:#?}", ms.requests);
    assert!(ms.grants.is_empty(), "codes left unused: {}", ms.grants.len());
    assert_eq!(ms.owner_refreshes, 2, "the owner must renew again with the retained refresh token");
    assert!(ms.owner_delta, "only the renewed bearer can read the owner's inbox");
    // The mailbox was read with the new token: who it is, and its Inbox.
    let asked = |path: &str| ms.requests.iter().any(|(h, m, p)| h == GRAPH && m == "GET" && p == path);
    assert!(asked("/v1.0/me") && asked("/v1.0/me/mailFolders/inbox"), "{:#?}", ms.requests);
    // Through the proxy only Microsoft's two names were asked for.
    let elsewhere: Vec<&String> = ms.connects.iter().filter(|c| *c != &format!("CONNECT {LOGIN}:443") && *c != &format!("CONNECT {GRAPH}:443")).collect();
    assert!(elsewhere.is_empty(), "the app asked the proxy for {elsewhere:?}");
}
