//! Seeds a database in a scratch directory from the synthetic UI fixture and reads it back
//! through the public API, checking every value against the fixture itself.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;
use waftmail_core::{sample, Core, ThreadFlag, ThreadQuery, ThreadSummary, DATABASE_FILE};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("waftmail-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn native_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Expected {
    fixture: Value,
}

impl Expected {
    fn threads(&self) -> &Vec<Value> {
        self.fixture["threads"].as_array().unwrap()
    }
    fn of_account<'a>(&'a self, account: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
        self.threads().iter().filter(move |t| t["account"] == account)
    }
}

fn flag(thread: &Value, key: &str) -> bool {
    thread[key].as_bool().unwrap_or(false)
}

fn count(thread: &Value) -> usize {
    thread["count"].as_u64().unwrap_or(1) as usize
}

fn has_label(thread: &Value, label: &str) -> bool {
    thread["labels"].as_array().is_some_and(|labels| labels.iter().any(|l| l == label))
}

fn ids(list: &[ThreadSummary]) -> Vec<String> {
    list.iter().map(|t| t.id.clone()).collect()
}

#[test]
fn seeded_fixture_reads_back_through_the_api() {
    let dir = scratch("roundtrip");
    let (fixture_path, mail_dir) = sample::fixture_paths(&native_root());
    let expected = Expected {
        fixture: serde_json::from_str(&std::fs::read_to_string(&fixture_path).unwrap()).unwrap(),
    };

    let core = Core::open(&dir).unwrap();
    assert_eq!(core.database_path(), dir.join(DATABASE_FILE));
    assert!(core.database_path().is_file());
    assert!(core.list_accounts().unwrap().is_empty());
    let seeded = sample::seed_ui_fixture(&core, &fixture_path, &mail_dir).unwrap();
    assert_eq!(seeded.threads.len(), 16);
    let thread_of: BTreeMap<String, String> =
        seeded.threads.iter().map(|t| (t.fixture_id.clone(), t.thread_id.clone())).collect();
    let fixture_of: BTreeMap<String, String> =
        seeded.threads.iter().map(|t| (t.thread_id.clone(), t.fixture_id.clone())).collect();
    assert_eq!(fixture_of.len(), 16, "each fixture thread is a conversation of its own");

    // Accounts: as in the fixture, with unread counts the database works out itself.
    let accounts = core.list_accounts().unwrap();
    assert_eq!(accounts.len(), 2);
    for a in expected.fixture["accounts"].as_array().unwrap() {
        let id = a["id"].as_str().unwrap();
        let account = accounts.iter().find(|x| x.id == id).unwrap();
        assert_eq!(account.email, a["email"].as_str().unwrap());
        assert_eq!(account.display_name, a["displayName"].as_str().unwrap());
        assert_eq!(account.color, a["color"].as_str().unwrap());
        assert_eq!(account.provider.as_str(), a["provider"].as_str().unwrap());
        assert_eq!(account.auth_method.as_str(), a["authMethod"].as_str().unwrap());
        let unread = expected.of_account(id).filter(|t| flag(t, "unread")).count();
        assert_eq!(account.unread_count, unread as i64, "{id} unread");
    }

    // Folders: every fixture folder is there under its name, labels with their colours; the
    // counts are the database's own (inbox and labels match the threads in the fixture).
    let folders = core.list_folders(None).unwrap();
    for f in expected.fixture["folders"].as_array().unwrap() {
        let (account, role, name) =
            (f["accountId"].as_str().unwrap(), f["role"].as_str().unwrap(), f["name"].as_str().unwrap());
        let folder = folders
            .iter()
            .find(|x| x.account_id == account && x.role == role && x.name == name)
            .unwrap_or_else(|| panic!("folder {account}/{role}/{name}"));
        let (unread, total) = match role {
            "inbox" => (
                expected.of_account(account).filter(|t| flag(t, "unread")).count(),
                expected.of_account(account).count(),
            ),
            "label" => {
                assert_eq!(folder.color.as_deref(), f["color"].as_str());
                (
                    expected.of_account(account).filter(|t| has_label(t, name) && flag(t, "unread")).count(),
                    expected.of_account(account).filter(|t| has_label(t, name)).count(),
                )
            }
            _ => continue,
        };
        assert_eq!((folder.unread_count, folder.total_count), (unread as i64, total as i64), "{account}/{name}");
    }
    // Labels on a conversation are remote names (Gmail label ids); the folder names them.
    let label_name: BTreeMap<(String, String), String> = folders
        .iter()
        .filter(|f| f.role == "label")
        .map(|f| ((f.account_id.clone(), f.remote_name.clone()), f.name.clone()))
        .collect();

    // The unified inbox: all 16, newest first, each row as the fixture describes it.
    let inbox = core.list_threads(&ThreadQuery::role("inbox")).unwrap();
    let mut by_age: Vec<&Value> = expected.threads().iter().collect();
    by_age.sort_by_key(|t| t["ago"].as_i64().unwrap());
    let newest_first: Vec<String> = by_age.iter().map(|t| thread_of[t["id"].as_str().unwrap()].clone()).collect();
    assert_eq!(ids(&inbox), newest_first);
    for row in &inbox {
        let t = expected.threads().iter().find(|t| t["id"] == fixture_of[&row.id].as_str()).unwrap();
        assert_eq!(row.account_id, t["account"].as_str().unwrap());
        assert_eq!(row.subject, t["subject"].as_str().unwrap());
        assert_eq!(row.snippet, t["snippet"].as_str().unwrap());
        assert_eq!(row.last_date, seeded.now_ms - t["ago"].as_i64().unwrap() * 60_000);
        assert_eq!(row.message_count, count(t) as i64);
        assert_eq!(row.is_unread, flag(t, "unread"), "{} unread", row.id);
        assert_eq!(row.is_starred, flag(t, "starred"), "{} starred", row.id);
        assert_eq!(row.has_attachments, flag(t, "attachments"), "{} attachments", row.id);
        assert_eq!(row.otp_code.as_deref(), t["otp"].as_str(), "{} code", row.id);
        assert!(row.participants.iter().any(|p| p.email == t["from"][1].as_str().unwrap()));
        let labels: BTreeSet<String> = row
            .labels
            .iter()
            .map(|remote| label_name[&(row.account_id.clone(), remote.clone())].clone())
            .collect();
        let fixture_labels: BTreeSet<String> = t["labels"]
            .as_array()
            .map(|l| l.iter().map(|x| x.as_str().unwrap().to_owned()).collect())
            .unwrap_or_default();
        assert_eq!(labels, fixture_labels, "{} labels", row.id);
    }

    // Paging with the cursor of the last row gives the same list.
    let mut paged = Vec::new();
    let mut query = ThreadQuery::role("inbox").limit(5);
    loop {
        let page = core.list_threads(&query).unwrap();
        assert!(page.len() <= 5);
        let Some(last) = page.last() else { break };
        query = query.after(last);
        paged.extend(page);
    }
    assert_eq!(ids(&paged), newest_first);

    // Filters.
    let set = |query: ThreadQuery| -> BTreeSet<String> {
        core.list_threads(&query).unwrap().into_iter().map(|t| fixture_of[&t.id].clone()).collect()
    };
    let fixture_set = |keep: &dyn Fn(&Value) -> bool| -> BTreeSet<String> {
        expected.threads().iter().filter(|t| keep(t)).map(|t| t["id"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(set(ThreadQuery::role("inbox").only_unread(true)), fixture_set(&|t| flag(t, "unread")));
    assert_eq!(set(ThreadQuery::role("inbox").has_attachment(true)), fixture_set(&|t| flag(t, "attachments")));
    assert_eq!(set(ThreadQuery::role("starred")), fixture_set(&|t| flag(t, "starred")));
    assert_eq!(set(ThreadQuery::role("inbox").account("acct-work")), fixture_set(&|t| t["account"] == "acct-work"));
    // Conversations with more than one message hold a reply from the account owner.
    assert_eq!(set(ThreadQuery::role("sent")), fixture_set(&|t| count(t) > 1));
    for label in folders.iter().filter(|f| f.role == "label") {
        assert_eq!(
            set(ThreadQuery::folder(label)),
            fixture_set(&|t| t["account"] == label.account_id.as_str() && has_label(t, &label.name)),
            "label {}",
            label.name
        );
    }
    let only_these = ThreadQuery { thread_ids: Some(vec![thread_of["t05"].clone()]), ..ThreadQuery::role("inbox") };
    assert_eq!(set(only_these), BTreeSet::from(["t05".to_owned()]));

    // Conversations, messages and bodies.
    for s in &seeded.threads {
        let t = expected.threads().iter().find(|t| t["id"] == s.fixture_id.as_str()).unwrap();
        let detail = core.get_thread_detail(&s.thread_id, false).unwrap().unwrap();
        assert_eq!(detail.summary.id, s.thread_id);
        let message_ids: Vec<String> = detail.messages.iter().map(|m| m.id.clone()).collect();
        assert_eq!(message_ids, s.message_ids, "{} messages, oldest first", s.fixture_id);
        let last = detail.messages.last().unwrap();
        let owner = accounts.iter().find(|a| a.id == s.account_id).unwrap();
        assert_eq!(last.from.email, t["from"][1].as_str().unwrap());
        assert_eq!(last.from.name, t["from"][0].as_str().unwrap());
        assert_eq!(last.to.len(), 1);
        assert_eq!(last.to[0].email, owner.email);
        assert_eq!(last.is_unread, flag(t, "unread"));
        assert!(last.html_body.is_empty(), "the conversation view leaves bodies to get_message_body");
        assert_eq!(last.attachments.is_empty(), !flag(t, "attachments"));
        for (older, newer) in detail.messages.iter().zip(detail.messages.iter().skip(1)) {
            assert!(older.date < newer.date);
        }

        let version = last.body_version.expect("a stored body has a version");
        let body = core.get_message_body(&last.id, version).unwrap().unwrap();
        assert_eq!(body.html_body, std::fs::read_to_string(&s.body_file).unwrap(), "{} body", s.fixture_id);
        assert!(!body.text_body.trim().is_empty());
        assert!(!core.is_body_evicted(&last.id, version).unwrap());
        assert!(core.get_message_body(&last.id, version + 1).unwrap().is_none());
        // Opened from the spam folder, a conversation without spam is not there.
        assert!(core.get_thread_detail(&s.thread_id, true).unwrap().is_none());
    }
    let invoice = core.get_thread_detail(&thread_of["t08"], false).unwrap().unwrap();
    let files: Vec<(&str, &str)> = invoice.messages[0]
        .attachments
        .iter()
        .map(|a| (a.filename.as_str(), a.mime_type.as_str()))
        .collect();
    assert_eq!(
        files,
        [("dzfp_26330000000012345678.pdf", "application/pdf"), ("dzfp_26330000000012345678.ofd", "application/ofd")]
    );
    assert!(core.get_thread_detail("no-such-thread", false).unwrap().is_none());

    // Read/unread and star/unstar change the database as the app does and queue the change
    // for the mail server.
    let unread_of = |account: &str| core.list_accounts().unwrap().into_iter().find(|a| a.id == account).unwrap().unread_count;
    let t01 = vec![thread_of["t01"].clone()];
    let before = unread_of("acct-personal");
    let queued_before = core.count_pending_ops(None).unwrap();
    let ops = core.set_read(&t01, true).unwrap();
    assert!(!ops.is_empty());
    assert!(ops.iter().all(|op| op.account_id == "acct-personal" && op.state == "pending"));
    assert!(core.count_pending_ops(Some("acct-personal")).unwrap() > queued_before);
    assert_eq!(unread_of("acct-personal"), before - 1);
    assert!(!set(ThreadQuery::role("inbox").only_unread(true)).contains("t01"));
    let detail = core.get_thread_detail(&t01[0], false).unwrap().unwrap();
    assert!(!detail.summary.is_unread && detail.messages.iter().all(|m| !m.is_unread));
    core.set_read(&t01, false).unwrap();
    assert_eq!(unread_of("acct-personal"), before);

    let t05 = vec![thread_of["t05"].clone()];
    core.set_starred(&t05, true).unwrap();
    assert!(set(ThreadQuery::role("starred")).contains("t05"));
    let starred = |account: &str| {
        core.list_folders(Some(account)).unwrap().into_iter().find(|f| f.role == "starred").unwrap().total_count
    };
    assert_eq!(starred("acct-personal"), 3);
    core.set_flag(&t05, ThreadFlag::Unstar, false, None).unwrap();
    assert_eq!(starred("acct-personal"), 2);
    // The check used when a search result is marked read: the message must still be there.
    let t05_message = seeded.threads.iter().find(|t| t.fixture_id == "t05").unwrap().message_ids[0].clone();
    assert!(core.set_flag(&t05, ThreadFlag::Read, false, Some("no-such-message")).is_err());
    core.set_flag(&t05, ThreadFlag::Read, false, Some(&t05_message)).unwrap();

    // Opening again runs the startup steps on an existing database and keeps everything.
    drop(core);
    let core = Core::open(&dir).unwrap();
    assert_eq!(ids(&core.list_threads(&ThreadQuery::role("inbox")).unwrap()), newest_first);
    assert_eq!(core.list_accounts().unwrap().len(), 2);
    // Sample mail never goes into a database that has accounts.
    assert!(sample::seed_ui_fixture(&core, &fixture_path, &mail_dir).is_err());
    drop(core);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The native client calls `Core` from background executors.
#[test]
fn core_can_be_shared_between_threads() {
    fn shareable<T: Send + Sync + Clone + 'static>() {}
    shareable::<Core>();
}

#[test]
fn opening_a_new_directory_creates_the_apps_schema() {
    let root = scratch("fresh");
    let dir = root.join("nested/data");
    let core = Core::open(&dir).unwrap();
    assert!(core.list_accounts().unwrap().is_empty());
    assert!(core.list_folders(None).unwrap().is_empty());
    assert!(core.list_threads(&ThreadQuery::role("inbox")).unwrap().is_empty());
    assert_eq!(core.count_pending_ops(None).unwrap(), 0);

    let conn = rusqlite::Connection::open(dir.join(DATABASE_FILE)).unwrap();
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert!(version > 0);
    let journal: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(journal, "wal");
    for table in ["accounts", "folders", "threads", "messages", "message_bodies", "attachments", "pending_ops", "kv_settings"] {
        let exists: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)", [table], |r| r.get(0))
            .unwrap();
        assert!(exists, "table {table}");
    }
    // The startup steps recorded what they did, as in the app.
    let ruleset: String = conn
        .query_row("SELECT value_json FROM kv_settings WHERE key='security_ruleset_version'", [], |r| r.get(0))
        .unwrap();
    assert!(ruleset.parse::<u32>().is_ok());
    drop((conn, core));

    // Opening again leaves the schema as it is.
    let core = Core::open(&dir).unwrap();
    let conn = rusqlite::Connection::open(dir.join(DATABASE_FILE)).unwrap();
    let again: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(again, version);
    drop((conn, core));
    std::fs::remove_dir_all(&root).unwrap();
}
