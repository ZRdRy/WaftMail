//! WaftMail's native rich-text editor for the compose window.
//!
//! The document layer (`schema`, `model`, `html`, `transform`, `state`, `commands`) is plain
//! Rust with no GPUI dependency; it reproduces the TipTap 3.35.1 editor the compose window used
//! (schema, HTML import/export, editing commands, input rules, history). The `view` feature
//! adds the GPUI [`RichTextEditor`] entity.

pub mod clipboard;
pub mod commands;
pub mod editor;
pub mod flat;
pub mod html;
pub mod linkify;
pub mod model;
pub mod rules;
pub mod schema;
pub mod state;
pub mod transform;
pub mod words;
#[cfg(feature = "view")]
pub mod view;

pub use editor::{Editor, Format, KeyEvent, KeyOutcome};
pub use html::{parse_html, to_html, to_text};
pub use model::{Fragment, Mark, Node, Slice};
pub use schema::{MarkType, NodeType};
pub use state::Selection;
#[cfg(feature = "view")]
pub use view::{paste_parts, EditorTheme, PastedFile, RichTextEditor, RichTextEvent, SecondaryClick, SpellPainter, SpellRun};
