//! 待办事项 (MailTodos.tsx): the view that takes the list's place in the `todos` view mode —
//! its two tabs (待处理 / 已完成), the line to write a to-do of one's own (Enter adds it and
//! keeps the line for the next one, Escape empties it; read-only while it is saved), the
//! to-dos with their tick (a tick shows for 280 ms before the item is done and leaves), the
//! pencil and double-click to change a title (optimistic, read again when it fails; Return and
//! Escape wait for an input method's composition), ✕ to remove one for good, a to-do from a
//! mail opening that mail at its message, and the empty states with 配置自动提取. The list is
//! read again on `todos-changed` and on changes to conversations, as the app does.
//!
//! Also 提取待办 (App.tsx `extractMessageTodos`): AI off opens the AI settings; otherwise the
//! mail's to-dos are asked of the AI model with a toast for the wait and the outcome.
//!
//! Without the mail database (the sample mailbox) the to-dos live in memory for the run.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, prelude::*, px, Animation, AnimationExt, AnyElement, Context, Entity, Focusable, FontWeight, MouseButton, ScrollHandle,
    SharedString, Subscription, Window,
};
use waftmail_core::todo_list::MailTodo;
use waftmail_core::DataChange;

mod demo;
mod e2e;

use super::toast::ToastKind;
use super::WaftApp;
use crate::compose::input::{InputEvent, InputStyle, TextInput};
use crate::motion::{Spring, EASE_APPLE, SPRING_TACTILE};
use crate::scrollbar::{scrollbar, Source};
use crate::theme::Theme;
use crate::widgets::icon;

/// `maxLength={160}` of both fields.
const TITLE_LIMIT: usize = 160;
/// A tick shows this long before the to-do is done (`window.setTimeout(…, 280)`).
const FINISH_DELAY: Duration = Duration::from_millis(280);
/// `ROW_MOTION`: in over 0.2 s from 6px up, out over 0.15 s.
const ROW_IN: Duration = Duration::from_millis(200);
const ROW_OUT: Duration = Duration::from_millis(150);
/// Long enough for `SPRING_TACTILE` to come to rest.
const SPRING_TIME: Duration = Duration::from_millis(500);

/// What the to-dos' toasts ask of the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TodoAction {
    /// 提取待办 on this message of this mailbox.
    Extract { account_id: String, message_id: String },
    /// 恢复默认's 撤销: the rules as they were.
    RestoreRules(String),
}

/// A row on its way out, drawn where it was (`mode="popLayout"`).
struct Leaving {
    item: MailTodo,
    top: f32,
    since: Instant,
    n: u64,
}

#[derive(Default)]
pub(crate) struct TodosState {
    /// Whether the view is shown (MailTodos mounted), and for which mailbox (`key={accountId}`).
    mounted: Option<Option<String>>,
    /// `todos`: `None` until read.
    pub items: Option<Vec<MailTodo>>,
    pub error: String,
    /// `showCompletedTodos`: kept while the view is away, as App.tsx keeps it.
    pub show_completed: bool,
    pub changing: bool,
    /// Ticked a moment ago: the tick shows before the item leaves.
    pub finishing: Option<String>,
    pub editing: Option<String>,
    /// `todoSelection`: the to-do whose mail is open, and its message.
    pub selection: Option<(String, String)>,
    add: Option<Entity<TextInput>>,
    pub adding: bool,
    /// The add line's text while it is saved (`readOnly`).
    add_text: String,
    add_focused: bool,
    /// The add line's plus, turned 90° while the line has the focus (`SPRING_TACTILE`).
    plus: Cell<Option<Spring>>,
    rename: Option<(String, Entity<TextInput>)>,
    request: u64,
    scroll: ScrollHandle,
    /// Each row's height as last laid out, the order shown, rows moving or arriving, and rows
    /// leaving: `AnimatePresence mode="popLayout"` with `layout="position"`.
    heights: Rc<RefCell<HashMap<String, f32>>>,
    order: RefCell<Vec<String>>,
    moving: RefCell<HashMap<String, (f32, u64)>>,
    entering: RefCell<HashMap<String, u64>>,
    leaving: RefCell<Vec<Leaving>>,
    /// When each row's tick last changed (`AnimatePresence` around the check).
    ticks: RefCell<HashMap<String, (bool, Option<u64>, Instant)>>,
    changes: Cell<u64>,
    /// The sample mailbox's to-dos.
    sample: Vec<MailTodo>,
    _subscriptions: Vec<Subscription>,
}

/// `new Date(dueOn + "T12:00:00").toLocaleDateString(language)`, as WebKit writes it on macOS
/// (the system's `jsc`): French pads the day and month, Spanish doesn't.
pub fn due_date(due_on: &str, lang: crate::i18n::Lang) -> String {
    use crate::i18n::Lang;
    let mut parts = due_on.split('-').map(|p| p.parse::<u32>().unwrap_or(0));
    let (y, m, d) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    match lang {
        Lang::En => format!("{m}/{d}/{y}"),
        Lang::Fr => format!("{d:02}/{m:02}/{y}"),
        Lang::Es => format!("{d}/{m}/{y}"),
        Lang::ZhCn | Lang::ZhHant | Lang::Ja => format!("{y}/{m}/{d}"),
    }
}

/// `rename`'s title: the words with single spaces.
pub fn tidy_title(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl WaftApp {
    fn input_style(&self) -> InputStyle {
        let t = self.theme();
        let (selection, selection_inactive) = if t.dark {
            (gpui::rgb(0x3f638b).into(), gpui::rgb(0x464646).into())
        } else {
            (gpui::rgb(0xb3d7ff).into(), gpui::rgb(0xdcdcdc).into())
        };
        // `text-[13px] font-medium leading-snug`.
        InputStyle { size: 13., line_height: 17.875, weight: FontWeight::MEDIUM, color: t.ink, placeholder: t.ink_3, selection, selection_inactive }
    }

    /// Before each frame: the view mounted as the window enters 待办事项 (nothing open in the
    /// reader, the list read), dropped as it leaves, and the fields it needs made.
    pub(super) fn prepare_todos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder != "todos" {
            if self.todos.mounted.take().is_some() {
                self.todos.add = None;
                self.todos.rename = None;
                self.todos.editing = None;
                self.todos.selection = None;
                self.todos._subscriptions.clear();
            }
            return;
        }
        let scope = self.sidebar.active_account.clone();
        if self.todos.mounted.as_ref() != Some(&scope) {
            let entering = self.todos.mounted.is_none();
            self.todos.mounted = Some(scope);
            self.todos.items = None;
            self.todos.error.clear();
            self.todos.editing = None;
            self.todos.finishing = None;
            self.todos.rename = None;
            self.todos.order.borrow_mut().clear();
            self.todos.leaving.borrow_mut().clear();
            if entering {
                // `setViewMode("todos")`: nothing open, no to-do chosen.
                self.todos.selection = None;
                self.selected = None;
                self.mailbox.detached = None;
                self.load_thread();
            }
            self.reload_todos(cx);
        }
        if self.todos.add.is_none() {
            let style = self.input_style();
            let placeholder = self.lang.t("添加待办");
            let input = cx.new(|cx| {
                let mut input = TextInput::new(placeholder, style, window, cx);
                input.placeholder_weight = Some(FontWeight::NORMAL);
                input
            });
            let sub = cx.subscribe_in(&input, window, |app, input, event: &InputEvent, window, cx| app.on_add_event(input.clone(), event, window, cx));
            self.todos._subscriptions.push(sub);
            self.todos.add = Some(input);
        }
        let wanted = self.todos.editing.clone();
        if wanted.as_ref() != self.todos.rename.as_ref().map(|(id, _)| id) {
            self.todos.rename = None;
            if let Some(id) = wanted {
                let title = self.todos.items.as_ref().and_then(|l| l.iter().find(|t| t.id == id)).map(|t| t.title.clone()).unwrap_or_default();
                let style = self.input_style();
                let input = cx.new(|cx| {
                    let mut input = TextInput::new("", style, window, cx);
                    input.set_text(&title, cx);
                    input.select_all(cx);
                    input
                });
                let focus = input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
                let item_id = id.clone();
                let sub = cx.subscribe_in(&input, window, move |app, input, event: &InputEvent, window, cx| {
                    app.on_rename_event(&item_id, input.clone(), event, window, cx)
                });
                self.todos._subscriptions.push(sub);
                self.todos.rename = Some((id, input));
            }
        }
    }

    /// `load`: the list read again; an older read that comes back late is dropped.
    pub(super) fn reload_todos(&mut self, cx: &mut Context<Self>) {
        let Some(scope) = self.todos.mounted.clone() else { return };
        self.todos.request += 1;
        let version = self.todos.request;
        let Some(core) = self.mailbox.core.clone() else {
            let items: Vec<MailTodo> = self.todos.sample.iter().filter(|t| !t.completed).chain(self.todos.sample.iter().filter(|t| t.completed)).cloned().collect();
            self.todos_read(version, Ok(items), cx);
            return;
        };
        let task = cx.background_spawn(async move { core.list_mail_todos(scope.as_deref(), None).map_err(|e| e.message().to_owned()) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| app.todos_read(version, result, cx));
        })
        .detach();
    }

    fn todos_read(&mut self, version: u64, result: Result<Vec<MailTodo>, String>, cx: &mut Context<Self>) {
        if version != self.todos.request || self.todos.mounted.is_none() {
            return;
        }
        match result {
            Ok(items) => {
                self.todos.items = Some(items);
                self.todos.error.clear();
            }
            Err(e) => self.todos.error = self.lang.diagnostic(&e),
        }
        cx.notify();
    }

    /// `onDataChanged`: read again when conversations of this mailbox changed.
    pub(super) fn todos_data_changed(&mut self, change: Option<&DataChange>, cx: &mut Context<Self>) {
        let scope = self.todos.mounted.clone().flatten();
        if let (Some(change), Some(account)) = (change, scope.as_ref()) {
            if &change.account_id != account {
                return;
            }
        }
        if change.is_none_or(|c| c.thread_ids.as_ref().is_none_or(|ids| !ids.is_empty())) {
            self.reload_todos(cx);
        }
    }

    fn todos_failed(&mut self, message: String, cx: &mut Context<Self>) {
        let text = self.lang.diagnostic(&message);
        self.toast(ToastKind::Error, text, None, cx);
    }

    // ------------------------------------------------------------------ the add line

    fn on_add_event(&mut self, input: Entity<TextInput>, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => {
                let text = input.read(cx).text().to_owned();
                if self.todos.adding && text != self.todos.add_text {
                    // `readOnly` while it is saved.
                    let kept = self.todos.add_text.clone();
                    input.update(cx, |i, cx| i.set_text(&kept, cx));
                } else if text.chars().count() > TITLE_LIMIT {
                    let cut: String = text.chars().take(TITLE_LIMIT).collect();
                    input.update(cx, |i, cx| i.normalize_edit(&cut, cx));
                }
            }
            InputEvent::Focused => self.todos.add_focused = true,
            InputEvent::Blurred => self.todos.add_focused = false,
            InputEvent::Enter => self.add_todo(input, cx),
            InputEvent::Escape => {
                input.update(cx, |i, cx| i.set_text("", cx));
                window.focus(&self.focus, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// `add`: saved, then the line emptied for the next one; it keeps the focus.
    fn add_todo(&mut self, input: Entity<TextInput>, cx: &mut Context<Self>) {
        let text = input.read(cx).text().trim().to_owned();
        if text.is_empty() || self.todos.adding {
            return;
        }
        self.todos.adding = true;
        self.todos.add_text = input.read(cx).text().to_owned();
        let account = self.todos.mounted.clone().flatten();
        let Some(core) = self.mailbox.core.clone() else {
            self.todos.sample.insert(
                0,
                MailTodo {
                    id: format!("sample-todo-{}", self.todos.sample.len() + 1),
                    message_id: None,
                    thread_id: None,
                    source_subject: String::new(),
                    title: tidy_title(&text),
                    due_on: None,
                    completed: false,
                },
            );
            self.todos.adding = false;
            input.update(cx, |i, cx| i.set_text("", cx));
            self.reload_todos(cx);
            return;
        };
        let task = cx.background_spawn(super::saves::guarded(async move { core.add_mail_todo(&text, account.as_deref(), None).map_err(|e| e.message().to_owned()) }));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.todos.adding = false;
                match result {
                    Ok(_) => {
                        input.update(cx, |i, cx| i.set_text("", cx));
                        app.reload_todos(cx);
                    }
                    Err(e) => app.todos_failed(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ ticks, removal, titles

    /// `update(id, status)`: done, open again, or (`None`) removed for good.
    fn update_todo(&mut self, id: String, status: Option<bool>, cx: &mut Context<Self>) {
        if self.todos.changing {
            return;
        }
        self.todos.changing = true;
        cx.notify();
        let Some(core) = self.mailbox.core.clone() else {
            match status {
                Some(done) => {
                    if let Some(t) = self.todos.sample.iter_mut().find(|t| t.id == id) {
                        t.completed = done;
                    }
                }
                None => self.todos.sample.retain(|t| t.id != id),
            }
            self.todos.changing = false;
            if self.todos.finishing.as_deref() == Some(id.as_str()) {
                self.todos.finishing = None;
            }
            self.reload_todos(cx);
            return;
        };
        let task = cx.background_spawn(super::saves::guarded(async move { core.update_mail_todo(&id, status).map(|_| id).map_err(|e| e.message().to_owned()) }));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.todos.changing = false;
                app.todos.finishing = None;
                if let Err(e) = result {
                    app.todos_failed(e, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `complete`: open again at once; done after its tick has shown for 280 ms.
    fn tick_todo(&mut self, item: &MailTodo, cx: &mut Context<Self>) {
        if self.todos.changing || self.todos.finishing.is_some() {
            return;
        }
        if item.completed {
            self.update_todo(item.id.clone(), Some(false), cx);
            return;
        }
        let id = item.id.clone();
        self.todos.finishing = Some(id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FINISH_DELAY).await;
            let _ = this.update(cx, |app, cx| {
                // The tick stays until the change is saved (`.finally(() => setFinishing(null))`).
                app.update_todo(id, Some(true), cx);
                app.todos.finishing = app.todos.finishing.take().filter(|_| app.todos.changing);
            });
        })
        .detach();
    }

    /// At quit: a to-do ticked whose 280 ms had not run out is saved done now, as the person
    /// meant (MailTodos.tsx's timer would go with the window; this keeps the tick). Saving it
    /// done again after its own save started changes nothing; a save already running is
    /// waited for with the other writes (app/saves.rs).
    pub(super) fn finish_todo_at_quit(&mut self) {
        let Some(id) = self.todos.finishing.take() else { return };
        if let Some(core) = &self.mailbox.core {
            if let Err(e) = core.update_mail_todo(&id, Some(true)) {
                eprintln!("[waftmail-native] could not save a to-do as done at quit: {}", e.message());
            }
        }
    }

    fn on_rename_event(&mut self, id: &str, input: Entity<TextInput>, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => {
                let text = input.read(cx).text().to_owned();
                if text.chars().count() > TITLE_LIMIT {
                    let cut: String = text.chars().take(TITLE_LIMIT).collect();
                    input.update(cx, |i, cx| i.normalize_edit(&cut, cx));
                }
            }
            InputEvent::Enter | InputEvent::Blurred => {
                let text = input.read(cx).text().to_owned();
                self.finish_rename(id, Some(text), window, cx);
            }
            InputEvent::Escape => self.finish_rename(id, None, window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// `rename`: the field closed; a new title is shown at once and saved, and the list read
    /// again when that fails.
    fn finish_rename(&mut self, id: &str, title: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.todos.editing.as_deref() != Some(id) {
            return;
        }
        self.todos.editing = None;
        if self.todos.rename.as_ref().is_some_and(|(_, i)| i.read(cx).focus_handle(cx).is_focused(window)) {
            window.focus(&self.focus, cx);
        }
        let next = tidy_title(title.as_deref().unwrap_or_default());
        let Some(item) = self.todos.items.as_mut().and_then(|l| l.iter_mut().find(|t| t.id == id)) else { return };
        if next.is_empty() || next == item.title {
            return;
        }
        item.title = next.clone();
        let id = id.to_owned();
        let Some(core) = self.mailbox.core.clone() else {
            if let Some(t) = self.todos.sample.iter_mut().find(|t| t.id == id) {
                t.title = next;
            }
            return;
        };
        let task = cx.background_spawn(super::saves::guarded(async move { core.rename_mail_todo(&id, &next).map_err(|e| e.message().to_owned()) }));
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |app, cx| {
                    app.todos_failed(e, cx);
                    app.reload_todos(cx);
                });
            }
        })
        .detach();
    }

    fn edit_todo(&mut self, id: String, cx: &mut Context<Self>) {
        self.todos.editing = Some(id);
        cx.notify();
    }

    /// A to-do from a mail opens that mail at its message (`selectThread(threadId, todo)`).
    fn open_todo_mail(&mut self, item: &MailTodo, cx: &mut Context<Self>) {
        let (Some(thread), Some(message)) = (item.thread_id.clone(), item.message_id.clone()) else {
            self.edit_todo(item.id.clone(), cx);
            return;
        };
        self.todos.selection = Some((item.id.clone(), message.clone()));
        self.open_thread_at(&thread, Some(message));
        cx.notify();
    }

    /// The message the reader is focused on from a to-do (`focusedSourceId`).
    pub(super) fn todo_source_message(&self) -> Option<&str> {
        (self.folder == "todos").then(|| self.todos.selection.as_ref().map(|(_, m)| m.as_str())).flatten()
    }

    // ------------------------------------------------------------------ 提取待办

    pub(super) fn run_todo_action(&mut self, action: TodoAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            TodoAction::Extract { account_id, message_id } => self.extract_message_todos(account_id, message_id, window, cx),
            TodoAction::RestoreRules(rules) => self.set_todo_rules(rules, true, cx),
        }
    }

    /// `extractMessageTodos`: with AI off the AI settings open; otherwise the mail's to-dos
    /// are asked for, with 正在提取… while it runs and the outcome after.
    pub(super) fn extract_message_todos(&mut self, account_id: String, message_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ai_config().enabled {
            self.open_settings(Some("ai"), window, cx);
            return;
        }
        let lang = self.lang;
        let key = format!("extract-todos:{message_id}");
        self.toast_keyed(&key, ToastKind::Loading, lang.t("正在提取…"), None, cx);
        let Some(core) = self.mailbox.core.clone() else {
            // The sample mailbox has no AI service to ask.
            self.settle_toast(&key, ToastKind::Success, lang.t("没有发现新的待办"), cx);
            return;
        };
        let task = core.extract_mail_todos(&account_id, &message_id);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let (kind, text) = match result {
                    Ok(summary) if summary.scanned == 0 => (ToastKind::Info, lang.t("这封邮件没有可提取的内容")),
                    Ok(summary) if summary.added == 0 => (ToastKind::Success, lang.t("没有发现新的待办")),
                    Ok(summary) => (ToastKind::Success, lang.tf("新增 {0} 项待办", &[&summary.added.to_string()])),
                    Err(e) => (ToastKind::Error, lang.diagnostic(e.message())),
                };
                app.settle_toast(&key, kind, text, cx);
            });
        })
        .detach();
    }

    /// `todoMessage`: the message 提取待办 reads — the newest one (or the one a to-do opened)
    /// that is not a draft, not junk, not a code and not from the mailbox itself. None in Junk
    /// and the Trash.
    pub(super) fn todo_message(&self) -> Option<(String, String)> {
        let th = self.selected_thread()?;
        if matches!(th.folder.as_str(), "spam" | "trash") {
            return None;
        }
        let own = self.mailbox.accounts.iter().find(|a| a.id == th.account_id).map(|a| a.email.to_lowercase()).unwrap_or_default();
        let messages: Vec<&waftmail_core::MessageDetail> = match self.reader.thread.as_ref().filter(|v| v.thread_id == th.id) {
            Some(view) => view.cards.iter().map(|c| &c.msg).collect(),
            None => self.detail.cache.get(&th.id, th.folder == "spam").map(|d| d.messages.iter().collect()).unwrap_or_default(),
        };
        let focused = self.todo_source_message().filter(|id| messages.iter().any(|m| &m.id == id));
        messages
            .into_iter()
            .filter(|m| focused.is_none_or(|f| m.id == f))
            .filter(|m| !m.is_draft && !m.is_spam && m.otp_code.is_none() && m.from.email.to_lowercase() != own)
            .next_back()
            .map(|m| (th.account_id.clone(), m.id.clone()))
    }

    /// ThreadReader's menu content renders again with `todoMessage`: 更多操作 opened before the
    /// conversation's messages had come gains 提取待办 (after 转发) once they have, the
    /// highlighted item and the open 移到 staying on the same entries.
    pub(super) fn offer_todo_in_open_menu(&mut self) {
        use super::menu::{Entry, Item, MenuStyle};
        let Some(menu) = self.menu.as_ref().filter(|m| m.style == MenuStyle::Reader) else { return };
        let Some(th) = self.selected_thread() else { return };
        let is_more = matches!(
            menu.entries.get(1),
            Some(Entry::Item(Item { action: super::MenuAction::Compose(super::composing::ComposeAction::Reply(id, crate::compose::ReplyMode::Forward)), .. })) if *id == th.id
        );
        let offered = menu.entries.iter().any(|e| matches!(e, Entry::Item(Item { action: super::MenuAction::Todos(TodoAction::Extract { .. }), .. })));
        if !is_more || offered {
            return;
        }
        let Some((account_id, message_id)) = self.todo_message() else { return };
        let item = Entry::Item(Item {
            icon: Some(("list-todo", self.theme().ink)),
            label: self.lang.t("提取待办"),
            hint: None,
            danger: false,
            action: super::MenuAction::Todos(TodoAction::Extract { account_id, message_id }),
            submenu: None,
        });
        let Some(menu) = self.menu.as_mut() else { return };
        menu.entries.insert(2, item);
        let after = |ix: usize| if ix >= 2 { ix + 1 } else { ix };
        menu.highlighted = menu.highlighted.map(after);
        menu.sub = menu.sub.map(|(ix, at)| (after(ix), at));
    }

    // ------------------------------------------------------------------ drawing

    /// The list's column: 待办事项 in its view mode (App.tsx `isTodoView`), else the list.
    pub(super) fn render_list_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.folder == "todos" {
            self.render_todos(window, cx)
        } else {
            self.render_list(cx).into_any_element()
        }
    }

    /// MailTodos: the header, the tabs and the list, in the list's column.
    pub(super) fn render_todos(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let show_completed = self.todos.show_completed;
        let visible: Vec<MailTodo> = self.todos.items.iter().flatten().filter(|i| i.completed == show_completed).cloned().collect();
        let scope = self
            .todos
            .mounted
            .clone()
            .flatten()
            .and_then(|id| self.mailbox.accounts.iter().find(|a| a.id == id).map(|a| a.mailbox_name().to_owned()))
            .unwrap_or_else(|| lang.t("全部邮箱"));
        let ai = self.ai_config();
        let needs_setup = !self.settings.values.auto_extract_todos
            || !ai.enabled
            || (!ai.has_api_key && !super::triage::is_local_service(&ai.base_url));

        // The title and its count share a baseline (`flex items-baseline`), which gpui's layout
        // can't do for text (`items_baseline` lines up the boxes' bottoms, the count 1px low):
        // the count's box starts lower by how much further down the title's line puts its
        // baseline (app/list_view.rs `line_baseline`).
        let count = visible.len().to_string();
        let count_drop = super::list_view::line_baseline(window, &lang.t("待办事项"), 15., 22.5, FontWeight::SEMIBOLD, -0.02 * 15., None)
            - super::list_view::line_baseline(window, &count, 11., 16.5, FontWeight::NORMAL, 0., Some(crate::widgets::tabular_nums()));

        let header = div()
            .h(px(52.))
            .flex_none()
            .px(px(14.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count >= 2 { window.titlebar_double_click() } else { window.start_window_move() }
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_start()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .line_height(px(22.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .letter_spacing(px(-0.02 * 15.))
                            .text_color(t.ink)
                            .child(lang.t("待办事项")),
                    )
                    .when(self.todos.items.is_some(), |d| {
                        d.child(
                            div()
                                .mt(px(count_drop))
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .font_features(crate::widgets::tabular_nums())
                                .text_color(t.ink_3)
                                .child(count),
                        )
                    }),
            )
            .child(div().min_w_0().truncate().text_size(px(12.)).line_height(px(18.)).text_color(t.ink_3).child(scope));

        let tab = |value: bool, cx: &mut Context<Self>| {
            let on = show_completed == value;
            div()
                .id(if value { "todos-done" } else { "todos-open" })
                .h(px(32.))
                .flex()
                .items_center()
                .px(px(12.))
                .rounded(px(9999.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .when(on, |d| d.bg(t.wash_strong).font_weight(FontWeight::MEDIUM).text_color(t.ink))
                .when(!on, |d| d.text_color(t.ink_3).hover(|s| s.bg(t.wash).text_color(t.ink)))
                .child(lang.t(if value { "已完成" } else { "待处理" }))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.todos.show_completed = value;
                    cx.notify();
                }))
        };
        let tabs = div()
            .flex_none()
            .flex()
            .gap(px(6.))
            .border_b_1()
            .border_color(t.border_subtle)
            .px(px(14.))
            .pb(px(8.))
            .child(tab(false, cx))
            .child(tab(true, cx));

        let mut body = div().flex().flex_col();
        if !self.todos.error.is_empty() {
            body = body.child(div().m(px(8.)).text_size(px(13.)).line_height(px(19.5)).text_color(t.red).child(self.todos.error.clone()));
        }
        if !show_completed && self.todos.items.is_some() {
            body = body.child(self.render_add_todo(window, cx));
        }
        if !visible.is_empty() {
            body = body.child(self.render_todo_rows(&visible, window, cx));
        } else {
            self.forget_todo_rows();
            if self.todos.error.is_empty() {
                let text = match &self.todos.items {
                    None => lang.t("正在加载…"),
                    Some(_) if show_completed => lang.t("还没有已完成的待办"),
                    Some(_) => lang.t("暂无待办"),
                };
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .px(px(16.))
                        .py(px(48.))
                        .text_center()
                        .text_size(px(13.))
                        .line_height(px(19.5))
                        .text_color(t.ink_2)
                        .child(div().mb(px(10.)).child(icon("list-todo", 20., t.ink_3)))
                        .child(text)
                        .when(self.todos.items.is_some() && !show_completed && needs_setup, |d| {
                            d.child(
                                div()
                                    .id("todos-setup")
                                    .mt(px(8.))
                                    .rounded(px(6.))
                                    .p(px(4.))
                                    .text_size(px(13.))
                                    .line_height(px(19.5))
                                    .text_color(t.accent)
                                    .hover(|s| s.underline())
                                    .child(lang.t("配置自动提取"))
                                    .on_click(cx.listener(|app, _, window, cx| app.open_settings(Some("aiTodos"), window, cx))),
                            )
                        }),
                );
            }
        }
        let scroller = div()
            .id("todos-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.todos.scroll)
            .p(px(8.))
            .child(body);
        div()
            .w(px(self.list_pane_width()))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(t.border)
            .bg(t.list_bg)
            .child(header)
            .child(tabs)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(scroller)
                    .children(scrollbar(t, Source::Div(&self.todos.scroll), 0.)),
            )
            .into_any_element()
    }

    /// `AddTodo`: the dashed plus (turned while the line has the focus), the field, and ↵ once
    /// something is typed.
    fn render_add_todo(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let focused = self.todos.add_focused;
        let Some(input) = self.todos.add.clone() else { return div().into_any_element() };
        let typed = !input.read(cx).text().trim().is_empty();
        // The plus's rotation on `SPRING_TACTILE`.
        let now = Instant::now();
        let mut spring = self.todos.plus.get().unwrap_or_else(|| Spring::at_rest(SPRING_TACTILE, 0.));
        spring.retarget(if focused { 90. } else { 0. }, now);
        self.todos.plus.set(Some(spring));
        let (angle, _, rest) = spring.sample(now);
        if !rest {
            window.request_animation_frame();
        }
        let ring = if focused { t.accent } else { t.border_strong };
        let glyph = if focused { t.accent } else { t.ink_3 };
        let focus_input = input.clone();
        div()
            .id("todo-add")
            .mb(px(4.))
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .rounded(px(12.))
            .border_1()
            .px(px(6.))
            .cursor_text()
            .when(focused, |d| d.border_color(t.border).bg(t.surface))
            .when(!focused, |d| d.border_color(gpui::transparent_black()).hover(|s| s.bg(t.wash)))
            .child(
                div().size(px(32.)).flex_none().flex().items_center().justify_center().child(
                    div()
                        .size(px(17.))
                        .rounded(px(9999.))
                        .border_1()
                        .border_dashed()
                        .border_color(ring)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("plus-w2_5", 10., glyph).with_transformation(gpui::Transformation::rotate(gpui::radians(angle.to_radians())))),
                ),
            )
            .child(div().min_w_0().flex_1().py(px(10.)).child(input))
            .when(typed, |d| {
                d.child(
                    div()
                        .flex_none()
                        .pr(px(6.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(t.ink_3)
                        .child("↵")
                        .with_animation(
                            "todo-add-hint",
                            Animation::new(Duration::from_millis(140)).with_easing(|d| EASE_APPLE.at(d)),
                            // `x` jumps under Reduce Motion; the opacity still fades in.
                            |el, d| el.opacity(d).relative().left(px(if crate::motion::reduced_motion() { 0. } else { 4. * (1. - d) })),
                        ),
                )
            })
            .on_click(cx.listener(move |_, _, window, cx| {
                let focus = focus_input.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }))
            .into_any_element()
    }

    fn forget_todo_rows(&self) {
        self.todos.order.borrow_mut().clear();
        self.todos.moving.borrow_mut().clear();
        self.todos.entering.borrow_mut().clear();
        self.todos.leaving.borrow_mut().clear();
    }

    /// Where each row starts, from the heights last laid out (`space-y-1` between them).
    fn todo_tops(&self, ids: &[String]) -> HashMap<String, f32> {
        let heights = self.todos.heights.borrow();
        let mut y = 0.;
        let mut tops = HashMap::new();
        for id in ids {
            tops.insert(id.clone(), y);
            y += heights.get(id).copied().unwrap_or(50.) + 4.;
        }
        tops
    }

    /// The rows, with `ROW_MOTION`: a new row comes in from 6px up, the others slide to their
    /// new places, and a row that leaves fades where it was.
    fn render_todo_rows(&self, visible: &[MailTodo], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ids: Vec<String> = visible.iter().map(|i| i.id.clone()).collect();
        let previous = self.todos.order.borrow().clone();
        if previous != ids {
            let (old, new) = (self.todo_tops(&previous), self.todo_tops(&ids));
            let n = || {
                let n = self.todos.changes.get() + 1;
                self.todos.changes.set(n);
                n
            };
            if !previous.is_empty() {
                let now = Instant::now();
                for id in &ids {
                    match old.get(id) {
                        Some(before) if (before - new[id]).abs() > 0.5 => {
                            self.todos.moving.borrow_mut().insert(id.clone(), (before - new[id], n()));
                        }
                        Some(_) => {}
                        None => {
                            self.todos.entering.borrow_mut().insert(id.clone(), n());
                        }
                    }
                }
                let items = self.todos.items.clone().unwrap_or_default();
                for id in previous.iter().filter(|id| !ids.contains(id)) {
                    let item = items.iter().find(|i| &i.id == id).cloned().or_else(|| self.leaving_item(id));
                    if let Some(item) = item {
                        self.todos.leaving.borrow_mut().push(Leaving { item, top: old[id], since: now, n: n() });
                    }
                }
                // Drawn again once they have gone (not before: a timer can go off early on
                // Windows, and the rows are dropped only once `ROW_OUT` has passed).
                let due = now + ROW_OUT + Duration::from_millis(16);
                cx.spawn(async move |this, cx| {
                    crate::deadline::until(cx.background_executor(), due).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            *self.todos.order.borrow_mut() = ids;
        }
        self.todos.leaving.borrow_mut().retain(|l| l.since.elapsed() < ROW_OUT);
        let rows: Vec<AnyElement> = visible.iter().map(|item| self.render_todo_row(item, false, window, cx)).collect();
        let leaving: Vec<AnyElement> = {
            let leaving = self.todos.leaving.borrow();
            leaving
                .iter()
                .map(|l| {
                    let row = self.render_todo_row(&l.item, true, window, cx);
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(l.top))
                        .child(row)
                        .with_animation(
                            SharedString::from(format!("todo-out-{}", l.n)),
                            Animation::new(ROW_OUT).with_easing(|d| EASE_APPLE.at(d)),
                            |el, d| el.opacity(1. - d),
                        )
                        .into_any_element()
                })
                .collect()
        };
        div().relative().flex().flex_col().gap(px(4.)).children(rows).children(leaving).into_any_element()
    }

    fn leaving_item(&self, id: &str) -> Option<MailTodo> {
        self.todos.leaving.borrow().iter().find(|l| l.item.id == id).map(|l| l.item.clone())
    }

    /// One to-do (`motion.li`): the tick, the title (or its field) with the mail's subject and
    /// the date, and the pencil and ✕.
    fn render_todo_row(&self, item: &MailTodo, ghost: bool, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let selected = self.todos.selection.as_ref().is_some_and(|(id, _)| id == &item.id);
        let ticked = item.completed || self.todos.finishing.as_deref() == Some(item.id.as_str());
        let editing = !ghost && self.todos.editing.as_deref() == Some(item.id.as_str());
        let from_mail = item.thread_id.is_some() && item.message_id.is_some();
        let changing = self.todos.changing;
        let dimmed = ticked && !item.completed;

        // The check, springing in and out (`AnimatePresence initial={false}`).
        let tick_change = {
            let mut ticks = self.todos.ticks.borrow_mut();
            let entry = ticks.entry(item.id.clone()).or_insert((ticked, None, Instant::now()));
            if entry.0 != ticked && !ghost {
                let n = self.todos.changes.get() + 1;
                self.todos.changes.set(n);
                *entry = (ticked, Some(n), Instant::now());
                if !ticked {
                    // Not before `SPRING_TIME` has passed, which the next drawing checks.
                    let due = entry.2 + SPRING_TIME;
                    cx.spawn(async move |this, cx| {
                        crate::deadline::until(cx.background_executor(), due).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                }
            }
            entry.1
        };
        let check = |scale: f32| {
            icon("check-w3", 12., gpui::white().into()).with_transformation(gpui::Transformation::scale(gpui::size(scale, scale)))
        };
        let tick: Option<AnyElement> = match (ticked, tick_change) {
            (true, None) => Some(check(1.).into_any_element()),
            (false, None) => None,
            // Gone once the spring has settled.
            (false, Some(_)) if self.todos.ticks.borrow().get(&item.id).is_some_and(|t| t.2.elapsed() >= SPRING_TIME) => None,
            (on, Some(n)) => Some(
                check(if on { 0.4 } else { 1. })
                    .with_animation(
                        SharedString::from(format!("todo-tick-{}-{n}", item.id)),
                        Animation::new(SPRING_TIME),
                        move |el, d| {
                            // In: 0.4 → 1 and visible; out: back to 0.4 and gone.
                            let v = spring_at(d * SPRING_TIME.as_secs_f32());
                            let v = if on { v } else { 1. - v };
                            // The scale jumps under Reduce Motion; the opacity still springs.
                            let scale = if crate::motion::reduced_motion() { if on { 1. } else { 0.4 } } else { 0.4 + 0.6 * v };
                            el.with_transformation(gpui::Transformation::scale(gpui::size(scale, scale))).opacity(v.clamp(0., 1.))
                        },
                    )
                    .into_any_element(),
            ),
        };
        let tick_id = item.id.clone();
        let tick_item = item.clone();
        let tick_button = div()
            .id(SharedString::from(format!("todo-tick-{}", item.id)))
            .size(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .when(changing, |d| d.opacity(0.5))
            .when(!changing, |d| d.hover(|s| s.bg(t.wash_strong)))
            .child(
                div()
                    .size(px(17.))
                    .rounded(px(9999.))
                    .border_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(ticked, |d| d.border_color(t.accent).bg(t.accent))
                    .when(!ticked, |d| d.border_color(t.border_strong))
                    .children(tick),
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                let _ = &tick_id;
                app.tick_todo(&tick_item, cx)
            }));

        let mut details = Vec::new();
        if from_mail {
            let subject = if item.source_subject.is_empty() { lang.t("(无主题)") } else { item.source_subject.clone() };
            details.push(div().mt(px(4.)).truncate().text_size(px(12.)).line_height(px(18.)).text_color(t.ink_3).child(subject).into_any_element());
        }
        if let Some(due) = &item.due_on {
            details.push(
                div()
                    .mt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.ink_2)
                    .child(icon("calendar-days", 12., t.ink_2))
                    .child(due_date(due, lang))
                    .into_any_element(),
            );
        }
        let title = |text: String| div().break_words().text_size(px(13.)).line_height(px(17.875)).font_weight(FontWeight::MEDIUM).child(text);
        let content: AnyElement = match (&self.todos.rename, editing) {
            (Some((_, input)), true) => div()
                .min_w_0()
                .flex_1()
                .py(px(10.))
                .child(
                    // Padding taken back by negative margins: the row keeps its height.
                    div()
                        .mx(px(-6.))
                        .my(px(-3.))
                        .px(px(6.))
                        .py(px(3.))
                        .rounded(px(7.))
                        .bg(t.surface)
                        .border_w_ring(t)
                        .child(input.clone()),
                )
                .children(details)
                .into_any_element(),
            _ => {
                let open = item.clone();
                let edit_id = item.id.clone();
                div()
                    .id(SharedString::from(format!("todo-open-{}", item.id)))
                    .min_w_0()
                    .flex_1()
                    .rounded(px(8.))
                    .py(px(10.))
                    .when(dimmed, |d| d.opacity(0.6))
                    .text_color(t.ink)
                    .child(title(item.title.clone()))
                    .children(details)
                    .on_click(cx.listener(move |app, e: &gpui::ClickEvent, _, cx| {
                        if e.click_count() >= 2 {
                            app.edit_todo(edit_id.clone(), cx);
                        } else if app.todos.editing.is_none() {
                            app.open_todo_mail(&open, cx);
                        }
                    }))
                    .into_any_element()
            }
        };
        let row_id = item.id.clone();
        let actions = (!editing).then(|| {
            let (edit_id, remove_id) = (item.id.clone(), item.id.clone());
            let group = SharedString::from(format!("todo-{}", row_id));
            div()
                .flex()
                .flex_none()
                .items_center()
                .child(
                    div()
                        .id(SharedString::from(format!("todo-edit-{}", item.id)))
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .hover(|s| s.bg(t.wash_strong))
                        .child(icon("pencil", 12., t.ink_3))
                        .on_click(cx.listener(move |app, _, _, cx| app.edit_todo(edit_id.clone(), cx))),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("todo-remove-{}", item.id)))
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .when(changing, |d| d.opacity(0.5))
                        .when(!changing, |d| d.hover(|s| s.bg(t.wash_strong)))
                        .child(icon("x", 14., t.ink_3))
                        .on_click(cx.listener(move |app, _, _, cx| app.update_todo(remove_id.clone(), None, cx))),
                )
        });
        let heights = self.todos.heights.clone();
        let measured = item.id.clone();
        let row = div()
            .id(SharedString::from(format!("todo-{}", item.id)))
            .group(SharedString::from(format!("todo-{}", item.id)))
            .relative()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .rounded(px(12.))
            .border_1()
            .px(px(6.))
            .when(selected || editing, |d| d.border_color(t.border).bg(t.surface))
            .when(!(selected || editing), |d| d.border_color(gpui::transparent_black()).hover(|s| s.bg(t.wash)))
            .child(tick_button)
            .child(content)
            .children(actions)
            .when(!ghost, |d| {
                d.child(
                    canvas(move |b, _, _| {
                        heights.borrow_mut().insert(measured.clone(), f32::from(b.size.height));
                    }, |_, _, _, _| {})
                    .absolute()
                    .size_full(),
                )
            });
        if ghost {
            return row.into_any_element();
        }
        if let Some(n) = self.todos.entering.borrow().get(&item.id).copied() {
            return row
                .with_animation(
                    SharedString::from(format!("todo-in-{n}")),
                    Animation::new(ROW_IN).with_easing(|d| EASE_APPLE.at(d)),
                    // `y` jumps under Reduce Motion; the opacity still fades in.
                    |el, d| el.opacity(d).top(px(if crate::motion::reduced_motion() { 0. } else { -6. * (1. - d) })),
                )
                .into_any_element();
        }
        // `layout: "position"` jumps under Reduce Motion.
        if let Some((offset, n)) = self.todos.moving.borrow().get(&item.id).copied().filter(|_| !crate::motion::reduced_motion()) {
            return row
                .with_animation(
                    SharedString::from(format!("todo-move-{n}")),
                    Animation::new(ROW_IN).with_easing(|d| EASE_APPLE.at(d)),
                    move |el, d| el.top(px(offset * (1. - d))),
                )
                .into_any_element();
        }
        row.into_any_element()
    }
}

/// The title field's ring (`shadow-[0_0_0_1.5px_accent,0_0_0_4.5px_accent-soft]`).
trait Ring: Styled + Sized {
    fn border_w_ring(self, t: &Theme) -> Self {
        let ring = |spread: f32, color: gpui::Rgba| gpui::BoxShadow {
            color: color.into(),
            offset: gpui::point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(spread),
            inset: false,
        };
        self.shadow(vec![ring(1.5, t.accent), ring(4.5, t.accent_soft)])
    }
}

impl<T: Styled> Ring for T {}

/// `SPRING_TACTILE` from 0 to 1, `secs` after it set off. It drives an opacity too, so it
/// keeps moving under Reduce Motion (the scale it drives jumps then).
fn spring_at(secs: f32) -> f32 {
    let start = Instant::now();
    let mut spring = Spring::at_rest(SPRING_TACTILE, 0.).fading();
    spring.retarget(1., start);
    spring.sample(start + Duration::from_secs_f32(secs.max(0.))).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn due_dates_read_as_the_web_view_writes_them() {
        assert_eq!(due_date("2026-12-18", Lang::ZhCn), "2026/12/18");
        assert_eq!(due_date("2026-01-05", Lang::En), "1/5/2026");
        assert_eq!(due_date("2026-01-05", Lang::Fr), "05/01/2026");
        assert_eq!(due_date("2026-01-05", Lang::Ja), "2026/1/5");
        // WebKit (`jsc`, macOS 27): `toLocaleDateString("es")` doesn't pad, "zh-Hant" as "zh-CN".
        assert_eq!(due_date("2026-01-05", Lang::Es), "5/1/2026");
        assert_eq!(due_date("2026-09-30", Lang::Es), "30/9/2026");
        assert_eq!(due_date("2026-12-05", Lang::ZhHant), "2026/12/5");
    }

    #[test]
    fn a_title_keeps_single_spaces() {
        assert_eq!(tidy_title("  回复  Mara\t的 合同 "), "回复 Mara 的 合同");
        assert_eq!(tidy_title("   "), "");
    }
}
