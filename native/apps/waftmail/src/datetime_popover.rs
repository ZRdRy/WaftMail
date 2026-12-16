//! The calendar WebKit opens under a `datetime-local` field on macOS, for the custom snooze
//! time (app/custom_snooze.rs): AppKit's own NSDatePicker in a borderless child window under
//! the field, made as WebKit makes it (datetime_popover.m). So it looks and behaves as
//! WebKit's does: ◀ and ▶ change the month, ● goes back to the chosen date's month, today's
//! date is drawn in the accent colour and the chosen one on a grey square, days outside the
//! limits are grey and a click on one chooses the nearest limit, and light or dark follows the
//! page. A click on a day chooses it and keeps the field's time; the calendar stays open.
//!
//! As in WebKit, it opens when the field is clicked (not when it gets the focus), follows the
//! value as it is typed, and closes when the field loses the focus or goes away. It never takes
//! the keyboard: keys go on editing the field. On Windows and Linux, where WebView2 and
//! WebKitGTK draw their own, it is drawn here as they draw it (drawn.rs).

use std::cell::RefCell;
use std::rc::Rc;

use chrono::NaiveDateTime;
use gpui::{AnyElement, Bounds, Pixels, Window};

use crate::i18n::Lang;

pub mod drawn;

/// What the calendar chose: a date and time, or nothing (Chromium's 清除 empties the field).
pub type Chosen = futures::channel::mpsc::UnboundedReceiver<Option<NaiveDateTime>>;

/// `<input type=datetime-local>`'s maximum (275760-09-13T00:00Z), which WebKit hands the picker
/// when the field has none.
const MAXIMUM_MS: f64 = 8.64e15;

/// A wall-clock time as the picker takes it: its digits read as UTC.
fn wall_ms(value: NaiveDateTime) -> f64 {
    value.and_utc().timestamp_millis() as f64
}

/// The date the picker chose, to the minute (WebKit's `yyyy-MM-dd'T'HH:mm`).
pub fn from_wall_ms(ms: f64) -> Option<NaiveDateTime> {
    use chrono::Timelike;
    let at = chrono::DateTime::from_timestamp_millis(ms.round() as i64)?.naive_utc();
    at.with_second(0)?.with_nanosecond(0)
}

/// The last field state synchronized with the calendar, including picker actions.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    anchor: [f32; 4],
    value: Option<NaiveDateTime>,
    min: NaiveDateTime,
    dark: bool,
}

/// The open calendar; dropping it closes it.
pub struct Calendar {
    /// AppKit's picker; null when it is drawn.
    #[cfg(target_os = "macos")]
    handle: *mut std::ffi::c_void,
    shown: Shown,
    /// The calendar drawn here (Windows, Linux, or a forced demo).
    drawn: Option<Rc<RefCell<drawn::Picker>>>,
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;

    use chrono::NaiveDateTime;
    use futures::channel::mpsc::UnboundedSender;

    unsafe extern "C" {
        pub fn waft_date_picker_show(
            ns_view: *mut std::ffi::c_void,
            x: f64,
            y: f64,
            w: f64,
            h: f64,
            value: f64,
            minimum: f64,
            maximum: f64,
            dark: bool,
            chosen: extern "C" fn(f64),
        ) -> *mut std::ffi::c_void;
        pub fn waft_date_picker_update(
            handle: *mut std::ffi::c_void,
            x: f64,
            y: f64,
            w: f64,
            h: f64,
            value: f64,
            minimum: f64,
            maximum: f64,
            dark: bool,
        );
        pub fn waft_date_picker_close(handle: *mut std::ffi::c_void);
        pub fn waft_date_picker_click(handle: *mut std::ffi::c_void, x: f64, y: f64);
        #[cfg(feature = "e2e-drivers")]
        pub fn waft_date_picker_click_completed(handle: *mut std::ffi::c_void) -> bool;
        pub fn waft_date_picker_hit(handle: *mut std::ffi::c_void, x: f64, y: f64, out: *mut std::ffi::c_char, size: std::ffi::c_ulong);
        pub fn waft_date_picker_value(handle: *mut std::ffi::c_void) -> f64;
        pub fn waft_date_picker_day_point(handle: *mut std::ffi::c_void, year: i32, month: i32, day: i32, x: *mut f64, y: *mut f64) -> bool;
        pub fn waft_date_picker_describe(handle: *mut std::ffi::c_void, out: *mut std::ffi::c_char, size: std::ffi::c_ulong);
        pub fn waft_date_picker_shown(handle: *mut std::ffi::c_void) -> bool;
    }

    thread_local! {
        /// Where the open calendar's choices go (one calendar at a time, on the main thread).
        pub static CHOSEN: RefCell<Option<UnboundedSender<Option<NaiveDateTime>>>> = const { RefCell::new(None) };
    }

    /// `didChooseDate:` (AppKit's target-action, on the main thread).
    pub extern "C" fn chosen(ms: f64) {
        let Some(value) = super::from_wall_ms(ms) else { return };
        CHOSEN.with(|sender| {
            if let Some(sender) = sender.borrow().as_ref() {
                let _ = sender.unbounded_send(Some(value));
            }
        });
    }
}

fn anchor_of(bounds: Bounds<Pixels>) -> [f32; 4] {
    [f32::from(bounds.origin.x), f32::from(bounds.origin.y), f32::from(bounds.size.width), f32::from(bounds.size.height)]
}

impl Calendar {
    /// Opens the calendar under `field` (its border box in the window), showing `value` (or now,
    /// within the limits, while the value is incomplete) with nothing before `min` to choose.
    /// The dates chosen in it arrive on the receiver.
    #[cfg(target_os = "macos")]
    pub fn open(window: &Window, field: Bounds<Pixels>, value: Option<NaiveDateTime>, min: NaiveDateTime, dark: bool) -> Option<(Calendar, Chosen)> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Some(style) = drawn::forced() {
            return Some(Calendar::drawn(style, field, value, min, dark));
        }
        let view = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::AppKit(handle)) => handle.ns_view.as_ptr(),
            _ => return None,
        };
        let shown = Shown { anchor: anchor_of(field), value, min, dark };
        let [x, y, w, h] = shown.anchor.map(f64::from);
        // SAFETY: the window's own NSView, on the main thread (GPUI's); the picker keeps a
        // weak reference to it and is released by `Drop`.
        let handle = unsafe {
            mac::waft_date_picker_show(
                view,
                x,
                y,
                w,
                h,
                value.map_or(f64::NAN, wall_ms),
                wall_ms(min),
                MAXIMUM_MS,
                dark,
                mac::chosen,
            )
        };
        if handle.is_null() {
            return None;
        }
        let (sender, receiver) = futures::channel::mpsc::unbounded();
        mac::CHOSEN.with(|chosen| *chosen.borrow_mut() = Some(sender));
        Some((Calendar { handle, shown, drawn: None }, receiver))
    }

    #[cfg(not(target_os = "macos"))]
    pub fn open(_: &Window, field: Bounds<Pixels>, value: Option<NaiveDateTime>, min: NaiveDateTime, dark: bool) -> Option<(Calendar, Chosen)> {
        Some(Calendar::drawn(drawn::forced().unwrap_or(drawn::Style::native()), field, value, min, dark))
    }

    /// The calendar drawn here, in `style`.
    fn drawn(style: drawn::Style, field: Bounds<Pixels>, value: Option<NaiveDateTime>, min: NaiveDateTime, dark: bool) -> (Calendar, Chosen) {
        let (sender, receiver) = futures::channel::mpsc::unbounded();
        let picker = drawn::Picker::new(style, value, min, dark, sender);
        let calendar = Calendar {
            #[cfg(target_os = "macos")]
            handle: std::ptr::null_mut(),
            shown: Shown { anchor: anchor_of(field), value, min, dark },
            drawn: Some(Rc::new(RefCell::new(picker))),
        };
        (calendar, receiver)
    }

    /// The field moved, its value changed or the limit or the appearance did (`updatePicker`).
    pub fn update(&mut self, field: Bounds<Pixels>, value: Option<NaiveDateTime>, min: NaiveDateTime, dark: bool) {
        let shown = Shown { anchor: anchor_of(field), value, min, dark };
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        if let Some(picker) = &self.drawn {
            picker.borrow_mut().update(value, min, dark);
            return;
        }
        #[cfg(target_os = "macos")]
        self.update_native();
    }

    #[cfg(target_os = "macos")]
    fn update_native(&self) {
        let Shown { anchor, value, min, dark } = self.shown;
        let [x, y, w, h] = anchor.map(f64::from);
        // SAFETY: the picker made by `open`, not yet closed.
        unsafe {
            mac::waft_date_picker_update(self.handle, x, y, w, h, value.map_or(f64::NAN, wall_ms), wall_ms(min), MAXIMUM_MS, dark)
        };
    }

    /// Account for the native action before the next layout. Otherwise a frame
    /// for the first click can write its date back during the next selection.
    #[cfg(target_os = "macos")]
    pub fn accept_native_choice(&mut self, value: NaiveDateTime) {
        if self.handle.is_null() {
            return; // The drawn calendar owns its selection.
        }
        self.shown.value = Some(value);
        // AppKit can report the lower limit in its action while still showing
        // the previous day when GPUI receives it. Reconcile only that mismatch.
        if self.shown_value() != Some(value) {
            self.update_native();
        }
    }

    /// The date the live picker shows as chosen.
    #[cfg(target_os = "macos")]
    pub fn shown_value(&self) -> Option<NaiveDateTime> {
        // SAFETY: the caller holds the open calendar on the main thread.
        from_wall_ms(unsafe { mac::waft_date_picker_value(self.handle) })
    }
}

/// For tests/calendar_e2e.rs (app/custom_snooze/calendar_e2e.rs).
#[cfg(target_os = "macos")]
impl Calendar {
    /// Queue a click through AppKit and return the name of the view under the point.
    pub fn click(&self, x: f64, y: f64) -> String {
        let mut out = [0 as std::ffi::c_char; 128];
        // SAFETY: the picker made by `open`, not yet closed; on the main thread. `out` is 128
        // bytes and comes back NUL-terminated.
        unsafe {
            mac::waft_date_picker_hit(self.handle, x, y, out.as_mut_ptr(), out.len() as std::ffi::c_ulong);
            let hit = std::ffi::CStr::from_ptr(out.as_ptr()).to_string_lossy().into_owned();
            mac::waft_date_picker_click(self.handle, x, y);
            hit
        }
    }

    /// Both mouseDown and the picker action ran since the most recent queued click.
    #[cfg(feature = "e2e-drivers")]
    pub fn click_completed(&self) -> bool {
        // SAFETY: the picker is open and we are on the main thread.
        unsafe { mac::waft_date_picker_click_completed(self.handle) }
    }

    /// Where `day` of the month the calendar shows is drawn, from its top left; `None` when it
    /// shows another month.
    pub fn day_point(&self, date: chrono::NaiveDate) -> Option<(f64, f64)> {
        use chrono::Datelike;
        let (mut x, mut y) = (0., 0.);
        // SAFETY: as above; the out pointers are this frame's.
        let found = unsafe { mac::waft_date_picker_day_point(self.handle, date.year(), date.month() as i32, date.day() as i32, &mut x, &mut y) };
        found.then_some((x, y))
    }

    /// The calendar's region, first weekday, the app's activation and the window, for a log.
    pub fn describe(&self) -> String {
        let mut out = [0 as std::ffi::c_char; 256];
        // SAFETY: as above; `out` is 256 bytes and comes back NUL-terminated.
        unsafe {
            mac::waft_date_picker_describe(self.handle, out.as_mut_ptr(), out.len() as std::ffi::c_ulong);
            std::ffi::CStr::from_ptr(out.as_ptr()).to_string_lossy().into_owned()
        }
    }

    /// The calendar's window is on screen, over the field's window.
    pub fn on_screen(&self) -> bool {
        // SAFETY: as above.
        unsafe { mac::waft_date_picker_shown(self.handle) }
    }
}

/// The drawn calendar under the field while `visible` (the field has the focus), for the
/// dialog to draw; it is let go once it closed itself (Enter, Escape, 清除, a click elsewhere).
pub fn overlay(calendar: &Rc<RefCell<Option<Calendar>>>, visible: bool, lang: Lang) -> Option<AnyElement> {
    let mut open = calendar.borrow_mut();
    let picker = open.as_ref()?.drawn.clone()?;
    if picker.borrow().closed {
        open.take();
        return None;
    }
    let anchor = open.as_ref()?.shown.anchor;
    visible.then(|| drawn::view(&picker, anchor, lang))
}

/// A key while the drawn calendar is open: it has the keyboard (`true`). AppKit's never takes it.
pub fn key(calendar: &Rc<RefCell<Option<Calendar>>>, key: &str) -> bool {
    let open = calendar.borrow();
    let Some(picker) = open.as_ref().and_then(|c| c.drawn.as_ref()) else { return false };
    picker.borrow_mut().key(key);
    true
}

impl Drop for Calendar {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if !self.handle.is_null() {
            mac::CHOSEN.with(|chosen| *chosen.borrow_mut() = None);
            // SAFETY: the picker made by `open`, closed once.
            unsafe { mac::waft_date_picker_close(self.handle) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn wall_clock_times_go_through_the_picker_unchanged() {
        for v in ["2026-12-14 12:30", "2027-02-28 00:00", "2028-02-29 23:59"] {
            assert_eq!(from_wall_ms(wall_ms(at(v))), Some(at(v)), "{v}");
        }
        // What the picker hands back carries seconds; the field keeps minutes.
        assert_eq!(from_wall_ms(wall_ms(at("2026-12-22 12:30")) + 42_500.), Some(at("2026-12-22 12:30")));
    }
}
