use super::{cli, mail, Access, Failure, Request, RequestFrame};
use crate::{commands::persist_draft, db::Database};
use serde_json::{json, Value};
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, PermissionsExt};

const DEMO: &str = "demo-waftmail";
const MESSAGE: &str = "demo-msg-roadmap-1";
const UNREAD: &str = "demo-msg-otp";

fn fixture() -> Database {
    let db = Database::open_in_memory().unwrap();
    assert!(db.seed_demo_if_empty().unwrap());
    db
}

fn grant(db: &Database, account_id: &str, allow_drafts: bool) {
    db.save_agent_access(&Access {
        enabled: true,
        all_accounts: false,
        account_ids: vec![account_id.into()],
        allow_drafts,
    })
    .unwrap();
}

fn read() -> Request {
    Request::Read {
        message_id: UNREAD.into(),
        offset: 0,
    }
}

fn reply(body: &str) -> Request {
    Request::DraftReply {
        message_id: MESSAGE.into(),
        body: body.into(),
    }
}

fn data(action: Result<mail::Action, Failure>) -> Value {
    match action {
        Ok(mail::Action::Data(data) | mail::Action::Saved(data)) => data,
        Err(error) => panic!("{error:?}"),
        Ok(mail::Action::Open(_)) => panic!("expected data"),
    }
}

fn failure(result: Result<mail::Action, Failure>) -> &'static str {
    match result {
        Err(error) => error.code,
        Ok(_) => panic!("expected a rejected request"),
    }
}

#[test]
fn all_mailboxes_tracks_new_accounts_but_a_selection_does_not() {
    let db = fixture();
    let all = Access {
        enabled: true,
        all_accounts: true,
        ..Access::default()
    };
    db.save_agent_access(&all).unwrap();
    let accounts = || {
        data(mail::handle(&db, Request::Accounts, |_| false))["accounts"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(accounts(), 1);
    let mut other = db.get_account(DEMO).unwrap().unwrap();
    other.id = "second".into();
    other.email = "second@example.invalid".into();
    db.insert_account(&other).unwrap();
    assert_eq!(accounts(), 2);
    let selected = Access {
        enabled: true,
        account_ids: vec![DEMO.into(), other.id.clone()],
        ..Access::default()
    };
    db.save_agent_access(&selected).unwrap();
    other.id = "third".into();
    other.email = "third@example.invalid".into();
    db.insert_account(&other).unwrap();
    assert_eq!(accounts(), 2);
    db.save_agent_access(&all).unwrap();
    assert_eq!(accounts(), 3);

    db.save_agent_access(&selected).unwrap();
    db.delete_account("second").unwrap();
    other.id = "second".into();
    other.email = "second@example.invalid".into();
    db.insert_account(&other).unwrap();
    assert_eq!(accounts(), 1);
    assert_eq!(db.agent_access().unwrap().account_ids, vec![DEMO]);
}

#[test]
fn reads_stay_in_scope_and_keep_unread_state() {
    let db = fixture();
    assert_eq!(failure(mail::handle(&db, read(), |_| false)), "disabled");
    let mut other = db.get_account(DEMO).unwrap().unwrap();
    other.id = "other-fixture".into();
    other.email = "other@example.invalid".into();
    db.insert_account(&other).unwrap();
    grant(&db, &other.id, false);
    assert_eq!(failure(mail::handle(&db, read(), |_| false)), "not_found");
    let search = || Request::Search {
        query: "路线图".into(),
        limit: 10,
        unread: false,
    };
    assert_eq!(
        data(mail::handle(&db, search(), |_| false))["messages"],
        json!([])
    );
    assert_eq!(
        data(mail::handle(&db, Request::Accounts, |_| false))["accounts"][0]["id"],
        other.id
    );

    grant(&db, DEMO, false);
    let original = db.get_message_for_security(UNREAD).unwrap().unwrap();
    let read = data(mail::handle(&db, read(), |_| false));
    assert_eq!(read["message"]["messageId"], UNREAD);
    assert!(original.is_unread);
    assert_eq!(read["message"]["isUnread"], true);
    assert!(read["message"]["bodyAvailable"].as_bool().unwrap());
    assert!(read["message"].get("htmlBody").is_none());
    assert!(read["account"].get("serverConfig").is_none());
    assert!(data(mail::handle(&db, search(), |_| false))["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["messageId"] == MESSAGE));
    assert_eq!(
        db.get_message_for_security(UNREAD)
            .unwrap()
            .unwrap()
            .is_unread,
        original.is_unread
    );
    assert_eq!(
        failure(mail::handle(&db, reply("Thanks"), |_| false)),
        "draft_access_denied"
    );

    db.save_agent_access(&Access::default()).unwrap();
    assert_eq!(
        failure(mail::handle(&db, Request::Accounts, |_| false)),
        "disabled"
    );
}

#[test]
fn inbox_cursor_returns_distinct_messages_in_the_authorized_mailbox() {
    let db = fixture();
    grant(&db, DEMO, false);
    let page = |before| {
        data(mail::handle(
            &db,
            Request::List {
                limit: 2,
                unread: false,
                before,
            },
            |_| false,
        ))
    };
    let first = page(None);
    let second = page(Some(first["nextCursor"].as_str().unwrap().into()));
    let messages = |value: Value| {
        value["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["messageId"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let first = messages(first);
    let second = messages(second);
    assert_eq!(first.len(), 2);
    assert_eq!(second.len(), 2);
    assert!(second.iter().all(|id| !first.contains(id)));
}

#[test]
fn draft_retries_and_revisions_preserve_the_desktop_send_flow() {
    let db = fixture();
    grant(&db, DEMO, true);
    let original = db.get_message_for_security(MESSAGE).unwrap().unwrap();
    let create = || mail::handle(&db, reply("Thanks <team> & friends!"), |_| false);
    let saved = data(create());
    let id = saved["draftId"].as_str().unwrap();
    assert_eq!(data(create())["draftId"], id);
    assert_eq!(saved["accountId"], DEMO);
    assert_eq!(saved["to"], json!([original.from.email]));
    let request = db.draft_request(id).unwrap().unwrap();
    assert_eq!(request.thread_id, Some(original.thread_id));
    assert_eq!(request.in_reply_to, Some(original.rfc_message_id));
    assert_eq!(
        request.html_body,
        "<p>Thanks &lt;team&gt; &amp; friends!</p>"
    );
    assert_eq!(db.next_delivery_at().unwrap(), None);

    let open = || Request::DraftOpen {
        draft_id: id.into(),
    };
    assert!(matches!(
        mail::handle(&db, open(), |_| false),
        Ok(mail::Action::Open(_))
    ));
    let edit = || Request::DraftUpdate {
        draft_id: id.into(),
        revision: saved["revision"].as_str().unwrap().into(),
        body: "Updated reply".into(),
    };
    assert_eq!(
        failure(mail::handle(&db, edit(), |_| true)),
        "draft_conflict"
    );
    let updated = data(mail::handle(&db, edit(), |_| false));
    assert_ne!(updated["revision"], saved["revision"]);
    assert_eq!(updated["to"], saved["to"]);
    assert_eq!(
        failure(mail::handle(&db, edit(), |_| false)),
        "draft_conflict"
    );

    let queued = db.draft_request(id).unwrap().unwrap();
    assert_eq!(queued.text_body, "Updated reply");
    let send_at = chrono::Utc::now().timestamp_millis() + 3_600_000;
    assert_eq!(persist_draft(&db, queued, Some(send_at)).unwrap(), id);
    assert_eq!(
        failure(mail::handle(&db, open(), |_| false)),
        "draft_unavailable"
    );
    assert_eq!(db.next_delivery_at().unwrap(), Some(send_at));
}

#[test]
fn rejects_sending_account_overrides_and_invalid_input() {
    let parse = |args: &[&str]| {
        cli::parse(
            &args.iter().map(|arg| (*arg).into()).collect::<Vec<_>>(),
            None,
        )
    };
    assert!(parse(&["send", "message-id"]).is_err());
    assert!(parse(&["draft", "reply", MESSAGE]).is_err());
    assert!(parse(&["read", MESSAGE, "--account", "other"]).is_err());
    assert!(parse(&["list", "--limit", "101"])
        .unwrap()
        .validate()
        .is_err());
    assert!(serde_json::from_value::<RequestFrame>(json!({
        "version": 1,
        "request": { "command": "read", "messageId": MESSAGE, "offset": 0, "accountId": "other" },
    }))
    .is_err());
}

#[cfg(unix)]
#[test]
fn socket_is_private_and_only_reclaims_a_stale_listener() {
    let base = std::env::var_os("SSD_DEV_TMP_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let dir = base.join(&suffix[..10]);
    fs::create_dir(&dir).unwrap();
    let path = super::socket_path(&dir);
    let (listener, lock, _) = super::bind_socket(&path).unwrap();
    let parent = path.parent().unwrap();
    assert_eq!(
        fs::metadata(parent).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(super::bind_socket(&path).is_err());
    assert!(fs::symlink_metadata(&path).unwrap().file_type().is_socket());
    drop(listener);
    drop(lock);
    let replacement = super::bind_socket(&path).unwrap();
    drop(replacement);
    fs::remove_dir_all(dir).unwrap();
}
