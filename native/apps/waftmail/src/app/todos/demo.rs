//! `--demo todos…`: 待办事项 in the sample mailbox, in the states native/ui-reference/
//! triage-demos.ts puts MailTodos in (the same to-dos, `SAMPLE_TODOS`):
//!
//! - `todos`: nothing to do yet (the empty state);
//! - `todos-filled`: four to-dos, two from mail; `todos-done`: the 已完成 tab;
//! - `todos-editing`: a title being changed; `todos-typing`: a to-do typed into the add line;
//! - `todos-open`: a to-do from a mail clicked (the mail opens at its message);
//! - `todo-settings`, `todo-settings-noai`: 待办提取's settings (settings/decision/demo.rs).

use std::time::Duration;

use gpui::{Context, Window};
use waftmail_core::todo_list::MailTodo;

use crate::app::WaftApp;

/// id, title, the mail it came from (thread, its subject), due date, done.
const SAMPLE_TODOS: [(&str, &str, Option<(&str, &str)>, Option<&str>, bool); 6] = [
    ("todo-1", "整理 Q1 发布评审材料", None, Some("2026-12-12"), false),
    ("todo-2", "确认 Q1 发布评审时间", Some(("t03", "Re: Q1 发布计划和评审时间")), Some("2026-12-11"), false),
    ("todo-3", "Confirm the EU migration window", Some(("t16", "Re: Re: Re: Migration window for the EU cluster")), None, false),
    ("todo-4", "Send Jordan the coast trip photos", Some(("t12", "Photos from the coast trip")), None, false),
    ("todo-5", "Check the Tidewater order delivery", Some(("t06", "Your Tidewater Shop order #TW-58213-0471")), None, true),
    ("todo-6", "续订域名", None, Some("2026-12-08"), true),
];

impl WaftApp {
    pub(crate) fn todos_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo.starts_with("todos-e2e:") {
            self.todos_e2e(demo, window, cx);
            return;
        }
        if demo.starts_with("todo-settings") {
            self.todo_settings_demo(demo, window, cx);
            return;
        }
        if demo != "todos" {
            self.todos.sample = SAMPLE_TODOS
                .iter()
                .map(|(id, title, from, due, done)| MailTodo {
                    id: (*id).into(),
                    message_id: from.map(|(thread, _)| format!("{thread}-m1")),
                    thread_id: from.map(|(thread, _)| thread.to_owned()),
                    source_subject: from.map(|(_, subject)| subject.to_owned()).unwrap_or_default(),
                    title: (*title).into(),
                    due_on: due.map(str::to_owned),
                    completed: *done,
                })
                .collect();
        }
        self.todos.show_completed = demo == "todos-done";
        self.show_todos(cx);
        let demo = demo.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            // Once the view has been drawn and its list read.
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                match demo.as_str() {
                    "todos-editing" => app.edit_todo("todo-1".into(), cx),
                    "todos-open" => {
                        let item = app.todos.items.as_ref().and_then(|l| l.iter().find(|t| t.id == "todo-2")).cloned();
                        if let Some(item) = item {
                            app.open_todo_mail(&item, cx);
                        }
                    }
                    "todos-typing" => {
                        if let Some(input) = app.todos.add.clone() {
                            let focus = gpui::Focusable::focus_handle(input.read(cx), cx);
                            window.focus(&focus, cx);
                            input.update(cx, |i, cx| i.set_text("准备周五的复盘", cx));
                        }
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}
