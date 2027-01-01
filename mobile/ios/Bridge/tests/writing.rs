//! Writing and sending in the fictional mailbox, through the C interface.

mod support;

use std::path::PathBuf;

use serde_json::{json, Value};
use support::{call, event, forget_events, letter, mailbox, refused, subjects, text, thread};

/// A conversation, which a draft or a sent message joins under this subject.
const REVIEW: &str = "周五评审的材料";

/// An answer to the letter about the review, with a file.
fn answer_to_the_review() -> Value {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("批注.txt");
    std::fs::write(&file, "第三页改过了").unwrap();
    let staged = call("stage_attachment", json!({ "path": file }));
    let (message, _) = letter(&thread("inbox", REVIEW));
    json!({
        "accountId": message["accountId"],
        "to": [message["from"]["email"]],
        "subject": "Re: 周五评审的材料",
        "htmlBody": "<p>陈禾：</p><p>看过了，没有问题。</p>",
        "textBody": "陈禾：\n\n看过了，没有问题。",
        "inReplyTo": message["rfcMessageId"],
        "threadId": message["threadId"],
        "attachments": [{
            "filename": "批注.txt", "mimeType": "text/plain", "stagedId": staged["stagedId"], "size": staged["size"],
        }],
    })
}

fn drafts_about_the_review() -> usize {
    subjects("drafts").iter().filter(|subject| *subject == REVIEW).count()
}

#[test]
fn a_draft_is_kept_changed_and_thrown_away() {
    let _turn = mailbox();
    let mut draft = answer_to_the_review();
    let id = call("save_draft", json!({ "req": draft }));
    assert_eq!(thread("drafts", REVIEW)["snippet"], "陈禾： 看过了，没有问题。");
    let opened = call("edit_draft_with_attachments", json!({ "id": id }));
    assert_eq!((&opened["draftId"], &opened["textBody"]), (&id, &draft["textBody"]));
    assert_eq!(opened["attachments"][0]["stagedId"], draft["attachments"][0]["stagedId"]);

    draft["draftId"] = id.clone();
    draft["textBody"] = json!("改到一半");
    assert_eq!(call("save_draft", json!({ "req": draft, "typing": true })), id);
    assert_eq!(thread("drafts", REVIEW)["snippet"], "改到一半");
    draft["textBody"] = json!("改过了");
    assert_eq!(call("save_draft", json!({ "req": draft })), id);
    assert_eq!((drafts_about_the_review(), &thread("drafts", REVIEW)["snippet"]), (1, &json!("改过了")));

    let discard = || call("discard_drafts", json!({ "threadIds": [], "messageId": id }));
    let gone = discard();
    assert_eq!((drafts_about_the_review(), &gone["requests"][0]["textBody"]), (0, &json!("改过了")), "{gone}");
    assert_eq!((&gone["trashedMessages"], &gone["trashedThreads"]), (&json!([]), &json!([])));
    call("save_draft", json!({ "req": gone["requests"][0] }));
    assert_eq!(drafts_about_the_review(), 1);
    discard();
}

#[test]
fn a_letter_goes_out_when_the_time_to_undo_is_over() {
    let _turn = mailbox();
    assert_eq!(refused("queue_delivery", json!({ "req": { "accountId": "work" }, "delaySeconds": 10 })), "请至少填写一位收件人");
    assert_eq!(thread("inbox", REVIEW)["needsReply"], true);

    let queued = call("queue_delivery", json!({ "req": answer_to_the_review(), "delaySeconds": 30 }));
    assert!(queued["sendAt"].is_i64(), "{queued}");
    assert_eq!(call("outbox_count", json!({})), 1);
    let taken_back = call("undo_scheduled_delivery", json!({ "deliveryId": queued["deliveryId"] }));
    assert_eq!((&taken_back["subject"], &taken_back["draftId"]), (&json!("Re: 周五评审的材料"), &queued["deliveryId"]));
    assert_eq!((call("outbox_count", json!({})), drafts_about_the_review()), (json!(0), 1));

    forget_events();
    let queued = call("queue_delivery", json!({ "req": taken_back, "delaySeconds": 1 }));
    let sent = event("delivery");
    assert_eq!((&sent["outcome"], &sent["detail"]), (&json!("sent"), &json!("已发送")), "{sent}");
    assert_eq!(call("undo_scheduled_delivery", json!({ "deliveryId": queued["deliveryId"] })), Value::Null);
    assert_eq!((call("outbox_count", json!({})), drafts_about_the_review()), (json!(0), 0));

    // It joins the conversation it answers, which waits for no reply any more, and keeps its file.
    let review = thread("inbox", REVIEW);
    assert_eq!((&review["needsReply"], &thread("sent", REVIEW)["id"]), (&json!(false), &review["id"]));
    let (message, body) = letter(&review);
    assert_eq!((&message["id"], &body["textBody"]), (&sent["messageId"], &json!("陈禾：\n\n看过了，没有问题。")));
    let saved = call("save_attachment_to_downloads", json!({ "attachmentId": message["attachments"][0]["id"] }));
    assert_eq!(std::fs::read_to_string(PathBuf::from(text(&saved["path"]))).unwrap(), "第三页改过了");
}

#[test]
fn a_letter_is_passed_on_with_its_files() {
    let _turn = mailbox();
    let (message, _) = letter(&thread("inbox", "上周末的照片"));
    let files = call("prepare_forward_attachments", json!({ "messageId": message["id"] }));
    assert_eq!(files.as_array().unwrap().len(), message["attachments"].as_array().unwrap().len());
    assert!(!files.as_array().unwrap().is_empty() && files[0]["stagedId"].is_string(), "{files}");
    let forward = json!({
        "accountId": message["accountId"], "to": ["lin@example.org"], "subject": "Fwd: 上周末的照片", "textBody": "请看附件",
        "attachments": files,
    });
    let sent = call("send_message", json!({ "req": forward }));
    assert_eq!(sent["outcome"], "sent", "{sent}");
    assert_eq!(letter(&thread("sent", "Fwd: 上周末的照片")).0["attachments"][0]["filename"], files[0]["filename"]);
}
