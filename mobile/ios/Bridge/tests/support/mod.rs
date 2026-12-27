//! Calls the C interface as Swift does: one listener for everything, answers matched by call id.

#![allow(dead_code)] // Each test file uses a part of it.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const WAIT: Duration = Duration::from_secs(20);

/// Everything the listener has heard.
#[derive(Default)]
struct Heard {
    /// The answer of each call: a result, or an error.
    answers: HashMap<u64, Result<Value, Value>>,
    /// The text so far, as often as it was sent.
    partials: HashMap<u64, Vec<String>>,
    /// Name and payload, oldest first.
    events: Vec<(String, Value)>,
}

static HEARD: Mutex<Option<Heard>> = Mutex::new(None);
static NEWS: Condvar = Condvar::new();

fn heard<R>(use_it: impl FnOnce(&mut Heard) -> R) -> R {
    let mut heard = HEARD.lock().unwrap_or_else(|e| e.into_inner());
    use_it(heard.get_or_insert_with(Heard::default))
}

extern "C" fn listener(kind: i32, call_id: u64, json: *const u8, length: usize) {
    let bytes = unsafe { std::slice::from_raw_parts(json, length) };
    let value: Value = serde_json::from_slice(bytes).expect("the listener is given JSON");
    heard(|heard| match kind {
        waft_core::RESULT => assert!(heard.answers.insert(call_id, Ok(value)).is_none(), "two answers for {call_id}"),
        waft_core::ERROR => assert!(heard.answers.insert(call_id, Err(value)).is_none(), "two answers for {call_id}"),
        waft_core::PARTIAL => heard.partials.entry(call_id).or_default().push(value.as_str().unwrap().to_owned()),
        waft_core::EVENT => heard.events.push((value["name"].as_str().unwrap().to_owned(), value["payload"].clone())),
        kind => panic!("unknown kind {kind}"),
    });
    NEWS.notify_all();
}

/// Waits until `find` finds something in what was heard.
fn wait_for<R>(what: &str, mut find: impl FnMut(&mut Heard) -> Option<R>) -> R {
    let until = Instant::now() + WAIT;
    let mut heard = HEARD.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(found) = find(heard.get_or_insert_with(Heard::default)) {
            return found;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            // Release the lock first: the listener must go on hearing.
            drop(heard);
            panic!("waited too long for {what}");
        }
        heard = NEWS.wait_timeout(heard, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// `waft_start`; the problem it reports, if any.
pub fn start(options: &str) -> Option<Value> {
    let options = CString::new(options).unwrap();
    let problem = unsafe { waft_core::waft_start(options.as_ptr(), Some(listener)) };
    (!problem.is_null()).then(|| {
        let text = unsafe { CStr::from_ptr(problem) }.to_str().unwrap().to_owned();
        unsafe { waft_core::waft_free(problem) };
        serde_json::from_str(&text).expect("a problem is JSON")
    })
}

/// The options of an empty folder, in memory and without a network.
pub fn options(folder: &Path, demo: bool) -> Value {
    json!({
        "dataDir": folder.join("data"),
        "filesDir": folder.join("files"),
        "language": "zh-CN",
        "demo": demo,
        "keychainService": null,
        "backgroundSync": false,
    })
}

/// Where a test that runs in a process of its own finds its folder.
const FOLDER: &str = "WAFT_TEST_FOLDER";

/// Runs an `#[ignore]`d test of the same file in a process of its own, since the mail code starts
/// once per process. The test finds `folder` with [`given_folder`].
pub fn in_its_own_process(test: &str, folder: &Path) {
    let run = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--ignored", "--nocapture"])
        .env(FOLDER, folder)
        .output()
        .unwrap();
    assert!(run.status.success(), "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
}

pub fn given_folder() -> Option<PathBuf> {
    std::env::var_os(FOLDER).map(PathBuf::from)
}

/// Sends a call and returns its id.
pub fn send(method: &str, params: Value) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = CString::new(method).unwrap();
    let json = params.to_string();
    unsafe { waft_core::waft_call(id, name.as_ptr(), json.as_ptr(), json.len()) };
    id
}

pub fn answer(call: u64) -> Result<Value, Value> {
    wait_for("an answer", |heard| heard.answers.remove(&call))
}

/// Calls `method` and returns its result.
#[track_caller]
pub fn call(method: &str, params: Value) -> Value {
    match answer(send(method, params.clone())) {
        Ok(value) => value,
        Err(error) => panic!("{method} {params}: {error}"),
    }
}

/// Calls `method`, which must fail, and returns its error.
#[track_caller]
pub fn refused(method: &str, params: Value) -> Value {
    match answer(send(method, params.clone())) {
        Ok(value) => panic!("{method} {params} answered {value}"),
        Err(error) => error,
    }
}

/// What a call has written so far.
pub fn partials(call: u64) -> Vec<String> {
    heard(|heard| heard.partials.get(&call).cloned().unwrap_or_default())
}

pub fn wait_for_partial(call: u64) -> String {
    wait_for("a first piece of text", |heard| heard.partials.get(&call)?.last().cloned())
}

/// Forgets the events heard so far.
pub fn forget_events() {
    heard(|heard| heard.events.clear());
}

/// Waits for an event of this name and returns its payload.
#[track_caller]
pub fn event(name: &str) -> Value {
    wait_for(name, |heard| {
        let at = heard.events.iter().position(|(heard, _)| heard == name)?;
        Some(heard.events.remove(at).1)
    })
}

/// Waits for an event of this name with this payload.
#[track_caller]
pub fn wait_for_event(name: &str, is_it: impl Fn(&Value) -> bool) -> Value {
    wait_for(name, |heard| {
        let at = heard.events.iter().position(|(heard, payload)| heard == name && is_it(payload))?;
        Some(heard.events.remove(at).1)
    })
}

/// The payloads of the events of this name heard so far.
pub fn events(name: &str) -> Vec<Value> {
    heard(|heard| heard.events.iter().filter(|(heard, _)| heard == name).map(|(_, payload)| payload.clone()).collect())
}

/// Calls every method without parameters. Each must know what it needs and none may panic; the
/// names of those the open mailbox does not have.
pub fn call_every_method() -> Vec<&'static str> {
    let mut names = waft_core::method_names();
    names.sort_unstable();
    names.dedup();
    let mut missing = Vec::new();
    for name in names {
        let Err(error) = answer(send(name, json!({}))) else { continue };
        let error = error.as_str().map_or_else(|| error.to_string(), str::to_owned);
        assert!(!error.is_empty() && !error.starts_with("内部错误"), "{name}: {error}");
        if error.starts_with("unknown method") {
            missing.push(name);
        }
    }
    missing
}

/// The fictional mailbox, which every test of a file uses (the mail code opens once per process),
/// one at a time.
pub fn mailbox() -> MutexGuard<'static, ()> {
    static OPEN: Once = Once::new();
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    OPEN.call_once(|| {
        let folder = tempfile::tempdir().unwrap().keep();
        assert_eq!(start(&options(&folder, true).to_string()), None);
    });
    turn
}

pub fn threads(role: &str) -> Vec<Value> {
    call("list_threads", json!({ "query": { "folderRole": role } })).as_array().unwrap().clone()
}

pub fn subjects(role: &str) -> Vec<String> {
    threads(role).iter().map(|thread| text(&thread["subject"])).collect()
}

#[track_caller]
pub fn thread(role: &str, subject: &str) -> Value {
    let found = threads(role).into_iter().find(|thread| text(&thread["subject"]).contains(subject));
    found.unwrap_or_else(|| panic!("no conversation about {subject} in {role}: {:?}", subjects(role)))
}

#[track_caller]
pub fn text(value: &Value) -> String {
    value.as_str().unwrap_or_else(|| panic!("not a string: {value}")).to_owned()
}

/// The last message of a conversation, with its body.
#[track_caller]
pub fn letter(thread: &Value) -> (Value, Value) {
    let spam = thread["isSpam"].as_bool().unwrap();
    let detail = call("get_thread_detail", json!({ "threadId": thread["id"], "spam": spam }));
    let message = detail["messages"].as_array().unwrap().last().unwrap().clone();
    let body = call("load_message_body", json!({ "messageId": message["id"], "bodyVersion": message["bodyVersion"] }));
    (message, body)
}

pub fn prepared(html: &Value, show_remote_images: bool) -> Value {
    call("prepare_mail_html", json!({ "html": html, "showRemoteImages": show_remote_images, "blockTrackers": true }))
}
