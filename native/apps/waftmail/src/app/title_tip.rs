//! React's `title` attributes as the WebView shows them: the system's own tool tip. On macOS
//! the window's view gets an AppKit tool tip rectangle for each one drawn
//! (`-[NSView addToolTipRect:owner:userData:]`, the string itself as the owner, whose
//! `description` AppKit shows), so the delay, the look and the place below the pointer are
//! AppKit's, as WKWebView's are. On Windows and Linux the app's drawn tooltip stands in
//! (compose/tooltip.rs); the headless test platform has no view, so no tool tip, as a page
//! screenshot shows none.
//!
//! An element with a `title` gets [`title`]; the window's root ends with [`apply`], which hands
//! the frame's rectangles to the view when they changed.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{canvas, prelude::*, AnyElement, Bounds, Div, Pixels, SharedString, Stateful};

use crate::theme::Theme;

/// A `title` and where its element was drawn, in window coordinates.
type Tip = (Bounds<Pixels>, SharedString);

thread_local! {
    /// The titles drawn so far this frame, by window view.
    static DRAWN: RefCell<HashMap<usize, Vec<Tip>>> = RefCell::new(HashMap::new());
    /// The titles each view has now, and the strings it was given for them (AppKit doesn't
    /// retain a tool tip's owner, so they live until the next change).
    static APPLIED: RefCell<HashMap<usize, (Vec<Tip>, Vec<appkit::Owner>)>> = RefCell::new(HashMap::new());
}

/// `title={text}` on `el`: the system's tool tip over it where there is one, else the app's.
pub(crate) fn title(el: Stateful<Div>, text: SharedString, t: &'static Theme) -> Stateful<Div> {
    if cfg!(target_os = "macos") {
        el.child(
            canvas(
                move |bounds, window, _| {
                    // Only the part shown (a row half scrolled out of its list).
                    let shown = bounds.intersect(&window.content_mask().bounds);
                    if let Some(view) = appkit::view(window).filter(|_| shown.size.width > gpui::px(0.) && shown.size.height > gpui::px(0.)) {
                        DRAWN.with(|d| d.borrow_mut().entry(view as usize).or_default().push((shown, text.clone())));
                    }
                },
                |_, _, _, _| {},
            )
                .absolute()
                .size_full(),
        )
    } else {
        el.tooltip(crate::compose::tooltip::tip(text, t, t.dark)).tooltip_show_delay(crate::compose::tooltip::DELAY)
    }
}

/// The last child of a window's root: the titles drawn in it this frame to its view (and none
/// left from views no longer drawn, such as the list under 逐封处理). Every window that draws a
/// [`title`] ends with one.
pub(crate) fn apply() -> AnyElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            let Some(view) = appkit::view(window) else { return };
            let drawn = DRAWN.with(|d| d.borrow_mut().remove(&(view as usize))).unwrap_or_default();
            APPLIED.with(|applied| {
                let mut applied = applied.borrow_mut();
                let applied = applied.entry(view as usize).or_default();
                if applied.0 == drawn {
                    return;
                }
                // AppKit's coordinates run up from the bottom unless the view says otherwise.
                // SAFETY: as below.
                let height = if unsafe { appkit::is_flipped(view) } { None } else { Some(f64::from(f32::from(window.viewport_size().height))) };
                let owners: Vec<_> = drawn.iter().map(|(_, text)| appkit::owner(text)).collect();
                // SAFETY: `view` is the window's live NSView, used on the main thread; each owner
                // is kept alive in APPLIED until the rectangles are replaced.
                unsafe {
                    appkit::remove_all(view);
                    for ((bounds, _), owner) in drawn.iter().zip(&owners) {
                        appkit::add(view, flipped(*bounds, height), owner);
                    }
                }
                *applied = (drawn, owners);
            });
        },
    )
    .absolute()
    .size_0()
    .into_any_element()
}

/// The titles the window's view has now (for the window tests).
#[cfg(feature = "e2e-drivers")]
pub(crate) fn applied(window: &gpui::Window) -> Vec<(Bounds<Pixels>, SharedString)> {
    let view = appkit::view(window).map_or(0, |v| v as usize);
    APPLIED.with(|a| a.borrow().get(&view).map(|a| a.0.clone()).unwrap_or_default())
}

/// `bounds` (top-left origin, as GPUI lays out) in the view's own coordinates: the same in a
/// flipped view, else measured up from the bottom of a view `view_height` tall.
fn flipped(bounds: Bounds<Pixels>, view_height: Option<f64>) -> [f64; 4] {
    let (x, y) = (f64::from(f32::from(bounds.origin.x)), f64::from(f32::from(bounds.origin.y)));
    let (w, h) = (f64::from(f32::from(bounds.size.width)), f64::from(f32::from(bounds.size.height)));
    [x, view_height.map_or(y, |height| height - y - h), w, h]
}

#[cfg(target_os = "macos")]
mod appkit {
    use std::ffi::{c_char, c_void};

    use core_foundation::base::TCFType;

    /// A tool tip's owner: its text, an NSString (toll-free bridged).
    pub type Owner = core_foundation::string::CFString;

    pub fn owner(text: &str) -> Owner {
        core_foundation::string::CFString::new(text)
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    #[link(name = "objc", kind = "dylib")]
    unsafe extern "C" {
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    /// The window's NSView, when GPUI draws it in AppKit.
    pub fn view(window: &gpui::Window) -> Option<*mut c_void> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            Ok(RawWindowHandle::AppKit(handle)) => Some(handle.ns_view.as_ptr()),
            _ => None,
        }
    }

    /// `[view isFlipped]`.
    pub unsafe fn is_flipped(view: *mut c_void) -> bool {
        let send: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i8 = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { send(view, sel_registerName(c"isFlipped".as_ptr())) != 0 }
    }

    /// `[view removeAllToolTips]`.
    pub unsafe fn remove_all(view: *mut c_void) {
        let send: unsafe extern "C" fn(*mut c_void, *mut c_void) = unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        unsafe { send(view, sel_registerName(c"removeAllToolTips".as_ptr())) };
    }

    /// `[view addToolTipRect:rect owner:text userData:NULL]` (`rect` as x, y, width, height).
    pub unsafe fn add(view: *mut c_void, rect: [f64; 4], text: &Owner) {
        let send: unsafe extern "C" fn(*mut c_void, *mut c_void, NSRect, *const c_void, *mut c_void) -> isize =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        let rect = NSRect { x: rect[0], y: rect[1], w: rect[2], h: rect[3] };
        let owner = text.as_concrete_TypeRef() as *const c_void;
        unsafe { send(view, sel_registerName(c"addToolTipRect:owner:userData:".as_ptr()), rect, owner, std::ptr::null_mut()) };
    }
}

#[cfg(not(target_os = "macos"))]
mod appkit {
    use std::ffi::c_void;

    pub type Owner = ();

    pub fn owner(_: &str) -> Owner {}
    pub fn view(_: &gpui::Window) -> Option<*mut c_void> {
        None
    }
    pub unsafe fn is_flipped(_: *mut c_void) -> bool {
        false
    }
    pub unsafe fn remove_all(_: *mut c_void) {}
    pub unsafe fn add(_: *mut c_void, _: [f64; 4], _: &Owner) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    #[test]
    fn a_title_is_placed_in_the_views_upward_coordinates() {
        // A 28px avatar 52px from the top of an 820px window: 740px up from the bottom.
        let b = Bounds::new(point(px(250.), px(52.)), size(px(28.), px(28.)));
        assert_eq!(flipped(b, Some(820.)), [250., 740., 28., 28.]);
        // In a flipped view, as laid out.
        assert_eq!(flipped(b, None), [250., 52., 28., 28.]);
    }
}
