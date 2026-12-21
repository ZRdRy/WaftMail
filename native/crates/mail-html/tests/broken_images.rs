//! Pictures that don't load, as the reader lays them out (blitz-dom `broken_image`), with an
//! injected fetcher: no network.
//!
//! WebKit (the shipping reader) tells two cases apart, and so does the reader:
//! - a URL refused before any request (the frame's CSP refuses `cid:` parts the mail doesn't
//!   have and `http:` pictures): only the alt text, and no room without it;
//! - a load that started and failed (an HTTP error, a dropped connection, bytes that aren't a
//!   picture): WebKit's broken-image icon box, at least 20×20 with a square ratio.
//!
//! A picture still loading takes no room until it fails. The sizes of boxes holding alt text
//! depend on the font, so they are checked against WebKit on macOS by `webkit_boxes`
//! (`tests/webkit-boxes/broken-images.html`); here only the sizes no font affects.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, RemoteFetcher, RemoteRequest, ResourcePolicy};

const COLUMN_WIDTH: f32 = 716.0;

/// Answers every request with an error, from another thread, as the app's fetcher answers
/// an HTTP 404; keeps the requests for `/slow/` until `release` is called.
#[derive(Clone, Default)]
struct Failing {
    held: Arc<Mutex<Vec<RemoteRequest>>>,
}

impl Failing {
    fn fetcher(&self) -> RemoteFetcher {
        let held = self.held.clone();
        Arc::new(move |request: RemoteRequest| {
            if request.url.path().starts_with("/slow/") {
                held.lock().unwrap().push(request);
                return;
            }
            std::thread::spawn(move || request.finish(Err("HTTP 404".to_owned())));
        })
    }

    fn release(&self) {
        for request in self.held.lock().unwrap().drain(..) {
            request.finish(Err("timed out".to_owned()));
        }
    }
}

fn document(html: &str, fetcher: &Failing) -> MailDocument {
    let policy = ResourcePolicy { allow_remote: true, column_width: COLUMN_WIDTH, ..Default::default() };
    MailDocument::new(
        html,
        MailDocumentOptions { appearance: Appearance::Light, policy, fetcher: Some(fetcher.fetcher()), on_resource: Arc::new(|| {}) },
    )
}

/// Waits for every remote answer, then lays the body out: each `<img>`'s width and height.
fn settled(doc: &mut MailDocument) -> Vec<(f64, f64)> {
    let started = Instant::now();
    while doc.remote_image_answers() < doc.remote_image_requests() {
        assert!(started.elapsed() < Duration::from_secs(10), "the pictures never all answered");
        std::thread::sleep(Duration::from_millis(5));
    }
    pictures(doc)
}

fn pictures(doc: &mut MailDocument) -> Vec<(f64, f64)> {
    doc.poll_resources();
    doc.layout(COLUMN_WIDTH);
    doc.element_boxes().into_iter().filter(|b| b.tag == "img").map(|b| (b.width, b.height)).collect()
}

fn close(actual: &[(f64, f64)], expected: &[(f64, f64)]) -> bool {
    actual.len() == expected.len()
        && actual.iter().zip(expected).all(|(a, e)| (a.0 - e.0).abs() <= 0.5 && (a.1 - e.1).abs() <= 0.5)
}

#[test]
fn a_failed_load_takes_the_broken_image_box() {
    let fetcher = Failing::default();
    let mut doc = document(
        r#"<body style="margin:0">
        <div><img src="https://127.0.0.1/404/a.png"></div>
        <div><img src="https://127.0.0.1/404/b.png" width="200"></div>
        <div><img src="https://127.0.0.1/404/c.png" height="40"></div>
        <div><img src="https://127.0.0.1/404/d.png" width="120" height="30"></div>
        <div><img src="data:image/png;base64,AAAAAAAA"></div>
        <div><img src="http://127.0.0.1/404/e.png"></div>
        </body>"#,
        &fetcher,
    );
    let sizes = settled(&mut doc);
    // An http picture is asked for too (over https first, crates/remote-images), so it fails
    // as a load, where WebKit's CSP refused it.
    let expected = [(20.0, 20.0), (200.0, 200.0), (40.0, 40.0), (120.0, 30.0), (20.0, 20.0), (20.0, 20.0)];
    assert!(close(&sizes, &expected), "failed loads are {sizes:?}, WebKit's {expected:?}");
}

#[test]
fn a_refused_picture_without_alt_text_takes_no_room() {
    let fetcher = Failing::default();
    let mut doc = document(
        r#"<body style="margin:0">
        <div><img src="cid:not-in-this-mail@example.test"></div>
        <div><img src="ftp://127.0.0.1/not-the-web.png"></div>
        <div><img src="cid:sized@example.test" width="200" height="100"></div>
        <div><img alt=""></div>
        </body>"#,
        &fetcher,
    );
    let sizes = settled(&mut doc);
    let expected = [(0.0, 0.0), (0.0, 0.0), (200.0, 100.0), (0.0, 0.0)];
    assert!(close(&sizes, &expected), "refused pictures are {sizes:?}, WebKit's {expected:?}");
    assert_eq!(doc.remote_image_requests(), 0, "nothing refused is requested");
}

#[test]
fn a_picture_takes_room_once_its_load_fails() {
    let fetcher = Failing::default();
    // Taller than the frame's 40px least height, so the frame follows the body.
    let mut doc = document(
        r#"<body style="margin:0"><div style="height:60px"></div><img src="https://127.0.0.1/slow/a.png"></body>"#,
        &fetcher,
    );
    let started = Instant::now();
    while doc.remote_image_requests() == 0 {
        assert!(started.elapsed() < Duration::from_secs(10), "the picture was never requested");
        doc.poll_resources();
        std::thread::sleep(Duration::from_millis(5));
    }
    let loading = pictures(&mut doc);
    let height = doc.reader_layout().frame_height;
    assert!(close(&loading, &[(0.0, 0.0)]), "a picture still loading takes no room: {loading:?}");
    fetcher.release();
    let failed = settled(&mut doc);
    assert!(close(&failed, &[(20.0, 20.0)]), "once failed it is WebKit's broken-image box: {failed:?}");
    assert!(doc.reader_layout().frame_height > height, "the body grows for it");
}

/// The alt box's own ratio for a refused picture given one side, WebKit's measure on macOS
/// (`tests/webkit-boxes/broken-images.html`): 55×21 for "Missing" in 14.5px system text.
#[cfg(target_os = "macos")]
#[test]
fn a_refused_picture_keeps_its_alt_boxs_ratio() {
    let fetcher = Failing::default();
    let mut doc = document(
        r#"<body style="margin:0;font:14.5px -apple-system">
        <div><img src="cid:a@example.test" alt="Missing"></div>
        <div><img src="cid:b@example.test" alt="Missing" width="200"></div>
        <div><img src="cid:c@example.test" alt="Missing" height="10"></div>
        </body>"#,
        &fetcher,
    );
    let sizes = settled(&mut doc);
    let expected = [(55.0, 21.0), (200.0, 76.36), (26.19, 10.0)];
    assert!(close(&sizes, &expected), "refused pictures with alt text are {sizes:?}, WebKit's {expected:?}");
}
