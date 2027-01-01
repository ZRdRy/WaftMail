//! `--demo todos-e2e:<imap>:<smtp>:<model>:<ack dir>`: 待办事项 and 提取待办 end to end, driven
//! by tests/todos_e2e.rs against loopback servers only (a mailbox over the test's IMAP server,
//! a stand-in AI model). On a new data directory the window adds the account, then, as a person
//! would:
//!
//! 1. 提取待办 from the reader's menu with AI off: the AI settings open instead;
//! 2. AI set up (through the core), 提取待办 again: the mail's to-dos added (正在提取…, then
//!    新增 2 项待办), and once more: nothing new;
//! 3. 待办事项: a to-do typed and added with Return (and one dropped with Escape), its title
//!    changed, a to-do ticked (done after its 280 ms), opened again from 已完成, one removed;
//! 4. 自动提取待办 on over 48 hours with a rule of one's own: the recent unread mail scanned by
//!    itself, the older one left alone;
//! 5. a to-do from a mail clicked: that mail opens at its message.
//!
//! After each step it prints `[todos-e2e] step <name>: …` and waits for the test to answer by
//! writing `<ack dir>/<n>.ack`, so the test can read the database in between.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, Entity, WeakEntity, Window};
use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, SaveAiConfigRequest, ServerConfig};

use super::TodoAction;
use crate::app::menu::{Entry, Item};
use crate::app::settings::values::Change;
use crate::app::{MenuAction, WaftApp};
use crate::compose::input::{InputEvent, TextInput};

const USER: &str = "todos@example.test";
const PASSWORD: &str = "loopback-app-password";
const PLANNING: &str = "Q1 planning";

type Run = Result<(), String>;

struct Driver {
    this: WeakEntity<WaftApp>,
    acks: PathBuf,
    step: usize,
}

impl Driver {
    async fn step(&mut self, name: &str, report: String, cx: &mut AsyncWindowContext) -> Run {
        self.step += 1;
        println!("[todos-e2e] step {name}: {report}");
        let ack = self.acks.join(format!("{}.ack", self.step));
        let started = Instant::now();
        while !ack.exists() {
            if started.elapsed() > Duration::from_secs(60) {
                return Err(format!("the test did not answer step {name}"));
            }
            cx.background_executor().timer(Duration::from_millis(20)).await;
        }
        Ok(())
    }

    async fn wait<T>(&self, what: &str, seconds: u64, cx: &mut AsyncWindowContext, mut check: impl FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>) -> Option<T>) -> Result<T, String> {
        let started = Instant::now();
        loop {
            let found = self
                .this
                .update_in(cx, |app, window, cx| {
                    cx.notify();
                    check(app, window, cx)
                })
                .map_err(|_| "the window closed".to_owned())?;
            if let Some(found) = found {
                return Ok(found);
            }
            if started.elapsed() > Duration::from_secs(seconds) {
                return Err(format!("timed out waiting for: {what}"));
            }
            cx.background_executor().timer(Duration::from_millis(20)).await;
        }
    }

    fn act<T>(&self, cx: &mut AsyncWindowContext, f: impl FnOnce(&mut WaftApp, &mut Window, &mut Context<WaftApp>) -> T) -> Result<T, String> {
        self.this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(|_| "the window closed".to_owned())
    }

    /// Text typed into a field, then a key.
    fn type_into(&self, input: &Entity<TextInput>, text: &str, key: InputEvent, cx: &mut AsyncWindowContext) -> Run {
        let (input, text) = (input.clone(), text.to_owned());
        self.act(cx, move |_, _, cx| {
            input.update(cx, |i, cx| i.set_text(&text, cx));
            input.update(cx, |_, cx| cx.emit(key));
        })
    }
}

impl WaftApp {
    pub(crate) fn todos_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut parts = demo.splitn(5, ':').skip(1);
        let mut port = || parts.next().and_then(|p| p.parse::<u16>().ok());
        let (Some(imap), Some(smtp), Some(model)) = (port(), port(), port()) else {
            println!("[todos-e2e] FAIL: usage --demo todos-e2e:<imap>:<smtp>:<model>:<ack dir>");
            std::process::exit(1);
        };
        let Some(acks) = demo.splitn(5, ':').nth(4).map(PathBuf::from) else {
            println!("[todos-e2e] FAIL: no ack directory");
            std::process::exit(1);
        };
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[todos-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        // Menu items are clicked where they are drawn (app/mail/probe.rs).
        crate::app::mail::probe::start();
        cx.spawn_in(window, async move |this, cx| {
            let mut driver = Driver { this, acks, step: 0 };
            match run(&mut driver, core, imap, smtp, model, cx).await {
                Ok(()) => {
                    println!("[todos-e2e] PASS");
                    cx.update(|_, cx| cx.quit()).ok();
                }
                Err(e) => {
                    println!("[todos-e2e] FAIL: {e}");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    }

    /// The view as shown: its tab, each to-do (title, the mail's subject, due date, done) and
    /// what is being changed.
    fn todos_report(&self) -> String {
        let items: Vec<String> = self
            .todos
            .items
            .iter()
            .flatten()
            .filter(|t| t.completed == self.todos.show_completed)
            .map(|t| format!("{}|{}|{}|{}", t.title, t.source_subject, t.due_on.as_deref().unwrap_or("-"), t.completed))
            .collect();
        format!(
            "folder {} completed-tab {} items {items:?} editing {} finishing {} | toasts {:?}",
            self.folder,
            self.todos.show_completed,
            self.todos.editing.is_some(),
            self.todos.finishing.is_some(),
            self.toast_titles()
        )
    }

    fn todo_titled(&self, title: &str) -> Option<waftmail_core::todo_list::MailTodo> {
        self.todos.items.iter().flatten().find(|t| t.title == title).cloned()
    }

    fn thread_titled(&self, subject: &str) -> Option<String> {
        self.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
    }
}

/// 提取待办 in the reader's 更多操作 menu.
fn extract_action(app: &WaftApp) -> Option<MenuAction> {
    let label = app.lang.t("提取待办");
    app.reader_menu_entries().into_iter().find_map(|e| match e {
        Entry::Item(Item { label: l, action, .. }) if l == label => Some(action),
        _ => None,
    })
}

async fn run(d: &mut Driver, core: waftmail_core::Core, imap: u16, smtp: u16, model: u16, cx: &mut AsyncWindowContext) -> Run {
    core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: USER.into(),
        display_name: Some("Todos".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: ServerConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: imap,
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "127.0.0.1".into(),
            smtp_port: smtp,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
            login_name: None,
        },
    })
    .await
    .map_err(|e| e.message().to_owned())?;
    d.wait("the three mails listed", 60, cx, |app, _, _| (app.mailbox.threads.len() >= 3).then_some(())).await?;
    let planning = d.act(cx, |app, _, _| app.thread_titled(PLANNING))?.ok_or("no planning mail")?;
    let id = planning.clone();
    d.act(cx, |app, _, cx| {
        app.select_thread(&id);
        cx.notify();
    })?;
    let id = planning.clone();
    d.wait("the planning mail shown", 30, cx, |app, _, _| (app.reader.thread.as_ref().is_some_and(|v| v.thread_id == id) && app.todo_message().is_some()).then_some(())).await?;
    d.step("listed", d.act(cx, |app, _, _| format!("todo message {:?}", app.todo_message().is_some()))?, cx).await?;

    // 提取待办 with AI off: the AI settings instead.
    let action = d.act(cx, |app, _, _| extract_action(app))?.ok_or("no 提取待办 in the reader's menu")?;
    if !matches!(action, MenuAction::Todos(TodoAction::Extract { .. })) {
        return Err("提取待办 does not extract".into());
    }
    d.act(cx, |app, window, cx| app.run_menu_action(action.clone(), window, cx))?;
    let report = d.wait("the AI settings", 10, cx, |app, _, _| app.settings.open.then(|| format!("settings open tab {} | toasts {:?}", app.settings.tab, app.toast_titles()))).await?;
    d.step("ai off", report, cx).await?;
    d.act(cx, |app, window, cx| app.close_settings(window, cx))?;

    // AI set up; 提取待办 again.
    core.save_ai_config(SaveAiConfigRequest {
        enabled: true,
        provider_preset: "custom".into(),
        base_url: format!("http://127.0.0.1:{model}/v1"),
        model: "mock-chat".into(),
        auto_analyze_phishing: false,
        api_key: Some("sk-e2e-todos".into()),
        extra_body: None,
        thinking_enabled: Some(false),
    })
    .map_err(|e| e.to_string())?;
    // Clicked in 更多操作, where React has it: third, after 转发.
    let at = d
        .act(cx, |app, window, cx| {
            app.settings.ai.config = None;
            app.open_more_menu(window, cx);
            app.menu.as_ref().and_then(|m| m.entries.iter().position(|e| matches!(e, Entry::Item(Item { action: MenuAction::Todos(TodoAction::Extract { .. }), .. }))))
        })?
        .ok_or("no 提取待办 in the open 更多操作 menu")?;
    if at != 2 {
        return Err(format!("提取待办 is item {at} of 更多操作, not the third"));
    }
    crate::app::mail::probe::click(cx, &format!("reader-menu-main-{at}")).await?;
    let while_asked = d.act(cx, |app, _, _| (app.menu.is_none(), app.toast_titles()))?;
    if !while_asked.0 {
        return Err("the menu stayed open after 提取待办".into());
    }
    let while_asked = while_asked.1;
    let report = d
        .wait("the to-dos added", 30, cx, |app, _, _| {
            let toasts = app.toast_titles();
            (!toasts.iter().any(|t| t == &app.lang.t("正在提取…"))).then(|| format!("while {while_asked:?} after {toasts:?}"))
        })
        .await?;
    d.step("extracted", report, cx).await?;
    // Read again once 新增 2 项待办 has left on its own (sonner's 4 s): a toast of its own, not
    // the first one's (each `toast.loading` is a new one).
    let first = d.wait("the first toast to leave", 15, cx, |app, _, _| app.toast_titles().is_empty().then_some(())).await;
    d.act(cx, |app, window, cx| app.run_menu_action(action.clone(), window, cx))?;
    let report = d
        .wait("read again", 30, cx, |app, _, _| {
            let toasts = app.toast_titles();
            (!toasts.iter().any(|t| t == &app.lang.t("正在提取…"))).then(|| format!("first left {} | {toasts:?}", first.is_ok()))
        })
        .await?;
    d.step("again", report, cx).await?;

    // 待办事项 (once 没有发现新的待办 has left too).
    d.act(cx, |app, _, cx| app.show_todos(cx))?;
    let report = d
        .wait("the to-dos read", 20, cx, |app, _, _| {
            (app.todos.items.as_ref().is_some_and(|i| i.len() == 2) && app.selected.is_none() && app.toast_titles().is_empty()).then(|| app.todos_report())
        })
        .await?;
    d.step("view", report, cx).await?;

    let add = d.wait("the add line", 10, cx, |app, _, _| app.todos.add.clone()).await?;
    d.type_into(&add, "never mind", InputEvent::Escape, cx)?;
    let dropped = d.act(cx, |app, _, cx| (add.read(cx).text().to_owned(), app.todos.items.as_ref().map_or(0, Vec::len)))?;
    d.type_into(&add, "  Buy   milk ", InputEvent::Enter, cx)?;
    let report = d
        .wait("Buy milk added", 20, cx, |app, _, cx| {
            (app.todo_titled("Buy milk").is_some() && add.read(cx).text().is_empty() && !app.todos.adding).then(|| format!("escape {dropped:?} | {}", app.todos_report()))
        })
        .await?;
    d.step("added", report, cx).await?;

    let milk = d.act(cx, |app, _, _| app.todo_titled("Buy milk"))?.ok_or("no Buy milk")?;
    let id = milk.id.clone();
    d.act(cx, |app, _, cx| app.edit_todo(id, cx))?;
    let rename = d.wait("the title field", 10, cx, |app, _, _| app.todos.rename.as_ref().map(|(_, i)| i.clone())).await?;
    let shown = d.act(cx, |_, _, cx| rename.read(cx).text().to_owned())?;
    d.type_into(&rename, "Buy oat milk", InputEvent::Enter, cx)?;
    let report = d
        .wait("renamed", 20, cx, |app, _, _| (app.todo_titled("Buy oat milk").is_some() && app.todos.editing.is_none()).then(|| format!("field showed {shown:?} | {}", app.todos_report())))
        .await?;
    d.step("renamed", report, cx).await?;

    // Ticked: the tick shows, then (280 ms later) the to-do is done and leaves the tab.
    let slides = d.act(cx, |app, _, _| app.todo_titled("Send Bob the slides"))?.ok_or("no slides to-do")?;
    let ticked = d.act(cx, |app, _, cx| {
        app.tick_todo(&slides, cx);
        app.todos_report()
    })?;
    let report = d
        .wait("done", 20, cx, |app, _, _| {
            let done = app.todo_titled("Send Bob the slides").is_some_and(|t| t.completed);
            (done && app.todos.finishing.is_none() && !app.todos.changing).then(|| format!("ticked {ticked} | then {}", app.todos_report()))
        })
        .await?;
    d.step("completed", report, cx).await?;

    // 已完成, and opened again.
    let slides = d.act(cx, |app, _, cx| {
        app.todos.show_completed = true;
        cx.notify();
        app.todo_titled("Send Bob the slides")
    })?;
    let slides = slides.ok_or("no slides to-do")?;
    d.act(cx, |app, _, cx| app.tick_todo(&slides, cx))?;
    let report = d
        .wait("open again", 20, cx, |app, _, _| {
            let open = app.todo_titled("Send Bob the slides").is_some_and(|t| !t.completed);
            (open && app.todos.finishing.is_none() && !app.todos.changing).then(|| app.todos_report())
        })
        .await?;
    d.step("reopened", report, cx).await?;

    // ✕: removed for good.
    let id = milk.id.clone();
    d.act(cx, |app, _, cx| {
        app.todos.show_completed = false;
        app.update_todo(id, None, cx);
    })?;
    let report = d.wait("removed", 20, cx, |app, _, _| (app.todo_titled("Buy oat milk").is_none() && !app.todos.changing).then(|| app.todos_report())).await?;
    d.step("removed", report, cx).await?;

    // 自动提取待办 over 48 hours, with a rule of one's own.
    d.act(cx, |app, _, cx| {
        app.change_setting(Change::TodoRules("会议邀请也算一项待办".into()), cx);
        app.change_setting(Change::TodoScanHours(48), cx);
        app.change_setting(Change::AutoExtractTodos(true), cx);
    })?;
    let report = d.wait("the recent mail scanned by itself", 60, cx, |app, _, _| app.todo_titled("Book flights for the offsite").map(|_| app.todos_report())).await?;
    d.step("auto", report, cx).await?;

    // A to-do from a mail, clicked: the mail at its message.
    let room = d.act(cx, |app, _, _| app.todo_titled("Book the meeting room"))?.ok_or("no meeting room to-do")?;
    let message = room.message_id.clone();
    d.act(cx, |app, _, cx| app.open_todo_mail(&room, cx))?;
    let report = d
        .wait("the mail opened", 30, cx, |app, _, _| {
            let shown = app.reader.thread.as_ref().is_some_and(|v| Some(&v.thread_id) == room.thread_id.as_ref());
            (shown && app.todo_message().is_some()).then(|| {
                format!(
                    "folder {} selected {:?} source is the to-do's {} extract reads it {}",
                    app.folder,
                    app.selected_thread().map(|t| t.subject.clone()),
                    app.todo_source_message() == message.as_deref(),
                    app.todo_message().map(|(_, m)| m) == message
                )
            })
        })
        .await?;
    d.step("jump", report, cx).await?;

    // The scan window widened to 168 hours: the older mail, now inside it, is asked about by
    // itself and its to-do added.
    d.act(cx, |app, _, cx| app.change_setting(Change::TodoScanHours(168), cx))?;
    let report = d.wait("the older mail scanned", 60, cx, |app, _, _| app.todo_titled("Renew the domain").map(|_| app.todos_report())).await?;
    d.step("wider", report, cx).await?;

    // Several writes asked for in one moment, and the app quit in that same moment, nothing
    // awaited in between: a to-do ticked (its 280 ms not run out), one renamed, one added,
    // the planning mail filed under 账单与订单 as 待回复, every unread mail in the inbox
    // marked read, and a setting changed (which asks the model nothing). The test reads the
    // database once the app has gone (app/saves.rs); it counted the unread mail when the
    // step before was reported.
    let offsite = d.act(cx, |app, _, _| app.todo_titled("Book flights for the offsite"))?.ok_or("no offsite to-do")?;
    let slides = d.act(cx, |app, _, _| app.todo_titled("Send Bob the slides"))?.ok_or("no slides to-do")?;
    let planning = room.thread_id.clone().ok_or("the meeting room to-do has no conversation")?;
    d.act(cx, |app, window, cx| {
        app.tick_todo(&offsite, cx);
        app.edit_todo(slides.id.clone(), cx);
        app.finish_rename(&slides.id, Some("Send Bob the final slides".into()), window, cx);
        if let Some(input) = app.todos.add.clone() {
            input.update(cx, |i, cx| i.set_text("Pack the charger", cx));
            app.add_todo(input, cx);
        }
        app.file_threads(vec![planning], Some("receipt".into()), Some(true), cx);
        app.select_folder("inbox", None, cx);
        app.mark_all_read(cx);
        app.change_setting(Change::TodoScanHours(24), cx);
    })?;
    println!("[todos-e2e] queued, quitting");
    Ok(())
}
