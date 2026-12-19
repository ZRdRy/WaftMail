//! The main window's comings and goings, as the desktop's tray.rs and main_window.rs handle
//! them: closing it only hides it while Waft keeps running in the background (关闭窗口后继续
//! 在后台收信, or 轻量模式 on the Mac), a full-screen window leaves full screen before it hides,
//! and the Dock, the tray or a second launch brings it back. Its size and place are kept
//! between runs (the desktop keeps them only while it runs) and put back on a screen that is
//! still there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{point, px, size, App, Bounds, Entity, Pixels, Window, WindowBounds};

use super::{MainWindow, System};
use crate::app::WaftApp;

/// The `ui.` value the place is kept in.
pub const FRAME_KEY: &str = "native.window.main.frame";
/// The main window's smallest size (tauri.conf.json's `minWidth` / `minHeight`).
pub const MIN_SIZE: (f32, f32) = (740., 560.);

#[cfg(target_os = "macos")]
pub fn native_view(window: &Window) -> usize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::AppKit(handle)) => handle.ns_view.as_ptr() as usize,
        _ => 0,
    }
}

#[cfg(target_os = "windows")]
pub fn native_hwnd(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
unsafe extern "system" {
    fn ShowWindow(hwnd: isize, command: i32) -> i32;
    fn SetForegroundWindow(hwnd: isize) -> i32;
    fn IsIconic(hwnd: isize) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
}

/// `keeps_running`: the user wants Waft to stay (closeToTray, or the menu bar mode on the
/// Mac) and there is a way back (the Dock or menu bar on the Mac, the tray icon elsewhere).
pub fn keeps_running(settings: &waftmail_core::models::AppSettings, tray_ready: bool) -> bool {
    let wanted = settings.close_to_tray || (cfg!(target_os = "macos") && settings.menu_bar_mode);
    wanted && (cfg!(target_os = "macos") || tray_ready)
}

/// The main window's close button (and ⌘W): hidden instead, when Waft keeps running.
/// Returns whether the window may close.
pub fn should_close_main(window: &mut Window, cx: &mut App) -> bool {
    let settings = super::settings(cx);
    if !keeps_running(&settings, super::shell::tray_ready(cx)) {
        return true;
    }
    let Some(main) = super::main_window(cx) else { return true };
    save_frame(window, cx);
    #[cfg(target_os = "macos")]
    if super::macos::window_fullscreen(main.view as *mut _) {
        // A full-screen window hidden in place leaves an empty Space behind: leave full
        // screen first and hide once the animation is over.
        super::macos::window_leave_fullscreen(main.view as *mut _);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(800)).await;
            let _ = cx.update(|cx| hide(&main, cx));
        })
        .detach();
        return false;
    }
    hide(&main, cx);
    false
}

/// Hides the main window (it keeps running; the mail keeps syncing).
pub fn hide(main: &MainWindow, cx: &mut App) {
    #[cfg(target_os = "macos")]
    super::macos::window_hide(main.view as *mut _);
    #[cfg(target_os = "windows")]
    unsafe {
        ShowWindow(main.hwnd, 0); // SW_HIDE
    }
    // Withdrawn as GTK hides the desktop's window; minimized where that can't be (Wayland).
    #[cfg(target_os = "linux")]
    if !super::linux::hide(main.xid) {
        let _ = main.handle.update(cx, |_, window, _| window.minimize_window());
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let _ = main.handle.update(cx, |_, window, _| window.minimize_window());
    // Nothing of Waft is in use now: new mail is announced again.
    if let Some(core) = cx.try_global::<System>().and_then(|s| s.core.clone()) {
        core.set_window_in_use(false);
    }
    super::shell::window_hidden(cx);
    // 关闭窗口时锁定: it comes back asking for the password (app/lock.rs).
    crate::app::lock::window_hidden(cx);
    // 120 s from now, a window still hidden is let go if nothing holds it (release.rs).
    super::release::hidden(cx);
}

/// Whether the main window being opened was asked to stay out of sight (main.rs), and
/// whether it was asked to show since.
static OPENING_HIDDEN: AtomicBool = AtomicBool::new(false);
static SHOWN_SINCE: AtomicBool = AtomicBool::new(false);

/// main.rs: the main window about to be opened is shown, or kept out of sight.
pub fn opening(show: bool) {
    OPENING_HIDDEN.store(!show, Ordering::SeqCst);
    SHOWN_SINCE.store(false, Ordering::SeqCst);
}

/// The main window was just opened (`attach_main_window`). Linux: GPUI's X11 window maps
/// every window it opens, so one asked to stay out of sight is on screen all the same. It
/// is withdrawn once the window manager has it, as the desktop hides its window at a
/// background start where the tray icon is a way back, and minimized to the taskbar where
/// there is none (lib.rs `setup`).
pub(super) fn opened(main: &MainWindow, cx: &mut App) {
    if !OPENING_HIDDEN.swap(false, Ordering::SeqCst) {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let (handle, xid) = (main.handle, main.xid);
        cx.spawn(async move |cx| {
            for _ in 0..60 {
                if xid == 0 || super::linux::viewable(xid) {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            // The tray icon may come a moment after the window.
            for _ in 0..40 {
                if cx.update(|cx| super::shell::tray_ready(cx)) {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            let _ = cx.update(|cx| {
                let still = super::main_window(cx).is_some_and(|m| m.handle == handle);
                if !still || SHOWN_SINCE.load(Ordering::SeqCst) {
                    return;
                }
                if !(super::shell::tray_ready(cx) && super::linux::hide(xid)) {
                    let _ = handle.update(cx, |_, window, _| window.minimize_window());
                }
            });
        })
        .detach();
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (main, cx);
}

/// Shows, restores and focuses the main window.
pub fn show(main: &MainWindow, cx: &mut App) {
    SHOWN_SINCE.store(true, Ordering::SeqCst);
    #[cfg(target_os = "macos")]
    super::macos::window_show(main.view as *mut _);
    #[cfg(target_os = "windows")]
    unsafe {
        // SW_RESTORE when minimized, else SW_SHOW.
        ShowWindow(main.hwnd, if IsIconic(main.hwnd) != 0 { 9 } else { 5 });
        SetForegroundWindow(main.hwnd);
    }
    #[cfg(target_os = "linux")]
    super::linux::show(main.xid);
    let _ = main.handle.update(cx, |_, window, _| window.activate_window());
}

/// Whether the main window is on screen (or in the Dock).
pub fn on_screen(main: &MainWindow) -> bool {
    #[cfg(target_os = "macos")]
    return super::macos::window_visible(main.view as *mut _) || super::macos::window_minimized(main.view as *mut _);
    // Hidden with SW_HIDE; a minimized window is still visible to Windows.
    #[cfg(target_os = "windows")]
    return unsafe { IsWindowVisible(main.hwnd) != 0 };
    // X11: withdrawn here or not. Under Wayland the window is only minimized, which says
    // nothing reliable about being out of sight: it counts as on screen, and is never let go.
    #[cfg(target_os = "linux")]
    return main.xid == 0 || !super::linux::hidden();
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = main;
        true
    }
}

/// Whether the main window is closed to the background. On Windows a hidden window can stay
/// its thread's active window (`GetActiveWindow`, which GPUI reports as the active window)
/// when nothing else takes the activation, as on a CI runner's empty desktop. The desktop
/// counts a window as in use only while it is also visible (mail_notifications.rs `in_use`).
pub fn main_hidden(cx: &App) -> bool {
    super::main_window(cx).is_some_and(|main| !on_screen(&main))
}

// ---- The window's place between runs -----------------------------------------------------

/// A kept place: windowed or maximized, with the windowed frame in screen points (GPUI's
/// display coordinates: top-left origin).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub maximized: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Frame {
    pub fn encode(&self) -> String {
        format!("{} {} {} {} {}", if self.maximized { "maximized" } else { "windowed" }, self.x, self.y, self.w, self.h)
    }

    pub fn decode(text: &str) -> Option<Frame> {
        let mut parts = text.split_whitespace();
        let maximized = match parts.next()? {
            "maximized" => true,
            "windowed" => false,
            _ => return None,
        };
        let mut n = || parts.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
        let (x, y, w, h) = (n()?, n()?, n()?, n()?);
        (w > 0. && h > 0.).then_some(Frame { maximized, x, y, w, h })
    }
}

/// A screen's usable area (without the menu bar and Dock), in the same points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

fn overlap(f: &Frame, a: &Area) -> f32 {
    let w = (f.x + f.w).min(a.x + a.w) - f.x.max(a.x);
    let h = (f.y + f.h).min(a.y + a.h) - f.y.max(a.y);
    w.max(0.) * h.max(0.)
}

/// Where a kept frame goes on the screens there are now: on the screen it overlaps most, made
/// to fit that screen (no smaller than the window's minimum) and moved fully onto it. `None`
/// when it overlaps no screen (it was on a screen that is gone): the window opens centred.
pub fn clamp(frame: Frame, screens: &[Area]) -> Option<Frame> {
    let screen = screens
        .iter()
        .map(|a| (overlap(&frame, a), a))
        .filter(|(o, _)| *o > 0.)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, a)| *a)?;
    let w = frame.w.min(screen.w).max(MIN_SIZE.0.min(screen.w));
    let h = frame.h.min(screen.h).max(MIN_SIZE.1.min(screen.h));
    let x = frame.x.clamp(screen.x, screen.x + screen.w - w);
    let y = frame.y.clamp(screen.y, screen.y + screen.h - h);
    Some(Frame { maximized: frame.maximized, x, y, w, h })
}

fn screens(cx: &App) -> Vec<Area> {
    cx.displays()
        .iter()
        .map(|d| {
            let b = d.visible_bounds();
            Area { x: f32::from(b.origin.x), y: f32::from(b.origin.y), w: f32::from(b.size.width), h: f32::from(b.size.height) }
        })
        .collect()
}

/// The kept place, fitted to the screens there are now.
pub fn restored_bounds(core: Option<&waftmail_core::Core>, cx: &App) -> Option<WindowBounds> {
    let text = core?.ui_value(FRAME_KEY).ok()??;
    let frame = clamp(Frame::decode(&text)?, &screens(cx))?;
    let bounds: Bounds<Pixels> = Bounds { origin: point(px(frame.x), px(frame.y)), size: size(px(frame.w), px(frame.h)) };
    Some(if frame.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) })
}

thread_local! {
    /// The main window's last opening: the place asked for and the one it got (the demo's
    /// `place` line, for a machine where they differ).
    static OPENED: std::cell::Cell<Option<(Bounds<Pixels>, Bounds<Pixels>)>> = const { std::cell::Cell::new(None) };
}

/// The main window was just opened at `asked`. AppKit on a 1x screen widens a window whose
/// edge falls between two pixels to whole pixels, a point wider or taller than asked; the
/// size asked for is put back, so a kept place comes back the same size each run instead of
/// growing a point at a time. A window made smaller to fit its screen is left as it is.
pub fn keep_asked_size(window: &mut Window, asked: &WindowBounds) {
    let got = window.bounds();
    OPENED.with(|o| o.set(Some((asked.get_bounds(), got))));
    let WindowBounds::Windowed(asked) = asked else { return };
    let off = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs();
    if cfg!(target_os = "macos") && got.size != asked.size && off(got.size.width, asked.size.width) <= 1. && off(got.size.height, asked.size.height) <= 1. {
        window.resize(asked.size);
    }
}

/// The place asked for at the last opening and the one AppKit gave (the demo).
pub fn last_opening() -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
    OPENED.with(|o| o.get())
}

pub fn current_frame(window: &Window) -> Option<Frame> {
    let (maximized, b) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (false, b),
        WindowBounds::Maximized(b) => (true, b),
        // Full screen is not reopened; its windowed frame is kept as it was.
        WindowBounds::Fullscreen(_) => return None,
    };
    Some(Frame {
        maximized,
        x: f32::from(b.origin.x),
        y: f32::from(b.origin.y),
        w: f32::from(b.size.width),
        h: f32::from(b.size.height),
    })
}

/// Keeps the window's place now.
pub fn save_frame(window: &Window, cx: &App) {
    let Some(frame) = current_frame(window) else { return };
    if let Some(core) = cx.try_global::<System>().and_then(|s| s.core.as_ref()) {
        core.save_ui_value(FRAME_KEY, &frame.encode());
    }
}

/// Keeps the window's place as it is moved and resized: once it has stayed put for a moment.
pub fn keep_frame(window: &mut Window, view: &Entity<WaftApp>, cx: &mut App) {
    if cx.try_global::<System>().and_then(|s| s.core.as_ref()).is_none() {
        return;
    }
    let turn = std::rc::Rc::new(std::cell::Cell::new(0u64));
    view.update(cx, |_, cx| {
        cx.observe_window_bounds(window, move |_, window, cx| {
            let this = turn.get() + 1;
            turn.set(this);
            let turn = turn.clone();
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(600)).await;
                if turn.get() == this {
                    let _ = cx.update(|window, cx| save_frame(window, cx));
                }
            })
            .detach();
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Area = Area { x: 0., y: 25., w: 1920., h: 1055. };
    const LEFT: Area = Area { x: -1440., y: 0., w: 1440., h: 875. };

    #[test]
    fn a_kept_place_reads_back() {
        let f = Frame { maximized: false, x: 100.5, y: -20., w: 1280., h: 820. };
        assert_eq!(Frame::decode(&f.encode()), Some(f));
        assert_eq!(Frame::decode("maximized 0 25 1920 1055").map(|f| f.maximized), Some(true));
        for bad in ["", "windowed 1 2 3", "sideways 0 0 10 10", "windowed 0 0 0 10", "windowed 0 0 NaN 10"] {
            assert_eq!(Frame::decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_window_on_a_screen_stays_where_it_was() {
        let f = Frame { maximized: false, x: 200., y: 100., w: 1280., h: 820. };
        assert_eq!(clamp(f, &[MAIN, LEFT]), Some(f));
        let left = Frame { x: -1300., y: 10., ..f };
        assert_eq!(clamp(left, &[MAIN, LEFT]), Some(left));
    }

    #[test]
    fn a_window_partly_off_screen_is_moved_onto_it() {
        let f = Frame { maximized: false, x: 1500., y: 900., w: 1280., h: 820. };
        let fitted = clamp(f, &[MAIN]).unwrap();
        assert_eq!((fitted.x, fitted.y, fitted.w, fitted.h), (640., 260., 1280., 820.));
        // Above the menu bar: brought down below it.
        let high = Frame { y: -200., ..f };
        assert_eq!(clamp(high, &[MAIN]).unwrap().y, 25.);
    }

    #[test]
    fn a_window_too_big_for_its_screen_is_made_to_fit() {
        let f = Frame { maximized: false, x: -1400., y: 0., w: 2400., h: 1400. };
        let fitted = clamp(f, &[MAIN, LEFT]).unwrap();
        assert_eq!((fitted.x, fitted.y, fitted.w, fitted.h), (-1440., 0., 1440., 875.));
    }

    #[test]
    fn a_window_on_a_screen_that_is_gone_opens_centred() {
        let f = Frame { maximized: true, x: 3000., y: 0., w: 1280., h: 820. };
        assert_eq!(clamp(f, &[MAIN]), None);
    }

    #[test]
    fn closing_hides_only_when_waft_keeps_running_and_there_is_a_way_back() {
        use waftmail_core::models::AppSettings;
        let off = AppSettings { close_to_tray: false, menu_bar_mode: false, ..AppSettings::default() };
        let on = AppSettings { close_to_tray: true, ..off.clone() };
        let menu_bar = AppSettings { menu_bar_mode: true, ..off.clone() };
        assert!(!keeps_running(&off, true));
        assert_eq!(keeps_running(&on, false), cfg!(target_os = "macos"));
        assert!(keeps_running(&on, true));
        assert_eq!(keeps_running(&menu_bar, true), cfg!(target_os = "macos"));
    }
}
