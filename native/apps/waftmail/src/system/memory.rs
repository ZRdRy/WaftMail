//! Memory given back while the app runs in the background. The desktop app's page goes when
//! its hidden main window has been away for 120 s (main_window.rs), and the WebView's memory
//! with it. Here the window is closed then too (release.rs); what it leaves in the app's own
//! caches, and the allocator's free pages, are given back by [`after_release`].

use gpui::App;

/// Allocations of each kind given back, for the tests.
static RELIEFS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The main window was let go: the caches that outlive it are dropped, and once the
/// database is trimmed, the free memory goes back to the system. Assets and glyph caches stay
/// while a compose window is open, which still draws with them.
pub fn after_release(cx: &mut App) {
    // The reader's darkened bodies (`clearDarkHtmlCache`, which the reloaded page starts
    // without).
    waftmail_mail_html::dark::clear_dark_html_cache();
    let no_window = cx.windows().is_empty();
    if no_window {
        cx.forget_loaded_assets();
        cx.text_system().forget_layout_caches();
    }
    eprintln!("[waftmail-native] caches given back after the release (images and glyphs too: {no_window})");
    let core = cx.try_global::<super::System>().and_then(|s| s.core.clone());
    cx.background_executor()
        .spawn(async move {
            if let Some(core) = core {
                core.trim_memory();
            }
            give_back_free_pages();
        })
        .detach();
}

/// How many times free memory was given back.
pub fn reliefs() -> u64 {
    RELIEFS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Hands the allocator's free pages back to the system: what was freed stays counted against
/// the app until then (macOS `malloc_zone_pressure_relief`, glibc `malloc_trim`, Windows
/// `HeapCompact`). Thread safe; a few milliseconds.
pub fn give_back_free_pages() {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // Every zone, as much as it can.
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        unsafe { malloc_trim(0) };
    }
    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetProcessHeap() -> *mut std::ffi::c_void;
            fn HeapCompact(heap: *mut std::ffi::c_void, flags: u32) -> usize;
        }
        unsafe { HeapCompact(GetProcessHeap(), 0) };
    }
    RELIEFS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_pages_go_back_and_the_heap_still_works() {
        let before = reliefs();
        let blocks: Vec<Vec<u8>> = (0..256).map(|i| vec![i as u8; 64 * 1024]).collect();
        drop(blocks);
        give_back_free_pages();
        assert_eq!(reliefs(), before + 1);
        let again: Vec<u8> = vec![7; 1 << 20];
        assert_eq!(again.iter().map(|&b| b as usize).sum::<usize>(), 7 << 20);
    }
}
