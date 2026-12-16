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
        if height * scale > max_strip_device_px() {
            match capture_in_strips(&mut cx, &body, &caches, background, width, height, scale) {
                Ok(image) => {
                    if let Err(e) = image.save(&job.output) {
                        eprintln!("could not write {}: {e}", job.output.display());
                    }
                }
                Err(e) => eprintln!("render_to_image failed for {}: {e}", job.slug),
            }
            results.push(record);
            continue;
        }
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

/// The tallest frame drawn in one piece, in device pixels. Metal textures are at most 16384
/// pixels high on the GPUs of most Macs (CI's included), so a taller frame (a long mail at 2x)
/// is drawn in strips this high, which are put together. `WAFT_SNAPSHOT_STRIP_PX=N` sets
/// another height, to check that the strips put together are the frame drawn in one piece.
fn max_strip_device_px() -> f32 {
    std::env::var("WAFT_SNAPSHOT_STRIP_PX").ok().and_then(|v| v.parse().ok()).filter(|&v: &f32| v >= 1.0).unwrap_or(8192.0)
}

/// The frame drawn as [`run`] draws it, as a column of windows of at most
/// [`max_strip_device_px`]: each shows the same view (the frame's full size, moved up by the
/// strip's offset), and each offset is a whole number of device pixels, so the strips put
/// together are the pixels of one window of the frame's height.
fn capture_in_strips(
    cx: &mut HeadlessAppContext,
    body: &Rc<RefCell<waftmail_mail_view::MailBodyState>>,
    caches: &Rc<RefCell<PaintCaches>>,
    background: u32,
    width: f32,
    height: f32,
    scale: f32,
) -> Result<image::RgbaImage, Box<dyn std::error::Error + Send + Sync>> {
    let mut strip = (max_strip_device_px() / scale).floor().max(1.0);
    while (strip * scale).fract() != 0.0 && strip > 1.0 {
        strip -= 1.0;
    }
    let mut pieces: Vec<image::RgbaImage> = Vec::new();
    let mut offset = 0.0f32;
    while offset < height {
        let h = strip.min(height - offset);
        let window = cx.open_window(size(px(width), px(h)), {
            let (body, caches) = (body.clone(), caches.clone());
            move |_, cx| cx.new(|_| Strip { body, caches, background, offset, full: (width, height) })
        })?;
        cx.simulate_window_scale_factor_change(window.into(), scale);
        for _ in 0..3 {
            let _ = cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }
        let piece = cx.capture_screenshot(window.into());
        let _ = cx.update_window(window.into(), |_, window, _| window.remove_window());
        cx.run_until_parked();
        pieces.push(piece?);
        offset += strip;
    }
    let image_width = pieces.first().map_or(0, |p| p.width());
    let mut image = image::RgbaImage::new(image_width, pieces.iter().map(|p| p.height()).sum());
    let mut y = 0;
    for piece in &pieces {
        image::imageops::replace(&mut image, piece, 0, y as i64);
        y += piece.height();
    }
    Ok(image)
}

/// One strip of a tall frame: [`Snap`]'s view at the frame's full size, moved up by `offset`
/// CSS px and cut to the strip's window.
struct Strip {
    body: Rc<RefCell<waftmail_mail_view::MailBodyState>>,
    caches: Rc<RefCell<PaintCaches>>,
    background: u32,
    offset: f32,
    full: (f32, f32),
}

impl gpui::Render for Strip {
    fn render(&mut self, _window: &mut gpui::Window, _cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        use gpui::{div, rgb, IntoElement as _, ParentElement as _, Styled as _};
        div().size_full().relative().overflow_hidden().child(
            div()
                .absolute()
                .top(px(-self.offset))
                .left_0()
                .w(px(self.full.0))
                .h(px(self.full.1))
                .bg(rgb(self.background))
                .child(crate::MailFrame(
                    waftmail_mail_view::MailBody { state: self.body.clone(), caches: self.caches.clone() }.into_any_element(),
                )),
        )
    }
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
