//! What the desktop app shows outside its window, compiled in place from `src-tauri/src`
//! (`build.rs` takes the items; their tests come along): the tray menu's words, tooltip and
//! unread mark (`tray.rs`), the macOS menu bar item's count, menu and bubble words
//! (`menu_bar.rs`), and the autostart entries (`autostart.rs`). The windows, icons and system
//! calls around them are the native app's (`apps/waftmail/src/system`), reached through
//! [`crate::system`].

/// `src-tauri/src/tray.rs`: "Open Waft" / "Quit Waft", the tooltip, and the red dot drawn on
/// the tray icon while the inbox has unread mail (Windows and Linux; on macOS only in tests,
/// as in the app).
pub(crate) mod tray {
    shared!("tray.rs");

    /// What the desktop's tray code reaches as `tauri::image::Image`: an RGBA picture.
    pub(crate) mod tauri {
        pub(crate) mod image {
            use std::borrow::Cow;

            #[derive(Clone, Debug, PartialEq, Eq)]
            pub(crate) struct Image<'a> {
                rgba: Cow<'a, [u8]>,
                width: u32,
                height: u32,
            }

            impl Image<'_> {
                pub(crate) fn new_owned(rgba: Vec<u8>, width: u32, height: u32) -> Image<'static> {
                    Image { rgba: Cow::Owned(rgba), width, height }
                }

                pub(crate) fn new(rgba: &[u8], width: u32, height: u32) -> Image<'_> {
                    Image { rgba: Cow::Borrowed(rgba), width, height }
                }

                pub(crate) fn rgba(&self) -> &[u8] {
                    &self.rgba
                }

                pub(crate) fn width(&self) -> u32 {
                    self.width
                }

                pub(crate) fn height(&self) -> u32 {
                    self.height
                }

                pub(crate) fn into_rgba(self) -> Vec<u8> {
                    self.rgba.into_owned()
                }
            }
        }
    }
}

/// `src-tauri/src/menu_bar.rs`: the count beside the glyph, the menu's lines and the
/// one-time bubble, in the interface language.
pub(crate) mod menu_bar {
    shared!("menu_bar.rs");
}

/// `src-tauri/src/autostart.rs`: the `--minimized` flag and the login entries the app writes
/// (a LaunchAgent on macOS, an XDG autostart file on Linux, a `Run` value on Windows).
pub(crate) mod autostart {
    use std::ffi::OsStr;
    #[cfg(not(target_os = "windows"))]
    use std::io::ErrorKind;
    use std::path::Path;

    shared!("autostart.rs");

    /// The app's `write_or_remove_file`, for the native client's own entry.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn write_or_remove(path: &Path, enabled: bool, content: impl FnOnce() -> String) -> Result<(), String> {
        write_or_remove_file(path, enabled, content)
    }
}
