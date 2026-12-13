//! Native display of WaftMail mail bodies in GPUI.
//!
//! [`MailBody`] is a GPUI element that lays out a sanitized mail document with
//! `waftmail-mail-html` and paints it with GPUI's own primitives (glyphs, quads, paths,
//! image sprites). It reproduces the WebView reader's behaviour: full-height bodies, fit-to-width
//! zoom for slightly wide mails, horizontal scrolling for very wide ones, selection, copy and
//! link handling.

pub mod mail_body;
pub mod scene_painter;

pub use mail_body::{LinkEvent, LinkHandler, MailBody, MailBodyState, PaintCaches, TextEvent, TextHandler};
pub use scene_painter::{FontMap, ImageMap, Painter, PreparedScene};
