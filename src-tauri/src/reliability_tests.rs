use crate::{
    commands::persist_draft,
    db::{Database, UpsertMessageInput},
    mail::{files, gmail, graph, smtp},
    models::*,
};
use crate::net_proxy::Via;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn account(db: &Database) -> String {
    db.seed_demo_if_empty().unwrap();
    let mut a = db.list_accounts().unwrap().remove(0);
    a.id = "test-account".into();
    a.email = "sender@example.invalid".into();
    a.provider = ProviderKind::CustomImap;
    db.insert_account(&a).unwrap();
    db.ensure_default_folders(&a.id).unwrap();
    a.id
}

#[test]
fn graph_folder_rename_updates_cached_child_paths_without_changing_folder_ids() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let add = |remote: &str, path: &[&str]| {
        let path: Vec<_> = path.iter().map(|name| name.to_string()).collect();
        db.upsert_catalog_folder(&account, path.last().unwrap(), remote, "label", None, 10, Some(false), Some(&path)).unwrap()
    };
    let parent = add("graph-parent", &["Projects"]);
    let child = add("graph-child", &["Projects", "Nested"]);
    let unrelated = add("graph-other", &["Work", "Projects"]);
    db.update_catalog_label(&account, "graph-parent", Some("Reports")).unwrap();
    let rows = db.list_folders(Some(&account)).unwrap();
    let path = |id: &str| rows.iter().find(|row| row.id == id).unwrap().path_segments.as_ref().unwrap();
    assert_eq!(path(&parent), &["Reports"]);
    assert_eq!(path(&child), &["Reports", "Nested"]);
    assert_eq!(path(&unrelated), &["Work", "Projects"]);
}

fn req(id: &str) -> ComposeRequest {
    ComposeRequest {
        account_id: id.into(),
        to: vec!["to@example.invalid".into()],
        cc: vec!["cc@example.invalid".into()],
        bcc: vec!["private@example.invalid".into()],
        subject: "report".into(),
        html_body: "<p>contents</p>".into(),
        text_body: "contents".into(),
        draft_id: Some("draft:fixture".into()),
        thread_id: None,
        in_reply_to: None,
        references: None,
        attachments: vec![ComposeAttachment {
            filename: "notes.txt".into(),
            mime_type: "text/plain".into(),
            data_base64: "aGVsbG8=".into(),
            staged_id: None,
            size: None,
        }],
    }
}
fn source(id: &str, folder: &str, epoch: i64, subject: &str) -> UpsertMessageInput {
    let provider = format!("{folder}:{epoch}:7");
    UpsertMessageInput {
        id: format!("{id}:{provider}"),
        account_id: id.into(),
        folder_id: folder.into(),
        remote_uid: Some(7),
        uid_validity: Some(epoch),
        provider_msg_id: Some(provider),
        provider_thread_id: None,
        rfc_message_id: format!("<{subject}@example.invalid>"),
        in_reply_to: String::new(),
        reply_to: Vec::new(),
        references_header: String::new(),
        subject: subject.into(),
        snippet: subject.into(),
        from: Participant {
            name: subject.into(),
            email: format!("{subject}@example.invalid"),
        },
        to: vec![],
        cc: vec![],
        bcc: vec![],
        date: 100,
        is_unread: true,
        is_starred: false,
        is_answered: false,
        is_draft: false,
        is_sent: false,
        is_trash: false,
        is_spam: false,
        in_inbox: true,
        html_body: String::new(),
        text_body: subject.into(),
        list_unsubscribe: None,
        list_unsubscribe_post: None,
        labels: vec![],
        attachments: vec![],
        local_state: None,
    }
}

#[test]
fn search_hits_keep_spam_scope_and_reject_stale_reads() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let mut normal = source(&a, &format!("{a}:inbox"), 1, "regularneedle");
    normal.provider_thread_id = Some("shared".into());
    let mut spam = source(&a, &format!("{a}:spam"), 1, "spamneedle");
    spam.provider_thread_id = normal.provider_thread_id.clone();
    spam.is_spam = true;
    spam.in_inbox = false;
    let thread = db.upsert_message(normal.clone()).unwrap();
    assert_eq!(db.upsert_message(spam.clone()).unwrap(), thread);
    let results = db.search_messages(&SearchRequest {
        query: spam.subject, account_id: Some(a), only_unread: true, has_attachment: false, limit: None,
    }).unwrap();
    assert_eq!(results.len(), 1);
    assert!(results[0].is_spam);
    assert_eq!(results[0].message_id, spam.id);
    let read = ThreadMutationRequest {
        thread_ids: vec![thread.clone()], action: "read".into(), target_folder_id: None, snooze_until: None,
    };
    assert!(db.mutate_thread_scope_checked(&read, Some(false), Some(&spam.id)).is_err());
    assert!(db.mutate_thread_scope_checked(&read, Some(true), Some("gone")).is_err());
    db.mutate_thread_scope_checked(&read, Some(true), Some(&spam.id)).unwrap();
    assert!(db.get_thread_view(&thread, false).unwrap().unwrap().messages[0].is_unread);
    assert!(!db.get_thread_view(&thread, true).unwrap().unwrap().messages[0].is_unread);
}

#[test]
fn failed_account_removal_keeps_originals_and_committed_cleanup_resumes_after_restart() {
    let dir = scratch();
    let path = dir.join("mail.sqlite");
    let root = dir.join("attachments");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let original = files::write_cached_blob(&root, &a, "only.txt", b"original").unwrap();
    let mut input = source(&a, &format!("{a}:inbox"), 1, "onlycopy");
    input.attachments = req(&a).attachment_info(&input.id);
    input.attachments[0].local_path = Some(original.to_string_lossy().into_owned());
    db.upsert_message(input).unwrap();
    assert!(db.delete_account_checked(&a, || Err("vault busy".into())).is_err());
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("CREATE TRIGGER stop_delete BEFORE DELETE ON accounts BEGIN SELECT RAISE(ABORT, 'busy'); END;").unwrap();
    assert!(db.delete_account_checked(&a, || panic!("vault must stay intact")).is_err());
    raw.execute_batch("DROP TRIGGER stop_delete").unwrap();
    drop(raw);
    assert!(db.get_account(&a).unwrap().is_some());
    assert_eq!(db.cached_files(&a).unwrap().len(), 1);
    assert!(db.pending_cache_removals().unwrap().is_empty());
    assert_eq!(std::fs::read(&original).unwrap(), b"original");
    db.delete_account(&a).unwrap();
    drop(db);
    let db = Database::open(&path).unwrap();
    assert_eq!(db.pending_cache_removals().unwrap(), [a.clone()]);
    assert!(original.exists());
    crate::mail::cache::cleanup_removed_account(&db, &root, &a).unwrap();
    assert!(!original.exists());
    assert!(db.pending_cache_removals().unwrap().is_empty());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn preview_migration_preserves_replacements_corrupt_blobs_and_malformed_parts() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let root = scratch();
    let mut input = source(&a, &format!("{a}:inbox"), 1, "preview");
    let prefix = format!("{}:part:", input.id);
    let preview = "data:text/plain;base64,aGVsbG8=";
    let corrupt = files::write_cached_blob(&root, &a, "bad.txt", b"other").unwrap();
    for i in 0..68 {
        let mut part = req(&a).attachment_info(&input.id).remove(0);
        part.id = format!("{prefix}{i:02}");
        part.preview_data_url = Some(if i < 65 { "malformed" } else { preview }.into());
        if i == 65 { part.local_path = Some(corrupt.to_string_lossy().into_owned()); }
        input.attachments.push(part);
    }
    db.upsert_message(input.clone()).unwrap();
    let old = db.legacy_preview_batch(&a, "", 1).unwrap().remove(0);
    input.attachments[0].preview_data_url = Some("changed".into());
    db.upsert_message(input).unwrap();
    assert_eq!(db.complete_preview_migration(&[(old, "stale".into())]).unwrap(), 0);
    crate::mail::cache::migrate_all_previews_and_compact(&db, &root).await.unwrap();
    let part = |i| db.get_attachment_for_open(&format!("{prefix}{i:02}")).unwrap().unwrap().0;
    assert_eq!(part(0).preview_data_url.as_deref(), Some("changed"));
    assert_eq!(part(64).preview_data_url.as_deref(), Some("malformed"));
    assert_eq!(part(65).preview_data_url.as_deref(), Some(preview));
    assert!(part(67).preview_data_url.is_none());
    assert_eq!(std::fs::read(part(67).local_path.unwrap()).unwrap(), b"hello");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn thread_cursor_preserves_order_and_filters_across_equal_dates() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let folder = db.upsert_folder(&account, "Project", "Project", "label", None, 10).unwrap();
    for uid in 1..=16 {
        let mut mail = source(&account, &folder, 1, &format!("cursor-{uid}"));
        mail.id = format!("{account}:cursor:{uid}");
        mail.remote_uid = Some(uid);
        mail.provider_msg_id = Some(format!("cursor-{uid}"));
        mail.date = if uid <= 8 { 100 } else { 200 };
        mail.is_spam = uid % 2 == 0;
        mail.in_inbox = !mail.is_spam;
        mail.is_unread = uid % 3 != 0;
        if uid % 4 != 0 {
            mail.attachments.push(AttachmentInfo {
                id: format!("{}:attachment", mail.id),
                message_id: mail.id.clone(),
                filename: "notes.txt".into(),
                mime_type: "text/plain".into(),
                size: 5,
                is_inline: false,
                content_id: None,
                local_path: None,
                preview_data_url: None,
            });
        }
        if uid == 2 || uid == 11 {
            mail.provider_thread_id = Some("mixed-spam-and-inbox".into());
        }
        db.upsert_message(mail).unwrap();
    }

    for (scope, role, folder_id, unread, attachments) in [
        (None, "inbox", None, false, false),
        (Some(account.as_str()), "inbox", None, true, true),
        (Some(account.as_str()), "label", Some(folder.as_str()), false, false),
        (Some(account.as_str()), "spam", None, false, false),
        (Some(account.as_str()), "spam", None, true, true),
    ] {
        let full = db.list_threads(scope, role, folder_id, unread, attachments, 100, None).unwrap();
        assert!(full.len() > 2, "{role}");
        let expected: Vec<_> = full.iter().map(|t| (t.last_date, t.id.clone())).collect();
        assert!(expected.windows(2).all(|pair| pair[0] > pair[1]));
        let mut actual = Vec::new();
        let mut cursor = None;
        for _ in 0..=full.len() {
            let page = db.list_threads(scope, role, folder_id, unread, attachments, 2, cursor.as_ref()).unwrap();
            let Some(tail) = page.last() else { break };
            cursor = Some(ThreadCursor { last_date: tail.last_date, id: tail.id.clone() });
            actual.extend(page.into_iter().map(|t| (t.last_date, t.id)));
        }
        assert_eq!(actual, expected, "{role}, unread={unread}, attachments={attachments}");
    }
}

#[test]
fn sent_rows_follow_the_last_outgoing_message_and_keep_the_conversation() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let sent = db.upsert_folder(&account, "Sent", "Sent", "sent", None, 2).unwrap();
    let inbox = db.upsert_folder(&account, "Inbox", "INBOX", "inbox", None, 1).unwrap();
    let mut first = source(&account, &sent, 1, "outgoing-first");
    first.is_sent = true;
    first.is_unread = false;
    first.in_inbox = false;
    let first_id = db.upsert_message(first.clone()).unwrap();
    let mut second = source(&account, &sent, 1, "outgoing-second");
    second.remote_uid = Some(8);
    second.id.push_str("-second");
    second.is_sent = true;
    second.is_unread = false;
    second.date = 200;
    second.in_inbox = false;
    let second_id = db.upsert_message(second).unwrap();
    let mut reply = source(&account, &inbox, 1, "incoming-reply");
    reply.in_reply_to = first.rfc_message_id;
    reply.date = 300;
    assert_eq!(db.upsert_message(reply).unwrap(), first_id);

    let list = |before| db.list_threads(Some(&account), "sent", None, false, false, 1, before).unwrap();
    let page = list(None);
    assert_eq!(page[0].id, second_id);
    let cursor = ThreadCursor { last_date: page[0].last_date, id: page[0].id.clone() };
    let next = list(Some(&cursor));
    assert_eq!((next[0].id.as_str(), next[0].snippet.as_str(), next[0].last_date),
        (first_id.as_str(), "outgoing-first", 100));
    let unread = db.list_threads(Some(&account), "sent", None, true, false, 10, None).unwrap();
    assert_eq!(unread.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [first_id.as_str()]);
    assert!(unread[0].is_unread);
    assert_eq!(db.get_thread_detail(&first_id).unwrap().unwrap().messages.len(), 2);
    let messages = db.get_thread_view(&first_id, false).unwrap().unwrap().messages;
    assert!(messages[0].is_sent);
    assert!(!messages[1].is_sent);
}

#[test]
fn gmail_imap_copies_share_a_display_row_without_losing_folder_uids() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let inbox = db.upsert_folder(&account, "Inbox", "INBOX", "inbox", None, 1).unwrap();
    let archive = db.upsert_folder(&account, "All Mail", "[Gmail]/All Mail", "archive", None, 2).unwrap();
    let mut copy = source(&account, &archive, 1, "project-mail");
    copy.provider_msg_id = Some("gmail-imap:18446744073709551615".into());
    copy.in_inbox = false;
    let thread = db.upsert_message(copy.clone()).unwrap();
    let mut primary = source(&account, &inbox, 1, "project-mail");
    primary.provider_msg_id = copy.provider_msg_id;
    assert_eq!(db.upsert_message(primary.clone()).unwrap(), thread);

    let result = db.get_thread_view(&thread, false).unwrap().unwrap();
    assert_eq!(result.summary.message_count, 1);
    assert_eq!(result.messages.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), [primary.id.as_str()]);
    assert!(db.imap_flags(&inbox, 1).unwrap().contains_key(&7));
    assert!(db.imap_flags(&archive, 1).unwrap().contains_key(&7));
    let results = db.search_messages(&SearchRequest {
        query: "project-mail".into(), account_id: Some(account),
        only_unread: false, has_attachment: false, limit: Some(10),
    }).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].message_id, primary.id);
}

#[test]
fn automatic_decisions_start_after_initial_sync_and_also_respect_the_enable_time() {
    let dir = scratch();
    let path = dir.join("decisions.sqlite");
    let db = Database::open(&path).unwrap();
    let account = crate::perf_tests::add_account(&db, "decisions");
    let folder = db.upsert_folder(&account, "Inbox", "INBOX", "inbox", None, 1).unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    let raw = rusqlite::Connection::open(&path).unwrap();
    let enable_time = now - 2000;
    let baseline = now - 1000;
    for (uid, subject, date) in [(1, "old", now - 3000), (2, "initial", now - 1500), (3, "new", now - 500)] {
        let mut mail = source(&account, &folder, 1, subject);
        mail.id.push_str(subject);
        mail.remote_uid = Some(uid);
        mail.date = date;
        db.upsert_message(mail).unwrap();
    }
    assert_eq!(db.triage_candidates(10, None).unwrap().len(), 3);
    assert!(db.triage_candidates(10, Some(enable_time)).unwrap().is_empty());
    raw.execute("UPDATE accounts SET decision_baseline_at=?1 WHERE id=?2", rusqlite::params![baseline, account]).unwrap();
    let automatic = db.triage_candidates(10, Some(enable_time)).unwrap();
    assert_eq!(automatic.iter().map(|mail| mail.subject.as_str()).collect::<Vec<_>>(), ["new"]);
    assert!(db.triage_candidates(10, Some(now)).unwrap().is_empty());
    drop((db, raw));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_version_seven_mailbox_keeps_older_sent_rows_and_forwarded_attachments() {
    let dir = scratch();
    let path = dir.join("sent-upgrade.sqlite");
    let db = Database::open(&path).unwrap();
    let account = account(&db);
    let sent = db.upsert_folder(&account, "Sent", "Sent", "sent", None, 2).unwrap();
    let mut message = source(&account, &sent, 1, "sent-archive");
    message.is_sent = true;
    message.in_inbox = false;
    message.attachments.push(AttachmentInfo {
        id: "unnamed-eml".into(), message_id: message.id.clone(), filename: "attachment.bin".into(),
        mime_type: "message/rfc822".into(), size: 50, is_inline: false, content_id: None,
        local_path: None, preview_data_url: None,
    });
    let thread = db.upsert_message(message).unwrap();
    drop(db);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(
        "DROP INDEX idx_threads_sent_account;
         DROP INDEX idx_threads_sent_date;
         ALTER TABLE threads DROP COLUMN last_sent_date;
         ALTER TABLE threads DROP COLUMN last_sent_message_id;
         ALTER TABLE accounts DROP COLUMN decision_baseline_at;
         PRAGMA user_version=7;
         CREATE TRIGGER interrupt_sent_upgrade BEFORE UPDATE OF is_sent ON threads
         BEGIN SELECT RAISE(ABORT, 'interrupted sent upgrade'); END;",
    ).unwrap();
    assert!(Database::open(&path).is_err());
    assert_eq!(
        raw.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0)).unwrap(),
        7,
    );
    let added_columns: i64 = raw.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('threads')
         WHERE name IN ('last_sent_message_id','last_sent_date')",
        [],
        |row| row.get(0),
    ).unwrap();
    assert_eq!(added_columns, 0);
    raw.execute_batch("DROP TRIGGER interrupt_sent_upgrade;").unwrap();
    drop(raw);
    let db = Database::open(&path).unwrap();
    let rows = db.list_threads(Some(&account), "sent", None, false, false, 10, None).unwrap();
    assert_eq!(rows[0].id, thread);
    assert_eq!(rows[0].subject, "sent-archive");
    let detail = db.get_thread_detail(&thread).unwrap().unwrap();
    assert_eq!(detail.messages[0].text_body, "sent-archive");
    assert_eq!(db.get_attachment_for_open("unnamed-eml").unwrap().unwrap().0.filename, "message.eml");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn upgrading_folders_preserves_mail_and_hidden_labels_survive_restart() {
    let dir = scratch();
    let path = dir.join("folder-upgrade.sqlite");
    let db = Database::open(&path).unwrap();
    let account = account(&db);
    let system = db.upsert_folder(&account, "重要", "[Gmail]/Important", "label", None, 10).unwrap();
    let label = db.upsert_folder(&account, "Old", "Old", "label", None, 10).unwrap();
    let message = source(&account, &label, 7, "cached-message");
    let message_id = message.id.clone();
    db.upsert_message(message).unwrap();
    drop(db);

    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(
        "ALTER TABLE folders DROP COLUMN is_system;
         ALTER TABLE folders DROP COLUMN is_hidden;
         ALTER TABLE folders DROP COLUMN is_present;
         UPDATE accounts SET provider='gmail' WHERE id='test-account';
         PRAGMA user_version=8;
         CREATE TRIGGER interrupt_folder_upgrade BEFORE UPDATE ON folders
         BEGIN SELECT RAISE(ABORT, 'interrupted folder upgrade'); END;",
    ).unwrap();
    assert!(Database::open(&path).is_err());
    let version = raw.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(version, 8);
    raw.execute("DROP TRIGGER interrupt_folder_upgrade", []).unwrap();
    drop(raw);

    let db = Database::open(&path).unwrap();
    assert!(db.label_target(&system).unwrap().is_system);
    assert!(db.set_folder_hidden(&label, true).is_err());
    db.set_folder_hidden(&system, true).unwrap();
    db.reconcile_imap_folders(&account, &["INBOX", "[Gmail]/Important"]).unwrap();
    drop(db);

    let db = Database::open(&path).unwrap();
    let labels = db.list_folders(Some(&account)).unwrap();
    assert!(labels.iter().any(|folder| folder.id == system && folder.is_hidden));
    assert!(!labels.iter().any(|folder| folder.id == label));
    assert!(db.remote_folder(&account, &label).unwrap().is_none());
    assert!(db.get_message_for_security(&message_id).unwrap().is_some());
    assert_eq!(db.upsert_folder(&account, "Old", "Old", "label", None, 10).unwrap(), label);
    assert_eq!(db.remote_folder(&account, &label).unwrap().as_deref(), Some("Old"));
    db.set_folder_hidden(&system, false).unwrap();
    assert!(db.list_folders(Some(&account)).unwrap().iter().any(|folder| folder.id == system && !folder.is_hidden));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn renamed_imap_folder_keeps_the_mail_and_queued_flag_change() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let folder = db.upsert_folder(&account, "Old", "Projects/Old", "label", None, 10).unwrap();
    let mail = source(&account, &folder, 17, "queued");
    let mail_id = mail.id.clone();
    let thread = db.upsert_message(mail).unwrap();
    let op = db.mutate_threads(&ThreadMutationRequest {
        thread_ids: vec![thread], action: "read".into(), target_folder_id: None, snooze_until: None,
    }).unwrap().remove(0);
    db.rename_imap_folders(&account, &[(
        "Projects/Old".into(), "Projects/New".into(), "New".into(), vec!["Projects".into(), "New".into()],
    )]).unwrap();
    assert_eq!(db.imap_location(&mail_id).unwrap(), ("Projects/New".into(), 17, 7));
    let queued = db.list_due_pending_ops(&account).unwrap().remove(0);
    assert_eq!(queued.op_id, op.op_id);
    let payload: crate::db::MutationOpPayload = serde_json::from_str(&queued.payload_json).unwrap();
    assert_eq!(payload.remote_uids, [("Projects/New".into(), 7)]);
    assert_eq!(payload.uid_validities, [("Projects/New".into(), 17)].into());
}

#[test]
fn sync_changes_are_drained_once_and_include_folder_and_uid_removals() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let tracked = db.track_sync_changes(&account);
    let other = db.track_sync_changes("demo-waftmail");
    let folder = tracked.upsert_folder(&account, "Project", "Project", "label", None, 10).unwrap();
    let created = tracked.take_sync_changes().unwrap();
    assert!(created.folders_changed);
    assert!(created.thread_ids.unwrap().is_empty());
    tracked.upsert_folder(&account, "Project", "Project", "label", None, 10).unwrap();
    assert!(tracked.take_sync_changes().is_none());

    let mail = source(&account, &folder, 1, "sync-tracked");
    let thread = tracked.upsert_message(mail.clone()).unwrap();
    tracked.upsert_message(mail).unwrap();
    let batch = tracked.take_sync_changes().unwrap();
    assert_eq!(batch.account_id, account);
    assert_eq!(batch.thread_ids.unwrap().into_iter().collect::<Vec<_>>(), [thread.clone()]);
    assert!(!batch.account_changed && !batch.folders_changed);
    assert!(tracked.take_sync_changes().is_none());
    assert!(other.take_sync_changes().is_none());

    tracked.mark_account_synced(&account).unwrap();
    let checkpoint = tracked.take_sync_changes().unwrap();
    assert!(checkpoint.account_changed && !checkpoint.folders_changed);
    assert!(checkpoint.thread_ids.unwrap().is_empty());

    tracked.finish_imap_folder(&folder, 2, 1, &[], &[], &[]).unwrap();
    assert_eq!(tracked.take_sync_changes().unwrap().thread_ids.unwrap().into_iter().collect::<Vec<_>>(), [thread]);
    tracked.reconcile_provider_folders(&account, &[], ProviderKind::Gmail).unwrap();
    assert!(tracked.take_sync_changes().unwrap().folders_changed);
    assert!(tracked.take_sync_changes().is_none());
}

#[test]
fn moves_only_the_selected_incoming_message_to_spam() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let inbox = format!("{account}:inbox");
    let mut first = source(&account, &inbox, 51, "first");
    first.provider_thread_id = Some("same-conversation".into());
    let mut second = first.clone();
    second.id = format!("{account}:scoped-second");
    second.subject = "second".into();
    second.rfc_message_id = "<second@example.invalid>".into();
    second.remote_uid = Some(8);
    second.in_inbox = false;
    second.date += 1;
    let thread = db.upsert_message(first.clone()).unwrap();
    assert_eq!(db.upsert_message(second.clone()).unwrap(), thread);
    let op = db.set_message_spam(&second.id, true).unwrap().unwrap();
    let payload: crate::db::MutationOpPayload = serde_json::from_str(&op.payload_json).unwrap();
    assert_eq!(payload.remote_uids.len(), 1);
    assert_eq!(payload.remote_uids[0].1, 8);
    assert!(db.get_message_for_security(&second.id).unwrap().unwrap().is_spam);
    assert!(!db.get_message_for_security(&first.id).unwrap().unwrap().is_spam);
    let inbox_view = db.get_thread_view(&thread, false).unwrap().unwrap();
    let spam_view = db.get_thread_view(&thread, true).unwrap().unwrap();
    assert_eq!(inbox_view.messages[0].id, first.id);
    assert_eq!(spam_view.messages[0].id, second.id);
    assert_eq!(inbox_view.messages.len(), 1);
    assert_eq!(spam_view.messages.len(), 1);
    assert_eq!(db.list_threads(Some(&account), "inbox", None, false, false, 20, None).unwrap().len(), 1);
    let spam_rows = db.list_threads(Some(&account), "spam", None, false, false, 20, None).unwrap();
    assert_eq!(spam_rows.len(), 1);
    assert_eq!(spam_rows[0].subject, "second");
    assert_eq!(spam_rows[0].message_count, 1);
    assert!(db.list_due_pending_ops(&account).unwrap().is_empty());
    // Provider flags arriving during the undo window don't change the optimistic move.
    db.upsert_message(second.clone()).unwrap();
    assert!(db.get_message_for_security(&second.id).unwrap().unwrap().is_spam);
    let in_spam = db.mutate_thread_scope(&ThreadMutationRequest {
        thread_ids: vec![thread.clone()],
        action: "read".into(),
        target_folder_id: None,
        snooze_until: None,
    }, Some(true)).unwrap();
    let read: crate::db::MutationOpPayload = serde_json::from_str(&in_spam[0].payload_json).unwrap();
    assert_eq!(read.remote_uids.iter().map(|(_, uid)| *uid).collect::<Vec<_>>(), vec![8]);
    assert!(db.get_message_for_security(&first.id).unwrap().unwrap().is_unread);
    assert!(db.undo_message_spam(&second.id).unwrap());
    assert_eq!(db.get_thread_view(&thread, false).unwrap().unwrap().messages.len(), 2);
    assert!(db.set_message_spam(&first.id, true).unwrap().is_some());
    // The archived second message is restored to its original location, not pushed into Inbox.
    assert!(db.list_threads(Some(&account), "inbox", None, false, false, 20, None).unwrap().is_empty());
}

#[test]
fn reading_overview_omits_body_and_versions_only_content_changes() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let mut mail = source(&account, &format!("{account}:inbox"), 51, "overview");
    mail.html_body = "<p>Long email content.</p>".repeat(512);
    mail.text_body = "Long email content.".repeat(512);
    let thread = db.upsert_message(mail.clone()).unwrap();
    let overview = || db.get_thread_view(&thread, false).unwrap().unwrap().messages.remove(0);
    let header = overview();
    assert!(header.html_body.is_empty() && header.text_body.is_empty());
    let version = header.body_version.unwrap();
    assert_eq!(db.get_message_body(&mail.id, version).unwrap().unwrap().html_body, mail.html_body);
    mail.is_unread = false;
    db.upsert_message(mail.clone()).unwrap();
    assert_eq!(overview().body_version, Some(version));
    mail.html_body.push_str("<p>Correction.</p>");
    db.upsert_message(mail.clone()).unwrap();
    let updated = overview().body_version.unwrap();
    assert_ne!(updated, version);
    assert!(db.get_message_body(&mail.id, version).unwrap().is_none());
    assert_eq!(db.get_message_body(&mail.id, updated).unwrap().unwrap().html_body, mail.html_body);
}
pub(crate) fn scratch() -> PathBuf {
    let parent = std::env::var_os("SSD_DEV_TMP_DIR")
        .or_else(|| std::env::var_os("SSD_DEV_RUN_DIR"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = parent.join(format!("waftmail-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).unwrap();
    path
}

#[test]
fn todo_extractions_are_scoped_and_idempotent_and_keep_local_state() {
    use crate::db::todos::ProposedTodo;

    let dir = scratch();
    let path = dir.join("todo.sqlite");
    let db = Database::open(&path).unwrap();
    let account = account(&db);
    let inbox = format!("{account}:inbox");
    let mut recent = source(&account, &inbox, 20, "Review the proposal");
    recent.date = chrono::Utc::now().timestamp_millis();
    recent.provider_msg_id = Some("gmail-imap:200".into());
    recent.html_body = "<p>Please send your review by 2026-12-15.</p>".into();
    recent.text_body.clear();
    db.upsert_message(recent.clone()).unwrap();
    let mut old = source(&account, &inbox, 21, "Old request");
    old.text_body = "Please confirm your attendance.".into();
    db.upsert_message(old.clone()).unwrap();
    let mut spam = source(&account, &inbox, 22, "Spam");
    spam.date = recent.date;
    spam.text_body = "This is a test of exclusion.".into();
    spam.is_spam = true;
    db.upsert_message(spam).unwrap();
    let candidates = db.todo_sources(Some(&account), None, recent.date - 1).unwrap();
    assert_eq!(candidates.iter().map(|row| &row.id).collect::<Vec<_>>(), [&recent.id]);
    assert_eq!(candidates[0].text, "Please send your review by 2026-12-15.");
    assert_eq!(db.todo_sources(Some(&account), Some(&old.id), 0).unwrap().len(), 1);
    assert!(db.todo_sources(Some("other"), Some(&recent.id), 0).unwrap().is_empty());

    let item = ProposedTodo { title: "Send your review".into(), due_on: Some("2026-12-15".into()) };
    assert_eq!(db.save_todo_scans([(recent.id.clone(), vec![item.clone()]), (old.id.clone(), vec![])]).unwrap(), 1);
    assert_eq!(db.save_todo_scans([(recent.id.clone(), vec![item.clone()])]).unwrap(), 0);
    // The automatic pass skips mail it has read; a message picked by hand is read again.
    assert!(db.todo_sources(Some(&account), None, 0).unwrap().iter().all(|row| row.id != old.id));
    assert_eq!(db.todo_sources(Some(&account), Some(&old.id), 0).unwrap().len(), 1);
    // Reading it again adds only what is new, whatever the case of the title.
    let again = ProposedTodo { title: "SEND YOUR REVIEW".into(), due_on: None };
    let extra = ProposedTodo { title: "Book the room".into(), due_on: None };
    assert_eq!(db.save_todo_scans([(recent.id.clone(), vec![again, extra])]).unwrap(), 1);
    let tasks = serde_json::to_value(db.list_mail_todos(Some(&account), Some(&recent.id)).unwrap()).unwrap();
    assert_eq!(tasks.as_array().unwrap().len(), 2);
    let id = tasks[0]["id"].as_str().unwrap();
    assert_eq!(tasks[0]["title"], "Send your review");
    assert_eq!(tasks[0]["messageId"], recent.id);
    assert_eq!(tasks[0]["sourceSubject"], "Review the proposal");
    assert!(db.list_mail_todos(Some("other"), None).unwrap().is_empty());
    db.update_mail_todo(id, Some(true)).unwrap();
    drop(db);

    let db = Database::open(&path).unwrap();
    let kept = serde_json::to_value(db.list_mail_todos(None, None).unwrap()).unwrap();
    // Done to-dos are listed after open ones.
    assert_eq!((kept[1]["id"].as_str(), &kept[1]["completed"]), (Some(id), &Value::Bool(true)));
    db.update_mail_todo(id, None).unwrap();
    assert_eq!(db.list_mail_todos(None, None).unwrap().len(), 1);
    assert!(db.todo_sources(Some(&account), None, 0).unwrap().iter().all(|row| row.id != recent.id));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn todos_can_be_written_by_hand_renamed_and_kept_per_mailbox() {
    let dir = scratch();
    let path = dir.join("own-todo.sqlite");
    let db = Database::open(&path).unwrap();
    let account = account(&db);
    let everywhere = db.add_mail_todo("  Call   the bank ", None, Some("2026-12-20")).unwrap();
    let here = db.add_mail_todo("Renew the domain", Some(&account), Some("not a date")).unwrap();
    assert!(db.add_mail_todo("   ", None, None).is_err());
    assert!(db.add_mail_todo(&"x".repeat(161), None, None).is_err());

    let all = serde_json::to_value(db.list_mail_todos(None, None).unwrap()).unwrap();
    let titles: Vec<&str> = all.as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Call the bank", "Renew the domain"], "dated first, then newest");
    assert_eq!(all[0]["messageId"], Value::Null);
    assert_eq!(all[0]["threadId"], Value::Null);
    assert_eq!(all[0]["sourceSubject"], "");
    assert_eq!(all[0]["dueOn"], "2026-12-20");
    assert_eq!(all[1]["dueOn"], Value::Null);
    // A mailbox shows its own and the ones that belong to every mailbox.
    assert_eq!(db.list_mail_todos(Some(&account), None).unwrap().len(), 2);
    assert_eq!(db.list_mail_todos(Some("other"), None).unwrap().len(), 1);

    db.rename_mail_todo(&here, " Renew   example.invalid ").unwrap();
    assert!(db.rename_mail_todo(&here, "").is_err());
    db.update_mail_todo(&everywhere, Some(true)).unwrap();
    drop(db);

    let db = Database::open(&path).unwrap();
    let all = serde_json::to_value(db.list_mail_todos(None, None).unwrap()).unwrap();
    assert_eq!(all[0]["title"], "Renew example.invalid");
    assert_eq!(all[1]["completed"], true);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn todos_from_the_previous_version_survive_the_upgrade_in_order() {
    use crate::db::todos::ProposedTodo;

    let dir = scratch();
    let path = dir.join("todo-upgrade.sqlite");
    {
        let db = Database::open(&path).unwrap();
        let account = account(&db);
        let mut mail = source(&account, &format!("{account}:inbox"), 40, "Plan");
        mail.text_body = "Please plan the trip.".into();
        db.upsert_message(mail.clone()).unwrap();
        let items = vec![
            ProposedTodo { title: "Plan the trip".into(), due_on: Some("2026-12-24".into()) },
            ProposedTodo { title: "Book hotels".into(), due_on: None },
        ];
        assert_eq!(db.save_todo_scans([(mail.id.clone(), items)]).unwrap(), 2);
        // What version 13 looked like: every to-do belonged to a message.
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch(
            "CREATE TABLE old_todos (
                 id TEXT PRIMARY KEY NOT NULL,
                 message_id TEXT NOT NULL REFERENCES mail_todo_scans(message_id) ON DELETE CASCADE,
                 title TEXT NOT NULL, due_on TEXT, completed INTEGER NOT NULL DEFAULT 0
             );
             INSERT INTO old_todos SELECT id,message_id,title,due_on,1 FROM mail_todos ORDER BY rowid;
             DROP TABLE mail_todos;
             ALTER TABLE old_todos RENAME TO mail_todos;
             PRAGMA user_version=13;",
        )
        .unwrap();
    }
    let db = Database::open(&path).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 14);
    assert_eq!(raw.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    assert!(raw.prepare("PRAGMA foreign_key_check").unwrap().query([]).unwrap().next().unwrap().is_none());
    let all = serde_json::to_value(db.list_mail_todos(None, None).unwrap()).unwrap();
    let titles: Vec<&str> = all.as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Plan the trip", "Book hotels"]);
    assert!(all.as_array().unwrap().iter().all(|t| t["completed"] == true && t["messageId"].is_string()));
    // The upgraded table takes to-dos of both kinds.
    db.add_mail_todo("Pack", None, None).unwrap();
    assert_eq!(db.list_mail_todos(None, None).unwrap().len(), 3);
    drop((db, raw));
    let db = Database::open(&path).unwrap();
    assert_eq!(db.list_mail_todos(None, None).unwrap().len(), 3);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn damaged_database_and_failed_migration_leave_the_original_data_available_for_recovery() {
    let dir = scratch();
    let path = dir.join("waftmail.sqlite");
    let invalid = b"An unreadable local data file";
    std::fs::write(&path, invalid).unwrap();
    let issue = crate::open_startup_database(&path).err().expect("startup must stop");
    assert_eq!(issue.stage, "打开邮件数据库");
    assert_eq!(issue.database_path.as_deref(), path.to_str());
    assert_eq!(std::fs::read(&path).unwrap(), invalid);
    assert!(crate::open_startup_database(&path.join("unavailable.sqlite")).is_err());

    let migration_path = dir.join("migration.sqlite");
    {
        let db = Database::open(&migration_path).unwrap();
        let id = account(&db);
        db.upsert_message(source(&id, &format!("{id}:inbox"), 1, "original")).unwrap();
    }
    let conn = rusqlite::Connection::open(&migration_path).unwrap();
    // Simulate a failed upgrade caused by a mismatched schema.
    conn.execute_batch("PRAGMA user_version=2").unwrap();
    assert!(crate::open_startup_database(&migration_path).is_err());
    assert_eq!(conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap(), 2);
    let original_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM messages WHERE subject=?1",
        ["original"],
        |row| row.get(0),
    ).unwrap();
    assert_eq!(original_count, 1);
}

#[test]
fn imap_folders_epochs_and_failed_upsert_keep_independent_messages() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let sent = format!("{a}:sent");
    let t1 = db.upsert_message(source(&a, &inbox, 51, "alpha")).unwrap();
    let t2 = db.upsert_message(source(&a, &sent, 51, "bravo")).unwrap();
    assert_ne!(t1, t2);
    let mut update = source(&a, &inbox, 51, "alpha");
    update.text_body = "alpha updated".into();
    db.upsert_message(update).unwrap();
    let first = db
        .get_thread_detail(&t1)
        .unwrap()
        .unwrap()
        .messages
        .remove(0);
    let second = db
        .get_thread_detail(&t2)
        .unwrap()
        .unwrap()
        .messages
        .remove(0);
    assert_eq!(
        (first.text_body, first.from.name),
        ("alpha updated".into(), "alpha".into())
    );
    assert_eq!(second.text_body, "bravo");
    let mut broken = source(&a, &inbox, 52, "new-epoch");
    let f = req(&a).attachment_info(&broken.id).remove(0);
    broken.attachments = vec![f.clone(), f];
    assert!(db.upsert_message(broken).is_err());
    assert!(db.imap_flags(&inbox, 52).unwrap().is_empty());
    let newer = db
        .upsert_message(source(&a, &inbox, 52, "replacement"))
        .unwrap();
    db.finish_imap_folder(&inbox, 52, 8, &[], &[(7, (false, true, false, false))], &[])
        .unwrap();
    assert!(db.get_thread_detail(&t1).unwrap().is_none());
    let now = db.get_thread_detail(&newer).unwrap().unwrap();
    assert!(now.summary.is_starred);
    assert!(!now.summary.is_unread);
    assert!(db.get_thread_detail(&t2).unwrap().is_some());
}

#[test]
fn receive_only_survives_reopen_and_allows_drafts_but_never_queues_mail() {
    let dir = scratch();
    let path = dir.join("mail.sqlite");
    let db = Database::open(&path).unwrap();
    let id = account(&db);
    let mut mailbox = db.get_account(&id).unwrap().unwrap();
    assert!(serde_json::to_value(&mailbox.server_config).unwrap().get("receiveOnly").is_none());
    mailbox.server_config.receive_only = true;
    db.insert_account(&mailbox).unwrap();
    drop(db);
    let db = Database::open(&path).unwrap();
    assert!(db.get_account(&id).unwrap().unwrap().server_config.receive_only);
    let draft = persist_draft(&db, req(&id), None).unwrap();
    assert!(persist_draft(&db, req(&id), Some(1)).unwrap_err().contains("仅收信"));
    assert!(db.claim_delivery(2).unwrap().is_none());
    assert!(db.edit_draft(&draft, false).unwrap().is_some());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn draft_sync_coalesces_and_survives_restart_and_late_ack() {
    let dir = scratch();
    let path = dir.join("mail.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let mut q = req(&a);
    let id = persist_draft(&db, q.clone(), None).unwrap();
    q.subject = "second".into();
    persist_draft(&db, q.clone(), None).unwrap();
    assert_eq!(db.sync_pending_count(&a).unwrap(), 1);
    drop(db);
    let db = Database::open(&path).unwrap();
    let first = db.claim_draft(&a, &id).unwrap().unwrap();
    assert_eq!(first.request.as_ref().unwrap().subject, "second");
    q.subject = "third".into();
    persist_draft(&db, q.clone(), None).unwrap();
    let remote = crate::db::DraftRemote::Imap { folder: "DRAFTS".into(), epoch: 1, uid: 10 };
    db.accept_draft(&first, Some(&remote)).unwrap();
    let last = db.claim_draft(&a, &id).unwrap().unwrap();
    assert_eq!(last.previous, Some(remote));
    assert_eq!(last.request.as_ref().unwrap().subject, "third");
    assert_ne!(first.token, last.token);
    let updated = crate::db::DraftRemote::Imap { folder: "DRAFTS".into(), epoch: 1, uid: 11 };
    db.accept_draft(&last, Some(&updated)).unwrap();
    assert_eq!(db.draft_cleanup(&a).unwrap().len(), 1);
    assert_eq!(db.edit_draft(&id, false).unwrap().unwrap().subject, "third");
    persist_draft(&db, q, Some(5)).unwrap();
    db.claim_delivery(10).unwrap().unwrap();
    assert!(db.claim_draft(&a, &id).unwrap().is_none());
    db.finish_delivery(&id, &crate::models::SendResponse {
        outcome: crate::models::SendOutcome::Sent, message_id: None, detail: String::new(),
    }).unwrap();
    let sent = db.claim_draft(&a, &id).unwrap().unwrap();
    assert!(sent.request.is_none());
    assert_eq!(sent.previous, Some(updated));
}

#[test]
fn draft_sync_isolates_account_switch_and_identical_saves() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let b = own_account(&db, "second", ProviderKind::CustomImap, AuthMethod::Password);
    let mut q = req(&a);
    let id = persist_draft(&db, q.clone(), None).unwrap();
    let first = db.claim_draft(&a, &id).unwrap().unwrap();
    let original = crate::db::DraftRemote::Imap { folder: "DRAFTS".into(), epoch: 1, uid: 10 };
    db.accept_draft(&first, Some(&original)).unwrap();
    persist_draft(&db, q.clone(), None).unwrap();
    assert!(db.draft_upload_ids(&a).unwrap().is_empty());
    q.account_id = b.id.clone();
    persist_draft(&db, q.clone(), None).unwrap();
    assert_eq!(db.draft_cleanup(&a).unwrap(), vec![crate::db::OldDraft { remote: original, original: false }]);
    let second = db.claim_draft(&b.id, &id).unwrap().unwrap();
    assert!(second.previous.is_none());
    let updated = crate::db::DraftRemote::Imap { folder: "DRAFTS".into(), epoch: 2, uid: 10 };
    db.accept_draft(&second, Some(&updated)).unwrap();
    assert!(db.draft_cleanup(&b.id).unwrap().is_empty());
    let mut stale = q.clone();
    stale.subject = "older".into();
    assert!(!db.finish_immediate_draft(&stale).unwrap());
    assert!(db.finish_immediate_draft(&q).unwrap());
    let sent = db.claim_draft(&b.id,&id).unwrap().unwrap();
    assert_eq!(sent.previous, Some(updated));
    assert!(sent.request.is_none());
}

#[test]
fn draft_reopen_undo_and_crash_recovery_preserve_addresses_and_attachments() {
    let dir = scratch();
    let path = dir.join("mail.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let mut q = req(&a);
    let id = persist_draft(&db, q.clone(), None).unwrap();
    let msg = db.get_message_for_security(&id).unwrap().unwrap();
    let thread = msg.thread_id.clone();
    q.thread_id = Some(thread.clone());
    q.to = vec!["changed@example.invalid".into()];
    q.subject = "changed".into();
    persist_draft(&db, q.clone(), None).unwrap();
    let detail = db.get_thread_detail(&thread).unwrap().unwrap();
    assert_eq!(detail.messages.len(), 1);
    assert_eq!(detail.messages[0].to[0].email, q.to[0]);
    assert_eq!(detail.messages[0].attachments.len(), 1);
    persist_draft(&db, q.clone(), Some(20)).unwrap();
    assert!(db.claim_delivery(19).unwrap().is_none());
    let cancelled = db.undo_scheduled_delivery(&id, 19).unwrap().unwrap();
    assert_eq!(cancelled.attachments[0].data_base64, "aGVsbG8=");
    assert!(db.claim_delivery(30).unwrap().is_none());
    persist_draft(&db, q, Some(40)).unwrap();
    drop(db);
    let db = Database::open(&path).unwrap();
    db.recover_deliveries().unwrap();
    assert!(db.undo_scheduled_delivery(&id, 40).unwrap().is_none());
    let (_, q) = db.claim_delivery(40).unwrap().unwrap();
    assert!(db.undo_scheduled_delivery(&id, 41).unwrap().is_none());
    assert_eq!(q.bcc, ["private@example.invalid"]);
    assert_eq!(q.to, ["changed@example.invalid"]);
    drop(db);
    let db = Database::open(&path).unwrap();
    db.recover_deliveries().unwrap();
    assert!(db.claim_delivery(90).unwrap().is_none());
    assert!(db.edit_draft(&id, false).is_err());
    let q = db.edit_draft(&id, true).unwrap().unwrap();
    assert_eq!(q.subject, "changed");
    persist_draft(&db, q, Some(90)).unwrap();
    assert!(db.claim_delivery(90).unwrap().is_some());
    db.finish_delivery(
        &id,
        &SendResponse {
            outcome: SendOutcome::Sent,
            detail: "ok".into(),
            message_id: None,
        },
    )
    .unwrap();
    assert!(db.get_thread_detail(&thread).unwrap().is_none());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn new_settings_send_immediately_while_saved_undo_delays_are_retained() {
    let db = Database::open_in_memory().unwrap();
    let mut settings = db.get_settings().unwrap();
    assert_eq!(settings.send_delay_seconds, 0);
    assert!(settings.new_mail_notifications);
    settings.send_delay_seconds = 10;
    settings.new_mail_notifications = false;
    db.save_settings(&settings).unwrap();
    let saved = db.get_settings().unwrap();
    assert_eq!(saved.send_delay_seconds, 10);
    assert!(!saved.new_mail_notifications);
    let mut legacy = serde_json::to_value(saved).unwrap();
    legacy.as_object_mut().unwrap().remove("newMailNotifications");
    let restored: crate::models::AppSettings = serde_json::from_value(legacy).unwrap();
    assert_eq!(restored.send_delay_seconds, 10);
    assert!(restored.new_mail_notifications);
}

#[path = "../../tests/native/notification_inbox.rs"]
mod notification_inbox;

#[tokio::test]
async fn inbox_notification_checkpoint_survives_folder_errors_restarts_and_retries() {
    let directory = scratch();
    let path = directory.join("mail.sqlite");
    let account = crate::perf_tests::add_account(&Database::open(&path).unwrap(), "notification-test");
    for (messages, broken_folder, expected) in [(1, true, 0), (2, true, 1), (2, true, 0), (3, false, 1), (3, false, 0)] {
        let db = Database::open(&path).unwrap();
        let (tracked, result) = notification_inbox::receive(&db, &account, messages, broken_folder, &directory).await;
        assert_eq!(result.is_err(), broken_folder);
        assert_eq!(db.get_account(&account).unwrap().unwrap().last_synced_at.is_some(), !broken_folder);
        assert_eq!(tracked.list_threads(Some(&account), "inbox", None, false, false, 10, None).unwrap().len(), messages);
        assert_eq!(tracked.take_new_inbox_count(), expected);
        assert_eq!(tracked.take_new_inbox_count(), 0);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn incoming_notification_counts_only_new_unread_inbox_mail() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let inbox = format!("{account}:inbox");
    let initial = db.clone().track_inbox_notifications(&account, None);
    initial.upsert_message(source(&account, &inbox, 42, "initial")).unwrap();
    assert_eq!(initial.take_new_inbox_count(), 0);

    // Even if a non-inbox folder later marks the account synced, its first inbox stays silent.
    let pending = db.clone().track_inbox_notifications(&account, Some(60_200));
    pending.upsert_message(source(&account, &inbox, 43, "folder became visible")).unwrap();
    assert_eq!(pending.take_new_inbox_count(), 0);
    // An upgraded mailbox with no inbox-specific cursor uses the legacy one-minute overlap.
    db.clear_sync_cursor(&account, "inbox_notification_round").unwrap();
    let tracked = db.track_sync_changes(&account).track_inbox_notifications(&account, Some(60_200));
    let input = |uid: i64, date: i64, subject: &str| {
        let mut mail = source(&account, &inbox, 42, subject);
        mail.remote_uid = Some(uid);
        mail.id = format!("{account}:notification:{uid}");
        mail.provider_msg_id = Some(format!("fixture:{uid}"));
        mail.date = date;
        mail
    };
    tracked.upsert_message(input(10, 199, "backfill")).unwrap();
    let mut read = input(11, 201, "already-read");
    read.is_unread = false;
    tracked.upsert_message(read).unwrap();
    let mut archived = input(12, 201, "archived");
    archived.in_inbox = false;
    tracked.upsert_message(archived).unwrap();
    let mut junk = input(13, 201, "spam");
    junk.is_spam = true;
    tracked.upsert_message(junk).unwrap();
    let new = input(14, 150, "new");
    tracked.upsert_received_message(new.clone(), Some(201)).unwrap();
    tracked.upsert_received_message(new, Some(201)).unwrap();
    assert!(tracked.take_sync_changes().is_some());
    assert_eq!(tracked.take_new_inbox_count(), 1);
    assert_eq!(tracked.take_new_inbox_count(), 0);
}

/// #93: the notification is about the letter the provider received last, whatever date its
/// sender wrote, and only while it is unread in the inbox.
#[test]
fn a_notification_is_about_the_letter_received_last() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let inbox = format!("{account}:inbox");
    let tracked = db.clone().track_sync_changes(&account).track_inbox_notifications(&account, Some(60_200));
    let letter = |uid: i64, date: i64, subject: &str| {
        let mut mail = source(&account, &inbox, 42, subject);
        mail.remote_uid = Some(uid);
        mail.id = format!("{account}:about:{uid}");
        mail.provider_msg_id = Some(format!("fixture:{uid}"));
        mail.rfc_message_id = format!("<about-{uid}@example.test>");
        mail.from = Participant { name: "Alex".into(), email: "alex@example.test".into() };
        mail.date = date;
        mail
    };
    tracked
        .upsert_received_messages_batch(vec![
            (letter(1, 100, "Received last"), Some(302)),
            (letter(2, 900, "Dated later, received first"), Some(301)),
        ])
        .unwrap();
    let pending = tracked.take_new_inbox();
    assert_eq!(pending.count, 2);
    let about = tracked.new_inbox_letter(&pending).unwrap().unwrap();
    assert_eq!((about.subject.as_str(), about.from.name.as_str()), ("Received last", "Alex"));
    // The sample mailbox is there too, so the notification has to say which one it came to.
    assert!(about.describable && about.several_accounts);
    assert_eq!(about.account_email, "sender@example.invalid");
    assert_eq!(tracked.get_thread_view(&about.thread_id, false).unwrap().unwrap().messages[0].subject, "Received last");
    // Read elsewhere before the notification went out: still opened by a click, not described.
    db.mutate_threads(&ThreadMutationRequest {
        thread_ids: vec![about.thread_id.clone()],
        action: "read".into(),
        target_folder_id: None,
        snooze_until: None,
    })
    .unwrap();
    assert!(!tracked.new_inbox_letter(&pending).unwrap().unwrap().describable);
    assert!(tracked.new_inbox_letter(&tracked.take_new_inbox()).unwrap().is_none());
}

#[test]
fn a_new_sign_in_code_is_left_to_the_notch_and_a_sign_in_link_is_also_announced() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let inbox = format!("{account}:inbox");
    let tracked = db.track_sync_changes(&account).track_inbox_notifications(&account, Some(60_200));
    let letter = |uid: i64, subject: &str, text: &str, html: &str| {
        let mut mail = source(&account, &inbox, 42, subject);
        mail.remote_uid = Some(uid);
        mail.id = format!("{account}:sign-in:{uid}");
        mail.provider_msg_id = Some(format!("fixture:{uid}"));
        mail.from = Participant { name: "Northwind".into(), email: "hello@northwind.example".into() };
        mail.text_body = text.into();
        mail.html_body = html.into();
        mail
    };
    let code = letter(1, "Your Northwind sign-in code", "Your verification code is 482913", "");
    let link = letter(
        2,
        "Sign in to Northwind",
        "",
        r#"<p>Hi,</p><a href="https://northwind.example/auth/verify?token=0123456789abcdef0123">Sign in to Northwind</a>"#,
    );
    let ordinary = letter(3, "Lunch on Friday", "See you at noon", "");
    tracked.upsert_received_message(code.clone(), Some(201)).unwrap();
    tracked.upsert_received_messages_batch(vec![(link, Some(202)), (ordinary, Some(203))]).unwrap();
    // The same letter seen again is not new.
    tracked.upsert_received_message(code, Some(201)).unwrap();
    let mut mails = tracked.take_new_sign_in_mail();
    mails.sort_by_key(|mail| mail.received_at);
    assert_eq!(mails.len(), 2);
    assert_eq!((mails[0].code.as_deref(), mails[0].received_at, mails[0].sender.as_str()), (Some("482913"), 201, "Northwind"));
    assert_eq!(
        (mails[1].link.as_deref(), mails[1].received_at),
        (Some("https://northwind.example/auth/verify?token=0123456789abcdef0123"), 202)
    );
    assert!(tracked.take_new_sign_in_mail().is_empty());
    // The code waits for the notch; the link and the ordinary letter are announced as usual,
    // the notification about the ordinary one.
    let pending = tracked.take_new_inbox();
    assert_eq!(pending.count, 2);
    let about = tracked.new_inbox_letter(&pending).unwrap().unwrap();
    assert_eq!((about.subject.as_str(), about.describable), ("Lunch on Friday", true));
    // A code the notch could not show is announced after all, but never described.
    tracked.announce_as_new_mail(&mails[0]);
    let pending = tracked.take_new_inbox();
    assert_eq!(pending.count, 1);
    let about = tracked.new_inbox_letter(&pending).unwrap().unwrap();
    assert!(!about.describable && !about.thread_id.is_empty());
    // Nor is a sign-in link, though the notch leaves it to the notification.
    tracked.announce_as_new_mail(&mails[1]);
    assert!(!tracked.new_inbox_letter(&tracked.take_new_inbox()).unwrap().unwrap().describable);
    // Sent mail and mail that was already there never reach the notch.
    let mut sent = letter(4, "Your code", "Your verification code is 111222", "");
    sent.is_sent = true;
    tracked.upsert_received_message(sent, Some(204)).unwrap();
    let mut early = letter(5, "Your code", "Your verification code is 333444", "");
    early.remote_uid = Some(5);
    tracked.upsert_received_message(early, Some(150)).unwrap();
    assert!(tracked.take_new_sign_in_mail().is_empty());
    assert_eq!(tracked.take_new_inbox_count(), 0);
}

#[test]
fn contacts_csv_is_previewed_deduplicated_and_preserved_independently_of_mail() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "csv-test", ProviderKind::CustomImap, AuthMethod::Password).id;
    let inbox = format!("{account}:inbox");
    db.upsert_message(source(&account, &inbox, 42, "historical")).unwrap();
    let csv = "\u{feff}First Name,Last Name,E-mail 1 - Value,E-mail 2 - Value\r\n\
               \"小,张\",测试,Person@Example.test,alternate@example.test\r\n\
               重复,,person@example.test,\r\n\
               无效,,missing-domain,\r\n\
               =1+2,,formula@example.test,\r\n";
    let preview = db.preview_contact_import(csv).unwrap();
    assert_eq!((preview.added, preview.duplicates, preview.invalid), (3, 1, 1));
    assert!(db.suggest_contacts("person@").unwrap().is_empty());
    let imported = db.import_contacts_csv(csv).unwrap();
    assert_eq!(imported, preview);
    assert_eq!(db.import_contacts_csv(csv).unwrap().added, 0);
    let suggestion = db.suggest_contacts("person@").unwrap();
    assert_eq!(suggestion.len(), 1);
    assert_eq!(suggestion[0].name, "小,张 测试");
    assert_eq!(suggestion[0].score, 0);
    let export = String::from_utf8(db.export_contacts_csv().unwrap()).unwrap();
    assert!(export.contains("historical@example.invalid"));
    assert!(export.contains("'=1+2"));
    let round_trip = Database::open_in_memory().unwrap();
    assert_eq!(round_trip.import_contacts_csv(&export).unwrap().added, 4);
    assert_eq!(round_trip.suggest_contacts("formula@").unwrap()[0].name, "=1+2");
    db.delete_account(&account).unwrap();
    assert_eq!(db.suggest_contacts("person@").unwrap().len(), 1);
    assert!(!String::from_utf8(db.export_contacts_csv().unwrap()).unwrap().contains("historical@"));
    assert!(db.import_contacts_csv("Notes\nnot a contact").is_err());
}

#[test]
fn recipient_encodings_and_download_collision() {
    let q = req("test");
    let m = smtp::build_rfc5322_message("Sender", "sender@example.invalid", &q).unwrap();
    assert_eq!(m.envelope().to().len(), 3);
    assert!(!String::from_utf8(m.formatted())
        .unwrap()
        .contains("private@example.invalid"));
    let m = smtp::build_mime("Sender", "sender@example.invalid", &q, true).unwrap();
    assert!(String::from_utf8(m.formatted())
        .unwrap()
        .contains("Bcc: private@example.invalid"));
    let msg = graph::graph_send_payload(&q);
    assert_eq!(
        msg["message"]["bccRecipients"][0]["emailAddress"]["address"],
        q.bcc[0]
    );
    let dir = scratch();
    let a = files::write_new(&dir, "Documents/notes.txt", &b"one"[..]).unwrap();
    let b = files::write_new(&dir, "notes.txt", &b"two"[..]).unwrap();
    assert_eq!(a.parent(), Some(dir.as_path()));
    assert_ne!(a, b);
    assert_eq!(std::fs::read(a).unwrap(), b"one");
    assert_eq!(std::fs::read(b).unwrap(), b"two");
    assert!(crate::credentials::ai_endpoint("http://mail.example.invalid/v1").is_err());
    assert!(crate::credentials::ai_endpoint("http://127.0.0.1:11434/v1").is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}

// A localhost provider doubles as the HTTP boundary. All addresses and message bodies are synthetic.
async fn server(
    handler: impl Fn(&str, &str) -> (u16, Value) + Send + Sync + 'static,
) -> (String, tokio::task::JoinHandle<()>) {
    provider_server(Some("Bearer fixture-token"), move |_, path, _, base| handler(path, base)).await
}

async fn provider_server(
    expected_authorization: Option<&'static str>,
    handler: impl Fn(&str, &str, &[u8], &str) -> (u16, Value) + Send + Sync + 'static,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let root = base.clone();
    let h = Arc::new(handler);
    let task = tokio::spawn(async move {
        loop {
            let (mut c, _) = listener.accept().await.unwrap();
            let h = h.clone();
            let root = root.clone();
            tokio::spawn(async move {
                let mut header = Vec::new();
                let mut buf = [0; 1024];
                let header_end = loop {
                    if let Some(end) = header.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                        break end + 4;
                    }
                    let n = c.read(&mut buf).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    header.extend_from_slice(&buf[..n]);
                };
                let request = std::str::from_utf8(&header[..header_end]).unwrap();
                let mut command = request.split_whitespace();
                let method = command.next().unwrap();
                let path = command.next().unwrap();
                let authorization = request.lines().skip(1).find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("authorization").then(|| value.trim())
                });
                assert_eq!(authorization, expected_authorization);
                let content_length_header = request
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .map(|(_, value)| value.trim().parse::<usize>().unwrap());
                let requires_content_length = path.ends_with("/permanentDelete");
                let content_length = content_length_header.unwrap_or(0);
                // Closing a socket with an unread request body can reset the response on Windows.
                let mut body = header[header_end..].to_vec();
                let buffered = body.len();
                if content_length > buffered {
                    body.resize(content_length, 0);
                    c.read_exact(&mut body[buffered..]).await.unwrap();
                }
                let (status, data) = if requires_content_length && content_length_header != Some(0) {
                    (411, serde_json::json!({"error":"Content-Length must be zero"}))
                } else {
                    h(method, path, &body[..content_length], &root)
                };
                let body = if path.ends_with("/$value") && data.is_string() {
                    data.as_str().unwrap().to_owned()
                } else { data.to_string() };
                c.write_all(format!("HTTP/1.1 {status} Response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            });
        }
    });
    (base, task)
}

#[tokio::test]
async fn mail_todos_use_the_configured_model_and_can_retry_a_failed_request() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let mut mail = source(&account, &format!("{account}:inbox"), 31, "Review draft");
    mail.text_body = "Please approve the sample draft by 2026-12-12.".into();
    let source_id = mail.id.clone();
    db.upsert_message(mail).unwrap();
    let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = requests.clone();
    let instructions = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let told = instructions.clone();
    let (url, provider) = provider_server(Some("Bearer fixture-token"), move |method, path, body, _| {
        assert_eq!((method, path), ("POST", "/v1/chat/completions"));
        let data: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(data["model"], "sample-todo-model");
        told.lock().unwrap().push(data["messages"][0]["content"].as_str().unwrap().to_owned());
        let input: Value = serde_json::from_str(data["messages"][1]["content"].as_str().unwrap()).unwrap();
        assert_eq!(input["sources"], json!([{
            "index": 0, "subject": "Review draft", "body": "Please approve the sample draft by 2026-12-12."
        }]));
        if seen.fetch_add(1, Ordering::SeqCst) == 0 {
            return (503, json!({"error": "fixture unavailable"}));
        }
        let content = json!({"sources":[{"index":0,"items":[{"title":"Approve draft","dueOn":"2026-12-12"}]}]});
        (200, json!({"choices":[{"message":{"content":content.to_string()}}]}))
    }).await;
    let cfg = AiConfig {
        enabled: true,
        base_url: format!("{url}/v1"),
        model: "sample-todo-model".into(),
        ..AiConfig::default()
    };
    let extract = || crate::todos::extract_todos(&db, &cfg, Some("fixture-token"), &account, &source_id);
    assert!(extract().await.is_err());
    assert!(db.list_mail_todos(None, None).unwrap().is_empty());
    assert_eq!(extract().await.unwrap().added, 1);
    // Asked again by hand, the mail is read again and the same to-do is not added twice;
    // the rules the user has written since go along with it.
    let mut settings = db.get_settings().unwrap();
    settings.todo_rules = "Only what I must do myself.\nTitles under six words.".into();
    db.save_settings(&settings).unwrap();
    let again = extract().await.unwrap();
    assert_eq!((again.scanned, again.added), (1, 0));
    assert_eq!(requests.load(Ordering::SeqCst), 3);
    assert_eq!(db.list_mail_todos(None, None).unwrap().len(), 1);
    let told = instructions.lock().unwrap().clone();
    assert_eq!(told[1], crate::todos::extraction_prompt(""));
    assert!(told[2].starts_with(&told[1]), "the built-in rules stay first");
    assert!(told[2].ends_with("Only what I must do myself.\nTitles under six words."), "{}", told[2]);
    provider.abort();
}

#[tokio::test]
async fn automatic_todos_respect_opt_in_lookback_and_retry_once_per_unscanned_mail() {
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    assert_eq!(db.remove_demo_data().unwrap(), ["demo-waftmail".to_string()]);
    let mut mail = source(&account, &format!("{account}:inbox"), 32, "Review schedule");
    mail.date = chrono::Utc::now().timestamp_millis() - 36 * 3_600_000;
    db.upsert_message(mail).unwrap();

    let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = requests.clone();
    let (url, provider) = provider_server(None, move |method, path, body, _| {
        assert_eq!((method, path), ("POST", "/v1/chat/completions"));
        let data: Value = serde_json::from_slice(body).unwrap();
        let input: Value = serde_json::from_str(data["messages"][1]["content"].as_str().unwrap()).unwrap();
        assert_eq!(input["sources"][0]["subject"], "Review schedule");
        assert_eq!(input["sources"].as_array().unwrap().len(), 1);
        if seen.fetch_add(1, Ordering::SeqCst) == 0 {
            return (503, json!({"error": "fixture unavailable"}));
        }
        let content = json!({"sources":[{"index":0,"items":[{"title":"Review schedule","dueOn":null}]}]});
        (200, json!({"choices":[{"message":{"content":content.to_string()}}]}))
    }).await;
    db.save_ai_config(&AiConfig {
        enabled: true,
        base_url: format!("{url}/v1"),
        model: "fixture-model".into(),
        ..AiConfig::default()
    }).unwrap();

    let mut settings = db.get_settings().unwrap();
    assert_eq!(crate::todos::scan_automatic_todos(&db).await.unwrap().scanned, 0);
    settings.auto_extract_todos = true;
    settings.todo_scan_hours = 24;
    db.save_settings(&settings).unwrap();
    assert_eq!(crate::todos::scan_automatic_todos(&db).await.unwrap().scanned, 0);
    assert_eq!(requests.load(Ordering::SeqCst), 0);

    settings.todo_scan_hours = 48;
    db.save_settings(&settings).unwrap();
    assert!(crate::todos::scan_automatic_todos(&db).await.is_err());
    assert_eq!(crate::todos::scan_automatic_todos(&db).await.unwrap().added, 1);
    assert_eq!(crate::todos::scan_automatic_todos(&db).await.unwrap().scanned, 0);
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    provider.abort();
}

#[test]
fn draft_sync_autosaves_coalesce_until_idle_close_or_restart() {
    use crate::commands::persist_draft_checked;
    use crate::db::DraftWrite;
    let dir = scratch();
    let path = dir.join("draft.sqlite");
    let db = Database::open(&path).unwrap();
    let account = account(&db);
    let mut request = req(&account);
    let mut last = None;
    for subject in ["", "ce's", "ce'shi", "测试草稿箱"] {
        request.subject = subject.to_string();
        let token = uuid::Uuid::new_v4();
        let id =
            persist_draft_checked(&db, request.clone(), None, DraftWrite::Autosave(token)).unwrap();
        if let Some(old) = last {
            assert!(!db.release_autosave(&id, old).unwrap());
        }
        last = Some(token);
        assert_eq!(db.draft_request(&id).unwrap().unwrap().subject, subject);
        assert_eq!(db.sync_pending_count(&account).unwrap(), 0);
        assert!(db.draft_upload_ids(&account).unwrap().is_empty());
        assert!(db.claim_draft(&account, &id).unwrap().is_none());
    }
    let id = request.draft_id.clone().unwrap();
    assert!(db.release_autosave(&id, last.unwrap()).unwrap());
    assert_eq!(db.draft_upload_ids(&account).unwrap(), [id.clone()]);
    request.text_body = "final".into();
    let next = uuid::Uuid::new_v4();
    persist_draft_checked(&db, request.clone(), None, DraftWrite::Autosave(next)).unwrap();
    persist_draft(&db, request.clone(), None).unwrap();
    assert!(!db.release_autosave(&id, next).unwrap());
    assert_eq!(db.draft_upload_ids(&account).unwrap(), [id.clone()]);
    request.subject = "edited before crash".into();
    persist_draft_checked(
        &db,
        request,
        None,
        DraftWrite::Autosave(uuid::Uuid::new_v4()),
    )
    .unwrap();
    drop(db);
    let db = Database::open(&path).unwrap();
    assert_eq!(db.draft_upload_ids(&account).unwrap(), [id.clone()]);
    let last = db.claim_draft(&account, &id).unwrap().unwrap();
    assert_eq!(last.request.unwrap().subject, "edited before crash");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn draft_sync_delivery_lock_covers_every_imap_preset_and_both_apis() {
    use crate::db::DraftRemote;
    use ProviderKind::*;
    for provider in [
        Gmail, Outlook, Icloud, Qq, Netease163, Netease126, Fastmail, Yahoo, Zoho, ExmailQq,
        AliyunQiye, Feishu, CustomImap,
    ] {
        for auth in [AuthMethod::Password, AuthMethod::Oauth] {
            let api = auth == AuthMethod::Oauth;
            if api && !matches!(provider, Gmail | Outlook) {
                continue;
            }
            let db = Database::open_in_memory().unwrap();
            let a = own_account(&db, "fixture", provider.clone(), auth);
            let request = req(&a.id);
            let id = persist_draft(&db, request.clone(), None).unwrap();
            let job = db.claim_draft(&a.id, &id).unwrap().unwrap();
            let folder = format!("{}:drafts", a.id);
            let mut echo = source(&a.id, &folder, 10, "report");
            echo.is_draft = true;
            echo.in_inbox = false;
            let mut etag = None;
            let version = if api {
                echo.remote_uid = None;
                echo.uid_validity = None;
                echo.provider_msg_id = Some("server-id".into());
                if provider == Gmail {
                    DraftRemote::Gmail {
                        id: "server-id".into(),
                    }
                } else {
                    etag = Some("version1".to_owned());
                    DraftRemote::Graph {
                        id: "server-id".into(),
                        etag: "version1".into(),
                    }
                }
            } else {
                DraftRemote::Imap {
                    folder: "DRAFTS".into(),
                    epoch: 10,
                    uid: 7,
                }
            };
            db.accept_draft(&job, Some(&version)).unwrap();
            persist_draft(&db, request, Some(99)).unwrap();
            let other = echo.id.clone();
            db.upsert_versioned_batch(vec![(echo.clone(), None, None, etag.clone())].into_iter())
                .unwrap();
            assert!(
                db.get_message_for_security(&other).unwrap().is_none(),
                "{provider:?}"
            );
            // The same subject in a different immutable version must survive.
            if !api {
                echo.uid_validity = Some(20);
            } else if provider == Gmail {
                echo.provider_msg_id = Some("replacement".into());
            } else {
                etag = Some("version2".into());
            }
            db.upsert_versioned_batch(vec![(echo, None, None, etag)].into_iter())
                .unwrap();
            assert!(
                db.get_message_for_security(&other).unwrap().is_some(),
                "{provider:?}"
            );
            assert!(db.draft_request(&id).unwrap().is_some());
        }
    }
}

#[test]
fn draft_sync_pop3_and_demo_stay_local() {
    let db = Database::open_in_memory().unwrap();
    for provider in [ProviderKind::CustomImap, ProviderKind::Demo] {
        let mut a = own_account(
            &db,
            provider.as_str(),
            provider.clone(),
            AuthMethod::Password,
        );
        if provider != ProviderKind::Demo {
            a.server_config.pop3 = Some(Pop3Config {
                host: "localhost".into(),
                port: 110,
                security: Pop3Security::StartTls,
            });
            db.insert_account(&a).unwrap();
        }
        let mut request = req(&a.id);
        request.draft_id = None;
        let id = persist_draft(&db, request, None).unwrap();
        assert!(db.draft_request(&id).unwrap().is_some());
        assert!(db.draft_upload_ids(&a.id).unwrap().is_empty());
        assert_eq!(db.sync_pending_count(&a.id).unwrap(), 0);
    }
}

#[test]
fn draft_sync_upgrade_reconciles_legacy_ids_and_remote_deletion() {
    use crate::db::DraftRemote;
    let dir = scratch();
    let path = dir.join("mail.sqlite");
    for gmail in [true, false] {
        let db = Database::open(&path).unwrap();
        let (kind, provider) = if gmail {
            ("gmail", ProviderKind::Gmail)
        } else {
            ("graph", ProviderKind::Outlook)
        };
        let account = own_account(&db, kind, provider, AuthMethod::Oauth);
        let id = format!("{kind}:draft:legacy");
        let mut draft = source(kind, &format!("{kind}:drafts"), 1, "legacy");
        draft.id = id.clone();
        draft.is_draft = true;
        draft.in_inbox = false;
        draft.remote_uid = None;
        draft.uid_validity = None;
        draft.provider_msg_id = gmail.then(|| id.clone());
        let mut request = req(kind);
        request.draft_id = Some(id.clone());
        db.save_local_draft(draft, &request, None).unwrap();
        drop(db);
        let old = rusqlite::Connection::open(&path).unwrap();
        old.execute_batch("DROP TABLE draft_uploads; DROP TABLE draft_sync_state;")
            .unwrap();
        drop(old);
        let db = Database::open(&path).unwrap();
        assert_eq!(db.draft_upload_ids(kind).unwrap(), [id.clone()]);
        let job = db.claim_draft(kind, &id).unwrap().unwrap();
        let remote = if gmail {
            DraftRemote::Gmail {
                id: "remote".into(),
            }
        } else {
            DraftRemote::Graph {
                id: "remote".into(),
                etag: "v1".into(),
            }
        };
        db.accept_draft(&job, Some(&remote)).unwrap();
        assert!(db
            .remote_ids_since(&account.id, None, kind, None)
            .unwrap()
            .contains("remote"));
        db.remove_remote_message(kind, "remote", None).unwrap();
        assert!(db.draft_request(&id).unwrap().is_none());
        assert!(db.draft_upload_ids(kind).unwrap().is_empty());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn draft_sync_refused_draft_does_not_block_another_upload_or_cleanup() {
    use crate::mail::drafts::sync_api_at;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let db = Database::open_in_memory().unwrap();
    let a = own_account(&db, "gmail", ProviderKind::Gmail, AuthMethod::Oauth);
    let mut refused = req(&a.id);
    refused.subject = "too large".into();
    let bad = persist_draft(&db, refused.clone(), None).unwrap();
    let mut valid = req(&a.id);
    valid.draft_id = Some("draft:second".into());
    let good = persist_draft(&db, valid.clone(), None).unwrap();
    let job = db.claim_draft(&a.id, &good).unwrap().unwrap();
    db.accept_draft(
        &job,
        Some(&crate::db::DraftRemote::Gmail { id: "old".into() }),
    )
    .unwrap();
    valid.subject = "next".into();
    persist_draft(&db, valid, None).unwrap();
    let (base, server) = provider_server(Some("Bearer fixture"), |method, path, body, _| {
        match (method, path) {
            ("POST", "/drafts") => {
                let draft: Value = serde_json::from_slice(body).unwrap();
                let raw = URL_SAFE_NO_PAD.decode(draft["message"]["raw"].as_str().unwrap()).unwrap();
                let message = mail_parser::MessageParser::default().parse(&raw).unwrap();
                if message.subject() == Some("too large") {
                    return (413, json!({}));
                }
                (201, json!({"message":{"id":"new"}}))
            }
            ("POST", "/messages/old/trash") => (404, json!({})),
            _ => panic!("unexpected {method} {path}"),
        }
    })
    .await;
    assert!(sync_api_at(&db, &a, &base, "fixture").await.is_err());
    assert!(db.draft_cleanup(&a.id).unwrap().is_empty());
    assert_eq!(db.draft_upload_ids(&a.id).unwrap(), [bad.clone()]);
    assert!(db
        .remote_ids_since(&a.id, None, "gmail", None)
        .unwrap()
        .contains("new"));
    db.draft_failure(&a.id, &bad, None, crate::db::DraftFailure::Refused).unwrap();
    assert!(db.draft_upload_ids(&a.id).unwrap().is_empty());
    db.draft_failure(&a.id, &bad, None, crate::db::DraftFailure::Refused).unwrap();
    let review = db.sync_review_items().unwrap().remove(0);
    assert_eq!(db.review_summary(&a.id).unwrap(), Some((1, review.reason)));
    db.dismiss_review_op(&review.id).unwrap();
    assert!(db.draft_upload_ids(&a.id).unwrap().is_empty());
    assert_eq!(db.sync_pending_count(&a.id).unwrap(), 0);
    assert!(db.draft_request(&bad).unwrap().is_some());
    refused.subject = "smaller".into();
    persist_draft(&db, refused, None).unwrap();
    assert_eq!(db.draft_upload_ids(&a.id).unwrap(), [bad]);
    server.abort();
}

#[tokio::test]
async fn draft_sync_lost_ack_then_web_edit_preserves_both_versions() {
    use crate::mail::drafts::sync_api_at;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    for gmail in [true, false] {
        let db = Database::open_in_memory().unwrap();
        let provider = if gmail {
            ProviderKind::Gmail
        } else {
            ProviderKind::Outlook
        };
        let a = own_account(&db, "lost", provider, AuthMethod::Oauth);
        let log = Arc::new(Mutex::new(Vec::new()));
        let events = log.clone();
        let (base, task) = provider_server(Some("Bearer fixture"), move |method, path, _, _| {
            let mut calls = events.lock().unwrap();
            calls.push(format!("{method} {path}"));
            match (method, path) {
                ("POST", _) if calls.len() == 1 => (503, json!({})),
                ("GET", "/messages/old?format=raw") => (
                    200,
                    json!({"id":"old","raw":URL_SAFE_NO_PAD.encode("edited on web")}),
                ),
                ("GET", _) if gmail => (
                    200,
                    json!({"drafts":[{"id":"stable","message":{"id":"old"}}]}),
                ),
                ("GET", "/me/mailFolders/drafts/messages/old/$value") => {
                    (200, json!("edited on web"))
                }
                ("GET", _) => (
                    200,
                    json!({"value":[{"id":"old","@odata.etag":"web-v2","isDraft":true}]}),
                ),
                ("POST", "/drafts") => (201, json!({"message":{"id":"new"}})),
                ("POST", "/me/messages") => {
                    (201, json!({"id":"new","@odata.etag":"v3","isDraft":true}))
                }
                _ => panic!("unexpected {method} {path}"),
            }
        })
        .await;
        let mut q = req(&a.id);
        let id = persist_draft(&db, q.clone(), None).unwrap();
        assert!(sync_api_at(&db, &a, &base, "fixture").await.is_err());
        let mut incoming = source(&a.id, &format!("{}:drafts", a.id), 1, "edited on web");
        incoming.id = format!("{}:provider:old", a.id);
        incoming.remote_uid = None;
        incoming.uid_validity = None;
        incoming.provider_msg_id = Some("old".into());
        incoming.in_inbox = false;
        incoming.is_draft = true;
        let job = db.claim_draft(&a.id, &id).unwrap().unwrap();
        incoming.rfc_message_id = format!("<draft-{}@waftmail.local>", job.token);
        let web_id = incoming.id.clone();
        db.upsert_versioned_batch(
            vec![(incoming, None, None, (!gmail).then(|| "web-v2".to_string()))].into_iter(),
        )
        .unwrap();
        sync_api_at(&db, &a, &base, "fixture").await.unwrap();
        assert_eq!(db.draft_request(&id).unwrap().unwrap().subject, "report");
        assert_eq!(db.sync_review_items().unwrap().len(), 1);
        q.subject = "local revision".into();
        let pause = uuid::Uuid::new_v4();
        crate::commands::persist_draft_checked(
            &db,
            q.clone(),
            None,
            crate::db::DraftWrite::Autosave(pause),
        )
        .unwrap();
        assert!(db.release_autosave(&id, pause).unwrap());
        // Continued typing must not create a fresh remote copy at each pause.
        assert!(db.draft_upload_ids(&a.id).unwrap().is_empty());
        assert_eq!(db.sync_review_items().unwrap().len(), 1);
        persist_draft(&db, q, None).unwrap();
        sync_api_at(&db, &a, &base, "fixture").await.unwrap();
        assert!(db.sync_review_items().unwrap().is_empty());
        assert_eq!(
            db.get_message_for_security(&web_id)
                .unwrap()
                .unwrap()
                .subject,
            "edited on web"
        );
        assert_eq!(
            db.draft_request(&id).unwrap().unwrap().subject,
            "local revision"
        );
        assert!(log
            .lock()
            .unwrap()
            .iter()
            .all(|v| !v.starts_with("DELETE") && !v.ends_with("/trash")));
        task.abort();
    }
}

#[tokio::test]
async fn draft_sync_imap_lost_uid_does_not_block_following_drafts() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let db = Database::open_in_memory().unwrap();
    let a = own_account(
        &db,
        "imap-lost",
        ProviderKind::CustomImap,
        AuthMethod::Password,
    );
    let id = persist_draft(&db, req(&a.id), None).unwrap();
    let job = db.claim_draft(&a.id, &id).unwrap().unwrap();
    db.confirm_imap_append(&job).unwrap();
    let mut invalid = req(&a.id);
    invalid.to = vec!["incomplete".into()];
    invalid.draft_id = Some("draft:invalid".into());
    persist_draft(&db, invalid, None).unwrap();
    let mut q = req(&a.id);
    q.draft_id = Some("draft:other".into());
    persist_draft(&db, q, None).unwrap();
    let mut results = Vec::new();
    let mut log = Vec::new();
    for _ in 0..3 {
        let (client, wire) = tokio::io::duplex(65536);
        let server = tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(wire);
            let mut lines = BufReader::new(read).lines();
            let mut commands = Vec::new();
            while let Some(line) = lines.next_line().await.unwrap() {
                let (tag, cmd) = line.split_once(' ').unwrap();
                commands.push(cmd.to_owned());
                let response = if cmd.starts_with("LIST ") {
                    "* LIST (\\Drafts) \"/\" \"Drafts\"\r\n"
                } else if cmd.starts_with("SELECT ") {
                    "* 0 EXISTS\r\n* OK [UIDVALIDITY 10] epoch\r\n* OK [UIDNEXT 40] next\r\n"
                } else if cmd.starts_with("UID SEARCH ") {
                    "* SEARCH\r\n"
                } else if cmd.starts_with("APPEND ") {
                    break;
                } else {
                    ""
                };
                write
                    .write_all(format!("{response}{tag} OK done\r\n").as_bytes())
                    .await
                    .unwrap();
            }
            commands
        });
        let mut session = Some(archive_session(Box::new(client)).await);

        results.push(
            crate::mail::sync::drain_pending_ops(&db, &a, &password_secret(), &mut session, |_| {})
                .await,
        );
        drop(session);
        log.extend(server.await.unwrap());
    }
    assert!(
        log.iter().any(|v| v.starts_with("APPEND ")),
        "{results:?}, commands={log:?}, pending={}, review={}",
        db.sync_pending_count(&a.id).unwrap(),
        db.sync_review_items().unwrap().len()
    );
}

#[test]
fn draft_sync_repull_cannot_bypass_delivery_lock() {
    for state in ["queued", "sending", "uncertain"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let q = req(&a);
        let id = persist_draft(&db, q.clone(), None).unwrap();
        let job = db.claim_draft(&a, &id).unwrap().unwrap();
        let folder = format!("{a}:drafts");
        db.accept_draft(
            &job,
            Some(&crate::db::DraftRemote::Imap {
                folder: "DRAFTS".into(),
                epoch: 10,
                uid: 7,
            }),
        )
        .unwrap();
        db.finish_imap_folder(&folder, 10, 8, &[], &[], &[])
            .unwrap();
        let rfc = db
            .get_message_for_security(&id)
            .unwrap()
            .unwrap()
            .rfc_message_id;
        persist_draft(&db, q, Some(1)).unwrap();
        if state != "queued" {
            db.claim_delivery(2).unwrap().unwrap();
        }
        if state == "uncertain" {
            db.finish_delivery(
                &id,
                &SendResponse {
                    outcome: SendOutcome::Uncertain,
                    message_id: None,
                    detail: String::new(),
                },
            )
            .unwrap();
        }
        assert!(db.draft_upload_ids(&a).unwrap().is_empty());
        assert!(!db.imap_flags(&folder, 10).unwrap().contains_key(&7));
        let mut echo = source(&a, &folder, 10, "report");
        echo.id = format!("{folder}:imap:10:7");
        echo.to = vec![Participant {
            name: "".into(),
            email: req(&a).to[0].clone(),
        }];
        echo.is_draft = true;
        echo.in_inbox = false;
        echo.rfc_message_id = rfc;
        let other = echo.id.clone();
        db.upsert_received_messages_batch(vec![(echo, None)])
            .unwrap();
        db.finish_imap_folder(&folder, 10, 8, &[], &[], &[])
            .unwrap();
        assert!(
            db.get_message_for_security(&other).unwrap().is_none(),
            "{state}"
        );
        assert!(db.draft_request(&id).unwrap().is_some());
    }
}

#[test]
fn draft_sync_direct_send_cleans_only_the_opened_server_version() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let mut server = source(&a, &format!("{a}:drafts"), 10, "server draft");
    server.is_draft = true;
    server.in_inbox = false;
    let source_id = server.id.clone();
    db.upsert_received_messages_batch(vec![(server, None)])
        .unwrap();
    let mut request = req(&a);
    request.draft_id = Some(db.draft_edit_info(&a, &source_id).unwrap().0);
    assert!(db.finish_immediate_draft(&request).unwrap());
    assert!(db.get_message_for_security(&source_id).unwrap().is_none());
    let job = db
        .claim_draft(&a, request.draft_id.as_ref().unwrap())
        .unwrap()
        .unwrap();
    assert!(job.request.is_none());
    assert_eq!(
        job.previous,
        Some(crate::db::DraftRemote::Imap {
            folder: "DRAFTS".into(),
            epoch: 10,
            uid: 7
        })
    );
    db.accept_draft(&job, None).unwrap();
    assert_eq!(db.draft_cleanup(&a).unwrap().len(), 1);
}

#[tokio::test]
async fn draft_sync_api_retries_without_resending_and_preserves_web_edits() {
    use crate::mail::drafts::sync_api_at;
    use base64::{
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
        Engine,
    };
    for gmail in [true, false] {
        let db = Database::open_in_memory().unwrap();
        let provider = if gmail {
            ProviderKind::Gmail
        } else {
            ProviderKind::Outlook
        };
        let account = own_account(&db, "sync-test", provider, AuthMethod::Oauth);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let recorded = calls.clone();
        let original = Mutex::new(Vec::new());
        let (base, task) = provider_server(Some("Bearer fixture-token"),move |method,path,body,_| {
            let mut log = recorded.lock().unwrap();
            log.push(format!("{method} {path}"));
            match (method,path) {
                ("POST", "/drafts" | "/me/messages") => {
                    let mime = if gmail {
                        let json:Value=serde_json::from_slice(body).unwrap();
                        URL_SAFE_NO_PAD.decode(json["message"]["raw"].as_str().unwrap()).unwrap()
                    }else{STANDARD.decode(body).unwrap()};
                    let message=mail_parser::MessageParser::default().parse(&mime).unwrap();
                    assert!(message.message_id().unwrap().starts_with("draft-"));
                    assert!(message.bcc().is_some());
                    assert_eq!(message.attachment(0).unwrap().contents(),b"hello");
                    if log.len()==1 {*original.lock().unwrap()=mime;return (503,json!({}))}
                    if gmail {(201,json!({"message":{"id":"new"}}))}
                    else {(201,json!({"id":"new","@odata.etag":"v2","isDraft":true}))}
                }
                ("GET", path) if path.starts_with("/drafts?q=") => (200,json!({"drafts":[{"message":{"id":"first"}}]})),
                ("GET", path) if path.starts_with("/me/mailFolders/drafts/messages?") => (200,json!({"value":[{"id":"first","@odata.etag":"v1","isDraft":true}]})),
                ("GET", "/messages/first?format=raw") => (200,json!({"id":"first","raw":URL_SAFE_NO_PAD.encode(&*original.lock().unwrap())})),
                ("GET", "/me/mailFolders/drafts/messages/first/$value") => (200,json!(String::from_utf8(original.lock().unwrap().clone()).unwrap())),
                ("GET", path) if path.starts_with("/me/mailFolders/drafts/messages/first?") => (200,json!({"id":"first","@odata.etag":"v1","isDraft":true})),
                ("POST", "/messages/first/trash") => (404,json!({})), // web edit replaced the message
                ("DELETE", "/me/mailFolders/drafts/messages/first") => (412,json!({})),
                _ => panic!("unexpected request {method} {path}"),
            }
        }).await;
        let mut request = req(&account.id);
        let id = persist_draft(&db, request.clone(), None).unwrap();
        assert!(sync_api_at(&db, &account, &base, "fixture-token")
            .await
            .is_err());
        assert_eq!(db.sync_pending_count(&account.id).unwrap(), 1);
        sync_api_at(&db, &account, &base, "fixture-token")
            .await
            .unwrap();
        assert_eq!(calls.lock().unwrap().len(), if gmail { 3 } else { 4 });
        request.subject = "later".into();
        persist_draft(&db, request, None).unwrap();
        sync_api_at(&db, &account, &base, "fixture-token")
            .await
            .unwrap();
        assert_eq!(calls.lock().unwrap().len(), if gmail { 5 } else { 6 });
        assert_eq!(db.sync_pending_count(&account.id).unwrap(), 0);
        assert_eq!(db.draft_request(&id).unwrap().unwrap().subject, "later");
        db.remove_remote_message(&account.id, "new", None).unwrap();
        assert!(db.draft_request(&id).unwrap().is_none());
        task.abort();
    }
}

#[tokio::test]
async fn gmail_labels_use_stable_ids_and_refresh_removes_the_label_without_mail() {
    let listed = Arc::new(Mutex::new(Some("Parent/Old".to_owned())));
    let remote = listed.clone();
    let (base, task) = provider_server(Some("Bearer fixture-token"), move |method, path, body, _| match (method, path) {
        ("GET", "/labels") => {
            let labels = remote.lock().unwrap().iter().map(|name| json!({
                "id": "Label_child", "type": "user", "name": name,
            })).collect::<Vec<_>>();
            (200, json!({ "labels": labels }))
        }
        ("GET", "/labels/INBOX") => (200, json!({"id":"INBOX", "type":"system", "name":"INBOX"})),
        ("GET", "/labels/Label_child") => (200, json!({"type":"user", "name":*remote.lock().unwrap()})),
        ("PATCH", "/labels/Label_child") => {
            let data: Value = serde_json::from_slice(body).unwrap();
            assert_eq!(data, json!({"name":"Parent/New"}));
            *remote.lock().unwrap() = Some("Parent/New".to_owned());
            (200, data)
        }
        ("DELETE", "/labels/Label_child") => {
            assert!(body.is_empty());
            *remote.lock().unwrap() = None;
            (200, json!({}))
        }
        ("GET", path) if path.starts_with("/history") => (200, json!({"historyId":"101"})),
        _ => panic!("unexpected request {method} {path}"),
    }).await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    db.set_sync_cursor(&a, "gmail_history", "100").unwrap();
    let sync = || gmail::sync_gmail_at(&db, &a, "fixture-token", &base);
    sync().await.unwrap();
    let labels = || db.list_folders(Some(&a)).unwrap().into_iter().filter(|f| f.role == "label").collect::<Vec<_>>();
    let original = labels().pop().unwrap();
    let mut mail = source(&a, &format!("{a}:inbox"), 7, "labelled-mail");
    mail.id = format!("{a}:gmail:fixture-mail");
    let message_id = mail.id.clone();
    mail.labels = vec!["Label_child".into()];
    let thread = db.upsert_message(mail).unwrap();
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().summary.labels, ["Label_child"]);
    assert!(gmail::edit_label_at(Via::General, "fixture-token", "INBOX", None, &base).await.is_err());
    assert_eq!(
        gmail::edit_label_at(Via::General, "fixture-token", "Label_child", Some("New"), &base).await.unwrap(),
        Some("Parent/New".into()),
    );
    sync().await.unwrap();
    assert_eq!((labels()[0].id.as_str(), labels()[0].name.as_str()), (original.id.as_str(), "Parent/New"));
    *listed.lock().unwrap() = Some("Parent/Web".into());
    sync().await.unwrap();
    assert_eq!(labels()[0].name, "Parent/Web");
    assert!(gmail::edit_label_at(Via::General, "fixture-token", "Label_child", None, &base).await.unwrap().is_none());
    sync().await.unwrap();
    assert!(labels().is_empty());
    assert!(db.get_message_for_security(&message_id).unwrap().is_some());
    assert!(db.get_thread_detail(&thread).unwrap().unwrap().summary.labels.is_empty());
    task.abort();
}

#[tokio::test]
async fn new_provider_folders_are_kept_under_the_id_the_server_gave() {
    let (base, task) = provider_server(Some("Bearer fixture-token"), |method, path, body, _| {
        let data: Value = serde_json::from_slice(body).unwrap();
        match (method, path) {
            ("POST", "/labels") if data == json!({"name":"Travel"}) => (200, json!({"id":"Label_9", "name":"Travel"})),
            ("POST", "/me/mailFolders") if data == json!({"displayName":"Travel"}) => {
                (201, json!({"id":"folder-9", "displayName":"Travel"}))
            }
            ("POST", "/labels" | "/me/mailFolders") => (409, json!({"error":{}})),
            _ => panic!("unexpected request {method} {path}"),
        }
    }).await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let gmail = |name| crate::mail::folders::create_api_folder(&db, &a, "fixture-token", None, name, true, &base);
    let graph = |name| crate::mail::folders::create_api_folder(&db, &a, "fixture-token", None, name, false, &base);
    let (label, folder) = (gmail("Travel").await.unwrap(), graph("Travel").await.unwrap());
    assert_eq!(gmail("Taken").await.unwrap_err(), "已有同名的文件夹");
    assert_eq!(graph("Taken").await.unwrap_err(), "已有同名的文件夹");
    // Gmail would put it inside another label.
    assert_eq!(gmail("Travel/2027").await.unwrap_err(), "新名称不能包含文件夹分隔符");
    let labels = db.list_folders(Some(&a)).unwrap().into_iter().filter(|f| f.role == "label")
        .map(|f| (f.id, f.remote_name, f.name)).collect::<Vec<_>>();
    assert_eq!(labels, [
        (label, "Label_9".to_owned(), "Travel".to_owned()),
        (folder, "folder-9".to_owned(), "Travel".to_owned()),
    ]);
    task.abort();
}

#[tokio::test]
async fn api_folders_and_permanent_discard_are_scoped_to_the_mailbox_and_trash() {
    use crate::mail::folders::{create_api_folder, purge_api_message};
    let (base, task) = provider_server(Some("Bearer fixture-token"), |method, path, body, _| match (method, path) {
        ("POST", "/labels") => {
            let data = serde_json::from_slice::<Value>(body).unwrap();
            if data == json!({"name":"Projects"}) {
                return (200, json!({"id":"Label_77", "name":"Projects"}));
            }
            assert_eq!(data, json!({"name":"Current/Projects/2026"}));
            (200, json!({"id":"Label_78", "name":"Current/Projects/2026"}))
        }
        ("GET", "/labels/Label_77") => (200, json!({"type":"user", "name":"Current/Projects"})),
        ("POST", "/me/mailFolders/folder-2/childFolders") => {
            assert_eq!(serde_json::from_slice::<Value>(body).unwrap(), json!({"displayName":"2026"}));
            (200, json!({"id":"folder-3", "displayName":"2026"}))
        }
        ("POST", "/me/mailFolders") => {
            assert_eq!(serde_json::from_slice::<Value>(body).unwrap(), json!({"displayName":"Budget"}));
            (200, json!({"id":"folder-2", "displayName":"Budget"}))
        }
        ("GET", "/messages/restored?format=minimal") => (200, json!({"labelIds":["INBOX"]})),
        ("GET", "/messages/gone?format=minimal") => (200, json!({"labelIds":["TRASH"]})),
        ("DELETE", "/messages/gone") => (200, json!({})),
        ("GET", path) if path.starts_with("/me/mailFolders/deleteditems/messages/gone?") => (200, json!({"id":"gone"})),
        ("POST", "/me/messages/gone/permanentDelete") => (200, json!({})),
        _ => panic!("unexpected request {method} {path}"),
    }).await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    for (gmail, name) in [(true, "Projects"), (false, "Budget")] {
        create_api_folder(&db, &a, "fixture-token", None, name, gmail, &base).await.unwrap();
        let root = db.list_folders(Some(&a)).unwrap().into_iter().find(|f| f.name == name && f.role == "label").unwrap();
        let parent = db.label_target(&root.id).unwrap();
        create_api_folder(&db, &a, "fixture-token", Some(&parent), "2026", gmail, &base).await.unwrap();
        let folders = db.list_folders(Some(&a)).unwrap();
        if gmail {
            assert!(folders.iter().any(|f| f.remote_name == "Label_78" && f.name == "Current/Projects/2026"));
        } else {
            let child = folders.iter().find(|f| f.remote_name == "folder-3").unwrap();
            assert_eq!(child.path_segments.as_ref().unwrap(), &["Budget", "2026"]);
        }
        purge_api_message(&a, "fixture-token", "gone", gmail, &base).await.unwrap();
    }
    assert!(purge_api_message(&a, "fixture-token", "restored", true, &base).await.is_err());
    task.abort();
}

#[tokio::test]
async fn graph_folder_edits_check_the_server_ids_of_system_folders() {
    let (base, task) = provider_server(Some("Bearer fixture-token"), |method, path, body, _| match (method, path) {
        ("GET", "/me/mailFolders/outbox?$select=id") => (200, json!({"id":"protected"})),
        ("GET", path) if path.ends_with("?$select=id") => (404, json!({})),
        ("PATCH", "/me/mailFolders/custom") => {
            let data: Value = serde_json::from_slice(body).unwrap();
            assert_eq!(data, json!({"displayName":"Project"}));
            (200, data)
        }
        ("DELETE", "/me/mailFolders/custom") => (200, json!({})),
        _ => panic!("unexpected request {method} {path}"),
    }).await;
    assert!(graph::edit_folder_at(Via::General, "fixture-token", "protected", None, &base).await.is_err());
    assert_eq!(
        graph::edit_folder_at(Via::General, "fixture-token", "custom", Some("Project"), &base).await.unwrap(),
        Some("Project".into()),
    );
    assert!(graph::edit_folder_at(Via::General, "fixture-token", "custom", None, &base).await.unwrap().is_none());
    task.abort();
}

#[tokio::test]
async fn graph_inline_images_are_loaded_from_validated_attachment_metadata() {
    let (base, task) = server(|path, _| match path {
        "/me/messages/mail/attachments/inline" => (200, json!({
            "contentId": "<fixture@example.invalid>", "contentType": "image/png", "contentBytes": "Zml4dHVyZQ=="
        })),
        "/me/messages/mail/attachments/other" => (200, json!({
            "contentId": "other", "contentType": "text/html", "contentBytes": "Zml4dHVyZQ=="
        })),
        _ => (404, json!({})),
    }).await;
    let client = reqwest::Client::new();
    let preview = graph::fetch_inline_image(&client, &base, "fixture-token", "mail", "inline").await.unwrap();
    assert_eq!(preview, ("<fixture@example.invalid>".into(), "data:image/png;base64,Zml4dHVyZQ==".into()));
    assert!(graph::fetch_inline_image(&client, &base, "fixture-token", "mail", "other").await.is_err());
    task.abort();
}

#[test]
fn outlook_inline_preview_survives_a_flag_refresh_but_is_versioned_with_the_attachment() {
    let dir = scratch();
    let path = dir.join("inline-preview.sqlite");
    let db = Database::open(&path).unwrap();
    let account = account(&db);
    let folder = db.upsert_folder(&account, "Inbox", "INBOX", "inbox", None, 1).unwrap();
    let mut input = source(&account, &folder, 1, "inline-preview");
    input.id = format!("{account}:graph:mail");
    input.remote_uid = None;
    input.provider_msg_id = Some("mail".into());
    let mut image = AttachmentInfo {
        id: format!("{}:att:1", input.id), message_id: input.id.clone(), filename: "screen.png".into(),
        mime_type: "image/png".into(), size: 7, is_inline: true, content_id: None, local_path: None, preview_data_url: None,
    };
    input.attachments.push(image.clone());
    let thread = db.upsert_message(input.clone()).unwrap();
    let version = db.get_thread_view(&thread, false).unwrap().unwrap().messages[0].body_version.unwrap();
    image.content_id = Some("screen@example.invalid".into());
    image.preview_data_url = Some("data:image/png;base64,Zml4dHVyZQ==".into());
    assert!(db.cache_inline_preview(&image, version).unwrap());
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(
        "CREATE TRIGGER detect_preview_rewrite BEFORE DELETE ON attachments
         WHEN OLD.preview_data_url IS NOT NULL
         BEGIN SELECT RAISE(ABORT,'flag change rewrote the cached preview'); END;",
    ).unwrap();
    input.is_unread = false;
    db.upsert_message(input.clone()).unwrap();
    raw.execute_batch("DROP TRIGGER detect_preview_rewrite;").unwrap();
    assert_eq!(db.get_message_body(&input.id, version).unwrap().unwrap().inline_previews[&image.id],
        image.preview_data_url.as_ref().unwrap().as_str());
    input.attachments[0].size += 1;
    db.upsert_message(input).unwrap();
    assert!(!db.cache_inline_preview(&image, version).unwrap());
    assert!(db.get_attachment_for_open(&image.id).unwrap().unwrap().0.preview_data_url.is_none());
    drop((db, raw));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn previously_cached_mislabeled_cid_images_display_without_downloading() {
    use crate::mail::{cache, mime::INLINE_PNG_FIXTURE};
    use base64::{engine::general_purpose::STANDARD, Engine};

    let root = scratch();
    let db = Database::open_in_memory().unwrap();
    let account = account(&db);
    let folder = db.upsert_folder(&account, "Inbox", "INBOX", "inbox", None, 1).unwrap();
    let mut input = source(&account, &folder, 1, "legacy-inline");
    input.html_body = "<img src=\"CID:one\"><img src=\"cid:two\"><img src=\"cid:fake\"><img src=\"cid:outside\">".into();
    let cache = root.join("attachments");
    let owned = cache.join(files::cache_key(&account)).join(files::cache_key(&input.id));
    std::fs::create_dir_all(&owned).unwrap();
    let png = STANDARD.decode(INLINE_PNG_FIXTURE).unwrap();
    for (cid, mime_type, path, bytes) in [
        ("one", "application/octet-stream", owned.join("1.PNG"), png.as_slice()),
        ("two", "application/png", owned.join("2.png"), png.as_slice()),
        ("fake", "application/octet-stream", owned.join("fake.png"), b"<svg/>".as_slice()),
        ("outside", "application/octet-stream", root.join("other.png"), png.as_slice()),
    ] {
        std::fs::write(&path, bytes).unwrap();
        input.attachments.push(AttachmentInfo {
            id: format!("{}:att:{cid}", input.id),
            message_id: input.id.clone(),
            filename: "logo.png".into(),
            mime_type: mime_type.into(),
            size: bytes.len() as i64,
            is_inline: true,
            content_id: Some(cid.into()),
            local_path: Some(path.to_string_lossy().into_owned()),
            preview_data_url: None,
        });
    }
    let message_id = input.id.clone();
    let thread = db.upsert_message(input).unwrap();
    let version = db.get_thread_view(&thread, false).unwrap().unwrap().messages[0].body_version.unwrap();
    let body = cache::read_body(&db, &cache, &message_id, version).await.unwrap().unwrap();
    assert_eq!(body.inline_previews.len(), 2);
    for cid in ["one", "two"] {
        assert_eq!(body.inline_previews[&format!("{message_id}:att:{cid}")], format!("data:image/png;base64,{INLINE_PNG_FIXTURE}"));
    }
    assert!(db.get_message_body(&message_id, version).unwrap().unwrap().inline_previews.is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn graph_reply_sends_only_after_confirmed_addresses_match_the_remote_draft() {
    let matching = Arc::new(AtomicBool::new(true));
    let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (draft_matches, deliveries) = (matching.clone(), sent.clone());
    let (base, task) = server(move |path, _| {
        if path == "/me/messages/original/createReply" {
            (201, json!({"id":"reply-draft"}))
        } else if path.starts_with("/me/messages/reply-draft?") {
            let recipient = |address: &str| json!({"emailAddress":{"address":address}});
            let to = if draft_matches.load(Ordering::SeqCst) { "to@example.invalid" } else { "other@example.invalid" };
            (200, json!({
                "isDraft": true, "toRecipients":[recipient(to)],
                "ccRecipients":[recipient("cc@example.invalid")],
                "bccRecipients":[recipient("private@example.invalid")],
            }))
        } else if path == "/me/messages/reply-draft/send" {
            deliveries.fetch_add(1, Ordering::SeqCst);
            (202, json!({}))
        } else {
            (404, json!({}))
        }
    }).await;
    let mut q = req("fixture");
    q.html_body = "<p>synthetic reply body</p>".repeat(512);
    let send = || graph::send_graph_reply_at(Via::General, &base, "fixture-token", "original", "Sender", "sender@example.invalid", &q);
    let accepted = send().await;
    assert_eq!(accepted.outcome, SendOutcome::Sent, "{}", accepted.detail);
    matching.store(false, Ordering::SeqCst);
    assert_eq!(send().await.outcome, SendOutcome::Failed);
    assert_eq!(sent.load(Ordering::SeqCst), 1);
    task.abort();
}

#[test]
fn outlook_oversize_attachment_stays_a_draft() {
    let db = Database::open_in_memory().unwrap();
    let id = account(&db);
    let mut outlook = db.get_account(&id).unwrap().unwrap();
    outlook.id = "fixture-outlook".into();
    outlook.provider = ProviderKind::Outlook;
    outlook.auth_method = AuthMethod::Oauth;
    db.insert_account(&outlook).unwrap();
    db.ensure_default_folders(&outlook.id).unwrap();
    let mut q = req(&outlook.id);
    q.attachments[0].data_base64 = "A".repeat(4_000_000);
    assert!(persist_draft(&db, q.clone(), Some(1)).unwrap_err().contains("3 MB"));
    assert!(persist_draft(&db, q, None).is_ok());
    assert!(db.claim_delivery(100).unwrap().is_none());
}
#[tokio::test]
async fn gmail_pages_retry_from_committed_history_and_delete() {
    let fail = Arc::new(AtomicBool::new(true));
    let toggle = fail.clone();
    let (base,srv)=server(move|path,_|{
        let id=path.split('?').next().unwrap().rsplit('/').next().unwrap();
        if path=="/labels"{(200,json!({"labels":[{"id":"Label_A","type":"user","name":"Projects"}]}))}
        else if path.starts_with("/profile"){(200,json!({"historyId":"100"}))}
        else if path.starts_with("/messages?") {
            if path.contains("pageToken=p2"){(200,json!({"messages":[{"id":"m45"}]}))}
            else{(200,json!({"messages":(0..45).map(|i|json!({"id":format!("m{i}")})).collect::<Vec<_>>(),"nextPageToken":"p2"}))}
        }else if path.starts_with("/history") {(200,json!({"historyId":"101","history":[{"messagesDeleted":[{"message":{"id":"m0"}}],"labelsAdded":[{"message":{"id":"m1"}}]}]}))}
        else if id=="m45"&&toggle.swap(false,Ordering::SeqCst){(503,json!({}))}
        else if id=="m0"&&!toggle.load(Ordering::SeqCst){(404,json!({}))}
        else{let labels=if id=="m1" && toggle.load(Ordering::SeqCst){vec!["INBOX","Label_A"]}else{vec!["INBOX"]};
            (200,json!({"id":id,"threadId":id,"labelIds":labels,"snippet":id,"payload":{"headers":[{"name":"Subject","value":id},{"name":"Reply-To","value":"\"Desk, Team\" <desk@example.invalid>, owner@example.invalid"}]}}))}
    }).await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    assert!(gmail::sync_gmail_at(&db, &a, "fixture-token", &base)
        .await
        .is_err());
    assert!(db.get_sync_cursor(&a, "gmail_history").unwrap().is_none());
    gmail::sync_gmail_at(&db, &a, "fixture-token", &base)
        .await
        .unwrap();
    assert_eq!(
        db.get_sync_cursor(&a, "gmail_history").unwrap().as_deref(),
        Some("100")
    );
    let msg = db.get_message_for_security(&format!("{a}:gmail:m45")).unwrap().unwrap();
    let reply_to = msg.reply_to.unwrap();
    assert_eq!(reply_to.len(), 2);
    assert_eq!(reply_to[0].name, "Desk, Team");
    assert_eq!(reply_to[0].email, "desk@example.invalid");
    assert_eq!(reply_to[1].email, "owner@example.invalid");
    gmail::sync_gmail_at(&db, &a, "fixture-token", &base)
        .await
        .unwrap();
    assert_eq!(
        db.get_sync_cursor(&a, "gmail_history").unwrap().as_deref(),
        Some("101")
    );
    assert!(db.remote_ids(&a, None, "gmail").unwrap().len() >= 45);
    assert!(db
        .get_message_for_security(&format!("{a}:gmail:m0"))
        .unwrap()
        .is_none());
    let folder = db
        .list_folders(Some(&a))
        .unwrap()
        .into_iter()
        .find(|f| f.remote_name == "Label_A")
        .unwrap();
    assert!(db
        .list_threads(Some(&a), "label", Some(&folder.id), false, false, 10, None)
        .unwrap()
        .is_empty());
    assert_eq!(folder.total_count, 0);
    srv.abort();
}
#[tokio::test]
async fn graph_consumes_nextlink_attachments_tombstones_and_failure() {
    let fail = Arc::new(AtomicBool::new(true));
    let toggle = fail.clone();
    let visits = Arc::new(Mutex::new(Vec::new()));
    let log = visits.clone();
    let (base,srv)=server(move|path,root|{
        log.lock().unwrap().push(path.to_owned());
        let m=|id:&str,att:bool|json!({"id":id,"conversationId":id,"subject":id,"body":{"contentType":"html","content":"hello"},"replyTo":[{"emailAddress":{"name":"Desk","address":"desk@example.invalid"}}],"hasAttachments":att});
        if path.contains("/attachments"){(200,json!({"value":[{"id":"attached","name":"report.pdf","size":4}]}))}
        else if path=="/p2"&&toggle.swap(false,Ordering::SeqCst){(503,json!({}))}
        else if path=="/p2"{(200,json!({"value":[m("two",true)],"@odata.deltaLink":format!("{root}/done")}))}
        else if path=="/done"{(200,json!({"value":[{"id":"one","@removed":{"reason":"deleted"}}],"@odata.deltaLink":format!("{root}/latest")}))}
        else{(200,json!({"value":[m("one",false)],"@odata.nextLink":format!("{root}/p2")}))}
    }).await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let f = format!("{a}:inbox");
    let sync = || graph::sync_graph_folder(&db, &a, "fixture-token", "inbox", &f, "inbox", &base);
    assert!(sync().await.is_err());
    assert!(db
        .get_sync_cursor(&a, "graph_delta:inbox")
        .unwrap()
        .is_none());
    assert_eq!(sync().await.unwrap(), 2);
    assert!(db
        .get_attachment_for_open(&format!("{a}:graph:two:att:attached"))
        .unwrap()
        .is_some());
    assert_eq!(sync().await.unwrap(), 0);
    assert!(db
        .get_message_for_security(&format!("{a}:graph:one"))
        .unwrap()
        .is_none());
    let msg = db.get_message_for_security(&format!("{a}:graph:two")).unwrap().unwrap();
    assert_eq!(msg.reply_to.unwrap()[0].email, "desk@example.invalid");
    assert!(visits.lock().unwrap().iter().any(|p| p.contains("replyTo")));
    assert!(visits.lock().unwrap().iter().any(|p| p == "/done"));
    srv.abort();
}

#[tokio::test]
async fn smtp_session_delivers_three_envelopes_and_private_headers_stay_out_of_data() {
    let (result, envelope, data, q, id) = smtp_transaction("250 queued\r\n", false).await;
    assert_eq!(result.outcome, SendOutcome::Sent);
    assert_eq!(envelope.len(), 3);
    for address in [&q.to[0], &q.cc[0], &q.bcc[0]] {
        assert!(envelope.iter().any(|r| r.contains(address)));
    }
    assert!(!data.contains(&q.bcc[0]));
    assert!(data.contains(&format!("Message-ID: {id}\r\n")), "{data}");
    assert!(data.contains("notes.txt"));
}

#[tokio::test]
async fn smtp_distinguishes_lost_confirmation_from_a_rejection_or_early_disconnect() {
    for (reply, early, expected) in [
        ("", false, SendOutcome::Uncertain),
        ("354 unexpected\r\n", false, SendOutcome::Uncertain),
        ("550 refused\r\n", false, SendOutcome::Failed),
        ("451 unavailable\r\n", false, SendOutcome::Failed),
        ("", true, SendOutcome::Failed),
    ] {
        let (result, _, data, _, _) = smtp_transaction(reply, early).await;
        assert_eq!(data.is_empty(), early);
        assert_eq!(result.outcome, expected, "{}", result.detail);
    }
}

async fn smtp_transaction(reply: &'static str, early: bool) -> (SendResponse, Vec<String>, String, ComposeRequest, &'static str) {
    use lettre::transport::smtp::{client::AsyncSmtpConnection, extension::ClientId};
    use tokio::io::{AsyncBufReadExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let capture = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let (rx, mut tx) = socket.into_split();
        let mut rx = BufReader::new(rx);
        tx.write_all(b"220 localhost test SMTP\r\n").await.unwrap();
        let mut recipients = Vec::new();
        let mut body = String::new();
        let mut data = false;
        loop {
            let mut line = String::new();
            assert!(rx.read_line(&mut line).await.unwrap() > 0);
            let reply = if data {
                if line != ".\r\n" {
                    body.push_str(&line);
                    continue;
                }
                tx.write_all(reply.as_bytes()).await.unwrap();
                if reply.starts_with("250 ") {
                    let mut quit = String::new();
                    rx.read_line(&mut quit).await.unwrap();
                    assert_eq!(quit, "QUIT\r\n");
                    // Close without sending 221. The accepted message must still be Sent.
                }
                break;
            } else if line.starts_with("EHLO") {
                "250 localhost\r\n"
            } else if line.starts_with("RCPT TO:") {
                recipients.push(line.trim().to_owned());
                "250 ok\r\n"
            } else if line.starts_with("DATA") {
                if early {
                    break;
                }
                data = true;
                "354 go ahead\r\n"
            } else {
                "250 ok\r\n"
            };
            tx.write_all(reply.as_bytes()).await.unwrap();
        }
        (recipients, body)
    });
    let q = req("fixture");
    let mut message = smtp::build_rfc5322_message("Sender", "sender@example.invalid", &q).unwrap();
    let id = "<ba6e8195-73ae-4051-b540-25fab878c3c1@waftmail.local>";
    smtp::identify_message(&mut message, id, 1_760_000_000_000);
    let connection = AsyncSmtpConnection::connect_tokio1(
        ("127.0.0.1", port), Some(std::time::Duration::from_secs(5)), &ClientId::default(), None, None,
    ).await.unwrap();
    let result = smtp::deliver_smtp(connection, message).await;
    let (envelope, data) = capture.await.unwrap();
    (result, envelope, data, q, id)
}

#[tokio::test]
async fn oauth_send_requests_preserve_blind_only_delivery_and_unknown_outcomes() {
    use base64::Engine;
    use tokio::io::{AsyncBufReadExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let capture = tokio::spawn(async move {
        let mut sent = Vec::new();
        for code in [200, 202, 503] {
            let (socket, _) = listener.accept().await.unwrap();
            let (rx, mut tx) = socket.into_split();
            let mut rx = BufReader::new(rx);
            let mut n = None;
            let mut auth = false;
            loop {
                let mut line = String::new();
                assert!(rx.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                let header = line.trim().to_ascii_lowercase();
                if let Some(v) = header.strip_prefix("content-length:") {
                    n = Some(v.trim().parse::<usize>().unwrap());
                }
                auth |= header == "authorization: bearer fixture-token";
            }
            assert!(auth);
            let mut buf = vec![0; n.unwrap()];
            rx.read_exact(&mut buf).await.unwrap();
            sent.push(serde_json::from_slice::<Value>(&buf).unwrap());
            tx.write_all(
                format!(
                    "HTTP/1.1 {code} Response\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        }
        sent
    });
    let mut q = req("fixture");
    q.to.clear();
    q.cc.clear();
    assert_eq!(
        gmail::send_gmail_at(
            Via::General,
            &base,
            "fixture-token",
            "Sender",
            "sender@example.invalid",
            &q,
            Some("gmail-fixture-thread"),
        )
        .await
        .outcome,
        SendOutcome::Sent
    );
    assert_eq!(
        graph::send_graph_at(Via::General, &base, "fixture-token", &q)
            .await
            .outcome,
        SendOutcome::Sent
    );
    assert_eq!(
        graph::send_graph_at(Via::General, &base, "fixture-token", &q)
            .await
            .outcome,
        SendOutcome::Uncertain
    );
    let requests = capture.await.unwrap();
    assert_eq!(requests[0]["threadId"], "gmail-fixture-thread");
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(requests[0]["raw"].as_str().unwrap())
        .unwrap();
    assert!(String::from_utf8(bytes)
        .unwrap()
        .contains("Bcc: private@example.invalid"));
    let msg = &requests[1]["message"];
    assert_eq!(msg["toRecipients"], json!([]));
    assert_eq!(msg["bccRecipients"][0]["emailAddress"]["address"], q.bcc[0]);
}

#[test]
fn normal_remote_images_are_enabled_by_default_and_saved_blocking_is_respected() {
    let db = Database::open_in_memory().unwrap();
    let mut settings = db.get_settings().unwrap();
    assert!(!settings.block_remote_images);
    assert!(settings.block_trackers);
    settings.block_remote_images = true;
    settings.theme = "dark".into();
    db.save_settings(&settings).unwrap();
    assert!(db.get_settings().unwrap().block_remote_images);

    let mut legacy = serde_json::to_value(settings).unwrap();
    legacy.as_object_mut().unwrap().remove("blockRemoteImages");
    let restored: AppSettings = serde_json::from_value(legacy).unwrap();
    assert!(!restored.block_remote_images);
    assert!(restored.block_trackers);
    assert_eq!(restored.theme, "dark");
}

#[test]
fn ai_reply_choices_are_optional_and_survive_a_save() {
    // Settings written before AI reply choices existed still load, with the built-in choices.
    let legacy = serde_json::to_value(AppSettings::default()).unwrap();
    assert!(legacy.get("aiReply").is_none());
    let mut settings: AppSettings = serde_json::from_value(legacy).unwrap();
    assert_eq!(settings.ai_reply, None);

    settings.ai_reply = Some(crate::models::AiReplySettings {
        quick_replies: vec![crate::models::AiReplyPreset {
            id: "custom-1".into(),
            label: "约时间".into(),
            prompt: "提出下周二或周三下午两个可选时间".into(),
        }],
        tones: vec![],
        default_tone: "concise".into(),
        guidance: "落款写：张三".into(),
    });
    let db = Database::open_in_memory().unwrap();
    db.save_settings(&settings).unwrap();
    assert_eq!(db.get_settings().unwrap().ai_reply, settings.ai_reply);
}

#[test]
fn interface_language_defaults_for_legacy_settings_and_round_trips() {
    let mut legacy = serde_json::to_value(AppSettings::default()).unwrap();
    legacy.as_object_mut().unwrap().remove("language");
    legacy["theme"] = json!("dark");
    let mut settings: AppSettings = serde_json::from_value(legacy).unwrap();
    assert_eq!(settings.language, "zh-CN");
    assert_eq!(settings.theme, "dark");

    let db = Database::open_in_memory().unwrap();
    settings.language = "zh-Hant".into();
    db.save_settings(&settings).unwrap();
    let restored = db.get_settings().unwrap();
    assert_eq!(restored.language, "zh-Hant");
    assert_eq!(restored.theme, "dark");
}

#[test]
fn installer_language_initializes_settings_once() {
    let db = Database::open_in_memory().unwrap();
    db.initialize_ui_language("zh-CN").unwrap();
    let mut settings = db.get_settings().unwrap();
    assert_eq!(settings.language, "zh-CN");

    settings.language = "en".into();
    settings.theme = "dark".into();
    db.save_settings(&settings).unwrap();
    db.initialize_ui_language("zh-Hant").unwrap();
    let saved = db.get_settings().unwrap();
    assert_eq!(saved.language, "en");
    assert_eq!(saved.theme, "dark");
}

#[test]
fn first_run_leaves_the_interface_language_to_the_system_and_keeps_it_once_saved() {
    let db = Database::open_in_memory().unwrap();
    // Nothing saved yet: no language is imposed, so the window adopts the system one.
    let fresh = db.get_settings().unwrap();
    assert_eq!(fresh.language, "");
    assert_eq!(fresh.theme, "system");

    db.save_settings(&AppSettings { language: "ja".into(), ..fresh }).unwrap();
    assert_eq!(db.get_settings().unwrap().language, "ja");

    // Saved before the language existed: those windows were Simplified Chinese.
    let legacy = json!({
        "theme": "light", "listDensity": "card", "shortcutPreset": "modern",
        "blockTrackers": true, "darkenMessages": true, "sendDelaySeconds": 5,
        "markReadOnOpen": true, "archiveAfterReply": false, "confirmBeforeTrash": false,
        "textZoom": 1.0
    });
    let dir = scratch();
    let path = dir.join("legacy-settings.sqlite");
    drop(Database::open(&path).unwrap());
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute(
        "INSERT INTO kv_settings (key, value_json) VALUES ('app_settings', ?1)",
        [legacy.to_string()],
    )
    .unwrap();
    drop(raw);
    let restored = Database::open(&path).unwrap().get_settings().unwrap();
    assert_eq!(restored.language, "zh-CN");
    assert_eq!(restored.theme, "light");
    assert!(!restored.auto_extract_todos);
    assert_eq!(restored.todo_scan_hours, 48);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn translation_follows_the_interface_language_until_a_target_is_chosen() {
    let db = Database::open_in_memory().unwrap();
    let fresh = db.get_translation_config().unwrap();
    assert_eq!(fresh.target_language, "");
    assert_eq!(fresh.auto_translate, "manual");
    assert_eq!(fresh.provider, "google");
    for (ui, target) in [
        ("zh-CN", "zh-CN"),
        ("zh-Hant", "zh-TW"),
        ("en", "en"),
        ("ja", "ja"),
        ("fr", "fr"),
        ("es", "es"),
        ("", "en"),
    ] {
        assert_eq!(fresh.effective_target_language(ui), target, "interface {ui:?}");
    }
    assert_eq!(effective_translation_target("auto", "ja"), "ja");
    assert_eq!(effective_translation_target(" fr ", "ja"), "fr");

    // A target the user picked stays put when the interface language changes.
    let chosen = TranslationConfig {
        target_language: "de".into(),
        auto_translate: "always".into(),
        ..fresh
    };
    db.save_translation_config(&chosen).unwrap();
    let restored = db.get_translation_config().unwrap();
    assert_eq!(restored.target_language, "de");
    assert_eq!(restored.auto_translate, "always");
    assert_eq!(restored.effective_target_language("en"), "de");

    // A saved banner preference becomes manual without changing the target or provider.
    db.save_translation_config(&TranslationConfig {
        auto_translate: "suggest".into(),
        ..chosen
    }).unwrap();
    let previous_banner = db.get_translation_config().unwrap();
    assert_eq!(previous_banner.auto_translate, "manual");
    assert_eq!(previous_banner.target_language, "de");
    assert_eq!(previous_banner.provider, restored.provider);

    // Configurations saved by older versions keep their explicit target and manual mode.
    let old: TranslationConfig = serde_json::from_value(json!({
        "provider": "deepl", "targetLanguage": "zh-CN", "autoTranslate": "manual",
        "deeplEndpoint": "", "microsoftRegion": "global", "customBaseUrl": "",
        "customModel": "", "hasApiKey": false
    }))
    .unwrap();
    assert_eq!(old.target_language, "zh-CN");
    assert_eq!(old.auto_translate, "manual");
    assert_eq!(old.effective_target_language("en"), "zh-CN");

    // A configuration without the newer fields still loads instead of resetting everything.
    let partial: TranslationConfig =
        serde_json::from_value(json!({ "provider": "microsoft", "hasApiKey": false })).unwrap();
    assert_eq!(partial.provider, "microsoft");
    assert_eq!(partial.target_language, "");
    assert_eq!(partial.auto_translate, "manual");
    assert_eq!(partial.microsoft_region, "global");

    let request: SaveTranslationConfigRequest =
        serde_json::from_value(json!({ "provider": "google" })).unwrap();
    assert_eq!(request.target_language, "");
    assert_eq!(request.auto_translate, "manual");
}

#[test]
fn upgrading_mailboxes_restores_automatic_images_after_the_old_blocking_migration() {
    let dir = scratch();
    let settings = AppSettings {
        block_remote_images: true,
        block_trackers: false,
        theme: "dark".into(),
        ..AppSettings::default()
    };
    for version in [2, 3, 4] {
        let path = dir.join(format!("legacy-v{version}.sqlite"));
        let db = Database::open(&path).unwrap();
        db.save_settings(&settings).unwrap();
        drop(db);

        let raw = rusqlite::Connection::open(&path).unwrap();
        if version == 2 {
            raw.execute_batch("ALTER TABLE message_bodies DROP COLUMN body_version;")
                .unwrap();
        }
        raw.pragma_update(None, "user_version", version).unwrap();
        drop(raw);

        let db = Database::open(&path).unwrap();
        let mut expected = serde_json::to_value(&settings).unwrap();
        expected["blockRemoteImages"] = json!(version == 2);
        assert_eq!(
            serde_json::to_value(db.get_settings().unwrap()).unwrap(),
            expected,
            "upgraded from schema {version}"
        );

        db.save_settings(&settings).unwrap();
        drop(db);
        let reopened = Database::open(&path).unwrap();
        assert!(reopened.get_settings().unwrap().block_remote_images);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cached_otp_migration_updates_messages_and_thread_summaries_atomically() {
    let dir = scratch();
    let path = dir.join("legacy-otp.sqlite");
    let db = Database::open(&path).unwrap();
    let account = account(&db);
    let inbox = format!("{account}:inbox");
    let mut notice = source(&account, &inbox, 10, "Security change notice");
    notice.text_body = "https://example.invalid/help/two-factor\n4711 Example Street".into();
    let notice_thread = db.upsert_message(notice.clone()).unwrap();

    let mut code = source(&account, &inbox, 11, "Your login code is 053192");
    code.provider_thread_id = Some("login".into());
    let login_thread = db.upsert_message(code).unwrap();
    let mut follow_up = source(&account, &inbox, 12, "New login notice");
    follow_up.provider_thread_id = Some("login".into());
    follow_up.date = 200;
    follow_up.text_body =
        "Time: 2026-10-30 12:34:56 +0000. Two-factor authentication was used.".into();
    assert_eq!(db.upsert_message(follow_up.clone()).unwrap(), login_thread);
    let mut spam = source(&account, &inbox, 13, "Your login code is 948162");
    spam.provider_thread_id = Some("login".into());
    spam.date = 300;
    spam.is_spam = true;
    spam.in_inbox = false;
    assert_eq!(db.upsert_message(spam).unwrap(), login_thread);

    db.save_settings(&AppSettings {
        block_remote_images: true,
        ..AppSettings::default()
    })
    .unwrap();
    drop(db);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let schema_version = conn
        .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
        .unwrap();
    for (message, thread, incorrect_code) in [
        (&notice.id, &notice_thread, "4711"),
        (&follow_up.id, &login_thread, "0000"),
    ] {
        conn.execute(
            "UPDATE messages SET otp_code=?2 WHERE id=?1",
            [message, incorrect_code],
        )
        .unwrap();
        conn.execute(
            "UPDATE threads SET otp_code=?2 WHERE id=?1",
            [thread, incorrect_code],
        )
        .unwrap();
    }
    conn.execute_batch(
        "DELETE FROM kv_settings WHERE key = 'otp_ruleset_version';
         CREATE TRIGGER fail_otp_upgrade BEFORE UPDATE OF otp_code ON threads
         BEGIN SELECT RAISE(ABORT, 'interrupted OTP upgrade'); END;",
    )
    .unwrap();
    assert!(Database::open(&path).is_err());
    assert_eq!(
        conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        schema_version,
    );
    assert_eq!(
        conn.query_row(
            "SELECT otp_code FROM messages WHERE id=?1",
            [&notice.id],
            |row| row.get::<_, String>(0),
        )
        .unwrap(),
        "4711",
    );
    assert!(!conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM kv_settings WHERE key = 'otp_ruleset_version')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .unwrap());
    conn.execute_batch("DROP TRIGGER fail_otp_upgrade").unwrap();
    drop(conn);

    for _ in 0..2 {
        let db = Database::open(&path).unwrap();
        let detail = db.get_thread_detail(&notice_thread).unwrap().unwrap();
        assert_eq!(detail.summary.otp_code, None);
        assert_eq!(detail.messages[0].otp_code, None);
        assert_eq!(detail.messages[0].text_body, notice.text_body);
        let detail = db.get_thread_detail(&login_thread).unwrap().unwrap();
        assert_eq!(detail.summary.otp_code.as_deref(), Some("053192"));
        assert!(detail
            .messages
            .iter()
            .any(|message| message.otp_code.as_deref() == Some("053192")));
        let updated = detail
            .messages
            .iter()
            .find(|message| message.id == follow_up.id)
            .unwrap();
        assert_eq!(updated.otp_code, None);
        assert!(db.get_settings().unwrap().block_remote_images);
    }
    let conn = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        schema_version,
    );
    drop(conn);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn multilingual_otp_reappears_in_already_downloaded_mail_after_a_rules_upgrade() {
    let dir = scratch();
    let path = dir.join("localized-cached-otp.sqlite");
    let db = crate::open_startup_database(&path).unwrap_or_else(|e| panic!("{}", e.detail));
    let account = account(&db);
    let inbox = format!("{account}:inbox");
    let mut cached = Vec::new();
    for (epoch, subject, text, expected) in [
        (81, "メールアドレスの確認", "認証コードは０５２１９３です。", "052193"),
        (82, "Validation de l’adresse e-mail", "Code de sécurité : 042816", "042816"),
        (83, "Verificar el correo", "Código de verificación: 032971", "032971"),
    ] {
        let mut mail = source(&account, &inbox, epoch, subject);
        mail.text_body = text.into();
        let thread_id = db.upsert_message(mail.clone()).unwrap();
        cached.push((mail.id, thread_id, expected));
    }
    drop(db);
    let conn = rusqlite::Connection::open(&path).unwrap();
    for (id, thread, _) in &cached {
        conn.execute("UPDATE messages SET otp_code=NULL WHERE id=?1", [id]).unwrap();
        conn.execute("UPDATE threads SET otp_code=NULL WHERE id=?1", [thread]).unwrap();
    }
    conn.execute(
        "UPDATE kv_settings SET value_json='6' WHERE key='security_ruleset_version'",
        [],
    ).unwrap();
    drop(conn);

    let db = crate::open_startup_database(&path).unwrap_or_else(|e| panic!("{}", e.detail));
    db.local_verdict(&cached[0].0).unwrap();
    let mut cursor = String::new();
    while let Some(next) = db.backfill_security_batch(&cursor).unwrap() {
        cursor = next;
    }
    for (id, thread, expected) in cached {
        let detail = db.get_thread_detail(&thread).unwrap().unwrap();
        assert_eq!(detail.summary.otp_code.as_deref(), Some(expected));
        let mail = detail.messages.iter().find(|mail| mail.id == id).unwrap();
        assert_eq!(mail.otp_code.as_deref(), Some(expected));
    }
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn migrating_old_mail_rebuilds_references_and_search_without_losing_drafts() {
    let dir = scratch();
    let path = dir.join("legacy.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let sent = format!("{a}:sent");
    let original = db.upsert_message(source(&a, &inbox, 9, "first")).unwrap();
    let q = req(&a);
    let draft = persist_draft(&db, q, None).unwrap();
    db.save_settings(&AppSettings { block_remote_images: false, ..AppSettings::default() }).unwrap();
    drop(db);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("ALTER TABLE messages DROP COLUMN reply_to_json; ALTER TABLE message_bodies DROP COLUMN body_version; DROP TRIGGER remove_search_row; DROP TRIGGER remove_thread_refs; DROP TABLE search_keys; PRAGMA user_version=0;
        INSERT INTO message_search(message_id,thread_id,account_id,subject) SELECT message_id,thread_id,account_id,subject FROM message_search LIMIT 1;
        INSERT INTO message_search(message_id,thread_id) VALUES ('absent','stale');").unwrap();
    raw.execute(
        "INSERT INTO message_references VALUES (?1,'second@example.invalid',?2)",
        rusqlite::params![a, original],
    )
    .unwrap();
    drop(raw);
    let db = Database::open(&path).unwrap();
    assert!(!db.get_settings().unwrap().block_remote_images);
    let first = db.upsert_message(source(&a, &inbox, 9, "first")).unwrap();
    let second = db.upsert_message(source(&a, &sent, 9, "second")).unwrap();
    assert_ne!(first, second);
    assert_eq!(
        db.get_thread_detail(&first).unwrap().unwrap().messages[0].subject,
        "first"
    );
    assert_eq!(
        db.draft_request(&draft).unwrap().unwrap().attachments[0].data_base64,
        "aGVsbG8="
    );
    drop(db);
    let conn = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT count(*)-count(distinct message_id) FROM message_search",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM message_search WHERE message_id='absent'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    drop(conn);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn queue_orders_related_operations_and_keeps_other_mail_usable() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let t = db.upsert_message(source(&a, &inbox, 10, "one")).unwrap();
    let other = db
        .upsert_message(source(&a, &format!("{a}:sent"), 10, "two"))
        .unwrap();
    let enqueue = |id: &str, action: &str| {
        db.mutate_threads(&ThreadMutationRequest {
            thread_ids: vec![id.to_owned()],
            action: action.into(),
            target_folder_id: None,
            snooze_until: None,
        })
        .unwrap()
        .remove(0)
    };
    let oldest = enqueue(&t, "read");
    db.fail_pending_op(&oldest.op_id, "offline").unwrap();
    let newer = enqueue(&t, "unread");
    let separate = enqueue(&other, "star");
    let due = db.list_due_pending_ops(&a).unwrap();
    assert!(due.iter().any(|o| o.op_id == separate.op_id));
    assert!(due.iter().all(|o| o.op_id != newer.op_id));
    db.dismiss_review_op(&oldest.op_id).unwrap();
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 3);
    db.mark_op_for_review(&oldest.op_id, "folder changed")
        .unwrap();
    let review = db.sync_review_items().unwrap().remove(0);
    assert_eq!(
        (review.subject.as_str(), review.action.as_str()),
        ("one", "read")
    );
    assert!(db
        .list_due_pending_ops(&a)
        .unwrap()
        .iter()
        .any(|o| o.op_id == newer.op_id));
    db.mark_op_for_review(&oldest.op_id, crate::mail::imap::MOVE_OUTCOME_UNKNOWN)
        .unwrap();
    let due = db.list_due_pending_ops(&a).unwrap();
    assert!(due.iter().all(|op| op.op_id != newer.op_id));
    assert!(due.iter().any(|op| op.op_id == separate.op_id));
    assert_eq!(db.removal_counts(&a).unwrap(), [0, 0, 3]);
    db.dismiss_review_op(&oldest.op_id).unwrap();
    assert!(db.sync_review_items().unwrap().is_empty());
    let mut draft = req(&a);
    draft.draft_id = Some("draft:scheduled".into());
    persist_draft(&db, draft.clone(), Some(600)).unwrap();
    assert_eq!(db.next_delivery_at().unwrap(), Some(600));
    assert_eq!(db.removal_counts(&a).unwrap(), [0, 1, 2]);
    db.edit_draft("draft:scheduled", false).unwrap();
    assert_eq!(db.next_delivery_at().unwrap(), None);
    assert_eq!(db.removal_counts(&a).unwrap(), [1, 0, 2]);
}

#[tokio::test]
async fn graph_only_advances_notification_checkpoint_after_the_last_inbox_page() {
    let round = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server_round = round.clone();
    let (base, srv) = server(move |path, base| {
        let n = server_round.load(Ordering::Relaxed);
        if path.starts_with("/me/mailFolders/inbox?") { return (200, json!({"id":"in"})); }
        if path.starts_with("/me/mailFolders?") {
            return (200, json!({"value":[{"id":"bad","displayName":"Other"},{"id":"in","displayName":"Inbox"}]}));
        }
        if path.starts_with("/me/mailFolders/in/messages/delta") || path == "/inbox-delta" {
            let mail = json!({"id":format!("mail-{n}"), "conversationId":format!("c-{n}"),"subject":"Synthetic",
                "isRead":false,"receivedDateTime":chrono::Utc::now().to_rfc3339(),"body":{"contentType":"text","content":"Fixture"}});
            return if n == 0 {
                (200, json!({"value":[mail],"@odata.nextLink":format!("{base}/broken-page")}))
            } else {
                (200, json!({"value":[mail],"@odata.deltaLink":format!("{base}/inbox-delta")}))
            };
        }
        if path.contains("/messages/delta") || path == "/broken-page" { (500, json!({})) } else { (404, json!({})) }
    }).await;
    let db = Database::open_in_memory().unwrap();
    let account = crate::perf_tests::add_account(&db, "graph-notifications");
    for n in 0..3 {
        round.store(n, Ordering::Relaxed);
        let tracked = db.track_sync_changes(&account).track_inbox_notifications(&account, None);
        assert!(graph::sync_graph_folders_at(&tracked, &account, "fixture-token", &base).await.is_err());
        assert_eq!(db.get_sync_cursor(&account, "inbox_notification_round").unwrap().as_deref() == Some("initial"), n == 0);
        assert_eq!(tracked.take_new_inbox_count(), usize::from(n == 2));
    }
    srv.abort();
}

#[tokio::test]
async fn graph_discovers_paged_and_nested_folders_and_resets_expired_delta() {
    let (base,srv)=server(|path,base|{
        if path.contains("/messages/delta"){
            let id=path.split('/').nth(3).unwrap();
            (200,json!({"value":[{"id":id,"conversationId":id,"subject":id,"body":{"contentType":"text","content":"hello"}}],"@odata.deltaLink":format!("{base}/done-{id}")}))
        }else if path=="/expired"{(410,json!({}))}
        else if path=="/expired-coded"{(400,json!({"error":{"code":"SyncStateNotFound"}}))}
        else if path=="/unrelated-error"{(404,json!({"error":{"code":"ErrorItemNotFound"}}))}
        else if path.starts_with("/done-"){(200,json!({"value":[],"@odata.deltaLink":format!("{base}{path}")}))}
        else if path.contains("/childFolders"){(200,json!({"value":[{"id":"leaf","displayName":"Nested","childFolderCount":0}]}))}
        else if path.starts_with("/me/mailFolders?"){(200,json!({"value":[{"id":"in","displayName":"Inbox","childFolderCount":0}],"@odata.nextLink":format!("{base}/folders2")}))}
        else if path=="/folders2"{(200,json!({"value":[{"id":"parent","displayName":"Projects","childFolderCount":1}]}))}
        else if path.starts_with("/me/mailFolders/inbox?"){(200,json!({"id":"in"}))}
        else{(404,json!({}))}
    }).await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let old = db
        .upsert_folder(&a, "Old folder", "gone", "label", None, 50)
        .unwrap();
    let mut old_message = source(&a, &old, 9, "old");
    old_message.id = format!("{a}:graph:old");
    old_message.remote_uid = None;
    db.upsert_message(old_message).unwrap();
    db.set_sync_cursor(&a, "graph_delta:gone", &format!("{base}/gone-before"))
        .unwrap();
    db.set_sync_cursor(&a, "graph_delta:in", &format!("{base}/expired"))
        .unwrap();
    assert_eq!(
        graph::sync_graph_folders_at(&db, &a, "fixture-token", &base)
            .await
            .unwrap(),
        3
    );
    let folder = db
        .list_folders(Some(&a))
        .unwrap()
        .into_iter()
        .find(|f| f.name == "Nested")
        .unwrap();
    assert_eq!(folder.path_segments.as_ref().unwrap(), &["Projects", "Nested"]);
    assert_eq!(folder.total_count, 1);
    assert!(db
        .get_message_for_security(&format!("{a}:graph:leaf"))
        .unwrap()
        .is_some());
    assert!(db
        .get_message_for_security(&format!("{a}:graph:old"))
        .unwrap()
        .is_none());
    assert!(db
        .get_sync_cursor(&a, "graph_delta:gone")
        .unwrap()
        .is_none());
    db.set_sync_cursor(&a, "graph_delta:in", &format!("{base}/expired-coded"))
        .unwrap();
    graph::sync_graph_folders_at(&db, &a, "fixture-token", &base)
        .await
        .unwrap();
    assert_eq!(
        db.get_sync_cursor(&a, "graph_delta:in").unwrap(),
        Some(format!("{base}/done-in"))
    );
    let still_saved = format!("{base}/unrelated-error");
    db.set_sync_cursor(&a, "graph_delta:in", &still_saved).unwrap();
    assert!(graph::sync_graph_folders_at(&db, &a, "fixture-token", &base).await.is_err());
    assert_eq!(db.get_sync_cursor(&a, "graph_delta:in").unwrap(), Some(still_saved));
    srv.abort();
}

#[test]
fn folder_counts_match_independent_per_folder_queries() {
    let dir = scratch();
    let path = dir.join("counts.sqlite");
    if let Some(input) = std::env::var_os("WAFTMAIL_FOLDER_FIXTURE") {
        std::fs::copy(input, &path).unwrap();
    }
    let db = Database::open(&path).unwrap();
    db.seed_demo_if_empty().unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let folders = db.list_folders(None).unwrap();
    for f in &folders {
        let predicate = match f.role.as_str() {
            "inbox" => "in_inbox AND NOT is_trash AND NOT is_spam AND snooze_until IS NULL",
            "starred" => "is_starred AND NOT is_trash AND NOT is_spam",
            "snoozed" => "snooze_until IS NOT NULL AND NOT is_trash AND NOT is_spam",
            "sent" => "is_sent AND NOT is_trash AND NOT is_spam",
            "drafts" => "is_draft AND NOT is_trash AND NOT is_spam",
            "archive" => "is_archived AND NOT is_trash AND NOT is_spam",
            "spam" => "is_spam AND NOT is_trash",
            "trash" => "is_trash",
            "label" => "NOT is_trash AND NOT is_spam AND (
                (folder_id=:folder AND NOT is_archived)
                OR EXISTS(SELECT 1 FROM messages m WHERE m.thread_id=threads.id AND m.folder_id=:folder
                    AND m.remote_uid IS NOT NULL AND m.in_inbox=0 AND m.is_trash=0 AND m.is_spam=0)
                OR EXISTS(SELECT 1 FROM folders f JOIN message_labels l ON l.label=f.remote_name
                    JOIN messages m ON m.id=l.message_id AND m.account_id=f.account_id
                    WHERE f.id=:folder AND m.thread_id=threads.id AND m.is_trash=0 AND m.is_spam=0))",
            _ => "folder_id=:folder AND NOT is_archived AND NOT is_trash AND NOT is_spam",
        };
        let sql=format!("SELECT COALESCE(SUM(is_unread),0),COUNT(*) FROM threads WHERE account_id=:account AND {predicate}");
        let mut q = conn.prepare(&sql).unwrap();
        let mut params: Vec<(&str, &dyn rusqlite::ToSql)> = vec![(":account", &f.account_id)];
        if predicate.contains(":folder") {
            params.push((":folder", &f.id));
        }
        let reference: (i64, i64) = q
            .query_row(params.as_slice(), |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(
            (f.unread_count, f.total_count),
            reference,
            "folder {}",
            f.name
        );
    }
    let thread_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM threads", [], |r| r.get(0))
        .unwrap();
    let version: String = conn
        .query_row("SELECT sqlite_version()", [], |r| r.get(0))
        .unwrap();
    let times: Vec<_> = (0..9)
        .map(|_| {
            let started = std::time::Instant::now();
            std::hint::black_box(db.list_folders(None).unwrap());
            started.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    println!(
        "folder-counts {}",
        json!({"threads":thread_count,"folders":folders.len(),"sqlite":version,"warmMs":times})
    );
    drop(conn);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn custom_folder_membership_is_independent_of_archive_reply_order() {
    for (filed_at, archived_at) in [(1, 2), (2, 1)] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let folder = db.upsert_catalog_folder(&a, "Test", "Test", "label", None, 20, Some(false), None).unwrap();
        let mut archived = source(&a, &format!("{a}:archive"), 7, "archived");
        archived.in_inbox = false;
        archived.date = archived_at;
        let thread = db.upsert_message(archived).unwrap();
        let mut filed = source(&a, &folder, 7, "filed");
        filed.in_inbox = false;
        filed.date = filed_at;
        filed.in_reply_to = "<archived@example.invalid>".into();
        assert_eq!(db.upsert_message(filed).unwrap(), thread);
        assert_eq!(listed(&db, &a, "label", Some(&folder)), [thread]);
        let item = db.list_folders(Some(&a)).unwrap().into_iter().find(|item| item.id == folder).unwrap();
        assert_eq!(item.total_count, 1);
    }
}

#[test]
fn custom_folder_lists_a_split_conversation_once_and_tracks_moves_and_undo() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = db.upsert_catalog_folder(&a, "测试", "其他文件夹/测试", "label", None, 20, Some(false), None).unwrap();
    let other = db.upsert_catalog_folder(&a, "Other", "Other", "label", None, 21, Some(false), None).unwrap();
    let mut latest = source(&a, &format!("{a}:inbox"), 7, "latest");
    latest.provider_thread_id = Some("discussion".into());
    let thread = db.upsert_message(latest).unwrap();
    for uid in [7, 8] {
        let mut reply = source(&a, &folder, 7, &format!("reply-{uid}"));
        reply.id = format!("{a}:reply-{uid}");
        reply.provider_msg_id = Some(reply.id.clone());
        reply.remote_uid = Some(uid);
        reply.provider_thread_id = Some("discussion".into());
        reply.date = uid;
        reply.in_inbox = false;
        assert_eq!(db.upsert_message(reply).unwrap(), thread);
    }
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 3);
    let check = |id: &str, visible: bool| {
        let rows = listed(&db, &a, "label", Some(id));
        assert_eq!(rows.len(), usize::from(visible));
        assert!(rows.iter().all(|row| row == &thread));
        let item = db.list_folders(Some(&a)).unwrap().into_iter().find(|item| item.id == id).unwrap();
        assert_eq!((item.unread_count, item.total_count), (i64::from(visible), i64::from(visible)));
    };
    check(&folder, true);
    for action in ["archive", "move"] {
        let token = db.move_with_undo(&ThreadMutationRequest {
            thread_ids: vec![thread.clone()], action: action.into(),
            target_folder_id: (action == "move").then(|| other.clone()), snooze_until: None,
        }, false).unwrap();
        check(&folder, false);
        check(&other, action == "move");
        db.undo_moves(&[token]).unwrap().unwrap();
        check(&folder, true);
        check(&other, false);
    }
}

#[tokio::test]
async fn gmail_incremental_history_keeps_all_46_additions_and_recovers_an_expired_cursor() {
    let fail = Arc::new(AtomicBool::new(true));
    let pending = fail.clone();
    let (base,srv)=server(move |path,_|{
        let msg_id=path.split('?').next().unwrap().rsplit('/').next().unwrap();
        if path=="/labels" {(200,json!({"labels":[]}))}
        else if path.contains("startHistoryId=20"){(404,json!({}))}
        else if path.starts_with("/history") {
            let next=path.contains("pageToken=second");let range=if next {43..46}else{0..43};
            let mut page=json!({"historyId":"20","history":[{"messagesAdded":range.map(|i|json!({"message":{"id":format!("m{i}")}})).collect::<Vec<_>>()}]});
            if !next {page["nextPageToken"]=json!("second");}(200,page)
        }else if path=="/profile"{(200,json!({"historyId":"30"}))}
        else if path.starts_with("/messages?"){(200,json!({"messages":[{"id":"m45"}]}))}
        else if msg_id=="m44" && pending.swap(false,Ordering::SeqCst){(503,json!({}))}
        else{(200,json!({"id":msg_id,"threadId":msg_id,"labelIds":["INBOX"],"payload":{"headers":[{"name":"Subject","value":msg_id}]}}))}
    }).await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    db.set_sync_cursor(&a, "gmail_history", "10").unwrap();
    let sync = || gmail::sync_gmail_at(&db, &a, "fixture-token", &base);
    assert!(sync().await.is_err());
    assert_eq!(
        db.get_sync_cursor(&a, "gmail_history").unwrap().as_deref(),
        Some("10")
    );
    assert_eq!(sync().await.unwrap(), 46);
    assert_eq!(db.remote_ids(&a, None, "gmail").unwrap().len(), 46);
    assert_eq!(
        db.get_sync_cursor(&a, "gmail_history").unwrap().as_deref(),
        Some("20")
    );
    assert_eq!(sync().await.unwrap(), 1);
    assert_eq!(
        db.remote_ids(&a, None, "gmail").unwrap(),
        ["m45".to_owned()].into_iter().collect()
    );
    assert_eq!(
        db.get_sync_cursor(&a, "gmail_history").unwrap().as_deref(),
        Some("30")
    );
    srv.abort();
}

#[tokio::test]
async fn gmail_first_sync_resumes_without_downloading_stored_mail_again() {
    let broken = Arc::new(AtomicBool::new(true));
    let fail = broken.clone();
    let fetched = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = fetched.clone();
    let (base, srv) = server(move |path, _| {
        let id = path
            .split('?')
            .next()
            .unwrap()
            .rsplit('/')
            .next()
            .unwrap()
            .to_owned();
        if path == "/labels" {
            (200, json!({"labels": []}))
        } else if path.starts_with("/profile") {
            (200, json!({"historyId": "7"}))
        } else if path.starts_with("/messages?") {
            if path.contains("pageToken=p2") {
                (200, json!({"messages": [{"id": "last"}]}))
            } else {
                let page: Vec<_> = (0..30).map(|i| json!({"id": format!("m{i}")})).collect();
                (200, json!({"messages": page, "nextPageToken": "p2"}))
            }
        } else {
            log.lock().unwrap().push(id.clone());
            if id == "last" && fail.swap(false, Ordering::SeqCst) {
                (503, json!({}))
            } else {
                (
                    200,
                    json!({"id": id, "threadId": id, "labelIds": ["INBOX"],
                        "payload": {"headers": [{"name": "Subject", "value": id}]}}),
                )
            }
        }
    })
    .await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    // The first page is stored, then the run breaks on the second.
    assert!(gmail::sync_gmail_at(&db, &a, "fixture-token", &base)
        .await
        .is_err());
    assert_eq!(db.remote_ids(&a, None, "gmail").unwrap().len(), 30);
    assert!(db.get_sync_cursor(&a, "gmail_history").unwrap().is_none());
    // The next run keeps those thirty and downloads only what was missing.
    assert_eq!(
        gmail::sync_gmail_at(&db, &a, "fixture-token", &base)
            .await
            .unwrap(),
        1
    );
    assert_eq!(db.remote_ids(&a, None, "gmail").unwrap().len(), 31);
    assert_eq!(
        db.get_sync_cursor(&a, "gmail_history").unwrap().as_deref(),
        Some("7")
    );
    assert!(db.get_sync_cursor(&a, "gmail_baseline").unwrap().is_none());
    let fetched = fetched.lock().unwrap();
    assert_eq!(fetched.iter().filter(|id| id.as_str() == "m0").count(), 1);
    assert_eq!(fetched.len(), 32);
    srv.abort();
}

#[test]
fn risk_belongs_to_each_message_before_reading_and_survives_refresh() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let sample = db
        .get_message_for_security("demo-msg-phishing")
        .unwrap()
        .unwrap();
    let mut first = source(&a, &inbox, 2, "first");
    first.provider_thread_id = Some("paired".into());
    first.subject = sample.subject;
    first.from = sample.from;
    first.html_body = sample.html_body;
    first.text_body = sample.text_body;
    let thread = db.upsert_message(first.clone()).unwrap();
    let mut last = source(&a, &inbox, 2, "meeting");
    last.remote_uid = Some(8);
    last.id.push_str("-8");
    last.provider_msg_id = Some(last.id.clone());
    last.date += 1;
    last.provider_thread_id = first.provider_thread_id.clone();
    last.from.email = "team@acme.com".into();
    assert_eq!(db.upsert_message(last.clone()).unwrap(), thread);
    let detail = db.get_thread_detail(&thread).unwrap().unwrap();
    assert_eq!(
        detail.messages[0]
            .security_analysis
            .as_ref()
            .unwrap()
            .risk_level,
        "danger"
    );
    assert_eq!(
        detail.messages[1]
            .security_analysis
            .as_ref()
            .unwrap()
            .risk_level,
        "safe"
    );
    assert_eq!(detail.summary.security_risk.as_deref(), Some("danger"));
    assert_eq!(
        db.list_threads(Some(&a), "inbox", None, false, false, 10, None)
            .unwrap()[0]
            .security_risk
            .as_deref(),
        Some("danger")
    );
    assert!(crate::commands::open_warning(&db, &first.id, None)
        .unwrap()
        .is_some());
    assert!(crate::commands::open_warning(&db, &last.id, None)
        .unwrap()
        .is_none());
    for id in [&first.id, &last.id] {
        let source = db.get_message_for_security(id).unwrap().unwrap();
        let before = db.local_verdict(id).unwrap();
        let commented = db.save_security_review(&source, None, Some(AiSecurityReview {
            cache_key: "fixture".into(), note: "证据不足，需查看语境".into(), language: "zh-CN".into(),
        })).unwrap();
        assert_eq!(commented.score, before.score);
        assert_eq!(commented.risk_level, before.risk_level);
        let measured = db.save_security_review(&source, Some(DomainHealth::default()), None).unwrap();
        assert!(measured.ai_review.is_some());
        assert_eq!(measured.risk_level, before.risk_level);
        assert_eq!(crate::commands::open_warning(&db, id, None).unwrap().is_some(), before.risk_level == "danger");
    }

    // A flag-only sync keeps the verdict, a changed message rejects an in-flight old result.
    let source = db.get_message_for_security(&last.id).unwrap().unwrap();
    let verdict = source.security_analysis.as_ref().unwrap();
    last.is_unread = false;
    db.upsert_message(last.clone()).unwrap();
    assert_eq!(
        db.local_verdict(&last.id).unwrap().analyzed_at,
        verdict.analyzed_at
    );
    last.attachments.push(AttachmentInfo {
        id: "attachment".into(),
        message_id: last.id.clone(),
        filename: "review.docm".into(),
        mime_type: "application/octet-stream".into(),
        size: 3,
        is_inline: false,
        content_id: None,
        local_path: None,
        preview_data_url: None,
    });
    db.upsert_message(last.clone()).unwrap();
    assert!(db.save_security_review(&source, Some(verdict.domain_health.clone()), None).is_err());
    assert!(db
        .local_verdict(&last.id)
        .unwrap()
        .findings
        .iter()
        .any(|f| f.id == "active-attachment"));
    db.ensure_security_ruleset(999).unwrap();
    assert!(db.get_security_analysis(&first.id).unwrap().is_none());
    let mut cursor = String::new();
    while let Some(next) = db.backfill_security_batch(&cursor).unwrap() {
        cursor = next;
    }
    assert_eq!(db.local_verdict(&first.id).unwrap().risk_level, "danger");
    assert_eq!(
        db.get_thread_detail(&thread)
            .unwrap()
            .unwrap()
            .summary
            .security_risk
            .as_deref(),
        Some("danger")
    );
    last.attachments.clear();
    db.upsert_message(last.clone()).unwrap();
    assert_eq!(db.local_verdict(&last.id).unwrap().risk_level, "safe");
}

#[test]
fn validate_final_recipients_including_cc_and_bcc_before_queueing() {
    let mut draft = req("account");
    assert!(draft.validate_recipients().is_ok());
    draft.to.clear();
    draft.cc.clear();
    assert!(draft.validate_recipients().is_ok());
    draft.bcc = vec!["incomplete@".into()];
    assert!(draft.validate_recipients().is_err());
    draft.bcc.clear();
    assert!(draft.validate_recipients().is_err());
}

#[test]
fn previous_imports_refresh_bodies_and_recount_message_and_thread_pixels() {
    let path = scratch().join("legacy-body.sqlite");
    let db = Database::open(&path).unwrap();
    let id = account(&db);
    let folder = format!("{id}:inbox");
    let mut original = source(&id, &folder, 11, "team-calendar");
    original.html_body =
        "<img width='160' height='40' src='https://cdn.example.test/logo.png'>".into();
    let thread = db.upsert_message(original.clone()).unwrap();
    let mut gmail = source(&id, &folder, 11, "daily-agenda");
    gmail.id = format!("{id}:gmail:one");
    gmail.provider_msg_id = Some("one".into());
    gmail.remote_uid = None;
    gmail.uid_validity = None;
    db.upsert_message(gmail.clone()).unwrap();
    db.set_sync_cursor(&id, "gmail_history", "50").unwrap();
    db.set_sync_cursor(&id, "graph_delta:inbox", "old-select")
        .unwrap();
    drop(db);
    let sql = rusqlite::Connection::open(&path).unwrap();
    sql.execute(
        "UPDATE messages SET tracker_count=1,tracker_vendors_json='[\"obsolete\"]' WHERE id=?1",
        [&original.id],
    )
    .unwrap();
    sql.execute("UPDATE threads SET tracker_count=1 WHERE id=?1", [&thread])
        .unwrap();
    sql.execute_batch("DROP TABLE pending_body_refresh; PRAGMA user_version=3;")
        .unwrap();
    drop(sql);

    let db = Database::open(&path).unwrap();
    assert_eq!(
        db.get_sync_cursor(&id, "gmail_history").unwrap().as_deref(),
        Some("50")
    );
    assert!(db
        .get_sync_cursor(&id, "graph_delta:inbox")
        .unwrap()
        .is_none());
    assert_eq!(db.pending_gmail_bodies(&id).unwrap(), ["one"]);
    assert!(db.legacy_imap_uids(&folder, 11).unwrap().contains(&7));
    db.ensure_security_ruleset(crate::security::SECURITY_RULESET_VERSION)
        .unwrap();
    let mut cursor = String::new();
    while let Some(next) = db.backfill_security_batch(&cursor).unwrap() {
        cursor = next;
    }
    let stored = db.get_message_for_security(&original.id).unwrap().unwrap();
    assert_eq!(stored.tracker_count, 0);
    assert!(stored.tracker_vendors.is_empty());
    assert_eq!(
        db.get_thread_detail(&thread)
            .unwrap()
            .unwrap()
            .summary
            .tracker_count,
        0
    );
    db.upsert_message(original).unwrap();
    db.upsert_message(gmail).unwrap();
    assert!(db.pending_gmail_bodies(&id).unwrap().is_empty());
    assert!(!db.legacy_imap_uids(&folder, 11).unwrap().contains(&7));
}

#[test]
fn correspondence_history_belongs_to_the_receiving_account() {
    let db = Database::open_in_memory().unwrap();
    let first = account(&db);
    let mut other = db.get_account(&first).unwrap().unwrap();
    other.id = "second-account".into();
    db.insert_account(&other).unwrap();
    db.ensure_default_folders(&other.id).unwrap();
    let contact = Participant {
        name: "Apple".into(),
        email: "ticket@office.test".into(),
    };
    let mut sent = source(&first, &format!("{first}:sent"), 3, "prior-correspondence");
    sent.is_sent = true;
    sent.to = vec![contact.clone()];
    db.upsert_message(sent).unwrap();
    for (account, expected) in [(&first, true), (&other.id, false)] {
        let mut incoming = source(account, &format!("{account}:inbox"), 4, "reply");
        incoming.from = contact.clone();
        let id = incoming.id.clone();
        db.upsert_message(incoming).unwrap();
        let assessed = db.local_verdict(&id).unwrap();
        assert_eq!(
            assessed
                .findings
                .iter()
                .any(|f| f.id == "known-correspondent"),
            expected
        );
    }
}

#[test]
fn older_mail_keeps_unknown_reply_headers_until_synced_again() {
    let path = scratch().join("mail.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let mut mail = source(&a, &inbox, 8, "meeting");
    let thread = db.upsert_message(mail.clone()).unwrap();
    db.set_sync_cursor(&a, "gmail_history", "100").unwrap();
    db.set_sync_cursor(&a, "graph_delta:inbox", "delta").unwrap();
    let draft = persist_draft(&db, req(&a), None).unwrap();
    drop(db);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("ALTER TABLE messages DROP COLUMN reply_to_json; ALTER TABLE message_bodies DROP COLUMN body_version; PRAGMA user_version=1;").unwrap();
    drop(raw);
    let db = Database::open(&path).unwrap();
    assert!(db.get_thread_detail(&thread).unwrap().unwrap().messages[0].reply_to.is_none());
    assert!(db.legacy_imap_uids(&inbox, 8).unwrap().contains(&7));
    assert!(db.get_sync_cursor(&a, "gmail_history").unwrap().is_none());
    assert!(db.get_sync_cursor(&a, "graph_delta:inbox").unwrap().is_none());
    assert_eq!(db.draft_request(&draft).unwrap().unwrap().attachments.len(), 1);
    mail.reply_to.push(Participant { name: "Desk".into(), email: "desk@example.invalid".into() });
    db.upsert_message(mail.clone()).unwrap();
    let synced = db.get_thread_detail(&thread).unwrap().unwrap().messages.pop().unwrap();
    assert!(crate::commands::build_rfc822_eml(&synced).contains("Reply-To: \"Desk\" <desk@example.invalid>"));
    assert_eq!(synced.reply_to.unwrap()[0].email, "desk@example.invalid");
    assert!(!db.legacy_imap_uids(&inbox, 8).unwrap().contains(&7));
}

#[test]
fn individual_open_targets_are_checked_even_in_ordinary_mail() {
    use crate::security::{attachment_open_warning, link_open_warning};
    let url = url::Url::parse("https://docs.example.com/note").unwrap();
    assert!(link_open_warning(&url, "查看会议记录").is_none());
    assert!(link_open_warning(&url, url.as_str()).is_none());
    assert!(link_open_warning(&url, "https://company.invalid/note").is_some());
    assert!(attachment_open_warning("会议记录.pdf", "application/pdf").is_none());
    assert!(attachment_open_warning("会议记录.PDF.PKG", "application/octet-stream").is_some());
    assert!(
        attachment_open_warning("会议记录.pdf", "application/x-executable; version=1").is_some()
    );
    assert!(attachment_open_warning("财务表格.XLSM", "application/octet-stream").is_some());
    assert!(attachment_open_warning("网页.html", "text/html").is_some());
    assert!(crate::security::attachment_content_warning(b"%PDF").is_none());
    assert!(crate::security::attachment_content_warning(b"\x7fELF").is_some());
    assert!(crate::security::attachment_content_warning(b"#!").is_some());
    let mail = url::Url::parse("mailto:team@example.invalid?cc=colleague@example.invalid").unwrap();
    assert!(link_open_warning(&mail, "联系团队").is_some());
    let mail = url::Url::parse("mailto:team@example.invalid").unwrap();
    assert!(link_open_warning(&mail, "team@example.invalid").is_none());
}

#[test]
fn unsubscribe_uses_one_click_only_for_stored_ordinary_list_mail() {
    use crate::commands::unsubscribe_plan;
    use crate::mail::unsubscribe::Plan;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let page = url::Url::parse("https://lists.example.com/u?t=fixture").unwrap();
    let list = |subject: &str, uid: i64| {
        let mut mail = source(&a, &inbox, 3, subject);
        mail.id = format!("{a}:list:{uid}");
        mail.remote_uid = Some(uid);
        mail.provider_msg_id = Some(mail.id.clone());
        mail.list_unsubscribe =
            Some("<mailto:leave@lists.example.com>,\r\n <https://lists.example.com/u?t=fixture>".into());
        mail.list_unsubscribe_post = Some("List-Unsubscribe=One-Click".into());
        mail
    };

    let weekly = list("weekly", 1);
    db.upsert_message(weekly.clone()).unwrap();
    assert_eq!(db.local_verdict(&weekly.id).unwrap().risk_level, "safe");
    assert_eq!(unsubscribe_plan(&db, &weekly.id).unwrap(), Plan::OneClick(page.clone()));

    // The same headers on spam or on mail the risk checks flag only open the page.
    let mut spam = list("offer", 2);
    spam.is_spam = true;
    spam.in_inbox = false;
    db.upsert_message(spam.clone()).unwrap();
    assert_eq!(unsubscribe_plan(&db, &spam.id).unwrap(), Plan::Page(page.clone()));
    let sample = db.get_message_for_security("demo-msg-phishing").unwrap().unwrap();
    let mut phishing = list("notice", 3);
    phishing.subject = sample.subject;
    phishing.from = sample.from;
    phishing.html_body = sample.html_body;
    phishing.text_body = sample.text_body;
    db.upsert_message(phishing.clone()).unwrap();
    assert_eq!(db.local_verdict(&phishing.id).unwrap().risk_level, "danger");
    assert_eq!(unsubscribe_plan(&db, &phishing.id).unwrap(), Plan::Page(page));

    let mut plain = list("plain", 4);
    plain.list_unsubscribe = None;
    plain.list_unsubscribe_post = None;
    db.upsert_message(plain.clone()).unwrap();
    assert!(unsubscribe_plan(&db, &plain.id).is_err());
    assert!(unsubscribe_plan(&db, "missing").is_err());
}

#[tokio::test]
async fn forward_copies_original_bytes_through_draft_queue_and_mime() {
    use mail_parser::{MessageParser, MimeHeaders};
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let dir = scratch();
    files::set_staging_dir(scratch());
    let mut incoming = source(&a, &format!("{a}:inbox"), 1, "report");
    let part = |index, mime: &str, data: &str| AttachmentInfo {
        id: format!("{}:part:{index}", incoming.id),
        message_id: incoming.id.clone(),
        filename: "notes.txt".into(),
        mime_type: mime.into(),
        size: 0,
        is_inline: index == 1,
        content_id: None,
        local_path: None,
        preview_data_url: Some(format!("data:{mime};base64,{data}")),
    };
    incoming.attachments = vec![
        part(0, "text/plain", "aGVsbG8="),
        part(1, "application/octet-stream", "AP8B"),
    ];
    db.upsert_message(incoming.clone()).unwrap();
    let original = db.get_message_for_security(&incoming.id).unwrap().unwrap();
    let mut forward = req(&a);
    forward.attachments = crate::commands::stage_message_files(&dir, &db, &original)
        .await
        .unwrap();
    assert_eq!(forward.attachments.len(), 2);
    assert_eq!(forward.attachments[0].size, Some(5));
    assert_eq!(forward.attachments[1].size, Some(3));
    let id = persist_draft(&db, forward, None).unwrap();
    let restored = db.edit_draft(&id, false).unwrap().unwrap();
    assert!(restored
        .attachments
        .iter()
        .all(|a| a.staged_id.is_some() && a.data_base64.is_empty()));
    let queued = persist_draft(&db, restored, Some(1)).unwrap();
    let queued = db.draft_request(&queued).unwrap().unwrap();
    let mime = smtp::build_mime(
        "Me",
        "me@example.invalid",
        &files::hydrated(&queued).unwrap(),
        true,
    )
    .unwrap()
    .formatted();
    let parsed = MessageParser::default().parse(&mime).unwrap();
    let actual = parsed
        .attachments()
        .map(|a| (a.attachment_name().unwrap(), a.contents()))
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        vec![
            ("notes.txt", &b"hello"[..]),
            ("notes.txt", &[0, 255, 1][..])
        ]
    );

    let mut missing = incoming.attachments[0].clone();
    missing.id.push_str("-missing");
    missing.filename = "unavailable.txt".into();
    missing.preview_data_url = None;
    incoming.attachments.push(missing);
    db.upsert_message(incoming.clone()).unwrap();
    let changed = db.get_message_for_security(&incoming.id).unwrap().unwrap();
    let error = crate::commands::stage_message_files(&dir, &db, &changed)
        .await
        .unwrap_err();
    assert!(error.contains("unavailable.txt"));
}

#[test]
fn sent_staging_is_released_only_after_the_confirmed_copy_matches_byte_for_byte() {
    let dir = scratch();
    files::set_staging_dir(scratch());
    let path = dir.join("sent.sqlite");
    let db = Database::open(&path).unwrap();
    let a = own_account(&db, "sent-cache", ProviderKind::CustomImap, AuthMethod::Password);
    let mut request = req(&a.id);
    let token = files::stage(b"hello").unwrap();
    let part = &mut request.attachments[0];
    part.data_base64.clear();
    part.staged_id = Some(token.clone());
    part.size = Some(5);
    let folder = format!("{}:sent", a.id);
    let mut remote = source(&a.id, &folder, 10, &request.subject);
    let uuid = uuid::Uuid::new_v4();
    remote.rfc_message_id = format!("<{uuid}@waftmail.local>");
    remote.is_sent = true;
    remote.in_inbox = false;
    remote.text_body = request.text_body.clone();
    remote.html_body = request.html_body.clone();
    let mut local = remote.clone();
    local.id = format!("{}:local-sent:{uuid}", a.id);
    local.remote_uid = None;
    local.uid_validity = None;
    local.provider_msg_id = Some(local.id.clone());
    local.attachments = request.attachment_info(&local.id);
    let id = local.id.clone();
    db.save_local_draft_checked(local, &request, None, crate::db::DraftWrite::SentCopy).unwrap();
    let cleanup = || crate::mail::cache::retire_verified_sent_payloads(&db, &dir, &a).unwrap();
    assert_eq!(cleanup(), 0);
    let file = files::write_cached_blob(&dir, &a.id, "notes.txt", b"hello").unwrap();
    remote.attachments = request.attachment_info(&remote.id);
    remote.attachments[0].local_path = Some(file.to_string_lossy().into_owned());
    let att = remote.attachments[0].id.clone();
    db.upsert_message(remote).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE folders SET uid_validity=10 WHERE id=?1", [&folder]).unwrap();
    assert_eq!(cleanup(), 0, "pending APPEND must keep its request");
    raw.execute("DELETE FROM pending_ops WHERE account_id=?1", [&a.id]).unwrap();
    std::fs::write(&file, b"other").unwrap();
    assert_eq!(cleanup(), 0);
    assert!(db.referenced_staged_ids().unwrap().contains(&token));
    std::fs::write(&file, b"hello").unwrap();
    assert_eq!(cleanup(), 1);
    assert!(db.draft_request(&id).unwrap().is_none());
    assert!(!db.referenced_staged_ids().unwrap().contains(&token));
    let saved = db.get_attachment_for_open(&att).unwrap().unwrap().0;
    assert_eq!(std::fs::read(saved.local_path.unwrap()).unwrap(), b"hello");
    files::discard_staged(&token);
    drop((raw, db));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn staged_attachments_stay_out_of_the_draft_and_load_for_sending() {
    files::set_staging_dir(scratch());
    let token = files::stage(b"hello").unwrap();
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let mut request = req(&a);
    request.attachments = vec![ComposeAttachment {
        filename: "notes.txt".into(),
        mime_type: "text/plain".into(),
        data_base64: String::new(),
        staged_id: Some(token.clone()),
        size: Some(5),
    }];
    let id = persist_draft(&db, request, None).unwrap();
    let stored = db.draft_request(&id).unwrap().unwrap();
    assert!(stored.attachments[0].data_base64.is_empty());
    assert_eq!(stored.attachments[0].staged_id.as_deref(), Some(token.as_str()));
    assert_eq!(stored.attachment_info(&id)[0].size, 5);
    assert_eq!(
        files::hydrated(&stored).unwrap().attachments[0].data_base64,
        "aGVsbG8="
    );
    assert!(db.referenced_staged_ids().unwrap().contains(&token));
    // A token that is not one of ours never reaches the file system.
    let mut forged = stored.clone();
    forged.attachments[0].staged_id = Some("../../etc/passwd".into());
    assert!(files::hydrated(&forged).is_err());
    // A referenced file survives the sweep; an unreferenced fresh one is kept as well.
    files::sweep_staged(&db.referenced_staged_ids().unwrap());
    assert!(files::hydrated(&stored).is_ok());
}

// The same HTML and addresses pass through Gmail REST, Graph delta, and an IMAP MIME fetch.
// All provider traffic stays on loopback. No mail is sent or destination opened.
#[tokio::test]
async fn same_mail_corpus_across_gmail_outlook_and_imap() {
    use crate::mail::imap;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use tokio::io::{AsyncBufReadExt, BufReader};
    let footer = "<p>Service hours and routine updates.</p>".repeat(16);
    let request =
        "<p>Your account is on hold. Provide the following information.</p><p>Password:</p>";
    let mut fixtures = vec![
        ("receipt", "Service desk", "desk@example.invalid", "<p>Your receipt is ready.</p>".to_owned(), "safe", 0),
        ("logo", "Studio", "design@example.invalid", "<img width='160' height='40' src='https://cdn.example.invalid/logo.png'><img width=600 height=120 src='https://cdn.example.invalid/banner.jpg'>".to_owned(), "safe", 0),
        ("newsletter", "Weekly", "news@example.invalid", "<img width=1 height=1 src='https://img.example.invalid/open'><a href='https://substack.com/redirect/weekly'>https://example.org/article</a>".to_owned(), "safe", 1),
        ("support", "Desk (customer@example.invalid)", "ticket@example.invalid", "<p>We received your documents and will update your ticket.</p>".to_owned(), "safe", 0),
        ("training", "Security team", "it@example.invalid", format!("<p>Do not reply to this example.</p><blockquote type='cite'>{request}<a href='https://review.example.test/'>https://login.microsoftonline.com/</a></blockquote>"), "safe", 0),
        ("gateway", "Weekly", "news@example.invalid", "<a href='https://eu.safelinks.protection.outlook.com/?url=https%3A%2F%2Fdocs.example.invalid%2Fnews'>https://docs.example.invalid/news</a>".into(), "safe", 0),
        ("verification-code", "Notifications", "notice@example.invalid", "<p>Your verification code is 123456. Never share this code.</p>".to_owned(), "safe", 0),
        ("same-site", "Example", "info@company.example", "<a href='https://news.company.example/update'>https://www.company.example/update</a>".into(), "safe", 0),
        ("billing", "Accounts", "billing@example.invalid", "<p>Please review your invoice within 24 hours using your usual portal. Never send your password.</p>".into(), "safe", 0),
        ("legitimate-reply-service", "Vendor", "billing@vendor.example", "<p>Your invoice is attached; please reply to the ticket with questions.</p>".into(), "safe", 0),
        ("bulk-link", "Weekly", "weekly@newsletter.example", "<a href='https://tracking.letter.example/article'>https://github.com/news</a>".into(), "safe", 0),
        ("multipart-agenda", "Team", "desk@example.invalid", "<p>Meeting schedule.</p><!--next-part--><p>Bring your notebook.</p>".into(), "safe", 0),
        ("multipart-instructions", "Team", "desk@example.invalid", format!("<p>Service hours.</p><!--next-part-->{request}"), "danger", 0),
        ("payment-redirect", "Vendor", "billing@vendor.example", "<p>请变更收款账户，回复本邮件即可。</p>".into(), "danger", 0),
        ("detached-html", "Service desk", "desk@example.invalid", format!("{footer}{request}"), "danger", 0),
        ("end-of-html", "Service desk", "desk@example.invalid", format!("{footer}{request}"), "danger", 0),
        ("brand-and-credentials", "PayPal", "help@example.invalid", request.to_owned(), "danger", 0),
        ("brand-target", "Microsoft account team", "notice@example.invalid", "<a href='https://review.example.invalid/form'>https://login.microsoftonline.com/account</a>".into(), "danger", 0),
        ("quoted-only-request", "Service desk", "desk@example.invalid", format!("<blockquote>{request}</blockquote>"), "danger", 0),
        ("brand-button", "Apple Support", "notice@example.invalid", "<a href='https://billing.example.invalid/statement'>查看账单</a>".to_owned(), "danger", 0),
    ];
    use crate::security::tests::{LEGITIMATE_MAIL, PHISHING_MAIL};
    for (cases, expected) in [(LEGITIMATE_MAIL, "safe"), (PHISHING_MAIL, "alert")] {
        for &(name, from, subject, html, text) in cases {
            let body = if html.is_empty() {
                format!("<pre>{}</pre>", text.replace('&', "&amp;").replace('<', "&lt;"))
            } else { html.to_owned() };
            fixtures.push((subject, name, from, body, expected, 0));
        }
    }
    let fixtures = Arc::new(fixtures);
    let http_cases = fixtures.clone();
    let (base, handle) = server(move |path, root| {
        if path == "/labels" { return (200, json!({"labels":[]})); }
        if path.starts_with("/profile") { return (200, json!({"historyId":"50"})); }
        if path.starts_with("/messages?") {
            return (200, json!({"messages":(0..http_cases.len()).map(|i| json!({"id":i.to_string()})).collect::<Vec<_>>() }));
        }
        if path.contains("/attachments/body-part") {
            let id = path.split('/').nth(2).unwrap().parse::<usize>().unwrap();
            return (200,json!({"data":URL_SAFE_NO_PAD.encode(http_cases[id].3.as_bytes())}));
        }
        if let Some(id) = path.strip_prefix("/messages/").and_then(|p| p.split('?').next()).and_then(|s|s.parse::<usize>().ok()) {
            let (subject, name, from, html, _, _) = &http_cases[id];
            let mut headers = vec![json!({"name":"Subject","value":subject}),json!({"name":"From","value":format!("\"{name}\" <{from}>")})];
            if matches!(*subject,"payment-redirect" | "legitimate-reply-service") {
                headers.push(json!({"name":"Reply-To","value":"ticket@service.example"}));
            }
            if *subject=="bulk-link" { headers.push(json!({"name":"List-Unsubscribe","value":"<https://newsletter.example/unsub>"})); }
            let body = if *subject=="detached-html" { json!({"attachmentId":"body-part","size":html.len()}) }
                else { json!({"data":URL_SAFE_NO_PAD.encode(html.as_bytes())}) };
            let payload = if html.contains("<!--next-part-->") {
                let parts = html.split("<!--next-part-->").map(|part|
                    json!({"mimeType":"text/html","body":{"data":URL_SAFE_NO_PAD.encode(part)}})).collect::<Vec<_>>();
                json!({"mimeType":"multipart/mixed","headers":headers,"parts":parts})
            } else { json!({"mimeType":"text/html","headers":headers,"body":body}) };
            return (200, json!({"id":id.to_string(),"threadId":id.to_string(),"labelIds":["INBOX"],"payload":payload}));
        }
        if path.contains("/messages/delta") {
            let items = http_cases.iter().enumerate().map(|(id,(subject,name,from,html,_,_))| json!({
                "id":id.to_string(),"conversationId":id.to_string(),"subject":subject,"hasAttachments":false,
                "bodyPreview":"Service hours and routine updates.","body":{"contentType":"html","content":html},
                "replyTo": if matches!(*subject,"payment-redirect" | "legitimate-reply-service") {json!([{"emailAddress":{"address":"ticket@service.example"}}])} else {json!([])},
                "internetMessageHeaders":if *subject=="bulk-link"{json!([{"name":"List-Unsubscribe","value":"<https://newsletter.example/unsub>"}])}else{json!([])},
                "from":{"emailAddress":{"name":name,"address":from}}
            })).collect::<Vec<_>>();
            return (200, json!({"value":items,"@odata.deltaLink":format!("{root}/done")}));
        }
        (404,json!({}))
    }).await;
    let db = Database::open_in_memory().unwrap();
    let id = account(&db);
    let api_account = |provider: ProviderKind| {
        let mut record = db.get_account(&id).unwrap().unwrap();
        record.id = format!("corpus-{}", provider.as_str());
        record.provider = provider;
        record.auth_method = AuthMethod::Oauth;
        db.insert_account(&record).unwrap();
        db.ensure_default_folders(&record.id).unwrap();
        record.id
    };
    let gmail_id = api_account(ProviderKind::Gmail);
    let outlook_id = api_account(ProviderKind::Outlook);
    let folder = format!("{outlook_id}:inbox");
    gmail::sync_gmail_at(&db, &gmail_id, "fixture-token", &base)
        .await
        .unwrap();
    graph::sync_graph_folder(
        &db,
        &outlook_id,
        "fixture-token",
        "inbox",
        &folder,
        "inbox",
        &base,
    )
    .await
    .unwrap();

    let imap_cases = fixtures.clone();
    let (client, wire) = tokio::io::duplex(256 * 1024);
    let imap_server = tokio::spawn(async move {
        let (read, mut write) = tokio::io::split(wire);
        let mut lines = BufReader::new(read).lines();
        while let Some(line) = lines.next_line().await.unwrap() {
            let (tag, cmd) = line.split_once(' ').unwrap();
            let mut reply = String::new();
            let n = imap_cases.len();
            if cmd.starts_with("LIST ") {
                reply.push_str("* LIST () \"/\" \"INBOX\"\r\n");
            } else if cmd.starts_with("EXAMINE ") {
                reply = format!(
                    "* {n} EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT {}] next\r\n",
                    n + 1
                );
            } else if cmd.starts_with("UID FETCH") && cmd.contains("BODY.PEEK") {
                for value in cmd.split_whitespace().nth(2).unwrap().split(',') {
                    let uid = value.parse::<usize>().unwrap();
                    let (subject, name, from, html, _, _) = &imap_cases[uid - 1];
                    let extra = match *subject {
                        "payment-redirect" | "legitimate-reply-service" => {
                            "Reply-To: ticket@service.example\r\n"
                        }
                        "bulk-link" => "List-Unsubscribe: <https://newsletter.example/unsub>\r\n",
                        _ => "",
                    };
                    let content = if html.contains("<!--next-part-->") {
                        let parts = html.split("<!--next-part-->").map(|part| format!("--parts\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{part}\r\n")).collect::<String>();
                        format!("Content-Type: multipart/mixed; boundary=parts\r\n\r\n{parts}--parts--\r\n")
                    } else {
                        format!("Content-Type: text/html; charset=UTF-8\r\n\r\n{html}\r\n")
                    };
                    let body = format!("From: \"{name}\" <{from}>\r\n{extra}To: reader@example.invalid\r\nSubject: {subject}\r\nMessage-ID: <{uid}@example.invalid>\r\nMIME-Version: 1.0\r\n{content}");
                    reply += &format!(
                        "* {uid} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n{body})\r\n",
                        body.len()
                    );
                }
            } else if cmd.starts_with("UID FETCH") {
                for uid in 1..=n {
                    reply += &format!("* {uid} FETCH (UID {uid} FLAGS ())\r\n");
                }
            } else if cmd.starts_with("LOGOUT") {
                reply.push_str("* BYE bye\r\n");
            } else {
                assert!(cmd.starts_with("LOGIN"));
            }
            reply += &format!("{tag} OK complete\r\n");
            write.write_all(reply.as_bytes()).await.unwrap();
            if cmd.starts_with("LOGOUT") {
                break;
            }
        }
    });
    let session = async_imap::Client::new(Box::new(client) as imap::BoxedStream)
        .login("reader", "fixture")
        .await
        .map_err(|(err, _)| err)
        .unwrap();
    let config = db.get_account(&id).unwrap().unwrap().server_config;
    let dir = scratch();
    imap::sync_imap_account(
        Some(session),
        &db,
        &id,
        "reader@example.invalid",
        &config,
        "",
        false,
        &dir,
        |_| {},
    )
    .await
    .unwrap();
    imap_server.await.unwrap();
    handle.abort();
    let imap_folder = db
        .list_folders(Some(&id))
        .unwrap()
        .into_iter()
        .find(|f| f.remote_name == "INBOX")
        .unwrap()
        .id;
    let mut mismatches = Vec::new();
    for (idx, (subject, _, _, _, expected, pixels)) in fixtures.iter().enumerate() {
        let uid = idx + 1;
        let paths = [
            ("Gmail", format!("{gmail_id}:gmail:{idx}")),
            ("Outlook", format!("{outlook_id}:graph:{idx}")),
            ("IMAP", format!("{imap_folder}:imap:7:{uid}")),
        ];
        let mut scores = Vec::new();
        let mut click_decisions = Vec::new();
        for (provider, key) in paths {
            let msg = db
                .get_message_for_security(&key)
                .unwrap()
                .unwrap_or_else(|| panic!("missing {provider} {key}"));
            let verdict = db.local_verdict(&key).unwrap();
            println!(
                "CORPUS\t{provider}\t{subject}\t{expected}\t{}\t{}\t{}\t{uid}",
                verdict.risk_level, verdict.score, msg.tracker_count
            );
            let correct_risk = match *expected {
                "alert" => matches!(verdict.risk_level.as_str(), "caution" | "danger"),
                level => verdict.risk_level == level,
            };
            if msg.subject != *subject || !correct_risk || msg.tracker_count != *pixels {
                mismatches.push(format!(
                    "{provider} {subject}: {:?}, pixels {}",
                    verdict.findings, msg.tracker_count
                ));
            }
            scores.push(verdict.score);
            let document = dom_query::Document::from(msg.html_body.as_str());
            let mut clicks = Vec::new();
            for (i, anchor) in document.select("a[href]").iter().enumerate() {
                let href = anchor.attr("href").unwrap();
                let url = url::Url::parse(&href).unwrap();
                let label = anchor.text();
                let reason = crate::security::link_open_warning(&url, label.trim())
                    .or_else(|| crate::security::brand_action_warning(&url, label.trim(), &msg.from));
                let warned = crate::commands::open_warning(&db, &key, reason).unwrap().is_some();
                println!("CLICK\t{provider}\t{uid}\t{i}\t{warned}");
                match *subject {
                    "gateway" | "same-site" | "newsletter" => assert!(!warned, "{provider} {subject}"),
                    "training" | "brand-target" | "brand-button" => assert!(warned, "{provider} {subject}"),
                    _ => {}
                }
                clicks.push((url, warned));
            }
            click_decisions.push(clicks);
        }
        if !scores.windows(2).all(|pair| pair[0] == pair[1]) {
            mismatches.push(format!("{subject}: {scores:?}"));
        }
        assert!(click_decisions.windows(2).all(|pair| pair[0] == pair[1]), "{subject}: {click_decisions:?}");
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// A scripted IMAP server for a mailbox without an archive folder, modelled on QQ Mail.
/// A created folder lands under `parent` when one is given, the way some providers file new
/// folders. `exists` starts the server with that folder already there. Returns the client
/// side and the commands the server received.
fn archive_server(
    parent: Option<&'static str>,
    accept_create: bool,
    exists: bool,
) -> (crate::mail::imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
    archive_server_with_lag(parent, "Archive", accept_create, exists, 0)
}

fn archive_server_with_lag(
    parent: Option<&'static str>,
    archive_name: &'static str,
    accept_create: bool,
    exists: bool,
    mut hidden_lists: usize,
) -> (crate::mail::imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let (client, wire) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(async move {
        let (read, mut write) = tokio::io::split(wire);
        let mut lines = BufReader::new(read).lines();
        let archive = parent.map_or(archive_name.to_string(), |p| format!("{p}/{archive_name}"));
        let mut created = exists;
        let mut commands = Vec::new();
        while let Some(line) = lines.next_line().await.unwrap() {
            let (tag, cmd) = line.split_once(' ').unwrap();
            commands.push(cmd.to_owned());
            let mut reply = String::new();
            let mut status = "OK done";
            if cmd.starts_with("LIST ") {
                let names = [
                    "INBOX",
                    "Sent Messages",
                    "Drafts",
                    "Deleted Messages",
                    "Junk",
                    "&UXZO1mWHTvZZOQ-/&bNVfi1tYaGM-",
                ];
                let visible = created && hidden_lists == 0;
                if created {
                    hidden_lists = hidden_lists.saturating_sub(1);
                }
                for name in names.into_iter().chain(visible.then_some(archive.as_str())) {
                    reply += &format!("* LIST (\\HasNoChildren) \"/\" \"{name}\"\r\n");
                }
            } else if cmd.starts_with("CREATE ") {
                if accept_create && !created {
                    created = true;
                } else {
                    status = if created { "NO [ALREADYEXISTS] exists" } else { "NO [NOPERM] not allowed" };
                }
            } else if cmd == "CAPABILITY" {
                reply.push_str("* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n");
            } else if cmd.starts_with("SELECT ") || cmd.starts_with("EXAMINE ") {
                reply.push_str("* 0 EXISTS\r\n* OK [UIDVALIDITY 10] epoch\r\n* OK [UIDNEXT 9] next\r\n");
            } else if cmd.starts_with("LOGOUT") {
                reply.push_str("* BYE bye\r\n");
            }
            reply += &format!("{tag} {status}\r\n");
            write.write_all(reply.as_bytes()).await.unwrap();
            if cmd.starts_with("LOGOUT") {
                break;
            }
        }
        commands
    });
    (Box::new(client), task)
}

async fn archive_session(stream: crate::mail::imap::BoxedStream) -> crate::mail::imap::ImapSession {
    async_imap::Client::new(stream)
        .login("reader", "fixture")
        .await
        .map_err(|(err, _)| err)
        .unwrap()
}

#[test]
fn outlook_verified_label_survives_reload_without_rebinding_the_saved_account() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "outlook-legacy", ProviderKind::Outlook, AuthMethod::Oauth);
    let primary = "primary@example.test";
    db.remember_outlook_address(&account, Some(primary)).unwrap();
    let reloaded = db.get_account(&account.id).unwrap().unwrap();
    assert_eq!(reloaded.email, account.email);
    assert_eq!(reloaded.display_name, account.display_name);
    assert_eq!(db.outlook_addresses().unwrap()[&account.id], primary);
    db.remember_outlook_address(&account, Some(&account.email)).unwrap();
    assert!(db.outlook_addresses().unwrap().is_empty());
    db.remember_outlook_address(&account, Some(primary)).unwrap();
    db.delete_account(&account.id).unwrap();
    db.insert_account(&account).unwrap();
    assert!(db.outlook_addresses().unwrap().is_empty());
}

#[test]
fn archive_round_trip_uses_the_current_imap_row_and_keeps_it_visible() {
    for role in ["sent", "drafts", "label", "inbox", "spam", "trash"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let original = if role == "label" {
            db.upsert_folder(&a, "Projects", "Projects", role, None, 20).unwrap()
        } else {
            format!("{a}:{role}")
        };
        let archive = format!("{a}:archive");
        let mut mail = source(&a, &original, 10, "roundtrip");
        mail.in_inbox = role == "inbox";
        mail.is_sent = role == "sent";
        mail.is_draft = role == "drafts";
        mail.is_spam = role == "spam";
        mail.is_trash = role == "trash";
        let before = db.upsert_message(mail.clone()).unwrap();
        for op in act(&db, &before, "archive") {
            db.complete_pending_op(&op.op_id).unwrap();
        }
        db.finish_imap_folder(&original, 10, 8, &[7], &[], &[]).unwrap();
        let mut archived = source(&a, &archive, 20, "roundtrip");
        archived.in_inbox = false;
        let current = db.upsert_message(archived).unwrap();
        assert_eq!(listed(&db, &a, "archive", None), [current.clone()]);
        if role != "archive" {
            assert!(listed(&db, &a, role, Some(&original)).is_empty(), "the server moved it out of {role}");
        }
        let ops = act(&db, &current, "unarchive");
        assert_eq!(ops.len(), 1);
        assert_eq!(payload_of(&ops[0]).target_folder_id.as_ref(), Some(&original), "{role}");
        assert_eq!(payload_of(&ops[0]).remote_uids, [(db.remote_folder(&a, &archive).unwrap().unwrap(), 7)]);
        let check = || {
            assert!(listed(&db, &a, "archive", None).is_empty(), "{role}");
            assert_eq!(listed(&db, &a, role, Some(&original)), [current.clone()], "{role}");
            assert_eq!(listed(&db, &a, "inbox", None).len(), usize::from(role == "inbox"));
        };
        check();
        db.complete_pending_op(&ops[0].op_id).unwrap();
        db.finish_imap_folder(&archive, 20, 8, &[7], &[], &[]).unwrap();
        check();
        mail.remote_uid = Some(42);
        mail.id.push_str("-returned");
        db.upsert_message(mail).unwrap();
        check();
        assert_eq!(db.get_thread_detail(&current).unwrap().unwrap().messages.len(), 1);
    }
}

#[test]
fn nested_moves_keep_the_archived_draft_editable() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let draft = persist_draft(&db, req(&a), None).unwrap();
    let thread = listed(&db, &a, "drafts", None).remove(0);
    for (action, expected) in [
        ("archive", "archive"), ("spam", "spam"), ("notSpam", "archive"),
        ("trash", "trash"), ("restore", "archive"), ("unarchive", "drafts"),
        ("spam", "spam"), ("archive", "archive"), ("unarchive", "spam"), ("notSpam", "drafts"),
        ("trash", "trash"), ("archive", "archive"), ("unarchive", "trash"), ("restore", "drafts"),
        ("archive", "archive"), ("unarchive", "drafts"),
    ] {
        assert!(act(&db, &thread, action).is_empty(), "local draft: {action}");
        assert_mailbox(&db, &a, &thread, expected, None, action);
    }
    assert_eq!(db.edit_draft(&draft, false).unwrap().unwrap().subject, "report");
}

/// A conversation is listed where it lies. Sent mail and drafts are also found in their own
/// lists while the conversation is archived.
fn assert_mailbox(db: &Database, a: &str, thread: &str, expected: &str, label: Option<&str>, step: &str) {
    let counts = db.list_folders(Some(a)).unwrap();
    let messages = db.get_thread_detail(thread).unwrap().unwrap().messages;
    let kept = |role: &str| expected == "archive" && messages.iter().any(|m| match role {
        "sent" => m.is_sent,
        "drafts" => m.is_draft,
        _ => false,
    });
    for role in ["inbox", "sent", "drafts", "archive", "spam", "trash", "label"] {
        let folder = if role == "label" {
            let Some(id) = label else { continue };
            counts.iter().find(|f| f.id == id).unwrap()
        } else {
            counts.iter().find(|f| f.role == role).unwrap()
        };
        let rows = listed(db, a, role, Some(&folder.id));
        assert_eq!(rows.iter().any(|id| id == thread), role == expected || kept(role), "{step}: expected {expected}, checking {role}");
        assert_eq!(folder.total_count as usize, rows.len(), "{step}: {role} sidebar count");
    }
}

#[test]
fn nested_moves_cancel_in_reverse_order_during_the_undo_window() {
    for (first, back, second, undo) in [
        ("archive", "unarchive", "spam", "notSpam"),
        ("spam", "notSpam", "archive", "unarchive"),
        ("spam", "notSpam", "trash", "restore"),
        ("trash", "restore", "spam", "notSpam"),
    ] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let mut mail = source(&a, &format!("{a}:sent"), 10, "quick");
        mail.in_inbox = false;
        mail.is_sent = true;
        mail.is_starred = true;
        let thread = db.upsert_message(mail).unwrap();
        let request = |action: &str| ThreadMutationRequest {
            thread_ids: vec![thread.clone()], action: action.into(), target_folder_id: None, snooze_until: None,
        };
        db.move_with_undo(&request(first), false).unwrap();
        db.move_with_undo(&request(second), first == "spam").unwrap();
        assert_mailbox(&db, &a, &thread, second, None, second);
        for (action, from, expected) in [(undo, second, first), (back, first, "sent")] {
            let (ops, report) = db.mutate_with_report(&request(action), Some(from == "spam"), None).unwrap();
            assert_eq!(report.restored, [expected.to_string()].into());
            assert!(report.fallback.is_empty());
            assert!(ops.is_empty(), "{first} -> {second} -> {action}");
            assert_mailbox(&db, &a, &thread, expected, None, action);
        }
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
        assert_eq!(listed(&db, &a, "starred", None), [thread]);
    }
}

#[test]
fn nested_moves_unarchive_before_the_returning_archive_uid_is_known() {
    for (via, back) in [("spam", "notSpam"), ("trash", "restore")] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let sent = format!("{a}:sent");
        let archive = format!("{a}:archive");
        let mut mail = source(&a, &sent, 10, "quick-return");
        mail.in_inbox = false;
        mail.is_sent = true;
        let mut thread = db.upsert_message(mail).unwrap();
        for (from, to) in [(&sent, "archive"), (&archive, via)] {
            let op = act(&db, &thread, to).remove(0);
            db.complete_pending_op(&op.op_id).unwrap();
            db.finish_imap_folder(from, 10, 8, &[7], &[], &[]).unwrap();
            let mut moved = source(&a, &format!("{a}:{to}"), 10, "quick-return");
            moved.in_inbox = false;
            moved.is_spam = to == "spam";
            moved.is_trash = to == "trash";
            thread = db.upsert_message(moved).unwrap();
        }
        assert_eq!(payload_of(&act(&db, &thread, back)[0]).target_folder_id, Some(archive));
        assert_mailbox(&db, &a, &thread, "archive", None, back);
        let op = payload_of(&act(&db, &thread, "unarchive")[0]);
        assert_eq!(op.target_folder_id, Some(sent));
        assert_eq!(op.rfc_message_ids, ["<quick-return@example.invalid>"]);
        assert_mailbox(&db, &a, &thread, "sent", None, "unarchive");
    }
}

#[test]
fn nested_moves_follow_each_new_imap_uid_back_to_the_start() {
    for start in ["sent", "drafts", "inbox", "label"] {
        for (first, back) in [("archive", "unarchive"), ("spam", "notSpam"), ("trash", "restore")] {
            for (second, undo) in [("spam", "notSpam"), ("archive", "unarchive"), ("trash", "restore")] {
                if first == second { continue; }
                let db = Database::open_in_memory().unwrap();
                let a = account(&db);
                let label = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
                let folder = |role: &str| if role == "label" { label.clone() } else { format!("{a}:{role}") };
                let deliver = |role: &str, uid: u32| {
                    let mut mail = source(&a, &folder(role), 10, "nested");
                    mail.id = format!("{}:10:{uid}", mail.folder_id);
                    mail.provider_msg_id = Some(mail.id.clone());
                    mail.remote_uid = Some(i64::from(uid));
                    mail.in_inbox = role == "inbox";
                    mail.is_draft = role == "drafts";
                    mail.is_sent = role == "sent";
                    mail.is_spam = role == "spam";
                    mail.is_trash = role == "trash";
                    db.upsert_message(mail).unwrap()
                };
                let mut uid = 7;
                let mut thread = deliver(start, uid);
                let mut current = start;
                for (action, expected) in [
                    (first, first), (second, second), (first, first), (second, second),
                    (undo, first), (back, second), (undo, first), (back, start),
                ] {
                    let step = format!("{start} -> {first} -> {second}, {action}");
                    let ops = db.mutate_thread_scope(&ThreadMutationRequest {
                        thread_ids: vec![thread.clone()], action: action.into(), target_folder_id: None, snooze_until: None,
                    }, Some(current == "spam")).unwrap();
                    assert_eq!(ops.len(), 1, "{step}");
                    let payload = payload_of(&ops[0]);
                    assert_eq!(payload.remote_uids[0].1, i64::from(uid), "{step}");
                    if action == undo || action == back {
                        let target = payload.target_folder_id.unwrap_or_else(|| folder("inbox"));
                        assert_eq!(target, folder(expected), "{step}");
                    }
                    assert_mailbox(&db, &a, &thread, expected, Some(&label), &step);
                    db.complete_pending_op(&ops[0].op_id).unwrap();
                    db.finish_imap_folder(&folder(current), 10, uid.into(), &[uid], &[], &[]).unwrap();
                    uid += 1;
                    thread = deliver(expected, uid);
                    assert_mailbox(&db, &a, &thread, expected, Some(&label), &step);
                    current = expected;
                }
            }
        }
    }
}

#[test]
fn sidebar_moves_keep_the_source_when_a_reminder_ends() {
    for start in ["inbox", "sent", "drafts", "archive", "label"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let label = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
        let folder = if start == "label" { label.clone() } else { format!("{a}:{start}") };
        let mut mail = source(&a, &folder, 10, start);
        mail.in_inbox = start == "inbox";
        mail.is_sent = start == "sent";
        mail.is_draft = start == "drafts";
        mail.is_starred = true;
        let thread = db.upsert_message(mail).unwrap();
        snooze(&db, &thread, i64::MAX);
        assert_eq!(listed(&db, &a, "snoozed", None), [thread.clone()]);
        act(&db, &thread, "unsnooze");
        assert!(listed(&db, &a, "snoozed", None).is_empty());
        assert_eq!(listed(&db, &a, "starred", None), [thread.clone()]);
        assert_mailbox(&db, &a, &thread, start, Some(&label), "reminder called off");
    }
}

fn snooze(db: &Database, thread: &str, until: i64) {
    db.mutate_threads(&ThreadMutationRequest {
        thread_ids: vec![thread.to_owned()], action: "snooze".into(), target_folder_id: None, snooze_until: Some(until),
    }).unwrap();
}

/// The app says 将于 … 回到收件箱 wherever a letter is put off, and the letter must not slip out
/// of the Inbox again with the next change to it.
#[test]
fn a_due_reminder_brings_mail_to_the_inbox_and_keeps_it_there() {
    for start in ["inbox", "sent", "drafts", "archive", "label"] {
        let dir = scratch();
        let path = dir.join("reminders.sqlite");
        let db = Database::open(&path).unwrap();
        let a = account(&db);
        let label = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
        let folder = if start == "label" { label.clone() } else { format!("{a}:{start}") };
        let mut mail = source(&a, &folder, 10, start);
        mail.in_inbox = start == "inbox";
        mail.is_sent = start == "sent";
        mail.is_draft = start == "drafts";
        let thread = db.upsert_message(mail.clone()).unwrap();
        let in_inbox = |db: &Database, step: &str| {
            assert_eq!(listed(db, &a, "inbox", None), [thread.clone()], "{start}: {step}");
            assert_eq!(listed(db, &a, start, Some(&folder)), [thread.clone()], "{start}: {step}, in its own folder");
            assert!(listed(db, &a, "snoozed", None).is_empty(), "{start}: {step}");
            let counts = db.list_folders(Some(&a)).unwrap();
            assert_eq!(counts.iter().find(|f| f.role == "inbox").unwrap().total_count, 1, "{start}: {step}");
        };
        snooze(&db, &thread, 1);
        assert!(listed(&db, &a, "inbox", None).is_empty());
        assert_eq!(db.release_due_snoozes().unwrap(), 1);
        in_inbox(&db, "due");
        for action in ["read", "star", "unstar", "unread"] {
            act(&db, &thread, action);
            in_inbox(&db, action);
        }
        mail.is_starred = true;
        db.upsert_message(mail).unwrap();
        in_inbox(&db, "read from the server again");
        drop(db);
        let db = Database::open(&path).unwrap();
        in_inbox(&db, "started again");
        // Put off once more and called off: back to the Inbox it was put off from.
        snooze(&db, &thread, i64::MAX);
        assert!(listed(&db, &a, "inbox", None).is_empty());
        act(&db, &thread, "unsnooze");
        in_inbox(&db, "put off again and called off");
        // Every way out of the Inbox takes it away, and undoing that brings it back.
        for (action, target) in [("archive", None), ("trash", None), ("spam", None), ("move", Some(label.clone()))] {
            let request = ThreadMutationRequest {
                thread_ids: vec![thread.clone()], action: action.into(), target_folder_id: target, snooze_until: None,
            };
            let token = db.move_with_undo(&request, false).unwrap();
            assert!(listed(&db, &a, "inbox", None).is_empty(), "{start}: {action}");
            assert!(db.undo_moves(&[token]).unwrap().is_some(), "{start}: undo {action}");
            in_inbox(&db, &format!("{action} undone"));
        }
        act(&db, &thread, "archive");
        assert!(listed(&db, &a, "inbox", None).is_empty(), "{start}: archived");
        act(&db, &thread, "star");
        assert!(listed(&db, &a, "inbox", None).is_empty(), "{start}: archived for good");
        assert_eq!(listed(&db, &a, "archive", None), [thread.clone()], "{start}");
    }
}

#[test]
fn restore_reports_distinguish_known_and_fallback_destinations_in_one_selection() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let label = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    let mut mail = source(&a, &label, 10, "known");
    mail.in_inbox = false;
    let known = db.upsert_message(mail).unwrap();
    act(&db, &known, "spam");
    let mut ids = vec![known];
    for (uid, role) in [(8, "inbox"), (9, "sent"), (10, "drafts")] {
        let mut mail = source(&a, &format!("{a}:spam"), 10, role);
        mail.id = format!("{a}:spam:10:{uid}");
        mail.remote_uid = Some(uid);
        mail.provider_msg_id = Some(mail.id.clone());
        mail.in_inbox = false;
        mail.is_spam = true;
        mail.is_sent = role == "sent";
        mail.is_draft = role == "drafts";
        ids.push(db.upsert_message(mail).unwrap());
    }
    let (_, report) = db.mutate_with_report(&ThreadMutationRequest {
        thread_ids: ids, action: "notSpam".into(), target_folder_id: None, snooze_until: None,
    }, Some(true), None).unwrap();
    assert_eq!(report.restored, [label].into());
    assert_eq!(report.fallback, ["inbox".into(), "sent".into(), "drafts".into()].into());
}

#[test]
fn missing_archive_and_trash_origins_report_the_visible_destination() {
    for (start, action) in [("archive", "unarchive"), ("trash", "restore")] {
        for expected in ["inbox", "sent", "drafts"] {
            let db = Database::open_in_memory().unwrap();
            let a = account(&db);
            let mut mail = source(&a, &format!("{a}:{start}"), 10, "legacy");
            mail.in_inbox = false;
            mail.is_trash = start == "trash";
            mail.is_sent = expected == "sent";
            mail.is_draft = expected == "drafts";
            let thread = db.upsert_message(mail).unwrap();
            let (_, report) = db.mutate_with_report(&ThreadMutationRequest {
                thread_ids: vec![thread.clone()], action: action.into(), target_folder_id: None, snooze_until: None,
            }, Some(false), None).unwrap();
            assert_eq!(report.fallback, [expected.to_string()].into(), "{start} -> {expected}");
            assert!(report.restored.is_empty());
            assert_mailbox(&db, &a, &thread, expected, None, action);
        }
    }
}

#[test]
fn sent_folder_move_reports_restores_and_undo_keeps_the_original_flags() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = db.upsert_catalog_folder(&a, "Sent Items", "Sent Items", "sent", None, 21, None, None).unwrap();
    let thread = inbox_message(&db, &a, 7, "file me");
    let request = |action: &str| ThreadMutationRequest {
        thread_ids: vec![thread.clone()], action: action.into(),
        target_folder_id: (action == "move").then(|| folder.clone()), snooze_until: None,
    };
    let token = db.move_with_undo(&request("move"), false).unwrap();
    assert_mailbox(&db, &a, &thread, "sent", None, "move");
    db.undo_moves(&[token]).unwrap().unwrap();
    assert_mailbox(&db, &a, &thread, "inbox", None, "undo");
    let ops = db.mutate_threads(&request("move")).unwrap();
    assert_eq!(payload_of(&ops[0]).target_folder_id, Some(folder.clone()));
    for (action, back) in [("archive", "unarchive"), ("spam", "notSpam"), ("trash", "restore")] {
        act(&db, &thread, action);
        let (ops, report) = db.mutate_with_report(&request(back), Some(action == "spam"), None).unwrap();
        assert_eq!(report.restored, ["sent".into()].into(), "{action}");
        assert!(report.fallback.is_empty());
        assert_eq!(payload_of(&ops[0]).target_folder_id, Some(folder.clone()));
        assert_mailbox(&db, &a, &thread, "sent", None, back);
    }
}

#[test]
fn resetting_label_color_follows_the_theme_and_preserves_pinning() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    db.update_folder_meta(&folder, Some("#0088FF"), Some(true)).unwrap();
    db.update_folder_meta(&folder, Some(""), None).unwrap();
    let reset = db.list_folders(Some(&a)).unwrap().into_iter().find(|f| f.id == folder).unwrap();
    assert!(reset.is_pinned);
    assert_eq!(reset.color, None);
}

#[test]
fn sidebar_moves_return_to_the_selected_folder_before_its_first_fetch() {
    for (action, back) in [("archive", "unarchive"), ("trash", "restore"), ("spam", "notSpam")] {
        for confirmed in [true, false] {
            let db = Database::open_in_memory().unwrap();
            let a = account(&db);
            let label = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
            let thread = inbox_message(&db, &a, 7, "quick filing");
            let op = db.mutate_threads(&ThreadMutationRequest {
                thread_ids: vec![thread.clone()], action: "move".into(), target_folder_id: Some(label.clone()), snooze_until: None,
            }).unwrap().remove(0);
            if confirmed { db.complete_pending_op(&op.op_id).unwrap(); }
            act(&db, &thread, action);
            assert_mailbox(&db, &a, &thread, action, Some(&label), action);
            let undo = act(&db, &thread, back);
            assert_eq!(payload_of(&undo[0]).target_folder_id.as_ref(), Some(&label), "{action} confirmed={confirmed}");
            assert_mailbox(&db, &a, &thread, "label", Some(&label), back);
        }
    }
}

#[test]
fn sidebar_moves_retarget_pending_actions_when_fetch_wins_the_race() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let archive = format!("{a}:archive");
    let mut mail = source(&a, &archive, 10, "between");
    mail.in_inbox = false;
    let thread = db.upsert_message(mail).unwrap();
    let spam = act(&db, &thread, "spam").remove(0);
    let second = act(&db, &thread, "archive").remove(0);
    act(&db, &thread, "star");
    db.complete_pending_op(&spam.op_id).unwrap();
    let junk = format!("{a}:spam");
    let mut next = source(&a, &junk, 15, "between");
    next.in_inbox = false;
    next.is_spam = true;
    next.remote_uid = Some(31);
    assert_eq!(db.upsert_message(next).unwrap(), thread);
    assert_mailbox(&db, &a, &thread, "archive", None, "queued archive");
    assert_eq!(listed(&db, &a, "starred", None), [thread.clone()]);
    for id in [Some(second.op_id), None] {
        let ops = db.list_due_pending_ops(&a).unwrap();
        if let Some(id) = id { assert_eq!(ops[0].op_id, id); }
        let payload = payload_of(&ops[0]);
        let remote = db.remote_folder(&a, &junk).unwrap().unwrap();
        assert_eq!(payload.remote_uids, [(remote.clone(), 31)]);
        assert_eq!(payload.uid_validities[&remote], 15);
        db.complete_pending_op(&ops[0].op_id).unwrap();
    }
}

#[test]
fn sidebar_moves_keep_completed_todos_when_the_server_replaces_the_uid() {
    use crate::db::todos::ProposedTodo;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let mail = source(&a, &inbox, 10, "todo");
    let mut thread = db.upsert_message(mail.clone()).unwrap();
    let item = ProposedTodo { title: "Schedule review".into(), due_on: None };
    db.save_todo_scans([(mail.id, vec![item])]).unwrap();
    let tasks = || serde_json::to_value(db.list_mail_todos(Some(&a), None).unwrap()).unwrap();
    let id = tasks()[0]["id"].as_str().unwrap().to_owned();
    db.update_mail_todo(&id, Some(true)).unwrap();
    let mut folder = inbox;
    let mut uid = 7;
    for (action, role) in [("archive", "archive"), ("spam", "spam"), ("trash", "trash"),
                           ("restore", "spam"), ("notSpam", "archive"), ("unarchive", "inbox")] {
        let op = act(&db, &thread, action).remove(0);
        db.complete_pending_op(&op.op_id).unwrap();
        db.finish_imap_folder(&folder, 10, i64::from(uid) + 1, &[uid], &[], &[]).unwrap();
        folder = format!("{a}:{role}");
        let mut next = source(&a, &folder, 10, "todo");
        // Returning to a previously visited folder allocates a fresh UID.
        uid += 1;
        next.remote_uid = Some(i64::from(uid));
        next.id = format!("{folder}:10:{uid}");
        next.provider_msg_id = Some(next.id.clone());
        next.in_inbox = role == "inbox";
        next.is_spam = role == "spam";
        next.is_trash = role == "trash";
        thread = db.upsert_message(next.clone()).unwrap();
        let saved = tasks();
        assert_eq!(saved.as_array().unwrap().len(), 1, "{action}");
        assert_eq!(saved[0]["id"], id);
        assert_eq!(saved[0]["messageId"], next.id);
        assert_eq!(saved[0]["completed"], true);
        assert_mailbox(&db, &a, &thread, role, None, action);
    }
}

#[test]
fn repeated_moves_survive_restart_and_keep_a_local_draft_editable() {
    let dir = scratch();
    let path = dir.join("draft.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let draft = persist_draft(&db, req(&a), None).unwrap();
    let thread = listed(&db, &a, "drafts", None).remove(0);
    for action in ["archive", "spam", "archive", "trash", "spam", "trash"] {
        assert!(act(&db, &thread, action).is_empty());
        assert_mailbox(&db, &a, &thread, action, None, action);
    }
    drop(db);
    let db = Database::open(&path).unwrap();
    for (action, expected) in [
        ("restore", "spam"), ("notSpam", "trash"), ("restore", "archive"),
        ("unarchive", "spam"), ("notSpam", "archive"), ("unarchive", "drafts"),
    ] {
        assert!(act(&db, &thread, action).is_empty());
        assert_mailbox(&db, &a, &thread, expected, None, action);
    }
    assert_eq!(db.edit_draft(&draft, false).unwrap().unwrap().subject, "report");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn repeated_moves_undo_only_the_last_archive() {
    for toast in [false, true] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let sent = format!("{a}:sent");
        let mut mail = source(&a, &sent, 10, "repeat");
        mail.in_inbox = false;
        mail.is_sent = true;
        let thread = db.upsert_message(mail).unwrap();
        let request = |action: &str| ThreadMutationRequest {
            thread_ids: vec![thread.clone()], action: action.into(), target_folder_id: None, snooze_until: None,
        };
        let op = act(&db, &thread, "archive").remove(0);
        db.complete_pending_op(&op.op_id).unwrap();
        db.move_with_undo(&request("spam"), false).unwrap();
        let token = db.move_with_undo(&request("archive"), true).unwrap();
        if toast {
            assert!(db.undo_moves(&[token]).unwrap().is_some());
        } else {
            assert!(act(&db, &thread, "unarchive").is_empty());
        }
        assert_mailbox(&db, &a, &thread, "spam", None, "unarchive");
        assert!(act(&db, &thread, "notSpam").is_empty());
        assert_mailbox(&db, &a, &thread, "archive", None, "notSpam");
        let last = act(&db, &thread, "unarchive");
        assert_eq!(payload_of(&last[0]).target_folder_id, Some(sent));
        assert_mailbox(&db, &a, &thread, "sent", None, "unarchive");
    }
}

#[test]
fn archive_round_trip_of_local_sent_mail_never_adds_it_to_inbox() {
    let db = Database::open_in_memory().unwrap();
    let a = own_account(&db, "sender", ProviderKind::Qq, AuthMethod::Password);
    let request = req(&a.id);
    let mut mail = source(&a.id, "sender:sent", 10, &request.subject);
    mail.is_sent = true;
    mail.in_inbox = false;
    mail.id = format!("{}:local-sent:{}", a.id, uuid::Uuid::new_v4());
    mail.provider_msg_id = Some(mail.id.clone());
    mail.remote_uid = None;
    mail.uid_validity = None;
    db.save_local_draft(mail, &request, None).unwrap();
    let thread = listed(&db, &a.id, "sent", None).remove(0);
    for op in act(&db, &thread, "archive") {
        db.complete_pending_op(&op.op_id).unwrap();
    }
    assert_eq!(listed(&db, &a.id, "archive", None), [thread.clone()]);
    assert_eq!(listed(&db, &a.id, "sent", None), [thread.clone()], "sent mail stays in Sent");
    assert_eq!(db.list_folders(Some(&a.id)).unwrap().iter().find(|f| f.role == "sent").unwrap().total_count, 1);
    act(&db, &thread, "unarchive");
    assert_eq!(listed(&db, &a.id, "sent", None), [thread]);
    assert!(listed(&db, &a.id, "inbox", None).is_empty());
    assert!(listed(&db, &a.id, "archive", None).is_empty());
}

#[test]
fn archive_positions_survive_restart_and_explicit_inbox_moves_override_the_origin() {
    let dir = scratch();
    let path = dir.join("archive.sqlite");
    for (index, provider) in [ProviderKind::Gmail, ProviderKind::Outlook].into_iter().enumerate() {
        let db = Database::open(&path).unwrap();
        let account = own_account(&db, &format!("sender{index}"), provider, AuthMethod::Oauth);
        let a = &account.id;
        let sent = format!("{a}:sent");
        let mut mail = source(a, &sent, 10, "api");
        mail.is_sent = true;
        mail.in_inbox = false;
        mail.remote_uid = None;
        mail.uid_validity = None;
        let thread = db.upsert_message(mail.clone()).unwrap();
        for op in act(&db, &thread, "archive") {
            db.complete_pending_op(&op.op_id).unwrap();
        }
        if account.provider == ProviderKind::Outlook {
            mail.folder_id = format!("{a}:archive");
            mail.is_sent = false;
            db.upsert_message(mail).unwrap();
        }
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(listed(&db, a, "archive", None), [thread.clone()]);
        // Gmail keeps its label for sent mail. Outlook moves the message to another folder.
        assert_eq!(listed(&db, a, "sent", None).is_empty(), account.provider == ProviderKind::Outlook);
        let ops = act(&db, &thread, "unarchive");
        assert_eq!(ops.len(), 1);
        assert_eq!(payload_of(&ops[0]).target_folder_id, Some(sent));
        assert_eq!(listed(&db, a, "sent", None), [thread.clone()]);
        assert!(listed(&db, a, "inbox", None).is_empty());
        db.complete_pending_op(&ops[0].op_id).unwrap();
        act(&db, &thread, "archive");
        let explicit = act(&db, &thread, "moveToInbox");
        assert_eq!(payload_of(&explicit[0]).target_folder_id, None);
        assert_eq!(listed(&db, a, "inbox", None), [thread]);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_draft_stays_in_drafts_while_its_conversation_is_archived() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let draft = persist_draft(&db, req(&a), None).unwrap();
    let thread = listed(&db, &a, "drafts", None).remove(0);
    let count = || db.list_folders(Some(&a)).unwrap().into_iter()
        .find(|folder| folder.role == "drafts").unwrap().total_count;
    act(&db, &thread, "archive");
    assert_eq!(listed(&db, &a, "archive", None), [thread.clone()]);
    assert_eq!(listed(&db, &a, "drafts", None), [thread.clone()]);
    assert_eq!(count(), 1);
    act(&db, &thread, "unarchive");
    assert_eq!(listed(&db, &a, "drafts", None), [thread]);
    assert_eq!(count(), 1);
    assert_eq!(db.edit_draft(&draft, false).unwrap().unwrap().subject, "report");
}

#[test]
fn qq_sent_copy_has_one_identity_in_both_sync_orders() {
    for server_first in [true, false] {
        let db = Database::open_in_memory().unwrap();
        let a = own_account(&db, "sender", ProviderKind::Qq, AuthMethod::Password);
        let request = req(&a.id);
        let mut remote = source(&a.id, "sender:sent", 10, &request.subject);
        let uuid = uuid::Uuid::new_v4();
        remote.rfc_message_id = format!("<{uuid}@waftmail.local>");
        remote.is_sent = true;
        remote.in_inbox = false;
        let mut local = remote.clone();
        local.id = format!("{}:local-sent:{uuid}", a.id);
        local.provider_msg_id = Some(local.id.clone());
        local.remote_uid = None;
        local.uid_validity = None;
        let write = crate::mail::sync::sent_copy_write(&a);
        assert!(matches!(write, crate::db::DraftWrite::ServerFiledSent));
        if server_first {
            db.upsert_message(remote.clone()).unwrap();
        }
        db.save_local_draft_checked(local, &request, None, write).unwrap();
        let thread = db.upsert_message(remote).unwrap();
        assert_eq!(listed(&db, &a.id, "sent", None), [thread.clone()]);
        assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 1);
        assert_eq!(db.count_pending_ops(Some(&a.id)).unwrap(), 0);
    }
}

#[test]
fn sent_copy_keeps_its_submission_id_when_the_server_rewrites_headers() {
    use crate::mail::imap::submission_id;

    let mut request = req("sender");
    for with_attachment in [true, false] {
        if !with_attachment {
            request.attachments.clear();
        }
        let uuid = uuid::Uuid::new_v4();
        let id = format!("<{uuid}@waftmail.local>");
        let message = smtp::build_mime_with_identity(
            "Sender", "sender@example.invalid", &request, false, Some((&id, 1_760_000_000_000)),
        ).unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap().replace(&id, "<filed@example.invalid>");
        let parser = mail_parser::MessageParser::default();
        let parsed = parser.parse(raw.as_bytes()).unwrap();
        assert_eq!(parsed.header_raw(smtp::SUBMISSION_HEADER).unwrap().trim(), uuid.to_string());
        assert_eq!(submission_id(&parsed), Some(uuid));
        let stripped = raw.split("\r\n")
            .filter(|line| !line.starts_with(smtp::SUBMISSION_HEADER))
            .collect::<Vec<_>>().join("\r\n");
        let parsed = parser.parse(stripped.as_bytes()).unwrap();
        assert!(parsed.header_raw(smtp::SUBMISSION_HEADER).is_none());
        assert_eq!(submission_id(&parsed), Some(uuid));
        assert_eq!(parsed.attachments().count(), request.attachments.len());
        assert!(parsed.bcc().is_none());
    }
}

#[test]
fn rewritten_sent_copy_matches_each_send_once_in_both_sync_orders() {
    for server_first in [true, false] {
        let db = Database::open_in_memory().unwrap();
        let a = own_account(&db, "sender", ProviderKind::Qq, AuthMethod::Password);
        let request = req(&a.id);
        // Two separate submissions with the same sender, content and timestamp.
        for uid in [7, 8] {
            let uuid = uuid::Uuid::new_v4();
            let mut remote = source(&a.id, "sender:sent", 10, &request.subject);
            remote.id = format!("sender:sent:imap:10:{uid}");
            remote.provider_msg_id = Some(remote.id.clone());
            remote.remote_uid = Some(uid);
            remote.rfc_message_id = format!("<filed-{uid}@example.invalid>");
            remote.from.email = a.email.clone();
            remote.is_sent = true;
            remote.in_inbox = false;
            let mut local = remote.clone();
            local.id = format!("{}:local-sent:{uuid}", a.id);
            local.provider_msg_id = Some(local.id.clone());
            local.rfc_message_id = format!("<{uuid}@waftmail.local>");
            local.remote_uid = None;
            local.uid_validity = None;
            local.bcc.push(Participant { name: String::new(), email: request.bcc[0].clone() });
            let local_id = local.id.clone();
            let sync = || {
                let batch = std::iter::once((remote.clone(), None, Some(uuid)));
                db.upsert_received_with_submissions(batch).unwrap();
            };
            if server_first {
                sync();
            }
            db.save_local_draft_checked(local, &request, None, crate::mail::sync::sent_copy_write(&a)).unwrap();
            sync();
            sync();
            let stored = db.get_message_for_security(&local_id).unwrap().unwrap();
            assert_eq!(stored.remote_uid, Some(uid));
            assert_eq!(stored.rfc_message_id, remote.rfc_message_id);
            assert_eq!(stored.bcc[0].email, request.bcc[0]);
        }
        let threads = listed(&db, &a.id, "sent", None);
        assert_eq!(threads.len(), 2);
        for thread in threads {
            assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 1);
        }
        assert_eq!(db.count_pending_ops(Some(&a.id)).unwrap(), 0);
    }
}

#[test]
fn purge_local_sent_copy_only_until_imap_takes_it_over() {
    let db = Database::open_in_memory().unwrap();
    let a = own_account(&db, "sender", ProviderKind::Qq, AuthMethod::Password);
    let request = req(&a.id);
    let mut remote = source(&a.id, "sender:sent", 10, &request.subject);
    let uuid = uuid::Uuid::new_v4();
    remote.rfc_message_id = format!("<{uuid}@waftmail.local>");
    remote.is_sent = true;
    remote.in_inbox = false;
    let mut local = remote.clone();
    let id = format!("{}:local-sent:{uuid}", a.id);
    local.id = id.clone();
    local.provider_msg_id = Some(id.clone());
    local.remote_uid = None;
    local.uid_validity = None;
    let save = || {
        let write = crate::mail::sync::sent_copy_write(&a);
        db.save_local_draft_checked(local.clone(), &request, None, write).unwrap();
    };
    save();
    let sent = listed(&db, &a.id, "sent", None);
    let token = db.move_with_undo(&ThreadMutationRequest {
        thread_ids: sent.clone(), action: "trash".into(), target_folder_id: None, snooze_until: None,
    }, false).unwrap();
    let items = db.trash_items(&sent, None).unwrap();
    assert_eq!(items.len(), 1);
    assert!(items[0].is_local(), "an SMTP-only copy has no server Trash UID");
    db.purge_trash_item(&items[0]).unwrap();
    assert!(db.draft_request(&id).unwrap().is_none());
    assert!(listed(&db, &a.id, "trash", None).is_empty());
    assert!(db.undo_moves(&[token]).unwrap().is_none());

    // IMAP can reuse the local row ID when it finds the matching server copy.
    save();
    let thread = db.upsert_message(remote).unwrap();
    act(&db, &thread, "trash");
    let synced = db.trash_items(&[thread], Some(&id)).unwrap();
    assert!(!synced[0].is_local());
    assert!(db.purge_trash_item(&items[0]).is_err());
    assert_eq!(db.get_message_for_security(&id).unwrap().unwrap().remote_uid, Some(7));
}

#[test]
fn eyou_and_qq_smtp_use_the_server_filed_copy_in_either_sync_order() {
    use crate::db::DraftWrite;
    use crate::mail::sync::sent_copy_write;

    let db = Database::open_in_memory().unwrap();
    let mut a = own_account(&db, "eyou", ProviderKind::CustomImap, AuthMethod::Password);
    a.server_config.imap_host = "imap.eyoumail.net".into();
    for host in ["smtp.example.invalid", "noteyoumail.net", "smtp.eyoumail.net.example.invalid", "smtp.qq.com.example.invalid"] {
        a.server_config.smtp_host = host.into();
        assert!(matches!(sent_copy_write(&a), DraftWrite::SentCopy));
    }

    let request = req(&a.id);
    let sent = format!("{}:sent", a.id);
    for (uid, host, server_first) in [
        (41, "SMTP.EyouMail.Net.", false), (42, "eyoumail.net", true),
        (43, "SMTP.QQ.COM.", false), (44, "smtp.exmail.qq.com", true),
    ] {
        a.server_config.smtp_host = host.into();
        assert!(matches!(sent_copy_write(&a), DraftWrite::ServerFiledSent));
        let uuid = uuid::Uuid::new_v4();
        let local_id = format!("{}:local-sent:{uuid}", a.id);
        let mut remote = source(&a.id, &sent, 10, &request.subject);
        remote.id = format!("{}:remote:{uid}", a.id);
        remote.provider_msg_id = Some(remote.id.clone());
        remote.remote_uid = Some(uid);
        remote.rfc_message_id = format!("<{uuid}@waftmail.local>");
        remote.is_sent = true;
        remote.is_unread = false;
        remote.in_inbox = false;
        let mut local = remote.clone();
        local.id = local_id.clone();
        local.provider_msg_id = Some(local_id.clone());
        local.remote_uid = None;
        local.uid_validity = None;
        let save = || db.save_local_draft_checked(local, &request, None, sent_copy_write(&a)).unwrap();
        if server_first {
            let remote_id = remote.id.clone();
            db.upsert_message(remote).unwrap();
            save();
            assert!(db.get_message_for_security(&local_id).unwrap().is_none());
            assert_eq!(db.get_message_for_security(&remote_id).unwrap().unwrap().remote_uid, Some(uid));
        } else {
            save();
            assert!(db.sent_copy(&a.id, &local_id).unwrap().is_some());
            assert_eq!(db.count_pending_ops(Some(&a.id)).unwrap(), 0, "no APPEND before sync");
            db.upsert_message(remote).unwrap();
            assert_eq!(db.get_message_for_security(&local_id).unwrap().unwrap().remote_uid, Some(uid));
        }
        assert_eq!(db.count_pending_ops(Some(&a.id)).unwrap(), 0);
    }
}

#[tokio::test]
async fn eyou_upgrade_retires_only_the_legacy_append_and_preserves_the_local_copy() {
    let db = Database::open_in_memory().unwrap();
    let mut a = own_account(&db, "eyou", ProviderKind::CustomImap, AuthMethod::Password);
    a.server_config.smtp_host = "smtp.eyoumail.net".into();
    let request = req(&a.id);
    let secret = crate::credentials::AccountSecret {
        password: None, access_token: None, refresh_token: None, expires_at: None, client_id: None,
    };
    for retry in [false, true] {
        let uuid = uuid::Uuid::new_v4();
        let id = format!("{}:local-sent:{uuid}", a.id);
        let mut local = source(&a.id, &format!("{}:sent", a.id), 0, &request.subject);
        local.id = id.clone();
        local.provider_msg_id = Some(id.clone());
        local.remote_uid = None;
        local.uid_validity = None;
        local.rfc_message_id = format!("<{uuid}@waftmail.local>");
        local.is_sent = true;
        local.in_inbox = false;
        db.save_local_draft_checked(local, &request, None, crate::db::DraftWrite::SentCopy).unwrap();
        let ops = db.list_due_pending_ops(&a.id).unwrap();
        assert_eq!(ops.len(), 1);
        if retry {
            db.fail_pending_op(&ops[0].op_id, "lost confirmation").unwrap();
            db.nudge_failed_flags(&a.id).unwrap();
        }
        let mut session = None;
        crate::mail::sync::drain_pending_ops(&db, &a, &secret, &mut session, |_| {}).await.unwrap();
        assert!(session.is_none());
        assert_eq!(db.count_pending_ops(Some(&a.id)).unwrap(), 0);
        let copy = db.sent_copy(&a.id, &id).unwrap().expect("keep the local sent message");
        assert_eq!(copy.rfc_message_id, format!("<{uuid}@waftmail.local>"));
        assert_eq!(copy.request.text_body, request.text_body);
        assert_eq!(copy.request.attachments[0].data_base64, request.attachments[0].data_base64);
    }
}

#[tokio::test]
async fn cpanel_sent_copy_survives_lost_append_confirmation_without_duplicates() {
    use crate::db::DraftWrite;
    use crate::mail::sync::drain_pending_ops;
    use tokio::io::{AsyncBufReadExt, BufReader};

    let dir = scratch();
    let path = dir.join("cpanel.sqlite");
    let mut db = Database::open(&path).unwrap();
    let a = own_account(&db, "cpanel", ProviderKind::CustomImap, AuthMethod::Password);
    let sent = format!("{}:sent", a.id);
    let request = req(&a.id);
    let uuid = "ba6e8195-73ae-4051-b540-25fab878c3c1";
    let local_id = format!("{}:local-sent:{uuid}", a.id);
    let rfc_id = format!("<{uuid}@waftmail.local>");
    let mut local = source(&a.id, &sent, 0, &request.subject);
    local.id = local_id.clone();
    local.rfc_message_id = rfc_id.clone();
    local.remote_uid = None;
    local.uid_validity = None;
    local.provider_msg_id = Some(local_id.clone());
    local.date = 1_760_000_000_000;
    local.is_unread = false;
    local.in_inbox = false;
    local.is_sent = true;
    db.save_local_draft_checked(local.clone(), &request, None, DraftWrite::SentCopy).unwrap();
    let secret = crate::credentials::AccountSecret {
        password: Some("fixture".into()), access_token: None, refresh_token: None,
        expires_at: None, client_id: None,
    };
    let mut saved_mime = None;
    // A failed search must not lead to APPEND. Then simulate a successful append whose
    // tagged reply was lost, and a new connection that can already see that message.
    for search in ["NO", "EMPTY", "FOUND"] {
        let (client, server) = tokio::io::duplex(8192);
        let server_id = rfc_id.clone();
        let server = tokio::spawn(async move {
            let mut io = BufReader::new(server);
            loop {
                let mut line = String::new();
                if io.read_line(&mut line).await.unwrap() == 0 { return None; }
                let (tag, command) = line.trim_end().split_once(' ').unwrap();
                let extra = match command {
                    command if command.starts_with("LOGIN ") => "",
                    "LIST \"\" *" => concat!(
                        "* LIST () \".\" INBOX\r\n",
                        "* LIST () \".\" INBOX.Sent\r\n",
                        "* LIST () \".\" Projects.Sent\r\n",
                    ),
                    "EXAMINE \"INBOX.Sent\"" => "* 0 EXISTS\r\n* OK [UIDVALIDITY 10] valid\r\n",
                    command if command == format!("UID SEARCH HEADER Message-ID \"{server_id}\"") => {
                        if search == "NO" {
                            io.write_all(format!("{tag} NO temporarily unavailable\r\n").as_bytes()).await.unwrap();
                            continue;
                        }
                        if search == "FOUND" { "* SEARCH 41\r\n" } else { "* SEARCH\r\n" }
                    }
                    command if command.starts_with(r#"APPEND "INBOX.Sent" (\Seen) {"#) => {
                        assert_eq!(search, "EMPTY");
                        let (_, literal) = command.rsplit_once('{').unwrap();
                        let len = literal.trim_end_matches('}').parse::<usize>().unwrap();
                        io.write_all(b"+ Send literal\r\n").await.unwrap();
                        let mut bytes = vec![0; len];
                        io.read_exact(&mut bytes).await.unwrap();
                        let mut end = [0; 2];
                        io.read_exact(&mut end).await.unwrap();
                        assert_eq!(&end, b"\r\n");
                        return Some(bytes);
                    }
                    _ => panic!("Unexpected IMAP command: {command}"),
                };
                io.write_all(format!("{extra}{tag} OK done\r\n").as_bytes()).await.unwrap();
            }
        });
        let mut session = Some(archive_session(Box::new(client)).await);
        let result = drain_pending_ops(&db, &a, &secret, &mut session, |_| {}).await;
        assert_eq!(result.is_ok(), search == "FOUND", "{result:?}");
        drop(session);
        let mime = server.await.unwrap();
        assert_eq!(mime.is_some(), search == "EMPTY");
        if mime.is_some() {
            saved_mime = mime;
            drop(db);
            db = Database::open(&path).unwrap();
        }
        assert_eq!(db.count_pending_ops(Some(&a.id)).unwrap(), i64::from(search != "FOUND"));
        db.nudge_failed_flags(&a.id).unwrap();
    }

    let bytes = saved_mime.unwrap();
    let parsed = mail_parser::MessageParser::default().parse(&bytes).unwrap();
    let wire_id = parsed.message_id().unwrap();
    assert_eq!(format!("<{wire_id}>"), rfc_id);
    assert_eq!(parsed.bcc().and_then(|bcc| bcc.first()).and_then(|addr| addr.address()), Some(request.bcc[0].as_str()));
    assert_eq!(parsed.attachment(0).unwrap().contents(), b"hello");
    let folder = db.upsert_catalog_folder(&a.id, "Sent", "INBOX.Sent", "sent", None, 42, Some(true), None).unwrap();
    let mut remote = source(&a.id, &folder, 10, &request.subject);
    remote.rfc_message_id = format!("<{wire_id}>");
    remote.in_inbox = false;
    remote.is_unread = false;
    remote.remote_uid = Some(41);
    remote.uid_validity = Some(10);
    remote.is_sent = true;
    let thread = db.upsert_message(remote).unwrap();
    let detail = db.get_thread_detail(&thread).unwrap().unwrap();
    assert_eq!(detail.messages.len(), 1);
    assert_eq!(detail.messages[0].id, local_id);
    assert_eq!(detail.messages[0].remote_uid, Some(41));
    db.save_local_draft_checked(local, &request, None, DraftWrite::SentCopy).unwrap();
    assert_eq!(db.count_pending_ops(Some(&a.id)).unwrap(), 0, "a copy already fetched from Sent needs no write");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn confirmed_reply_marks_the_original_and_syncs_its_imap_flag() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let db = Database::open_in_memory().unwrap();
    let a = own_account(&db, "reply", ProviderKind::CustomImap, AuthMethod::Password);
    let other = own_account(&db, "other", ProviderKind::CustomImap, AuthMethod::Password);
    let inbox = format!("{}:inbox", a.id);
    let mail = source(&a.id, &inbox, 10, "question");
    let id = mail.id.clone();
    let original = mail.rfc_message_id.clone();
    let thread = db.upsert_message(mail).unwrap();
    let unrelated = source(&other.id, &format!("{}:inbox", other.id), 10, "question");
    let unrelated_id = unrelated.id.clone();
    db.upsert_message(unrelated).unwrap();

    let mut reply = req(&a.id);
    reply.thread_id = Some(thread.clone());
    assert!(!db.record_confirmed_reply(&reply, true).unwrap(), "forward or new mail");
    reply.in_reply_to = Some(original.clone());
    reply.account_id = other.id;
    assert!(!db.record_confirmed_reply(&reply, true).unwrap(), "different sending account");
    reply.account_id = a.id.clone();
    assert!(db.record_confirmed_reply(&reply, true).unwrap());
    assert!(!db.record_confirmed_reply(&reply, true).unwrap(), "same reply was already recorded");
    assert!(!db.get_message_for_security(&unrelated_id).unwrap().unwrap().is_answered);
    assert!(db.get_thread_detail(&thread).unwrap().unwrap().summary.is_answered);
    db.finish_imap_folder(&inbox, 10, 8, &[], &[(7, (false, false, false, false))], &[]).unwrap();
    assert!(db.get_message_for_security(&id).unwrap().unwrap().is_answered, "an older sync must not undo the local fact");

    let (client, server) = tokio::io::duplex(4096);
    let wire = tokio::spawn(async move {
        let mut io = BufReader::new(server);
        let mut commands = Vec::new();
        loop {
            let mut line = String::new();
            if io.read_line(&mut line).await.unwrap() == 0 { break; }
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            if command == "SELECT \"INBOX\"" {
                io.write_all(b"* 1 EXISTS\r\n* OK [UIDVALIDITY 10] valid\r\n").await.unwrap();
            }
            io.write_all(format!("{tag} OK done\r\n").as_bytes()).await.unwrap();
            commands.push(command.to_owned());
        }
        commands
    });
    let secret = crate::credentials::AccountSecret {
        password: Some("fixture".into()), access_token: None, refresh_token: None,
        expires_at: None, client_id: None,
    };
    let mut session = Some(archive_session(Box::new(client)).await);
    crate::mail::sync::drain_pending_ops(&db, &a, &secret, &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = wire.await.unwrap();
    assert_eq!(&commands[1..], &[r#"SELECT "INBOX""#, r"UID STORE 7 +FLAGS.SILENT (\Answered)"]);

    let mut follow_up = source(&a.id, &inbox, 10, "follow-up");
    follow_up.id = format!("{inbox}:10:8");
    follow_up.provider_msg_id = Some(follow_up.id.clone());
    follow_up.remote_uid = Some(8);
    follow_up.in_reply_to = original;
    follow_up.date += 1;
    assert_eq!(db.upsert_message(follow_up).unwrap(), thread);
    assert!(!db.get_thread_detail(&thread).unwrap().unwrap().summary.is_answered);
    assert!(db.get_message_for_security(&id).unwrap().unwrap().is_answered);
}

#[test]
fn the_menu_bar_bubble_is_shown_once_ever() {
    let db = Database::open_in_memory().unwrap();
    assert!(db.take_first_menu_bar_bubble().unwrap());
    assert!(!db.take_first_menu_bar_bubble().unwrap());
    assert!(!db.take_first_menu_bar_bubble().unwrap());
}

#[test]
fn tray_unread_uses_only_real_inbox_threads() {
    let db = Database::open_in_memory().unwrap();
    db.seed_demo_if_empty().unwrap();
    assert!(!db.has_unread_inbox().unwrap());
    assert_eq!(db.unread_inbox_count().unwrap(), 0, "the sample mailbox is never counted");
    let a = own_account(&db, "tray", ProviderKind::CustomImap, AuthMethod::Password);
    let inbox = format!("{}:inbox", a.id);
    let mut mail = source(&a.id, &inbox, 1, "new inbox mail");
    let mut spam = source(&a.id, &inbox, 1, "spam");
    spam.id.push_str(":spam");
    spam.remote_uid = Some(8);
    spam.in_inbox = false;
    spam.is_spam = true;
    db.upsert_message(spam).unwrap();
    assert!(!db.has_unread_inbox().unwrap());
    assert_eq!(db.unread_inbox_count().unwrap(), 0);
    db.upsert_message(mail.clone()).unwrap();
    assert!(db.has_unread_inbox().unwrap());
    assert_eq!(db.unread_inbox_count().unwrap(), 1);
    let mut other = source(&a.id, &inbox, 2, "another conversation");
    other.remote_uid = Some(9);
    db.upsert_message(other).unwrap();
    assert_eq!(db.unread_inbox_count().unwrap(), 2);
    mail.is_unread = false;
    db.upsert_message(mail).unwrap();
    assert!(db.has_unread_inbox().unwrap());
    assert_eq!(db.unread_inbox_count().unwrap(), 1);
}

#[test]
fn replied_flag_upgrade_keeps_cached_messages_and_imap_uid_cursors() {
    let dir = scratch();
    let path = dir.join("upgrade.sqlite");
    let db = Database::open(&path).unwrap();
    let a = own_account(&db, "upgrade", ProviderKind::CustomImap, AuthMethod::Password);
    let inbox = format!("{}:inbox", a.id);
    let snapshot = format!("imap_snapshot:{inbox}");
    let mail = source(&a.id, &inbox, 10, "original body");
    let id = mail.id.clone();
    db.upsert_message(mail).unwrap();
    db.finish_imap_folder(&inbox, 10, 8, &[], &[], &[]).unwrap();
    db.set_sync_cursor(&a.id, &snapshot, "before").unwrap();
    db.set_sync_cursor(&a.id, "other_scope", "keep").unwrap();
    drop(db);
    rusqlite::Connection::open(&path).unwrap().execute_batch(
        "ALTER TABLE messages DROP COLUMN is_answered;
         ALTER TABLE messages DROP COLUMN answered_here;
         ALTER TABLE threads DROP COLUMN is_answered;
         PRAGMA user_version=11;"
    ).unwrap();
    let db = Database::open(&path).unwrap();
    let message = db.get_message_for_security(&id).unwrap().unwrap();
    assert!(!message.is_answered);
    assert_eq!(message.text_body, "original body");
    assert_eq!(db.get_folder_sync_info(&a.id, "INBOX").unwrap(), (10, 8));
    assert_eq!(db.get_sync_cursor(&a.id, &snapshot).unwrap(), None);
    assert_eq!(db.get_sync_cursor(&a.id, "other_scope").unwrap().as_deref(), Some("keep"));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn folder_path_upgrade_preserves_v12_messages_drafts_and_folder_identity() {
    let dir = scratch();
    let path = dir.join("v12.sqlite");
    let db = Database::open(&path).unwrap();
    let a = own_account(&db, "upgrade-path", ProviderKind::CustomImap, AuthMethod::Password);
    let folder = db.upsert_folder(&a.id, "Projects", "INBOX.Work.Projects", "label", None, 12).unwrap();
    let mail = source(&a.id, &folder, 9, "cached in Projects");
    let id = mail.id.clone();
    db.upsert_message(mail).unwrap();
    let draft = persist_draft(&db, req(&a.id), None).unwrap();
    drop(db);

    let original = rusqlite::Connection::open(&path).unwrap();
    original.execute_batch("ALTER TABLE folders DROP COLUMN display_path_json; PRAGMA user_version=12;").unwrap();
    drop(original);
    let db = Database::open(&path).unwrap();
    let folders = db.list_folders(Some(&a.id)).unwrap();
    let legacy = folders.iter().find(|row| row.id == folder).unwrap();
    assert_eq!(legacy.remote_name, "INBOX.Work.Projects");
    assert!(legacy.path_segments.is_none());
    assert_eq!(db.get_message_for_security(&id).unwrap().unwrap().text_body, "cached in Projects");
    assert_eq!(db.edit_draft(&draft, false).unwrap().unwrap().bcc, vec!["private@example.invalid"]);
    assert_eq!(
        db.upsert_catalog_folder(&a.id, "Projects", &legacy.remote_name, "label", None, 12, Some(false),
            Some(&["INBOX".into(), "Work".into(), "Projects".into()])
        ).unwrap(),
        folder,
    );
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

fn inbox_message(db: &Database, a: &str, uid: i64, subject: &str) -> String {
    let mut message = source(a, &format!("{a}:inbox"), 10, subject);
    message.id = format!("{a}:inbox:10:{uid}");
    message.provider_msg_id = Some(message.id.clone());
    message.rfc_message_id = format!("<{subject}-{uid}@example.invalid>");
    message.remote_uid = Some(uid);
    db.upsert_message(message).unwrap()
}

#[tokio::test]
async fn ninety_nine_gmail_reads_batch_across_labels_and_keep_later_unread_ordered() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "batch-gmail", ProviderKind::Gmail, AuthMethod::Password);
    let folders: Vec<_> = ["INBOX", "A", "B"].into_iter().map(|name| {
        db.upsert_catalog_folder(&account.id, name, name, "label", None, 1, None, None).unwrap()
    }).collect();
    let mut threads = Vec::new();
    for uid in 1..=99 {
        let mut first = None;
        for folder in &folders {
            let mut input = source(&account.id, folder, 10, &format!("message {uid}"));
            input.id = format!("{folder}:{uid}");
            input.remote_uid = Some(uid);
            input.provider_msg_id = Some(format!("gmail-imap:{uid}"));
            input.rfc_message_id = format!("<message-{uid}@example.invalid>");
            first = Some(db.upsert_message(input).unwrap());
        }
        threads.push(first.unwrap());
    }
    let enqueue = |id, action: &str| db.mutate_threads(&ThreadMutationRequest {
        thread_ids: id, action: action.into(), target_folder_id: None, snooze_until: None,
    }).unwrap();
    assert_eq!(enqueue(threads.clone(), "read").len(), 99);
    enqueue(vec![threads[0].clone()], "unread");
    let (client, server) = tokio::io::duplex(32_768);
    let server = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        let mut reader = BufReader::new(reader);
        let mut commands = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).await.unwrap() == 0 { break; }
            let (tag, command) = line.trim().split_once(' ').unwrap();
            if command.starts_with("SELECT ") {
                writer.write_all(b"* 99 EXISTS\r\n* OK [UIDVALIDITY 10] valid\r\n").await.unwrap();
            }
            writer.write_all(format!("{tag} OK done\r\n").as_bytes()).await.unwrap();
            commands.push(command.to_owned());
        }
        commands
    });
    let mut session = Some(archive_session(Box::new(client)).await);
    let mut progress = Vec::new();
    let secret = crate::credentials::AccountSecret {
        password: Some("fixture".into()), access_token: None, refresh_token: None, expires_at: None, client_id: None,
    };
    crate::mail::sync::drain_pending_ops(&db, &account, &secret, &mut session, |count| progress.push(count)).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    let stores: Vec<_> = commands.iter().filter(|cmd| cmd.starts_with("UID STORE ")).collect();
    assert_eq!(stores.len(), 6, "three batched reads followed by three writes for the newer unread");
    assert!(stores[..3].iter().all(|cmd| cmd.split_whitespace().nth(2).unwrap().split(',').count() == 99
        && cmd.ends_with(r"+FLAGS.SILENT (\Seen)")));
    assert!(stores[3..].iter().all(|cmd| *cmd == r"UID STORE 1 -FLAGS.SILENT (\Seen)"));
    assert_eq!(progress, [1, 0]);
    assert_eq!(db.count_pending_ops(Some(&account.id)).unwrap(), 0);

    let paused = enqueue(vec![threads[0].clone()], "read").remove(0);
    db.mark_op_for_review(&paused.op_id, &format!("{}Fixture", crate::mail::sync::FLAG_RETRIES_EXHAUSTED)).unwrap();
    let later = enqueue(vec![threads[0].clone()], "unread").remove(0);
    assert!(db.list_due_pending_ops(&account.id).unwrap().is_empty());
    assert_eq!(db.retry_review_op(&paused.op_id).unwrap(), Some((account.id.clone(), false)));
    assert_eq!(db.list_due_pending_ops(&account.id).unwrap().into_iter().map(|op| op.op_id).collect::<Vec<_>>(),
        [paused.op_id, later.op_id]);
}

#[tokio::test]
async fn local_cleanup_rechecks_uid_and_preserves_drafts_and_pending_threads() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "storage-fixture", ProviderKind::Gmail, AuthMethod::Password);
    let folder = format!("{}:inbox", account.id);
    let mut threads = Vec::new();
    for uid in 1..=4 {
        let mut input = source(&account.id, &folder, 10, &format!("storage fixture {uid}"));
        input.id = format!("{folder}:{uid}");
        input.remote_uid = Some(uid);
        input.provider_msg_id = Some(format!("gmail-imap:{uid}"));
        input.rfc_message_id = format!("<cache-{uid}@example.invalid>");
        input.html_body = "<p>Cached body</p>".into();
        input.text_body = "Cached body".into();
        input.date = 1;
        input.is_draft = uid == 3;
        threads.push(db.upsert_message(input).unwrap());
    }
    db.finish_imap_folder(&folder, 10, 5, &[], &[], &[]).unwrap();
    db.mutate_threads(&ThreadMutationRequest {
        thread_ids: vec![threads[3].clone()], action: "read".into(), target_folder_id: None, snooze_until: None,
    }).unwrap();
    let cutoff = 1_700_000_000_000;
    let locations = db.older_cache_locations(&account.id, cutoff).unwrap();
    assert_eq!(locations.len(), 2, "draft and pending thread are protected before remote checking");
    assert_eq!(db.older_cache_usage(&account.id, cutoff).unwrap().0, 2);
    let (client, server) = tokio::io::duplex(4096);
    let server = tokio::spawn(async move {
        let mut server = BufReader::new(server);
        loop {
            let mut line = String::new();
            if server.read_line(&mut line).await.unwrap() == 0 { break; }
            let (tag, cmd) = line.trim().split_once(' ').unwrap();
            let mut reply = String::new();
            if cmd.starts_with("EXAMINE") {
                reply.push_str("* 1 EXISTS\r\n* OK [UIDVALIDITY 10] good\r\n");
            } else if cmd.starts_with("UID SEARCH BEFORE") {
                // UID 2 disappeared remotely. Its local body must be preserved.
                reply.push_str("* SEARCH 1\r\n");
            } else if cmd == "UID FETCH 1 (UID BODY.PEEK[])" {
                let body = "From: sender@example.invalid\r\nSubject: Storage fixture\r\n\r\nCached body\r\n";
                reply.push_str(&format!("* 1 FETCH (UID 1 BODY[] {{{}}}\r\n{body})\r\n", body.len()));
            }
            reply.push_str(&format!("{tag} OK done\r\n"));
            server.get_mut().write_all(reply.as_bytes()).await.unwrap();
        }
    });
    let mut session = archive_session(Box::new(client)).await;
    let verified = crate::mail::cache::verify_locations(&mut session, &locations, Some(cutoff)).await.unwrap();
    assert_eq!(verified.len(), 1);
    assert_eq!(db.evict_verified_bodies(&account.id, &verified).unwrap(), 1);
    let id = &verified[0].id;
    let version = |index: usize| db.get_thread_view(&threads[index], false).unwrap().unwrap().messages[0].body_version.unwrap();
    assert!(db.get_message_body(id, version(0)).unwrap().is_none());
    assert_eq!(db.get_message_body(&format!("{folder}:2"), version(1)).unwrap().unwrap().text_body, "Cached body");
    assert_eq!(db.get_message_body(&format!("{folder}:3"), version(2)).unwrap().unwrap().text_body, "Cached body");
    assert_eq!(db.get_message_body(&format!("{folder}:4"), version(3)).unwrap().unwrap().text_body, "Cached body");
    let unchanged_version = version(0);
    let bytes = crate::mail::imap::read_location_bytes(&mut session, "INBOX", 10, 1).await.unwrap();
    drop(session);
    server.await.unwrap();
    assert!(String::from_utf8(bytes).unwrap().ends_with("Cached body\r\n"));
    db.restore_evicted_body(&account.id, &verified[0], unchanged_version, "<p>Cached body</p>", "Cached body").unwrap();
    assert_eq!(db.get_message_body(id, unchanged_version).unwrap().unwrap().text_body, "Cached body");
    assert_eq!(db.count_pending_ops(Some(&account.id)).unwrap(), 1);
}

fn queue_archive(db: &Database, thread: &str) -> (PendingOp, crate::db::MutationOpPayload) {
    let op = db
        .mutate_threads(&ThreadMutationRequest {
            thread_ids: vec![thread.into()],
            action: "archive".into(),
            target_folder_id: None,
            snooze_until: None,
        })
        .unwrap()
        .remove(0);
    let payload = serde_json::from_str(&op.payload_json).unwrap();
    (op, payload)
}

fn mutate_inbox_thread(db: &Database, thread: &str, action: &str) -> Vec<PendingOp> {
    db.mutate_thread_scope(&ThreadMutationRequest {
        thread_ids: vec![thread.into()],
        action: action.into(),
        target_folder_id: None,
        snooze_until: None,
    }, Some(false)).unwrap()
}

#[tokio::test]
async fn undoing_an_unsent_imap_archive_stops_even_a_move_already_read_by_sync() {
    use crate::mail::imap;
    let db = Database::open_in_memory().unwrap();
    let a = own_account(&db, "undo", ProviderKind::CustomImap, AuthMethod::Password).id;
    db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
    let thread = inbox_message(&db, &a, 7, "digest");
    let location = || {
        let summary = db.get_thread_detail(&thread).unwrap().unwrap().summary;
        (summary.in_inbox, summary.is_archived)
    };
    assert_eq!(mutate_inbox_thread(&db, &thread, "archive").len(), 1);
    assert_eq!(location(), (false, true));

    // The worker has the old Inbox UID in hand, but hasn't started the MOVE.
    let op = db.list_due_pending_ops(&a).unwrap().remove(0);
    let payload: crate::db::MutationOpPayload = serde_json::from_str(&op.payload_json).unwrap();
    assert_eq!(payload.action, "archive");
    assert_eq!(payload.remote_uids, [("INBOX".to_owned(), 7)]);
    assert_eq!(payload.uid_validities.get("INBOX"), Some(&10));
    assert!(mutate_inbox_thread(&db, &thread, "unarchive").is_empty());
    assert_eq!(location(), (true, false));
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);

    let (stream, server) = archive_server(None, true, false);
    let mut session = archive_session(stream).await;
    let mut moves = imap::ImapMoveContext::default();
    let mut started = false;
    imap::apply_imap_action(&mut session, &db, &a, &op.op_id, &payload, None, &mut moves, &mut started)
        .await
        .unwrap();
    drop(session);
    let commands = server.await.unwrap();
    assert!(!started);
    assert!(commands.iter().all(|cmd| !cmd.starts_with("UID MOVE ")));

    // Opening the newsletter can queue its automatic read before the archive.
    let read = mutate_inbox_thread(&db, &thread, "read").remove(0);
    assert_eq!(mutate_inbox_thread(&db, &thread, "archive").len(), 1);
    assert!(mutate_inbox_thread(&db, &thread, "unarchive").is_empty());
    let remaining = db.list_due_pending_ops(&a).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].op_id, read.op_id);
    assert_eq!(location(), (true, false));
}

#[test]
fn unarchive_keeps_an_imap_archive_under_review_or_with_a_newer_action_or_target() {
    for case in ["review", "intervening", "prior_move", "uid", "epoch", "folder_epoch", "oauth"] {
        let db = Database::open_in_memory().unwrap();
        let a = if case == "oauth" {
            own_account(&db, "undo", ProviderKind::Gmail, AuthMethod::Oauth)
        } else {
            own_account(&db, "undo", ProviderKind::CustomImap, AuthMethod::Password)
        }.id;
        db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
        let mut mail = source(&a, &format!("{a}:inbox"), 10, "digest");
        let thread = db.upsert_message(mail.clone()).unwrap();
        let change = |action: &str| {
            let mut ops = mutate_inbox_thread(&db, &thread, action);
            assert_eq!(ops.len(), 1, "{case}: {action}");
            ops.remove(0).op_id
        };
        let mut expected = Vec::new();
        if case == "prior_move" {
            expected.push(change("archive"));
        }
        let archive = change("archive");
        expected.push(archive.clone());
        match case {
            "review" => assert!(db.mark_op_for_review(&archive, crate::mail::imap::MOVE_OUTCOME_UNKNOWN).unwrap()),
            "intervening" => expected.push(change("star")),
            "folder_epoch" => db.set_folder_sync_info(&a, "INBOX", 11, 8).unwrap(),
            "oauth" | "prior_move" => {}
            "uid" | "epoch" => {
                mail.in_inbox = false;
                if case == "uid" {
                    mail.remote_uid = Some(8);
                } else {
                    mail.uid_validity = Some(11);
                }
                assert_eq!(db.upsert_message(mail).unwrap(), thread);
            }
            _ => unreachable!(),
        }
        expected.push(change("unarchive"));
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), expected.len() as i64, "{case}");
        let due = db.list_due_pending_ops(&a).unwrap();
        if case == "review" {
            assert_eq!(db.sync_review_items().unwrap()[0].id, archive);
            assert!(due.is_empty(), "an uncertain MOVE must block the undo");
        } else {
            assert_eq!(due.into_iter().map(|op| op.op_id).collect::<Vec<_>>(), expected, "{case}");
        }
    }
}

/// The notes of earlier versions are only about the archive, and don't say so.
#[test]
fn an_archive_noted_before_an_upgrade_is_still_undone() {
    let dir = scratch();
    let path = dir.join("moves-upgrade.sqlite");
    let db = Database::open(&path).unwrap();
    let a = own_account(&db, "undo", ProviderKind::CustomImap, AuthMethod::Password).id;
    db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
    let thread = inbox_message(&db, &a, 7, "digest");
    let (op, _) = queue_archive(&db, &thread);
    db.complete_pending_op(&op.op_id).unwrap();
    drop(db);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(
        "ALTER TABLE archive_origins DROP COLUMN target_folder_id;
         ALTER TABLE archive_origins DROP COLUMN target_epoch;
         ALTER TABLE archive_origins DROP COLUMN target_uid;
         ALTER TABLE archive_origins DROP COLUMN min_uid;"
    ).unwrap();
    drop(raw);

    let db = Database::open(&path).unwrap();
    let back = mutate_inbox_thread(&db, &thread, "unarchive").remove(0);
    let payload: crate::db::MutationOpPayload = serde_json::from_str(&back.payload_json).unwrap();
    assert_eq!(payload.rfc_message_ids, ["<digest-7@example.invalid>"]);
    assert_eq!(payload.target_folder_id, Some(format!("{a}:inbox")));
    assert!(db.get_thread_detail(&thread).unwrap().unwrap().summary.in_inbox);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn upgrading_mixed_move_notes_keeps_only_real_archive_origins() {
    let dir = scratch();
    let path = dir.join("mixed-moves.sqlite");
    let db = Database::open(&path).unwrap();
    let a = own_account(&db, "mixed", ProviderKind::CustomImap, AuthMethod::Password).id;
    db.set_folder_sync_info(&a, "INBOX", 10, 9).unwrap();
    let archived = inbox_message(&db, &a, 7, "archive");
    let other = inbox_message(&db, &a, 8, "other");
    let (archive, _) = queue_archive(&db, &archived);
    let (later, _) = queue_archive(&db, &other);
    drop(db);

    // A previous version kept short-lived notes for all moves in this table.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(
        "ALTER TABLE archive_origins ADD COLUMN moved_to TEXT NOT NULL DEFAULT 'archive';
         ALTER TABLE archive_origins ADD COLUMN came_from TEXT;
         UPDATE archive_origins SET moved_to='spam' WHERE remote_uid=8;"
    ).unwrap();
    raw.execute(
        "UPDATE pending_ops SET payload_json=json_set(payload_json,'$.moved',
         json_array(json_array('spam','<other-8@example.invalid>'))) WHERE op_id=?1", [&later.op_id],
    ).unwrap();
    drop(raw);

    let db = Database::open(&path).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    let note: String = raw.query_row("SELECT thread_id FROM archive_origins", [], |r| r.get(0)).unwrap();
    assert_eq!(note, archived);
    assert_eq!(raw.query_row("SELECT COUNT(*) FROM archive_origins", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert!(db.get_thread_detail(&other).unwrap().is_some());
    let due = db.list_due_pending_ops(&a).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].op_id, archive.op_id);
    assert_eq!(db.sync_review_items().unwrap()[0].id, later.op_id);
    drop(raw);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A mail server that keeps its mail: moves give it a new number in the other folder, and a
/// search only finds what is there. `INBOX` starts with 7, `Sent Messages` with 3.
fn moving_server() -> (crate::mail::imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
    moving_server_with(&[("INBOX", 7, "<digest-7@example.invalid>"), ("Sent Messages", 3, "<answer-3@example.invalid>")])
}

/// The same with other mail: folder, number and Message-ID. The first message moved gets 41.
fn moving_server_with(
    mail: &[(&str, u32, &'static str)],
) -> (crate::mail::imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
    use std::collections::BTreeMap;
    use tokio::io::{AsyncBufReadExt, BufReader};
    let (client, wire) = tokio::io::duplex(64 * 1024);
    let mut mail: BTreeMap<(String, u32), &str> = mail.iter().map(|(folder, uid, id)| (((*folder).to_owned(), *uid), *id)).collect();
    let task = tokio::spawn(async move {
        let (read, mut write) = tokio::io::split(wire);
        let mut lines = BufReader::new(read).lines();
        let mut commands = Vec::new();
        let mut next = 40;
        let mut selected = String::new();
        while let Some(line) = lines.next_line().await.unwrap() {
            let (tag, cmd) = line.split_once(' ').unwrap();
            commands.push(cmd.to_owned());
            let mut reply = String::new();
            let quoted = |text: &str| text.trim().trim_matches('"').to_owned();
            if cmd.starts_with("LIST ") {
                for name in ["INBOX", "Sent Messages", "Drafts", "Deleted Messages", "Archive", "Junk", "Travel", "Work"] {
                    reply += &format!("* LIST (\\HasNoChildren) \"/\" \"{name}\"\r\n");
                }
            } else if cmd == "CAPABILITY" {
                reply.push_str("* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n");
            } else if let Some(name) = cmd.strip_prefix("SELECT ") {
                selected = quoted(name);
                reply.push_str("* 1 EXISTS\r\n* OK [UIDVALIDITY 10] epoch\r\n* OK [UIDNEXT 60] next\r\n");
            } else if let Some(query) = cmd.strip_prefix("UID SEARCH ") {
                let found = mail.iter().filter(|((folder, uid), id)| *folder == selected && match query.strip_prefix("UID ") {
                    Some(uids) => uids.split(',').any(|wanted| wanted.parse() == Ok(*uid)),
                    None => quoted(query.trim_start_matches("HEADER Message-ID ")) == **id,
                }).map(|((_, uid), _)| uid.to_string()).collect::<Vec<_>>();
                reply += &format!("* SEARCH {}\r\n", found.join(" "));
            } else if let Some(rest) = cmd.strip_prefix("UID FETCH ") {
                let uid = rest.split_whitespace().next().unwrap();
                if let Some(id) = mail.get(&(selected.clone(), uid.parse().unwrap())) {
                    reply += &message_id_fetch(uid, id);
                }
            } else if let Some(rest) = cmd.strip_prefix("UID MOVE ") {
                let (uids, target) = rest.split_once(' ').unwrap();
                for uid in uids.split(',') {
                    if let Some(id) = mail.remove(&(selected.clone(), uid.parse().unwrap())) {
                        next += 1;
                        mail.insert((quoted(target), next), id);
                    }
                }
            }
            reply += &format!("{tag} OK done\r\n");
            write.write_all(reply.as_bytes()).await.unwrap();
        }
        // Where everything ended up, after the commands.
        commands.extend(mail.into_iter().map(|((folder, _), id)| format!("ends in {folder}: {id}")));
        commands
    });
    (Box::new(client), task)
}

/// Undoing an archive the server has already carried out, at each point of the sync that
/// follows: before any folder was read again, between the Inbox and the archive, and after.
#[tokio::test]
async fn an_archive_the_server_has_done_is_undone_wherever_the_sync_has_got_to() {
    for reached in ["nothing", "inbox", "archive"] {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, "undo-late", ProviderKind::CustomImap, AuthMethod::Password);
        let a = account.id.clone();
        db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
        let sent = db.upsert_catalog_folder(&a, "Sent Messages", "Sent Messages", "sent", None, 20, None, None).unwrap();
        let archive = db.upsert_catalog_folder(&a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
        // The conversation has the user's own answer in it, which is archived along with it.
        let thread = inbox_message(&db, &a, 7, "digest");
        let mut answer = source(&a, &sent, 10, "digest");
        answer.id = format!("{sent}:10:3");
        answer.rfc_message_id = "<answer-3@example.invalid>".into();
        answer.in_reply_to = "<digest-7@example.invalid>".into();
        answer.remote_uid = Some(3);
        answer.is_sent = true;
        answer.in_inbox = false;
        assert_eq!(db.upsert_message(answer).unwrap(), thread, "{reached}");

        let (stream, server) = moving_server();
        let mut session = Some(archive_session(stream).await);
        assert_eq!(mutate_inbox_thread(&db, &thread, "archive").len(), 1, "{reached}");
        crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0, "{reached}");

        // The sync: gone from the Inbox (and Sent), then read again in the archive.
        if reached != "nothing" {
            db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[]).unwrap();
        }
        if reached == "archive" {
            db.finish_imap_folder(&sent, 10, 8, &[3], &[], &[]).unwrap();
            for (uid, id, reply) in [(41, "<digest-7@example.invalid>", ""), (42, "<answer-3@example.invalid>", "<digest-7@example.invalid>")] {
                let mut moved = source(&a, &archive, 10, "digest");
                moved.id = format!("{archive}:10:{uid}");
                moved.rfc_message_id = id.into();
                moved.in_reply_to = reply.into();
                moved.remote_uid = Some(uid);
                moved.in_inbox = false;
                assert_ne!(db.upsert_message(moved).unwrap(), thread, "read again as a new conversation");
            }
            assert!(db.get_thread_detail(&thread).unwrap().is_none());
        }

        let ops = mutate_inbox_thread(&db, &thread, "unarchive");
        let targets: Vec<_> = ops.iter().map(|op| payload_of(op).target_folder_id.unwrap()).collect();
        assert_eq!(targets, [format!("{a}:inbox"), sent.clone()], "{reached}: the Inbox first, the answer back to Sent");
        if reached == "archive" {
            assert_eq!(listed(&db, &a, "inbox", None).len(), 1, "listed in the Inbox at once");
        }
        crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
        drop(session);
        let commands = server.await.unwrap();
        let ends: Vec<_> = commands.iter().filter(|c| c.starts_with("ends in ")).cloned().collect();
        assert_eq!(ends, [
            "ends in INBOX: <digest-7@example.invalid>",
            "ends in Sent Messages: <answer-3@example.invalid>",
        ], "{reached}: {commands:?}");
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0, "{reached}");

        if reached == "nothing" {
            db.finish_imap_folder(&sent, 10, 8, &[3], &[], &[]).unwrap();
            assert_eq!(listed(&db, &a, "sent", None), [thread.clone()], "visible until the new Sent UID arrives");
        }
        // Undone once. Pressed again with nothing left to undo, it says so.
        if reached == "inbox" {
            db.finish_imap_folder(&sent, 10, 8, &[3], &[], &[]).unwrap();
            let again = db.mutate_thread_scope(&ThreadMutationRequest {
                thread_ids: vec![thread.clone()], action: "unarchive".into(), target_folder_id: None, snooze_until: None,
            }, Some(false));
            assert_eq!(again.unwrap_err(), "找不到原邮件");
        }
    }
}

/// The folders of [`moving_server`], with one conversation listed as number 7 in `start`.
struct MovedMail {
    db: Database,
    account: Account,
    folders: HashMap<&'static str, String>,
}

impl MovedMail {
    const ID: &'static str = "<trip@example.invalid>";

    fn new(name: &str) -> Self {
        Self::with_db(name, Database::open_in_memory().unwrap())
    }

    fn with_db(name: &str, db: Database) -> Self {
        let account = own_account(&db, name, ProviderKind::CustomImap, AuthMethod::Password);
        let a = &account.id;
        db.set_folder_sync_info(a, "INBOX", 10, 8).unwrap();
        let mut folders = HashMap::from([("INBOX", format!("{a}:inbox"))]);
        for (name, role) in [("Archive", "archive"), ("Junk", "spam"), ("Deleted Messages", "trash"), ("Travel", "label"), ("Work", "label")] {
            folders.insert(name, db.upsert_catalog_folder(a, name, name, role, None, 20, None, None).unwrap());
        }
        Self { db, account, folders }
    }

    /// What a sync stores when it reads the message in `folder`; returns its conversation.
    fn read(&self, folder: &str, uid: i64) -> String {
        let id = &self.folders[folder];
        self.db.set_folder_sync_info(&self.account.id, folder, 10, uid + 1).unwrap();
        let mut message = source(&self.account.id, id, 10, "trip");
        message.id = format!("{id}:imap:10:{uid}");
        message.provider_msg_id = Some(format!("{id}:10:{uid}"));
        message.rfc_message_id = Self::ID.into();
        message.remote_uid = Some(uid);
        message.in_inbox = folder == "INBOX";
        message.is_spam = folder == "Junk";
        message.is_trash = folder == "Deleted Messages";
        self.db.upsert_message(message).unwrap()
    }

    /// One action as the windows ask for it, `move:` followed by the folder's name.
    fn act(&self, thread: &str, action: &str) -> Vec<PendingOp> {
        let (action, target) = action.split_once(':').map_or((action, None), |(action, name)| (action, Some(self.folders[name].clone())));
        self.db.mutate_threads(&ThreadMutationRequest {
            thread_ids: vec![thread.into()], action: action.into(), target_folder_id: target, snooze_until: None,
        }).unwrap()
    }

    async fn send(&self, session: &mut Option<crate::mail::imap::ImapSession>) {
        crate::mail::sync::drain_pending_ops(&self.db, &self.account, &password_secret(), session, |_| {}).await.unwrap();
        assert_eq!(self.db.count_pending_ops(Some(&self.account.id)).unwrap(), 0);
    }

    /// The folders whose list shows something.
    fn listed_in(&self) -> Vec<&'static str> {
        let mut found: Vec<_> = [("INBOX", "inbox"), ("Archive", "archive"), ("Junk", "spam"), ("Deleted Messages", "trash"), ("Travel", "label"), ("Work", "label")]
            .into_iter()
            .filter(|(name, role)| {
                let folder = (*role == "label").then(|| self.folders[name].as_str());
                !listed(&self.db, &self.account.id, role, folder).is_empty()
            })
            .map(|(name, _)| name)
            .collect();
        found.sort_unstable();
        found
    }
}

/// Undoing each kind of move, at each point: before it is sent, once the server has done it,
/// once the folder it left was read again, and once it was read where it went. The steps are
/// the ones the desktop app and the phone take for 撤销.
#[tokio::test]
async fn every_move_is_undone_wherever_the_sync_has_got_to() {
    for (start, change, went, back) in [
        ("INBOX", "move:Travel", "Travel", &["unarchive"][..]),
        ("INBOX", "archive", "Archive", &["unarchive"]),
        ("INBOX", "spam", "Junk", &["notSpam"]),
        ("Work", "move:Travel", "Travel", &["move:Work"]),
        ("Work", "archive", "Archive", &["move:Work"]),
        ("Work", "unarchive", "INBOX", &["move:Work"]),
        ("Work", "spam", "Junk", &["notSpam", "move:Work"]),
        ("Archive", "unarchive", "INBOX", &["archive"]),
        ("Archive", "move:Travel", "Travel", &["archive"]),
        ("Junk", "notSpam", "INBOX", &["spam"]),
        ("Junk", "move:Travel", "Travel", &["spam"]),
        ("Deleted Messages", "unarchive", "INBOX", &["trash"]),
    ] {
        for reached in ["queued", "sent", "left", "arrived"] {
            let case = format!("{start}, {change}, {reached}");
            let mail = MovedMail::new("undo-move");
            let thread = mail.read(start, 7);
            let (stream, server) = moving_server_with(&[(start, 7, MovedMail::ID)]);
            let mut session = Some(archive_session(stream).await);

            assert_eq!(mail.act(&thread, change).len(), 1, "{case}");
            if reached != "queued" {
                mail.send(&mut session).await;
            }
            if matches!(reached, "left" | "arrived") {
                mail.db.finish_imap_folder(&mail.folders[start], 10, 8, &[7], &[], &[]).unwrap();
                assert!(!mail.listed_in().contains(&start), "{case}: source no longer listed");
            }
            if reached == "arrived" {
                mail.read(went, 41);
                assert_eq!(mail.listed_in(), [went], "{case}: read in destination");
            }

            for step in back {
                mail.act(&thread, step);
            }
            if reached != "left" {
                assert_eq!(mail.listed_in(), [start], "{case}: listed in its old place at once, and only there");
            }
            mail.send(&mut session).await;
            assert!(mail.db.sync_review_items().unwrap().is_empty(), "{case}");
            drop(session);
            let commands = server.await.unwrap();
            assert_eq!(commands.last().unwrap(), &format!("ends in {start}: {}", MovedMail::ID), "{case}: {commands:?}");
        }
    }
}

/// Changing one's mind within seconds: no folder was read again in between, so the mail is
/// still listed under the number it had at first.
#[tokio::test]
async fn a_second_action_before_the_next_sync_finds_the_mail_where_the_first_one_took_it() {
    for (steps, end) in [
        (&["move:Travel", "move:Work"][..], "Work"),
        (&["archive", "trash"], "Deleted Messages"),
        (&["archive", "unarchive", "trash"], "Deleted Messages"),
        (&["move:Travel", "unarchive", "archive"], "Archive"),
        (&["trash", "restore", "archive"], "Archive"),
        (&["trash", "unarchive", "move:Travel"], "Travel"),
        (&["spam", "notSpam", "archive", "unarchive"], "INBOX"),
        (&["archive", "archive"], "Archive"),
    ] {
        for each_sent in [true, false] {
            let case = format!("{steps:?}, sent one by one: {each_sent}");
            let mail = MovedMail::new("quick");
            let thread = mail.read("INBOX", 7);
            let (stream, server) = moving_server_with(&[("INBOX", 7, MovedMail::ID)]);
            let mut session = Some(archive_session(stream).await);
            for step in steps {
                mail.act(&thread, step);
                if each_sent {
                    mail.send(&mut session).await;
                }
            }
            mail.send(&mut session).await;
            assert!(mail.db.sync_review_items().unwrap().is_empty(), "{case}");
            drop(session);
            let commands = server.await.unwrap();
            assert_eq!(commands.last().unwrap(), &format!("ends in {end}: {}", MovedMail::ID), "{case}: {commands:?}");
        }
    }
}

/// Moved, taken back, moved again and taken back again within seconds. The sync has only read the
/// folder the mail went to, once or twice, and never the one it came from.
#[tokio::test]
async fn a_move_made_again_is_undone_again() {
    for (start, change, went, back) in [
        ("INBOX", "move:Travel", "Travel", "unarchive"),
        ("INBOX", "archive", "Archive", "unarchive"),
        ("INBOX", "spam", "Junk", "notSpam"),
        ("Work", "move:Travel", "Travel", "move:Work"),
        ("Archive", "unarchive", "INBOX", "archive"),
    ] {
        for read_twice in [false, true] {
            let case = format!("{start}, {change}, read twice: {read_twice}");
            let mail = MovedMail::new("undo-again");
            let first = mail.read(start, 7);
            let (stream, server) = moving_server_with(&[(start, 7, MovedMail::ID)]);
            let mut session = Some(archive_session(stream).await);
            mail.act(&first, change);
            mail.send(&mut session).await;
            mail.db.finish_imap_folder(&mail.folders[start], 10, 8, &[7], &[], &[]).unwrap();
            let second = mail.read(went, 41);
            mail.act(&first, back);
            mail.send(&mut session).await;
            assert_eq!(mail.listed_in(), [start], "{case}");

            mail.act(&second, change);
            mail.send(&mut session).await;
            assert_eq!(mail.listed_in(), [went], "{case}");
            if read_twice {
                mail.db.finish_imap_folder(&mail.folders[went], 10, 44, &[41], &[], &[]).unwrap();
                mail.read(went, 43);
                assert_eq!(mail.listed_in(), [went], "{case}: read second move");
            }
            mail.act(&second, back);
            assert_eq!(mail.listed_in(), [start], "{case}: taken back again");
            mail.send(&mut session).await;
            assert!(mail.db.sync_review_items().unwrap().is_empty(), "{case}");
            drop(session);
            let commands = server.await.unwrap();
            assert_eq!(commands.last().unwrap(), &format!("ends in {start}: {}", MovedMail::ID), "{case}: {commands:?}");
        }
    }
}

#[tokio::test]
async fn undoing_a_move_reports_mail_another_device_has_taken_elsewhere() {
    let dir = scratch();
    let path = dir.join("missing-move.sqlite");
    let mail = MovedMail::with_db("undo-gone", Database::open(&path).unwrap());
    let thread = mail.read("INBOX", 7);
    for op in mail.act(&thread, "move:Travel") {
        mail.db.complete_pending_op(&op.op_id).unwrap();
    }
    mail.act(&thread, "unarchive");
    let (stream, server) = moving_server_with(&[("Work", 9, MovedMail::ID)]);
    let mut session = Some(archive_session(stream).await);
    use crate::mail::imap;
    for attempt in 0..3 {
        let sent = crate::mail::sync::drain_pending_ops(&mail.db, &mail.account, &password_secret(), &mut session, |_| {}).await;
        if attempt < 2 {
            assert_eq!(sent.unwrap_err(), imap::MOVED_UID_PENDING);
            assert!(mail.db.sync_review_items().unwrap().is_empty());
            rusqlite::Connection::open(&path).unwrap().execute("UPDATE pending_ops SET next_attempt_at=0", []).unwrap();
        } else {
            assert_eq!(sent.unwrap_err(), imap::ARCHIVED_NOT_FOUND);
            assert_eq!(mail.db.sync_review_items().unwrap()[0].reason, imap::ARCHIVED_NOT_FOUND);
        }
    }
    drop(session);
    let commands = server.await.unwrap();
    assert!(commands.iter().all(|command| !command.starts_with("UID MOVE ")));
    assert_eq!(commands.last().unwrap(), &format!("ends in Work: {}", MovedMail::ID), "left alone");
    drop(mail);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn undoing_an_archive_reports_mail_that_left_the_archive_and_leaves_mail_that_never_moved() {
    use crate::mail::imap;
    // Moved elsewhere on another device meanwhile: the user is told where to look.
    let path = scratch().join("mail.sqlite");
    let db = Database::open(&path).unwrap();
    let account = own_account(&db, "undo-gone", ProviderKind::CustomImap, AuthMethod::Password);
    let a = account.id.clone();
    db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
    let thread = inbox_message(&db, &a, 5, "gone");
    for op in mutate_inbox_thread(&db, &thread, "archive") {
        db.complete_pending_op(&op.op_id).unwrap();
    }
    assert_eq!(mutate_inbox_thread(&db, &thread, "unarchive").len(), 1);
    for _ in 0..2 {
        let (stream, server) = moving_server();
        let mut session = Some(archive_session(stream).await);
        let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        assert_eq!(result.unwrap_err(), imap::MOVED_UID_PENDING);
        assert!(db.sync_review_items().unwrap().is_empty());
        assert!(server.await.unwrap().iter().all(|cmd| !cmd.starts_with("UID MOVE ")));
        // Advance the retry deadline without sleeping through the backoff.
        rusqlite::Connection::open(&path).unwrap().execute("UPDATE pending_ops SET next_attempt_at=0", []).unwrap();
    }
    let (stream, server) = moving_server();
    let mut session = Some(archive_session(stream).await);
    let drained = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
    assert_eq!(drained.unwrap_err(), imap::ARCHIVED_NOT_FOUND);
    assert_eq!(db.sync_review_items().unwrap()[0].reason, imap::ARCHIVED_NOT_FOUND);
    drop(session);
    assert!(server.await.unwrap().iter().all(|cmd| !cmd.starts_with("UID MOVE ")));

    // The archive was refused and closed in Settings, so the mail is still in the Inbox.
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "undo-kept", ProviderKind::CustomImap, AuthMethod::Password);
    let a = account.id.clone();
    db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
    let thread = inbox_message(&db, &a, 7, "digest");
    let archive = mutate_inbox_thread(&db, &thread, "archive").remove(0);
    db.mark_op_for_review(&archive.op_id, imap::ARCHIVE_CREATE_FAILED).unwrap();
    db.dismiss_review_op(&archive.op_id).unwrap();
    assert_eq!(mutate_inbox_thread(&db, &thread, "unarchive").len(), 1);
    let (stream, server) = moving_server();
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    assert!(commands.iter().all(|cmd| !cmd.starts_with("UID MOVE ")), "{commands:?}");
    assert!(commands.contains(&"ends in INBOX: <digest-7@example.invalid>".to_owned()), "{commands:?}");
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
}

#[tokio::test]
async fn archiving_without_a_server_archive_folder_creates_one_and_keeps_using_it() {
    use crate::mail::imap;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let parent = "&UXZO1mWHTvZZOQ-";
    let filed = format!("{parent}/Archive");

    // First archive: the server has no archive folder, so one is created and used.
    let (first, first_payload) = queue_archive(&db, &inbox_message(&db, &a, 7, "first"));
    let (second, second_payload) = queue_archive(&db, &inbox_message(&db, &a, 8, "second"));
    let (stream, server) = archive_server(Some(parent), true, false);
    let mut session = archive_session(stream).await;
    let mut moves = imap::ImapMoveContext::default();
    for (op, payload) in [(&first, &first_payload), (&second, &second_payload)] {
        let mut started = false;
        imap::apply_imap_action(&mut session, &db, &a, &op.op_id, payload, None, &mut moves, &mut started)
            .await
            .unwrap();
        db.complete_pending_op(&op.op_id).unwrap();
    }
    drop(session);
    let commands = server.await.unwrap();
    // The second operation in the same run reuses the folder instead of creating another.
    assert_eq!(commands.iter().filter(|c| c.starts_with("CREATE ")).count(), 1, "{commands:?}");
    assert!(commands.contains(&"CREATE \"Archive\"".to_string()), "{commands:?}");
    assert!(commands.contains(&format!("SUBSCRIBE \"{filed}\"")), "{commands:?}");
    assert!(commands.contains(&format!("UID MOVE 7 \"{filed}\"")), "{commands:?}");
    assert!(commands.contains(&format!("UID MOVE 8 \"{filed}\"")), "{commands:?}");

    // Later runs find the folder they created, and the folder sync shows it as the archive.
    let (third, third_payload) = queue_archive(&db, &inbox_message(&db, &a, 9, "third"));
    let (stream, server) = archive_server(Some(parent), false, true);
    let mut session = archive_session(stream).await;
    let mut moves = imap::ImapMoveContext::default();
    let mut started = false;
    imap::apply_imap_action(&mut session, &db, &a, &third.op_id, &third_payload, None, &mut moves, &mut started)
        .await
        .unwrap();
    db.complete_pending_op(&third.op_id).unwrap();
    let config = db.get_account(&a).unwrap().unwrap().server_config;
    let dir = scratch();
    imap::sync_imap_account(Some(session), &db, &a, "reader@example.invalid", &config, "", false, &dir, |_| {})
        .await
        .unwrap();
    let commands = server.await.unwrap();
    assert!(commands.iter().all(|c| !c.starts_with("CREATE ")), "{commands:?}");
    assert!(commands.contains(&format!("UID MOVE 9 \"{filed}\"")), "{commands:?}");
    let folder = db
        .list_folders(Some(&a))
        .unwrap()
        .into_iter()
        .find(|f| f.remote_name == filed)
        .unwrap();
    assert_eq!((folder.role.as_str(), folder.name.as_str()), ("archive", "归档"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn archive_directory_reuses_qq_archive_after_login_and_waits_for_delayed_list() {
    for (exists, lag) in [(true, 0), (false, 2)] {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, "qq-archive", ProviderKind::Qq, AuthMethod::Password);
        let a = &account.id;
        let thread = inbox_message(&db, a, 7, "archive");
        queue_archive(&db, &thread);
        let (stream, server) = archive_server_with_lag(Some("&UXZO1mWHTvZZOQ-"), "Archive", true, exists, lag);
        let mut session = Some(archive_session(stream).await);
        let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        let cmds = server.await.unwrap();
        assert!(result.is_ok(), "{result:?} {cmds:?}");
        assert_eq!(cmds.iter().filter(|c| c.starts_with("CREATE ")).count(), usize::from(!exists));
        assert_eq!(cmds.iter().filter(|c| c.starts_with("UID MOVE ")).count(), 1);
        assert!(cmds.contains(&r#"UID MOVE 7 "&UXZO1mWHTvZZOQ-/Archive""#.to_string()));
        assert!(db.pending_imap_folders(a).unwrap().contains("&UXZO1mWHTvZZOQ-/Archive"));
        assert!(db.sync_review_items().unwrap().is_empty());
    }
}

#[tokio::test]
async fn qq_archive_uses_the_unique_existing_archive_path_even_when_localized() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "qq-localized-archive", ProviderKind::Qq, AuthMethod::Password);
    let a = &account.id;
    let path = "我的文件夹/归档邮件";
    let folder = db.upsert_catalog_folder(a, "归档邮件", path, "label", None, 20, Some(false), None).unwrap();
    let mut old = source(a, &folder, 10, "previously filed");
    old.in_inbox = false;
    let cached = db.upsert_message(old).unwrap();
    assert_eq!(listed(&db, a, "label", Some(&folder)), [cached.clone()]);
    let thread = inbox_message(&db, a, 7, "localized archive");
    queue_archive(&db, &thread);
    let (stream, server) = archive_server_with_lag(Some("我的文件夹"), "归档邮件", false, true, 0);
    let mut session = Some(archive_session(stream).await);
    let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
    drop(session);
    let commands = server.await.unwrap();
    assert!(result.is_ok(), "{result:?} {commands:?}");
    assert!(!commands.iter().any(|command| command.starts_with("CREATE ")));
    assert!(commands.contains(&format!(r#"UID MOVE 7 "{path}""#)));
    assert_eq!(db.get_sync_cursor(a, "imap_created_archive").unwrap().as_deref(), Some(path));
    assert!(listed(&db, a, "archive", None).contains(&cached));
    assert!(db.sync_review_items().unwrap().is_empty());
}

#[tokio::test]
async fn qq_archive_only_reuses_a_nonstandard_path_known_to_this_account() {
    let db = Database::open_in_memory().unwrap();
    for id in ["qq-known", "qq-unrelated"] {
        let account = own_account(&db, id, ProviderKind::Qq, AuthMethod::Password);
        let a = &account.id;
        if id == "qq-known" {
            db.upsert_catalog_folder(a, "归档", "Projects/Archive", "archive", None, 6, Some(true), None).unwrap();
        }
        queue_archive(&db, &inbox_message(&db, a, 7, "archive"));
        let (stream, server) = archive_server(Some("Projects"), false, true);
        let mut session = Some(archive_session(stream).await);
        let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        let commands = server.await.unwrap();
        assert_eq!(result.is_ok(), id == "qq-known", "{result:?} {commands:?}");
        assert_eq!(commands.contains(&r#"UID MOVE 7 "Projects/Archive""#.to_string()), id == "qq-known");
    }
}

#[tokio::test]
async fn archive_directory_lag_across_rounds_blocks_followups_and_avoids_duplicate_create() {
    use crate::mail::{imap, sync};
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "qq-lag", ProviderKind::Qq, AuthMethod::Password);
    let a = &account.id;
    let first = inbox_message(&db, a, 7, "slow");
    queue_archive(&db, &first);
    act(&db, &first, "star");
    queue_archive(&db, &inbox_message(&db, a, 8, "next"));
    let (stream, server) = archive_server_with_lag(Some("&UXZO1mWHTvZZOQ-"), "Archive", true, false, 6);
    let mut session = Some(archive_session(stream).await);
    let error = sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap_err();
    drop(session);
    let cmds = server.await.unwrap();
    assert_eq!(error, imap::ARCHIVE_PENDING);
    assert_eq!(cmds.iter().filter(|c| c.starts_with("CREATE ")).count(), 1);
    assert!(!cmds.iter().any(|c| c.starts_with("UID ")));
    assert!(db.sync_review_items().unwrap().is_empty());
    assert!(db.list_due_pending_ops(a).unwrap().is_empty());
    assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 3);
    let other = own_account(&db, "other-qq", ProviderKind::Qq, AuthMethod::Password);
    assert!(!db.waiting_for_archive(&other.id).unwrap());
    db.resume_waiting_archives(&other.id).unwrap();
    assert!(db.list_due_pending_ops(a).unwrap().is_empty());
    db.resume_waiting_archives(a).unwrap();
    assert_eq!(db.list_due_pending_ops(a).unwrap().len(), 3);
}

#[test]
fn archive_review_follows_only_a_unique_confirmed_server_copy() {
    use crate::mail::imap;
    for case in ["archived", "paused epoch", "still here", "changed epoch", "different id", "unknown", "duplicate", "not listed", "waiting"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let thread = inbox_message(&db, &a, 7, "paused");
        let (op, _) = queue_archive(&db, &thread);
        let reason = match case {
            "unknown" => imap::MOVE_OUTCOME_UNKNOWN,
            "paused epoch" => imap::CHANGED_FOLDER,
            _ => imap::ARCHIVE_UNCONFIRMED,
        };
        if case == "waiting" {
            db.fail_pending_op(&op.op_id, imap::MOVED_UID_PENDING).unwrap();
        } else {
            db.mark_op_for_review(&op.op_id, reason).unwrap();
        }
        let epoch = if case == "changed epoch" { 11 } else { 10 };
        let vanished: &[u32] = if case == "still here" { &[] } else { &[7] };
        db.finish_imap_folder(&format!("{a}:inbox"), epoch, 8, vanished, &[], &[]).unwrap();
        let archive = db.upsert_folder(&a, "归档", "Archive", "archive", None, 6).unwrap();
        db.set_folder_sync_info(&a, "Archive", 12, 50).unwrap();
        for uid in 41..=if case == "duplicate" { 42 } else { 41 } {
            let mut mail = source(&a, &archive, 12, "paused");
            mail.id = format!("{archive}:imap:12:{uid}");
            mail.provider_msg_id = Some(mail.id.clone());
            mail.remote_uid = Some(uid);
            mail.in_inbox = false;
            if case != "different id" {
                mail.rfc_message_id = "<paused-7@example.invalid>".into();
            }
            db.upsert_message(mail).unwrap();
        }
        let names = if case == "not listed" { ["Other", "Archive"] } else { ["INBOX", "Archive"] };
        db.reconcile_imap_returns(&a, &names, &["inbox", "archive"]).unwrap();
        if case == "waiting" {
            assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 1);
            continue;
        }
        assert_eq!(db.sync_review_items().unwrap().is_empty(), matches!(case, "archived" | "paused epoch"), "{case}");
        assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
    }
}

#[test]
fn paused_spam_review_requires_the_unique_server_copy_in_junk() {
    use crate::mail::imap;
    for case in ["moved", "source present", "duplicate", "changed epoch", "unknown", "unlisted"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let inbox = format!("{a}:inbox");
        let mut original = source(&a, &inbox, 10, "paused");
        original.id = format!("{inbox}:imap:10:7");
        let thread = db.upsert_message(original).unwrap();
        let op = act(&db, &thread, "spam").remove(0);
        let reason = if case == "unknown" { imap::MOVE_OUTCOME_UNKNOWN } else { imap::CHANGED_FOLDER };
        db.mark_op_for_review(&op.op_id, reason).unwrap();
        let vanished: &[u32] = if case == "source present" { &[] } else { &[7] };
        db.finish_imap_folder(&inbox, if case == "changed epoch" { 11 } else { 10 }, 8, vanished, &[], &[]).unwrap();
        let junk = db.upsert_catalog_folder(&a, "Junk", "Junk", "spam", None, 22, None, None).unwrap();
        db.set_folder_sync_info(&a, "Junk", 30, 40).unwrap();
        for uid in 31..=if case == "duplicate" { 32 } else { 31 } {
            let mut mail = source(&a, &junk, 30, "paused");
            mail.id = format!("{junk}:imap:30:{uid}");
            mail.provider_msg_id = Some(mail.id.clone());
            mail.remote_uid = Some(uid);
            mail.in_inbox = false;
            mail.is_spam = true;
            db.upsert_message(mail).unwrap();
        }
        let names = if case == "unlisted" { ["INBOX", "Other"] } else { ["INBOX", "Junk"] };
        db.reconcile_imap_returns(&a, &names, &["inbox", "spam"]).unwrap();
        assert_eq!(db.sync_review_items().unwrap().is_empty(), case == "moved", "{case}");
        assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
    }
}

#[test]
fn paused_spam_is_superseded_by_a_verified_return_after_uid_changes() {
    use crate::mail::imap;
    for case in ["returned", "with identity", "different mail", "duplicate", "older action", "changed epoch", "unknown", "unlisted"] {
        let dir = scratch();
        let path = dir.join("review.sqlite");
        let db = Database::open(&path).unwrap();
        let a = account(&db);
        let inbox = format!("{a}:inbox");
        let copy = |uid| {
            let mut mail = source(&a, &inbox, 10, "roundtrip");
            mail.id = format!("{inbox}:imap:10:{uid}");
            mail.remote_uid = Some(uid);
            mail.provider_msg_id = Some(format!("{inbox}:10:{uid}"));
            mail
        };
        let thread = db.upsert_message(copy(17)).unwrap();
        let op = act(&db, &thread, "spam").remove(0);
        let reason = if case == "unknown" { imap::MOVE_OUTCOME_UNKNOWN } else { imap::CHANGED_FOLDER };
        db.mark_op_for_review(&op.op_id, reason).unwrap();
        // Older clients kept only the original UID in the queue. Two moves
        // on either side of that UID left notes under the old conversation.
        let raw = rusqlite::Connection::open(&path).unwrap();
        if case == "with identity" {
            assert_eq!(payload_of(&op).rfc_message_ids, ["<roundtrip@example.invalid>"]);
        } else {
            raw.execute("UPDATE pending_ops SET payload_json=json_remove(payload_json,'$.rfc_message_ids') WHERE op_id=?1",
                [&op.op_id]).unwrap();
            let earlier = if case == "different mail" { "<other@example.invalid>" } else { "<roundtrip@example.invalid>" };
            raw.execute("INSERT INTO mailbox_returns(account_id,message_id,thread_id,rfc_message_id,source,destination)
                SELECT account_id,?1,thread_id,?2,'archive','spam' FROM spam_origins WHERE thread_id=?3",
                rusqlite::params![copy(7).id, earlier, thread]).unwrap();
        }
        raw.execute("UPDATE spam_origins SET message_id=?1,moved_at=?2 WHERE thread_id=?3",
            rusqlite::params![copy(23).id, op.created_at + if case == "older action" { -1 } else { 1 }, thread]).unwrap();
        drop(raw);
        db.finish_imap_folder(&inbox, 10, 40, &[17], &[], &[]).unwrap();
        let returned = db.upsert_message(copy(31)).unwrap();
        assert_ne!(returned, thread);
        if case == "duplicate" { db.upsert_message(copy(32)).unwrap(); }
        if case == "changed epoch" { db.set_folder_sync_info(&a, "INBOX", 11, 40).unwrap(); }
        assert_eq!(db.sync_review_items().unwrap()[0].subject, "原邮件已变更");
        let roles = if case == "unlisted" { ["inbox", "label", "archive"] } else { ["inbox", "spam", "archive"] };
        db.reconcile_imap_returns(&a, &["INBOX", "Junk", "Archive"], &roles).unwrap();
        assert_eq!(db.sync_review_items().unwrap().is_empty(), matches!(case, "returned" | "with identity"), "{case}");
        assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
        assert_eq!(listed(&db, &a, "inbox", None), [returned]);
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn confirmed_pull_clears_the_earlier_prewrite_review_for_the_same_uid() {
    use crate::mail::imap;
    for (away, back, name) in [("spam", "notSpam", "Junk"), ("archive", "unarchive", "Archive")] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let thread = inbox_message(&db, &a, 7, "test");
        let first = act(&db, &thread, away).remove(0);
        db.mark_op_for_review(&first.op_id, imap::CHANGED_FOLDER).unwrap();
        let second = act(&db, &thread, back).remove(0);
        db.fail_pending_op(&second.op_id, imap::MOVED_UID_PENDING).unwrap();
        db.finish_imap_folder(&format!("{a}:inbox"), 10, 43, &[7], &[], &[]).unwrap();
        let mut mail = source(&a, &format!("{a}:inbox"), 10, "test-7");
        mail.remote_uid = Some(41);
        mail.id = format!("{a}:inbox:10:41");
        mail.provider_msg_id = Some(mail.id.clone());
        db.upsert_message(mail).unwrap();
        db.reconcile_imap_returns(&a, &["INBOX", name], &["inbox", away]).unwrap();
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0, "{away}");
    }
}

#[test]
fn paused_location_review_requires_a_later_success_for_the_same_copy() {
    use crate::mail::imap;
    for case in ["spam", "archive", "flag", "different epoch", "unknown"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let thread = inbox_message(&db, &a, 7, "paused");
        let action = if case == "archive" { "archive" } else { "spam" };
        let paused = act(&db, &thread, action).remove(0);
        let reason = if case == "unknown" { imap::MOVE_OUTCOME_UNKNOWN } else { imap::CHANGED_FOLDER };
        db.mark_op_for_review(&paused.op_id, reason).unwrap();
        if case == "different epoch" {
            db.finish_imap_folder(&format!("{a}:inbox"), 11, 8, &[], &[], &[]).unwrap();
            let mut replacement = source(&a, &format!("{a}:inbox"), 11, "replacement");
            replacement.remote_uid = Some(7);
            replacement.rfc_message_id = "<paused-7@example.invalid>".into();
            let new_thread = db.upsert_message(replacement).unwrap();
            let next = act(&db, &new_thread, "trash").remove(0);
            db.complete_pending_op(&next.op_id).unwrap();
        } else {
            let next = act(&db, &thread, if case == "flag" { "star" } else { "trash" }).remove(0);
            assert_eq!(db.sync_review_items().unwrap().len(), 1);
            db.complete_pending_op(&next.op_id).unwrap();
        }
        assert_eq!(db.sync_review_items().unwrap().is_empty(), matches!(case, "spam" | "archive"), "{case}");
    }
}

#[test]
fn archive_view_includes_an_older_imap_reply_even_with_a_newer_inbox_message() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let mut archived = source(&a, &format!("{a}:archive"), 7, "archived");
    archived.in_inbox = false;
    archived.date = 1;
    let thread = db.upsert_message(archived).unwrap();
    let mut reply = source(&a, &format!("{a}:inbox"), 7, "reply");
    reply.in_reply_to = "<archived@example.invalid>".into();
    reply.date = 2;
    assert_eq!(db.upsert_message(reply).unwrap(), thread);
    assert_eq!(listed(&db, &a, "inbox", None), [thread.clone()]);
    let rows = db.list_threads(Some(&a), "archive", None, false, false, 50, None).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].is_archived);
    let folder = db.list_folders(Some(&a)).unwrap().into_iter().find(|f| f.role == "archive").unwrap();
    assert_eq!(folder.total_count, 1);
    let ops = act(&db, &thread, "unarchive");
    assert_eq!(ops.len(), 1);
    assert_eq!(payload_of(&ops[0]).remote_uids.len(), 1);
    assert!(listed(&db, &a, "archive", None).is_empty());
}

#[test]
fn archive_review_dismissal_restores_the_source_and_respects_later_moves() {
    for case in ["dismiss", "newer", "completed", "unknown"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
        let thread = inbox_message(&db, &a, 7, "paused");
        let (op, _) = queue_archive(&db, &thread);
        let reason = if case == "unknown" { crate::mail::imap::MOVE_OUTCOME_UNKNOWN }
            else { crate::mail::imap::ARCHIVE_UNCONFIRMED };
        db.mark_op_for_review(&op.op_id, reason).unwrap();
        if matches!(case, "newer" | "completed") {
            let next = act(&db, &thread, "trash").remove(0);
            if case == "completed" {
                db.complete_pending_op(&next.op_id).unwrap();
                assert!(db.sync_review_items().unwrap().is_empty());
            }
        }
        db.dismiss_review_op(&op.op_id).unwrap();
        let summary = db.get_thread_detail(&thread).unwrap().unwrap().summary;
        assert_eq!(summary.in_inbox, case == "dismiss", "{case}");
        assert_eq!(summary.is_archived, case == "unknown", "{case}");
        assert_eq!(summary.is_trash, matches!(case, "newer" | "completed"), "{case}");
    }
}

#[test]
fn archive_directory_retry_respects_a_newer_location_choice() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "changed");
    let (op, _) = queue_archive(&db, &thread);
    db.mark_op_for_review(&op.op_id, crate::mail::imap::ARCHIVE_UNCONFIRMED).unwrap();
    assert!(db.sync_review_items().unwrap()[0].retryable);
    act(&db, &thread, "unarchive");
    let paused = db.sync_review_items().unwrap().remove(0);
    assert!(!paused.retryable);
    assert!(!paused.reason.contains("重新提交"));
    assert_eq!(db.review_summary(&a).unwrap(), Some((1, paused.reason)));
    assert!(db.retry_review_op(&op.op_id).unwrap().is_none());
}

#[tokio::test]
async fn archive_directory_retry_only_replays_a_paused_create_before_move() {
    use crate::mail::imap;
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "qq-retry", ProviderKind::Qq, AuthMethod::Password);
    let a = &account.id;
    let (op, _) = queue_archive(&db, &inbox_message(&db, a, 7, "paused"));
    let (unknown, _) = queue_archive(&db, &inbox_message(&db, a, 8, "uncertain"));
    db.mark_op_for_review(&op.op_id, imap::ARCHIVE_CREATE_FAILED).unwrap();
    db.mark_op_for_review(&unknown.op_id, imap::MOVE_OUTCOME_UNKNOWN).unwrap();
    let review = db.sync_review_items().unwrap();
    assert!(review[0].retryable);
    assert!(!review[1].retryable);
    assert!(db.retry_review_op(&unknown.op_id).unwrap().is_none());
    assert_eq!(db.retry_review_op(&op.op_id).unwrap(), Some((a.clone(), true)));
    assert!(db.retry_review_op(&op.op_id).unwrap().is_none());
    let (stream, server) = archive_server(Some("&UXZO1mWHTvZZOQ-"), false, true);
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let cmds = server.await.unwrap();
    assert!(!cmds.iter().any(|c| c.starts_with("CREATE ")));
    assert_eq!(cmds.iter().filter(|c| c.starts_with("UID MOVE ")).count(), 1);
    assert!(cmds.contains(&r#"UID MOVE 7 "&UXZO1mWHTvZZOQ-/Archive""#.to_string()));
    assert_eq!(db.sync_review_items().unwrap()[0].id, unknown.op_id);
}

#[tokio::test]
async fn archive_folder_created_at_the_top_level_is_recognised_by_its_name() {
    use crate::mail::imap;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let (op, payload) = queue_archive(&db, &inbox_message(&db, &a, 7, "first"));
    let (stream, server) = archive_server(None, true, false);
    let mut session = archive_session(stream).await;
    let mut moves = imap::ImapMoveContext::default();
    let mut started = false;
    imap::apply_imap_action(&mut session, &db, &a, &op.op_id, &payload, None, &mut moves, &mut started)
        .await
        .unwrap();
    drop(session);
    let commands = server.await.unwrap();
    assert!(commands.contains(&"CREATE \"Archive\"".to_string()), "{commands:?}");
    assert!(commands.contains(&"SUBSCRIBE \"Archive\"".to_string()), "{commands:?}");
    assert!(commands.contains(&"UID MOVE 7 \"Archive\"".to_string()), "{commands:?}");
    // Its name already marks it as the archive; nothing extra is remembered for it.
    assert_eq!(db.get_sync_cursor(&a, "imap_created_archive").unwrap(), None);
}

#[tokio::test]
async fn archive_folder_creation_refused_pauses_for_the_user_without_moving_mail() {
    use crate::mail::imap;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let (op, payload) = queue_archive(&db, &inbox_message(&db, &a, 7, "first"));
    let (stream, server) = archive_server(None, false, false);
    let mut session = archive_session(stream).await;
    let mut moves = imap::ImapMoveContext::default();
    let mut started = false;
    let result =
        imap::apply_imap_action(&mut session, &db, &a, &op.op_id, &payload, None, &mut moves, &mut started).await;
    drop(session);
    let commands = server.await.unwrap();
    assert_eq!(result.unwrap_err(), imap::ARCHIVE_UNCONFIRMED);
    assert!(!started);
    assert!(commands.iter().all(|c| !c.contains("MOVE")), "{commands:?}");

    // The review entry offers a retry only because the MOVE has not been sent.
    db.mark_op_for_review(&op.op_id, imap::ARCHIVE_CREATE_FAILED).unwrap();
    let detail = |error: Option<&str>| {
        crate::mail::sync::problem_detail(&db, &a, error.map(str::to_owned), 1)
    };
    let paused = (format!("有 1 项邮件操作需要你处理：{}", imap::ARCHIVE_UNCONFIRMED), true);
    assert_eq!(detail(None), paused);
    assert_eq!(detail(Some(imap::ARCHIVE_CREATE_FAILED)), paused);
    assert_eq!(detail(Some("网络不可用")), paused);
    db.dismiss_review_op(&op.op_id).unwrap();
    assert_eq!(detail(None), ("有 1 项邮件操作等待提交".to_string(), false));
}

#[test]
fn upgrading_retries_archives_paused_before_any_mail_moved() {
    let dir = scratch();
    let path = dir.join("paused-archive.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let (unclear, _) = queue_archive(&db, &inbox_message(&db, &a, 7, "unclear"));
    let (unknown, _) = queue_archive(&db, &inbox_message(&db, &a, 8, "unknown"));
    db.mark_op_for_review(&unclear.op_id, crate::mail::imap::MOVE_TARGET_UNCLEAR).unwrap();
    db.mark_op_for_review(&unknown.op_id, crate::mail::imap::MOVE_OUTCOME_UNKNOWN).unwrap();
    drop(db);
    rusqlite::Connection::open(&path).unwrap().pragma_update(None, "user_version", 5).unwrap();

    let db = Database::open(&path).unwrap();
    let due = db.list_due_pending_ops(&a).unwrap();
    assert_eq!(due.iter().map(|op| op.op_id.as_str()).collect::<Vec<_>>(), [unclear.op_id.as_str()]);
    let review = db.sync_review_items().unwrap();
    assert_eq!(review.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), [unknown.op_id.as_str()]);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

fn own_account(db: &Database, id: &str, provider: ProviderKind, auth_method: AuthMethod) -> Account {
    let account = Account {
        id: id.into(),
        email: format!("{id}@example.invalid"),
        display_name: id.into(),
        capabilities: crate::providers::presets::capabilities_for(&provider),
        provider,
        auth_method,
        color: "#0090FF".into(),
        signature: String::new(),
        server_config: ServerConfig::default(),
        needs_reauth: false,
        last_synced_at: None,
        unread_count: 0,
        created_at: 1,
    };
    db.insert_account(&account).unwrap();
    db.ensure_default_folders(id).unwrap();
    account
}

/// Every stored row except the full-text index internals, table by table and sorted, so two
/// snapshots are equal only when nothing was added, changed or removed.
fn stored_rows(conn: &rusqlite::Connection) -> Vec<(String, Vec<String>)> {
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'
             AND name NOT LIKE 'message_search_%' ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    tables
        .into_iter()
        .map(|table| {
            let columns: Vec<String> = conn
                .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            let row = columns
                .iter()
                .map(|c| format!("quote(\"{c}\")"))
                .collect::<Vec<_>>()
                .join("||char(31)||");
            let mut rows: Vec<String> = conn
                .prepare(&format!("SELECT {row} FROM \"{table}\""))
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            rows.sort();
            (table, rows)
        })
        .collect()
}

/// Rows anywhere that still belong to `account`, or point at a message that is gone.
fn leftovers(conn: &rusqlite::Connection, account: &str) -> Vec<String> {
    let mut found = Vec::new();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'message_search_%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    for table in tables {
        let columns: Vec<String> = conn
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let mut checks = Vec::new();
        if columns.iter().any(|c| c == "account_id") {
            checks.push(format!("SELECT count(*) FROM \"{table}\" WHERE account_id='{account}'"));
        }
        if table == "accounts" {
            checks.push(format!("SELECT count(*) FROM accounts WHERE id='{account}'"));
        }
        if columns.iter().any(|c| c == "message_id") {
            checks.push(format!(
                "SELECT count(*) FROM \"{table}\" WHERE message_id NOT IN (SELECT id FROM messages)"
            ));
        }
        if columns.iter().any(|c| c == "thread_id") {
            checks.push(format!(
                "SELECT count(*) FROM \"{table}\" WHERE thread_id NOT IN (SELECT id FROM threads)"
            ));
        }
        for check in checks {
            let count: i64 = conn.query_row(&check, [], |r| r.get(0)).unwrap();
            if count > 0 {
                found.push(format!("{table}: {count} ({check})"));
            }
        }
    }
    found
}

#[test]
fn adding_a_real_account_removes_every_trace_of_the_samples_and_nothing_else() {
    let dir = scratch();
    let path = dir.join("demo-removal.sqlite");
    let db = Database::open(&path).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();

    // The user's own mailbox, with mail, a translation, a queued action and an outbox entry.
    let real = own_account(&db, "acc-real", ProviderKind::CustomImap, AuthMethod::Password).id;
    let kept = inbox_message(&db, &real, 7, "own");
    let mut sent = source(&real, &format!("{real}:sent"), 10, "reply");
    sent.id = format!("{real}:sent:10:8");
    sent.remote_uid = Some(8);
    sent.provider_msg_id = Some(sent.id.clone());
    sent.is_sent = true;
    sent.in_inbox = false;
    sent.to = vec![Participant { name: "Friend".into(), email: "friend@example.invalid".into() }];
    db.upsert_message(sent).unwrap();
    queue_archive(&db, &kept);
    persist_draft(&db, req(&real), Some(i64::MAX)).unwrap();
    let real_message: String = raw
        .query_row("SELECT id FROM messages WHERE account_id=?1 LIMIT 1", [&real], |r| r.get(0))
        .unwrap();
    db.put_translation_cache("real-key", &real_message, "en", "google", None, &[Some("hi".into())])
        .unwrap();
    db.set_sync_cursor(&real, "probe", "1").unwrap();
    while db.backfill_security_batch("").unwrap().is_some() {}
    let before = stored_rows(&raw);

    // The samples, plus everything a curious newcomer can leave behind in them.
    crate::db::seed::populate_demo(&db).unwrap();
    let demo = "demo-waftmail";
    db.set_message_spam("demo-msg-newsletter", true).unwrap();
    // Drafts are keyed by their own id; give the sample ones ids of their own.
    persist_draft(&db, ComposeRequest { draft_id: Some("draft:demo-queued".into()), ..req(demo) }, Some(i64::MAX))
        .unwrap();
    persist_draft(&db, ComposeRequest { draft_id: Some("draft:demo-local".into()), ..req(demo) }, None)
        .unwrap();
    db.put_translation_cache("demo-key", "demo-msg-figma", "en", "google", None, &[Some("hi".into())])
        .unwrap();
    db.set_sync_cursor(demo, "probe", "1").unwrap();
    raw.execute("INSERT INTO pending_body_refresh VALUES ('demo-msg-otp')", []).unwrap();
    while db.backfill_security_batch("").unwrap().is_some() {}
    assert!(!leftovers(&raw, demo).is_empty(), "the fixture must hold sample data");
    assert!(!db.suggest_contacts("linear").unwrap().is_empty());

    let attachments = dir.join("attachments");
    assert!(crate::commands::retire_demo_mailbox(&db, &attachments).unwrap());

    assert_eq!(leftovers(&raw, demo), Vec::<String>::new());
    let search_rows: i64 = raw
        .query_row("SELECT count(*) FROM message_search WHERE account_id=?1", [demo], |r| r.get(0))
        .unwrap();
    assert_eq!(search_rows, 0);
    assert!(db.suggest_contacts("linear").unwrap().is_empty());
    assert!(db.get_message_for_security("demo-msg-phishing").unwrap().is_none());
    assert_eq!(
        db.list_accounts().unwrap().iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        [real.as_str()]
    );
    assert!(db.list_threads(None, "inbox", None, false, false, 50, None).unwrap()
        .iter().all(|t| t.account_id == real));
    // Byte for byte what the user's own mailbox held before the samples came and went.
    assert_eq!(stored_rows(&raw), before);
    assert!(!crate::commands::retire_demo_mailbox(&db, &attachments).unwrap());

    drop((db, raw));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn startup_clears_leftover_samples_and_never_seeds_them_beside_real_mail() {
    let dir = scratch();
    let path = dir.join("startup.sqlite");
    let attachments = dir.join("attachments");
    let startup = |db: &Database| {
        crate::commands::retire_demo_mailbox(db, &attachments).unwrap();
        db.seed_demo_if_empty().unwrap();
        db.ensure_demo_phishing_sample().unwrap();
    };

    // Someone who added an account before samples were removed automatically.
    let db = Database::open(&path).unwrap();
    assert!(db.seed_demo_if_empty().unwrap());
    let real = own_account(&db, "acc-existing", ProviderKind::Qq, AuthMethod::Password).id;
    inbox_message(&db, &real, 3, "mine");
    let raw = rusqlite::Connection::open(&path).unwrap();
    let demo_attachment: String = raw
        .query_row(
            "SELECT a.id FROM attachments a JOIN messages m ON m.id=a.message_id
             WHERE m.account_id='demo-waftmail' LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let demo_dir = attachments.join(files::cache_key("demo-waftmail"));
    let real_dir = attachments.join(files::cache_key(&real));
    std::fs::create_dir_all(&demo_dir).unwrap();
    std::fs::create_dir_all(&real_dir).unwrap();
    std::fs::write(demo_dir.join("opened-sample.pdf"), b"sample").unwrap();
    let loose = attachments.join("loose-sample.pdf");
    std::fs::write(&loose, b"sample").unwrap();
    db.update_attachment_local_path(&demo_attachment, &loose.to_string_lossy()).unwrap();
    std::fs::write(real_dir.join("mine.pdf"), b"real").unwrap();
    drop((db, raw));

    let db = Database::open(&path).unwrap();
    startup(&db);
    assert_eq!(
        db.list_accounts().unwrap().iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        [real.as_str()]
    );
    assert!(db.get_message_for_security("demo-msg-phishing").unwrap().is_none());
    assert!(!demo_dir.exists() && !loose.exists());
    assert_eq!(std::fs::read(real_dir.join("mine.pdf")).unwrap(), b"real");
    assert_eq!(db.list_threads(None, "inbox", None, false, false, 50, None).unwrap().len(), 1);
    drop(db);

    // The next launch stays free of samples.
    let db = Database::open(&path).unwrap();
    startup(&db);
    assert_eq!(db.list_accounts().unwrap().len(), 1);
    assert!(db.get_message_for_security("demo-msg-phishing").unwrap().is_none());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn samples_are_seeded_only_while_no_real_account_exists() {
    // A brand-new install still opens on the samples, phishing example included.
    let fresh = Database::open_in_memory().unwrap();
    assert!(!crate::commands::retire_demo_mailbox(&fresh, std::path::Path::new("missing")).unwrap());
    assert!(fresh.seed_demo_if_empty().unwrap());
    fresh.ensure_demo_phishing_sample().unwrap();
    assert!(fresh.get_message_for_security("demo-msg-phishing").unwrap().is_some());
    assert!(!crate::commands::retire_demo_mailbox(&fresh, std::path::Path::new("missing")).unwrap());
    assert_eq!(fresh.demo_account_ids().unwrap(), ["demo-waftmail"]);

    // Only a real account: nothing is seeded.
    let own = Database::open_in_memory().unwrap();
    own_account(&own, "acc-own", ProviderKind::Gmail, AuthMethod::Oauth);
    assert!(!own.seed_demo_if_empty().unwrap());
    own.ensure_demo_phishing_sample().unwrap();
    assert!(own.demo_account_ids().unwrap().is_empty());
    assert!(own.get_message_for_security("demo-msg-phishing").unwrap().is_none());

    // An older install that has samples beside real mail but lacks the phishing example does
    // not get it back.
    let dir = scratch();
    let path = dir.join("older.sqlite");
    let older = Database::open(&path).unwrap();
    older.seed_demo_if_empty().unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("DELETE FROM threads WHERE id IN (SELECT thread_id FROM messages WHERE id='demo-msg-phishing')", [])
        .unwrap();
    own_account(&older, "acc-older", ProviderKind::Icloud, AuthMethod::Password);
    older.ensure_demo_phishing_sample().unwrap();
    assert!(older.get_message_for_security("demo-msg-phishing").unwrap().is_none());
    drop(older);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_password_is_checked_against_the_account_before_any_server_is_contacted() {
    let db = Database::open_in_memory().unwrap();
    db.seed_demo_if_empty().unwrap();
    own_account(&db, "acc-qq", ProviderKind::Qq, AuthMethod::Password);
    own_account(&db, "acc-gmail", ProviderKind::Gmail, AuthMethod::Password);
    own_account(&db, "acc-outlook", ProviderKind::Outlook, AuthMethod::Oauth);
    let target = |id: &str, password: &str| crate::commands::password_update_target(&db, id, password);

    assert_eq!(target("acc-gone", "secret").unwrap_err(), "账号不存在");
    assert_eq!(
        target("acc-outlook", "secret").unwrap_err(),
        "这个邮箱通过浏览器授权登录，请使用「重新授权」"
    );
    assert!(target("demo-waftmail", "secret").is_err());
    assert_eq!(target("acc-qq", "  \t ").unwrap_err(), "请输入密码或授权码");
    let (account, password) = target("acc-qq", "  abcd efgh  ").unwrap();
    assert_eq!((account.id.as_str(), password.as_str()), ("acc-qq", "abcd efgh"));
    assert_eq!(target("acc-gmail", " abcd efgh ijkl mnop ").unwrap().1, "abcdefghijklmnop");
}

#[test]
fn saving_a_new_password_resumes_sync_only_once_it_is_stored() {
    let db = Database::open_in_memory().unwrap();
    let id = own_account(&db, "acc-pw", ProviderKind::Netease163, AuthMethod::Password).id;
    db.set_account_reauth(&id, true).unwrap();
    assert!(!db.can_sync_in_background(&id).unwrap());

    // The credential store refuses: the account keeps waiting for a password.
    let refused = crate::commands::store_account_password(&db, &id, "new".into(), |_, _| {
        Err("Failed to store credential".into())
    });
    assert!(refused.is_err());
    assert!(db.account_needs_reauth(&id).unwrap());

    let mut stored = None;
    let account = crate::commands::store_account_password(&db, &id, "new-code".into(), |account, secret| {
        stored = Some((account.to_string(), secret.clone()));
        Ok(())
    })
    .unwrap();
    assert!(!account.needs_reauth);
    assert!(db.can_sync_in_background(&id).unwrap());
    assert!(db.sync_account_ids().unwrap().contains(&id));
    let (account_id, secret) = stored.unwrap();
    assert_eq!(account_id, id);
    assert_eq!(secret.password.as_deref(), Some("new-code"));
    assert!(secret.access_token.is_none() && secret.refresh_token.is_none());

    // An account removed while the server was being asked gets no credential.
    let mut saved = false;
    let gone = crate::commands::store_account_password(&db, "acc-removed", "x".into(), |_, _| {
        saved = true;
        Ok(())
    });
    assert!(gone.is_err() && !saved);
}

#[tokio::test]
async fn imap_login_distinguishes_transient_refusals_from_rejected_credentials() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    for (reply, rejected) in [
        ("NO [AUTHENTICATIONFAILED] Invalid credentials", true),
        ("NO [ALERT] Application-specific password required", true),
        ("NO [EXPIRED] App password expired", true),
        ("NO Incorrect password", true),
        ("NO [UNAVAILABLE] Service temporarily busy", false),
        ("NO [LIMIT] Invalid credentials check is temporarily unavailable", false),
        ("NO Server temporarily busy, try again later", false),
        ("NO [ALERT] Too many simultaneous connections (Failure)", false),
        ("NO LOGIN failed", false),
    ] {
        let (client, server) = tokio::io::duplex(4096);
        let server = tokio::spawn(async move {
            let mut server = BufReader::new(server);
            let mut line = String::new();
            server.read_line(&mut line).await.unwrap();
            let (tag, command) = line.split_once(' ').unwrap();
            assert!(command.starts_with("LOGIN "));
            server
                .get_mut()
                .write_all(format!("{tag} {reply}\r\n").as_bytes())
                .await
                .unwrap();
        });
        let error = async_imap::Client::new(client)
            .login("reader@example.invalid", "fixture")
            .await
            .err()
            .expect("the test server refused the login")
            .0;
        server.await.unwrap();
        assert_eq!(crate::mail::imap::credentials_rejected(&error), rejected, "{reply}");
    }
}

#[test]
fn only_a_refused_password_stops_sync_and_asks_for_a_new_one() {
    use crate::mail::imap::{credentials_rejected, login_rejected, LOGIN_REJECTED};
    use async_imap::error::Error;

    let refused = Error::No("code: None, info: Some(\"[AUTHENTICATIONFAILED] Invalid credentials\")".into());
    assert!(credentials_rejected(&refused));
    assert!(credentials_rejected(&Error::No("code: Some(Alert), info: Some(\"Application-specific password required\")".into())));
    assert!(!credentials_rejected(&Error::No("code: None, info: Some(\"[UNAVAILABLE] Try later\")".into())));
    assert!(!credentials_rejected(&Error::No("code: None, info: Some(\"[limit] Too many connections\")".into())));
    assert!(!credentials_rejected(&Error::Bad("code: None, info: None".into())));
    assert!(!credentials_rejected(&Error::ConnectionLost));
    assert!(!credentials_rejected(&Error::Io(std::io::Error::other("reset"))));

    let db = Database::open_in_memory().unwrap();
    let password = own_account(&db, "acc-pw", ProviderKind::Yahoo, AuthMethod::Password);
    let oauth = own_account(&db, "acc-oauth", ProviderKind::Gmail, AuthMethod::Oauth);
    let rejection = format!("{LOGIN_REJECTED}: AUTHENTICATIONFAILED");
    assert!(login_rejected(&rejection));

    for error in ["IMAP 登录超时，请检查网络连接或授权码", "无法连接 IMAP 服务器 imap.example.invalid:993: reset"] {
        assert!(!login_rejected(error));
        crate::mail::sync::note_rejected_password(&db, &password, error);
    }
    crate::mail::sync::note_rejected_password(&db, &oauth, &rejection);
    assert!(!db.account_needs_reauth(&password.id).unwrap());
    assert!(!db.account_needs_reauth(&oauth.id).unwrap());

    crate::mail::sync::note_rejected_password(&db, &password, &rejection);
    assert!(db.can_sync_in_background(&password.id).unwrap());
    crate::mail::sync::imap_password_accepted(&db, &password.id).unwrap();
    assert_eq!(db.get_sync_cursor(&password.id, "imap_login_last_reply").unwrap().as_deref(), Some("AUTHENTICATIONFAILED"));
    crate::mail::sync::note_rejected_password(&db, &password, &rejection);
    assert!(db.can_sync_in_background(&password.id).unwrap());
    crate::mail::sync::note_rejected_password(&db, &password, &rejection);
    assert!(db.account_needs_reauth(&password.id).unwrap());
    assert!(!db.can_sync_in_background(&password.id).unwrap());
    assert!(!db.sync_account_ids().unwrap().contains(&password.id));
    // A later successful login clears it before any folder reads.
    crate::mail::sync::imap_password_accepted(&db, &password.id).unwrap();
    assert!(!db.account_needs_reauth(&password.id).unwrap());
    assert!(db.get_account(&password.id).unwrap().unwrap().last_synced_at.is_none());
}

#[test]
fn marking_a_folder_read_covers_unloaded_mail_and_undo_restores_only_what_was_unread() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let project = db.upsert_folder(&a, "Project", "Project", "label", None, 10).unwrap();
    let mail = |folder: &str, uid: i64, thread: &str, unread: bool| {
        let mut m = source(&a, folder, 10, &format!("read-all-{uid}"));
        m.id = format!("{a}:read-all:{uid}");
        m.remote_uid = Some(uid);
        m.provider_msg_id = Some(format!("read-all-{uid}"));
        m.provider_thread_id = Some(thread.into());
        m.is_unread = unread;
        m.in_inbox = folder == inbox;
        m.date = 1_000 + uid;
        m
    };
    // More unread conversations than the list loads at once (150 per page).
    for uid in 1..=155 {
        db.upsert_message(mail(&inbox, uid, &format!("single-{uid}"), true)).unwrap();
    }
    let partly_read = mail(&inbox, 200, "mixed", false);
    let unread_reply = mail(&inbox, 201, "mixed", true);
    db.upsert_message(partly_read.clone()).unwrap();
    db.upsert_message(unread_reply.clone()).unwrap();
    db.upsert_message(mail(&project, 300, "project", true)).unwrap();
    let mut junk = mail(&format!("{a}:spam"), 400, "junk", true);
    junk.is_spam = true;
    db.upsert_message(junk.clone()).unwrap();
    let unread = |role: &str, folder: Option<&str>| {
        db.list_threads(Some(&a), role, folder, true, false, 1_000, None).unwrap().len()
    };
    assert_eq!(unread("inbox", None), 156);

    assert!(db.mark_scope_read(Some(&a), "label", None, false).is_err());
    let (none, nothing) = db.mark_scope_read(Some(&a), "inbox", None, true).unwrap();
    assert!(none.is_empty() && nothing.thread_count == 0 && nothing.message_ids.is_empty());

    let (ops, result) = db.mark_scope_read(Some(&a), "inbox", None, false).unwrap();
    assert_eq!(result.thread_count, 156);
    assert_eq!(result.message_ids.len(), 156);
    assert!(result.message_ids.contains(&unread_reply.id));
    assert!(!result.message_ids.contains(&partly_read.id));
    assert_eq!(ops.len(), 156);
    for op in &ops {
        let payload: crate::db::MutationOpPayload = serde_json::from_str(&op.payload_json).unwrap();
        assert_eq!((op.account_id.as_str(), payload.action.as_str()), (a.as_str(), "read"));
        assert!(!payload.remote_uids.is_empty());
    }
    assert_eq!(unread("inbox", None), 0);
    // Other folders keep their unread mail.
    assert_eq!(unread("label", Some(&project)), 1);
    assert_eq!(unread("spam", None), 1);

    let undo = db.restore_unread(&result.message_ids).unwrap();
    assert_eq!(undo.len(), 156);
    for op in &undo {
        let payload: crate::db::MutationOpPayload = serde_json::from_str(&op.payload_json).unwrap();
        assert_eq!(payload.action, "unread");
        assert_eq!(payload.remote_uids.len(), 1, "only the message that was unread");
        assert!(payload.message_id.is_some());
    }
    assert_eq!(unread("inbox", None), 156);
    assert!(db.get_message_for_security(&unread_reply.id).unwrap().unwrap().is_unread);
    assert!(!db.get_message_for_security(&partly_read.id).unwrap().unwrap().is_unread);
    assert!(db.restore_unread(&result.message_ids).unwrap().is_empty());

    let (_, label) = db.mark_scope_read(Some(&a), "label", Some(&project), false).unwrap();
    assert_eq!(label.thread_count, 1);
    assert_eq!(unread("label", Some(&project)), 0);
    let (spam_ops, spam) = db.mark_scope_read(Some(&a), "spam", None, false).unwrap();
    assert_eq!(spam.message_ids, [junk.id.clone()]);
    assert_eq!(spam_ops.len(), 1);
    assert_eq!(unread("spam", None), 0);
    assert_eq!(unread("inbox", None), 156);
}

fn set_sync_window(db: &Database, days: Option<u32>) {
    let mut settings = db.get_settings().unwrap();
    settings.sync_window_days = days;
    db.save_settings(&settings).unwrap();
}

#[tokio::test]
async fn gmail_download_range_lists_recent_mail_and_a_longer_range_lists_again() {
    const OLD_MS: i64 = 1_577_872_800_000; // 1 January 2020
    let recent_ms = chrono::Utc::now().timestamp_millis() - 86_400_000;
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = requests.clone();
    let history_gone = Arc::new(AtomicBool::new(false));
    let gone = history_gone.clone();
    let (base, srv) = server(move |path, _| {
        log.lock().unwrap().push(path.to_owned());
        let id = path.split('?').next().unwrap().rsplit('/').next().unwrap().to_owned();
        if path == "/labels" {
            (200, json!({"labels": []}))
        } else if path.starts_with("/profile") {
            (200, json!({"historyId": "7"}))
        } else if path.starts_with("/history") {
            if gone.load(Ordering::SeqCst) {
                (404, json!({}))
            } else {
                (200, json!({"historyId": "7"}))
            }
        } else if path.starts_with("/messages?") {
            // Gmail applies the range itself; without one it lists everything.
            let ids: &[&str] = if path.contains("q=after") { &["new1", "new2"] } else { &["old1", "new1", "new2"] };
            (200, json!({"messages": ids.iter().map(|id| json!({"id": id})).collect::<Vec<_>>()}))
        } else {
            let date = if id.starts_with("old") { OLD_MS } else { recent_ms };
            (200, json!({"id": id, "threadId": id, "labelIds": ["INBOX"], "internalDate": date.to_string(),
                "payload": {"headers": [{"name": "Subject", "value": id}]}}))
        }
    })
    .await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let sync = || gmail::sync_gmail_at(&db, &a, "fixture-token", &base);
    let listings = |requests: &Mutex<Vec<String>>| {
        let seen: Vec<String> = requests.lock().unwrap().drain(..).filter(|p| p.starts_with("/messages?")).collect();
        seen
    };

    set_sync_window(&db, Some(30));
    assert_eq!(sync().await.unwrap(), 2);
    let first = listings(&requests);
    assert_eq!(first.len(), 1);
    let since = first[0].split("q=after%3A").nth(1).unwrap().split('&').next().unwrap().parse::<i64>().unwrap();
    let expected = (chrono::Utc::now().timestamp_millis() - 30 * 86_400_000) / 1000;
    assert!((since - expected).abs() < 60, "{since} vs {expected}");
    assert_eq!(db.remote_ids(&a, None, "gmail").unwrap().len(), 2);

    // The same range follows the history and lists nothing again.
    assert_eq!(sync().await.unwrap(), 0);
    assert!(listings(&requests).is_empty());

    // All mail: one new listing without a range brings in the older message.
    set_sync_window(&db, None);
    sync().await.unwrap();
    let wider = listings(&requests);
    assert_eq!(wider.len(), 1);
    assert!(!wider[0].contains("q="));
    assert_eq!(db.remote_ids(&a, None, "gmail").unwrap().len(), 3);

    // Back to 30 days, then the history expires: the new listing is limited to the range,
    // and the older message, which it does not include, is kept rather than removed.
    set_sync_window(&db, Some(30));
    assert_eq!(sync().await.unwrap(), 0);
    assert!(listings(&requests).is_empty());
    history_gone.store(true, Ordering::SeqCst);
    sync().await.unwrap();
    assert!(listings(&requests)[0].contains("q=after"));
    assert_eq!(db.remote_ids(&a, None, "gmail").unwrap().len(), 3);
    srv.abort();
}

#[tokio::test]
async fn outlook_download_range_filters_the_delta_and_a_longer_range_starts_a_new_one() {
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = requests.clone();
    let (base, srv) = server(move |path, base| {
        log.lock().unwrap().push(path.to_owned());
        if path.contains("/messages/delta") {
            let ids: &[&str] = if path.contains("$filter=") { &["new"] } else { &["old", "new"] };
            let value: Vec<_> = ids.iter().map(|id| {
                let received = if *id == "old" { "2020-01-01T10:00:00Z".to_owned() }
                    else { (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339() };
                json!({"id": id, "conversationId": id, "subject": id, "receivedDateTime": received,
                    "body": {"contentType": "text", "content": "hello"}})
            }).collect();
            (200, json!({"value": value, "@odata.deltaLink": format!("{base}/done")}))
        } else if path == "/done" {
            (200, json!({"value": [], "@odata.deltaLink": format!("{base}/done")}))
        } else {
            (404, json!({}))
        }
    })
    .await;
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = format!("{a}:inbox");
    let sync = || graph::sync_graph_folder(&db, &a, "fixture-token", "inbox", &folder, "inbox", &base);
    let deltas = || -> Vec<String> {
        requests.lock().unwrap().drain(..).filter(|p| p.contains("/messages/delta")).collect()
    };

    set_sync_window(&db, Some(30));
    assert_eq!(sync().await.unwrap(), 1);
    let first = deltas();
    assert_eq!(first.len(), 1);
    assert!(first[0].contains("$filter=receivedDateTime+ge+"), "{}", first[0]);
    assert!(db.get_message_for_security(&format!("{a}:graph:old")).unwrap().is_none());

    // The saved delta link carries on; no new listing.
    assert_eq!(sync().await.unwrap(), 0);
    assert!(deltas().is_empty());

    // All mail starts a new listing without the filter.
    set_sync_window(&db, None);
    assert_eq!(sync().await.unwrap(), 2);
    assert!(!deltas()[0].contains("$filter="));
    assert!(db.get_message_for_security(&format!("{a}:graph:old")).unwrap().is_some());

    // A shorter range keeps following the existing link and keeps the older message.
    set_sync_window(&db, Some(30));
    assert_eq!(sync().await.unwrap(), 0);
    assert!(deltas().is_empty());
    assert!(db.get_message_for_security(&format!("{a}:graph:old")).unwrap().is_some());
    srv.abort();
}

#[tokio::test]
async fn incremental_vacuum_drains_all_freelist_pages_and_shrinks_db_without_new_older_bodies() {
    let dir = scratch();
    let db_path = dir.join("vacuum-regression.sqlite");
    let attachments_dir = dir.join("attachments");
    std::fs::create_dir_all(&attachments_dir).unwrap();

    let db = Database::open(&db_path).unwrap();
    let acc = own_account(&db, "vacuum-acc", ProviderKind::Gmail, AuthMethod::Password).id;
    let folder = format!("{acc}:inbox");
    set_sync_window(&db, Some(30));

    let raw = rusqlite::Connection::open(&db_path).unwrap();
    let auto_vacuum: i64 = raw
        .pragma_query_value(None, "auto_vacuum", |r| r.get(0))
        .unwrap();
    assert_eq!(auto_vacuum, 2, "new databases must start in INCREMENTAL auto_vacuum mode");

    // Insert > 1.5 MB across recent messages (none qualify as older_bodies).
    let chunk = "x".repeat(64 * 1024);
    for uid in 1..=28_u32 {
        let mut input = source(&acc, &folder, 10, &format!("vacuum test {uid}"));
        input.id = format!("{folder}:{uid}");
        input.remote_uid = Some(i64::from(uid));
        input.date = chrono::Utc::now().timestamp_millis();
        input.html_body = format!("<p>{chunk}-{uid}</p>");
        input.text_body = format!("{chunk}-{uid}");
        db.upsert_message(input).unwrap();
    }
    drop(chunk);

    // Pre-evict half the bodies directly without calling reclaim, creating >= 256 stranded free pages
    // while leaving zero older bodies within clear_storage's eviction query.
    raw.execute_batch(
        "UPDATE message_bodies SET evicted=1, html='', text='', search_text='', content_bytes=0
          WHERE message_id IN (SELECT id FROM messages WHERE account_id='vacuum-acc' AND remote_uid <= 24);
         PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .unwrap();

    let freelist_before: i64 = raw
        .pragma_query_value(None, "freelist_count", |r| r.get(0))
        .unwrap();
    assert!(freelist_before >= 256, "expected >= 256 free pages, got {freelist_before}");
    drop(raw);

    let info = crate::mail::cache::storage_info(&db, &acc, &attachments_dir).unwrap();
    assert_eq!(info.older_bodies, 0, "no new older bodies should qualify");
    assert!(
        info.reclaimable_db_bytes >= 256 * 4096,
        "reclaimable_db_bytes should reflect stranded freelist: {:?}",
        info.reclaimable_db_bytes
    );

    let size_before = std::fs::metadata(&db_path).unwrap().len();
    let cleanup = crate::mail::cache::clear_storage(&db, &acc, &attachments_dir, true)
        .await
        .unwrap();
    assert_eq!(cleanup.bodies, 0);
    assert!(cleanup.reclaimed_bytes >= 256 * 4096, "reclaimed {}", cleanup.reclaimed_bytes);

    let size_after = std::fs::metadata(&db_path).unwrap().len();
    assert!(
        size_after < size_before,
        "main sqlite file did not shrink: before={size_before} after={size_after}"
    );
    assert_eq!(db.freelist_bytes().unwrap(), 0, "all freelist pages must be drained");

    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy_autovacuum_none_database_upgrades_to_incremental_and_reclaims_fts_pages() {
    let dir = scratch();
    let db_path = dir.join("legacy-none.sqlite");
    {
        // Simulate a database originally created before auto_vacuum was ordered before WAL.
        let legacy = rusqlite::Connection::open(&db_path).unwrap();
        legacy
            .execute_batch("PRAGMA auto_vacuum = NONE; PRAGMA journal_mode = WAL; CREATE TABLE dummy_bootstrap(x INTEGER); DROP TABLE dummy_bootstrap;")
            .unwrap();
        let mode: i64 = legacy
            .pragma_query_value(None, "auto_vacuum", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, 0);
    }

    let db = Database::open(&db_path).unwrap();
    let acc = own_account(&db, "legacy-acc", ProviderKind::CustomImap, AuthMethod::Password).id;
    let folder = format!("{acc}:inbox");
    let big = "searchabletoken ".repeat(4000);
    for uid in 1..=20_u32 {
        let mut input = source(&acc, &folder, 1, &format!("legacy mail {uid}"));
        input.id = format!("{folder}:{uid}");
        input.remote_uid = Some(i64::from(uid));
        input.html_body = format!("<p>{big}</p>");
        input.text_body = big.clone();
        db.upsert_message(input).unwrap();
    }

    let raw = rusqlite::Connection::open(&db_path).unwrap();
    raw.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    let before = std::fs::metadata(&db_path).unwrap().len();
    drop(raw);

    db.delete_account(&acc).unwrap();
    let reclaimed = db.reclaim_database_pages().unwrap();
    assert!(reclaimed > 0, "legacy auto_vacuum=0 DB must reclaim pages on compaction");

    let raw = rusqlite::Connection::open(&db_path).unwrap();
    let upgraded_mode: i64 = raw
        .pragma_query_value(None, "auto_vacuum", |r| r.get(0))
        .unwrap();
    let freelist_after: i64 = raw
        .pragma_query_value(None, "freelist_count", |r| r.get(0))
        .unwrap();
    drop(raw);
    assert_eq!(upgraded_mode, 2, "legacy DB must be upgraded to INCREMENTAL");
    assert_eq!(freelist_after, 0);
    let after = std::fs::metadata(&db_path).unwrap().len();
    assert!(after < before, "sqlite size before={before} after={after}");

    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn inline_images_store_no_sqlite_base64_deduplicate_blobs_migrate_legacy_rows_and_refetch_cid_after_clear() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use tokio::io::{AsyncBufReadExt, BufReader};

    let dir = scratch();
    let db_path = dir.join("inline-migration.sqlite");
    let attachments_dir = dir.join("attachments");
    std::fs::create_dir_all(&attachments_dir).unwrap();

    let db = Database::open(&db_path).unwrap();
    let acc = own_account(&db, "inline-acc", ProviderKind::Gmail, AuthMethod::Password).id;
    let folder = db.upsert_folder(&acc, "Inbox", "INBOX", "inbox", None, 10).unwrap();
    db.finish_imap_folder(&folder, 10, 100, &[], &[], &[]).unwrap();

    // Create a valid PNG ~18 KB using incompressible pseudo-random pixel payload inside a minimal PNG header
    // plus valid raster bytes so compression/deduplication effects are easy to inspect on disk & SQLite.
    let mut png_bytes = STANDARD.decode(crate::mail::mime::INLINE_PNG_FIXTURE).unwrap();
    png_bytes.extend((0..16 * 1024).map(|i| ((i * 73 + 19) % 251) as u8));
    let png_b64 = STANDARD.encode(&png_bytes);
    let png_data_url = format!("data:image/png;base64,{png_b64}");

    let raw_mail_for_uid = |cid: &str, subject: &str| {
        format!(
            "From: sender@example.test\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\n\
             Content-Type: multipart/related; boundary=rel\r\n\r\n\
             --rel\r\nContent-Type: text/html\r\n\r\n<img src=\"cid:{cid}\">\r\n\
             --rel\r\nContent-Type: image/png; name=\"logo.png\"\r\n\
             Content-Disposition: inline; filename=\"logo.png\"\r\n\
             Content-ID: <{cid}>\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{png_b64}\r\n\
             --rel\r\nContent-Type: image/png; name=\"photo.png\"\r\n\
             Content-Disposition: attachment; filename=\"photo.png\"\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{}\r\n--rel--\r\n",
            crate::mail::mime::INLINE_PNG_FIXTURE
        )
    };

    // Part A: New sync writes deduplicated disk blobs and stores ZERO Base64 preview_data_url in SQLite.
    for uid in 1..=2_u32 {
        let raw_eml = raw_mail_for_uid("logo@example.test", &format!("Sync {uid}"));
        let parsed = mail_parser::MessageParser::default().parse(raw_eml.as_bytes()).unwrap();
        let msg_id = format!("{folder}:imap:10:{uid}");
        let mut input = crate::mail::mime::incoming_message(
            &parsed,
            msg_id,
            &acc,
            &folder,
            &attachments_dir,
            25 * 1024 * 1024,
            None,
        )
        .unwrap();
        input.remote_uid = Some(i64::from(uid));
        input.uid_validity = Some(10);
        input.date = chrono::Utc::now().timestamp_millis();
        db.upsert_message(input).unwrap();
    }

    let raw = rusqlite::Connection::open(&db_path).unwrap();
    let sqlite_previews: i64 = raw
        .query_row("SELECT COUNT(*) FROM attachments WHERE preview_data_url IS NOT NULL", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sqlite_previews, 0, "new sync must never write Base64 preview_data_url into SQLite");

    let path1: String = raw
        .query_row(
            "SELECT local_path FROM attachments WHERE id = ?1",
            [format!("{folder}:imap:10:1:att:0")],
            |r| r.get(0),
        )
        .unwrap();
    let path2: String = raw
        .query_row(
            "SELECT local_path FROM attachments WHERE id = ?1",
            [format!("{folder}:imap:10:2:att:0")],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(path1, path2, "identical inline images across emails must deduplicate onto one disk file");

    let body1 = crate::mail::cache::read_body(&db, &attachments_dir, &format!("{folder}:imap:10:1"), 2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        body1.inline_previews.get(&format!("{folder}:imap:10:1:att:0")).map(String::as_str),
        Some(png_data_url.as_str()),
    );
    assert!(
        body1.inline_previews.contains_key(&format!("{folder}:imap:10:1:att:1")),
        "non-inline raster image attachments must also preview from disk for lightbox",
    );

    // Part B: Simulate upgraded legacy DB with 60 duplicate `local_path = NULL` Base64 preview rows (> 1.3 MB in SQLite).
    for uid in 10..=70_u32 {
        let mut input = source(&acc, &folder, 10, &format!("Legacy {uid}"));
        input.id = format!("{folder}:imap:10:{uid}");
        input.remote_uid = Some(i64::from(uid));
        input.date = chrono::Utc::now().timestamp_millis();
        input.html_body = "<img src=\"cid:legacy@example.test\">".into();
        input.attachments.push(AttachmentInfo {
            id: format!("{}:att:0", input.id),
            message_id: input.id.clone(),
            filename: "legacy-logo.png".into(),
            mime_type: "image/png".into(),
            size: png_bytes.len() as i64,
            is_inline: true,
            content_id: Some("legacy@example.test".into()),
            local_path: None,
            preview_data_url: Some(png_data_url.clone()),
        });
        db.upsert_message(input).unwrap();
    }
    raw.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    let sqlite_before = std::fs::metadata(&db_path).unwrap().len();
    drop(raw);

    let reclaimed = crate::mail::cache::migrate_all_previews_and_compact(&db, &attachments_dir)
        .await
        .unwrap();
    assert!(reclaimed > 512 * 1024, "migration + compaction should reclaim > 512 KB, reclaimed {reclaimed}");

    let raw = rusqlite::Connection::open(&db_path).unwrap();
    let remaining_b64: i64 = raw
        .query_row("SELECT COUNT(*) FROM attachments WHERE preview_data_url IS NOT NULL", [], |r| r.get(0))
        .unwrap();
    let missing_paths: i64 = raw
        .query_row("SELECT COUNT(*) FROM attachments WHERE local_path IS NULL", [], |r| r.get(0))
        .unwrap();
    let distinct_legacy_paths: i64 = raw
        .query_row(
            "SELECT COUNT(DISTINCT local_path) FROM attachments WHERE filename = 'legacy-logo.png'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    drop(raw);
    assert_eq!(remaining_b64, 0);
    assert_eq!(missing_paths, 0);
    assert_eq!(distinct_legacy_paths, 1, "all 61 identical legacy Base64 images should share 1 file");

    let sqlite_after = std::fs::metadata(&db_path).unwrap().len();
    assert!(sqlite_after < sqlite_before, "sqlite before={sqlite_before} after={sqlite_after}");

    // Confirm a migrated legacy email renders its cid image offline immediately.
    let legacy_msg_id = format!("{folder}:imap:10:10");
    let legacy_body = crate::mail::cache::read_body(&db, &attachments_dir, &legacy_msg_id, 2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        legacy_body.inline_previews.get(&format!("{legacy_msg_id}:att:0")).map(String::as_str),
        Some(png_data_url.as_str()),
    );

    // Part C: Attachment cache clear deletes migrated blobs & orphan files, and re-opening re-fetches cid via IMAP.
    let orphan_dir = attachments_dir.join(files::cache_key(&acc)).join("stale-folder");
    std::fs::create_dir_all(&orphan_dir).unwrap();
    let orphan_file = orphan_dir.join("orphan.bin");
    std::fs::write(&orphan_file, b"orphaned bytes").unwrap();

    let locations = db.cached_attachment_locations(&acc).unwrap();
    assert!(!locations.is_empty());

    let raw_for_uid1 = raw_mail_for_uid("logo@example.test", "Sync 1");
    let all_uids_reply = {
        let mut uids = vec![1_u32, 2_u32];
        uids.extend(10..=70_u32);
        uids.into_iter().map(|u| u.to_string()).collect::<Vec<_>>().join(" ")
    };
    let (client, server) = tokio::io::duplex(65536);
    let server_task = tokio::spawn(async move {
        let mut server = BufReader::new(server);
        loop {
            let mut line = String::new();
            if server.read_line(&mut line).await.unwrap() == 0 {
                break;
            }
            let (tag, cmd) = line.trim().split_once(' ').unwrap();
            let mut reply = String::new();
            if cmd.starts_with("EXAMINE") {
                reply.push_str("* 63 EXISTS\r\n* OK [UIDVALIDITY 10] good\r\n");
            } else if cmd.starts_with("UID SEARCH UID 1 ") || cmd == "UID SEARCH UID 1" {
                reply.push_str("* SEARCH 1\r\n");
            } else if cmd.starts_with("UID SEARCH") {
                reply.push_str(&format!("* SEARCH {all_uids_reply}\r\n"));
            } else if cmd == "UID FETCH 1 (UID BODY.PEEK[])" {
                reply.push_str(&format!(
                    "* 1 FETCH (UID 1 BODY[] {{{}}}\r\n{raw_for_uid1})\r\n",
                    raw_for_uid1.len()
                ));
            }
            reply.push_str(&format!("{tag} OK done\r\n"));
            server.get_mut().write_all(reply.as_bytes()).await.unwrap();
        }
    });

    let mut session = archive_session(Box::new(client)).await;
    // First, with only UID 1 verified, shared blobs owned by UID 2 stay safe while orphan.bin is swept.
    let partial_verified = crate::mail::cache::verify_locations(
        &mut session,
        &[locations.iter().find(|l| l.uid == 1).unwrap().clone()],
        None,
    )
    .await
    .unwrap();
    let partial_cleanup = crate::mail::cache::clear_verified_attachments_unlocked(
        &db,
        &acc,
        &attachments_dir,
        &partial_verified,
    )
    .unwrap();
    assert_eq!(partial_cleanup.attachments, 1, "only orphan.bin should be deleted while UID 2 is unverified");
    assert!(!orphan_file.exists(), "orphan file must be removed during attachment cache cleanup");

    // Now verify all remaining UIDs so shared blobs are cleared cleanly.
    let all_verified = crate::mail::cache::verify_locations(&mut session, &locations, None)
        .await
        .unwrap();
    let full_cleanup = crate::mail::cache::clear_verified_attachments_unlocked(
        &db,
        &acc,
        &attachments_dir,
        &all_verified,
    )
    .unwrap();
    assert!(full_cleanup.attachments >= 3, "expected all 3 deduplicated blobs cleared, got {}", full_cleanup.attachments);

    // UID 1's inline image local_path is now NULL; re-fetch on demand and verify disk-only persistence.
    let att_id = format!("{folder}:imap:10:1:att:0");
    let (att_before, _, _) = db.get_attachment_for_open(&att_id).unwrap().unwrap();
    assert!(att_before.local_path.is_none());
    assert!(att_before.preview_data_url.is_none());

    let parts = crate::mail::imap::fetch_attachment_parts_from_session(
        &mut session,
        "INBOX",
        10,
        1,
        &[0],
    )
    .await
    .unwrap();
    drop(session);
    server_task.await.unwrap();

    let fetched = crate::mail::cache::persist_fetched_inline_image(
        &db,
        &attachments_dir,
        &acc,
        att_before,
        &parts[0].1,
        2,
    )
    .unwrap()
    .unwrap();
    assert_eq!(fetched.preview_data_url.as_deref(), Some(png_data_url.as_str()));

    let (att_after, _, _) = db.get_attachment_for_open(&att_id).unwrap().unwrap();
    assert!(att_after.local_path.is_some(), "re-fetched cid image must save to disk");
    assert!(att_after.preview_data_url.is_none(), "re-fetched cid image must keep SQLite preview_data_url NULL");

    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn delete_account_removes_translations_and_reclaims_pages() {
    let dir = scratch();
    let db_path = dir.join("delete-translations.sqlite");
    let db = Database::open(&db_path).unwrap();
    let acc = own_account(&db, "del-acc", ProviderKind::CustomImap, AuthMethod::Password).id;
    let folder = format!("{acc}:inbox");
    let mut input = source(&acc, &folder, 1, "Translated mail");
    input.id = format!("{folder}:1");
    db.upsert_message(input.clone()).unwrap();

    let raw = rusqlite::Connection::open(&db_path).unwrap();
    raw.execute(
        "INSERT INTO translations(cache_key, message_id, target_lang, provider, source_lang, translated_segments_json, created_at)
         VALUES ('key1', ?1, 'en', 'google', 'zh-CN', '[\"hello\"]', 100)",
        [&input.id],
    )
    .unwrap();
    let count_before: i64 = raw
        .query_row("SELECT COUNT(*) FROM translations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count_before, 1);

    db.delete_account(&acc).unwrap();
    db.reclaim_database_pages().unwrap();

    let count_after: i64 = raw
        .query_row("SELECT COUNT(*) FROM translations", [], |r| r.get(0))
        .unwrap();
    let freelist_after: i64 = raw
        .pragma_query_value(None, "freelist_count", |r| r.get(0))
        .unwrap();
    drop((raw, db));
    assert_eq!(count_after, 0, "delete_account must purge account translations");
    assert_eq!(freelist_after, 0);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---- Drafts removed on their own, and mail taken back out of the Trash ----

fn listed(db: &Database, account: &str, role: &str, folder: Option<&str>) -> Vec<String> {
    db.list_threads(Some(account), role, folder, false, false, 50, None)
        .unwrap()
        .into_iter()
        .map(|thread| thread.id)
        .collect()
}

fn act(db: &Database, thread: &str, action: &str) -> Vec<PendingOp> {
    db.mutate_threads(&ThreadMutationRequest {
        thread_ids: vec![thread.into()],
        action: action.into(),
        target_folder_id: None,
        snooze_until: None,
    })
    .unwrap()
}

fn payload_of(op: &PendingOp) -> crate::db::MutationOpPayload {
    serde_json::from_str(&op.payload_json).unwrap()
}

/// A reply written in Waft to the given received message.
fn reply_draft(db: &Database, a: &str, thread: &str, answered: &str) -> String {
    let mut reply = req(a);
    reply.thread_id = Some(thread.into());
    reply.in_reply_to = Some(answered.into());
    reply.references = Some(answered.into());
    persist_draft(db, reply, None).unwrap()
}

#[test]
fn discarding_a_reply_draft_leaves_the_mail_it_answers() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "question");
    let draft = reply_draft(&db, &a, &thread, "<question-7@example.invalid>");
    let detail = db.get_thread_detail(&thread).unwrap().unwrap();
    assert_eq!(detail.messages.len(), 2, "the reply draft sits in the conversation it answers");
    assert!(listed(&db, &a, "drafts", None).contains(&thread));

    // From the Drafts list: every draft of the conversation goes, nothing else.
    let done = db.discard_drafts(std::slice::from_ref(&thread), None).unwrap();
    assert_eq!(done.requests.len(), 1);
    assert!(done.trashed_messages.is_empty() && done.trashed_threads.is_empty() && done.ops.is_empty());
    let detail = db.get_thread_detail(&thread).unwrap().unwrap();
    assert_eq!(detail.messages.len(), 1);
    assert!(!detail.messages[0].is_draft);
    assert!(detail.summary.in_inbox && !detail.summary.is_trash && !detail.summary.is_draft);
    assert!(listed(&db, &a, "inbox", None).contains(&thread));
    assert!(!listed(&db, &a, "drafts", None).contains(&thread));
    assert!(!listed(&db, &a, "trash", None).contains(&thread));
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0, "nothing is sent to the server for a draft it never had");
    assert!(db.draft_request(&draft).unwrap().is_none());

    // Undo saves the returned request again: same draft, same recipients and attachment.
    assert_eq!(persist_draft(&db, done.requests[0].clone(), None).unwrap(), draft);
    let detail = db.get_thread_detail(&thread).unwrap().unwrap();
    assert_eq!(detail.messages.len(), 2);
    let restored = detail.messages.iter().find(|message| message.is_draft).unwrap();
    assert_eq!(restored.attachments.len(), 1);
    assert_eq!(restored.bcc[0].email, "private@example.invalid");

    // From the reader: the one draft that was clicked.
    let done = db.discard_drafts(&[], Some(&draft)).unwrap();
    assert_eq!(done.requests.len(), 1);
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 1);
    // Asking again, or for mail that is not a draft, changes nothing.
    let nothing = db.discard_drafts(&[], Some(&draft)).unwrap();
    assert!(nothing.requests.is_empty() && nothing.trashed_messages.is_empty() && nothing.trashed_threads.is_empty());
    let received = db.get_thread_detail(&thread).unwrap().unwrap().messages[0].id.clone();
    let nothing = db.discard_drafts(&[], Some(&received)).unwrap();
    assert!(nothing.requests.is_empty() && nothing.trashed_messages.is_empty() && nothing.trashed_threads.is_empty());
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 1);

    // A message already on its way out is not a draft to throw away.
    let mut queued = req(&a);
    queued.thread_id = Some(thread.clone());
    persist_draft(&db, queued, Some(i64::MAX)).unwrap();
    assert!(db.discard_drafts(std::slice::from_ref(&thread), None).is_err());
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 2);
}

#[test]
fn a_draft_moved_out_of_spam_returns_only_to_drafts() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let draft = persist_draft(&db, req(&a), None).unwrap();
    let thread = db.get_message_for_security(&draft).unwrap().unwrap().thread_id;
    let count = || db.list_folders(Some(&a)).unwrap().into_iter()
        .find(|folder| folder.role == "drafts").unwrap().total_count;
    let change = |action: &str, spam| db.mutate_thread_scope(&ThreadMutationRequest {
        thread_ids: vec![thread.clone()], action: action.into(), target_folder_id: None, snooze_until: None,
    }, Some(spam)).unwrap();

    assert_eq!(count(), 1);
    assert!(change("spam", false).is_empty());
    assert!(listed(&db, &a, "drafts", None).is_empty());
    assert_eq!(count(), 0);
    assert_eq!(listed(&db, &a, "spam", None), [thread.clone()]);
    assert!(db.discard_drafts(std::slice::from_ref(&thread), None).unwrap().trashed_threads.is_empty());
    assert!(change("notSpam", true).is_empty());
    assert!(listed(&db, &a, "spam", None).is_empty());
    assert!(listed(&db, &a, "inbox", None).is_empty());
    assert_eq!(listed(&db, &a, "drafts", None), [thread.clone()]);
    assert_eq!(count(), 1);
    assert_eq!(db.edit_draft(&draft, false).unwrap().unwrap().subject, "report");
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
}

#[test]
fn spam_round_trip_preserves_folder_counts_and_secondary_views() {
    for role in ["inbox", "sent", "archive", "trash", "label", "snoozed", "starred"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let folder = match role {
            "label" => db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap(),
            "snoozed" | "starred" => format!("{a}:inbox"),
            _ => format!("{a}:{role}"),
        };
        let mut mail = source(&a, &folder, 10, role);
        mail.in_inbox = matches!(role, "inbox" | "starred" | "snoozed");
        mail.is_sent = role == "sent";
        mail.is_trash = role == "trash";
        mail.is_starred = role == "starred";
        let thread = db.upsert_message(mail).unwrap();
        if role == "snoozed" { act(&db, &thread, "snooze"); }
        let original = || listed(&db, &a, role, (role == "label").then_some(&folder));
        let count = |id: &str| db.list_folders(Some(&a)).unwrap().into_iter()
            .find(|f| f.id == id).unwrap().total_count;
        let spam = format!("{a}:spam");
        assert_eq!(original(), [thread.clone()], "before {role}");
        assert_eq!(act(&db, &thread, "spam").len(), 1);
        assert!(original().is_empty(), "during {role}");
        assert_eq!(count(&folder), 0, "during {role}");
        assert_eq!(count(&spam), 1);
        assert_eq!(listed(&db, &a, "spam", None), [thread.clone()]);
        let ops = act(&db, &thread, "notSpam");
        assert_eq!(ops.len(), 1);
        let destination = (!matches!(role, "inbox" | "starred" | "snoozed")).then_some(folder.clone());
        assert_eq!(payload_of(&ops[0]).target_folder_id, destination, "target for {role}");
        assert_eq!(original(), [thread.clone()], "after {role}");
        assert_eq!(count(&spam), 0);
        assert!(act(&db, &thread, "notSpam").is_empty());
        if !matches!(role, "inbox" | "starred") {
            assert!(listed(&db, &a, "inbox", None).is_empty(), "unexpected inbox for {role}");
        }
    }
}

#[test]
fn not_spam_keeps_sent_replies_separate_and_cancels_a_pending_single_move() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let first = source(&a, &format!("{a}:inbox"), 10, "question");
    let sent = format!("{a}:sent");
    let mut reply = source(&a, &sent, 10, "answer");
    reply.in_reply_to = first.rfc_message_id.clone();
    reply.is_sent = true;
    reply.in_inbox = false;
    reply.date += 1;
    let thread = db.upsert_message(first.clone()).unwrap();
    assert_eq!(db.upsert_message(reply).unwrap(), thread);

    db.set_message_spam(&first.id, true).unwrap();
    assert_eq!(listed(&db, &a, "sent", None), [thread.clone()]);
    assert!(act(&db, &thread, "notSpam").is_empty());
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().summary.folder_id, sent);

    act(&db, &thread, "spam");
    assert!(listed(&db, &a, "sent", None).is_empty());
    let ops = act(&db, &thread, "notSpam");
    assert_eq!(ops.len(), 2);
    assert_eq!(payload_of(&ops[0]).target_folder_id, None);
    assert_eq!(payload_of(&ops[1]).target_folder_id, Some(sent));
    assert_eq!(listed(&db, &a, "sent", None), [thread.clone()]);
    assert_eq!(listed(&db, &a, "inbox", None), [thread]);
}

#[test]
fn spam_round_trip_through_trash_preserves_the_original_restore_destination() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let projects = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    let mut mail = source(&a, &projects, 10, "project");
    mail.in_inbox = false;
    let thread = db.upsert_message(mail).unwrap();
    act(&db, &thread, "trash");
    act(&db, &thread, "spam");
    act(&db, &thread, "notSpam");
    assert_eq!(listed(&db, &a, "trash", None), [thread.clone()]);
    act(&db, &thread, "restore");
    assert_eq!(listed(&db, &a, "label", Some(&projects)), [thread]);
    assert!(listed(&db, &a, "inbox", None).is_empty());
}

#[test]
fn sent_mail_returns_to_sent_even_after_an_imap_uid_change() {
    check_sent_spam_return(false);
}

#[test]
fn quick_reverse_resolves_the_row_selected_before_an_imap_uid_change() {
    check_sent_spam_return(true);
}

fn check_sent_spam_return(stale_selection: bool) {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let sent = format!("{a}:sent");
    let mut mail = source(&a, &sent, 10, "reply");
    mail.in_inbox = false;
    mail.is_sent = true;
    let before = db.upsert_message(mail).unwrap();
    for op in act(&db, &before, "spam") {
        db.complete_pending_op(&op.op_id).unwrap();
    }
    db.finish_imap_folder(&sent, 10, 8, &[7], &[], &[]).unwrap();
    let spam = format!("{a}:spam");
    // Let the temporary source expire before the server finally lists the new UID.
    db.finish_folder_moves(&spam).unwrap();
    db.finish_folder_moves(&spam).unwrap();
    let mut moved = source(&a, &spam, 10, "reply");
    moved.id = format!("{spam}:10:31");
    moved.provider_msg_id = Some(moved.id.clone());
    moved.remote_uid = Some(31);
    moved.is_spam = true;
    moved.in_inbox = false;
    let after = db.upsert_message(moved).unwrap();
    assert_ne!(before, after);
    let ops = act(&db, if stale_selection { &before } else { &after }, "notSpam");
    assert_eq!(ops.len(), 1);
    assert_eq!(payload_of(&ops[0]).target_folder_id, Some(sent));
    assert_eq!(payload_of(&ops[0]).remote_uids, [(db.remote_folder(&a, &spam).unwrap().unwrap(), 31)]);
    assert_eq!(listed(&db, &a, "sent", None), [after]);
    assert!(listed(&db, &a, "inbox", None).is_empty());
}

#[test]
fn clearing_spam_separates_server_drafts_from_received_mail() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "question");
    let drafts = format!("{a}:drafts");
    let mut reply = source(&a, &drafts, 10, "answer");
    reply.in_reply_to = "<question-7@example.invalid>".into();
    reply.is_draft = true;
    assert_eq!(db.upsert_message(reply).unwrap(), thread);
    act(&db, &thread, "spam");
    assert!(listed(&db, &a, "drafts", None).is_empty());
    let ops = act(&db, &thread, "notSpam");
    assert_eq!(ops.len(), 2);
    let received = payload_of(&ops[0]);
    let draft = payload_of(&ops[1]);
    assert_eq!(received.target_folder_id, None);
    assert_eq!(received.remote_uids, [("INBOX".into(), 7)]);
    assert_eq!(draft.target_folder_id.as_deref(), Some(drafts.as_str()));
    assert_eq!(draft.remote_uids, [(db.remote_folder(&a, &drafts).unwrap().unwrap(), 7)]);
    assert_eq!(listed(&db, &a, "inbox", None), [thread.clone()]);
    assert_eq!(listed(&db, &a, "drafts", None), [thread]);
}

#[test]
fn trashing_inbox_mail_keeps_its_reply_editable_and_undo_reunites_it() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "question");
    let draft = reply_draft(&db, &a, &thread, "<question-7@example.invalid>");
    let token = db.move_with_undo(&ThreadMutationRequest {
        thread_ids: vec![thread.clone()], action: "trash".into(), target_folder_id: None, snooze_until: None,
    }, false).unwrap();
    assert!(listed(&db, &a, "inbox", None).is_empty());
    assert_eq!(listed(&db, &a, "trash", None), [thread.clone()]);
    assert_eq!(db.trash_items(std::slice::from_ref(&thread), None).unwrap().len(), 1);
    let mut edited = db.edit_draft(&draft, false).unwrap().unwrap();
    edited.subject = "new reply".into();
    assert_eq!(persist_draft(&db, edited, None).unwrap(), draft);
    let drafts = listed(&db, &a, "drafts", None);
    assert_eq!(drafts.len(), 1);
    assert_ne!(drafts[0], thread);
    assert_eq!(db.get_thread_detail(&drafts[0]).unwrap().unwrap().messages[0].id, draft);
    assert_eq!(listed(&db, &a, "trash", None), [thread.clone()]);
    assert!(db.undo_moves(&[token]).unwrap().is_some());
    assert!(listed(&db, &a, "trash", None).is_empty());
    assert_eq!(listed(&db, &a, "drafts", None), [thread.clone()]);
    assert_eq!(listed(&db, &a, "inbox", None), [thread.clone()]);
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 2);
    assert_eq!(db.edit_draft(&draft, false).unwrap().unwrap().subject, "new reply");
    let ops = act(&db, &thread, "trash");
    assert_eq!(payload_of(&ops[0]).remote_uids, [("INBOX".into(), 7)]);
    act(&db, &thread, "restore");
    assert_eq!(listed(&db, &a, "drafts", None), [thread.clone()]);
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 2);
}

#[test]
fn reopening_repairs_legacy_inbox_drafts_and_preserves_received_mail() {
    let dir = scratch();
    let path = dir.join("drafts.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let mut standalone = req(&a);
    standalone.draft_id = Some("draft:standalone".into());
    let draft = persist_draft(&db, standalone, None).unwrap();
    let thread = inbox_message(&db, &a, 7, "question");
    reply_draft(&db, &a, &thread, "<question-7@example.invalid>");
    drop(db);
    rusqlite::Connection::open(&path).unwrap().execute_batch(
        "DELETE FROM kv_settings WHERE key='draft_inbox_repaired_v1';
         UPDATE messages SET in_inbox=1 WHERE is_draft=1;
         UPDATE threads SET in_inbox=1 WHERE is_draft=1;",
    ).unwrap();
    let db = Database::open(&path).unwrap();
    assert_eq!(listed(&db, &a, "inbox", None), [thread]);
    assert_eq!(listed(&db, &a, "drafts", None).len(), 2);
    assert!(db.edit_draft(&draft, false).unwrap().is_some());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_conversation_of_only_drafts_goes_to_the_trash_and_comes_back() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let draft = persist_draft(&db, req(&a), None).unwrap();
    let thread = db.get_message_for_security(&draft).unwrap().unwrap().thread_id;

    let done = db.discard_drafts(std::slice::from_ref(&thread), None).unwrap();
    assert_eq!(done.trashed_threads, [thread.clone()]);
    assert!(done.requests.is_empty() && done.trashed_messages.is_empty());
    assert!(listed(&db, &a, "trash", None).contains(&thread));
    assert!(!listed(&db, &a, "drafts", None).contains(&thread));
    // A draft that exists on no server is not named to it.
    for op in &done.ops {
        assert!(payload_of(op).provider_msg_ids.is_empty(), "{}", op.payload_json);
    }

    act(&db, &thread, "restore");
    assert!(listed(&db, &a, "drafts", None).contains(&thread));
    assert!(!listed(&db, &a, "trash", None).contains(&thread));
    assert_eq!(db.edit_draft(&draft, false).unwrap().unwrap().subject, "report");
}

#[test]
fn a_draft_kept_on_the_server_moves_to_its_trash_alone() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "question");
    let drafts = format!("{a}:drafts");
    let mut draft = source(&a, &drafts, 10, "answer");
    draft.id = format!("{drafts}:10:3");
    draft.provider_msg_id = Some(draft.id.clone());
    draft.remote_uid = Some(3);
    draft.in_reply_to = "<question-7@example.invalid>".into();
    draft.references_header = "<question-7@example.invalid>".into();
    draft.is_draft = true;
    draft.is_unread = false;
    draft.in_inbox = false;
    let draft_id = draft.id.clone();
    assert_eq!(db.upsert_message(draft).unwrap(), thread, "the server's draft is part of the conversation");

    let done = db.discard_drafts(std::slice::from_ref(&thread), None).unwrap();
    assert_eq!(done.trashed_messages, [draft_id.clone()]);
    assert!(done.requests.is_empty() && done.trashed_threads.is_empty());
    assert_eq!(done.ops.len(), 1);
    let sent = payload_of(&done.ops[0]);
    assert_eq!(sent.action, "trash");
    assert_eq!(sent.message_id.as_deref(), Some(draft_id.as_str()));
    assert_eq!(sent.remote_uids, [(db.remote_folder(&a, &drafts).unwrap().unwrap(), 3)], "only the draft is moved on the server");
    let detail = db.get_thread_detail(&thread).unwrap().unwrap();
    assert_eq!(detail.messages.len(), 1, "the discarded draft is no longer shown in the conversation");
    assert!(detail.summary.in_inbox && !detail.summary.is_trash && !detail.summary.is_draft);
    assert!(!listed(&db, &a, "drafts", None).contains(&thread));

    // Undo puts that one message back into Drafts.
    let ops = db.restore_messages(std::slice::from_ref(&draft_id)).unwrap();
    assert_eq!(ops.len(), 1);
    let sent = payload_of(&ops[0]);
    assert_eq!((sent.action.as_str(), sent.target_folder_id.as_deref()), ("restore", Some(drafts.as_str())));
    assert_eq!(sent.rfc_message_ids, ["<answer@example.invalid>"]);
    let detail = db.get_thread_detail(&thread).unwrap().unwrap();
    assert_eq!(detail.messages.len(), 2);
    assert!(detail.summary.is_draft && detail.summary.in_inbox);
}

#[test]
fn quick_reverse_cancels_held_moves_even_after_an_automatic_read() {
    for (forward, back) in [("archive", "unarchive"), ("trash", "restore"), ("move", "unarchive")] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
        let thread = inbox_message(&db, &a, 7, "quick");
        let folder = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
        db.move_with_undo(&ThreadMutationRequest {
            thread_ids: vec![thread.clone()], action: forward.into(), snooze_until: None,
            target_folder_id: (forward == "move").then_some(folder),
        }, false).unwrap();
        mutate_inbox_thread(&db, &thread, "read");
        let ops = mutate_inbox_thread(&db, &thread, back);
        assert_eq!(listed(&db, &a, "inbox", None), [thread.clone()]);
        assert!(!db.get_thread_detail(&thread).unwrap().unwrap().summary.is_unread);
        assert!(ops.is_empty(), "{forward} and {back} should cancel");
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 1);
        assert_eq!(payload_of(&db.list_due_pending_ops(&a).unwrap()[0]).action, "read");
    }
}

#[test]
fn quick_reverse_spam_keeps_the_original_uid_in_each_mailbox() {
    for role in ["inbox", "sent", "drafts", "trash", "archive", "label"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let folder = if role == "label" {
            db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap()
        } else { format!("{a}:{role}") };
        let mut mail = source(&a, &folder, 10, role);
        mail.in_inbox = role == "inbox";
        mail.is_draft = role == "drafts";
        mail.is_sent = role == "sent";
        mail.is_trash = role == "trash";
        let thread = db.upsert_message(mail).unwrap();
        let request = |action: &str| ThreadMutationRequest {
            thread_ids: vec![thread.clone()], action: action.into(), target_folder_id: None, snooze_until: None,
        };
        db.move_with_undo(&request("spam"), false).unwrap();
        assert_eq!(db.sync_pending_count(&a).unwrap(), 0);
        assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
        assert_eq!(listed(&db, &a, "spam", None), [thread.clone()]);
        assert!(db.mutate_thread_scope(&request("notSpam"), Some(true)).unwrap().is_empty());
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0, "{role}");
        assert_eq!(listed(&db, &a, role, (role == "label").then_some(&folder)), [thread]);
        assert!(listed(&db, &a, "spam", None).is_empty());
    }
}

#[test]
fn quick_reverse_single_message_cancels_its_held_spam_move() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let mail = source(&a, &format!("{a}:inbox"), 10, "single");
    let id = mail.id.clone();
    let thread = db.upsert_message(mail).unwrap();
    db.set_message_spam(&id, true).unwrap();
    assert!(db.set_message_spam(&id, false).unwrap().is_none());
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
    assert_eq!(listed(&db, &a, "inbox", None), [thread]);
}

#[test]
fn consecutive_folder_moves_stay_visible_between_source_and_destination_pulls() {
    for batch in [false, true] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let inbox = format!("{a}:inbox");
        let target = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
        let first = inbox_message(&db, &a, 7, "first");
        let second = inbox_message(&db, &a, 8, "second");
        inbox_message(&db, &a, 9, "deleted elsewhere");
        let file = |ids: Vec<String>| db.move_with_undo(&ThreadMutationRequest {
            thread_ids: ids, action: "move".into(), target_folder_id: Some(target.clone()), snooze_until: None,
        }, false).unwrap();
        let tokens = if batch {
            vec![file(vec![first.clone(), second.clone()])]
        } else {
            vec![file(vec![first.clone()]), file(vec![second.clone()])]
        };
        let check = |stage: &str| {
            let visible = listed(&db, &a, "label", Some(&target));
            assert_eq!(visible.len(), 2, "{stage}, batch={batch}: {visible:?}");
            assert!(visible.contains(&first) && visible.contains(&second), "{stage}: selection changed");
        };
        check("local move");
        let mut old_uid = 7;
        for token in tokens {
            let mut vanished = vec![9];
            let mut arriving = Vec::new();
            for op in db.finish_move(&token) {
                db.complete_pending_op(&op.op_id).unwrap();
                vanished.push(old_uid);
                let name = if old_uid == 7 { "first" } else { "second" };
                let uid = i64::from(old_uid) + 30;
                let mut moved = source(&a, &target, 20, name);
                moved.rfc_message_id = format!("<{name}-{old_uid}@example.invalid>");
                moved.id = format!("{target}:imap:20:{uid}");
                moved.remote_uid = Some(uid);
                moved.provider_msg_id = Some(moved.id.clone());
                moved.in_inbox = false;
                arriving.push(moved);
                old_uid += 1;
            }
            db.finish_imap_folder(&inbox, 10, 10, &vanished, &[], &[]).unwrap();
            check("after INBOX, before Projects");
            assert!(listed(&db, &a, "inbox", None).is_empty());
            for mail in arriving {
                let id = db.upsert_message(mail).unwrap();
                check("downloading Projects");
                assert_eq!(db.get_thread_detail(&id).unwrap().unwrap().messages.len(), 1);
            }
            db.finish_imap_folder(&target, 20, i64::from(old_uid) + 30, &[], &[], &[]).unwrap();
            check("after Projects");
        }
        assert_eq!(db.imap_message_count(&inbox, 10).unwrap(), 0);
        assert_eq!(db.imap_message_count(&target, 20).unwrap(), 2);
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
    }
}

#[test]
fn consecutive_folder_moves_keep_the_target_when_flags_arrive_after_move_confirmation() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let target = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    let thread = inbox_message(&db, &a, 7, "flag");
    let op = db.mutate_threads(&ThreadMutationRequest {
        thread_ids: vec![thread.clone()], action: "move".into(), target_folder_id: Some(target.clone()), snooze_until: None,
    }).unwrap().pop().unwrap();
    db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_OUTCOME_UNKNOWN).unwrap();
    db.finish_imap_folder(&inbox, 10, 8, &[], &[(7, (true, true, false, false))], &[]).unwrap();
    assert_eq!(listed(&db, &a, "label", Some(&target)), [thread.clone()]);
    db.complete_pending_op(&op.op_id).unwrap();
    db.finish_imap_folder(&inbox, 10, 8, &[], &[(7, (false, true, false, false))], &[]).unwrap();
    inbox_message(&db, &a, 7, "flag");
    assert_eq!(listed(&db, &a, "label", Some(&target)), [thread]);
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
}

#[test]
fn consecutive_folder_moves_survive_a_stale_listing_but_reconcile_a_real_deletion() {
    let dir = scratch();
    let path = dir.join("folder-moves.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let target = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    let first = inbox_message(&db, &a, 7, "late");
    let second = inbox_message(&db, &a, 8, "gone");
    let other = own_account(&db, "other", ProviderKind::CustomImap, AuthMethod::Password);
    let untouched = inbox_message(&db, &other.id, 7, "late");
    drop(db);
    // Reopen a populated database from before the handoff table existed.
    rusqlite::Connection::open(&path).unwrap().execute("DROP TABLE imap_folder_moves", []).unwrap();
    let db = Database::open(&path).unwrap();
    let ops = db.mutate_threads(&ThreadMutationRequest {
        thread_ids: vec![first.clone(), second.clone()], action: "move".into(),
        target_folder_id: Some(target.clone()), snooze_until: None,
    }).unwrap();
    for op in ops {
        db.complete_pending_op(&op.op_id).unwrap();
    }
    assert!(db.pending_imap_folders(&a).unwrap().contains("Projects"));
    db.finish_imap_folder(&inbox, 10, 9, &[7, 8], &[], &[]).unwrap();
    drop(db);
    // A previous version can have outstanding moves but no receipt columns.
    rusqlite::Connection::open(&path).unwrap().execute_batch(
        "ALTER TABLE imap_folder_moves DROP COLUMN target_epoch;
         ALTER TABLE imap_folder_moves DROP COLUMN min_uid;
         ALTER TABLE imap_folder_moves DROP COLUMN target_uid;
         ALTER TABLE imap_folder_moves DROP COLUMN ambiguous;"
    ).unwrap();
    let db = Database::open(&path).unwrap();
    assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
    assert!(db.pending_imap_folders(&other.id).unwrap().is_empty());
    db.finish_folder_moves(&target).unwrap();
    assert_eq!(listed(&db, &a, "label", Some(&target)).len(), 2);
    let mut late = source(&a, &target, 20, "late");
    late.in_inbox = false;
    late.rfc_message_id = "<late-7@example.invalid>".into();
    assert_eq!(db.upsert_message(late).unwrap(), first);
    db.finish_folder_moves(&target).unwrap();
    assert_eq!(listed(&db, &a, "label", Some(&target)), [first]);
    assert!(db.get_thread_detail(&second).unwrap().is_none());
    assert!(db.pending_imap_folders(&a).unwrap().is_empty());
    assert_eq!(listed(&db, &other.id, "inbox", None), [untouched]);
}

#[test]
fn consecutive_folder_moves_match_uid_based_fallback_ids_when_projects_arrives_first() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let target = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    let mail = |folder: &str, epoch| {
        let mut mail = source(&a, folder, epoch, "no-id");
        mail.in_inbox = folder == inbox;
        mail.rfc_message_id = format!("<{}@waftmail.local>", mail.id);
        mail
    };
    let original = db.upsert_message(mail(&inbox, 10)).unwrap();
    let op = db.mutate_threads(&ThreadMutationRequest {
        thread_ids: vec![original.clone()], action: "move".into(), target_folder_id: Some(target.clone()), snooze_until: None,
    }).unwrap().pop().unwrap();
    db.complete_pending_op(&op.op_id).unwrap();
    assert_eq!(db.upsert_message(mail(&target, 20)).unwrap(), original);
    db.finish_imap_folder(&inbox, 10, 8, &[7], &[], &[]).unwrap();
    assert_eq!(listed(&db, &a, "label", Some(&target)), [original]);
    assert!(db.pending_imap_folders(&a).unwrap().is_empty());
}

#[test]
fn quick_reverse_between_custom_folders_can_itself_be_undone() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = |name: &str| db.upsert_catalog_folder(&a, name, name, "label", None, 20, None, None).unwrap();
    let (first, second) = (folder("Work"), folder("Projects"));
    let mut mail = source(&a, &first, 10, "filed");
    mail.in_inbox = false;
    let thread = db.upsert_message(mail).unwrap();
    let file = |target: &str| db.move_with_undo(&ThreadMutationRequest {
        thread_ids: vec![thread.clone()], action: "move".into(), target_folder_id: Some(target.into()), snooze_until: None,
    }, false).unwrap();
    file(&second);
    let back = file(&first);
    assert_eq!(listed(&db, &a, "label", Some(&first)), [thread.clone()]);
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
    let accounts = db.undo_moves(&[back]).unwrap().unwrap();
    assert_eq!(accounts.get(&a), Some(&true));
    assert_eq!(listed(&db, &a, "label", Some(&second)), [thread]);
    let due = db.list_due_pending_ops(&a).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(payload_of(&due[0]).target_folder_id, Some(second));
}

#[test]
fn quick_reverse_keeps_the_folder_during_intervening_flags() {
    for origin in ["inbox", "spam", "trash", "archive"] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let mut mail = source(&a, &format!("{a}:{origin}"), 10, origin);
        mail.is_spam = origin == "spam";
        mail.is_trash = origin == "trash";
        mail.in_inbox = origin == "inbox";
        let thread = db.upsert_message(mail).unwrap();
        let folder = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
        let token = db.move_with_undo(&ThreadMutationRequest {
            thread_ids: vec![thread.clone()], action: "move".into(), target_folder_id: Some(folder.clone()), snooze_until: None,
        }, origin == "spam").unwrap();
        mutate_inbox_thread(&db, &thread, "star");
        assert_eq!(listed(&db, &a, "label", Some(&folder)), [thread.clone()], "from {origin}");
        assert!(listed(&db, &a, origin, None).is_empty());
        assert!(db.undo_moves(&[token]).unwrap().is_some());
        assert_eq!(listed(&db, &a, origin, None), [thread]);
    }
}

#[test]
fn quick_reverse_upgrades_existing_spam_notes_without_losing_sent_mail() {
    let dir = scratch();
    let path = dir.join("spam-upgrade.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let mut mail = source(&a, &format!("{a}:sent"), 10, "saved");
    mail.in_inbox = false;
    mail.is_sent = true;
    let thread = db.upsert_message(mail).unwrap();
    act(&db, &thread, "spam");
    drop(db);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("DROP INDEX idx_spam_origins_thread; ALTER TABLE spam_origins DROP COLUMN thread_id;").unwrap();
    drop(raw);
    let db = Database::open(&path).unwrap();
    let ops = act(&db, &thread, "notSpam");
    assert_eq!(payload_of(&ops[0]).target_folder_id, Some(format!("{a}:sent")));
    assert_eq!(listed(&db, &a, "sent", None), [thread]);
}

#[test]
fn quick_reverse_survives_refresh_and_repeated_spam_actions() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let mail = source(&a, &format!("{a}:inbox"), 10, "refresh");
    let thread = db.upsert_message(mail.clone()).unwrap();
    let other = inbox_message(&db, &a, 8, "other");
    for _ in 0..3 {
        db.move_with_undo(&ThreadMutationRequest {
            thread_ids: vec![thread.clone(), other.clone()], action: "spam".into(),
            target_folder_id: None, snooze_until: None,
        }, false).unwrap();
        db.upsert_message(mail.clone()).unwrap();
        assert_eq!(listed(&db, &a, "spam", None).len(), 2);
        assert!(act(&db, &thread, "notSpam").is_empty());
        assert_eq!(listed(&db, &a, "spam", None), [other.clone()]);
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 1);
        assert!(act(&db, &other, "notSpam").is_empty());
        assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
    }
}

#[test]
fn quick_reverse_preserves_a_returning_message_during_an_older_imap_pull() {
    for (forward, back) in [("spam", "notSpam"), ("archive", "unarchive"), ("trash", "restore")] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let inbox = format!("{a}:inbox");
        let thread = inbox_message(&db, &a, 7, "roundtrip");
        inbox_message(&db, &a, 8, "removed");
        for op in act(&db, &thread, forward) { db.complete_pending_op(&op.op_id).unwrap(); }
        let inverse = act(&db, &thread, back);
        // EXAMINE was taken between the two writes. UID 8 really was deleted elsewhere.
        db.finish_imap_folder(&inbox, 10, 9, &[7, 8], &[], &[]).unwrap();
        assert_eq!(listed(&db, &a, "inbox", None), [thread.clone()], "during {back}");
        for op in inverse { db.complete_pending_op(&op.op_id).unwrap(); }
        let mut returned = source(&a, &inbox, 10, "roundtrip");
        returned.rfc_message_id = "<roundtrip-7@example.invalid>".into();
        returned.id = format!("{a}:inbox:10:31");
        returned.provider_msg_id = Some(returned.id.clone());
        returned.remote_uid = Some(31);
        db.upsert_message(returned).unwrap();
        db.finish_imap_folder(&inbox, 10, 32, &[7], &[], &[]).unwrap();
        assert_eq!(listed(&db, &a, "inbox", None).len(), 1);
        assert_eq!(db.imap_message_count(&inbox, 10).unwrap(), 1);
    }
}

#[tokio::test]
async fn quick_reverse_queued_during_a_move_is_written_before_the_pull() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "inverse", ProviderKind::CustomImap, AuthMethod::Password);
    let thread = inbox_message(&db, &account.id, 7, "question");
    act(&db, &thread, "spam");
    let (stream, server) = restore_server();
    let mut session = Some(archive_session(stream).await);
    let mut returned = false;
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {
        if !returned {
            returned = true;
            act(&db, &thread, "notSpam");
        }
    }).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    assert_eq!(db.count_pending_ops(Some(&account.id)).unwrap(), 0, "{commands:?}");
    position(&commands, "UID MOVE 31 \"INBOX\"");
}

fn location_request(thread: &str, action: &str, to: Option<&str>) -> ThreadMutationRequest {
    ThreadMutationRequest {
        thread_ids: vec![thread.to_owned()],
        action: action.to_owned(),
        target_folder_id: to.map(str::to_owned),
        snooze_until: None,
    }
}

#[test]
fn handoff_mixed_unarchive() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let work = db.upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None).unwrap();
    let t = inbox_message(&db, &a, 7, "parent");
    let filed = db.mutate_threads(&location_request(&t, "move", Some(&work))).unwrap().remove(0);
    db.complete_pending_op(&filed.op_id).unwrap();
    let mut reply = source(&a, &format!("{a}:inbox"), 10, "reply");
    reply.remote_uid = Some(8);
    reply.id = format!("{a}:inbox:10:8");
    reply.provider_msg_id = Some(reply.id.clone());
    reply.in_reply_to = "<parent-7@example.invalid>".into();
    assert_eq!(db.upsert_message(reply).unwrap(), t);
    let archived = act(&db, &t, "archive").remove(0);
    assert_eq!(payload_of(&archived).remote_uids.len(), 2);
    db.complete_pending_op(&archived.op_id).unwrap();
    let (ops, report) = db.mutate_with_report(&location_request(&t, "unarchive", None), Some(false), None).unwrap();
    let mut requeued = Vec::new();
    for op in &ops {
        let payload = payload_of(op);
        for (_, uid) in payload.remote_uids {
            requeued.push((uid, payload.target_folder_id.clone()));
        }
    }
    requeued.sort();
    assert_eq!(requeued, [(7, Some(work)), (8, Some(format!("{a}:inbox")))], "{report:?}");
}
#[test]
fn handoff_review_superseded() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let t = inbox_message(&db, &a, 7, "test");
    let archive = act(&db, &t, "archive").remove(0);
    db.mark_op_for_review(&archive.op_id, crate::mail::imap::MOVE_TARGET_UNCLEAR).unwrap();
    let trash = act(&db, &t, "trash").remove(0);
    assert_eq!(db.list_due_pending_ops(&a).unwrap().len(), 1);
    db.complete_pending_op(&trash.op_id).unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[]).unwrap();
    let mut m = source(&a, &format!("{a}:trash"), 10, "test-7");
    m.is_trash = true;
    m.in_inbox = false;
    db.upsert_message(m).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "TRASH", "Archive"], &["inbox", "trash", "archive"]).unwrap();
    assert_eq!(db.sync_review_items().unwrap().len(), 0);
}
fn check_dismiss_action(action: &str, reason: &str) {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let t = inbox_message(&db, &a, 7, "test");
    let op = act(&db, &t, action).remove(0);
    db.mark_op_for_review(&op.op_id, reason).unwrap();
    let pull =
        || db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[], &[(7, (true, false, false, false))], &[]).unwrap();
    pull();
    db.dismiss_review_op(&op.op_id).unwrap();
    pull();
    let s = db.get_thread_detail(&t).unwrap().unwrap().summary;
    assert_eq!(
        listed(&db, &a, "inbox", None),
        [t],
        "archive {} spam {} trash {}",
        s.is_archived,
        s.is_spam,
        s.is_trash
    );
}
#[test]
fn handoff_dismissal_reconciles_physical_membership() {
    use crate::mail::imap;
    for action in ["archive", "trash", "spam"] {
        for reason in [imap::MOVE_TARGET_UNCLEAR, imap::MOVE_UNSUPPORTED, imap::MOVE_OUTCOME_UNKNOWN] {
            check_dismiss_action(action, reason);
        }
    }
}
#[test]
fn handoff_unique_batch_preserves_followups_and_ignores_preexisting_copy() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let archive = db.upsert_catalog_folder(&a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
    db.set_folder_sync_info(&a, "Archive", 20, 30).unwrap();
    let thread = inbox_message(&db, &a, 7, "follow");
    let op = act(&db, &thread, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    act(&db, &thread, "star");
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[]).unwrap();
    for uid in [12, 31] {
        let mut mail = source(&a, &archive, 20, "follow-7");
        mail.id = format!("{archive}:imap:20:{uid}");
        mail.provider_msg_id = Some(mail.id.clone());
        mail.remote_uid = Some(uid);
        mail.in_inbox = false;
        db.upsert_received_messages_batch(vec![(mail, None)]).unwrap();
        assert_eq!(payload_of(&db.list_due_pending_ops(&a).unwrap()[0]).remote_uids, [("INBOX".into(), 7)]);
    }
    db.finish_imap_folder(&archive, 20, 32, &[], &[], &[]).unwrap();
    db.finish_folder_moves(&archive).unwrap();
    let payload = payload_of(&db.list_due_pending_ops(&a).unwrap()[0]);
    assert_eq!(payload.remote_uids, [("Archive".into(), 31)]);
    assert_eq!(payload.uid_validities["Archive"], 20);
    assert_eq!(db.imap_message_count(&format!("{a}:inbox"), 10).unwrap(), 0);
    assert_eq!(listed(&db, &a, "starred", None), [thread]);
}

#[test]
fn handoff_duplicate_message_ids_in_separate_fetches() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = db.upsert_catalog_folder(&a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
    db.set_folder_sync_info(&a, "Archive", 10, 30).unwrap();
    let t = inbox_message(&db, &a, 7, "test");
    let op = act(&db, &t, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    act(&db, &t, "star");
    for uid in [31, 32] {
        let mut m = source(&a, &folder, 10, "test-7");
        m.id = format!("{folder}:imap:10:{uid}");
        m.remote_uid = Some(uid);
        m.provider_msg_id = Some(m.id.clone());
        m.in_inbox = false;
        db.upsert_received_messages_batch(vec![(m, None)]).unwrap();
    }
    db.finish_imap_folder(&folder, 10, 33, &[], &[], &[]).unwrap();
    db.finish_folder_moves(&folder).unwrap();
    let payload = payload_of(&db.list_due_pending_ops(&a).unwrap()[0]);
    assert_eq!(payload.remote_uids, [("INBOX".to_string(), 7)]);
}

#[tokio::test]
async fn handoff_duplicate_batch() {
    check_duplicate_batch(false).await;
    check_duplicate_batch(true).await;
}

async fn check_duplicate_batch(synthetic: bool) {
    let mut results = Vec::new();
    for order in [[31, 32], [32, 31]] {
        let db = Database::open_in_memory().unwrap();
        let acct = own_account(&db, "dupe", ProviderKind::CustomImap, AuthMethod::Password);
        let a = &acct.id;
        let mut mail = source(a, &format!("{a}:inbox"), 10, "test-7");
        if synthetic {
            mail.rfc_message_id = format!("<{}@waftmail.local>", mail.id);
        }
        let t = db.upsert_message(mail).unwrap();
        act(&db, &t, "archive");
        let (stream, server) = restore_server_with_receipts(&[], &[], Some(30));
        let mut session = Some(archive_session(stream).await);
        crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await.unwrap();
        drop(session);
        let log = server.await.unwrap();
        assert!(log.iter().any(|s| s.starts_with("UID MOVE 7 ")), "{log:?}");
        let folder = db.upsert_catalog_folder(a, "Archive", "Archive", "archive", None, 6, None, None).unwrap();
        act(&db, &t, "star");
        let mut batch = Vec::new();
        for uid in order {
            let mut m = source(a, &folder, 10, "test-7");
            m.id = format!("{folder}:imap:10:{uid}");
            m.remote_uid = Some(uid);
            m.provider_msg_id = Some(format!("{folder}:10:{uid}"));
            m.in_inbox = false;
            if synthetic {
                m.rfc_message_id = format!("<{}@waftmail.local>", m.id);
            }
            batch.push((m, None));
        }
        db.upsert_received_messages_batch(batch).unwrap();
        db.finish_imap_folder(&folder, 10, 33, &[], &[], &[]).unwrap();
        db.finish_folder_moves(&folder).unwrap();
        let (stream, server) = restore_server_finding(&["31 32"]);
        let mut session = Some(archive_session(stream).await);
        let _ = crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        results.push(server.await.unwrap().into_iter().filter(|s| s.starts_with("UID STORE ")).collect::<Vec<_>>());
    }
    assert!(results.iter().all(Vec::is_empty), "{results:?}");
}
#[tokio::test]
async fn handoff_older_trash_on_failed_delete() {
    let db = Database::open_in_memory().unwrap();
    let acct = own_account(&db, "restore", ProviderKind::CustomImap, AuthMethod::Password);
    let a = &acct.id;
    let t = inbox_message(&db, a, 7, "test");
    db.upsert_catalog_folder(a, "Deleted Messages", "Deleted Messages", "trash", None, 6, None, None).unwrap();
    db.set_folder_sync_info(a, "Deleted Messages", 10, 30).unwrap();
    let op = act(&db, &t, "trash").remove(0);
    db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_TARGET_UNCLEAR).unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[], &[(7, (true, false, false, false))], &[]).unwrap();
    act(&db, &t, "restore");
    let (stream, server) = restore_server_finding(&["12"]);
    let mut session = Some(archive_session(stream).await);
    let _ = crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await;
    drop(session);
    let log = server.await.unwrap();
    assert!(!log.iter().any(|s| s.starts_with("UID MOVE 12 ")), "{log:?}");
}
#[test]
fn handoff_confirmed_pull_and_star() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = db.upsert_catalog_folder(&a, "Archive", "Archive", "archive", None, 6, None, None).unwrap();
    db.set_folder_sync_info(&a, "Archive", 10, 30).unwrap();
    let t = inbox_message(&db, &a, 7, "test");
    let op = act(&db, &t, "archive").remove(0);
    db.mark_op_for_review(&op.op_id, crate::mail::imap::CHANGED_FOLDER).unwrap();
    act(&db, &t, "star");
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[]).unwrap();
    let mut m = source(&a, &folder, 10, "test-7");
    m.id = format!("{folder}:imap:10:31");
    m.remote_uid = Some(31);
    m.provider_msg_id = Some(format!("{folder}:10:31"));
    m.in_inbox = false;
    db.upsert_message(m).unwrap();
    db.finish_imap_folder(&folder, 10, 32, &[], &[], &[]).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "Archive"], &["inbox", "archive"]).unwrap();
    assert_eq!(db.sync_review_items().unwrap().len(), 0);
    let ops = db.list_due_pending_ops(&a).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(payload_of(&ops[0]).remote_uids, [("Archive".to_owned(), 31)]);
}

#[test]
fn handoff_dismiss_reverse_moves() {
    for (role, action) in [("spam", "notSpam"), ("trash", "restore"), ("archive", "unarchive")] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let folder = format!("{a}:{role}");
        let mut m = source(&a, &folder, 10, "test");
        m.in_inbox = false;
        m.is_trash = role == "trash";
        m.is_spam = role == "spam";
        let t = db.upsert_message(m).unwrap();
        let pull = || {
            db.finish_imap_folder(&folder, 10, 8, &[], &[(7, (true, false, false, false))], &[])
                .unwrap()
        };
        pull();
        assert_eq!(listed(&db, &a, role, None), [t.clone()]);
        let op = act(&db, &t, action).remove(0);
        db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_UNSUPPORTED)
            .unwrap();
        db.dismiss_review_op(&op.op_id).unwrap();
        pull();
        assert_eq!(
            listed(&db, &a, role, None),
            [t],
            "inbox={:?}",
            listed(&db, &a, "inbox", None)
        );
    }
}

#[test]
fn handoff_dismiss_moves() {
    for sent in [true, false] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
        let work = db
            .upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None)
            .unwrap();
        let t = inbox_message(&db, &a, 7, "test");
        let target = if sent { format!("{a}:sent") } else { work.clone() };
        let op = db
            .mutate_threads(&location_request(&t, "move", Some(&target)))
            .unwrap()
            .remove(0);
        db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_UNSUPPORTED)
            .unwrap();
        db.dismiss_review_op(&op.op_id).unwrap();
        db.finish_imap_folder(
            &format!("{a}:inbox"),
            10,
            8,
            &[],
            &[(7, (true, false, false, false))],
            &[],
        )
        .unwrap();
        assert!(listed(&db, &a, "sent", None).is_empty());
        assert_eq!(
            listed(&db, &a, "inbox", None),
            [t],
            "work={:?} archive={:?}",
            listed(&db, &a, "label", Some(&work)),
            listed(&db, &a, "archive", None)
        );
    }
}

#[test]
fn handoff_trash_review_late() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let t = inbox_message(&db, &a, 7, "parent");
    let op = act(&db, &t, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    let trash = act(&db, &t, "trash").remove(0);
    db.mark_op_for_review(&trash.op_id, crate::mail::imap::MOVED_UID_MISSING)
        .unwrap();
    act(&db, &t, "star");
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 9, &[7], &[], &[])
        .unwrap();
    let mut parent = source(&a, &format!("{a}:archive"), 10, "parent-7");
    parent.in_inbox = false;
    parent.remote_uid = Some(41);
    assert_eq!(db.upsert_message(parent).unwrap(), t);
    db.finish_imap_folder(&format!("{a}:archive"), 10, 42, &[], &[], &[])
        .unwrap();
    db.finish_folder_moves(&format!("{a}:archive")).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE", "TRASH"], &["inbox", "archive", "trash"])
        .unwrap();
    let reviews = db.sync_review_items().unwrap();
    assert!(reviews.is_empty());
    assert_eq!(db.list_due_pending_ops(&a).unwrap().len(), 2);
}

#[test]
fn handoff_multi_review() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let t = inbox_message(&db, &a, 7, "test");
    let mut reply = source(&a, &format!("{a}:inbox"), 10, "reply");
    reply.remote_uid = Some(8);
    reply.id = format!("{a}:inbox:10:8");
    reply.provider_msg_id = Some(reply.id.clone());
    reply.in_reply_to = "<test-7@example.invalid>".into();
    assert_eq!(db.upsert_message(reply).unwrap(), t);
    let op = act(&db, &t, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    let back = act(&db, &t, "unarchive").remove(0);
    assert_eq!(payload_of(&back).remote_uids.len(), 2);
    db.mark_op_for_review(&back.op_id, crate::mail::imap::ARCHIVED_NOT_FOUND)
        .unwrap();
    act(&db, &t, "star");
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 9, &[7, 8], &[], &[])
        .unwrap();
    let folder = format!("{a}:archive");
    for (uid, name) in [(41, "test-7"), (42, "reply")] {
        let mut m = source(&a, &folder, 10, name);
        if uid == 42 {
            m.in_reply_to = "<test-7@example.invalid>".into();
        }
        m.in_inbox = false;
        m.remote_uid = Some(uid);
        m.id = format!("{folder}:imap:10:{uid}");
        m.provider_msg_id = Some(format!("{folder}:10:{uid}"));
        db.upsert_received_messages_batch(vec![(m, None)]).unwrap();
        if uid == 41 {
            db.finish_imap_folder(&folder, 10, 42, &[], &[], &[]).unwrap();
            db.finish_folder_moves(&folder).unwrap();
            assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
            assert_eq!(db.sync_review_items().unwrap().len(), 1);
        }
    }
    db.finish_imap_folder(&folder, 10, 43, &[], &[], &[]).unwrap();
    db.finish_folder_moves(&folder).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE"], &["inbox", "archive"])
        .unwrap();
    let reviews = db.sync_review_items().unwrap();
    let due = db.list_due_pending_ops(&a).unwrap();

    assert!(reviews.is_empty());
    assert_eq!(due.len(), 2);
    for op in due {
        let mut uids = payload_of(&op).remote_uids;
        uids.sort();
        assert_eq!(uids, [("ARCHIVE".into(), 41), ("ARCHIVE".into(), 42)]);
    }
    act(&db, &t, "unarchive");
    let due = db.list_due_pending_ops(&a).unwrap();
    assert_eq!(due.len(), 2);
    assert_eq!(due[0].op_id, back.op_id);
}

#[test]
fn handoff_restore_repeatedly() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let work = db
        .upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None)
        .unwrap();
    let mut mail = source(&a, &work, 10, "parent");
    mail.in_inbox = false;
    let t = db.upsert_message(mail).unwrap();
    for action in ["moveToInbox", "trash", "restore", "trash", "restore"] {
        let op = act(&db, &t, action).remove(0);
        db.complete_pending_op(&op.op_id).unwrap();
    }
    assert_eq!(listed(&db, &a, "inbox", None), [t]);
}

#[test]
fn handoff_mixed_archive_fallback() {
    for missing in [true, false] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let work = db
            .upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None)
            .unwrap();
        let original = if missing { format!("{a}:archive") } else { work.clone() };
        let mut archived = source(&a, &original, 10, "archived");
        archived.in_inbox = false;
        archived.date = 1;
        let thread = db.upsert_message(archived.clone()).unwrap();
        let mut reply = source(&a, &format!("{a}:inbox"), 10, "reply");
        reply.date = 2;
        reply.in_reply_to = "<archived@example.invalid>".into();
        assert_eq!(db.upsert_message(reply.clone()).unwrap(), thread);
        let op = act(&db, &thread, "archive").remove(0);
        db.complete_pending_op(&op.op_id).unwrap();
        db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[])
            .unwrap();
        db.finish_imap_folder(&work, 10, 8, &[7], &[], &[]).unwrap();
        archived.folder_id = format!("{a}:archive");
        archived.id = format!("{a}:archive:10:41");
        archived.provider_msg_id = Some(archived.id.clone());
        archived.remote_uid = Some(41);
        let current = if missing {
            thread.clone()
        } else {
            db.upsert_message(archived).unwrap()
        };
        reply.folder_id = format!("{a}:archive");
        reply.id = format!("{a}:archive:10:42");
        reply.provider_msg_id = Some(reply.id.clone());
        reply.in_inbox = false;
        reply.remote_uid = Some(42);
        assert_eq!(db.upsert_message(reply).unwrap(), current);
        db.finish_imap_folder(&format!("{a}:archive"), 10, 43, &[], &[], &[])
            .unwrap();
        db.finish_folder_moves(&format!("{a}:archive")).unwrap();
        db.reconcile_imap_folders(&a, &["INBOX", "ARCHIVE"]).unwrap();
        let (ops, report) = db
            .mutate_with_report(&location_request(&current, "unarchive", None), Some(false), None)
            .unwrap();
        assert!(report.fallback.contains("inbox"));
        let mut uids: Vec<_> = ops.iter().flat_map(|op| payload_of(op).remote_uids).collect();
        uids.sort();
        assert_eq!(uids, [("ARCHIVE".into(), if missing { 7 } else { 41 }), ("ARCHIVE".into(), 42)]);
        assert_eq!(listed(&db, &a, "inbox", None), [current]);
        assert!(listed(&db, &a, "archive", None).is_empty());
    }
}

#[test]
fn handoff_review_rejects_historical_copy() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = db
        .upsert_catalog_folder(&a, "Archive", "Archive", "archive", None, 6, None, None)
        .unwrap();
    db.set_folder_sync_info(&a, "Archive", 10, 30).unwrap();
    let t = inbox_message(&db, &a, 7, "test");
    let op = act(&db, &t, "archive").remove(0);
    db.mark_op_for_review(&op.op_id, crate::mail::imap::CHANGED_FOLDER)
        .unwrap();
    act(&db, &t, "star");
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[])
        .unwrap();
    let mut m = source(&a, &folder, 10, "test-7");
    m.id = format!("{folder}:imap:10:12");
    m.remote_uid = Some(12);
    m.provider_msg_id = Some(format!("{folder}:10:12"));
    m.in_inbox = false;
    db.upsert_message(m).unwrap();
    db.finish_imap_folder(&folder, 10, 32, &[], &[], &[]).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "Archive"], &["inbox", "archive"])
        .unwrap();

    let ops = db.list_due_pending_ops(&a).unwrap();
    assert!(ops.is_empty());
    assert_eq!(db.sync_review_items().unwrap().len(), 1);
    db.dismiss_review_op(&op.op_id).unwrap();
    assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
    for _ in 0..2 {
        db.reconcile_imap_returns(&a, &["INBOX", "Archive"], &["inbox", "archive"]).unwrap();
        assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
    }
    assert_eq!(db.sync_review_items().unwrap()[0].action, "star");
    // Once the stale copy disappears and a unique new UID is confirmed,
    // the queued star can run without repeating the dismissed archive.
    let mut m = source(&a, &folder, 10, "test-7");
    m.id = format!("{folder}:imap:10:32");
    m.remote_uid = Some(32);
    m.provider_msg_id = Some(format!("{folder}:10:32"));
    m.in_inbox = false;
    db.upsert_message(m).unwrap();
    db.finish_imap_folder(&folder, 10, 33, &[12], &[], &[]).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "Archive"], &["inbox", "archive"]).unwrap();
    assert!(db.sync_review_items().unwrap().is_empty());
    let ops = db.list_due_pending_ops(&a).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(payload_of(&ops[0]).action, "star");
    assert_eq!(payload_of(&ops[0]).remote_uids, [("Archive".into(), 32)]);
}

#[tokio::test]
async fn handoff_deleted_target_dismiss() {
    let db = Database::open_in_memory().unwrap();
    let acct = own_account(&db, "deleted", ProviderKind::CustomImap, AuthMethod::Password);
    let a = &acct.id;
    db.set_folder_sync_info(a, "INBOX", 10, 8).unwrap();
    let work = db
        .upsert_catalog_folder(a, "Work", "Work", "label", None, 20, None, None)
        .unwrap();
    let t = inbox_message(&db, a, 7, "parent");
    let op = db
        .mutate_threads(&location_request(&t, "move", Some(&work)))
        .unwrap()
        .remove(0);
    db.reconcile_imap_folders(a, &["INBOX"]).unwrap();
    let (stream, server) = restore_server_finding(&[""]);
    let mut session = Some(archive_session(stream).await);
    let err = crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await;
    drop(session);
    let log = server.await.unwrap();
    assert_eq!(db.sync_review_items().unwrap().len(), 1, "{err:?}");
    db.dismiss_review_op(&op.op_id).unwrap();
    db.finish_imap_folder(
        &format!("{a}:inbox"),
        10,
        8,
        &[],
        &[(7, (true, false, false, false))],
        &[],
    )
    .unwrap();
    db.reconcile_imap_returns(a, &["INBOX"], &["inbox"]).unwrap();
    assert_eq!(listed(&db, a, "inbox", None), [t], "err={err:?} log={log:?}");
}

#[test]
fn handoff_first_pull_dismiss_before_checkpoint() {
    for previous in [0, 9] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let folder = format!("{a}:inbox");
        if previous != 0 {
            db.set_folder_sync_info(&a, "INBOX", previous, 10).unwrap();
            db.upsert_message(source(&a, &folder, previous, "old-mail")).unwrap();
        }
        let mut m = source(&a, &folder, 10, "partial");
        m.id = format!("{folder}:imap:10:7");
        m.provider_msg_id = Some(m.id.clone());
        db.upsert_received_messages_batch(vec![(m, None)]).unwrap();
        assert_eq!(db.get_folder_sync_info(&a, "INBOX").unwrap().0, previous);
        let thread = listed(&db, &a, "inbox", None).into_iter().find(|t| t.ends_with(":imap:10:7")).unwrap();
        let op = act(&db, &thread, "archive").remove(0);
        db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_UNSUPPORTED).unwrap();
        db.dismiss_review_op(&op.op_id).unwrap();
        db.reconcile_imap_returns(&a, &["ARCHIVE"], &["archive"]).unwrap();
        db.finish_imap_folder(&folder, 10, 8, &[], &[(7, (true, false, false, false))], &[]).unwrap();
        assert_eq!(listed(&db, &a, "inbox", None), [thread]);
        assert!(listed(&db, &a, "archive", None).is_empty());
    }
}

#[test]
fn handoff_later_single_move_only_protects_that_message() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "parent");
    let mut reply = source(&a, &format!("{a}:inbox"), 10, "reply");
    reply.id = format!("{a}:inbox:10:8");
    reply.provider_msg_id = Some(reply.id.clone());
    reply.remote_uid = Some(8);
    reply.in_reply_to = "<parent-7@example.invalid>".into();
    assert_eq!(db.upsert_message(reply.clone()).unwrap(), thread);
    db.set_folder_sync_info(&a, "INBOX", 10, 9).unwrap();
    let token = db.move_with_undo(&location_request(&thread, "archive", None), false).unwrap();
    let op = db.finish_move(&token).remove(0);
    db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_UNSUPPORTED).unwrap();
    db.set_message_spam(&reply.id, true).unwrap().unwrap();
    db.dismiss_review_op(&op.op_id).unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 9, &[], &[], &[]).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE", "SPAM"], &["inbox", "archive", "spam"]).unwrap();
    assert_eq!(listed(&db, &a, "spam", None), [thread.clone()]);
    assert_eq!(listed(&db, &a, "inbox", None), [thread]);
}

#[test]
fn handoff_single_moves_together_supersede_a_thread_review() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "parent");
    let mut reply = source(&a, &format!("{a}:inbox"), 10, "reply");
    reply.id = format!("{a}:inbox:10:8");
    reply.provider_msg_id = Some(reply.id.clone());
    reply.remote_uid = Some(8);
    reply.in_reply_to = "<parent-7@example.invalid>".into();
    assert_eq!(db.upsert_message(reply.clone()).unwrap(), thread);
    db.set_folder_sync_info(&a, "INBOX", 10, 9).unwrap();
    let archive = act(&db, &thread, "archive").remove(0);
    db.mark_op_for_review(&archive.op_id, crate::mail::imap::ARCHIVE_UNCONFIRMED).unwrap();
    let spam = format!("{a}:spam");
    db.finish_imap_folder(&spam, 10, 31, &[], &[], &[]).unwrap();
    for (id, uid) in [(format!("{a}:inbox:10:7"), 31), (reply.id, 32)] {
        let op = db.set_message_spam(&id, true).unwrap().unwrap();
        confirm_test_move(&db, &a, &op, &spam, uid);
        assert_eq!(db.sync_review_items().unwrap().len(), usize::from(uid == 31));
    }
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 9, &[7, 8], &[], &[]).unwrap();
    for (uid, subject) in [(31, "parent-7"), (32, "reply")] {
        let mut mail = source(&a, &spam, 10, subject);
        if uid == 32 { mail.in_reply_to = "<parent-7@example.invalid>".into(); }
        mail.remote_uid = Some(uid);
        mail.id = format!("{spam}:imap:10:{uid}");
        mail.provider_msg_id = Some(mail.id.clone());
        mail.is_spam = true;
        mail.in_inbox = false;
        db.upsert_received_messages_batch(vec![(mail, None)]).unwrap();
    }
    db.finish_imap_folder(&spam, 10, 33, &[], &[], &[]).unwrap();
    db.finish_folder_moves(&spam).unwrap();
    let dest = db.remote_folder(&a, &spam).unwrap().unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE", &dest], &["inbox", "archive", "spam"]).unwrap();
    db.mutate_with_report(&location_request(&thread, "star", None), Some(true), None).unwrap();
    assert_eq!(db.list_due_pending_ops(&a).unwrap().len(), 1);
    assert!(db.sync_review_items().unwrap().is_empty());
}

#[tokio::test]
async fn handoff_disconnect_after_second_move_before_first_fetch() {
    let db = Database::open_in_memory().unwrap();
    let acct = own_account(&db, "chain", ProviderKind::CustomImap, AuthMethod::Password);
    let a = &acct.id;
    let inbox = format!("{a}:inbox");
    let archive = db.upsert_catalog_folder(a, "Archive", "Archive", "archive", None, 6, None, None).unwrap();
    let projects = db.upsert_catalog_folder(a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    db.set_folder_sync_info(a, "INBOX", 10, 8).unwrap();
    db.set_folder_sync_info(a, "Archive", 10, 30).unwrap();
    db.set_folder_sync_info(a, "Projects", 10, 50).unwrap();
    let thread = inbox_message(&db, a, 7, "test");
    act(&db, &thread, "archive");
    let filed = db.mutate_threads(&location_request(&thread, "move", Some(&projects))).unwrap().remove(0);
    act(&db, &thread, "star");
    let (stream, server) = restore_server_with_receipts(&["31"], &["10 7 31", "disconnect"], Some(30));
    let mut session = Some(archive_session(stream).await);
    let _ = crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await;
    drop(session);
    let log = server.await.unwrap();
    assert!(log.iter().any(|s| s == r#"UID MOVE 31 "Projects""#));
    assert_eq!(db.sync_review_items().unwrap().len(), 1);
    db.dismiss_review_op(&filed.op_id).unwrap();
    db.finish_imap_folder(&inbox, 10, 8, &[7], &[], &[]).unwrap();
    let mut mail = source(a, &projects, 10, "test-7");
    mail.in_inbox = false;
    mail.remote_uid = Some(51);
    mail.id = format!("{projects}:imap:10:51");
    mail.provider_msg_id = Some(mail.id.clone());
    db.upsert_received_messages_batch(vec![(mail, None)]).unwrap();
    for _ in 0..5 {
        db.finish_imap_folder(&archive, 10, 32, &[], &[], &[]).unwrap();
        db.finish_folder_moves(&archive).unwrap();
        db.finish_imap_folder(&projects, 10, 52, &[], &[], &[]).unwrap();
        db.finish_folder_moves(&projects).unwrap();
        db.reconcile_imap_returns(a, &["INBOX", "Archive", "Projects"], &["inbox", "archive", "label"]).unwrap();
    }
    assert_eq!(db.imap_message_count(&inbox, 10).unwrap(), 0);
    assert!(db.sync_review_items().unwrap().is_empty());
    let due = db.list_due_pending_ops(a).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(payload_of(&due[0]).remote_uids, [("Projects".into(), 51)]);
}

#[test]
fn handoff_dismiss_recovers_active_snooze() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "parent");
    db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
    act(&db, &thread, "snooze");
    assert_eq!(listed(&db, &a, "snoozed", None), [thread.clone()]);
    let token = db.move_with_undo(&location_request(&thread, "trash", None), false).unwrap();
    let op = db.finish_move(&token).remove(0);
    db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_UNSUPPORTED).unwrap();
    db.dismiss_review_op(&op.op_id).unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[], &[], &[]).unwrap();
    assert_eq!(listed(&db, &a, "snoozed", None), [thread.clone()]);

    let first = act(&db, &thread, "trash").remove(0);
    db.mark_op_for_review(&first.op_id, crate::mail::imap::MOVE_UNSUPPORTED).unwrap();
    let second = act(&db, &thread, "archive").remove(0);
    db.mark_op_for_review(&second.op_id, crate::mail::imap::MOVE_UNSUPPORTED).unwrap();
    db.dismiss_review_op(&first.op_id).unwrap();
    db.dismiss_review_op(&second.op_id).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE", "TRASH"], &["inbox", "archive", "trash"]).unwrap();
    assert_eq!(listed(&db, &a, "snoozed", None), [thread.clone()]);

    let op = act(&db, &thread, "archive").remove(0);
    db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_UNSUPPORTED).unwrap();
    act(&db, &thread, "unsnooze");
    db.dismiss_review_op(&op.op_id).unwrap();
    assert!(listed(&db, &a, "snoozed", None).is_empty());
    assert_eq!(listed(&db, &a, "inbox", None), [thread]);
}

#[test]
fn handoff_legacy_trash_origin_survives_schema_upgrade() {
    let dir = scratch();
    let path = dir.join("mail.sqlite");
    let db = Database::open(&path).unwrap();
    let a = account(&db);
    let work = db.upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None).unwrap();
    let mut mail = source(&a, &work, 10, "filed");
    mail.in_inbox = false;
    let thread = db.upsert_message(mail).unwrap();
    act(&db, &thread, "trash");
    drop(db);
    let raw = rusqlite::Connection::open(&path).unwrap();
    for column in ["target_folder_id", "target_epoch", "target_uid", "min_uid"] {
        raw.execute_batch(&format!("ALTER TABLE trash_origins DROP COLUMN {column}")).unwrap();
    }
    drop(raw);
    let db = Database::open(&path).unwrap();
    let restored = act(&db, &thread, "restore");
    assert_eq!(payload_of(&restored[0]).target_folder_id, Some(work));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn handoff_source_epoch_reset_keeps_confirmed_destination() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    db.set_folder_sync_info(&a, "INBOX", 10, 8).unwrap();
    let thread = inbox_message(&db, &a, 7, "test");
    let op = act(&db, &thread, "archive").remove(0);
    let mut receipt = crate::mail::imap::MoveReceipt { epoch: 10, next: 30, ..Default::default() };
    receipt.mapped.insert(("INBOX".into(), 7), (10, 31));
    assert!(db.claim_imap_move(&a, &op.op_id, "ARCHIVE", &receipt).unwrap());
    db.complete_with_receipt(&op.op_id, &receipt).unwrap();
    act(&db, &thread, "star");
    db.finish_imap_folder(&format!("{a}:inbox"), 11, 1, &[], &[], &[]).unwrap();
    let folder = format!("{a}:archive");
    let mut m = source(&a, &folder, 10, "test-7");
    m.in_inbox = false;
    m.remote_uid = Some(31);
    m.id = format!("{folder}:imap:10:31");
    m.provider_msg_id = Some(m.id.clone());
    db.upsert_received_messages_batch(vec![(m, None)]).unwrap();
    db.finish_imap_folder(&folder, 10, 32, &[], &[], &[]).unwrap();
    db.finish_folder_moves(&folder).unwrap();
    let flag = payload_of(&db.list_due_pending_ops(&a).unwrap()[0]);
    assert_eq!(flag.remote_uids, [("ARCHIVE".into(), 31)]);
    assert_eq!(flag.uid_validities["ARCHIVE"], 10);
}

#[tokio::test]
async fn handoff_trash_identity_excludes_older_mail_after_sync() {
    for (away, back, nested) in [
        ("trash", "restore", false), ("trash", "restore", true),
        ("spam", "notSpam", false), ("spam", "notSpam", true), ("archive", "unarchive", false),
    ] {
        check_return_identity(away, back, nested).await;
    }
}

async fn check_return_identity(away: &str, back: &str, nested: bool) {
    // Also exercise the old thread id after the transient source was retired.
    for (include_new, duplicate, copyuid, missed) in [
        (false, true, true, 0), (true, true, true, 0), (true, false, true, 0),
        (false, true, true, 2), (true, true, true, 2), (false, true, false, 2), (true, true, false, 2),
    ] {
        if !duplicate && (nested || away != "trash") { continue; }
        let db = Database::open_in_memory().unwrap();
        let acct = own_account(&db, "trash-sync", ProviderKind::CustomImap, AuthMethod::Password);
        let a = &acct.id;
        let destination = format!("{a}:{away}");
        let origin = if nested {
            format!("{a}:archive")
        } else {
            db.upsert_catalog_folder(a, "Projects", "Projects", "label", None, 20, None, None).unwrap()
        };
        let src = db.remote_folder(a, &origin).unwrap().unwrap();
        let mut filed = source(a, &origin, 10, "filed");
        filed.in_inbox = false;
        if !duplicate {
            filed.in_reply_to = "<old_parent@example.invalid>".into();
        }
        let before = db.upsert_message(filed.clone()).unwrap();
        db.finish_imap_folder(&origin, 10, 8, &[], &[], &[]).unwrap();
        db.finish_imap_folder(&destination, 10, 30, &[], &[], &[]).unwrap();
        let token = db.move_with_undo(&location_request(&before, away, None), false).unwrap();
        let op = db.finish_move(&token).remove(0);
        let mut receipt = crate::mail::imap::MoveReceipt { epoch: 10, next: 30, ..Default::default() };
        if copyuid {
            receipt.mapped.insert((src.clone(), 7), (10, 31));
        }
        let name = db.remote_folder(a, &destination).unwrap().unwrap();
        assert!(db.claim_imap_move(a, &op.op_id, &name, &receipt).unwrap());
        db.complete_with_receipt(&op.op_id, &receipt).unwrap();
        db.finish_imap_folder(&origin, 10, 8, &[7], &[], &[]).unwrap();
        for _ in 0..missed {
            db.finish_imap_folder(&destination, 10, 30, &[], &[], &[]).unwrap();
            db.finish_folder_moves(&destination).unwrap();
        }
        let older = source(a, &destination, 10, if duplicate { "filed" } else { "old_parent" });
        for (uid, mut copy) in [(12, older), (31, filed)] {
            if uid == 31 && !include_new { break; }
            copy.folder_id = destination.clone();
            copy.id = format!("{destination}:imap:10:{uid}");
            copy.provider_msg_id = Some(copy.id.clone());
            copy.remote_uid = Some(uid);
            copy.is_trash = away == "trash";
            copy.is_spam = away == "spam";
            copy.in_inbox = false;
            db.upsert_received_messages_batch(vec![(copy, None)]).unwrap();
        }
        db.finish_imap_folder(&destination, 10, 32, &[], &[], &[]).unwrap();
        db.finish_folder_moves(&destination).unwrap();
        db.reconcile_imap_returns(a, &[&src, &name], &[if nested { "archive" } else { "label" }, away]).unwrap();
        let ops = match db.mutate_with_report(&location_request(&before, back, None), Some(away == "spam"), None) {
            Ok((ops, _)) => ops,
            Err(e) if !include_new && (e == crate::mail::imap::MOVED_UID_PENDING || e == "找不到原邮件") => Vec::new(),
            Err(e) => panic!("{away} nested={nested} include_new={include_new}: {e}"),
        };
        assert!(ops.iter().all(|op| payload_of(op).remote_uids.iter().all(|(_, uid)| *uid != 12)),
            "include_new={include_new}, copyuid={copyuid}, missed={missed}");
        let (stream, server) = restore_server();
        let mut session = Some(archive_session(stream).await);
        let _ = crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        let log = server.await.unwrap();
        let moves: Vec<_> = log.iter().filter(|cmd| cmd.starts_with("UID MOVE")).map(String::as_str).collect();
        let expected = if nested { r#"UID MOVE 31 "Archive""# } else { r#"UID MOVE 31 "Projects""# };
        if include_new {
            assert_eq!(moves, [expected], "{away} nested={nested} copyuid={copyuid} missed={missed}");
        } else {
            assert!(moves.iter().all(|cmd| *cmd == expected));
        }
    }
}

fn confirm_test_move(db: &Database, account: &str, op: &PendingOp, folder: &str, uid: u32) {
    let dest = db.remote_folder(account, folder).unwrap().unwrap();
    let mut receipt = crate::mail::imap::MoveReceipt { epoch: 10, next: uid, ..Default::default() };
    let sources = payload_of(op).remote_uids;
    assert_eq!(sources.len(), 1);
    receipt.mapped.insert(sources[0].clone(), (10, uid));
    assert!(db.claim_imap_move(account, &op.op_id, &dest, &receipt).unwrap());
    db.complete_with_receipt(&op.op_id, &receipt).unwrap();
}

#[test]
fn handoff_nested_return_refreshes_the_previous_receipt() {
    for (away, back) in [("archive", "unarchive"), ("spam", "notSpam"), ("trash", "restore")] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let work = db.upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None).unwrap();
        let mut mail = source(&a, &work, 10, "nested");
        mail.in_inbox = false;
        let mut thread = db.upsert_message(mail.clone()).unwrap();
        db.finish_imap_folder(&work, 10, 8, &[], &[], &[]).unwrap();
        let (via, undo) = if away == "trash" { ("spam", "notSpam") } else { ("trash", "restore") };
        for (action, role, uid) in [(away, away, 31), (via, via, 51), (undo, away, 61)] {
            let folder = format!("{a}:{role}");
            let op = act(&db, &thread, action).remove(0);
            assert_eq!(payload_of(&op).remote_uids[0].1, mail.remote_uid.unwrap(), "{away} {action}");
            confirm_test_move(&db, &a, &op, &folder, uid);
            db.finish_imap_folder(&mail.folder_id, 10, mail.remote_uid.unwrap() + 1,
                &[mail.remote_uid.unwrap() as u32], &[], &[]).unwrap();
            mail.id = format!("{folder}:imap:10:{uid}");
            mail.folder_id = folder.clone();
            mail.provider_msg_id = Some(mail.id.clone());
            mail.remote_uid = Some(uid.into());
            mail.is_trash = role == "trash";
            mail.is_spam = role == "spam";
            thread = db.upsert_message(mail.clone()).unwrap();
            db.finish_imap_folder(&folder, 10, (uid + 1).into(), &[], &[], &[]).unwrap();
            db.finish_folder_moves(&folder).unwrap();
        }
        let ops = act(&db, &thread, back);
        assert_eq!(ops.len(), 1, "{away}");
        let restored = payload_of(&ops[0]);
        assert_eq!(restored.target_folder_id, Some(work), "{away}");
        assert_eq!(restored.remote_uids[0].1, 61);
    }
}

#[test]
fn handoff_filing_refused_between_copyuid_and_fetch() {
    for (role, back) in [("archive", "unarchive"), ("trash", "restore"), ("spam", "notSpam")] {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let work = db.upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None).unwrap();
        let projects = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 21, None, None).unwrap();
        let mut mail = source(&a, &work, 10, "filing");
        mail.in_inbox = false;
        let thread = db.upsert_message(mail.clone()).unwrap();
        db.finish_imap_folder(&work, 10, 8, &[], &[], &[]).unwrap();
        let dest = format!("{a}:{role}");
        confirm_test_move(&db, &a, &act(&db, &thread, role)[0], &dest, 41);
        let filed = db.mutate_threads(&location_request(&thread, "move", Some(&projects))).unwrap().remove(0);
        db.mark_op_for_review(&filed.op_id, crate::mail::imap::MOVE_UNSUPPORTED).unwrap();
        db.dismiss_review_op(&filed.op_id).unwrap();
        mail.id = format!("{dest}:imap:10:41");
        mail.folder_id = dest.clone();
        mail.provider_msg_id = Some(mail.id.clone());
        mail.remote_uid = Some(41);
        mail.is_trash = role == "trash";
        mail.is_spam = role == "spam";
        let current = db.upsert_message(mail).unwrap();
        db.finish_imap_folder(&dest, 10, 42, &[], &[], &[]).unwrap();
        db.finish_folder_moves(&dest).unwrap();
        db.finish_imap_folder(&work, 10, 8, &[7], &[], &[]).unwrap();
        assert_eq!(listed(&db, &a, role, None), [current.clone()]);
        assert_eq!(payload_of(&act(&db, &current, back)[0]).target_folder_id, Some(work));
    }
}

fn handoff_retry_from_work(role: &str, back: &str, explicit_move: bool, reverse: Option<bool>) {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let work = db
        .upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None)
        .unwrap();
    let mut m = source(&a, &work, 10, "parent");
    m.in_inbox = false;
    let t = db.upsert_message(m.clone()).unwrap();
    db.finish_imap_folder(&work, 10, 8, &[], &[], &[]).unwrap();
    let op = act(&db, &t, role).remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    db.finish_imap_folder(&work, 10, 8, &[7], &[], &[]).unwrap();
    let folder = format!("{a}:{role}");
    m.folder_id = folder.clone();
    m.remote_uid = Some(41);
    m.id = format!("{folder}:imap:10:41");
    m.provider_msg_id = Some(m.id.clone());
    m.is_trash = role == "trash";
    m.is_spam = role == "spam";
    let t = db.upsert_message(m).unwrap();
    db.finish_imap_folder(&folder, 10, 42, &[], &[], &[]).unwrap();
    db.finish_folder_moves(&folder).unwrap();
    let first = if explicit_move {
        let other = db.upsert_catalog_folder(&a, "Other", "Other", "label", None, 21, None, None).unwrap();
        let token = db.move_with_undo(&location_request(&t, "move", Some(&other)), false).unwrap();
        db.finish_move(&token).remove(0)
    } else {
        let op = act(&db, &t, back).remove(0);
        assert_eq!(payload_of(&op).target_folder_id.as_deref(), Some(work.as_str()));
        op
    };
    db.mark_op_for_review(&first.op_id, crate::mail::imap::MOVE_UNSUPPORTED)
        .unwrap();
    if let Some(reverse) = reverse {
        let third = db.upsert_catalog_folder(&a, "Third", "Third", "label", None, 22, None, None).unwrap();
        let token = db.move_with_undo(&location_request(&t, "move", Some(&third)), false).unwrap();
        let second = db.finish_move(&token).remove(0);
        db.mark_op_for_review(&second.op_id, crate::mail::imap::MOVE_UNSUPPORTED).unwrap();
        let order = if reverse { [second, first] } else { [first, second] };
        for op in order { db.dismiss_review_op(&op.op_id).unwrap(); }
        db.reconcile_imap_returns(&a, &["Work", "Other", "Third", "ARCHIVE"], &["label", "label", "label", "archive"]).unwrap();
    } else {
        db.dismiss_review_op(&first.op_id).unwrap();
    }
    assert!(db.sync_review_items().unwrap().is_empty());
    db.finish_imap_folder(&folder, 10, 42, &[], &[(41, (true, false, false, false))], &[])
        .unwrap();
    assert_eq!(listed(&db, &a, role, None), [t.clone()]);
    let (ops, report) = db
        .mutate_with_report(&location_request(&t, back, None), Some(role == "spam"), None)
        .unwrap();
    assert_eq!(
        payload_of(&ops[0]).target_folder_id,
        Some(work),
        "second target {report:?}"
    );
}

#[test]
fn handoff_retry_work_archive() {
    handoff_retry_from_work("archive", "unarchive", false, None);
    handoff_retry_from_work("archive", "unarchive", true, None);
    handoff_retry_from_work("archive", "unarchive", true, Some(false));
    handoff_retry_from_work("archive", "unarchive", true, Some(true));
}

#[test]
fn handoff_retry_work_trash() {
    handoff_retry_from_work("trash", "restore", false, None);
}

#[test]
fn handoff_retry_work_spam() {
    handoff_retry_from_work("spam", "notSpam", false, None);
}

#[tokio::test]
async fn handoff_return_keeps_star_off_historical_copy() {
    check_historical_return(false).await;
    check_historical_return(true).await;
}

async fn check_historical_return(legacy: bool) {
    let dir = scratch();
    let path = dir.join("mail.sqlite");
    let db = Database::open(&path).unwrap();
    let acct = own_account(&db, "oldcopy", ProviderKind::CustomImap, AuthMethod::Password);
    let a = acct.id.clone();
    db.set_folder_sync_info(&a, "INBOX", 10, 50).unwrap();
    let t = inbox_message(&db, &a, 7, "test");
    assert_eq!(db.get_folder_sync_info(&a, "INBOX").unwrap(), (10, 50));
    let op = act(&db, &t, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    let back = act(&db, &t, "unarchive").remove(0);
    db.mark_op_for_review(&back.op_id, crate::mail::imap::ARCHIVED_NOT_FOUND)
        .unwrap();
    act(&db, &t, "star");
    if legacy {
        rusqlite::Connection::open(&path).unwrap().execute(
            "UPDATE pending_ops SET payload_json=json_remove(payload_json,'$.move_boundary') WHERE op_id=?1",
            [&back.op_id],
        ).unwrap();
    }
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 50, &[7], &[], &[])
        .unwrap();
    let mut old = source(&a, &format!("{a}:inbox"), 10, "test-7");
    old.remote_uid = Some(12);
    old.id = format!("{a}:inbox:imap:10:12");
    old.provider_msg_id = Some(old.id.clone());
    db.upsert_received_messages_batch(vec![(old, None)]).unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 50, &[], &[], &[])
        .unwrap();
    db.finish_imap_folder(&format!("{a}:archive"), 10, 31, &[], &[], &[])
        .unwrap();
    db.finish_folder_moves(&format!("{a}:archive")).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE"], &["inbox", "archive"])
        .unwrap();
    let due = db.list_due_pending_ops(&a).unwrap();
    let (stream, server) = restore_server_finding(&[""]);
    let mut session = Some(archive_session(stream).await);
    let result = crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await;
    drop(session);
    let log = server.await.unwrap();
    let commands: Vec<_> = log.iter().filter(|s| s.starts_with("UID STORE")).collect();
    assert!(
        commands.is_empty(),
        "legacy={legacy} commands={commands:?} result={result:?} due={}",
        due.len()
    );
    assert_eq!(db.sync_review_items().unwrap().len(), 1);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

async fn handoff_epoch_pair(epoch: i64, split: bool, copyuid: bool) {
    use crate::mail::{imap, sync::drain_pending_ops};
    let db = Database::open_in_memory().unwrap();
    let acct = own_account(&db, "epoch-pair", ProviderKind::CustomImap, AuthMethod::Password);
    let a = acct.id.clone();
    let t = inbox_message(&db, &a, 7, "parent");
    let mut reply = source(&a, &format!("{a}:inbox"), 10, "reply");
    reply.id = format!("{a}:inbox:10:8");
    reply.provider_msg_id = Some(reply.id.clone());
    reply.remote_uid = Some(8);
    reply.in_reply_to = "<parent-7@example.invalid>".into();
    assert_eq!(db.upsert_message(reply).unwrap(), t);
    db.set_folder_sync_info(&a, "INBOX", 10, 9).unwrap();
    let op = act(&db, &t, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    let back = act(&db, &t, "unarchive").remove(0);
    assert_eq!(payload_of(&back).remote_uids.len(), 2);
    let mut receipt = crate::mail::imap::MoveReceipt {
        epoch: epoch as u32,
        next: 30,
        ..Default::default()
    };
    if copyuid {
        receipt.mapped.insert(("INBOX".into(), 7), (epoch as u32, 31));
        receipt.mapped.insert(("INBOX".into(), 8), (epoch as u32, 32));
        assert!(db.claim_imap_move(&a, &back.op_id, "INBOX", &receipt).unwrap());
    }
    db.complete_with_receipt(&back.op_id, &receipt).unwrap();
    let flag = act(&db, &t, "star").remove(0);
    assert_eq!(payload_of(&flag).remote_uids.len(), 2);
    let folder = format!("{a}:inbox");
    for (uid, subject) in [(31, "parent-7"), (32, "reply")] {
        let mut m = source(&a, &folder, epoch, subject);
        if uid == 32 {
            m.in_reply_to = "<parent-7@example.invalid>".into()
        }
        m.id = format!("{folder}:imap:{epoch}:{uid}");
        m.provider_msg_id = Some(m.id.clone());
        m.remote_uid = Some(uid);
        db.upsert_received_messages_batch(vec![(m, None)]).unwrap();
        if split && uid == 31 {
            db.finish_imap_folder(&folder, epoch, 32, &[], &[], &[]).unwrap();
            db.finish_folder_moves(&folder).unwrap();
            let (stream, server) = move_server(&[""], &[], None, &[("INBOX", 11)], &[]);
            let mut session = Some(archive_session(stream).await);
            let result = drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await;
            drop(session);
            assert_eq!(result.unwrap_err(), imap::MOVED_UID_PENDING);
            assert!(!server.await.unwrap().iter().any(|cmd| cmd.starts_with("UID STORE")));
        }
    }
    let vanished: &[u32] = if epoch == 10 { &[7, 8] } else { &[] };
    let flags = [(31, (true, false, false, false))];
    db.finish_imap_folder(&folder, epoch, 33, vanished, &flags, &[]).unwrap();
    db.finish_folder_moves(&folder).unwrap();
    assert!(db.imap_flags(&folder, epoch).unwrap()[&31].1);
    db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE"], &["inbox", "archive"])
        .unwrap();
    let op = payload_of(&db.list_due_pending_ops(&a).unwrap()[0]);
    let mut uids = op.remote_uids;
    uids.sort();
    assert_eq!(
        uids,
        [("INBOX".to_string(), 31), ("INBOX".to_string(), 32)],
        "epoch={:?} count={}",
        op.uid_validities,
        db.get_thread_detail(&t).unwrap().unwrap().messages.len()
    );
    assert_eq!(op.uid_validities["INBOX"], epoch);
    assert!(op.rebound_uids.is_empty());
    let versions: &[(&str, u32)] = if epoch == 11 { &[("INBOX", 11)] } else { &[] };
    let (stream, server) = move_server(&[""], &[], None, versions, &[]);
    let mut session = Some(archive_session(stream).await);
    drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let log = server.await.unwrap();
    let writes = log.iter().filter(|s| s.starts_with("UID STORE")).map(String::as_str).collect::<Vec<_>>();
    assert_eq!(writes, [r"UID STORE 31,32 +FLAGS.SILENT (\Flagged)"]);
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
}

#[tokio::test]
async fn handoff_epoch_new() {
    handoff_epoch_pair(11, false, false).await;
    handoff_epoch_pair(11, true, false).await;
    handoff_epoch_pair(11, true, true).await;
}

#[tokio::test]
async fn handoff_epoch_same() {
    handoff_epoch_pair(10, false, false).await;
}

fn late_pair(rounds: i32, reverse: Option<(&str, &str)>) {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    db.set_folder_sync_info(&a, "INBOX", 10, 9).unwrap();
    db.set_folder_sync_info(&a, "ARCHIVE", 10, 35).unwrap();
    let t = inbox_message(&db, &a, 7, "test");
    let mut reply = source(&a, &format!("{a}:inbox"), 10, "reply");
    reply.remote_uid = Some(8);
    reply.id = format!("{a}:inbox:10:8");
    reply.provider_msg_id = Some(reply.id.clone());
    reply.in_reply_to = "<test-7@example.invalid>".into();
    assert_eq!(db.upsert_message(reply).unwrap(), t);
    let op = act(&db, &t, "archive").remove(0);
    assert!(db
        .claim_imap_move(&a, &op.op_id, "ARCHIVE", &Default::default())
        .unwrap());
    let action = reverse.map_or("star", |(action, _)| action);
    let flag = act(&db, &t, action).remove(0);
    assert_eq!(payload_of(&flag).remote_uids.len(), 2);
    db.dismiss_review_op(&op.op_id).unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 9, &[7, 8], &[], &[])
        .unwrap();
    let folder = format!("{a}:archive");
    for _ in 0..rounds {
        db.finish_imap_folder(&folder, 10, 35, &[], &[], &[]).unwrap();
        db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE"], &["inbox", "archive"])
            .unwrap();
    }
    assert_eq!(db.sync_review_items().unwrap().len(), usize::from(rounds >= 2));
    for (uid, name) in [(41, "test-7"), (42, "reply")] {
        let mut m = source(&a, &folder, 10, name);
        if uid == 42 {
            m.in_reply_to = "<test-7@example.invalid>".into();
        }
        m.in_inbox = false;
        m.is_starred = action == "star";
        m.is_unread = action != "read";
        m.remote_uid = Some(uid);
        m.id = format!("{folder}:imap:10:{uid}");
        m.provider_msg_id = Some(format!("{folder}:10:{uid}"));
        db.upsert_received_messages_batch(vec![(m, None)]).unwrap();
        if let (41, Some((_, opposite))) = (uid, reverse) {
            db.finish_imap_folder(&folder, 10, 42, &[], &[], &[]).unwrap();
            db.finish_folder_moves(&folder).unwrap();
            if rounds > 0 {
                db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE"], &["inbox", "archive"]).unwrap();
            }
            let current = listed(&db, &a, "archive", None).remove(0);
            let newer = act(&db, &current, opposite).remove(0);
            assert_eq!(payload_of(&newer).remote_uids, [("ARCHIVE".into(), 41)]);
            assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
        }
    }
    db.finish_imap_folder(&folder, 10, 43, &[], &[], &[]).unwrap();
    db.finish_folder_moves(&folder).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE"], &["inbox", "archive"])
        .unwrap();
    for _ in 0..3 {
        db.finish_imap_folder(&folder, 10, 43, &[], &[], &[]).unwrap();
        db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE"], &["inbox", "archive"])
            .unwrap();
    }
    let reviews = db.sync_review_items().unwrap();
    let due = db.list_due_pending_ops(&a).unwrap();

    assert!(reviews.is_empty());
    assert_eq!(due.len(), 1 + usize::from(reverse.is_some()));
    if let Some((_, opposite)) = reverse {
        let flags = db.imap_flags(&folder, 10).unwrap();
        if opposite == "unstar" {
            assert!(!flags[&41].1);
        } else {
            assert!(flags[&41].0);
        }
        assert_eq!(payload_of(&due[1]).action, opposite);
        assert_eq!(due[0].slot_key, due[1].slot_key);
    }
    let payload = payload_of(&due[0]);
    assert_eq!(payload.action, action);
    assert_eq!(listed(&db, &a, "archive", None), [payload.thread_id]);
    let mut uids = payload.remote_uids;
    uids.sort();
    assert_eq!(uids, [("ARCHIVE".to_owned(), 41), ("ARCHIVE".to_owned(), 42)]);
}

#[test]
fn handoff_dismiss_pair_one_round_late() {
    late_pair(1, None);
}

#[test]
fn handoff_dismiss_pair_two_rounds_late() {
    late_pair(2, None);
}

#[test]
fn handoff_partial_pull_preserves_newer_flags() {
    late_pair(0, Some(("star", "unstar")));
    late_pair(0, Some(("read", "unread")));
    late_pair(1, Some(("star", "unstar")));
    late_pair(2, Some(("read", "unread")));
}

#[test]
fn handoff_partial_archive_pull_rejects_cached_copy() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = db
        .upsert_catalog_folder(&a, "Archive", "Archive", "archive", None, 6, None, None)
        .unwrap();

    let t = inbox_message(&db, &a, 7, "test");
    inbox_message(&db, &a, 25, "parent");
    let mut old = source(&a, &folder, 10, "test-7");
    old.id = format!("{folder}:imap:10:12");
    old.remote_uid = Some(12);
    old.in_inbox = false;
    old.provider_msg_id = Some(old.id.clone());
    old.in_reply_to = "<parent-25@example.invalid>".into();
    db.upsert_received_messages_batch(vec![(old, None)]).unwrap();
    let op = act(&db, &t, "archive").remove(0);
    assert_eq!(payload_of(&op).remote_uids.len(), 1);
    db.mark_op_for_review(&op.op_id, crate::mail::imap::CHANGED_FOLDER)
        .unwrap();
    let star = act(&db, &t, "star").remove(0);
    assert_eq!(payload_of(&star).remote_uids, [("INBOX".to_owned(), 7)]);
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[])
        .unwrap();

    db.finish_imap_folder(&folder, 10, 32, &[], &[], &[]).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "Archive"], &["inbox", "archive"])
        .unwrap();

    let ops = db.list_due_pending_ops(&a).unwrap();
    assert!(ops.is_empty());
    assert_eq!(db.sync_review_items().unwrap().len(), 1);
}

#[tokio::test]
async fn handoff_reverse_rejects_historical_copy() {
    for complete in [true, false] {
        check_reverse_copy(complete).await;
    }
}

async fn check_reverse_copy(complete: bool) {
    for (role, back, folder) in [("archive", "unarchive", "Archive"), ("spam", "notSpam", "Junk")] {
        let db = Database::open_in_memory().unwrap();
        let acct = own_account(&db, "restore", ProviderKind::CustomImap, AuthMethod::Password);
        let a = &acct.id;
        let t = inbox_message(&db, a, 7, "test");
        let dest = db.upsert_catalog_folder(a, folder, folder, role, None, 6, None, None)
            .unwrap();
        if complete {
            db.set_folder_sync_info(a, folder, 10, 30).unwrap();
        } else {
            inbox_message(&db, a, 25, "parent");
            let mut old = source(a, &dest, 10, "test-7");
            old.id = format!("{dest}:imap:10:12");
            old.remote_uid = Some(12);
            old.in_inbox = false;
            old.is_spam = role == "spam";
            old.provider_msg_id = Some(old.id.clone());
            old.in_reply_to = "<parent-25@example.invalid>".into();
            db.upsert_received_messages_batch(vec![(old, None)]).unwrap();
        }
        let op = act(&db, &t, role).remove(0);
        db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_TARGET_UNCLEAR)
            .unwrap();
        db.finish_imap_folder(
            &format!("{a}:inbox"),
            10,
            8,
            &[],
            &[(7, (true, false, false, false))],
            &[],
        )
        .unwrap();
        act(&db, &t, back);
        let (stream, server) = restore_server_finding(&["12"]);
        let mut session = Some(archive_session(stream).await);
        let _ = crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        let log = server.await.unwrap();
        assert!(!log.iter().any(|s| s.starts_with("UID MOVE 12 ")), "{log:?}");
    }
}

#[tokio::test]
async fn handoff_dismiss_unknown_followup() {
    let dir = scratch();
    let path = dir.join("mail.sqlite");
    let db = Database::open(&path).unwrap();
    let acct = own_account(&db, "unknown", ProviderKind::CustomImap, AuthMethod::Password);
    let a = &acct.id;
    let folder = db
        .upsert_catalog_folder(a, "Archive", "Archive", "archive", None, 6, None, None)
        .unwrap();
    db.set_folder_sync_info(a, "INBOX", 10, 8).unwrap();
    let t = inbox_message(&db, a, 7, "test");
    let op = act(&db, &t, "archive").remove(0);
    assert!(db.claim_imap_move(a, &op.op_id, "Archive", &Default::default()).unwrap());
    act(&db, &t, "star");
    assert!(db.list_due_pending_ops(a).unwrap().is_empty());
    drop(db);
    let db = Database::open(&path).unwrap();
    db.dismiss_review_op(&op.op_id).unwrap();
    let (stream, server) = restore_server_finding(&["31"]);
    let mut session = Some(archive_session(stream).await);
    let _ = crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await;
    drop(session);
    let commands = server.await.unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[])
        .unwrap();
    let mut m = source(a, &folder, 10, "test-7");
    m.in_inbox = false;
    m.remote_uid = Some(31);
    m.id = format!("{folder}:imap:10:31");
    m.provider_msg_id = Some(format!("{folder}:10:31"));
    db.upsert_received_messages_batch(vec![(m, None)]).unwrap();
    db.finish_imap_folder(&folder, 10, 32, &[], &[], &[]).unwrap();
    db.finish_folder_moves(&folder).unwrap();
    db.reconcile_imap_returns(a, &["INBOX", "Archive"], &["inbox", "archive"])
        .unwrap();
    let due = db.list_due_pending_ops(a).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(payload_of(&due[0]).remote_uids, [("Archive".into(), 31)]);
    let (stream, server) = restore_server_finding(&["31"]);
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &acct, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let writes = server.await.unwrap();
    assert!(writes.iter().any(|cmd| cmd.starts_with("UID STORE 31 ")), "{writes:?}");
    assert!(!writes.iter().any(|cmd| cmd.starts_with("UID MOVE ")), "{writes:?}");
    assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 0);
    assert_eq!(listed(&db, a, "starred", None).len(), 1);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
    assert!(!commands.iter().any(|s| s.starts_with("UID STORE 7 ")), "{commands:?}");
}

#[test]
fn handoff_restore_after_inbox() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let label = db.upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None).unwrap();
    let mut mail = source(&a, &label, 10, "test");
    mail.in_inbox = false;
    let t = db.upsert_message(mail).unwrap();
    let op = act(&db, &t, "moveToInbox").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    act(&db, &t, "trash");
    let (ops, report) = db.mutate_with_report(&location_request(&t, "restore", None), Some(false), None).unwrap();
    assert_eq!(payload_of(&ops[0]).target_folder_id, Some(format!("{a}:inbox")), "{report:?}");
    assert_eq!(listed(&db, &a, "inbox", None), [t]);
    let folders = db.list_folders(Some(&a)).unwrap();
    let total = |role: &str| folders.iter().find(|f| f.id == format!("{a}:{role}")).unwrap().total_count;
    assert_eq!((total("inbox"), total("trash")), (1, 0));
}
#[test]
fn handoff_late_uid_after_review() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let t = inbox_message(&db, &a, 7, "test");
    let op = act(&db, &t, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    let back = act(&db, &t, "unarchive").remove(0);
    db.mark_op_for_review(&back.op_id, crate::mail::imap::ARCHIVED_NOT_FOUND).unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[]).unwrap();
    let mut next = source(&a, &format!("{a}:archive"), 10, "test");
    next.in_inbox = false;
    next.remote_uid = Some(41);
    next.rfc_message_id = "<test-7@example.invalid>".into();
    let t = db.upsert_message(next).unwrap();
    db.reconcile_imap_returns(&a, &["INBOX", "ARCHIVE"], &["inbox", "archive"]).unwrap();
    assert!(db.sync_review_items().unwrap().is_empty());
    assert_eq!(db.list_due_pending_ops(&a).unwrap().len(), 1);
    act(&db, &t, "unarchive");
    let due = db.list_due_pending_ops(&a).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(payload_of(&due[0]).remote_uids, [("ARCHIVE".into(), 41)]);
}
#[test]
fn handoff_undo_rejoins_draft_sorted_before_parent() {
    let db = Database::open_in_memory().unwrap();
    let a = own_account(&db, "11111111-1111-1111-1111-111111111111", ProviderKind::CustomImap, AuthMethod::Password).id;
    let thread = inbox_message(&db, &a, 7, "test");
    reply_draft(&db, &a, &thread, "<test-7@example.invalid>");
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 2);
    act(&db, &thread, "archive");
    let token = db.move_with_undo(&location_request(&thread, "trash", None), false).unwrap();
    db.undo_moves(&[token]).unwrap().unwrap();
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 2);
}

#[test]
fn handoff_undo_filing_restores_prior_trash_history() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let label = db.upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None).unwrap();
    let thread = inbox_message(&db, &a, 7, "test");
    act(&db, &thread, "archive");
    act(&db, &thread, "trash");
    let token = db.move_with_undo(&location_request(&thread, "move", Some(&label)), false).unwrap();
    db.undo_moves(&[token]).unwrap().unwrap();
    assert_eq!(listed(&db, &a, "trash", None), [thread.clone()]);
    let (_, report) = db.mutate_with_report(&location_request(&thread, "restore", None), Some(false), None).unwrap();
    assert_eq!(report.restored, ["archive".to_string()].into(), "{report:?}");
}

#[test]
fn handoff_removed_label_falls_back() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let label = db.upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None).unwrap();
    let thread = inbox_message(&db, &a, 7, "test");
    let op = db.mutate_threads(&location_request(&thread, "move", Some(&label))).unwrap().remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    let trash = act(&db, &thread, "trash").remove(0);
    db.complete_pending_op(&trash.op_id).unwrap();
    let mut mail = source(&a, &format!("{a}:trash"), 10, "test");
    mail.in_inbox = false;
    mail.is_trash = true;
    mail.rfc_message_id = "<test-7@example.invalid>".into();
    let thread = db.upsert_message(mail).unwrap();
    db.reconcile_imap_folders(&a, &["INBOX", "TRASH"]).unwrap();
    let (_, report) = db.mutate_with_report(&location_request(&thread, "restore", None), Some(false), None).unwrap();
    assert!(report.fallback.contains("inbox"));
}

#[test]
fn handoff_review_flag_uid() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let archive = db.upsert_catalog_folder(&a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
    let thread = inbox_message(&db, &a, 7, "test");
    let op = act(&db, &thread, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    let flag = act(&db, &thread, "star").remove(0);
    db.mark_op_for_review(
        &flag.op_id,
        &format!("{}{}", crate::mail::sync::FLAG_RETRIES_EXHAUSTED, crate::mail::imap::MOVED_UID_MISSING),
    )
    .unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[]).unwrap();
    db.finish_folder_moves(&archive).unwrap();
    db.finish_folder_moves(&archive).unwrap();
    let mut mail = source(&a, &archive, 10, "test");
    mail.in_inbox = false;
    mail.remote_uid = Some(41);
    mail.rfc_message_id = "<test-7@example.invalid>".into();
    assert_eq!(db.upsert_message(mail).unwrap(), thread);
    assert!(db.retry_review_op(&flag.op_id).unwrap().is_some());
    let payload = payload_of(&db.list_due_pending_ops(&a).unwrap()[0]);
    assert_eq!(payload.remote_uids, [("Archive".to_string(), 41)]);
}

#[test]
fn handoff_review_late_return() {
    for (away, back, name, review) in
        [("spam", "notSpam", "Junk", false), ("spam", "notSpam", "Junk", true), ("trash", "restore", "TRASH", true)]
    {
        let db = Database::open_in_memory().unwrap();
        let a = account(&db);
        let thread = inbox_message(&db, &a, 7, "test");
        let op = act(&db, &thread, away).remove(0);
        db.complete_pending_op(&op.op_id).unwrap();
        let back = act(&db, &thread, back).remove(0);
        act(&db, &thread, "star");
        if review {
            db.mark_op_for_review(&back.op_id, crate::mail::imap::MOVED_UID_MISSING).unwrap();
        } else {
            db.fail_pending_op(&back.op_id, crate::mail::imap::MOVED_UID_PENDING).unwrap();
        }
        db.finish_imap_folder(&format!("{a}:inbox"), 10, 43, &[7], &[], &[]).unwrap();
        let mut mail = source(&a, &format!("{a}:inbox"), 10, "test");
        mail.remote_uid = Some(41);
        mail.rfc_message_id = "<test-7@example.invalid>".into();
        mail.id = format!("{a}:inbox:10:41");
        mail.provider_msg_id = Some(mail.id.clone());
        db.upsert_message(mail).unwrap();
        db.reconcile_imap_returns(&a, &["INBOX", name], &["inbox", away]).unwrap();
        assert_eq!(db.list_due_pending_ops(&a).unwrap().len(), 1, "reviews: {}", db.sync_review_items().unwrap().len());
        assert_eq!(payload_of(&db.list_due_pending_ops(&a).unwrap()[0]).remote_uids, [("INBOX".into(), 41)]);
    }
}

#[test]
fn handoff_dismiss_ambiguous_archive() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "test");
    let op = act(&db, &thread, "archive").remove(0);
    db.mark_op_for_review(&op.op_id, crate::mail::imap::MOVE_TARGET_UNCLEAR).unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[], &[(7, (true, false, false, false))], &[]).unwrap();
    db.dismiss_review_op(&op.op_id).unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[], &[(7, (true, false, false, false))], &[]).unwrap();
    assert_eq!(listed(&db, &a, "inbox", None), [thread], "archive count: {}", listed(&db, &a, "archive", None).len());
}

#[tokio::test]
async fn handoff_old_copy_when_search_lags() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "duplicate", ProviderKind::CustomImap, AuthMethod::Password);
    let a = &account.id;
    let archive = db.upsert_catalog_folder(a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
    let mut previous = source(a, &archive, 10, "test");
    previous.in_inbox = false;
    previous.remote_uid = Some(9);
    previous.rfc_message_id = "<test-7@example.invalid>".into();
    db.upsert_message(previous).unwrap();
    db.set_folder_sync_info(a, "Archive", 10, 30).unwrap();
    let thread = inbox_message(&db, a, 7, "test");
    let op = act(&db, &thread, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    act(&db, &thread, "star");
    let (stream, server) = restore_server_finding(&["9", "9 31"]);
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    assert!(commands.iter().any(|c| c.starts_with("UID STORE 31 ")), "{commands:?}");
    assert!(!commands.iter().any(|c| c.starts_with("UID STORE 9 ")), "{commands:?}");
}

#[test]
fn handoff_transient_failure_between_move_and_pull() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let archive = db.upsert_catalog_folder(&a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
    let thread = inbox_message(&db, &a, 7, "test");
    let op = act(&db, &thread, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    let flag = act(&db, &thread, "star").remove(0);
    db.fail_pending_op(&flag.op_id, "connection reset").unwrap();
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[]).unwrap();
    let mut mail = source(&a, &archive, 10, "test");
    mail.in_inbox = false;
    mail.remote_uid = Some(41);
    mail.rfc_message_id = "<test-7@example.invalid>".into();
    db.upsert_message(mail).unwrap();
    db.nudge_failed_flags(&a).unwrap();
    let payload = payload_of(&db.list_due_pending_ops(&a).unwrap()[0]);
    assert_eq!(payload.remote_uids, [("Archive".to_owned(), 41)]);
}

#[test]
fn handoff_one_sibling_already_filed() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = db.upsert_catalog_folder(&a, "Work", "Work", "label", None, 20, None, None).unwrap();
    let mut parent = source(&a, &folder, 10, "filed");
    parent.in_inbox = false;
    parent.date = 1;
    let thread = db.upsert_message(parent).unwrap();
    let mut reply = source(&a, &format!("{a}:inbox"), 10, "reply");
    reply.in_reply_to = "<filed@example.invalid>".into();
    assert_eq!(db.upsert_message(reply).unwrap(), thread);
    let filed = db.mutate_threads(&location_request(&thread, "move", Some(&folder))).unwrap().remove(0);
    db.complete_pending_op(&filed.op_id).unwrap();
    act(&db, &thread, "trash");
    let (ops, report) = db.mutate_with_report(&location_request(&thread, "restore", None), Some(false), None).unwrap();
    assert_eq!(ops.len(), 1, "{report:?}");
    assert_eq!(payload_of(&ops[0]).target_folder_id, Some(folder));
}

#[test]
fn handoff_draft_rejoins_after_undo_trash() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let thread = inbox_message(&db, &a, 7, "test");
    reply_draft(&db, &a, &thread, "<test-7@example.invalid>");
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 2);
    act(&db, &thread, "archive");
    let token = db.move_with_undo(&location_request(&thread, "trash", None), false).unwrap();
    db.undo_moves(&[token]).unwrap().unwrap();
    assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 2);
}

#[tokio::test]
async fn handoff_restart_uses_only_confirmed_server_uid() {
    let cases: &[(&[&str], &[&str], bool)] = &[
        (&["10 7 31"], &["9"], true),
        (&["11 7 31"], &["31"], false),
        (&[], &["31 32"], false),
        (&[], &["33"], false), // HEADER search found a case-insensitive match only.
        (&[], &["31"], true),
    ];
    for &(receipts, hits, expect_store) in cases {
        let dir = scratch();
        let path = dir.join("mail.sqlite");
        let db = Database::open(&path).unwrap();
        let account = own_account(&db, "restart", ProviderKind::CustomImap, AuthMethod::Password);
        let thread = inbox_message(&db, &account.id, 7, "test");
        act(&db, &thread, "archive");
        let (stream, server) = restore_server_with_receipts(&[], receipts, Some(30));
        let mut session = Some(archive_session(stream).await);
        crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
        drop(session);
        assert!(server.await.unwrap().iter().any(|cmd| cmd.starts_with("UID MOVE 7 ")));
        drop(db);

        let db = Database::open(&path).unwrap();
        act(&db, &thread, "star");
        let (stream, server) = restore_server_finding(hits);
        let mut session = Some(archive_session(stream).await);
        let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        let commands = server.await.unwrap();
        let stores = commands.iter().filter(|c| c.starts_with("UID STORE ")).map(String::as_str).collect::<Vec<_>>();
        if expect_store {
            result.unwrap();
            assert_eq!(stores, [r"UID STORE 31 +FLAGS.SILENT (\Flagged)"]);
        } else {
            assert!(result.is_err() && stores.is_empty(), "{commands:?}");
        }
        if !receipts.is_empty() {
            assert!(!commands.iter().any(|c| c.starts_with("UID SEARCH HEADER")), "{commands:?}");
        }
        if hits == ["31 32"] {
            // FETCH order must not break the tie that SEARCH could not resolve.
            drop(db);
            let db = Database::open(&path).unwrap();
            let a = &account.id;
            let archive = db.upsert_catalog_folder(a, "Archive", "Archive", "archive", None, 6, None, None).unwrap();
            for uid in [32, 31] {
                let mut mail = source(a, &archive, 10, &format!("candidate-{uid}"));
                mail.remote_uid = Some(uid);
                mail.in_inbox = false;
                mail.rfc_message_id = "<test-7@example.invalid>".into();
                db.upsert_message(mail).unwrap();
            }
            db.nudge_failed_flags(a).unwrap();
            let op = db.list_due_pending_ops(a).unwrap().remove(0);
            let payload = payload_of(&op);
            assert_eq!(payload.remote_uids, [("INBOX".to_owned(), 7)]);
            let moved = db.moved_imap_sources(a, &payload).unwrap();
            assert!(moved[&payload.remote_uids[0]].1.ambiguous);
            db.mark_op_for_review(&op.op_id, crate::mail::sync::FLAG_RETRIES_EXHAUSTED).unwrap();
            assert!(db.retry_review_op(&op.op_id).unwrap().is_none());
        } else {
            drop(db);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn undo_cancels_the_exact_queued_moves_and_preserves_intervening_flags() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let folder = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    let first = inbox_message(&db, &a, 40, "first");
    let second = inbox_message(&db, &a, 41, "second");
    let queue = |id: &str, action: &str| db.move_with_undo(&ThreadMutationRequest {
        thread_ids: vec![id.into()], action: action.into(), snooze_until: None,
        target_folder_id: (action == "move").then(|| folder.clone()),
    }, false).unwrap();
    let trash = queue(&first, "trash");
    let filed = queue(&second, "move");
    assert_eq!(listed(&db, &a, "trash", None), [first.clone()]);
    assert_eq!(listed(&db, &a, "label", Some(&folder)), [second.clone()]);
    act(&db, &first, "star");
    assert!(db.list_due_pending_ops(&a).unwrap().is_empty());
    assert_eq!(db.sync_pending_count(&a).unwrap(), 0);
    // An expired token must roll back the whole batch, including earlier deletes.
    assert!(db.undo_moves(&[trash.clone(), "expired".into()]).unwrap().is_none());
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 3);
    let unblocked = db.undo_moves(&[trash.clone(), filed.clone()]).unwrap().unwrap();
    assert_eq!(unblocked.into_iter().collect::<Vec<_>>(), [(a.clone(), false)]);
    assert!(db.undo_moves(std::slice::from_ref(&trash)).unwrap().is_none());
    assert!(db.finish_move(&trash).is_empty() && db.finish_move(&filed).is_empty());
    assert_eq!(listed(&db, &a, "inbox", None).len(), 2);
    assert!(db.get_thread_detail(&first).unwrap().unwrap().summary.is_starred);
    let due = db.list_due_pending_ops(&a).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(payload_of(&due[0]).action, "star");
    assert_eq!(db.sync_pending_count(&a).unwrap(), 1);
    let earlier = queue(&second, "archive");
    let later = queue(&second, "trash");
    assert!(db.undo_moves(std::slice::from_ref(&earlier)).unwrap().is_none());
    assert!(db.undo_moves(&[later]).unwrap().is_some());
    assert!(db.undo_moves(&[earlier]).unwrap().is_some());

    let mut junk = source(&a, &format!("{a}:spam"), 10, "junk");
    junk.is_spam = true;
    junk.in_inbox = false;
    let id = db.upsert_message(junk).unwrap();
    let token = db.move_with_undo(&ThreadMutationRequest {
        thread_ids: vec![id.clone()], action: "trash".into(), snooze_until: None, target_folder_id: None,
    }, true).unwrap();
    assert!(listed(&db, &a, "spam", None).is_empty());
    assert!(db.undo_moves(&[token]).unwrap().is_some());
    assert_eq!(listed(&db, &a, "spam", None), [id]);
}

#[test]
fn restoring_puts_mail_back_where_it_was_before_the_trash() {
    let db = Database::open_in_memory().unwrap();
    let a = account(&db);
    let inbox = format!("{a}:inbox");
    let projects = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();

    // From a folder of the user's: back into that folder, not the Inbox.
    let mut filed = source(&a, &projects, 10, "filed");
    filed.in_inbox = false;
    let filed = db.upsert_message(filed).unwrap();
    assert_eq!(listed(&db, &a, "label", Some(&projects)), [filed.clone()]);
    act(&db, &filed, "trash");
    assert!(listed(&db, &a, "label", Some(&projects)).is_empty());
    assert_eq!(listed(&db, &a, "trash", None), [filed.clone()]);
    let ops = act(&db, &filed, "restore");
    assert_eq!(ops.len(), 1);
    let sent = payload_of(&ops[0]);
    assert_eq!((sent.action.as_str(), sent.target_folder_id.as_deref()), ("restore", Some(projects.as_str())));
    assert_eq!(listed(&db, &a, "label", Some(&projects)), [filed.clone()]);
    assert!(listed(&db, &a, "trash", None).is_empty());
    let summary = db.get_thread_detail(&filed).unwrap().unwrap().summary;
    assert!(!summary.is_trash && !summary.in_inbox);
    assert!(!listed(&db, &a, "inbox", None).contains(&filed), "mail from a folder does not turn up in the Inbox");

    // From the Inbox: back into the Inbox, unread as it was.
    let received = inbox_message(&db, &a, 8, "received");
    act(&db, &received, "trash");
    let sent = payload_of(&act(&db, &received, "restore")[0]);
    assert_eq!(sent.target_folder_id.as_deref(), Some(inbox.as_str()));
    let summary = db.get_thread_detail(&received).unwrap().unwrap().summary;
    assert!(summary.in_inbox && !summary.is_trash && summary.is_unread);

    // Archived mail: back into the archive.
    let archived = inbox_message(&db, &a, 9, "archived");
    act(&db, &archived, "archive");
    act(&db, &archived, "trash");
    act(&db, &archived, "restore");
    let summary = db.get_thread_detail(&archived).unwrap().unwrap().summary;
    assert!(summary.is_archived && !summary.in_inbox && !summary.is_trash);
    assert!(listed(&db, &a, "archive", None).contains(&archived));

    // Deleted somewhere else, so nothing is known about where it was: the Inbox.
    let trash = format!("{a}:trash");
    let mut elsewhere = source(&a, &trash, 10, "elsewhere");
    elsewhere.is_trash = true;
    elsewhere.in_inbox = false;
    let elsewhere = db.upsert_message(elsewhere).unwrap();
    let sent = payload_of(&act(&db, &elsewhere, "restore")[0]);
    assert_eq!(sent.target_folder_id.as_deref(), Some(inbox.as_str()));
    assert_eq!(sent.remote_uids, [(db.remote_folder(&a, &trash).unwrap().unwrap(), 7)]);
    assert!(db.get_thread_detail(&elsewhere).unwrap().unwrap().summary.in_inbox);

    // Restoring mail that is not in the Trash does nothing.
    assert!(act(&db, &received, "restore").is_empty());
    assert!(db.get_thread_detail(&received).unwrap().unwrap().summary.in_inbox);
}

/// An IMAP server that lists a Trash folder, finds one message there by Message-ID under
/// UID 31 and accepts everything else.
fn restore_server() -> (crate::mail::imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
    restore_server_finding(&["31"])
}

/// The same server; each search by Message-ID finds the next of `found` (the last one again
/// once they run out).
fn restore_server_finding(found: &'static [&'static str]) -> (crate::mail::imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
    restore_server_with_receipts(found, &[], None)
}

fn message_id_fetch(uid: &str, id: &str) -> String {
    let headers = format!("Message-ID: {id}\r\n\r\n");
    format!("* 1 FETCH (UID {uid} BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{headers})\r\n", headers.len())
}

fn restore_server_with_receipts(
    found: &'static [&'static str], receipts: &'static [&'static str], next: Option<u32>,
) -> (crate::mail::imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
    move_server(found, receipts, next, &[], &[])
}

fn move_server(
    found: &'static [&'static str], receipts: &'static [&'static str], next: Option<u32>,
    versions: &'static [(&'static str, u32)], selects: &'static [Option<u32>],
) -> (crate::mail::imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let (client, wire) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(async move {
        let (read, mut write) = tokio::io::split(wire);
        let mut lines = BufReader::new(read).lines();
        let mut commands = Vec::new();
        let mut searches = 0;
        let mut receipts = receipts.iter();
        let mut searched = String::new();
        let mut selects = selects.iter().copied();
        let version = |name: &str| versions.iter().find(|(f, _)| *f == name.trim_matches('"')).map_or(10, |v| v.1);
        while let Some(line) = lines.next_line().await.unwrap() {
            let (tag, cmd) = line.split_once(' ').unwrap();
            commands.push(cmd.to_owned());
            let mut reply = String::new();
            if cmd.starts_with("LIST ") {
                for name in ["INBOX", "Drafts", "Deleted Messages", "Projects", "Junk", "Archive"] {
                    reply += &format!("* LIST (\\HasNoChildren) \"/\" \"{name}\"\r\n");
                }
            } else if cmd == "CAPABILITY" {
                reply.push_str("* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n");
            } else if let Some(name) = cmd.strip_prefix("SELECT ").or_else(|| cmd.strip_prefix("EXAMINE ")) {
                reply.push_str("* 1 EXISTS\r\n");
                if let Some(epoch) = selects.next().unwrap_or_else(|| Some(version(name))) {
                    reply += &format!("* OK [UIDVALIDITY {epoch}] epoch\r\n");
                }
                reply.push_str("* OK [UIDNEXT 40] next\r\n");
            } else if let Some(rest) = cmd.strip_prefix("STATUS ") {
                if let Some(next) = next {
                    let (name, _) = rest.split_once(" (UIDVALIDITY").unwrap();
                    reply += &format!("* STATUS {name} (UIDVALIDITY {} UIDNEXT {next})\r\n", version(name));
                }
            } else if cmd.starts_with("UID MOVE ") {
                if let Some(receipt) = receipts.next() {
                    if *receipt == "disconnect" { break; }
                    reply += &format!("* OK [COPYUID {receipt}] moved\r\n");
                }
            } else if cmd.starts_with("UID SEARCH UID ") {
                reply.push_str("* SEARCH\r\n");
            } else if let Some(rest) = cmd.strip_prefix("UID FETCH ") {
                let uid = rest.split_whitespace().next().unwrap();
                let id = if uid == "33" && searched == "<test-7@example.invalid>" {
                    "<TEST-7@example.invalid>"
                } else {
                    &searched
                };
                reply += &message_id_fetch(uid, id);
            } else if let Some(id) = cmd.strip_prefix("UID SEARCH HEADER Message-ID ") {
                searched = id.trim_matches('"').to_owned();
                let hits = found[searches.min(found.len() - 1)];
                reply.push_str("* SEARCH");
                if !hits.is_empty() {
                    reply.push(' ');
                    reply.push_str(hits);
                }
                reply.push_str("\r\n");
                searches += 1;
            } else if cmd.starts_with("LOGOUT") {
                reply.push_str("* BYE bye\r\n");
            }
            reply += &format!("{tag} OK done\r\n");
            write.write_all(reply.as_bytes()).await.unwrap();
            if cmd.starts_with("LOGOUT") {
                break;
            }
        }
        commands
    });
    (Box::new(client), task)
}

fn password_secret() -> crate::credentials::AccountSecret {
    crate::credentials::AccountSecret {
        password: Some("fixture".into()), access_token: None, refresh_token: None, expires_at: None, client_id: None,
    }
}

fn position(commands: &[String], wanted: &str) -> usize {
    commands.iter().position(|command| command == wanted).unwrap_or_else(|| panic!("{wanted} not in {commands:?}"))
}

#[tokio::test]
async fn rapid_qq_archive_junk_return_uses_listed_path_instead_of_placeholder() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "qq-return", ProviderKind::Qq, AuthMethod::Password);
    let a = &account.id;
    db.upsert_catalog_folder(a, "Junk", "Junk", "spam", None, 22, None, None).unwrap();
    let thread = inbox_message(&db, a, 7, "rapid");
    act(&db, &thread, "archive");
    act(&db, &thread, "spam");
    let back = act(&db, &thread, "notSpam").remove(0);
    assert_eq!(payload_of(&back).target_folder_id, Some(format!("{a}:archive")));
    let (stream, server) = restore_server_finding(&["31", "32"]);
    let mut session = Some(archive_session(stream).await);
    let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
    drop(session);
    let commands = server.await.unwrap();
    assert!(result.is_ok(), "{result:?} {commands:?}");
    let moves: Vec<_> = commands.iter().filter(|cmd| cmd.starts_with("UID MOVE")).map(String::as_str).collect();
    assert_eq!(moves, [r#"UID MOVE 7 "Archive""#, r#"UID MOVE 31 "Junk""#, r#"UID MOVE 32 "Archive""#]);
    assert!(db.pending_imap_folders(a).unwrap().contains("Archive"));
    assert!(!db.claim_imap_move(a, &back.op_id, "Archive", &Default::default()).unwrap());
}

#[tokio::test]
async fn rapid_moves_check_each_mailbox_version_and_recover_transient_selects() {
    const FOLDERS: &[(&str, u32)] = &[("INBOX", 10), ("Archive", 20), ("Junk", 30)];
    let scenarios: &[(&str, &[Option<u32>], &[&str])] = &[
        ("different", &[], &["20 7 31", "10 31 32", "30 32 34", "10 34 35"]),
        ("missing-inbox", &[None], &[]),
        ("missing-return", &[Some(10), Some(20), None], &[]),
        ("stale-return", &[Some(10), Some(20), Some(9)], &[]),
        ("conflicting-receipt", &[], &["10 7 9"]),
    ];
    for &(case, selects, receipts) in scenarios {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, case, ProviderKind::Qq, AuthMethod::Password);
        let thread = inbox_message(&db, &account.id, 7, "roundtrip");
        let (stream, server) = move_server(&["9 31", "32", "34"], receipts, Some(30), FOLDERS, selects);
        let mut session = Some(archive_session(stream).await);
        act(&db, &thread, "archive");
        let first = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        assert!(first.is_ok(), "{case}: {first:?}");
        for action in ["unarchive", "spam", "notSpam"] {
            act(&db, &thread, action);
        }
        let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        let commands = server.await.unwrap();
        assert!(result.is_ok(), "{case}: {result:?} {commands:?}");
        let moves: Vec<_> = commands.iter().filter(|cmd| cmd.starts_with("UID MOVE")).map(String::as_str).collect();
        assert_eq!(moves, [r#"UID MOVE 7 "Archive""#, r#"UID MOVE 31 "INBOX""#,
            r#"UID MOVE 32 "Junk""#, r#"UID MOVE 34 "INBOX""#], "{case}");
        assert!(db.sync_review_items().unwrap().is_empty());
        assert_eq!(db.count_pending_ops(Some(&account.id)).unwrap(), 0);
        assert_mailbox(&db, &account.id, &thread, "inbox", None, case);
    }
}

#[tokio::test]
async fn rapid_moves_from_drafts_and_sent_keep_their_source_after_a_stale_select() {
    for (name, role) in [("Drafts", "drafts"), ("Sent", "sent")] {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, role, ProviderKind::Qq, AuthMethod::Password);
        let a = &account.id;
        let folder = db.upsert_catalog_folder(a, name, name, role, None, 20, None, None).unwrap();
        let mut mail = source(a, &folder, 10, role);
        mail.in_inbox = false;
        mail.is_sent = role == "sent";
        mail.is_draft = role == "drafts";
        let thread = db.upsert_message(mail).unwrap();
        let (stream, server) = move_server(&[""], &["20 7 31", "10 31 32", "30 32 34", "10 34 35"],
            Some(30), &[("Archive", 20), ("Junk", 30)], &[Some(10), Some(20), Some(9)]);
        let mut session = Some(archive_session(stream).await);
        act(&db, &thread, "archive");
        crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
        for action in ["unarchive", "spam", "notSpam"] {
            act(&db, &thread, action);
        }
        assert_mailbox(&db, a, &thread, role, None, "before the server catches up");
        let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        let commands = server.await.unwrap();
        assert!(result.is_ok(), "{role}: {result:?} {commands:?}");
        let moves: Vec<_> = commands.iter().filter(|cmd| cmd.starts_with("UID MOVE")).map(String::as_str).collect();
        assert_eq!(moves, [r#"UID MOVE 7 "Archive""#, &format!(r#"UID MOVE 31 "{name}""#),
            r#"UID MOVE 32 "Junk""#, &format!(r#"UID MOVE 34 "{name}""#)], "{role}");
        assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 0);
        assert_mailbox(&db, a, &thread, role, None, "after the server confirms the moves");
    }
}

#[tokio::test]
async fn rapid_moves_rebind_a_confirmed_return_to_the_new_inbox_version() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "return-version", ProviderKind::Qq, AuthMethod::Password);
    let thread = inbox_message(&db, &account.id, 7, "roundtrip");
    let (stream, server) = move_server(&[""], &["20 7 31", "11 31 32", "30 32 34"], Some(30),
        &[("INBOX", 11), ("Archive", 20), ("Junk", 30)], &[Some(10)]);
    let mut session = Some(archive_session(stream).await);
    act(&db, &thread, "archive");
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    act(&db, &thread, "unarchive");
    act(&db, &thread, "spam");
    let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
    drop(session);
    let commands = server.await.unwrap();
    assert!(result.is_ok(), "{result:?} {commands:?}");
    assert_eq!(commands.iter().filter(|cmd| cmd.ends_with(r#" "Junk""#)).map(String::as_str).collect::<Vec<_>>(),
        [r#"UID MOVE 32 "Junk""#]);
    assert_eq!(db.count_pending_ops(Some(&account.id)).unwrap(), 0);
}

#[tokio::test]
async fn rapid_moves_wait_for_fetch_when_the_return_uid_is_unverified() {
    use crate::mail::{imap, sync::drain_pending_ops};
    for (case, receipts, epoch) in [("missing", &["20 7 31"][..], 11), ("conflicting", &["20 7 31", "20 31 32"][..], 10)] {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, case, ProviderKind::Qq, AuthMethod::Password);
        let a = &account.id;
        let thread = inbox_message(&db, a, 7, "roundtrip");
        let versions: &[(&str, u32)] = if epoch == 11 { &[("INBOX", 11), ("Archive", 20)] } else { &[("Archive", 20)] };
        let (stream, server) = move_server(&[""], receipts, Some(30), versions, &[Some(10)]);
        let mut session = Some(archive_session(stream).await);
        act(&db, &thread, "archive");
        drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
        act(&db, &thread, "unarchive");
        act(&db, &thread, "spam");
        let result = drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        let commands = server.await.unwrap();
        assert_eq!(result.unwrap_err(), imap::MOVED_UID_PENDING, "{case}: {commands:?}");
        assert_eq!(commands.iter().filter(|c| c.starts_with("UID MOVE")).count(), 2);
        assert!(db.sync_review_items().unwrap().is_empty());
        let mut mail = source(a, &format!("{a}:inbox"), epoch, "roundtrip-7");
        mail.remote_uid = Some(32);
        mail.id = format!("{a}:inbox:imap:{epoch}:32");
        mail.provider_msg_id = Some(mail.id.clone());
        assert_eq!(db.upsert_message(mail).unwrap(), thread);
        db.finish_imap_folder(&format!("{a}:inbox"), epoch, 33, &[], &[], &[]).unwrap();
        db.finish_folder_moves(&format!("{a}:inbox")).unwrap();
        let (stream, server) = move_server(&[""], &[], None, versions, &[]);
        let mut session = Some(archive_session(stream).await);
        drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
        drop(session);
        let commands = server.await.unwrap();
        assert_eq!(commands.iter().filter(|c| c.starts_with("UID MOVE")).collect::<Vec<_>>(), [r#"UID MOVE 32 "Junk""#]);
        assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 0);
    }
}

#[tokio::test]
async fn rapid_moves_reject_a_real_directory_reset() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "reset", ProviderKind::Qq, AuthMethod::Password);
    let thread = inbox_message(&db, &account.id, 7, "reset");
    let (stream, server) = move_server(&["31"], &["20 7 31"], Some(30), &[("Archive", 20)],
        &[Some(10), Some(21), Some(21), Some(21)]);
    let mut session = Some(archive_session(stream).await);
    act(&db, &thread, "archive");
    act(&db, &thread, "spam");
    let error = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap_err();
    drop(session);
    let commands = server.await.unwrap();
    assert_eq!(error, crate::mail::imap::CHANGED_FOLDER);
    assert_eq!(commands.iter().filter(|c| c.starts_with("UID MOVE")).count(), 1);
    assert_eq!(db.sync_review_items().unwrap().len(), 1);
}

#[tokio::test]
async fn rapid_imap_actions_wait_for_the_new_uid_instead_of_reviewing_the_folder() {
    for follow in ["read", "spam", "unarchive"] {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, "delay", ProviderKind::CustomImap, AuthMethod::Password);
        let a = &account.id;
        db.upsert_catalog_folder(a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
        db.upsert_catalog_folder(a, "Junk", "Junk", "spam", None, 22, None, None).unwrap();
        let thread = inbox_message(&db, a, 7, "fast");
        let (stream, server) = restore_server_finding(&["", "31", "", "32", "", "33"]);
        let mut session = Some(archive_session(stream).await);
        act(&db, &thread, "archive");
        crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
        act(&db, &thread, follow);
        if follow == "unarchive" {
            act(&db, &thread, "spam");
        }
        if follow != "read" {
            act(&db, &thread, "notSpam");
        }
        let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        let commands = server.await.unwrap();
        assert!(result.is_ok(), "{follow}: {result:?}, {commands:?}");
        let writes: Vec<_> = commands.iter().filter(|c| c.starts_with("UID MOVE") || c.starts_with("UID STORE"))
            .map(String::as_str).collect();
        let expected = match follow {
            "unarchive" => vec![r#"UID MOVE 7 "Archive""#, r#"UID MOVE 31 "INBOX""#, r#"UID MOVE 32 "Junk""#, r#"UID MOVE 33 "INBOX""#],
            "read" => vec![r#"UID MOVE 7 "Archive""#, r"UID STORE 31 +FLAGS.SILENT (\Seen)"],
            _ => vec![r#"UID MOVE 7 "Archive""#, r#"UID MOVE 31 "Junk""#, r#"UID MOVE 32 "Archive""#],
        };
        assert_eq!(writes, expected, "{follow}");
        assert!(db.sync_review_items().unwrap().is_empty());
        assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 0);
    }
}

#[tokio::test]
async fn rapid_imap_actions_rebind_after_a_full_pull_if_search_is_stale() {
    verify_rebind_after_pull(&[]).await;
}

#[tokio::test]
async fn rapid_moves_wait_for_a_pull_when_select_keeps_omitting_the_version() {
    verify_rebind_after_pull(&[None, None, None]).await;
}

async fn verify_rebind_after_pull(selects: &'static [Option<u32>]) {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "fetch-lag", ProviderKind::CustomImap, AuthMethod::Password);
    let a = &account.id;
    let archive = db.upsert_catalog_folder(a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
    let thread = inbox_message(&db, a, 7, "later");
    let op = act(&db, &thread, "archive").remove(0);
    db.complete_pending_op(&op.op_id).unwrap();
    act(&db, &thread, "unarchive");
    act(&db, &thread, "read");
    let (stream, server) = move_server(&[""], &[], None, &[], selects);
    let mut session = Some(archive_session(stream).await);
    let result = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
    assert_eq!(result.unwrap_err(), crate::mail::imap::MOVED_UID_PENDING);
    drop(session);
    assert!(server.await.unwrap().iter().all(|cmd| !cmd.starts_with("UID MOVE") && !cmd.starts_with("UID STORE")));
    assert!(db.sync_review_items().unwrap().is_empty());
    assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 2);
    assert!(db.list_due_pending_ops(a).unwrap().is_empty());
    db.finish_imap_folder(&format!("{a}:inbox"), 10, 8, &[7], &[], &[]).unwrap();
    db.finish_folder_moves(&archive).unwrap();
    db.finish_folder_moves(&archive).unwrap();
    let mut mail = source(a, &archive, 10, "later");
    mail.in_inbox = false;
    mail.rfc_message_id = "<later-7@example.invalid>".into();
    mail.remote_uid = Some(41);
    mail.id = format!("{archive}:10:41");
    assert_eq!(db.upsert_message(mail).unwrap(), thread);
    assert_mailbox(&db, a, &thread, "inbox", None, "during retry");
    let (stream, server) = restore_server_finding(&["42"]);
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    assert!(position(&commands, r#"UID MOVE 41 "INBOX""#) < position(&commands, r"UID STORE 42 +FLAGS.SILENT (\Seen)"));
    assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 0);
}

#[tokio::test]
async fn sidebar_moves_apply_batched_stars_and_reads_to_the_new_uids_before_fetch() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "rapid-flags", ProviderKind::CustomImap, AuthMethod::Password);
    let a = &account.id;
    db.upsert_catalog_folder(a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
    // UIDs 31 and 32 are allocated after these two moves.
    db.set_folder_sync_info(a, "Archive", 10, 31).unwrap();
    let first = inbox_message(&db, a, 7, "first");
    let second = inbox_message(&db, a, 8, "second");
    for thread in [&first, &second] {
        let op = act(&db, thread, "archive").remove(0);
        db.complete_pending_op(&op.op_id).unwrap();
    }
    for action in ["star", "read"] {
        act(&db, &first, action);
        act(&db, &second, action);
    }
    let (stream, server) = restore_server_finding(&["31", "32", "31", "32"]);
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    let writes: Vec<_> = commands.iter().filter(|cmd| cmd.starts_with("UID STORE")).map(String::as_str).collect();
    assert_eq!(writes, [r"UID STORE 31,32 +FLAGS.SILENT (\Flagged)", r"UID STORE 31,32 +FLAGS.SILENT (\Seen)"], "{commands:?}");
    assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 0);
}

#[tokio::test]
async fn sidebar_moves_follow_confirmed_server_destinations_before_fetch() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "rapid", ProviderKind::CustomImap, AuthMethod::Password);
    let a = &account.id;
    let junk = db.upsert_catalog_folder(a, "Junk", "Junk", "spam", None, 20, None, None).unwrap();
    let archive = db.upsert_catalog_folder(a, "Archive", "Archive", "archive", None, 21, None, None).unwrap();
    db.set_folder_sync_info(a, "Junk", 10, 8).unwrap();
    db.set_folder_sync_info(a, "Archive", 10, 8).unwrap();
    let mut mail = source(a, &archive, 10, "repeat");
    mail.in_inbox = false;
    let thread = db.upsert_message(mail).unwrap();
    for action in ["spam", "archive", "unarchive", "notSpam"] {
        act(&db, &thread, action);
    }
    let (stream, server) = restore_server_finding(&["31", "32", "33"]);
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    let moves: Vec<_> = commands.iter().filter(|cmd| cmd.starts_with("UID MOVE")).map(String::as_str).collect();
    assert_eq!(moves, [r#"UID MOVE 7 "Junk""#, r#"UID MOVE 31 "Archive""#,
                       r#"UID MOVE 32 "Junk""#, r#"UID MOVE 33 "Archive""#], "{commands:?}");
    assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 0);
    assert!(listed(&db, a, "spam", Some(&junk)).is_empty());
}

#[tokio::test]
async fn nested_moves_restore_from_the_intermediate_folder_before_fetch() {
    for (role, action, name) in [("spam", "notSpam", "Junk"), ("trash", "restore", "Deleted Messages")] {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, "nested-imap", ProviderKind::CustomImap, AuthMethod::Password);
        let a = &account.id;
        let folder = db.upsert_catalog_folder(a, name, name, role, None, 20, None, None).unwrap();
        let mut mail = source(a, &folder, 10, "intermediate");
        mail.in_inbox = false;
        mail.is_spam = role == "spam";
        mail.is_trash = role == "trash";
        let thread = db.upsert_message(mail).unwrap();
        let op = act(&db, &thread, "archive").remove(0);
        db.complete_pending_op(&op.op_id).unwrap();
        db.finish_imap_folder(&folder, 10, 8, &[7], &[], &[]).unwrap();
        let mut archived = source(a, &format!("{a}:archive"), 10, "intermediate");
        archived.in_inbox = false;
        let current = db.upsert_message(archived).unwrap();
        act(&db, &current, "unarchive");
        act(&db, &current, action);
        assert_mailbox(&db, a, &current, "inbox", None, action);
        let (stream, server) = restore_server();
        let mut session = Some(archive_session(stream).await);
        crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
        drop(session);
        let commands = server.await.unwrap();
        let moved = position(&commands, &format!("UID MOVE 7 \"{name}\""));
        let restored = position(&commands, "UID MOVE 31 \"INBOX\"");
        assert!(moved < restored, "{commands:?}");
        assert!(!commands.iter().any(|cmd| cmd == "UID MOVE 7 \"INBOX\""));
    }
}

#[tokio::test]
async fn imap_quick_not_spam_returns_the_new_uid_to_its_original_folder() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "spam-imap", ProviderKind::CustomImap, AuthMethod::Password);
    let a = &account.id;
    let projects = db.upsert_catalog_folder(a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    let mut mail = source(a, &projects, 10, "filed");
    mail.in_inbox = false;
    let thread = db.upsert_message(mail).unwrap();
    act(&db, &thread, "spam");
    act(&db, &thread, "notSpam");
    let (stream, server) = restore_server();
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    let moved = position(&commands, "UID MOVE 7 \"Junk\"");
    let searched = position(&commands, "UID SEARCH HEADER Message-ID \"<filed@example.invalid>\"");
    let restored = position(&commands, "UID MOVE 31 \"Projects\"");
    assert!(moved < searched && searched < restored, "{commands:?}");
    assert_eq!(db.count_pending_ops(Some(a)).unwrap(), 0);
}

#[tokio::test]
async fn imap_restore_finds_mail_the_server_moved_before_it_was_read_again() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "restore-imap", ProviderKind::CustomImap, AuthMethod::Password);
    let a = account.id.clone();
    let thread = inbox_message(&db, &a, 7, "question");

    // Deleted and restored in one go (the undo): the server gives the mail a new number in
    // its Trash that no sync has read yet.
    act(&db, &thread, "trash");
    act(&db, &thread, "restore");
    assert!(db.get_thread_detail(&thread).unwrap().unwrap().summary.in_inbox);
    let (stream, server) = restore_server();
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    let trashed = position(&commands, "UID MOVE 7 \"Deleted Messages\"");
    let searched = position(&commands, "UID SEARCH HEADER Message-ID \"<question-7@example.invalid>\"");
    let restored = position(&commands, "UID MOVE 31 \"INBOX\"");
    assert!(trashed < searched && searched < restored, "{commands:?}");
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
}

#[tokio::test]
async fn a_message_kept_in_two_folders_goes_back_to_both() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "restore-copies", ProviderKind::CustomImap, AuthMethod::Password);
    let a = account.id.clone();
    let inbox = format!("{a}:inbox");
    let projects = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();

    // A note to oneself: the received copy in the Inbox and a second copy in a folder.
    let thread = inbox_message(&db, &a, 7, "note");
    let mut copy = source(&a, &projects, 10, "note");
    copy.rfc_message_id = "<note-7@example.invalid>".into();
    copy.in_inbox = false;
    assert_eq!(db.upsert_message(copy).unwrap(), thread, "both copies are one conversation");

    act(&db, &thread, "trash");
    assert!(listed(&db, &a, "inbox", None).is_empty() && listed(&db, &a, "label", Some(&projects)).is_empty());
    let ops = act(&db, &thread, "restore");
    let targets: Vec<_> = ops.iter().map(|op| payload_of(op).target_folder_id).collect();
    assert_eq!(targets, [Some(inbox), Some(projects.clone())], "one move per place, the Inbox first");
    assert_eq!(listed(&db, &a, "inbox", None), [thread.clone()]);
    assert_eq!(listed(&db, &a, "label", Some(&projects)), [thread.clone()]);

    // The server holds both copies in its Trash under numbers no sync has read. Each restore
    // takes one of them, so neither place ends up with two.
    let (stream, server) = restore_server_with_receipts(&["30 31", "30"], &["10 7 31", "10 7 30"], None);
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    let first = position(&commands, "UID MOVE 31 \"INBOX\"");
    let second = position(&commands, "UID MOVE 30 \"Projects\"");
    assert!(first < second, "{commands:?}");
    assert!(!commands.iter().any(|command| command.starts_with("UID MOVE 30,31") || command.starts_with("UID MOVE 31,30")), "{commands:?}");
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);

    // Trashed and restored a second time, both copies still have a place of their own.
    act(&db, &thread, "trash");
    assert_eq!(act(&db, &thread, "restore").len(), 2);
}

#[tokio::test]
async fn imap_restore_leaves_an_older_copy_in_the_trash() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "restore-one", ProviderKind::CustomImap, AuthMethod::Password);
    let a = account.id.clone();
    let thread = inbox_message(&db, &a, 7, "question");
    act(&db, &thread, "trash");
    act(&db, &thread, "restore");

    // The Trash also holds a copy of the same message that was deleted long before.
    let (stream, server) = restore_server_with_receipts(&["12 31"], &[], Some(30));
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    position(&commands, "UID MOVE 31 \"INBOX\"");
    assert!(!commands.iter().any(|command| command.starts_with("UID MOVE 12")), "{commands:?}");
}

#[tokio::test]
async fn imap_restore_after_a_sync_moves_the_trashed_copy_to_its_old_folder() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "restore-later", ProviderKind::CustomImap, AuthMethod::Password);
    let a = account.id.clone();
    let projects = db.upsert_catalog_folder(&a, "Projects", "Projects", "label", None, 20, None, None).unwrap();
    let mut filed = source(&a, &projects, 10, "filed");
    filed.in_inbox = false;
    let before = db.upsert_message(filed).unwrap();
    for op in act(&db, &before, "trash") {
        db.complete_pending_op(&op.op_id).unwrap();
    }

    // The next sync: gone from Projects, read again in the Trash under a new number.
    db.finish_imap_folder(&projects, 10, 8, &[7], &[], &[]).unwrap();
    let trash = format!("{a}:trash");
    let mut moved = source(&a, &trash, 10, "filed");
    moved.id = format!("{trash}:10:31");
    moved.provider_msg_id = Some(moved.id.clone());
    moved.remote_uid = Some(31);
    moved.is_trash = true;
    moved.in_inbox = false;
    let after = db.upsert_message(moved).unwrap();
    assert_eq!(listed(&db, &a, "trash", None), [after.clone()]);

    // Asked for under the identifier the conversation had when it was deleted (the undo
    // keeps that one) as well as under the current one.
    let ops = act(&db, &before, "restore");
    assert_eq!(ops.len(), 1);
    let sent = payload_of(&ops[0]);
    assert_eq!(sent.target_folder_id.as_deref(), Some(projects.as_str()));
    assert_eq!(sent.remote_uids, [(db.remote_folder(&a, &trash).unwrap().unwrap(), 31)]);
    assert_eq!(listed(&db, &a, "label", Some(&projects)), [after.clone()], "listed in its old folder right away");
    assert!(listed(&db, &a, "trash", None).is_empty());
    assert!(!listed(&db, &a, "inbox", None).contains(&after));

    let (stream, server) = restore_server();
    let mut session = Some(archive_session(stream).await);
    crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await.unwrap();
    drop(session);
    let commands = server.await.unwrap();
    position(&commands, "UID MOVE 31 \"Projects\"");
    assert!(commands.iter().all(|command| !command.starts_with("UID SEARCH")), "{commands:?}");
    assert_eq!(db.count_pending_ops(Some(&a)).unwrap(), 0);
}

#[test]
fn each_kind_of_mailbox_is_told_where_restored_mail_goes() {
    let db = Database::open_in_memory().unwrap();
    let destination = |account: &Account, folder: &str| {
        crate::mail::sync::restore_destination(&db, account, folder).unwrap()
    };

    let imap = own_account(&db, "where-imap", ProviderKind::CustomImap, AuthMethod::Password);
    let projects = db.upsert_catalog_folder(&imap.id, "Projects", "Work/Projects", "label", None, 20, None, None).unwrap();
    assert_eq!(destination(&imap, &format!("{}:inbox", imap.id)), None, "the Inbox is the default");
    assert_eq!(destination(&imap, &projects).as_deref(), Some("Work/Projects"));
    assert_eq!(destination(&imap, "a folder that was deleted"), None);

    // Gmail keeps user labels but removes Inbox and Spam when trashing mail.
    let gmail = own_account(&db, "where-gmail", ProviderKind::Gmail, AuthMethod::Oauth);
    let label = db.upsert_catalog_folder(&gmail.id, "Receipts", "Label_7", "label", None, 20, None, None).unwrap();
    assert_eq!(destination(&gmail, &format!("{}:inbox", gmail.id)).as_deref(), Some("INBOX"));
    assert_eq!(destination(&gmail, &format!("{}:spam", gmail.id)).as_deref(), Some("SPAM"));
    assert_eq!(destination(&gmail, &label), None);

    // Outlook addresses its own folders by well-known names and the user's by identifier.
    let outlook = own_account(&db, "where-outlook", ProviderKind::Outlook, AuthMethod::Oauth);
    let folder = db.upsert_catalog_folder(&outlook.id, "Clients", "AAMkAD-clients", "label", None, 20, None, None).unwrap();
    assert_eq!(destination(&outlook, &format!("{}:inbox", outlook.id)), None);
    assert_eq!(destination(&outlook, &format!("{}:sent", outlook.id)).as_deref(), Some("sentitems"));
    assert_eq!(destination(&outlook, &format!("{}:drafts", outlook.id)).as_deref(), Some("drafts"));
    assert_eq!(destination(&outlook, &folder).as_deref(), Some("AAMkAD-clients"));
}

#[test]
fn gmail_and_outlook_syncs_keep_read_and_star_changes_that_still_wait_to_be_sent() {
    for provider in [ProviderKind::Gmail, ProviderKind::Outlook] {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, "api-flags", provider.clone(), AuthMethod::Oauth);
        let a = account.id.clone();
        let inbox = format!("{a}:inbox");
        // A message as the Gmail or Outlook sync stores it: no UID, its provider id.
        let fetched = |n: u32, unread: bool, starred: bool| {
            let mut m = source(&a, &inbox, 0, &format!("api{n}"));
            m.id = format!("{a}:api:m{n}");
            m.remote_uid = None;
            m.uid_validity = None;
            m.provider_msg_id = Some(format!("m{n}"));
            m.rfc_message_id = format!("<api-{n}@example.invalid>");
            (m.is_unread, m.is_starred) = (unread, starred);
            m
        };
        let first = db.upsert_message(fetched(1, true, false)).unwrap();
        let second = db.upsert_message(fetched(2, true, false)).unwrap();
        // What the server says, written as the sync writes it.
        let sync = |one: (bool, bool), two: (bool, bool)| {
            db.upsert_received_messages_batch(vec![(fetched(1, one.0, one.1), None), (fetched(2, two.0, two.1), None)]).unwrap();
        };
        let state = |thread: &str| {
            let summary = db.get_thread_detail(thread).unwrap().unwrap().summary;
            (summary.is_unread, summary.is_starred)
        };

        // Marked read here, not sent yet: the server's older "unread" does not undo it.
        let op = act(&db, &first, "read").remove(0);
        assert_eq!(payload_of(&op).provider_msg_ids, ["m1"], "{provider:?}");
        sync((true, false), (true, false));
        assert_eq!((state(&first), state(&second)), ((false, false), (true, false)), "{provider:?}");
        db.fail_pending_op(&op.op_id, "timeout").unwrap();
        sync((true, false), (true, false));
        assert_eq!(state(&first), (false, false), "{provider:?}: retried later, still wins");
        db.mark_op_for_review(&op.op_id, "refused").unwrap();
        sync((true, false), (true, false));
        assert_eq!(state(&first), (true, false), "{provider:?}: given up, the server applies");

        // Sent: the server's flags apply, including later changes made elsewhere.
        let op = act(&db, &first, "read").remove(0);
        db.complete_pending_op(&op.op_id).unwrap();
        sync((false, false), (false, false));
        assert_eq!((state(&first), state(&second)), ((false, false), (false, false)), "{provider:?}");
        sync((true, false), (false, false));
        assert_eq!(state(&first), (true, false), "{provider:?}: nothing queued, the server applies");

        // Only the flag the change sets: a queued star is kept, the read mark follows the server.
        let op = act(&db, &first, "star").remove(0);
        sync((false, false), (false, true));
        assert_eq!((state(&first), state(&second)), ((false, true), (false, true)), "{provider:?}");
        db.complete_pending_op(&op.op_id).unwrap();
        sync((false, false), (false, true));
        assert_eq!(state(&first), (false, false), "{provider:?}");
    }
}

/// A server can name fewer letters than it was asked to move, when another program erased one of
/// them. What contradicts the request proves nothing about where the letters are.
#[tokio::test]
async fn a_receipt_may_leave_letters_out_but_not_contradict_the_request() {
    for (receipt, letters) in [
        ("10 7:8 31:32", Some(2)),
        ("10 7 31", Some(1)),
        ("10 7:8 31", None),
        ("10 7,9 31,32", None),
        ("10 7,8 31,31", None),
        ("10 7,8 31,0", None),
        ("0 7:8 31:32", None),
    ] {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, "receipt", ProviderKind::CustomImap, AuthMethod::Password);
        let a = &account.id;
        let thread = inbox_message(&db, a, 7, "question");
        let mut answer = source(a, &format!("{a}:inbox"), 10, "answer");
        answer.id = format!("{a}:inbox:10:8");
        answer.provider_msg_id = Some(answer.id.clone());
        answer.remote_uid = Some(8);
        answer.in_reply_to = "<question-7@example.invalid>".into();
        assert_eq!(db.upsert_message(answer).unwrap(), thread);
        act(&db, &thread, "archive");
        let receipts: &'static [&'static str] = Box::leak(Box::new([receipt]));
        let (stream, server) = restore_server_with_receipts(&[], receipts, Some(30));
        let mut session = Some(archive_session(stream).await);
        let _ = crate::mail::sync::drain_pending_ops(&db, &account, &password_secret(), &mut session, |_| {}).await;
        drop(session);
        assert!(server.await.unwrap().iter().any(|command| command.starts_with("UID MOVE 7,8 ")), "{receipt}");
        let review: Vec<_> = db.sync_review_items().unwrap().into_iter().map(|item| item.reason).collect();
        let Some(letters) = letters else {
            assert_eq!(review.len(), 1, "{receipt}: {review:?}");
            continue;
        };
        assert!(review.is_empty(), "{receipt}: {review:?}");
        // The Inbox is read before the Archive: what was moved is still here, what was erased is not.
        db.finish_imap_folder(&format!("{a}:inbox"), 10, 9, &[7, 8], &[], &[]).unwrap();
        assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), letters, "{receipt}");
    }
}

/// A letter as the Gmail or Outlook sync stores it: no number, its id on the server instead.
fn cloud_letter(a: &str, role: &str, name: &str, answers: Option<&str>) -> UpsertMessageInput {
    let mut letter = source(a, &format!("{a}:{role}"), 0, name);
    letter.id = format!("{a}:api:{name}");
    (letter.remote_uid, letter.uid_validity) = (None, None);
    letter.provider_msg_id = Some(name.into());
    letter.in_reply_to = answers.map(|name| format!("<{name}@example.invalid>")).unwrap_or_default();
    (letter.in_inbox, letter.is_draft, letter.is_unread) = (role == "inbox", role == "drafts", role == "inbox");
    letter
}

/// Every change to a draft on the server makes another version of it, which the next save does
/// not know, and a draft that was moved is no longer where it is looked for.
#[test]
fn a_change_to_a_conversation_leaves_the_draft_in_it_alone() {
    for provider in [ProviderKind::Gmail, ProviderKind::Outlook] {
        let db = Database::open_in_memory().unwrap();
        let account = own_account(&db, "cloud", provider.clone(), AuthMethod::Oauth);
        let a = &account.id;
        let projects = db.upsert_folder(a, "Projects", "projects", "label", None, 20).unwrap();
        let thread = db.upsert_message(cloud_letter(a, "inbox", "question", None)).unwrap();
        assert_eq!(db.upsert_message(cloud_letter(a, "drafts", "reply", Some("question"))).unwrap(), thread);
        let named = |ops: Vec<PendingOp>| ops.iter().flat_map(|op| payload_of(op).provider_msg_ids).collect::<Vec<_>>();
        for action in ["read", "star", "unstar", "archive", "unarchive"] {
            assert_eq!(named(act(&db, &thread, action)), ["question"], "{provider:?}: {action}");
        }
        let moved = ThreadMutationRequest {
            thread_ids: vec![thread.clone()], action: "move".into(), target_folder_id: Some(projects.clone()), snooze_until: None,
        };
        assert_eq!(named(db.mutate_threads(&moved).unwrap()), ["question"], "{provider:?}");
        assert!(listed(&db, a, "inbox", None).is_empty(), "{provider:?}");
        assert_eq!(listed(&db, a, "label", Some(&projects)), [thread.clone()], "{provider:?}");
        assert_eq!(listed(&db, a, "drafts", None), [thread.clone()], "{provider:?}");
        assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().summary.folder_id, projects, "{provider:?}");

        // Where the draft itself is unread or starred, and where it is all there is, it is meant too.
        let mut unread = cloud_letter(a, "drafts", "unread", Some("question"));
        (unread.is_unread, unread.is_starred) = (true, true);
        assert_eq!(db.upsert_message(unread).unwrap(), thread);
        for action in ["read", "unstar"] {
            assert!(named(act(&db, &thread, action)).contains(&"unread".to_owned()), "{provider:?}: {action}");
        }
        let alone = db.upsert_message(cloud_letter(a, "drafts", "alone", None)).unwrap();
        assert_eq!(named(act(&db, &alone, "star")), ["alone"], "{provider:?}");
    }
}

/// Gmail keeps every earlier version of a draft in the Trash, where nobody put it.
#[test]
fn earlier_versions_of_a_draft_do_not_come_back_with_their_conversation() {
    let db = Database::open_in_memory().unwrap();
    let account = own_account(&db, "cloud", ProviderKind::Gmail, AuthMethod::Oauth);
    let a = &account.id;
    let named = |ops: Vec<PendingOp>| ops.iter().flat_map(|op| payload_of(op).provider_msg_ids).collect::<Vec<_>>();
    let thread = db.upsert_message(cloud_letter(a, "inbox", "question", None)).unwrap();
    let mut earlier = cloud_letter(a, "drafts", "earlier", Some("question"));
    earlier.is_trash = true;
    assert_eq!(db.upsert_message(earlier).unwrap(), thread);
    act(&db, &thread, "trash");
    assert_eq!(named(act(&db, &thread, "restore")), ["question"]);
    assert_eq!(listed(&db, a, "inbox", None), [thread]);
    assert!(listed(&db, a, "drafts", None).is_empty());

    // One that was thrown away comes back like any other letter.
    let alone = db.upsert_message(cloud_letter(a, "drafts", "alone", None)).unwrap();
    act(&db, &alone, "trash");
    assert_eq!(named(act(&db, &alone, "restore")), ["alone"]);
    assert_eq!(listed(&db, a, "drafts", None), [alone]);
}

/// What is in a folder for drafts is a draft even without a mark, so it matters what a folder is
/// taken for.
#[test]
fn a_folder_is_read_again_when_it_turns_out_to_be_for_drafts() {
    let db = Database::open_in_memory().unwrap();
    let a = own_account(&db, "named", ProviderKind::CustomImap, AuthMethod::Password).id;
    let folder = db.upsert_folder(&a, "Entwürfe", "Entw&APw-rfe", "label", None, 12).unwrap();
    let snapshot = format!("imap_snapshot:{folder}");
    for (role, kept) in [("label", true), ("drafts", false), ("drafts", true), ("label", false)] {
        db.set_sync_cursor(&a, &snapshot, "read").unwrap();
        db.upsert_folder(&a, "Entwürfe", "Entw&APw-rfe", role, None, 12).unwrap();
        assert_eq!(db.get_sync_cursor(&a, &snapshot).unwrap().is_some(), kept, "{role}");
    }
}

/// Whole sync rounds against a small IMAP server in memory. Like a real one it keeps folders,
/// numbers and flags. It can keep mail the way Gmail does, and it can lose the connection at any
/// command.
mod imap_rounds {
    use super::*;
    use crate::mail::imap::{BoxedStream, ImapSession};
    use mail_parser::MessageParser;
    use std::collections::{BTreeMap, BTreeSet};
    use tokio::io::{AsyncBufReadExt, BufReader, DuplexStream};

    const ALL_MAIL: &str = "[Gmail]/All Mail";
    const GMAIL_DRAFTS: &str = "[Gmail]/Drafts";
    const GMAIL_SENT: &str = "[Gmail]/Sent Mail";
    const GMAIL_SPAM: &str = "[Gmail]/Spam";
    const GMAIL_TRASH: &str = "[Gmail]/Trash";

    #[derive(Clone)]
    struct Letter {
        /// The same for every listing of one Gmail message.
        id: u64,
        uid: u32,
        flags: BTreeSet<String>,
        raw: Vec<u8>,
    }

    #[derive(Clone)]
    struct Folder {
        attr: &'static str,
        epoch: u32,
        next: u32,
        mail: Vec<Letter>,
    }

    fn folder(attr: &'static str, epoch: u32) -> Folder {
        Folder { attr, epoch, next: 1, mail: Vec::new() }
    }

    /// The connection goes before the server did what it was told, or with the answer only.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Cut {
        Before,
        After,
    }

    struct Server {
        folders: BTreeMap<String, Folder>,
        gmail: bool,
        can: &'static str,
        last_id: u64,
        /// What becomes of a message that is stored here.
        rewrite: fn(Vec<u8>) -> Vec<u8>,
        cut: Option<(&'static str, Cut)>,
        refuse: Option<&'static str>,
        log: Vec<String>,
        /// Bytes of whole messages that were read.
        read: usize,
    }

    type Shared = Arc<Mutex<Server>>;

    fn server(gmail: bool) -> Shared {
        let folders = if gmail {
            vec![
                ("INBOX", folder("", 1)),
                (ALL_MAIL, folder("\\All", 2)),
                (GMAIL_DRAFTS, folder("\\Drafts", 3)),
                (GMAIL_SENT, folder("\\Sent", 4)),
                (GMAIL_SPAM, folder("\\Junk", 5)),
                (GMAIL_TRASH, folder("\\Trash", 6)),
                ("Projects", folder("", 7)),
            ]
        } else {
            vec![
                ("INBOX", folder("", 10)),
                ("Sent", folder("\\Sent", 20)),
                ("Drafts", folder("\\Drafts", 30)),
                ("Archive", folder("\\Archive", 40)),
                ("Trash", folder("\\Trash", 50)),
                ("Junk", folder("\\Junk", 60)),
                ("Projects", folder("", 70)),
            ]
        };
        Arc::new(Mutex::new(Server {
            folders: folders.into_iter().map(|(name, folder)| (name.to_owned(), folder)).collect(),
            gmail,
            can: if gmail { "IMAP4rev1 X-GM-EXT-1 UIDPLUS MOVE" } else { "IMAP4rev1 UIDPLUS MOVE" },
            last_id: 0,
            rewrite: |raw| raw,
            cut: None,
            refuse: None,
            log: Vec::new(),
            read: 0,
        }))
    }

    fn letter(id: &str, from: &str, subject: &str, answers: Option<&str>) -> Vec<u8> {
        let reply = answers.map(|id| format!("In-Reply-To: <{id}>\r\nReferences: <{id}>\r\n")).unwrap_or_default();
        format!(
            "Message-ID: <{id}>\r\nFrom: {from}\r\nTo: you@example.invalid\r\nSubject: {subject}\r\n\
             Date: Thu, 01 Jan 2026 10:00:00 +0000\r\n{reply}\r\nbody of {subject}\r\n"
        )
        .into_bytes()
    }

    fn message_id(raw: &[u8]) -> String {
        MessageParser::default().parse(raw).and_then(|m| m.message_id().map(str::to_owned)).unwrap_or_default()
    }

    fn subject(raw: &[u8]) -> String {
        MessageParser::default().parse(raw).and_then(|m| m.subject().map(str::to_owned)).unwrap_or_default()
    }

    /// The name in quotes, or the first word.
    fn named(text: &str) -> String {
        text.split('"').nth(1).or_else(|| text.split_whitespace().next()).unwrap_or_default().to_owned()
    }

    /// The flags in `STORE` and `APPEND`.
    fn flags(text: &str) -> BTreeSet<String> {
        let list = text.split_once('(').and_then(|(_, rest)| rest.split_once(')')).map_or("", |(list, _)| list);
        list.split_whitespace().map(str::to_owned).collect()
    }

    impl Folder {
        fn uids(&self, set: &str) -> BTreeSet<u32> {
            let wanted = |uid: u32| {
                set.split(',').any(|part| match part.split_once(':') {
                    Some((low, "*")) => uid >= low.parse().unwrap(),
                    Some((low, high)) => (low.parse().unwrap()..=high.parse().unwrap()).contains(&uid),
                    None => uid == part.parse::<u32>().unwrap(),
                })
            };
            self.mail.iter().map(|letter| letter.uid).filter(|uid| wanted(*uid)).collect()
        }
    }

    impl Server {
        fn put(&mut self, folder: &str, raw: Vec<u8>, flags: &[&str]) -> u32 {
            self.last_id += 1;
            let flags = flags.iter().map(|flag| flag.to_string()).collect();
            let letter = Letter { id: self.last_id, uid: 0, flags, raw };
            if self.gmail && ![GMAIL_TRASH, GMAIL_SPAM].contains(&folder) {
                self.list(ALL_MAIL, &letter);
            }
            self.list(folder, &letter)
        }

        /// Shows a message in a folder, once.
        fn list(&mut self, folder: &str, letter: &Letter) -> u32 {
            let folder = self.folders.get_mut(folder).unwrap();
            if let Some(there) = folder.mail.iter().find(|other| other.id == letter.id) {
                return there.uid;
            }
            let uid = folder.next;
            folder.next += 1;
            folder.mail.push(Letter { uid, ..letter.clone() });
            uid
        }

        fn unlist(&mut self, from: Option<&str>, id: u64) {
            for (name, folder) in &mut self.folders {
                if from.is_none_or(|from| from == name) {
                    folder.mail.retain(|letter| letter.id != id);
                }
            }
        }

        fn subjects(&self, folder: &str) -> Vec<String> {
            self.folders[folder].mail.iter().map(|letter| subject(&letter.raw)).collect()
        }

        fn sent(&self, command: &str) -> usize {
            self.log.iter().filter(|line| line.starts_with(command)).count()
        }

        /// The folders in which each message is listed.
        fn places(&self) -> BTreeSet<(String, Vec<String>)> {
            let mut places = BTreeMap::<u64, (String, Vec<String>)>::new();
            for (name, folder) in &self.folders {
                for letter in &folder.mail {
                    let place = places.entry(letter.id).or_insert_with(|| (subject(&letter.raw), Vec::new()));
                    place.1.push(name.clone());
                }
            }
            places.into_values().collect()
        }

        /// What `\Deleted` does in Gmail: an ordinary folder only loses its label, a draft goes to
        /// the trash, and from the trash a message is gone.
        fn gmail_delete(&mut self, folder: &str, letter: &Letter) {
            match folder {
                GMAIL_TRASH | GMAIL_SPAM => self.unlist(None, letter.id),
                GMAIL_DRAFTS | ALL_MAIL => {
                    self.unlist(None, letter.id);
                    self.list(GMAIL_TRASH, letter);
                }
                _ => self.unlist(Some(folder), letter.id),
            }
        }

        fn store(&mut self, folder: &str, set: &str, change: &str) {
            let uids = self.folders[folder].uids(set);
            let letters: Vec<_> = self.folders[folder].mail.iter().filter(|l| uids.contains(&l.uid)).cloned().collect();
            for letter in letters {
                for flag in flags(change) {
                    if self.gmail && flag == "\\Deleted" {
                        self.gmail_delete(folder, &letter);
                        continue;
                    }
                    for same in self.folders.values_mut().flat_map(|f| &mut f.mail).filter(|l| l.id == letter.id) {
                        if change.starts_with('+') {
                            same.flags.insert(flag.clone());
                        } else {
                            same.flags.remove(&flag);
                        }
                    }
                }
            }
        }

        /// `COPY` or `MOVE`. Returns the old and the new numbers.
        fn transfer(&mut self, from: &str, set: &str, to: &str, moves: bool) -> Vec<(u32, u32)> {
            let uids = self.folders[from].uids(set);
            let letters: Vec<_> = self.folders[from].mail.iter().filter(|l| uids.contains(&l.uid)).cloned().collect();
            let hidden = [GMAIL_TRASH, GMAIL_SPAM];
            letters
                .into_iter()
                .map(|letter| {
                    if !self.gmail {
                        self.last_id += 1;
                        let new = self.list(to, &Letter { id: self.last_id, ..letter.clone() });
                        if moves {
                            self.unlist(Some(from), letter.id);
                        }
                        return (letter.uid, new);
                    }
                    if hidden.contains(&to) {
                        self.unlist(None, letter.id);
                    } else if hidden.contains(&from) {
                        self.unlist(Some(from), letter.id);
                        self.list(ALL_MAIL, &letter);
                    } else if moves && from != ALL_MAIL {
                        self.unlist(Some(from), letter.id);
                    }
                    (letter.uid, self.list(to, &letter))
                })
                .collect()
        }

        fn fetch(&mut self, folder: &str, set: &str, items: &str) -> Vec<u8> {
            let uids = self.folders[folder].uids(set);
            let mut out = Vec::new();
            for (n, letter) in self.folders[folder].mail.iter().enumerate().filter(|(_, l)| uids.contains(&l.uid)) {
                let flags = letter.flags.iter().cloned().collect::<Vec<_>>().join(" ");
                let mut row = format!("* {} FETCH (UID {} FLAGS ({flags})", n + 1, letter.uid);
                if items.contains("X-GM-MSGID") {
                    row += &format!(" X-GM-MSGID {}", letter.id);
                }
                row += " INTERNALDATE \"01-Jan-2026 10:00:00 +0000\"";
                out.extend(row.bytes());
                if let Some((_, fields)) = items.split_once("HEADER.FIELDS (") {
                    let fields = fields.split_once(')').unwrap().0;
                    let text = String::from_utf8_lossy(&letter.raw).into_owned();
                    let (mut header, mut wanted) = (String::new(), false);
                    for line in text.split("\r\n").take_while(|line| !line.is_empty()) {
                        if !line.starts_with([' ', '\t']) {
                            let name = line.split(':').next().unwrap();
                            wanted = fields.split(' ').any(|field| field.eq_ignore_ascii_case(name));
                        }
                        if wanted {
                            header += line;
                            header += "\r\n";
                        }
                    }
                    header += "\r\n";
                    out.extend(format!(" BODY[HEADER.FIELDS ({fields})] {{{}}}\r\n{header}", header.len()).bytes());
                } else if items.contains("BODY.PEEK[]") {
                    self.read += letter.raw.len();
                    out.extend(format!(" BODY[] {{{}}}\r\n", letter.raw.len()).bytes());
                    out.extend(&letter.raw);
                }
                out.extend(b")\r\n");
            }
            out
        }

        fn search(&self, folder: &str, criteria: &str) -> Vec<u32> {
            let mail = &self.folders[folder].mail;
            if let Some(id) = criteria.strip_prefix("HEADER Message-ID ") {
                let id = named(id);
                let id = id.trim_matches(['<', '>']);
                return mail.iter().filter(|letter| message_id(&letter.raw) == id).map(|letter| letter.uid).collect();
            }
            if let Some(set) = criteria.strip_prefix("UID ") {
                return self.folders[folder].uids(set).into_iter().collect();
            }
            let wanted = |letter: &&Letter| match criteria {
                "ALL" => true,
                "DELETED" => letter.flags.contains("\\Deleted"),
                _ => panic!("SEARCH {criteria}"),
            };
            mail.iter().filter(wanted).map(|letter| letter.uid).collect()
        }

        /// Returns what to answer, or `None` when the connection is lost.
        fn run(&mut self, tag: &str, command: &str, body: Vec<u8>, selected: &mut String) -> Option<Vec<u8>> {
            self.log.push(command.to_owned());
            let cut = self.cut.take_if(|(start, _)| command.starts_with(*start)).map(|(_, when)| when);
            if cut == Some(Cut::Before) {
                return None;
            }
            if self.refuse.is_some_and(|start| command.starts_with(start)) {
                return Some(format!("{tag} NO refused\r\n").into_bytes());
            }
            let (command, by_uid) = command.strip_prefix("UID ").map_or((command, false), |rest| (rest, true));
            let (verb, rest) = command.split_once(' ').unwrap_or((command, ""));
            let (set, tail) = rest.split_once(' ').unwrap_or((rest, ""));
            let mut done = "OK done".to_owned();
            let mut out = Vec::new();
            match verb {
                "CAPABILITY" => out.extend(format!("* CAPABILITY {}\r\n", self.can).bytes()),
                "LIST" => {
                    for (name, folder) in &self.folders {
                        out.extend(format!("* LIST ({}) \"/\" \"{name}\"\r\n", folder.attr).bytes());
                    }
                }
                "SELECT" | "EXAMINE" | "STATUS" => match self.folders.get(&named(rest)) {
                    Some(folder) => {
                        let Folder { epoch, next, mail, .. } = folder;
                        out.extend(if verb == "STATUS" {
                            format!("* STATUS \"{}\" (UIDVALIDITY {epoch} UIDNEXT {next})\r\n", named(rest)).into_bytes()
                        } else {
                            *selected = named(rest);
                            let count = mail.len();
                            format!("* {count} EXISTS\r\n* OK [UIDVALIDITY {epoch}] v\r\n* OK [UIDNEXT {next}] n\r\n")
                                .into_bytes()
                        });
                    }
                    None => done = "NO no such mailbox".into(),
                },
                "APPEND" => {
                    let flags = flags(rest);
                    let raw = (self.rewrite)(body);
                    self.put(&named(rest), raw, &flags.iter().map(String::as_str).collect::<Vec<_>>());
                }
                "SEARCH" => {
                    let hits: String = self.search(selected, rest).iter().map(|uid| format!(" {uid}")).collect();
                    out.extend(format!("* SEARCH{hits}\r\n").bytes());
                }
                "FETCH" => out = self.fetch(selected, set, tail),
                "STORE" => self.store(selected, set, tail),
                "EXPUNGE" => {
                    let folder = self.folders.get_mut(selected.as_str()).unwrap();
                    let uids = folder.uids(if by_uid { rest } else { "1:*" });
                    folder.mail.retain(|l| !(uids.contains(&l.uid) && l.flags.contains("\\Deleted")));
                }
                "MOVE" | "COPY" if !self.folders.contains_key(&named(tail)) => done = "NO [TRYCREATE] none".into(),
                "MOVE" | "COPY" => {
                    let to = named(tail);
                    let pairs = self.transfer(&selected.clone(), set, &to, verb == "MOVE");
                    if !pairs.is_empty() && self.can.contains("UIDPLUS") {
                        let (old, new): (Vec<_>, Vec<_>) =
                            pairs.iter().map(|(old, new)| (old.to_string(), new.to_string())).unzip();
                        let epoch = self.folders[&to].epoch;
                        done = format!("OK [COPYUID {epoch} {} {}] done", old.join(","), new.join(","));
                    }
                }
                _ => {}
            }
            if cut == Some(Cut::After) {
                return None;
            }
            out.extend(format!("{tag} {done}\r\n").bytes());
            Some(out)
        }
    }

    async fn serve(server: Shared, wire: DuplexStream) -> std::io::Result<()> {
        let (read, mut write) = tokio::io::split(wire);
        let mut read = BufReader::new(read);
        let mut selected = String::new();
        loop {
            let mut line = String::new();
            if read.read_line(&mut line).await? == 0 {
                return Ok(());
            }
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            let mut body = Vec::new();
            if command.starts_with("APPEND ") {
                let size: usize = command.rsplit_once('{').unwrap().1.trim_end_matches('}').parse().unwrap();
                write.write_all(b"+ go\r\n").await?;
                body = vec![0; size + 2];
                read.read_exact(&mut body).await?;
                body.truncate(size);
            }
            let answer = server.lock().unwrap().run(tag, command, body, &mut selected);
            let Some(answer) = answer else { return Ok(()) };
            write.write_all(&answer).await?;
        }
    }

    async fn connect(server: &Shared) -> ImapSession {
        let (client, wire) = tokio::io::duplex(1 << 22);
        tokio::spawn(serve(server.clone(), wire));
        let client = async_imap::Client::new(Box::new(client) as BoxedStream);
        client.login("me", "fixture").await.map_err(|(error, _)| error).unwrap()
    }

    /// An account on this computer and its mailbox on the server.
    struct Mailbox {
        path: PathBuf,
        db: Database,
        a: Account,
        server: Shared,
    }

    impl Mailbox {
        fn new() -> Self {
            let path = scratch().join("mail.sqlite");
            let db = Database::open(&path).unwrap();
            let a = own_account(&db, "rounds", ProviderKind::CustomImap, AuthMethod::Password);
            Self { path, db, a, server: server(false) }
        }

        /// A Gmail mailbox that is read over IMAP, with an app password.
        fn gmail() -> Self {
            let path = scratch().join("mail.sqlite");
            let db = Database::open(&path).unwrap();
            // Port 1: nothing here may reach the real server.
            let server_config = ServerConfig { imap_host: "imap.gmail.com".into(), imap_port: 1, ..Default::default() };
            let other = own_account(&db, "other", ProviderKind::Gmail, AuthMethod::Password);
            let a = Account { id: "rounds".into(), email: "rounds@example.invalid".into(), server_config, ..other };
            db.delete_account("other").unwrap();
            db.insert_account(&a).unwrap();
            db.ensure_default_folders(&a.id).unwrap();
            Self { path, db, a, server: server(true) }
        }

        /// One round: what waits here is sent first, then every folder is read.
        async fn round(&self) -> Result<usize, String> {
            let (db, a) = (&self.db, &self.a);
            let mut session = Some(connect(&self.server).await);
            let sent = crate::mail::sync::drain_pending_ops(db, a, &password_secret(), &mut session, |_| {}).await;
            let session = match session {
                Some(session) => session,
                None => connect(&self.server).await,
            };
            let (dir, config) = (std::env::temp_dir(), &a.server_config);
            let sync = crate::mail::imap::sync_imap_account;
            let read = sync(Some(session), db, &a.id, &a.email, config, "fixture", false, &dir, |_| {}).await;
            sent.and(read)
        }

        /// Skips the wait before the next attempt.
        fn wait(&self) {
            let conn = rusqlite::Connection::open(&self.path).unwrap();
            conn.execute("UPDATE draft_sync_state SET retry_at=0", []).unwrap();
            conn.execute("UPDATE pending_ops SET next_attempt_at=0 WHERE state IN ('pending','failed')", []).unwrap();
        }

        async fn settle(&self) {
            for _ in 0..8 {
                let _ = self.round().await;
                self.wait();
            }
        }

        fn put(&self, folder: &str, raw: Vec<u8>, flags: &[&str]) -> u32 {
            self.server.lock().unwrap().put(folder, raw, flags)
        }

        /// The subjects in a folder of the server.
        fn there(&self, folder: &str) -> Vec<String> {
            self.server.lock().unwrap().subjects(folder)
        }

        /// The same, in the order of the alphabet.
        fn all_there(&self, folder: &str) -> Vec<String> {
            let mut subjects = self.there(folder);
            subjects.sort();
            subjects
        }

        fn label(&self) -> String {
            self.db.list_folders(Some(&self.a.id)).unwrap().into_iter().find(|f| f.name == "Projects").unwrap().id
        }

        fn rows(&self, role: &str) -> Vec<ThreadSummary> {
            let label = (role == "label").then(|| self.label());
            self.db.list_threads(Some(&self.a.id), role, label.as_deref(), false, false, 50, None).unwrap()
        }

        /// What a list here shows.
        fn here(&self, role: &str) -> Vec<String> {
            self.rows(role).into_iter().map(|thread| thread.subject).collect()
        }

        /// The letters in the one conversation that a list here shows, in the order of the alphabet.
        fn letters(&self, role: &str) -> Vec<String> {
            let rows = self.rows(role);
            assert_eq!(rows.len(), 1, "{role}");
            let detail = self.db.get_thread_detail(&rows[0].id).unwrap().unwrap();
            let mut subjects: Vec<_> = detail.messages.into_iter().map(|message| message.subject).collect();
            subjects.sort();
            subjects
        }

        fn count(&self, role: &str) -> i64 {
            self.db.list_folders(Some(&self.a.id)).unwrap().into_iter().find(|f| f.role == role).unwrap().total_count
        }

        /// The drafts here with their message ids.
        fn drafts(&self) -> Vec<(String, String)> {
            let details = self.rows("drafts").into_iter().map(|t| self.db.get_thread_detail(&t.id).unwrap().unwrap());
            details.flat_map(|t| t.messages).filter(|m| m.is_draft).map(|m| (m.subject, m.id)).collect()
        }

        fn letter(&self, subject: &str) -> ComposeRequest {
            ComposeRequest { subject: subject.into(), draft_id: None, attachments: Vec::new(), ..req(&self.a.id) }
        }

        /// Saves what the compose window holds.
        fn save(&self, draft: &mut ComposeRequest, subject: &str) {
            draft.subject = subject.into();
            draft.draft_id = Some(persist_draft(&self.db, draft.clone(), None).unwrap());
        }

        /// Opens a draft in the compose window.
        fn open(&self, id: &str) -> Result<ComposeRequest, String> {
            if let Some(draft) = self.db.edit_draft(id, false)? {
                return Ok(draft);
            }
            let message = self.db.get_message_for_security(id)?.ok_or("gone")?;
            let (edit, ..) = self.db.draft_edit_info(&self.a.id, id)?;
            Ok(ComposeRequest { draft_id: Some(edit), thread_id: Some(message.thread_id), ..self.letter(&message.subject) })
        }

        fn change(&self, thread: &str, action: &str, folder: Option<String>) {
            let request = ThreadMutationRequest {
                thread_ids: vec![thread.into()],
                action: action.into(),
                target_folder_id: folder,
                snooze_until: None,
            };
            self.db.mutate_threads(&request).unwrap();
        }

        /// Nothing waits for the server, and nothing asks the user.
        fn assert_settled(&self, what: &str) {
            assert_eq!(self.db.sync_pending_count(&self.a.id).unwrap(), 0, "{what}");
            let review: Vec<_> = self.db.sync_review_items().unwrap().into_iter().map(|item| item.reason).collect();
            assert!(review.is_empty(), "{what}: {review:?}");
        }
    }

    // ---- Drafts ----

    #[tokio::test]
    async fn a_draft_that_was_cut_off_on_its_way_arrives_once() {
        for cut in [Cut::Before, Cut::After] {
            let mailbox = Mailbox::new();
            mailbox.save(&mut mailbox.letter(""), "report");
            mailbox.server.lock().unwrap().cut = Some(("APPEND", cut));
            for _ in 0..4 {
                mailbox.round().await.expect("a lost draft keeps no mail away");
                mailbox.wait();
            }
            assert_eq!(mailbox.there("Drafts"), ["report"], "{cut:?}");
            assert_eq!(mailbox.here("drafts"), ["report"], "{cut:?}");
            mailbox.assert_settled("cut off");
        }
    }

    #[tokio::test]
    async fn a_newer_edit_replaces_a_draft_that_was_cut_off() {
        for cut in [Cut::Before, Cut::After] {
            let mailbox = Mailbox::new();
            let mut draft = mailbox.letter("");
            mailbox.save(&mut draft, "first");
            mailbox.server.lock().unwrap().cut = Some(("APPEND", cut));
            mailbox.round().await.unwrap();
            mailbox.save(&mut draft, "second");
            mailbox.settle().await;
            assert_eq!(mailbox.there("Drafts"), ["second"], "{cut:?}");
            assert_eq!(mailbox.here("drafts"), ["second"], "{cut:?}");
            // Sent: the server's draft goes too.
            assert!(mailbox.db.finish_immediate_draft(&draft).unwrap());
            mailbox.settle().await;
            assert!(mailbox.there("Drafts").is_empty() && mailbox.here("drafts").is_empty(), "{cut:?}");
            mailbox.assert_settled("edited and sent");
        }
    }

    #[tokio::test]
    async fn a_server_that_changes_what_it_stores_keeps_one_version() {
        fn with_line_break(mut raw: Vec<u8>) -> Vec<u8> {
            raw.extend(b"\r\n");
            raw
        }
        fn with_its_own_id(raw: Vec<u8>) -> Vec<u8> {
            let id = format!("Message-ID: <{}@example.invalid>", uuid::Uuid::new_v4());
            let text = String::from_utf8(raw).unwrap();
            let line = text.lines().find(|line| line.starts_with("Message-ID: ")).unwrap();
            text.replacen(line, &id, 1).into_bytes()
        }
        for (what, rewrite) in [("line break", with_line_break as fn(Vec<u8>) -> Vec<u8>), ("id", with_its_own_id)] {
            let mailbox = Mailbox::new();
            mailbox.server.lock().unwrap().rewrite = rewrite;
            let mut draft = mailbox.letter("");
            for version in ["one", "two", "three"] {
                mailbox.save(&mut draft, version);
                mailbox.round().await.unwrap();
                assert_eq!(mailbox.there("Drafts"), [version], "{what}");
                assert_eq!(mailbox.here("drafts"), [version], "{what}");
            }
            mailbox.assert_settled(what);
        }
    }

    #[tokio::test]
    async fn a_draft_is_not_read_back_from_the_server() {
        let mailbox = Mailbox::new();
        let read = || mailbox.server.lock().unwrap().read;
        let mut draft = mailbox.letter("");
        for version in ["one", "two", "three"] {
            mailbox.save(&mut draft, version);
            mailbox.round().await.unwrap();
        }
        assert_eq!(read(), 0, "saving");
        // Cut off for a while, and paused after that.
        mailbox.save(&mut draft, "four");
        mailbox.server.lock().unwrap().refuse = Some("APPEND");
        mailbox.settle().await;
        assert_eq!(mailbox.db.sync_review_items().unwrap().len(), 1);
        assert_eq!((mailbox.there("Drafts"), mailbox.here("drafts")), (vec!["three".into()], vec!["four".into()]));
        assert_eq!(read(), 0, "paused");
        // Waiting to go out tomorrow.
        mailbox.server.lock().unwrap().refuse = None;
        mailbox.save(&mut draft, "five");
        mailbox.round().await.unwrap();
        persist_draft(&mailbox.db, draft, Some(i64::MAX / 2)).unwrap();
        mailbox.settle().await;
        assert_eq!(mailbox.there("Drafts"), ["five"]);
        assert_eq!(read(), 0, "scheduled");
    }

    #[tokio::test]
    async fn a_refused_draft_keeps_no_new_mail_away_and_is_reported() {
        let mailbox = Mailbox::new();
        let mut draft = mailbox.letter("");
        mailbox.save(&mut draft, "too large");
        mailbox.server.lock().unwrap().refuse = Some("APPEND");
        for n in 1..=8 {
            mailbox.put("INBOX", letter(&format!("{n}@example.invalid"), "lin@example.invalid", "news", None), &[]);
            assert_eq!(mailbox.round().await, Ok(1), "round {n}");
            mailbox.wait();
        }
        assert_eq!(mailbox.db.sync_review_items().unwrap().len(), 1);
        assert!(mailbox.server.lock().unwrap().sent("APPEND") <= 3, "it is not sent for ever");
        // Saved again, it gets another chance.
        mailbox.server.lock().unwrap().refuse = None;
        mailbox.save(&mut draft, "smaller");
        mailbox.round().await.unwrap();
        assert_eq!(mailbox.there("Drafts"), ["smaller"]);
        mailbox.assert_settled("saved again");
    }

    #[tokio::test]
    async fn a_half_typed_address_stays_here_and_the_draft_goes_up() {
        let mailbox = Mailbox::new();
        let mut draft = mailbox.letter("");
        draft.to = vec!["lin@example.invalid".into(), "ali".into()];
        mailbox.save(&mut draft, "report");
        mailbox.round().await.unwrap();
        mailbox.assert_settled("half typed");
        let raw = mailbox.server.lock().unwrap().folders["Drafts"].mail[0].raw.clone();
        let message = MessageParser::default().parse(&raw).unwrap();
        let to: Vec<_> = message.to().unwrap().iter().map(|one| one.address().unwrap()).collect();
        assert_eq!(to, ["lin@example.invalid"]);
        let kept = mailbox.open(draft.draft_id.as_ref().unwrap()).unwrap();
        assert_eq!(kept.to, ["lin@example.invalid", "ali"]);
        // A letter that is sent needs every address.
        assert!(smtp::build_rfc5322_message("me", "me@example.invalid", &kept).is_err());
    }

    #[tokio::test]
    async fn drafts_stay_here_when_the_server_has_no_clear_folder_for_them() {
        let mailbox = Mailbox::new();
        {
            let mut server = mailbox.server.lock().unwrap();
            server.folders.get_mut("Drafts").unwrap().attr = "";
            server.folders.insert("Draft".into(), folder("", 31));
        }
        mailbox.save(&mut mailbox.letter(""), "report");
        mailbox.put("INBOX", letter("n@example.invalid", "lin@example.invalid", "news", None), &[]);
        for new in [1, 0, 0, 0] {
            assert_eq!(mailbox.round().await, Ok(new));
            mailbox.assert_settled("no folder for drafts");
        }
        assert_eq!(mailbox.here("drafts"), ["report"]);
        assert!(mailbox.there("Drafts").is_empty() && mailbox.there("Draft").is_empty());
    }

    #[tokio::test]
    async fn old_versions_leave_a_server_that_cannot_erase_single_messages() {
        let mailbox = Mailbox::new();
        mailbox.server.lock().unwrap().can = "IMAP4rev1";
        let mut draft = mailbox.letter("");
        for version in ["one", "two", "three"] {
            mailbox.save(&mut draft, version);
            mailbox.round().await.unwrap();
            assert_eq!(mailbox.there("Drafts"), [version]);
        }
        mailbox.assert_settled("plain EXPUNGE");
        // Another program marked a draft and did not erase it yet. That is its own business.
        mailbox.put("Drafts", letter("m@example.invalid", "me@example.invalid", "marked", None), &["\\Deleted"]);
        mailbox.save(&mut draft, "four");
        mailbox.settle().await;
        assert_eq!(mailbox.there("Drafts"), ["three", "marked", "four"]);
        assert_eq!(mailbox.db.sync_review_items().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_draft_begun_elsewhere_is_kept_in_the_trash() {
        for can in ["IMAP4rev1 UIDPLUS MOVE", "IMAP4rev1 MOVE", "IMAP4rev1 UIDPLUS", "IMAP4rev1", "gmail"] {
            let gmail = can == "gmail";
            let mailbox = if gmail { Mailbox::gmail() } else { Mailbox::new() };
            let (drafts, trash) = if gmail { (GMAIL_DRAFTS, GMAIL_TRASH) } else { ("Drafts", "Trash") };
            if !gmail {
                mailbox.server.lock().unwrap().can = can;
            }
            let raw = letter("web@example.invalid", "me@example.invalid", "on the web", None);
            mailbox.put(drafts, raw, &["\\Seen", "\\Draft"]);
            mailbox.round().await.unwrap();
            let (_, id) = mailbox.drafts().remove(0);
            let mut draft = mailbox.open(&id).unwrap();
            mailbox.save(&mut draft, "changed here");
            mailbox.settle().await;
            assert_eq!((mailbox.there(drafts), mailbox.there(trash)), (vec!["changed here".into()], vec!["on the web".into()]), "{can}");
            assert_eq!((mailbox.here("drafts"), mailbox.here("trash")), (vec!["changed here".into()], vec!["on the web".into()]), "{can}");
            // The versions after it are Waft's own.
            mailbox.save(&mut draft, "changed again");
            mailbox.settle().await;
            assert_eq!((mailbox.there(drafts), mailbox.there(trash)), (vec!["changed again".into()], vec!["on the web".into()]), "{can}");
            mailbox.assert_settled(can);
        }
    }

    #[tokio::test]
    async fn writing_a_letter_in_gmail_leaves_nothing_in_the_trash() {
        let mailbox = Mailbox::gmail();
        let mut draft = mailbox.letter("");
        for version in ["one", "two", "three"] {
            mailbox.save(&mut draft, version);
            mailbox.round().await.unwrap();
            assert_eq!(mailbox.here("drafts"), [version]);
        }
        assert_eq!(mailbox.there(ALL_MAIL), ["three"]);
        assert!(mailbox.there(GMAIL_TRASH).is_empty());
        assert!(mailbox.db.finish_immediate_draft(&draft).unwrap());
        mailbox.settle().await;
        assert!(mailbox.server.lock().unwrap().places().is_empty());
        mailbox.assert_settled("sent");
    }

    /// Small, fast and always the same for one seed.
    struct Dice(u64);

    impl Dice {
        fn new(seed: u64) -> Self {
            let mut dice = Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            (0..5).for_each(|_| drop(dice.roll(7)));
            dice
        }

        fn roll(&mut self, sides: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % sides as u64) as usize
        }

        fn pick<T: Clone>(&mut self, of: &[T]) -> T {
            of[self.roll(of.len())].clone()
        }
    }

    /// Drafts are begun, changed, opened, sent and thrown away here while others are changed and
    /// deleted on the web. In the end both sides hold the newest texts and nothing else. With a
    /// connection that breaks an old version may stay, but no text is lost.
    #[tokio::test]
    async fn drafts_written_here_and_on_the_web_end_up_the_same_on_both_sides() {
        for seed in 1..=60 {
            let breaks = seed % 2 == 0;
            let mut dice = Dice::new(seed);
            let mailbox = Mailbox::new();
            mailbox.server.lock().unwrap().can = dice.pick(&["IMAP4rev1 UIDPLUS MOVE", "IMAP4rev1 UIDPLUS", "IMAP4rev1"]);
            mailbox.put("Drafts", letter("w0@example.invalid", "me@example.invalid", "web 0", None), &["\\Draft"]);
            mailbox.round().await.unwrap();
            let mut newest = BTreeSet::from(["web 0".to_owned()]);
            let mut windows: Vec<ComposeRequest> = Vec::new();
            for step in 1..=14 {
                match dice.roll(9) {
                    0 => {
                        let mut draft = mailbox.letter("");
                        mailbox.save(&mut draft, &format!("here {step}"));
                        newest.insert(draft.subject.clone());
                        windows.push(draft);
                    }
                    1 | 2 if !windows.is_empty() => {
                        let n = dice.roll(windows.len());
                        let text = format!("here {step}");
                        let draft = ComposeRequest { subject: text.clone(), ..windows[n].clone() };
                        if let Ok(id) = persist_draft(&mailbox.db, draft.clone(), None) {
                            newest.remove(&windows[n].subject);
                            newest.insert(text);
                            windows[n] = ComposeRequest { draft_id: Some(id), ..draft };
                        }
                    }
                    3 if !mailbox.drafts().is_empty() => {
                        let (_, id) = dice.pick(&mailbox.drafts());
                        if let Ok(draft) = mailbox.open(&id) {
                            windows.retain(|open| open.draft_id != draft.draft_id);
                            windows.push(draft);
                        }
                    }
                    4 | 5 => {
                        let mut server = mailbox.server.lock().unwrap();
                        let drafts = &mut server.folders.get_mut("Drafts").unwrap().mail;
                        drafts.retain(|letter| !letter.flags.contains("\\Deleted"));
                        if drafts.is_empty() {
                            continue;
                        }
                        let old = drafts.remove(dice.roll(drafts.len()));
                        newest.remove(&subject(&old.raw));
                        if dice.roll(3) > 0 {
                            let id = dice.pick(&[message_id(&old.raw), format!("w{step}@example.invalid")]);
                            let text = format!("web {step}");
                            server.put("Drafts", letter(&id, "me@example.invalid", &text, None), &["\\Draft"]);
                            newest.insert(text);
                        }
                    }
                    6 if !windows.is_empty() => {
                        let draft = windows.remove(dice.roll(windows.len()));
                        if mailbox.db.check_immediate_draft(&draft).is_ok() {
                            mailbox.db.finish_immediate_draft(&draft).unwrap();
                            newest.remove(&draft.subject);
                        }
                    }
                    _ => {
                        if breaks && dice.roll(2) == 0 {
                            let command = dice.pick(&["APPEND", "UID STORE", "UID EXPUNGE", "UID SEARCH", "SELECT"]);
                            mailbox.server.lock().unwrap().cut = Some((command, dice.pick(&[Cut::Before, Cut::After])));
                        }
                        let _ = mailbox.round().await;
                        mailbox.wait();
                    }
                }
            }
            mailbox.server.lock().unwrap().cut = None;
            mailbox.settle().await;
            let here: Vec<_> = mailbox.drafts().into_iter().map(|(text, _)| text).collect();
            for side in [mailbox.there("Drafts"), here] {
                let texts: BTreeSet<_> = side.iter().cloned().collect();
                assert_eq!(texts.len(), side.len(), "seed {seed}: twice in {side:?}");
                assert!(texts.is_superset(&newest), "seed {seed}: {side:?} lacks some of {newest:?}");
                assert!(breaks || texts == newest, "seed {seed}: {side:?} has more than {newest:?}");
            }
            if !breaks {
                mailbox.assert_settled(&format!("seed {seed}"));
            }
        }
    }

    // ---- Mail that is put away ----

    /// The phones' way back after a move, in the same words as the apps.
    fn way_back(action: &str, was: &ThreadSummary) -> (&'static str, Option<String>) {
        match action {
            "archive" => ("unarchive", None),
            "trash" => ("restore", None),
            "spam" => ("notSpam", None),
            _ if was.in_inbox => ("unarchive", None),
            _ if was.is_archived => ("archive", None),
            _ => ("move", Some(was.folder_id.clone())),
        }
    }

    #[tokio::test]
    async fn gmail_mail_that_is_taken_back_is_where_it_was() {
        for (labels, role) in [(&["INBOX"][..], "inbox"), (&["INBOX", "Projects"], "inbox"), (&["Projects"], "label"), (&[], "archive")] {
            for action in ["archive", "trash", "spam", "move"] {
                // Nothing to do, or a way back that says nothing about the label.
                let label_is_lost = match role {
                    "label" => action == "move",
                    "archive" => matches!(action, "archive" | "move"),
                    _ => action == "move" && labels.len() == 2,
                };
                if label_is_lost {
                    continue;
                }
                for when in ["at once", "after the move was sent", "after the folders were read"] {
                    let mailbox = Mailbox::gmail();
                    {
                        let mut server = mailbox.server.lock().unwrap();
                        server.put(ALL_MAIL, letter("g@example.invalid", "lin@example.invalid", "letter", None), &["\\Seen"]);
                        let listed = server.folders[ALL_MAIL].mail[0].clone();
                        labels.iter().for_each(|label| drop(server.list(label, &listed)));
                    }
                    mailbox.round().await.unwrap();
                    let was = mailbox.server.lock().unwrap().places();
                    let thread = mailbox.rows(role).remove(0);
                    let label = (action == "move").then(|| mailbox.label());
                    mailbox.change(&thread.id, action, label);
                    assert!(mailbox.here(role).is_empty());
                    match when {
                        "at once" => {}
                        "after the move was sent" => {
                            let mut session = Some(connect(&mailbox.server).await);
                            let drain = crate::mail::sync::drain_pending_ops;
                            drain(&mailbox.db, &mailbox.a, &password_secret(), &mut session, |_| {}).await.unwrap();
                        }
                        _ => drop(mailbox.round().await),
                    }
                    let (back, folder) = way_back(action, &thread);
                    mailbox.change(&thread.id, back, folder);
                    mailbox.settle().await;
                    let what = format!("{labels:?}, {action}, taken back {when}");
                    assert_eq!(mailbox.server.lock().unwrap().places(), was, "{what}");
                    assert_eq!(mailbox.here(role), ["letter"], "{what}");
                    mailbox.assert_settled(&what);
                }
            }
        }
    }

    /// Letters are put away, taken out again and taken back, with and without a round in between.
    #[tokio::test]
    async fn mail_that_is_moved_about_is_listed_where_the_server_has_it() {
        const VIEWS: [(&str, &str); 5] =
            [("INBOX", "inbox"), ("Archive", "archive"), ("Trash", "trash"), ("Junk", "spam"), ("Projects", "label")];
        for seed in 1..=40 {
            let mut dice = Dice::new(seed);
            let mailbox = Mailbox::new();
            mailbox.server.lock().unwrap().can = dice.pick(&["IMAP4rev1 UIDPLUS MOVE", "IMAP4rev1 MOVE", "IMAP4rev1 UIDPLUS"]);
            for (n, folder) in ["INBOX", "INBOX", "INBOX", "Archive", "Archive", "Projects", "Trash", "Junk"].iter().enumerate() {
                let id = format!("{n}@example.invalid");
                mailbox.put(folder, letter(&id, &id, &format!("letter {n}"), None), &["\\Seen"]);
            }
            mailbox.round().await.unwrap();
            let mut wanted = BTreeMap::new();
            for _ in 0..6 {
                let (folder, role) = dice.pick(&VIEWS);
                let rows = mailbox.rows(role);
                if rows.is_empty() {
                    continue;
                }
                let thread = dice.pick(&rows);
                let (action, to) = match role {
                    "trash" => ("restore", None),
                    "spam" => dice.pick(&[("notSpam", None), ("trash", Some("Trash"))]),
                    "archive" => dice.pick(&[("unarchive", None), ("trash", Some("Trash")), ("spam", Some("Junk")), ("move", Some("Projects"))]),
                    "label" => dice.pick(&[("archive", Some("Archive")), ("trash", Some("Trash")), ("spam", Some("Junk"))]),
                    _ => dice.pick(&[("archive", Some("Archive")), ("trash", Some("Trash")), ("spam", Some("Junk")), ("move", Some("Projects"))]),
                };
                mailbox.change(&thread.id, action, (action == "move").then(|| mailbox.label()));
                wanted.insert(thread.subject.clone(), to);
                for _ in 0..dice.roll(3) {
                    let _ = mailbox.round().await;
                }
                if role == "inbox" && dice.roll(2) == 0 {
                    let (back, folder_id) = way_back(action, &thread);
                    mailbox.change(&thread.id, back, folder_id);
                    wanted.insert(thread.subject, Some(folder));
                }
            }
            mailbox.settle().await;
            for (folder, role) in VIEWS {
                let (mut here, mut there) = (mailbox.here(role), mailbox.there(folder));
                here.sort();
                there.sort();
                assert_eq!(here, there, "seed {seed}: {folder}");
                for (subject, _) in wanted.iter().filter(|(_, to)| **to == Some(folder)) {
                    assert!(there.contains(subject), "seed {seed}: {subject} is not in {folder}");
                }
            }
            mailbox.assert_settled(&format!("seed {seed}"));
        }
    }

    #[tokio::test]
    async fn sent_mail_and_drafts_are_listed_when_their_conversation_is_archived() {
        for gmail in [false, true] {
            let mailbox = if gmail { Mailbox::gmail() } else { Mailbox::new() };
            let (archive, sent, drafts) =
                if gmail { (ALL_MAIL, GMAIL_SENT, GMAIL_DRAFTS) } else { ("Archive", "Sent", "Drafts") };
            mailbox.put(archive, letter("q@example.invalid", "lin@example.invalid", "question", None), &["\\Seen"]);
            let answer = letter("a@example.invalid", &mailbox.a.email, "Re: question", Some("q@example.invalid"));
            mailbox.put(sent, answer, &["\\Seen"]);
            mailbox.round().await.unwrap();
            assert_eq!((mailbox.here("sent").len(), mailbox.count("sent")), (1, 1), "gmail {gmail}");
            assert_eq!(mailbox.here("archive").len(), 1, "gmail {gmail}");
            let thread = mailbox.rows("archive").remove(0).id;
            reply_draft(&mailbox.db, &mailbox.a.id, &thread, "<q@example.invalid>");
            assert_eq!((mailbox.here("drafts").len(), mailbox.count("drafts")), (1, 1), "gmail {gmail}");
            mailbox.round().await.unwrap();
            assert_eq!(mailbox.there(drafts), ["report"], "gmail {gmail}");
            mailbox.assert_settled("answered");
        }
    }

    /// 稍后 promises the Inbox. On the server the letter never left its folder, and archiving it
    /// again changes nothing there.
    #[tokio::test]
    async fn mail_put_off_anywhere_comes_back_to_the_inbox_and_can_be_archived_again() {
        for (folder, role) in [("INBOX", "inbox"), ("Archive", "archive"), ("Projects", "label")] {
            let mailbox = Mailbox::new();
            mailbox.put(folder, letter("l@example.invalid", "lin@example.invalid", "later", None), &["\\Seen"]);
            mailbox.round().await.unwrap();
            let thread = mailbox.rows(role).remove(0).id;
            snooze(&mailbox.db, &thread, chrono::Utc::now().timestamp_millis() - 1);
            assert_eq!(mailbox.db.release_due_snoozes().unwrap(), 1);
            mailbox.settle().await;
            assert_eq!(mailbox.here("inbox"), ["later"], "{folder}");
            assert_eq!(mailbox.there(folder), ["later"]);
            mailbox.change(&thread, "archive", None);
            mailbox.settle().await;
            assert!(mailbox.here("inbox").is_empty(), "{folder}");
            assert_eq!(mailbox.here("archive"), ["later"], "{folder}");
            assert_eq!(mailbox.there("Archive"), ["later"], "{folder}");
            mailbox.assert_settled(folder);
        }
    }

    /// A conversation can have letters in several places, and one of them where it is to go. In
    /// Gmail the same letter is in several places, too, and goes from all of them at once.
    #[tokio::test]
    async fn a_conversation_moves_as_a_whole_from_wherever_its_letters_are() {
        for gmail in [false, true] {
            let (archive, trash) = if gmail { (ALL_MAIL, GMAIL_TRASH) } else { ("Archive", "Trash") };
            for elsewhere in [archive, "Projects"] {
                for (action, folder) in [("trash", trash), ("archive", archive)] {
                    let what = format!("gmail {gmail}, {elsewhere}, {action}");
                    let mailbox = if gmail { Mailbox::gmail() } else { Mailbox::new() };
                    mailbox.put(elsewhere, letter("q@example.invalid", "lin@example.invalid", "question", None), &["\\Seen"]);
                    let answer = letter("a@example.invalid", "lin@example.invalid", "answer", Some("q@example.invalid"));
                    mailbox.put("INBOX", answer, &[]);
                    mailbox.settle().await;
                    mailbox.change(&mailbox.rows("inbox")[0].id, "moveToInbox", None);
                    mailbox.settle().await;
                    assert_eq!(mailbox.all_there("INBOX"), ["answer", "question"], "{what}");
                    mailbox.change(&mailbox.rows("inbox")[0].id, action, None);
                    mailbox.settle().await;
                    assert!(mailbox.there("INBOX").is_empty(), "{what}");
                    assert_eq!(mailbox.all_there(folder), ["answer", "question"], "{what}");
                    assert_eq!(mailbox.letters(if folder == trash { "trash" } else { "archive" }), ["answer", "question"], "{what}");
                    mailbox.assert_settled(&what);
                }
            }
        }
        for (action, folder, role) in [
            ("archive", ALL_MAIL, "archive"), ("trash", GMAIL_TRASH, "trash"), ("spam", GMAIL_SPAM, "spam"), ("move", "Projects", "label"),
        ] {
            let mailbox = Mailbox::gmail();
            mailbox.put("INBOX", letter("q@example.invalid", "lin@example.invalid", "question", None), &["\\Seen"]);
            let answer = letter("a@example.invalid", &mailbox.a.email, "answer", Some("q@example.invalid"));
            mailbox.put(GMAIL_SENT, answer, &["\\Seen"]);
            mailbox.round().await.unwrap();
            mailbox.change(&mailbox.rows("inbox")[0].id, action, (action == "move").then(|| mailbox.label()));
            mailbox.settle().await;
            assert!(mailbox.there("INBOX").is_empty(), "{action}");
            assert_eq!(mailbox.all_there(folder), ["answer", "question"], "{action}");
            assert_eq!(mailbox.letters(role), ["answer", "question"], "{action}");
            mailbox.assert_settled(action);
        }
    }

    /// Another program erased one of the letters a moment ago. The server moves the others and
    /// says which ones it had.
    #[tokio::test]
    async fn the_rest_of_a_conversation_moves_when_one_letter_is_gone() {
        for can in ["IMAP4rev1 UIDPLUS MOVE", "IMAP4rev1 UIDPLUS", "IMAP4rev1 MOVE"] {
            for (action, folder, role) in [
                ("archive", "Archive", "archive"), ("trash", "Trash", "trash"), ("spam", "Junk", "spam"), ("move", "Projects", "label"),
            ] {
                let what = format!("{can}, {action}");
                let mailbox = Mailbox::new();
                mailbox.server.lock().unwrap().can = can;
                mailbox.put("INBOX", letter("1@example.invalid", "lin@example.invalid", "first", None), &["\\Seen"]);
                for (id, subject) in [("2@example.invalid", "second"), ("3@example.invalid", "third")] {
                    mailbox.put("INBOX", letter(id, "lin@example.invalid", subject, Some("1@example.invalid")), &["\\Seen"]);
                }
                mailbox.round().await.unwrap();
                mailbox.server.lock().unwrap().folders.get_mut("INBOX").unwrap().mail.retain(|letter| letter.uid != 2);
                mailbox.change(&mailbox.rows("inbox")[0].id, action, (action == "move").then(|| mailbox.label()));
                mailbox.settle().await;
                assert!(mailbox.there("INBOX").is_empty(), "{what}");
                assert_eq!(mailbox.all_there(folder), ["first", "third"], "{what}");
                assert_eq!(mailbox.letters(role), ["first", "third"], "{what}");
                mailbox.assert_settled(&what);
            }
        }
    }

    /// Another program took one letter away, and here the conversation is filed and brought back
    /// before the server has answered. The way back does not wait for the letter that is gone.
    #[tokio::test]
    async fn a_letter_that_is_gone_does_not_hold_up_the_next_change() {
        for can in ["IMAP4rev1 UIDPLUS MOVE", "IMAP4rev1 UIDPLUS"] {
            for (action, folder, left) in [
                ("archive", "INBOX", "second"), ("archive", "Sent", "answer"), ("trash", "INBOX", "second"),
                ("trash", "Sent", "answer"), ("spam", "INBOX", "second"), ("spam", "Sent", "answer"),
            ] {
                let what = format!("{can}, {action}, {left} is gone");
                let mailbox = Mailbox::new();
                mailbox.server.lock().unwrap().can = can;
                mailbox.put("INBOX", letter("1@example.invalid", "lin@example.invalid", "first", None), &["\\Seen"]);
                mailbox.put("INBOX", letter("2@example.invalid", "lin@example.invalid", "second", Some("1@example.invalid")), &["\\Seen"]);
                mailbox.put("Sent", letter("3@example.invalid", "rounds@example.invalid", "answer", Some("1@example.invalid")), &["\\Seen"]);
                mailbox.settle().await;
                let thread = mailbox.rows("inbox").remove(0);
                {
                    let mut server = mailbox.server.lock().unwrap();
                    let uid = server.folders[folder].mail.iter().find(|l| subject(&l.raw) == left).unwrap().uid;
                    server.transfer(folder, &uid.to_string(), "Projects", true);
                }
                mailbox.change(&thread.id, action, None);
                let (back, target) = way_back(action, &thread);
                mailbox.change(&thread.id, back, target);
                mailbox.settle().await;
                let inbox = if left == "second" { vec!["first"] } else { vec!["first", "second"] };
                assert_eq!(mailbox.all_there("INBOX"), inbox, "{what}");
                assert_eq!(mailbox.there("Sent"), if left == "answer" { vec![] } else { vec!["answer"] }, "{what}");
                assert_eq!(mailbox.there("Projects"), [left], "{what}");
                assert_eq!(mailbox.letters("inbox"), ["answer", "first", "second"], "{what}");
                mailbox.assert_settled(&what);
            }
        }
    }

    #[tokio::test]
    async fn an_unfinished_reply_stays_in_drafts_when_its_conversation_is_put_away() {
        for gmail in [false, true] {
            let drafts = if gmail { GMAIL_DRAFTS } else { "Drafts" };
            for (action, role) in [("archive", "archive"), ("move", "label"), ("trash", "trash")] {
                let what = format!("gmail {gmail}, {action}");
                let mailbox = if gmail { Mailbox::gmail() } else { Mailbox::new() };
                mailbox.put("INBOX", letter("q@example.invalid", "lin@example.invalid", "question", None), &["\\Seen"]);
                mailbox.round().await.unwrap();
                let thread = mailbox.rows("inbox").remove(0);
                let draft = reply_draft(&mailbox.db, &mailbox.a.id, &thread.id, "<q@example.invalid>");
                mailbox.settle().await;
                assert_eq!(mailbox.there(drafts), ["report"], "{what}");
                mailbox.change(&thread.id, action, (action == "move").then(|| mailbox.label()));
                mailbox.settle().await;
                assert!(mailbox.there("INBOX").is_empty(), "{what}");
                assert_eq!(mailbox.rows(role).len(), 1, "{what}");
                assert_eq!(mailbox.there(drafts), ["report"], "{what}");
                assert_eq!(mailbox.drafts(), [("report".to_owned(), draft.clone())], "{what}");
                let (back, folder) = way_back(action, &thread);
                mailbox.change(&thread.id, back, folder);
                mailbox.settle().await;
                assert_eq!(mailbox.there("INBOX"), ["question"], "{what}");
                assert_eq!(mailbox.there(drafts), ["report"], "{what}");
                assert_eq!(mailbox.drafts(), [("report".to_owned(), draft)], "{what}");
                mailbox.assert_settled(&what);
            }
        }
        // A draft that answers nothing is the whole conversation.
        let mailbox = Mailbox::new();
        mailbox.save(&mut mailbox.letter(""), "alone");
        mailbox.settle().await;
        mailbox.change(&mailbox.rows("drafts")[0].id, "move", Some(mailbox.label()));
        mailbox.settle().await;
        assert_eq!((mailbox.there("Drafts"), mailbox.there("Projects")), (vec![], vec!["alone".to_owned()]));
        mailbox.assert_settled("alone");
    }

    #[tokio::test]
    async fn what_was_thrown_away_before_stays_there_when_the_rest_is_put_away() {
        for (action, folder, role) in [("archive", "Archive", "archive"), ("move", "Projects", "label"), ("spam", "Junk", "spam")] {
            let mailbox = Mailbox::new();
            mailbox.put("INBOX", letter("1@example.invalid", "lin@example.invalid", "first", None), &["\\Seen"]);
            for (folder, id, subject) in [("INBOX", "2@example.invalid", "second"), ("Trash", "3@example.invalid", "unwanted")] {
                mailbox.put(folder, letter(id, "lin@example.invalid", subject, Some("1@example.invalid")), &["\\Seen"]);
            }
            mailbox.round().await.unwrap();
            let thread = mailbox.rows("inbox").remove(0);
            mailbox.change(&thread.id, action, (action == "move").then(|| mailbox.label()));
            mailbox.settle().await;
            assert_eq!(mailbox.all_there(folder), ["first", "second"], "{action}");
            assert_eq!(mailbox.there("Trash"), ["unwanted"], "{action}");
            assert_eq!(mailbox.rows(role).len(), 1, "{action}");
            // All of it goes when the conversation itself is thrown away.
            mailbox.change(&mailbox.rows(role)[0].id, "trash", None);
            mailbox.settle().await;
            assert_eq!(mailbox.all_there("Trash"), ["first", "second", "unwanted"], "{action}");
            mailbox.assert_settled(action);
        }
    }

    /// Some letters arrive with the mark that the draft had in the mailbox of their sender.
    #[tokio::test]
    async fn a_letter_in_the_inbox_or_in_sent_is_no_draft_whatever_its_mark() {
        let mailbox = Mailbox::new();
        for (folder, subject) in [("INBOX", "received"), ("Sent", "sent"), ("Projects", "begun"), ("Drafts", "unmarked")] {
            let id = format!("{subject}@example.invalid");
            let mark: &[&str] = if folder == "Drafts" { &[] } else { &["\\Draft"] };
            mailbox.put(folder, letter(&id, &id, subject, None), mark);
        }
        for what in ["when it arrives", "and later on"] {
            mailbox.round().await.unwrap();
            assert_eq!((mailbox.here("inbox"), mailbox.here("sent")), (vec!["received".to_owned()], vec!["sent".to_owned()]), "{what}");
            let mut drafts = mailbox.here("drafts");
            drafts.sort();
            assert_eq!(drafts, ["begun", "unmarked"], "{what}");
            // Read somewhere else: the marks come once more.
            for folder in mailbox.server.lock().unwrap().folders.values_mut() {
                folder.mail.iter_mut().for_each(|letter| drop(letter.flags.insert("\\Seen".into())));
            }
        }
    }

    /// Not every server says which folder is for drafts, and some name it in another language.
    #[tokio::test]
    async fn a_draft_goes_to_the_folder_for_drafts_in_any_language() {
        for (name, known) in [("Entw&APw-rfe", true), ("&g0l6P1k5-", true), ("Bozze", true), ("Ideas", false)] {
            let mailbox = Mailbox::new();
            {
                let mut server = mailbox.server.lock().unwrap();
                let drafts = server.folders.remove("Drafts").unwrap();
                server.folders.insert(name.into(), drafts);
                server.folders.values_mut().for_each(|folder| folder.attr = "");
            }
            mailbox.put(name, letter("w@example.invalid", &mailbox.a.email, "begun elsewhere", None), &[]);
            mailbox.save(&mut mailbox.letter(""), "begun here");
            mailbox.settle().await;
            let (there, here): (&[&str], &[&str]) = if known {
                (&["begun elsewhere", "begun here"], &["begun elsewhere", "begun here"])
            } else {
                (&["begun elsewhere"], &["begun here"])
            };
            assert_eq!(mailbox.all_there(name), there, "{name}");
            let mut drafts = mailbox.here("drafts");
            drafts.sort();
            assert_eq!(drafts, here, "{name}");
            assert_eq!(mailbox.server.lock().unwrap().sent("CREATE") > 0, !known, "{name}");
        }
    }
}
