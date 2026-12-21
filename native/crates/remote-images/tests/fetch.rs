//! The picture client against a local HTTPS server (tests/support/server.rs). No request leaves
//! 127.0.0.1.

#[path = "support/server.rs"]
mod server;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use server::{encode, png, ImageServer};
use waftmail_mail_html::{
    frame_document, Appearance, MailDocument, MailDocumentOptions, RemoteRequest, ResourcePolicy,
};
use waftmail_remote_images::{Limits, RemoteImages, ACCEPT, USER_AGENT};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap()
}

fn client(server: &ImageServer, limits: Limits) -> Arc<RemoteImages> {
    Arc::new(RemoteImages::with_roots(limits, server.ca_pem.as_bytes()).unwrap())
}

fn fetch(rt: &tokio::runtime::Runtime, client: &RemoteImages, url: url::Url) -> Result<bytes::Bytes, String> {
    let flag = AtomicBool::new(false);
    rt.block_on(client.fetch(url, &flag))
}

fn dimensions(bytes: &[u8]) -> (u32, u32) {
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().unwrap().into_dimensions().unwrap()
}

#[test]
fn a_picture_is_fetched_with_webkits_headers_and_nothing_more() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let bytes = fetch(&rt, &client, server.url("/png/20x10")).unwrap();
    assert_eq!(dimensions(&bytes), (20, 10));
    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    let request = &seen[0];
    assert_eq!(request.header("user-agent"), Some(USER_AGENT));
    assert_eq!(request.header("accept"), Some(ACCEPT));
    for header in ["cookie", "referer", "authorization", "accept-language", "origin", "proxy-authorization"] {
        assert_eq!(request.header(header), None, "{header} must not be sent: {request:?}");
    }
}

#[test]
fn cookies_are_neither_kept_nor_sent() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    fetch(&rt, &client, server.url("/cookie")).unwrap();
    fetch(&rt, &client, server.url("/png/1x1")).unwrap();
    fetch(&rt, &client, server.url("/cookie")).unwrap();
    assert!(server.seen().iter().all(|r| r.header("cookie").is_none()), "{:?}", server.seen());
}

#[test]
fn every_redirect_is_checked_against_the_policy() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let redirect = |to: &str| server.url(&format!("/redirect?to={}", encode(to)));

    // To https: followed, without a Referer.
    let ok = fetch(&rt, &client, redirect(&format!("https://{}/png/4x4", server.addr))).unwrap();
    assert_eq!(dimensions(&ok), (4, 4));
    let target = server.seen().into_iter().find(|r| r.path == "/png/4x4").unwrap();
    assert_eq!(target.header("referer"), None);

    // To plain http, to data:, to file:, to a URL with credentials: refused, never requested.
    let http = fetch(&rt, &client, redirect(&format!("http://{}/png/4x4", server.plain_addr))).unwrap_err();
    assert!(http.contains("redirect"), "{http}");
    assert_eq!(*server.plain_hits.lock().unwrap(), 0, "the http address was reached");
    assert!(fetch(&rt, &client, redirect("data:image/png;base64,iVBORw0KGgo=")).is_err());
    assert!(fetch(&rt, &client, redirect("file:///etc/hosts")).is_err());
    let creds = fetch(&rt, &client, redirect(&format!("https://user:secret@{}/png/2x2", server.addr))).unwrap_err();
    assert!(creds.contains("credentials"), "{creds}");
    assert!(server.seen().iter().all(|r| r.path != "/png/2x2"), "the address with credentials was requested");
    assert!(server.seen().iter().all(|r| r.header("authorization").is_none()));

    // A loop stops after five redirects: six requests in all.
    let looped = fetch(&rt, &client, server.url("/loop/0")).unwrap_err();
    assert!(looped.contains("redirect"), "{looped}");
    assert_eq!(server.seen().iter().filter(|r| r.path.starts_with("/loop/")).count(), 6);
}

/// A client that tries the server's plain-HTTP port over its HTTPS port, as the app tries an
/// `http:` address on port 80 over port 443.
fn upgrading(server: &ImageServer) -> Arc<RemoteImages> {
    let client = RemoteImages::with_roots(Limits::default(), server.ca_pem.as_bytes()).unwrap();
    Arc::new(client.upgrading_port(server.plain_addr.port(), server.addr.port()))
}

fn sends_nothing_more(request: &server::Seen) {
    assert_eq!(request.header("user-agent"), Some(USER_AGENT));
    for header in ["cookie", "referer", "authorization", "accept-language", "origin"] {
        assert_eq!(request.header(header), None, "{header} must not be sent: {request:?}");
    }
}

#[test]
fn a_plain_http_picture_is_asked_for_over_https_first() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = upgrading(&server);
    let bytes = fetch(&rt, &client, server.plain_url("/png/6x4")).unwrap();
    assert_eq!(dimensions(&bytes), (6, 4));
    assert_eq!(server.seen().iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["/png/6x4"]);
    assert_eq!(*server.plain_hits.lock().unwrap(), 0, "https answered, so http is never asked");
    sends_nothing_more(&server.seen()[0]);
}

#[test]
fn a_plain_http_picture_falls_back_to_http_when_https_cannot_give_it() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = upgrading(&server);
    // https has no such picture (404), or answers with a page: its own http address gives it.
    for (path, size) in [("/http-only/png/5x5", (5, 5)), ("/https-page/png/7x3", (7, 3))] {
        let bytes = fetch(&rt, &client, server.plain_url(path)).unwrap();
        assert_eq!(dimensions(&bytes), size, "{path}");
        assert!(server.seen().iter().any(|r| r.path == path), "{path} was not tried over https first");
        assert!(server.plain_seen().iter().any(|r| r.path == path), "{path} was not asked over http");
    }
    server.plain_seen().iter().for_each(sends_nothing_more);
    // Over https a redirect down to http is refused; at the http address the same redirect
    // stays on http and is followed.
    let to = server::encode(&server.plain_url("/png/2x2").to_string());
    let bytes = fetch(&rt, &client, server.plain_url(&format!("/redirect?to={to}"))).unwrap();
    assert_eq!(dimensions(&bytes), (2, 2));
    assert!(server.seen().iter().all(|r| r.path != "/png/2x2"));
    assert!(server.plain_seen().iter().any(|r| r.path == "/png/2x2"));
    // Neither answers: both reasons are kept.
    let both = fetch(&rt, &client, server.plain_url("/status/404")).unwrap_err();
    assert!(both.contains("over https: HTTP 404") && both.contains("over http: HTTP 404"), "{both}");
}

#[test]
fn an_https_port_that_never_answers_holds_an_http_picture_only_briefly() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = upgrading(&server);
    let started = Instant::now();
    let bytes = fetch(&rt, &client, server.plain_url("/https-stall/png/3x3")).unwrap();
    assert_eq!(dimensions(&bytes), (3, 3));
    let waited = started.elapsed();
    assert!(waited >= waftmail_remote_images::UPGRADE_WAIT, "asked over http too early: {waited:?}");
    assert!(waited < waftmail_remote_images::UPGRADE_WAIT + Duration::from_secs(5), "took {waited:?}");
}

#[test]
fn a_plain_http_picture_on_another_port_is_asked_for_as_it_is() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    // The app's rule: only an address on http's default port is tried over https.
    let client = client(&server, Limits::default());
    let bytes = fetch(&rt, &client, server.plain_url("/png/3x2")).unwrap();
    assert_eq!(dimensions(&bytes), (3, 2));
    assert!(server.seen().is_empty(), "{:?}", server.seen());
    assert_eq!(server.plain_seen().len(), 1);
    sends_nothing_more(&server.plain_seen()[0]);
}

#[test]
fn credentials_and_reserved_names_are_refused_before_asking() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let plain_creds = url::Url::parse(&format!("http://a:b@{}/png/1x1", server.plain_addr)).unwrap();
    assert!(fetch(&rt, &client, plain_creds).unwrap_err().contains("credentials"));
    assert_eq!(*server.plain_hits.lock().unwrap(), 0);
    let creds = url::Url::parse(&format!("https://a:b@{}/png/1x1", server.addr)).unwrap();
    assert!(fetch(&rt, &client, creds).is_err());
    assert!(server.seen().is_empty());
    // A name that can never exist (the fixture mails' img.example.test) is refused at once,
    // without asking the DNS server about it, and so is a redirect to one.
    let reserved = fetch(&rt, &client, url::Url::parse("https://img.example.test/logo.png").unwrap()).unwrap_err();
    assert!(reserved.contains("reserved"), "{reserved}");
    let to = server::encode("https://img.example.test/logo.png");
    let redirected = fetch(&rt, &client, server.url(&format!("/redirect?to={to}"))).unwrap_err();
    assert!(redirected.contains("reserved"), "{redirected}");
}

#[test]
fn oversize_pictures_are_refused() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    // A Content-Length over the limit: refused at the headers, nothing read.
    let started = Instant::now();
    let declared = fetch(&rt, &client, server.url("/huge-length")).unwrap_err();
    assert!(declared.contains("larger than"), "{declared}");
    assert!(started.elapsed() < Duration::from_secs(3));
    // No Content-Length, 20 MiB sent: stopped once over 16 MiB.
    let streamed = fetch(&rt, &client, server.url("/huge-stream")).unwrap_err();
    assert!(streamed.contains("larger than"), "{streamed}");
    // A smaller limit applies to an ordinary picture too.
    let small = self::client(&server, Limits { max_bytes: 100, ..Limits::default() });
    assert!(fetch(&rt, &small, server.url("/png/64x64")).unwrap_err().contains("larger than"));
}

#[test]
fn slow_and_failing_servers_end_in_an_error() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let limits = Limits { timeout: Duration::from_millis(600), connect_timeout: Duration::from_millis(600), ..Limits::default() };
    let client = client(&server, limits);
    for path in ["/stall", "/slow-body"] {
        let started = Instant::now();
        let error = fetch(&rt, &client, server.url(path)).unwrap_err();
        assert!(error.contains("no answer within"), "{path}: {error}");
        assert!(started.elapsed() < Duration::from_secs(2), "{path} took {:?}", started.elapsed());
    }
    assert_eq!(fetch(&rt, &client, server.url("/status/500")).unwrap_err(), "HTTP 500 Internal Server Error");
    assert!(fetch(&rt, &client, server.url("/status/404")).unwrap_err().starts_with("HTTP 404"));
    // Nobody listening.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let refused = fetch(&rt, &client, url::Url::parse(&format!("https://{closed}/png/1x1")).unwrap()).unwrap_err();
    assert!(refused.contains("connect"), "{refused}");
}

#[test]
fn a_cancelled_request_stops_at_once() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let flag = Arc::new(AtomicBool::new(false));
    let set = flag.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        set.store(true, Ordering::Release);
    });
    let started = Instant::now();
    let error = rt.block_on(client.fetch(server.url("/stall"), &flag)).unwrap_err();
    assert_eq!(error, "cancelled");
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
}

/// A body laid out by waftmail-mail-html with this client as its fetcher.
struct Body {
    doc: MailDocument,
    wakes: Arc<AtomicUsize>,
}

impl Body {
    fn new(fetcher: &Arc<RemoteImages>, html: &str, allow_remote: bool) -> Body {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        let doc = MailDocument::new(
            &frame_document(html, waftmail_mail_html::FrameTheme::Light, 1.0, allow_remote),
            MailDocumentOptions {
                appearance: Appearance::Light,
                policy: ResourcePolicy { allow_remote, ..Default::default() },
                fetcher: Some(fetcher.fetcher()),
                on_resource: Arc::new(move || {
                    counter.fetch_add(1, Ordering::SeqCst);
                }),
            },
        );
        Body { doc, wakes }
    }

    /// Waits until `n` resources have answered, applying them as the app does on a wake.
    fn wait_for(&mut self, n: usize) {
        let started = Instant::now();
        while self.wakes.load(Ordering::SeqCst) < n {
            assert!(started.elapsed() < Duration::from_secs(10), "only {} of {n} answered", self.wakes.load(Ordering::SeqCst));
            std::thread::sleep(Duration::from_millis(10));
        }
        self.doc.poll_resources();
    }

    fn image_sizes(&self) -> Vec<(f64, f64)> {
        self.doc.element_boxes().into_iter().filter(|b| b.tag == "img").map(|b| (b.width, b.height)).collect()
    }
}

#[test]
fn a_body_grows_as_its_pictures_arrive() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let html = format!(
        r#"<p>Before</p><img src="{a}"><p>Between</p>
           <div style="height: 3000px">tall</div>
           <img loading="lazy" src="{b}">
           <div style="width: 40px; height: 30px; background-image: url({c})"></div>
           <style>@font-face {{ font-family: Remote; src: url({font}) format("woff2"); }} p {{ font-family: Remote, sans-serif; }}</style>
           <style>@import url({sheet});</style>"#,
        a = server.url("/png/300x200?delay=300"),
        b = server.url("/png/120x80/lazy"),
        c = server.url("/png/40x30/background"),
        font = server.url("/fonts/remote.woff2"),
        sheet = server.url("/remote.css"),
    );
    let mut body = Body::new(&client, &html, true);
    let before = body.doc.layout(600.0);
    // Laid out before the slow picture is in: nothing waited for the network.
    assert_eq!(body.image_sizes()[0], (0.0, 0.0));
    body.wait_for(3);
    let after = body.doc.layout(600.0);
    assert_eq!(body.image_sizes(), vec![(300.0, 200.0), (120.0, 80.0)], "the lazy picture loads too");
    // The 200px picture takes the place of a ~25px empty line.
    assert!(after.frame_height >= before.frame_height + 170.0, "{} -> {}", before.frame_height, after.frame_height);
    // Three pictures, and no font or stylesheet: the frame's CSP lets only images through.
    let mut paths: Vec<String> = server.seen().into_iter().map(|r| r.path).collect();
    paths.sort();
    assert_eq!(paths, ["/png/120x80/lazy", "/png/300x200?delay=300", "/png/40x30/background"]);
    assert_eq!(body.doc.remote_image_requests(), 3);
}

#[test]
fn blocked_bodies_make_no_request() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let html = format!(r#"<img src="{}"><div style="background-image: url({})">x</div>"#, server.url("/png/10x10"), server.url("/png/5x5"));
    let mut body = Body::new(&client, &html, false);
    body.doc.layout(600.0);
    std::thread::sleep(Duration::from_millis(300));
    body.doc.poll_resources();
    assert!(server.seen().is_empty());
    assert_eq!(body.doc.remote_image_requests(), 0);
    assert_eq!(body.doc.blocked_remote_urls().len(), 2);
}

#[test]
fn a_decompression_bomb_is_not_decoded() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let mut body = Body::new(&client, &format!(r#"<img src="{}"><img src="{}">"#, server.url("/bomb"), server.url("/png/8x8")), true);
    body.doc.layout(600.0);
    body.wait_for(2);
    let layout = body.doc.layout(600.0);
    // Not decoded: it takes the box WebKit gives a picture that failed to decode (20×20,
    // its broken-image icon), not the bomb's 20000×20000.
    assert_eq!(body.image_sizes(), vec![(20.0, 20.0), (8.0, 8.0)]);
    assert!(layout.frame_height < 200.0, "{}", layout.frame_height);
}

#[test]
fn pictures_load_a_few_at_a_time_and_stop_with_their_body() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let html: String = (0..14).map(|i| format!(r#"<img src="{}">"#, server.url(&format!("/png/10x10/{i}?delay=150")))).collect();
    let mut body = Body::new(&client, &html, true);
    body.doc.layout(600.0);
    body.wait_for(14);
    assert!(server.peak.load(Ordering::SeqCst) <= 6, "peak {}", server.peak.load(Ordering::SeqCst));
    assert_eq!(server.seen().len(), 14);

    // One at a time: a body dropped after the first request starts makes no more.
    let server = rt.block_on(ImageServer::start());
    let slow = self::client(&server, Limits { max_concurrent: 1, ..Limits::default() });
    let html: String = (0..6).map(|i| format!(r#"<img src="{}">"#, server.url(&format!("/png/10x10/{i}?delay=400")))).collect();
    let mut body = Body::new(&slow, &html, true);
    body.doc.layout(600.0);
    std::thread::sleep(Duration::from_millis(150));
    let wakes = body.wakes.clone();
    drop(body);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(server.seen().len(), 1, "requests went out after the body was dropped: {:?}", server.seen());
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "a dropped body was told about a picture");
}

#[test]
fn the_fetcher_answers_off_the_calling_thread() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let fetcher = client.fetcher();
    let answer = Arc::new(Mutex::new(None));
    let (tx, rx) = std::sync::mpsc::channel();
    let caller = std::thread::current().id();
    let slot = answer.clone();
    let started = Instant::now();
    fetcher(RemoteRequest::new(server.url("/png/7x5?delay=200"), move |result| {
        *slot.lock().unwrap() = Some((std::thread::current().id(), result.map(|b| b.len())));
        tx.send(()).unwrap();
    }));
    assert!(started.elapsed() < Duration::from_millis(100), "the fetcher blocked its caller");
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let (thread, result) = answer.lock().unwrap().take().unwrap();
    assert_ne!(thread, caller);
    assert_eq!(result.unwrap(), png(7, 5).len());
}

/// How many requests the server saw for paths starting with `prefix`.
fn requests(server: &ImageServer, prefix: &str) -> Vec<server::Seen> {
    server.seen().into_iter().filter(|r| r.path.starts_with(prefix)).collect()
}

#[test]
fn pictures_are_kept_for_other_mails_as_their_headers_allow() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let twice = |path: &str| {
        let first = fetch(&rt, &client, server.url(path)).unwrap();
        let second = fetch(&rt, &client, server.url(path)).unwrap();
        assert_eq!(first, second, "{path}");
        assert_eq!(dimensions(&second), (20, 10));
    };
    // Fresh for ten minutes: asked for once.
    twice("/png/20x10/fresh?cache=max-age%3D600");
    assert_eq!(requests(&server, "/png/20x10/fresh").len(), 1);
    // no-store: never kept, whatever else it says.
    twice("/png/20x10/no-store?cache=no-store%2C%20max-age%3D600");
    assert_eq!(requests(&server, "/png/20x10/no-store").len(), 2);
    // No freshness, no validator: asked for in full every time.
    twice("/png/20x10/plain");
    let plain = requests(&server, "/png/20x10/plain");
    assert_eq!(plain.len(), 2);
    assert!(plain.iter().all(|r| r.header("if-none-match").is_none() && r.header("if-modified-since").is_none()));
    // Must be confirmed each time: the second request asks whether it changed, and the 304
    // shows the kept picture.
    twice("/png/20x10/etag?etag=v1&cache=no-cache");
    let etag = requests(&server, "/png/20x10/etag");
    assert_eq!(etag.len(), 2);
    assert_eq!(etag[0].header("if-none-match"), None);
    assert_eq!(etag[1].header("if-none-match"), Some("\"v1\""));
    // Through a redirect: not kept, so the redirect is followed again.
    let target = server.url("/png/20x10/target?cache=max-age%3D600");
    twice(&format!("/redirect?to={}", encode(target.as_str())));
    assert_eq!(requests(&server, "/redirect").len(), 2);
    assert_eq!(requests(&server, "/png/20x10/target").len(), 2);
    // Errors are not kept.
    assert!(fetch(&rt, &client, server.url("/status/404")).is_err());
    assert!(fetch(&rt, &client, server.url("/status/404")).is_err());
    assert_eq!(requests(&server, "/status/404").len(), 2);
    assert_eq!(client.cache().len(), 2, "the fresh picture and the confirmed one");
    // The cache stays within its bytes: room for about ten of these pictures.
    let capacity = 10 * (png(60, 60).len() + 512);
    let small = self::client(&server, Limits { cache_bytes: capacity, ..Limits::default() });
    for i in 0..40 {
        fetch(&rt, &small, server.url(&format!("/png/60x60/{i}?cache=max-age%3D600"))).unwrap();
        assert!(small.cache().bytes() <= capacity, "{}", small.cache().bytes());
    }
    assert!((5..=12).contains(&small.cache().len()), "{}", small.cache().len());
}

#[test]
fn a_picture_shown_again_after_switching_mail_needs_no_request() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    let html = format!(r#"<img src="{}"><img src="{}">"#, server.url("/png/64x32/logo?cache=max-age%3D600"), server.url("/png/16x16/pixel?cache=no-store"));
    let mut first = Body::new(&client, &html, true);
    first.doc.layout(600.0);
    first.wait_for(2);
    first.doc.layout(600.0);
    assert_eq!(first.image_sizes(), vec![(64.0, 32.0), (16.0, 16.0)]);
    drop(first);
    let mut again = Body::new(&client, &html, true);
    again.doc.layout(600.0);
    again.wait_for(2);
    again.doc.layout(600.0);
    assert_eq!(again.image_sizes(), vec![(64.0, 32.0), (16.0, 16.0)]);
    assert_eq!(requests(&server, "/png/64x32/logo").len(), 1, "the logo came from the cache");
    assert_eq!(requests(&server, "/png/16x16/pixel").len(), 2, "the no-store pixel was asked for again");
}

#[test]
fn bodies_asking_for_the_same_picture_at_once_share_one_download() {
    let rt = runtime();
    let server = rt.block_on(ImageServer::start());
    let client = client(&server, Limits::default());
    // No caching headers: only the download in progress is shared.
    let html = format!(r#"<img src="{0}"><p>x</p><img src="{0}">"#, server.url("/png/50x40/shared?delay=400"));
    let mut a = Body::new(&client, &html, true);
    let mut b = Body::new(&client, &html, true);
    let mut c = Body::new(&client, &html, true);
    for body in [&mut a, &mut b, &mut c] {
        body.doc.layout(600.0);
    }
    // The first body goes while the picture loads: the others still get it.
    std::thread::sleep(Duration::from_millis(100));
    drop(a);
    for body in [&mut b, &mut c] {
        // One answer per body: Blitz asks once per address and gives it to both pictures.
        body.wait_for(1);
        body.doc.layout(600.0);
        assert_eq!(body.image_sizes(), vec![(50.0, 40.0), (50.0, 40.0)]);
    }
    assert_eq!(requests(&server, "/png/50x40/shared").len(), 1, "{:?}", server.seen());

    // Once every body that asked is gone, the download stops.
    let mut d = Body::new(&client, &format!(r#"<img src="{}">"#, server.url("/stall")), true);
    d.doc.layout(600.0);
    let mut e = Body::new(&client, &format!(r#"<img src="{}">"#, server.url("/stall")), true);
    e.doc.layout(600.0);
    std::thread::sleep(Duration::from_millis(200));
    let started = Instant::now();
    drop((d, e));
    let after = server.url("/png/2x2/after");
    let flag = AtomicBool::new(false);
    // Six permits: the stalled download gave its own back.
    for i in 0..6 {
        let mut url = after.clone();
        url.set_query(Some(&format!("i={i}&delay=100")));
        rt.block_on(client.fetch(url, &flag)).unwrap();
    }
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert_eq!(requests(&server, "/stall").len(), 1);
}
