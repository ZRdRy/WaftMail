//! What the fictional mailbox answers in place of mail servers, through the C interface.

mod support;

use serde_json::{json, Value};
use support::{answer, call, event, events, forget_events, letter, mailbox, refused, send, subjects, text, thread, wait_for_event};

fn account(email: &str) -> Option<Value> {
    call("list_accounts", json!({})).as_array().unwrap().iter().find(|account| account["email"] == email).cloned()
}

fn servers(domain: &str) -> Value {
    json!({
        "imapHost": format!("imap.{domain}"), "imapPort": 993, "imapTls": true, "smtpHost": format!("smtp.{domain}"),
        "smtpPort": 465, "smtpTls": "tls", "needsImapId": false, "oauthClientId": null,
    })
}

#[test]
fn servers_are_found_by_domain() {
    let _turn = mailbox();
    let domains = ["studio.example", "receive.example", "pop.example", "proton.example", "expired.example", "nowhere.example"];
    let searches = domains.map(|domain| send("discover_autoconfig", json!({ "email": format!("yuan@{domain}") })));
    let [studio, receive, pop, proton, expired, nowhere] = searches.map(|search| answer(search).unwrap());
    let verified = |found: &Value| (found["found"] == true, found["imapVerified"] == true, found["smtpVerified"] == true);
    assert_eq!(verified(&studio), (true, true, true), "{studio}");
    assert_eq!((&studio["imapHost"], &studio["smtpPort"]), (&json!("imap.studio.example"), &json!(465)));
    assert_eq!(verified(&receive), (true, true, false), "{receive}");
    assert_eq!(
        (&pop["pop3Only"], &pop["pop3Host"], &pop["pop3Port"], &pop["pop3Security"]),
        (&json!(true), &json!("pop.pop.example"), &json!(995), &json!("tls"))
    );
    assert_eq!((&proton["unsupported"], &expired["tlsProblem"]), (&json!("proton"), &json!("certificate")));
    assert_eq!((verified(&nowhere), &nowhere["source"]), ((false, false, false), &json!("heuristic")));
}

#[test]
fn mailboxes_are_added_and_removed() {
    let _turn = mailbox();
    let test = |email: &str, password: &str, servers: Value| {
        call("test_connection", json!({ "email": email, "password": password, "serverConfig": servers, "provider": null }))
    };
    let tested = test("reading@studio.example", "abcd efgh", servers("studio.example"));
    assert_eq!(
        (&tested["ok"], &tested["message"]),
        (&json!(true), &json!("收发验证均通过（IMAP 登录成功 · SMTP smtp.studio.example:465 握手与认证正常）"))
    );
    let cannot_send = test("reading@receive.example", "abcd efgh", servers("receive.example"));
    assert_eq!(
        (&cannot_send["ok"], &cannot_send["message"]),
        (&json!(false), &json!("IMAP 已通过，但 SMTP smtp.receive.example 未解析到地址"))
    );
    let mut only_receives = servers("receive.example");
    only_receives["receiveOnly"] = json!(true);
    assert_eq!(test("reading@receive.example", "abcd efgh", only_receives)["message"], "IMAP 登录成功");

    let mut req = json!({
        "provider": "customImap", "email": "reading@studio.example", "displayName": "读书会", "password": "wrong",
        "color": null, "serverConfig": servers("studio.example"),
    });
    assert_eq!(refused("add_password_account", json!({ "req": req })), "邮箱服务器拒绝了密码或授权码: AUTHENTICATIONFAILED");
    assert_eq!(account("reading@studio.example"), None);

    forget_events();
    req["password"] = json!("abcd efgh");
    let added = call("add_password_account", json!({ "req": req }));
    assert_eq!((&added["displayName"], &added["needsReauth"], &added["lastSyncedAt"]), (&json!("读书会"), &json!(false), &Value::Null));
    event("data-changed");
    // Its first sync starts by itself.
    let id = &added["id"];
    for state in ["syncing", "idle"] {
        wait_for_event("sync-status", |status| status["accountId"] == *id && status["state"] == state);
    }
    assert!(account("reading@studio.example").unwrap()["lastSyncedAt"].is_i64());
    let folders = call("list_folders", json!({ "accountId": id }));
    assert!(folders.as_array().unwrap().iter().any(|folder| folder["role"] == "inbox"), "{folders}");

    assert_eq!(call("account_removal_counts", json!({ "accountId": id })), json!([0, 0, 0]));
    call("remove_account", json!({ "accountId": id }));
    assert_eq!(account("reading@studio.example"), None);
    assert_eq!(refused("start_oauth_account", json!({ "provider": "gmail" })), "演示邮箱不能在网页上登录");
}

#[test]
fn a_new_password_is_taken() {
    let _turn = mailbox();
    let id = account("yuan1994@qq.example").unwrap()["id"].clone();
    assert_eq!(refused("sync_account", json!({ "accountId": id })), "邮箱没有接受保存的授权码，请更新密码");
    let update = json!({ "accountId": id, "password": "wrong" });
    assert_eq!(refused("update_account_password", update), "邮箱服务器拒绝了密码或授权码: AUTHENTICATIONFAILED");
    assert_eq!(account("yuan1994@qq.example").unwrap()["needsReauth"], true);

    forget_events();
    let updated = call("update_account_password", json!({ "accountId": id, "password": "abcdefghijklmnop", "loginName": "yuan1994" }));
    assert_eq!((&updated["needsReauth"], &updated["serverConfig"]["loginName"]), (&json!(false), &json!("yuan1994")));
    wait_for_event("sync-status", |status| status["accountId"] == id && status["state"] == "idle" && status["needsReauth"] == false);
    assert_eq!(call("sync_account", json!({ "accountId": id })), 0);
}

#[test]
fn sending_is_turned_off_and_on() {
    let _turn = mailbox();
    let set = |outgoing: Value| call("update_account_outgoing", json!({ "accountId": "me", "outgoing": outgoing }));
    let before = account("yuan@example.com").unwrap()["serverConfig"].clone();
    assert_eq!(set(Value::Null)["serverConfig"]["receiveOnly"], true);
    let outgoing = json!({ "host": before["smtpHost"], "port": before["smtpPort"], "tls": before["smtpTls"] });
    assert_eq!(set(outgoing)["serverConfig"], before);
    let incomplete = json!({ "accountId": "me", "outgoing": { "host": "", "port": 465, "tls": "tls" } });
    assert_eq!(refused("update_account_outgoing", incomplete), "请填写有效的 SMTP 发信服务器和端口");
    let outlook = json!({ "accountId": "work", "outgoing": null });
    assert_eq!(refused("update_account_outgoing", outlook), "这个邮箱不使用 SMTP 发信，无需设置发信服务器");
}

#[test]
fn labels_are_made_renamed_and_deleted() {
    let _turn = mailbox();
    let label = |name: &str| {
        let folders = call("list_folders", json!({ "accountId": "work" }));
        folders.as_array().unwrap().iter().find(|folder| folder["name"] == name).cloned()
    };
    let project = label("星海项目").unwrap();
    let mail = || {
        let query = json!({ "folderRole": "label", "folderId": project["id"] });
        call("list_threads", json!({ "query": query })).as_array().unwrap().len()
    };
    let letters = mail();
    call("rename_folder", json!({ "folderId": project["id"], "name": "星海 2027" }));
    let renamed = label("星海 2027").unwrap();
    assert_eq!((&renamed["id"], &renamed["color"], mail()), (&project["id"], &project["color"], letters));
    assert!(letters > 0 && label("星海项目").is_none());

    call("delete_folder", json!({ "folderId": project["id"] }));
    assert!(label("星海 2027").is_none());
    assert_eq!(refused("rename_folder", json!({ "folderId": project["id"], "name": "星海" })), "该标签已不存在，请刷新");
    let travel = call("create_folder", json!({ "accountId": "work", "name": " 出差 " }));
    let made = label("出差").unwrap();
    assert_eq!((&made["id"], &made["role"], &made["isSystem"]), (&travel, &json!("label"), &json!(false)));
    assert_eq!(refused("create_folder", json!({ "accountId": "work", "name": "出差" })), "已有同名的文件夹");
    assert_eq!(refused("create_folder", json!({ "accountId": "work", "name": " " })), "请输入有效的标签名称");

    let product = label("产品").unwrap();
    assert_eq!(refused("rename_folder", json!({ "folderId": product["id"], "name": " " })), "请输入有效的标签名称");
}

#[test]
fn space_is_given_back() {
    let _turn = mailbox();
    let kept = || call("local_storage_info", json!({ "accountId": "work" }));
    let before = kept();
    assert_eq!((&before["canClear"], &before["attachmentBytes"]), (&json!(true), &json!(836_000_000)));
    let clear = |older_bodies: bool| call("clear_local_storage", json!({ "accountId": "work", "olderBodies": older_bodies }));
    assert_eq!(clear(false)["reclaimedBytes"], before["attachmentBytes"]);
    let after = kept();
    assert_eq!((&after["attachmentBytes"], &after["olderBodyBytes"]), (&json!(0), &before["olderBodyBytes"]));
    let bodies = clear(true);
    assert_eq!((&bodies["reclaimedBytes"], &bodies["bodies"]), (&before["olderBodyBytes"], &before["olderBodies"]));
    assert_eq!(clear(true), json!({ "attachments": 0, "bodies": 0, "reclaimedBytes": 0 }));
}

#[test]
fn mailing_lists_are_left() {
    let _turn = mailbox();
    let leave = |subject: &str| {
        let message = letter(&thread("inbox", subject)).0;
        let way = call("unsubscribe_way", json!({ "message": message }));
        (way, call("unsubscribe_message", json!({ "messageId": message["id"] })))
    };
    assert_eq!(leave("冷启动 40 毫秒"), (json!("oneClick"), json!({ "kind": "unsubscribed" })));
    let lists: Vec<_> = subjects("inbox")
        .iter()
        .filter_map(|subject| {
            let message = letter(&thread("inbox", subject)).0;
            let way = call("unsubscribe_way", json!({ "message": message }));
            (way == "page" || way == "mail").then(|| call("unsubscribe_message", json!({ "messageId": message["id"] })))
        })
        .collect();
    assert_eq!(
        lists,
        [
            json!({ "kind": "composeMail", "to": ["unsubscribe@focuswell.example"], "subject": "unsubscribe", "body": "" }),
            json!({ "kind": "openPage", "url": "https://kestrel.example/unsubscribe/58213", "oneClickFailed": false }),
        ]
    );
}

#[test]
fn pictures_come_from_the_fixture() {
    let _turn = mailbox();
    let picture = |url: &str| call("demo_picture", json!({ "url": url }));
    assert!(text(&picture("https://images.example.test/cold-start.png")).starts_with("data:image/png;base64,iVBOR"));
    assert_eq!(picture("https://images.example.test/open?id=7"), Value::Null);
    assert_eq!(picture("https://example.com/cold-start.png"), Value::Null);
    assert_eq!(call("domain_icon", json!({ "domain": "studio.example" })), Value::Null);
}

#[test]
fn earlier_mail_is_sorted() {
    let _turn = mailbox();
    let status = call("decision_status", json!({}));
    assert_eq!((&status["working"], &status["decided"], &status["error"]), (&json!(false), &json!(3), &Value::Null));
    assert_eq!(call("decision_backfill", json!({})), false);
    forget_events();
    assert_eq!(call("decision_backfill", json!({ "start": true })), true);
    assert_eq!(event("decision-backfill"), true);
    assert_eq!(event("decision-status")["working"], true);
    assert_eq!(event("decision-backfill"), false);
    assert_eq!(event("decision-status")["decided"], 41);
    assert_eq!(call("decision_backfill", json!({})), false);

    // Stopping one leaves what was sorted before.
    call("decision_backfill", json!({ "start": true }));
    assert_eq!(call("decision_backfill", json!({ "start": false })), false);
    std::thread::sleep(std::time::Duration::from_millis(1600));
    assert!(events("decision-backfill").iter().filter(|running| **running == json!(false)).count() == 1);

    let config = call("decision_config", json!({}));
    let mut off = config.clone();
    off["enabled"] = json!(false);
    assert_eq!(call("save_decision_config", json!({ "req": off }))["enabled"], false);
    assert_eq!(refused("decision_backfill", json!({ "start": true })), "请先启用决策模型和分拣功能");
    assert_eq!(call("save_decision_config", json!({ "req": config })), config);
}
