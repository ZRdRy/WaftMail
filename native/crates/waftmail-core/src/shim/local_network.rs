//! `src-tauri/src/local_network.rs`, taken whole by build.rs with its tests: whether a WebDAV
//! address is a device at home or in the office (or this computer), and, on iOS and on macOS 15
//! and later, asking for local network access through the Network framework when a connection the
//! person started from settings fails on its way to such a device (`local_network/probe.m`,
//! compiled by build.rs). While it waits for the answer it emits
//! `waftmail://local-network-waiting`.
//!
//! Left out: the command `open_local_network_settings`. It hands
//! [`PRIVACY_SETTINGS`] to `tauri_plugin_opener`, whose stand-in here only opens web and
//! mail links; the native client opens it itself (see `crate::webdav`).

shared!("local_network.rs");

/// The page `open_local_network_settings` opens: Privacy & Security, where the Local Network
/// list is (the desktop's URL, as written in that command).
pub(crate) const PRIVACY_SETTINGS: &str = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension";

/// `waftmail://local-network-waiting` (the module's `WAITING_EVENT`, macOS and iOS): `true`
/// while Waft waits for the person to answer the system's prompt, then `false`.
pub(crate) const LOCAL_NETWORK_WAITING_EVENT: &str = "waftmail://local-network-waiting";
#[cfg(any(target_os = "macos", target_os = "ios"))]
const _: () = assert!(const_eq(WAITING_EVENT, LOCAL_NETWORK_WAITING_EVENT));

#[cfg(any(target_os = "macos", target_os = "ios"))]
const fn const_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}
