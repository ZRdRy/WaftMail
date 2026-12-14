//! The desktop's main_window.rs lets the hidden main window go 120 s after it was hidden
//! (`RELEASE_AFTER`, `WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS`), when its page says nothing holds
//! it (releasedView.ts's eight reasons), and builds the window again, restoring the view, when
//! it is asked for. That frees the WebView, most of the desktop's memory.
//!
//! Here the view is a GPUI entity on the heap. Measured on this Mac with the
//! `system-release-probe` demo, with 20 conversations opened and the window hidden: letting
//! the window go entirely took the footprint from ~98 MB to ~79 MB, ~19 MB of it the GPU's
//! window-sized surfaces and ~10 MB of live heap. The GPU part is let go here, 120 s after the
//! window was hidden as on the desktop, and the view is kept whole: nothing can hold it, so
//! there are no reasons to ask about, and it comes back exactly as it was, with no view to
//! restore. The surfaces are sized again before the first frame drawn on screen, however the
//! window comes back.
//!
//! App.tsx also trims 15 s after the page was hidden (隐藏后瘦身): its own caches, and the
//! database's through `trim_memory`. The database's is done here, off the UI thread.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use gpui::{App, Window};

use super::MainWindow;

/// How long the window stays hidden before it lets go (main_window.rs `RELEASE_AFTER`).
pub const RELEASE_AFTER: Duration = Duration::from_secs(120);
/// Shortens the wait, for a test or a measurement (main_window.rs `RELEASE_AFTER_ENV`).
pub const RELEASE_AFTER_ENV: &str = "WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS";

/// Each hiding is a turn; a later hiding or showing ends the wait of the one before.
static TURN: AtomicU64 = AtomicU64::new(0);
/// The main window's surfaces are let go.
static SLIM: AtomicBool = AtomicBool::new(false);
/// How many times the database was trimmed, for the tests.
static TRIMS: AtomicU64 = AtomicU64::new(0);

/// How long the window stays hidden before the database is trimmed (App.tsx's `trimTimer`).
pub const TRIM_AFTER: Duration = Duration::from_secs(15);

/// main_window.rs `release_after`: whole seconds above zero, else 120 s.
pub fn release_after(configured: Option<&str>) -> Duration {
    configured
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .map(Duration::from_secs)
        .unwrap_or(RELEASE_AFTER)
}

/// The main window was just hidden: if it is still hidden after the wait, it lets go.
pub fn hidden(cx: &mut App) {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(core) = cx.try_global::<super::System>().and_then(|s| s.core.clone()) {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(TRIM_AFTER).await;
            if TURN.load(Ordering::SeqCst) == turn {
                cx.background_executor().spawn(async move {
                    core.trim_memory();
                    TRIMS.fetch_add(1, Ordering::SeqCst);
                })
                .await;
            }
        })
        .detach();
    }
    let wait = release_after(std::env::var(RELEASE_AFTER_ENV).ok().as_deref());
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        if TURN.load(Ordering::SeqCst) == turn {
            cx.update(|cx| {
                if let Some(main) = super::main_window(cx) {
                    slim(&main);
                }
            });
        }
    })
    .detach();
}

/// Lets the hidden window's surfaces go now; false if it is on screen (or can't).
pub fn slim(main: &MainWindow) -> bool {
    #[cfg(target_os = "macos")]
    {
        if !super::window::on_screen(main) && super::macos::window_slim(main.view as *mut _) {
            SLIM.store(true, Ordering::SeqCst);
            return true;
        }
        false
    }
    // Windows and Linux: the wgpu renderer keeps its swap chain; nothing is let go there yet.
    #[cfg(not(target_os = "macos"))]
    {
        let _ = main;
        false
    }
}

/// How many times the database was trimmed.
pub fn trims() -> u64 {
    TRIMS.load(Ordering::SeqCst)
}

/// Whether the main window's surfaces are let go.
pub fn is_slim() -> bool {
    SLIM.load(Ordering::SeqCst)
}

/// The main window is coming back: a wait still running ends, and its surfaces are sized
/// again before the next frame, which is asked for.
pub fn unslim(main: &MainWindow, window: &mut Window) {
    TURN.fetch_add(1, Ordering::SeqCst);
    if SLIM.swap(false, Ordering::SeqCst) {
        #[cfg(target_os = "macos")]
        super::macos::window_unslim(main.view as *mut _);
        window.refresh();
    }
    let _ = main;
}

/// Whenever the main window becomes visible, by whatever way, its surfaces are back first.
pub fn follow_visibility(window: &mut Window) {
    window
        .observe_window_visibility(|visibility, window, cx| {
            if visibility.is_visible() {
                if let Some(main) = super::main_window(cx) {
                    unslim(&main, window);
                }
            }
        })
        .detach();
}

/// The window layer's drawable size, "WxH" (macOS), for the tests.
pub fn drawable_size(main: &MainWindow) -> String {
    #[cfg(target_os = "macos")]
    return super::macos::window_drawable_size(main.view as *mut _);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = main;
        String::from("none")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_is_the_desktops() {
        assert_eq!(release_after(None), Duration::from_secs(120));
        assert_eq!(release_after(Some(" 5 ")), Duration::from_secs(5));
        assert_eq!(release_after(Some("0")), Duration::from_secs(120), "zero would release at once");
        assert_eq!(release_after(Some("soon")), Duration::from_secs(120));
        assert_eq!(release_after(Some("-3")), Duration::from_secs(120));
    }
}
