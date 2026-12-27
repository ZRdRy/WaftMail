//! Sharing through iCloud, by the C interface: with the fictional iCloud of the demo, and between
//! two phones with a folder in the place of iCloud.

mod support;

use std::path::Path;

use serde_json::{json, Value};
use support::{call, event, forget_events, given_folder, in_its_own_process, mailbox, options, start, text, threads};
use waftmail_core::Core;

fn emails(accounts: &Value) -> Vec<String> {
    accounts.as_array().unwrap().iter().map(|account| text(&account["email"])).collect()
}

fn names(devices: &Value) -> Vec<(String, bool)> {
    devices.as_array().unwrap().iter().map(|d| (text(&d["name"]), d["thisDevice"].as_bool().unwrap())).collect()
}

#[test]
fn a_phone_without_a_mailbox_gets_those_of_the_mac() {
    let _turn = mailbox();
    let before = emails(&call("list_accounts", json!({})));
    for account in call("list_accounts", json!({})).as_array().unwrap() {
        call("remove_account", json!({ "accountId": account["id"] }));
    }
    let offer = call("icloud_status", json!({}));
    assert_eq!((&offer["access"], &offer["on"], &offer["hold"]), (&json!("ready"), &json!(false), &json!(null)));
    assert_eq!(offer["mailboxes"], json!(before));

    forget_events();
    let status = call("turn_on_icloud", json!({}));
    assert_eq!((&status["on"], &status["mailboxes"]), (&json!(true), &json!(before)));
    assert!(status["lastSyncedAt"].as_i64().is_some(), "{status}");
    assert_eq!(names(&status["devices"])[0], ("iPhone".to_owned(), true));
    assert_eq!(event("account-sync-changed"), json!(true));
    event("icloud-changed");
    assert_eq!(emails(&call("list_accounts", json!({}))), before);
    assert_eq!(threads("inbox").len(), 19);

    // Turning it off takes nothing away; deleting it leaves nothing to offer.
    assert_eq!(call("turn_off_icloud", json!({}))["mailboxes"], json!(before));
    let gone = call("turn_off_icloud", json!({ "erase": true }));
    assert_eq!((&gone["on"], &gone["mailboxes"], &gone["devices"]), (&json!(false), &json!([]), &json!([])));
    assert_eq!(emails(&call("list_accounts", json!({}))), before);

    // The state of a page is set by hand.
    for (state, on, hold) in [("locked", true, json!("key")), ("lockedOff", false, json!("key")), ("emptied", true, json!("emptied"))] {
        call("demo_icloud", json!({ "state": state }));
        let status = call("icloud_status", json!({}));
        assert_eq!((&status["on"], &status["hold"], &status["mailboxes"]), (&json!(on), &hold, &json!([])), "{state}");
    }
    assert_eq!(call("upload_to_icloud", json!({}))["hold"], json!(null));
    call("demo_icloud", json!({ "state": "signedOut" }));
    assert_eq!(call("icloud_status", json!({}))["access"], "signedOut");
    call("demo_icloud", json!({ "state": "off" }));
}

/// Opens the mailbox of one phone, with the folder both share in the place of iCloud.
fn open_phone(folder: &Path, name: &str, kind: &str) {
    std::env::set_var("WAFT_TEST_ICLOUD_DIR", folder.join("icloud"));
    let mut options = options(&folder.join(name), false);
    // Sync through iCloud runs in the background too. The mailbox has no password to connect with.
    options["backgroundSync"] = json!(true);
    (options["deviceName"], options["deviceKind"]) = (json!(name), json!(kind));
    assert_eq!(start(&options.to_string()), None);
}

#[test]
#[ignore = "run by a_second_phone_joins_the_first"]
fn the_first_phone() {
    let Some(folder) = given_folder() else { return };
    let account = json!({
        "provider": "customImap", "email": "yuan@example.com", "password": "", "color": null,
        "serverConfig": {
            "imapHost": "imap.example.com", "imapPort": 993, "imapTls": true, "smtpHost": "smtp.example.com",
            "smtpPort": 465, "smtpTls": "tls", "needsImapId": false, "oauthClientId": null,
        },
    });
    let core = Core::open(folder.join("iPhone/data")).unwrap();
    core.accept_sample_account(serde_json::from_value(account).unwrap()).unwrap();
    drop(core);

    open_phone(&folder, "iPhone", "iphone");
    assert_eq!(call("icloud_status", json!({}))["access"], "ready");
    let templates = json!([{ "id": "1", "name": "收到", "html": "<p><b>收到</b>，谢谢。</p>" }]).to_string();
    call("set_ui_value", json!({ "key": "composeTemplates.v1", "value": templates }));
    let status = call("turn_on_icloud", json!({}));
    assert_eq!((&status["on"], &status["issue"], &status["mailboxes"]), (&json!(true), &json!(null), &json!(["yuan@example.com"])));
    assert_eq!(names(&status["devices"]), [("iPhone".to_owned(), true)]);
}

#[test]
#[ignore = "run by a_second_phone_joins_the_first"]
fn the_second_phone() {
    let Some(folder) = given_folder() else { return };
    open_phone(&folder, "iPad", "ipad");
    event("icloud-changed");
    let offer = call("icloud_status", json!({}));
    assert_eq!((&offer["on"], &offer["mailboxes"]), (&json!(false), &json!(["yuan@example.com"])));
    assert_eq!(names(&offer["devices"]), [("iPhone".to_owned(), false)]);

    let status = call("turn_on_icloud", json!({}));
    let mut devices = names(&status["devices"]);
    devices.sort();
    assert_eq!(devices, [("iPad".to_owned(), true), ("iPhone".to_owned(), false)]);
    event("account-sync-changed");
    event("templates-changed");
    assert_eq!(emails(&call("list_accounts", json!({}))), ["yuan@example.com"]);
    let templates = text(&call("ui_value", json!({ "key": "composeTemplates.v1" })));
    assert!(templates.contains("<b>收到</b>"), "{templates}");
    assert_eq!(call("sync_icloud", json!({}))["on"], true);
}

#[test]
fn a_second_phone_joins_the_first() {
    let folder = tempfile::tempdir().unwrap();
    in_its_own_process("the_first_phone", folder.path());
    in_its_own_process("the_second_phone", folder.path());
}
