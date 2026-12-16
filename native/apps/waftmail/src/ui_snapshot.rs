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
//!
//! Windows the main window opens meanwhile (a compose window, from `--demo compose:…` or
//! `--demo compose-reply:…`) are drawn at the same scale and saved next to OUT as
//! `<OUT stem>-1.png`, `-2.png`, … in the order they opened
//! (`scripts/compare-compose-2x.sh`).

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
    // `WAFT_SNAPSHOT_SETTINGS=1`: with Settings open (its sheet's backdrop blur), for checking
    // that the renderer's backdrop filters draw the same pixels.
    if std::env::var_os("WAFT_SNAPSHOT_SETTINGS").is_some() {
        window.update(&mut cx, |app, window, cx| app.open_general_settings(window, cx))?;
    }
    let main_window: gpui::AnyWindowHandle = window.into();
    // Every window, the main one first, each set to the scale as soon as it is open.
    let mut windows: Vec<gpui::AnyWindowHandle> = vec![main_window];
    let draw_all = |cx: &mut HeadlessAppContext, windows: &mut Vec<gpui::AnyWindowHandle>| -> anyhow::Result<()> {
        let mut open = cx.update(|cx| cx.windows());
        open.sort_by_key(|w| w.window_id().as_u64());
        windows.retain(|w| open.iter().any(|o| o.window_id() == w.window_id()));
        for handle in open {
            if !windows.iter().any(|w| w.window_id() == handle.window_id()) {
                cx.simulate_window_scale_factor_change(handle, scale);
                windows.push(handle);
            }
        }
        for &handle in windows.iter() {
            cx.update_window(handle, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })?;
        }
        Ok(())
    };
    // Timers run on GPUI's test clock and animations on the real one, so both move on.
    let started = std::time::Instant::now();
    while started.elapsed() < SETTLE {
        cx.advance_clock(FRAME);
        cx.run_until_parked();
        draw_all(&mut cx, &mut windows)?;
        std::thread::sleep(FRAME);
    }
    cx.run_until_parked();
    draw_all(&mut cx, &mut windows)?;
    for (index, &handle) in windows.iter().enumerate() {
        let image = cx.capture_screenshot(handle)?;
        if index == 0 {
            image.save(out)?;
        } else {
            let stem = out.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            image.save(out.with_file_name(format!("{stem}-{index}.png")))?;
        }
    }
    Ok(())
}
