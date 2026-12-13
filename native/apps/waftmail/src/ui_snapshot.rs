//! `--snapshot OUT.png [--scale S]` (cargo feature `ui-snapshot`, never in a release of the
//! app): draws the main window at any scale factor and saves it, for comparing the interface
//! with the React one on Retina screens from a Mac whose display is 1x
//! (`scripts/compare-ui-2x.sh`).
//!
//! The window is the app's own: `WaftApp` with the mailbox and options `main` read from the
//! arguments (`--lang`, `--theme`, `--select`, `--backdrop`, `--data-dir`, …), the app's icons
//! and the process-wide text settings `main` makes. Only the platform underneath is GPUI's
//! headless one (`HeadlessAppContext`): no AppKit window, so its scale factor can be set to
//! anything. Text is laid out and rasterised by the same Core Text system the app's windows use
//! (`AppleTextSystem`), and the frame is drawn by the same Metal renderer (`MetalRenderer`, through
//! `MetalHeadlessRenderer`) into a texture of the window's size times the scale, which is read
//! back. At scale 1 it gives the pixels an on-screen capture of the window gives
//! (`scripts/compare-ui-2x.sh --scale 1`).
//!
//! What a headless window lacks: AppKit's traffic lights (drawn by the system, not by GPUI) and
//! the vibrancy behind a translucent window (`--backdrop` paints the capture backdrop instead, as
//! for the on-screen captures). It is never the active window, which only changes the colour of a
//! text selection.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui::{px, size, AppContext as _, HeadlessAppContext, PlatformHeadlessRenderer};
use gpui_platform_apple::metal_renderer::MetalHeadlessRenderer;
use gpui_platform_apple::AppleTextSystem;

use crate::app::{Options, WaftApp};
use crate::model::Mailbox;

/// How long the window runs before it is captured: as `scripts/capture-native.sh` waits for
/// the on-screen window, so loading, fades and counters have finished.
const SETTLE: Duration = Duration::from_millis(2500);
/// The step the frames are drawn at meanwhile, in real and in GPUI's test time.
const FRAME: Duration = Duration::from_millis(16);

pub fn run(out: &Path, scale: f32, window_size: (f32, f32), mailbox: Mailbox, options: Options) -> anyhow::Result<()> {
    let mut cx = HeadlessAppContext::with_platform(Arc::new(AppleTextSystem::new()), Arc::new(crate::Assets), || {
        Ok(Some(Box::new(MetalHeadlessRenderer::new()?) as Box<dyn PlatformHeadlessRenderer>))
    });
    // Bodies, pictures and the database are read on threads of their own.
    cx.allow_parking();
    let window = cx.open_window(size(px(window_size.0), px(window_size.1)), move |window, cx| {
        let view = cx.new(|cx| WaftApp::new(mailbox, options, window, cx));
        window.focus(&view.read(cx).focus.clone(), cx);
        view
    })?;
    cx.simulate_window_scale_factor_change(window.into(), scale);
    // Timers run on GPUI's test clock and animations on the real one, so both move on.
    let started = std::time::Instant::now();
    while started.elapsed() < SETTLE {
        cx.advance_clock(FRAME);
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })?;
        std::thread::sleep(FRAME);
    }
    cx.run_until_parked();
    if std::env::var_os("WAFT_TMP_DEBUG_GLYPHS").is_some() { unsafe { std::env::set_var("WAFT_TMP_DEBUG_GLYPHS_NOW", "1") }; }
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })?;
    unsafe { std::env::remove_var("WAFT_TMP_DEBUG_GLYPHS_NOW") };
    let image = cx.capture_screenshot(window.into())?;
    image.save(out)?;
    Ok(())
}
