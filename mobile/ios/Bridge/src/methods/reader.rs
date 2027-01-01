//! Mail bodies for the phone's web view.

use super::Methods;
use super::Work::Now;
use crate::mail_html;
use crate::params::{json, Failure, Params};

pub const METHODS: Methods = &[
    ("prepare_mail_html", Now(|_, p| prepare_mail_html(p))),
    ("mail_text", Now(|_, p| json(mail_html::text(&p.text("html")?)))),
    ("is_tracker", Now(|_, p| json(mail_html::is_tracker(&p.text("url")?)))),
];

/// `inlineImages` may be left out: Content-IDs with the `data:` URLs of their pictures.
pub fn prepare_mail_html(p: &Params) -> Result<serde_json::Value, Failure> {
    let inline_images = p.optional("inlineImages")?.unwrap_or_default();
    Ok(mail_html::prepare(&p.text("html")?, p.flag("showRemoteImages")?, p.flag("blockTrackers")?, inline_images))
}
