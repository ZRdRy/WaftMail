//! Tab through a mail body's links (链接 Tab 顺序), as the WebView reader's link buttons go:
//! SandboxedEmailFrame.tsx puts a `<button role="link">` over each box of each link
//! (`renderedLinks`, here `MailDocument::focusable_links`), and the one over a link's first box
//! is a Tab stop (`tabIndex={0}`, the others `-1`). So after a body's own stop (its frame),
//! Tab stops at each of its links in document order, then goes on to the next body; Shift+Tab
//! goes back the same way (app/multiselect.rs `TabStop::Link`).
//!
//! On a link:
//! - its ring: `focus-visible:outline-2 focus-visible:outline-[var(--waftmail-accent)]`, a 2px
//!   accent outline around its first box (mail-view's `LinkRing`);
//! - where it leads, in the bottom-right corner (`onFocus={() => setFocusedHref(link.href)}`),
//!   until the focus leaves it;
//! - Enter or Space presses the button: the link opens through the same checks as a click
//!   (`activate(link)`, app/links.rs `activate_link`);
//! - WebKit scrolls a focused element that isn't wholly in view to the middle of the view.
//!
//! The focus leaves the link when it leaves the body, when the body is clicked (the frame takes
//! it), or when the link is gone (its quote folded, the body made again).

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gpui::{actions, point, px, Context, Window};
use waftmail_mail_html::{FocusLink, LinkHit};
use waftmail_mail_view::{LinkRing, MailBodyState};

use super::WaftApp;

actions!(link_focus, [OpenFocusedLink]);

/// The link the keyboard focus is on.
pub(crate) struct LinkFocus {
    // Node numbers are local to one document. A replacement body of the same message
    // can have an unrelated link at exactly the same node number.
    body: Weak<RefCell<MailBodyState>>,
    /// The message whose body holds it.
    pub message_id: String,
    /// Its place among the body's links.
    pub index: usize,
    pub link: FocusLink,
}

impl WaftApp {
    /// The links Tab stops at in card `ix`'s body.
    pub(super) fn body_links(&self, ix: usize) -> Vec<FocusLink> {
        let card = self.reader.thread.as_ref().and_then(|v| v.cards.get(ix));
        card.and_then(|c| c.body.as_ref()).map_or_else(Vec::new, |b| b.borrow().doc.focusable_links())
    }

    /// The focus to link `index` of card `ix`'s body.
    pub(super) fn focus_link(&mut self, ix: usize, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_link_focus();
        let Some(link) = self.body_links(ix).into_iter().nth(index) else { return };
        let Some(card) = self.reader.thread.as_ref().and_then(|v| v.cards.get(ix)) else { return };
        let (Some(focus), Some(body)) = (card.focus.clone(), card.body.clone()) else { return };
        window.focus(&focus, cx);
        {
            let mut state = body.borrow_mut();
            state.link_ring = Some(LinkRing { rect: link.rect, color: self.theme().accent });
            state.reveal_x(link.rect.x0, link.rect.x1);
        }
        self.link_preview = waftmail_core::link_preview(&link.href).ok().map(|p| (link.href.clone(), p));
        let message_id = card.msg.id.clone();
        self.reader.link_focus = Some(LinkFocus { body: Rc::downgrade(&body), message_id, index, link });
        self.reveal_focused_link();
        cx.notify();
    }

    /// The focus off the link it was on, if any: its ring and where it leads go.
    pub(super) fn clear_link_focus(&mut self) {
        let Some(focused) = self.reader.link_focus.take() else { return };
        if let Some(body) = focused.body.upgrade() {
            body.borrow_mut().link_ring = None;
        }
        if self.link_preview.as_ref().is_some_and(|(href, _)| *href == focused.link.href) {
            self.link_preview = None;
        }
    }

    /// Before each frame: the focus is still on the link (its body has the focus and still has
    /// the link), and the ring follows the link's box as the body is laid out again.
    pub(super) fn note_link_focus(&mut self, window: &Window) {
        let Some(focus) = self.reader.link_focus.as_ref() else { return };
        let Some(body) = focus.body.upgrade() else { return self.clear_link_focus() };
        let active = self.reader.thread.iter().flat_map(|v| &v.cards).any(|c| {
            c.body.as_ref().is_some_and(|b| Rc::ptr_eq(b, &body)) && c.focus.as_ref().is_some_and(|f| f.is_focused(window))
        });
        if !active {
            return self.clear_link_focus();
        }
        let rect = body.borrow().doc.link_rect(focus.link.node);
        let Some(rect) = rect else { return self.clear_link_focus() };
        let ring = Some(LinkRing { rect, color: self.theme().accent });
        let mut body = body.borrow_mut();
        if body.link_ring != ring {
            body.reveal_x(rect.x0, rect.x1);
            body.link_ring = ring;
        }
    }

    /// Enter or Space on a body: the link the focus is on opens, after its checks.
    pub(super) fn open_focused_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A replacement may have arrived since the last paint.
        self.note_link_focus(window);
        let Some(focused) = self.reader.link_focus.as_ref() else { return cx.propagate() };
        let hit = LinkHit { href: focused.link.href.clone(), label: focused.link.label.clone() };
        // The link warning checks the link against the message it is in.
        self.reader.link_source = Some(focused.message_id.clone());
        self.activate_link(hit, window, cx);
    }

    /// `focus()` scrolls an element not wholly in view to the middle of the view
    /// (`ScrollAlignment::alignCenterIfNeeded`): the reader, up or down, to the link's box.
    fn reveal_focused_link(&mut self) {
        let Some(focused) = self.reader.link_focus.as_ref() else { return };
        let card = self.reader.thread.iter().flat_map(|v| v.cards.iter()).find(|c| c.msg.id == focused.message_id);
        let Some(body) = card.and_then(|c| c.body.as_ref()) else { return };
        let r = focused.link.rect;
        let (Some(top), Some(bottom)) = (body.borrow().to_window(r.x0, r.y0), body.borrow().to_window(r.x1, r.y1)) else { return };
        let view = self.reader_scroll.bounds();
        if top.y >= view.top() && bottom.y <= view.bottom() {
            return;
        }
        let middle = (top.y + bottom.y) / 2.;
        let delta = middle - (view.top() + view.size.height / 2.);
        let offset = self.reader_scroll.offset();
        let max = self.reader_scroll.max_offset().y;
        let y = (offset.y - delta).min(px(0.)).max(-max);
        self.reader_scroll.set_offset(point(offset.x, y));
    }
}
