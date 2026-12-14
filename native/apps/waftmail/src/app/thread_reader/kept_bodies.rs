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
//! At most [`MAX_KEPT`] bodies, with separate budgets for source and pixels, oldest out first.
//! None are kept once the window has been hidden for a while (`trimInactiveCaches`), or when
//! memory is short (`WaftApp::drop_body_caches`).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use waftmail_mail_html::FrameTheme;
use waftmail_mail_view::{MailBodyState, PaintCaches};

use super::Card;

/// How many laid-out bodies are kept.
pub(crate) const MAX_KEPT: usize = 8;
/// HTML and inline preview strings, in UTF-8 bytes.
const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
/// A small JPEG can expand into many MB. Allow a return to the previous picture newsletter
/// (the benchmark's eight photos use ~10 MiB) without keeping eight full sets of pixels.
const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// After a pause keep quick backtracking for two small messages. A photo newsletter
/// may be cheap to fetch again but expensive to keep decoded while reading other mail.
const IDLE_KEPT: usize = 2;

#[derive(Clone, Copy, Default)]
struct Cost {
    source: usize,
    images: usize,
}

impl Cost {
    fn fits(self) -> bool {
        self.source <= MAX_SOURCE_BYTES && self.images <= MAX_IMAGE_BYTES
    }

    fn light(self) -> bool {
        self.source <= 256 * 1024 && self.images <= 1024 * 1024
    }
}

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
    cost: Cost,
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
pub(crate) struct KeptBodies {
    entries: VecDeque<Kept>,
    /// How many may be kept ([`MAX_KEPT`]; 0 keeps none).
    max: usize,
}

impl Default for KeptBodies {
    fn default() -> Self {
        KeptBodies { entries: VecDeque::new(), max: MAX_KEPT }
    }
}

impl KeptBodies {
    /// Keeps `card`'s body, if it can be shown again as it is. The card keeps nothing of it.
    pub fn put_away(&mut self, card: &mut Card) {
        let (body, caches, html) = (card.body.take(), card.caches.take(), card.html.take());
        let (Some(body), Some(caches), Some(html), Some(made_with)) = (body, caches, html, card.made_with) else { return };
        if self.max == 0 || card.building || card.error.is_some() {
            return;
        }
        let cost = {
            let Ok(mut state) = body.try_borrow_mut() else { return };
            if state.doc.is_translated() || state.doc.quotes_open() {
                return;
            }
            let Some(images) = state.prepared_image_bytes() else { return };
            let previews = card.inline_images.iter().flatten().map(|(id, data)| id.len() + data.len()).sum::<usize>();
            let cost = Cost { source: html.len() + previews, images };
            if !cost.fits() {
                return;
            }
            state.reset_for_reopen();
            cost
        };
        self.entries.retain(|k| k.id != card.msg.id);
        self.entries.push_back(Kept {
            cost,
            id: card.msg.id.clone(),
            made_with,
            body,
            caches,
            html,
            trackers: std::mem::take(&mut card.trackers),
            blocked_images: card.blocked_images,
            inline_images: card.inline_images.take(),
        });
        let keep = retained_count(self.entries.iter().rev().map(|k| k.cost), self.max);
        self.entries.drain(..self.entries.len() - keep);
    }

    /// Puts the body kept for `card`, made from `made_with`, back in it. Whether there was one.
    pub fn take_into(&mut self, card: &mut Card, made_with: MadeWith) -> bool {
        let Some(at) = self.entries.iter().position(|k| k.id == card.msg.id) else { return false };
        if self.entries[at].made_with != made_with {
            // Made from something else: it won't be shown again.
            self.entries.remove(at);
            return false;
        }
        let Some(kept) = self.entries.remove(at) else { return false };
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

    /// Keeps at most `max` bodies from now on (the memory measurement compares without).
    pub fn set_max(&mut self, max: usize) {
        self.max = max;
        while self.entries.len() > max {
            self.entries.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Only off-screen layouts live here. Leave the active card, scroll position,
    /// selection and the normal budget for the next sequence of opens alone.
    pub fn trim_idle(&mut self) -> bool {
        let before = self.entries.len();
        self.entries.retain(|k| k.cost.light());
        self.entries.drain(..self.entries.len().saturating_sub(IDLE_KEPT));
        before != self.entries.len()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

}

fn retained_count(newest_first: impl Iterator<Item = Cost>, max: usize) -> usize {
    let mut total = Cost::default();
    newest_first.take(max).take_while(|cost| {
        total.source += cost.source;
        total.images += cost.images;
        total.fits()
    }).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_photo_runs_are_bounded_by_pixels_even_with_tiny_html() {
        let photo = Cost { source: 300_000, images: (1200 * 800 + 7 * 600 * 400) * 4 };
        let text = Cost { source: 512, images: 0 };
        assert!(text.light());
        assert!(!photo.light());
        assert!(!Cost { source: 300_000, images: 0 }.light());
        assert_eq!(retained_count(std::iter::repeat(photo), MAX_KEPT), 1);
        assert_eq!(retained_count([photo, text, photo].into_iter(), MAX_KEPT), 2);
        assert_eq!(retained_count(std::iter::repeat(text), MAX_KEPT), MAX_KEPT);
        assert_eq!(retained_count(std::iter::repeat(text), 0), 0);
        assert!(!Cost { source: 50, images: MAX_IMAGE_BYTES + 1 }.fits());
        assert_eq!(retained_count([Cost { source: MAX_SOURCE_BYTES, images: 0 }, text].into_iter(), MAX_KEPT), 1);
    }
}
