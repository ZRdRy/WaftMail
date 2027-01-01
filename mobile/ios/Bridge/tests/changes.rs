//! Using the fictional mailbox: finding, changing and receiving mail, through the C interface.

mod support;

use serde_json::{json, Value};
use support::{call, event, events, forget_events, letter, mailbox, refused, subjects, text, thread, threads};

#[test]
fn letters_arrive() {
    let _turn = mailbox();
    forget_events();
    call("demo_receive", json!({}));
    // A login code is offered on its own, not announced as new mail.
    let notch = event("sign-in-notch");
    event("data-changed");
    let otp = thread("inbox", "验证码");
    assert_eq!(notch["threadId"], otp["id"]);
    assert_eq!(notch["messageId"], letter(&otp).0["id"]);
    assert_eq!((&notch["value"], &notch["payload"], &notch["opensLink"]), (&json!("482 913"), &json!("482913"), &json!(false)), "{notch}");
    assert!(events("new-mail").is_empty());

    call("demo_receive", json!({}));
    let mail = event("new-mail");
    assert!(mail.to_string().contains("Jordan Lee"), "{mail}");
    assert!(events("sign-in-notch").is_empty());
    assert_eq!(refused("demo_receive", json!({})), "没有更多演示邮件了");
}

#[test]
fn mail_and_files_are_found() {
    let _turn = mailbox();
    let find = |req: Value| -> Vec<Value> { call("find_messages", json!({ "req": req })).as_array().unwrap().clone() };
    let found = find(json!({ "query": "发布" }));
    assert!(found.len() > 1 && found.windows(2).all(|pair| pair[0]["date"].as_i64() >= pair[1]["date"].as_i64()), "{found:?}");
    let old = call("search_messages", json!({ "req": { "query": "发布" } }));
    assert_eq!(
        found[0].as_object().unwrap().keys().collect::<Vec<_>>(),
        old[0].as_object().unwrap().keys().collect::<Vec<_>>()
    );
    assert!(find(json!({ "query": "", "onlyStarred": true })).iter().any(|item| text(&item["subject"]) == "上周末的照片"));
    let since = found[0]["date"].as_i64().unwrap();
    assert!(find(json!({ "query": "发布", "since": since, "accountId": null })).iter().all(|item| item["date"].as_i64() >= Some(since)));

    let files = call("find_attachments", json!({ "query": "评审 pdf", "accountId": null }));
    assert_eq!(files[0]["filename"], "评审方案_v3.pdf", "{files}");
    assert_eq!(files[0]["threadId"], thread("inbox", "周五评审的材料")["id"]);
    assert_eq!(call("find_attachments", json!({ "query": "评审 pdf", "limit": 0 })), json!([]));
}

#[test]
fn conversations_are_changed_and_changed_back() {
    let _turn = mailbox();
    let hike = thread("inbox", "周末去爬山吗");
    let before = threads("inbox").len();
    let change = |change: Value| call("mutate_threads", json!({ "threadIds": [hike["id"]], "change": change }));
    change(json!({ "action": "archive" }));
    assert!(subjects("archive").contains(&text(&hike["subject"])) && !subjects("inbox").contains(&text(&hike["subject"])));
    change(json!({ "action": "unarchive" }));
    assert!(subjects("inbox").contains(&text(&hike["subject"])));
    change(json!({ "action": "star" }));
    assert_eq!(thread("inbox", "周末去爬山吗")["isStarred"], true);
    change(json!({ "action": "unstar" }));
    let until = hike["lastDate"].as_i64().unwrap() + 7 * 86_400_000;
    change(json!({ "action": "snooze", "until": until }));
    assert!(!subjects("inbox").contains(&text(&hike["subject"])));
    assert_eq!(thread("snoozed", "周末去爬山吗")["snoozeUntil"], until);
    change(json!({ "action": "unsnooze" }));
    assert_eq!(threads("inbox").len(), before);
    // Put off in the archive: waking it leaves it there, and only the other one is a move.
    change(json!({ "action": "archive" }));
    change(json!({ "action": "snooze", "until": until }));
    change(json!({ "action": "unsnooze" }));
    assert!(subjects("archive").contains(&text(&hike["subject"])) && !subjects("inbox").contains(&text(&hike["subject"])));
    change(json!({ "action": "snooze", "until": until }));
    change(json!({ "action": "moveToInbox" }));
    assert!(subjects("inbox").contains(&text(&hike["subject"])) && !subjects("snoozed").contains(&text(&hike["subject"])));
    assert_eq!(threads("inbox").len(), before);
    // Everything made it to the server, which there is none of.
    assert_eq!(call("count_pending_ops", json!({})), 0);
}

#[test]
fn mailboxes_are_put_in_another_order() {
    let _turn = mailbox();
    let ids = || -> Vec<String> { call("list_accounts", json!({})).as_array().unwrap().iter().map(|account| text(&account["id"])).collect() };
    let before = ids();
    assert_eq!(before.len(), 3);
    call("reorder_accounts", json!({ "accountIds": [before[2], before[0]] }));
    assert_eq!(ids(), [&before[2], &before[0], &before[1]].map(String::from));
    call("reorder_accounts", json!({ "accountIds": before }));
    assert_eq!(ids(), before);
}

#[test]
fn settings_are_saved_but_not_the_mailbox_names() {
    let _turn = mailbox();
    let mut settings = call("settings", json!({}));
    settings["sendDelaySeconds"] = json!(20);
    settings["accountOrganization"] = json!({});
    let saved = call("update_settings", json!({ "settings": settings }));
    assert_eq!((&saved["sendDelaySeconds"], &saved["accountOrganization"]["work"]["alias"]), (&json!(20), &json!("工作")));
    settings["sendDelaySeconds"] = json!(10);
    call("update_settings", json!({ "settings": settings }));

    call("allow_image_sender", json!({ "email": "News@example.test" }));
    assert_eq!(call("allowed_image_senders", json!({})), json!(["news@example.test"]));
    call("revoke_image_sender", json!({ "email": "news@example.test" }));
    assert_eq!(call("allowed_image_senders", json!({})), json!([]));
}
