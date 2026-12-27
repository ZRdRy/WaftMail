//! The mailbox in `Fixtures/mailbox.json`, stored through the mail code's own database.
//!
//! Message ids, folders and labels have the shape Gmail sync (`mail/gmail.rs`) writes, in every
//! account: only there can mail in the inbox carry labels. Conversations, counts, codes and
//! security verdicts are the mail code's own work.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use base64::Engine;
use chrono::{DateTime, Local, NaiveTime, TimeDelta, TimeZone};
use serde::Deserialize;
use serde_json::json;
use waftmail_core::models::{AccountOrganization, ComposeRequest, ServerConfig};
use waftmail_core::sample_mail::SampleMessage;
use waftmail_core::{Account, AttachmentInfo, AuthMethod, Core, Participant, ProviderKind, ThreadChange};

use super::fixtures;
use crate::mail_html;
use crate::params::Failure;

type Result<T> = std::result::Result<T, Failure>;

/// A time of day, so many days ago (or ahead, when negative).
type Moment = (i64, String);

#[derive(Deserialize)]
struct Mailbox {
    /// The time of day it is in the letters.
    clock: String,
    accounts: Vec<Owner>,
    labels: Vec<Label>,
    contacts: Vec<Person>,
    threads: Vec<Conversation>,
    drafts: Vec<Draft>,
    todos: Vec<Todo>,
    templates: Vec<Template>,
    /// Mail that is still on its way (`demo_receive`).
    arriving: Vec<Conversation>,
}

#[derive(Deserialize)]
struct Owner {
    id: String,
    provider: ProviderKind,
    email: String,
    name: String,
    alias: String,
    color: String,
    signature: String,
    synced: Moment,
    /// Why its server does not let the app in any more.
    #[serde(default)]
    refused: Option<String>,
}

#[derive(Deserialize)]
struct Label {
    account: String,
    name: String,
    color: String,
}

/// A name and an address.
#[derive(Deserialize, Clone)]
struct Person(String, String);

impl From<Person> for Participant {
    fn from(Person(name, email): Person) -> Self {
        Self { name, email }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Conversation {
    id: String,
    account: String,
    /// `archive`, `sent`, `spam` or `trash`; the inbox when left out.
    #[serde(default, rename = "box")]
    place: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    needs_reply: bool,
    #[serde(default)]
    unread: bool,
    #[serde(default)]
    starred: bool,
    #[serde(default)]
    answered: bool,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    snoozed_until: Option<Moment>,
    /// What a list shows of the last letter from someone else.
    snippet: String,
    /// The last letter's `List-Unsubscribe`, and whether one request is all it takes.
    #[serde(default)]
    unsubscribe: Option<String>,
    #[serde(default)]
    one_click: bool,
    letters: Vec<Letter>,
}

#[derive(Deserialize)]
struct Letter {
    from: Person,
    to: Vec<Person>,
    #[serde(default)]
    cc: Vec<Person>,
    /// Left out for mail that arrives now.
    #[serde(default)]
    at: Option<Moment>,
    subject: String,
    /// The body: a page of `Fixtures/bodies`, HTML, or text alone. A page can have a text part
    /// of its own, too.
    #[serde(default)]
    page: Option<String>,
    #[serde(default)]
    html: Option<String>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    quote: Option<Quote>,
    #[serde(default)]
    files: Vec<File>,
}

/// The letter this one answers, below it.
#[derive(Deserialize)]
struct Quote {
    at: Moment,
    /// "… wrote:", with `strftime` fields for its date.
    lead: String,
    html: String,
}

#[derive(Deserialize)]
struct File {
    name: String,
    /// In `Fixtures/files`.
    file: String,
    /// The Content-ID of a picture inside the body.
    #[serde(default)]
    cid: Option<String>,
}

#[derive(Deserialize)]
struct Draft {
    account: String,
    to: Vec<Person>,
    at: Moment,
    subject: String,
    html: String,
    /// Why it could not be sent.
    #[serde(default)]
    failed: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Todo {
    thread: String,
    title: String,
    /// Days from today.
    #[serde(default)]
    due_in: Option<i64>,
    #[serde(default)]
    done: bool,
}

#[derive(Deserialize)]
struct Template {
    name: String,
    text: String,
}

fn read() -> Result<Mailbox> {
    Ok(serde_json::from_str(fixtures::MAILBOX)?)
}

/// Turns the fixture's days and times of day into times around now.
struct Clock {
    now: DateTime<Local>,
    /// How much earlier in the day it is than in the letters.
    early: TimeDelta,
}

impl Clock {
    fn new(mailbox: &Mailbox) -> Result<Self> {
        let now = Local::now();
        Ok(Self { now, early: (time(&mailbox.clock)? - now.time()).max(TimeDelta::zero()) })
    }

    /// When a letter was written. While it is too early for today's mail, all of it moves back.
    fn past(&self, moment: &Moment) -> Result<DateTime<Local>> {
        let at = self.on(moment)?;
        Ok(if moment.0 == 0 { at - self.early } else { at })
    }

    /// The next time it is that time of day.
    fn ahead(&self, moment: &Moment) -> Result<DateTime<Local>> {
        let at = self.on(moment)?;
        Ok(if at <= self.now { at + TimeDelta::days(1) } else { at })
    }

    fn on(&self, (days_ago, clock): &Moment) -> Result<DateTime<Local>> {
        let day = self.now.date_naive() - TimeDelta::days(*days_ago);
        Ok(Local.from_local_datetime(&day.and_time(time(clock)?)).earliest().unwrap_or(self.now))
    }
}

fn time(clock: &str) -> Result<NaiveTime> {
    NaiveTime::parse_from_str(clock, "%H:%M").map_err(|e| format!("{clock}: {e}").into())
}

/// Fills `core`'s empty database.
pub fn fill(core: &Core) -> Result<()> {
    if !core.list_accounts()?.is_empty() {
        return Err("the demo opens in an empty folder only".into());
    }
    let mailbox = read()?;
    let clock = Clock::new(&mailbox)?;
    settle_in(core, &mailbox)?;
    for (order, owner) in (0..).zip(&mailbox.accounts) {
        open_account(core, owner, order, &clock)?;
    }
    for (order, label) in (0..).zip(&mailbox.labels) {
        let remote_name = remote_name(&mailbox, &label.account, &label.name)?;
        core.insert_sample_label(&label.account, &label.name, &remote_name, &label.color, 10 + order)?;
    }
    let contacts: String = mailbox.contacts.iter().map(|Person(name, email)| format!("{name},{email}\n")).collect();
    core.import_contacts_csv(&format!("Name,Email\n{contacts}"))?;

    let post = Post::new(core, &mailbox, &clock)?;
    let mut last_letters = BTreeMap::new();
    for conversation in &mailbox.threads {
        last_letters.insert(conversation.id.as_str(), post.deliver(conversation)?);
    }
    sort(core, mailbox.threads.iter().map(|c| (last_letters[c.id.as_str()].as_str(), c)).collect())?;
    for draft in &mailbox.drafts {
        let req: ComposeRequest = serde_json::from_value(json!({
            "accountId": draft.account,
            "to": draft.to.iter().map(|Person(_, email)| email).collect::<Vec<_>>(),
            "cc": [],
            "bcc": [],
            "subject": draft.subject,
            "htmlBody": draft.html,
            "textBody": mail_html::text(&draft.html).trim(),
            "attachments": [],
        }))?;
        let to = draft.to.iter().cloned().map(Into::into).collect();
        core.insert_sample_draft(req, to, clock.past(&draft.at)?.timestamp_millis(), draft.failed.as_deref())?;
    }
    for todo in &mailbox.todos {
        let source = last_letters.get(todo.thread.as_str()).ok_or("a to-do from an unknown letter")?;
        let due_on = todo.due_in.map(|days| (clock.now.date_naive() + TimeDelta::days(days)).to_string());
        core.insert_sample_todos(source, vec![(todo.title.clone(), due_on)])?;
        if todo.done {
            for stored in core.list_mail_todos(None, Some(source))? {
                core.update_mail_todo(&stored.id, Some(true))?;
            }
        }
    }
    for owner in &mailbox.accounts {
        let (state, detail) = owner.refused.as_deref().map_or(("idle", ""), |why| ("error", why));
        core.report_sample_sync(&owner.id, state, detail)?;
    }
    Ok(core.accept_sample_changes()?)
}

/// The addresses of its mailboxes.
pub fn addresses() -> Result<Vec<String>> {
    Ok(read()?.accounts.into_iter().map(|owner| owner.email).collect())
}

/// Delivers the next letter that is on its way.
pub fn receive_next(core: &Core) -> Result<()> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let mailbox = read()?;
    let clock = Clock::new(&mailbox)?;
    let conversation = mailbox.arriving.get(NEXT.fetch_add(1, Ordering::Relaxed)).ok_or("没有更多演示邮件了")?;
    let post = Post::new(core, &mailbox, &clock)?;
    let message = post.write(conversation, 0)?;
    let id = message.id.clone();
    core.receive_sample_message(message)?;
    sort(core, BTreeMap::from([(id.as_str(), conversation)]))
}

/// Files conversations, by the id of their last letter, where the sorting model would.
fn sort(core: &Core, conversations: BTreeMap<&str, &Conversation>) -> Result<()> {
    Ok(core.sort_sample_inbox(|message_id| {
        let conversation = conversations.get(message_id)?;
        Some((conversation.category.clone()?, if conversation.needs_reply { 0.93 } else { 0.04 }))
    })?)
}

/// The settings, names and templates of someone who has used the app for a while.
fn settle_in(core: &Core, mailbox: &Mailbox) -> Result<()> {
    core.update_settings(|settings| {
        settings.block_remote_images = true;
        settings.auto_extract_todos = true;
        settings.todo_scan_hours = 24;
        settings.account_organization = mailbox
            .accounts
            .iter()
            .map(|owner| (owner.id.clone(), AccountOrganization { alias: owner.alias.clone(), group: String::new() }))
            .collect();
    })?;
    let templates: Vec<_> = (1..)
        .zip(&mailbox.templates)
        .map(|(n, t)| json!({ "id": format!("sample-{n}"), "name": t.name, "html": format!("<p>{}</p>", t.text.replace('\n', "<br>")) }))
        .collect();
    Ok(core.set_ui_value("composeTemplates.v1", &serde_json::to_string(&templates)?)?)
}

fn open_account(core: &Core, owner: &Owner, order: i64, clock: &Clock) -> Result<()> {
    let preset = Core::provider_presets().into_iter().find(|p| p.id == owner.provider).ok_or("unknown provider")?;
    // A mailbox with a password keeps its servers; one with a web sign-in stores none.
    let server_config = match preset.auth_method {
        AuthMethod::Password => ServerConfig {
            imap_host: preset.imap_host,
            imap_port: preset.imap_port,
            imap_tls: preset.imap_tls,
            smtp_host: preset.smtp_host,
            smtp_port: preset.smtp_port,
            smtp_tls: preset.smtp_tls,
            needs_imap_id: preset.needs_imap_id,
            ..ServerConfig::default()
        },
        _ => ServerConfig::default(),
    };
    core.insert_sample_account(&Account {
        id: owner.id.clone(),
        email: owner.email.clone(),
        display_name: owner.name.clone(),
        provider: owner.provider.clone(),
        auth_method: preset.auth_method,
        color: owner.color.clone(),
        signature: owner.signature.clone(),
        server_config,
        capabilities: preset.capabilities,
        needs_reauth: owner.refused.is_some(),
        last_synced_at: Some(clock.past(&owner.synced)?.timestamp_millis()),
        unread_count: 0,
        created_at: (clock.now - TimeDelta::days(400 - order)).timestamp_millis(),
    })?;
    Ok(())
}

/// The name an account's mail knows its label by.
fn remote_name(mailbox: &Mailbox, account: &str, label: &str) -> Result<String> {
    let number = mailbox.labels.iter().filter(|l| l.account == account).position(|l| l.name == label);
    number.map(|n| format!("Label_{}", n + 1)).ok_or_else(|| format!("unknown label {label}").into())
}

/// Writes messages as sync hands them to the database.
struct Post<'a> {
    core: &'a Core,
    mailbox: &'a Mailbox,
    clock: &'a Clock,
    /// Where attachments are kept.
    files: PathBuf,
}

impl<'a> Post<'a> {
    fn new(core: &'a Core, mailbox: &'a Mailbox, clock: &'a Clock) -> Result<Self> {
        let files = core.data_dir().join("attachments").join("demo");
        std::fs::create_dir_all(&files).map_err(|e| e.to_string())?;
        Ok(Self { core, mailbox, clock, files })
    }

    /// Stores a conversation and returns the id of the last letter from someone else.
    fn deliver(&self, conversation: &Conversation) -> Result<String> {
        let (mut newest, mut thread_id) = (String::new(), String::new());
        for index in 0..conversation.letters.len() {
            let message = self.write(conversation, index)?;
            if !message.is_sent || newest.is_empty() {
                newest = message.id.clone();
            }
            thread_id = self.core.insert_sample_message(message)?;
        }
        if let Some(until) = &conversation.snoozed_until {
            let until = self.clock.ahead(until)?.timestamp_millis();
            self.core.mutate_threads(&[thread_id], ThreadChange::Snooze { until }, false)?;
        }
        Ok(newest)
    }

    fn write(&self, conversation: &Conversation, index: usize) -> Result<SampleMessage> {
        let Conversation { id: name, account, letters, .. } = conversation;
        let letter = letters.get(index).ok_or("a conversation without letters")?;
        let owner = self.mailbox.accounts.iter().find(|owner| owner.id == *account).ok_or("unknown account")?;
        let last = index + 1 == letters.len();
        let sent = letter.from.1 == owner.email;
        let answered = conversation.answered || letters[index..].iter().any(|later| later.from.1 == owner.email);
        let place = if sent { "sent" } else { conversation.place.as_deref().unwrap_or("inbox") };
        let rfc_id = |n: usize| {
            let domain = letters[n].from.1.rsplit('@').next().unwrap_or("example.test");
            format!("<{name}.{}@{domain}>", n + 1)
        };
        let answers: Vec<String> = (0..index).map(rfc_id).collect();

        let provider_msg_id = format!("{name}-{}", index + 1);
        let id = format!("{account}:gmail:{provider_msg_id}");
        let labels = conversation.labels.iter().filter(|_| last).map(|label| remote_name(self.mailbox, account, label));
        let html_body = self.body(letter)?;
        let text_body = if letter.text.is_empty() { mail_html::text(&html_body).trim().to_owned() } else { letter.text.clone() };
        let newest = !sent && letters[index + 1..].iter().all(|later| later.from.1 == owner.email);
        let snippet = if newest || last && !answered { conversation.snippet.clone() } else { text_body.chars().take(140).collect() };
        let people = |list: &[Person]| list.iter().cloned().map(Into::into).collect::<Vec<Participant>>();
        Ok(SampleMessage {
            attachments: letter.files.iter().enumerate().map(|(n, file)| self.attach(&id, n, file)).collect::<Result<_>>()?,
            id,
            account_id: account.clone(),
            folder_id: format!("{account}:{place}"),
            remote_uid: None,
            uid_validity: None,
            provider_msg_id: Some(provider_msg_id),
            provider_thread_id: Some(name.clone()),
            rfc_message_id: rfc_id(index),
            in_reply_to: answers.last().cloned().unwrap_or_default(),
            references_header: answers.join(" "),
            subject: letter.subject.clone(),
            snippet,
            from: letter.from.clone().into(),
            reply_to: Vec::new(),
            to: people(&letter.to),
            cc: people(&letter.cc),
            bcc: Vec::new(),
            date: match &letter.at {
                Some(at) => self.clock.past(at)?.timestamp_millis(),
                None => self.clock.now.timestamp_millis(),
            },
            is_unread: last && conversation.unread,
            is_starred: last && conversation.starred,
            is_answered: !sent && answered,
            is_draft: false,
            is_sent: sent,
            is_trash: place == "trash",
            is_spam: place == "spam",
            in_inbox: place == "inbox",
            html_body,
            text_body,
            list_unsubscribe: conversation.unsubscribe.clone().filter(|_| last),
            list_unsubscribe_post: conversation.one_click.then(|| "List-Unsubscribe=One-Click".to_owned()),
            labels: labels.collect::<Result<_>>()?,
            local_state: None,
        })
    }

    fn body(&self, letter: &Letter) -> Result<String> {
        let mut html = match &letter.page {
            Some(page) => {
                let page = fixtures::page(page).ok_or_else(|| format!("no page {page}"))?;
                page.replace("{{now}}", &self.clock.now.format("%Y-%m-%d %H:%M").to_string())
            }
            None => letter.html.clone().unwrap_or_default(),
        };
        if let Some(quote) = &letter.quote {
            let lead = self.clock.past(&quote.at)?.format(&quote.lead).to_string();
            html += &format!(
                "<br><div class=\"gmail_quote\"><div class=\"gmail_attr\">{}<br></div>\
                 <blockquote class=\"gmail_quote\" style=\"margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex\">{}</blockquote></div>",
                lead.replace('<', "&lt;").replace('>', "&gt;"),
                quote.html
            );
        }
        Ok(html)
    }

    /// Puts an attachment's file where a downloaded one would be.
    fn attach(&self, message_id: &str, number: usize, file: &File) -> Result<AttachmentInfo> {
        let bytes = fixtures::file(&file.file).ok_or_else(|| format!("no file {}", file.file))?;
        let path = self.files.join(&file.file);
        if !path.exists() {
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
        Ok(AttachmentInfo {
            id: format!("{message_id}:att:{number}"),
            message_id: message_id.to_owned(),
            filename: file.name.clone(),
            mime_type: mime_type(&file.file).to_owned(),
            size: bytes.len() as i64,
            is_inline: file.cid.is_some(),
            content_id: file.cid.clone(),
            local_path: Some(path.to_string_lossy().into_owned()),
            // A letter shows these itself.
            preview_data_url: file.cid.as_ref().map(|_| data_url(&file.file, bytes)),
        })
    }
}

/// A picture as a page can show it.
pub fn data_url(file: &str, bytes: &[u8]) -> String {
    format!("data:{};base64,{}", mime_type(file), base64::engine::general_purpose::STANDARD.encode(bytes))
}

pub fn mime_type(file: &str) -> &'static str {
    match Path::new(file).extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "pdf" => "application/pdf",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        _ => "application/octet-stream",
    }
}
