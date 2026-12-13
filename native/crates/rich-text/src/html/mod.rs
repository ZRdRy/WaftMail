//! HTML import and export, matching TipTap 3.35.1 in the compose configuration.

pub mod css;
pub mod dom;
pub mod parse;
pub mod serialize;

pub use parse::{parse_html, parse_slice, ParseOptions, PreserveWs};
pub use serialize::{fragment_to_html, to_html, to_text};
