//! What only the apps for phones (mobile/ios, mobile/android) ask of the database: search with
//! the newest mail first and every filter applied before the limit, search over file names, what
//! still waits in the outbox and what came back from it, the conversation a letter is in, the
//! recent mail to look through for to-dos, and finding the attachments again after iOS moved the
//! app's folder. The desktop's `search_messages`, which ranks by relevance, stays as it is.
//!
//! Compiled as a child of the app's `db` module, like db_writer.rs, which is what lets it use
//! the app's own connections without changing `src-tauri/src/db/mod.rs`.

use std::path::Path;

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::todos::TodoSource;
use super::{search_snippet, Database, DISPLAY_GMAIL_COPY};
use crate::api::{Core, Result};
use crate::models::SearchResultItem;
use crate::privacy::build_fts_query;

/// How many results a search returns when it does not say.
const DEFAULT_LIMIT: i64 = 50;
/// How many letters one question to the AI service is about, as in `todo_sources`.
const TODO_BATCH: i64 = 12;

/// [`Core::find_messages`]'s question.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FindRequest {
    pub query: String,
    pub account_id: Option<String>,
    pub only_unread: bool,
    pub has_attachment: bool,
    pub only_starred: bool,
    /// Not older than this, in milliseconds since 1970.
    pub since: Option<i64>,
    pub limit: Option<i64>,
}

impl FindRequest {
    fn has_filter(&self) -> bool {
        self.only_unread || self.has_attachment || self.only_starred || self.since.is_some()
    }
}

/// A file found by its name, with the letter it came in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundAttachment {
    pub id: String,
    pub message_id: String,
    pub thread_id: String,
    pub account_id: String,
    pub filename: String,
    pub mime_type: String,
    pub size: i64,
    pub from_name: String,
    pub from_email: String,
    pub date: i64,
    pub is_spam: bool,
}

/// A message that was sent and is not out: it waits, is going out, or came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    /// The message among the drafts.
    pub id: String,
    /// `queued`, `sending`, `failed`, or `uncertain` when nobody knows whether it went out.
    pub state: String,
    /// What the server said to one that came back.
    pub detail: Option<String>,
    /// When it was written, in milliseconds since 1970.
    pub date: i64,
}

impl Core {
    /// Messages with every word of the query, the newest first. Without words, the filters
    /// alone decide; without either there is nothing to look for.
    pub fn find_messages(&self, req: &FindRequest) -> Result<Vec<SearchResultItem>> {
        Ok(self.database().find_messages(req)?)
    }

    /// Attachments whose name contains every word of `query`, the newest first. Pictures
    /// inside a letter and files of deleted mail are left out.
    pub fn find_attachments(&self, query: &str, account_id: Option<&str>, limit: Option<i64>) -> Result<Vec<FoundAttachment>> {
        Ok(self.database().find_attachments(query, account_id, limit)?)
    }

    /// How many messages wait in the outbox or are going out right now.
    pub fn outbox_count(&self) -> Result<i64> {
        Ok(self.database().outbox_count()?)
    }

    /// Every message that was sent and is not out, the latest first.
    pub fn deliveries(&self) -> Result<Vec<Delivery>> {
        Ok(self.database().deliveries()?)
    }

    /// How many changes to mail reach the servers by themselves once there is a connection. Those
    /// that wait for the user, to decide or for a new password, are not among them.
    pub fn count_leaving_changes(&self) -> Result<i64> {
        Ok(self.database().count_leaving_changes()?)
    }

    /// Brings back the conversations that were put off until now, and says how many. While the
    /// background sync runs it does that itself.
    pub fn release_due_snoozes(&self) -> Result<usize> {
        Ok(self.database().release_due_snoozes()?)
    }

    /// Points the stored paths of attachments at this data directory; returns how many were
    /// wrong. iOS gives an app's folder another name when it updates the app or restores a
    /// backup: the files come along, but the paths still name the old folder. Call it before
    /// [`Core::start_mail`].
    pub fn follow_moved_files(&self) -> Result<usize> {
        Ok(self.database().follow_moved_files(&self.data_dir().join("attachments"))?)
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Database {
    fn find_messages(&self, req: &FindRequest) -> std::result::Result<Vec<SearchResultItem>, String> {
        let words = build_fts_query(&req.query);
        if words.is_empty() && !req.has_filter() {
            return Ok(Vec::new());
        }
        let mut filters = vec![DISPLAY_GMAIL_COPY];
        let mut binds: Vec<Value> = Vec::new();
        let (row, source) = if words.is_empty() {
            filters.push("m.is_trash = 0 AND m.is_spam = 0 AND m.is_draft = 0");
            ("0", "messages m")
        } else {
            filters.push("message_search MATCH ?");
            binds.push(words.clone().into());
            ("message_search.rowid", "message_search JOIN messages m ON m.id = message_search.message_id")
        };
        if let Some(account) = &req.account_id {
            filters.push("m.account_id = ?");
            binds.push(account.clone().into());
        }
        if req.only_unread {
            filters.push("m.is_unread = 1");
        }
        if req.only_starred {
            filters.push("m.is_starred = 1");
        }
        if req.has_attachment {
            filters.push("t.has_attachments = 1");
        }
        if let Some(since) = req.since {
            filters.push("m.date >= ?");
            binds.push(since.into());
        }
        binds.push(req.limit.unwrap_or(DEFAULT_LIMIT).into());
        let sql = format!(
            "SELECT m.thread_id, m.id, m.account_id, a.color, m.subject, m.from_name, m.from_email, m.is_spam,
                    m.date, m.is_unread, t.has_attachments, {row}, m.snippet
             FROM {source}
             JOIN threads t ON t.id = m.thread_id
             JOIN accounts a ON a.id = m.account_id
             WHERE {}
             ORDER BY m.date DESC, m.id
             LIMIT ?",
            filters.join(" AND ")
        );
        let conn = self.read.lock().map_err(text)?;
        let mut stmt = conn.prepare(&sql).map_err(text)?;
        let found = stmt
            .query_map(params_from_iter(binds), |r| Ok((result_item(r)?, (r.get::<_, i64>(11)?, r.get::<_, String>(12)?))))
            .and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>)
            .map_err(text)?;
        let (mut items, hits): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        // As in `search_messages`: the text around the matches, cut for these rows only.
        let snippets = if words.is_empty() {
            hits.into_iter().map(|(_, own)| own).collect()
        } else {
            search_snippet::snippets(&conn, &words, hits)?
        };
        for (item, snippet) in items.iter_mut().zip(snippets) {
            item.highlighted_snippet = snippet;
        }
        Ok(items)
    }

    fn find_attachments(
        &self,
        query: &str,
        account_id: Option<&str>,
        limit: Option<i64>,
    ) -> std::result::Result<Vec<FoundAttachment>, String> {
        let mut filters = vec!["f.is_inline = 0 AND m.is_trash = 0", DISPLAY_GMAIL_COPY];
        let mut binds: Vec<Value> = Vec::new();
        for word in query.split_whitespace() {
            filters.push(r"f.filename LIKE ? ESCAPE '\'");
            binds.push(format!("%{}%", escape_like(word)).into());
        }
        if binds.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(account) = account_id {
            filters.push("m.account_id = ?");
            binds.push(account.to_owned().into());
        }
        binds.push(limit.unwrap_or(DEFAULT_LIMIT).into());
        let sql = format!(
            "SELECT f.id, m.id, m.thread_id, m.account_id, f.filename, f.mime_type, f.size,
                    m.from_name, m.from_email, m.date, m.is_spam
             FROM attachments f JOIN messages m ON m.id = f.message_id
             WHERE {}
             ORDER BY m.date DESC, f.id
             LIMIT ?",
            filters.join(" AND ")
        );
        let conn = self.read.lock().map_err(text)?;
        let mut stmt = conn.prepare(&sql).map_err(text)?;
        let found = stmt.query_map(params_from_iter(binds), |r| {
            Ok(FoundAttachment {
                id: r.get(0)?,
                message_id: r.get(1)?,
                thread_id: r.get(2)?,
                account_id: r.get(3)?,
                filename: r.get(4)?,
                mime_type: r.get(5)?,
                size: r.get(6)?,
                from_name: r.get(7)?,
                from_email: r.get(8)?,
                date: r.get(9)?,
                is_spam: r.get(10)?,
            })
        });
        found.and_then(Iterator::collect).map_err(text)
    }

    fn outbox_count(&self) -> std::result::Result<i64, String> {
        let conn = self.quick.lock().map_err(text)?;
        conn.query_row("SELECT COUNT(*) FROM draft_payloads WHERE state IN ('queued','sending')", [], |r| r.get(0)).map_err(text)
    }

    fn deliveries(&self) -> std::result::Result<Vec<Delivery>, String> {
        let conn = self.quick.lock().map_err(text)?;
        let mut stmt = conn
            .prepare_cached(
                "SELECT p.message_id, p.state, p.error, m.date FROM draft_payloads p JOIN messages m ON m.id = p.message_id
                 WHERE p.state IN ('queued','sending','failed','uncertain') ORDER BY m.date DESC, m.id",
            )
            .map_err(text)?;
        let found = stmt.query_map([], |r| Ok(Delivery { id: r.get(0)?, state: r.get(1)?, detail: r.get(2)?, date: r.get(3)? }));
        found.and_then(Iterator::collect).map_err(text)
    }

    fn count_leaving_changes(&self) -> std::result::Result<i64, String> {
        let conn = self.quick.lock().map_err(text)?;
        conn.query_row(
            "SELECT COUNT(*) FROM pending_ops p JOIN accounts a ON a.id = p.account_id
             WHERE p.state NOT IN ('settled','review') AND a.needs_reauth = 0",
            [],
            |r| r.get(0),
        )
        .map_err(text)
    }

    /// The conversation a message is in.
    pub(crate) fn conversation_of(&self, message_id: &str) -> std::result::Result<Option<String>, String> {
        let conn = self.quick.lock().map_err(text)?;
        conn.query_row("SELECT thread_id FROM messages WHERE id = ?1", [message_id], |r| r.get(0)).optional().map_err(text)
    }

    /// Every cached attachment is below `<data directory>/attachments`, so what follows that
    /// name in a path is the same wherever the folder is.
    fn follow_moved_files(&self, attachments: &Path) -> std::result::Result<usize, String> {
        // Some paths were stored with the symbolic links of the folder resolved.
        let real = attachments.canonicalize().unwrap_or_else(|_| attachments.to_owned());
        let conn = self.conn.lock().map_err(text)?;
        conn.execute(
            "UPDATE attachments SET local_path = ?1 || substr(local_path, instr(local_path, '/attachments/') + length('/attachments'))
             WHERE local_path IS NOT NULL AND instr(local_path, '/attachments/') > 0
               AND substr(local_path, 1, length(?1) + 1) != ?1 || '/'
               AND substr(local_path, 1, length(?2) + 1) != ?2 || '/'",
            [attachments.to_string_lossy(), real.to_string_lossy()],
        )
        .map_err(text)
    }

    /// Inbox mail since `since` that was not looked through for to-dos yet, the newest first:
    /// what `todo_sources` gives the automatic scan, opened mail too.
    pub(crate) fn recent_todo_sources(
        &self,
        account_id: Option<&str>,
        since: i64,
    ) -> std::result::Result<Vec<TodoSource>, String> {
        let sql = format!(
            "SELECT m.id, substr(m.subject, 1, 240), substr(b.search_text, 1, 3000)
             FROM messages m JOIN message_bodies b ON b.message_id = m.id
             WHERE m.is_spam = 0 AND m.is_trash = 0 AND m.is_draft = 0 AND m.is_sent = 0
               AND (?1 IS NULL OR m.account_id = ?1) AND m.in_inbox = 1 AND m.date >= ?2 AND {DISPLAY_GMAIL_COPY}
               AND m.otp_code IS NULL AND b.evicted = 0 AND trim(b.search_text) != ''
               AND NOT EXISTS (SELECT 1 FROM mail_todo_scans s WHERE s.message_id = m.id)
             ORDER BY m.date DESC, m.id
             LIMIT ?3"
        );
        let conn = self.read.lock().map_err(text)?;
        let mut stmt = conn.prepare_cached(&sql).map_err(text)?;
        let found = stmt.query_map(params![account_id, since, TODO_BATCH], |r| {
            Ok(TodoSource { id: r.get(0)?, subject: r.get(1)?, text: r.get(2)? })
        });
        found.and_then(Iterator::collect).map_err(text)
    }
}

fn result_item(r: &Row) -> rusqlite::Result<SearchResultItem> {
    Ok(SearchResultItem {
        thread_id: r.get(0)?,
        message_id: r.get(1)?,
        account_id: r.get(2)?,
        account_color: r.get(3)?,
        subject: r.get(4)?,
        from_name: r.get(5)?,
        from_email: r.get(6)?,
        highlighted_snippet: String::new(),
        is_spam: r.get(7)?,
        date: r.get(8)?,
        is_unread: r.get(9)?,
        has_attachments: r.get(10)?,
    })
}

/// `word` as itself in a LIKE pattern with `\` as its escape character.
fn escape_like(word: &str) -> String {
    let mut escaped = String::with_capacity(word.len());
    for c in word.chars() {
        if matches!(c, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;
    use crate::db::UpsertMessageInput;
    use crate::models::{AttachmentInfo, Participant};

    const DAY: i64 = 86_400_000;

    /// A mailbox with one account and the letters `letters` describes, by day of arrival.
    struct Mailbox {
        db: Database,
        dir: std::path::PathBuf,
    }

    impl Drop for Mailbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Mailbox {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("waftmail-core-find-{name}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let db = Database::open(dir.join("waftmail.sqlite")).unwrap();
            for id in ["a", "b"] {
                db.with_writer(|conn| {
                    conn.execute(
                        "INSERT INTO accounts (id, email, display_name, provider, auth_method, color, signature, server_config_json, created_at)
                         VALUES (?1, ?1 || '@example.test', ?1, 'custom_imap', 'password', '#0090FF', '', '{}', 0)",
                        [id],
                    )
                    .map_err(|e| e.to_string())
                })
                .unwrap();
                db.ensure_default_folders(id).unwrap();
            }
            Self { db, dir }
        }

        fn letter(&self, id: &str, day: i64, subject: &str, files: &[(&str, bool)], change: impl FnOnce(&mut UpsertMessageInput)) -> String {
            let who = |email: &str| Participant { name: String::new(), email: email.into() };
            let mut letter = UpsertMessageInput {
                id: id.into(),
                account_id: "a".into(),
                folder_id: "a:inbox".into(),
                remote_uid: None,
                uid_validity: None,
                provider_msg_id: None,
                provider_thread_id: Some(id.into()),
                rfc_message_id: format!("<{id}@example.test>"),
                in_reply_to: String::new(),
                references_header: String::new(),
                subject: subject.into(),
                snippet: format!("snippet of {id}"),
                from: who("sender@example.test"),
                reply_to: Vec::new(),
                to: vec![who("a@example.test")],
                cc: Vec::new(),
                bcc: Vec::new(),
                date: day * DAY,
                is_unread: false,
                is_starred: false,
                is_answered: false,
                is_draft: false,
                is_sent: false,
                is_trash: false,
                is_spam: false,
                in_inbox: true,
                html_body: String::new(),
                text_body: format!("the plan, day {day}"),
                list_unsubscribe: None,
                list_unsubscribe_post: None,
                labels: Vec::new(),
                attachments: files
                    .iter()
                    .enumerate()
                    .map(|(n, (name, inline))| AttachmentInfo {
                        id: format!("{id}:{n}"),
                        message_id: id.into(),
                        filename: (*name).into(),
                        mime_type: "application/pdf".into(),
                        size: 7,
                        is_inline: *inline,
                        content_id: None,
                        local_path: None,
                        preview_data_url: None,
                    })
                    .collect(),
                local_state: None,
            };
            change(&mut letter);
            self.db.upsert_message(letter).unwrap()
        }

        fn found(&self, req: FindRequest) -> Vec<String> {
            self.db.find_messages(&req).unwrap().into_iter().map(|item| item.message_id).collect()
        }

        fn files(&self, query: &str, account: Option<&str>, limit: Option<i64>) -> Vec<String> {
            self.db.find_attachments(query, account, limit).unwrap().into_iter().map(|file| file.id).collect()
        }
    }

    fn plan() -> FindRequest {
        FindRequest { query: "plan".into(), ..Default::default() }
    }

    #[test]
    fn the_newest_match_comes_first_and_filters_come_before_the_limit() {
        let mailbox = Mailbox::new("order");
        for day in 1..=6 {
            mailbox.letter(&format!("m{day}"), day, "Plan", &[], |m| {
                m.is_unread = day == 1;
                m.is_starred = day == 2;
                if day == 3 {
                    m.account_id = "b".into();
                    m.folder_id = "b:inbox".into();
                }
            });
        }
        mailbox.letter("file", 4, "Plan", &[("plan.pdf", false)], |_| {});
        mailbox.letter("other", 9, "Lunch", &[], |m| m.text_body = "noodles".into());

        assert_eq!(mailbox.found(FindRequest { limit: Some(3), ..plan() }), ["m6", "m5", "file"]);
        assert_eq!(mailbox.found(FindRequest { limit: Some(1), only_unread: true, ..plan() }), ["m1"]);
        assert_eq!(mailbox.found(FindRequest { limit: Some(1), only_starred: true, ..plan() }), ["m2"]);
        assert_eq!(mailbox.found(FindRequest { limit: Some(1), has_attachment: true, ..plan() }), ["file"]);
        assert_eq!(mailbox.found(FindRequest { limit: Some(1), account_id: Some("b".into()), ..plan() }), ["m3"]);
        assert_eq!(mailbox.found(FindRequest { since: Some(5 * DAY), ..plan() }), ["m6", "m5"]);
        // The match is marked as in the desktop's search.
        let first = mailbox.db.find_messages(&plan()).unwrap().remove(0);
        assert_eq!(first.highlighted_snippet, "the \u{1}plan\u{2}, day 6");
    }

    #[test]
    fn filters_alone_list_the_latest_mail_and_nothing_at_all_finds_nothing() {
        let mailbox = Mailbox::new("filters");
        for (id, day) in [("old", 1), ("new", 2)] {
            mailbox.letter(id, day, "Plan", &[], |m| m.is_starred = true);
        }
        mailbox.letter("gone", 3, "Plan", &[], |m| (m.is_starred, m.is_trash, m.in_inbox) = (true, true, false));
        assert_eq!(mailbox.found(FindRequest { only_starred: true, ..Default::default() }), ["new", "old"]);
        assert_eq!(mailbox.db.find_messages(&FindRequest { only_starred: true, ..Default::default() }).unwrap()[0].highlighted_snippet, "snippet of new");
        assert!(mailbox.found(FindRequest::default()).is_empty());
    }

    #[test]
    fn a_file_is_found_by_every_word_of_its_name() {
        let mailbox = Mailbox::new("files");
        let thread = mailbox.letter("old", 1, "Files", &[("Review plan_v3.pdf", false), ("logo.png", true)], |_| {});
        mailbox.letter("new", 2, "Files", &[("review 100%.pdf", false)], |m| (m.is_spam, m.in_inbox) = (true, false));
        mailbox.letter("gone", 3, "Files", &[("review.pdf", false)], |m| (m.is_trash, m.in_inbox) = (true, false));

        assert_eq!(mailbox.files("REVIEW", None, None), ["new:0", "old:0"]);
        assert_eq!(mailbox.files("plan review", None, None), ["old:0"]);
        // The characters LIKE gives a meaning stand for themselves.
        assert_eq!(mailbox.files("100%", None, None), ["new:0"]);
        assert_eq!(mailbox.files("n_v", None, None), ["old:0"]);
        assert!(mailbox.files("w_p", None, None).is_empty());
        assert!(mailbox.files("logo", None, None).is_empty());
        assert!(mailbox.files("  ", None, None).is_empty());
        assert!(mailbox.files("review", Some("b"), None).is_empty());
        assert_eq!(mailbox.files("review", Some("a"), Some(1)), ["new:0"]);
        let file = mailbox.db.find_attachments("plan", None, None).unwrap().remove(0);
        assert_eq!((file.thread_id, file.message_id.as_str(), file.size, file.is_spam), (thread.clone(), "old", 7, false));
        assert_eq!(mailbox.db.conversation_of("old").unwrap(), Some(thread));
        assert_eq!(mailbox.db.conversation_of("nothing").unwrap(), None);
    }

    #[test]
    fn the_outbox_knows_what_waits_and_what_came_back() {
        let mailbox = Mailbox::new("outbox");
        for (n, state) in ["draft", "queued", "sending", "uncertain", "failed"].iter().enumerate() {
            let id = format!("d{n}");
            mailbox.letter(&id, n as i64, "Draft", &[], |m| (m.is_draft, m.in_inbox) = (true, false));
            mailbox
                .db
                .with_writer(|conn| {
                    let error = (*state == "failed").then_some("550 no such user");
                    conn.execute("INSERT INTO draft_payloads (message_id, request, state, error) VALUES (?1, '{}', ?2, ?3)", params![id, state, error])
                        .map_err(|e| e.to_string())
                })
                .unwrap();
        }
        assert_eq!(mailbox.db.outbox_count().unwrap(), 2);
        let delivery = |n: i64, state: &str, detail: Option<&str>| Delivery {
            id: format!("d{n}"),
            state: state.into(),
            detail: detail.map(Into::into),
            date: n * DAY,
        };
        let all = [delivery(4, "failed", Some("550 no such user")), delivery(3, "uncertain", None), delivery(2, "sending", None), delivery(1, "queued", None)];
        assert_eq!(mailbox.db.deliveries().unwrap(), all);
    }

    #[test]
    fn a_change_that_waits_for_the_user_is_not_about_to_leave() {
        let mailbox = Mailbox::new("leaving");
        for (n, (account, state)) in [("a", "pending"), ("a", "failed"), ("a", "review"), ("a", "settled"), ("b", "pending")].iter().enumerate() {
            mailbox
                .db
                .with_writer(|conn| {
                    conn.execute(
                        "INSERT INTO pending_ops (op_id, account_id, queue, kind, slot_key, payload_json, seq, state, created_at, updated_at)
                         VALUES (?1, ?2, 'mutation', 'action', ?1, '{}', ?3, ?4, 0, 0)",
                        params![format!("op{n}"), account, n as i64, state],
                    )
                    .map_err(|e| e.to_string())
                })
                .unwrap();
        }
        assert_eq!(mailbox.db.count_leaving_changes().unwrap(), 3);
        // Nothing leaves a mailbox that needs a new password.
        mailbox.db.with_writer(|conn| conn.execute("UPDATE accounts SET needs_reauth = 1 WHERE id = 'b'", []).map_err(|e| e.to_string())).unwrap();
        assert_eq!(mailbox.db.count_leaving_changes().unwrap(), 2);
    }

    /// With paths as iOS writes them, the only ones [`Database::follow_moved_files`] is for.
    #[cfg(unix)]
    #[test]
    fn attachments_are_found_after_the_folder_moved() {
        let mailbox = Mailbox::new("moved");
        let real = mailbox.dir.canonicalize().unwrap();
        let elsewhere = "/private/var/mobile/Containers/Data/Application/0A1B/Library/Application Support/Waft";
        let place = |id: &str, path: String| {
            mailbox.letter(id, 1, "Files", &[("plan.pdf", false)], |m| m.attachments[0].local_path = Some(path));
        };
        place("old", format!("{elsewhere}/attachments/key/a%_b/attachments (1).pdf"));
        place("here", format!("{}/attachments/key/here.pdf", mailbox.dir.display()));
        place("resolved", format!("{}/attachments/key/resolved.pdf", real.display()));
        std::fs::create_dir_all(mailbox.dir.join("attachments")).unwrap();

        let follow = || mailbox.db.follow_moved_files(&mailbox.dir.join("attachments")).unwrap();
        assert_eq!(follow(), 1);
        assert_eq!(follow(), 0);
        let mut paths = mailbox.db.referenced_attachment_paths("a").unwrap();
        paths.sort();
        let mut expected = vec![
            format!("{}/attachments/key/a%_b/attachments (1).pdf", mailbox.dir.display()),
            format!("{}/attachments/key/here.pdf", mailbox.dir.display()),
            format!("{}/attachments/key/resolved.pdf", real.display()),
        ];
        expected.sort();
        assert_eq!(paths, expected);
    }

    /// A chat service on this computer that finds one to-do in every letter; its address, and
    /// how many letters each question was about.
    fn chat_service() -> (String, Arc<Mutex<Vec<usize>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let questions = Arc::new(Mutex::new(Vec::new()));
        let asked = questions.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).unwrap();
                    let line = line.trim().to_ascii_lowercase();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let question: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let input = question["messages"][1]["content"].as_str().unwrap();
                let input: serde_json::Value = serde_json::from_str(input).unwrap();
                let sources = input["sources"].as_array().unwrap();
                asked.lock().unwrap().push(sources.len());
                let found = sources.iter().map(|source| {
                    let title = format!("Answer {}", source["subject"].as_str().unwrap());
                    json!({ "index": source["index"], "items": [{ "title": title, "dueOn": null }] })
                });
                let content = json!({ "sources": found.collect::<Vec<_>>() }).to_string();
                let answer = json!({ "choices": [{ "message": { "content": content } }] }).to_string();
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close";
                write!(stream.get_mut(), "{head}\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).unwrap();
            }
        });
        (url, questions)
    }

    #[test]
    fn recent_mail_is_looked_through_once_opened_or_not() {
        let mailbox = Mailbox::new("todos");
        let today = chrono::Utc::now().timestamp_millis() / DAY;
        for n in 0..30 {
            mailbox.letter(&format!("m{n:02}"), today, &format!("Letter {n:02}"), &[], |m| {
                m.date = chrono::Utc::now().timestamp_millis() - 60_000 * (n + 1);
                m.is_unread = n % 2 == 0;
                if n == 3 {
                    (m.account_id, m.folder_id) = ("b".into(), "b:inbox".into());
                }
            });
        }
        mailbox.letter("old", today - 9, "Letter", &[], |m| m.is_unread = true);
        mailbox.letter("archived", today, "Letter", &[], |m| m.in_inbox = false);
        // Of unread mail it takes what the automatic scan takes, in the same batches.
        let ids = |sources: Vec<TodoSource>| sources.into_iter().map(|source| source.id).collect::<Vec<_>>();
        let since = (today - 3) * DAY;
        let recent = ids(mailbox.db.recent_todo_sources(None, since).unwrap());
        assert_eq!(recent.len(), 12);
        let unread: Vec<_> = recent.iter().filter(|id| id[1..].parse::<i64>().unwrap() % 2 == 0).cloned().collect();
        assert_eq!(ids(mailbox.db.todo_sources(None, None, since).unwrap())[..unread.len()], unread);
        assert_eq!(mailbox.db.todo_sources(None, None, since).unwrap().len(), 12);
        assert_eq!(ids(mailbox.db.recent_todo_sources(Some("b"), since).unwrap()), ["m03"]);

        let batches = AtomicUsize::new(0);
        let scan = |account: Option<&str>| {
            let on_added = || {
                batches.fetch_add(1, Ordering::Relaxed);
            };
            // Not `scan_recent`, whose lock the app's own test of the automatic scan needs meanwhile.
            let done = tauri::async_runtime::block_on(crate::todos::scan_batches(&mailbox.db, account, on_added))?;
            Ok::<_, String>((done.scanned, done.added))
        };
        assert_eq!(scan(None), Err("请先在设置 → AI 助手中启用并配置 API Key".into()));
        let (url, questions) = chat_service();
        let config = crate::models::AiConfig { enabled: true, base_url: url, model: "sample".into(), ..Default::default() };
        mailbox.db.save_ai_config(&config).unwrap();
        assert_eq!(scan(Some("b")), Ok((1, 1)));
        assert_eq!(scan(None), Ok((29, 29)));
        assert_eq!(*questions.lock().unwrap(), [1, 12, 12, 5]);
        assert_eq!(batches.load(Ordering::Relaxed), 4);
        // What was looked through stays so, also when its to-do is gone.
        let todos = serde_json::to_value(mailbox.db.list_mail_todos(Some("b"), None).unwrap()).unwrap();
        assert_eq!(todos[0]["title"], "Answer Letter 03");
        mailbox.db.update_mail_todo(todos[0]["id"].as_str().unwrap(), None).unwrap();
        assert_eq!(scan(None), Ok((0, 0)));
        assert_eq!(questions.lock().unwrap().len(), 4);
    }
}
