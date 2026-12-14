//! Bodies laid out lately, kept after their card folded or their conversation was closed, so
//! opening the mail again shows them at once: neither sanitized, parsed nor laid out again.
//!
//! The app has no such cache: WebKit makes the frame again from the cached body
//! (`bodyCache.ts`, here `crate::body_cache`) and the cached sanitized HTML
//! (`sanitizeCache.ts`). A laid-out body costs far more to make here than a frame does there,
//! so the last few are kept as they are.
//!
//! A body is used again only when it was made from what it would be made from now: the same
//! version of the message, theme, dimming, text size, remote pictures and tracker blocking. A
//! body being made, one in another state than the one it opened in (translated, quoted history
//! open), or one that failed isn't kept. Its selection and find marks go when it is kept.
//!
//! At most [`MAX_KEPT`] bodies, and [`MAX_KEPT_CHARS`] of their HTML, oldest out first.
//! [`KeptBodies::retain`] keeps only the open conversation's when the window has been hidden
//! for a while (`trimInactiveCaches`).

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use waftmail_mail_html::FrameTheme;
use waftmail_mail_view::{MailBodyState, PaintCaches};

use super::Card;

/// How many laid-out bodies are kept.
pub(crate) const MAX_KEPT: usize = 8;
/// How much HTML they may hold together (in UTF-8 bytes): a laid-out body weighs some times
/// its HTML.
pub(crate) const MAX_KEPT_CHARS: usize = 4 * 1024 * 1024;

/// What a body was made from (`BodyJob`): one is used again only for the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MadeWith {
    pub version: Option<i64>,
    pub theme: FrameTheme,
    pub text_zoom: f32,
    pub allow_remote: bool,
    pub block_trackers: bool,
}

struct Kept {
    id: String,
    made_with: MadeWith,
    body: Rc<RefCell<MailBodyState>>,
    caches: Rc<RefCell<PaintCaches>>,
    html: String,
    trackers: (usize, Vec<String>),
    blocked_images: usize,
    inline_images: Option<Vec<(String, String)>>,
}

/// The bodies kept, oldest first.
#[derive(Default)]
pub(crate) struct KeptBodies {
    entries: VecDeque<Kept>,
    chars: usize,
}

impl KeptBodies {
    /// Keeps `card`'s body, if it can be shown again as it is. The card keeps nothing of it.
    pub fn put_away(&mut self, card: &mut Card) {
        let (body, caches, html) = (card.body.take(), card.caches.take(), card.html.take());
        let (Some(body), Some(caches), Some(html), Some(made_with)) = (body, caches, html, card.made_with) else { return };
        if card.building || card.error.is_some() || html.len() > MAX_KEPT_CHARS {
            return;
        }
        {
            let Ok(mut state) = body.try_borrow_mut() else { return };
            if state.doc.is_translated() || state.doc.quotes_open() {
                return;
            }
            state.doc.clear_selection();
            state.doc.set_find_query("");
            state.find_marks = None;
        }
        self.entries.retain(|k| k.id != card.msg.id);
        self.entries.push_back(Kept {
            id: card.msg.id.clone(),
            made_with,
            body,
            caches,
            html,
            trackers: std::mem::take(&mut card.trackers),
            blocked_images: card.blocked_images,
            inline_images: card.inline_images.take(),
        });
        self.recount();
        while self.entries.len() > MAX_KEPT || self.chars > MAX_KEPT_CHARS {
            self.entries.pop_front();
            self.recount();
        }
    }

    /// Puts the body kept for `card`, made from `made_with`, back in it. Whether there was one.
    pub fn take_into(&mut self, card: &mut Card, made_with: MadeWith) -> bool {
        let Some(at) = self.entries.iter().position(|k| k.id == card.msg.id) else { return false };
        if self.entries[at].made_with != made_with {
            // Made from something else: it won't be shown again.
            self.entries.remove(at);
            self.recount();
            return false;
        }
        let Some(kept) = self.entries.remove(at) else { return false };
        self.recount();
        card.body = Some(kept.body);
        card.caches = Some(kept.caches);
        card.html = Some(kept.html);
        card.trackers = kept.trackers;
        card.blocked_images = kept.blocked_images;
        card.remote_images = made_with.allow_remote;
        card.made_with = Some(made_with);
        card.inline_asked = kept.inline_images.is_some();
        card.inline_images = kept.inline_images;
        card.error = None;
        card.build = 0;
        card.building = false;
        true
    }

    /// Keeps only the bodies of the messages in `keep`.
    pub fn retain(&mut self, keep: &HashSet<&str>) {
        self.entries.retain(|k| keep.contains(k.id.as_str()));
        self.recount();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.chars = 0;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    fn recount(&mut self) {
        self.chars = self.entries.iter().map(|k| k.html.len()).sum();
    }
}
