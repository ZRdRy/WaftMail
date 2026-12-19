//! `--demo flow-e2e:<imap>:<smtp>`: 逐封处理 end to end, driven by tests/flow_e2e.rs. On a new
//! data directory the window adds an account on the test's loopback servers, whose Inbox holds
//! "mail 1" (the newest) to "mail 10". It enters the flow and handles the first five cards as a
//! person does, with the keys and the 完成 button:
//!
//! 1. E: archived (counted);
//! 2. L, then 1: snoozed with the first choice (counted, with its toast);
//! 3. ⌫: deleted;
//! 4. S, then 完成: starred and archived (counted);
//! 5. V, "Projects", Enter: moved to the folder.
//!
//! Then, on "mail 6": T starts the card's translation and T again shows the original (the
//! engine is a loopback port that takes the request and never answers, so nothing leaves the
//! machine and the translation stays under way), R opens a reply window for it (closed again untouched, the mail
//! left as it was), and I opens AI 回复 over the card (Escape closes it).
//!
//! It checks the flow on the way (the card, 今日已处理, no mail marked read), then leaves it and
//! does the same to "mail 6" to "mail 10" from the list's row menu. It compares what the
//! database says of each pair, waits until every change has reached the server, prints
//! `[flow-e2e] check done` and waits for the test, which compares the pairs on the server.

use std::time::{Duration, Instant};

use gpui::{AppContext, AsyncWindowContext, Context, Keystroke, WeakEntity, Window};

use super::super::menu::{Entry, Item};
use super::super::{MenuAction, WaftApp};
use super::FlowAction;
use crate::model::ThreadAction;

const PASSWORD: &str = "loopback-app-password";
/// The mailbox, as tests/flow_e2e.rs makes it.
const USER: &str = "flow@example.test";

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

impl WaftApp {
    pub(in crate::app) fn flow_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ports: Vec<u16> = demo.split(':').skip(1).filter_map(|p| p.parse().ok()).collect();
        if ports.len() != 2 {
            println!("[flow-e2e] FAIL: usage --demo flow-e2e:<imap>:<smtp>");
            std::process::exit(1);
        }
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[flow-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        if !self.mailbox.accounts.is_empty() {
            println!("[flow-e2e] FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        cx.spawn_in(window, async move |this, cx| match run(&this, core, &ports, cx).await {
            Ok(()) => {
                println!("[flow-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[flow-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }

    /// The conversation whose subject is `subject`.
    fn e2e_thread(&self, subject: &str) -> Option<String> {
        self.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
    }

    /// The card's subject.
    fn e2e_card(&self) -> Option<String> {
        self.flow_current().map(|t| t.subject.clone())
    }
}

async fn wait_until(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    mut check: impl FnMut(&WaftApp) -> bool,
) -> Step<()> {
    let started = Instant::now();
    loop {
        if this
            .update(cx, |app, cx| {
                cx.notify();
                check(app)
            })
            .map_err(gone)?
        {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(60) {
            return Err(format!("timed out waiting for {what}"));
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Keys pressed as a person types them, each through the window's key bindings. Dispatched
/// in the window, not inside an update of the app: a dispatch that draws the window renders
/// the app, which an update would already hold.
async fn keys(_: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, keys: &[&'static str]) -> Step<()> {
    for key in keys {
        let stroke = Keystroke::parse(key).map_err(|e| format!("{key}: {e}"))?;
        cx.update(|window, cx| {
            window.dispatch_keystroke(stroke, cx);
        })
        .map_err(gone)?;
        pause(cx, 60).await;
    }
    Ok(())
}

/// Nothing waits in `pending_ops`: every change has reached the server.
async fn wait_pushed(core: &waftmail_core::Core, cx: &mut AsyncWindowContext, what: &str) -> Step<()> {
    let started = Instant::now();
    loop {
        let core2 = core.clone();
        let left = cx.background_spawn(async move { core2.count_pending_ops(None) }).await.map_err(|e| e.message().to_owned())?;
        if left == 0 {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(60) {
            return Err(format!("{what}: {left} changes still wait for the server"));
        }
        pause(cx, 100).await;
    }
}

async fn checkpoint(cx: &mut AsyncWindowContext, step: &str) -> Step<()> {
    println!("[flow-e2e] check {step}");
    let answer = cx
        .background_spawn(async move {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).map(|_| line)
        })
        .await
        .map_err(|e| e.to_string())?;
    match answer.trim() {
        "ok" => Ok(()),
        other => Err(format!("after {step} the server is wrong: {other}")),
    }
}

/// Where the conversation with `subject` is now: a move confirmed by the server files its
/// message under the folder it went to, as a conversation of its own id. Looked for in each
/// place a card can go (the Inbox, 稍后处理, the archive, the trash, spam and every label).
fn find_thread(core: &waftmail_core::Core, subject: &str) -> Step<String> {
    let err = |e: waftmail_core::Error| e.message().to_owned();
    let mut queries: Vec<waftmail_core::ThreadQuery> =
        ["inbox", "snoozed", "archive", "trash", "spam"].into_iter().map(waftmail_core::ThreadQuery::role).collect();
    for folder in core.list_folders(None).map_err(err)?.into_iter().filter(|f| f.role == "label") {
        queries.push(waftmail_core::ThreadQuery { folder_id: Some(folder.id), ..waftmail_core::ThreadQuery::role("label") });
    }
    for query in queries {
        if let Some(found) = core.list_threads(&query).map_err(err)?.into_iter().find(|t| t.subject == subject) {
            return Ok(found.id);
        }
    }
    Err(format!("{subject} is nowhere"))
}

/// What the database says of the conversation with `subject`, its id and dates aside.
fn state(core: &waftmail_core::Core, subject: &str) -> Step<String> {
    let id = find_thread(core, subject)?;
    let detail = core.get_thread_detail(&id, false).map_err(|e| e.message().to_owned())?.ok_or_else(|| format!("{id} is gone"))?;
    let s = detail.summary;
    let mut labels = s.labels.clone();
    labels.sort();
    Ok(format!(
        "unread {} starred {} inbox {} archived {} trash {} spam {} snoozed {} labels {:?} read-messages {}",
        s.is_unread,
        s.is_starred,
        s.in_inbox,
        s.is_archived,
        s.is_trash,
        s.is_spam,
        s.snooze_until.is_some(),
        labels,
        detail.messages.iter().filter(|m| !m.is_unread).count(),
    ))
}

/// The row menu's item `label` for `id` (in a submenu when `sub` names it): its action.
fn row_menu_action(app: &WaftApp, id: &str, sub: Option<&str>, label: &str) -> Option<MenuAction> {
    let entries = app.thread_menu_entries(vec![id.to_owned()]);
    let find = |entries: &[Entry], label: &str| {
        entries.iter().find_map(|e| match e {
            Entry::Item(Item { label: l, action, submenu, .. }) if l == label => Some((action.clone(), submenu.clone())),
            _ => None,
        })
    };
    match sub {
        Some(name) => {
            let (_, submenu) = find(&entries, name)?;
            let submenu = submenu?;
            // The first snooze choice.
            submenu.iter().find_map(|e| match e {
                Entry::Item(Item { action, .. }) if label.is_empty() => Some(action.clone()),
                Entry::Item(Item { label: l, action, .. }) if l == label => Some(action.clone()),
                _ => None,
            })
        }
        None => find(&entries, label).map(|(a, _)| a),
    }
}

async fn run(this: &WeakEntity<WaftApp>, core: waftmail_core::Core, ports: &[u16], cx: &mut AsyncWindowContext) -> Step<()> {
    use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(gone)
    };
    core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: USER.into(),
        display_name: Some("flow".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: ServerConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: ports[0],
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "127.0.0.1".into(),
            smtp_port: ports[1],
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
            login_name: None,
        },
    })
    .await
    .map_err(|e| e.message().to_owned())?;
    wait_until(this, cx, "the Inbox listed", |app| app.list_settled() && app.mailbox.threads.len() == 10).await?;
    wait_until(this, cx, "the folder Projects", |app| app.mailbox.folders.iter().any(|f| f.name == "Projects")).await?;
    wait_pushed(&core, cx, "the start").await?;
    let subjects: Vec<String> = (1..=10).map(|n| format!("mail {n}")).collect();
    let ids: Vec<String> = this
        .update(cx, |app, _| subjects.iter().map(|s| app.e2e_thread(s).unwrap_or_default()).collect())
        .map_err(gone)?;
    if ids.iter().any(String::is_empty) {
        return Err("not every mail is listed".into());
    }
    // Something open in the Inbox first (not marked read: opened by the list, as after a refresh).
    update(cx, &mut |app, _, cx| {
        app.selected = Some(ids[9].clone());
        app.load_thread();
        cx.notify();
    })?;

    // 逐封处理, from the list header's button.
    update(cx, &mut |app, window, cx| {
        app.run_flow_action(FlowAction::Enter, window, cx);
        window.focus(&app.focus, cx);
    })?;
    wait_until(this, cx, "the first card with its body", |app| {
        app.flow_displayed()
            && app.e2e_card().as_deref() == Some("mail 1")
            && app.flow_reply_card().is_some_and(|(v, ix)| v.cards[ix].body.is_some())
            && app.flow.switch.is_none()
    })
    .await?;
    println!("[flow-e2e] card: mail 1");

    // 1. E.
    keys(this, cx, &["e"]).await?;
    wait_until(this, cx, "mail 2 after E", |app| app.e2e_card().as_deref() == Some("mail 2") && app.flow.handled == 1).await?;
    println!("[flow-e2e] E archived mail 1; handled 1");

    // 2. L, then 1.
    keys(this, cx, &["l"]).await?;
    wait_until(this, cx, "the snooze choices", |app| app.menu.is_some()).await?;
    let above = this.update(cx, |app, _| app.menu.as_ref().and_then(|m| m.above)).map_err(gone)?;
    if above.is_none() {
        return Err("the snooze choices don't hang from the 稍后 button".into());
    }
    keys(this, cx, &["1"]).await?;
    wait_until(this, cx, "mail 3 after the snooze", |app| app.e2e_card().as_deref() == Some("mail 3") && app.flow.handled == 2).await?;
    let toasts = this.update(cx, |app, _| app.toast_titles()).map_err(gone)?;
    let snoozed = toasts.iter().find(|t| t.starts_with("将于 ") && t.ends_with(" 回到收件箱")).cloned();
    println!("[flow-e2e] L 1 snoozed mail 2; handled 2; toast {snoozed:?}");
    if snoozed.is_none() {
        return Err(format!("no snooze toast: {toasts:?}"));
    }

    // 3. ⌫.
    keys(this, cx, &["backspace"]).await?;
    wait_until(this, cx, "mail 4 after ⌫", |app| app.e2e_card().as_deref() == Some("mail 4")).await?;
    if this.update(cx, |app, _| app.flow.handled).map_err(gone)? != 2 {
        return Err("a deleted card was counted".into());
    }
    println!("[flow-e2e] ⌫ deleted mail 3; handled 2");

    // 4. S, then 完成.
    keys(this, cx, &["s"]).await?;
    wait_until(this, cx, "mail 4 starred", |app| app.flow_current().is_some_and(|t| t.subject == "mail 4" && t.starred)).await?;
    update(cx, &mut |app, window, cx| {
        // The 完成 button's click.
        if let Some(id) = app.flow_current_id() {
            app.flow.exit = super::ExitDir::Archive;
            app.mutate(vec![id], ThreadAction::Archive, window, cx);
        }
    })?;
    wait_until(this, cx, "mail 5 after 完成", |app| app.e2e_card().as_deref() == Some("mail 5") && app.flow.handled == 3).await?;
    println!("[flow-e2e] S then 完成 archived mail 4 starred; handled 3");

    // 5. V, "Projects", Enter.
    keys(this, cx, &["v"]).await?;
    wait_until(this, cx, "the folder picker", |app| app.moves.picker.is_some()).await?;
    pause(cx, 300).await;
    keys(this, cx, &["p", "r", "o", "j", "e", "c", "t", "s"]).await?;
    pause(cx, 200).await;
    keys(this, cx, &["enter"]).await?;
    wait_until(this, cx, "mail 6 after the move", |app| app.e2e_card().as_deref() == Some("mail 6") && app.moves.picker.is_none()).await?;
    let (handled, left) = this.update(cx, |app, _| (app.flow.handled, app.mailbox.threads.len())).map_err(gone)?;
    println!("[flow-e2e] V moved mail 5; handled {handled}, left {left}");
    if handled != 3 || left != 5 {
        return Err(format!("after five cards: handled {handled}, left {left}"));
    }

    // 6. T, R and I on the card (mail 6), which they leave as it was.
    let before = state(&core, &subjects[5])?;
    let messages = |core: &waftmail_core::Core| -> Step<usize> {
        let id = find_thread(core, "mail 6")?;
        Ok(core.get_thread_detail(&id, false).map_err(|e| e.message().to_owned())?.map_or(0, |d| d.messages.len()))
    };
    let count = messages(&core)?;
    // The engine: takes each request and keeps it, unanswered. (A refused or failed request
    // puts the original back at once, too soon to see the translation start.)
    let engine = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let engine_url = format!("http://127.0.0.1:{}/v1", engine.local_addr().map_err(|e| e.to_string())?.port());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in engine.incoming().flatten() {
            held.push(stream);
        }
    });
    core.save_translation_config(waftmail_core::models::SaveTranslationConfigRequest {
        provider: "custom_llm".into(),
        target_language: String::new(),
        auto_translate: "off".into(),
        deepl_endpoint: String::new(),
        microsoft_region: "global".into(),
        custom_base_url: engine_url,
        custom_model: "flow-e2e".into(),
        api_key: None,
    })
    .map_err(|e| e.to_string())?;
    update(cx, &mut |app, _, _| app.reader.translation.config = None)?;
    // The card's conversation is read after the card moves on, and T, R and I wait for it
    // (`flow_reply_card`). A busy runner can still be reading it when the keys arrive.
    let card_id = ids[5].clone();
    let shown = card_id.clone();
    wait_until(this, cx, "mail 6's conversation in the card", move |app| {
        app.selected.as_deref() == Some(shown.as_str())
            && !app.reader_waits()
            && app.flow_reply_card().is_some_and(|(view, _)| view.thread_id == shown)
    })
    .await?;
    keys(this, cx, &["t"]).await?;
    wait_until(this, cx, "the card's translation after T", move |app| {
        app.reader.translation.current.as_ref().is_some_and(|t| t.thread_id == card_id)
    })
    .await?;
    keys(this, cx, &["t"]).await?;
    wait_until(this, cx, "the original after T again", |app| app.reader.translation.current.is_none()).await?;
    println!("[flow-e2e] T translates mail 6, T again shows the original");

    let composers = |cx: &mut AsyncWindowContext| -> Step<Vec<gpui::AnyWindowHandle>> {
        cx.update(|_, cx| cx.windows().into_iter().filter(|w| w.downcast::<crate::compose::ComposeWindow>().is_some()).collect())
            .map_err(gone)
    };
    if !composers(cx)?.is_empty() {
        return Err("a compose window is open before R".into());
    }
    keys(this, cx, &["r"]).await?;
    let started = Instant::now();
    let opened = loop {
        let open = composers(cx)?;
        if !open.is_empty() || started.elapsed() > Duration::from_secs(10) {
            break open;
        }
        pause(cx, 50).await;
    };
    if opened.len() != 1 {
        return Err(format!("R opened {} compose windows", opened.len()));
    }
    println!("[flow-e2e] R opened a reply to mail 6");
    for handle in opened {
        cx.update(|_, cx| handle.update(cx, |_, window, _| window.remove_window())).map_err(gone)?.map_err(|e| e.to_string())?;
    }
    pause(cx, 300).await;
    update(cx, &mut |app, window, cx| window.focus(&app.focus, cx))?;

    keys(this, cx, &["i"]).await?;
    wait_until(this, cx, "AI 回复 after I", |app| app.reader.ai_reply.popover.as_ref().is_some_and(|p| p.open)).await?;
    keys(this, cx, &["escape"]).await?;
    wait_until(this, cx, "AI 回复 closed by Escape", |app| !app.reader.ai_reply.popover.as_ref().is_some_and(|p| p.open)).await?;
    println!("[flow-e2e] I opened AI 回复 over mail 6; Escape closed it");
    let still = this.update(cx, |app, _| (app.e2e_card(), app.flow.active)).map_err(gone)?;
    if still != (Some("mail 6".to_owned()), true) {
        return Err(format!("after T, R and I the flow shows {still:?}"));
    }
    let (after, count_after) = (state(&core, &subjects[5])?, messages(&core)?);
    if after != before || count_after != count {
        return Err(format!("T, R and I changed mail 6: {before} ({count}) → {after} ({count_after})"));
    }

    // Back to the Inbox: what was open there is open again.
    update(cx, &mut |app, window, cx| app.run_flow_action(FlowAction::Leave, window, cx))?;
    wait_until(this, cx, "the Inbox again", |app| !app.flow.active && app.flow.switch.is_none()).await?;
    let back = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?;
    println!("[flow-e2e] left the flow; open: {:?}", back.as_ref().map(|id| if *id == ids[9] { "mail 10" } else { "other" }));
    if back.as_deref() != Some(ids[9].as_str()) {
        return Err("the Inbox's open conversation wasn't given back".into());
    }

    // The same five actions from the list's row menu on mail 6 to mail 10.
    let run_action = |cx: &mut AsyncWindowContext, id: String, sub: Option<&'static str>, label: &'static str| -> Step<()> {
        this.update_in(cx, |app, window, cx| {
            let action = row_menu_action(app, &id, sub, label).ok_or_else(|| format!("no row menu item {label}"))?;
            app.run_menu_action(action, window, cx);
            Ok(())
        })
        .map_err(gone)?
    };
    run_action(cx, ids[5].clone(), None, "归档完成")?;
    run_action(cx, ids[6].clone(), Some("稍后提醒"), "")?;
    run_action(cx, ids[7].clone(), None, "移至废纸篓")?;
    run_action(cx, ids[8].clone(), None, "添加星标")?;
    run_action(cx, ids[8].clone(), None, "归档完成")?;
    run_action(cx, ids[9].clone(), None, "移到文件夹…")?;
    wait_until(this, cx, "the folder picker for mail 10", |app| app.moves.picker.is_some()).await?;
    pause(cx, 300).await;
    keys(this, cx, &["p", "r", "o", "j", "e", "c", "t", "s"]).await?;
    pause(cx, 200).await;
    keys(this, cx, &["enter"]).await?;
    wait_until(this, cx, "the Inbox empty", |app| app.list_settled() && app.mailbox.threads.is_empty()).await?;
    wait_pushed(&core, cx, "both halves").await?;

    // The database: each card as its list twin, none of them read.
    let mut wrong = Vec::new();
    for n in 0..5 {
        let (a, b) = (state(&core, &subjects[n])?, state(&core, &subjects[n + 5])?);
        println!("[flow-e2e] db mail {}: {a}", n + 1);
        println!("[flow-e2e] db mail {}: {b}", n + 6);
        if a != b {
            wrong.push(format!("mail {} ≠ mail {}", n + 1, n + 6));
        }
        if !a.starts_with("unread true") {
            wrong.push(format!("mail {} was marked read", n + 1));
        }
    }
    if !wrong.is_empty() {
        return Err(wrong.join("; "));
    }
    checkpoint(cx, "done").await?;
    Ok(())
}
