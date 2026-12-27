//! One round of iCloud sync on this device: read the shelves, note what changed here, take over
//! what changed elsewhere, write back what iCloud doesn't have yet.
//!
//! A round can be cut off anywhere. What it takes over and what it remembers are written in one
//! transaction; what it has not put into iCloud by then, the next round finds missing there.

use std::collections::{BTreeMap, BTreeSet};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use super::parts::{self, turn, DeviceEntry, Devices, Kept, Later, Login, Mailboxes, Part, Services, Settings, Templates, Todos};
use super::seal::{self, CloudKey};
use super::shelf::{self, Pen, Shelf};
use super::store::{Cloud, KeyRing, Secrets, Service};
use crate::credentials::AccountSecret;
use crate::db::{icloud as store, Database};
use crate::models::{Account, AuthMethod};

/// The row of `kv_settings` with what this device remembers.
const MEMORY: &str = "icloud_sync_v1";
const SETTINGS: &str = "settings";
const MAILBOXES: &str = "mailboxes";
const TEMPLATES: &str = "templates";
const TODOS: &str = "todos";
const LATER: &str = "later";
const AI: &str = "ai";
const DEVICES: &str = "devices";
/// The shelves, and how many bytes each may take of iCloud's 1 MB.
const SHELVES: [(&str, usize); 7] = [
    (SETTINGS, 60_000),
    (MAILBOXES, 300_000),
    (TEMPLATES, 250_000),
    (TODOS, 150_000),
    (LATER, 50_000),
    (AI, 20_000),
    (DEVICES, 20_000),
];
/// Says when the reader deleted everything from iCloud: every device then turns sync off.
const ERASED: &str = "v1.erased";
const DAY_MS: i64 = 86_400_000;
/// The kind of a device that is no iPhone or iPad.
pub(crate) const MAC: &str = "mac";
/// How often "last synced" is written down when nothing else is.
const NOTED_EVERY_MS: i64 = 10 * 60_000;

fn stored_as(name: &str) -> String {
    format!("v1.{name}")
}

/// What a round works with.
#[derive(Clone, Copy)]
pub(crate) struct Device<'a> {
    pub db: &'a Database,
    pub cloud: &'a dyn Cloud,
    pub ring: &'a dyn KeyRing,
    pub secrets: &'a dyn Secrets,
    /// Its name for the reader ("Mac mini"), and `mac`, `iphone` or `ipad`.
    pub name: &'a str,
    pub kind: &'a str,
    pub now: i64,
}

/// What this device remembers between rounds.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Memory {
    pub on: bool,
    device: String,
    pub joined_at: i64,
    pub last_synced_at: Option<i64>,
    /// iCloud has had our data for a while. If there is none now, it was deleted, or this is
    /// another Apple account.
    found: bool,
    /// `held` is sealed with this key: there are passwords on the shelves.
    key: Option<String>,
    held: Option<String>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Held {
    kept: BTreeMap<String, Kept>,
    /// The mailboxes the reader removed from this device.
    left: BTreeSet<String>,
    /// The sign-in from iCloud that was tried last for a mailbox, by when it was put there.
    tried: BTreeMap<String, i64>,
}

const HELD: &str = "held";

impl Memory {
    pub fn read(db: &Database) -> Result<Self, String> {
        Ok(db.stored_json(MEMORY)?.and_then(|stored| serde_json::from_value(stored).ok()).unwrap_or_default())
    }

    fn save(&self, conn: &rusqlite::Connection) -> Result<(), String> {
        store::store_json(conn, MEMORY, &serde_json::to_value(self).map_err(|e| e.to_string())?)
    }

    /// Sync is off, and nothing but the name of this device is remembered.
    fn off(self) -> Self {
        Self { device: self.device, ..Self::default() }
    }

    fn held(&self, keys: &[CloudKey]) -> Option<Held> {
        let key = keys.iter().find(|key| Some(key.id()) == self.key)?;
        let sealed = BASE64.decode(self.held.as_ref()?).ok()?;
        serde_json::from_slice(&seal::open(key, HELD, &sealed)?).ok()
    }

    fn hold(&mut self, held: &Held, key: &CloudKey) -> Result<(), String> {
        let plain = Zeroizing::new(serde_json::to_vec(held).map_err(|e| e.to_string())?);
        self.held = Some(BASE64.encode(seal::seal(key, HELD, &plain)?));
        self.key = Some(key.id());
        Ok(())
    }
}

/// What iCloud has.
struct Found {
    /// The shelves that could be read, each with the key it is sealed with.
    shelves: BTreeMap<&'static str, (Shelf, CloudKey)>,
    /// There is a shelf whose key hasn't come to this device yet.
    locked: bool,
    empty: bool,
}

impl Found {
    fn read(stored: &BTreeMap<String, Vec<u8>>, keys: &[CloudKey]) -> Self {
        let mut found = Self { shelves: BTreeMap::new(), locked: false, empty: true };
        for (name, _) in SHELVES {
            let place = stored_as(name);
            // What is damaged counts as missing: the devices write it again from their copies.
            let Some((id, sealed)) = stored.get(&place).and_then(|sealed| Some((seal::key_id(sealed)?, sealed))) else { continue };
            found.empty = false;
            let Some(key) = keys.iter().find(|key| key.id() == id) else {
                found.locked = true;
                continue;
            };
            if let Some(shelf) = seal::open(key, &place, sealed).and_then(|plain| serde_json::from_slice(&plain).ok()) {
                found.shelves.insert(name, (shelf, key.clone()));
            }
        }
        found
    }

    fn shelf(&self, name: &str) -> Option<&Shelf> {
        self.shelves.get(name).map(|(shelf, _)| shelf)
    }
}

fn erased_at(stored: &BTreeMap<String, Vec<u8>>) -> Option<i64> {
    serde_json::from_slice::<Value>(stored.get(ERASED)?).ok()?["at"].as_i64()
}

fn put(cloud: &dyn Cloud, name: &str, shelf: &Shelf, key: &CloudKey) -> Result<(), String> {
    let plain = Zeroizing::new(serde_json::to_vec(shelf).map_err(|e| e.to_string())?);
    let place = stored_as(name);
    cloud.write(&place, Some(&seal::seal(key, &place, &plain)?))
}

/// What a round changed on this device.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Applied {
    pub settings: bool,
    pub mailboxes: bool,
    /// The accounts that were added, and those that got a sign-in.
    pub added: Vec<String>,
    pub signed_in: Vec<String>,
    pub templates: bool,
    pub todos: bool,
    pub later: bool,
    pub services: Vec<Service>,
}

/// What is in iCloud, for the settings page.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Contents {
    /// The addresses of the mailboxes.
    pub mailboxes: Vec<String>,
    pub devices: Vec<KnownDevice>,
    /// Too long for iCloud: templates by name, and signatures by the address of their mailbox.
    pub long_templates: Vec<String>,
    pub long_signatures: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct KnownDevice {
    pub name: String,
    pub kind: String,
    /// The last day it synced, in days since 1970.
    pub day: i64,
    pub this_one: bool,
}

impl Contents {
    fn of(mailboxes: Option<&Shelf>, devices: Option<&Shelf>, own: &str) -> Self {
        let known = devices.into_iter().flat_map(parts::devices);
        Self {
            mailboxes: mailboxes.into_iter().flat_map(parts::addresses).map(str::to_owned).collect(),
            devices: known
                .map(|(id, entry)| KnownDevice { name: entry.name, kind: entry.kind, day: entry.day, this_one: id == own })
                .collect(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Sync is off on this device.
    Off,
    /// The reader deleted everything from iCloud on another device, so it went off here too.
    Erased,
    /// The key has not come through iCloud Keychain yet.
    Locked,
    /// iCloud had our data and has none now. Nothing is put there again without asking: it may
    /// be another person's account.
    Emptied,
    Synced(Synced),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Synced {
    pub applied: Applied,
    pub contents: Contents,
    /// Something waits for a letter that isn't on this device yet.
    pub waiting: bool,
}

/// What a device finds in iCloud before it joins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Look {
    Nothing,
    /// There is something, but its key has not come through iCloud Keychain yet.
    Locked,
    Contents(Contents),
}

pub(crate) fn look(cloud: &dyn Cloud, ring: &dyn KeyRing) -> Result<Look, String> {
    let found = Found::read(&cloud.read()?, &ring.keys()?);
    Ok(if found.empty {
        Look::Nothing
    } else if found.locked && found.shelf(MAILBOXES).is_none() {
        Look::Locked
    } else {
        Look::Contents(Contents::of(found.shelf(MAILBOXES), found.shelf(DEVICES), ""))
    })
}

/// Sync goes on with the next round, which joins what this device has with what is in iCloud.
pub(crate) fn turn_on(device: Device) -> Result<(), String> {
    let erased = erased_at(&device.cloud.read()?);
    let memory = Memory::read(device.db)?;
    let id = if memory.device.is_empty() { uuid::Uuid::new_v4().to_string() } else { memory.device };
    // After the last time everything was deleted, whatever this device's clock says.
    let joined_at = device.now.max(erased.map_or(0, |at| at + 1));
    let memory = Memory { on: true, device: id, joined_at, ..Memory::default() };
    device.db.in_transaction(|conn| memory.save(conn))
}

/// This device stops syncing and keeps what it has. With `erase` everything goes from iCloud,
/// and every other device stops too.
pub(crate) fn turn_off(device: Device, erase: bool) -> Result<(), String> {
    let memory = Memory::read(device.db)?;
    let stored = device.cloud.read()?;
    if erase {
        // The word to the other devices first: none may write its copy back in between.
        let at = device.now.max(memory.joined_at);
        device.cloud.write(ERASED, Some(json!({ "at": at }).to_string().as_bytes()))?;
        for name in stored.keys().filter(|name| name.starts_with("v1.") && *name != ERASED) {
            device.cloud.write(name, None)?;
        }
        device.ring.forget(true)?;
    } else if let Some((mut shelf, key)) = Found::read(&stored, &device.ring.keys()?).shelves.remove(DEVICES) {
        let pen = Pen { device: &memory.device, now: device.now, joining: false };
        pen.change(&mut shelf, &memory.device, None);
        put(device.cloud, DEVICES, &shelf, &key)?;
    }
    device.cloud.exchange();
    device.db.in_transaction(|conn| memory.off().save(conn))
}

/// The Apple account of this device changed: what is in iCloud now is not what was there.
pub(crate) fn account_changed(db: &Database) -> Result<(), String> {
    let memory = Memory::read(db)?;
    if !memory.on || memory.found {
        return Ok(());
    }
    db.in_transaction(|conn| Memory { found: true, ..memory }.save(conn))
}

/// The sign-ins of this device by account id, and the accounts whose sign-in can't be read now.
fn read_logins(device: Device) -> Result<(BTreeMap<String, AccountSecret>, BTreeSet<String>), String> {
    let (mut logins, mut unreadable) = (BTreeMap::new(), BTreeSet::new());
    for account in device.db.real_accounts()? {
        match device.secrets.login(&account.id) {
            Ok(Some(secret)) => _ = logins.insert(account.id, secret),
            Ok(None) => {}
            Err(_) => _ = unreadable.insert(account.id),
        }
    }
    Ok((logins, unreadable))
}

/// One round. With `start_over`, what this device has goes to iCloud even if everything there is
/// gone, or is something it can't read.
pub(crate) fn round(device: Device, start_over: bool) -> Result<Outcome, String> {
    let mut memory = Memory::read(device.db)?;
    if !memory.on {
        return Ok(Outcome::Off);
    }
    let stored = device.cloud.read()?;
    if erased_at(&stored).is_some_and(|at| at >= memory.joined_at) {
        device.ring.forget(false)?;
        device.db.in_transaction(|conn| memory.off().save(conn))?;
        return Ok(Outcome::Erased);
    }
    let keys = device.ring.keys()?;
    let found = Found::read(&stored, &keys);
    if found.locked && !start_over {
        return Ok(Outcome::Locked);
    }
    if found.empty && memory.found && !start_over {
        return Ok(Outcome::Emptied);
    }
    // Two devices that began at the same moment made a key each: all settle on one of them.
    let in_use = found.shelves.values().map(|(_, key)| key).min_by_key(|key| key.id());
    let key = match in_use.or_else(|| keys.iter().min_by_key(|key| key.id())) {
        Some(key) => key.clone(),
        None => CloudKey::new()?,
    };
    device.ring.keep(&key)?;

    let remembered = memory.held(&keys);
    let mut held = remembered.clone().unwrap_or_default();
    let own_id = memory.device.clone();
    let pen = Pen { device: &own_id, now: device.now, joining: remembered.is_none() };
    let (logins, unreadable) = read_logins(device)?;
    let known: BTreeSet<String> = device.db.real_accounts()?.into_iter().map(|account| account.id).collect();

    let mut synced = Synced::default();
    let accounts = device.db.in_transaction(|conn| {
        let accounts = take_over(conn, device, &pen, &found, &logins, &unreadable, &mut held, &mut synced)?;
        if remembered.as_ref() != Some(&held) {
            memory.hold(&held, &key)?;
            memory.save(conn)?;
        }
        Ok(accounts)
    })?;
    synced.applied.added = accounts.values().filter(|account| !known.contains(&account.id)).map(|account| account.id.clone()).collect();

    // What reaches for the credential store happens outside the transaction.
    let written = held.clone();
    let mut services = Services { db: device.db, secrets: device.secrets, applied: Vec::new() };
    turn(&mut services, &pen, held.kept.entry(AI.into()).or_default(), found.shelf(AI))?;
    synced.applied.services = services.applied;
    synced.applied.signed_in = sign_in(device, &accounts, &logins, &unreadable, &mut held)?;

    synced.contents = Contents::of(kept_shelf(&held, MAILBOXES), kept_shelf(&held, DEVICES), &own_id);
    write_back(device.cloud, &stored, &found, &held, &key, &mut synced.contents)?;
    device.cloud.exchange();

    // Early on, an empty iCloud is one that has not taken what was written yet.
    let has_been_there = memory.found || (!found.empty && device.now - memory.joined_at > DAY_MS);
    let noted = memory.last_synced_at.is_some_and(|at| (0..NOTED_EVERY_MS).contains(&(device.now - at)));
    if held != written || memory.found != has_been_there || !noted {
        if held != written {
            memory.hold(&held, &key)?;
        }
        memory.found = has_been_there;
        memory.last_synced_at = Some(device.now);
        device.db.in_transaction(|conn| memory.save(conn))?;
    }
    Ok(Outcome::Synced(synced))
}

fn kept_shelf<'a>(held: &'a Held, name: &str) -> Option<&'a Shelf> {
    held.kept.get(name).map(|kept| &kept.shelf)
}

/// A round of every shelf that is all in the database. Returns the mailboxes by address.
fn take_over(
    conn: &rusqlite::Connection,
    device: Device,
    pen: &Pen,
    found: &Found,
    logins: &BTreeMap<String, AccountSecret>,
    unreadable: &BTreeSet<String>,
    held: &mut Held,
    synced: &mut Synced,
) -> Result<BTreeMap<String, Account>, String> {
    let now = device.now;
    let Held { kept, left, .. } = held;
    let mut take = |name: &str, part: &mut dyn Part| {
        let turned = turn(part, pen, kept.entry(name.to_owned()).or_default(), found.shelf(name))?;
        synced.waiting |= turned.waiting;
        Ok::<_, String>(turned.changed)
    };
    let applied = &mut synced.applied;
    applied.settings = take(SETTINGS, &mut Settings { conn, now, on_phone: device.kind != MAC })?;
    applied.templates = take(TEMPLATES, &mut Templates { conn })?;

    let others = found.shelf(DEVICES).into_iter().flat_map(parts::devices).filter(|(id, _)| *id != pen.device);
    let elsewhere = others.flat_map(|(_, entry)| entry.mailboxes).collect();
    let mut mailboxes = Mailboxes { conn, now, secrets: logins, unreadable, left, elsewhere, here: BTreeMap::new() };
    applied.mailboxes = take(MAILBOXES, &mut mailboxes)?;
    let accounts = mailboxes.here;

    let here: BTreeMap<String, String> = accounts.iter().map(|(address, account)| (address.clone(), account.id.clone())).collect();
    applied.todos = take(TODOS, &mut Todos { conn, now, here: &here })?;
    applied.later = take(LATER, &mut Later { conn, now, here: &here })?;
    let entry = DeviceEntry {
        name: device.name.to_owned(),
        kind: device.kind.to_owned(),
        day: now / DAY_MS,
        mailboxes: here.into_keys().collect(),
    };
    take(DEVICES, &mut Devices { id: pen.device, entry })?;
    Ok(accounts)
}

/// Gives the mailboxes that have no working sign-in the one from iCloud, each one once: whether
/// it is any good, the next mail check finds out. A mailbox that has none at all gets it again:
/// a device that was restored from a backup has the mailboxes, and may not have the passwords.
/// Returns the accounts that got one.
fn sign_in(
    device: Device,
    accounts: &BTreeMap<String, Account>,
    logins: &BTreeMap<String, AccountSecret>,
    unreadable: &BTreeSet<String>,
    held: &mut Held,
) -> Result<Vec<String>, String> {
    let Held { kept, tried, .. } = held;
    let Some(kept) = kept.get_mut(MAILBOXES) else { return Ok(Vec::new()) };
    let mut signed_in = Vec::new();
    for (address, account) in accounts {
        let key = parts::login_key(address);
        let Some((at, value)) = kept.shelf.get(&key).and_then(|entry| Some((entry.at, entry.value.clone()?))) else { continue };
        let Ok(login) = serde_json::from_value::<Login>(value.clone()) else { continue };
        let own = logins.get(&account.id).and_then(|secret| Login::of(account, secret));
        let works = !account.needs_reauth && own.is_some();
        let refused = own.is_some() && tried.get(address) == Some(&at);
        if works || refused || unreadable.contains(&account.id) || !login.fits(account) {
            continue;
        }
        tried.insert(address.clone(), at);
        // The reader may have signed in this very moment; and the one that was refused is not
        // worth another try.
        let still = device.db.get_account(&account.id)?.is_some_and(|now| now.needs_reauth == account.needs_reauth);
        if !still || own.as_ref() == Some(&login) {
            continue;
        }
        device.secrets.save_login(&account.id, &login.secret())?;
        if account.auth_method == AuthMethod::Password {
            crate::mail::sync::imap_password_accepted(device.db, &account.id)?;
        } else {
            device.db.set_account_reauth(&account.id, false)?;
        }
        kept.seen.insert(key, value);
        signed_in.push(account.id.clone());
    }
    Ok(signed_in)
}

/// Writes every shelf that has something iCloud doesn't have.
fn write_back(
    cloud: &dyn Cloud,
    stored: &BTreeMap<String, Vec<u8>>,
    found: &Found,
    held: &Held,
    key: &CloudKey,
    contents: &mut Contents,
) -> Result<(), String> {
    for (name, limit) in SHELVES {
        let Some(own) = kept_shelf(held, name) else { continue };
        let (fitting, left_out) = shelf::fit(own, limit);
        let there = found.shelves.get(name);
        let news = fitting.iter().any(|(id, entry)| there.is_none_or(|(shelf, _)| shelf.get(id) != Some(entry)));
        if news || there.is_some_and(|(_, sealed_with)| sealed_with != key) {
            put(cloud, name, &fitting, key)?;
        } else if there.is_none() && stored.contains_key(&stored_as(name)) {
            // Damaged, or the reader chose to start over.
            cloud.write(&stored_as(name), None)?;
        }
        for id in left_out {
            if name == TEMPLATES {
                let template = shelf::value(own, &id).and_then(|value| value["name"].as_str());
                contents.long_templates.extend(template.map(str::to_owned));
            } else if let (MAILBOXES, Some(address)) = (name, id.strip_suffix(" signature")) {
                contents.long_signatures.push(address.to_owned());
            }
        }
    }
    Ok(())
}
