//! Which `srcset` / `<picture>` candidate the reader loads, compared with WebKit's choice.
//!
//! `tests/webkit-srcset/page.html` has pictures with density (`1x`/`2x`) and width (`400w`)
//! candidates, `sizes` with media conditions, `calc()` and `em`, and `<picture>` sources with
//! `type` and `media`. `scripts/webkit-srcset.swift` loaded it in a WKWebView 716 CSS px wide
//! (the reader's column) at device scale 1 and 2, its scheme handler logging every request,
//! and recorded the requests and each picture's `currentSrc` and box in
//! `webkit-<scale>x.json`. Here the same page is laid out natively with an injected fetcher
//! that logs what it is asked for and answers with a PNG of the size the path names: the
//! requests (the "server log") must be WebKit's, and the pictures' boxes WebKit's.
//! No network: the fetcher answers in-process.

use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, RemoteFetcher, ResourcePolicy};

const COLUMN_WIDTH: f32 = 716.0;
/// The page's pictures are on `waftimg://img/` for the WebKit scheme handler; natively they
/// are on an `https:` origin the policy allows (an IP literal, so no name is ever looked up).
const WEBKIT_BASE: &str = "waftimg://img/";
const NATIVE_BASE: &str = "https://127.0.0.1/";

/// Requests that differ on purpose, WebKit's path then the reader's, and why.
const KNOWN: &[(&str, &str, &str)] = &[(
    "/png/240x120/v-avif",
    "/png/240x120/v-webp",
    "WebKit decodes AVIF and takes the `image/avif` source; this build decodes no AVIF, so it skips \
     that source as WebKit skips a type it can't decode, and takes the `image/webp` one",
)];

fn png(width: u32, height: u32) -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([51, 128, 204, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).expect("a PNG");
    out.into_inner()
}

/// Answers `/png/<w>x<h>/<name>` with a PNG that size, from another thread, as the app's
/// fetcher answers; records every path asked for.
fn fixture_fetcher(log: Arc<Mutex<Vec<String>>>) -> RemoteFetcher {
    Arc::new(move |request| {
        let path = request.url.path().to_owned();
        log.lock().unwrap().push(path.clone());
        std::thread::spawn(move || {
            let size = path.split('/').nth(2).and_then(|wh| wh.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
            let body = size.map(|(w, h)| png(w, h).into()).ok_or_else(|| "no such picture".to_owned());
            request.finish(body);
        });
    })
}

struct Native {
    requests: Vec<String>,
    /// Each `<img>`'s box, in document order: width and height in CSS px.
    pictures: Vec<(f64, f64)>,
}

fn native(html: &str, scale: f32) -> Native {
    let log = Arc::new(Mutex::new(Vec::new()));
    let html = html.replace(WEBKIT_BASE, NATIVE_BASE);
    let policy = ResourcePolicy { allow_remote: true, display_density: scale, column_width: COLUMN_WIDTH, ..Default::default() };
    let mut doc = MailDocument::new(
        &html,
        MailDocumentOptions { appearance: Appearance::Light, policy, fetcher: Some(fixture_fetcher(log.clone())), on_resource: Arc::new(|| {}) },
    );
    let started = Instant::now();
    while doc.remote_image_answers() < doc.remote_image_requests() {
        assert!(started.elapsed() < Duration::from_secs(10), "the pictures never all answered");
        std::thread::sleep(Duration::from_millis(5));
    }
    doc.poll_resources();
    doc.layout(COLUMN_WIDTH);
    let pictures = doc.element_boxes().into_iter().filter(|b| b.tag == "img").map(|b| (f64::from(b.width), f64::from(b.height))).collect();
    let mut requests = log.lock().unwrap().clone();
    requests.sort();
    Native { requests, pictures }
}

fn check(scale: u32) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/webkit-srcset");
    let html = fs::read_to_string(dir.join("page.html")).unwrap();
    let webkit: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join(format!("webkit-{scale}x.json"))).unwrap()).unwrap();
    assert_eq!(webkit["dpr"].as_f64(), Some(f64::from(scale)), "WebKit was recorded at {scale}x");
    let native = native(&html, scale as f32);

    let expected: Vec<String> = {
        let mut paths: Vec<String> = webkit["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap().to_owned())
            .map(|p| KNOWN.iter().find(|(w, _, _)| *w == p).map_or(p.clone(), |(_, n, _)| (*n).to_owned()))
            .collect();
        paths.sort();
        paths
    };
    assert_eq!(native.requests, expected, "at {scale}x the reader asked for other pictures than WebKit (KNOWN applied)");

    let images = webkit["images"].as_array().unwrap();
    assert_eq!(native.pictures.len(), images.len(), "as many pictures as WebKit");
    for (image, (width, height)) in images.iter().zip(&native.pictures) {
        let (w, h) = (image["w"].as_f64().unwrap(), image["h"].as_f64().unwrap());
        assert!(
            (w - width).abs() <= 0.5 && (h - height).abs() <= 0.5,
            "at {scale}x picture #{} ({}) is {width}x{height}, WebKit's {w}x{h}",
            image["id"],
            image["current"]
        );
    }
}

#[test]
fn pictures_are_chosen_as_webkit_chooses_them_at_1x() {
    check(1);
}

#[test]
fn pictures_are_chosen_as_webkit_chooses_them_at_2x() {
    check(2);
}
