//! `--demo reader-link-tab-e2e` (tests/reader_link_tab_e2e.rs): Tab through the open mail's
//! links (app/link_focus.rs), as real keystrokes through the window, on the sample mailbox's
//! t01 (two links: "pricing page", then "Settings → Billing"):
//!
//! - from the body, Tab stops at the first link, then the second, each with its ring around
//!   its first box and where it leads in the corner; past the last, the focus leaves the page;
//! - Shift+Tab from there comes back to the last link, then the first, then the body;
//! - Enter on a link opens it through the link checks (recorded, not opened), or asks first
//!   when the checks have something to say;
//! - a press in the body takes the focus off the link.
//!
//! Prints `[reader-link-tab-e2e] PASS` or `[reader-link-tab-e2e] FAIL: …`, then exits. Sample
//! mode only.

use std::time::Duration;

use gpui::{AsyncWindowContext, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, WeakEntity, Window};

use super::WaftApp;

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window went".to_owned()
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

async fn key(cx: &mut AsyncWindowContext, stroke: &'static str) -> Step<()> {
    let stroke = Keystroke::parse(stroke).map_err(|e| format!("{stroke}: {e}"))?;
    cx.update(|window, cx| {
        window.dispatch_keystroke(stroke, cx);
    })
    .map_err(gone)?;
    pause(cx, 150).await;
    Ok(())
}

/// Where the focus is: `None` off the page, `Some(None)` on the open mail's body, `Some(Some(i))`
/// on its link `i`, with the link's target, whether its ring is drawn and the corner's target.
type Where = Option<Option<(usize, String, bool, Option<String>)>>;

fn place(app: &WaftApp, window: &Window) -> Where {
    let card = app.reader.thread.as_ref()?.cards.last()?;
    if !card.focus.as_ref()?.is_focused(window) {
        return None;
    }
    let Some(link) = app.reader.link_focus.as_ref() else { return Some(None) };
    let ring = card.body.as_ref().is_some_and(|b| b.borrow().link_ring.is_some());
    let corner = app.link_preview.as_ref().map(|(href, _)| href.clone());
    Some(Some((link.index, link.link.href.clone(), ring, corner)))
}

async fn at(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<Where> {
    this.update_in(cx, |app, window, _| place(app, window)).map_err(gone)
}

const PRICING: &str = "https://cloud.example.org/pricing";
const BILLING: &str = "https://cloud.example.org/settings/billing";

fn on_link(found: &Where, index: usize, href: &str) -> Step<()> {
    match found {
        Some(Some((i, h, ring, corner))) if *i == index && h == href && *ring && corner.as_deref() == Some(href) => Ok(()),
        other => Err(format!("expected link {index} ({href}) with its ring and its target in the corner, found {other:?}")),
    }
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    pause(cx, 2500).await;
    super::reader::export::capture_opens();
    // The focus on the body, as a click in it leaves it.
    this.update_in(cx, |app, window, cx| {
        if let Some(focus) = app.reader.thread.as_ref().and_then(|v| v.cards.last()).and_then(|c| c.focus.clone()) {
            window.focus(&focus, cx);
        }
    })
    .map_err(gone)?;
    pause(cx, 200).await;
    let links = this.update(cx, |app, _| app.reader.thread.as_ref().map_or(0, |v| v.cards.len()).checked_sub(1).map(|ix| app.body_links(ix))).map_err(gone)?;
    let hrefs: Vec<String> = links.unwrap_or_default().into_iter().map(|l| l.href).collect();
    if hrefs != [PRICING, BILLING] {
        return Err(format!("the body's links in order: {hrefs:?}"));
    }
    if at(this, cx).await? != Some(None) {
        return Err("the body didn't take the focus".into());
    }
    key(cx, "tab").await?;
    on_link(&at(this, cx).await?, 0, PRICING)?;
    key(cx, "tab").await?;
    on_link(&at(this, cx).await?, 1, BILLING)?;
    key(cx, "tab").await?;
    let off = at(this, cx).await?;
    let corner = this.update(cx, |app, _| app.link_preview.is_some()).map_err(gone)?;
    if off.is_some() || corner {
        return Err(format!("Tab past the last link: the focus should leave the page and the corner clear, found {off:?}, corner {corner}"));
    }
    key(cx, "shift-tab").await?;
    on_link(&at(this, cx).await?, 1, BILLING)?;
    key(cx, "shift-tab").await?;
    on_link(&at(this, cx).await?, 0, PRICING)?;
    key(cx, "shift-tab").await?;
    let back = at(this, cx).await?;
    let ring = this.update(cx, |app, _| app.reader.thread.as_ref().and_then(|v| v.cards.last()).and_then(|c| c.body.as_ref()).is_some_and(|b| b.borrow().link_ring.is_some())).map_err(gone)?;
    if back != Some(None) || ring {
        return Err(format!("Shift+Tab from the first link: the body, without a ring; found {back:?}, ring {ring}"));
    }
    // Enter on the first link: opened (recorded) or asked about first.
    key(cx, "tab").await?;
    on_link(&at(this, cx).await?, 0, PRICING)?;
    key(cx, "enter").await?;
    let opened = super::reader::export::captured_opens().iter().any(|o| o == &format!("open: {PRICING}"));
    let asked = this.update(cx, |app, _| app.confirm.as_ref().map(|c| c.title.clone())).map_err(gone)?;
    match (opened, asked) {
        (true, None) => println!("[reader-link-tab-e2e] Enter opened {PRICING}"),
        (false, Some(title)) => {
            println!("[reader-link-tab-e2e] Enter asked first: {title}");
            key(cx, "escape").await?;
        }
        (opened, asked) => return Err(format!("Enter on the link: opened {opened}, asked {asked:?}")),
    }
    // A press in the body: the focus leaves the link for the body.
    key(cx, "tab").await?;
    key(cx, "shift-tab").await?;
    let found = at(this, cx).await?;
    on_link(&found, 0, PRICING).or_else(|_| on_link(&found, 1, BILLING))?;
    let press = this
        .update(cx, |app, _| {
            let body = app.reader.thread.as_ref()?.cards.last()?.body.clone()?;
            let body = body.borrow();
            let r = app.reader.link_focus.as_ref()?.link.rect;
            // Below the link, at its left edge: in the body, on no link.
            body.to_window(r.x0, r.y1 + 40.)
        })
        .map_err(gone)?
        .ok_or("the body isn't painted")?;
    cx.update(|window, cx| {
        let modifiers = Modifiers::default();
        window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: press, modifiers, click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: press, modifiers, click_count: 1 }), cx);
    })
    .map_err(gone)?;
    pause(cx, 200).await;
    let link = this.update(cx, |app, _| app.reader.link_focus.is_some()).map_err(gone)?;
    if link {
        return Err("a press in the body left the focus on the link".into());
    }
    wide_links(this, cx).await?;
    quoted_links(this, cx).await?;
    #[cfg(all(feature = "e2e-drivers", target_os = "macos"))]
    answered_marks(this, cx).await?;
    Ok(())
}

/// The sample has no replies. Toggle the flag on its row and its open message,
/// then inspect the native tool tip rectangles handed to the window.
#[cfg(all(feature = "e2e-drivers", target_os = "macos"))]
async fn answered_marks(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    for answered in [true, false] {
        let label = this.update(cx, |app, cx| {
            let view = app.reader.thread.as_mut()?;
            let row = app.mailbox.threads.iter_mut().find(|t| t.id == view.thread_id)?;
            row.answered = answered;
            view.cards.last_mut()?.msg.is_answered = answered;
            cx.notify();
            Some(app.lang.t("已回复"))
        }).map_err(gone)?.ok_or("no selected row and message")?;
        let mut count = 0;
        for _ in 0..30 {
            pause(cx, 50).await;
            count = cx.update(|window, _| super::title_tip::applied(window).iter()
                .filter(|(_, text)| text.as_ref() == label).count()).map_err(gone)?;
            if count == usize::from(answered) * 2 {
                break;
            }
        }
        if count != usize::from(answered) * 2 {
            return Err(format!("answered={answered}: found {count} reply markers in the list and reader"));
        }
    }
    Ok(())
}

/// Replace the sample through the normal sanitizer and background layout queue.
async fn replace_body(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, html: String) -> Step<()> {
    this.update(cx, |app, cx| {
        let mut view = app.reader.thread.take().ok_or("no conversation")?;
        let card = view.cards.last_mut().ok_or("no card")?;
        app.set_card_body(card, html);
        app.reader.thread = Some(view);
        cx.notify();
        Ok::<_, String>(())
    }).map_err(gone)??;
    for _ in 0..150 {
        pause(cx, 30).await;
        if this.update(cx, |app, _| app.primary_card().is_some_and(|c| {
            !c.building && c.body.as_ref().is_some_and(|b| b.borrow().first_painted().is_some())
        })).map_err(gone)? {
            return Ok(());
        }
    }
    Err("replacement body did not paint".into())
}

async fn wide_links(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    let table = |first: &str, last: &str| format!(
        r#"<table width="2400" style="min-width:2400px;width:2400px;table-layout:fixed"><tr>
        <td><a href="{first}">First</a></td>
        <td style="text-align:right"><a href="{last}">Last</a></td></tr></table>"#
    );
    replace_body(this, cx, table(PRICING, BILLING)).await?;
    this.update_in(cx, |app, window, cx| {
        if let Some(handle) = app.primary_card().and_then(|c| c.focus.as_ref()) {
            window.focus(handle, cx);
        }
    }).map_err(gone)?;
    for (key_name, i, href) in [("tab", 0, PRICING), ("tab", 1, BILLING), ("shift-tab", 0, PRICING)] {
        key(cx, key_name).await?;
        on_link(&at(this, cx).await?, i, href)?;
        let (layout, rect, x) = this.update(cx, |app, _| {
            let body = app.primary_card()?.body.as_ref()?.borrow();
            let rect = body.link_ring?.rect;
            let layout = body.doc.reader_layout();
            Some((layout, rect, body.scroll_x()))
        }).map_err(gone)?.ok_or("missing body or link ring")?;
        if !layout.overflows() {
            return Err(format!("wide table should overflow the column: {layout:?}"));
        }
        if rect.x0 < x - 1. || rect.x1 > x + layout.column_width + 1. || (i == 1 && x < 1.) {
            return Err(format!("wide table: link {i} at {rect:?} with scroll {x} in {layout:?}"));
        }
    }
    // Same message, same element positions, different targets: no stale Enter action.
    replace_body(this, cx, table(BILLING, PRICING)).await?;
    let stale = this.update(cx, |app, _| app.reader.link_focus.is_some() || app.link_preview.is_some()).map_err(gone)?;
    if stale {
        return Err("the old link stayed focused after the body changed".into());
    }
    println!("[reader-link-tab-e2e] wide links scroll both ways and replacement clears focus");
    Ok(())
}

async fn quoted_links(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    use super::mail::probe;
    probe::start();
    let html = format!(r#"<p>Reply</p><div class="gmail_quote"><p><a href="{BILLING}">History</a></p></div>"#);
    replace_body(this, cx, html).await?;
    let body = this.update(cx, |app, _| app.primary_card()?.body.clone())
        .map_err(gone)?.ok_or("missing reply body")?;
    for (click, expected) in [(false, false), (true, true), (true, false)] {
        if click {
            probe::click(cx, "reader-quote-toggle").await?;
            pause(cx, 250).await;
        }
        let same = this.update(cx, |app, _| {
            app.primary_card().and_then(|c| c.body.as_ref()).is_some_and(|b| std::rc::Rc::ptr_eq(b, &body))
        }).map_err(gone)?;
        let state = body.borrow();
        let doc = &state.doc;
        let links = doc.focusable_links();
        if !same || !doc.has_quote_marker() || doc.quotes_open() != expected
            || links.len() != usize::from(expected) || links.first().is_some_and(|l| l.href != BILLING)
        {
            return Err(format!("quoted history: expected open {expected}, same body {same}, open {}, links {}", doc.quotes_open(), links.len()));
        }
    }
    println!("[reader-link-tab-e2e] history kept the same body and exposed links only when open");
    Ok(())
}

impl WaftApp {
    pub(super) fn reader_link_tab_e2e(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.mailbox.core.is_some() {
            println!("[reader-link-tab-e2e] FAIL: sample mode only (no --data-dir)");
            std::process::exit(1);
        }
        cx.spawn_in(window, async move |this, cx| match run(&this, cx).await {
            Ok(()) => {
                println!("[reader-link-tab-e2e] PASS");
                std::process::exit(0);
            }
            Err(e) => {
                println!("[reader-link-tab-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}
