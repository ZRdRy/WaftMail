//! `--demo restore-e2e:<imap>:<smtp>`: driven by tests/restore_e2e.rs, against the test's
//! loopback servers, on a new data directory with one account added there. Three steps, each
//! ending with `[restore-e2e] check <step>` and a wait for the test, which looks at the server,
//! to answer `ok` on stdin:
//!
//! 1. `ime`: V opens 移到文件夹 for the open conversation; text marked by an input method goes
//!    in through the search box's input handler (`replace_and_mark_text_in_range`), and Enter
//!    while it is marked picks nothing (MovePicker's `isComposing` guard); the committed text
//!    (`replace_text_in_range`) then filters the list, and Enter moves the conversation there.
//! 2. `snooze`: a row's right-click menu, 稍后提醒 › its fourth time, from the keyboard: the
//!    choice is remembered (`rememberSnoozeChoice`), saved as `ui.snooze.last`, and L on the
//!    open conversation opens the snooze choices on it.
//! 3. `restore`: the Trash open, two of its conversations ⌘-clicked, the batch bar's 恢复
//!    clicked: both leave the Trash, in the database and on the server.

use std::time::{Duration, Instant};

use gpui::{AppContext, AsyncWindowContext, Context, EntityInputHandler, Modifiers, WeakEntity, Window};

use super::menu::{Entry, Item, MenuStyle};
use super::multiselect_e2e::{bar_button, click, keys, right_click, row_point};
use super::{MenuAction, WaftApp};
use crate::model::ThreadAction;
use crate::move_targets::Destination;
use crate::snooze::SnoozeId;

const PASSWORD: &str = "loopback-app-password";
/// The mailbox, as tests/restore_e2e.rs makes it.
const USER: &str = "restore@example.test";

type Step<T> = Result<T, String>;

macro_rules! say {
    ($($arg:tt)*) => { println!("[restore-e2e] {}", format!($($arg)*)) };
}

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

impl WaftApp {
    pub(super) fn restore_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ports: Vec<u16> = demo.split(':').skip(1).filter_map(|p| p.parse().ok()).collect();
        if ports.len() != 2 {
            say!("FAIL: usage --demo restore-e2e:<imap>:<smtp>");
            std::process::exit(1);
        }
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            say!("FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        if !self.mailbox.accounts.is_empty() {
            say!("FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        cx.spawn_in(window, async move |this, cx| match run(&this, core, &ports, cx).await {
            Ok(()) => {
                say!("PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                say!("FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

async fn wait_until(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, what: &str, mut check: impl FnMut(&WaftApp) -> bool) -> Step<()> {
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
        if started.elapsed() > Duration::from_secs(60) {
            let state = this.update(cx, |app, _| subjects(app)).map_err(gone)?;
            return Err(format!("timed out waiting for {what} (listed {state:?})"));
        }
        pause(cx, 50).await;
    }
}

fn expect<T: PartialEq + std::fmt::Debug>(what: &str, got: T, want: T) -> Step<()> {
    if got == want { Ok(()) } else { Err(format!("{what}: {got:?}, expected {want:?}")) }
}

fn subjects(app: &WaftApp) -> Vec<String> {
    app.mailbox.threads.iter().map(|t| t.subject.clone()).collect()
}

fn id_of(app: &WaftApp, subject: &str) -> Option<String> {
    app.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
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

/// Says the step is done and waits for the test's answer about the server.
async fn checkpoint(cx: &mut AsyncWindowContext, step: &str) -> Step<()> {
    println!("[restore-e2e] check {step}");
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

/// The picker's search text, whether an input method is composing in it, and the names it lists.
fn picker(app: &WaftApp, cx: &gpui::App) -> Option<(String, bool, Vec<String>)> {
    let p = app.moves.picker.as_ref()?;
    let input = p.input.read(cx);
    let (text, composing) = (input.text().to_owned(), input.composing());
    let (options, recent, others) = app.picker_rows(p, cx);
    let names = recent.into_iter().chain(others).map(|i| options[i].name.clone()).collect();
    Some((text, composing, names))
}

async fn run(this: &WeakEntity<WaftApp>, core: waftmail_core::Core, ports: &[u16], cx: &mut AsyncWindowContext) -> Step<()> {
    use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};
    core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: USER.into(),
        display_name: Some("restore".into()),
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
    wait_until(this, cx, "the Inbox listed and its first conversation open", |app| {
        app.list_settled() && app.mailbox.threads.len() == 3 && app.selected.is_some()
    })
    .await?;
    wait_until(this, cx, "the folder Projects", |app| app.mailbox.folders.iter().any(|f| f.name == "Projects")).await?;
    wait_pushed(&core, cx, "the start").await?;
    // Wait past the normal 350 ms push debounce, then use the real toast. No MOVE
    // should reach the server, even when the old UID would be invalid after a move.
    for action in ["trash", "folder", "archive"] {
        this.update(cx, |app, cx| {
            let ids = vec![id_of(app, "inbox 2").unwrap()];
            if action == "folder" {
                let folder = app.mailbox.folders.iter().find(|f| f.name == "Projects").unwrap();
                let folder_ids = vec![(folder.account_id.clone(), folder.id.clone())];
                app.move_threads(ids, Destination::Folder { name: "Projects".into(), folder_ids }, cx);
            } else {
                app.apply(ids, if action == "trash" { ThreadAction::Trash } else { ThreadAction::Archive }, cx);
            }
        }).map_err(gone)?;
        pause(cx, 650).await;
        expect("moved out of Inbox", this.update(cx, |app, _| id_of(app, "inbox 2")).map_err(gone)?, None)?;
        let label = this.update_in(cx, |app, window, cx| app.press_newest_toast_action(window, cx)).map_err(gone)?;
        expect("undo button", label.as_deref(), Some("撤销"))?;
        wait_until(this, cx, "undo restores the original row", |app| {
            app.list_settled() && app.mailbox.threads.len() == 3 && id_of(app, "inbox 2").is_some()
        }).await?;
        wait_pushed(&core, cx, action).await?;
    }
    // Returning via the destination's own menu has the same race as the undo toast.
    for (action, folder, inverse) in [
        (ThreadAction::Spam, "spam", ThreadAction::NotSpam),
        (ThreadAction::Archive, "archive", ThreadAction::Unarchive),
        (ThreadAction::Trash, "trash", ThreadAction::Restore),
    ] {
        let original = this.update(cx, |app, cx| {
            let id = id_of(app, "inbox 2").unwrap();
            app.apply(vec![id.clone()], action, cx);
            app.select_folder(folder, None, cx);
            id
        }).map_err(gone)?;
        wait_until(this, cx, "the destination listed", |app| {
            app.list_settled() && id_of(app, "inbox 2").is_some()
        }).await?;
        pause(cx, 650).await;
        this.update(cx, |app, cx| {
            let id = id_of(app, "inbox 2").unwrap();
            app.apply(vec![id], inverse, cx);
            app.select_folder("inbox", None, cx);
        }).map_err(gone)?;
        wait_until(this, cx, "original row back without manual sync", |app| {
            app.list_settled() && id_of(app, "inbox 2").as_ref() == Some(&original)
        }).await?;
        wait_pushed(&core, cx, folder).await?;
        say!("{folder}: immediate return kept the original Inbox row");
    }
    checkpoint(cx, "start").await?;

    // ------------------------------------------------------------ 1. the IME guard
    let open = this.update(cx, |app, _| app.selected.clone()).map_err(gone)?.ok_or("nothing open")?;
    let open_subject = this.update(cx, |app, _| app.mailbox.thread(&open).map(|t| t.subject.clone())).map_err(gone)?.unwrap_or_default();
    keys(this, cx, &["v"]).await?;
    wait_until(this, cx, "the move picker", |app| app.moves.picker.is_some()).await?;
    // An input method's marked text, as the system hands it to the focused field.
    this.update_in(cx, |app, window, cx| {
        if let Some(p) = app.moves.picker.as_ref() {
            p.input.update(cx, |input, cx| input.replace_and_mark_text_in_range(None, "Proj", Some(4..4), window, cx));
        }
    })
    .map_err(gone)?;
    pause(cx, 80).await;
    let (text, composing, names) = this.update(cx, |app, cx| picker(app, cx)).map_err(gone)?.ok_or("the picker closed")?;
    expect("the marked text in the box", (text.as_str(), composing), ("Proj", true))?;
    if names.first().map(String::as_str) != Some("Projects") {
        return Err(format!("while composing the list shows {names:?}, Projects not first"));
    }
    // Enter as the system hands it on while composing (gpui_platform_macos's keyDown: the input
    // context first, then the key event alone, with no text put in for it), not as
    // `dispatch_keystroke`, which would also type its character through the input handler.
    let enter = gpui::Keystroke::parse("enter").map_err(|e| e.to_string())?;
    cx.update(|window, cx| {
        window.dispatch_event(gpui::PlatformInput::KeyDown(gpui::KeyDownEvent { keystroke: enter, is_held: false, prefer_character_input: false }), cx);
    })
    .map_err(gone)?;
    pause(cx, 200).await;
    let after = this.update(cx, |app, cx| (picker(app, cx), app.toast_titles(), id_of(app, &open_subject))).map_err(gone)?;
    if after.0.is_none() || after.0.as_ref().is_some_and(|p| !p.1) {
        return Err(format!("Enter while composing closed the picker or ended the composition: {:?}", after.0));
    }
    if after.1.iter().any(|t| t.contains("已移到")) || after.2.is_none() {
        return Err(format!("Enter while composing moved the conversation: toasts {:?}", after.1));
    }
    say!("Enter while composing: nothing chosen, the picker still open on {:?}", after.0.map(|p| p.2));
    // The input method commits other text than it marked (as pinyin becomes characters).
    this.update_in(cx, |app, window, cx| {
        if let Some(p) = app.moves.picker.as_ref() {
            p.input.update(cx, |input, cx| input.replace_text_in_range(None, "Projects", window, cx));
        }
    })
    .map_err(gone)?;
    pause(cx, 80).await;
    let (text, composing, names) = this.update(cx, |app, cx| picker(app, cx)).map_err(gone)?.ok_or("the picker closed")?;
    expect("the committed text", (text.as_str(), composing), ("Projects", false))?;
    expect("the list for the committed text", names.clone(), vec!["Projects".to_owned()])?;
    say!("committed: the list filtered to {names:?}");
    keys(this, cx, &["enter"]).await?;
    wait_until(this, cx, "the move's toast", |app| app.toast_titles().iter().any(|t| t == "已移到「Projects」")).await?;
    wait_until(this, cx, "the Inbox without the moved one", |app| app.list_settled() && app.mailbox.threads.len() == 2).await?;
    wait_pushed(&core, cx, "the move").await?;
    say!("Enter after the commit moved {open_subject:?} to Projects");
    checkpoint(cx, "ime").await?;

    // ------------------------------------------------------------ 2. the right-click snooze
    let (open, other) = this
        .update(cx, |app, _| {
            let open = app.selected.clone();
            let other = app.mailbox.threads.iter().map(|t| t.id.clone()).find(|id| Some(id) != open.as_ref());
            (open, other)
        })
        .map_err(gone)?;
    let (open, other) = (open.ok_or("nothing open after the move")?, other.ok_or("no second conversation")?);
    let at = row_point(this, cx, &other).await?;
    right_click(cx, at).await?;
    let snooze_ix = this
        .update(cx, |app, _| {
            app.menu.as_ref()?.entries.iter().position(|e| matches!(e, Entry::Item(Item { action: MenuAction::Pending("snooze"), .. })))
        })
        .map_err(gone)?
        .ok_or("no 稍后提醒 in the row menu")?;
    for _ in 0..24 {
        if this.update(cx, |app, _| app.menu.as_ref().and_then(|m| m.highlighted)).map_err(gone)? == Some(snooze_ix) {
            break;
        }
        keys(this, cx, &["down"]).await?;
    }
    keys(this, cx, &["right"]).await?;
    // The submenu opens on its first time; three more down is the fourth (本周六 / 下周六).
    keys(this, cx, &["down", "down", "down"]).await?;
    let sub = this.update(cx, |app, _| app.menu.as_ref().and_then(|m| m.sub)).map_err(gone)?;
    expect("the submenu's highlighted time", sub, Some((snooze_ix, Some(3))))?;
    keys(this, cx, &["enter"]).await?;
    wait_until(this, cx, "the snoozed row gone", |app| app.list_settled() && app.mailbox.threads.len() == 1).await?;
    // A refresh after the move may renumber rows. The right-click must
    // snooze the other conversation and leave the one we opened in place.
    let remaining = this.update(cx, |app, _| app.mailbox.threads.first().map(|t| t.id.clone())).map_err(gone)?;
    expect("the conversation left in the Inbox after snoozing", remaining, Some(open.clone()))?;
    expect("the remembered choice", this.update(cx, |app, _| app.last_snooze).map_err(gone)?, Some(SnoozeId::Weekend))?;
    let started = Instant::now();
    loop {
        let core2 = core.clone();
        let saved = cx.background_spawn(async move { core2.ui_value("snooze.last") }).await.map_err(|e| e.message().to_owned())?;
        if saved.as_deref() == Some("weekend") {
            break;
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("ui.snooze.last is {saved:?}, expected weekend"));
        }
        pause(cx, 100).await;
    }
    say!("right-click 稍后提醒 › the fourth time: remembered and saved as weekend");
    // L on the open conversation: the choices open on the one remembered.
    expect("still open", this.update(cx, |app, _| app.selected.clone()).map_err(gone)?, Some(open.clone()))?;
    keys(this, cx, &["l"]).await?;
    wait_until(this, cx, "the snooze choices", |app| app.menu.as_ref().is_some_and(|m| m.style == MenuStyle::Snooze)).await?;
    let (highlighted, ids) =
        this.update(cx, |app, _| app.menu.as_ref().map(|m| (m.highlighted, m.snooze_ids.clone()))).map_err(gone)?.ok_or("the choices closed")?;
    let weekend = ids.iter().position(|&id| id == SnoozeId::Weekend).ok_or("no weekend choice")?;
    expect("the choice highlighted when L opens them", highlighted, Some(1 + weekend))?;
    keys(this, cx, &["escape"]).await?;
    say!("L opens on the remembered choice");
    wait_pushed(&core, cx, "the snooze").await?;
    checkpoint(cx, "snooze").await?;

    // ------------------------------------------------------------ 3. 恢复 in the batch bar
    this.update(cx, |app, cx| app.select_folder("trash", None, cx)).map_err(gone)?;
    wait_until(this, cx, "the Trash listed", |app| app.list_settled() && app.folder == "trash" && app.mailbox.threads.len() == 3).await?;
    let ids: Vec<String> = this
        .update(cx, |app, _| ["trash 1", "trash 2"].iter().filter_map(|s| id_of(app, s)).collect())
        .map_err(gone)?;
    if ids.len() != 2 {
        return Err("trash 1 and trash 2 aren't both in the Trash".into());
    }
    let cmd = Modifiers { platform: true, ..Default::default() };
    for id in &ids {
        let at = row_point(this, cx, id).await?;
        click(this, cx, at, cmd).await?;
    }
    let ticked = this.update(cx, |app, _| app.multi.selection.ids().to_vec()).map_err(gone)?;
    expect("ticked", ticked.len(), 2)?;
    let at = bar_button(this, cx, "batch-restore").await?;
    click(this, cx, at, Modifiers::default()).await?;
    wait_until(this, cx, "the two gone from the Trash", |app| app.list_settled() && app.mailbox.threads.len() == 1).await?;
    let left = this.update(cx, |app, _| subjects(app)).map_err(gone)?;
    expect("left in the Trash", left, vec!["trash 3".to_owned()])?;
    wait_pushed(&core, cx, "the restore").await?;
    say!("batch bar 恢复: trash 1 and trash 2 left the Trash");
    this.update_in(cx, |app, window, cx| app.select_account(None, window, cx)).map_err(gone)?;
    this.update(cx, |app, cx| app.select_folder("inbox", None, cx)).map_err(gone)?;
    wait_until(this, cx, "both back in the Inbox", |app| {
        app.list_settled() && app.folder == "inbox" && ["trash 1", "trash 2"].iter().all(|s| id_of(app, s).is_some())
    })
    .await?;
    say!("the Inbox lists {:?}", this.update(cx, |app, _| subjects(app)).map_err(gone)?);
    checkpoint(cx, "restore").await?;
    this.update(cx, |app, cx| app.select_folder("spam", None, cx)).map_err(gone)?;
    wait_until(this, cx, "Junk listed", |app| app.list_settled() && id_of(app, "junk 1").is_some()).await?;
    let id = this.update(cx, |app, _| id_of(app, "junk 1").unwrap()).map_err(gone)?;
    let at = row_point(this, cx, &id).await?;
    right_click(cx, at).await?;
    let ix = this.update(cx, |app, _| {
        app.menu.as_ref()?.entries.iter().position(|entry| matches!(entry, Entry::Item(item) if item.label == "不是垃圾邮件"))
    }).map_err(gone)?.ok_or("missing 不是垃圾邮件")?;
    super::multiselect_e2e::choose(this, cx, ix).await?;
    wait_until(this, cx, "Junk empty", |app| app.list_settled() && app.mailbox.threads.is_empty()).await?;
    wait_pushed(&core, cx, "not spam").await?;
    checkpoint(cx, "not-spam").await?;

    this.update(cx, |app, cx| app.select_folder("inbox", None, cx)).map_err(gone)?;
    wait_until(this, cx, "both rows ready to file", |app| {
        app.list_settled() && id_of(app, "trash 1").is_some() && id_of(app, "trash 2").is_some()
    }).await?;
    let (target, ids) = this.update(cx, |app, cx| {
        let folder = app.mailbox.folders.iter().find(|f| f.name == "Projects").unwrap();
        let target = folder.id.clone();
        let folder_ids = vec![(folder.account_id.clone(), target.clone())];
        let ids = [id_of(app, "trash 1").unwrap(), id_of(app, "trash 2").unwrap()];
        for id in &ids {
            app.move_threads(vec![id.clone()], Destination::Folder {
                name: "Projects".into(), folder_ids: folder_ids.clone(),
            }, cx);
        }
        app.select_folder("label", Some(target.clone()), cx);
        (target, ids)
    }).map_err(gone)?;
    wait_until(this, cx, "both moves shown locally", |app| {
        app.list_settled() && app.mailbox.threads.len() == 3
    }).await?;
    // The mock server stops before delivering either replacement UID. Force a
    // normal list refresh while the old Inbox UIDs have already disappeared.
    checkpoint(cx, "between-folders").await?;
    this.update(cx, |app, cx| app.refresh_all(None, cx)).map_err(gone)?;
    wait_until(this, cx, "refresh during the pull", |app| app.list_settled()).await?;
    for id in &ids {
        if !this.update(cx, |app, _| app.mailbox.thread(id).is_some()).map_err(gone)? {
            return Err("a filed row vanished between Inbox and Projects".into());
        }
    }
    checkpoint(cx, "resume-folder").await?;
    wait_pushed(&core, cx, "both moves").await?;
    wait_until(this, cx, "both new Projects UIDs", |app| {
        app.list_settled() && app.mailbox.threads.len() == 3 && ids.iter().all(|id| {
            core.get_thread_detail(id, false).ok().flatten().is_some_and(|detail| {
                detail.messages.len() == 1 && detail.messages[0].id.starts_with(&format!("{target}:imap:"))
            })
        })
    }).await?;
    say!("both filed rows stayed visible across the folder refresh");
    Ok(())
}
