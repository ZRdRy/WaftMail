//! The main window's comings and goings, as the desktop's tray.rs and main_window.rs handle
//! them: closing it only hides it while Waft keeps running in the background (关闭窗口后继续
//! 在后台收信, or 轻量模式 on the Mac), a full-screen window leaves full screen before it hides,
//! and the Dock, the tray or a second launch brings it back. Its size and place are kept
//! between runs (the desktop keeps them only while it runs), with the screen it was on, and
//! put back on that screen while it is there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{point, px, size, App, Bounds, DisplayId, Entity, Pixels, Window, WindowBounds};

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

/// A kept place: windowed or maximized, with the windowed frame in screen points, and the
/// screen it was on (its UUID; none in a place kept before 0.5.6, or where the system names
/// none). GPUI gives a window's place on macOS in its own screen's points (top-left origin),
/// on Windows and Linux in points shared by all the screens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub maximized: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub screen: Option<u128>,
}

impl Frame {
    /// As kept: the place, then the screen. Versions before 0.5.6 read the place and leave
    /// the screen.
    pub fn encode(&self) -> String {
        match self.screen {
            Some(screen) => format!("{} screen={screen:032x}", self.place()),
            None => self.place(),
        }
    }

    /// The place alone.
    pub fn place(&self) -> String {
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
        let screen = parts
            .next()
            .and_then(|p| p.strip_prefix("screen="))
            .and_then(|hex| u128::from_str_radix(hex, 16).ok());
        (w > 0. && h > 0.).then_some(Frame { maximized, x, y, w, h, screen })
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

/// A screen as a place is put back on it: its UUID (when the system names one), whether it is
/// the main screen, and its usable area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub uuid: Option<u128>,
    pub primary: bool,
    pub area: Area,
}

fn overlap(f: &Frame, a: &Area) -> f32 {
    let w = (f.x + f.w).min(a.x + a.w) - f.x.max(a.x);
    let h = (f.y + f.h).min(a.y + a.h) - f.y.max(a.y);
    w.max(0.) * h.max(0.)
}

/// A frame made to fit a screen (no smaller than the window's minimum) and moved fully onto it.
fn fit(frame: Frame, screen: &Area) -> Frame {
    let w = frame.w.min(screen.w).max(MIN_SIZE.0.min(screen.w));
    let h = frame.h.min(screen.h).max(MIN_SIZE.1.min(screen.h));
    let x = frame.x.clamp(screen.x, screen.x + screen.w - w);
    let y = frame.y.clamp(screen.y, screen.y + screen.h - h);
    Frame { x, y, w, h, ..frame }
}

/// Where a kept frame goes on the screens there are now, and on which of them (its index):
/// - on the screen it was on, while that one is there, made to fit it (its size may have
///   changed since);
/// - otherwise (a place kept before the screen was, or its screen gone): where every screen's
///   points are shared (`shared_points`: Windows, Linux), the screen it overlaps most; where
///   each screen has its own (macOS), the main one, as GPUI puts a window given no screen;
/// - `None` when it overlaps none of those (it was on a screen that is gone): the window opens
///   centred on the main screen.
pub fn place(frame: Frame, screens: &[Screen], shared_points: bool) -> Option<(Frame, usize)> {
    if let Some(at) = frame.screen.and_then(|kept| screens.iter().position(|s| s.uuid == Some(kept))) {
        return Some((fit(frame, &screens[at].area), at));
    }
    let (at, _) = screens
        .iter()
        .enumerate()
        .filter(|(_, s)| shared_points || s.primary)
        .map(|(at, s)| (at, overlap(&frame, &s.area)))
        .filter(|(_, o)| *o > 0.)
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    Some((fit(frame, &screens[at].area), at))
}

fn screens(cx: &App) -> Vec<(Screen, DisplayId)> {
    let primary = cx.primary_display().map(|d| d.id());
    cx.displays()
        .iter()
        .map(|d| {
            let b = d.visible_bounds();
            let area = Area { x: f32::from(b.origin.x), y: f32::from(b.origin.y), w: f32::from(b.size.width), h: f32::from(b.size.height) };
            let uuid = d.uuid().ok().map(|u| u.as_u128());
            (Screen { uuid, primary: Some(d.id()) == primary, area }, d.id())
        })
        .collect()
}

/// Where a window opens: its frame, and the screen that frame is on. GPUI puts a frame on the
/// main screen when it is given none (macOS reads it in the main screen's points, Windows
/// centres a window whose frame is not on the main screen there).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub bounds: WindowBounds,
    pub display: Option<DisplayId>,
}

/// The kept place, fitted to the screen it was on, or to the screens there are now.
pub fn restored_bounds(core: Option<&waftmail_core::Core>, cx: &App) -> Option<Placement> {
    let text = core?.ui_value(FRAME_KEY).ok()??;
    let screens = screens(cx);
    let kept: Vec<Screen> = screens.iter().map(|(s, _)| *s).collect();
    let (frame, at) = place(Frame::decode(&text)?, &kept, !cfg!(target_os = "macos"))?;
    let bounds: Bounds<Pixels> = Bounds { origin: point(px(frame.x), px(frame.y)), size: size(px(frame.w), px(frame.h)) };
    let bounds = if frame.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) };
    Some(Placement { bounds, display: Some(screens[at].1) })
}

/// Where a window is now: its frame and its screen, for a window to be opened in the same
/// place (the main window built again, release.rs) or near it (compose and reader windows,
/// whose frames are worked out from the main window's).
pub fn placement_of(window: &Window, cx: &App) -> Placement {
    Placement { bounds: window.window_bounds(), display: window.display(cx).map(|d| d.id()) }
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

pub fn current_frame(window: &Window, cx: &App) -> Option<Frame> {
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
        screen: window.display(cx).and_then(|d| d.uuid().ok()).map(|u| u.as_u128()),
    })
}

/// Keeps the window's place now.
pub fn save_frame(window: &Window, cx: &App) {
    let Some(frame) = current_frame(window, cx) else { return };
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

    fn screen(uuid: u128, primary: bool, area: Area) -> Screen {
        Screen { uuid: Some(uuid), primary, area }
    }

    /// Windows and Linux: one set of points for every screen.
    fn shared(frame: Frame, screens: &[Area]) -> Option<Frame> {
        let screens: Vec<Screen> = screens.iter().enumerate().map(|(i, a)| screen(i as u128 + 1, i == 0, *a)).collect();
        place(frame, &screens, true).map(|(f, _)| f)
    }

    const PLACE: Frame = Frame { maximized: false, x: 200., y: 100., w: 1280., h: 820., screen: None };

    #[test]
    fn a_kept_place_reads_back() {
        let f = Frame { maximized: false, x: 100.5, y: -20., w: 1280., h: 820., screen: None };
        assert_eq!(Frame::decode(&f.encode()), Some(f));
        let on = Frame { screen: Some(0x6f1d_57a0_92c4_4f0e_8a1b_33d2_c0de_0042), ..f };
        assert_eq!(Frame::decode(&on.encode()), Some(on));
        assert!(on.encode().starts_with(&f.encode()), "versions before 0.5.6 read the place first: {}", on.encode());
        assert_eq!(Frame::decode("maximized 0 25 1920 1055").map(|f| f.maximized), Some(true));
        assert_eq!(Frame::decode("windowed 1 2 800 600 screen=zz").map(|f| f.screen), Some(None));
        for bad in ["", "windowed 1 2 3", "sideways 0 0 10 10", "windowed 0 0 0 10", "windowed 0 0 NaN 10"] {
            assert_eq!(Frame::decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_window_on_a_screen_stays_where_it_was() {
        assert_eq!(shared(PLACE, &[MAIN, LEFT]), Some(PLACE));
        let left = Frame { x: -1300., y: 10., ..PLACE };
        assert_eq!(shared(left, &[MAIN, LEFT]), Some(left));
    }

    #[test]
    fn a_window_goes_back_to_the_screen_it_was_on() {
        // macOS: each screen has its own points, so a place on the side screen reads as one on
        // the main screen too; the kept screen says which.
        let main = screen(1, true, Area { x: 0., y: 25., w: 1512., h: 957. });
        let side = screen(2, false, Area { x: 0., y: 0., w: 2560., h: 1415. });
        let on_side = Frame { screen: Some(2), ..PLACE };
        assert_eq!(place(on_side, &[main, side], false), Some((on_side, 1)));
        // Listed in another order (screens plugged in again): still that screen.
        assert_eq!(place(on_side, &[side, main], false), Some((on_side, 0)));
        // Windows: the same with shared points, where the side screen is left of the main one.
        let win_side = screen(2, false, LEFT);
        let kept = Frame { x: -1300., y: 10., screen: Some(2), ..PLACE };
        assert_eq!(place(kept, &[screen(1, true, MAIN), win_side], true), Some((kept, 1)));
    }

    #[test]
    fn a_screen_made_smaller_takes_its_window_still() {
        // The side screen at a lower resolution now: the window is made to fit it there.
        let main = screen(1, true, MAIN);
        let side = screen(2, false, Area { x: 0., y: 0., w: 1280., h: 775. });
        let big = Frame { x: 1800., y: 600., w: 1600., h: 1000., screen: Some(2), ..PLACE };
        let (fitted, at) = place(big, &[main, side], false).unwrap();
        assert_eq!(at, 1);
        assert_eq!((fitted.x, fitted.y, fitted.w, fitted.h), (0., 0., 1280., 775.));
    }

    #[test]
    fn a_place_whose_screen_is_gone_or_unknown_goes_where_it_went_before() {
        let main = screen(1, true, Area { x: 0., y: 25., w: 1512., h: 957. });
        // A place kept before 0.5.6 (no screen), or on a screen no longer plugged in: on the
        // Mac, the main screen when it is on it.
        for kept in [None, Some(9)] {
            let f = Frame { screen: kept, x: 100., y: 100., w: 1000., h: 700., ..PLACE };
            assert_eq!(place(f, &[main], false), Some((f, 0)), "{kept:?}");
        }
        // On Windows, the screen it overlaps most.
        let f = Frame { x: -1300., y: 10., screen: Some(9), ..PLACE };
        assert_eq!(place(f, &[screen(1, true, MAIN), screen(2, false, LEFT)], true), Some((f, 1)));
        // Nowhere it overlaps: centred.
        let far = Frame { maximized: true, x: 3000., y: 0., screen: Some(9), ..PLACE };
        assert_eq!(place(far, &[main], false), None);
        assert_eq!(shared(far, &[MAIN]), None);
    }

    #[test]
    fn a_window_partly_off_screen_is_moved_onto_it() {
        let f = Frame { maximized: false, x: 1500., y: 900., w: 1280., h: 820., screen: None };
        let fitted = shared(f, &[MAIN]).unwrap();
        assert_eq!((fitted.x, fitted.y, fitted.w, fitted.h), (640., 260., 1280., 820.));
        // Above the menu bar: brought down below it.
        let high = Frame { y: -200., ..f };
        assert_eq!(shared(high, &[MAIN]).unwrap().y, 25.);
    }

    #[test]
    fn a_window_too_big_for_its_screen_is_made_to_fit() {
        let f = Frame { maximized: false, x: -1400., y: 0., w: 2400., h: 1400., screen: None };
        let fitted = shared(f, &[MAIN, LEFT]).unwrap();
        assert_eq!((fitted.x, fitted.y, fitted.w, fitted.h), (-1440., 0., 1440., 875.));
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
