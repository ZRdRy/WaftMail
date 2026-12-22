//! The reader's file actions on a scratch data directory: messages stored as sync stores them
//! (`mime::incoming_message`), saves into a scratch Downloads folder, and a recorder in place
//! of the system's "open".

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::*;

/// A mail as the server sends it: an HTML body with an inline picture, then `extra` parts.
fn raw_mail(message_id: &str, subject: &str, extra: &str) -> Vec<u8> {
    format!(
        "From: Lumen Billing <billing@lumen.example>\r\nTo: Reader <reader@example.test>\r\nSubject: {subject}\r\n\
         Date: Thu, 10 Dec 2026 01:30:00 +0000\r\nMessage-ID: <{message_id}>\r\n\
         List-Unsubscribe: <https://news.lumen.example/unsubscribe?u=1>, <mailto:leave@lumen.example>\r\n\
         MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"mix\"\r\n\r\n\
         --mix\r\nContent-Type: multipart/alternative; boundary=\"alt\"\r\n\r\n\
         --alt\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nYour invoice is ready.\r\n\
         --alt\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Your <b>invoice</b> is ready. 发票已开具。</p>\r\n\
         --alt--\r\n{extra}--mix--\r\n"
    )
    .into_bytes()
}

fn part(name: &str, mime: &str, bytes: &[u8]) -> String {
    use base64::Engine;
    format!(
        "--mix\r\nContent-Type: {mime}; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

struct Fixture {
    core: Core,
    root: PathBuf,
    downloads: PathBuf,
    opened: Arc<Mutex<Vec<PathBuf>>>,
}

fn fixture() -> Fixture {
    let root = crate::perf_tests::scratch();
    let core = Core::open(root.join("data")).unwrap();
    crate::perf_tests::add_account(core.database(), "acct");
    let downloads = root.join("downloads");
    core.set_downloads_dir(Some(downloads.clone()));
    let opened = Arc::new(Mutex::new(Vec::new()));
    let sink = opened.clone();
    core.set_file_opener(Some(Arc::new(move |path: &Path| {
        sink.lock().unwrap().push(path.to_path_buf());
        Ok(())
    })));
    Fixture { core, root, downloads, opened }
}

/// Stores `raw` as the IMAP sync stores a fetched message, and returns its id.
fn store(core: &Core, uid: i64, raw: &[u8]) -> String {
    let parsed = mail_parser::MessageParser::default().parse(raw).unwrap();
    let id = format!("acct:inbox:imap:10:{uid}");
    let mut input = crate::mail::mime::incoming_message(
        &parsed,
        id.clone(),
        "acct",
        "acct:inbox",
        &core.data_dir().join("attachments"),
        16 * 1024 * 1024,
        None,
    )
    .unwrap();
    input.remote_uid = Some(uid);
    input.uid_validity = Some(10);
    input.in_inbox = true;
    core.database().upsert_message(input).unwrap();
    id
}

fn attachment_id(core: &Core, message_id: &str, filename: &str) -> String {
    let thread = core.database().get_message_for_security(message_id).unwrap().unwrap();
    thread.attachments.iter().find(|a| a.filename == filename).unwrap().id.clone()
}

#[test]
fn the_export_is_the_preview_written_to_downloads() {
    let f = fixture();
    let id = store(&f.core, 1, &raw_mail("export@lumen.example", "Invoice: December / 2026", ""));
    let source = f.core.message_raw_source(&id).unwrap();
    assert!(source.starts_with("From: \"Lumen Billing\" <billing@lumen.example>\r\n"), "{source}");
    assert!(source.contains("Subject: Invoice: December / 2026\r\n"));
    assert!(source.contains("Message-ID: <export@lumen.example>\r\n"));
    assert!(source.contains("List-Unsubscribe: <https://news.lumen.example/unsubscribe?u=1>"));
    assert!(source.contains("Content-Type: multipart/alternative"));
    assert!(source.contains("发票已开具"));

    let said = f.core.export_message_eml(&id).unwrap();
    // `/` and `:` can't be in a file name; the desktop puts `_` in their place.
    let first = f.downloads.join("Invoice_ December _ 2026.eml");
    assert_eq!(said, format!("已下载邮件到下载文件夹：{}", first.display()));
    assert_eq!(std::fs::read(&first).unwrap(), source.as_bytes(), "the file is the preview, byte for byte");
    // Again: a new name, the first file left alone.
    let said = f.core.export_message_eml(&id).unwrap();
    let entries: Vec<_> = std::fs::read_dir(&f.downloads).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(entries.len(), 2, "{entries:?}");
    let second = entries.iter().find(|p| **p != first).unwrap();
    assert_eq!(said, format!("已下载邮件到下载文件夹：{}", second.display()));
    assert_eq!(std::fs::read(second).unwrap(), source.as_bytes());

    assert_eq!(f.core.message_raw_source("acct:inbox:imap:10:404").unwrap_err().message(), "未找到该邮件记录");
    assert!(f.opened.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&f.root);
}

#[test]
fn the_sample_mailbox_exports_as_a_stored_message_does() {
    let f = fixture();
    let id = store(&f.core, 2, &raw_mail("same@lumen.example", "Same text", ""));
    let stored = f.core.database().get_message_for_security(&id).unwrap().unwrap();
    assert_eq!(message_eml(&stored), f.core.message_raw_source(&id).unwrap());
    let _ = std::fs::remove_dir_all(&f.root);
}

#[test]
fn risky_attachments_ask_first_and_open_only_when_confirmed() {
    let f = fixture();
    let extra = [
        part("setup.exe", "application/octet-stream", b"MZ\x90\x00 not really a program"),
        part("notes.txt", "text/plain", b"#!/bin/sh\necho hi\n"),
        part("agenda.txt", "text/plain", b"10:00 kickoff\n"),
    ]
    .concat();
    let id = store(&f.core, 3, &raw_mail("risky@lumen.example", "Files", &extra));
    let run = |attachment: &str, confirmed: bool| {
        let open = f.core.open_attachment(&attachment_id(&f.core, &id, attachment), confirmed);
        tauri::async_runtime::block_on(open)
    };

    // By name: asked before anything is read or opened.
    assert_eq!(run("setup.exe", false).unwrap().as_deref(), Some("这个文件可能运行程序、安装软件或更改系统设置。"));
    // By content: a text file that starts like a script.
    assert_eq!(run("notes.txt", false).unwrap().as_deref(), Some("文件内容带有可执行程序或脚本的标记，请核对文件来源。"));
    assert!(f.opened.lock().unwrap().is_empty(), "nothing opened before it was confirmed");

    // Confirmed, and a harmless file: handed to the system, from the attachment cache.
    assert_eq!(run("setup.exe", true).unwrap(), None);
    assert_eq!(run("agenda.txt", false).unwrap(), None);
    let opened = f.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[0].file_name().unwrap(), "setup.exe");
    assert_eq!(std::fs::read(&opened[0]).unwrap(), b"MZ\x90\x00 not really a program");
    assert_eq!(std::fs::read(&opened[1]).unwrap(), b"10:00 kickoff\n");
    let attachments = f.core.data_dir().join("attachments").canonicalize().unwrap();
    assert!(opened.iter().all(|p| p.canonicalize().unwrap().starts_with(&attachments)), "{opened:?}");

    // The check is the desktop's own, also for mail that isn't stored.
    assert_eq!(attachment_open_warning("setup.exe", "application/octet-stream"), Some("这个文件可能运行程序、安装软件或更改系统设置。"));
    assert_eq!(attachment_open_warning("photo.png", "image/png"), None);
    let _ = std::fs::remove_dir_all(&f.root);
}

#[test]
fn attachments_are_saved_to_downloads_under_a_free_name() {
    let f = fixture();
    let extra = part("budget.csv", "text/csv", b"quarter,amount\nQ1,1200\n");
    let id = store(&f.core, 4, &raw_mail("save@lumen.example", "Budget", &extra));
    let attachment = attachment_id(&f.core, &id, "budget.csv");
    std::fs::create_dir_all(&f.downloads).unwrap();
    std::fs::write(f.downloads.join("budget.csv"), b"someone else's file").unwrap();

    let saved = tauri::async_runtime::block_on(f.core.save_attachment_to_downloads(&attachment)).unwrap();
    assert_ne!(saved.name, "budget.csv", "an existing file is never replaced");
    assert!(saved.name.starts_with("budget") && saved.name.ends_with(".csv"), "{}", saved.name);
    assert_eq!(PathBuf::from(&saved.path), f.downloads.join(&saved.name));
    assert_eq!(std::fs::read(&saved.path).unwrap(), b"quarter,amount\nQ1,1200\n");
    assert_eq!(std::fs::read(f.downloads.join("budget.csv")).unwrap(), b"someone else's file");
    assert!(f.opened.lock().unwrap().is_empty());

    let missing = tauri::async_runtime::block_on(f.core.save_attachment_to_downloads("acct:nothing:att:0"));
    let Err(e) = missing else { panic!("a missing attachment was saved") };
    assert_eq!(e.message(), "未找到该附件记录");
    let _ = std::fs::remove_dir_all(&f.root);
}

#[test]
fn a_list_message_is_left_through_its_page_without_a_one_click_header() {
    let f = fixture();
    let id = store(&f.core, 5, &raw_mail("list@lumen.example", "Weekly digest", ""));
    let outcome = tauri::async_runtime::block_on(f.core.unsubscribe_message(&id)).unwrap();
    assert_eq!(
        outcome,
        UnsubscribeOutcome::OpenPage { url: "https://news.lumen.example/unsubscribe?u=1".into(), one_click_failed: false }
    );
    let _ = std::fs::remove_dir_all(&f.root);
}

/// #123: what the reader asks about before it leaves a list, by the letter's own headers.
#[test]
fn the_reader_knows_how_a_list_would_be_left() {
    let f = fixture();
    let raw = |message_id: &str, header: &str| {
        let list = "List-Unsubscribe: <https://news.lumen.example/unsubscribe?u=1>, <mailto:leave@lumen.example>\r\n";
        let mail = String::from_utf8(raw_mail(message_id, "Weekly digest", "")).unwrap();
        assert!(mail.contains(list));
        mail.replace(list, header).into_bytes()
    };
    // One-click needs a public suffix, which `.example` is not.
    let page = "List-Unsubscribe: <https://lists.example.com/unsubscribe?u=1>\r\n";
    let one_click = format!("{page}List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n");
    let way = |uid: i64, header: &str| {
        let id = store(&f.core, uid, &raw(&format!("way-{uid}@lumen.example"), header));
        let mut message = f.core.database().get_message_for_security(&id).unwrap().unwrap();
        let ordinary = unsubscribe_way(&message);
        message.is_spam = true;
        (ordinary, unsubscribe_way(&message))
    };
    // Junk mail never gets the one-click request; its page is still there to be looked at.
    assert_eq!(way(11, &one_click), (Some(UnsubscribeWay::OneClick), Some(UnsubscribeWay::Page)));
    assert_eq!(way(12, page), (Some(UnsubscribeWay::Page), Some(UnsubscribeWay::Page)));
    assert_eq!(way(13, "List-Unsubscribe: <mailto:leave@lumen.example>\r\n").0, Some(UnsubscribeWay::Mail));
    assert_eq!(way(14, "").0, None);
    let _ = std::fs::remove_dir_all(&f.root);
}
