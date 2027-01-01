//! `--demo layout-e2e` (with `--data-dir … --seed-large N --size 1280x820`): the columns and
//! the sidebar's moving parts driven as a person does, with clicks, drags and keys sent
//! through the window's own event dispatch (its hit test decides what is under the pointer):
//!
//! - the headers' drag regions: a press on the list's title or the sidebar's header moves the
//!   window; presses on the sidebar toggle, 同步邮箱 and the density button don't;
//! - the sidebar toggle folds and unfolds the sidebar on its spring and saves the fold;
//! - the divider: dragged 60px right, dragged past the reader's room, double-clicked back to
//!   368px (easing there), each width saved in `ui.layout.v1`;
//! - the list's and the letter's scrollbars: the thumb dragged (the pane follows it from
//!   anywhere in the window, and the list's end loads more), let go, and a press beside it;
//! - 切换主题 turns its icon as the theme cycles, and the gear opens Waft 设置, whose page's
//!   scrollbar is dragged as well;
//! - the folder pill moves from the Inbox to 归档邮件 and comes to rest there;
//! - the account popover: Enter presses its first button, Tab takes the focus away;
//! - a label menu's colour grows under the pointer.
//!
//! It ends with the list 400px wide and the sidebar folded, and quits. `--demo
//! layout-e2e-restart` on the same data directory checks the next run opens on both.
//! Each step is printed; `[layout-e2e] PASS` or `[layout-e2e] FAIL: …` (exit 1) at the end.
//! The window's presses are synthetic, so the drag regions count them without moving it.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gpui::{point, px, AsyncWindowContext, Bounds, Context, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Pixels, Point, WeakEntity, Window};

use super::columns::{SYNTHETIC_PRESSES, WINDOW_DRAGS};
use super::mail::probe;
use super::{ThemeChoice, WaftApp, COLLAPSED_SIDEBAR_WIDTH, SIDEBAR_WIDTH};

pub(super) type Step<T> = Result<T, String>;

macro_rules! say {
    ($($arg:tt)*) => { println!("[layout-e2e] {}", format!($($arg)*)) };
}

impl WaftApp {
    pub(super) fn layout_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.mailbox.core.is_none() {
            println!("[layout-e2e] FAIL: needs --data-dir with --seed-large");
            std::process::exit(1);
        }
        probe::start();
        SYNTHETIC_PRESSES.store(true, Ordering::SeqCst);
        let restart = demo == "layout-e2e-restart";
        cx.spawn_in(window, async move |this, cx| {
            let result = if restart { reopened(&this, cx).await } else { run(&this, cx).await };
            match result {
                Ok(()) => {
                    println!("[layout-e2e] PASS");
                    cx.update(|_, cx| cx.quit()).ok();
                }
                Err(e) => {
                    println!("[layout-e2e] FAIL: {e}");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    }
}

pub(super) fn gone(_: anyhow::Error) -> String {
    "the window closed".to_owned()
}

pub(super) async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

pub(super) fn expect<T: PartialEq + std::fmt::Debug>(what: &str, got: T, want: T) -> Step<()> {
    if got == want { Ok(()) } else { Err(format!("{what}: {got:?}, expected {want:?}")) }
}

/// Polls `check` every 10 ms, asking for frames, for up to ten seconds.
async fn wait_until(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, check: impl Fn(&WaftApp) -> bool) -> Step<()> {
    let started = Instant::now();
    loop {
        let done = this
            .update(cx, |app, cx| {
                cx.notify();
                check(app)
            })
            .map_err(gone)?;
        if done {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("timed out: {what}"));
        }
        pause(cx, 10).await;
    }
}

pub(super) fn mouse(cx: &mut AsyncWindowContext, input: PlatformInput) -> Step<()> {
    cx.update(|window, cx| {
        window.dispatch_event(input, cx);
    })
    .map_err(gone)
}

pub(super) fn move_to(at: Point<Pixels>, pressed: Option<MouseButton>) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: pressed, modifiers: Modifiers::default() })
}

pub(super) fn down(at: Point<Pixels>, clicks: usize) -> PlatformInput {
    PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: clicks, first_mouse: false })
}

pub(super) fn up(at: Point<Pixels>, clicks: usize) -> PlatformInput {
    PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: clicks })
}

/// A press there and its release, `clicks` being the click count (2 for a double click's
/// second); the window is drawn first so the hit test is this frame's.
async fn press(cx: &mut AsyncWindowContext, at: Point<Pixels>, clicks: usize) -> Step<()> {
    mouse(cx, move_to(at, None))?;
    pause(cx, 40).await;
    cx.update(|window, cx| window.draw(cx).clear(cx)).map_err(gone)?;
    mouse(cx, down(at, clicks))?;
    mouse(cx, up(at, clicks))?;
    pause(cx, 40).await;
    Ok(())
}

/// A frame drawn, as one comes between a person's press and the pointer's first move.
pub(super) fn frame(cx: &mut AsyncWindowContext) -> Step<()> {
    cx.update(|window, cx| window.draw(cx).clear(cx)).map_err(gone)
}

/// The drag regions' count of presses since `before`.
fn drags_since(before: usize) -> usize {
    WINDOW_DRAGS.load(Ordering::SeqCst) - before
}

/// What `ui.layout.v1` holds now.
fn saved_layout(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<serde_json::Value> {
    let saved = this
        .update(cx, |app, _| app.mailbox.core.as_ref().and_then(|c| c.ui_value("layout.v1").ok().flatten()))
        .map_err(gone)?
        .ok_or("nothing saved in ui.layout.v1")?;
    serde_json::from_str(&saved).map_err(|e| format!("ui.layout.v1 {saved:?}: {e}"))
}

/// A row's middle, as last laid out (the folder pill's record of the rows).
fn row_point(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, key: &str) -> Step<Point<Pixels>> {
    this.update(cx, |app, _| app.sidebar.pill_row(key))
        .map_err(gone)?
        .map(|b| b.center())
        .ok_or_else(|| format!("row {key} is not drawn"))
}

/// A scrolling pane as last laid out: its viewport, how far it can scroll and how far it is.
type Pane = fn(&WaftApp) -> (Bounds<Pixels>, f32, f32);

fn list_pane(app: &WaftApp) -> (Bounds<Pixels>, f32, f32) {
    let list = &app.list_state;
    (list.viewport_bounds(), f32::from(list.max_offset_for_scrollbar().y), -f32::from(list.scroll_px_offset_for_scrollbar().y))
}

fn letter_pane(app: &WaftApp) -> (Bounds<Pixels>, f32, f32) {
    let letter = &app.reader_scroll;
    (letter.bounds(), f32::from(letter.max_offset().y), -f32::from(letter.offset().y))
}

fn settings_pane(app: &WaftApp) -> (Bounds<Pixels>, f32, f32) {
    let page = &app.settings.scroll;
    (page.bounds(), f32::from(page.max_offset().y), -f32::from(page.offset().y))
}

/// Drags the pane's thumb from its top as a person does, pages with a press beside it, and
/// leaves the pane at its top. Returns what it did.
async fn drag_thumb(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, name: &str, pane: Pane) -> Step<String> {
    let read = |cx: &mut AsyncWindowContext| this.update(cx, |app, _| pane(app)).map_err(gone);
    let near = |what: &str, got: f32, want: f32| {
        if (got - want).abs() <= 1.5 { Ok(()) } else { Err(format!("{name}: {what}: scrolled {got}px, expected {want}px")) }
    };
    frame(cx)?;
    let (view, max, offset) = read(cx)?;
    near("before", offset, 0.)?;
    let height = f32::from(view.size.height);
    let thumb = (height * height / (height + max)).max(32.);
    let travel = height - thumb;
    let opened = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    // On the thumb's colour, a little below its top.
    let hold = point(view.right() - px(6.), view.top() + px(10.));
    mouse(cx, move_to(hold, None))?;
    pause(cx, 40).await;
    frame(cx)?;
    mouse(cx, down(hold, 1))?;
    frame(cx)?;
    near("pressed", read(cx)?.2, 0.)?;
    let third = (travel / 3.).floor();
    mouse(cx, move_to(point(hold.x, hold.y + px(third)), Some(MouseButton::Left)))?;
    frame(cx)?;
    near("dragged a third of the way", read(cx)?.2, third / travel * max)?;
    // The pointer may leave the bar sideways.
    let half = (travel / 2.).floor();
    let aside = point(hold.x - px(120.), hold.y + px(half));
    mouse(cx, move_to(aside, Some(MouseButton::Left)))?;
    frame(cx)?;
    let dragged = read(cx)?.2;
    near("dragged halfway, the pointer off the bar", dragged, half / travel * max)?;
    mouse(cx, up(aside, 1))?;
    frame(cx)?;
    mouse(cx, move_to(point(aside.x, aside.y + px(80.)), None))?;
    frame(cx)?;
    near("let go", read(cx)?.2, dragged)?;
    expect(&format!("{name}: the conversation stays the one open"), this.update(cx, |app, _| app.selected.clone()).map_err(gone)?, opened)?;

    // Back up past the top, with a release that never reached the window.
    let (_, max, offset) = read(cx)?;
    let hold = point(hold.x, view.top() + px(offset / max * travel + 10.));
    mouse(cx, move_to(hold, None))?;
    frame(cx)?;
    mouse(cx, down(hold, 1))?;
    frame(cx)?;
    mouse(cx, move_to(point(hold.x, view.top() - px(40.)), Some(MouseButton::Left)))?;
    frame(cx)?;
    near("dragged past the top", read(cx)?.2, 0.)?;
    mouse(cx, move_to(point(hold.x, view.top() + px(200.)), None))?;
    frame(cx)?;
    near("moved with no button down", read(cx)?.2, 0.)?;

    // Beside the thumb: most of a pane down, then back.
    let foot = point(hold.x, view.bottom() - px(4.));
    press(cx, foot, 1).await?;
    frame(cx)?;
    let paged = read(cx)?.2;
    near("a press below the thumb", paged, (height * 0.875).min(max))?;
    this.update(cx, |app, cx| {
        app.list_state.scroll_to(gpui::ListOffset::default());
        app.reader_scroll.set_offset(point(px(0.), px(0.)));
        app.settings.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }).map_err(gone)?;
    frame(cx)?;
    Ok(format!("{name} {dragged:.0} of {max:.0}px, paged {paged:.0}px"))
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    if !super::list::list_settles(this, cx, Duration::from_secs(20)).await {
        return Err("the list did not settle".into());
    }
    let width = this.update(cx, |app, _| app.layout.viewport.width).map_err(gone)?;
    if app_narrow(this, cx)? {
        return Err(format!("the window is {width}px wide, too narrow for the divider"));
    }
    say!("start: {width}px wide");

    // ---------------------------------------------------------------- drag regions
    let before = WINDOW_DRAGS.load(Ordering::SeqCst);
    let title = point(px(SIDEBAR_WIDTH + 30.), px(26.));
    press(cx, title, 1).await?;
    expect("a press on the list's title moves the window", drags_since(before), 1)?;
    // The header's row beside the toggle (on Windows and Linux the account button fills it).
    if cfg!(target_os = "macos") {
        press(cx, point(px(120.), px(20.)), 1).await?;
    } else {
        press(cx, point(px(SIDEBAR_WIDTH - 4.), px(4.)), 1).await?;
    }
    expect("a press on the sidebar's header moves the window", drags_since(before), 2)?;
    // 同步邮箱 and the density button: the press alone (no click), let go elsewhere.
    for name in ["list-sync", "list-density"] {
        let at = probe::bounds(cx, name, 10).await?.center();
        mouse(cx, move_to(at, None))?;
        mouse(cx, down(at, 1))?;
        mouse(cx, up(point(px(width - 10.), px(400.)), 1))?;
        pause(cx, 40).await;
        expect(&format!("a press on {name} stays the button's"), drags_since(before), 2)?;
    }
    let density = this.update(cx, |app, _| app.settings.values.list_density.clone()).map_err(gone)?;
    probe::click(cx, "list-density").await?;
    wait_until(this, cx, "the density to change", |app| app.settings.values.list_density != density).await?;
    probe::click(cx, "list-density").await?;
    wait_until(this, cx, "the density back", |app| app.settings.values.list_density == density).await?;
    expect("clicks on the density button stay its own", drags_since(before), 2)?;
    say!("drag regions: the list's title and the sidebar's header move the window; 同步邮箱, the density button and the toggle keep their presses");

    // ---------------------------------------------------------------- the sidebar's fold
    let clicked = Instant::now();
    probe::click(cx, "sidebar-toggle").await?;
    expect("a click on the toggle stays its own", drags_since(before), 2)?;
    expect("folded", this.update(cx, |app, _| app.sidebar_collapsed).map_err(gone)?, true)?;
    // 60ms after it set off by the clock, whenever the frames come (a slow runner may draw
    // none then).
    wait_until(this, cx, "the sidebar to set off", |app| app.layout.columns.sidebar_set_off(Duration::ZERO).is_some_and(|(at, _)| at >= clicked)).await?;
    let (_, mid) = this.update(cx, |app, _| app.layout.columns.sidebar_set_off(Duration::from_millis(60))).map_err(gone)?.ok_or("no fold")?;
    if !(mid > COLLAPSED_SIDEBAR_WIDTH && mid < SIDEBAR_WIDTH) {
        return Err(format!("60ms into the fold the sidebar is {mid}px, not on its way"));
    }
    wait_until(this, cx, "the sidebar to come to rest", |app| app.layout.columns.sidebar_still() && app.sidebar_width() == COLLAPSED_SIDEBAR_WIDTH).await?;
    expect("the fold saved", saved_layout(this, cx)?.get("sidebarCollapsed").cloned(), Some(serde_json::json!(true)))?;
    probe::click(cx, "sidebar-toggle").await?;
    wait_until(this, cx, "the sidebar to unfold", |app| !app.sidebar_collapsed && app.layout.columns.sidebar_still() && app.sidebar_width() == SIDEBAR_WIDTH).await?;
    expect("unfolded and saved", saved_layout(this, cx)?.get("sidebarCollapsed").cloned(), Some(serde_json::json!(false)))?;
    say!("sidebar: folded through {mid:.1}px to {COLLAPSED_SIDEBAR_WIDTH}px and back, saved each time");

    // ---------------------------------------------------------------- the divider
    let seam = probe::bounds(cx, "list-divider", 10).await?.center();
    expect("the divider sits on the seam", f32::from(seam.x), SIDEBAR_WIDTH + 368.)?;
    mouse(cx, move_to(seam, None))?;
    pause(cx, 200).await;
    let shown = this.update(cx, |app, _| app.layout.columns.line_state()).map_err(gone)?;
    expect("the line shows under the pointer (opacity, grown)", shown, (1., 0.))?;
    mouse(cx, down(seam, 1))?;
    frame(cx)?;
    let moved = point(seam.x + px(60.), seam.y);
    mouse(cx, move_to(moved, Some(MouseButton::Left)))?;
    pause(cx, 200).await;
    let dragging = this.update(cx, |app, cx| {
        cx.notify();
        (app.list_pane_width(), app.layout.columns.line_state())
    }).map_err(gone)?;
    expect("dragged 60px: the list follows, the line long and accent", dragging, (428., (1., 1.)))?;
    mouse(cx, up(moved, 1))?;
    pause(cx, 40).await;
    expect("let go: kept", this.update(cx, |app, _| app.list_width).map_err(gone)?, 428.)?;
    expect("and saved", saved_layout(this, cx)?.get("listWidth").cloned(), Some(serde_json::json!(428)))?;
    // Past the reader's room: 1280 - 220 - 440.
    let at = probe::bounds(cx, "list-divider", 10).await?.center();
    mouse(cx, move_to(at, None))?;
    mouse(cx, down(at, 1))?;
    frame(cx)?;
    let far = point(px(width - 5.), at.y);
    mouse(cx, move_to(far, Some(MouseButton::Left)))?;
    mouse(cx, up(far, 1))?;
    pause(cx, 40).await;
    let max = width - SIDEBAR_WIDTH - 440.;
    expect("dragged past the reader's room: as wide as it leaves", this.update(cx, |app, _| app.list_width).map_err(gone)?, max)?;
    // A double click puts it back to 368px, easing there.
    let at = probe::bounds(cx, "list-divider", 10).await?.center();
    let clicked = Instant::now();
    press(cx, at, 1).await?;
    mouse(cx, down(at, 2))?;
    mouse(cx, up(at, 2))?;
    // 50ms after it began easing by the clock, whenever the frames come.
    wait_until(this, cx, "the list to begin easing back", |app| app.layout.columns.reset_set_off(Duration::ZERO).is_some_and(|(at, _)| at >= clicked)).await?;
    let (_, easing) = this.update(cx, |app, _| app.layout.columns.reset_set_off(Duration::from_millis(50))).map_err(gone)?.ok_or("no reset")?;
    if !(easing < max && easing > 368.) {
        return Err(format!("50ms into the reset the list is {easing}px"));
    }
    wait_until(this, cx, "the list back at 368px", |app| app.list_pane_width() == 368.).await?;
    expect("reset saved", saved_layout(this, cx)?.get("listWidth").cloned(), Some(serde_json::json!(368)))?;
    expect("no press on the divider moved the window", drags_since(before), 2)?;
    say!("divider: 368 → 428 → {max} → (double click, {easing:.1} on the way) 368, each saved");

    // ---------------------------------------------------------------- the scrollbars
    let list = drag_thumb(this, cx, "the list", list_pane).await?;
    // To its end, where it loads the next page as scrolling there does.
    let loaded = this.update(cx, |app, _| app.mailbox.threads.len()).map_err(gone)?;
    let (view, _, _) = this.update(cx, |app, _| list_pane(app)).map_err(gone)?;
    let hold = point(view.right() - px(6.), view.top() + px(10.));
    mouse(cx, move_to(hold, None))?;
    frame(cx)?;
    mouse(cx, down(hold, 1))?;
    frame(cx)?;
    let foot = point(hold.x, view.bottom());
    mouse(cx, move_to(foot, Some(MouseButton::Left)))?;
    wait_until(this, cx, "the list dragged to its end to load more", |app| app.mailbox.threads.len() > loaded).await?;
    mouse(cx, up(foot, 1))?;
    let more = this.update(cx, |app, cx| {
        app.list_state.scroll_to(gpui::ListOffset::default());
        cx.notify();
        app.mailbox.threads.len()
    }).map_err(gone)?;
    // The first conversation whose letter is longer than the reader.
    let ids: Vec<String> = this.update(cx, |app, _| app.mailbox.threads.iter().take(40).map(|t| t.id.clone()).collect()).map_err(gone)?;
    let mut letter = None;
    for id in ids {
        this.update(cx, |app, cx| {
            app.select_thread(&id);
            cx.notify();
        }).map_err(gone)?;
        wait_until(this, cx, "a letter to be laid out", |app| app.first_body_painted()).await?;
        // Its pictures and the cards' heights settle within a few frames.
        pause(cx, 300).await;
        frame(cx)?;
        if this.update(cx, |app, _| letter_pane(app).1).map_err(gone)? > 200. {
            letter = Some(drag_thumb(this, cx, "the letter", letter_pane).await?);
            break;
        }
    }
    let letter = letter.ok_or("no letter is longer than the reader")?;
    expect("no press on a scrollbar moved the window", drags_since(before), 2)?;
    say!("scrollbars: dragged {list}; to its end {loaded} → {more} conversations; {letter}");

    // ---------------------------------------------------------------- footer
    let theme = this.update(cx, |app, _| app.theme_choice).map_err(gone)?;
    let next = |c: ThemeChoice| match c {
        ThemeChoice::System => ThemeChoice::Light,
        ThemeChoice::Light => ThemeChoice::Dark,
        ThemeChoice::Dark => ThemeChoice::System,
    };
    let clicked = Instant::now();
    probe::click(cx, "theme").await?;
    expect("切换主题: the next theme", this.update(cx, |app, _| app.theme_choice == next(theme)).map_err(gone)?, true)?;
    // The icon's turn as it began, whenever the frames come (a slow runner may draw none
    // while it turns).
    wait_until(this, cx, "the icon to turn", |app| app.sidebar.theme_turned().is_some_and(|(_, _, at)| at >= clicked)).await?;
    let turned = this.update(cx, |app, _| app.sidebar.theme_turned().map(|(from, to, _)| (from, to))).map_err(gone)?;
    expect("切换主题: its icon turning from the old theme's to the new one's", turned == Some((theme, next(theme))), true)?;
    wait_until(this, cx, "the icon to settle", |app| !app.sidebar.theme_turning()).await?;
    probe::click(cx, "theme").await?;
    probe::click(cx, "theme").await?;
    wait_until(this, cx, "the theme back", |app| app.theme_choice == theme).await?;
    probe::click(cx, "settings").await?;
    wait_until(this, cx, "Waft 设置 to open", |app| app.settings.open).await?;
    // Once it has come to rest at its full size.
    pause(cx, 600).await;
    let page = drag_thumb(this, cx, "the settings page", settings_pane).await?;
    expect("设置 stays open under its scrollbar's drag", this.update(cx, |app, _| app.settings.open).map_err(gone)?, true)?;
    probe::key(cx, "escape").await?;
    wait_until(this, cx, "Waft 设置 to close", |app| !app.settings.open).await?;
    say!("footer: 切换主题 cycled the theme with its icon turning; the gear opened 设置, its scrollbar dragged: {page}");

    // ---------------------------------------------------------------- the folder pill
    let inbox_row = this.update(cx, |app, _| app.sidebar.pill_row("nav-inbox")).map_err(gone)?.ok_or("row nav-inbox is not drawn")?;
    let archive_row = this.update(cx, |app, _| app.sidebar.pill_row("nav-archive")).map_err(gone)?.ok_or("row nav-archive is not drawn")?;
    let pressed = std::time::Instant::now();
    press(cx, archive_row.center(), 1).await?;
    // The click opens 归档邮件 and the pill follows it when the sidebar is next drawn. A busy
    // runner may not have drawn that frame within the press's 40ms.
    wait_until(this, cx, "归档邮件 open", |app| app.folder == "archive").await?;
    frame(cx)?;
    let (key, _) = this.update(cx, |app, cx| {
        cx.notify();
        app.sidebar.pill_state()
    }).map_err(gone)?;
    expect("the pill's row", key.as_deref(), Some("nav-archive"))?;
    // Where it set off from, as the pill recorded it when it changed rows (a slow runner may
    // draw the next frame when the spring has nearly arrived): the Inbox's row, straight
    // above, and the springs there at that moment.
    let (set_off, (dx, dy, dw), at) = this.update(cx, |app, _| app.sidebar.pill_set_off()).map_err(gone)?.ok_or("the pill never set off")?;
    let above = f32::from(inbox_row.origin.y - archive_row.origin.y);
    if set_off < pressed || dx != 0. || dw != 0. || dy >= 0. || (dy - above).abs() > 0.5 || at != (dx, dy, dw) {
        return Err(format!("the pill should set off from the Inbox {above}px above: {dx}, {dy}, {dw} (springs at {at:?})"));
    }
    wait_until(this, cx, "the pill at rest", |app| app.sidebar.pill_state().1 == (0., 0., 0.)).await?;
    let inbox = row_point(this, cx, "nav-inbox")?;
    press(cx, inbox, 1).await?;
    wait_until(this, cx, "the pill back in the Inbox", |app| app.sidebar.pill_state() == (Some("nav-inbox".into()), (0., 0., 0.))).await?;
    say!("pill: from the Inbox to 归档邮件 ({dy:.1}px above as it set off) and back");

    // ---------------------------------------------------------------- the account popover
    let scope = this.update(cx, |app, _| app.mailbox.accounts.first().map(|a| a.id.clone())).map_err(gone)?.ok_or("no mailbox")?;
    this.update_in(cx, |app, window, cx| app.select_account(Some(scope.clone()), window, cx)).map_err(gone)?;
    probe::click(cx, "account-button").await?;
    wait_until(this, cx, "the popover", |app| app.sidebar.account_menu_open()).await?;
    probe::key(cx, "enter").await?;
    let unified = this.update(cx, |app, _| (app.sidebar.account_menu_open(), app.sidebar.active_account.clone())).map_err(gone)?;
    expect("Enter presses the first button: 全部邮箱, closed", unified, (false, None))?;
    probe::click(cx, "account-button").await?;
    wait_until(this, cx, "the popover again", |app| app.sidebar.account_menu_open()).await?;
    probe::key(cx, "tab").await?;
    probe::key(cx, "enter").await?;
    expect("after Tab, Enter presses nothing", this.update(cx, |app, _| app.sidebar.account_menu_open()).map_err(gone)?, true)?;
    probe::key(cx, "escape").await?;
    expect("Esc closes it", this.update(cx, |app, _| app.sidebar.account_menu_open()).map_err(gone)?, false)?;
    say!("popover: Enter chose 全部邮箱; after Tab Enter did nothing; Esc closed it");

    // ---------------------------------------------------------------- a label's colours
    // In its own mailbox, where its tree shows open.
    let (label, account) = this.update(cx, |app, _| {
        app.mailbox.folders.iter().find(|f| f.role == "label" && !f.is_hidden).map(|f| (f.id.clone(), f.account_id.clone()))
    }).map_err(gone)?.ok_or("no label")?;
    this.update_in(cx, |app, window, cx| app.select_account(Some(account.clone()), window, cx)).map_err(gone)?;
    pause(cx, 150).await;
    let at = row_point(this, cx, &format!("label-{label}"))?;
    this.update_in(cx, |app, window, cx| app.sidebar_label_menu(&label, at, window, cx)).map_err(gone)?;
    let swatch = probe::bounds(cx, "swatch-0", 10).await?.center();
    mouse(cx, move_to(swatch, None))?;
    pause(cx, 60).await;
    let growing = this.update(cx, |app, cx| {
        cx.notify();
        app.sidebar.swatch_scale(0)
    }).map_err(gone)?;
    wait_until(this, cx, "the colour at 110%", |app| app.sidebar.swatch_scale(0) == 1.1).await?;
    mouse(cx, move_to(point(swatch.x, swatch.y + px(200.)), None))?;
    wait_until(this, cx, "the colour back", |app| app.sidebar.swatch_scale(0) == 1.).await?;
    probe::key(cx, "escape").await?;
    say!("label menu: the first colour grew to 110% under the pointer ({growing:.3} after 60ms) and back");

    // ---------------------------------------------------------------- left for the next run
    let at = probe::bounds(cx, "list-divider", 10).await?.center();
    mouse(cx, move_to(at, None))?;
    mouse(cx, down(at, 1))?;
    frame(cx)?;
    let to = point(px(SIDEBAR_WIDTH + 400.), at.y);
    mouse(cx, move_to(to, Some(MouseButton::Left)))?;
    mouse(cx, up(to, 1))?;
    probe::click(cx, "sidebar-toggle").await?;
    let left = saved_layout(this, cx)?;
    expect("left for the next run", (left.get("listWidth").cloned(), left.get("sidebarCollapsed").cloned()), (Some(serde_json::json!(400)), Some(serde_json::json!(true))))?;
    say!("left: list 400px, sidebar folded");
    Ok(())
}

fn app_narrow(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<bool> {
    this.update(cx, |app, _| app.narrow()).map_err(gone)
}

/// The next run on the same data directory: it opens on the saved width and fold.
async fn reopened(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    if !super::list::list_settles(this, cx, Duration::from_secs(20)).await {
        return Err("the list did not settle".into());
    }
    pause(cx, 100).await;
    let opened = this.update(cx, |app, cx| {
        cx.notify();
        (app.list_width, app.sidebar_collapsed, app.sidebar_width(), app.list_pane_width())
    }).map_err(gone)?;
    expect("reopened (list width, folded, sidebar, list drawn)", opened, (400., true, COLLAPSED_SIDEBAR_WIDTH, 400.))?;
    say!("reopened: list 400px, sidebar folded at {COLLAPSED_SIDEBAR_WIDTH}px without moving");
    Ok(())
}
