//! Waft's mail code for the iPhone app: the desktop's own Rust (`native/crates/waftmail-core`)
//! behind three C functions, declared in include/waft_core.h. Swift calls a method by name with
//! JSON parameters and gets one JSON answer; what the mail code reports on its own arrives as
//! events. See README.md for the calling rules.

use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};

mod bridge;
#[cfg(feature = "demo")]
mod demo;
mod events;
mod head_style;
mod mail_html;
mod methods;
mod params;
mod perf;

// The mail sanitizer, compiled from the native client's own source. That crate as a whole also
// holds a layout engine, which a phone with a web view has no use for.
#[path = "../../../../native/crates/mail-html/src"]
#[allow(dead_code)]
mod native {
    pub mod sanitize;
}

pub use bridge::Listener;
pub use methods::names as method_names;

/// What a listener call carries (`WAFT_RESULT` … in the header).
pub const RESULT: i32 = 0;
pub const ERROR: i32 = 1;
pub const PARTIAL: i32 = 2;
pub const EVENT: i32 = 3;

/// Opens the mailbox and starts the mail code. Returns null, or why it could not be opened as
/// JSON (`{"stage", "detail"}`), to be released with [`waft_free`].
///
/// # Safety
/// `options_json` is a NUL-terminated string or null.
#[no_mangle]
pub unsafe extern "C" fn waft_start(options_json: *const c_char, listener: Option<Listener>) -> *mut c_char {
    let options = if options_json.is_null() { &[][..] } else { CStr::from_ptr(options_json).to_bytes() };
    let started = catch_unwind(AssertUnwindSafe(|| bridge::start(options, listener)))
        .unwrap_or_else(|panic| Err(bridge::issue("start", panic_text(&*panic))));
    match started {
        Ok(()) => std::ptr::null_mut(),
        Err(issue) => CString::new(issue.to_string()).unwrap_or_default().into_raw(),
    }
}

/// Runs `method` with a JSON object of parameters (or none) on the mail code's threads. The
/// listener gets its answer under `call_id`.
///
/// # Safety
/// `method` is a NUL-terminated string; `params` points to `length` readable bytes or is null.
#[no_mangle]
pub unsafe extern "C" fn waft_call(call_id: u64, method: *const c_char, params: *const u8, length: usize) {
    let method = if method.is_null() { String::new() } else { CStr::from_ptr(method).to_string_lossy().into_owned() };
    let params = if params.is_null() { Vec::new() } else { std::slice::from_raw_parts(params, length).to_vec() };
    let _ = catch_unwind(AssertUnwindSafe(|| bridge::call(call_id, method, params)));
}

/// Releases what [`waft_start`] returned.
///
/// # Safety
/// `text` came from [`waft_start`] and is not used again.
#[no_mangle]
pub unsafe extern "C" fn waft_free(text: *mut c_char) {
    if !text.is_null() {
        drop(CString::from_raw(text));
    }
}

fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    let text = panic.downcast_ref::<&str>().map(|text| (*text).to_owned());
    text.or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panic".into())
}
