//! Putting the mailboxes in another order as a person does: `--demo mailbox-order-e2e` on a
//! data directory with three of them, and `mailbox-order-e2e-restart` on the same one after it
//! (tests/mailbox_order_e2e.rs). `--demo mailbox-order-popover` and `-settings` leave a row held
//! halfway, for pictures; with `-menu` its right-click menu is open instead, with `-groups` the
//! mailboxes are in groups, and with `-form` the row dragged over has its form open.

use std::time::{Duration, Instant};

use gpui::{point, px, AsyncWindowContext, Bounds, Context, Modifiers, MouseButton, MouseDownEvent, Pixels, PlatformInput, Point, WeakEntity, Window};

use super::columns_e2e::{down, expect, frame, gone, mouse, move_to, pause, up, Step};
use super::mail::probe;
use super::WaftApp;
use crate::model::Account;

macro_rules! say {
    ($($arg:tt)*) => { println!("[mailbox-order-e2e] {}", format!($($arg)*)) };
}

/// For the pictures: more made-up mailboxes beside the sample's two.
const MORE: [(&str, &str, &str, &str, &str); 3] = [
    ("acct-studio", "hello@studio.example", "Studio", "outlook", "工作"),
    ("acct-family", "chen.family@example.test", "家庭邮箱", "icloud", ""),
    ("acct-club", "club@fjord.example", "跑步俱乐部", "customImap", ""),
];

impl WaftApp {
    pub(super) fn mailbox_order_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        probe::start();
        let demo = demo.to_owned();
        if let Some(run_of) = demo.strip_prefix("mailbox-order-e2e") {
            if self.mailbox.core.is_none() {
                println!("[mailbox-order-e2e] FAIL: needs --data-dir with --seed-large");
                std::process::exit(1);
            }
            let restart = run_of == "-restart";
            cx.spawn_in(window, async move |this, cx| {
                let result = if restart { reopened(&this, cx).await } else { run(&this, cx).await };
                match result {
                    Ok(()) => {
                        println!("[mailbox-order-e2e] PASS");
                        cx.update(|_, cx| cx.quit()).ok();
                    }
                    Err(e) => {
                        println!("[mailbox-order-e2e] FAIL: {e}");
                        std::process::exit(1);
                    }
                }
            })
            .detach();
            return;
        }
        let Some(sample) = self.mailbox.accounts.first().cloned() else { return };
        self.mailbox.accounts.extend(MORE.map(|(id, email, name, provider, group)| Account {
            id: id.into(),
            email: email.into(),
            display_name: name.into(),
            provider: provider.into(),
            group: group.into(),
            unread: 0,
            ..sample.clone()
        }));
        if demo.contains("-groups") {
            self.mailbox.accounts[1].group = "工作".into();
        } else {
            self.mailbox.accounts.iter_mut().for_each(|account| account.group.clear());
        }
        self.load_account_details();
        let ids: Vec<String> = self.mailbox.accounts.iter().map(|account| account.id.clone()).collect();
        let (held, over) = if demo.contains("-form") { (ids[1].clone(), ids[0].clone()) } else { (ids[1].clone(), ids[2].clone()) };
        if demo.contains("-form") {
            self.settings_demo("settings-accounts-edit", window, cx);
        } else if demo.contains("-settings") {
            self.open_settings(Some("accounts"), window, cx);
        } else {
            self.open_account_menu(window, cx);
        }
        cx.spawn_in(window, async move |_, cx| {
            pause(cx, 600).await;
            let shown = if demo.contains("-menu") {
                let at = row(cx, &held).await?.center();
                mouse(cx, right_down(at))
            } else {
                carry(cx, &held, &over, 0.).await.map(|_| ())
            };
            shown.inspect_err(|e| eprintln!("[waftmail-native] {e}"))
        })
        .detach();
    }
}

fn right_down(at: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false })
}

/// A press with the left button, and its release.
fn press(cx: &mut AsyncWindowContext, at: Point<Pixels>) -> Step<()> {
    for event in [move_to(at, None), down(at, 1), up(at, 1)] {
        mouse(cx, event)?;
        frame(cx)?;
    }
    Ok(())
}

/// Where a mailbox's row is seen now.
async fn row(cx: &mut AsyncWindowContext, id: &str) -> Step<Bounds<Pixels>> {
    probe::bounds(cx, &format!("mailbox-row-{id}"), 10).await
}

/// Where a row is taken hold of: on its icon and name, `down` from its middle.
fn hold(row: Bounds<Pixels>) -> Point<Pixels> {
    point(row.left() + px(40.), row.top() + px(20.))
}

/// Takes hold of a row and carries it over another one, `further` down past the middle of it. The
/// button stays down. Returns where the pointer is.
async fn carry(cx: &mut AsyncWindowContext, id: &str, over: &str, further: f32) -> Step<Point<Pixels>> {
    let (from, over) = (row(cx, id).await?, row(cx, over).await?);
    let start = hold(from);
    let way = over.center().y - from.center().y + px(further);
    mouse(cx, move_to(start, None))?;
    frame(cx)?;
    mouse(cx, down(start, 1))?;
    frame(cx)?;
    for step in 1..=8 {
        mouse(cx, move_to(point(start.x, start.y + way * (step as f32 / 8.)), Some(MouseButton::Left)))?;
        frame(cx)?;
        pause(cx, 12).await;
    }
    Ok(point(start.x, start.y + way))
}

/// Draws frames until `check` holds: none come by themselves for a window that isn't seen.
async fn wait_until(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, check: impl Fn(&WaftApp) -> bool) -> Step<()> {
    let started = Instant::now();
    while !this.update(cx, |app, _| check(app)).map_err(gone)? {
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("timed out: {what}"));
        }
        pause(cx, 16).await;
        frame(cx)?;
    }
    Ok(())
}

/// The mailboxes as the window lists them, as Settings › 账号 does, and as the database has them.
fn order(app: &WaftApp) -> [Vec<String>; 3] {
    let core = app.mailbox.core.as_ref().and_then(|core| core.list_accounts().ok()).unwrap_or_default();
    [
        app.mailbox.accounts.iter().map(|account| account.id.clone()).collect(),
        app.mail.details.iter().map(|account| account.id.clone()).collect(),
        core.into_iter().map(|account| account.id).collect(),
    ]
}

/// The order is everywhere `ids`, once it is kept and the rows are at rest.
async fn ordered(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, ids: &[String]) -> Step<()> {
    wait_until(this, cx, what, |app| order(app).iter().all(|order| order == ids) && app.mailboxes_at_rest())
        .await
        .map_err(|e| this.update(cx, |app, _| format!("{e}: {:?}, expected {ids:?}", order(app))).unwrap_or(e))
}

async fn open_popover(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    if !this.update(cx, |app, _| app.sidebar.account_menu_open()).map_err(gone)? {
        probe::click(cx, "account-button").await?;
    }
    wait_until(this, cx, "the popover", |app| app.sidebar.account_menu_open()).await?;
    still(cx).await
}

/// Puts these mailboxes in the group 工作, beside those in it.
async fn group(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, ids: &[String]) -> Step<()> {
    this.update(cx, |app, cx| -> Step<()> {
        for id in ids {
            app.settings.values.account_organization.entry(id.clone()).or_default().group = "工作".into();
        }
        let core = app.mailbox.core.clone().ok_or("no mailbox")?;
        core.save_settings(&app.settings.values).map_err(|e| e.message().to_owned())?;
        app.refresh_all(None, cx);
        Ok(())
    })
    .map_err(gone)??;
    wait_until(this, cx, "the group", |app| app.mailbox.accounts.iter().all(|account| !account.group.is_empty() || !ids.contains(&account.id))).await
}

/// What has just opened or been let go comes to rest.
async fn still(cx: &mut AsyncWindowContext) -> Step<()> {
    for _ in 0..25 {
        pause(cx, 12).await;
        frame(cx)?;
    }
    Ok(())
}

fn shown(app: &WaftApp) -> (bool, Option<String>) {
    (app.sidebar.account_menu_open(), app.sidebar.active_account.clone())
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    if !super::list::list_settles(this, cx, Duration::from_secs(20)).await {
        return Err("the list did not settle".into());
    }
    let first = this.update(cx, |app, _| order(app)[0].clone()).map_err(gone)?;
    let [a, b, c] = first.as_slice() else { return Err(format!("three mailboxes needed: {first:?}")) };
    let ids = |names: [&String; 3]| names.map(String::clone).to_vec();

    // ---------------------------------------------------------------- the popover
    open_popover(this, cx).await?;
    let (top, second) = (row(cx, a).await?, row(cx, b).await?);
    // Held over the last one: the two it passed have made room, and nothing is kept yet.
    let at = carry(cx, a, c, 4.).await?;
    still(cx).await?;
    expect("the second row up in the first one's place", row(cx, b).await?.top(), top.top())?;
    expect("nothing is kept while the row is held", this.update(cx, |app, _| order(app)[0].clone()).map_err(gone)?, first.clone())?;
    mouse(cx, up(at, 1))?;
    ordered(this, cx, "the first mailbox let go behind the last", &ids([b, c, a])).await?;
    expect("its row in the last place", row(cx, a).await?.top() > second.top(), true)?;
    expect("letting go chose no mailbox, and the popover stays", this.update(cx, |app, _| shown(app)).map_err(gone)?, (true, None))?;
    // Back up, past the top of the list: it stops at the first place.
    pause(cx, 400).await;
    let at = carry(cx, a, b, -200.).await?;
    mouse(cx, up(at, 1))?;
    ordered(this, cx, "and back to the top", &ids([a, b, c])).await?;
    say!("popover: dragged down past two and back up, each time kept");

    // Esc during a drag ends it only; the next one closes the popover.
    pause(cx, 400).await;
    let at = carry(cx, a, c, 4.).await?;
    probe::key(cx, "escape").await?;
    mouse(cx, up(at, 1))?;
    ordered(this, cx, "Esc puts the row back", &first).await?;
    expect("and leaves the popover", this.update(cx, |app, _| shown(app)).map_err(gone)?, (true, None))?;
    probe::key(cx, "escape").await?;
    expect("Esc closes the popover", this.update(cx, |app, _| shown(app).0).map_err(gone)?, false)?;

    // A click, even one that trembles, is still a click.
    pause(cx, 400).await;
    open_popover(this, cx).await?;
    let at = hold(row(cx, b).await?);
    mouse(cx, move_to(at, None))?;
    frame(cx)?;
    mouse(cx, down(at, 1))?;
    frame(cx)?;
    let trembled = point(at.x + px(2.), at.y + px(3.));
    mouse(cx, move_to(trembled, Some(MouseButton::Left)))?;
    frame(cx)?;
    mouse(cx, up(trembled, 1))?;
    frame(cx)?;
    expect("a click chooses the mailbox", this.update(cx, |app, _| shown(app)).map_err(gone)?, (false, Some(b.clone())))?;
    expect("and moves none", this.update(cx, |app, _| order(app)[0].clone()).map_err(gone)?, first.clone())?;
    say!("popover: Esc put the dragged row back; a click that trembled chose the mailbox");

    // ---------------------------------------------------------------- its right-click menu
    open_popover(this, cx).await?;
    let menu = |app: &WaftApp| app.menu.as_ref().map(|menu| menu.entries.iter().filter_map(|entry| if let super::Entry::Item(item) = entry { Some(item.label.clone()) } else { None }).collect::<Vec<_>>());
    let (up_, down_) = ("上移".to_owned(), "下移".to_owned());
    for (id, entries) in [(a, vec![down_.clone()]), (b, vec![up_.clone(), down_]), (c, vec![up_])] {
        let at = hold(row(cx, id).await?);
        mouse(cx, right_down(at))?;
        frame(cx)?;
        expect(&format!("{id}'s menu"), this.update(cx, |app, _| menu(app)).map_err(gone)?, Some(entries))?;
        probe::key(cx, "escape").await?;
        expect("Esc closes the menu, not the popover", this.update(cx, |app, _| (app.menu.is_none(), shown(app).0)).map_err(gone)?, (true, true))?;
    }
    for (keys, moved) in [("down enter", ids([b, a, c])), ("down down enter", ids([b, c, a]))] {
        let at = hold(row(cx, a).await?);
        mouse(cx, right_down(at))?;
        frame(cx)?;
        probe::key(cx, keys).await?;
        ordered(this, cx, "下移 one place at a time", &moved).await?;
    }
    // A press beside the menu closes the menu alone.
    let at = hold(row(cx, b).await?);
    mouse(cx, right_down(at))?;
    frame(cx)?;
    let beside = row(cx, b).await?;
    press(cx, point(beside.left() + px(12.), beside.top() + px(8.)))?;
    let before = this.update(cx, |app, _| (app.menu.is_none(), shown(app))).map_err(gone)?;
    expect("a press beside the menu closes it alone", before, (true, (true, Some(b.clone()))))?;
    probe::key(cx, "escape").await?;
    expect("the keys went back to the popover", this.update(cx, |app, _| shown(app).0).map_err(gone)?, false)?;
    say!("menu: 上移 and 下移 as far as each row can go; chosen with the keys, the popover stayed");

    // ---------------------------------------------------------------- groups: now b, c, a
    group(this, cx, &[b.clone(), a.clone()]).await?;
    open_popover(this, cx).await?;
    // Far above its group, and far below it: it stays in it.
    let at = carry(cx, a, c, -300.).await?;
    mouse(cx, up(at, 1))?;
    ordered(this, cx, "the group's last mailbox first in it, the other one where it was", &ids([a, c, b])).await?;
    pause(cx, 400).await;
    let at = carry(cx, a, b, 300.).await?;
    mouse(cx, up(at, 1))?;
    ordered(this, cx, "and back behind the other one of its group", &ids([b, c, a])).await?;
    probe::key(cx, "escape").await?;
    say!("groups: a mailbox moved within its group, the one outside it stayed");

    // ---------------------------------------------------------------- Settings › 账号: one list of them all
    this.update_in(cx, |app, window, cx| app.open_settings(Some("accounts"), window, cx)).map_err(gone)?;
    still(cx).await?;
    let grip = probe::bounds(cx, &format!("mailbox-grip-{a}"), 10).await?.center();
    let way = row(cx, b).await?.center().y - row(cx, a).await?.center().y;
    mouse(cx, move_to(grip, None))?;
    frame(cx)?;
    mouse(cx, down(grip, 1))?;
    frame(cx)?;
    for step in 1..=8 {
        mouse(cx, move_to(point(grip.x, grip.y + way * (step as f32 / 8.)), Some(MouseButton::Left)))?;
        frame(cx)?;
        pause(cx, 12).await;
    }
    mouse(cx, up(point(grip.x, grip.y + way), 1))?;
    ordered(this, cx, "dragged by its grip to the top of Settings", &ids([a, b, c])).await?;
    pause(cx, 400).await;
    let at = carry(cx, b, c, 4.).await?;
    mouse(cx, up(at, 1))?;
    ordered(this, cx, "dragged by its name", &ids([a, c, b])).await?;
    // A button keeps its press, and lets it go without a click when the pointer has left it.
    let edit = probe::bounds(cx, &format!("account-edit-{a}"), 10).await?.center();
    mouse(cx, move_to(edit, None))?;
    frame(cx)?;
    mouse(cx, down(edit, 1))?;
    frame(cx)?;
    let below = point(edit.x, edit.y + px(90.));
    mouse(cx, move_to(below, Some(MouseButton::Left)))?;
    frame(cx)?;
    expect("a press on a button drags nothing", this.update(cx, |app, _| app.dragging_mailbox()).map_err(gone)?, false)?;
    mouse(cx, up(below, 1))?;
    frame(cx)?;
    // Esc during a drag leaves Settings open.
    pause(cx, 400).await;
    let at = carry(cx, a, b, 4.).await?;
    probe::key(cx, "escape").await?;
    mouse(cx, up(at, 1))?;
    ordered(this, cx, "Esc puts the row back in Settings", &ids([a, c, b])).await?;
    expect("and leaves Settings open", this.update(cx, |app, _| app.settings.open).map_err(gone)?, true)?;
    // 上移 from the last one's menu, drawn over Settings, and the keys back in it.
    let at = hold(row(cx, b).await?);
    mouse(cx, right_down(at))?;
    frame(cx)?;
    expect("its menu in Settings", this.update(cx, |app, _| menu(app)).map_err(gone)?, Some(vec!["上移".to_owned()]))?;
    probe::key(cx, "down enter").await?;
    ordered(this, cx, "上移 in Settings", &ids([a, b, c])).await?;
    expect("Settings stays", this.update(cx, |app, _| (app.settings.open, app.menu.is_none())).map_err(gone)?, (true, true))?;
    // A press on the backdrop, which would close Settings, closes the menu alone.
    let at = hold(row(cx, b).await?);
    mouse(cx, right_down(at))?;
    frame(cx)?;
    press(cx, point(px(6.), px(200.)))?;
    expect("Settings stays under its menu", this.update(cx, |app, _| (app.settings.open, app.menu.is_none())).map_err(gone)?, (true, true))?;

    // Held at the lower edge, the page comes up under the row; at the upper one it goes back.
    let (view, max) = this.update(cx, |app, _| (app.settings.scroll.bounds(), f32::from(app.settings.scroll.max_offset().y))).map_err(gone)?;
    if max < 40. {
        return Err(format!("the page is only {max}px longer than what shows of it"));
    }
    let at = carry(cx, a, b, 0.).await?;
    let edge = point(at.x, view.bottom() - px(4.));
    mouse(cx, move_to(edge, Some(MouseButton::Left)))?;
    wait_until(this, cx, "the page to scroll to its end", |app| -f32::from(app.settings.scroll.offset().y) > max - 1.).await?;
    let edge = point(at.x, view.top() + px(4.));
    mouse(cx, move_to(edge, Some(MouseButton::Left)))?;
    wait_until(this, cx, "the page to scroll back", |app| app.settings.scroll.offset().y == px(0.)).await?;
    mouse(cx, up(edge, 1))?;
    ordered(this, cx, "let go where it was", &ids([a, b, c])).await?;
    // What the next run opens on.
    pause(cx, 400).await;
    let at = carry(cx, c, a, -4.).await?;
    mouse(cx, up(at, 1))?;
    ordered(this, cx, "the last one to the top", &ids([c, a, b])).await?;
    probe::key(cx, "escape").await?;
    expect("Esc closes Settings", this.update(cx, |app, _| app.settings.open).map_err(gone)?, false)?;
    say!("settings: by the grip and by the name; a button kept its press; the page scrolled at its edges {max:.0}px");
    say!("left: {}", ids([c, a, b]).join(" "));
    Ok(())
}

/// The next run, with more mailboxes than the popover shows at once.
async fn reopened(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    if !super::list::list_settles(this, cx, Duration::from_secs(20)).await {
        return Err("the list did not settle".into());
    }
    let [listed, _, kept] = this.update(cx, |app, _| order(app)).map_err(gone)?;
    expect("the lists follow the database", listed.clone(), kept)?;
    say!("reopened: {}", listed.join(" "));
    let [alone, b, rest @ ..] = listed.as_slice() else { return Err(format!("three mailboxes needed: {listed:?}")) };
    group(this, cx, rest).await?;

    // The group's first mailbox, held at the lower edge: the popover scrolls and it lands last.
    open_popover(this, cx).await?;
    let (view, max) = this.update(cx, |app, _| (app.sidebar.menu_scroll.bounds(), f32::from(app.sidebar.menu_scroll.max_offset().y))).map_err(gone)?;
    if max < 20. {
        return Err(format!("the popover is only {max}px longer than what shows of it"));
    }
    let start = hold(row(cx, b).await?);
    let edge = point(start.x, view.bottom() - px(3.));
    mouse(cx, move_to(start, None))?;
    frame(cx)?;
    mouse(cx, down(start, 1))?;
    frame(cx)?;
    mouse(cx, move_to(edge, Some(MouseButton::Left)))?;
    wait_until(this, cx, "the popover to scroll to its end", |app| -f32::from(app.sidebar.menu_scroll.offset().y) > max - 1.).await?;
    let moved = [&[alone.clone()], rest, &[b.clone()]].concat();
    mouse(cx, up(edge, 1))?;
    ordered(this, cx, "the group's first mailbox behind its last", &moved).await?;
    say!("popover: scrolled {max:.0}px under a row held at its edge");

    // The database can't be written: the lists go back to the order it has, and the window says so.
    std::fs::write(std::env::var("WAFT_ORDER_E2E_ASKS").map_err(|e| e.to_string())?, "lock").map_err(|e| e.to_string())?;
    let locked = std::path::PathBuf::from(std::env::var("WAFT_ORDER_E2E_LOCKED").map_err(|e| e.to_string())?);
    wait_until(this, cx, "the database to be locked", |_| locked.exists()).await?;
    probe::key(cx, "escape").await?;
    this.update_in(cx, |app, window, cx| app.open_settings(Some("accounts"), window, cx)).map_err(gone)?;
    still(cx).await?;
    let at = carry(cx, alone, &rest[0], 4.).await?;
    mouse(cx, up(at, 1))?;
    frame(cx)?;
    let shown = this.update(cx, |app, _| order(app)).map_err(gone)?;
    expect("shown in the new order at once", shown[0].clone(), [&[rest[0].clone(), alone.clone()], &moved[2..]].concat())?;
    ordered(this, cx, "back to the order the database has", &moved).await?;
    let said = this.update(cx, |app, _| app.toast_titles()).map_err(gone)?;
    expect("the window says so", said, vec!["无法保存设置，请稍后重试".to_owned()])?;
    say!("not kept: the lists went back to the order in the database");
    Ok(())
}
