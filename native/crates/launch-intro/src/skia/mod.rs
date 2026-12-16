//! The scene where Core Graphics isn't there: drawn with tiny-skia, as the WebView's canvas
//! draws it on Windows (Chromium's, in WebView2) and on Linux (WebKitGTK's, Skia since 2.46),
//! with the text in the fonts those engines pick from the scene's font lists. The API is the
//! one `canvas.rs` and `text.rs` give `draw.rs` on macOS.

pub(crate) mod canvas;
pub(crate) mod text;
