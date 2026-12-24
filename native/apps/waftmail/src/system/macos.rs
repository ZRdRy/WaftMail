//! The AppKit functions src/system calls: the desktop's (notch.m, item.m, permission.m) and
//! this client's few additions (macos/notch.m, macos/shell.m). All run on the main thread,
//! which is GPUI's.

use std::ffi::{c_char, c_void, CStr, CString};

unsafe extern "C" {
    // src-tauri/src/sign_in_notch/notch.m
    fn waft_notch_show(
        sender: *const c_char,
        caption: *const c_char,
        value: *const c_char,
        payload: *const c_char,
        action: *const c_char,
        done: *const c_char,
        opens_link: bool,
    );
    // macos/notch.m
    fn waft_native_notch_on_copied(told: extern "C" fn());
    fn waft_native_notch_measure(
        screen_w: f64,
        screen_h: f64,
        notch_w: f64,
        notch_h: f64,
        menu_bar: f64,
        sender: *const c_char,
        caption: *const c_char,
        value: *const c_char,
        payload: *const c_char,
        action: *const c_char,
        done: *const c_char,
        opens_link: bool,
        geometry: *mut f64,
    );
    fn waft_native_notch_pin(
        notch_w: f64,
        notch_h: f64,
        sender: *const c_char,
        caption: *const c_char,
        value: *const c_char,
        payload: *const c_char,
        action: *const c_char,
        done: *const c_char,
        opens_link: bool,
    ) -> std::ffi::c_long;
    fn waft_native_notch_unpin();
    fn waft_native_notch_showing() -> bool;

    // src-tauri/src/menu_bar/item.m
    fn waft_menu_bar_item_in_view(item: *const c_void) -> bool;
    fn waft_menu_bar_watch(item: *const c_void);
    fn waft_menu_bar_unwatch();
    fn waft_menu_bar_bubble(item: *const c_void, title: *const c_char, detail: *const c_char);

    // macos/shell.m
    fn waft_native_item_frame(item: *const c_void, out: *mut f64);
    fn waft_native_sidebar_material(view: *mut c_void, follow_system: bool, dark: bool) -> bool;
    fn waft_native_window_hide(view: *mut c_void);
    fn waft_native_window_show(view: *mut c_void);
    fn waft_native_window_visible(view: *mut c_void) -> bool;
    fn waft_native_window_minimized(view: *mut c_void) -> bool;
    fn waft_native_window_fullscreen(view: *mut c_void) -> bool;
    fn waft_native_window_leave_fullscreen(view: *mut c_void);
    fn waft_native_window_number(view: *mut c_void) -> std::ffi::c_long;
    fn waft_native_dock_badge(label: *const c_char);
    fn waft_native_dock_badge_label() -> *mut c_char;
    fn waft_native_badge_state(context: *mut c_void, complete: extern "C" fn(*mut c_void, i32));
    fn waft_native_use_icon(png: *const u8, length: usize);
    fn waft_native_dress_main_menu(name: *const c_char, version: *const c_char);
    fn waft_native_describe_main_menu() -> *mut c_char;
    fn waft_native_notifications_listen(on_click: extern "C" fn(*const c_char)) -> bool;
    fn waft_native_deliver_notification(
        title: *const c_char,
        body: *const c_char,
        thread: *const c_char,
        complete: extern "C" fn(*mut c_void, *const c_char),
        context: *mut c_void,
    );
    fn waft_native_bundle_identifier() -> *mut c_char;
    // src-tauri/src/mail_notifications/permission.m
    fn waft_notification_permission(request: i32, context: *mut c_void, complete: extern "C" fn(*mut c_void, i32));

    fn waft_native_edit_menu_state() -> *mut c_char;
    fn waft_native_menu_choose(menu: *mut c_void, title: *const c_char) -> bool;
    fn waft_native_frontmost_app() -> *mut c_char;
    // macos/notch.m, for tests
    fn waft_native_notch_click() -> bool;
    fn waft_native_notch_hover(inside: bool);
    #[cfg(feature = "e2e-drivers")]
    fn waft_native_notch_hovered() -> bool;
    fn waft_native_notch_button_word() -> *mut c_char;
    fn waft_native_capture_opened_links(capture: bool);
    fn waft_native_opened_links() -> *mut c_char;
    fn waft_native_clipboard_save();
    fn waft_native_clipboard_restore();
    fn waft_native_clipboard_text() -> *mut c_char;

    fn free(pointer: *mut c_void);
}

fn c(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

/// A string the bridge `strdup`ed, freed once read.
fn take(pointer: *mut c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
    unsafe { free(pointer.cast()) };
    text
}

// ---- The sign-in notch ----------------------------------------------------------------

/// The letter whose code the panel shows, until it is copied.
static SHOWN_CODE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

extern "C" fn code_copied() {
    let message = SHOWN_CODE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(message) = message {
        super::send(super::SystemEvent::SignInCodeCopied(message));
    }
}

pub fn notch_show(n: &waftmail_core::system::SignInNotch) {
    let [sender, caption, value, payload, action, done] =
        [&n.sender, &n.caption, &n.value, &n.payload, &n.action, &n.done].map(|s| c(s));
    *SHOWN_CODE.lock().unwrap_or_else(|e| e.into_inner()) =
        (!n.opens_link && !n.message_id.is_empty()).then(|| n.message_id.clone());
    unsafe {
        waft_native_notch_on_copied(code_copied);
        waft_notch_show(
            sender.as_ptr(),
            caption.as_ptr(),
            value.as_ptr(),
            payload.as_ptr(),
            action.as_ptr(),
            done.as_ptr(),
            n.opens_link,
        )
    }
}

pub fn notch_showing() -> bool {
    unsafe { waft_native_notch_showing() }
}

/// Where the notch's pieces fall, from [`notch_measure`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NotchGeometry {
    /// The panel in screen points: x, y (bottom-left origin), width, height.
    pub panel: [f64; 4],
    /// The Copy / Open button in panel points.
    pub button: [f64; 4],
    /// The open shape's bounding box.
    pub shape: [f64; 2],
}

/// The desktop's panel as built for a screen of `screen` points with a camera housing of
/// `notch` (`(0, 0)`: none) and a menu bar `menu_bar` high; nothing is shown.
pub fn notch_measure(screen: (f64, f64), notch: (f64, f64), menu_bar: f64, n: &waftmail_core::system::SignInNotch) -> NotchGeometry {
    let [sender, caption, value, payload, action, done] =
        [&n.sender, &n.caption, &n.value, &n.payload, &n.action, &n.done].map(|s| c(s));
    let mut g = [0f64; 10];
    unsafe {
        waft_native_notch_measure(
            screen.0,
            screen.1,
            notch.0,
            notch.1,
            menu_bar,
            sender.as_ptr(),
            caption.as_ptr(),
            value.as_ptr(),
            payload.as_ptr(),
            action.as_ptr(),
            done.as_ptr(),
            n.opens_link,
            g.as_mut_ptr(),
        )
    };
    NotchGeometry { panel: [g[0], g[1], g[2], g[3]], button: [g[4], g[5], g[6], g[7]], shape: [g[8], g[9]] }
}

/// The open panel on this screen as it would be under a camera housing of `notch`, settled,
/// for a screenshot; returns its window number.
pub fn notch_pin(notch: (f64, f64), n: &waftmail_core::system::SignInNotch) -> i64 {
    let [sender, caption, value, payload, action, done] =
        [&n.sender, &n.caption, &n.value, &n.payload, &n.action, &n.done].map(|s| c(s));
    unsafe {
        waft_native_notch_pin(
            notch.0,
            notch.1,
            sender.as_ptr(),
            caption.as_ptr(),
            value.as_ptr(),
            payload.as_ptr(),
            action.as_ptr(),
            done.as_ptr(),
            n.opens_link,
        ) as i64
    }
}

pub fn notch_unpin() {
    unsafe { waft_native_notch_unpin() }
}

// ---- The menu bar item ----------------------------------------------------------------

/// `item` is the `NSStatusItem` (tray-icon's `ns_status_item`).
pub fn item_in_view(item: *const c_void) -> bool {
    unsafe { waft_menu_bar_item_in_view(item) }
}

pub fn item_watch(item: *const c_void) {
    unsafe { waft_menu_bar_watch(item) }
}

pub fn item_unwatch() {
    unsafe { waft_menu_bar_unwatch() }
}

/// The item's frame in points from the main screen's top left: x, y, width, height.
pub fn item_frame(item: *const c_void) -> [f64; 4] {
    let mut out = [0.; 4];
    unsafe { waft_native_item_frame(item, out.as_mut_ptr()) };
    out
}

pub fn item_bubble(item: *const c_void, title: &str, detail: &str) {
    let (title, detail) = (c(title), c(detail));
    unsafe { waft_menu_bar_bubble(item, title.as_ptr(), detail.as_ptr()) }
}

/// item.m calls this when the item moves, changes size or changes screen (the desktop's
/// `waft_menu_bar_item_moved` in menu_bar.rs).
#[unsafe(no_mangle)]
extern "C" fn waft_menu_bar_item_moved() {
    super::shell::item_moved();
}

// ---- Windows and the Dock ---------------------------------------------------------------

pub fn sidebar_material(window: &gpui::Window, theme: crate::app::ThemeChoice) -> bool {
    use crate::app::ThemeChoice;
    let view = super::window::native_view(window) as *mut c_void;
    // The main window owns the view for this synchronous call on the AppKit thread.
    unsafe { waft_native_sidebar_material(view, theme == ThemeChoice::System, theme == ThemeChoice::Dark) }
}

pub fn window_hide(view: *mut c_void) {
    unsafe { waft_native_window_hide(view) }
}

pub fn window_show(view: *mut c_void) {
    unsafe { waft_native_window_show(view) }
}

pub fn window_visible(view: *mut c_void) -> bool {
    unsafe { waft_native_window_visible(view) }
}

pub fn window_minimized(view: *mut c_void) -> bool {
    unsafe { waft_native_window_minimized(view) }
}

pub fn window_fullscreen(view: *mut c_void) -> bool {
    unsafe { waft_native_window_fullscreen(view) }
}

pub fn window_leave_fullscreen(view: *mut c_void) {
    unsafe { waft_native_window_leave_fullscreen(view) }
}

/// The window server's number for the window, for `screencapture -l`.
pub fn window_number(view: *mut c_void) -> i64 {
    unsafe { waft_native_window_number(view) as i64 }
}

pub fn dock_badge(label: Option<&str>) {
    let label = label.map(c);
    unsafe { waft_native_dock_badge(label.as_ref().map_or(std::ptr::null(), |l| l.as_ptr())) }
}

pub fn dock_badge_label() -> String {
    take(unsafe { waft_native_dock_badge_label() })
}

pub fn use_icon(png: &[u8]) {
    unsafe { waft_native_use_icon(png.as_ptr(), png.len()) }
}

pub fn dress_main_menu(name: &str, version: &str) {
    let (name, version) = (c(name), c(version));
    unsafe { waft_native_dress_main_menu(name.as_ptr(), version.as_ptr()) }
}

pub fn describe_main_menu() -> String {
    take(unsafe { waft_native_describe_main_menu() })
}

// ---- Notifications ------------------------------------------------------------------------

pub fn notifications_listen(on_click: extern "C" fn(*const c_char)) -> bool {
    unsafe { waft_native_notifications_listen(on_click) }
}

pub fn bundle_identifier() -> String {
    take(unsafe { waft_native_bundle_identifier() })
}

type Done = Box<dyn FnOnce(Result<(), String>) + Send>;

extern "C" fn delivered(context: *mut c_void, error: *const c_char) {
    let done = unsafe { Box::from_raw(context.cast::<Done>()) };
    let result = if error.is_null() { Ok(()) } else { Err(unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned()) };
    done(result);
}

/// Hands the notification to the notification centre; `done` runs on whichever thread it
/// answers on.
pub fn deliver(title: &str, body: &str, thread: Option<&str>, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    let (title, body, thread) = (c(title), c(body), c(thread.unwrap_or("")));
    let context = Box::into_raw(Box::new(Box::new(done) as Done));
    unsafe { waft_native_deliver_notification(title.as_ptr(), body.as_ptr(), thread.as_ptr(), delivered, context.cast()) }
}

type Answer = Box<dyn FnOnce(i32) + Send>;

extern "C" fn answered(context: *mut c_void, state: i32) {
    let done = unsafe { Box::from_raw(context.cast::<Answer>()) };
    done(state);
}

/// permission.m's `waft_notification_permission`: the state as its `WaftPermission` value
/// (0 unknown, 1 not determined, 2 denied, 3 allowed, 4 quiet, 5 no banners, 6 no sound).
/// With `request`, macOS is asked first (a prompt the first time).
pub fn notification_permission(request: bool, done: impl FnOnce(i32) + Send + 'static) {
    let context = Box::into_raw(Box::new(Box::new(done) as Answer));
    unsafe { waft_notification_permission(request as i32, context.cast(), answered) }
}

/// Whether macOS shows the Dock icon's count (shell.m's `waft_native_badge_state`: 0 can't be
/// read, 1 not asked, 2 turned off, 3 shown).
pub fn badge_state(done: impl FnOnce(i32) + Send + 'static) {
    let context = Box::into_raw(Box::new(Box::new(done) as Answer));
    unsafe { waft_native_badge_state(context.cast(), answered) }
}

// ---- For tests (tests/system_e2e.rs, through demo.rs) ----------------------------------

/// The Edit menu's items and whether AppKit enables each now ("Undo=0 … Select All=1").
/// Call outside any GPUI update: AppKit validates through GPUI, which takes the app.
pub fn edit_menu_state() -> String {
    take(unsafe { waft_native_edit_menu_state() })
}

/// Chooses the item titled `title` in a muda menu, as a click does.
pub fn menu_choose(menu: *mut c_void, title: &str) -> bool {
    let title = c(title);
    unsafe { waft_native_menu_choose(menu, title.as_ptr()) }
}

/// The app in front, "Name (bundle id)".
pub fn frontmost_app() -> String {
    take(unsafe { waft_native_frontmost_app() })
}

/// Clicks the live notch panel's button; false with no panel open.
pub fn notch_click() -> bool {
    unsafe { waft_native_notch_click() }
}

/// The pointer onto the live notch panel (`inside`) or off it.
pub fn notch_hover(inside: bool) {
    unsafe { waft_native_notch_hover(inside) }
}

#[cfg(feature = "e2e-drivers")]
pub fn notch_hovered() -> bool {
    unsafe { waft_native_notch_hovered() }
}

/// The word on the live notch panel's button.
pub fn notch_button_word() -> String {
    take(unsafe { waft_native_notch_button_word() })
}

/// While on, links the notch would open are recorded instead ([`opened_links`]).
pub fn capture_opened_links(capture: bool) {
    unsafe { waft_native_capture_opened_links(capture) }
}

pub fn opened_links() -> String {
    take(unsafe { waft_native_opened_links() })
}

/// Keeps the clipboard as it is, for [`clipboard_restore`] after a test has copied.
pub fn clipboard_save() {
    unsafe { waft_native_clipboard_save() }
}

pub fn clipboard_restore() {
    unsafe { waft_native_clipboard_restore() }
}

/// The clipboard's text, with " (concealed)" when clipboard managers are told to skip it.
pub fn clipboard_text() -> String {
    take(unsafe { waft_native_clipboard_text() })
}
