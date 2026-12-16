//! Native display of WaftMail mail bodies in GPUI.
//!
//! [`MailBody`] is a GPUI element that lays out a sanitized mail document with
//! `waftmail-mail-html` and paints it with GPUI's own primitives (glyphs, quads, paths,
//! image sprites). It reproduces the WebView reader's behaviour: full-height bodies, fit-to-width
//! zoom for slightly wide mails, horizontal scrolling for very wide ones, selection, copy and
//! link handling.

pub mod mail_body;
pub mod scene_painter;
pub mod skip_ink;
pub mod skip_ink_text;

pub use skip_ink_text::{skip_ink_text, SkipInkText};

pub use mail_body::{add_body_time, last_painted_display, note_display_scale, take_body_time, FindMarks, LinkEvent, LinkHandler, LinkRing, MailBody, MailBodyState, PaintCaches, ReadyBody, SliderColors, TextEvent, TextHandler};
pub use scene_painter::{FontMap, ImageMap, Painter, PreparedScene};
