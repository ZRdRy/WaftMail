//! The sideways scroll range of a body wider than its column (SandboxedEmailFrame.tsx
//! `horizontalBounds`): `0..overflow`, or `-overflow..0` when the frame's root is right to left.

use std::sync::Arc;

use super::*;
use crate::{frame_document, Appearance, FrameTheme, MailDocumentOptions, ResourcePolicy};

fn document(body: &str, width: f32) -> MailDocument {
    let html = frame_document(body, FrameTheme::Light, 1.0, false);
    let options = MailDocumentOptions { appearance: Appearance::Light, policy: ResourcePolicy::default(), fetcher: None, on_resource: Arc::new(|| {}) };
    let mut doc = MailDocument::new(&html, options);
    doc.layout(width);
    doc
}

const WIDE: &str = r#"<table width="1400" style="width:1400px"><tr><td>wide</td></tr></table>"#;

#[test]
fn a_wide_left_to_right_body_scrolls_to_the_right() {
    let layout = document(WIDE, 500.0).reader_layout();
    assert!(layout.max_scroll_x > 800.0, "{layout:?}");
    assert_eq!(layout.min_scroll_x, 0.0);
}

#[test]
fn a_wide_right_to_left_body_scrolls_to_the_left_from_zero() {
    let layout = document(&format!("<style>html{{direction:rtl}}</style>{WIDE}"), 500.0).reader_layout();
    assert!(layout.overflows(), "{layout:?}");
    assert_eq!(layout.max_scroll_x, 0.0, "{layout:?}");
    assert!(layout.min_scroll_x < -800.0, "{layout:?}");
    // A right-to-left body that fits doesn't scroll.
    let fits = document("<style>html{direction:rtl}</style><p>שלום</p>", 500.0).reader_layout();
    assert!(!fits.overflows(), "{fits:?}");
}
