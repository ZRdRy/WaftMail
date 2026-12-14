//! Interface fonts get the stylesheet's `font-feature-settings` and mail doesn't (see "Interface
//! font features" under gpui in vendor/WAFTMAIL-PATCHES.md), as WebKit draws the app's document
//! and the reader's frame. San Francisco's open "4" (cv02) is narrower than its closed one, so
//! the width of a "4" tells which features its font was resolved with. Opens no window.
#![cfg(target_os = "macos")]

use std::sync::Arc;

use gpui::{
    font, px, set_default_font_features, without_default_font_features, Font, FontFeatures, TextRun, TextSystem,
    WindowTextSystem,
};
use gpui_platform_apple::AppleTextSystem;

fn features(list: &[(&str, u32)]) -> FontFeatures {
    FontFeatures(Arc::new(list.iter().map(|(tag, value)| (tag.to_string(), *value)).collect()))
}

/// The interface's font with features of its own.
fn interface(own: &[(&str, u32)]) -> Font {
    let mut interface = font(".SystemUIFont");
    interface.features = features(own);
    interface
}

/// The width of `text` at 13px in the interface's font with features of its own.
fn width(system: &WindowTextSystem, text: &str, own: &[(&str, u32)]) -> f32 {
    let run = TextRun {
        len: text.len(),
        letter_spacing: px(0.),
        font: interface(own),
        color: Default::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(system.layout_line(text, px(13.), &[run], None).width)
}

/// One test: the defaults are the process's. As in the app, they are set before any font is
/// resolved (a window's font cache keeps what it resolved before).
#[test]
fn interface_fonts_get_the_stylesheets_features_and_mail_none() {
    let stylesheet = [("cv02", 1), ("cv03", 1), ("cv04", 1), ("cv11", 1)];
    set_default_font_features(features(&stylesheet));
    let system = WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(AppleTextSystem::new()))));

    // Core Text's advance for a 13px San Francisco "4": 7.79px open (cv02), 8.29px closed.
    let open = width(&system, "4", &[]);
    assert!((open - 7.795).abs() < 0.01, "{open}");
    // Mail is resolved without them, and the window's font cache keeps the two apart.
    let closed = without_default_font_features(|| width(&system, "4", &[]));
    assert!((closed - 8.290).abs() < 0.01, "{closed}");
    assert_eq!(width(&system, "4", &[]), open);
    let nested = without_default_font_features(|| {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            without_default_font_features(|| panic!("a panic inside"));
        }));
        width(&system, "4", &[])
    });
    assert_eq!(nested, closed, "still off after an inner override ended");
    assert_eq!(width(&system, "4", &[]), open, "on again after the override, however it ended");

    // A font's own value wins: 0 turns one off for that font.
    assert_eq!(width(&system, "4", &[("cv02", 0)]), closed);

    // `tabular-nums` adds to them, as `font-variant-numeric` adds to `font-feature-settings`.
    let tabular = interface(&[("tnum", 1)]);
    let mut all = vec![("tnum", 1)];
    all.extend(stylesheet);
    assert_eq!(system.resolve_font(&tabular), system.resolve_font(&interface(&all)));
    assert_ne!(
        system.resolve_font(&tabular),
        without_default_font_features(|| system.resolve_font(&tabular))
    );
}
