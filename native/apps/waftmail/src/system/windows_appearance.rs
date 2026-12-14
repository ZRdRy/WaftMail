//! The window frame on Windows, as the desktop's src-tauri/src/windows_appearance.rs paints it
//! (`apply`, on every theme change and when the system's theme changes): the title bar in the
//! window's own surface colour (DWMWA_CAPTION_COLOR), its title in the palette's text colour
//! (DWMWA_TEXT_COLOR), the one-pixel frame in the palette's frame colour
//! (DWMWA_BORDER_COLOR), from src/lib/windowsPalette.json; and the title bar's buttons dark or
//! light with the theme (`set_theme`, DWMWA_USE_IMMERSIVE_DARK_MODE). DWM before Windows 11
//! keeps its own caption colours and ignores the calls, as for the desktop. The client area
//! is the surface colour already (theme.rs `for_platform`).
//!
//! Elsewhere `apply` does nothing.
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

/// One theme's window colours (windowsPalette.json).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowColors {
    pub surface: [u8; 3],
    pub text: [u8; 3],
    pub frame: [u8; 3],
}

pub const LIGHT: WindowColors = WindowColors { surface: [248, 249, 251], text: [24, 24, 28], frame: [222, 225, 232] };
pub const DARK: WindowColors = WindowColors { surface: [23, 24, 28], text: [236, 238, 242], frame: [52, 54, 63] };

/// A COLORREF (0x00BBGGRR).
pub const fn colorref([red, green, blue]: [u8; 3]) -> u32 {
    (red as u32) | ((green as u32) << 8) | ((blue as u32) << 16)
}

/// The attributes set for a theme, in the desktop's order, then the dark title bar's switch:
/// (attribute, value).
pub fn attributes(dark: bool) -> [(u32, u32); 4] {
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;
    let colors = if dark { DARK } else { LIGHT };
    [
        (DWMWA_CAPTION_COLOR, colorref(colors.surface)),
        (DWMWA_TEXT_COLOR, colorref(colors.text)),
        (DWMWA_BORDER_COLOR, colorref(colors.frame)),
        (DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32),
    ]
}

#[cfg(target_os = "windows")]
mod dwm {
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        pub fn DwmSetWindowAttribute(hwnd: isize, attribute: u32, value: *const core::ffi::c_void, size: u32) -> i32;
    }

    thread_local! {
        /// The theme each window's frame was last painted for.
        pub static PAINTED: std::cell::RefCell<std::collections::HashMap<isize, bool>> = Default::default();
    }
}

/// Paints `window`'s frame for the theme it shows, when that changed (called as the window
/// draws).
#[allow(unused_variables)]
pub fn apply(window: &gpui::Window, dark: bool) {
    #[cfg(target_os = "windows")]
    {
        let hwnd = super::window::native_hwnd(window);
        if hwnd == 0 || dwm::PAINTED.with(|p| p.borrow().get(&hwnd) == Some(&dark)) {
            return;
        }
        for (attribute, value) in attributes(dark) {
            // SAFETY: the window's own HWND and a 4-byte value that outlives the call; an
            // older DWM answers with an error and keeps its colours.
            unsafe {
                dwm::DwmSetWindowAttribute(hwnd, attribute, (&value as *const u32).cast(), std::mem::size_of::<u32>() as u32);
            }
        }
        dwm::PAINTED.with(|p| p.borrow_mut().insert(hwnd, dark));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_is_the_desktops() {
        let json: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../src/lib/windowsPalette.json")).expect("the desktop's palette");
        for (name, colors) in [("light", LIGHT), ("dark", DARK)] {
            let read = |key: &str| -> [u8; 3] {
                let v: Vec<u8> = serde_json::from_value(json[name][key].clone()).expect("three channels");
                [v[0], v[1], v[2]]
            };
            assert_eq!(colors, WindowColors { surface: read("surface"), text: read("text"), frame: read("frame") }, "{name}");
        }
    }

    #[test]
    fn colours_go_to_dwm_as_colorrefs() {
        assert_eq!(colorref([0x12, 0x34, 0x56]), 0x0056_3412);
        assert_eq!(attributes(false), [(35, 0x00fb_f9f8), (36, 0x001c_1818), (34, 0x00e8_e1de), (20, 0)]);
        assert_eq!(attributes(true), [(35, 0x001c_1817), (36, 0x00f2_eeec), (34, 0x003f_3634), (20, 1)]);
    }
}
