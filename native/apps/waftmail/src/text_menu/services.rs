//! The Services submenu AppKit adds to a text field's menu on the Mac, as it adds it to
//! WKWebView's (text_menu_services.m): the services that take text get the selection, and
//! what one gives back (Make Upper Case and the like) takes the selection's place.
use std::ffi::{c_char, c_void, CStr, CString};

unsafe extern "C" {
    fn waft_text_menu_services_offer(view: *mut c_void, text: *const c_char, editable: bool, tag: i32, returned: extern "C" fn(i32));
    fn waft_text_menu_services_returned() -> *mut c_char;
    fn waft_text_menu_free(text: *mut c_char);
}

/// The tag a service's returned text comes back with through the menu's choice (above the
/// guesses' tags, `GUESS_TAG` and on).
pub const RETURNED_TAG: i32 = 9000;

/// Before the menu opens in `view`: what it offers the services. A password offers nothing,
/// as WebKit's doesn't.
pub fn offer(view: *mut c_void, selection: &str, kind: super::FieldKind, returned: extern "C" fn(i32)) {
    let text = if kind == super::FieldKind::Password { String::new() } else { selection.replace('\0', "") };
    let text = CString::new(text).unwrap_or_default();
    // SAFETY: the window's own NSView on the main thread; the string outlives the call.
    unsafe { waft_text_menu_services_offer(view, text.as_ptr(), !matches!(kind, super::FieldKind::Password | super::FieldKind::ReadOnly), RETURNED_TAG, returned) };
}

/// The text the service gave back, once.
pub fn returned() -> Option<String> {
    // SAFETY: no arguments; the result is ours to free once.
    let text = unsafe { waft_text_menu_services_returned() };
    if text.is_null() {
        return None;
    }
    let out = unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned();
    unsafe { waft_text_menu_free(text) };
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_returned_service_text_is_no_item_or_guess() {
        assert_eq!(super::super::Command::from_tag(RETURNED_TAG), None);
        // The spelling checker's guesses are a handful past GUESS_TAG.
        assert!(RETURNED_TAG > super::super::GUESS_TAG + 1000);
    }
}
