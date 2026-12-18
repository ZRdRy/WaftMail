//! `--demo list-e2e` (with `--data-dir … --seed-large N`, N in the thousands): the list's
//! paging, scopes, filters, refreshes and stale reads, checked against `list_threads` read
//! whole (no page, no cursor) for the same scope. Each step is printed; it ends with
//! `[list-e2e] PASS` and quits, or prints `[list-e2e] FAIL: …` and exits with 1.
//! tests/list_paging_e2e.rs runs it.

use std::time::{Duration, Instant};

use gpui::{px, AppContext, AsyncWindowContext, Context, ListOffset, WeakEntity, Window};
use waftmail_core::models::SearchResultItem;
use waftmail_core::{Core, DataChange, MailEvent, ThreadChange};

use super::list::list_settles;
use super::{Row, WaftApp};
use crate::model::{ListScope, ThreadAction, PAGE_SIZE};

type Step<T> = Result<T, String>;

impl WaftApp {
    pub(super) fn list_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list_e2e_demo(false, window, cx);
    }

    /// `--demo list-e2e-narrow`: the window opened narrow (`run_narrow`).
    pub(super) fn list_narrow_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list_e2e_demo(true, window, cx);
    }

    fn list_e2e_demo(&mut self, narrow: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else {
            println!("[list-e2e] FAIL: needs --data-dir with --seed-large");
            std::process::exit(1);
        };
        cx.spawn_in(window, async move |this, cx| match if narrow { run_narrow(&this, core, cx).await } else { run(&this, core, cx).await } {
            Ok(()) => {
                println!("[list-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[list-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

fn gone(_: anyhow::Error) -> String {
    "the window closed".to_owned()
}

async fn settle(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str) -> Step<()> {
    if list_settles(this, cx, Duration::from_secs(20)).await {
        Ok(())
    } else {
        Err(format!("the list did not settle: {what}"))
    }
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Polls `check` every 5 ms for up to ten seconds.
async fn wait_until(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, check: impl Fn(&WaftApp) -> bool) -> Step<()> {
    let started = Instant::now();
    loop {
        if this.update(cx, |app, _| check(app)).map_err(gone)? {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("timed out: {what}"));
        }
        pause(cx, 5).await;
    }
}

/// What the list holds: its ids, `listLimit`, `hasMoreThreads`, and whether 加载更早的邮件 is
/// its last row.
struct Shown {
    ids: Vec<String>,
    limit: usize,
    has_more: bool,
    footer: bool,
}

fn shown(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<Shown> {
    this.update(cx, |app, _| Shown {
        ids: app.mailbox.threads.iter().map(|t| t.id.clone()).collect(),
        limit: app.list.limit,
        has_more: app.list.has_more,
        footer: matches!(app.rows.last(), Some(Row::More)),
    })
    .map_err(gone)
}

/// A read made stale by a later choice: dropped when it comes back, leaving the list as `check`
/// found it. Reads run on other threads and may come back in any order; the stale one may
/// land after the list already shows the later choice (the steps below make it land last),
/// so it is waited for (up to ten seconds), not assumed to be in. The count it reached, or
/// the error `stale` names.
async fn stale_dropped(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, stale: &str, before: usize, got: &Shown) -> Step<usize> {
    let late = this.update(cx, |app, _| app.list.dropped <= before).map_err(gone)?;
    let waited = wait_until(this, cx, stale, |app| app.list.dropped > before).await;
    let now = this.update(cx, |app, _| app.list.dropped).map_err(gone)?;
    if waited.is_err() {
        return Err(format!("{stale}: dropped {before} → {now}, {} listed", got.ids.len()));
    }
    let when = if late { "after the list showed the later choice" } else { "before the later choice was shown" };
    println!("[list-e2e] {stale}: dropped {before} → {now}, the stale read came back {when}");
    let after = shown(this, cx)?;
    if after.ids != got.ids || after.has_more != got.has_more || after.footer != got.footer || after.limit != got.limit {
        return Err(format!("{stale}: the stale read changed the list, {} listed, {} before", after.ids.len(), got.ids.len()));
    }
    Ok(now)
}

/// Every conversation of the scope, read whole.
async fn everything(core: &Core, cx: &mut AsyncWindowContext, scope: &ListScope) -> Step<Vec<String>> {
    let (core, query) = (core.clone(), scope.query(1_000_000, None, None));
    let rows = cx
        .background_spawn(async move { core.list_threads(&query) })
        .await
        .map_err(|e| e.message().to_owned())?;
    Ok(rows.into_iter().map(|t| t.id).collect())
}

/// The list shows the first `limit` of the scope, in order, with 加载更早的邮件 exactly when
/// there are more.
async fn check(this: &WeakEntity<WaftApp>, core: &Core, cx: &mut AsyncWindowContext, what: &str, limit: usize) -> Step<Shown> {
    settle(this, cx, what).await?;
    let scope = this.update(cx, |app, _| app.list_scope()).map_err(gone)?.ok_or("no scope")?;
    let all = everything(core, cx, &scope).await?;
    let got = shown(this, cx)?;
    let want = &all[..all.len().min(limit)];
    if got.ids != want {
        let first = got.ids.iter().zip(want).position(|(a, b)| a != b);
        return Err(format!("{what}: {} listed, expected {} (first difference at {first:?})", got.ids.len(), want.len()));
    }
    let more = all.len() > want.len();
    if got.has_more != more || got.footer != more {
        return Err(format!("{what}: has more {} / footer {}, expected {more}", got.has_more, got.footer));
    }
    if got.limit != limit {
        return Err(format!("{what}: listLimit {}, expected {limit}", got.limit));
    }
    println!("[list-e2e] {what}: {} of {} listed, more {more}", got.ids.len(), all.len());
    Ok(got)
}

async fn scroll_to_end(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, want: usize) -> Step<()> {
    this.update(cx, |app, cx| {
        let last = app.rows.len().saturating_sub(1);
        app.list_state.scroll_to(ListOffset { item_ix: last, offset_in_item: px(0.) });
        cx.notify();
    })
    .map_err(gone)?;
    let waited = wait_until(this, cx, what, |app| app.mailbox.threads.len() >= want && app.list.settled()).await;
    waited.map_err(|e| {
        let state = this.update(cx, |app, _| {
            format!(
                "{} listed, {}; rows {} at {:?}, view {:?} of {:?}, reveal {}",
                app.mailbox.threads.len(),
                app.list.paging_state(),
                app.rows.len(),
                app.list_state.logical_scroll_top(),
                app.list_state.viewport_bounds().size.height,
                app.list_state.max_offset_for_scrollbar().y,
                app.list.reveal.get()
            )
        });
        format!("{e} ({})", state.unwrap_or_default())
    })
}

async fn run(this: &WeakEntity<WaftApp>, core: Core, cx: &mut AsyncWindowContext) -> Step<()> {
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(gone)
    };

    // The unified Inbox as the window opened on it: one page, more after it.
    let first = check(this, &core, cx, "unified Inbox at start", PAGE_SIZE).await?;
    if !first.has_more {
        return Err("the synthetic mailbox needs more than one page in the Inbox".into());
    }
    // Wide, the first conversation opened by itself (`refreshThreads` opens `threads[0]`).
    opened(this, cx, "unified Inbox at start", first.ids.first().map(String::as_str))?;
    // The folders and their counts come after the list, read off the UI thread (`bootstrap`),
    // and match what the database counts.
    wait_until(this, cx, "the folders and counts", |app| !app.mailbox.folders.is_empty()).await?;
    let mut shown: Vec<(String, u32, u32)> =
        this.update(cx, |app, _| app.mailbox.folders.iter().map(|f| (f.id.clone(), f.unread, f.total)).collect()).map_err(gone)?;
    let mut counted: Vec<(String, u32, u32)> = core
        .list_folders(None)
        .map_err(|e| e.message().to_owned())?
        .into_iter()
        .map(|f| (f.id, f.unread_count as u32, f.total_count as u32))
        .collect();
    shown.sort();
    counted.sort();
    if shown != counted {
        return Err(format!("the sidebar's counts {shown:?}, the database's {counted:?}"));
    }
    println!("[list-e2e] {} folders and their counts arrived after the list", shown.len());
    // The scrollbar counts the rows not drawn yet at their estimate (React's `estimateSize`),
    // and the open conversation, already in view, didn't scroll the list.
    let (content, estimate, top, selected) = this
        .update(cx, |app, _| {
            let view = f32::from(app.list_state.viewport_bounds().size.height);
            let content = view + f32::from(app.list_state.max_offset_for_scrollbar().y);
            let estimate: f32 = app.row_hints(&app.rows).into_iter().map(f32::from).sum();
            (content, estimate, app.list_state.logical_scroll_top(), app.selected.clone())
        })
        .map_err(gone)?;
    if (content - estimate).abs() > estimate * 0.05 {
        return Err(format!("the list's content counts {content:.0}px, its rows' estimates {estimate:.0}px"));
    }
    if selected.is_some() && (top.item_ix, f32::from(top.offset_in_item)) != (0, 0.) {
        return Err(format!("opening the first conversation scrolled the list to {top:?}"));
    }
    println!("[list-e2e] content {content:.0}px for {estimate:.0}px of estimates, list at the top");

    // Fail the first automatic read at the bottom. Repainting the error must leave
    // the button usable and not silently start a new read at the same cursor.
    super::mail::probe::start();
    update(cx, &mut |app, _, cx| {
        app.list.fail = true;
        app.list.delay = Some(Duration::from_millis(150));
        let last = app.rows.len().saturating_sub(1);
        app.list_state.scroll_to(ListOffset { item_ix: last, offset_in_item: px(0.) });
        cx.notify();
    })?;
    wait_until(this, cx, "automatic second page started", |app| app.list.loading_more()).await?;
    update(cx, &mut |app, _, _| {
        app.list.fail = false;
        app.list.delay = None;
    })?;
    wait_until(this, cx, "the failed page was reported", |app| {
        app.toasts_saying(super::list::FAILED_READ) == 1 && app.list.settled()
    }).await?;
    super::mail::probe::click(cx, "list-load-more").await?;
    wait_until(this, cx, "the retry button loaded page two", |app| app.mailbox.threads.len() == 2 * PAGE_SIZE).await?;
    check(this, &core, cx, "after retrying the second page with the button", 2 * PAGE_SIZE).await?;

    // J on the last conversation loaded reads the next page too.
    let mut last = String::new();
    update(cx, &mut |app, _, cx| {
        let n = app.mailbox.threads.len();
        let id = app.mailbox.threads[n - 2].id.clone();
        app.select_thread(&id);
        app.step(1, cx);
        last = app.mailbox.threads[n - 1].id.clone();
    })?;
    wait_until(this, cx, "J at the end", |app| app.mailbox.threads.len() >= 3 * PAGE_SIZE).await?;
    check(this, &core, cx, "after J at the end", 3 * PAGE_SIZE).await?;
    let selected = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    if selected.as_deref() != Some(last.as_str()) {
        return Err(format!("J opened {selected:?}, expected {last}"));
    }

    // One mailbox: its own Inbox from one page, the first conversation open.
    update(cx, &mut |app, window, cx| app.select_account(Some("acct-team".into()), window, cx))?;
    let team = check(this, &core, cx, "acct-team Inbox", PAGE_SIZE).await?;
    let (selected, accounts) = this
        .update(cx, |app, _| {
            (app.selected.clone(), app.mailbox.threads.iter().filter(|t| t.account_id != "acct-team").count())
        })
        .map_err(gone)?;
    if accounts != 0 {
        return Err(format!("{accounts} conversations of other mailboxes in acct-team's Inbox"));
    }
    if selected != team.ids.first().cloned() {
        return Err(format!("acct-team opened {selected:?}, expected its first conversation"));
    }
    if team.has_more {
        scroll_to_end(this, cx, "acct-team's second page", 2 * PAGE_SIZE).await?;
        check(this, &core, cx, "acct-team Inbox, two pages", 2 * PAGE_SIZE).await?;
    }
    let limit = this.update(cx, |app, _| app.list.limit).map_err(gone)?;

    // The filters, each and together; they keep listLimit, as in the app.
    for (unread, attachment, what) in [
        (true, false, "未读"),
        (true, true, "未读 + 有附件"),
        (false, true, "有附件"),
        (false, false, "全部"),
    ] {
        let before = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
        update(cx, &mut |app, _, cx| app.set_filters(unread, attachment, cx))?;
        let got = check(this, &core, cx, &format!("acct-team {what}"), limit).await?;
        // The open conversation stays while the filter keeps it; else the first opens.
        let want = before.filter(|id| got.ids.contains(id)).or_else(|| got.ids.first().cloned());
        opened(this, cx, &format!("acct-team {what}"), want.as_deref())?;
        let wrong = this
            .update(cx, |app, _| app.mailbox.threads.iter().filter(|t| (unread && !t.unread) || (attachment && !t.attachments)).count())
            .map_err(gone)?;
        if wrong != 0 {
            return Err(format!("{what}: {wrong} conversations outside the filter"));
        }
    }
    // A filter stays on in another folder (selectFolder keeps it), from one page there.
    update(cx, &mut |app, _, cx| {
        app.set_filters(true, false, cx);
        app.select_folder("archive", None, cx);
    })?;
    check(this, &core, cx, "acct-team 未读 in Archive", PAGE_SIZE).await?;
    let kept = this.update(cx, |app, _| app.list.only_unread && app.mailbox.threads.iter().all(|t| t.unread)).map_err(gone)?;
    if !kept {
        return Err("未读 was not kept in Archive".into());
    }
    update(cx, &mut |app, _, cx| {
        app.set_filters(false, false, cx);
        app.select_folder("inbox", None, cx);
    })?;
    check(this, &core, cx, "acct-team Inbox again", PAGE_SIZE).await?;

    // Every folder of all mailboxes, and labels: from one page each.
    update(cx, &mut |app, window, cx| app.select_account(None, window, cx))?;
    let all = check(this, &core, cx, "all mailboxes", PAGE_SIZE).await?;
    opened(this, cx, "all mailboxes", all.ids.first().map(String::as_str))?;
    for role in ["archive", "sent", "drafts", "trash", "spam", "starred", "snoozed", "inbox"] {
        update(cx, &mut |app, _, cx| app.select_folder(role, None, cx))?;
        let got = check(this, &core, cx, &format!("all mailboxes, {role}"), PAGE_SIZE).await?;
        opened(this, cx, &format!("all mailboxes, {role}"), got.ids.first().map(String::as_str))?;
    }
    let labels: Vec<(String, String, String)> = this
        .update(cx, |app, _| {
            app.mailbox
                .folders
                .iter()
                .filter(|f| f.role == "label" && !f.is_hidden && !f.is_system)
                .map(|f| (f.account_id.clone(), f.id.clone(), f.name.clone()))
                .collect()
        })
        .map_err(gone)?;
    for (account, id, name) in &labels {
        update(cx, &mut |app, window, cx| {
            app.select_account(Some(account.clone()), window, cx);
            app.select_folder("label", Some(id.clone()), cx);
        })?;
        let got = check(this, &core, cx, &format!("{account} label {name}"), PAGE_SIZE).await?;
        opened(this, cx, &format!("{account} label {name}"), got.ids.first().map(String::as_str))?;
    }

    // Refreshes keep the pages loaded, the open conversation and where the list is.
    update(cx, &mut |app, window, cx| app.select_account(None, window, cx))?;
    settle(this, cx, "back to all mailboxes").await?;
    scroll_to_end(this, cx, "page 2 again", 2 * PAGE_SIZE).await?;
    scroll_to_end(this, cx, "page 3 again", 3 * PAGE_SIZE).await?;
    let open = this.update(cx, |app, _| app.mailbox.threads[200].id.clone()).map_err(gone)?;
    update(cx, &mut |app, _, cx| {
        app.select_thread(&open);
        app.list_state.scroll_to(ListOffset { item_ix: 150, offset_in_item: px(20.) });
        cx.notify();
    })?;
    pause(cx, 100).await;
    let top = this.update(cx, |app, _| app.list_state.logical_scroll_top()).map_err(gone)?;
    let (target, account) = this
        .update(cx, |app, _| (app.mailbox.threads[210].id.clone(), app.mailbox.threads[210].account_id.clone()))
        .map_err(gone)?;
    for (what, change, ids) in [
        ("a precise change on page 2 (only that row read)", ThreadChange::Unread, true),
        ("a change to a whole mailbox (the list read again)", ThreadChange::Read, false),
    ] {
        let patched = this.update(cx, |app, _| app.list.patched).map_err(gone)?;
        let (writer, id) = (core.clone(), target.clone());
        cx.background_spawn(async move { writer.mutate_threads(&[id], change, false) })
            .await
            .map_err(|e| e.message().to_owned())?;
        let change = DataChange {
            account_id: account.clone(),
            account_changed: false,
            folders_changed: false,
            thread_ids: ids.then(|| vec![target.clone()]),
        };
        update(cx, &mut |app, window, cx| app.on_mail_event(MailEvent::DataChanged(Some(change.clone())), window, cx))?;
        // Gathered for 70 ms first. A busy runner can fire that timer late, and the list
        // counts as settled until the read starts, so wait for the gathered refresh itself.
        wait_until(this, cx, what, |app| !app.mail.refresh_pending()).await?;
        let got = check(this, &core, cx, what, 3 * PAGE_SIZE).await?;
        let (selected, now_top, unread) = this
            .update(cx, |app, _| {
                (app.selected.clone(), app.list_state.logical_scroll_top(), app.mailbox.thread(&target).map(|t| t.unread))
            })
            .map_err(gone)?;
        if selected.as_deref() != Some(open.as_str()) {
            return Err(format!("{what}: the open conversation became {selected:?}"));
        }
        if now_top != top {
            return Err(format!("{what}: the list moved from {top:?} to {now_top:?}"));
        }
        if unread != Some(ids) || got.ids.len() != 3 * PAGE_SIZE {
            return Err(format!("{what}: the change isn't shown ({unread:?})"));
        }
        // Only the precise change is read row by row (`canPatch`).
        let now = this.update(cx, |app, _| app.list.patched).map_err(gone)?;
        if (now == patched + 1) != ids {
            return Err(format!("{what}: rows patched {patched} → {now}"));
        }
    }
    // A conversation archived elsewhere leaves; the list still holds 450.
    let archived = this.update(cx, |app, _| app.mailbox.threads[5].clone()).map_err(gone)?;
    let (writer, id) = (core.clone(), archived.id.clone());
    cx.background_spawn(async move { writer.mutate_threads(&[id], ThreadChange::Archive, false) })
        .await
        .map_err(|e| e.message().to_owned())?;
    let change = DataChange {
        account_id: archived.account_id.clone(),
        account_changed: false,
        folders_changed: false,
        thread_ids: Some(vec![archived.id.clone()]),
    };
    update(cx, &mut |app, window, cx| app.on_mail_event(MailEvent::DataChanged(Some(change.clone())), window, cx))?;
    wait_until(this, cx, "a conversation archived elsewhere", |app| !app.mail.refresh_pending()).await?;
    let got = check(this, &core, cx, "a conversation archived elsewhere", 3 * PAGE_SIZE).await?;
    if got.ids.contains(&archived.id) {
        return Err("the archived conversation is still listed".into());
    }
    let selected = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    if selected.as_deref() != Some(open.as_str()) {
        return Err(format!("after the archive elsewhere the open conversation became {selected:?}"));
    }

    // Archiving here: it leaves at once, the next one opens, and the refresh keeps that.
    let (gone_id, next) = this.update(cx, |app, _| (app.mailbox.threads[3].id.clone(), app.mailbox.threads[4].id.clone())).map_err(gone)?;
    update(cx, &mut |app, window, cx| {
        app.select_thread(&gone_id);
        app.mutate(vec![gone_id.clone()], ThreadAction::Archive, window, cx);
    })?;
    let (selected, listed) =
        this.update(cx, |app, _| (app.selected.clone(), app.mailbox.threads.iter().any(|t| t.id == gone_id))).map_err(gone)?;
    if listed || selected.as_deref() != Some(next.as_str()) {
        return Err(format!("archive here: still listed {listed}, open {selected:?}, expected {next}"));
    }
    check(this, &core, cx, "after archiving here", 3 * PAGE_SIZE).await?;
    let selected = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    if selected.as_deref() != Some(next.as_str()) {
        return Err(format!("after the refresh the open conversation became {selected:?}"));
    }

    // Stale reads are dropped: two scopes chosen before the first read came back, and a
    // page asked for before a filter changed. Each stale read comes back last (300 ms against
    // 30 ms), after the list shows the later choice, which it must leave as it is.
    let dropped = this.update(cx, |app, _| app.list.dropped).map_err(gone)?;
    update(cx, &mut |app, window, cx| {
        app.list.delay = Some(Duration::from_millis(300));
        app.select_account(Some("acct-personal".into()), window, cx);
        app.list.delay = Some(Duration::from_millis(30));
        app.select_folder("archive", None, cx);
    })?;
    let got = check(this, &core, cx, "acct-personal archive, chosen right after acct-personal", PAGE_SIZE).await?;
    let now = stale_dropped(this, cx, "stale scope", dropped, &got).await?;
    let (folder, account) = this.update(cx, |app, _| (app.folder, app.sidebar.active_account.clone())).map_err(gone)?;
    if folder != "archive" || account.as_deref() != Some("acct-personal") {
        return Err(format!("stale scope: dropped {} → {now}, {folder} of {account:?}", dropped));
    }
    let wrong = this.update(cx, |app, _| app.mailbox.threads.iter().filter(|t| t.account_id != "acct-personal").count()).map_err(gone)?;
    if wrong != 0 || got.ids.is_empty() {
        return Err(format!("stale scope: {wrong} of other mailboxes, {} listed", got.ids.len()));
    }
    update(cx, &mut |app, window, cx| {
        app.list.delay = None;
        app.select_account(None, window, cx);
    })?;
    // The page is asked for while nothing else is read (a refresh after a change in the
    // database would make it wait instead of reading).
    let mut dropped = 0;
    for attempt in 0.. {
        settle(this, cx, "all mailboxes again").await?;
        let mut asked = false;
        update(cx, &mut |app, _, cx| {
            if app.list.settled() {
                dropped = app.list.dropped;
                app.list.delay = Some(Duration::from_millis(300));
                app.load_more(cx);
                app.list.delay = Some(Duration::from_millis(30));
                app.set_filters(true, false, cx);
                asked = true;
            }
        })?;
        if asked {
            break;
        }
        if attempt == 20 {
            return Err("the list never stayed settled".into());
        }
    }
    let got = check(this, &core, cx, "未读, chosen while a page was being read", PAGE_SIZE).await?;
    let now = stale_dropped(this, cx, "stale page", dropped, &got).await?;
    if got.ids.len() > PAGE_SIZE {
        return Err(format!("stale page: dropped {dropped} → {now}, {} listed", got.ids.len()));
    }

    // Opened while 未读 is on, it stays open after a refresh drops it from the list.
    let unread = this.update(cx, |app, _| app.mailbox.threads.get(2).map(|t| t.id.clone())).map_err(gone)?.ok_or("no unread mail")?;
    update(cx, &mut |app, _, _| {
        app.list.delay = None;
        app.select_thread(&unread);
    })?;
    // Marked read once it has been read for the reader (app/detail.rs), then a refresh.
    wait_until(this, cx, "the one opened under 未读 marked read", |app| app.mailbox.thread(&unread).is_some_and(|t| !t.unread)).await?;
    update(cx, &mut |app, _, cx| app.refresh_all(None, cx))?;
    let got = check(this, &core, cx, "未读 after opening one", PAGE_SIZE).await?;
    let selected = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    if got.ids.contains(&unread) || selected.as_deref() != Some(unread.as_str()) {
        return Err(format!("the one opened under 未读: listed {}, open {selected:?}", got.ids.contains(&unread)));
    }
    update(cx, &mut |app, _, cx| app.set_filters(false, false, cx))?;
    check(this, &core, cx, "全部 again", PAGE_SIZE).await?;

    // A search hit in another mailbox, far down its archive: the list moves to that
    // mailbox's Inbox and the conversation stays open, outside the list.
    update(cx, &mut |app, window, cx| app.select_account(Some("acct-work".into()), window, cx))?;
    settle(this, cx, "acct-work").await?;
    let archive = ListScope { account_id: Some("acct-team".into()), folder_role: "archive".into(), ..ListScope::inbox() };
    let deep = everything(&core, cx, &archive).await?.into_iter().last().ok_or("acct-team has no archive")?;
    let (reader, id) = (core.clone(), deep.clone());
    let detail = cx
        .background_spawn(async move { reader.get_thread_detail(&id, false) })
        .await
        .map_err(|e| e.message().to_owned())?
        .ok_or("the archived conversation is gone")?;
    let message = detail.messages.last().ok_or("no message")?;
    let hit = SearchResultItem {
        thread_id: deep.clone(),
        message_id: message.id.clone(),
        account_id: "acct-team".into(),
        account_color: String::new(),
        subject: detail.summary.subject.clone(),
        from_name: String::new(),
        from_email: String::new(),
        highlighted_snippet: String::new(),
        is_spam: false,
        date: message.date,
        is_unread: false,
        has_attachments: false,
    };
    update(cx, &mut |app, _, cx| app.open_search_hit(&hit, cx))?;
    // Read and checked in the background first (app/detail.rs).
    wait_until(this, cx, "the search hit opened", |app| app.selected.as_deref() == Some(deep.as_str())).await?;
    let got = check(this, &core, cx, "acct-team Inbox after a search hit in its archive", PAGE_SIZE).await?;
    let (selected, account, reader_open) = this
        .update(cx, |app, _| (app.selected.clone(), app.sidebar.active_account.clone(), app.selected_thread().map(|t| t.id.clone())))
        .map_err(gone)?;
    if selected.as_deref() != Some(deep.as_str()) || reader_open.as_deref() != Some(deep.as_str()) || got.ids.contains(&deep) {
        return Err(format!("search hit: open {selected:?} / {reader_open:?}, listed {}", got.ids.contains(&deep)));
    }
    if account.as_deref() != Some("acct-team") {
        return Err(format!("search hit: the list shows {account:?}"));
    }
    // A refresh keeps it open.
    update(cx, &mut |app, _, cx| app.refresh_all(None, cx))?;
    check(this, &core, cx, "acct-team Inbox refreshed", PAGE_SIZE).await?;
    let selected = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    if selected.as_deref() != Some(deep.as_str()) {
        return Err(format!("the search hit was closed by a refresh: {selected:?}"));
    }
    reader_reads(this, &core, cx, &hit).await?;
    refresh_mid_page(this, &core, cx).await?;
    narrow(this, &core, cx).await
}

/// The open conversation is `want`: after a list read, `refreshThreads` keeps the one open
/// while the list holds it; else, wide, the first opens (not marked read), and narrow none.
fn opened(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, want: Option<&str>) -> Step<()> {
    let selected = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    if selected.as_deref() != want {
        return Err(format!("{what}: {selected:?} open, expected {want:?}"));
    }
    println!("[list-e2e] {what}: opened {}", want.unwrap_or("nothing"));
    Ok(())
}

/// Narrow (below 964px, one column) nothing opens by itself, after a switch of mailbox or
/// folder or a filter change; a conversation picked stays open while the filter keeps it.
async fn narrow(this: &WeakEntity<WaftApp>, core: &Core, cx: &mut AsyncWindowContext) -> Step<()> {
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(gone)
    };
    update(cx, &mut |app, window, cx| {
        app.set_filters(false, false, cx);
        window.resize(gpui::size(px(900.), px(820.)));
    })?;
    wait_until(this, cx, "the window narrowed", |app| app.narrow()).await?;
    update(cx, &mut |app, window, cx| app.select_account(Some("acct-team".into()), window, cx))?;
    check(this, core, cx, "narrow: acct-team Inbox", PAGE_SIZE).await?;
    opened(this, cx, "narrow: acct-team Inbox", None)?;
    update(cx, &mut |app, _, cx| app.select_folder("archive", None, cx))?;
    check(this, core, cx, "narrow: acct-team Archive", PAGE_SIZE).await?;
    opened(this, cx, "narrow: acct-team Archive", None)?;
    update(cx, &mut |app, _, cx| app.select_folder("inbox", None, cx))?;
    check(this, core, cx, "narrow: acct-team Inbox again", PAGE_SIZE).await?;
    update(cx, &mut |app, _, cx| app.set_filters(true, false, cx))?;
    let unread = check(this, core, cx, "narrow: acct-team 未读", PAGE_SIZE).await?;
    opened(this, cx, "narrow: acct-team 未读", None)?;
    // Picked (and so marked read), it stays open with the filter off: the list holds it.
    let pick = unread.ids.get(1).cloned().ok_or("narrow: fewer than two unread conversations")?;
    update(cx, &mut |app, _, cx| {
        app.select_thread(&pick);
        cx.notify();
    })?;
    pause(cx, 300).await;
    update(cx, &mut |app, _, cx| app.set_filters(false, false, cx))?;
    let all = check(this, core, cx, "narrow: acct-team 全部", PAGE_SIZE).await?;
    if !all.ids.contains(&pick) {
        return Err(format!("narrow: {pick} is not in acct-team's first page"));
    }
    opened(this, cx, "narrow: acct-team 全部", Some(&pick))
}

/// `--demo list-e2e-narrow` (the window opened below 964px): nothing opens as the list first
/// loads, nor after a switch of mailbox.
async fn run_narrow(this: &WeakEntity<WaftApp>, core: Core, cx: &mut AsyncWindowContext) -> Step<()> {
    let narrow = this.update(cx, |app, _| app.narrow()).map_err(gone)?;
    if !narrow {
        return Err("list-e2e-narrow needs a window below 964px (--size 900x820)".into());
    }
    check(this, &core, cx, "narrow start: unified Inbox", PAGE_SIZE).await?;
    opened(this, cx, "narrow start: unified Inbox", None)?;
    this.update_in(cx, |app, window, cx| app.select_account(Some("acct-work".into()), window, cx)).map_err(gone)?;
    check(this, &core, cx, "narrow start: acct-work Inbox", PAGE_SIZE).await?;
    opened(this, cx, "narrow start: acct-work Inbox", None)
}

/// A refresh arriving while a page is being read (the mail code's change after a conversation
/// opened marked itself read), and the other way round: the page lands after the refresh,
/// nothing stalls and nothing is dropped. Then a scroll right after a conversation opened
/// stays where it was scrolled.
async fn refresh_mid_page(this: &WeakEntity<WaftApp>, core: &Core, cx: &mut AsyncWindowContext) -> Step<()> {
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(gone)
    };
    let slow = Duration::from_millis(300);
    update(cx, &mut |app, window, cx| {
        app.list.delay = None;
        app.select_account(Some("acct-team".into()), window, cx);
        app.select_folder("inbox", None, cx);
    })?;
    let first = check(this, core, cx, "acct-team Inbox, before a refresh mid-page", PAGE_SIZE).await?;
    if !first.has_more {
        return Err("acct-team's Inbox needs more than two pages".into());
    }
    let unread = this
        .update(cx, |app, _| app.mailbox.threads.iter().find(|t| t.unread).map(|t| (t.id.clone(), t.account_id.clone())))
        .map_err(gone)?
        .ok_or("no unread conversation in acct-team's Inbox")?;

    // 1. The page asked for, then an unread conversation opened: marked read once it is read,
    // and the mail code's change for that arrives while the page is still being read.
    update(cx, &mut |app, _, cx| {
        app.list.delay = Some(slow);
        app.load_more(cx);
        app.select_thread(&unread.0);
    })?;
    wait_until(this, cx, "the conversation opened marked read", |app| app.mailbox.thread(&unread.0).is_some_and(|t| !t.unread)).await?;
    let change = DataChange { account_id: unread.1.clone(), account_changed: false, folders_changed: false, thread_ids: Some(vec![unread.0.clone()]) };
    let paging = this.update(cx, |app, _| app.list.loading_more()).map_err(gone)?;
    if !paging {
        return Err("the page was read before the change arrived: nothing was tested".into());
    }
    update(cx, &mut |app, window, cx| app.on_mail_event(MailEvent::DataChanged(Some(change.clone())), window, cx))?;
    wait_until(this, cx, "the refresh started while the page is read", |app| app.list.refreshing() && app.list.loading_more()).await?;
    let waited = wait_until(this, cx, "the page after a refresh mid-page", |app| app.mailbox.threads.len() >= 2 * PAGE_SIZE && app.list.settled()).await;
    waited.map_err(|e| format!("{e} ({})", this.update(cx, |app, _| app.list.paging_state()).unwrap_or_default()))?;
    check(this, core, cx, "a page read across a refresh", 2 * PAGE_SIZE).await?;
    let open = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    if open.as_deref() != Some(unread.0.as_str()) {
        return Err(format!("the refresh mid-page opened {open:?}, expected {}", unread.0));
    }

    // 2. A refresh under way when the page is asked for: the page waits for it, then is read.
    let (target, account) = this
        .update(cx, |app, _| (app.mailbox.threads[10].id.clone(), app.mailbox.threads[10].account_id.clone()))
        .map_err(gone)?;
    let (writer, id) = (core.clone(), target.clone());
    cx.background_spawn(async move { writer.mutate_threads(&[id], ThreadChange::Unread, false) })
        .await
        .map_err(|e| e.message().to_owned())?;
    let change = DataChange { account_id: account, account_changed: false, folders_changed: false, thread_ids: Some(vec![target.clone()]) };
    update(cx, &mut |app, window, cx| app.on_mail_event(MailEvent::DataChanged(Some(change.clone())), window, cx))?;
    wait_until(this, cx, "the refresh under way", |app| app.list.refreshing()).await?;
    update(cx, &mut |app, _, cx| app.load_more(cx))?;
    let waiting = this.update(cx, |app, _| app.list.loading_more() && app.list.refreshing()).map_err(gone)?;
    if !waiting {
        return Err("the page didn't wait for the refresh under way".into());
    }
    let waited = wait_until(this, cx, "the page after a refresh it waited for", |app| !app.list.has_more && app.list.settled()).await;
    waited.map_err(|e| format!("{e} ({})", this.update(cx, |app, _| app.list.paging_state()).unwrap_or_default()))?;
    let got = check(this, core, cx, "a page asked for during a refresh", 3 * PAGE_SIZE).await?;
    let unread_now = this.update(cx, |app, _| app.mailbox.thread(&target).map(|t| t.unread)).map_err(gone)?;
    if unread_now != Some(true) {
        return Err(format!("the refresh's change isn't shown ({unread_now:?})"));
    }
    update(cx, &mut |app, _, _| app.list.delay = None)?;

    // 3. Scrolled to the end in the same moment another conversation opened: the scroll stays
    // (the open row is brought into view once, as scrollToIndex does, never against a scroll).
    let last = got.ids.len();
    let first_id = got.ids[0].clone();
    update(cx, &mut |app, _, cx| {
        app.select_thread(&first_id);
        let end = app.rows.len().saturating_sub(1);
        app.list_state.scroll_to(ListOffset { item_ix: end, offset_in_item: px(0.) });
        cx.notify();
    })?;
    pause(cx, 300).await;
    let top = this.update(cx, |app, _| app.list_state.logical_scroll_top()).map_err(gone)?;
    if top.item_ix < last / 2 {
        return Err(format!("the list was pulled back to {top:?} after it was scrolled to the end"));
    }
    println!("[list-e2e] a refresh mid-page and a page during a refresh both land ({last} listed); a scroll right after opening stays");
    Ok(())
}

/// The id the reader shows cards for, if any.
fn reader_shows(app: &WaftApp) -> Option<String> {
    app.reader.thread.as_ref().map(|v| v.thread_id.clone())
}

async fn wait_for_reply(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, label: &str, id: &str) -> Step<()> {
    let what = format!("{label} ready for delivery");
    let result = wait_until(this, cx, &what, |app| app.detail.delayed_reply_ready()).await;
    if result.is_err() {
        let _ = this.update(cx, |app, _| {
            let newer = app.detail.delayed_reply_superseded();
            let selected = app.selected.as_deref() == Some(id);
            let waiting = app.reader_waits();
            println!("[list-e2e] delayed {label}: newer={newer}, selected={selected}, waiting={waiting}");
        });
    }
    result
}

/// The reader's reads (app/detail.rs): in the background with the skeleton meanwhile, a
/// result for a conversation no longer open dropped (but kept in memory), a conversation
/// opened again shown at once from memory, the neighbours read ahead, a search hit dropped
/// when something else was opened meanwhile, and one outside the list read for its summary
/// and marked read.
async fn reader_reads(this: &WeakEntity<WaftApp>, core: &Core, cx: &mut AsyncWindowContext, hit: &SearchResultItem) -> Step<()> {
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(gone)
    };
    let ids: Vec<String> = this.update(cx, |app, _| app.mailbox.threads.iter().map(|t| t.id.clone()).collect()).map_err(gone)?;
    let (a, b) = (ids[40].clone(), ids[80].clone());

    // A slow read of A, overtaken by B: A's result comes back while B is open and is dropped.
    let (release_a, waits) = this
        .update(cx, |app, cx| {
            app.detail.delay = Some(Duration::from_millis(300));
            app.select_thread(&a);
            let release = app.detail.hold_delayed_reply(&a, false);
            let skeleton = app.reader_waits() && app.reader.thread.is_none();
            // Reproduce a refresh of A before the worker drains the queue.
            // The real replacement read must reach the same delivery gate.
            app.load_thread();
            cx.notify();
            (release, skeleton && app.reader_waits() && app.reader.thread.is_none())
        })
        .map_err(gone)?;
    if !waits {
        return Err("opening a conversation not read yet did not show the skeleton".into());
    }
    // The worker coalesces queued reads. Let it finish reading A before selecting B,
    // then hold B's reply so even a slow frame sees the state after A alone arrived.
    wait_for_reply(this, cx, "A", &a).await?;
    let release_b = this
        .update(cx, |app, cx| {
            app.select_thread(&b);
            cx.notify();
            app.detail.hold_delayed_reply(&b, false)
        })
        .map_err(gone)?;
    release_a.send(()).map_err(|_| "A read stopped before delivery")?;
    wait_for_reply(this, cx, "B", &b).await?;
    let (selected_b, shown, waits, a_kept) = this
        .update(cx, |app, _| {
            let selected_b = app.selected.as_deref() == Some(b.as_str());
            (selected_b, reader_shows(app), app.reader_waits(), app.detail.cache.get(&a, false).is_some())
        })
        .map_err(gone)?;
    if !selected_b || shown.is_some() || !waits {
        let shown = match shown.as_deref() {
            None => "none",
            Some(id) if id == a.as_str() => "A",
            Some(id) if id == b.as_str() => "B",
            Some(_) => "other",
        };
        return Err(format!("after stale A arrived: selected B {selected_b}, reader shows {shown}, waiting {waits}"));
    }
    if !a_kept {
        return Err("the stale read was not kept in memory".into());
    }
    release_b.send(()).map_err(|_| "B read stopped before delivery")?;
    wait_until(this, cx, "B read", |app| reader_shows(app).as_deref() == Some(b.as_str()) && !app.reader_waits()).await?;
    println!("[list-e2e] reader: skeleton while reading, stale A cached only, B shown after release");

    // A again: from memory at once, in the same frame.
    let mut at_once = None;
    update(cx, &mut |app, _, cx| {
        app.detail.delay = None;
        app.select_thread(&a);
        at_once = reader_shows(app);
        cx.notify();
    })?;
    if at_once.as_deref() != Some(a.as_str()) {
        return Err(format!("{a} opened again was not shown from memory: {at_once:?}"));
    }
    // Its neighbours are read ahead 160ms after it opened.
    let (above, below) = (ids[39].clone(), ids[41].clone());
    wait_until(this, cx, "the neighbours read ahead", |app| {
        app.detail.cache.get(&above, false).is_some() && app.detail.cache.get(&below, false).is_some()
    })
    .await?;
    let mut at_once = None;
    update(cx, &mut |app, _, cx| {
        app.step(1, cx);
        at_once = reader_shows(app);
        cx.notify();
    })?;
    if at_once.as_deref() != Some(below.as_str()) {
        return Err(format!("J to a neighbour read ahead was not shown at once: {at_once:?}"));
    }
    println!("[list-e2e] reader: opened again from memory; neighbours read ahead, J shows the next at once");

    // Hide during the fresh read started by J. The open mail stays visible, but the old
    // prefetch and the reply to that read must not warm the neighbours back up.
    update(cx, &mut |app, _, _| app.trim_inactive_caches())?;
    pause(cx, 400).await;
    let trimmed = this.update(cx, |app, _| {
        reader_shows(app).as_deref() == Some(below.as_str())
            && app.detail.cache.get(&below, false).is_some()
            && [&a, &b, &above, &ids[42]].iter().all(|id| app.detail.cache.get(id, false).is_none())
    }).map_err(gone)?;
    if !trimmed {
        return Err("hidden reader lost the open conversation or kept inactive neighbours".into());
    }
    println!("[list-e2e] reader: trimming during a read keeps only the open conversation");

    // A search hit overtaken by a click on another conversation: the hit is dropped.
    let other = ids[5].clone();
    update(cx, &mut |app, _, cx| {
        app.open_search_hit(hit, cx);
        app.select_thread(&other);
        cx.notify();
    })?;
    pause(cx, 400).await;
    let selected = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    if selected.as_deref() != Some(other.as_str()) {
        return Err(format!("an overtaken search hit was opened: {selected:?}"));
    }
    println!("[list-e2e] reader: an overtaken search hit is dropped");

    // A conversation outside the list, opened (as a notification or a to-do does): read for
    // its summary, then shown and marked read.
    let scope = ListScope { account_id: Some("acct-personal".into()), folder_role: "archive".into(), only_unread: true, ..ListScope::inbox() };
    let outside = everything(core, cx, &scope).await?.into_iter().next().ok_or("acct-personal has no unread archived mail")?;
    let listed = this.update(cx, |app, _| app.mailbox.threads.iter().any(|t| t.id == outside)).map_err(gone)?;
    if listed {
        return Err(format!("{outside} is listed"));
    }
    let mut waits = false;
    update(cx, &mut |app, _, cx| {
        app.select_thread(&outside);
        waits = app.reader_waits();
        cx.notify();
    })?;
    if !waits {
        return Err("a conversation outside the list did not wait for its read".into());
    }
    wait_until(this, cx, "the one outside the list", |app| {
        reader_shows(app).as_deref() == Some(outside.as_str()) && app.selected_thread().is_some_and(|t| t.id == outside && !t.unread)
    })
    .await?;
    let (o, id) = (core.clone(), outside.clone());
    let unread = cx
        .background_spawn(async move { o.get_thread_detail(&id, false) })
        .await
        .map_err(|e| e.message().to_owned())?
        .is_some_and(|d| d.summary.is_unread);
    if unread {
        return Err(format!("{outside} opened outside the list is still unread in the database"));
    }
    let (asked, spent) = this.update(cx, |app, _| app.detail.stats.get()).map_err(gone)?;
    println!("[list-e2e] reader: one outside the list read, shown and marked read; {asked} background reads, {spent:?} on the UI thread showing them");
    Ok(())
}
