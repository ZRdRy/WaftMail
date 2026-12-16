//! Native layout and paint recording for WaftMail mail bodies.
//!
//! The crate turns a sanitized mail document into a recorded list of paint commands
//! (`anyrender::recording::Scene`) using Blitz (html5ever parsing, Stylo cascade, Taffy block /
//! flex / grid / table layout, Parley text). It has no UI toolkit dependency: the GPUI host
//! replays the commands with native primitives, so no browser engine is involved anywhere.

pub mod dark;
pub mod document;
pub mod frame;
pub mod net;
mod parity;
pub mod perf;
pub mod sanitize;
pub mod selection;

pub use anyrender::recording::{GlyphRunCommand, RenderCommand, Scene, StrokeCommand};
pub use anyrender::{BoxShadowKind, Glyph, Paint};
pub use blitz_dom::whole_css_metrics;
pub use document::{Appearance, ContentSize, ElementBox, FocusLink, LinkHit, MailDocument, MailDocumentOptions, ReaderLayout, TextActionSelection};
pub use document::{count_in_text, text_for_find, warm_up, FindMatch, MAX_FIND_MATCHES};
pub use document::translation::{detect_needs_translation, is_already_in_target, pseudo_translate};
pub use dark::{
    clear_dark_html_cache, transform_html_for_dark_mode, transform_html_for_dark_mode_cached, try_transform_html_for_dark_mode,
    DarkModeError,
};
pub use frame::{frame_document, mail_frame_document, FrameTheme};
pub use kurbo;
pub use net::{remote_image_allowed, Refusal, RemoteFetcher, RemoteRequest, ResourcePolicy, DEFAULT_COLUMN_WIDTH, MAX_REMOTE_IMAGE_PIXELS};
pub use selection::{Granularity, Rect as SelectionRect, TextFlavor};
pub use sanitize::{sanitize_email_html, InlineAttachment, SanitizeOptions, SanitizedEmail};
pub use peniko;
pub use skrifa;
