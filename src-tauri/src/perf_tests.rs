//! Speed work must not change what the app stores or shows. These tests pin the results of
//! the faster paths against independent, slower ways of getting the same answer, and pin the
//! query plans the lists rely on. All mail here is synthetic.

use crate::db::{Database, UpsertMessageInput};
use crate::models::*;
use std::path::PathBuf;

pub(crate) fn scratch() -> PathBuf {
    let parent = std::env::var_os("SSD_DEV_TMP_DIR")
        .or_else(|| std::env::var_os("SSD_DEV_RUN_DIR"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = parent.join(format!("waftmail-perf-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).unwrap();
    path
}

pub(crate) fn add_account(db: &Database, id: &str) -> String {
    let account = Account {
        id: id.into(),
        email: format!("{id}@example.invalid"),
        display_name: id.into(),
        provider: ProviderKind::CustomImap,
        auth_method: AuthMethod::Password,
        color: "#0090FF".into(),
        signature: String::new(),
        server_config: ServerConfig::default(),
        capabilities: crate::providers::presets::capabilities_for(&ProviderKind::CustomImap),
        needs_reauth: false,
        last_synced_at: None,
        created_at: 1,
        unread_count: 0,
    };
    db.insert_account(&account).unwrap();
    db.ensure_default_folders(id).unwrap();
    id.to_owned()
}

/// A newsletter-like body: nested tables, links, remote images and one tracking pixel.
pub(crate) fn newsletter_html(seed: usize, blocks: usize) -> String {
    let mut html = String::from(
        "<html><head><style>.c{color:#333}</style><title>t</title></head><body><table width=\"600\">",
    );
    for i in 0..blocks {
        html.push_str(&format!(
            "<tr><td style=\"background-color:#ffffff;color:#222222\"><h2>Section {i} of issue {seed}</h2>\
             <p>Quarterly figures for region {i} are ready. Read the <a href=\"https://news.example.invalid/issue/{seed}/story/{i}?utm_source=mail\">full story</a> \
             or <a href=\"https://shop.example.invalid/offer/{i}\">see the offer</a>.</p>\
             <img src=\"https://cdn.example.invalid/img/{seed}/{i}.png\" width=\"560\" height=\"240\" alt=\"chart\"></td></tr>"
        ));
    }
    html.push_str(&format!(
        "</table><img src=\"https://track.example.invalid/open/{seed}.gif\" width=\"1\" height=\"1\">\
         <p><a href=\"https://news.example.invalid/unsubscribe/{seed}\">Unsubscribe</a></p></body></html>"
    ));
    html
}

pub(crate) fn mail(account: &str, folder: &str, uid: i64, html: String) -> UpsertMessageInput {
    let provider = format!("{folder}:10:{uid}");
    UpsertMessageInput {
        id: format!("{folder}:imap:10:{uid}"),
        account_id: account.into(),
        folder_id: folder.into(),
        remote_uid: Some(uid),
        uid_validity: Some(10),
        provider_msg_id: Some(provider),
        provider_thread_id: None,
        rfc_message_id: format!("<m{uid}.{folder}@example.invalid>"),
        in_reply_to: String::new(),
        reply_to: Vec::new(),
        references_header: String::new(),
        subject: format!("Issue {uid}: quarterly update"),
        snippet: format!("Quarterly figures for issue {uid}"),
        from: Participant {
            name: format!("Newsroom {}", uid % 7),
            email: format!("news{}@example.invalid", uid % 7),
        },
        to: vec![Participant { name: "Reader".into(), email: format!("{account}@example.invalid") }],
        cc: vec![],
        bcc: vec![],
        date: 1_700_000_000_000 + uid * 60_000,
        is_unread: uid % 3 == 0,
        is_starred: uid % 11 == 0,
        is_answered: false,
        is_draft: false,
        is_sent: false,
        is_trash: false,
        is_spam: false,
        in_inbox: true,
        html_body: html,
        text_body: String::new(),
        list_unsubscribe: Some("<https://news.example.invalid/unsubscribe>".into()),
        list_unsubscribe_post: None,
        labels: vec![],
        attachments: vec![],
        local_state: None,
    }
}

/// Not a pass/fail test: prints where the time of storing mail goes. Run with
/// `cargo test perf_tests::bench -- --ignored --nocapture`.
#[test]
#[ignore]
fn bench_store_mail() {
    let dir = scratch();
    let db = Database::open(dir.join("bench.sqlite")).unwrap();
    let account = add_account(&db, "bench");
    let folder = format!("{account}:inbox");
    let count = 400;
    let bodies: Vec<String> = (0..count).map(|i| newsletter_html(i, 24)).collect();
    let bytes: usize = bodies.iter().map(String::len).sum();

    let started = std::time::Instant::now();
    for html in &bodies {
        std::hint::black_box(crate::privacy::scan_trackers(html));
    }
    let trackers = started.elapsed();

    let started = std::time::Instant::now();
    for (i, html) in bodies.iter().enumerate() {
        db.upsert_message(mail(&account, &folder, i as i64 + 1, html.clone())).unwrap();
    }
    let stored = started.elapsed();

    let started = std::time::Instant::now();
    for i in 0..count {
        let id = format!("{folder}:imap:10:{}", i + 1);
        let msg = db.get_message_for_security(&id).unwrap().unwrap();
        std::hint::black_box(crate::security::analyze_deterministic(&msg, Default::default()));
    }
    let analysed = started.elapsed();

    let started = std::time::Instant::now();
    for (i, html) in bodies.iter().enumerate() {
        db.upsert_message(mail(&account, &folder, i as i64 + 1, html.clone())).unwrap();
    }
    let restored = started.elapsed();

    let per = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / count as f64;
    // The same writes without a disk underneath: processor time only.
    let memory = Database::open_in_memory().unwrap();
    let account_m = add_account(&memory, "bench");
    let started = std::time::Instant::now();
    for (i, html) in bodies.iter().enumerate() {
        memory.upsert_message(mail(&account_m, &folder, i as i64 + 1, html.clone())).unwrap();
    }
    println!("  store, in memory      {:.2} ms/message", per(started.elapsed()));
    println!(
        "{count} messages, {:.0} KB of HTML each\n  store (first time)    {:.2} ms/message\n  store (unchanged)     {:.2} ms/message\n  tracker scan alone    {:.2} ms/message\n  read + verdict alone  {:.2} ms/message",
        bytes as f64 / count as f64 / 1024.0,
        per(stored), per(restored), per(trackers), per(analysed),
    );
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Deterministic pseudo-random numbers, so every run builds the same mailbox.
pub(crate) struct Lcg(pub u64);
impl Lcg {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Fills a database with `threads` synthetic conversations spread over three accounts and
/// every kind of folder, writing rows directly so a large mailbox is ready in seconds.
pub(crate) fn fill_large_mailbox(path: &std::path::Path, db: &Database, threads: usize) -> Vec<String> {
    let accounts: Vec<String> =
        ["big", "mid", "small"].iter().map(|id| add_account(db, id)).collect();
    for account in &accounts {
        for label in 0..4 {
            db.upsert_folder(account, &format!("Project {label}"), &format!("Project{label}"), "label", None, 20 + label)
                .unwrap();
        }
    }
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA synchronous=OFF; BEGIN;").unwrap();
    let mut rng = Lcg(7);
    {
        let mut thread = conn.prepare(
            "INSERT INTO threads(id,account_id,subject,snippet,participants_json,last_date,message_count,
               is_unread,is_starred,in_inbox,is_archived,is_trash,is_spam,is_sent,is_draft,snooze_until,
               has_attachments,folder_id,last_sent_message_id,last_sent_date)
             VALUES(?1,?2,?3,?4,?5,?6,1,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)").unwrap();
        let mut message = conn.prepare(
            "INSERT INTO messages(id,thread_id,account_id,folder_id,remote_uid,uid_validity,provider_msg_id,
               subject,snippet,from_name,from_email,to_json,date,is_unread,is_starred,is_draft,is_sent,is_trash,is_spam,in_inbox,reply_to_json)
             VALUES(?1,?2,?3,?4,?5,10,?6,?7,?8,'Sender','sender@example.invalid',?9,?10,?11,?12,?13,?14,?15,?16,?17,'[]')").unwrap();
        let mut verdict = conn.prepare(
            "INSERT INTO security_analyses(message_id,risk_level,score,payload_json,analyzed_at) VALUES(?1,?2,?3,'{}',0)").unwrap();
        for i in 0..threads {
            let account = &accounts[match rng.below(10) { 0..=5 => 0, 6..=8 => 1, _ => 2 }];
            let kind = rng.below(1000);
            let (role, inbox, archived, trash, spam, sent, draft) = match kind {
                0..=549 => ("inbox", 1, 0, 0, 0, 0, 0),
                550..=799 => ("archive", 0, 1, 0, 0, 0, 0),
                800..=919 => ("sent", 0, 0, 0, 0, 1, 0),
                920..=929 => ("trash", 0, 0, 1, 0, 0, 0),
                930..=934 => ("spam", 0, 0, 0, 1, 0, 0),
                935..=936 => ("drafts", 0, 0, 0, 0, 0, 1),
                _ => ("label", 0, 0, 0, 0, 0, 0),
            };
            let folder = if role == "label" {
                // Placeholder ids, pointed at the real label folders below.
                format!("{account}:label:{}", rng.below(4))
            } else {
                format!("{account}:{role}")
            };
            let unread = i64::from(rng.below(8) == 0);
            let starred = i64::from(rng.below(500) == 0);
            let snoozed = (inbox == 1 && rng.below(2000) == 0).then_some(4_000_000_000_000_i64);
            let date = 1_700_000_000_000_i64 + (i as i64) * 30_000 + rng.below(20_000) as i64;
            let id = format!("{account}:th:{i:07}");
            let mid = format!("{folder}:imap:10:{i}");
            let subject = format!("Subject {i}");
            thread.execute(rusqlite::params![
                id, account, subject, "snippet of the conversation",
                r#"[{"name":"Sender","email":"sender@example.invalid"}]"#, date, unread, starred,
                inbox, archived, trash, spam, sent, draft, snoozed, i64::from(rng.below(4) == 0), folder,
                (sent == 1).then_some(mid.as_str()), (sent == 1).then_some(date),
            ]).unwrap();
            let to = if sent == 1 {
                format!(r#"[{{"name":"Peer","email":"peer{}@example.invalid"}}]"#, rng.below(50))
            } else {
                "[]".to_owned()
            };
            message.execute(rusqlite::params![
                mid, id, account, folder, i as i64, format!("{folder}:10:{i}"), subject, "snippet",
                to, date, unread, starred, draft, sent, trash, spam, inbox
            ]).unwrap();
            verdict.execute(rusqlite::params![
                mid, if rng.below(300) == 0 { "caution" } else { "safe" }, rng.below(30) as i64
            ]).unwrap();
        }
    }
    for account in &accounts {
        let labels: Vec<String> = conn
            .prepare("SELECT id FROM folders WHERE account_id=?1 AND role='label' ORDER BY sort_order")
            .unwrap()
            .query_map([account], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        for (n, real) in labels.iter().enumerate() {
            let placeholder = format!("{account}:label:{n}");
            conn.execute("UPDATE threads SET folder_id=?1 WHERE folder_id=?2", [real, &placeholder]).unwrap();
            conn.execute("UPDATE messages SET folder_id=?1 WHERE folder_id=?2", [real, &placeholder]).unwrap();
        }
    }
    conn.execute_batch("COMMIT;").unwrap();
    accounts
}

type Row = Vec<rusqlite::types::Value>;

fn all_rows(conn: &rusqlite::Connection, sql: &str, values: &[rusqlite::types::Value]) -> Vec<Row> {
    let mut stmt = conn.prepare(sql).unwrap();
    let width = stmt.column_count();
    let params: Vec<&dyn rusqlite::ToSql> = values.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
    let rows = stmt
        .query_map(params.as_slice(), |r| (0..width).map(|i| r.get(i)).collect::<rusqlite::Result<Row>>())
        .unwrap();
    rows.collect::<rusqlite::Result<_>>().unwrap()
}

/// How the spam folder chose its conversations before: one lookup per conversation.
const SPAM_PER_THREAD: &str =
    "EXISTS(SELECT 1 FROM messages m WHERE m.thread_id=t.id AND m.is_spam=1 AND m.is_trash=0)";
const SPAM_FROM_INDEX: &str =
    "t.id IN (SELECT m.thread_id FROM messages m WHERE m.is_spam=1 AND m.is_trash=0)";

/// A mailbox with every spam shape: only spam, spam mixed with ordinary mail in one
/// conversation, spam that was then deleted, several spam messages with different read
/// states, and plain mail, in two accounts with equal dates in between.
fn spam_mailbox(db: &Database) -> Vec<String> {
    let accounts: Vec<String> = ["first", "second"].iter().map(|id| add_account(db, id)).collect();
    let mut uid = 0;
    for account in &accounts {
        for n in 0..45_i64 {
            let mut add = |spam: bool, trash: bool, unread: bool, date: i64, thread: &str| {
                uid += 1;
                let folder = format!("{account}:{}", if trash { "trash" } else if spam { "spam" } else { "inbox" });
                let mut m = mail(account, &folder, uid, String::new());
                m.text_body = format!("synthetic body {uid}");
                m.provider_thread_id = Some(thread.to_owned());
                m.is_spam = spam;
                m.is_trash = trash;
                m.in_inbox = !spam && !trash;
                m.is_unread = unread;
                m.date = date;
                db.upsert_message(m).unwrap();
            };
            let thread = format!("conversation-{n}");
            // Dates repeat on purpose: ties are broken by the conversation id.
            let date = 1_000 + (n / 3) * 10;
            match n % 5 {
                0 => add(true, false, n % 2 == 0, date, &thread),
                1 => {
                    add(false, false, true, date, &thread);
                    add(true, false, false, date + 1, &thread);
                }
                2 => add(true, true, true, date, &thread),
                3 => add(false, false, n % 2 == 0, date, &thread),
                _ => {
                    add(true, false, false, date, &thread);
                    add(true, false, true, date + 2, &thread);
                }
            }
        }
    }
    accounts
}

#[test]
fn the_spam_folder_shows_the_same_rows_as_the_per_conversation_check() {
    let dir = scratch();
    let path = dir.join("spam.sqlite");
    let db = Database::open(&path).unwrap();
    let accounts = spam_mailbox(&db);
    let raw = rusqlite::Connection::open(&path).unwrap();
    let scopes = [None, Some(accounts[0].as_str()), Some(accounts[1].as_str())];
    let mut compared = 0;
    for account in scopes {
        for unread in [false, true] {
            let (sql, values) = crate::db::thread_list_query(account, "spam", None, unread, false, 1000, None);
            assert_eq!(sql.matches(SPAM_FROM_INDEX).count(), 1);
            let before = sql
                .replace(SPAM_FROM_INDEX, SPAM_PER_THREAD)
                .replace("+t.account_id = ?", "t.account_id = ?");
            assert_eq!(sql.contains("+t.account_id = ?"), account.is_some());
            let expected = all_rows(&raw, &before, &values);
            // Every column of every row, in the same order.
            assert_eq!(all_rows(&raw, &sql, &values), expected, "{account:?} unread={unread}");
            assert!(!expected.is_empty());
            compared += expected.len();

            let listed = db.list_threads(account, "spam", None, unread, false, 1000, None).unwrap();
            let ids: Vec<rusqlite::types::Value> = listed.iter().map(|t| t.id.clone().into()).collect();
            let expected_ids: Vec<_> = expected.iter().map(|row| row[0].clone()).collect();
            assert_eq!(ids, expected_ids);
            assert!(listed.iter().all(|t| t.is_spam));

            // Page by page gives the same conversations in the same order.
            let mut paged = Vec::new();
            let mut cursor = None;
            loop {
                let page = db.list_threads(account, "spam", None, unread, false, 4, cursor.as_ref()).unwrap();
                let Some(tail) = page.last() else { break };
                cursor = Some(ThreadCursor { last_date: tail.last_date, id: tail.id.clone() });
                paged.extend(page.into_iter().map(|t| t.id));
            }
            assert_eq!(paged, listed.iter().map(|t| t.id.clone()).collect::<Vec<_>>());
        }
    }
    assert!(compared > 60);
    // Deleted spam and ordinary mail stay out; a mixed conversation is in both folders.
    let spam = db.list_threads(Some(&accounts[0]), "spam", None, false, false, 1000, None).unwrap();
    assert_eq!(spam.len(), 27);
    let inbox = db.list_threads(Some(&accounts[0]), "inbox", None, false, false, 1000, None).unwrap();
    assert!(inbox.iter().any(|t| spam.iter().any(|s| s.id == t.id)));
    drop((db, raw));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn marking_the_spam_folder_read_touches_only_the_spam_that_was_listed() {
    let db = Database::open_in_memory().unwrap();
    let accounts = spam_mailbox(&db);
    let unread_before = |role: &str| {
        db.list_threads(Some(&accounts[0]), role, None, true, false, 1000, None).unwrap().len()
    };
    let (spam, inbox) = (unread_before("spam"), unread_before("inbox"));
    assert!(spam > 0 && inbox > 0);
    db.mark_scope_read(Some(&accounts[0]), "spam", None, false).unwrap();
    assert_eq!(unread_before("spam"), 0);
    assert_eq!(unread_before("inbox"), inbox);
    // The other account's spam is untouched.
    assert!(db.list_threads(Some(&accounts[1]), "spam", None, true, false, 1000, None).unwrap().len() > 0);
}

#[test]
fn looking_up_one_account_gives_the_entry_of_the_account_list() {
    let db = Database::open_in_memory().unwrap();
    let accounts = spam_mailbox(&db);
    let listed = db.list_accounts().unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|a| a.unread_count > 0));
    assert_ne!(listed[0].unread_count, 0);
    for account in &listed {
        let single = db.get_account(&account.id).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(&single).unwrap(),
            serde_json::to_value(account).unwrap()
        );
    }
    assert!(db.get_account("nobody").unwrap().is_none());
    assert!(db.get_account("").unwrap().is_none());
    assert_eq!(listed.iter().map(|a| a.id.clone()).collect::<Vec<_>>(), accounts);
}

#[test]
fn bodies_waiting_for_a_refresh_are_found_newest_first_per_account() {
    let dir = scratch();
    let path = dir.join("pending.sqlite");
    let db = Database::open(&path).unwrap();
    let accounts: Vec<String> = ["first", "second"].iter().map(|id| add_account(&db, id)).collect();
    let raw = rusqlite::Connection::open(&path).unwrap();
    for (a, account) in accounts.iter().enumerate() {
        for n in 0..60_i64 {
            // Gmail-style ids and IMAP-style ids side by side; only the former qualify.
            let id = if n % 4 == 3 { format!("{account}:inbox:imap:10:{n}") } else { format!("{account}:gmail:g{n}") };
            let mut m = mail(account, &format!("{account}:inbox"), n + 1, String::new());
            m.id = id.clone();
            m.remote_uid = None;
            m.uid_validity = None;
            m.provider_msg_id = Some(format!("g{n}-{a}"));
            m.rfc_message_id = format!("<pending-{a}-{n}@example.invalid>");
            m.text_body = "body".into();
            m.date = 5_000 + n * 7;
            db.upsert_message(m).unwrap();
            if n % 3 != 0 {
                raw.execute("INSERT INTO pending_body_refresh(message_id) VALUES (?1)", [&id]).unwrap();
            }
        }
    }
    const BEFORE: &str = "SELECT m.provider_msg_id FROM pending_body_refresh p
        JOIN messages m ON m.id=p.message_id WHERE m.account_id=?1
          AND instr(m.id,m.account_id||':gmail:')=1 AND m.provider_msg_id IS NOT NULL
        ORDER BY m.date DESC LIMIT 32";
    for account in &accounts {
        let expected: Vec<String> = raw
            .prepare(BEFORE)
            .unwrap()
            .query_map([account], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(expected.len(), 30);
        assert_eq!(db.pending_gmail_bodies(account).unwrap(), expected);
    }
    // Storing a message again retires its entry, as before.
    assert!(db.pending_gmail_bodies("nobody").unwrap().is_empty());
    drop((db, raw));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn due_queue_preserves_blocking_reasons_accounts_and_the_batch_boundary() {
    use crate::mail::{imap::MOVE_OUTCOME_UNKNOWN, sync::FLAG_RETRIES_EXHAUSTED};
    let dir = scratch();
    let path = dir.join("queue.sqlite");
    let db = Database::open(&path).unwrap();
    add_account(&db, "a");
    add_account(&db, "b");
    let raw = rusqlite::Connection::open(&path).unwrap();
    let add = |id: &str, account: &str, slot: &str, seq: i64, state: &str, due: i64, reason: Option<&str>| {
        raw.execute(
            "INSERT INTO pending_ops(op_id,account_id,queue,kind,slot_key,payload_json,seq,state,next_attempt_at,last_error,created_at,updated_at)
             VALUES(?1,?2,'mail','flag',?3,'{}',?4,?5,?6,?7,1,1)",
            rusqlite::params![id, account, slot, seq, state, due, reason],
        ).unwrap();
    };
    add("foreign", "b", "shared", 0, "review", 0, Some(MOVE_OUTCOME_UNKNOWN));
    add("before", "a", "move", 1, "pending", 0, None);
    add("block", "a", "move", 2, "review", 0, Some(MOVE_OUTCOME_UNKNOWN));
    add("equal", "a", "move", 2, "pending", 0, None);
    add("after", "a", "move", 3, "pending", 0, None);
    add("late-block", "a", "move", 4, "pending", i64::MAX, None);
    add("retry", "a", "flag", 5, "failed", i64::MAX, None);
    add("behind-retry", "a", "flag", 6, "pending", 0, None);
    add("ordinary", "a", "shared", 7, "review", 0, Some("folder changed"));
    add("ready", "a", "shared", 8, "failed", 0, None);
    let exhausted = format!("{FLAG_RETRIES_EXHAUSTED}fixture");
    add("exhausted", "a", "read", 9, "review", 0, Some(&exhausted));
    add("behind-review", "a", "read", 10, "pending", 0, None);
    add("future", "a", "later", 11, "pending", i64::MAX, None);
    add("behind-future", "a", "later", 12, "pending", 0, None);

    let mut expected: Vec<String> = ["before", "equal", "ready"].map(String::from).to_vec();
    for i in 0..102 {
        let id = format!("tail-{i}");
        add(&id, "a", "tail", 20 + i, "pending", 0, None);
        expected.push(id);
    }
    for chunk in expected.chunks(100) {
        let ids: Vec<_> = db.list_due_pending_ops("a").unwrap().into_iter().map(|op| op.op_id).collect();
        assert_eq!(ids, chunk);
        for id in ids {
            db.complete_pending_op(&id).unwrap();
        }
    }
    assert!(db.list_due_pending_ops("a").unwrap().is_empty());

    // One due candidate can short-circuit on the first earlier blocker, then resume.
    add("only", "b", "shared", 1, "pending", 0, None);
    assert!(db.list_due_pending_ops("b").unwrap().is_empty());
    db.complete_pending_op("foreign").unwrap();
    let batch = db.list_due_pending_ops("b").unwrap();
    assert_eq!(batch.iter().map(|op| op.op_id.as_str()).collect::<Vec<_>>(), ["only"]);
    drop((raw, db));
    std::fs::remove_dir_all(dir).unwrap();
}

fn uses(plan: &[String], index: &str) -> bool {
    plan.iter().any(|step| step.contains(index))
}

#[test]
fn growing_attachment_and_write_queues_keep_indexed_lookups() {
    let db = Database::open_in_memory().unwrap();
    for (sql, index) in [
        ("SELECT COALESCE(MAX(seq), 0) + 1 FROM pending_ops", "idx_pending_ops_seq"),
        ("SELECT message_id FROM attachments WHERE local_path='p'", "idx_attachments_path"),
        ("UPDATE attachments SET local_path=NULL WHERE local_path='p'", "idx_attachments_path"),
        ("DELETE FROM trash_origins WHERE trashed_at<100", "idx_trash_origins_expiry"),
        ("SELECT 1 FROM pending_ops WHERE account_id='a' AND state!='settled' AND slot_key='x'", "idx_pending_ops_slot"),
    ] {
        let plan = db.query_plan(sql, &[]);
        assert!(uses(&plan, index), "{sql}: {plan:?}");
    }
}

/// SQLite picks a plan from the schema alone (the app never gathers statistics), so the
/// plans of an empty database are the plans of a full one. These are the plans the timings
/// in docs were measured with; a new index that silently changes one fails here.
#[test]
fn lists_and_counts_keep_the_plans_they_were_measured_with() {
    let db = Database::open_in_memory().unwrap();
    let account = add_account(&db, "plans");
    let scoped = Some(account.as_str());

    // The inbox walks its own index in date order and stops at the page size.
    let inbox = db.thread_list_plan(scoped, "inbox", None, false);
    assert!(uses(&inbox, "idx_threads_inbox"), "{inbox:?}");
    let unified = db.thread_list_plan(None, "inbox", None, false);
    assert!(uses(&unified, "idx_threads_date"), "{unified:?}");
    for plan in [&inbox, &unified] {
        assert!(!uses(plan, "idx_threads_counts"), "{plan:?}");
    }

    // Spam starts from the few spam messages instead of scanning conversations.
    for scope in [None, scoped] {
        let spam = db.thread_list_plan(scope, "spam", None, false);
        assert!(uses(&spam, "idx_messages_spam"), "{spam:?}");
        assert!(!spam.iter().any(|step| step.starts_with("SCAN t")), "{spam:?}");
        // Each spam conversation is then fetched by its id, not through the account's index.
        assert!(uses(&spam, "sqlite_autoindex_threads_1"), "{spam:?}");
        assert!(!uses(&spam, "idx_threads_inbox") && !uses(&spam, "idx_threads_counts"), "{spam:?}");
    }
    // Every other folder of one account still starts from that account's index.
    for role in ["starred", "drafts", "archive"] {
        let plan = db.thread_list_plan(scoped, role, None, false);
        assert!(uses(&plan, "idx_threads_inbox"), "{role}: {plan:?}");
    }
    for (scope, index) in [(None, "idx_threads_sent_date"), (scoped, "idx_threads_sent_account")] {
        let plan = db.thread_list_plan(scope, "sent", None, false);
        assert!(uses(&plan, index), "{plan:?}");
        // The security subquery orders verdicts inside each conversation. The list itself
        // must stop at the page size without sorting the mailbox.
        assert!(plan.iter().filter(|step| step.contains("TEMP B-TREE FOR ORDER BY")).count() <= 1, "{plan:?}");
    }

    // The sidebar counts and the unread badge are answered from the counts index alone.
    let all = [rusqlite::types::Value::Null];
    let one = [rusqlite::types::Value::Text(account.clone())];
    for values in [&all[..], &one[..]] {
        for sql in [crate::db::COUNTS_BY_ROLE, crate::db::COUNTS_BY_FOLDER] {
            let plan = db.query_plan(sql, values);
            assert!(uses(&plan, "COVERING INDEX idx_threads_counts"), "{plan:?}");
        }
        let accounts = db.query_plan(crate::db::ACCOUNTS, values);
        assert!(uses(&accounts, "COVERING INDEX idx_threads_counts"), "{accounts:?}");
    }
}

#[test]
fn an_existing_mailbox_gains_the_counts_index_and_keeps_its_counts() {
    let dir = scratch();
    let path = dir.join("upgrade.sqlite");
    let (before_folders, before_accounts) = {
        let db = Database::open(&path).unwrap();
        spam_mailbox(&db);
        // What a mailbox written by the previous version looks like: no counts index.
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch("DROP INDEX idx_threads_counts").unwrap();
        (
            serde_json::to_value(db.list_folders(None).unwrap()).unwrap(),
            serde_json::to_value(db.list_accounts().unwrap()).unwrap(),
        )
    };
    let has_index = |conn: &rusqlite::Connection| -> bool {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index' AND name='idx_threads_counts')",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(!has_index(&rusqlite::Connection::open(&path).unwrap()));

    let db = Database::open(&path).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert!(has_index(&raw));
    assert_eq!(raw.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    assert_eq!(serde_json::to_value(db.list_folders(None).unwrap()).unwrap(), before_folders);
    assert_eq!(serde_json::to_value(db.list_accounts().unwrap()).unwrap(), before_accounts);
    // Opening again changes nothing.
    drop(db);
    let db = Database::open(&path).unwrap();
    assert_eq!(serde_json::to_value(db.list_folders(None).unwrap()).unwrap(), before_folders);
    drop((db, raw));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_risk_backfill_reaches_every_message_and_announces_sparingly() {
    let db = Database::open_in_memory().unwrap();
    let account = add_account(&db, "backfill");
    let folder = format!("{account}:inbox");
    let count = 150;
    for uid in 1..=count {
        db.upsert_message(mail(&account, &folder, uid, newsletter_html(uid as usize, 2))).unwrap();
    }
    let verdicts = |db: &Database| -> Vec<serde_json::Value> {
        (1..=count)
            .map(|uid| {
                let verdict = db.get_security_analysis(&format!("{folder}:imap:10:{uid}")).unwrap().unwrap();
                let mut json = serde_json::to_value(verdict).unwrap();
                json["analyzedAt"] = serde_json::Value::Null;
                json
            })
            .collect()
    };
    let at_sync = verdicts(&db);

    // An update that changes the rules drops every verdict; the backfill recomputes them.
    let rerun = |pause: std::time::Duration| {
        db.ensure_security_ruleset(u32::MAX - pause.as_secs() as u32).unwrap();
        assert!(db.get_security_analysis(&format!("{folder}:imap:10:1")).unwrap().is_none());
        let mut announced = 0;
        crate::backfill_security(&db, pause, || announced += 1);
        announced
    };
    // 150 messages are 5 batches of 32. Announcing after each one is the old behaviour.
    assert_eq!(rerun(std::time::Duration::ZERO), 5);
    assert_eq!(verdicts(&db), at_sync);
    // With a pause the window hears about the first batch and about the end.
    assert_eq!(rerun(std::time::Duration::from_secs(3600)), 2);
    assert_eq!(verdicts(&db), at_sync);
    // Nothing left to do: nothing announced.
    let mut announced = 0;
    crate::backfill_security(&db, std::time::Duration::ZERO, || announced += 1);
    assert_eq!(announced, 0);
}

/// What the stand-in Outlook server saw: every path in arrival order, and how many
/// attachment-list requests were open at the same moment.
#[derive(Default)]
struct Seen {
    paths: std::sync::Mutex<Vec<String>>,
    open: std::sync::atomic::AtomicUsize,
    most_open: std::sync::atomic::AtomicUsize,
}

/// A localhost stand-in for Outlook. Attachment lists take a moment to answer, so requests
/// made side by side overlap. Everything it serves is synthetic.
async fn outlook_server(
    answer: impl Fn(&str, &str) -> (u16, serde_json::Value) + Send + Sync + 'static,
) -> (String, std::sync::Arc<Seen>, tokio::task::JoinHandle<()>) {
    use std::sync::atomic::Ordering;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = std::sync::Arc::new(Seen::default());
    let (root, log, answer) = (base.clone(), seen.clone(), std::sync::Arc::new(answer));
    let task = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (root, log, answer) = (root.clone(), log.clone(), answer.clone());
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0; 2048];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&head).into_owned();
                let path = request.split_whitespace().nth(1).unwrap().to_owned();
                assert!(request.to_lowercase().contains("authorization: bearer fixture-token"));
                log.paths.lock().unwrap().push(path.clone());
                if path.contains("/attachments") {
                    let open = log.open.fetch_add(1, Ordering::SeqCst) + 1;
                    log.most_open.fetch_max(open, Ordering::SeqCst);
                    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                    log.open.fetch_sub(1, Ordering::SeqCst);
                }
                let (status, data) = answer(&path, &root);
                let body = data.to_string();
                let _ = socket
                    .write_all(
                        format!(
                            "HTTP/1.1 {status} Response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            });
        }
    });
    (base, seen, task)
}

fn outlook_message(id: &str, attachments: bool) -> serde_json::Value {
    serde_json::json!({
        "id": id, "conversationId": id, "subject": format!("Subject {id}"),
        "body": {"contentType": "html", "content": format!("<p>body of {id}</p>")},
        "receivedDateTime": "2026-01-02T03:04:05Z", "hasAttachments": attachments
    })
}

#[tokio::test]
async fn outlook_reads_the_inbox_first_and_keeps_each_folder_where_it_was_listed() {
    use serde_json::json;
    // Outlook lists the inbox third here, after a user folder and the junk folder.
    let (base, seen, server) = outlook_server(|path, base| {
        if path.contains("/messages/delta") {
            let id = path.split('/').nth(3).unwrap();
            (200, json!({"value": [outlook_message(&format!("mail-in-{id}"), false)],
                         "@odata.deltaLink": format!("{base}/done-{id}")}))
        } else if path.starts_with("/me/mailFolders?") {
            (200, json!({"value": [
                {"id": "zeta", "displayName": "Zeta", "childFolderCount": 0},
                {"id": "junk-id", "displayName": "Junk Email", "childFolderCount": 0},
                {"id": "in", "displayName": "Inbox", "childFolderCount": 0},
                {"id": "alpha", "displayName": "Alpha", "childFolderCount": 0},
            ]}))
        } else if path.starts_with("/me/mailFolders/inbox?") {
            (200, json!({"id": "in"}))
        } else if path.starts_with("/me/mailFolders/junkemail?") {
            (200, json!({"id": "junk-id"}))
        } else {
            (404, json!({}))
        }
    })
    .await;
    let db = Database::open_in_memory().unwrap();
    let account = add_account(&db, "outlook");
    let stored = crate::mail::graph::sync_graph_folders_at(&db, &account, "fixture-token", &base)
        .await
        .unwrap();
    assert_eq!(stored, 4);

    let read_order: Vec<String> = seen
        .paths
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.contains("/messages/delta"))
        .map(|p| p.split('/').nth(3).unwrap().to_owned())
        .collect();
    // Inbox first, then the junk folder, then the user's folders in the listed order.
    assert_eq!(read_order, ["in", "junk-id", "zeta", "alpha"]);
    // The folder list was read in full before any mail.
    let paths = seen.paths.lock().unwrap().clone();
    let first_mail = paths.iter().position(|p| p.contains("/messages/delta")).unwrap();
    assert!(paths[..first_mail].iter().any(|p| p.starts_with("/me/mailFolders?")));

    // Each folder keeps the position its place in the listing gave it.
    let labels: Vec<(String, i64)> = db
        .list_folders(Some(&account))
        .unwrap()
        .into_iter()
        .filter(|f| f.role == "label")
        .map(|f| (f.name, f.sort_order))
        .collect();
    assert_eq!(labels, [("Zeta".to_owned(), 10), ("Alpha".to_owned(), 13)]);
    for (role, id) in [("inbox", "in"), ("spam", "junk-id")] {
        let listed = db.list_threads(Some(&account), role, None, false, false, 10, None).unwrap();
        assert_eq!(listed.len(), 1, "{role}");
        assert_eq!(listed[0].subject, format!("Subject mail-in-{id}"));
    }
    assert_eq!(db.list_folders(Some(&account)).unwrap().iter().map(|f| f.total_count).sum::<i64>(), 4);
    server.abort();
}

#[tokio::test]
async fn outlook_looks_up_a_page_side_by_side_and_stores_it_in_page_order() {
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};
    let broken = std::sync::Arc::new(AtomicBool::new(true));
    let flag = broken.clone();
    let ids = ["m1", "m2", "m3", "m4", "m5", "m6", "m7"];
    let (base, seen, server) = outlook_server(move |path, base| {
        if path.contains("/attachments") {
            let id = path.split('/').nth(3).unwrap();
            if id == "m4" && flag.load(Ordering::SeqCst) {
                return (500, json!({}));
            }
            (200, json!({"value": [{"id": format!("file-{id}"), "name": format!("{id}.pdf"), "size": 4}]}))
        } else if path.contains("/messages/delta") {
            (200, json!({"value": ids.iter().map(|id| outlook_message(id, true)).collect::<Vec<_>>(),
                         "@odata.deltaLink": format!("{base}/latest")}))
        } else {
            (200, json!({"value": [], "@odata.deltaLink": format!("{base}/latest")}))
        }
    })
    .await;
    let dir = scratch();
    let path = dir.join("outlook.sqlite");
    let db = Database::open(&path).unwrap();
    let account = add_account(&db, "outlook");
    let folder = format!("{account}:inbox");
    let stored_order = || -> Vec<String> {
        rusqlite::Connection::open(&path)
            .unwrap()
            .prepare("SELECT provider_msg_id FROM messages ORDER BY rowid")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let sync = || crate::mail::graph::sync_graph_folder(&db, &account, "fixture-token", "inbox", &folder, "inbox", &base);

    // The fourth message cannot be completed: the three before it are stored, in order,
    // nothing after it is, and the folder keeps no cursor so the next round starts over.
    assert!(sync().await.is_err());
    assert_eq!(stored_order(), ["m1", "m2", "m3"]);
    assert!(db.get_sync_cursor(&account, "graph_delta:inbox").unwrap().is_none());

    broken.store(false, Ordering::SeqCst);
    assert_eq!(sync().await.unwrap(), 7);
    assert_eq!(stored_order(), ids);
    for id in ids {
        let attachment = db
            .get_attachment_for_open(&format!("{account}:graph:{id}:att:file-{id}"))
            .unwrap()
            .unwrap();
        assert_eq!(attachment.0.filename, format!("{id}.pdf"));
    }
    assert_eq!(db.get_sync_cursor(&account, "graph_delta:inbox").unwrap(), Some(format!("{base}/latest")));
    // Requests overlapped, but never more than three at a time.
    let most = seen.most_open.load(Ordering::SeqCst);
    assert!((2..=3).contains(&most), "{most} attachment lists were open at once");
    assert_eq!(sync().await.unwrap(), 0);
    server.abort();
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A scripted IMAP server that accepts flag changes and moves, every folder at version 10
/// except "Renewed", which reports a different one. Returns the commands it received.
fn action_server() -> (crate::mail::imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, wire) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(async move {
        let (read, mut write) = tokio::io::split(wire);
        let mut lines = BufReader::new(read).lines();
        let mut commands = Vec::new();
        while let Ok(Some(line)) = lines.next_line().await {
            let (tag, cmd) = line.split_once(' ').unwrap();
            commands.push(cmd.to_owned());
            let mut reply = String::new();
            if cmd.starts_with("SELECT ") {
                let version = if cmd.contains("Renewed") { 11 } else { 10 };
                reply.push_str(&format!("* 9 EXISTS\r\n* OK [UIDVALIDITY {version}] epoch\r\n* OK [UIDNEXT 99] next\r\n"));
            } else if cmd == "CAPABILITY" {
                reply.push_str("* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n");
            } else if cmd == "LOGOUT" {
                reply.push_str("* BYE bye\r\n");
            }
            reply += &format!("{tag} OK done\r\n");
            write.write_all(reply.as_bytes()).await.unwrap();
            if cmd == "LOGOUT" {
                break;
            }
        }
        commands
    });
    (Box::new(client), task)
}

#[tokio::test]
async fn a_run_of_flag_changes_selects_each_folder_once_and_moves_always_select() {
    use crate::db::MutationOpPayload;
    use crate::mail::imap::{apply_imap_action, ImapMoveContext, CHANGED_FOLDER};
    let (stream, served) = action_server();
    let mut session = async_imap::Client::new(stream)
        .login("reader", "fixture")
        .await
        .map_err(|(err, _)| err)
        .unwrap();
    let db = Database::open_in_memory().unwrap();
    let account = add_account(&db, "actions");
    let op = |action: &str, folder: &str, uids: &[i64]| MutationOpPayload {
        thread_id: "thread".into(),
        action: action.into(),
        uid_validities: [(folder.to_owned(), 10)].into(),
        remote_uids: uids.iter().map(|uid| (folder.to_owned(), *uid)).collect(),
        ..Default::default()
    };
    let mut moves = ImapMoveContext::default();
    let mut started = false;
    let steps = [
        op("read", "INBOX", &[5]),
        op("read", "INBOX", &[6, 7]),
        op("star", "INBOX", &[6]),
        op("read", "Projects", &[2]),
        op("unread", "Projects", &[3]),
        op("unstar", "INBOX", &[6]),
    ];
    for payload in &steps {
        apply_imap_action(&mut session, &db, &account, "op", payload, None, &mut moves, &mut started)
            .await
            .unwrap();
    }
    assert!(!started);
    // A folder whose version changed is refused whether it was just selected or not.
    let stale = op("read", "Renewed", &[1]);
    for _ in 0..2 {
        let refused = apply_imap_action(&mut session, &db, &account, "op", &stale, None, &mut moves, &mut started).await;
        assert_eq!(refused.unwrap_err(), CHANGED_FOLDER);
    }
    // A move selects its folder even right after a flag change in that same folder.
    apply_imap_action(&mut session, &db, &account, "op", &op("read", "INBOX", &[8]), None, &mut moves, &mut started)
        .await
        .unwrap();
    // (This move is not in the queue, so it stops before anything is moved.)
    apply_imap_action(&mut session, &db, &account, "op", &op("move", "INBOX", &[8]), Some("Projects"), &mut moves, &mut started)
        .await
        .unwrap();
    assert!(!started);
    crate::mail::imap::close(Some(session)).await;
    let commands = served.await.unwrap();
    assert_eq!(
        commands[1..],
        [
            "SELECT \"INBOX\"",
            "UID STORE 5 +FLAGS.SILENT (\\Seen)",
            "UID STORE 6,7 +FLAGS.SILENT (\\Seen)",
            "UID STORE 6 +FLAGS.SILENT (\\Flagged)",
            "SELECT \"Projects\"",
            "UID STORE 2 +FLAGS.SILENT (\\Seen)",
            "UID STORE 3 -FLAGS.SILENT (\\Seen)",
            "SELECT \"INBOX\"",
            "UID STORE 6 -FLAGS.SILENT (\\Flagged)",
            "SELECT \"Renewed\"",
            "SELECT \"INBOX\"",
            "UID STORE 8 +FLAGS.SILENT (\\Seen)",
            "CAPABILITY",
            "SELECT \"INBOX\"",
            "STATUS \"Projects\" (UIDVALIDITY UIDNEXT)",
            "LOGOUT",
        ]
    );
}

/// Signing in removes the sample mailbox. The window reads through three connections now;
/// none of them may go on showing a sample afterwards, and the counts must be those of the
/// user's own mail alone.
#[test]
fn once_a_real_mailbox_is_added_no_connection_shows_a_sample_any_more() {
    let dir = scratch();
    let db = Database::open(dir.join("samples.sqlite")).unwrap();
    assert!(db.seed_demo_if_empty().unwrap());
    let demo = "demo-waftmail";
    let attachments = dir.join("attachments");

    // A newcomer looks around the samples first: lists, counts, an open letter and its body.
    let samples = db.list_threads(None, "inbox", None, false, false, 50, None).unwrap();
    assert!(!samples.is_empty() && samples.iter().all(|t| t.account_id == demo));
    let opened = db.get_thread_view(&samples[0].id, false).unwrap().unwrap();
    let message = &opened.messages[0];
    assert!(db.get_message_body(&message.id, message.body_version.unwrap()).unwrap().is_some());
    assert!(db.list_folders(None).unwrap().iter().any(|f| f.account_id == demo && f.total_count > 0));
    assert_eq!(db.list_accounts().unwrap().len(), 1);

    // With only the samples there is nothing to remove yet.
    assert!(!crate::commands::retire_demo_mailbox(&db, &attachments).unwrap());
    assert_eq!(db.list_accounts().unwrap()[0].id, demo);

    // They sign in to a mailbox of their own, which already holds two messages.
    let own = add_account(&db, "own");
    let folder = format!("{own}:inbox");
    for uid in 1..=2 {
        db.upsert_message(mail(&own, &folder, uid, newsletter_html(uid as usize, 1))).unwrap();
    }
    assert!(crate::commands::retire_demo_mailbox(&db, &attachments).unwrap());

    // Lists and counts (the list connection).
    assert_eq!(db.list_accounts().unwrap().iter().map(|a| a.id.clone()).collect::<Vec<_>>(), [own.clone()]);
    assert!(db.get_account(demo).unwrap().is_none());
    for role in ["inbox", "starred", "sent", "drafts", "archive", "spam", "trash"] {
        let listed = db.list_threads(None, role, None, false, false, 500, None).unwrap();
        assert!(listed.iter().all(|t| t.account_id == own), "{role}");
    }
    assert_eq!(db.list_threads(None, "inbox", None, false, false, 500, None).unwrap().len(), 2);
    let folders = db.list_folders(None).unwrap();
    assert!(folders.iter().all(|f| f.account_id == own));
    assert_eq!(folders.iter().find(|f| f.role == "inbox").unwrap().total_count, 2);
    assert!(db
        .search_messages(&SearchRequest {
            query: "Stripe".into(),
            account_id: None,
            only_unread: false,
            has_attachment: false,
            limit: Some(20),
        })
        .unwrap()
        .is_empty());

    // The letter that was open, its body and its verdict (the connection for opening mail).
    assert!(db.get_thread_view(&samples[0].id, false).unwrap().is_none());
    assert!(db.get_message_body(&message.id, message.body_version.unwrap()).unwrap().is_none());
    assert!(db.get_security_analysis(&message.id).unwrap().is_none());
    assert!(db.message_sender(&message.id).is_err());

    // Nothing brings the samples back: not a second removal, not the next launch.
    assert!(!crate::commands::retire_demo_mailbox(&db, &attachments).unwrap());
    assert!(!db.seed_demo_if_empty().unwrap());
    db.ensure_demo_phishing_sample().unwrap();
    assert_eq!(db.list_accounts().unwrap().len(), 1);
    assert_eq!(db.sync_account_ids().unwrap(), [own]);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

fn best_ms(mut run: impl FnMut()) -> f64 {
    (0..3)
        .map(|_| {
            let started = std::time::Instant::now();
            run();
            started.elapsed().as_secs_f64() * 1000.0
        })
        .fold(f64::MAX, f64::min)
}

/// Time the first production dequeue on a deterministic backlog of independent operations.
#[test]
#[ignore]
fn bench_due_pending_ops() {
    let dir = scratch();
    let path = dir.join("queue.sqlite");
    let db = Database::open(&path).unwrap();
    add_account(&db, "a");
    let mut raw = rusqlite::Connection::open(&path).unwrap();
    let mut previous = 0;
    for count in [20, 500, 2_000, 8_000] {
        let tx = raw.transaction().unwrap();
        {
            let mut insert = tx.prepare(
                "INSERT INTO pending_ops(op_id,account_id,queue,kind,slot_key,payload_json,seq,created_at,updated_at)
                 VALUES(printf('q%06d',?1),'a','mail','flag','s'||?1,'{}',?1,1,1)"
            ).unwrap();
            for seq in previous..count {
                insert.execute([seq]).unwrap();
            }
        }
        tx.commit().unwrap();
        previous = count;
        let expected: Vec<i64> = (0..count.min(100)).collect();
        let mut samples = Vec::new();
        for sample in 0..8 {
            let started = std::time::Instant::now();
            let batch = db.list_due_pending_ops("a").unwrap();
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(batch.iter().map(|op| op.seq).collect::<Vec<_>>(), expected);
            if sample > 0 {
                samples.push(ms);
            }
        }
        println!("due queue {count}: {samples:.4?} ms");
    }
    drop((raw, db));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn batched_inbox_aggregation_matches_individual_writes() {
    let db = Database::open_in_memory().unwrap();
    let single = Database::open_in_memory().unwrap();
    let account = add_account(&db, "bulk");
    add_account(&single, &account);
    let folder = format!("{account}:inbox");
    let mut batch = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    for uid in 1..=64 {
        let mut m = mail(&account, &folder, uid, format!("<p>body {uid}</p>"));
        m.provider_thread_id = Some(format!("thread-{}", uid % 3));
        m.date = (uid % 5) * 100;
        if uid % 17 == 0 { m.labels.push(format!("label-{uid}")); }
        if uid % 13 == 0 { m.is_spam = true; m.in_inbox = false; }
        ids.insert(single.upsert_message(m.clone()).unwrap());
        batch.push((m, None));
    }
    db.upsert_received_messages_batch(batch).unwrap();
    let list = db.list_threads(Some(&account), "inbox", None, false, false, 100, None).unwrap();
    assert!(list.len() > 1);
    let one = db.list_thread_rows(Some(&account), "inbox", None, false, false, 1, None, None,
        Some(&[list[1].id.clone()])).unwrap();
    assert_eq!(serde_json::to_value(&one[0]).unwrap(), serde_json::to_value(&list[1]).unwrap());
    for id in ids {
        let view = |db: &Database| {
            let mut detail = db.get_thread_detail(&id).unwrap().unwrap();
            for message in &mut detail.messages {
                if let Some(analysis) = message.security_analysis.as_mut() {
                    // The two independent writes run at different wall-clock times.
                    assert!(analysis.analyzed_at > 0);
                    analysis.analyzed_at = 0;
                }
            }
            serde_json::to_value(detail).unwrap()
        };
        assert_eq!(view(&db), view(&single));
    }
}

#[test]
#[ignore]
fn bench_attachment_paths() {
    let dir=scratch();
    let path=dir.join("cache.sqlite");
    let db=Database::open(&path).unwrap();
    let a=add_account(&db,"a");
    let mut conn=rusqlite::Connection::open(&path).unwrap();
    println!("Bundled SQLite {} schema {}",rusqlite::version(),conn.query_row("pragma user_version",[],|r|r.get::<_,i64>(0)).unwrap());
    conn.execute("UPDATE folders SET uid_validity=10, is_present=1 WHERE id='a:inbox'",[]).unwrap();
    let mut k=0;
    for n in [500,1000,2000,4000,8000] {
        let tx=conn.transaction().unwrap();
        for i in (k+1)..=n {
            tx.execute("INSERT INTO threads(id,account_id,last_date,folder_id) VALUES('t'||?1,'a',?1,'a:inbox')",[i]).unwrap();
            tx.execute("INSERT INTO messages(id,thread_id,account_id,folder_id,remote_uid,uid_validity,date,subject) VALUES('m'||?1,'t'||?1,'a','a:inbox',?1,10,?1,'Report')",[i]).unwrap();
            tx.execute("INSERT INTO attachments(id,message_id,filename,mime_type,local_path) VALUES('p'||?1,'m'||?1,'a.txt','text/plain','/synthetic/path/'||?1)",[i]).unwrap();
        }
        tx.commit().unwrap();
        k=n;
        let mut t=vec![];
        for _ in 0..3 {
            let start=std::time::Instant::now();
            let paths=db.cache_attachment_paths(&a).unwrap();
            assert_eq!(paths.len(),n as usize);
            t.push(start.elapsed().as_secs_f64()*1000.);
        }
        println!("cache_path_rows={} ms={t:?}",n);
    }
    drop(conn);drop(db);std::fs::remove_dir_all(dir).unwrap();
}

/// Not a pass/fail test: prints how long the window's reads take on a 200,000-conversation
/// mailbox. Run with `cargo test --release perf_tests::bench_large -- --ignored --nocapture`.
#[test]
#[ignore]
fn bench_large_mailbox() {
    let dir = scratch();
    let path = dir.join("large.sqlite");
    let db = Database::open(&path).unwrap();
    let started = std::time::Instant::now();
    let accounts = fill_large_mailbox(&path, &db, 200_000);
    println!("built in {:.1}s", started.elapsed().as_secs_f64());
    let big = accounts[0].as_str();
    let label = db.list_folders(Some(big)).unwrap().into_iter().find(|f| f.role == "label").unwrap().id;
    for role in ["inbox", "starred", "snoozed", "sent", "drafts", "archive", "spam", "trash", "label"] {
        let folder = (role == "label").then_some(label.as_str());
        for (scope, account) in [("all accounts", None), ("one account ", Some(big))] {
            if role == "label" && account.is_none() {
                continue;
            }
            let mut rows = 0;
            let ms = best_ms(|| {
                rows = db.list_threads(account, role, folder, false, false, 151, None).unwrap().len();
            });
            println!("list {role:8} {scope}  {ms:8.2} ms  ({rows} rows)");
        }
    }
    println!("unread inbox, all      {:8.2} ms", best_ms(|| { db.list_threads(None, "inbox", None, true, false, 151, None).unwrap(); }));
    println!("sidebar counts, all    {:8.2} ms", best_ms(|| { db.list_folders(None).unwrap(); }));
    println!("sidebar counts, one    {:8.2} ms", best_ms(|| { db.list_folders(Some(big)).unwrap(); }));
    println!("account list           {:8.2} ms", best_ms(|| { db.list_accounts().unwrap(); }));
    println!("one account            {:8.2} ms", best_ms(|| { db.get_account(big).unwrap(); }));
    println!("pending gmail bodies   {:8.2} ms", best_ms(|| { db.pending_gmail_bodies(big).unwrap(); }));
    println!("backfill (nothing due) {:8.2} ms", best_ms(|| { db.backfill_security_batch("").unwrap(); }));
    println!("file size              {:8.1} MB", std::fs::metadata(&path).unwrap().len() as f64 / 1_048_576.0);
    let started = std::time::Instant::now();
    let (ops, read) = db.mark_scope_read(None, "inbox", None, false).unwrap();
    println!("mark read {} messages {} ops {:.2} ms", read.message_ids.len(), ops.len(), started.elapsed().as_secs_f64() * 1000.);
    let started = std::time::Instant::now();
    let undo = db.restore_unread(&read.message_ids).unwrap();
    println!("undo read {} ops {:.2} ms", undo.len(), started.elapsed().as_secs_f64() * 1000.);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
