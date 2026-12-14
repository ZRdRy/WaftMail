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
