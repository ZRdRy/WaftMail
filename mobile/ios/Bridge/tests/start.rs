//! Opening the mailbox: what is refused, what a new one starts with, and a folder that iOS has
//! moved since the last time.

mod support;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};
use support::{call, given_folder, in_its_own_process, options, refused, start, text, threads};
use waft_core::RESULT;
use waftmail_core::models::ComposeRequest;
use waftmail_core::Core;

/// What the settings are after a start; the first time, the user then chooses something else.
#[test]
#[ignore = "run by a_later_start_keeps_what_was_chosen"]
fn a_start() {
    let Some(folder) = given_folder() else { return };
    let first = !folder.join("data").exists();
    assert_eq!(start(&options(&folder, false).to_string()), None);
    let mut settings = call("settings", json!({}));
    let found = json!([settings["language"], settings["sendDelaySeconds"], settings["showNotificationDetails"]]);
    assert_eq!(found, if first { json!(["zh-CN", 10, true]) } else { json!(["zh-CN", 0, false]) });
    assert_eq!((&settings["blockRemoteImages"], &settings["blockTrackers"]), (&json!(false), &json!(true)));
    settings["sendDelaySeconds"] = json!(0);
    settings["showNotificationDetails"] = json!(false);
    call("update_settings", json!({ "settings": settings }));
}

#[test]
fn a_later_start_keeps_what_was_chosen() {
    let folder = tempfile::tempdir().unwrap();
    in_its_own_process("a_start", folder.path());
    in_its_own_process("a_start", folder.path());
}

/// The app before iOS moved its folder: a draft with a file, which was opened once, and files
/// that belong to nothing any more.
#[test]
#[ignore = "run by the_mailbox_opens_once_and_finds_its_moved_files"]
fn the_app_before_it_was_moved() {
    let Some(folder) = given_folder() else { return };
    let core = Core::open(folder.join("data")).unwrap();
    core.set_downloads_dir(Some(folder.join("files")));
    let account = json!({
        "provider": "customImap", "email": "yuan@example.com", "password": "", "color": null,
        "serverConfig": {
            "imapHost": "imap.example.com", "imapPort": 993, "imapTls": true, "smtpHost": "smtp.example.com",
            "smtpPort": 465, "smtpTls": "tls", "needsImapId": false, "oauthClientId": null,
        },
    });
    let account = core.accept_sample_account(serde_json::from_value(account).unwrap()).unwrap();
    let staged = core.stage_attachment(b"the plan").unwrap();
    let draft: ComposeRequest = serde_json::from_value(json!({
        "accountId": account.id, "to": [], "cc": [], "bcc": [], "subject": "Draft", "htmlBody": "", "textBody": "",
        "attachments": [{ "filename": "plan.txt", "mimeType": "text/plain", "stagedId": staged.staged_id, "size": 8 }],
    }))
    .unwrap();
    let id = core.save_draft(draft).unwrap();
    futures::executor::block_on(core.save_attachment_to_downloads(&format!("{id}:att:0"))).unwrap();

    let cached = files(&folder.join("data/attachments"));
    assert_eq!(cached.len(), 1, "{cached:?}");
    old_file(&cached[0].with_file_name("of a letter that is gone.txt"), 1);
    old_file(&folder.join("data/staged-attachments/picked-and-forgotten"), 48);
}

/// Every file below `folder`.
fn files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    entries
        .flatten()
        .flat_map(|entry| if entry.path().is_dir() { files(&entry.path()) } else { vec![entry.path()] })
        .collect()
}

fn old_file(path: &Path, hours: u64) {
    let file = File::create(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
}

#[test]
fn the_mailbox_opens_once_and_finds_its_moved_files() {
    let scratch = tempfile::tempdir().unwrap();
    let stage = |options: &Value| start(&options.to_string()).expect("a problem")["stage"].clone();
    assert_eq!(start("{").unwrap()["stage"], "options");
    assert_eq!(stage(&json!({ "filesDir": "/", "demo": false })), "options");
    let mut wrong = options(scratch.path(), false);
    wrong["demo"] = json!("yes");
    assert_eq!(stage(&wrong), "options");
    // A folder that cannot be made.
    let file = scratch.path().join("file");
    fs::write(&file, "").unwrap();
    let problem = start(&options(&file, false).to_string()).unwrap();
    assert!(problem["stage"] == "打开邮件数据库" && !text(&problem["detail"]).is_empty(), "{problem}");
    // Nothing is running yet, and nobody listens.
    support::send("list_accounts", json!({}));

    let (before, now) = (scratch.path().join("before"), scratch.path().join("now"));
    in_its_own_process("the_app_before_it_was_moved", &before);
    fs::rename(&before, &now).unwrap();
    assert_eq!(start(&options(&now, false).to_string()), None);
    assert_eq!(stage(&options(&now, false)), "options");
    assert_eq!(refused("make_coffee", json!({})), "unknown method: make_coffee");

    let draft = threads("drafts")[0]["id"].clone();
    let detail = call("get_thread_detail", json!({ "threadId": draft }));
    let attachment = &detail["messages"][0]["attachments"][0];
    let cached = PathBuf::from(text(&attachment["localPath"]));
    assert!(cached.starts_with(&now) && fs::read(&cached).unwrap() == b"the plan", "{attachment}");
    let saved = call("save_attachment_to_downloads", json!({ "attachmentId": attachment["id"] }));
    let saved = PathBuf::from(text(&saved["path"]));
    assert!(saved.starts_with(now.join("files")) && fs::read(saved).unwrap() == b"the plan");

    // What belongs to nothing goes after a while; the draft keeps its files.
    let (attachments, staged) = (now.join("data/attachments"), now.join("data/staged-attachments"));
    assert_eq!((files(&attachments).len(), files(&staged).len()), (2, 2));
    let until = Instant::now() + Duration::from_secs(20);
    while (files(&attachments).len(), files(&staged).len()) != (1, 1) {
        assert!(Instant::now() < until, "{:?} {:?}", files(&attachments), files(&staged));
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(cached.exists());
    assert_eq!(RESULT, 0);
}
