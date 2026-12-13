//! Renders the selection highlight of the native reader for the WebKit selection test pages,
//! to compare with `scripts/webkit-selection.swift --png`.
//!
//! Usage: selection-snapshot <page.html> <page.cases.json> <page.webkit.json> <out-dir>
//!        [--theme light|dark] [--only <case>]
//!   Replays each case at the points WebKit recorded (as `tests/webkit_selection.rs` does) and
//!   writes `<out-dir>/<case>.<theme>.native.png`.
//! Usage: selection-snapshot --mask <webkit.png> <native.png> <theme>
//!   Compares where the two images show the selection colour over the paper (as the frame's
//!   `::selection` tints it) and prints one JSON line: pixels highlighted in either, in both,
//!   and their intersection over union.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{div, prelude::*, px, rgb, size, App, Bounds, Context, Window, WindowBounds, WindowOptions};
use gpui_platform::application;
use serde_json::Value;
use waftmail_mail_html::{Appearance, Granularity, MailDocument, MailDocumentOptions, ResourcePolicy};
use waftmail_mail_view::{FontMap, ImageMap, MailBody, MailBodyState, PaintCaches};

struct Snap {
    body: Rc<RefCell<MailBodyState>>,
    caches: Rc<RefCell<PaintCaches>>,
    background: u32,
}

impl Render for Snap {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(self.background)).child(MailBody { state: self.body.clone(), caches: self.caches.clone() })
    }
}

struct Job {
    name: String,
    html: String,
    steps: Vec<Value>,
    points: Vec<Value>,
    output: PathBuf,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--mask") {
        mask(&args[1], &args[2], args.get(3).map_or("light", String::as_str));
        return;
    }
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let html = std::fs::read_to_string(&args[0]).expect("page");
    let cases: serde_json::Map<String, Value> = serde_json::from_str(&std::fs::read_to_string(&args[1]).expect("cases")).unwrap();
    let webkit: Value = serde_json::from_str(&std::fs::read_to_string(&args[2]).expect("webkit")).unwrap();
    let out = PathBuf::from(&args[3]);
    let theme = flag("--theme").unwrap_or_else(|| "light".into());
    let only = flag("--only");
    std::fs::create_dir_all(&out).unwrap();
    let jobs: std::collections::VecDeque<Job> = cases
        .iter()
        .filter(|(name, _)| only.as_ref().is_none_or(|o| o == *name))
        .map(|(name, steps)| Job {
            name: name.clone(),
            html: html.clone(),
            steps: steps.as_array().cloned().unwrap_or_default(),
            points: webkit[name]["points"].as_array().cloned().unwrap_or_default(),
            output: out.join(format!("{name}.{theme}.native.png")),
        })
        .collect();
    let appearance = if theme == "dark" { Appearance::Dark } else { Appearance::Light };
    let background = if theme == "dark" { 0x17181c } else { 0xffffff };
    application().run(move |cx: &mut App| {
        let caches = Rc::new(RefCell::new(PaintCaches { fonts: FontMap::default(), images: ImageMap::default() }));
        run_next(jobs, appearance, background, caches, cx);
    });
}

/// Replays a case's steps as `tests/webkit_selection.rs` does.
fn replay(doc: &mut MailDocument, steps: &[Value], points: &[Value]) {
    let mut points = points.iter().map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap()));
    for step in steps {
        let count = step["count"].as_u64().unwrap_or(1);
        let shift = step["shift"].as_bool().unwrap_or(false);
        match step["op"].as_str().unwrap() {
            "selectAll" => {
                doc.select_all();
            }
            "click" | "clickText" => {
                let (x, y) = points.next().unwrap();
                if shift {
                    doc.shift_select_to(x as f32, y as f32);
                } else {
                    let granularity = match count {
                        1 => Granularity::Character,
                        2 => Granularity::Word,
                        _ => Granularity::Paragraph,
                    };
                    doc.select_at(x as f32, y as f32, granularity);
                }
            }
            "drag" | "dragText" => {
                let (x0, y0) = points.next().unwrap();
                let (x1, y1) = points.next().unwrap();
                doc.select_at(x0.floor() as f32, y0.floor() as f32, Granularity::Character);
                for i in 1..=12 {
                    let t = i as f64 / 12.0;
                    doc.extend_selection((x0 + (x1 - x0) * t) as f32, (y0 + (y1 - y0) * t) as f32);
                }
            }
            _ => {}
        }
    }
}

fn run_next(
    mut jobs: std::collections::VecDeque<Job>,
    appearance: Appearance,
    background: u32,
    caches: Rc<RefCell<PaintCaches>>,
    cx: &mut App,
) {
    let Some(job) = jobs.pop_front() else {
        cx.quit();
        return;
    };
    let mut doc = MailDocument::new(
        &job.html,
        MailDocumentOptions { appearance, policy: ResourcePolicy::default(), fetcher: None, on_resource: Arc::new(|| {}) },
    );
    let layout = doc.layout(716.0);
    replay(&mut doc, &job.steps, &job.points);
    let height = layout.frame_height.max(40.0);
    let mut state = MailBodyState::new(doc);
    state.show_slider = false;
    let body = Rc::new(RefCell::new(state));
    let bounds = Bounds { origin: gpui::point(px(0.), px(0.)), size: size(px(716.0), px(height)) };
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            kind: gpui::WindowKind::PopUp,
            ..Default::default()
        },
        {
            let body = body.clone();
            let caches = caches.clone();
            move |_, cx| cx.new(|_| Snap { body, caches, background })
        },
    );
    cx.spawn(async move |cx| {
        let Ok(window) = window.await else { return };
        for _ in 0..3 {
            let (tx, rx) = oneshot();
            let _ = window.update(cx, |_, window, _| {
                window.on_next_frame(move |_, _| tx.send());
                window.refresh();
            });
            let _ = rx.await;
        }
        let _ = window.update(cx, |_, window, cx| {
            match window.render_to_image() {
                Ok(image) => {
                    let _ = image.save(&job.output);
                }
                Err(e) => eprintln!("render_to_image failed for {}: {e:#}", job.name),
            }
            window.remove_window();
            run_next(jobs, appearance, background, caches, cx);
        });
    })
    .detach();
}

/// Where each image shows the selection tint over the paper.
fn mask(webkit: &str, native: &str, theme: &str) {
    let a = image::open(webkit).expect("webkit png").to_rgba8();
    let b = image::open(native).expect("native png").to_rgba8();
    // The frame's `::selection` colour over the reader paper.
    let (paper, tint) = if theme == "dark" { ([0x17, 0x18, 0x1c], ([89.0, 143.0, 255.0], 0.40)) } else { ([255, 255, 255], ([59.0, 130.0, 246.0], 0.25)) };
    let target: Vec<f32> = (0..3).map(|i| tint.0[i] * tint.1 + paper[i] as f32 * (1.0 - tint.1)).collect();
    let hit = |p: &image::Rgba<u8>| (0..3).all(|i| (p[i] as f32 - target[i]).abs() <= 6.0);
    let (w, h) = (a.width().min(b.width()), a.height().min(b.height()));
    let (mut only_webkit, mut only_native, mut both) = (0u64, 0u64, 0u64);
    // Bounding boxes of the pixels only one image tints.
    let mut boxes = [[u32::MAX, u32::MAX, 0, 0]; 2];
    let mut grow = |i: usize, x: u32, y: u32| {
        let b = &mut boxes[i];
        *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
    };
    for y in 0..h {
        for x in 0..w {
            match (hit(a.get_pixel(x, y)), hit(b.get_pixel(x, y))) {
                (true, true) => both += 1,
                (true, false) => {
                    only_webkit += 1;
                    grow(0, x, y);
                }
                (false, true) => {
                    only_native += 1;
                    grow(1, x, y);
                }
                _ => {}
            }
        }
    }
    let union = both + only_webkit + only_native;
    println!(
        "{}",
        serde_json::json!({
            "both": both, "onlyWebKit": only_webkit, "onlyNative": only_native,
            "iou": if union == 0 { 1.0 } else { both as f64 / union as f64 },
            "onlyWebKitBox": boxes[0], "onlyNativeBox": boxes[1],
            "sizes": [[a.width(), a.height()], [b.width(), b.height()]],
        })
    );
}

fn oneshot() -> (Tx, Rx) {
    let state = Rc::new(RefCell::new((false, None::<std::task::Waker>)));
    (Tx(state.clone()), Rx(state))
}
struct Tx(Rc<RefCell<(bool, Option<std::task::Waker>)>>);
impl Tx {
    fn send(self) {
        let mut s = self.0.borrow_mut();
        s.0 = true;
        if let Some(w) = s.1.take() {
            w.wake();
        }
    }
}
struct Rx(Rc<RefCell<(bool, Option<std::task::Waker>)>>);
impl std::future::Future for Rx {
    type Output = ();
    fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        let mut s = self.0.borrow_mut();
        if s.0 {
            std::task::Poll::Ready(())
        } else {
            s.1 = Some(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}
