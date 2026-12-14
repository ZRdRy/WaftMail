//! `--scale S`: every frame drawn off screen at scale factor S, so the reader can be compared
//! with WebKit at 2x (a Retina screen) on a Mac whose display is 1x (`scripts/compare-2x.sh`).
//!
//! The same `Snap` view, `MailBody` and paint caches as the windowed path, on GPUI's headless
//! platform (`HeadlessAppContext`, whose window's scale factor can be set): text is shaped and
//! rasterised by the Core Text system the app's windows use (`AppleTextSystem`) and the frame is
//! drawn by the same Metal renderer (`MetalHeadlessRenderer`) into a texture of the frame's size
//! times S. At `--scale 1` it gives the windowed path's pixels.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{px, size, AppContext as _, HeadlessAppContext, PlatformHeadlessRenderer};
use gpui_platform_apple::metal_renderer::MetalHeadlessRenderer;
use gpui_platform_apple::AppleTextSystem;
use waftmail_mail_html::Appearance;
use waftmail_mail_view::{FontMap, ImageMap, PaintCaches};

use crate::{prepare, write_summary, Job, Prepared, Snap};

pub(crate) fn run(jobs: Vec<Job>, width: f32, max_height: f32, appearance: Appearance, background: u32, scale: f32, out: &Path) {
    let mut cx = HeadlessAppContext::with_platform(Arc::new(AppleTextSystem::new()), Arc::new(()), || {
        Ok(Some(Box::new(MetalHeadlessRenderer::new()?) as Box<dyn PlatformHeadlessRenderer>))
    });
    cx.allow_parking();
    let caches = Rc::new(RefCell::new(PaintCaches { fonts: FontMap::default(), images: ImageMap::default() }));
    let mut results = Vec::new();
    for job in jobs {
        let Prepared { body, height, record } = prepare(&job, width, max_height, appearance, scale);
        let window = match cx.open_window(size(px(width), px(height)), {
            let caches = caches.clone();
            move |_, cx| cx.new(|_| Snap { body, caches, background })
        }) {
            Ok(window) => window,
            Err(e) => {
                eprintln!("could not open a window for {}: {e:#}", job.slug);
                continue;
            }
        };
        cx.simulate_window_scale_factor_change(window.into(), scale);
        // As the windowed path: frames until the one captured, which has everything laid out.
        for _ in 0..3 {
            let _ = cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }
        match cx.capture_screenshot(window.into()) {
            Ok(image) => {
                if let Err(e) = image.save(&job.output) {
                    eprintln!("could not write {}: {e}", job.output.display());
                }
            }
            Err(e) => eprintln!("render_to_image failed for {}: {e:#}", job.slug),
        }
        results.push(record);
        let _ = cx.update_window(window.into(), |_, window, _| window.remove_window());
        cx.run_until_parked();
    }
    write_summary(&results, &caches.borrow(), out);
}

/// `--time-open N` (with `--raw-mail` and `--scale`): how long opening each mail takes, step by
/// step, as the reader opens it: sanitizing, the reader document, parsing, styling and layout,
/// recording the scene and preparing it (the reader's background thread, `BodyJob::make`), then
/// the first frame that paints it (the UI thread). Each mail is opened `N` times after one
/// unmeasured open; the medians and minimums are printed. Nothing is written.
pub(crate) fn time_open(jobs: Vec<Job>, width: f32, appearance: Appearance, background: u32, scale: f32, rounds: usize) {
    use std::time::Instant;
    use waftmail_mail_html::{MailDocument, MailDocumentOptions, ResourcePolicy};
    use waftmail_mail_view::{MailBodyState, ReadyBody};

    let mut cx = HeadlessAppContext::with_platform(Arc::new(AppleTextSystem::new()), Arc::new(()), || {
        Ok(Some(Box::new(MetalHeadlessRenderer::new()?) as Box<dyn PlatformHeadlessRenderer>))
    });
    cx.allow_parking();
    let caches = Rc::new(RefCell::new(PaintCaches { fonts: FontMap::default(), images: ImageMap::default() }));
    const STEPS: [&str; 6] = ["frame", "parse", "layout", "scene", "paint", "total"];
    // WAFT_TIME_WARM=1: the app's start-up warm-up first (waftmail_mail_html::warm_up), so the
    // first open is timed as the app's first open after start-up would be.
    if std::env::var_os("WAFT_TIME_WARM").is_some() {
        let t = Instant::now();
        waftmail_mail_html::warm_up();
        println!("[time-open] warm-up {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);
    }
    for job in jobs {
        let mut first = 0.0;
        let input = std::fs::read_to_string(&job.input).unwrap_or_default();
        let mut times: Vec<[f64; 6]> = Vec::new();
        for round in 0..=rounds {
            let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
            let start = Instant::now();
            let (html, dark_layer2) = match job.raw {
                Some(theme) => crate::raw_mail_frame(&input, theme),
                None => (input.clone(), None),
            };
            let frame = ms(start);
            let t = Instant::now();
            let policy = ResourcePolicy { column_width: width, display_density: scale, ..ResourcePolicy::default() };
            let mut doc = MailDocument::new(&html, MailDocumentOptions { appearance, policy, fetcher: None, on_resource: Arc::new(|| {}) });
            if let Some(declares) = dark_layer2 {
                doc.apply_dark_luminance_inversion(declares);
            }
            let parse = ms(t);
            let t = Instant::now();
            doc.set_device_scale(scale);
            doc.layout(width);
            let layout = ms(t);
            let t = Instant::now();
            let ready = ReadyBody::new(doc, Some(width));
            let scene = ms(t);
            let height = ready.doc().reader_layout().frame_height.min(8000.0);
            let body = Rc::new(RefCell::new(MailBodyState::from_ready(ready)));
            body.borrow_mut().show_slider = false;
            // The reader gives every body caches of its own (thread_reader `paint_caches`);
            // WAFT_TIME_SHARED_CACHES=1 keeps one set for every open instead.
            let caches = if std::env::var_os("WAFT_TIME_SHARED_CACHES").is_some() {
                caches.clone()
            } else {
                Rc::new(RefCell::new(PaintCaches { fonts: FontMap::default(), images: ImageMap::default() }))
            };
            let window = cx
                .open_window(size(px(width), px(height)), {
                    let caches = caches.clone();
                    let body = body.clone();
                    move |_, cx| cx.new(|_| Snap { body, caches, background })
                })
                .expect("window");
            cx.simulate_window_scale_factor_change(window.into(), scale);
            cx.run_until_parked();
            let t = Instant::now();
            let _ = cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let paint = ms(t);
            let _ = cx.update_window(window.into(), |_, window, _| window.remove_window());
            cx.run_until_parked();
            if round > 0 {
                times.push([frame, parse, layout, scene, paint, frame + parse + layout + scene + paint]);
            } else {
                first = frame + parse + layout + scene + paint;
            }
        }
        let mut line = format!("[time-open] {}: first open {first:.2};", job.slug);
        for (i, step) in STEPS.iter().enumerate() {
            let mut v: Vec<f64> = times.iter().map(|t| t[i]).collect();
            v.sort_by(|a, b| a.total_cmp(b));
            line += &format!(" {step} {:.2} (min {:.2})", v[v.len() / 2], v[0]);
        }
        println!("{line}");
    }
}
