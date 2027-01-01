//! What the interface shows: accounts, folders, conversations. Filled either from the sample
//! data in `fixtures/ui/main-window.json` (no database) or from a WaftMail database through the
//! shared mail core (`waftmail-core`, the app's own database code), in an isolated data
//! directory given with `--data-dir`.

use std::path::{Path, PathBuf};

use chrono::{Datelike, Local, TimeZone};
use serde::Deserialize;

use crate::i18n::Lang;

#[derive(Clone, Debug)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub provider: String,
    pub color: String,
    pub unread: u32,
    /// Its folders are Gmail labels (`usesGmailLabels`): a path's parts are separated by "/".
    pub gmail_labels: bool,
    /// The name the user gave the mailbox in Settings (`accountOrganization[id].alias`).
    pub alias: String,
    /// `authMethod`: "oauth" or "password".
    pub auth_method: String,
    /// The group the user put the mailbox in (`accountOrganization[id].group`).
    pub group: String,
    /// It must be signed in to again (`needsReauth`).
    pub needs_reauth: bool,
    /// Mail is fetched with POP3 (`serverConfig.pop3`): its folders can't be edited.
    pub pop3: bool,
}

impl Account {
    /// `mailboxName`: the alias, else the display name, else the address.
    pub fn mailbox_name(&self) -> &str {
        [&self.alias, &self.display_name, &self.email].into_iter().find(|s| !s.is_empty()).map_or("", |s| s.as_str())
    }
}

/// `usesGmailLabels` (src/lib/mailboxOrganization.ts): Gmail signed in with OAuth, or any
/// account whose IMAP server is Gmail's.
pub fn uses_gmail_labels(provider: &str, auth_method: &str, imap_host: &str) -> bool {
    let host = imap_host.trim().to_lowercase();
    let host = host.trim_end_matches('.');
    (provider == "gmail" && auth_method == "oauth") || host == "imap.gmail.com" || host == "imap.googlemail.com"
}

#[derive(Clone, Debug)]
pub struct Folder {
    pub id: String,
    pub account_id: String,
    pub role: String,
    pub name: String,
    pub unread: u32,
    pub total: u32,
    pub color: Option<String>,
    /// The decoded path on the server, when a listing gave one (`pathSegments`).
    pub path_segments: Option<Vec<String>>,
    /// The IMAP mailbox path (`imapPath`).
    pub imap_path: Option<String>,
    pub is_system: bool,
    /// A system label hidden from the sidebar (`isHidden`).
    pub is_hidden: bool,
}

#[derive(Clone, Debug)]
pub struct Thread {
    pub id: String,
    pub account_id: String,
    pub sender_name: String,
    pub sender_email: String,
    pub subject: String,
    pub snippet: String,
    pub date_ms: i64,
    pub unread: bool,
    pub starred: bool,
    pub attachments: bool,
    pub message_count: u32,
    pub labels: Vec<String>,
    pub otp: Option<String>,
    /// Where the body comes from.
    pub body: BodySource,
    /// The role of the folder the conversation is in (inbox, archive, trash, spam, snoozed…).
    pub folder: String,
    /// When a snoozed conversation comes back.
    pub snooze_until: Option<i64>,
    /// The folder it was in before trash or spam, for Restore.
    pub previous_folder: Option<String>,
    /// It holds a draft (`isDraft`): deleting it in Drafts discards the draft only.
    pub is_draft: bool,
    /// The folder it is filed in (`folderId`): the Inbox, or where 移到 put it.
    pub folder_id: String,
    /// `isArchived`. Kept apart from `folder`: a conversation archived and then snoozed, sent
    /// or moved to a folder is still archived.
    pub archived: bool,
    /// The decision model's conclusions (`needsReply`, `triageCategory`): the 待回复 badge and
    /// the category the 分类 filters and the reader's tag show (`app/triage.rs`).
    pub needs_reply: bool,
    pub triage_category: Option<String>,
    /// The riskiest local verdict among its messages (`securityRisk`): "danger" or "caution"
    /// put a shield on the row (app/security.rs).
    pub security_risk: Option<String>,
    /// A reply went out to it (`isAnswered`): the row's reply arrow.
    pub answered: bool,
}

/// Where a conversation's body is read from.
#[derive(Clone, Debug)]
pub enum BodySource {
    /// Sample mode: an HTML file under fixtures/mail.
    File(PathBuf),
    /// The database: each message's stored body, through the mail core.
    Stored,
}

/// A message's body as the reader asks for it ([`Mailbox::read_message_body`]).
pub enum BodyRead {
    /// The body to show: its HTML, or its plain text where it has none.
    Ready(String),
    /// Why it can't be shown; the reader shows this in its place.
    Failed(String),
    /// Kept only on the mail server: being downloaded. Resolves to the body, or to what to
    /// show in its place.
    Downloading(futures::future::BoxFuture<'static, Result<String, String>>),
    /// This version of the body is neither stored here nor on the mail server: the message
    /// changed since it was read (a draft saved again since the copy of the conversation
    /// painted from memory was read). `getBody` says 邮件内容已更新，请刷新后重试; the fresh
    /// copy of the conversation brings the new version.
    Changed,
}

/// What can be done to conversations (`mutateThreads` actions in the app).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ThreadAction {
    Archive,
    /// Restore each archived message to its original folder.
    Unarchive,
    MoveToInbox,
    Read,
    Unread,
    Star,
    Unstar,
    Snooze(i64),
    /// Undoing Snooze: back to the Inbox now (`unsnooze`).
    Unsnooze,
    Spam,
    /// Out of spam, back to each message's original folder.
    NotSpam,
    Trash,
    Restore,
}

impl ThreadAction {
    pub fn archive_for(folder: &str, archived: bool) -> Self {
        if folder == "archive" && archived { Self::Unarchive } else { Self::Archive }
    }

    pub fn archive_label(self) -> &'static str {
        if self == Self::Unarchive { "取消归档" } else { "归档" }
    }

    /// What the toast says afterwards (`ACTION_LABELS`).
    pub fn toast_label(self) -> &'static str {
        match self {
            ThreadAction::Archive => "已归档",
            ThreadAction::Unarchive => "操作已完成",
            ThreadAction::MoveToInbox => "已移回收件箱",
            ThreadAction::Trash => "已移至废纸篓",
            ThreadAction::Restore => "已恢复到原来的位置",
            ThreadAction::Spam => "已标记为垃圾邮件",
            ThreadAction::NotSpam => "已移出垃圾邮件",
            ThreadAction::Read => "已标记为已读",
            ThreadAction::Unread => "已标记为未读",
            ThreadAction::Star => "已添加星标",
            ThreadAction::Unstar => "已取消星标",
            ThreadAction::Snooze(_) => "已设稍后提醒",
            ThreadAction::Unsnooze => "已取消稍后提醒",
        }
    }

    /// The action the toast's 撤销 runs (`UNDO_ACTION`). Trash goes back to the folder it was
    /// in, which is not always the Inbox; spam and restore can't be undone from the toast.
    pub fn undo(self) -> Option<ThreadAction> {
        Some(match self {
            ThreadAction::Archive => ThreadAction::Unarchive,
            ThreadAction::Trash => ThreadAction::Restore,
            ThreadAction::Read => ThreadAction::Unread,
            ThreadAction::Unread => ThreadAction::Read,
            ThreadAction::Star => ThreadAction::Unstar,
            ThreadAction::Unstar => ThreadAction::Star,
            ThreadAction::Snooze(_) => ThreadAction::Unsnooze,
            _ => return None,
        })
    }

    /// Whether the action takes the conversation out of the folder it is listed in.
    pub fn removes_from(self, folder: &str) -> bool {
        match self {
            ThreadAction::Archive => folder != "archive",
            ThreadAction::Snooze(_) => folder != "snoozed",
            ThreadAction::Spam => folder != "spam",
            ThreadAction::Trash => folder != "trash",
            ThreadAction::Restore => matches!(folder, "trash" | "spam"),
            ThreadAction::Unarchive | ThreadAction::MoveToInbox => folder != "inbox",
            ThreadAction::Unsnooze => folder == "snoozed",
            ThreadAction::NotSpam => folder == "spam",
            _ => false,
        }
    }
}

/// `THREAD_PAGE_SIZE`: the list reads this many conversations at a time.
pub const PAGE_SIZE: usize = 150;

/// What the list shows (`threadListQuery` in src/store/useWaftmailStore.ts): one mailbox or
/// all, a folder role or with `label` a label or folder, 未读, 有附件, and the decision
/// model's tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListScope {
    pub account_id: Option<String>,
    pub folder_role: String,
    pub folder_id: Option<String>,
    pub only_unread: bool,
    pub has_attachment: bool,
    pub triage: Option<String>,
}

impl ListScope {
    /// The unified Inbox, as the window opens.
    pub fn inbox() -> ListScope {
        ListScope {
            account_id: None,
            folder_role: "inbox".into(),
            folder_id: None,
            only_unread: false,
            has_attachment: false,
            triage: None,
        }
    }

    /// `list_threads` for this scope: `limit` conversations after `before`, or only `ids`.
    pub fn query(&self, limit: usize, before: Option<&waftmail_core::PageCursor>, ids: Option<&[String]>) -> waftmail_core::ThreadQuery {
        waftmail_core::ThreadQuery {
            account_id: self.account_id.clone(),
            folder_role: self.folder_role.clone(),
            folder_id: self.folder_id.clone(),
            only_unread: self.only_unread,
            has_attachment: self.has_attachment,
            limit: limit as i64,
            before: before.cloned(),
            triage: self.triage.clone(),
            thread_ids: ids.map(<[String]>::to_vec),
        }
    }

    /// Whether a sample conversation is listed here (sample mode's `list_threads`): the rules
    /// of the database's `thread_scope_filter`, on what a sample conversation records.
    fn sample_lists(&self, t: &Thread) -> bool {
        let place = match self.folder_role.as_str() {
            // Starred collects starred mail from everywhere but Trash and Junk.
            "starred" => t.starred && !matches!(t.folder.as_str(), "trash" | "spam"),
            // Filed there, outside the Trash.
            "label" => t.folder != "trash" && self.folder_id.as_deref() == Some(t.folder_id.as_str()),
            role => t.folder == role,
        };
        place
            && self.account_id.as_ref().is_none_or(|a| &t.account_id == a)
            && (!self.only_unread || t.unread)
            && (!self.has_attachment || t.attachments)
            // What the decision model concluded (set on sample conversations by the triage demos).
            && match self.triage.as_deref() {
                None => true,
                Some("reply") => t.needs_reply,
                Some(category) => t.triage_category.as_deref() == Some(category),
            }
    }
}

/// Where a page ends: its last conversation (`cursorFor`).
pub fn cursor_after(t: &Thread) -> waftmail_core::PageCursor {
    waftmail_core::PageCursor { last_date: t.date_ms, id: t.id.clone() }
}

/// One read of the list from the database (`list_threads`): `limit` conversations of `scope`
/// after `before`, or only `ids`. Blocking SQLite work: run it off the UI thread.
pub fn read_page(
    core: &waftmail_core::Core,
    scope: &ListScope,
    limit: usize,
    before: Option<&waftmail_core::PageCursor>,
    ids: Option<&[String]>,
) -> Result<Vec<Thread>, String> {
    let page = core.list_threads(&scope.query(limit, before, ids)).map_err(|e| e.message().to_owned())?;
    Ok(page.into_iter().map(|t| Thread::from_summary(t, &scope.folder_role)).collect())
}

/// `list_accounts`, with the names and groups given in Settings (`accountOrganization`).
pub fn read_accounts(core: &waftmail_core::Core) -> Result<Vec<Account>, String> {
    let accounts = core.list_accounts().map_err(|e| e.message().to_owned())?;
    let organization = core.settings().map(|s| s.account_organization).unwrap_or_default();
    let name = |v: serde_json::Result<serde_json::Value>| v.ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    Ok(accounts
        .into_iter()
        .map(|a| {
            let provider = name(serde_json::to_value(&a.provider));
            let auth_method = name(serde_json::to_value(&a.auth_method));
            Account {
                gmail_labels: uses_gmail_labels(&provider, &auth_method, &a.server_config.imap_host),
                provider,
                alias: organization.get(&a.id).map(|o| o.alias.clone()).unwrap_or_default(),
                auth_method,
                group: organization.get(&a.id).map(|o| o.group.clone()).unwrap_or_default(),
                needs_reauth: a.needs_reauth,
                pop3: a.server_config.pop3.is_some(),
                id: a.id,
                email: a.email,
                display_name: a.display_name,
                color: a.color,
                unread: a.unread_count.max(0) as u32,
            }
        })
        .collect())
}

/// `list_folders` for every mailbox, hidden labels too (the sidebar lists them under
/// 已隐藏的标签).
pub fn read_folders(core: &waftmail_core::Core) -> Result<Vec<Folder>, String> {
    let folders = core.list_folders(None).map_err(|e| e.message().to_owned())?;
    Ok(folders.into_iter().map(Folder::from_core).collect())
}

pub struct Mailbox {
    /// The mail core when the mailbox comes from a database; `None` in sample mode.
    pub core: Option<waftmail_core::Core>,
    pub now_ms: i64,
    pub accounts: Vec<Account>,
    pub folders: Vec<Folder>,
    /// What the list has read of what it shows, newest first: its first page and the pages
    /// scrolled to since (the app's `threads`). See app/list.rs.
    pub threads: Vec<Thread>,
    /// The open conversation while the list doesn't hold it (opened from a search, or gone
    /// from the list since): the summary the app keeps in `activeDetail`.
    pub detached: Option<Thread>,
    /// Sample mode: every conversation, which the list reads instead of the database.
    pub sample: Vec<Thread>,
    /// Whether there is more after the first page, read before the window opened.
    pub first_page_more: bool,
    /// The bodies read last (`bodyCache.ts`), which reopening a mail reads instead.
    pub bodies: std::cell::RefCell<crate::body_cache::BodyCache>,
}

#[derive(Deserialize)]
struct SampleFile {
    now: [i32; 5],
    accounts: Vec<SampleAccount>,
    folders: Vec<SampleFolder>,
    threads: Vec<SampleThread>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleAccount {
    id: String,
    email: String,
    display_name: String,
    provider: String,
    auth_method: String,
    color: String,
    unread_count: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleFolder {
    account_id: String,
    role: String,
    name: String,
    unread: u32,
    total: u32,
    color: Option<String>,
}

#[derive(Deserialize)]
struct SampleThread {
    id: String,
    account: String,
    fixture: String,
    from: (String, String),
    subject: String,
    snippet: String,
    ago: i64,
    #[serde(default)]
    unread: bool,
    #[serde(default)]
    starred: bool,
    #[serde(default)]
    attachments: bool,
    #[serde(default)]
    count: Option<u32>,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    otp: Option<String>,
}

impl Mailbox {
    /// Loads the synthetic sample mailbox. `root` is the `native/` directory.
    pub fn sample(root: &Path) -> anyhow::Result<Mailbox> {
        let json = std::fs::read_to_string(root.join("fixtures/ui/main-window.json"))?;
        let file: SampleFile = serde_json::from_str(&json)?;
        let [y, mo, d, h, mi] = file.now;
        let now_ms = Local
            .with_ymd_and_hms(y, mo as u32, d as u32, h as u32, mi as u32, 0)
            .single()
            .map(|t| t.timestamp_millis())
            .unwrap_or(0);
        let mut threads: Vec<Thread> = file
            .threads
            .into_iter()
            .map(|t| Thread {
                id: t.id,
                sender_name: t.from.0,
                sender_email: t.from.1,
                subject: t.subject,
                snippet: t.snippet,
                date_ms: now_ms - t.ago * 60_000,
                unread: t.unread,
                starred: t.starred,
                attachments: t.attachments,
                message_count: t.count.unwrap_or(1),
                labels: t.labels,
                otp: t.otp,
                body: BodySource::File(root.join("fixtures/mail").join(format!("{}.html", t.fixture))),
                folder: "inbox".into(),
                snooze_until: None,
                previous_folder: None,
                is_draft: false,
                // As ui-reference/main-window.tsx files them.
                folder_id: format!("{}:inbox", t.account),
                archived: false,
                needs_reply: false,
                triage_category: None,
                security_risk: None,
                answered: false,
                account_id: t.account,
            })
            .collect();
        // Newest first, as the database orders a list (`display_date DESC, t.id DESC`).
        threads.sort_by(|a, b| b.date_ms.cmp(&a.date_ms).then_with(|| b.id.cmp(&a.id)));
        let mut mailbox = Mailbox {
            core: None,
            bodies: Default::default(),
            now_ms,
            accounts: file
                .accounts
                .into_iter()
                .map(|a| Account {
                    // The reference window's accounts have an IMAP server of example.test.
                    gmail_labels: uses_gmail_labels(&a.provider, &a.auth_method, "imap.example.test"),
                    alias: String::new(),
                    auth_method: a.auth_method,
                    group: String::new(),
                    needs_reauth: false,
                    pop3: false,
                    id: a.id,
                    email: a.email,
                    display_name: a.display_name,
                    provider: a.provider,
                    color: a.color,
                    unread: a.unread_count,
                })
                .collect(),
            folders: file
                .folders
                .into_iter()
                .map(|f| Folder {
                    // As ui-reference/main-window.tsx names them.
                    id: format!("{}:{}", f.account_id, if f.role == "label" { &f.name } else { &f.role }),
                    is_system: f.role != "label",
                    is_hidden: false,
                    path_segments: None,
                    imap_path: None,
                    account_id: f.account_id,
                    role: f.role,
                    name: f.name,
                    unread: f.unread,
                    total: f.total,
                    color: f.color,
                })
                .collect(),
            threads: Vec::new(),
            detached: None,
            sample: threads,
            first_page_more: false,
        };
        let mut first = mailbox.sample_page(&ListScope::inbox(), PAGE_SIZE + 1, None, None);
        mailbox.first_page_more = first.len() > PAGE_SIZE;
        first.truncate(PAGE_SIZE);
        mailbox.threads = first;
        Ok(mailbox)
    }

    /// Sample mode's `list_threads`: `limit` sample conversations of `scope` after `before`
    /// (or only `ids`), newest first.
    pub fn sample_page(&self, scope: &ListScope, limit: usize, before: Option<&waftmail_core::PageCursor>, ids: Option<&[String]>) -> Vec<Thread> {
        self.sample
            .iter()
            .filter(|t| scope.sample_lists(t))
            .filter(|t| ids.is_none_or(|ids| ids.contains(&t.id)))
            .filter(|t| before.is_none_or(|c| (t.date_ms, t.id.as_str()) < (c.last_date, c.id.as_str())))
            .take(limit)
            .cloned()
            .collect()
    }

    /// A conversation the window knows: in the list, or the open one outside it.
    pub fn thread(&self, id: &str) -> Option<&Thread> {
        self.threads.iter().chain(self.detached.iter()).find(|t| t.id == id)
    }

    /// `fileThreads`' patch: the decision model's filing of `ids` corrected in every copy the
    /// window keeps (a category, or 待回复 on or off).
    pub fn file_triage(&mut self, ids: &[String], category: Option<&str>, needs_reply: Option<bool>) {
        for t in self.copies_mut(ids) {
            if let Some(category) = category {
                t.triage_category = Some(category.to_owned());
            }
            if let Some(on) = needs_reply {
                t.needs_reply = on;
            }
        }
    }

    /// Every copy of the conversations `ids` the window keeps: the sample mailbox's own
    /// first (what the list reads again in sample mode), then the list's and the open one.
    fn copies_mut<'a>(&'a mut self, ids: &'a [String]) -> impl Iterator<Item = &'a mut Thread> + 'a {
        self.sample
            .iter_mut()
            .chain(self.threads.iter_mut())
            .chain(self.detached.iter_mut())
            .filter(move |t| ids.contains(&t.id))
    }

    /// Loads the accounts and the first page of the unified Inbox (150, as the app asks, and
    /// one more to know whether there are more) through the mail core. The list reads
    /// everything else as it is shown (app/list.rs). The folders and their counts come after
    /// the window shows (`WaftApp::read_folders_at_start`), as `bootstrap` has them arrive
    /// after the list: they take a few hundred ms on a large mailbox.
    pub fn open(core: waftmail_core::Core) -> anyhow::Result<Mailbox> {
        let accounts = read_accounts(&core).map_err(|e| anyhow::anyhow!(e))?;
        crate::app::list_perf_phase("accounts read");
        let folders = Vec::new();
        let mut threads = read_page(&core, &ListScope::inbox(), PAGE_SIZE + 1, None, None).map_err(|e| anyhow::anyhow!(e))?;
        let first_page_more = threads.len() > PAGE_SIZE;
        threads.truncate(PAGE_SIZE);
        Ok(Mailbox {
            now_ms: chrono::Utc::now().timestamp_millis(),
            accounts,
            folders,
            threads,
            detached: None,
            sample: Vec::new(),
            first_page_more,
            core: Some(core),
            bodies: Default::default(),
        })
    }

    /// `list_folders` again, after a label's colour or visibility changed or conversations
    /// moved, as the app refreshes its folders (`refreshAll`). Sample mode keeps its own.
    pub fn reload_folders(&mut self) -> Result<(), String> {
        let Some(core) = &self.core else { return Ok(()) };
        let folders = core.list_folders(None).map_err(|e| e.message().to_owned())?;
        self.folders = folders.into_iter().map(Folder::from_core).collect();
        Ok(())
    }

    /// `update_folder_meta(folderId, color, null)`: a label's colour.
    pub fn set_folder_color(&mut self, folder_id: &str, color: &str) -> Result<(), String> {
        if let Some(core) = &self.core {
            core.update_folder_meta(folder_id, Some(color), None).map_err(|e| e.message().to_owned())?;
            return self.reload_folders();
        }
        for f in self.folders.iter_mut().filter(|f| f.id == folder_id) {
            f.color = (!color.is_empty()).then(|| color.to_owned());
        }
        Ok(())
    }

    /// `set_folder_hidden`: a system label hidden from the sidebar, or shown again.
    pub fn set_folder_hidden(&mut self, folder_id: &str, hidden: bool) -> Result<(), String> {
        if let Some(core) = &self.core {
            core.set_folder_hidden(folder_id, hidden).map_err(|e| e.message().to_owned())?;
            return self.reload_folders();
        }
        match self.folders.iter_mut().find(|f| f.id == folder_id && f.role == "label" && f.is_system) {
            Some(f) => f.is_hidden = hidden,
            None => return Err("只有系统标签可以隐藏或恢复".into()),
        }
        Ok(())
    }

    /// `get_thread_detail(threadId, spam)`'s messages, oldest first, without their bodies (read
    /// each with [`Mailbox::read_message_body`] when it is shown). In sample mode a conversation is
    /// the one message ui-reference serves for it, from the conversation's own fields.
    pub fn thread_messages(&self, thread: &Thread) -> anyhow::Result<Vec<waftmail_core::MessageDetail>> {
        let Some(core) = &self.core else {
            return Ok(self.sample_message(thread).into_iter().collect());
        };
        let detail = core
            .get_thread_detail(&thread.id, thread.folder == "spam")
            .map_err(|e| anyhow::anyhow!(e.message().to_owned()))?
            .ok_or_else(|| anyhow::anyhow!("conversation {} is gone", thread.id))?;
        Ok(detail.messages)
    }

    /// The sample conversation's message (`detail` in ui-reference/main-window.tsx): from the
    /// sender to the account, with the conversation's date, flags and code. Its body is the
    /// conversation's fixture file.
    pub fn sample_message(&self, thread: &Thread) -> Option<waftmail_core::MessageDetail> {
        use waftmail_core::Participant;
        let account = self.account(&thread.account_id)?;
        Some(waftmail_core::MessageDetail {
            id: format!("{}-m1", thread.id),
            thread_id: thread.id.clone(),
            account_id: account.id.clone(),
            remote_uid: None,
            rfc_message_id: format!("{}@example.test", thread.id),
            subject: thread.subject.clone(),
            snippet: thread.snippet.clone(),
            from: Participant { name: thread.sender_name.clone(), email: thread.sender_email.clone() },
            reply_to: None,
            security_analysis: None,
            to: vec![Participant { name: account.display_name.clone(), email: account.email.clone() }],
            cc: Vec::new(),
            bcc: Vec::new(),
            date: thread.date_ms,
            is_unread: thread.unread,
            is_starred: thread.starred,
            is_answered: false,
            // From its sender to the account, as ui-reference's `detail` has it: never sent
            // from here, so no 再次编辑 (a seeded database marks the owner's replies itself).
            is_sent: false,
            is_draft: thread.is_draft,
            is_spam: thread.folder == "spam",
            body_version: Some(1),
            html_body: String::new(),
            text_body: thread.snippet.clone(),
            tracker_count: 0,
            tracker_vendors: Vec::new(),
            otp_code: thread.otp.clone(),
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            attachments: Vec::new(),
            local_state: None,
        })
    }

    /// `useMessageBody` for one message: the body the reader shows, as the app's `getBody`
    /// reads it. Stored here, it is read at once. Otherwise it is asked of the app's own
    /// `get_message_body` through the mail core, which downloads a body that storage cleanup
    /// removed (Settings › 本地存储) from the server again; until that resolves the reader shows
    /// 正在加载邮件正文…. In sample mode, the conversation's fixture file.
    pub fn read_message_body(&self, thread: &Thread, message: &waftmail_core::MessageDetail) -> BodyRead {
        // `htmlBody || textBody`, as the reader sanitizes it.
        fn shown(body: waftmail_core::MessageBody) -> String {
            if body.html_body.is_empty() { body.text_body } else { body.html_body }
        }
        fn shown_of(body: &waftmail_core::MessageBody) -> String {
            if body.html_body.is_empty() { body.text_body.clone() } else { body.html_body.clone() }
        }
        let core = match (&thread.body, &self.core) {
            (BodySource::File(path), _) => {
                return match std::fs::read_to_string(path) {
                    Ok(html) => BodyRead::Ready(html),
                    Err(e) => BodyRead::Failed(e.to_string()),
                };
            }
            (_, None) => return BodyRead::Failed("no mail core".into()),
            (_, Some(core)) => core,
        };
        let Some(version) = message.body_version else {
            let html = if message.html_body.is_empty() { message.text_body.clone() } else { message.html_body.clone() };
            return BodyRead::Ready(html);
        };
        // `getBody`: a body read before is taken from the cache, one read now is put there.
        if let Some(body) = self.bodies.borrow_mut().get(&message.id, version) {
            return BodyRead::Ready(shown_of(body));
        }
        match core.get_message_body(&message.id, version) {
            Ok(Some(body)) => {
                let html = shown_of(&body);
                self.bodies.borrow_mut().set(&message.id, version, body);
                BodyRead::Ready(html)
            }
            Err(e) => BodyRead::Failed(e.message().to_owned()),
            // `read_body`: only a body storage cleanup removed, whose message is on the mail
            // server (a server UID: never a draft written here), is fetched from the server.
            Ok(None) if !core.is_body_evicted(&message.id, version).unwrap_or(true) => BodyRead::Changed,
            Ok(None) => {
                let download = core.load_message_body(&message.id, version);
                BodyRead::Downloading(Box::pin(async move {
                    match download.await {
                        Ok(Some(body)) => Ok(shown(body)),
                        // `getBody`: the message changed since the list was read.
                        Ok(None) => Err("邮件内容已更新，请刷新后重试".to_owned()),
                        Err(e) => Err(e.message().to_owned()),
                    }
                }))
            }
        }
    }

    /// Applies `action` to the conversations `ids`, listed in `folder`, keeping the unread
    /// counts in step. With the mail core every action is written to the database as the app
    /// writes it (`mutate_threads`), which queues the change for the mail server; nothing
    /// sends that queue yet. Returns the error the app would show ("操作未完成：…"), in which
    /// case nothing was changed.
    pub fn apply(&mut self, ids: &[String], action: ThreadAction, folder: &str) -> Result<(), String> {
        self.apply_with_report(ids, action, folder).map(|_| ())
    }

    pub fn apply_with_report(&mut self, ids: &[String], action: ThreadAction, folder: &str) -> Result<waftmail_core::RestoreReport, String> {
        let mut report = waftmail_core::RestoreReport::default();
        if let Some(core) = &self.core {
            use waftmail_core::ThreadChange as C;
            let change = match action {
                ThreadAction::Archive => C::Archive,
                ThreadAction::Unarchive => C::Unarchive,
                ThreadAction::MoveToInbox => C::MoveToInbox,
                ThreadAction::Read => C::Read,
                ThreadAction::Unread => C::Unread,
                ThreadAction::Star => C::Star,
                ThreadAction::Unstar => C::Unstar,
                ThreadAction::Snooze(until) => C::Snooze { until },
                ThreadAction::Unsnooze => C::Unsnooze,
                ThreadAction::Spam => C::Spam,
                ThreadAction::NotSpam => C::NotSpam,
                ThreadAction::Trash => C::Trash,
                ThreadAction::Restore => C::Restore,
            };
            let (_, result) = core.mutate_threads_with_report(ids, change, folder == "spam").map_err(|e| e.message().to_owned())?;
            // The counts in the menu bar and on the Dock icon, without waiting for the server.
            crate::system::send(crate::system::SystemEvent::DataChanged);
            // One conversation can return to several folders. list_changed refreshes
            // them from the committed local state, including after a restart.
            if matches!(action, ThreadAction::Unarchive | ThreadAction::Restore | ThreadAction::NotSpam) {
                return Ok(result);
            }
        }
        let mut counted = std::collections::HashSet::new();
        let mut changes: Vec<(String, bool)> = Vec::new();
        for t in self.copies_mut(ids) {
            let was_unread_inbox = t.unread && t.folder == "inbox";
            let known = t.previous_folder.is_some();
            match action {
                ThreadAction::Archive => {
                    if !t.archived {
                        t.previous_folder = Some(t.folder.clone());
                    }
                    t.folder = "archive".into();
                    t.snooze_until = None;
                    t.archived = true;
                }
                ThreadAction::Unarchive => {
                    t.folder = t.previous_folder.take().unwrap_or_else(|| {
                        if t.is_draft { "drafts" } else { "inbox" }.into()
                    });
                    t.archived = false;
                }
                ThreadAction::MoveToInbox => {
                    t.folder = "inbox".into();
                    t.previous_folder = None;
                    t.archived = false;
                }
                ThreadAction::Unsnooze => {
                    t.folder = "inbox".into();
                    t.snooze_until = None;
                }
                ThreadAction::Read => t.unread = false,
                ThreadAction::Unread => t.unread = true,
                ThreadAction::Star => t.starred = true,
                ThreadAction::Unstar => t.starred = false,
                ThreadAction::Snooze(until) => {
                    t.folder = "snoozed".into();
                    t.snooze_until = Some(until);
                }
                ThreadAction::Spam | ThreadAction::Trash => {
                    if action == ThreadAction::Spam || !matches!(t.folder.as_str(), "trash" | "spam") {
                        t.previous_folder = Some(t.folder.clone());
                    }
                    t.archived = false;
                    t.folder = if action == ThreadAction::Spam { "spam" } else { "trash" }.into();
                }
                ThreadAction::Restore => {
                    t.folder = t.previous_folder.take().unwrap_or_else(|| "inbox".into());
                    t.archived = t.folder == "archive";
                }
                ThreadAction::NotSpam => {
                    t.folder = t.previous_folder.take().unwrap_or_else(|| {
                        if t.is_draft { "drafts" } else { "inbox" }.into()
                    });
                    t.archived = t.folder == "archive";
                }
            }
            if matches!(action, ThreadAction::Unarchive | ThreadAction::Restore | ThreadAction::NotSpam) {
                let locations = if known { &mut report.restored } else { &mut report.fallback };
                locations.insert(if t.folder == "label" { t.folder_id.clone() } else { t.folder.clone() });
            }
            let is_unread_inbox = t.unread && t.folder == "inbox";
            // Counted once per conversation, from its first copy.
            if counted.insert(t.id.clone()) && was_unread_inbox != is_unread_inbox {
                changes.push((t.account_id.clone(), is_unread_inbox));
            }
        }
        for (account, is_unread_inbox) in changes {
            for f in self.folders.iter_mut().filter(|f| f.account_id == account && f.role == "inbox") {
                f.unread = if is_unread_inbox { f.unread + 1 } else { f.unread.saturating_sub(1) };
            }
            if let Some(a) = self.accounts.iter_mut().find(|a| a.id == account) {
                a.unread = if is_unread_inbox { a.unread + 1 } else { a.unread.saturating_sub(1) };
            }
        }
        Ok(report)
    }

    /// File conversations in a folder of their own account and queue the server move.
    pub fn move_threads(&mut self, ids: &[String], folder_id: &str, folder: &str) -> Result<(), String> {
        if let Some(core) = &self.core {
            let change = waftmail_core::ThreadChange::Move { folder_id: folder_id.to_owned() };
            core.mutate_threads(ids, change, folder == "spam").map_err(|e| e.message().to_owned())?;
            crate::system::send(crate::system::SystemEvent::DataChanged);
        }
        let mut counted = std::collections::HashSet::new();
        let mut left_unread: Vec<String> = Vec::new();
        let sent = self.folders.iter().any(|f| f.id == folder_id && f.role == "sent");
        for t in self.copies_mut(ids) {
            t.folder_id = folder_id.to_owned();
            let was_inbox = t.folder == "inbox";
            t.folder = if sent { "sent" } else { "label" }.into();
            t.archived = false;
            t.snooze_until = None;
            if was_inbox && t.unread && counted.insert(t.id.clone()) {
                left_unread.push(t.account_id.clone());
            }
        }
        for account in left_unread {
            for f in self.folders.iter_mut().filter(|f| f.account_id == account && f.role == "inbox") {
                f.unread = f.unread.saturating_sub(1);
            }
            if let Some(a) = self.accounts.iter_mut().find(|a| a.id == account) {
                a.unread = a.unread.saturating_sub(1);
            }
        }
        Ok(())
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }
}

impl Folder {
    fn from_core(f: waftmail_core::Folder) -> Folder {
        Folder {
            id: f.id,
            path_segments: f.path_segments,
            imap_path: f.imap_path,
            is_system: f.is_system,
            is_hidden: f.is_hidden,
            account_id: f.account_id,
            role: f.role,
            name: f.name,
            unread: f.unread_count.max(0) as u32,
            total: f.total_count.max(0) as u32,
            color: f.color,
        }
    }
}

impl Thread {
    /// A conversation from the database, listed under `role`. Where it is (`folder`) comes
    /// from its own marks; the role decides only for a list that reads it as spam, and where
    /// the marks leave it open (sent, drafts, archive), the role it was listed under.
    pub fn from_summary(t: waftmail_core::models::ThreadSummary, role: &str) -> Thread {
        // MessageList.tsx shows the first participant.
        let (sender_name, sender_email) = t
            .participants
            .first()
            .map(|p| (p.name.clone(), p.email.clone()))
            .unwrap_or_default();
        let folder = if t.is_trash {
            "trash"
        } else if t.is_spam || role == "spam" {
            "spam"
        } else if role == "archive" && t.is_archived {
            "archive"
        } else if t.snooze_until.is_some() {
            "snoozed"
        } else if t.in_inbox {
            "inbox"
        } else if matches!(role, "sent" | "drafts" | "archive") {
            role
        } else if t.is_archived {
            "archive"
        } else if t.is_sent {
            "sent"
        } else if t.is_draft {
            "drafts"
        } else {
            // Filed in a folder of its own.
            "label"
        };
        Thread {
            id: t.id,
            account_id: t.account_id,
            sender_name,
            sender_email,
            subject: t.subject,
            snippet: t.snippet,
            date_ms: t.last_date,
            unread: t.is_unread,
            starred: t.is_starred,
            attachments: t.has_attachments,
            message_count: t.message_count.max(1) as u32,
            labels: t.labels,
            otp: t.otp_code,
            body: BodySource::Stored,
            folder: folder.into(),
            snooze_until: t.snooze_until,
            previous_folder: None,
            is_draft: t.is_draft,
            folder_id: t.folder_id,
            archived: t.is_archived,
            needs_reply: t.needs_reply,
            triage_category: t.triage_category,
            security_risk: t.security_risk,
            answered: t.is_answered,
        }
    }
}

/// `discardsDrafts` (src/lib/draftDiscard.ts): whether deleting these conversations discards
/// their drafts and nothing else. That is so in Drafts when every one of them holds a draft;
/// mail without one that is open while Drafts is showing (from a search, say) is deleted like
/// anywhere else.
pub fn discards_drafts(folder_role: &str, holds_draft: &[bool]) -> bool {
    folder_role == "drafts" && !holds_draft.is_empty() && holds_draft.iter().all(|&d| d)
}

fn local(ms: i64) -> chrono::DateTime<Local> {
    Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now)
}

/// `formatListTime` (src/lib/listTime.ts): just now, minutes ago, time of day, yesterday,
/// month/day this year, or the full date.
pub fn list_time(ms: i64, now_ms: i64, lang: Lang) -> String {
    let diff = now_ms - ms;
    if diff < 60_000 {
        return lang.t("刚刚");
    }
    if diff < 3_600_000 {
        let m = diff / 60_000;
        return match lang {
            Lang::ZhCn => format!("{m}分钟前"),
            Lang::ZhHant => format!("{m} 分鐘前"),
            Lang::Ja => format!("{m} 分前"),
            Lang::En => format!("{m} min. ago"),
            Lang::Fr => format!("il y a {m}\u{a0}min"),
            Lang::Es => format!("hace {m} min"),
        };
    }
    let (d, now) = (local(ms), local(now_ms));
    if d.date_naive() == now.date_naive() {
        return d.format("%H:%M").to_string();
    }
    if now.date_naive().pred_opt() == Some(d.date_naive()) {
        return lang.t("昨天");
    }
    let (y, m, day) = (d.year(), d.month(), d.day());
    if y != now.year() {
        return match lang {
            Lang::En => format!("{m}/{day}/{y}"),
            Lang::Fr => format!("{day:02}/{m:02}/{y}"),
            Lang::Es => format!("{day}/{m}/{y}"),
            _ => format!("{y}/{m}/{day}"),
        };
    }
    match lang {
        Lang::Fr => format!("{day:02}/{m:02}"),
        Lang::Es => format!("{day}/{m}"),
        _ => format!("{m}/{day}"),
    }
}

/// Reference strings from src/lib/listTime.ts::formatListTime and the six UI
/// catalogs, with local dates so the test follows the machine's time zone.
#[test]
fn list_time_matches_the_desktop_in_all_ui_languages() {
    let at = |y, m, d, h, min| Local.with_ymd_and_hms(y, m, d, h, min, 0).single().unwrap().timestamp_millis();
    let now = at(2026, 5, 14, 12, 34);
    let dates = [
        now - 59_999, now - 60_000, now - 3_599_999, now - 3_600_000,
        at(2026, 5, 14, 0, 5), at(2026, 5, 13, 12, 0), at(2026, 2, 3, 12, 0), at(2025, 2, 3, 12, 0),
    ];
    for (lang, expected) in [
        (Lang::ZhCn, ["刚刚", "1分钟前", "59分钟前", "11:34", "00:05", "昨天", "2/3", "2025/2/3"]),
        (Lang::ZhHant, ["剛剛", "1 分鐘前", "59 分鐘前", "11:34", "00:05", "昨天", "2/3", "2025/2/3"]),
        (Lang::En, ["Just now", "1 min. ago", "59 min. ago", "11:34", "00:05", "Yesterday", "2/3", "2/3/2025"]),
        (Lang::Ja, ["たった今", "1 分前", "59 分前", "11:34", "00:05", "昨日", "2/3", "2025/2/3"]),
        (Lang::Fr, ["À l’instant", "il y a 1\u{a0}min", "il y a 59\u{a0}min", "11:34", "00:05", "Hier", "03/02", "03/02/2025"]),
        (Lang::Es, ["Ahora mismo", "hace 1 min", "hace 59 min", "11:34", "00:05", "Ayer", "3/2", "3/2/2025"]),
    ] {
        assert_eq!(dates.map(|ms| list_time(ms, now, lang)), expected, "{lang:?}");
    }
}

/// The date group a list row falls under (MessageList `groupLabel`): today, yesterday, the
/// last seven days, earlier.
pub fn date_group(ms: i64, now_ms: i64, lang: Lang) -> String {
    let now = local(now_ms);
    let start_of_today = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|t| Local.from_local_datetime(&t).single())
        .map(|t| t.timestamp_millis())
        .unwrap_or(now_ms);
    let label = if ms >= start_of_today {
        "今天"
    } else if ms >= start_of_today - 86_400_000 {
        "昨天"
    } else if ms >= start_of_today - 7 * 86_400_000 {
        "本周"
    } else {
        "更早"
    };
    lang.t(label)
}

/// The reader header's date: ThreadReader's `toLocaleString(locale, { month: "short", day:
/// "numeric", hour: "2-digit", minute: "2-digit", hour12: false })`, with the year when it is
/// from another year (`withYearWhenOlder`), as WebKit's ICU writes it on macOS (checked with
/// the system's `jsc`): `12月10日 09:05`, `Dec 10 at 09:05`, `10 déc. à 09:05`, `10 dic, 09:05`.
pub fn reader_date(ms: i64, now_ms: i64, lang: Lang) -> String {
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const FR: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
    const ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];
    let (d, now) = (local(ms), local(now_ms));
    let (y, m, day, hm) = (d.year(), d.month(), d.day(), d.format("%H:%M"));
    let same_year = y == now.year();
    let ix = (m - 1) as usize;
    let year = |sep: &str| if same_year { String::new() } else { format!("{sep}{y}") };
    match lang {
        Lang::ZhCn | Lang::ZhHant | Lang::Ja if same_year => format!("{m}月{day}日 {hm}"),
        Lang::ZhCn | Lang::ZhHant | Lang::Ja => format!("{y}年{m}月{day}日 {hm}"),
        Lang::En => format!("{} {day}{} at {hm}", EN[ix], year(", ")),
        Lang::Fr => format!("{day} {}{} à {hm}", FR[ix], year(" ")),
        Lang::Es => format!("{day} {}{}, {hm}", ES[ix], year(" ")),
    }
}

#[cfg(test)]
mod discard_tests {
    use super::discards_drafts;

    /// tests/unit/draftDiscard.test.mjs, case for case.
    #[test]
    fn deleting_in_drafts_discards_drafts_only_when_every_conversation_holds_one() {
        assert!(discards_drafts("drafts", &[true]));
        assert!(discards_drafts("drafts", &[true, true]));
        // A received mail opened from a search while Drafts is showing is deleted as usual.
        assert!(!discards_drafts("drafts", &[false]));
        assert!(!discards_drafts("drafts", &[true, false]));
        assert!(!discards_drafts("drafts", &[]));
    }

    #[test]
    fn outside_drafts_a_conversation_with_a_draft_is_deleted_whole() {
        for role in ["inbox", "label", "sent", "trash", "archive", "starred"] {
            assert!(!discards_drafts(role, &[true]), "{role}");
        }
    }
}

#[cfg(test)]
mod body_tests {
    use super::{BodyRead, Mailbox};
    use waftmail_core::models::ComposeRequest;
    use waftmail_core::{sample, Core, MessageDetail, ThreadQuery};

    /// The draft `id` as the reader reads it (its conversation in Drafts).
    fn draft_detail(core: &Core, id: &str) -> MessageDetail {
        core.list_threads(&ThreadQuery::role("drafts"))
            .unwrap()
            .iter()
            .filter_map(|t| core.get_thread_detail(&t.id, false).unwrap())
            .flat_map(|d| d.messages)
            .find(|m| m.id == id)
            .expect("the draft in Drafts")
    }

    #[test]
    fn archive_only_reverses_in_the_archive() {
        use super::ThreadAction;
        assert_eq!(ThreadAction::archive_for("archive", true), ThreadAction::Unarchive);
        assert_eq!(ThreadAction::archive_for("archive", true).archive_label(), "取消归档");
        assert_eq!(ThreadAction::archive_for("archive", false), ThreadAction::Archive);
        assert_eq!(ThreadAction::archive_for("starred", true), ThreadAction::Archive);
        assert_eq!(ThreadAction::archive_for("inbox", false).archive_label(), "归档");
    }

    /// A draft written on this computer (an agent's reply draft in the seeded mailbox) has no
    /// copy on the mail server: its body is read from the database only, as the app's
    /// `read_body` reads it. A version that is gone (the draft saved again since the
    /// conversation was read) is 邮件内容已更新, with no download started, here without the
    /// mail code running.
    #[test]
    fn a_draft_written_here_is_read_from_this_computer_only() {
        let dir = std::env::temp_dir().join(format!("waft-native-draft-body-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let core = Core::open(&dir).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (fixture, mail) = sample::fixture_paths(&root);
        sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
        let account = core.list_accounts().unwrap().remove(0);
        let mut draft = ComposeRequest {
            account_id: account.id.clone(),
            to: vec!["someone@example.test".into()],
            cc: vec![],
            bcc: vec![],
            subject: "Agent reply".into(),
            html_body: "<p>First words</p>".into(),
            text_body: "First words".into(),
            in_reply_to: None,
            references: None,
            thread_id: None,
            draft_id: None,
            attachments: vec![],
        };
        let id = core.save_draft(draft.clone()).unwrap();
        let stale = draft_detail(&core, &id);
        let first = stale.body_version.expect("a stored body version");
        draft.draft_id = Some(id.clone());
        draft.html_body = "<p>Second words</p>".into();
        draft.text_body = "Second words".into();
        core.save_draft(draft).unwrap();
        let fresh = draft_detail(&core, &id);
        assert_ne!(fresh.body_version, Some(first), "saving again makes a new body version");

        let mailbox = Mailbox::open(core).unwrap();
        let thread = mailbox.threads.first().cloned().expect("a listed conversation");
        match mailbox.read_message_body(&thread, &fresh) {
            BodyRead::Ready(html) => assert!(html.contains("Second words"), "{html}"),
            _ => panic!("the draft's body is read from the database"),
        }
        assert!(
            matches!(mailbox.read_message_body(&thread, &stale), BodyRead::Changed),
            "a version that is gone is not downloaded"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
