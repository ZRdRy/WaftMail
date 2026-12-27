//! Every method by its name: in a mailbox that has no account yet, in the fictional one, and as
//! the Swift side writes it.

mod support;

use std::path::Path;

use serde_json::json;
use support::{call, call_every_method, given_folder, in_its_own_process, options, refused, start};

#[test]
fn every_method_answers() {
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(start(&options(folder.path(), false).to_string()), None);
    // The fictional mailbox alone receives mail and pictures on demand and has a made-up iCloud.
    assert_eq!(call_every_method(), ["demo_icloud", "demo_picture", "demo_receive"]);

    // What a method was given wrongly is named.
    assert_eq!(refused("get_thread_detail", json!({ "threadId": null })), "missing parameter: threadId");
    let wrong = refused("get_thread_detail", json!({ "threadId": 7 }));
    assert!(wrong.as_str().unwrap().starts_with("parameter threadId: "), "{wrong}");
    let wrong = refused("list_threads", json!([]));
    assert!(wrong.as_str().unwrap().starts_with("parameters are not a JSON object"), "{wrong}");
    // A list needs only its kind.
    assert_eq!(call("list_threads", json!({ "query": { "folderRole": "inbox" } })), json!([]));
}

#[test]
#[ignore = "run by every_method_answers_in_the_fictional_mailbox"]
fn the_fictional_mailbox() {
    let Some(folder) = given_folder() else { return };
    assert_eq!(start(&options(&folder, true).to_string()), None);
    assert!(call_every_method().is_empty());
}

#[test]
fn every_method_answers_in_the_fictional_mailbox() {
    in_its_own_process("the_fictional_mailbox", tempfile::tempdir().unwrap().path());
}

/// The names in `call("…")`, `run("…")` and `stream("…")`.
#[test]
fn swift_calls_only_what_is_there() {
    let client = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Shared/Core/CoreClient.swift");
    let Ok(swift) = std::fs::read_to_string(client) else { return };
    let mut called: Vec<&str> = Vec::new();
    for call in ["call(\"", "run(\"", "stream(\""] {
        called.extend(swift.split(call).skip(1).filter_map(|rest| rest.split('"').next()));
    }
    assert!(called.len() > 100, "{called:?}");
    let names = waft_core::method_names();
    called.retain(|name| !names.contains(name));
    assert!(called.is_empty(), "{called:?}");
}
