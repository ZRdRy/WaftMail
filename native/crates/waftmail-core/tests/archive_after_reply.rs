//! 回复后归档 against loopback servers: a reply goes out through the outbox while its
//! conversation is archived, in every order and spacing the two can take. Each time the
//! conversation has to end up in the Archive under its own subject, with the server's copy of
//! the original read back from the Archive folder, well before the minute's background sync
//! could repair anything.
//!
//! The desktop's mail code keeps process-wide state, so everything runs in one test.

#[path = "support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::time::{Duration, Instant};

use futures::executor::block_on;
use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};
use waftmail_core::models::{AddPasswordAccountRequest, ComposeRequest, ProviderKind, ServerConfig};
use waftmail_core::{Core, MailOptions, ThreadChange, ThreadQuery};

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";

fn mail(id: &str, subject: &str) -> Vec<u8> {
    // Written a while before the reply, as in the compose end-to-end run (a Date in the same
    // second as the reply would tie, and the tie goes to whichever row was stored first).
    let date = (chrono::Utc::now() - chrono::Duration::minutes(5)).to_rfc2822();
    format!(
        "From: Owner <owner@example.test>\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nCan we go ahead?\r\n"
    )
    .into_bytes()
}

fn wait_for<T>(what: &str, limit: Duration, mut check: impl FnMut() -> Option<T>) -> Result<T, String> {
    let started = Instant::now();
    loop {
        if let Some(value) = check() {
            return Ok(value);
        }
        if started.elapsed() > limit {
            return Err(format!("timed out waiting for {what}"));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn a_reply_archived_as_it_goes_out_ends_up_in_the_archive_under_its_subject() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("archive-after-reply-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    std::env::set_var("SSL_CERT_FILE", &ca);

    let servers = tokio::runtime::Runtime::new().unwrap();
    let folders = vec![
        ImapFolder::new("INBOX", "", 31),
        ImapFolder::new("Sent", r"\Sent", 32),
        ImapFolder::new("Drafts", r"\Drafts", 33),
        ImapFolder::new("Trash", r"\Trash", 34),
        ImapFolder::new("Junk", r"\Junk", 35),
        ImapFolder::new("Archive", r"\Archive", 36),
    ];
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));

    let core = Core::open(root.join("data")).unwrap();
    core.start_mail(MailOptions::default()).unwrap();
    let account = block_on(core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: USER.into(),
        display_name: Some("Reader".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: ServerConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: imap.addr.port(),
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "127.0.0.1".into(),
            smtp_port: smtp.addr.port(),
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
            login_name: None,
        },
    }))
    .unwrap();
    let inbox = ThreadQuery::role("inbox").account(account.id.clone());
    let archive = ThreadQuery::role("archive").account(account.id.clone());
    wait_for("the first sync", Duration::from_secs(30), || {
        core.sync_statuses().iter().any(|s| s.account_id == account.id && s.state == "idle").then_some(())
    })
    .unwrap();

    // (archive before the reply is queued, pause between the two in ms)
    let orders: Vec<(bool, u64)> = [0u64, 20, 120, 360, 420, 700, 1200]
        .into_iter()
        .flat_map(|pause| [(true, pause), (false, pause)])
        .collect();
    let mut problems = Vec::new();
    let held_round = orders.len();
    for (round, (archive_first, pause)) in orders.into_iter().chain([(true, 0)]).enumerate() {
        let subject = format!("Budget question {round}");
        let id = format!("budget-{round}@example.test");
        imap.deliver_to_inbox(mail(&id, &subject));
        // Read at once (the new-mail watcher's timing is not what this test is about).
        if let Err(e) = block_on(core.sync_account(Some(&account.id))) {
            eprintln!("round {round}: the sync before it failed: {}", e.message());
        }
        let thread = wait_for(&format!("{subject} in the Inbox"), Duration::from_secs(30), || {
            core.list_threads(&inbox).unwrap().into_iter().find(|t| t.subject == subject)
        })
        .unwrap();
        let reply = ComposeRequest {
            account_id: account.id.clone(),
            to: vec!["owner@example.test".into()],
            cc: vec![],
            bcc: vec![],
            subject: format!("Re: {subject}"),
            html_body: "<p>Approved.</p>".into(),
            text_body: "Approved.".into(),
            in_reply_to: Some(format!("<{id}>")),
            references: Some(format!("<{id}>")),
            thread_id: Some(thread.id.clone()),
            draft_id: None,
            attachments: vec![],
        };
        let archive_it = || core.mutate_threads(&[thread.id.clone()], ThreadChange::Archive, false).unwrap();
        if round == held_round {
            // The server moved the original. The sync has read Inbox but not yet read the
            // new Archive UID. A reply queued in this gap can be stored before the original.
            let (reached, waiting) = std::sync::mpsc::channel();
            let (resume, paused) = tokio::sync::oneshot::channel();
            imap.state.lock().unwrap().archive_fetch = Some((round + 1, reached, paused));
            archive_it();
            waiting.recv_timeout(Duration::from_secs(20)).expect("Archive fetch after MOVE");
            assert!(core.get_thread_detail(&thread.id, false).unwrap().is_none(), "Inbox UID still present");
            core.queue_delivery(reply, 0).unwrap();
            resume.send(()).unwrap();
        } else if archive_first {
            archive_it();
            std::thread::sleep(Duration::from_millis(pause));
            core.queue_delivery(reply, 0).unwrap();
        } else {
            core.queue_delivery(reply, 0).unwrap();
            std::thread::sleep(Duration::from_millis(pause));
            archive_it();
        }
        // Well under the background sync's minute: only the follow-ups of the two changes count.
        let settled = wait_for(&subject, Duration::from_secs(20), || {
            let waiting = core.count_pending_ops(Some(&account.id)).unwrap();
            let in_inbox = core.list_threads(&inbox).unwrap().iter().any(|t| t.id == thread.id || t.subject == subject);
            let archived = core.list_threads(&archive).unwrap();
            let on_server = {
                let state = imap.state.lock().unwrap();
                let has = |folder: &str| {
                    state.folder(folder).is_some_and(|f| f.messages.iter().any(|m| String::from_utf8_lossy(&m.raw).contains(&format!("<{id}>"))))
                };
                !has("INBOX") && has("Archive")
            };
            (waiting == 0 && !in_inbox && on_server && archived.iter().any(|t| t.subject == subject)).then_some(())
        });
        if settled.is_err() {
            let archived: Vec<String> = core.list_threads(&archive).unwrap().into_iter().map(|t| t.subject).filter(|s| s.contains(&subject)).collect();
            let held = core.get_thread_detail(&thread.id, false).ok().flatten().map(|d| {
                d.messages.iter().map(|m| format!("{} uid {:?} sent {}", m.subject, m.remote_uid, m.is_sent)).collect::<Vec<_>>()
            });
            let status = core.sync_statuses().into_iter().find(|s| s.account_id == account.id).map(|s| format!("{} {:?}", s.state, s.detail));
            problems.push(format!(
                "round {round} (archive first {archive_first}, pause {pause} ms): archive lists {archived:?}, the conversation holds {held:?}, sync {status:?}"
            ));
        } else if round == held_round {
            let archived_id = wait_for("the original and its newer sent reply together", Duration::from_secs(20), || {
                let archived = core.list_threads(&archive).unwrap().into_iter().find(|t| t.subject == subject)?;
                let detail = core.get_thread_detail(&archived.id, false).unwrap()?;
                let original = detail.messages.iter().any(|m| !m.is_sent && m.remote_uid.is_some() && m.subject == subject);
                let sent = detail.messages.last().is_some_and(|m| m.is_sent && m.subject == format!("Re: {subject}"));
                (original && sent && core.count_pending_ops(Some(&account.id)).unwrap() == 0).then_some(archived.id)
            }).unwrap();

            // Inbox takes precedence over the original's Archive folder during the
            // optimistic local change, and after the server gives it a fresh Inbox UID.
            core.mutate_threads(&[archived_id], ThreadChange::Unarchive, false).unwrap();
            let restored = || {
                core.list_threads(&inbox).unwrap().iter().any(|t| t.subject == subject)
                    && !core.list_threads(&archive).unwrap().iter().any(|t| t.subject == subject)
            };
            assert!(restored());
            wait_for("the restored thread in Inbox", Duration::from_secs(20), || {
                let new_uid = {
                    let state = imap.state.lock().unwrap();
                    let message_id = format!("Message-ID: <{id}>");
                    let uid = |folder: &str| state.folder(folder).unwrap().messages.iter()
                        .find(|m| String::from_utf8_lossy(&m.raw).contains(&message_id)).map(|m| m.uid);
                    if uid("Archive").is_some() {
                        return None;
                    }
                    uid("INBOX")?
                };
                let thread = core.list_threads(&inbox).unwrap().into_iter().find(|t| t.subject == subject)?;
                let detail = core.get_thread_detail(&thread.id, false).unwrap()?;
                let original = detail.messages.iter().any(|m| m.remote_uid == Some(i64::from(new_uid)) && m.subject == subject);
                (original && core.count_pending_ops(Some(&account.id)).unwrap() == 0 && restored()).then_some(())
            }).unwrap();
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
