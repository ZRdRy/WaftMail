//! What is in the fictional mailbox, read through the C interface.

mod support;

use serde_json::json;
use support::{call, letter, mailbox, prepared, refused, subjects, text, thread, threads};

#[test]
fn the_mailbox_is_filled() {
    let _turn = mailbox();
    let accounts = call("list_accounts", json!({}));
    let emails: Vec<_> = accounts.as_array().unwrap().iter().map(|account| text(&account["email"])).collect();
    assert_eq!(emails, ["yuan@example.com", "yuan@studio.example", "yuan1994@qq.example"]);
    assert_eq!(accounts[2]["needsReauth"], true);

    let inbox = threads("inbox");
    assert_eq!(inbox.len(), 19);
    assert_eq!(text(&inbox[0]["subject"]), "周五评审的材料");
    assert!(inbox.windows(2).all(|pair| pair[0]["lastDate"].as_i64() >= pair[1]["lastDate"].as_i64()));
    let review = &inbox[0];
    assert_eq!((&review["isUnread"], &review["needsReply"], &review["triageCategory"]), (&json!(true), &json!(true), &json!("people")));
    assert_eq!(thread("inbox", "停用")["securityRisk"], "danger");
    assert_eq!(thread("spam", "新手机")["securityRisk"], "caution");
    assert_eq!(thread("inbox", "上周末的照片")["isStarred"], true);
    assert_eq!(thread("inbox", "Q1 发布计划")["messageCount"], 4);

    assert_eq!(subjects("snoozed").len(), 2);
    assert!(threads("snoozed").iter().all(|thread| thread["snoozeUntil"].as_i64() > thread["lastDate"].as_i64()));
    assert_eq!(subjects("drafts"), ["访谈提纲", "Re: 明年续租的事"]);
    assert_eq!(subjects("sent").len(), 3);
    assert_eq!(subjects("archive").len(), 3);
    assert_eq!(subjects("spam"), ["恭喜您获得一台新手机"]);
    assert_eq!(subjects("trash"), ["年卡限时优惠"]);

    let folders = call("list_folders", json!({ "accountId": "work" }));
    let labels: Vec<_> = folders.as_array().unwrap().iter().filter(|f| f["role"] == "label").collect();
    assert_eq!(labels.iter().map(|f| text(&f["name"])).collect::<Vec<_>>(), ["产品", "财务", "星海项目"]);
    assert!(labels.iter().all(|f| text(&f["color"]).starts_with('#')));
    let product = call("list_threads", json!({ "query": { "folderRole": "label", "folderId": labels[0]["id"] } }));
    assert_eq!(product.as_array().unwrap().len(), 1, "{product}");

    let counts = call("triage_counts", json!({}));
    assert_eq!(counts["reply"], 3, "{counts}");
    let todos = call("list_mail_todos", json!({}));
    assert_eq!(todos.as_array().unwrap().len(), 4, "{todos}");
    let statuses = call("sync_statuses", json!({}));
    assert_eq!(statuses.as_array().unwrap().len(), 3, "{statuses}");
    let settings = call("settings", json!({}));
    assert_eq!((&settings["language"], &settings["sendDelaySeconds"]), (&json!("zh-CN"), &json!(10)));
    assert_eq!(settings["accountOrganization"]["work"]["alias"], "工作");
}

#[test]
fn letters_are_read() {
    let _turn = mailbox();
    let (message, body) = letter(&thread("inbox", "周五评审的材料"));
    assert_eq!(message["attachments"][0]["filename"], "评审方案_v3.pdf");
    let mail = prepared(&body["htmlBody"], false);
    assert!(text(&mail["html"]).contains("第三页的时间线改过了"));
    assert_eq!((&mail["remoteImages"], &mail["trackers"]), (&json!(0), &json!(0)));

    // The one letter with pictures from the web, and a pixel that counts its readers.
    let (_, body) = letter(&thread("inbox", "冷启动 40 毫秒"));
    let blocked = prepared(&body["htmlBody"], false);
    assert_eq!((&blocked["remoteImages"], &blocked["trackers"]), (&json!(3), &json!(1)));
    assert!(!text(&blocked["html"]).contains(" src=\"https:"), "{blocked}");

    // One with a picture attached to it.
    let (message, body) = letter(&thread("inbox", "冬季特卖"));
    assert!(text(&body["htmlBody"]).contains("cid:ember@kestrel.example"));
    let picture = &body["inlinePreviews"][text(&message["attachments"][0]["id"])];
    assert!(text(picture).starts_with("data:image/png;base64,"));

    // A letter in text only.
    let (_, body) = letter(&thread("inbox", "周末去爬山吗"));
    assert_eq!(body["htmlBody"], "");
    assert!(text(&body["textBody"]).contains("七点老地方见"), "{body}");
}

#[test]
fn unknown_methods_are_refused() {
    let _turn = mailbox();
    assert_eq!(refused("make_coffee", json!({})), "unknown method: make_coffee");
}
