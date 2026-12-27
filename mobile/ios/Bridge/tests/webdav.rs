//! Account sync over a WebDAV folder that is not there, through the C interface.

mod support;

use serde_json::{json, Value};
use support::{call, event, forget_events, mailbox, refused, text, wait_for_event};

fn setup(change: Value) -> Value {
    let mut setup = json!({
        "url": "https://dav.example.com/waft", "username": "yuan", "password": "app-password",
        "passphrase": "correct horse battery", "certificate": null,
    });
    setup.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    json!({ "setup": setup })
}

fn account(email: &str) -> Option<Value> {
    call("list_accounts", json!({})).as_array().unwrap().iter().find(|account| account["email"] == email).cloned()
}

/// Email and action of each row.
fn rows(items: &Value, what: &str) -> Vec<(String, String)> {
    items.as_array().unwrap().iter().map(|item| (text(&item["email"]), text(&item[what]))).collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected.iter().map(|(email, what)| ((*email).to_owned(), (*what).to_owned())).collect()
}

#[test]
fn a_folder_is_checked_first() {
    let _turn = mailbox();
    let refusal = |change: Value| text(&refused("preview_webdav_sync", setup(change)));
    assert_eq!(refusal(json!({ "passphrase": "short" })), "同步密码至少 12 个字符，并且须与 WebDAV 登录密码不同");
    assert_eq!(refusal(json!({ "url": "http://dav.example.com" })), "请输入 HTTPS WebDAV 文件夹地址，用户名和密码单独填写");
    assert_eq!(refusal(json!({ "username": " " })), "请输入有效的 WebDAV 用户名和应用密码");
    assert_eq!(refusal(json!({ "password": "wrong" })), "WebDAV 登录失败或没有文件夹权限");
    let backup = json!({ "url": "https://dav.example.com/backup", "passphrase": "the wrong passphrase" });
    assert_eq!(refusal(backup), "同步密码错误或 WebDAV 文件已损坏");

    // A device at home shows its certificate first.
    let at_home = "https://192.168.1.20:5006/waft";
    assert_eq!(refusal(json!({ "url": at_home })), "这台设备使用自己签发的证书，需要确认后才能连接");
    let certificate = call("inspect_webdav_certificate", json!({ "url": at_home }));
    assert_eq!((&certificate["host"], text(&certificate["fingerprint"]).len()), (&json!("192.168.1.20"), 64));
    let trusted = setup(json!({ "url": at_home, "certificate": certificate["fingerprint"] }));
    let preview = call("preview_webdav_sync", trusted);
    call("cancel_webdav_preview", json!({ "token": preview["token"] }));
    let late = json!({ "token": preview["token"], "choices": {} });
    assert_eq!(refused("confirm_webdav_sync", late), "WebDAV 预览已过期，请重新预览");
    assert_eq!(refused("sync_webdav_accounts", json!({})), "尚未连接 WebDAV");
    assert_eq!(call("webdav_status", json!({})), json!({ "url": null, "accountCount": 0, "lastSyncedAt": null, "issue": null }));
}

#[test]
fn an_empty_folder_takes_the_mailboxes() {
    let _turn = mailbox();
    let preview = call("preview_webdav_sync", setup(json!({})));
    assert!(preview["items"].as_array().unwrap().iter().all(|item| item["action"] == "upload"), "{preview}");
    forget_events();
    call("confirm_webdav_sync", json!({ "token": preview["token"], "choices": {} }));
    assert_eq!(event("account-sync-changed"), false);
    let status = call("webdav_status", json!({}));
    let mailboxes = call("list_accounts", json!({})).as_array().unwrap().len();
    assert_eq!((&status["url"], &status["accountCount"]), (&json!("https://dav.example.com/waft/"), &json!(mailboxes)));
    assert_eq!(refused("preview_webdav_sync", setup(json!({}))), "请先断开当前 WebDAV 连接");
    assert_eq!(call("sync_webdav_accounts", json!({})), Value::Null);
    assert!(call("webdav_status", json!({}))["lastSyncedAt"].as_i64() > status["lastSyncedAt"].as_i64());

    // The passwords go there under a key that is shown once.
    let prepare = |accounts: Value| json!({ "accountIds": accounts, "recoveryKey": null });
    assert_eq!(refused("prepare_webdav_credentials", prepare(json!([]))), "请选择要同步登录凭据的邮箱");
    assert_eq!(refused("prepare_webdav_credentials", prepare(json!(["work"]))), "所选邮箱需要先登录，再开启凭据同步");
    let backup = call("prepare_webdav_credentials", prepare(json!(["me"])));
    let key = text(&backup["recoveryKey"]);
    assert_eq!((key.len(), &backup["replacesOtherDevice"]), (47, &json!(false)));
    call("confirm_webdav_credentials", json!({ "token": backup["token"] }));
    event("mail-credential-sync-changed");
    let passwords = call("webdav_credentials_status", json!({}));
    assert_eq!(passwords, json!({ "enabled": true, "selectedIds": ["me"], "issue": null, "operation": null }));
    assert_eq!(call("prepare_webdav_credentials", prepare(json!(["me"])))["recoveryKey"], Value::Null);
    assert_eq!(refused("preview_webdav_credential_restore", json!({ "recoveryKey": "abc" })), "恢复密钥格式无效");
    let own = call("preview_webdav_credential_restore", json!({ "recoveryKey": key }));
    assert_eq!(rows(&own["rows"], "outcome"), pairs(&[("yuan@example.com", "alreadyConnected")]));
    assert_eq!(own["token"], Value::Null);
    assert_eq!(call("disable_webdav_credentials", json!({ "recoveryKey": null })), true);
    assert_eq!(call("webdav_credentials_status", json!({}))["enabled"], false);
    assert_eq!(refused("preview_webdav_credential_restore", json!({ "recoveryKey": key })), "未找到邮箱凭据备份");

    call("disconnect_webdav", json!({}));
    assert_eq!(call("webdav_status", json!({}))["url"], Value::Null);
}

#[test]
fn a_computers_folder_brings_its_changes() {
    let _turn = mailbox();
    let preview = call("preview_webdav_sync", setup(json!({ "url": "https://dav.example.com/backup/" })));
    let expected = [("yuan@example.com", "update"), ("yuan@studio.example", "conflict"), ("reading@example.com", "import")];
    assert_eq!(rows(&preview["items"], "action"), pairs(&expected));
    let conflict = &preview["items"][1];
    assert_eq!((&conflict["id"], &conflict["local"]["alias"]), (&json!("outlook/oauth/yuan@studio.example"), &json!("工作")));
    assert_eq!((&conflict["local"]["displayName"], &conflict["cloud"]["displayName"]), (&json!("沈予安"), &json!("沈予安 Yu'an")));

    forget_events();
    let choice = json!({ "token": preview["token"], "choices": { "outlook/oauth/yuan@studio.example": "cloud" } });
    call("confirm_webdav_sync", choice);
    assert_eq!(event("account-sync-changed"), true);
    assert_eq!(account("yuan@studio.example").unwrap()["displayName"], "沈予安 Yu'an");
    assert_eq!(account("yuan@example.com").unwrap()["signature"], "予安\nyuan@example.com");
    let imported = account("reading@example.com").unwrap();
    assert_eq!(imported["needsReauth"], true);
    let names = call("settings", json!({}))["accountOrganization"].clone();
    assert_eq!(names[text(&imported["id"])]["alias"], "订阅");
    assert_eq!(names["work"]["alias"], "工作");

    // The computer's backup of the passwords signs in to the mailboxes that lack one.
    let prepared = call("prepare_webdav_credentials", json!({ "accountIds": ["me"], "recoveryKey": null }));
    assert_eq!(prepared, json!({ "token": null, "recoveryKey": null, "replacesOtherDevice": false }));
    let key = "wv1-BwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyAhIiMkJSY";
    let bad = format!("wv1-wrong{}", "A".repeat(38));
    assert_eq!(refused("preview_webdav_credential_restore", json!({ "recoveryKey": bad })), "恢复密钥错误或邮箱凭据文件损坏");
    let found = call("preview_webdav_credential_restore", json!({ "recoveryKey": key }));
    let expected = [("reading@example.com", "ready"), ("yuan1994@qq.example", "ready"), ("yuan@example.com", "alreadyConnected")];
    assert_eq!(rows(&found["rows"], "outcome"), pairs(&expected));
    let restored = call("confirm_webdav_credential_restore", json!({ "token": found["token"] }));
    assert!(restored.as_array().unwrap().iter().all(|row| row["outcome"] == "restored"), "{restored}");
    for email in ["reading@example.com", "yuan1994@qq.example"] {
        let account = account(email).unwrap();
        assert_eq!(account["needsReauth"], false);
        wait_for_event("sync-status", |status| status["accountId"] == account["id"] && status["state"] == "idle");
    }
    let replacing = call("prepare_webdav_credentials", json!({ "accountIds": ["me"], "recoveryKey": key }));
    assert_eq!((&replacing["recoveryKey"], &replacing["replacesOtherDevice"]), (&Value::Null, &json!(true)));
    call("cancel_webdav_credential_preview", json!({ "token": replacing["token"] }));
    let late = json!({ "token": replacing["token"] });
    assert_eq!(refused("confirm_webdav_credentials", late), "邮箱凭据预览已过期，请重新预览");

    // Another time there is nothing left to bring.
    call("disconnect_webdav", json!({}));
    let again = call("preview_webdav_sync", setup(json!({ "url": "https://dav.example.com/backup/" })));
    assert_eq!(again["items"], json!([]));
    call("cancel_webdav_preview", json!({ "token": again["token"] }));
}
