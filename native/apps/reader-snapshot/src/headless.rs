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
