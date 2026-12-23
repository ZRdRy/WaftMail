//! `--demo palette-check` (with `--data-dir … --seed`): the ⌘K palette end to end on the seeded
//! sample mailbox, keys sent through the window as a person presses them. ⌘K opens it; the
//! commands are listed in their groups with their key hints; ↑ ↓ ⌃J ⌃P Home End ⌥↑ ⌥↓ ⌘↑ ⌘↓
//! move the highlight as cmdk does; Esc closes it (it stays on screen while its exit plays).
//! Then the commands 进入逐封处理, 切换到 …, 切换到 全部邮箱 and 新手引导 run, mail is searched in
//! one mailbox, then in all of them (在全部账号中搜索), and hits open from 逐封处理, from
//! 待办事项 and in a conversation of several messages, each at the message found. Each step is
//! printed; it ends with `[palette-check] PASS` and quits, or prints `[palette-check] FAIL: …`
//! and exits with 1. tests/palette_e2e.rs runs it.

use std::time::{Duration, Instant};

use futures::{channel::oneshot, FutureExt};
use gpui::{point, px, AsyncWindowContext, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, WeakEntity};
use waftmail_core::models::SearchResultItem;

use super::{Choice, Line};
use super::super::WaftApp;

type Step<T> = Result<T, String>;

fn gone(_: anyhow::Error) -> String {
    "the window closed".to_owned()
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Polls `check` every 5 ms for up to ten seconds.
async fn wait_until(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, check: impl Fn(&WaftApp, &gpui::App) -> bool) -> Step<()> {
    let started = Instant::now();
    loop {
        if this.update(cx, |app, cx| check(app, cx)).map_err(gone)? {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("timed out: {what}"));
        }
        pause(cx, 5).await;
    }
}

/// A key pressed through the window, as the keyboard sends it.
fn dispatch(cx: &mut AsyncWindowContext, key: &'static str) -> Step<()> {
    let stroke = Keystroke::parse(key).map_err(|e| format!("{key}: {e}"))?;
    cx.update(|window, cx| window.dispatch_keystroke(stroke, cx)).map_err(gone)?;
    Ok(())
}

async fn key(cx: &mut AsyncWindowContext, key: &'static str) -> Step<()> {
    dispatch(cx, key)?;
    pause(cx, 30).await;
    Ok(())
}

const PALETTE_KEY: &str = if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-k" };

/// ⌘K, waited for until the palette is open with its field focused.
async fn open(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    key(cx, PALETTE_KEY).await?;
    wait_until(this, cx, "⌘K opens the palette", |app, _| app.palette_open()).await
}

/// Split down and up across rendered frames, as a physical mouse does. A changing
/// animation ancestor used to discard the search button's pending mouse-down.
async fn click_search(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, hold_ms: u64, inside: bool) -> Step<()> {
    // The loading toolbar puts search on the right. Only use bounds painted after
    // the conversation toolbar has replaced it and moved search to the left.
    wait_until(this, cx, "the conversation toolbar is ready", |app, _| {
        app.selected_thread().is_some() && !app.reader_waits()
    }).await?;
    this.update(cx, |app, cx| {
        app.layout.search_pill.bounds.set(None);
        cx.notify();
    }).map_err(gone)?;
    wait_until(this, cx, "the search button is laid out", |app, _| app.layout.search_pill.bounds.get().is_some()).await?;
    let bounds = this.update(cx, |app, _| app.layout.search_pill.bounds.get()).map_err(gone)?.ok_or("search button disappeared")?;
    let position = bounds.center();
    let modifiers = Modifiers::default();
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), cx);
    }).map_err(gone)?;
    // Let the hover finish first, so down starts a new animation generation.
    pause(cx, 250).await;
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, modifiers, click_count: 1, first_mouse: false }), cx);
    }).map_err(gone)?;
    pause(cx, hold_ms).await;
    let position = if inside { position } else { point(bounds.right() + px(70.), position.y) };
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, modifiers, click_count: 1 }), cx);
    }).map_err(gone)?;
    if inside {
        wait_until(this, cx, "clicking search opens the palette after a rendered press", |app, _| app.palette_open()).await?;
        key(cx, "escape").await?;
        wait_until(this, cx, "the clicked palette finishes closing", |app, _| app.palette.is_none()).await?;
    } else {
        pause(cx, 100).await;
        if this.update(cx, |app, _| app.palette_open()).map_err(gone)? {
            return Err("releasing outside search opened the palette".into());
        }
    }
    println!("[palette-check] search click: hold {hold_ms}ms, inside {inside}");
    Ok(())
}

/// What is typed, as the field reports a change.
async fn typed(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, text: &str) -> Step<()> {
    this.update_in(cx, |app, window, cx| {
        app.palette_type(text, window, cx);
        if !app.palette_open() || app.palette_query(cx) != text {
            return Err("the open palette did not retain its input".into());
        }
        let scheduled = app.palette.as_ref().is_some_and(|p| p.search.is_some());
        if !text.trim().is_empty() && app.palette_current(cx).is_none() && !scheduled {
            return Err("the palette did not schedule a search".into());
        }
        Ok(())
    }).map_err(gone)?
}

fn highlighted(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<Option<String>> {
    this.update(cx, |app, _| app.palette_active().map(str::to_owned)).map_err(gone)
}

#[derive(Clone, Copy)]
enum SearchNotice {
    Answer,
    Failed,
    Changed,
}

/// A busy foreground queue can resume the waiter after both the answer and the timer.
/// Judge the first notification by the time it was observed, even when both are ready.
async fn wait_for_answer(
    received: oneshot::Receiver<(Instant, SearchNotice)>,
    due: Instant,
    timeout: impl std::future::Future<Output = ()>,
    what: &str,
) -> Step<()> {
    let mut received = received.fuse();
    let mut timeout = Box::pin(timeout.fuse());
    let (at, notice) = futures::select_biased! {
        answer = received => answer.map_err(|_| "the window closed")?,
        _ = timeout => {
            println!("[palette-check] search timeout: no notice");
            return Err(format!("timed out: {what}"));
        },
    };
    if at > due {
        println!("[palette-check] search timeout: late notice");
        return Err(format!("timed out: {what}"));
    }
    match notice {
        SearchNotice::Answer => Ok(()),
        SearchNotice::Failed => Err(format!("{what}: the search failed")),
        SearchNotice::Changed => Err(format!("{what}: the palette or request changed while waiting")),
    }
}

/// The search answered what is typed now; its results.
async fn results(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str) -> Step<Vec<SearchResultItem>> {
    let (input, key) = this.update(cx, |app, cx| {
        Some((app.palette.as_ref()?.input.entity_id(), app.palette_search_key(cx)?))
    }).map_err(gone)?.ok_or("no palette search to wait for")?;
    let same_request = move |app: &WaftApp, cx: &gpui::App| {
        app.palette_open() && app.palette.as_ref().is_some_and(|p| p.input.entity_id() == input)
            && app.palette_search_key(cx).as_ref() == Some(&key)
    };
    let due = Instant::now() + Duration::from_secs(10);
    // palette_answered notifies this entity. Leave its queue free to deliver the answer
    // instead of submitting a window update every 5 ms. Also handle an existing answer.
    let (send, received) = oneshot::channel();
    let send = std::rc::Rc::new(std::cell::Cell::new(Some(send)));
    let matches = same_request.clone();
    let observe = move |app: &WaftApp, cx: &gpui::App| {
        let notice = if !matches(app, cx) {
            SearchNotice::Changed
        } else {
            match app.palette_current(cx) {
                None => return,
                Some(None) => SearchNotice::Failed,
                Some(Some(_)) => SearchNotice::Answer,
            }
        };
        if let Some(sender) = send.take() {
            let _ = sender.send((Instant::now(), notice));
        }
    };
    let watch = this.update(cx, move |app, cx| {
        let on_change = observe.clone();
        let watch = cx.observe_self(move |app, cx| on_change(app, cx));
        observe(app, cx);
        watch
    }).map_err(gone)?;
    wait_for_answer(received, due, crate::deadline::until(cx.background_executor(), due), what).await?;
    drop(watch);
    this.update(cx, |app, cx| {
        if !same_request(app, cx) {
            return Err(format!("{what}: the palette or request changed while waiting"));
        }
        match app.palette_current(cx) {
            Some(Some(found)) => Ok(found.clone()),
            _ => Err(format!("{what}: the search failed")),
        }
    })
    .map_err(gone)?
}

fn expect_scope(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, account: Option<&str>) -> Step<()> {
    let correct = this.update(cx, |app, cx| {
        app.palette_search_key(cx).is_some_and(|key| key.0.as_deref() == account && key.1 == "包裹")
    }).map_err(gone)?;
    if !correct {
        return Err("the palette searched the wrong query or mailbox scope".into());
    }
    Ok(())
}

fn lines(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<Vec<String>> {
    this.update(cx, |app, cx| {
        app.palette_lines(cx)
            .into_iter()
            .map(|line| match line {
                Line::Heading(h) => format!("# {h}"),
                Line::Row(Choice::Command(c)) => format!("cmd:{} {} [{}]", c.id, c.label, c.shortcut.unwrap_or_default()),
                Line::Row(Choice::Mail(m)) => format!("mail:{} {}", m.message_id, m.subject),
                Line::Row(Choice::AllAccounts) => "search-all-accounts".to_owned(),
                Line::NoMail(t, _) => format!("status {t}"),
                Line::NoFolder => "status no folder".to_owned(),
            })
            .collect()
    })
    .map_err(gone)
}

/// The press of `keys` leaves `want` highlighted.
async fn moves(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, keys: &'static str, want: &str) -> Step<()> {
    key(cx, keys).await?;
    let got = highlighted(this, cx)?;
    println!("[palette-check] {keys}: {got:?}");
    if got.as_deref() != Some(want) {
        return Err(format!("{keys} highlighted {got:?}, expected {want}"));
    }
    let text = this.update(cx, |app, cx| app.palette_query(cx)).map_err(gone)?;
    if !text.is_empty() {
        return Err(format!("{keys} reached the field: {text:?}"));
    }
    Ok(())
}

/// The open conversation and the message the reader is opened at.
fn reader(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<(Option<String>, Option<String>, Option<String>)> {
    this.update(cx, |app, _| {
        let view = app.reader.thread.as_ref();
        (app.selected.clone(), view.map(|v| v.thread_id.clone()), view.and_then(|v| v.focused.clone()))
    })
    .map_err(gone)
}

/// Enter on the highlighted hit `hit`: the palette closes, the hit's conversation opens in its
/// mailbox, at the message found.
async fn open_hit(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, hit: &SearchResultItem, what: &str) -> Step<()> {
    let row = format!("mail:{}", hit.message_id);
    this.update(cx, |app, cx| {
        if let Some(p) = app.palette.as_mut() {
            p.active = Some(row.clone());
        }
        cx.notify();
    })
    .map_err(gone)?;
    key(cx, "enter").await?;
    let (thread, message) = (hit.thread_id.clone(), hit.message_id.clone());
    wait_until(this, cx, what, |app, _| {
        !app.palette_open()
            && app.selected.as_deref() == Some(thread.as_str())
            && app.reader.thread.as_ref().is_some_and(|v| v.thread_id == thread && v.focused.as_deref() == Some(message.as_str()))
    })
    .await
    .map_err(|e| format!("{e}; reader {:?}", reader(this, cx)))?;
    let (account, folder) = this.update(cx, |app, _| (app.sidebar.active_account.clone(), app.folder)).map_err(gone)?;
    println!("[palette-check] {what}: opened {} at {} in {account:?} {folder}", hit.thread_id, hit.message_id);
    Ok(())
}

impl WaftApp {
    pub(super) fn palette_check(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) {
        if self.mailbox.core.is_none() {
            println!("[palette-check] FAIL: needs --data-dir with --seed");
            std::process::exit(1);
        }
        cx.spawn_in(window, async move |this, cx| match run(&this, cx).await {
            Ok(()) => {
                println!("[palette-check] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[palette-check] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    if !super::super::list::list_settles(this, cx, Duration::from_secs(20)).await {
        return Err("the list did not settle".into());
    }
    wait_until(this, cx, "a conversation opens", |app, _| app.selected.is_some()).await?;
    let accounts: Vec<(String, String)> =
        this.update(cx, |app, _| app.mailbox.accounts.iter().map(|a| (a.id.clone(), a.email.clone())).collect()).map_err(gone)?;
    println!("[palette-check] accounts {accounts:?}");

    // Both during the press animation and after it comes to rest, and a cancelled click.
    click_search(this, cx, 60, true).await?;
    click_search(this, cx, 600, true).await?;
    click_search(this, cx, 60, false).await?;

    // ⌘K: every command, in its group, with its key hint. The panel comes in scaled from 0.97
    // and rests at exactly 1 (drawn as without the transform).
    let pressed = Instant::now();
    open(this, cx).await?;
    // A busy runner can resume the 30 ms key timer after the entire spring.
    // Sample the real opening at that offset, then wait for this same panel to settle.
    let opened = this.update(cx, |app, _| app.palette.as_ref().map(|p| p.opened)).map_err(gone)?
        .filter(|at| *at >= pressed).ok_or("no new palette after the shortcut")?;
    let entering = super::presence(opened, None, opened + Duration::from_millis(30)).scale;
    wait_until(this, cx, "the palette's entrance ends", |app, _| {
        app.palette.as_ref().is_some_and(|p| p.opened == opened && p.closed.is_none() && !super::presence(p.opened, p.closed, Instant::now()).moving)
    }).await?;
    let resting = this.update(cx, |app, _| app.palette.as_ref().map(|p| super::presence(p.opened, p.closed, Instant::now()).scale)).map_err(gone)?;
    // With Reduce Motion the scale is at 1 at once (positional, as motion's reducedMotion="user").
    let reduced = crate::motion::reduced_motion();
    println!("[palette-check] scale entering {entering:?}, at rest {resting:?}; Reduce Motion {reduced}");
    let started = if reduced { entering == 1. } else { (0.97..1.).contains(&entering) };
    if !started || resting != Some(1.) {
        return Err(format!("the panel's scale: entering {entering:?}, at rest {resting:?}"));
    }
    let shown = lines(this, cx)?;
    for line in &shown {
        println!("[palette-check]   {line}");
    }
    let ids: Vec<&str> = shown.iter().filter_map(|l| l.strip_prefix("cmd:")).map(|l| l.split(' ').next().unwrap_or("")).collect();
    let mut want = vec!["compose", "archive", "star", "move", "snooze", "flow", "sync", "go-inbox", "go-snoozed", "go-sent", "tour"];
    let account_ids: Vec<String> = accounts.iter().map(|(id, _)| format!("account-{id}")).collect();
    want.extend(account_ids.iter().map(String::as_str));
    want.extend(["account-add", "settings"]);
    let pages = ["general", "accounts", "reading", "compose", "ai", "translation", "shortcuts", "about"].map(|p| format!("settings-{p}"));
    want.extend(pages.iter().map(String::as_str));
    if ids != want {
        return Err(format!("the commands are {ids:?}, expected {want:?}"));
    }
    let headings: Vec<&String> = shown.iter().filter(|l| l.starts_with("# ")).collect();
    if headings != ["# 快捷动作", "# 前往", "# 账号", "# 设置"] {
        return Err(format!("the groups are {headings:?}"));
    }
    let comma = if cfg!(target_os = "macos") { "⌘," } else { "Ctrl+," };
    for (id, hint) in [("compose", "C"), ("archive", "E"), ("star", "S"), ("snooze", "L"), ("settings", comma), ("flow", ""), ("move", "")] {
        if !shown.iter().any(|l| l.starts_with(&format!("cmd:{id} ")) && l.ends_with(&format!("[{hint}]"))) {
            return Err(format!("{id} should show the key {hint:?}: {shown:?}"));
        }
    }
    if highlighted(this, cx)?.as_deref() != Some("cmd:compose") {
        return Err(format!("the first row should be highlighted, not {:?}", highlighted(this, cx)?));
    }

    // cmdk's keys.
    let first_account = format!("cmd:{}", account_ids[0]);
    moves(this, cx, "up", "cmd:compose").await?;
    moves(this, cx, "down", "cmd:archive").await?;
    moves(this, cx, "ctrl-j", "cmd:star").await?;
    moves(this, cx, "ctrl-p", "cmd:archive").await?;
    moves(this, cx, "end", "cmd:settings-about").await?;
    moves(this, cx, "down", "cmd:settings-about").await?;
    moves(this, cx, "home", "cmd:compose").await?;
    moves(this, cx, "alt-down", "cmd:go-inbox").await?;
    moves(this, cx, "alt-down", &first_account).await?;
    moves(this, cx, "alt-up", "cmd:go-inbox").await?;
    moves(this, cx, "alt-up", "cmd:compose").await?;
    moves(this, cx, "alt-up", "cmd:compose").await?;
    moves(this, cx, "cmd-down", "cmd:settings-about").await?;
    moves(this, cx, "alt-down", "cmd:settings-about").await?;
    moves(this, cx, "cmd-up", "cmd:compose").await?;
    moves(this, cx, "shift-down", "cmd:archive").await?;

    // Pinyin initials find their command first.
    typed(this, cx, "szkjj").await?;
    if highlighted(this, cx)?.as_deref() != Some("cmd:settings-shortcuts") {
        return Err(format!("\"szkjj\" highlighted {:?}", highlighted(this, cx)?));
    }

    // Esc: closed at once, on screen until its exit has played.
    dispatch(cx, "escape")?;
    let (open_now, shown_now) = this.update(cx, |app, _| (app.palette_open(), app.palette.is_some())).map_err(gone)?;
    println!("[palette-check] Esc: open {open_now}, still drawn {shown_now}");
    if open_now || !shown_now {
        return Err("Esc should close the palette while its exit is still drawn".into());
    }
    wait_until(this, cx, "the palette's exit ends", |app, _| app.palette.is_none()).await?;
    // ⌘K twice: open, then closed.
    open(this, cx).await?;
    key(cx, PALETTE_KEY).await?;
    if this.update(cx, |app, _| app.palette_open()).map_err(gone)? {
        return Err("⌘K didn't close the palette".into());
    }

    // 进入逐封处理, then a hit opened from the flow leaves it.
    open(this, cx).await?;
    typed(this, cx, "jrdclst").await?;
    key(cx, "enter").await?;
    wait_until(this, cx, "进入逐封处理 starts the flow", |app, _| app.flow.active).await?;
    println!("[palette-check] 进入逐封处理: in the flow");
    pause(cx, 400).await;
    open(this, cx).await?;
    typed(this, cx, "包裹").await?;
    expect_scope(this, cx, None)?;
    let found = results(this, cx, "包裹 in all mailboxes").await?;
    let parcel = found.iter().find(|r| r.subject.contains("包裹")).cloned().ok_or(format!("包裹 found {found:?}"))?;
    println!("[palette-check] 包裹: {:?}", parcel.highlighted_snippet);
    // The snippet is the text itself, the match marked, not the index's pairs.
    if parcel.highlighted_snippet.contains("您的 的包") || !parcel.highlighted_snippet.contains("您的\u{1}包裹\u{2}已发货") {
        return Err(format!("the 包裹 snippet isn't cut from the text: {:?}", parcel.highlighted_snippet));
    }
    open_hit(this, cx, &parcel, "a hit from the flow").await?;
    if this.update(cx, |app, _| app.flow.active).map_err(gone)? {
        return Err("opening a hit kept the flow".into());
    }

    // 切换到 another mailbox, where 包裹 isn't: 未找到匹配 and 在全部账号中搜索.
    let other = accounts.iter().find(|(id, _)| *id != parcel.account_id).cloned().ok_or("one mailbox only")?;
    open(this, cx).await?;
    typed(this, cx, &other.1).await?;
    if highlighted(this, cx)?.as_deref() != Some(format!("cmd:account-{}", other.0).as_str()) {
        return Err(format!("{} highlighted {:?}", other.1, highlighted(this, cx)?));
    }
    key(cx, "enter").await?;
    let want = other.0.clone();
    wait_until(this, cx, "切换到 the other mailbox", move |app, _| app.sidebar.active_account.as_deref() == Some(want.as_str())).await?;
    println!("[palette-check] 切换到 {}: done", other.0);
    if !super::super::list::list_settles(this, cx, Duration::from_secs(20)).await {
        return Err("the list did not settle".into());
    }
    open(this, cx).await?;
    typed(this, cx, "包裹").await?;
    expect_scope(this, cx, Some(&other.0))?;
    println!("[palette-check] scoped query confirmed");
    let none = results(this, cx, "包裹 in the other mailbox").await?;
    let shown = lines(this, cx)?;
    println!("[palette-check] 包裹 in {}: {shown:?}", other.0);
    if !none.is_empty() || shown != ["status 未找到匹配 “包裹” 的邮件", "search-all-accounts"] {
        return Err(format!("包裹 in {}: {shown:?}", other.0));
    }
    if highlighted(this, cx)?.as_deref() != Some("search-all-accounts") {
        return Err(format!("在全部账号中搜索 should be highlighted, not {:?}", highlighted(this, cx)?));
    }
    key(cx, "enter").await?;
    expect_scope(this, cx, None)?;
    println!("[palette-check] expanded query confirmed");
    let everywhere = results(this, cx, "包裹 in all mailboxes").await?;
    let shown = lines(this, cx)?;
    println!("[palette-check] 在全部账号中搜索: {shown:?}");
    if shown.first().map(String::as_str) != Some(format!("# 全部账号中的邮件 ({})", everywhere.len()).as_str())
        || !everywhere.iter().any(|r| r.message_id == parcel.message_id)
    {
        return Err(format!("在全部账号中搜索 listed {shown:?}"));
    }
    open_hit(this, cx, &parcel, "a hit in another mailbox").await?;
    let account = this.update(cx, |app, _| app.sidebar.active_account.clone()).map_err(gone)?;
    if account.as_deref() != Some(parcel.account_id.as_str()) {
        return Err(format!("the hit opened in {account:?}, not {}", parcel.account_id));
    }

    // Going back to an earlier query searches it again.
    open(this, cx).await?;
    typed(this, cx, "lumen").await?;
    results(this, cx, "lumen").await?;
    typed(this, cx, "lume").await?;
    typed(this, cx, "lumen").await?;
    if this.update(cx, |app, cx| app.palette_current(cx).is_some()).map_err(gone)? {
        return Err("lumen typed again showed its old answer at once".into());
    }
    results(this, cx, "lumen again").await?;
    key(cx, "escape").await?;

    // 切换到 全部邮箱.
    open(this, cx).await?;
    typed(this, cx, "qbyx").await?;
    key(cx, "enter").await?;
    wait_until(this, cx, "切换到 全部邮箱", |app, _| app.sidebar.active_account.is_none()).await?;
    println!("[palette-check] 切换到 全部邮箱: done");
    if !super::super::list::list_settles(this, cx, Duration::from_secs(20)).await {
        return Err("the list did not settle".into());
    }

    // A hit in a conversation of several messages opens at that message, from 待办事项.
    this.update(cx, |app, cx| app.show_todos(cx)).map_err(gone)?;
    wait_until(this, cx, "待办事项 shows", |app, _| app.folder == "todos").await?;
    pause(cx, 300).await;
    open(this, cx).await?;
    typed(this, cx, "migration").await?;
    let found = results(this, cx, "migration").await?;
    let core = this.update(cx, |app, _| app.mailbox.core.clone()).map_err(gone)?.ok_or("no core")?;
    let mut older = None;
    for hit in found.iter().filter(|r| !r.is_spam) {
        let detail = core.get_thread_detail(&hit.thread_id, false).map_err(|e| e.message().to_owned())?;
        if let Some(d) = detail.filter(|d| d.messages.len() > 1 && d.messages.last().is_some_and(|m| m.id != hit.message_id)) {
            println!("[palette-check] migration: {} has {} messages, the hit {} isn't the newest", hit.thread_id, d.messages.len(), hit.message_id);
            older = Some(hit.clone());
            break;
        }
    }
    let older = older.ok_or(format!("no hit on an older message of a longer conversation: {found:?}"))?;
    open_hit(this, cx, &older, "a hit on an older message, from 待办事项").await?;
    let folder = this.update(cx, |app, _| app.folder).map_err(gone)?;
    if folder != "inbox" {
        return Err(format!("the hit left the list in {folder}"));
    }

    // 新手引导.
    open(this, cx).await?;
    typed(this, cx, "xsyd").await?;
    key(cx, "enter").await?;
    wait_until(this, cx, "新手引导 starts the tour", |app, _| app.tour.phase == super::super::tour::Phase::Tour && !app.palette_open()).await?;
    println!("[palette-check] 新手引导: the tour shows");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{executor::block_on, future::ready};

    #[test]
    fn palette_search_uses_the_notification_time_when_both_futures_are_ready() {
        let due = Instant::now();
        let check = |at, notice| {
            let (send, received) = oneshot::channel();
            assert!(send.send((at, notice)).is_ok());
            block_on(wait_for_answer(received, due, ready(()), "search"))
        };
        assert!(check(due, SearchNotice::Answer).is_ok());
        assert_eq!(check(due + Duration::from_millis(1), SearchNotice::Answer).unwrap_err(), "timed out: search");
        assert_eq!(check(due, SearchNotice::Changed).unwrap_err(), "search: the palette or request changed while waiting");
        assert_eq!(check(due, SearchNotice::Failed).unwrap_err(), "search: the search failed");
    }

    #[test]
    fn palette_search_without_an_answer_times_out() {
        let (_send, received) = oneshot::channel();
        let result = block_on(wait_for_answer(received, Instant::now(), ready(()), "search"));
        assert_eq!(result.unwrap_err(), "timed out: search");

        let (send, received) = oneshot::channel();
        drop(send);
        let result = block_on(wait_for_answer(received, Instant::now(), ready(()), "search"));
        assert_eq!(result.unwrap_err(), "the window closed");
    }
}
