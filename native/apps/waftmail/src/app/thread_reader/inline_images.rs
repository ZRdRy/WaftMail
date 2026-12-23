//! A body's inline (`cid:`) pictures, as `useMessageBody` (src/lib/messageBody.ts) and the
//! frame's `fillInlineImages` show them:
//! - the previews the body comes with (`inlinePreviews`, merged into its attachments) are given
//!   to the sanitizer, which puts them in the `<img>` naming their Content-ID;
//! - when the body names `cid:` and some of the message's inline pictures (at most the first 8
//!   candidates) have no preview, they are asked of `load_inline_images`, at most two requests
//!   at a time across the app (`maxImageRequests`), and put in the body as they arrive
//!   (`MailDocument::fill_inline_images`, which only takes raster `data:` URLs);
//! - they belong to the open card: folding it drops them, as the hook's state goes.
//!
//! Nothing else may load: a `cid:` the message has no part for stays refused, as the frame's CSP
//! refuses it.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use gpui::Context;
use waftmail_core::models::AttachmentInfo;
use waftmail_mail_html::InlineAttachment;

use super::Card;
use crate::app::WaftApp;

/// `maxImageRequests`.
const MAX_REQUESTS: usize = 2;
/// `.slice(0, 8)`.
const MAX_CANDIDATES: usize = 8;

/// What a body's job needs for its `cid:` pictures, taken on the UI thread.
pub(crate) struct InlineSource {
    core: Option<waftmail_core::Core>,
    message_id: String,
    version: Option<i64>,
    attachments: Vec<AttachmentInfo>,
    /// The body's previews when the body cache had them (otherwise read with the body's job).
    previews: Option<HashMap<String, String>>,
    /// Pictures that already arrived for this card, put in before the body is laid out.
    arrived: Vec<(String, String)>,
}

impl InlineSource {
    /// No attachments: the body's `cid:` pictures stay refused.
    pub(crate) fn none() -> Self {
        InlineSource { core: None, message_id: String::new(), version: None, attachments: Vec::new(), previews: None, arrived: Vec::new() }
    }

    /// `previews`: the body's `inlinePreviews`, if the body cache (app/body_cache.rs) has it.
    pub(crate) fn of(core: Option<waftmail_core::Core>, card: &Card, previews: Option<HashMap<String, String>>) -> Self {
        InlineSource {
            core,
            previews,
            message_id: card.msg.id.clone(),
            version: card.msg.body_version,
            attachments: card.msg.attachments.clone(),
            arrived: card.inline_images.clone().unwrap_or_default(),
        }
    }

    /// The attachments as the sanitizer sees them (`mergeBody`: the body's previews merged in)
    /// and the inline pictures to ask `load_inline_images` for. Reads the body's previews only
    /// when the body names a `cid:` and the message has inline attachments. Runs on the
    /// background thread that makes the body.
    pub(crate) fn resolve(&self, raw: &str) -> (Vec<InlineAttachment>, Vec<String>) {
        let names_cid = names_cid(raw);
        let has_inline = self.attachments.iter().any(|a| a.is_inline);
        let previews: HashMap<String, String> = match (&self.core, self.version) {
            _ if !(names_cid && has_inline) => HashMap::new(),
            _ if self.previews.is_some() => self.previews.clone().unwrap_or_default(),
            (Some(core), Some(version)) => core
                .get_message_body(&self.message_id, version)
                .ok()
                .flatten()
                .map(|b| b.inline_previews)
                .unwrap_or_default(),
            _ => HashMap::new(),
        };
        let attachments = self
            .attachments
            .iter()
            .map(|a| InlineAttachment {
                content_id: a.content_id.clone(),
                // `mergeBody`: the body's preview, else the attachment's own.
                preview_data_url: previews.get(&a.id).cloned().or_else(|| a.preview_data_url.clone()),
            })
            .collect();
        let wanted = if names_cid && !self.message_id.starts_with("demo") {
            to_load(&self.message_id, &self.attachments, &previews)
        } else {
            Vec::new()
        };
        (attachments, wanted)
    }

    pub(crate) fn arrived(&self) -> &[(String, String)] {
        &self.arrived
    }
}

/// `/\bcid:/i`.
fn names_cid(html: &str) -> bool {
    let bytes = html.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    bytes.windows(4).enumerate().any(|(at, w)| w.eq_ignore_ascii_case(b"cid:") && (at == 0 || !word(bytes[at - 1])))
}

/// `useMessageBody`'s `inlineCandidates` and the ones of them asked for: inline pictures
/// (any `image/` but SVG, or `application/octet-stream` and `application/png` with a
/// Content-ID), the first 8, without a preview of their own or in the body's (a Microsoft
/// Graph picture without a Content-ID is asked for even with one).
fn to_load(message_id: &str, attachments: &[AttachmentInfo], previews: &HashMap<String, String>) -> Vec<String> {
    let graph = message_id.contains(":graph:");
    attachments
        .iter()
        .filter(|a| {
            let mime = a.mime_type.to_ascii_lowercase();
            let cid = a.content_id.as_deref().is_some_and(|c| !c.trim().is_empty());
            a.is_inline
                && ((mime.starts_with("image/") && !mime.starts_with("image/svg"))
                    || (cid && (mime == "application/octet-stream" || mime == "application/png")))
        })
        .take(MAX_CANDIDATES)
        .filter(|a| {
            let cid = a.content_id.clone().unwrap_or_default();
            a.preview_data_url.is_none() && (!previews.contains_key(&a.id) || (cid.is_empty() && graph))
        })
        .map(|a| a.id.clone())
        .collect()
}

/// A request waiting for its turn, or running.
struct Request {
    message_id: String,
    version: i64,
    ids: Vec<String>,
}

#[derive(Default)]
struct Queue {
    running: usize,
    waiting: VecDeque<Request>,
}

thread_local! {
    /// `pendingImages` and `queuedImages`: the app's requests, on the UI thread.
    static QUEUE: RefCell<Queue> = RefCell::new(Queue::default());
}

/// `(Content-ID, preview URL)` of the pictures `load_inline_images` returned.
fn arrived(images: Vec<AttachmentInfo>) -> Vec<(String, String)> {
    images.into_iter().filter_map(|a| Some((a.content_id?, a.preview_data_url?))).collect()
}

impl WaftApp {
    /// A body made with pictures still to ask for: asked for once per open card. Whether there
    /// is a request to start, with [`start_inline_requests`](Self::start_inline_requests), which
    /// looks for the card among those on show: call it with the card back in its view.
    pub(super) fn queue_inline_images(&self, card: &mut Card, wanted: Vec<String>) -> bool {
        let Some(version) = card.msg.body_version else { return false };
        if wanted.is_empty() || card.inline_asked || self.mailbox.core.is_none() {
            return false;
        }
        card.inline_asked = true;
        QUEUE.with_borrow_mut(|q| q.waiting.push_back(Request { message_id: card.msg.id.clone(), version, ids: wanted }));
        true
    }

    /// Starts waiting requests while fewer than two run (`startQueuedImages`). A request whose
    /// card was folded or left meanwhile is dropped (the hook's clean-up).
    pub(super) fn start_inline_requests(&self, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else { return };
        loop {
            let next = QUEUE.with_borrow_mut(|q| (q.running < MAX_REQUESTS).then(|| q.waiting.pop_front()).flatten());
            let Some(request) = next else { return };
            if !self.wants_inline_images(&request.message_id, request.version) {
                continue;
            }
            QUEUE.with_borrow_mut(|q| q.running += 1);
            let load = core.load_inline_images(&request.message_id, request.version, request.ids);
            let (message_id, version) = (request.message_id, request.version);
            cx.spawn(async move |this, cx| {
                // A failure shows none (`images: []`), as the hook does.
                let images = load.await.map(arrived).unwrap_or_default();
                let _ = this.update(cx, |app, cx| {
                    QUEUE.with_borrow_mut(|q| q.running -= 1);
                    app.inline_images_arrived(&message_id, version, images, cx);
                    app.start_inline_requests(cx);
                });
            })
            .detach();
        }
    }

    fn wants_inline_images(&self, message_id: &str, version: i64) -> bool {
        let pending = self.reader.pending.as_ref().map(|p| &p.view);
        self.reader
            .thread
            .iter()
            .chain(pending)
            .flat_map(|v| v.cards.iter())
            .any(|c| c.msg.id == message_id && c.msg.body_version == Some(version) && c.inline_asked)
    }

    /// The pictures put in the card's body shown, and kept for the bodies made for it later.
    fn inline_images_arrived(&mut self, message_id: &str, version: i64, images: Vec<(String, String)>, cx: &mut Context<Self>) {
        let pending = self.reader.pending.as_mut().map(|p| &mut p.view);
        let cards = self.reader.thread.iter_mut().chain(pending).flat_map(|v| v.cards.iter_mut());
        for card in cards.filter(|c| c.msg.id == message_id && c.msg.body_version == Some(version) && c.inline_asked) {
            if let Some(body) = card.body.as_ref() {
                if body.borrow_mut().doc.fill_inline_images(&images) > 0 {
                    cx.notify();
                }
            }
            card.inline_images = Some(images.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attachment(id: &str, mime: &str, cid: Option<&str>, preview: bool) -> AttachmentInfo {
        AttachmentInfo {
            id: id.into(),
            message_id: "m".into(),
            filename: format!("{id}.bin"),
            mime_type: mime.into(),
            size: 10,
            is_inline: true,
            content_id: cid.map(str::to_owned),
            local_path: None,
            preview_data_url: preview.then(|| "data:image/png;base64,AA==".to_owned()),
        }
    }

    #[test]
    fn cid_is_found_as_a_word() {
        assert!(names_cid(r#"<img src="CID:a@b">"#));
        assert!(names_cid("cid:x"));
        assert!(!names_cid("acid:x"));
        assert!(!names_cid("no picture"));
    }

    #[test]
    fn only_inline_pictures_without_a_preview_are_asked_for() {
        let mut list = vec![
            attachment("svg", "image/svg+xml", Some("s"), false),
            attachment("png", "image/png", Some("p"), false),
            attachment("has", "image/jpeg", Some("h"), true),
            attachment("body", "image/gif", Some("b"), false),
            attachment("octet", "application/octet-stream", Some("o"), false),
            attachment("octet-no-cid", "application/octet-stream", None, false),
        ];
        let mut outside = attachment("pdf", "application/pdf", Some("d"), false);
        outside.is_inline = false;
        list.push(outside);
        let previews = HashMap::from([("body".to_owned(), "data:image/gif;base64,AA==".to_owned())]);
        assert_eq!(to_load("acc:imap:1", &list, &previews), vec!["png", "octet"]);
        // Graph: a picture without a Content-ID is asked for even when the body has its preview.
        let graph = vec![attachment("g", "image/png", None, false)];
        let previews = HashMap::from([("g".to_owned(), "data:image/png;base64,AA==".to_owned())]);
        assert_eq!(to_load("acc:graph:1", &graph, &previews), vec!["g"]);
        assert!(to_load("acc:imap:1", &graph, &previews).is_empty());
    }

    #[test]
    fn only_the_first_eight_candidates_count() {
        let list: Vec<_> = (0..10).map(|i| attachment(&format!("a{i}"), "image/png", Some("c"), i < 2)).collect();
        assert_eq!(to_load("m", &list, &HashMap::new()), (2..8).map(|i| format!("a{i}")).collect::<Vec<_>>());
    }
}
