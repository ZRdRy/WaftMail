//! The running mail code: opened once per process, called by name, heard through one listener.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use waftmail_core::{Core, CredentialStore, MailOptions};
use waftmail_host::async_runtime;

use crate::events;
use crate::methods::{self, Work};
use crate::params::{Answer, Failure, Params};

/// Receives answers and events, on the mail code's own threads (`waft_listener`).
pub type Listener = extern "C" fn(kind: i32, call_id: u64, json: *const u8, length: usize);

/// What `waft_start` is given.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    /// The database, attachments and staged files.
    data_dir: PathBuf,
    /// Where saved attachments and exported mail go.
    files_dir: PathBuf,
    /// The interface language, adopted on the first start with the phone's other defaults.
    #[serde(default)]
    language: String,
    /// The fictional mailbox (feature `demo`).
    #[serde(default)]
    demo: bool,
    /// `null` keeps passwords in this process only.
    #[serde(default)]
    keychain_service: Option<String>,
    #[serde(default = "yes")]
    background_sync: bool,
    /// What the reader's other devices call this one, and its kind: `iphone` or `ipad`.
    #[serde(default)]
    device_name: String,
    #[serde(default)]
    device_kind: String,
}

fn yes() -> bool {
    true
}

pub struct Bridge {
    pub core: Core,
    listener: Listener,
    #[cfg(feature = "demo")]
    pub demo: Option<crate::demo::Demo>,
}

static BRIDGE: OnceLock<Arc<Bridge>> = OnceLock::new();

/// Why the mailbox could not be opened.
pub fn issue(stage: &str, detail: impl std::fmt::Display) -> Value {
    json!({ "stage": stage, "detail": detail.to_string() })
}

pub fn start(options: &[u8], listener: Option<Listener>) -> Result<(), Value> {
    // One start at a time; after a failed one the app may try again.
    static STARTING: Mutex<()> = Mutex::new(());
    let _starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    if BRIDGE.get().is_some() {
        return Err(issue("options", "the mail code is already running in this process"));
    }
    let listener = listener.ok_or_else(|| issue("options", "no listener"))?;
    let options: Options = serde_json::from_slice(options).map_err(|e| issue("options", e))?;
    if options.demo && !cfg!(feature = "demo") {
        return Err(issue("options", "this build has no demo mailbox"));
    }

    let core = Core::open_at_startup(&options.data_dir).map_err(|e| issue(e.stage, e.detail))?;
    core.follow_moved_files().map_err(|e| issue("attachments", e))?;
    core.set_downloads_dir(Some(options.files_dir));
    core.set_url_opener(Some(Arc::new(move |url: &str| {
        send(listener, crate::EVENT, 0, &events::event(events::OPEN_URL, json!({ "url": url })));
        Ok(())
    })));
    core.set_file_opener(Some(Arc::new(move |path: &std::path::Path| {
        send(listener, crate::EVENT, 0, &events::event(events::OPEN_FILE, json!({ "path": path })));
        Ok(())
    })));
    // A mailbox that has a language was started before, and keeps what was chosen since.
    if !options.language.is_empty() && core.settings().is_ok_and(|settings| settings.language.is_empty()) {
        core.update_settings(|settings| {
            settings.language = options.language;
            // The app offers to take a message back for that long.
            settings.send_delay_seconds = 10;
            // iOS itself hides what a notification says while the phone is locked.
            settings.show_notification_details = true;
        })
        .map_err(|e| issue("settings", e))?;
    }
    core.subscribe(move |event| send(listener, crate::EVENT, 0, &events::encode(event))).forever();

    #[cfg(feature = "demo")]
    if options.demo {
        let demo = crate::demo::Demo::open(&core, &options.device_kind).map_err(|e| issue("demo", e.0))?;
        let _ = BRIDGE.set(Arc::new(Bridge { core, listener, demo: Some(demo) }));
        return Ok(());
    }

    let credentials = match options.keychain_service {
        Some(service) => CredentialStore::Keychain { service },
        None => CredentialStore::Memory,
    };
    let bridge = Arc::new(Bridge {
        core,
        listener,
        #[cfg(feature = "demo")]
        demo: None,
    });
    let background_sync = options.background_sync;
    if !options.device_name.is_empty() {
        bridge.core.set_icloud_device(&options.device_name, &options.device_kind);
    }
    bridge
        .core
        .start_mail(MailOptions { credentials: credentials.clone(), background_sync, deliver_outbox: true })
        .and_then(|()| bridge.core.start_account_sync(credentials, background_sync))
        .map_err(|e| issue("mail", e))?;
    let core = bridge.core.clone();
    async_runtime::spawn(async move {
        // The first pages come first.
        tokio::time::sleep(Duration::from_secs(8)).await;
        // Files left behind only take up space, and the next start tries again.
        let _ = core.sweep_files().await;
    });
    let _ = BRIDGE.set(bridge);
    Ok(())
}

/// Hands `value` to the listener.
fn send(listener: Listener, kind: i32, call_id: u64, value: &Value) {
    let json = value.to_string();
    listener(kind, call_id, json.as_ptr(), json.len());
}

/// Runs one call on the mail code's runtime and answers it, also when it panics.
pub fn call(call_id: u64, method: String, params: Vec<u8>) {
    // Without a start there is no listener to answer.
    let Some(bridge) = BRIDGE.get().cloned() else { return };
    async_runtime::spawn(async move {
        let listener = bridge.listener;
        let answer = answer(bridge, call_id, method, params).await;
        match answer {
            Ok(value) => send(listener, crate::RESULT, call_id, &value),
            Err(Failure(value)) => send(listener, crate::ERROR, call_id, &value),
        }
    });
}

async fn answer(bridge: Arc<Bridge>, call_id: u64, method: String, params: Vec<u8>) -> Answer {
    let params = Params::parse(&params)?;
    let work = methods::find(&method, &bridge).ok_or_else(|| format!("unknown method: {method}"))?;
    run(bridge, call_id, work, params).await
}

async fn run(bridge: Arc<Bridge>, call_id: u64, work: Work, params: Params) -> Answer {
    let listener = bridge.listener;
    // A task of its own each time: a panic ends the task, and is this call's error.
    let answer = match work {
        Work::Now(run) => {
            let bridge = bridge.clone();
            async_runtime::spawn_blocking(move || run(&bridge.core, &params)).await
        }
        Work::Later(run) => {
            let bridge = bridge.clone();
            async_runtime::spawn(async move { run(&bridge.core, &params)?.await }).await
        }
        Work::Written(run) => {
            let bridge = bridge.clone();
            let so_far = Mutex::new(String::new());
            let on_text = Arc::new(move |piece: &str| {
                let mut text = so_far.lock().unwrap_or_else(|e| e.into_inner());
                text.push_str(piece);
                send(listener, crate::PARTIAL, call_id, &Value::String(text.clone()));
            });
            async_runtime::spawn(async move { run(&bridge.core, &params, on_text)?.await }).await
        }
    };
    let answer = answer.map_err(|panic| Failure::from(format!("内部错误：{panic}")))?;
    #[cfg(feature = "demo")]
    if bridge.demo.is_some() {
        // Ends before the answer, so that the caller reads what its change did.
        let _ = async_runtime::spawn_blocking(move || bridge.demo.as_ref().map(|demo| demo.after_call(&bridge.core))).await;
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn nobody(_: i32, _: u64, _: *const u8, _: usize) {}

    #[test]
    fn a_panic_is_the_error_of_its_call() {
        let folder = tempfile::tempdir().unwrap();
        let bridge = Arc::new(Bridge {
            core: Core::open(folder.path()).unwrap(),
            listener: nobody,
            #[cfg(feature = "demo")]
            demo: None,
        });
        let panics = [
            Work::Now(|_, _| panic!("in the work")),
            Work::Later(|_, _| panic!("in the work")),
            Work::Later(|_, _| Ok(Box::pin(async { panic!("in the work") }))),
            Work::Written(|_, _, _| Ok(Box::pin(async { panic!("in the work") }))),
        ];
        for work in panics {
            let Err(Failure(error)) = async_runtime::block_on(run(bridge.clone(), 1, work, Params::default())) else {
                panic!("a panic has no result");
            };
            let error = error.as_str().unwrap();
            assert!(error.starts_with("内部错误：") && error.contains("in the work"), "{error}");
        }
    }
}
