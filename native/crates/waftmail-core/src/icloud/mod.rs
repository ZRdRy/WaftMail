//! iCloud sync: a reader's Macs, iPhones and iPads share their mailboxes (with the sign-ins),
//! mail settings, templates, to-dos, put-off conversations and AI services. The mail itself is on
//! the mail server, where every device gets it.
//!
//! What is shared lies on a few "shelves" in iCloud's key-value store (parts.rs says what is on
//! each). A device keeps its own copy of every shelf, notes in it what the reader changed, and
//! joins it with the one in iCloud, entry by entry; the later change wins (shelf.rs). One such
//! round is in round.rs. Everything is sealed before it leaves the device, with a key that only
//! iCloud Keychain carries to the reader's other devices (seal.rs).
//!
//! This file runs the rounds: a moment after something changed here or arrived from another
//! device, and every few minutes. What a round changed on this device is announced with the events
//! such a change always has, and the status with [`ICLOUD_CHANGED`].

use std::cell::Cell;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{Emitter, Manager};
use tokio::sync::Notify;
use tokio::time::timeout;

use crate::api::{Core, Error, Result};
use crate::events::DATA_CHANGED;
use round::{Applied, Contents, Device, Look, Memory, Outcome};
use store::{AppSecrets, Cloud, KeyRing, Service};

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
mod parts;
mod round;
mod seal;
mod shelf;
mod store;
#[cfg(test)]
mod tests;

/// `waftmail://icloud-changed`: [`Core::icloud_status`] says something new.
pub const ICLOUD_CHANGED: &str = "waftmail://icloud-changed";
/// `waftmail://templates-changed`: the mail templates (`ui.composeTemplates.v1`) came from another
/// device: read them again.
pub const TEMPLATES_CHANGED: &str = "waftmail://templates-changed";

/// A round starts when nothing has changed for this long,
const SETTLED: Duration = Duration::from_secs(2);
/// but does not wait longer than this.
const AT_THE_LATEST: Duration = Duration::from_secs(15);
/// When something waits for a letter, this long after mail came.
const MAIL_SETTLED: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(300);
/// iCloud Keychain brings a key without a word. While one is awaited, look this often,
const KEY_EVERY: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });
/// but only so many times: a keychain that is off never brings it.
const KEY_LOOKS: u32 = 40;
/// For so long after sync was turned on, this device may not be told of what is new in iCloud
/// ([`Cloud::fetch`]). While Waft is in front, it then asks,
const NEW_FOR: Duration = Duration::from_secs(15 * 60);
/// this often.
const ASK_EVERY: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 20 });
/// Later it asks when Waft comes to the front, but not again within this time.
const ASK_AGAIN: Duration = Duration::from_secs(300);
/// How long turning sync on waits for what may be in iCloud already.
const FIRST_DOWNLOAD: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ICloudAccess {
    /// Not on this system, or this copy of Waft was not made with iCloud.
    #[default]
    Unsupported,
    /// The device is not signed in to iCloud.
    SignedOut,
    Ready,
}

/// Why sync waits for the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ICloudHold {
    /// The key hasn't come: iCloud Keychain needs a moment, or is off on one of the devices.
    Key,
    /// What was in iCloud is gone. [`Core::upload_to_icloud`] puts it there again.
    Emptied,
}

/// A device that syncs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ICloudDevice {
    pub name: String,
    /// `mac`, `iphone` or `ipad`.
    pub kind: String,
    /// The day it last synced, in milliseconds since the epoch.
    pub last_seen: i64,
    pub this_device: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ICloudStatus {
    pub access: ICloudAccess,
    pub on: bool,
    pub last_synced_at: Option<i64>,
    pub hold: Option<ICloudHold>,
    pub issue: Option<String>,
    /// The addresses of the mailboxes in iCloud, and the devices. Also known before sync is
    /// turned on, for the offer to bring them here.
    pub mailboxes: Vec<String>,
    pub devices: Vec<ICloudDevice>,
    /// Too long for iCloud, so only on the device they were written on: templates by name,
    /// signatures by the address of their mailbox.
    pub long_templates: Vec<String>,
    pub long_signatures: Vec<String>,
}

/// iCloud as this system offers it.
struct Platform {
    cloud: Box<dyn Cloud>,
    ring: Box<dyn KeyRing>,
}

fn platform() -> Option<Platform> {
    #[cfg(feature = "test-icloud")]
    if let Some(folder) = store::Folder::named() {
        return Some(Platform { cloud: Box::new(folder.clone()), ring: Box::new(folder) });
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    return apple::platform();
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    None
}

/// What the reader's other devices call this one, and its kind: `mac`, `iphone` or `ipad`.
#[derive(Clone)]
struct ThisDevice {
    name: String,
    kind: String,
}

#[derive(Clone, Default, PartialEq)]
struct Live {
    on: bool,
    last_synced_at: Option<i64>,
    hold: Option<ICloudHold>,
    issue: Option<String>,
    contents: Contents,
}

pub(crate) struct ICloud {
    platform: Option<Platform>,
    device: ThisDevice,
    live: Mutex<Live>,
    changed: Notify,
    /// Something of another device came.
    arrived: Notify,
    /// Until when this device may not be told of what is new, and when it asked last.
    new_until: Mutex<Option<Instant>>,
    asked: Mutex<Option<Instant>>,
    joined: Notify,
    /// Something waits for a letter this device doesn't have yet, and mail came.
    waiting: AtomicBool,
    mail_came: Notify,
    account_changed: AtomicBool,
    one_at_a_time: Mutex<()>,
}

thread_local! {
    /// This thread is in a round: what it writes to the database is no change by the reader.
    static IN_ROUND: Cell<bool> = const { Cell::new(false) };
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Something changed that sync carries, in a table it doesn't watch.
pub(crate) fn touched(app: &tauri::AppHandle) {
    if let Some(icloud) = app.try_state::<Arc<ICloud>>() {
        icloud.changed.notify_one();
    }
}

/// Starts sync for this data directory, if this system has iCloud. Called with the mail code.
pub(crate) fn start(core: &Core) {
    start_with(core, platform());
}

fn start_with(core: &Core, platform: Option<Platform>) {
    let told = core.host().try_state::<ThisDevice>().map(|device| device.inner().clone());
    let icloud = Arc::new(ICloud {
        platform,
        device: told.unwrap_or_else(|| ThisDevice { name: default_name(), kind: round::MAC.into() }),
        live: Mutex::default(),
        changed: Notify::new(),
        arrived: Notify::new(),
        new_until: Mutex::default(),
        asked: Mutex::default(),
        joined: Notify::new(),
        waiting: AtomicBool::new(false),
        mail_came: Notify::new(),
        account_changed: AtomicBool::new(false),
        one_at_a_time: Mutex::default(),
    });
    if !core.host().manage(icloud.clone()) {
        return;
    }
    let Some(platform) = &icloud.platform else { return };
    if let Ok(memory) = Memory::read(core.database()) {
        lock(&icloud.live).on = memory.on;
        if memory.on {
            icloud.has_joined(Duration::from_millis(now().saturating_sub(memory.joined_at).try_into().unwrap_or(0)));
        }
    }
    let here = icloud.clone();
    let watching = core.database().watch_synced_tables(move || {
        if !IN_ROUND.get() {
            here.changed.notify_one();
        }
    });
    if let Err(e) = watching {
        tracing::warn!("iCloud sync will not notice changes at once: {e}");
    }
    let elsewhere = icloud.clone();
    platform.cloud.watch(Box::new(move |account_changed| {
        elsewhere.account_changed.fetch_or(account_changed, Ordering::SeqCst);
        elsewhere.arrived.notify_one();
    }));
    let mail = icloud.clone();
    core.host().listen_any(move |name, _| {
        if name == DATA_CHANGED && mail.waiting.load(Ordering::SeqCst) {
            mail.mail_came.notify_one();
        }
    });
    tauri::async_runtime::spawn(ask_at_first(core.clone(), icloud.clone()));
    tauri::async_runtime::spawn(run(core.clone(), icloud));
}

fn default_name() -> String {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    return apple::device_name();
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    "Waft".into()
}

async fn run(core: Core, icloud: Arc<ICloud>) {
    let mut looks = 0;
    loop {
        let (core, now) = (core.clone(), icloud.clone());
        let done = tauri::async_runtime::spawn_blocking(move || now.round(&core, false)).await;
        if let Ok(Err(e)) = done {
            tracing::warn!("iCloud sync: {e}");
        }
        let locked = lock(&icloud.live).hold == Some(ICloudHold::Key);
        looks = if locked { looks + 1 } else { 0 };
        let pause = if (1..=KEY_LOOKS).contains(&looks) { KEY_EVERY } else { EVERY };
        let changed = tokio::select! {
            () = icloud.arrived.notified() => false,
            () = icloud.changed.notified() => true,
            () = icloud.mail_came.notified() => timeout(MAIL_SETTLED, icloud.changed.notified()).await.is_ok(),
            () = tokio::time::sleep(pause) => false,
        };
        if changed {
            // More may come at once; but not for ever.
            let first = Instant::now();
            while first.elapsed() < AT_THE_LATEST && timeout(SETTLED, icloud.changed.notified()).await.is_ok() {}
        }
    }
}

/// While this device may not be told of what is new, it asks for it as long as Waft is in front.
async fn ask_at_first(core: Core, icloud: Arc<ICloud>) {
    loop {
        icloud.joined.notified().await;
        while icloud.may_miss_something() {
            tokio::time::sleep(ASK_EVERY).await;
            if lock(&icloud.live).on && crate::mail_notifications::in_use(core.host()) {
                icloud.ask();
            }
        }
    }
}

impl ICloud {
    /// Sync was turned on this long ago.
    fn has_joined(&self, ago: Duration) {
        *lock(&self.new_until) = NEW_FOR.checked_sub(ago).map(|left| Instant::now() + left);
        self.joined.notify_one();
    }

    /// Whether this device may not be told of what is new in iCloud.
    fn may_miss_something(&self) -> bool {
        lock(&self.new_until).is_some_and(|until| Instant::now() < until)
    }

    /// Has what is new brought here, unless that was asked for not long ago.
    fn ask(&self) {
        let Some(platform) = self.platform.as_ref().filter(|platform| platform.cloud.signed_in()) else { return };
        // While sync is off, someone looks at what there is to turn it on for.
        let pause = if self.may_miss_something() || !lock(&self.live).on { ASK_EVERY } else { ASK_AGAIN };
        let mut asked = lock(&self.asked);
        if asked.is_none_or(|last| last.elapsed() >= pause) {
            *asked = Some(Instant::now());
            platform.cloud.fetch();
        }
    }

    fn platform(&self) -> std::result::Result<&Platform, String> {
        self.platform.as_ref().ok_or_else(|| "这个版本的 Waft 不能使用 iCloud".into())
    }

    fn access(&self) -> ICloudAccess {
        match &self.platform {
            None => ICloudAccess::Unsupported,
            Some(platform) if !platform.cloud.signed_in() => ICloudAccess::SignedOut,
            Some(_) => ICloudAccess::Ready,
        }
    }

    /// Runs `work` with what a round needs, one at a time.
    fn work<T>(&self, core: &Core, work: impl FnOnce(Device) -> std::result::Result<T, String>) -> std::result::Result<T, String> {
        let platform = self.platform()?;
        let _one = lock(&self.one_at_a_time);
        let device = Device {
            db: core.database(),
            cloud: &*platform.cloud,
            ring: &*platform.ring,
            secrets: &AppSecrets,
            name: &self.device.name,
            kind: &self.device.kind,
            now: now(),
        };
        IN_ROUND.set(true);
        let result = work(device);
        IN_ROUND.set(false);
        result
    }

    fn round(&self, core: &Core, start_over: bool) -> std::result::Result<(), String> {
        if self.access() != ICloudAccess::Ready {
            return Ok(());
        }
        // Not while Waft is being replaced by a new version.
        let _running = crate::desktop_update::begin_activity()?;
        let result = self.work(core, |device| {
            core.flush_ui_values().map_err(|e| e.to_string())?;
            if self.account_changed.swap(false, Ordering::SeqCst) {
                round::account_changed(device.db)?;
            }
            Ok(match round::round(device, start_over)? {
                Outcome::Off | Outcome::Erased => (None, Some(round::look(device.cloud, device.ring)?)),
                outcome => (Some(outcome), None),
            })
        });
        let mut live = lock(&self.live).clone();
        live.issue = None;
        let mut applied = None;
        match &result {
            Ok((Some(outcome), _)) => {
                live.on = true;
                live.hold = match outcome {
                    Outcome::Locked => Some(ICloudHold::Key),
                    Outcome::Emptied => Some(ICloudHold::Emptied),
                    _ => None,
                };
                if let Outcome::Synced(synced) = outcome {
                    live.contents = synced.contents.clone();
                    live.last_synced_at = Some(now());
                    self.waiting.store(synced.waiting, Ordering::SeqCst);
                    applied = Some(synced.applied.clone());
                }
            }
            Ok((None, look)) => {
                let locked = look == &Some(Look::Locked);
                live = Live { hold: locked.then_some(ICloudHold::Key), ..Live::default() };
                if let Some(Look::Contents(contents)) = look {
                    live.contents = contents.clone();
                }
                self.waiting.store(false, Ordering::SeqCst);
            }
            Err(e) => live.issue = Some(e.clone()),
        }
        self.show(core, live);
        if let Some(applied) = applied {
            tell(core, &applied);
        }
        result.map(|_| ())
    }

    fn show(&self, core: &Core, live: Live) {
        let changed = std::mem::replace(&mut *lock(&self.live), live.clone()) != live;
        if changed {
            let _ = core.host().emit(ICLOUD_CHANGED, ());
        }
    }

    /// Whether another device's shelves have arrived.
    fn has_something(&self) -> bool {
        let found = self.platform().and_then(|platform| round::look(&*platform.cloud, &*platform.ring));
        found.is_ok_and(|look| look != Look::Nothing)
    }
}

/// Lets the interface and the mail code know what a round changed.
fn tell(core: &Core, applied: &Applied) {
    let (app, db) = (core.host(), core.database());
    if applied.mailboxes || applied.settings || !applied.signed_in.is_empty() {
        let _ = app.emit(crate::webdav::ACCOUNT_SYNC_CHANGED, true);
    }
    if applied.templates {
        let _ = app.emit(TEMPLATES_CHANGED, ());
    }
    if applied.todos {
        core.announce_todos_changed();
    }
    for service in &applied.services {
        match service {
            Service::Assistant | Service::Translation => _ = app.emit("waftmail://ai-config-changed", ()),
            Service::Decision => crate::decision::config_changed(app, db),
        }
    }
    if applied.settings || applied.services.contains(&Service::Assistant) {
        crate::todos::wake_auto_scan();
    }
    if applied.later || applied.services.contains(&Service::Decision) {
        let _ = app.emit(DATA_CHANGED, ());
    }
    let mut accounts = applied.added.clone();
    accounts.extend(applied.signed_in.iter().filter(|id| !applied.added.contains(id)).cloned());
    if accounts.is_empty() || !core.mail_started() {
        return;
    }
    let core = core.clone();
    tauri::async_runtime::spawn(async move {
        retire_sample(&core).await;
        for id in accounts {
            // What goes wrong is in the account's own status.
            let _ = crate::mail::sync::sync_account_now(core.host(), core.database(), &id).await;
        }
    });
}

/// The sample mailbox goes once there is a real one, as when one is added by hand.
async fn retire_sample(core: &Core) {
    let mut held = Vec::new();
    for id in core.database().demo_account_ids().unwrap_or_default() {
        held.push(crate::mail::sync::account_lock(&id).await);
    }
    match crate::commands::retire_demo_mailbox(core.database(), &core.data_dir().join("attachments")) {
        Ok(true) => _ = core.host().emit(DATA_CHANGED, ()),
        Ok(false) => {}
        Err(e) => tracing::error!("移除示例邮箱失败: {e}"),
    }
}

impl Core {
    fn icloud(&self) -> Option<Arc<ICloud>> {
        self.host().try_state::<Arc<ICloud>>().map(|icloud| icloud.inner().clone())
    }

    /// Where iCloud sync stands, as of the last round.
    pub fn icloud_status(&self) -> ICloudStatus {
        let Some(icloud) = self.icloud() else { return ICloudStatus::default() };
        let live = lock(&icloud.live).clone();
        let known = live.contents.devices.into_iter().map(|device| ICloudDevice {
            name: device.name,
            kind: device.kind,
            last_seen: device.day * 86_400_000,
            this_device: device.this_one,
        });
        ICloudStatus {
            access: icloud.access(),
            on: live.on,
            last_synced_at: live.last_synced_at,
            hold: live.hold,
            issue: live.issue,
            mailboxes: live.contents.mailboxes,
            devices: known.collect(),
            long_templates: live.contents.long_templates,
            long_signatures: live.contents.long_signatures,
        }
    }

    /// What the reader's other devices call this one, and its kind: `iphone` or `ipad`. The app says
    /// so before [`Core::start_mail`]; a Mac's name is known.
    pub fn set_icloud_device(&self, name: &str, kind: &str) {
        self.host().manage(ThisDevice { name: name.to_owned(), kind: kind.to_owned() });
    }

    /// Turns sync on: this device takes over what is in iCloud and adds what it has. What the
    /// other devices agreed on wins over what is different here.
    pub fn turn_on_icloud(&self) -> impl Future<Output = Result<ICloudStatus>> + Send + 'static {
        self.with_icloud(|core, icloud| {
            if icloud.access() == ICloudAccess::SignedOut {
                return Err("这台设备还没有登录 iCloud".into());
            }
            // On a new device iCloud's contents take a moment to arrive. Starting before they do
            // would do no harm, but it would look as if there were nothing.
            let platform = icloud.platform()?;
            let first = Instant::now();
            platform.cloud.fetch();
            while !icloud.has_something() && first.elapsed() < FIRST_DOWNLOAD {
                std::thread::sleep(Duration::from_millis(250));
            }
            icloud.work(core, round::turn_on)?;
            icloud.has_joined(Duration::ZERO);
            icloud.round(core, false)
        })
    }

    /// Turns sync off on this device, which keeps what it has. With `erase`, everything Waft has
    /// in iCloud is deleted and sync goes off on every device; they too keep what they have.
    pub fn turn_off_icloud(&self, erase: bool) -> impl Future<Output = Result<ICloudStatus>> + Send + 'static {
        self.with_icloud(move |core, icloud| {
            icloud.work(core, |device| round::turn_off(device, erase))?;
            icloud.round(core, false)
        })
    }

    /// Puts what this device has into iCloud again, after it was deleted there or when the key to
    /// what is there never came ([`ICloudHold`]).
    pub fn upload_to_icloud(&self) -> impl Future<Output = Result<ICloudStatus>> + Send + 'static {
        self.with_icloud(|core, icloud| icloud.round(core, true))
    }

    /// Syncs now, without waiting for the next round: Waft came to the front, or shows a page
    /// about iCloud.
    pub fn sync_icloud(&self) -> impl Future<Output = Result<ICloudStatus>> + Send + 'static {
        self.with_icloud(|core, icloud| {
            icloud.ask();
            icloud.round(core, false)
        })
    }

    fn with_icloud(
        &self,
        work: impl FnOnce(&Core, &ICloud) -> std::result::Result<(), String> + Send + 'static,
    ) -> impl Future<Output = Result<ICloudStatus>> + Send + 'static {
        let (core, icloud) = (self.clone(), self.icloud());
        let working = tauri::async_runtime::spawn_blocking(move || {
            let icloud = icloud.ok_or("iCloud 同步尚未启动（Core::start_mail）")?;
            work(&core, &icloud)?;
            Ok::<_, String>(core.icloud_status())
        });
        async move { working.await.map_err(|e| Error::from(e.to_string()))?.map_err(Error::from) }
    }

    /// Test builds only: starts sync with a folder in the place of iCloud. Two copies of the app
    /// with the same folder are two devices of one person.
    #[cfg(any(test, feature = "test-icloud"))]
    pub fn start_icloud_in(&self, folder: &std::path::Path) -> Result<()> {
        let folder = store::Folder::new(folder)?;
        start_with(self, Some(Platform { cloud: Box::new(folder.clone()), ring: Box::new(folder) }));
        Ok(())
    }
}
