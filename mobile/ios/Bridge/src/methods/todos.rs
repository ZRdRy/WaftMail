//! To-dos.

use serde_json::{json, Value};
use waftmail_core::todo_list::{ExtractionSummary, MailTodo};
use waftmail_core::Core;

use super::Work::{Later, Now};
use super::{later_as, Methods};
use crate::params::{json, Answer, Params};

pub const METHODS: Methods = &[
    ("list_mail_todos", Now(list_mail_todos)),
    (
        "add_mail_todo",
        Now(|core, p| {
            let (account, due) = (p.maybe("accountId")?, p.maybe("dueOn")?);
            json(core.add_mail_todo(&p.text("title")?, account.as_deref(), due.as_deref())?)
        }),
    ),
    // Without `completed` the to-do is removed.
    ("update_mail_todo", Now(|core, p| json(core.update_mail_todo(&p.text("id")?, p.optional("completed")?)?))),
    ("rename_mail_todo", Now(|core, p| json(core.rename_mail_todo(&p.text("id")?, &p.text("title")?)?))),
    (
        "extract_mail_todos",
        Later(|core, p| later_as(core.extract_mail_todos(&p.text("accountId")?, &p.text("messageId")?), summary)),
    ),
    // The recent mail that was not looked through yet, opened or not.
    ("scan_recent_todos", Later(|core, p| later_as(core.scan_recent_todos(p.maybe("accountId")?.as_deref()), summary))),
    (
        "wake_todo_scan",
        Now(|core, _| {
            core.wake_todo_scan();
            json(())
        }),
    ),
    (
        "announce_todos_changed",
        Now(|core, _| {
            core.announce_todos_changed();
            json(())
        }),
    ),
];

/// How many letters were read and how many to-dos were new.
pub fn summary(done: ExtractionSummary) -> Answer {
    Ok(json!({ "scanned": done.scanned, "added": done.added }))
}

fn list_mail_todos(core: &Core, p: &Params) -> Answer {
    let (account, message) = (p.maybe("accountId")?, p.maybe("messageId")?);
    let todos = core.list_mail_todos(account.as_deref(), message.as_deref())?;
    Ok(todos.into_iter().map(todo).collect())
}

fn todo(todo: MailTodo) -> Value {
    json!({
        "id": todo.id,
        "messageId": todo.message_id,
        "threadId": todo.thread_id,
        "sourceSubject": todo.source_subject,
        "title": todo.title,
        "dueOn": todo.due_on,
        "completed": todo.completed,
    })
}
