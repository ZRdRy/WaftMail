//! `--demo multiselect-e2e` (with `--data-dir … --seed-large N --size 1280x820`): ticking
//! conversations with the mouse and the keyboard as a person does (clicks and keys sent
//! through the window), the batch bar's 标为已读 / 归档 / 移至废纸篓 each undone from its toast,
//! with the database read after every step (read only: `get_thread_detail`), then the window
//! resized from 1280 through 963 and 740 to 600 with the layout checked at each width. Each
//! step is printed; it ends with `[multiselect-e2e] PASS` and quits, or prints
//! `[multiselect-e2e] FAIL: …` and exits with 1. tests/multiselect_e2e.rs runs it.

use std::time::{Duration, Instant};

use gpui::{px, size, AsyncWindowContext, Context, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Point, Pixels, WeakEntity, Window};
use waftmail_core::Core;

use super::layout::{search_pill, Pane, SearchPill};
use super::menu::Entry;
use super::multiselect::TabStop;
use super::MenuAction;
use crate::model::ThreadAction;
use super::list::list_settles;
use super::{Row, WaftApp};

type Step<T> = Result<T, String>;

macro_rules! say {
    ($($arg:tt)*) => { println!("[multiselect-e2e] {}", format!($($arg)*)) };
}

impl WaftApp {
    pub(super) fn multiselect_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else {
            println!("[multiselect-e2e] FAIL: needs --data-dir with --seed-large");
            std::process::exit(1);
        };
        cx.spawn_in(window, async move |this, cx| match run(&this, core, cx).await {
            Ok(()) => {
                println!("[multiselect-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[multiselect-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

fn gone(_: anyhow::Error) -> String {
    "the window closed".to_owned()
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Polls `check` every 10 ms (asking for frames meanwhile) for up to ten seconds.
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

fn expect<T: PartialEq + std::fmt::Debug>(what: &str, got: T, want: T) -> Step<()> {
    if got == want { Ok(()) } else { Err(format!("{what}: {got:?}, expected {want:?}")) }
}

fn modifiers(shift: bool, platform: bool) -> Modifiers {
    Modifiers { shift, platform, ..Default::default() }
}

/// A click as the system sends it: the pointer moved there, pressed and released.
pub(super) async fn click(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, at: Point<Pixels>, m: Modifiers) -> Step<()> {
    // Through the window, not inside an update of the app (whose handlers update it).
    let _ = this;
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: m }), cx);
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: m, click_count: 1, first_mouse: false }),
            cx,
        );
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: m, click_count: 1 }), cx);
    })
    .map_err(gone)?;
    pause(cx, 40).await;
    Ok(())
}

/// Keys pressed through the window's key bindings.
pub(super) async fn keys(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, keys: &[&'static str]) -> Step<()> {
    for key in keys {
        let stroke = Keystroke::parse(key).map_err(|e| format!("{key}: {e}"))?;
        let _ = this;
        cx.update(|window, cx| window.dispatch_keystroke(stroke, cx)).map_err(gone)?;
        pause(cx, 40).await;
    }
    Ok(())
}

/// The left button pressed (`down`) or let go there, alone.
async fn press(cx: &mut AsyncWindowContext, at: Point<Pixels>, down: bool) -> Step<()> {
    let m = Modifiers::default();
    cx.update(|window, cx| {
        if down {
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: m }), cx);
            window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: m, click_count: 1, first_mouse: false }), cx);
        } else {
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: m, click_count: 1 }), cx);
        }
    })
    .map_err(gone)?;
    Ok(())
}

/// A right click there, as the system sends it.
pub(super) async fn right_click(cx: &mut AsyncWindowContext, at: Point<Pixels>) -> Step<()> {
    let m = Modifiers::default();
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: m }), cx);
        window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, modifiers: m, click_count: 1, first_mouse: false }), cx);
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: at, modifiers: m, click_count: 1 }), cx);
    })
    .map_err(gone)?;
    pause(cx, 120).await;
    Ok(())
}

/// The open menu's first entry (its label, or the first item's) and, for the item doing
/// `action` to conversations, its index and the conversations it does it to.
fn menu_item(app: &WaftApp, action: ThreadAction) -> Option<(String, Option<(usize, Vec<String>)>)> {
    let menu = app.menu.as_ref()?;
    let first = match menu.entries.first()? {
        Entry::Label(l) => l.clone(),
        Entry::Item(i) => i.label.clone(),
        Entry::Separator => String::new(),
    };
    let item = menu.entries.iter().enumerate().find_map(|(ix, e)| match e {
        Entry::Item(i) => match &i.action {
            MenuAction::Thread(ids, a) if *a == action => Some((ix, ids.clone())),
            _ => None,
        },
        _ => None,
    });
    Some((first, item))
}

/// The menu's item `ix` chosen from the keyboard: ↓ until it is highlighted, then Return.
pub(super) async fn choose(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, ix: usize) -> Step<()> {
    for _ in 0..24 {
        if this.update(cx, |app, _| app.menu.as_ref().and_then(|m| m.highlighted)).map_err(gone)? == Some(ix) {
            return keys(this, cx, &["enter"]).await;
        }
        keys(this, cx, &["down"]).await?;
    }
    Err(format!("the menu's item {ix} was never highlighted"))
}

/// Where the keyboard focus is among the window's tab stops (None: nothing focused), and
/// whether the window's own focus holds it then (a row's, or nothing's).
fn stop(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<(Option<TabStop>, bool)> {
    this.update_in(cx, |app, window, _| (app.tab_stop(window), app.focus.is_focused(window))).map_err(gone)
}

/// Where a row is drawn: its bounds in the window.
pub(super) fn row_bounds(app: &WaftApp, id: &str) -> Option<gpui::Bounds<Pixels>> {
    let ix = app.rows.iter().position(|r| matches!(r, Row::Thread(i) if app.mailbox.threads.get(*i).is_some_and(|t| t.id == id)))?;
    app.list_state.bounds_for_item(ix)
}

/// The row scrolled into view (as a person scrolls to it), and its bounds once drawn there.
pub(super) async fn shown_row(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, id: &str) -> Step<gpui::Bounds<Pixels>> {
    // A completed move can replace the Inbox rows before the virtual list
    // measures them. Wait for a frame and look up the same thread again,
    // since a refresh may also have changed its index in the meantime.
    let mut previous = None;
    for _ in 0..12 {
        let painted = std::rc::Rc::new(std::cell::Cell::new(false));
        let bounds = this.update_in(cx, |app, window, cx| {
            let viewport = app.list_state.viewport_bounds();
            let visible = row_bounds(app, id).filter(|b| viewport.contains(&b.center()));
            if visible.is_none() {
                let ix = app.rows.iter().position(|r| matches!(r, Row::Thread(i) if app.mailbox.threads.get(*i).is_some_and(|t| t.id == id)));
                if let Some(ix) = ix {
                    app.list_state.scroll_to_reveal_item(ix);
                }
            }
            let painted = painted.clone();
            window.on_next_frame(move |_, _| painted.set(true));
            cx.notify();
            visible
        }).map_err(gone)?;
        // The virtual list can measure a row before updating its mouse hitbox.
        // Wait for its centre to remain inside the viewport across painted frames.
        if let Some(stable) = bounds.filter(|_| bounds == previous) {
            return Ok(stable);
        }
        previous = bounds;
        wait_until(this, cx, &format!("row {id} to be drawn"), |_| painted.get()).await?;
    }
    Err(format!("row {id} didn't settle in the viewport"))
}

/// A point in the row's text, clear of its avatar and its hover actions.
pub(super) async fn row_point(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, id: &str) -> Step<Point<Pixels>> {
    let b = shown_row(this, cx, id).await?;
    Ok(gpui::point(b.left() + px(120.), b.top() + b.size.height / 2.))
}

/// The middle of the row's avatar: `pl-1.5`, the 10px dot gutter and the 8px gap, then the
/// 28px circle 2px below the card's `py-2` (inside the wrapper's 1.5px).
async fn avatar_point(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, id: &str) -> Step<Point<Pixels>> {
    let b = shown_row(this, cx, id).await?;
    Ok(gpui::point(b.left() + px(6. + 10. + 8. + 14.), b.top() + px(1.5 + 8. + 2. + 14.)))
}

pub(super) async fn bar_button(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, id: &'static str) -> Step<Point<Pixels>> {
    wait_until(this, cx, "the batch bar to finish coming in", |app| !app.multi.bar.moving(Instant::now())).await?;
    let b = this.update(cx, |app, _| app.multi.bar.buttons.borrow().get(id).copied()).map_err(gone)?.ok_or_else(|| format!("{id} isn't drawn"))?;
    Ok(b.center())
}

fn ticked(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<Vec<String>> {
    this.update(cx, |app, _| app.multi.selection.ids().to_vec()).map_err(gone)
}

/// The stored flags of each conversation: (unread, in the Inbox, archived, in the Trash).
async fn stored(core: &Core, cx: &mut AsyncWindowContext, ids: &[String]) -> Step<Vec<(bool, bool, bool, bool)>> {
    let (core, ids) = (core.clone(), ids.to_vec());
    cx.background_executor()
        .spawn(async move {
            ids.iter()
                .map(|id| match core.get_thread_detail(id, false) {
                    Ok(Some(d)) => Ok((d.summary.is_unread, d.summary.in_inbox, d.summary.is_archived, d.summary.is_trash)),
                    Ok(None) => Err(format!("{id} isn't stored")),
                    Err(e) => Err(format!("{id}: {e}")),
                })
                .collect()
        })
        .await
}

/// Opening a conversation marks it read (标记已读 on opening, on by default): waits for that
/// write, then reads the baseline the later steps compare with again.
async fn opened(this: &WeakEntity<WaftApp>, core: &Core, cx: &mut AsyncWindowContext, id: &str, ids: &[String], baseline: &mut Vec<(bool, bool, bool, bool)>) -> Step<()> {
    let marks = this.update(cx, |app, _| app.settings.values.mark_read_on_open).map_err(gone)?;
    let started = Instant::now();
    while marks && stored(core, cx, &[id.to_owned()]).await?[0].0 {
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("{id} was opened but not marked read"));
        }
        pause(cx, 20).await;
    }
    *baseline = stored(core, cx, ids).await?;
    Ok(())
}

/// The stored flags once every one passes `done` (or after ten seconds): the action's write
/// runs in the background after the click.
async fn stored_when(core: &Core, cx: &mut AsyncWindowContext, ids: &[String], done: impl Fn(&(bool, bool, bool, bool)) -> bool) -> Step<Vec<(bool, bool, bool, bool)>> {
    let started = Instant::now();
    loop {
        let now = stored(core, cx, ids).await?;
        if now.iter().all(&done) || started.elapsed() > Duration::from_secs(10) {
            return Ok(now);
        }
        pause(cx, 20).await;
    }
}

/// Waits (up to ten seconds) for the database to hold `want`: an undo is written after its
/// toast's button is pressed, in the background.
async fn wait_for_stored(core: &Core, cx: &mut AsyncWindowContext, ids: &[String], want: &[(bool, bool, bool, bool)]) -> Step<()> {
    let started = Instant::now();
    while stored(core, cx, ids).await? != want {
        if started.elapsed() > Duration::from_secs(10) {
            break;
        }
        pause(cx, 20).await;
    }
    Ok(())
}

/// The newest toast's 撤销, pressed.
async fn undo(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    let label = this.update_in(cx, |app, window, cx| app.press_newest_toast_action(window, cx)).map_err(gone)?;
    expect("the toast's action", label.as_deref(), Some("撤销"))?;
    pause(cx, 100).await;
    Ok(())
}

async fn settle(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str) -> Step<()> {
    if list_settles(this, cx, Duration::from_secs(20)).await {
        pause(cx, 60).await;
        Ok(())
    } else {
        Err(format!("the list did not settle: {what}"))
    }
}

/// What the layout is at a window width.
#[derive(Debug, PartialEq)]
struct Layout {
    width: f32,
    narrow: bool,
    sidebar_folded: bool,
    list: f32,
    pane: Option<Pane>,
    search: SearchPill,
    flow_text: bool,
}

fn layout(app: &WaftApp) -> Layout {
    let narrow = app.narrow();
    Layout {
        width: app.layout.viewport.width,
        narrow,
        sidebar_folded: app.sidebar_collapsed,
        list: app.list_pane_width(),
        pane: narrow.then(|| app.layout.pane.wanted()),
        search: search_pill(app.reader_width()),
        flow_text: app.flow_button_text(),
    }
}

async fn resize(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, width: f32) -> Step<Layout> {
    let _ = this;
    cx.update(|window, _| window.resize(size(px(width), px(820.)))).map_err(gone)?;
    // AppKit resizes on the next turn of the run loop; the layout follows as it draws.
    let started = Instant::now();
    loop {
        pause(cx, 50).await;
        let (drawn, shown, still) = this.update_in(cx, |app, window, cx| {
            cx.notify();
            // The sidebar folds on its spring (app/columns.rs): measured once it is at rest.
            (app.layout.viewport.width, f32::from(window.viewport_size().width), app.layout.columns.sidebar_still())
        })
        .map_err(gone)?;
        if drawn == shown && still && started.elapsed() > Duration::from_millis(300) {
            break;
        }
        if started.elapsed() > Duration::from_secs(5) {
            return Err(format!("the window did not resize to {width}"));
        }
    }
    let shown = this.update(cx, |app, _| layout(app)).map_err(gone)?;
    say!("at {width}px: {shown:?}");
    Ok(shown)
}

async fn run(this: &WeakEntity<WaftApp>, core: Core, cx: &mut AsyncWindowContext) -> Step<()> {
    settle(this, cx, "the Inbox").await?;
    let ids: Vec<String> = this.update(cx, |app, _| app.visible_ids().into_iter().take(12).collect()).map_err(gone)?;
    if ids.len() < 12 {
        return Err(format!("only {} conversations in the Inbox", ids.len()));
    }
    let mut before_all = stored(&core, cx, &ids).await?;
    say!("start: {} conversations listed, first 12 stored as {before_all:?}", ids.len());

    // ---------------------------------------------------------------- ticking with the mouse
    let at = row_point(this, cx, &ids[0]).await?;
    click(this, cx, at, Modifiers::default()).await?;
    expect("a plain click opens", this.update(cx, |app, _| app.selected.clone()).map_err(gone)?, Some(ids[0].clone()))?;
    opened(this, &core, cx, &ids[0], &ids, &mut before_all).await?;
    expect("a plain click ticks nothing", ticked(this, cx)?, vec![])?;

    let at = row_point(this, cx, &ids[2]).await?;
    click(this, cx, at, modifiers(false, true)).await?;
    expect("⌘-click ticks", ticked(this, cx)?, vec![ids[2].clone()])?;
    expect("⌘-click leaves the open one", this.update(cx, |app, _| app.selected.clone()).map_err(gone)?, Some(ids[0].clone()))?;

    let at = row_point(this, cx, &ids[5]).await?;
    click(this, cx, at, modifiers(true, false)).await?;
    expect("Shift-click picks the range from the last ticked", ticked(this, cx)?, ids[2..=5].to_vec())?;

    let at = row_point(this, cx, &ids[3]).await?;
    click(this, cx, at, modifiers(false, true)).await?;
    expect("⌘-click unticks", ticked(this, cx)?, vec![ids[2].clone(), ids[4].clone(), ids[5].clone()])?;

    // Shift on the avatar: from the last one ticked or unticked (3) to 7, on top of the rest.
    let at = avatar_point(this, cx, &ids[7]).await?;
    click(this, cx, at, modifiers(true, false)).await?;
    expect("Shift-click on the avatar", ticked(this, cx)?, ids[2..=7].to_vec())?;
    // The avatar held: 95% (`active:scale-95`, 150 ms); let go over it, back to its size, and
    // that click ticks.
    let at = avatar_point(this, cx, &ids[9]).await?;
    press(cx, at, true).await?;
    pause(cx, 300).await;
    let held = this.update(cx, |app, _| app.multi.avatar_scale(&ids[9], Instant::now())).map_err(gone)?;
    press(cx, at, false).await?;
    pause(cx, 300).await;
    let let_go = this.update(cx, |app, _| app.multi.avatar_scale(&ids[9], Instant::now())).map_err(gone)?;
    let round = |v: f32| (v * 1000.).round() / 1000.;
    expect("the avatar held, then let go (its scale)", (round(held), round(let_go)), (0.95, 1.))?;
    // `title="多选"`: AppKit's own tool tip over each avatar drawn (app/title_tip.rs).
    #[cfg(all(feature = "e2e-drivers", target_os = "macos"))]
    {
        let tips = cx.update(|window, _| super::title_tip::applied(window)).map_err(gone)?;
        let over = tips.iter().filter(|(b, text)| text.as_ref() == this.update(cx, |app, _| app.lang.t("多选")).unwrap_or_default() && b.contains(&at)).count();
        expect("多选 is a system tool tip over the avatar", over, 1)?;
    }
    let mut want = ids[2..=7].to_vec();
    want.push(ids[9].clone());
    expect("a click on the avatar ticks", ticked(this, cx)?, want.clone())?;
    let (shows, count) = this.update(cx, |app, _| (app.multi.bar.visible(Instant::now()), app.multi.bar_count())).map_err(gone)?;
    expect("the batch bar and its count", (shows, count), (true, 7))?;
    expect("nothing stored changed by ticking", stored(&core, cx, &ids).await?, before_all.clone())?;
    say!("ticked with the mouse: {} conversations", want.len());

    // ---------------------------------------------------------------- 标为已读 / 未读, undone
    let any_unread = want.iter().any(|id| before_all[ids.iter().position(|x| x == id).unwrap_or(0)].0);
    let at = bar_button(this, cx, "batch-read").await?;
    click(this, cx, at, Modifiers::default()).await?;
    let after = stored_when(&core, cx, &want, |f| f.0 != any_unread).await?;
    if after.iter().any(|f| f.0 == any_unread) {
        return Err(format!("标为{}: stored {after:?}", if any_unread { "已读" } else { "未读" }));
    }
    expect("an action clears the ticks", ticked(this, cx)?, vec![])?;
    say!("batch {}: stored {:?}", if any_unread { "read" } else { "unread" }, after.iter().map(|f| f.0).collect::<Vec<_>>());
    undo(this, cx).await?;
    // 撤销 runs the opposite action on every one (UNDO_ACTION: read → unread), so those that
    // were read before are unread after it, as in the app; the rest are as they were.
    let mut undone = before_all.clone();
    for (i, id) in ids.iter().enumerate() {
        if want.contains(id) {
            undone[i].0 = any_unread;
        }
    }
    wait_for_stored(&core, cx, &ids, &undone).await?;
    expect("撤销 runs 标为未读 on every one", stored(&core, cx, &ids).await?, undone.clone())?;
    before_all = undone;
    say!("undone: stored as before");

    // A corner of the avatar's square is the row's (WebKit hit-tests the round button): a click
    // there, 17px from the centre, opens the conversation rather than ticking it.
    settle(this, cx, "before the avatar's corner").await?;
    let at = avatar_point(this, cx, &ids[0]).await?;
    click(this, cx, gpui::point(at.x - gpui::px(12.), at.y - gpui::px(12.)), Modifiers::default()).await?;
    opened(this, &core, cx, &ids[0], &ids, &mut before_all).await?;
    let open = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    expect("a click on the avatar's corner opens the row, unticked", (open, ticked(this, cx)?), (Some(ids[0].clone()), vec![]))?;

    // ---------------------------------------------------------------- keyboard range, 归档, undone
    settle(this, cx, "after the undo").await?;
    let at = row_point(this, cx, &ids[0]).await?;
    click(this, cx, at, Modifiers::default()).await?;
    keys(this, cx, &["shift-down", "shift-down", "shift-down"]).await?;
    expect("Shift+↓ ×3 from the open one", ticked(this, cx)?, ids[0..=3].to_vec())?;
    keys(this, cx, &["shift-up"]).await?;
    expect("Shift+↑ shrinks it", ticked(this, cx)?, ids[0..=2].to_vec())?;
    let archived = ids[0..=2].to_vec();
    let at = bar_button(this, cx, "batch-archive").await?;
    click(this, cx, at, Modifiers::default()).await?;
    let after = stored_when(&core, cx, &archived, |f| !f.1 && f.2).await?;
    if after.iter().any(|f| f.1 || !f.2) {
        return Err(format!("归档: stored {after:?}"));
    }
    let listed = this.update(cx, |app, _| archived.iter().any(|id| app.mailbox.threads.iter().any(|t| &t.id == id))).map_err(gone)?;
    expect("archived conversations leave the Inbox list", listed, false)?;
    say!("batch archive: stored (in inbox, archived) {:?}", after.iter().map(|f| (f.1, f.2)).collect::<Vec<_>>());
    undo(this, cx).await?;
    wait_for_stored(&core, cx, &ids, &before_all).await?;
    expect("撤销 brings them back", stored(&core, cx, &ids).await?, before_all.clone())?;
    settle(this, cx, "after the archive's undo").await?;
    let listed = this.update(cx, |app, _| archived.iter().all(|id| app.mailbox.threads.iter().any(|t| &t.id == id))).map_err(gone)?;
    expect("listed again", listed, true)?;
    say!("undone: back in the Inbox");

    // Archive with E, then reverse it from the row menu in the Archive.
    let at = row_point(this, cx, &ids[0]).await?;
    click(this, cx, at, modifiers(false, true)).await?;
    keys(this, cx, &["e"]).await?;
    stored_when(&core, cx, &ids[..1], |f| f.2).await?;
    this.update(cx, |app, cx| app.select_folder("archive", None, cx)).map_err(gone)?;
    settle(this, cx, "the Archive").await?;
    let at = row_point(this, cx, &ids[0]).await?;
    right_click(cx, at).await?;
    let menu = this.update(cx, |app, _| menu_item(app, ThreadAction::Unarchive)).map_err(gone)?.ok_or("no archive menu")?;
    let (ix, targets) = menu.1.ok_or("no 取消归档 in the menu")?;
    expect("only the archived row", targets, ids[..1].to_vec())?;
    choose(this, cx, ix).await?;
    wait_for_stored(&core, cx, &ids, &before_all).await?;
    this.update(cx, |app, cx| app.select_folder("inbox", None, cx)).map_err(gone)?;
    settle(this, cx, "the Inbox after 取消归档").await?;

    // ---------------------------------------------------------------- 移至废纸篓, undone
    for i in [8usize, 10] {
        let at = row_point(this, cx, &ids[i]).await?;
        click(this, cx, at, modifiers(false, true)).await?;
    }
    let trashed = vec![ids[8].clone(), ids[10].clone()];
    expect("two ticked", ticked(this, cx)?, trashed.clone())?;
    let at = bar_button(this, cx, "batch-trash").await?;
    click(this, cx, at, Modifiers::default()).await?;
    // 删除前确认 (off unless set): its dialog accepted.
    let confirming = this.update(cx, |app, _| app.confirm.is_some()).map_err(gone)?;
    if confirming {
        keys(this, cx, &["enter"]).await?;
    }
    let after = stored_when(&core, cx, &trashed, |f| f.3).await?;
    if after.iter().any(|f| !f.3) {
        return Err(format!("移至废纸篓: stored {after:?}"));
    }
    say!("batch trash: stored (trash) {:?}", after.iter().map(|f| f.3).collect::<Vec<_>>());
    undo(this, cx).await?;
    wait_for_stored(&core, cx, &ids, &before_all).await?;
    expect("撤销 restores them", stored(&core, cx, &ids).await?, before_all.clone())?;
    settle(this, cx, "after the trash's undo").await?;
    say!("undone: restored");

    // ---------------------------------------------------------------- the right-click menu
    // On a ticked row it acts on every one ticked (`selectedIds.includes(t.id)`).
    for i in [6usize, 7] {
        let at = row_point(this, cx, &ids[i]).await?;
        click(this, cx, at, modifiers(false, true)).await?;
    }
    let pair = vec![ids[6].clone(), ids[7].clone()];
    expect("two ticked for the menu", ticked(this, cx)?, pair.clone())?;
    let at = row_point(this, cx, &ids[7]).await?;
    right_click(cx, at).await?;
    let menu = this.update(cx, |app, _| menu_item(app, ThreadAction::Archive)).map_err(gone)?.ok_or("no menu on the ticked row")?;
    let trash_key = this.update(cx, |app, _| {
        app.menu.as_ref()?.entries.iter().find_map(|entry| match entry {
            Entry::Item(item) if item.label == "移至废纸篓" => match &item.hint {
                Some(super::menu::Hint::Key(key)) => Some(key.clone()),
                _ => None,
            },
            _ => None,
        })
    }).map_err(gone)?;
    expect("the row menu uses the toolbar delete key", trash_key.as_deref(), Some(super::batch_bar::DELETE_KEY))?;
    expect("the menu on a ticked row: its heading", menu.0.as_str(), "已选 2 个会话")?;
    let (ix, targets) = menu.1.ok_or("no 归档 in the menu")?;
    expect("its 归档 acts on both", targets, pair.clone())?;
    choose(this, cx, ix).await?;
    let after = stored_when(&core, cx, &pair, |f| !f.1 && f.2).await?;
    if after.iter().any(|f| f.1 || !f.2) {
        return Err(format!("the menu's 归档: stored {after:?}"));
    }
    expect("the menu's action clears the ticks", ticked(this, cx)?, vec![])?;
    let others: Vec<(bool, bool, bool, bool)> = stored(&core, cx, &ids).await?.into_iter().enumerate().filter(|(i, _)| *i != 6 && *i != 7).map(|(_, f)| f).collect();
    let others_before: Vec<(bool, bool, bool, bool)> = before_all.iter().enumerate().filter(|(i, _)| *i != 6 && *i != 7).map(|(_, f)| *f).collect();
    expect("the others untouched", others, others_before)?;
    say!("menu on the ticks: both archived {:?}", after.iter().map(|f| (f.1, f.2)).collect::<Vec<_>>());
    undo(this, cx).await?;
    wait_for_stored(&core, cx, &ids, &before_all).await?;
    expect("撤销 brings both back", stored(&core, cx, &ids).await?, before_all.clone())?;
    settle(this, cx, "after the menu's undo").await?;

    // On a row not ticked it acts on that row alone, the ticks left out (and cleared, as
    // `mutateThreads` clears `selectedIds`).
    let at = row_point(this, cx, &ids[6]).await?;
    click(this, cx, at, modifiers(false, true)).await?;
    let unread = before_all[9].0;
    let action = if unread { ThreadAction::Read } else { ThreadAction::Unread };
    let at = row_point(this, cx, &ids[9]).await?;
    right_click(cx, at).await?;
    let menu = this.update(cx, |app, _| menu_item(app, action)).map_err(gone)?.ok_or("no menu on the row")?;
    expect("the menu on a row not ticked: its first item", menu.0.as_str(), "回复邮件")?;
    let (ix, targets) = menu.1.ok_or("no 标为已读/未读 in the menu")?;
    expect("it acts on that row alone", targets, vec![ids[9].clone()])?;
    choose(this, cx, ix).await?;
    let mut want_stored = before_all.clone();
    want_stored[9].0 = !unread;
    wait_for_stored(&core, cx, &ids, &want_stored).await?;
    expect("only that row changed", stored(&core, cx, &ids).await?, want_stored)?;
    expect("and the ticks cleared", ticked(this, cx)?, vec![])?;
    say!("menu on a row not ticked: {} marked {}", ids[9], if unread { "read" } else { "unread" });
    undo(this, cx).await?;
    wait_for_stored(&core, cx, &ids, &before_all).await?;
    expect("撤销 puts it back", stored(&core, cx, &ids).await?, before_all.clone())?;
    settle(this, cx, "after the second menu's undo").await?;

    // ---------------------------------------------------------------- 恢复 in the Trash
    for i in [8usize, 10] {
        let at = row_point(this, cx, &ids[i]).await?;
        click(this, cx, at, modifiers(false, true)).await?;
    }
    let at = bar_button(this, cx, "batch-trash").await?;
    click(this, cx, at, Modifiers::default()).await?;
    if this.update(cx, |app, _| app.confirm.is_some()).map_err(gone)? {
        keys(this, cx, &["enter"]).await?;
    }
    let after = stored_when(&core, cx, &trashed, |f| f.3).await?;
    if after.iter().any(|f| !f.3) {
        return Err(format!("移至废纸篓 before 恢复: stored {after:?}"));
    }
    this.update(cx, |app, cx| app.select_folder("trash", None, cx)).map_err(gone)?;
    settle(this, cx, "the Trash").await?;
    for id in &trashed {
        let at = row_point(this, cx, id).await?;
        click(this, cx, at, modifiers(false, true)).await?;
    }
    expect("two ticked in the Trash", ticked(this, cx)?, trashed.clone())?;
    let shown = this.update(cx, |app, _| app.bar_shown()).map_err(gone)?;
    expect("the bar offers 恢复 for mail all in the Trash", shown.restore, true)?;
    let at = row_point(this, cx, &trashed[0]).await?;
    right_click(cx, at).await?;
    let purge = this.update(cx, |app, _| {
        app.menu.as_ref()?.entries.iter().position(|entry| matches!(entry,
            Entry::Item(item) if item.label == "彻底舍弃" && matches!(&item.action, MenuAction::ConfirmPurge(ids) if ids == &trashed)
        ))
    }).map_err(gone)?.ok_or("missing permanent discard on the selected rows")?;
    choose(this, cx, purge).await?;
    expect("the menu asks with Cancel focused", this.update(cx, |app, _| app.confirm.as_ref().map(|s| s.focused)).map_err(gone)?, Some(0))?;
    keys(this, cx, &["escape"]).await?;
    // A click lands on what was drawn last, which on a slow machine can still be the dialog.
    super::columns_e2e::frame(cx)?;
    let at = bar_button(this, cx, "batch-purge").await?;
    click(this, cx, at, Modifiers::default()).await?;
    let prompt = this.update(cx, |app, _| app.confirm.as_ref().map(|dialog| dialog.title.clone())).map_err(gone)?;
    expect("permanent deletion always asks", prompt.as_deref(), Some("彻底舍弃？"))?;
    keys(this, cx, &["escape"]).await?;
    super::columns_e2e::frame(cx)?;
    expect("cancelling retains both", stored(&core, cx, &trashed).await?, after)?;
    let at = bar_button(this, cx, "batch-restore").await?;
    let trash_drawn = this.update(cx, |app, _| app.multi.bar.buttons.borrow().contains_key("batch-trash")).map_err(gone)?;
    expect("恢复 in place of 移至废纸篓", trash_drawn, false)?;
    click(this, cx, at, Modifiers::default()).await?;
    let positions: Vec<usize> = [8usize, 10].to_vec();
    let want_back: Vec<(bool, bool, bool, bool)> = positions.iter().map(|&i| before_all[i]).collect();
    wait_for_stored(&core, cx, &trashed, &want_back).await?;
    expect("恢复 puts them back in the Inbox", stored(&core, cx, &trashed).await?, want_back)?;
    expect("恢复 clears the ticks", ticked(this, cx)?, vec![])?;
    settle(this, cx, "the Trash after 恢复").await?;
    let still = this.update(cx, |app, _| trashed.iter().any(|id| app.mailbox.threads.iter().any(|t| &t.id == id))).map_err(gone)?;
    expect("restored mail leaves the Trash list", still, false)?;
    this.update(cx, |app, cx| app.select_folder("inbox", None, cx)).map_err(gone)?;
    settle(this, cx, "the Inbox after 恢复").await?;
    expect("everything stored as before", stored(&core, cx, &ids).await?, before_all.clone())?;
    say!("恢复 in the Trash: both back in the Inbox");

    // ---------------------------------------------------------------- keys: X, ⌘A, Escape
    let at = row_point(this, cx, &ids[1]).await?;
    click(this, cx, at, Modifiers::default()).await?;
    opened(this, &core, cx, &ids[1], &ids, &mut before_all).await?;
    keys(this, cx, &["x"]).await?;
    expect("X ticks the open one", ticked(this, cx)?, vec![ids[1].clone()])?;
    keys(this, cx, &["cmd-a"]).await?;
    let all = this.update(cx, |app, _| (app.multi.selection.len(), app.mailbox.threads.len())).map_err(gone)?;
    expect("⌘A ticks every conversation listed", all.0, all.1)?;
    keys(this, cx, &["escape"]).await?;
    expect("Escape clears", ticked(this, cx)?, vec![])?;
    wait_until(this, cx, "the batch bar to leave", |app| !app.multi.bar.visible(Instant::now())).await?;
    say!("X, ⌘A ({} ticked) and Escape", all.0);

    // ---------------------------------------------------------------- row focus
    let at = row_point(this, cx, &ids[4]).await?;
    click(this, cx, at, Modifiers::default()).await?;
    let focus = this.update(cx, |app, _| app.multi.focus.clone()).map_err(gone)?;
    expect("a click focuses the row without its ring", focus.map(|f| (f.id, f.visible)), Some((ids[4].clone(), false)))?;
    keys(this, cx, &["tab"]).await?;
    let focus = this.update(cx, |app, _| app.multi.focus.clone()).map_err(gone)?;
    expect("Tab: the next row, with the ring", focus.map(|f| (f.id, f.visible)), Some((ids[5].clone(), true)))?;
    keys(this, cx, &["shift-tab", "shift-tab"]).await?;
    let focus = this.update(cx, |app, _| app.multi.focus.clone()).map_err(gone)?;
    expect("Shift+Tab twice", focus.map(|f| f.id), Some(ids[3].clone()))?;
    keys(this, cx, &["enter"]).await?;
    expect("Enter opens the focused row", this.update(cx, |app, _| app.selected.clone()).map_err(gone)?, Some(ids[3].clone()))?;
    opened(this, &core, cx, &ids[3], &ids, &mut before_all).await?;
    keys(this, cx, &["tab", "space"]).await?;
    expect("Space opens it too", this.update(cx, |app, _| app.selected.clone()).map_err(gone)?, Some(ids[4].clone()))?;
    opened(this, &core, cx, &ids[4], &ids, &mut before_all).await?;
    say!("row focus: click, Tab, Shift+Tab, Enter, Space");

    // ---------------------------------------------------------------- Tab past either end
    // React's DOM, as WebKit tabs through it with full keyboard access off: the sidebar's
    // 文件夹 / 标签 <summary> when it's drawn (several mailboxes with labels), the rows, the open
    // letter's frame; past either end, out of the page.
    let at = row_point(this, cx, &ids[0]).await?;
    click(this, cx, at, Modifiers::default()).await?;
    opened(this, &core, cx, &ids[0], &ids, &mut before_all).await?;
    wait_until(this, cx, "the letter's body", |app| app.primary_card().is_some_and(|c| c.focus.is_some())).await?;
    let body = this.update(cx, |app, _| app.reader.thread.as_ref().and_then(|v| v.cards.iter().rposition(|c| c.body.is_some() && c.focus.is_some()))).map_err(gone)?.ok_or("no body")?;
    let summaries: Vec<String> = this.update(cx, |app, _| app.label_summaries()).map_err(gone)?;
    if let Some(last) = summaries.last() {
        keys(this, cx, &["shift-tab"]).await?;
        expect("Shift+Tab from the first row: the sidebar's last <summary>", stop(this, cx)?, (Some(TabStop::Summary(last.clone())), true))?;
    }
    keys(this, cx, &["shift-tab"]).await?;
    expect("Shift+Tab before the first stop: out of the page", stop(this, cx)?, (None, true))?;
    keys(this, cx, &["tab"]).await?;
    if let Some(first) = summaries.first() {
        expect("Tab from nothing: 文件夹 / 标签", stop(this, cx)?, (Some(TabStop::Summary(first.clone())), true))?;
        expect("with its ring", this.update(cx, |app, _| app.multi.summary_ring(first)).map_err(gone)?, true)?;
        // Enter (and Space) opens and closes its <details>, as on a <summary>.
        let open = |this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext| this.update(cx, |app, _| app.label_summaries().len()).map_err(gone);
        let shut = open(this, cx)?;
        keys(this, cx, &["enter"]).await?;
        let opened_up = open(this, cx)?;
        keys(this, cx, &["space"]).await?;
        expect("Enter then Space on 文件夹 / 标签: opened or shut, then back (summaries drawn)", (opened_up != shut, open(this, cx)?), (true, shut))?;
        say!("文件夹 / 标签: {shut} summaries shut, {opened_up} open");
        keys(this, cx, &["tab"]).await?;
    }
    expect("Tab on to the first row", stop(this, cx)?, (Some(TabStop::Row(ids[0].clone())), true))?;
    expect("with its ring", this.update(cx, |app, _| app.multi.focus.as_ref().map(|f| f.visible)).map_err(gone)?, Some(true))?;
    let (mounted, listed) = this.update(cx, |app, _| {
        (app.tab_stops().iter().filter(|s| matches!(s, TabStop::Row(_))).count(), app.mailbox.threads.len())
    }).map_err(gone)?;
    expect("Tab on a row keeps only the virtualized rows as stops", mounted > 1 && mounted < listed, true)?;
    let back: Vec<&str> = std::iter::repeat("shift-tab").take(summaries.len() + 2).collect();
    keys(this, cx, &back).await?;
    // After the frame, its links (the link buttons over it, app/link_focus.rs): Shift+Tab from
    // nothing reaches the last of them.
    let links = this.update(cx, |app, _| app.body_links(body).len()).map_err(gone)?;
    let last_in_letter = if links > 0 { TabStop::Link(body, links - 1) } else { TabStop::Body(body) };
    expect("Shift+Tab past the start: the letter's last stop", stop(this, cx)?, (Some(last_in_letter), false))?;
    keys(this, cx, &["tab"]).await?;
    expect("Tab past the letter: out of the page", stop(this, cx)?, (None, true))?;
    // Back from the letter: the last row the virtualizer has drawn, 8 below those in view, as
    // they are when Shift+Tab is pressed (focusing that row scrolls it into view, which changes
    // the rows drawn after).
    let drawn_last = this
        .update(cx, |app, _| {
            let first = app.list_state.logical_scroll_top().item_ix;
            let bottom = app.list_state.viewport_bounds().bottom();
            let mut last = first;
            while last + 1 < app.rows.len() && app.list_state.bounds_for_item(last + 1).is_some_and(|b| b.top() < bottom) {
                last += 1;
            }
            let end = (last + 8).min(app.rows.len() - 1);
            app.rows[..=end].iter().rev().find_map(|r| match r {
                Row::Thread(i) => app.mailbox.threads.get(*i).map(|t| t.id.clone()),
                _ => None,
            })
        })
        .map_err(gone)?
        .ok_or("no rows")?;
    let back: Vec<&str> = std::iter::repeat("shift-tab").take(links + 2).collect();
    keys(this, cx, &back).await?;
    let loaded = this.update(cx, |app, _| app.mailbox.threads.len()).map_err(gone)?;
    expect("Shift+Tab from the letter: the last row drawn", stop(this, cx)?, (Some(TabStop::Row(drawn_last.clone())), true))?;
    say!("Tab past either end: out of the page; Shift+Tab from the letter to {drawn_last} (of {loaded} loaded)");

    // ---------------------------------------------------------------- widths
    let wide = resize(this, cx, 1280.).await?;
    // A screen narrower than 1280px (1024×768 on some CI machines) keeps the window narrower;
    // the checks are then those of the width it got, which must still be side by side.
    if wide.width < 1280. {
        say!("the screen allows {}px, not 1280", wide.width);
    }
    expect("1280: side by side", (wide.narrow, wide.sidebar_folded, wide.list), (false, false, 368.))?;
    // The reader's container queries (ThreadReader): 搜索 from 560px, ⌘K from 600px.
    let reader = wide.width - 220. - 368.;
    let pill = if reader >= 600. { SearchPill::TextAndKey } else if reader >= 560. { SearchPill::Text } else { SearchPill::Icon };
    expect("1280: 搜索 ⌘K and 逐封处理 in words", (wide.search, wide.flow_text), (pill, true))?;

    let at963 = resize(this, cx, 963.).await?;
    expect("963: one column, the open conversation", (at963.narrow, at963.sidebar_folded, at963.pane), (true, false, Some(Pane::Reader)))?;
    expect("963: the list hidden", this.update(cx, |app, _| app.list_shown()).map_err(gone)?, false)?;
    // Only the sidebar's <summary> and the letter's frame are in the page now: the rows left
    // it, and their focus with them.
    let summaries: Vec<String> = this.update(cx, |app, _| app.label_summaries()).map_err(gone)?;
    keys(this, cx, &["tab"]).await?;
    if let Some(first) = summaries.first() {
        expect("963: Tab from nothing: 文件夹 / 标签", stop(this, cx)?, (Some(TabStop::Summary(first.clone())), true))?;
        let on: Vec<&str> = std::iter::repeat("tab").take(summaries.len()).collect();
        keys(this, cx, &on).await?;
    }
    let narrow_body = stop(this, cx)?;
    let Some(TabStop::Body(card)) = narrow_body.0.clone().filter(|_| !narrow_body.1) else {
        return Err(format!("963: Tab from nothing should reach the letter, not {narrow_body:?}"));
    };
    // Then its links, then out of the page; Shift+Tab comes back to the last of them.
    let links = this.update(cx, |app, _| app.body_links(card).len()).map_err(gone)?;
    let on: Vec<&str> = std::iter::repeat("tab").take(links + 1).collect();
    keys(this, cx, &on).await?;
    expect("963: Tab past the letter", stop(this, cx)?, (None, true))?;
    keys(this, cx, &["shift-tab"]).await?;
    let last_in_letter = if links > 0 { TabStop::Link(card, links - 1) } else { TabStop::Body(card) };
    expect("963: Shift+Tab back to its last stop", stop(this, cx)?, (Some(last_in_letter), false))?;
    // 返回列表: the 32px pill at the reader's left, 16px in, in the 52px toolbar.
    let back = back_point(this, cx)?;
    click(this, cx, back, Modifiers::default()).await?;
    wait_until(this, cx, "the list to come back", |app| app.layout.pane.sample(Instant::now(), &super::layout::pane_look, false).0 == Pane::List && !app.layout.pane.sample(Instant::now(), &super::layout::pane_look, false).2).await?;
    expect("back deselects", this.update(cx, |app, _| (app.selected.clone(), app.list_shown())).map_err(gone)?, (None, true))?;
    say!("963: back to the list");

    let at740 = resize(this, cx, 740.).await?;
    expect("740: the sidebar folds", (at740.narrow, at740.sidebar_folded, at740.pane), (true, true, Some(Pane::List)))?;
    expect("740: the list fills the window right of the folded sidebar", at740.list, 740. - super::COLLAPSED_SIDEBAR_WIDTH)?;
    let at = row_point(this, cx, &ids[2]).await?;
    click(this, cx, at, Modifiers::default()).await?;
    // The list leaves (160 ms), then the reader slides in (180 ms); 返回列表 is there after.
    wait_until(this, cx, "the reader to come in", |app| {
        let (pane, _, moving) = app.layout.pane.sample(Instant::now(), &super::layout::pane_look, false);
        pane == Pane::Reader && !moving
    })
    .await?;
    opened(this, &core, cx, &ids[2], &ids, &mut before_all).await?;
    let pill = this.update(cx, |app, _| search_pill(app.reader_width())).map_err(gone)?;
    expect("740: the reader's 搜索 (648px wide)", pill, SearchPill::TextAndKey)?;
    let back = back_point(this, cx)?;
    click(this, cx, back, Modifiers::default()).await?;
    wait_until(this, cx, "the list again", |app| app.selected.is_none()).await?;

    let at600 = resize(this, cx, 600.).await?;
    if at600.width >= 740. {
        say!("600: the window stays {}px wide (its minimum size)", at600.width);
        expect("600 → 740: unchanged", (at600.narrow, at600.sidebar_folded), (true, true))?;
    } else {
        expect("600: one column, folded", (at600.narrow, at600.sidebar_folded, at600.pane), (true, true, Some(Pane::List)))?;
        expect("600: list width", at600.list, at600.width - super::COLLAPSED_SIDEBAR_WIDTH)?;
    }

    let back_wide = resize(this, cx, 1280.).await?;
    expect("1280 again: side by side, the sidebar still folded", (back_wide.narrow, back_wide.sidebar_folded, back_wide.list), (false, true, 368.))?;
    expect("nothing stored changed by the layout", stored(&core, cx, &ids).await?, before_all)?;
    Ok(())
}

fn back_point(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<Point<Pixels>> {
    this.update(cx, |app, _| gpui::point(px(app.sidebar_width() + 16. + 16.), px(26.))).map_err(gone)
}

impl WaftApp {
    /// Screenshots: `multiselect` ticks the second to fourth conversations, `multiselect-all`
    /// every one, `row-focus` puts the keyboard focus with its ring on the first row (as Tab
    /// does), `resized` lays the window out as after a resize to its width; all settled at once.
    pub(super) fn multiselect_shot_demo(&mut self, demo: &str, cx: &mut Context<Self>) {
        let ids = self.visible_ids();
        match demo {
            // Every sample conversation in the Trash, the Trash open, then the same three ticked
            // once its list is read (the batch bar's 恢复, `deleteEntry`).
            "multiselect-trash" => {
                for t in &mut self.mailbox.sample {
                    t.previous_folder = Some(std::mem::replace(&mut t.folder, "trash".into()));
                }
                self.select_folder("trash", None, cx);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    let _ = this.update(cx, |app, cx| app.multiselect_shot_demo("multiselect", cx));
                })
                .detach();
                return;
            }
            "multiselect" => self.change_selection(|s, list, open| {
                for id in list.iter().skip(1).take(3) {
                    s.toggle(id);
                }
                let _ = open;
            }),
            "multiselect-all" => self.change_selection(|s, list, _| s.select_all(list)),
            "row-focus" => {
                self.multi.focus = ids.first().map(|id| super::selection::RowFocus { id: id.clone(), visible: true });
            }
            // As a person resizing the window to this width from 1280px: 740px or less folds
            // the sidebar (a window that opens that narrow doesn't, as in the app).
            "resized" => {
                let width = self.layout.viewport.width;
                self.layout.viewport.resized(1280.);
                if self.layout.viewport.resized(width) {
                    self.sidebar_collapsed = true;
                }
            }
            _ => {}
        }
        self.multi.settle_motion();
        cx.notify();
    }
}

impl WaftApp {
    /// `--demo motion-list`, run with `WAFT_MOTION_TRACE`: the steps of ui-reference's
    /// "motion-list" demo (`LIST_MOTION`), 1.5 s in and a second or so apart, each printed as
    /// `[motion] step <name> <ms>` with the frames after it (`trace_frame`). Side by side
    /// (1280px): the third row ⌘-clicked and Escape (the batch bar), then the third row
    /// ⌘-clicked twice (its avatar), then the flow and back (the switch between the Inbox and
    /// the flow); one column (narrower than 964px, nothing open): the second conversation
    /// opened and 返回列表. The app quits a second after the last step.
    pub(super) fn list_motion_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let steps: &'static [&'static str] =
            if self.narrow() { &["narrow-open", "narrow-back", "quit"] } else { &["bar-in", "bar-out", "tick", "untick", "flow-in", "flow-out", "quit"] };
        cx.spawn_in(window, async move |this, cx| {
            pause(cx, 1500).await;
            for step in steps {
                let _ = this.update(cx, |app, cx| {
                    println!("[motion] step {step} {:.1}", super::mail::controls::motion_clock());
                    let ids = app.visible_ids();
                    match *step {
                        "bar-in" | "tick" | "untick" => {
                            if let Some(id) = ids.get(2) {
                                app.click_row(id, modifiers(false, true), cx);
                            }
                        }
                        // Escape, sent through the window below.
                        "bar-out" => {}
                        "narrow-open" => {
                            if let Some(id) = ids.get(1) {
                                app.click_row(id, Modifiers::default(), cx);
                            }
                        }
                        "narrow-back" => app.close_overlay(cx),
                        "flow-in" => app.enter_flow(true, cx),
                        "flow-out" => app.leave_flow(true, None, cx),
                        _ => cx.quit(),
                    }
                    cx.notify();
                });
                if *step == "bar-out" {
                    let _ = cx.update(|window, cx| window.dispatch_keystroke(Keystroke::parse("escape").expect("a key"), cx));
                }
                pause(cx, if *step == "tick" || *step == "untick" { 1200 } else { 1000 }).await;
            }
        })
        .detach();
    }
}
