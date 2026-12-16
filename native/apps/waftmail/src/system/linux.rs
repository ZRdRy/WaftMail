//! Linux: the main window hidden and shown as the desktop app's `window.hide()` / `show()`
//! (tao on GTK) do it: withdrawn from the screen and the taskbar (ICCCM 4.1.4: unmapped, and
//! the window manager told with a synthetic UnmapNotify), and mapped again. GPUI has no hide,
//! so this talks to the X server over a connection of its own, by the window's XID. Under
//! Wayland there is no XID; the window is minimized instead and counts as on screen, as
//! before.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, EventMask, UnmapNotifyEvent, UNMAP_NOTIFY_EVENT};
use x11rb::rust_connection::RustConnection;

/// Whether the main window was withdrawn here (GTK's `visible` flag, which the desktop's
/// `is_visible` reads).
static HIDDEN: AtomicBool = AtomicBool::new(false);

fn connection() -> Option<&'static (RustConnection, u32)> {
    static CONNECTION: OnceLock<Option<(RustConnection, u32)>> = OnceLock::new();
    CONNECTION
        .get_or_init(|| {
            let (conn, screen) = x11rb::connect(None).ok()?;
            let root = conn.setup().roots.get(screen)?.root;
            Some((conn, root))
        })
        .as_ref()
}

/// The main window's XID, or 0 under Wayland.
pub fn xid(window: &gpui::Window) -> u32 {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Xcb(handle)) => handle.window.get(),
        Ok(RawWindowHandle::Xlib(handle)) => handle.window as u32,
        _ => 0,
    }
}

/// Withdraws the window. False when it could not be (no XID, no X server).
pub fn hide(xid: u32) -> bool {
    if xid == 0 {
        return false;
    }
    let Some((conn, root)) = connection() else { return false };
    let withdrawn = (|| -> Result<(), Box<dyn std::error::Error>> {
        conn.unmap_window(xid)?;
        let event = UnmapNotifyEvent { response_type: UNMAP_NOTIFY_EVENT, sequence: 0, event: *root, window: xid, from_configure: false };
        conn.send_event(false, *root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event)?;
        conn.flush()?;
        Ok(())
    })();
    match withdrawn {
        Ok(()) => {
            HIDDEN.store(true, Ordering::SeqCst);
            true
        }
        Err(e) => {
            eprintln!("[waftmail-native] could not hide the window: {e}");
            false
        }
    }
}

/// Maps a withdrawn window again (GPUI then brings it forward).
pub fn show(xid: u32) {
    if xid == 0 || !HIDDEN.swap(false, Ordering::SeqCst) {
        return;
    }
    if let Some((conn, _)) = connection() {
        let _ = conn.map_window(xid).and_then(|_| conn.flush());
    }
}

/// Whether the window is out of sight because it was withdrawn here.
pub fn hidden() -> bool {
    HIDDEN.load(Ordering::SeqCst)
}

/// A window built again starts on screen as far as this module knows.
pub fn forget() {
    HIDDEN.store(false, Ordering::SeqCst);
}

/// Whether the window is mapped and seen by the window manager (map state Viewable): a
/// window GPUI opens is mapped whether or not it was asked to show, and is withdrawn only
/// once it is there (`window::opened`).
pub fn viewable(xid: u32) -> bool {
    use x11rb::protocol::xproto::MapState;
    let Some((conn, _)) = connection() else { return false };
    conn.get_window_attributes(xid)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .is_some_and(|attributes| attributes.map_state == MapState::VIEWABLE)
}
