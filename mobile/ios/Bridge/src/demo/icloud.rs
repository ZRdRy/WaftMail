//! An iCloud that is not there. The reader's Mac has put the mailboxes of the fixtures into it, so
//! sync brings all of them back to a phone that has none.
//!
//! `demo_icloud` sets how it is found: see [`State`].

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use serde::Deserialize;
use tokio::time::sleep;
use waftmail_core::icloud::{ICloudAccess, ICloudDevice, ICloudHold, ICloudStatus, ICLOUD_CHANGED};
use waftmail_core::{Core, DATA_CHANGED};

use super::letters;
use super::webdav::ACCOUNT_SYNC_CHANGED;
use crate::methods::Work::{Later, Now};
use crate::methods::{Methods, Pending};
use crate::params::{json, Failure, Params};

pub const METHODS: Methods = &[
    ("icloud_status", Now(|core, _| json(status(core)?))),
    ("turn_on_icloud", Later(|core, _| become_later(core, State::On, 1200))),
    ("turn_off_icloud", Later(|core, p| become_later(core, if p.flag("erase")? { State::Nothing } else { State::Off }, 600))),
    ("upload_to_icloud", Later(|core, _| become_later(core, State::On, 900))),
    ("sync_icloud", Later(sync)),
    ("demo_icloud", Now(demo_icloud)),
];

const DAY: i64 = 86_400_000;

/// The reader has one of each: this device, and the one that is not here.
const IPHONE: (&str, &str) = ("iPhone", "iphone");
const IPAD: (&str, &str) = ("iPad", "ipad");
static ON_IPAD: AtomicBool = AtomicBool::new(false);

pub fn open_on(kind: &str) {
    ON_IPAD.store(kind == IPAD.1, Relaxed);
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum State {
    /// The Mac syncs, this phone does not.
    Off,
    On,
    /// No device has put anything there.
    Nothing,
    SignedOut,
    /// This phone syncs, but the key hasn't come.
    Locked,
    /// The key hasn't come, and this phone does not sync yet.
    LockedOff,
    /// This phone syncs, and what was there is gone.
    Emptied,
    /// Some of what was written is too long for iCloud, and the last round went wrong.
    Trouble,
}

struct Cloud {
    state: State,
    synced_at: i64,
}

fn cloud() -> MutexGuard<'static, Cloud> {
    static CLOUD: LazyLock<Mutex<Cloud>> = LazyLock::new(|| Mutex::new(Cloud { state: State::Off, synced_at: 0 }));
    CLOUD.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn status(core: &Core) -> Result<ICloudStatus, Failure> {
    let Cloud { state, synced_at } = *cloud();
    let on = matches!(state, State::On | State::Locked | State::Emptied | State::Trouble);
    let readable = matches!(state, State::On | State::Off | State::Trouble);
    let trouble = state == State::Trouble;
    let mut mailboxes = if readable { letters::addresses()? } else { Vec::new() };
    if on && readable {
        let here = core.list_accounts()?.into_iter().map(|account| account.email);
        mailboxes.extend(here.filter(|email| !letters::addresses().is_ok_and(|known| known.contains(email))));
    }
    let device = |(name, kind): (&str, &str), days: i64| ICloudDevice {
        name: name.to_owned(),
        kind: kind.to_owned(),
        last_seen: (now() / DAY - days) * DAY,
        this_device: false,
    };
    let mut devices = Vec::new();
    if readable {
        let (here, elsewhere) = if ON_IPAD.load(Relaxed) { (IPAD, IPHONE) } else { (IPHONE, IPAD) };
        devices.extend([device(("MacBook Air", "mac"), 0), device(elsewhere, 3)]);
        if on {
            devices.insert(0, ICloudDevice { this_device: true, ..device(here, 0) });
        }
    }
    Ok(ICloudStatus {
        access: if state == State::SignedOut { ICloudAccess::SignedOut } else { ICloudAccess::Ready },
        on,
        last_synced_at: on.then_some(synced_at),
        hold: match state {
            State::Locked | State::LockedOff => Some(ICloudHold::Key),
            State::Emptied => Some(ICloudHold::Emptied),
            _ => None,
        },
        issue: trouble.then(|| "无法使用 iCloud 钥匙串（-25308）".to_owned()),
        mailboxes,
        devices,
        long_templates: if trouble { vec!["季度回顾".into()] } else { Vec::new() },
        long_signatures: if trouble { vec!["yuan@studio.example".into()] } else { Vec::new() },
    })
}

/// Changes how sync stands after as long as that takes, and says so. A phone without a mailbox
/// that joins gets all of them.
fn become_later(core: &Core, state: State, after: u64) -> Result<Pending, Failure> {
    let core = core.clone();
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(after)).await;
        *cloud() = Cloud { state, synced_at: now() };
        if state == State::On && core.list_accounts()?.is_empty() {
            letters::fill(&core)?;
            core.announce_sample(ACCOUNT_SYNC_CHANGED, true);
            core.announce_sample(DATA_CHANGED, ());
        }
        core.announce_sample(ICLOUD_CHANGED, ());
        json(status(&core)?)
    }))
}

fn sync(core: &Core, _: &Params) -> Result<Pending, Failure> {
    let core = core.clone();
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(300)).await;
        {
            let mut cloud = cloud();
            if cloud.state == State::On {
                cloud.synced_at = now();
            }
        }
        json(status(&core)?)
    }))
}

fn demo_icloud(core: &Core, p: &Params) -> Result<serde_json::Value, Failure> {
    *cloud() = Cloud { state: p.get("state")?, synced_at: now() - 25 * 60_000 };
    core.announce_sample(ICLOUD_CHANGED, ());
    json(())
}
