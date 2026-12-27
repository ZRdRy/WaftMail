//! The mail code end to end through `Core`, against loopback servers (tests/support): add
//! accounts (IMAP+SMTP and POP3+SMTP), sync, send through the outbox with Cc, Bcc, an
//! attachment and reply headers, a send whose outcome is unknown, read/star/move/delete
//! pushed to the server, folder rename and delete, IDLE and the new-mail event, removal.
//!
//! Nothing leaves the machine: the servers listen on 127.0.0.1, accounts keep their
//! passwords in memory (`CredentialStore::Memory`), and TLS trusts only a certificate
//! authority made for this run (`SSL_CERT_FILE`, honoured in test builds only; see the
//! dev-dependencies in Cargo.toml). The desktop's mail code keeps process-wide state, so
//! everything runs in this one test, in this one process.

#[path = "support/draft_revision.rs"]
mod draft_revision;
#[path = "support/mock_servers.rs"]
mod mock_servers;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::executor::block_on;
use mail_parser::{MessageParser, MimeHeaders};
use mock_servers::{ImapFolder, MockImap, MockPop3, MockSmtp, TestTls};
use waftmail_core::models::{
    AddPasswordAccountRequest, ComposeAttachment, ComposeRequest, OutgoingServer, Pop3Config, Pop3Security, ProviderKind,
    SendOutcome, ServerConfig,
};
use waftmail_core::{Core, MailEvent, MailOptions, ThreadChange, ThreadQuery};

const USER: &str = "reader@example.test";
const POP_USER: &str = "pop-reader@example.test";
/// A mailbox whose servers take a directory name at sign-in, as an on-premises Exchange does.
const NAMED_LOGIN: &str = r"CORP\wen.li";
const NAMED_EMAIL: &str = "wen.li@corp.example.test";
const PASSWORD: &str = "loopback-app-password";
const WAIT: Duration = Duration::from_secs(30);

fn mail(id: &str, from: &str, to: &str, subject: &str, body: &str) -> Vec<u8> {
    let date = chrono::Utc::now().to_rfc2822();
    format!(
        "From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(started.elapsed() < WAIT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn header<'a>(message: &'a mail_parser::Message<'a>, name: &str) -> Option<String> {
    message.header_raw(name).map(|value| value.trim().to_owned())
}

#[test]
fn mail_end_to_end_against_loopback_servers() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mail-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    // Before any TLS connection: the mail code reads its trust anchors once.
    std::env::set_var("SSL_CERT_FILE", &ca);

    let servers = tokio::runtime::Runtime::new().unwrap();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 11),
        ImapFolder::new("Sent", r"\Sent", 12),
        ImapFolder::new("Drafts", r"\Drafts", 13),
        ImapFolder::new("Trash", r"\Trash", 14),
        ImapFolder::new("Junk", r"\Junk", 15),
        ImapFolder::new("Archive", r"\Archive", 16),
        ImapFolder::new("Projects", "", 17),
    ];
    folders[0].add(mail("m1@example.test", "Alice <alice@example.test>", USER, "Quarterly plan", "Can you look at the plan?"), &[]);
    folders[0].add(mail("m2@example.test", "Bob <bob@example.test>", USER, "Lunch on Friday", "Lunch?"), &[]);
    // Archived mail from long ago, for the storage cleanup below.
    let old_report = String::from_utf8(mail("old@example.test", "Dora <dora@example.test>", USER, "Old report", "Figures from 2024"))
        .unwrap()
        .replace(&format!("Date: {}", chrono::Utc::now().to_rfc2822()), "Date: Mon, 15 Jan 2024 09:00:00 +0000");
    assert!(old_report.contains("Date: Mon, 15 Jan 2024"));
    folders[5].add(old_report.into_bytes(), &[r"\Seen"]);
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let pop_smtp = servers.block_on(MockSmtp::start(&tls, POP_USER, PASSWORD));
    let pop3 = servers.block_on(MockPop3::start(
        &tls,
        POP_USER,
        PASSWORD,
        vec![("uidl-1".into(), mail("p1@example.test", "Carol <carol@example.test>", POP_USER, "Kept on the server", "POP3 mail"))],
    ));

    let core = Core::open(root.join("data")).unwrap();
    let events = Arc::new(Mutex::new(Vec::<MailEvent>::new()));
    let _listening = {
        let events = events.clone();
        core.subscribe(move |event| events.lock().unwrap().push(event.clone()))
    };
    let seen = |pick: &dyn Fn(&MailEvent) -> bool| events.lock().unwrap().iter().filter(|e| pick(e)).count();

    // Nothing reaches a server or the credential store before the mail code is started.
    assert!(block_on(core.sync_account(None)).is_err());
    core.start_mail(MailOptions::default()).unwrap();
    core.start_mail(MailOptions::default()).unwrap();
    assert!(core.mail_started());

    let config = ServerConfig {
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
    };

    // Connection test, as the account dialog runs it.
    let refused = block_on(core.test_connection(config.clone(), USER, "wrong", Some(ProviderKind::CustomImap))).unwrap();
    assert!(!refused.ok, "{}", refused.message);
    let checked = block_on(core.test_connection(config.clone(), USER, PASSWORD, Some(ProviderKind::CustomImap))).unwrap();
    assert!(checked.ok, "{}", checked.message);
    // Certificates are checked: servers whose certificate comes from another authority are
    // refused before anything is sent to them.
    let stranger_tls = TestTls::untrusted();
    let stranger_imap = servers.block_on(MockImap::start(&stranger_tls, USER, PASSWORD, vec![ImapFolder::new("INBOX", "", 1)]));
    let stranger_smtp = servers.block_on(MockSmtp::start(&stranger_tls, USER, PASSWORD));
    let untrusted_imap = ServerConfig { imap_port: stranger_imap.addr.port(), ..config.clone() };
    let refused = block_on(core.test_connection(untrusted_imap, USER, PASSWORD, Some(ProviderKind::CustomImap))).unwrap();
    assert!(!refused.ok, "{}", refused.message);
    let untrusted_smtp = ServerConfig { smtp_port: stranger_smtp.addr.port(), ..config.clone() };
    let refused = block_on(core.test_connection(untrusted_smtp, USER, PASSWORD, Some(ProviderKind::CustomImap))).unwrap();
    assert!(!refused.ok, "{}", refused.message);
    assert!(stranger_imap.state.lock().unwrap().log.is_empty(), "nothing was sent to the untrusted IMAP server");
    assert_eq!(stranger_smtp.state.lock().unwrap().logins, 0, "no password was sent to the untrusted SMTP server");

    // Add the IMAP account; its first sync starts by itself.
    let account = block_on(core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: USER.into(),
        display_name: Some("Reader".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: config.clone(),
    }))
    .unwrap();
    let inbox = ThreadQuery::role("inbox").account(account.id.clone());
    let threads = wait_for("the inbox to sync", || {
        let threads = core.list_threads(&inbox).unwrap();
        (threads.len() == 2).then_some(threads)
    });
    let plan = threads.iter().find(|t| t.subject == "Quarterly plan").expect("first message synced").clone();
    let lunch = threads.iter().find(|t| t.subject == "Lunch on Friday").expect("second message synced").clone();
    assert!(plan.is_unread && lunch.is_unread);
    let folders = core.list_folders(Some(&account.id)).unwrap();
    for role in ["inbox", "sent", "drafts", "trash", "spam", "archive"] {
        assert!(folders.iter().any(|f| f.role == role), "{role} folder listed: {folders:?}");
    }
    let projects = folders.iter().find(|f| f.remote_name == "Projects").expect("user folder listed").clone();
    assert_eq!(projects.role, "label");
    wait_for("a sync status event", || {
        (seen(&|e| matches!(e, MailEvent::SyncStatus(s) if s.account_id == account.id)) > 0).then_some(())
    });
    assert!(core.sync_statuses().iter().any(|s| s.account_id == account.id));

    // A lost APPEND acknowledgement must not duplicate a recipient-less draft.
    let drafts = ThreadQuery::role("drafts").account(account.id.clone());
    let remote_drafts = || imap.state.lock().unwrap().folder("Drafts").unwrap().messages.clone();
    let mut note = ComposeRequest {
        account_id: account.id.clone(), subject: "Draft sync".into(),
        to: vec![], cc: vec![], bcc: vec![], attachments: vec![],
        text_body: "first".into(), html_body: "<p>first</p>".into(),
        draft_id: None, thread_id: None, references: None, in_reply_to: None,
    };
    imap.state.lock().unwrap().stamp_drafts = true;
    note.subject = "ce's".into();
    let local_id = core.autosave_draft(note.clone()).unwrap();
    note.draft_id = Some(local_id.clone());
    // Separate the two deadlines so an upload on the first timer is observable.
    std::thread::sleep(Duration::from_secs(2));
    note.subject = "Draft sync".into();
    let last_edit = Instant::now();
    assert_eq!(core.autosave_draft(note.clone()).unwrap(), local_id);
    block_on(core.sync_account(Some(&account.id))).unwrap();
    assert!(remote_drafts().is_empty(), "background sync during typing must not upload partial drafts");
    assert_eq!(core.draft_request(&local_id).unwrap().unwrap().subject, "Draft sync");
    imap.state.lock().unwrap().lose_next_append_reply = true;
    wait_for("idle autosave to reach IMAP", || (remote_drafts().len() == 1).then_some(()));
    let idle = Duration::from_secs(15);
    let first_append = imap.state.lock().unwrap().draft_appends[0];
    assert!(first_append >= last_edit + idle, "editing must restart the full idle period");
    block_on(core.sync_account(Some(&account.id))).unwrap();
    let first_copy = remote_drafts();
    assert_eq!(first_copy.len(), 1);
    assert!(first_copy[0].flags.contains(r"\Draft"));
    let first = MessageParser::default().parse(&first_copy[0].raw).unwrap();
    assert!(first.to().is_none());
    assert_eq!(first.subject(), Some("Draft sync"));
    assert_eq!(first.body_text(0).unwrap().trim_end_matches(['\r', '\n']), "first");
    assert_eq!(first.body_html(0).unwrap().trim_end_matches(['\r', '\n']), "<p>first</p>");

    // Hold the second automatic upload after IMAP has stored it, before the client
    // can acknowledge it locally. A new edit must survive that acknowledgement.
    let (resume, hold) = tokio::sync::oneshot::channel();
    imap.state.lock().unwrap().hold_draft_reply = Some(hold);
    let staged = core.stage_attachment(&draft_revision::bytes(2)).unwrap();
    let second = ComposeRequest {
        to: vec!["to-2@example.test".into()],
        cc: vec!["cc-2@example.test".into()],
        bcc: vec!["bcc-2@example.test".into()],
        subject: "Draft lifecycle 2".into(),
        text_body: "Revision 2. 草稿 ✉ & <ok>".into(),
        html_body: "<p>Revision 2. 草稿 ✉ &amp; &lt;ok&gt;</p>".into(),
        attachments: vec![ComposeAttachment {
            filename: "revision-2.bin".into(), mime_type: "application/octet-stream".into(),
            staged_id: Some(staged.staged_id), size: Some(staged.size), data_base64: String::new(),
        }],
        ..note.clone()
    };
    let second_edit = Instant::now();
    assert_eq!(core.autosave_draft(second).unwrap(), local_id);
    wait_for("second autosave awaiting its IMAP reply", || {
        imap.state.lock().unwrap().hold_draft_reply.is_none().then_some(())
    });
    // Clear all recipients, the subject and the attachment while the reply is outstanding.
    note.subject.clear();
    note.text_body = "third".into();
    note.html_body = "<p>third</p>".into();
    let third_edit = Instant::now();
    assert_eq!(core.autosave_draft(note.clone()).unwrap(), local_id);
    let check_local = || {
        let saved = core.draft_request(&local_id).unwrap().unwrap();
        assert_eq!(serde_json::to_value(saved).unwrap(), serde_json::to_value(&note).unwrap());
    };
    check_local();
    resume.send(()).expect("second upload still awaiting its reply");

    let only_replacement = |old_uid| {
        let copies = remote_drafts();
        let [copy] = copies.as_slice() else { return None };
        (copy.uid != old_uid).then(|| copy.clone())
    };
    let second_copy = wait_for("second autosave to replace the first", || only_replacement(first_copy[0].uid));
    draft_revision::check(&second_copy.raw, USER, 2, false).unwrap();
    check_local();
    let third_copy = wait_for("third autosave to replace the second", || only_replacement(second_copy.uid));
    let third = MessageParser::default().parse(&third_copy.raw).unwrap();
    assert!(third.subject().unwrap_or_default().is_empty());
    assert!(third.to().is_none() && third.cc().is_none() && third.bcc().is_none());
    assert_eq!(third.attachment_count(), 0);
    assert_eq!(third.body_text(0).unwrap().trim_end_matches(['\r', '\n']), "third");
    assert_eq!(third.body_html(0).unwrap().trim_end_matches(['\r', '\n']), "<p>third</p>");
    let appends = imap.state.lock().unwrap().draft_appends.clone();
    assert_eq!(appends.len(), 3, "one APPEND per idle period, including the lost reply");
    assert!(appends[1] >= second_edit + idle, "second upload bypassed the idle period");
    assert!(appends[2] >= third_edit + idle, "late reply bypassed the idle period");
    assert_eq!(core.list_threads(&drafts).unwrap().len(), 1);
    check_local();

    note.subject = "Draft sync".into();
    note.text_body = "new text".into();
    note.html_body = "<p>new text</p>".into();
    core.autosave_draft(note.clone()).unwrap();
    core.save_draft(note).unwrap();
    block_on(core.sync_account(Some(&account.id))).unwrap();
    let latest = remote_drafts();
    assert_eq!(latest.len(), 1);
    assert_ne!(third_copy.uid, latest[0].uid);
    assert!(MessageParser::default().parse(&latest[0].raw).unwrap().body_text(0).unwrap().contains("new text"));
    assert_eq!(core.list_threads(&drafts).unwrap().len(), 1);
    assert!(core.draft_request(&local_id).unwrap().is_some());
    // An IMAP draft from another editor references a PNG by Content-ID.
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    let web_draft = format!(
        "From: {USER}\r\nTo: alice@example.test\r\nSubject: From web\r\nDate: {}\r\n\
         Message-ID: <web@example.test>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=web\r\n\r\n\
         --web\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>remote<img src=\"cid:logo@example.test\"></p>\r\n\
         --web\r\nContent-Type: image/png\r\nContent-ID: <logo@example.test>\r\nContent-Disposition: inline; filename=logo.png\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{PNG}\r\n--web--\r\n", chrono::Utc::now().to_rfc2822(),
    );
    {
        let mut state = imap.state.lock().unwrap();
        let folder = state.folder_mut("Drafts").unwrap();
        folder.messages.clear();
        folder.add(web_draft.into_bytes(), &[r"\Draft"]);
    }
    block_on(core.sync_account(Some(&account.id))).unwrap();
    assert!(core.draft_request(&local_id).unwrap().is_none());
    let web = core.list_threads(&drafts).unwrap();
    assert_eq!(web.len(), 1);
    assert_eq!(web[0].subject,"From web");
    let detail = core.get_thread_detail(&web[0].id, false).unwrap().unwrap();
    let received = &detail.messages[0];
    let body = block_on(core.load_message_body(&received.id, received.body_version.unwrap())).unwrap().unwrap();
    assert!(body.html_body.contains("cid:logo@example.test"));
    let [image] = received.attachments.as_slice() else { panic!("expected one inline image") };
    assert!(image.is_inline);
    assert_eq!(image.content_id.as_deref(), Some("logo@example.test"));
    assert_eq!(body.inline_previews[&image.id], format!("data:image/png;base64,{PNG}"));
    let mut edited = block_on(core.edit_draft_with_attachments(&received.id, false)).unwrap().unwrap();
    assert_eq!(edited.attachments.len(), 1);
    assert_eq!(edited.attachments[0].filename, "logo.png");
    assert!(edited.html_body.contains("cid:logo@example.test"));
    edited.attachments.clear();
    edited.html_body = "<p>remote</p>".into();
    edited.text_body = "remote".into();
    edited.subject = "Edited here".into();
    core.save_draft(edited).unwrap();
    block_on(core.sync_account(Some(&account.id))).unwrap();
    assert_eq!(remote_drafts().len(), 1);
    assert_eq!(core.list_threads(&drafts).unwrap().len(), 1);
    let updated = remote_drafts();
    let updated = MessageParser::default().parse(&updated[0].raw).unwrap();
    assert_eq!(updated.subject(), Some("Edited here"));
    assert_eq!(updated.attachment_count(), 0);
    assert_eq!(updated.body_html(0).unwrap().trim_end_matches(['\r', '\n']), "<p>remote</p>");
    let draft_thread = core.list_threads(&drafts).unwrap().remove(0);
    let discarded = core.discard_drafts(&[draft_thread.id], None).unwrap();
    assert_eq!(discarded.trashed_threads.len(), 1);
    wait_for("discard to leave IMAP Drafts", || remote_drafts().is_empty().then_some(()));
    block_on(core.sync_account(Some(&account.id))).unwrap();
    let trash = ThreadQuery::role("trash").account(account.id.clone());
    let discarded = core.list_threads(&trash).unwrap().into_iter().find(|t| t.subject == "Edited here").unwrap();
    core.mutate_threads(&[discarded.id], ThreadChange::Restore, false).unwrap();
    wait_for("restore to return to IMAP Drafts", || (remote_drafts().len() == 1).then_some(()));
    block_on(core.sync_account(Some(&account.id))).unwrap();
    assert_eq!(core.list_threads(&drafts).unwrap().len(), 1);
    imap.state.lock().unwrap().folder_mut("Drafts").unwrap().messages.clear();
    block_on(core.sync_account(Some(&account.id))).unwrap();
    assert!(core.list_threads(&drafts).unwrap().is_empty());
    assert!(smtp.state.lock().unwrap().messages.is_empty());

    // Send a reply through the outbox: To, Cc, Bcc, an attachment, reply headers. The
    // server's confirmation of the Sent copy (APPEND) is lost the first time.
    let attachment: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
    let staged = core.stage_attachment(&attachment).unwrap();
    let mut reply = ComposeRequest {
        account_id: account.id.clone(),
        to: vec!["alice@example.test".into()],
        cc: vec!["carol@example.test".into()],
        bcc: vec!["hidden@example.test".into()],
        subject: "Re: Quarterly plan".into(),
        html_body: "<p>Looks good.</p>".into(),
        text_body: "Looks good.".into(),
        in_reply_to: Some("<m1@example.test>".into()),
        references: Some("<m1@example.test>".into()),
        thread_id: Some(plan.id.clone()),
        draft_id: None,
        attachments: vec![ComposeAttachment {
            filename: "figures.bin".into(),
            mime_type: "application/octet-stream".into(),
            data_base64: String::new(),
            staged_id: Some(staged.staged_id.clone()),
            size: Some(staged.size),
        }],
    };
    reply.draft_id = Some(core.save_draft(reply.clone()).unwrap());
    block_on(core.sync_account(Some(&account.id))).unwrap();
    let copies = remote_drafts();
    assert_eq!(copies.len(), 1);
    let draft = MessageParser::default().parse(&copies[0].raw).unwrap();
    assert_eq!(header(&draft, "In-Reply-To").as_deref(), Some("<m1@example.test>"));
    assert_eq!(header(&draft, "References").as_deref(), Some("<m1@example.test>"));
    assert!(draft.bcc().is_some());
    assert_eq!(draft.attachment(0).unwrap().contents(), attachment.as_slice());
    let draft_appends = imap.state.lock().unwrap().count("APPEND");
    imap.state.lock().unwrap().lose_next_append_reply = true;
    let queued = core.queue_delivery(reply, 0).unwrap();
    assert!(!queued.delivery_id.is_empty());
    wait_for("the reply to be sent", || {
        (seen(&|e| matches!(e, MailEvent::Delivery(r) if r.outcome == SendOutcome::Sent)) == 1).then_some(())
    });
    let sent = {
        let state = smtp.state.lock().unwrap();
        assert_eq!(state.messages.len(), 1, "exactly one message reached the SMTP server");
        state.messages[0].clone()
    };
    assert!(sent.confirmed);
    assert_eq!(sent.mail_from, USER);
    let mut recipients = sent.rcpt_to.clone();
    recipients.sort();
    assert_eq!(recipients, ["alice@example.test", "carol@example.test", "hidden@example.test"]);
    let parsed = MessageParser::default().parse(&sent.data).unwrap();
    assert_eq!(parsed.subject(), Some("Re: Quarterly plan"));
    assert!(header(&parsed, "From").unwrap().contains(USER));
    assert!(header(&parsed, "To").unwrap().contains("alice@example.test"));
    assert!(header(&parsed, "Cc").unwrap().contains("carol@example.test"));
    assert!(header(&parsed, "Bcc").is_none(), "Bcc only in the envelope");
    assert!(!String::from_utf8_lossy(&sent.data).contains("hidden@example.test"));
    assert_eq!(header(&parsed, "In-Reply-To").as_deref(), Some("<m1@example.test>"));
    assert_eq!(header(&parsed, "References").as_deref(), Some("<m1@example.test>"));
    let message_id = header(&parsed, "Message-ID").unwrap();
    assert!(message_id.ends_with("@waftmail.local>"), "{message_id}");
    let attached = parsed.attachments().next().expect("attachment sent");
    assert_eq!(attached.attachment_name(), Some("figures.bin"));
    assert_eq!(attached.contents(), attachment.as_slice(), "attachment bytes intact");
    assert_eq!(parsed.body_text(0).as_deref().map(str::trim), Some("Looks good."));

    // The Sent copy reached the server once, although its first confirmation was lost: the
    // retry finds it by Message-ID instead of storing it again.
    wait_for("the Sent copy to be stored", || (imap.state.lock().unwrap().count("APPEND") == draft_appends + 1).then_some(()));
    block_on(core.sync_account(Some(&account.id))).unwrap();
    assert!(remote_drafts().is_empty(), "sent drafts must leave the server Drafts folder");
    {
        let state = imap.state.lock().unwrap();
        assert!(!state.lose_next_append_reply, "the first confirmation was lost");
        assert_eq!(state.count("APPEND"), draft_appends + 1, "the Sent copy was not stored twice");
        assert!(state.count("UID SEARCH HEADER Message-ID") >= 2, "checked before the APPEND and again on the retry");
        let copies: Vec<_> =
            state.folder("Sent").unwrap().messages.iter().filter(|m| String::from_utf8_lossy(&m.raw).contains(&message_id)).collect();
        assert_eq!(copies.len(), 1);
        let copy = MessageParser::default().parse(&copies[0].raw).unwrap();
        assert!(header(&copy, "Bcc").unwrap().contains("hidden@example.test"), "the sender's copy keeps Bcc");
        assert!(state.log.iter().any(|c| c.starts_with("UID SEARCH HEADER Message-ID")), "{:?}", state.log);
        // Replying marked the original answered on the server.
        let original = state.folder("INBOX").unwrap().messages.iter().find(|m| String::from_utf8_lossy(&m.raw).contains("m1@example.test")).unwrap();
        assert!(original.flags.contains(r"\Answered"), "{:?}", original.flags);
    }
    assert!(core.list_threads(&ThreadQuery::role("sent").account(account.id.clone())).unwrap().iter().any(|t| t.subject == "Re: Quarterly plan"));

    // A send whose outcome is unknown: the server takes the message, the connection drops
    // before its reply. It is never sent again by itself, and cannot be queued, saved or
    // edited again until the user confirms they checked.
    smtp.state.lock().unwrap().lose_next_reply = true;
    let unsure = ComposeRequest {
        account_id: account.id.clone(),
        to: vec!["dave@example.test".into()],
        cc: vec![],
        bcc: vec![],
        subject: "Contract".into(),
        html_body: "<p>Signed copy attached later.</p>".into(),
        text_body: "Signed copy attached later.".into(),
        in_reply_to: None,
        references: None,
        thread_id: None,
        draft_id: None,
        attachments: vec![],
    };
    let uploaded = core.save_draft(unsure.clone()).unwrap();
    block_on(core.sync_account(Some(&account.id))).unwrap();
    assert_eq!(remote_drafts().len(), 1);
    let unsure_queued = core.queue_delivery(ComposeRequest {
        draft_id: Some(uploaded.clone()), ..unsure.clone()
    }, 0).unwrap();
    wait_for("the unknown outcome", || {
        (seen(&|e| matches!(e, MailEvent::Delivery(r) if r.outcome == SendOutcome::Uncertain)) == 1).then_some(())
    });
    let again = ComposeRequest { draft_id: Some(unsure_queued.delivery_id.clone()), ..unsure.clone() };
    assert!(core.queue_delivery(again.clone(), 0).is_err(), "queueing it again is refused");
    assert!(block_on(core.send_message(again.clone())).is_err(), "immediate resend requires confirmation too");
    assert!(core.save_draft(again).is_err(), "saving over it is refused");
    block_on(core.sync_account(Some(&account.id))).unwrap();
    let locked = core.list_threads(&drafts).unwrap();
    assert_eq!(locked.len(), 1);
    let detail = core.get_thread_detail(&locked[0].id, false).unwrap().unwrap();
    assert_eq!(detail.messages.len(), 1, "a pull must not create a second editable draft");
    assert_eq!(detail.messages[0].id, uploaded);
    assert!(core.edit_local_draft(&unsure_queued.delivery_id, false).is_err(), "editing needs confirmation");
    std::thread::sleep(Duration::from_secs(4));
    {
        let state = smtp.state.lock().unwrap();
        let contract: Vec<_> = state.messages.iter().filter(|m| String::from_utf8_lossy(&m.data).contains("Subject: Contract")).collect();
        assert!(!state.lose_next_reply);
        assert_eq!(contract.len(), 1, "an unknown outcome is never retried by itself");
        assert!(!contract[0].confirmed);
    }
    assert_eq!(
        imap.state.lock().unwrap().folder("Sent").unwrap().messages.len(),
        1,
        "no server copy of a send that may not have gone out"
    );
    // After the user checked Sent and confirms it did not go out, it is a draft again and
    // can be sent: exactly once more.
    let draft = core.edit_local_draft(&unsure_queued.delivery_id, true).unwrap().expect("back as a draft");
    core.queue_delivery(draft, 0).unwrap();
    wait_for("the confirmed resend", || {
        (seen(&|e| matches!(e, MailEvent::Delivery(r) if r.outcome == SendOutcome::Sent)) == 2).then_some(())
    });
    let contract = smtp.state.lock().unwrap().messages.iter().filter(|m| String::from_utf8_lossy(&m.data).contains("Subject: Contract")).count();
    assert_eq!(contract, 2);

    // Open a server-only draft and send immediately, without an intervening save.
    wait_for("confirmed resend cleans the original draft", || remote_drafts().is_empty().then_some(()));
    imap.state.lock().unwrap().folder_mut("Drafts").unwrap().add(
        mail("web-send@example.test", USER, "erin@example.test", "Quick note", "draft"), &[r"\Draft"],
    );
    block_on(core.sync_account(Some(&account.id))).unwrap();
    let thread = core.list_threads(&drafts).unwrap().remove(0);
    let detail = core.get_thread_detail(&thread.id, false).unwrap().unwrap();
    let immediate = block_on(core.edit_draft_with_attachments(&detail.messages[0].id, false)).unwrap().unwrap();
    let before = smtp.state.lock().unwrap().messages.len();
    let now = block_on(core.send_message(immediate)).unwrap();
    assert_eq!(now.outcome, SendOutcome::Sent, "{}", now.detail);
    assert_eq!(smtp.state.lock().unwrap().messages.len(), before + 1);
    block_on(core.sync_account(Some(&account.id))).unwrap();
    assert!(remote_drafts().is_empty());
    assert!(core.list_threads(&drafts).unwrap().is_empty());

    // Read, star, archive and delete are pushed to the server.
    let flags_of = |subject: &str| {
        imap.state.lock().unwrap().folders.iter().flat_map(|f| f.messages.iter().map(move |m| (f.name.clone(), m.clone())))
            .find(|(_, m)| String::from_utf8_lossy(&m.raw).contains(&format!("Subject: {subject}")))
    };
    core.set_read(&[lunch.id.clone()], true).unwrap();
    wait_for("read to reach the server", || flags_of("Lunch on Friday").filter(|(_, m)| m.flags.contains(r"\Seen")));
    core.set_starred(&[lunch.id.clone()], true).unwrap();
    wait_for("star to reach the server", || flags_of("Lunch on Friday").filter(|(_, m)| m.flags.contains(r"\Flagged")));
    core.mutate_threads(&[lunch.id.clone()], ThreadChange::Archive, false).unwrap();
    wait_for("archive to reach the server", || flags_of("Lunch on Friday").filter(|(folder, _)| folder == "Archive"));
    core.mutate_threads(&[plan.id.clone()], ThreadChange::Trash, false).unwrap();
    wait_for("delete to reach the server", || flags_of("Quarterly plan").filter(|(folder, _)| folder == "Trash"));
    {
        let state = imap.state.lock().unwrap();
        assert!(state.log.iter().any(|c| c.starts_with(r"UID STORE") && c.contains(r"+FLAGS.SILENT (\Seen)")), "{:?}", state.log);
        assert!(state.log.iter().any(|c| c.starts_with(r"UID MOVE") && c.contains("Archive")), "{:?}", state.log);
        assert!(state.folder("INBOX").unwrap().messages.is_empty());
    }
    wait_for("the inbox to be empty locally", || core.list_threads(&inbox).unwrap().is_empty().then_some(()));

    // Only a message synced under its current Trash UID can be expunged.
    block_on(core.sync_account(Some(&account.id))).unwrap();
    let trash = ThreadQuery::role("trash").account(account.id.clone());
    let trash_plan = core.list_threads(&trash).unwrap().into_iter().find(|t| t.subject == "Quarterly plan").unwrap();
    let items = core.trash_items(&[trash_plan.id], None).unwrap();
    block_on(core.purge_trash(items)).unwrap();
    assert!(flags_of("Quarterly plan").is_none());
    assert!(flags_of("Lunch on Friday").is_some());
    assert!(imap.state.lock().unwrap().log.iter().any(|c| c.starts_with("UID EXPUNGE ")));
    assert!(!core.list_threads(&trash).unwrap().iter().any(|t| t.subject == "Quarterly plan"));

    block_on(core.create_folder(&account.id, "  项目 & 工作  ")).unwrap();
    assert!(block_on(core.create_folder(&account.id, "项目 & 工作")).is_err());
    assert!(block_on(core.create_folder(&account.id, "  ")).is_err());
    assert!(block_on(core.create_folder(&account.id, "Bad/Name")).is_err());
    block_on(core.sync_account(Some(&account.id))).unwrap();
    let folders = core.list_folders(Some(&account.id)).unwrap();
    let roots: Vec<_> = folders.iter().filter(|f| f.name == "项目 & 工作").collect();
    assert_eq!(roots.len(), 1);
    let create_child = |parent: &str, name: &str| block_on(core.create_folder_under(&account.id, Some(parent), name));
    let wrong_account = block_on(core.create_folder_under("other-account", Some(&roots[0].id), "Lost")).unwrap_err();
    assert_eq!(wrong_account.message(), "该标签已不存在，请刷新");
    create_child(&roots[0].id, " 报表 ").unwrap();
    assert!(create_child(&roots[0].id, "报表").is_err());
    assert!(create_child(&roots[0].id, "Bad/Name").is_err());
    let child = core.list_folders(Some(&account.id)).unwrap().into_iter().find(|f| f.name == "报表").unwrap();
    assert_eq!(child.path_segments.unwrap(), ["项目 & 工作", "报表"]);
    create_child(&child.id, "报表").unwrap();
    block_on(core.sync_account(Some(&account.id))).unwrap();
    assert!(core.list_folders(Some(&account.id)).unwrap().iter().any(|f| {
        f.path_segments.as_ref().is_some_and(|p| p == &["项目 & 工作", "报表", "报表"])
    }));

    // Rename and delete a folder on the server.
    block_on(core.rename_folder(&projects.id, "Clients")).unwrap();
    {
        let state = imap.state.lock().unwrap();
        assert!(state.folder("Clients").is_some() && state.folder("Projects").is_none());
    }
    let clients = wait_for("the renamed folder", || {
        core.list_folders(Some(&account.id)).unwrap().into_iter().find(|f| f.remote_name == "Clients")
    });
    assert_eq!(clients.name, "Clients");
    block_on(core.delete_folder(&clients.id)).unwrap();
    assert!(imap.state.lock().unwrap().folder("Clients").is_none());
    assert!(create_child(&clients.id, "Lost").is_err());
    assert!(imap.state.lock().unwrap().folder("Lost").is_none());
    wait_for("the folder to go", || {
        (!core.list_folders(Some(&account.id)).unwrap().iter().any(|f| f.remote_name == "Clients")).then_some(())
    });

    // New mail while the client waits in IDLE: synced at once and announced.
    wait_for("the IDLE watcher", || (imap.idling.load(std::sync::atomic::Ordering::SeqCst) > 0).then_some(()));
    let announced = seen(&|e| matches!(e, MailEvent::NewMail(_)));
    imap.deliver_to_inbox(mail("m3@example.test", "Frank <frank@example.test>", USER, "Arrived just now", "Hello"));
    wait_for("IDLE mail to sync", || core.list_threads(&inbox).unwrap().iter().any(|t| t.subject == "Arrived just now").then_some(()));
    wait_for("the new-mail event", || (seen(&|e| matches!(e, MailEvent::NewMail(n) if n.count >= 1)) > announced).then_some(()));
    // It opens the letter that came, and says nothing about it until 显示新邮件详情 is on.
    let last_news = || {
        events.lock().unwrap().iter().rev().find_map(|e| if let MailEvent::NewMail(n) = e { Some(n.clone()) } else { None }).unwrap()
    };
    let thread_of = |subject: &str| core.list_threads(&inbox).unwrap().into_iter().find(|t| t.subject == subject).map(|t| t.id);
    assert_eq!((last_news().details, last_news().thread), (None, thread_of("Arrived just now")));
    // Not while a window is in use.
    core.set_window_in_use(true);
    let announced = seen(&|e| matches!(e, MailEvent::NewMail(_)));
    imap.deliver_to_inbox(mail("m4@example.test", "Grace <grace@example.test>", USER, "Seen in the window", "Hi"));
    wait_for("the second IDLE mail", || core.list_threads(&inbox).unwrap().iter().any(|t| t.subject == "Seen in the window").then_some(()));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(seen(&|e| matches!(e, MailEvent::NewMail(_))), announced);
    core.set_window_in_use(false);
    // With 显示新邮件详情: who wrote, about what, and the first words.
    core.update_settings(|s| s.show_notification_details = true).unwrap();
    imap.deliver_to_inbox(mail("m5@example.test", "Heidi <heidi@example.test>", USER, "Named in the notification", "See you at noon"));
    wait_for("the notification with details", || (seen(&|e| matches!(e, MailEvent::NewMail(_))) > announced).then_some(()));
    let details = waftmail_core::NewMailDetails { title: "Heidi".into(), body: "Named in the notification\nSee you at noon".into() };
    assert_eq!((last_news().details, last_news().thread), (Some(details), thread_of("Named in the notification")));
    core.update_settings(|s| s.show_notification_details = false).unwrap();

    // Make a folder on the server and move mail there.
    let travel = block_on(core.create_folder(&account.id, " Travel ")).unwrap();
    assert!(imap.state.lock().unwrap().folder("Travel").is_some());
    let made = core.list_folders(Some(&account.id)).unwrap().into_iter().find(|f| f.id == travel).unwrap();
    assert_eq!((made.name.as_str(), made.remote_name.as_str(), made.is_system), ("Travel", "Travel", false));
    let moved = thread_of("Arrived just now").unwrap();
    core.mutate_threads(&[moved], ThreadChange::Move { folder_id: travel.clone() }, false).unwrap();
    wait_for("the mail to reach the new folder", || flags_of("Arrived just now").filter(|(folder, _)| folder == "Travel"));
    assert_eq!(block_on(core.create_folder(&account.id, "Travel")).unwrap_err().message(), "已有同名的文件夹");

    // 撤销 as soon as the server has moved mail, and again once the app has read it there.
    let in_travel = ThreadQuery::folder(&made);
    // The conversation can keep its ID through a confirmed move. Verify the
    // fetched message against the server UID in the expected folder instead.
    let fetched = |query: &ThreadQuery, uid: u32| {
        let row = core.list_threads(query).unwrap().into_iter().find(|t| t.subject == "Seen in the window")?;
        let detail = core.get_thread_detail(&row.id, false).unwrap()?;
        let [message] = detail.messages.as_slice() else { return None };
        (message.remote_uid == Some(i64::from(uid)) && message.rfc_message_id == "<m4@example.test>").then_some(row.id)
    };
    for read_there in [false, true] {
        let id = thread_of("Seen in the window").unwrap();
        core.mutate_threads(&[id.clone()], ThreadChange::Move { folder_id: travel.clone() }, false).unwrap();
        let (_, moved) = wait_for("the move", || flags_of("Seen in the window").filter(|(folder, _)| folder == "Travel"));
        if read_there {
            wait_for("the app to read it there", || fetched(&in_travel, moved.uid));
        }
        core.mutate_threads(&[id.clone()], ThreadChange::Unarchive, false).unwrap();
        assert!(thread_of("Seen in the window").is_some(), "listed in the Inbox at once");
        let (_, back) = wait_for("the way back", || flags_of("Seen in the window").filter(|(folder, _)| folder == "INBOX"));
        wait_for("the app to read it in the Inbox", || fetched(&inbox, back.uid));
        assert!(!core.list_threads(&in_travel).unwrap().iter().any(|t| t.subject == "Seen in the window"));
    }

    // A POP3 account.
    let pop_config = ServerConfig {
        imap_host: String::new(),
        imap_port: 0,
        imap_tls: true,
        pop3: Some(Pop3Config { host: "127.0.0.1".into(), port: pop3.addr.port(), security: Pop3Security::Tls }),
        receive_only: false,
        smtp_host: "127.0.0.1".into(),
        smtp_port: pop_smtp.addr.port(),
        smtp_tls: "tls".into(),
        needs_imap_id: false,
        oauth_client_id: None,
        login_name: None,
    };
    let pop_account = block_on(core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: POP_USER.into(),
        display_name: None,
        password: PASSWORD.into(),
        color: None,
        server_config: pop_config,
    }))
    .unwrap();
    wait_for("the POP3 inbox", || {
        core.list_threads(&ThreadQuery::role("inbox").account(pop_account.id.clone())).unwrap().iter()
            .any(|t| t.subject == "Kept on the server").then_some(())
    });
    assert!(pop3.log.lock().unwrap().iter().any(|line| line.starts_with("RETR")));
    assert_eq!(pop3.messages.lock().unwrap().len(), 1, "POP3 mail stays on the server");

    // Data-changed events reached the listener throughout.
    assert!(seen(&|e| matches!(e, MailEvent::DataChanged(_))) > 0);

    // Every change made above has reached the server; nothing waits for review.
    wait_for("the change queue to drain", || (core.count_pending_ops(Some(&account.id)).unwrap() == 0).then_some(()));
    assert!(core.review_sync_ops().unwrap().is_empty());

    // Storage cleanup (Settings › 账号 › 本地存储): with a sync range set, the stored body of
    // older mail is removed once the server is checked to still have it; reading the mail
    // then downloads the body again.
    let archive = ThreadQuery::role("archive").account(account.id.clone());
    let old = wait_for("the old archived mail", || core.list_threads(&archive).unwrap().into_iter().find(|t| t.subject == "Old report"));
    core.update_settings(|s| s.sync_window_days = Some(30)).unwrap();
    let info = core.local_storage_info(&account.id).unwrap();
    assert!(info.can_clear && info.older_bodies >= 1, "{info:?}");
    let cleaned = block_on(core.clear_local_storage(&account.id, true)).unwrap();
    core.update_settings(|s| s.sync_window_days = None).unwrap();
    assert!(cleaned.bodies >= 1, "{cleaned:?}");
    assert!(imap.state.lock().unwrap().log.iter().any(|c| c.starts_with("UID SEARCH BEFORE")));
    let message = core.get_thread_detail(&old.id, false).unwrap().unwrap().messages.remove(0);
    let version = message.body_version.unwrap();
    assert!(core.get_message_body(&message.id, version).unwrap().is_none(), "the body is only on the server now");
    assert!(core.is_body_evicted(&message.id, version).unwrap());
    let body = block_on(core.load_message_body(&message.id, version)).unwrap().expect("downloaded again");
    assert!(body.text_body.contains("Figures from 2024"), "{body:?}");
    assert!(!core.is_body_evicted(&message.id, version).unwrap());
    assert!(core.get_message_body(&message.id, version).unwrap().is_some_and(|b| b.text_body.contains("Figures from 2024")));

    // A mailbox its servers know by a directory name, not by its address (an Exchange
    // `DOMAIN\user`): the name signs in to IMAP, POP3 and SMTP, and the address stays the
    // sender. Signing in with the address, as an account without the name does, is refused.
    let mut named_inbox = ImapFolder::new("INBOX", "", 31);
    named_inbox.add(mail("d1@example.test", "Alice <alice@example.test>", NAMED_EMAIL, "Directory sign-in", "Signed in by name."), &[]);
    let named_imap = servers.block_on(MockImap::start(&tls, NAMED_LOGIN, PASSWORD, vec![named_inbox, ImapFolder::new("Sent", r"\Sent", 32)]));
    let named_smtp = servers.block_on(MockSmtp::start(&tls, NAMED_LOGIN, PASSWORD));
    let named_pop3 = servers.block_on(MockPop3::start(&tls, NAMED_LOGIN, PASSWORD, Vec::new()));
    let by_address = ServerConfig { imap_port: named_imap.addr.port(), smtp_port: named_smtp.addr.port(), ..config.clone() };
    let refused = block_on(core.test_connection(by_address.clone(), NAMED_EMAIL, PASSWORD, Some(ProviderKind::CustomImap))).unwrap();
    assert!(!refused.ok, "{}", refused.message);
    let mut by_name = by_address.clone();
    by_name.set_login_name(&format!("  {NAMED_LOGIN} "), NAMED_EMAIL);
    assert_eq!(by_name.login_name.as_deref(), Some(NAMED_LOGIN));
    let checked = block_on(core.test_connection(by_name.clone(), NAMED_EMAIL, PASSWORD, Some(ProviderKind::CustomImap))).unwrap();
    assert!(checked.ok, "{}", checked.message);
    let pop_by_name = ServerConfig {
        pop3: Some(Pop3Config { host: "127.0.0.1".into(), port: named_pop3.addr.port(), security: Pop3Security::Tls }),
        ..by_name.clone()
    };
    let refused = block_on(core.test_connection(ServerConfig { login_name: None, ..pop_by_name.clone() }, NAMED_EMAIL, PASSWORD, Some(ProviderKind::CustomImap))).unwrap();
    assert!(!refused.ok, "{}", refused.message);
    let checked = block_on(core.test_connection(pop_by_name, NAMED_EMAIL, PASSWORD, Some(ProviderKind::CustomImap))).unwrap();
    assert!(checked.ok, "{}", checked.message);
    let named = block_on(core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: NAMED_EMAIL.into(),
        display_name: Some("Wen Li".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: by_name,
    }))
    .unwrap();
    assert_eq!(named.email, NAMED_EMAIL);
    let named_threads = ThreadQuery::role("inbox").account(named.id.clone());
    wait_for("the named mailbox to sync", || (core.list_threads(&named_threads).unwrap().len() == 1).then_some(()));
    let stored = core.list_accounts().unwrap().into_iter().find(|a| a.id == named.id).unwrap();
    assert_eq!(stored.server_config.login_name.as_deref(), Some(NAMED_LOGIN), "the name is kept with the account");
    let note = |subject: &str| ComposeRequest {
        account_id: named.id.clone(),
        to: vec!["alice@example.test".into()],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: subject.into(),
        html_body: "<p>Hello.</p>".into(),
        text_body: "Hello.".into(),
        in_reply_to: None,
        references: None,
        thread_id: None,
        draft_id: None,
        attachments: Vec::new(),
    };
    // 收发服务器: sending turned off asks no server and keeps the mail, the draft and the
    // sign-in name. Turned on again it is tried with the saved password first: a server that
    // can't be trusted, or an incomplete one, changes nothing.
    let servers_of = |id: &str| core.list_accounts().unwrap().into_iter().find(|a| a.id == id).unwrap().server_config;
    let smtp_logins = || named_smtp.state.lock().unwrap().logins;
    let own_server = OutgoingServer { host: "127.0.0.1".into(), port: named_smtp.addr.port(), tls: "tls".into() };
    let draft = core.save_draft(note("Kept draft")).unwrap();
    let before = smtp_logins();
    let off = block_on(core.update_account_outgoing(&named.id, None)).unwrap().server_config;
    assert!(off.receive_only && off.smtp_host.is_empty() && off.smtp_port == 0 && off.smtp_tls.is_empty(), "{off:?}");
    assert_eq!((off.imap_port, off.login_name.as_deref()), (named_imap.addr.port(), Some(NAMED_LOGIN)));
    assert_eq!(servers_of(&named.id), off);
    assert_eq!(smtp_logins(), before, "turning sending off signs in nowhere");
    assert_eq!(core.list_threads(&named_threads).unwrap().len(), 1, "the mail stays");
    assert!(core.edit_local_draft(&draft, false).unwrap().is_some(), "the draft stays");
    assert!(core.queue_delivery(note("Refused"), 0).unwrap_err().to_string().contains("仅收信"));
    for server in [
        OutgoingServer { port: stranger_smtp.addr.port(), ..own_server.clone() },
        OutgoingServer { host: " ".into(), ..own_server.clone() },
        OutgoingServer { port: 0, ..own_server.clone() },
        OutgoingServer { tls: "none".into(), ..own_server.clone() },
    ] {
        assert!(block_on(core.update_account_outgoing(&named.id, Some(server.clone()))).is_err(), "{server:?}");
        assert_eq!(servers_of(&named.id), off, "{server:?}");
    }
    assert_eq!(stranger_smtp.state.lock().unwrap().logins, 0, "no password was sent to the untrusted SMTP server");
    let on = block_on(core.update_account_outgoing(&named.id, Some(OutgoingServer { host: " 127.0.0.1 ".into(), ..own_server.clone() }))).unwrap();
    assert_eq!(on.server_config, stored.server_config, "sending is on as the account was added");
    assert_eq!(servers_of(&named.id), stored.server_config);
    assert_eq!(smtp_logins(), before + 1);
    // Not while a mail waits to go out; withdrawn, it can be turned off.
    let waiting = core.queue_delivery(note("Waiting"), 60).unwrap();
    let refused = block_on(core.update_account_outgoing(&named.id, None)).unwrap_err();
    assert!(refused.to_string().contains("等待发送"), "{refused}");
    assert_eq!(servers_of(&named.id), stored.server_config);
    assert!(core.undo_scheduled_delivery(&waiting.delivery_id).unwrap().is_some());
    assert!(block_on(core.update_account_outgoing(&named.id, None)).unwrap().server_config.receive_only);
    block_on(core.update_account_outgoing(&named.id, Some(own_server))).unwrap();
    core.queue_delivery(note("Sent by the address"), 0).unwrap();
    let sent = wait_for("the named mailbox's message to be sent", || named_smtp.state.lock().unwrap().messages.first().cloned());
    assert!(sent.confirmed);
    assert_eq!(sent.mail_from, NAMED_EMAIL, "the envelope sender is the address");
    let parsed = MessageParser::default().parse(&sent.data).unwrap();
    assert!(header(&parsed, "From").unwrap().contains(NAMED_EMAIL));
    assert!(!String::from_utf8_lossy(&sent.data).contains("CORP"), "the sign-in name is in no header");
    wait_for("the named mailbox's Sent copy", || named_imap.state.lock().unwrap().folder("Sent").is_some_and(|f| f.messages.len() == 1).then_some(()));
    // An account saved before the name existed reads as one without it, and is written back
    // as it was.
    let before: ServerConfig = serde_json::from_str(r#"{"imapHost":"imap.example.test","imapPort":993,"imapTls":true,"smtpHost":"smtp.example.test","smtpPort":465,"smtpTls":"tls","needsImapId":false,"oauthClientId":null}"#).unwrap();
    assert_eq!(before.login_name, None);
    assert_eq!(before.login("a@example.test"), "a@example.test");
    assert!(!serde_json::to_string(&before).unwrap().contains("loginName"));
    block_on(core.remove_account(&named.id)).unwrap();

    // 应用锁's 忘记密码 with both mailboxes still here: the lock is set, forgotten, and both
    // accounts go with their mail before the lock does. Nothing changes on the servers.
    let on_server = imap.state.lock().unwrap().folders.iter().map(|f| f.messages.len()).sum::<usize>();
    let lock = waftmail_core::app_lock::AppLockRecord::new("forgotten", Default::default()).unwrap();
    core.save_app_lock(&lock).unwrap();
    assert!(core.app_lock().unwrap().is_some_and(|stored| stored.verify("forgotten")));
    assert_eq!(core.list_accounts().unwrap().len(), 2);
    block_on(core.forget_app_lock()).unwrap();
    assert!(core.app_lock().unwrap().is_none(), "the lock is off once the mailboxes are gone");
    assert!(core.list_accounts().unwrap().is_empty());
    for id in [&account.id, &pop_account.id] {
        assert!(core.list_threads(&ThreadQuery::role("inbox").account(id.clone())).unwrap().is_empty());
    }
    // With no mailbox left it only turns the lock off.
    core.save_app_lock(&lock).unwrap();
    block_on(core.forget_app_lock()).unwrap();
    assert!(core.app_lock().unwrap().is_none());
    assert_eq!(imap.state.lock().unwrap().folders.iter().map(|f| f.messages.len()).sum::<usize>(), on_server);
    let _ = std::fs::remove_dir_all(&root);
}
