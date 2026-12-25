// The bridge as the native client runs it: a `Core` on its own data directory, the socket
// served by the desktop's `Server`, requests sent by the desktop's `call` (through
// `cli::request_at`, the native command's path to it). Included into `agent::native_tests`.

use super::cli::{installed_app_directory, request_at, run_native_if_requested};
use super::{Failure, Request};
use crate::{AgentAccess, Core, MailEvent};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// A short directory: a socket path has to fit in 104 bytes on macOS.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let base = std::env::var_os("SSD_DEV_TMP_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let dir = base.join(format!("wa{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        std::fs::create_dir(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn seeded(dir: &Path) -> (Core, crate::sample::Seeded) {
    let core = Core::open(dir).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (fixture, mail) = crate::sample::fixture_paths(&root);
    let seeded = crate::sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
    (core, seeded)
}

fn grant(core: &Core, account: &str, allow_drafts: bool) -> crate::AgentStatus {
    core.save_agent_status(&AgentAccess { enabled: true, all_accounts: false, account_ids: vec![account.into()], allow_drafts }).unwrap()
}

fn ok(result: Result<Value, Failure>) -> Value {
    let value = result.unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(value["apiVersion"], 1);
    assert_eq!(value["ok"], true, "{value}");
    value["data"].clone()
}

fn refused(result: Result<Value, Failure>) -> String {
    match result {
        Ok(value) => {
            assert_eq!(value["ok"], false, "{value}");
            value["error"]["code"].as_str().unwrap().to_owned()
        }
        Err(e) => e.code.to_owned(),
    }
}

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

/// The fixture's last message of a conversation, by fixture id.
fn message(seeded: &crate::sample::Seeded, fixture_id: &str) -> String {
    seeded.threads.iter().find(|t| t.fixture_id == fixture_id).unwrap().message_ids.last().unwrap().clone()
}

#[test]
fn the_socket_and_the_command_belong_to_the_native_data_directory() {
    let scratch = Scratch::new();
    let core = Core::open(&scratch.0).unwrap();
    #[cfg(unix)]
    assert_eq!(core.agent_socket_path(), scratch.0.join("agent").join("sock"));
    let status = core.agent_status().unwrap();
    assert!(!status.listening);
    assert_eq!(status.access, AgentAccess::default());
    let exe = std::env::current_exe().unwrap();
    #[cfg(unix)]
    {
        assert_eq!(status.command, format!("'{}' --data-dir '{}' agent", exe.display(), scratch.0.display()));
        assert_eq!(
            super::cli::native_command_prefix(Path::new("/Users/o'neil/Waft Data")).unwrap(),
            format!("'{}' --data-dir '/Users/o'\\''neil/Waft Data' agent", exe.display())
        );
    }

    #[cfg(windows)]
    {
        let dir = dunce::simplified(&scratch.0);
        assert_eq!(status.command, format!("& '{}' --data-dir '{}' agent", exe.display(), dir.display()));
        assert_eq!(
            super::cli::native_command_prefix(Path::new(r"\\?\C:\Users\Alex\AppData\Roaming\app.waft.native")).unwrap(),
            format!(r"& '{}' --data-dir 'C:\Users\Alex\AppData\Roaming\app.waft.native' agent", exe.display())
        );
        assert_eq!(
            super::cli::native_command_prefix(Path::new(r"\\?\UNC\server\share\Waft Data")).unwrap(),
            format!(r"& '{}' --data-dir '\\?\UNC\server\share\Waft Data' agent", exe.display())
        );
        assert_eq!(
            super::cli::native_command_prefix(Path::new(r"C:\Users\o'neil\Waft Data")).unwrap(),
            format!(r"& '{}' --data-dir 'C:\Users\o''neil\Waft Data' agent", exe.display())
        );
    }

    // Only `agent` first, or `--data-dir DIR agent`, is the command; anything else opens the window.
    assert_eq!(run_native_if_requested(&args(&["--lang", "en"])), None);
    assert_eq!(run_native_if_requested(&args(&["--data-dir", "/x"])), None);
    assert_eq!(run_native_if_requested(&args(&["--data-dir", "/x", "--seed", "agent"])), None);
    assert_eq!(run_native_if_requested(&args(&[])), None);

    // The installed app's directories are never reached, whatever the path looks like.
    let home = std::env::home_dir().unwrap();
    let installed = home.join("Library/Application Support/app.waftmail.desktop");
    assert!(installed_app_directory(&installed));
    assert!(installed_app_directory(Path::new("/tmp/app.waftmail.dev/x")));
    assert!(!installed_app_directory(&scratch.0));
    assert_eq!(request_at(&installed, Request::Accounts).unwrap_err().code, "unavailable");
    #[cfg(unix)]
    {
        let link = scratch.0.join("link");
        std::os::unix::fs::symlink(home.join("Library/Application Support/app.waftmail.desktop"), &link).unwrap();
        assert_eq!(request_at(&link, Request::Accounts).unwrap_err().code, "unavailable");
    }
    // No data directory, or one without Waft running: unavailable, as on the desktop.
    assert_eq!(request_at(&scratch.0.join("missing"), Request::Accounts).unwrap_err().code, "unavailable");
    assert_eq!(request_at(&scratch.0, Request::Accounts).unwrap_err().code, "unavailable");
}

#[test]
fn reads_follow_the_authorisation_and_never_change_the_mailbox() {
    let scratch = Scratch::new();
    let (core, seeded) = seeded(&scratch.0);
    let dir = &scratch.0;

    // Off by default: nothing listens.
    assert_eq!(refused(request_at(dir, Request::Accounts)), "unavailable");
    // On without a mailbox, or with one that doesn't exist: refused, nothing starts.
    assert!(core.save_agent_status(&AgentAccess { enabled: true, all_accounts: false, account_ids: vec![], allow_drafts: false }).is_err());
    let missing = AgentAccess { enabled: true, all_accounts: false, account_ids: vec!["acct-missing".into()], allow_drafts: false };
    assert!(core.save_agent_status(&missing).is_err());
    assert!(!core.agent_listening());

    let status = grant(&core, "acct-work", false);
    assert!(status.listening && core.agent_listening());
    #[cfg(unix)]
    {
        let socket = core.agent_socket_path();
        let meta = std::fs::symlink_metadata(&socket).unwrap();
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        assert!(meta.file_type().is_socket());
        assert_eq!(std::fs::metadata(socket.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    }

    let accounts = ok(request_at(dir, Request::Accounts));
    assert_eq!(accounts["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(accounts["accounts"][0]["id"], "acct-work");
    assert_eq!(accounts["accounts"][0]["allowDrafts"], false);
    assert_eq!(accounts["accounts"][0]["source"], "localCache");
    assert!(accounts["accounts"][0].get("serverConfig").is_none());

    // The Inbox of the authorised mailbox only, page by page.
    let page = |before: Option<String>| ok(request_at(dir, Request::List { limit: 1, unread: false, before }));
    let first = page(None);
    assert_eq!(first["messages"].as_array().unwrap().len(), 1);
    let second = page(first["nextCursor"].as_str().map(str::to_owned));
    assert_ne!(first["messages"][0]["messageId"], second["messages"][0]["messageId"]);
    let all = ok(request_at(dir, Request::List { limit: 100, unread: false, before: None }));
    let ids: Vec<&str> = all["messages"].as_array().unwrap().iter().map(|m| m["messageId"].as_str().unwrap()).collect();
    assert!(ids.contains(&message(&seeded, "t03").as_str()));
    assert!(!ids.contains(&message(&seeded, "t01").as_str()), "acct-personal's mail is not listed");

    // Reading leaves the message unread; another mailbox's message is not found.
    let unread = message(&seeded, "t03");
    let read = ok(request_at(dir, Request::Read { message_id: unread.clone(), offset: 0 }));
    assert_eq!(read["message"]["isUnread"], true);
    assert!(read["message"]["bodyAvailable"].as_bool().unwrap());
    assert!(read["message"].get("htmlBody").is_none());
    let thread = core.get_thread_detail(&read["message"]["threadId"].as_str().unwrap().to_owned(), false).unwrap().unwrap();
    assert!(thread.messages.iter().find(|m| m.id == unread).unwrap().is_unread);
    let other = message(&seeded, "t01");
    assert_eq!(refused(request_at(dir, Request::Read { message_id: other.clone(), offset: 0 })), "not_found");

    // Search stays in the mailbox too.
    let found = ok(request_at(dir, Request::Search { query: "Migration".into(), limit: 10, unread: false }));
    assert!(found["messages"].as_array().unwrap().iter().all(|m| m["messageId"].as_str().unwrap().starts_with("acct-work")));
    assert!(!found["messages"].as_array().unwrap().is_empty());
    let elsewhere = ok(request_at(dir, Request::Search { query: "Kestrel".into(), limit: 10, unread: false }));
    assert_eq!(elsewhere["messages"], json!([]));

    // No drafts without the second permission.
    let reply = Request::DraftReply { message_id: unread.clone(), body: "Thanks".into() };
    assert_eq!(refused(request_at(dir, reply)), "draft_access_denied");

    // Moving the authorisation moves what is readable at once.
    grant(&core, "acct-personal", false);
    assert!(ok(request_at(dir, Request::Read { message_id: other, offset: 0 }))["message"].is_object());
    assert_eq!(refused(request_at(dir, Request::Read { message_id: unread, offset: 0 })), "not_found");

    // Revoked: the socket closes and its file goes.
    let off = core.save_agent_status(&AgentAccess { enabled: false, all_accounts: false, account_ids: vec!["acct-personal".into()], allow_drafts: false }).unwrap();
    assert!(!off.listening && !core.agent_listening());
    #[cfg(unix)]
    assert!(!core.agent_socket_path().exists());
    assert_eq!(refused(request_at(dir, Request::Accounts)), "unavailable");
}

#[test]
fn selected_mailboxes_share_one_inbox_cursor_and_keep_their_own_drafts() {
    let scratch = Scratch::new();
    let dir = &scratch.0;
    let (core, seeded) = seeded(dir);
    let selection = AgentAccess {
        enabled: true,
        all_accounts: false,
        account_ids: vec!["acct-work".into(), "acct-personal".into()],
        allow_drafts: true,
    };
    core.save_agent_status(&selection).unwrap();
    let page = |limit, before| ok(request_at(dir, Request::List { limit, unread: false, before }));
    let inbox = page(100, None);
    let messages = inbox["messages"].as_array().unwrap();
    for id in &selection.account_ids {
        assert!(messages.iter().any(|m| m["accountId"] == *id));
    }
    let first = page(3, None);
    let second = page(100, Some(first["nextCursor"].as_str().unwrap().to_owned()));
    assert_eq!(first["messages"].as_array().unwrap(), &messages[..3]);
    assert_eq!(second["messages"].as_array().unwrap(), &messages[3..]);
    let search = || ok(request_at(dir, Request::Search { query: "Migration".into(), limit: 10, unread: false }));
    assert!(search()["messages"].as_array().unwrap().iter().any(|m| m["accountId"] == "acct-work"));
    let reply = Request::DraftReply { message_id: message(&seeded, "t03"), body: "Thanks".into() };
    let draft = ok(request_at(dir, reply));
    assert_eq!(draft["accountId"], "acct-work");
    grant(&core, "acct-personal", true);
    assert_eq!(search()["messages"], json!([]));
    let show = Request::DraftShow { draft_id: draft["draftId"].as_str().unwrap().into() };
    assert_eq!(refused(request_at(dir, show)), "draft_unavailable");
}

#[test]
fn drafts_are_saved_announced_and_never_rewritten_under_an_open_window() {
    let scratch = Scratch::new();
    let (core, seeded) = seeded(&scratch.0);
    let dir = &scratch.0;
    let (changed, changes) = mpsc::channel();
    let _events = core.subscribe(move |event| {
        if let MailEvent::DataChanged(change) = event {
            let _ = changed.send(change.clone());
        }
    });
    grant(&core, "acct-work", true);
    let original = message(&seeded, "t03");

    let reply = || Request::DraftReply { message_id: original.clone(), body: "收到，谢谢 <team> & co".into() };
    let saved = ok(request_at(dir, reply()));
    let id = saved["draftId"].as_str().unwrap().to_owned();
    assert!(id.starts_with("draft:agent-"));
    assert_eq!(saved["status"], "draft");
    assert_eq!(saved["accountId"], "acct-work");
    assert_eq!(saved["subject"], "Re: Q1 发布计划和评审时间");
    // `waftmail://data-changed` with no payload: the window reads everything again.
    assert_eq!(changes.recv_timeout(Duration::from_secs(5)).unwrap(), None);
    // The same reply again is the same draft, and nothing is written.
    assert_eq!(ok(request_at(dir, reply()))["draftId"], id.as_str());
    assert!(changes.recv_timeout(Duration::from_millis(300)).is_err());
    let stored = core.database().draft_request(&id).unwrap().unwrap();
    assert_eq!(stored.html_body, "<p>收到，谢谢 &lt;team&gt; &amp; co</p>");
    assert_eq!(stored.in_reply_to.as_deref(), Some("<t03.4@lumen.example>"));
    assert_eq!(core.database().next_delivery_at().unwrap(), None, "nothing is queued to send");

    let shown = ok(request_at(dir, Request::DraftShow { draft_id: id.clone() }));
    assert_eq!(shown["revision"], saved["revision"]);
    let update = |revision: &Value, body: &str| Request::DraftUpdate {
        draft_id: id.clone(),
        revision: revision.as_str().unwrap().into(),
        body: body.into(),
    };

    // A compose window editing the draft: the agent may not rewrite it.
    let editing = core.editing_draft(&id);
    let other_window = core.editing_draft("draft:someone-else");
    assert_eq!(refused(request_at(dir, update(&saved["revision"], "Edited"))), "draft_conflict");
    drop(editing);
    let updated = ok(request_at(dir, update(&saved["revision"], "Edited")));
    assert_ne!(updated["revision"], saved["revision"]);
    assert_eq!(changes.recv_timeout(Duration::from_secs(5)).unwrap(), None);
    // An old revision: someone changed it since.
    assert_eq!(refused(request_at(dir, update(&saved["revision"], "Again"))), "draft_conflict");
    drop(other_window);
    assert_eq!(core.database().draft_request(&id).unwrap().unwrap().text_body, "Edited");

    // `draft open` without a main window: the desktop's answer to a window that can't open.
    assert_eq!(refused(request_at(dir, Request::DraftOpen { draft_id: id.clone() })), "window_error");
    // With one: it gets the stored draft as the desktop's compose window does.
    let (opened, opens) = mpsc::channel();
    core.set_agent_compose_opener(Some(std::sync::Arc::new(move |request: crate::AgentDraftOpen| {
        let _ = opened.send((request.mode().map(str::to_owned), request.request().unwrap(), request.title.clone()));
        request.opened(Ok(()));
    })));
    let answer = ok(request_at(dir, Request::DraftOpen { draft_id: id.clone() }));
    assert_eq!(answer, json!({ "draftId": id, "opened": true }));
    let (mode, request, title) = opens.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(mode.as_deref(), Some("reply"));
    assert_eq!(request.draft_id.as_deref(), Some(id.as_str()));
    assert_eq!(request.text_body, "Edited");
    assert_eq!(title, "Re: Q1 发布计划和评审时间");
    // A main window that fails to open it.
    core.set_agent_compose_opener(Some(std::sync::Arc::new(|request: crate::AgentDraftOpen| request.opened(Err("no".into())))));
    assert_eq!(refused(request_at(dir, Request::DraftOpen { draft_id: id.clone() })), "window_error");
    core.set_agent_compose_opener(None);

    // Drafts turned off again: no draft command, not even reading one back.
    grant(&core, "acct-work", false);
    assert_eq!(refused(request_at(dir, Request::DraftShow { draft_id: id.clone() })), "draft_access_denied");
    // Another mailbox: its drafts are out of reach.
    grant(&core, "acct-personal", true);
    assert_eq!(refused(request_at(dir, Request::DraftShow { draft_id: id })), "draft_unavailable");
}

#[test]
fn restore_and_stop_follow_the_stored_authorisation() {
    let scratch = Scratch::new();
    let (core, _) = seeded(&scratch.0);
    core.restore_agent_bridge().unwrap();
    assert!(!core.agent_listening(), "off by default");
    grant(&core, "acct-work", false);
    core.stop_agent_bridge();
    assert!(!core.agent_listening());
    #[cfg(unix)]
    assert!(!core.agent_socket_path().exists());
    assert_eq!(refused(request_at(&scratch.0, Request::Accounts)), "unavailable");
    // The authorisation stays for the next launch, where restore starts the socket again.
    assert!(core.agent_status().unwrap().access.enabled);
    core.restore_agent_bridge().unwrap();
    assert!(core.agent_listening());
    assert_eq!(ok(request_at(&scratch.0, Request::Accounts))["accounts"][0]["id"], "acct-work");
    // Re-enabling immediately after stopping must not conflict with our own old listener.
    core.stop_agent_bridge();
    core.restore_agent_bridge().unwrap();
    core.restore_agent_bridge().unwrap();
    // A second listener on the same directory (another process) can't replace it.
    let second = Core::open(&scratch.0).unwrap();
    assert!(second.restore_agent_bridge().is_err());
    assert!(!second.agent_listening());
    assert_eq!(ok(request_at(&scratch.0, Request::Accounts))["accounts"][0]["id"], "acct-work");
    core.stop_agent_bridge();
}
