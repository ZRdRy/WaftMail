//! What goes to iCloud, shelf by shelf: how this device's values are read, and how those of
//! another device are taken over.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::shelf::{self, Entry, Origin, Pen, Shelf, Values};
use super::store::{Secrets, Service};
use crate::account_sync::native::{mailbox_account, mailbox_profile};
use crate::credentials::{local_ai, AccountSecret};
use crate::db::icloud as store;
use crate::db::Database;
use crate::models::{Account, AiConfig, AppSettings, AuthMethod, TranslationConfig};

const DAY_MS: i64 = 86_400_000;

fn to_json(value: &impl Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// What this device keeps of a shelf between two rounds.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Kept {
    /// What the devices agreed on so far.
    pub shelf: Shelf,
    /// What this device had at the end of the last round.
    pub seen: Values,
}

/// An entry of the shelf that this device has another value for, or none.
pub(crate) struct Wanted<'a> {
    pub key: &'a str,
    /// `None`: it was removed.
    pub value: Option<&'a Value>,
    pub at: i64,
}

pub(crate) trait Part {
    /// This device's values now.
    fn collect(&mut self, kept: &Kept) -> Result<Values, String>;

    fn origin(&self, _key: &str, _value: &Value) -> Origin {
        Origin::Set
    }

    /// Whether the reader took away what was here at the last round and isn't any more.
    fn removed(&self, _key: &str, _before: &Value) -> bool {
        false
    }

    /// Puts the shelf in order once the copies of all devices are joined.
    fn settle(&mut self, _shelf: &mut Shelf, _local: &Values, _pen: &Pen) -> Result<(), String> {
        Ok(())
    }

    /// Whether an entry needs no keeping any more.
    fn over(&self, _key: &str, _entry: &Entry) -> bool {
        false
    }

    /// Takes over what it can. What it can't yet is wanted again in the next round.
    fn apply(&mut self, wanted: &[Wanted]) -> Result<(), String>;

    /// Whether an entry this device doesn't have may only be early: its letter is still to come.
    fn waits(&self, _key: &str) -> bool {
        false
    }
}

pub(crate) struct Turn {
    /// Something of this device was changed.
    pub changed: bool,
    /// Something waits for its letter.
    pub waiting: bool,
}

/// One round of a shelf: notes what changed here, joins the copy of iCloud, and takes over what
/// changed elsewhere.
pub(crate) fn turn(part: &mut dyn Part, pen: &Pen, kept: &mut Kept, cloud: Option<&Shelf>) -> Result<Turn, String> {
    let local = part.collect(kept)?;
    pen.note(&mut kept.shelf, &kept.seen, &local, |k, v| part.origin(k, v), |k, v| part.removed(k, v));
    if let Some(cloud) = cloud {
        shelf::merge(&mut kept.shelf, cloud);
    }
    part.settle(&mut kept.shelf, &local, pen)?;
    shelf::prune(&mut kept.shelf, pen.now, |k, e| part.over(k, e));
    let wanted: Vec<Wanted> = kept
        .shelf
        .iter()
        .filter(|(key, entry)| entry.value.as_ref() != local.get(*key))
        .map(|(key, entry)| Wanted { key, value: entry.value.as_ref(), at: entry.at })
        .collect();
    if wanted.is_empty() {
        kept.seen = local;
        return Ok(Turn { changed: false, waiting: false });
    }
    part.apply(&wanted)?;
    let after = part.collect(kept)?;
    let waiting = wanted.iter().any(|one| one.value.is_some() && !after.contains_key(one.key) && part.waits(one.key));
    let changed = after != local;
    kept.seen = after;
    Ok(Turn { changed, waiting })
}

// Settings

/// The settings that are the reader's, not the device's: the language, the look, notifications,
/// what is downloaded and how the network is reached stay with each device.
const SETTINGS: [&str; 12] = [
    "shortcutPreset",
    "blockRemoteImages",
    "blockTrackers",
    "darkenMessages",
    "sendDelaySeconds",
    "markReadOnOpen",
    "archiveAfterReply",
    "confirmBeforeTrash",
    "aiReply",
    "autoExtractTodos",
    "todoScanHours",
    "todoRules",
];
/// The senders whose pictures are always loaded: `pictures <address>`.
const PICTURES: &str = "pictures ";
const PICTURES_MAX: usize = 500;

pub(crate) struct Settings<'a> {
    pub conn: &'a Connection,
    pub now: i64,
    /// The iPhone app starts with 10 seconds to take a message back, the Mac app with none.
    pub on_phone: bool,
}

impl Part for Settings<'_> {
    fn collect(&mut self, _kept: &Kept) -> Result<Values, String> {
        let settings = to_json(&store::settings(self.conn)?)?;
        let mut values: Values =
            SETTINGS.iter().filter_map(|key| Some((key.to_string(), settings.get(key)?.clone()))).collect();
        for email in store::image_senders(self.conn, PICTURES_MAX)? {
            values.insert(format!("{PICTURES}{email}"), json!(true));
        }
        Ok(values)
    }

    fn origin(&self, key: &str, value: &Value) -> Origin {
        let mut defaults = AppSettings::default();
        if self.on_phone {
            defaults.send_delay_seconds = 10;
        }
        let is_default = serde_json::to_value(defaults).is_ok_and(|all| all.get(key) == Some(value));
        if is_default { Origin::Default } else { Origin::Set }
    }

    fn removed(&self, key: &str, _before: &Value) -> bool {
        // Only so many senders are listed: one that is missing may still be allowed.
        key.strip_prefix(PICTURES).is_none_or(|email| !store::is_image_sender(self.conn, email).unwrap_or(true))
    }

    fn apply(&mut self, wanted: &[Wanted]) -> Result<(), String> {
        let mut settings = to_json(&store::settings(self.conn)?)?;
        for one in wanted {
            if let Some(email) = one.key.strip_prefix(PICTURES) {
                store::set_image_sender(self.conn, email, one.value.is_some(), self.now)?;
            } else if SETTINGS.contains(&one.key) {
                let mut changed = settings.clone();
                match (one.value, changed.as_object_mut()) {
                    (Some(value), Some(all)) => _ = all.insert(one.key.to_owned(), value.clone()),
                    (None, Some(all)) => _ = all.remove(one.key),
                    (_, None) => continue,
                }
                // A value this version can't read (a newer Waft wrote it) is left alone.
                if serde_json::from_value::<AppSettings>(changed.clone()).is_ok() {
                    settings = changed;
                }
            }
        }
        let settings: AppSettings = serde_json::from_value(settings).map_err(|e| e.to_string())?;
        store::change_settings(self.conn, |now| *now = settings)
    }
}

// Mailboxes: `<address> <field>`

/// How it signs in and its servers.
const MAILBOX: &str = "mailbox";
const LOGIN: &str = "login";
const ORDER: &str = "order";
/// Microsoft hands out a new sign-in token at every use, and the one before works for 90 days.
/// So the token in iCloud is only renewed now and then.
const TOKEN_KEPT_MS: i64 = 14 * DAY_MS;

pub(crate) fn address(account: &Account) -> String {
    account.email.trim().to_lowercase()
}

pub(crate) fn login_key(address: &str) -> String {
    format!("{address} {LOGIN}")
}

/// The addresses of the mailboxes on a shelf.
pub(crate) fn addresses(shelf: &Shelf) -> impl Iterator<Item = &str> {
    shelf.iter().filter(|(_, entry)| entry.value.is_some()).filter_map(|(key, _)| key.strip_suffix(MAILBOX)?.strip_suffix(' '))
}

/// The sign-in of a mailbox as it goes to iCloud.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Login {
    /// `host`: the server it was typed for; it is never tried with another one.
    Password { host: String, password: String },
    Oauth { client: String, refresh: String },
}

fn incoming_host(account: &Account) -> &str {
    account.server_config.pop3.as_ref().map_or(&account.server_config.imap_host, |pop3| &pop3.host)
}

impl Login {
    pub fn of(account: &Account, secret: &AccountSecret) -> Option<Self> {
        let text = |value: &Option<String>| value.clone().filter(|text| !text.trim().is_empty());
        match account.auth_method {
            AuthMethod::Password => {
                Some(Self::Password { host: incoming_host(account).to_owned(), password: text(&secret.password)? })
            }
            AuthMethod::Oauth => Some(Self::Oauth {
                client: text(&secret.client_id).or_else(|| text(&account.server_config.oauth_client_id))?,
                refresh: text(&secret.refresh_token)?,
            }),
            AuthMethod::Demo => None,
        }
    }

    pub fn fits(&self, account: &Account) -> bool {
        match self {
            Self::Password { host, .. } => {
                account.auth_method == AuthMethod::Password && host.eq_ignore_ascii_case(incoming_host(account))
            }
            Self::Oauth { .. } => account.auth_method == AuthMethod::Oauth,
        }
    }

    pub fn secret(self) -> AccountSecret {
        let none = AccountSecret { password: None, access_token: None, refresh_token: None, expires_at: None, client_id: None };
        match self {
            Self::Password { password, .. } => AccountSecret { password: Some(password), ..none },
            Self::Oauth { client, refresh } => {
                AccountSecret { refresh_token: Some(refresh), client_id: Some(client), expires_at: Some(0), ..none }
            }
        }
    }
}

pub(crate) struct Mailboxes<'a> {
    pub conn: &'a Connection,
    pub now: i64,
    /// The sign-ins of this device, by account id.
    pub secrets: &'a BTreeMap<String, AccountSecret>,
    /// The accounts whose sign-in can't be read now.
    pub unreadable: &'a BTreeSet<String>,
    /// The mailboxes the reader removed from this device. They are not added again.
    pub left: &'a mut BTreeSet<String>,
    /// The mailboxes of the other devices.
    pub elsewhere: BTreeSet<String>,
    /// The mailboxes of this device, by address.
    pub here: BTreeMap<String, Account>,
}

impl Mailboxes<'_> {
    /// The sign-in of a mailbox that has a working one.
    fn login(&self, address: &str, account: &Account, kept: &Kept) -> Option<Value> {
        if account.needs_reauth {
            return None;
        }
        let key = login_key(address);
        if self.unreadable.contains(&account.id) {
            // As it was at the last round.
            return kept.seen.get(&key).cloned();
        }
        let own = serde_json::to_value(Login::of(account, self.secrets.get(&account.id)?)?).ok()?;
        let shared = kept.shelf.get(&key).filter(|entry| self.now - entry.at.abs() < TOKEN_KEPT_MS);
        let token = |login: &Value| (login["kind"] == "oauth").then(|| login["client"].clone());
        match shared.and_then(|entry| entry.value.as_ref()) {
            Some(shared) if kept.seen.contains_key(&key) && token(&own).is_some() && token(&own) == token(shared) => Some(shared.clone()),
            _ => Some(own),
        }
    }

    /// A mailbox of another device, as a new one of this device that waits for its sign-in.
    fn new_account(&self, address: &str, fields: &BTreeMap<&str, &Value>) -> Option<Account> {
        let mut profile = fields.get(MAILBOX)?.as_object()?.clone();
        let created = profile.remove("created").and_then(|at| at.as_i64()).filter(|at| (1..=self.now).contains(at));
        for (field, name) in [("displayName", "name"), ("color", "color"), ("signature", "signature")] {
            profile.insert(field.into(), json!(fields.get(name).and_then(|v| v.as_str()).unwrap_or_default()));
        }
        profile.insert("organization".into(), json!({ "alias": "", "group": "" }));
        let mut account = mailbox_account(Value::Object(profile)).filter(|account| self::address(account) == address)?;
        account.created_at = created.unwrap_or(account.created_at);
        Some(account)
    }
}

impl Part for Mailboxes<'_> {
    fn collect(&mut self, kept: &Kept) -> Result<Values, String> {
        let organization = store::settings(self.conn)?.account_organization;
        let places = store::account_places(self.conn)?;
        let mut values = Values::new();
        self.here.clear();
        for account in store::real_accounts(self.conn)? {
            let address = address(&account);
            let Some(Value::Object(mut mailbox)) = mailbox_profile(&account) else { continue };
            // Of two mailboxes with one address, the older one.
            if self.here.contains_key(&address) {
                continue;
            }
            for field in ["displayName", "color", "signature", "organization"] {
                mailbox.remove(field);
            }
            mailbox.insert("created".into(), json!(account.created_at));
            let place = organization.get(&account.id).cloned().unwrap_or_default();
            let fields = [
                (MAILBOX, Some(Value::Object(mailbox))),
                ("name", Some(json!(account.display_name))),
                ("color", Some(json!(account.color))),
                ("signature", Some(json!(account.signature))),
                ("alias", Some(json!(place.alias))),
                ("group", Some(json!(place.group))),
                // Its place among the mailboxes, once the reader moved one.
                (ORDER, places.get(&account.id).map(|place| json!(place))),
                (LOGIN, self.login(&address, &account, kept)),
            ];
            for (field, value) in fields {
                if let Some(value) = value {
                    values.insert(format!("{address} {field}"), value);
                }
            }
            self.here.insert(address, account);
        }
        for address in kept.seen.keys().filter_map(|key| key.strip_suffix(MAILBOX)?.strip_suffix(' ')) {
            self.left.insert(address.to_owned());
        }
        self.left.retain(|address| !self.here.contains_key(address));
        Ok(values)
    }

    fn origin(&self, _key: &str, value: &Value) -> Origin {
        if value == "" { Origin::Default } else { Origin::Set }
    }

    fn settle(&mut self, shelf: &mut Shelf, local: &Values, pen: &Pen) -> Result<(), String> {
        // A mailbox stays in iCloud while one device has it, whatever another device thought.
        for (key, value) in local {
            if shelf.get(key).is_some_and(|entry| entry.value.is_none()) {
                pen.change(shelf, key, Some(value.clone()));
            }
        }
        // The last device that had it takes it along, the password too.
        for address in self.left.difference(&self.elsewhere) {
            let gone: Vec<String> = shelf
                .iter()
                .filter(|(key, entry)| entry.value.is_some() && key.split_once(' ').is_some_and(|(of, _)| of == address))
                .map(|(key, _)| key.clone())
                .collect();
            for key in gone {
                pen.change(shelf, &key, None);
            }
        }
        Ok(())
    }

    fn apply(&mut self, wanted: &[Wanted]) -> Result<(), String> {
        let mut mailboxes: BTreeMap<&str, BTreeMap<&str, &Value>> = BTreeMap::new();
        for one in wanted {
            if let (Some((address, field)), Some(value)) = (one.key.split_once(' '), one.value) {
                mailboxes.entry(address).or_default().insert(field, value);
            }
        }
        let mut places = Vec::new();
        let mut order = Vec::new();
        for (address, fields) in &mailboxes {
            let text = |name: &str| fields.get(name).and_then(|value| value.as_str()).map(str::to_owned);
            let id = if let Some(account) = self.here.get_mut(*address) {
                // Its servers stay as they are here: this device may reach them another way.
                let names = (text("name"), text("color"), text("signature"));
                if names != (None, None, None) {
                    account.display_name = names.0.unwrap_or(std::mem::take(&mut account.display_name));
                    account.color = names.1.unwrap_or(std::mem::take(&mut account.color));
                    account.signature = names.2.unwrap_or(std::mem::take(&mut account.signature));
                    store::set_account_names(self.conn, account)?;
                }
                account.id.clone()
            } else if let Some(account) = (!self.left.contains(*address)).then(|| self.new_account(address, fields)).flatten() {
                store::add_account(self.conn, &account)?;
                account.id
            } else {
                continue;
            };
            if let Some(at) = fields.get(ORDER).and_then(|value| value.as_i64()) {
                order.push((id.clone(), at));
            }
            let place = (text("alias"), text("group"));
            if place != (None, None) {
                places.push((id, place));
            }
        }
        store::set_account_places(self.conn, order)?;
        if places.is_empty() {
            return Ok(());
        }
        store::change_settings(self.conn, |settings| {
            for (id, (alias, group)) in places {
                let mut place = settings.account_organization.remove(&id).unwrap_or_default();
                place.alias = alias.unwrap_or(place.alias);
                place.group = group.unwrap_or(place.group);
                if place != Default::default() {
                    settings.account_organization.insert(id, place);
                }
            }
        })
    }
}

// Templates: `<id>`

/// Where the compose page keeps them (`Core::ui_value`): a JSON string that holds a JSON list.
const TEMPLATES: &str = "ui.composeTemplates.v1";

pub(crate) struct Templates<'a> {
    pub conn: &'a Connection,
}

impl Templates<'_> {
    fn list(&self) -> Result<Option<Vec<Value>>, String> {
        let stored = store::stored_json(self.conn, TEMPLATES)?;
        Ok(stored.and_then(|list| serde_json::from_str(list.as_str()?).ok()))
    }
}

fn id(template: &Value) -> Option<&str> {
    template["id"].as_str().filter(|id| !id.is_empty())
}

impl Part for Templates<'_> {
    fn collect(&mut self, _kept: &Kept) -> Result<Values, String> {
        let list = self.list()?.unwrap_or_default();
        let values = list.iter().filter_map(|t| Some((id(t)?.to_owned(), json!({ "name": t["name"], "html": t["html"] }))));
        Ok(values.collect())
    }

    fn removed(&self, _key: &str, _before: &Value) -> bool {
        // Not if the list can't be read at all.
        self.list().is_ok_and(|list| list.is_some())
    }

    fn apply(&mut self, wanted: &[Wanted]) -> Result<(), String> {
        let before = self.list()?.unwrap_or_default();
        let mut list = before.clone();
        let mut new = Vec::new();
        for one in wanted {
            let at = list.iter().position(|template| id(template) == Some(one.key));
            match (one.value, at) {
                (Some(value), at) if value["name"].is_string() && value["html"].is_string() => {
                    let template = json!({ "id": one.key, "name": value["name"], "html": value["html"] });
                    match at {
                        Some(at) => list[at] = template,
                        None => new.push((-one.at.abs(), value["name"].to_string(), template)),
                    }
                }
                (None, Some(at)) => _ = list.remove(at),
                _ => {}
            }
        }
        // The newest first, as the compose page adds them.
        new.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        list.extend(new.into_iter().map(|(_, _, template)| template));
        if list == before {
            return Ok(());
        }
        store::store_json(self.conn, TEMPLATES, &json!(Value::Array(list).to_string()))
    }
}

// To-dos: `<address> <Message-ID>` for the list of a letter, `own <id>` for one of the reader's.

const OWN: &str = "own";
/// What is done needs no keeping for long; a removal, for as long as a device may be away.
const LETTER_DONE_KEPT_MS: i64 = 30 * DAY_MS;
const OWN_DONE_KEPT_MS: i64 = 90 * DAY_MS;

pub(crate) struct Todos<'a> {
    pub conn: &'a Connection,
    pub now: i64,
    /// The mailboxes of this device: account ids by address.
    pub here: &'a BTreeMap<String, String>,
}

fn is_done(todo: &Value) -> bool {
    todo["done"] == true
}

/// Whether an entry is about a letter in a mailbox of this device.
fn is_of(here: &BTreeMap<String, String>, key: &str) -> bool {
    key.split_once(' ').is_some_and(|(address, _)| here.contains_key(address))
}

fn address_of<'a>(here: &'a BTreeMap<String, String>, account_id: &str) -> Option<&'a str> {
    here.iter().find(|(_, id)| *id == account_id).map(|(address, _)| address.as_str())
}

impl Part for Todos<'_> {
    fn collect(&mut self, _kept: &Kept) -> Result<Values, String> {
        let mut lists: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for (account_id, message_id, todo) in store::mail_todos(self.conn)? {
            if let Some(address) = address_of(self.here, &account_id) {
                lists.entry(format!("{address} {message_id}")).or_default().push(to_json(&todo)?);
            }
        }
        let mut values: Values = lists.into_iter().map(|(key, list)| (key, Value::Array(list))).collect();
        for (id, account_id, todo) in store::own_todos(self.conn)? {
            let mut value = to_json(&todo)?;
            if let Some(account_id) = account_id {
                let Some(address) = address_of(self.here, &account_id) else { continue };
                value["mailbox"] = json!(address);
            }
            values.insert(format!("{OWN} {id}"), value);
        }
        Ok(values)
    }

    fn origin(&self, _key: &str, value: &Value) -> Origin {
        match value.as_array() {
            Some(list) if list.iter().all(is_done) => Origin::Default,
            // As Waft found them.
            Some(list) if !list.iter().any(is_done) => Origin::Found,
            None if is_done(value) => Origin::Default,
            _ => Origin::Set,
        }
    }

    fn removed(&self, key: &str, before: &Value) -> bool {
        match key.split_once(' ') {
            // One that belongs to a mailbox went with it if that was removed from this device.
            Some((OWN, _)) => before["mailbox"].as_str().is_none_or(|address| self.here.contains_key(address)),
            // A letter that is gone, or was moved, took its list along.
            Some((address, message_id)) => self.here.get(address).is_some_and(|account_id| {
                let copies = store::letters(self.conn, account_id, message_id);
                copies.and_then(|copies| store::looked_through(self.conn, &copies)).unwrap_or(false)
            }),
            None => false,
        }
    }

    fn over(&self, key: &str, entry: &Entry) -> bool {
        let kept = match &entry.value {
            None => LETTER_DONE_KEPT_MS,
            Some(Value::Array(list)) if list.iter().all(is_done) => LETTER_DONE_KEPT_MS,
            Some(todo) if key.starts_with(OWN) && is_done(todo) => OWN_DONE_KEPT_MS,
            Some(_) => return false,
        };
        self.now - entry.at.abs() > kept
    }

    fn apply(&mut self, wanted: &[Wanted]) -> Result<(), String> {
        for one in wanted {
            let Some((of, name)) = one.key.split_once(' ') else { continue };
            if of == OWN {
                let todo = one.value.map(|value| (value["mailbox"].as_str(), serde_json::from_value::<store::OwnTodo>(value.clone())));
                match todo {
                    None => store::set_own_todo(self.conn, name, None, None)?,
                    Some((None, Ok(todo))) => store::set_own_todo(self.conn, name, None, Some(&todo))?,
                    Some((Some(address), Ok(todo))) => {
                        if let Some(account_id) = self.here.get(address) {
                            store::set_own_todo(self.conn, name, Some(account_id), Some(&todo))?;
                        }
                    }
                    Some((_, Err(_))) => {}
                }
                continue;
            }
            let Some(account_id) = self.here.get(of) else { continue };
            let list = one.value.map_or(Ok(Vec::new()), |value| serde_json::from_value::<Vec<store::MailTodo>>(value.clone()));
            if let Ok(list) = list {
                store::set_mail_todos(self.conn, &store::letters(self.conn, account_id, name)?, &list)?;
            }
        }
        Ok(())
    }

    fn waits(&self, key: &str) -> bool {
        is_of(self.here, key)
    }
}

// Conversations put off until later: `<address> <Message-ID>`, and until when.

pub(crate) struct Later<'a> {
    pub conn: &'a Connection,
    pub now: i64,
    pub here: &'a BTreeMap<String, String>,
}

impl Later<'_> {
    /// The conversation an entry is about, if it is on this device.
    fn thread(&self, key: &str) -> Result<Option<String>, String> {
        let Some((address, message_id)) = key.split_once(' ') else { return Ok(None) };
        let Some(account_id) = self.here.get(address) else { return Ok(None) };
        Ok(store::letters(self.conn, account_id, message_id)?.into_iter().next().map(|letter| letter.thread_id))
    }

    /// The live entries of a shelf by conversation, the one that counts first.
    fn threads(&self, shelf: &Shelf) -> Result<BTreeMap<String, Vec<String>>, String> {
        let mut live: Vec<_> = shelf.iter().filter(|(_, entry)| entry.value.is_some()).collect();
        live.sort_by_key(|(key, entry)| (-entry.at, *key));
        let mut threads: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (key, _) in live {
            if let Some(thread) = self.thread(key)? {
                threads.entry(thread).or_default().push(key.clone());
            }
        }
        Ok(threads)
    }
}

impl Part for Later<'_> {
    fn collect(&mut self, kept: &Kept) -> Result<Values, String> {
        // A conversation stays known by the letter it was put off with, though newer ones came.
        let mut known = self.threads(&kept.shelf)?;
        let mut values = Values::new();
        for one in store::snoozed(self.conn)? {
            let Some(address) = address_of(self.here, &one.account_id) else { continue };
            let new = || Some(vec![format!("{address} {}", one.message_id.as_ref()?)]);
            if let Some(key) = known.remove(&one.thread_id).or_else(new).and_then(|keys| keys.into_iter().next()) {
                values.insert(key, json!(one.until));
            }
        }
        Ok(values)
    }

    fn removed(&self, key: &str, before: &Value) -> bool {
        // When its time comes it is back by itself, on every device.
        before.as_i64().is_some_and(|until| until > self.now) && self.thread(key).is_ok_and(|thread| thread.is_some())
    }

    fn settle(&mut self, shelf: &mut Shelf, _local: &Values, pen: &Pen) -> Result<(), String> {
        // Two devices put the same conversation off, each naming another letter of it.
        for keys in self.threads(shelf)?.into_values() {
            for key in &keys[1..] {
                pen.change(shelf, key, None);
            }
        }
        Ok(())
    }

    fn over(&self, _key: &str, entry: &Entry) -> bool {
        match entry.value.as_ref().and_then(Value::as_i64) {
            Some(until) => until < self.now - DAY_MS,
            None => self.now - entry.at.abs() > LETTER_DONE_KEPT_MS,
        }
    }

    fn apply(&mut self, wanted: &[Wanted]) -> Result<(), String> {
        // What was taken back first: the same conversation may be put off by another letter.
        let (put_off, taken_back): (Vec<_>, Vec<_>) = wanted.iter().partition(|one| one.value.is_some());
        for one in taken_back.into_iter().chain(put_off) {
            let Some(thread) = self.thread(one.key)? else { continue };
            match one.value.map(Value::as_i64) {
                Some(Some(until)) if until > self.now => store::snooze(self.conn, &thread, until)?,
                Some(_) => {}
                None => store::unsnooze(self.conn, &thread)?,
            }
        }
        Ok(())
    }

    fn waits(&self, key: &str) -> bool {
        is_of(self.here, key)
    }
}

// The devices: `<id>`, each writing its own.

/// A device that was not seen for this long is not counted any more.
const DEVICE_KEPT_DAYS: i64 = 180;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct DeviceEntry {
    pub name: String,
    /// `mac`, `iphone` or `ipad`.
    pub kind: String,
    /// The last day it synced, in days since 1970.
    pub day: i64,
    /// The addresses of its mailboxes.
    pub mailboxes: Vec<String>,
}

pub(crate) struct Devices<'a> {
    pub id: &'a str,
    pub entry: DeviceEntry,
}

pub(crate) fn devices(shelf: &Shelf) -> impl Iterator<Item = (&str, DeviceEntry)> {
    shelf.iter().filter_map(|(id, entry)| Some((id.as_str(), serde_json::from_value(entry.value.clone()?).ok()?)))
}

impl Part for Devices<'_> {
    fn collect(&mut self, _kept: &Kept) -> Result<Values, String> {
        Ok(Values::from([(self.id.to_owned(), to_json(&self.entry)?)]))
    }

    fn settle(&mut self, shelf: &mut Shelf, local: &Values, pen: &Pen) -> Result<(), String> {
        for (id, entry) in local {
            if shelf::value(shelf, id) != Some(entry) {
                pen.change(shelf, id, Some(entry.clone()));
            }
        }
        Ok(())
    }

    fn over(&self, id: &str, entry: &Entry) -> bool {
        let day = entry.value.as_ref().and_then(|value| value["day"].as_i64());
        id != self.id && day.is_some_and(|day| self.entry.day - day > DEVICE_KEPT_DAYS)
    }

    fn apply(&mut self, _wanted: &[Wanted]) -> Result<(), String> {
        Ok(())
    }
}

// The AI services, each with its key: `assistant`, `translation`, `decision`.

const SERVICES: [(&str, &str, Service); 3] = [
    ("assistant", "ai_config", Service::Assistant),
    ("translation", "translation_config", Service::Translation),
    ("decision", "decision_config", Service::Decision),
];
const HAS_KEY: &str = "hasApiKey";

pub(crate) struct Services<'a> {
    pub db: &'a Database,
    pub secrets: &'a dyn Secrets,
    /// What was taken over in this round.
    pub applied: Vec<Service>,
}

/// What a stored configuration means for the key and for other devices.
struct Setup {
    provider: String,
    base_url: String,
    /// It runs on this computer (Ollama, …), so it is of no use elsewhere.
    local: bool,
    in_use: bool,
    /// It was saved with a key of its own.
    keyed: bool,
}

/// Each device finds out by itself whether it has the key.
fn without_has_key(mut config: Value) -> Value {
    if let Some(config) = config.as_object_mut() {
        config.remove(HAS_KEY);
        // Inactive AI profiles may contain addresses and options specific to this device.
        config.remove("providerConfigs");
    }
    config
}

impl Services<'_> {
    /// `None`: not a configuration this version can read.
    fn setup(service: Service, config: &Value) -> Option<Setup> {
        let has_key = config[HAS_KEY] == true;
        let mut config = config.clone();
        config.as_object_mut()?.insert(HAS_KEY.into(), json!(false));
        let (provider, base_url, in_use, keyed) = match service {
            Service::Assistant => {
                let config: AiConfig = serde_json::from_value(config).ok()?;
                (config.provider_preset, config.base_url, config.enabled, has_key)
            }
            Service::Translation => {
                let config: TranslationConfig = serde_json::from_value(config).ok()?;
                let base_url = if config.provider == "custom_llm" { config.custom_base_url } else { String::new() };
                // The free ones and the assistant count as having a key, but have none here.
                let keyed = has_key && !matches!(config.provider.as_str(), "google" | "bing" | "ai");
                (config.provider, base_url, true, keyed)
            }
            Service::Decision => {
                let config: crate::decision::DecisionConfig = serde_json::from_value(config).ok()?;
                (config.provider, config.base_url, config.enabled, has_key)
            }
        };
        Some(Setup { local: !base_url.trim().is_empty() && local_ai(&base_url), provider, base_url, in_use, keyed })
    }

    fn stored(&self, name: &str, service: Service) -> Result<Option<(Value, Setup)>, String> {
        let Some((_, row, _)) = SERVICES.iter().find(|(known, _, _)| *known == name) else { return Ok(None) };
        let config = self.db.stored_json(row)?;
        Ok(config.and_then(|config| {
            let setup = Self::setup(service, &config)?;
            Some((config, setup))
        }))
    }

    fn uses_local(&self, name: &str, service: Service) -> Result<bool, String> {
        Ok(self.stored(name, service)?.is_some_and(|(_, setup)| setup.local && setup.in_use))
    }

    /// The key a value from the last round has for the service that is set up now.
    fn key_before(before: Option<&Value>, service: Service, now: &Setup) -> Option<String> {
        let before = before?;
        let then = Self::setup(service, &before["config"])?;
        let same = (&then.provider, &then.base_url) == (&now.provider, &now.base_url);
        before["key"].as_str().filter(|_| same).map(str::to_owned)
    }

    /// Whether there was anything to save. A key that is missing there is kept here.
    fn save(&self, name: &str, service: Service, wanted: &Value) -> Result<bool, String> {
        let Some(setup) = Self::setup(service, &wanted["config"]).filter(|setup| !setup.local) else { return Ok(false) };
        // While the key of this device can't be read, everything stays as it is.
        let Ok(own_key) = self.secrets.service_key(service, &setup.provider, &setup.base_url) else { return Ok(false) };
        let key = wanted["key"].as_str().filter(|key| !key.trim().is_empty() && own_key.as_deref() != Some(*key));
        let own_config = self.stored(name, service)?.map(|(config, _)| without_has_key(config));
        if key.is_none() && own_config.as_ref() == Some(&wanted["config"]) {
            return Ok(false);
        }
        if let Some(key) = key {
            self.secrets.save_service_key(service, &setup.provider, &setup.base_url, key)?;
        }
        let mut config = wanted["config"].clone();
        config[HAS_KEY] = json!(key.is_some() || own_key.is_some());
        let unreadable = |e: serde_json::Error| e.to_string();
        match service {
            Service::Assistant => self.db.save_ai_config(&serde_json::from_value(config).map_err(unreadable)?)?,
            Service::Translation => self.db.save_translation_config(&serde_json::from_value(config).map_err(unreadable)?)?,
            Service::Decision => self.db.save_decision_config(&serde_json::from_value(config).map_err(unreadable)?)?,
        }
        Ok(true)
    }
}

impl Part for Services<'_> {
    fn collect(&mut self, kept: &Kept) -> Result<Values, String> {
        let mut values = Values::new();
        for (name, _, service) in SERVICES {
            let Some((config, setup)) = self.stored(name, service)? else { continue };
            // Translating with the assistant is of no use elsewhere if that stays here.
            let through_local = service == Service::Translation
                && setup.provider == "ai"
                && self.uses_local("assistant", Service::Assistant)?;
            if setup.local || through_local {
                continue;
            }
            let key = match self.secrets.service_key(service, &setup.provider, &setup.base_url) {
                // Nobody took it away: a device that was restored from a backup may not have its
                // keys. Then what is in iCloud is wanted here.
                Ok(None) if setup.keyed => continue,
                Ok(key) => key,
                // It can't be read now: as it was at the last round.
                Err(_) => Self::key_before(kept.seen.get(name), service, &setup),
            };
            let mut value = json!({ "config": without_has_key(config) });
            if let Some(key) = key {
                value["key"] = json!(key);
            }
            values.insert(name.to_owned(), value);
        }
        Ok(values)
    }

    fn apply(&mut self, wanted: &[Wanted]) -> Result<(), String> {
        for one in wanted {
            let Some((name, _, service)) = SERVICES.iter().find(|(name, _, _)| *name == one.key) else { continue };
            let Some(value) = one.value else { continue };
            // A service on this computer stays the choice for this computer.
            if !self.uses_local(name, *service)? && self.save(name, *service, value)? {
                self.applied.push(*service);
            }
        }
        Ok(())
    }
}
