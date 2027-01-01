//! Rounds of several devices of one person, with a folder in the place of iCloud.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::round::{self, Applied, Device, Look, Memory, Outcome, Synced};
use super::seal;
use super::shelf::{Entry, Shelf};
use super::store::{Cloud, Folder, KeyRing, Secrets, Service};
use super::{lock, start_with, ICloudAccess, Platform, ICLOUD_CHANGED, TEMPLATES_CHANGED};
use crate::credentials::AccountSecret;
use crate::db::icloud::{self as store, MailTodo};
use crate::db::{Database, UpsertMessageInput};
use crate::models::{
    Account, AccountOrganization, AiConfig, AppSettings, AuthMethod, Participant, ProviderKind, ServerConfig, ThreadMutationRequest,
};
use crate::{Core, MailEvent};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// A day in December 2026.
const START: i64 = 1_798_100_000_000;
const TEMPLATES: &str = "ui.composeTemplates.v1";
const DEEPSEEK: &str = "https://api.deepseek.com/v1";

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("waftmail-core-icloud-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn files(&self, part: &str) -> BTreeMap<String, Vec<u8>> {
        let files = std::fs::read_dir(self.0.join(part)).unwrap().map(Result::unwrap);
        files.map(|file| (file.file_name().into_string().unwrap(), std::fs::read(file.path()).unwrap())).collect()
    }

    /// What iCloud or iCloud Keychain does in its own time.
    fn deliver(&self, to: &Dir, part: &str, names: impl Fn(&str) -> bool) {
        for (name, bytes) in self.files(part).into_iter().filter(|(name, _)| names(name)) {
            std::fs::write(to.0.join(part).join(name), bytes).unwrap();
        }
    }

    /// Changes a shelf as another version of Waft might have.
    fn change(&self, name: &str, change: impl FnOnce(&mut Shelf)) {
        let folder = Folder::new(&self.0).unwrap();
        let (place, key) = (format!("v1.{name}"), folder.keys().unwrap().remove(0));
        let sealed = self.files("store").remove(&place);
        let mut shelf = sealed.map_or_else(Shelf::new, |sealed| serde_json::from_slice(&seal::open(&key, &place, &sealed).unwrap()).unwrap());
        change(&mut shelf);
        folder.write(&place, Some(&seal::seal(&key, &place, &serde_json::to_vec(&shelf).unwrap()).unwrap())).unwrap();
    }

    fn shelf(&self, name: &str) -> Shelf {
        let (place, key) = (format!("v1.{name}"), Folder::new(&self.0).unwrap().keys().unwrap().remove(0));
        let sealed = self.files("store").remove(&place);
        sealed.map_or_else(Shelf::new, |sealed| serde_json::from_slice(&seal::open(&key, &place, &sealed).unwrap()).unwrap())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The credential store of a device.
#[derive(Default)]
struct Vault {
    logins: Mutex<BTreeMap<String, AccountSecret>>,
    keys: Mutex<BTreeMap<(Service, String, String), String>>,
    locked: AtomicBool,
}

impl Vault {
    fn open(&self) -> Result<(), String> {
        if self.locked.load(Ordering::SeqCst) { Err("the credential store is locked".into()) } else { Ok(()) }
    }
}

impl Secrets for Vault {
    fn login(&self, account_id: &str) -> Result<Option<AccountSecret>, String> {
        self.open()?;
        Ok(self.logins.lock().unwrap().get(account_id).cloned())
    }

    fn save_login(&self, account_id: &str, secret: &AccountSecret) -> Result<(), String> {
        self.open()?;
        self.logins.lock().unwrap().insert(account_id.into(), secret.clone());
        Ok(())
    }

    fn service_key(&self, service: Service, provider: &str, base_url: &str) -> Result<Option<String>, String> {
        self.open()?;
        Ok(self.keys.lock().unwrap().get(&(service, provider.into(), base_url.into())).cloned())
    }

    fn save_service_key(&self, service: Service, provider: &str, base_url: &str, key: &str) -> Result<(), String> {
        self.open()?;
        self.keys.lock().unwrap().insert((service, provider.into(), base_url.into()), key.into());
        Ok(())
    }
}

/// iCloud's store, which can stop taking anything after some writes.
struct Store {
    folder: Folder,
    writes_left: AtomicUsize,
}

impl Cloud for Store {
    fn signed_in(&self) -> bool {
        true
    }

    fn read(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        self.folder.read()
    }

    fn write(&self, name: &str, value: Option<&[u8]>) -> Result<(), String> {
        let less = self.writes_left.try_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1));
        less.map_err(|_| "cut off")?;
        self.folder.write(name, value)
    }

    fn exchange(&self) {}

    fn fetch(&self) {}

    fn watch(&self, _: Box<dyn Fn(bool) + Send + Sync>) {}
}

/// iCloud's store on a device that has only just begun to use it: nothing comes unless asked for.
struct Untold {
    folder: Folder,
    here: Mutex<BTreeMap<String, Vec<u8>>>,
    asked: Arc<AtomicUsize>,
    changed: Mutex<Option<Box<dyn Fn(bool) + Send + Sync>>>,
}

impl Cloud for Untold {
    fn signed_in(&self) -> bool {
        true
    }

    fn read(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        Ok(self.here.lock().unwrap().clone())
    }

    fn write(&self, name: &str, value: Option<&[u8]>) -> Result<(), String> {
        let mut here = self.here.lock().unwrap();
        match value {
            Some(value) => _ = here.insert(name.into(), value.into()),
            None => _ = here.remove(name),
        }
        self.folder.write(name, value)
    }

    fn exchange(&self) {}

    fn fetch(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let there = self.folder.read().unwrap();
        let before = std::mem::replace(&mut *self.here.lock().unwrap(), there.clone());
        if let (true, Some(changed)) = (before != there, &*self.changed.lock().unwrap()) {
            changed(false);
        }
    }

    fn watch(&self, changed: Box<dyn Fn(bool) + Send + Sync>) {
        *self.changed.lock().unwrap() = Some(changed);
    }
}

struct Computer {
    db: Database,
    vault: Vault,
    cloud: Store,
    ring: Folder,
    kind: &'static str,
    now: Cell<i64>,
}

impl Computer {
    fn new(kind: &'static str, icloud: &Dir) -> Self {
        Self::with_keys(kind, icloud, icloud)
    }

    /// `keys`: what iCloud Keychain has brought to this device.
    fn with_keys(kind: &'static str, icloud: &Dir, keys: &Dir) -> Self {
        let device = Self {
            db: Database::open_in_memory().unwrap(),
            vault: Vault::default(),
            cloud: Store { folder: Folder::new(&icloud.0).unwrap(), writes_left: AtomicUsize::new(usize::MAX) },
            ring: Folder::new(&keys.0).unwrap(),
            kind,
            now: Cell::new(START),
        };
        if kind != round::MAC {
            // As the iPhone app starts.
            device.change_settings(|settings| settings.send_delay_seconds = 10);
        }
        device
    }

    fn device(&self) -> Device<'_> {
        let name = if self.kind == round::MAC { "Mac mini" } else { "Anna's iPhone" };
        Device { db: &self.db, cloud: &self.cloud, ring: &self.ring, secrets: &self.vault, name, kind: self.kind, now: self.now.get() }
    }

    fn after(&self, time: i64) -> &Self {
        self.now.set(self.now.get() + time);
        self
    }

    fn round(&self) -> Outcome {
        round::round(self.device(), false).unwrap()
    }

    fn sync(&self) -> Synced {
        match self.round() {
            Outcome::Synced(synced) => synced,
            other => panic!("{other:?}"),
        }
    }

    fn join(&self) -> Synced {
        round::turn_on(self.device()).unwrap();
        self.sync()
    }

    fn add_mailbox(&self, email: &str, password: &str) -> Account {
        let account = Account {
            id: format!("acc-{}", uuid::Uuid::new_v4()),
            email: email.into(),
            display_name: String::new(),
            provider: ProviderKind::CustomImap,
            auth_method: AuthMethod::Password,
            color: "#0090FF".into(),
            signature: String::new(),
            server_config: ServerConfig {
                imap_host: "imap.example.test".into(),
                imap_port: 993,
                imap_tls: true,
                smtp_host: "smtp.example.test".into(),
                smtp_port: 465,
                smtp_tls: "tls".into(),
                ..Default::default()
            },
            capabilities: crate::providers::presets::capabilities_for(&ProviderKind::CustomImap),
            needs_reauth: false,
            last_synced_at: None,
            unread_count: 0,
            created_at: START - DAY,
        };
        self.insert(&account);
        self.set_password(&account.id, password);
        account
    }

    fn add_outlook(&self, email: &str, token: &str) -> Account {
        let account = Account {
            id: format!("acc-{}", uuid::Uuid::new_v4()),
            email: email.into(),
            provider: ProviderKind::Outlook,
            auth_method: AuthMethod::Oauth,
            server_config: ServerConfig { oauth_client_id: Some("client".into()), ..Default::default() },
            capabilities: crate::providers::presets::capabilities_for(&ProviderKind::Outlook),
            ..self.add_mailbox("spare@example.test", "")
        };
        self.db.delete_account(&self.account("spare@example.test").id).unwrap();
        self.insert(&account);
        self.set_token(&account.id, token);
        account
    }

    fn insert(&self, account: &Account) {
        self.db.insert_account(account).unwrap();
        self.db.ensure_default_folders(&account.id).unwrap();
    }

    fn set_password(&self, id: &str, password: &str) {
        let secret = AccountSecret { password: Some(password.into()), access_token: None, refresh_token: None, expires_at: None, client_id: None };
        self.vault.save_login(id, &secret).unwrap();
    }

    fn set_token(&self, id: &str, token: &str) {
        let secret = AccountSecret {
            password: None,
            access_token: Some(format!("access for {token}")),
            refresh_token: Some(token.into()),
            expires_at: Some(START + HOUR),
            client_id: Some("client".into()),
        };
        self.vault.save_login(id, &secret).unwrap();
    }

    fn accounts(&self) -> Vec<Account> {
        self.db.real_accounts().unwrap()
    }

    fn account(&self, email: &str) -> Account {
        self.accounts().into_iter().find(|account| account.email == email).unwrap()
    }

    fn password(&self, email: &str) -> Option<String> {
        self.vault.login(&self.account(email).id).unwrap()?.password
    }

    fn settings(&self) -> AppSettings {
        self.db.get_settings().unwrap()
    }

    fn change_settings(&self, change: impl FnOnce(&mut AppSettings)) {
        self.db.in_transaction(|conn| store::change_settings(conn, change)).unwrap();
    }

    fn set_templates(&self, templates: Value) {
        self.db.in_transaction(|conn| store::store_json(conn, TEMPLATES, &json!(templates.to_string()))).unwrap();
    }

    fn templates(&self) -> Vec<String> {
        let list: Value = match self.db.stored_json(TEMPLATES).unwrap() {
            Some(stored) => serde_json::from_str(stored.as_str().unwrap()).unwrap(),
            None => json!([]),
        };
        list.as_array().unwrap().iter().map(|template| template["name"].as_str().unwrap().to_owned()).collect()
    }

    /// A letter arrives in the inbox. Returns its id and that of its conversation.
    fn letter(&self, email: &str, message_id: &str, answers: &str) -> (String, String) {
        self.letter_in(email, "inbox", message_id, answers)
    }

    fn letter_in(&self, email: &str, folder: &str, message_id: &str, answers: &str) -> (String, String) {
        let account_id = self.account(email).id;
        let folder = format!("{account_id}:{folder}");
        let uid = self.now.get() - START + 1;
        let id = format!("{folder}:1:{message_id}");
        let thread = self.db.upsert_message(UpsertMessageInput {
            id: id.clone(),
            account_id,
            remote_uid: Some(uid),
            uid_validity: Some(1),
            provider_msg_id: Some(id.clone()),
            provider_thread_id: None,
            rfc_message_id: format!("<{message_id}>"),
            in_reply_to: answers.into(),
            references_header: answers.into(),
            subject: format!("About {message_id}"),
            snippet: String::new(),
            from: Participant { name: "Ben".into(), email: "ben@example.test".into() },
            reply_to: vec![],
            to: vec![],
            cc: vec![],
            bcc: vec![],
            date: self.now.get(),
            is_unread: true,
            is_starred: false,
            is_answered: false,
            is_draft: false,
            is_sent: false,
            is_trash: false,
            is_spam: false,
            in_inbox: folder.ends_with(":inbox"),
            html_body: String::new(),
            text_body: "Text".into(),
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            labels: vec![],
            attachments: vec![],
            local_state: None,
            folder_id: folder,
        });
        (id, thread.unwrap())
    }

    /// What Waft finds in a letter.
    fn find_todos(&self, letter: &str, titles: &[&str]) {
        let todos: Vec<_> = titles.iter().enumerate().map(|(i, title)| MailTodo {
            id: format!("{letter}#{i}"),
            title: title.to_string(),
            due: None,
            done: false,
        }).collect();
        let letter = store::Letter { id: letter.into(), thread_id: String::new() };
        self.db.in_transaction(|conn| store::set_mail_todos(conn, &[letter], &todos)).unwrap();
    }

    fn run(&self, sql: &str) {
        self.db.in_transaction(|conn| conn.execute_batch(sql).map_err(|e| e.to_string())).unwrap();
    }

    fn list<T: rusqlite::types::FromSql>(&self, sql: &str) -> Vec<(String, T)> {
        let read = |conn: &rusqlite::Connection| {
            let mut statement = conn.prepare(sql)?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()
        };
        self.db.in_transaction(|conn| read(conn).map_err(|e| e.to_string())).unwrap()
    }

    /// The to-dos by title, and whether each is done.
    fn todos(&self) -> BTreeMap<String, bool> {
        self.list("SELECT title, completed FROM mail_todos").into_iter().collect()
    }

    fn todo(&self, title: &str) -> String {
        self.list::<String>("SELECT title, id FROM mail_todos").into_iter().find(|(name, _)| name == title).unwrap().1
    }

    fn put_off(&self, thread: &str, until: Option<i64>) {
        let action = if until.is_some() { "snooze" } else { "unsnooze" };
        let request = ThreadMutationRequest {
            thread_ids: vec![thread.into()],
            action: action.into(),
            target_folder_id: None,
            snooze_until: until,
        };
        self.db.mutate_threads(&request).unwrap();
    }

    fn put_off_until(&self) -> Vec<(String, i64)> {
        let snoozed = self.db.in_transaction(|conn| store::snoozed(conn)).unwrap();
        snoozed.into_iter().map(|one| (one.thread_id, one.until)).collect()
    }

    fn use_assistant(&self, base_url: &str, model: &str, key: Option<&str>) {
        let provider = if base_url == DEEPSEEK { "deepseek" } else { "custom" };
        if let Some(key) = key {
            self.vault.save_service_key(Service::Assistant, provider, base_url, key).unwrap();
        }
        let config = AiConfig {
            enabled: true,
            provider_preset: provider.into(),
            base_url: base_url.into(),
            model: model.into(),
            auto_analyze_phishing: false,
            has_api_key: key.is_some(),
            ..Default::default()
        };
        self.db.save_ai_config(&config).unwrap();
    }

    /// The key of DeepSeek.
    fn key(&self) -> Option<String> {
        self.vault.service_key(Service::Assistant, "deepseek", DEEPSEEK).unwrap()
    }
}

/// Another round of each changes nothing, neither on the device nor in iCloud.
fn assert_settled(icloud: &Dir, devices: &[&Computer]) {
    let before = icloud.files("store");
    for _ in 0..2 {
        for device in devices {
            assert_eq!(device.sync().applied, Applied::default());
        }
    }
    assert!(icloud.files("store") == before, "a round without news wrote to iCloud");
}

#[test]
fn a_new_phone_gets_what_the_mac_has() {
    let icloud = Dir::new();
    let mac = Computer::new("mac", &icloud);
    let work = mac.add_mailbox("Anna@Work.test", "pass word 1");
    mac.add_outlook("anna@outlook.test", "token 1");
    mac.db.update_account_profile(&work.id, "Anna Berg", "#E5484D", "<p>Kind regards<br>Anna</p>").unwrap();
    mac.change_settings(|settings| {
        settings.block_remote_images = true;
        settings.send_delay_seconds = 20;
        settings.theme = "dark".into();
        settings.account_organization.insert(work.id.clone(), AccountOrganization { alias: "Work".into(), group: "Job".into() });
    });
    mac.set_templates(json!([{ "id": "t1", "name": "Thanks", "html": "<p>Thank you!</p>" }]));
    mac.use_assistant(DEEPSEEK, "deepseek-flash", Some("sk-1"));
    mac.db.add_mail_todo("Buy a desk", None, Some("2026-12-31")).unwrap();
    let (letter, thread) = mac.letter("Anna@Work.test", "offer@example.test", "");
    mac.find_todos(&letter, &["Answer Ben"]);
    mac.put_off(&thread, Some(START + DAY));
    assert_eq!(mac.join().applied, Applied::default());

    let phone = Computer::new("iphone", &icloud);
    phone.after(HOUR);
    let Look::Contents(offer) = round::look(&phone.cloud, &phone.ring).unwrap() else { panic!() };
    assert_eq!(offer.mailboxes, ["anna@outlook.test", "anna@work.test"]);
    assert_eq!((offer.devices[0].name.as_str(), offer.devices[0].this_one), ("Mac mini", false));

    let first = phone.join();
    assert_eq!(first.applied.added.len(), 2);
    assert_eq!(first.applied.services, [Service::Assistant]);
    assert!(first.applied.settings && first.applied.mailboxes && first.applied.templates && first.applied.todos);
    assert!(first.waiting && !first.applied.later);
    let account = phone.account("Anna@Work.test");
    assert_eq!(account.display_name, "Anna Berg");
    assert_eq!(account.color, "#E5484D");
    assert_eq!(account.signature, "<p>Kind regards<br>Anna</p>");
    assert_eq!(account.server_config.smtp_host, "smtp.example.test");
    assert_eq!(account.created_at, work.created_at);
    assert!(!account.needs_reauth && account.id != work.id);
    assert_eq!(phone.password("Anna@Work.test").as_deref(), Some("pass word 1"));
    let outlook = phone.vault.login(&phone.account("anna@outlook.test").id).unwrap().unwrap();
    assert_eq!((outlook.refresh_token.as_deref(), outlook.client_id.as_deref()), (Some("token 1"), Some("client")));
    // It has to ask for an access token of its own.
    assert_eq!((outlook.access_token, outlook.expires_at), (None, Some(0)));
    let settings = phone.settings();
    assert!(settings.block_remote_images);
    assert_eq!(settings.send_delay_seconds, 20);
    assert_eq!(settings.theme, "system", "how Waft looks is up to each device");
    assert_eq!(settings.account_organization[&account.id].group, "Job");
    assert_eq!(phone.templates(), ["Thanks"]);
    let assistant = phone.db.read_ai_config().unwrap();
    assert!(assistant.enabled && assistant.has_api_key);
    assert_eq!(phone.key().as_deref(), Some("sk-1"));
    assert_eq!(phone.todos(), BTreeMap::from([("Buy a desk".into(), false)]));

    // What belongs to a letter comes once the letter is there.
    let (_, there) = phone.letter("Anna@Work.test", "offer@example.test", "");
    let second = phone.sync();
    assert_eq!(second.applied, Applied { todos: true, later: true, ..Applied::default() });
    assert!(!second.waiting);
    assert_eq!(phone.todos(), BTreeMap::from([("Buy a desk".into(), false), ("Answer Ben".into(), false)]));
    assert_eq!(phone.put_off_until(), [(there, START + DAY)]);

    let known = mac.sync().contents.devices;
    assert_eq!(known.iter().filter(|device| device.this_one).count(), 1);
    assert_eq!(known.len(), 2);
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn icloud_holds_nothing_that_can_be_read() {
    let icloud = Dir::new();
    let mac = Computer::new("mac", &icloud);
    mac.add_mailbox("anna@work.test", "pass word 1");
    mac.set_templates(json!([{ "id": "t1", "name": "Thanks", "html": "<p>Thank you!</p>" }]));
    mac.use_assistant(DEEPSEEK, "deepseek-flash", Some("sk-1"));
    mac.join();
    let files = icloud.files("store");
    assert_eq!(files.keys().collect::<Vec<_>>(), ["v1.ai", "v1.devices", "v1.mailboxes", "v1.templates"]);
    let kept = mac.db.stored_json("icloud_sync_v1").unwrap().unwrap().to_string();
    for text in ["pass word 1", "anna", "work.test", "Thank", "sk-1", "deepseek", "Mac mini"] {
        for (name, bytes) in &files {
            assert!(!bytes.windows(text.len()).any(|part| part == text.as_bytes()), "{text} in {name}");
        }
        assert!(!kept.contains(text), "{text} in the database");
    }
}

#[test]
fn the_later_change_wins_on_every_device() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    let there = mac.add_mailbox("anna@work.test", "p");
    mac.join();
    phone.join();
    let here = phone.account("anna@work.test");

    // Each changed something else while they were apart: both stay.
    mac.after(HOUR).change_settings(|settings| settings.archive_after_reply = true);
    mac.db.update_account_profile(&there.id, "Anna", &there.color, "").unwrap();
    phone.after(HOUR).change_settings(|settings| settings.mark_read_on_open = false);
    phone.db.update_account_profile(&here.id, "", "#30A46C", "").unwrap();
    phone.sync();
    mac.sync();
    phone.sync();
    for device in [&mac, &phone] {
        let (settings, account) = (device.settings(), device.account("anna@work.test"));
        assert!(settings.archive_after_reply && !settings.mark_read_on_open);
        assert_eq!((account.display_name.as_str(), account.color.as_str()), ("Anna", "#30A46C"));
    }

    // Both changed the same: the later one, though it gets to iCloud first.
    mac.after(HOUR).change_settings(|settings| settings.send_delay_seconds = 5);
    mac.sync();
    phone.after(2 * HOUR).change_settings(|settings| settings.send_delay_seconds = 30);
    phone.sync();
    mac.sync();
    assert_eq!((mac.settings().send_delay_seconds, phone.settings().send_delay_seconds), (30, 30));

    // Senders whose pictures are shown.
    mac.db.allow_image_sender("news@example.test").unwrap();
    mac.sync();
    phone.sync();
    assert_eq!(phone.db.list_allowed_image_senders().unwrap(), ["news@example.test"]);
    phone.db.revoke_image_sender("news@example.test").unwrap();
    phone.sync();
    mac.sync();
    assert!(mac.db.list_allowed_image_senders().unwrap().is_empty());
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn the_mailboxes_stand_in_the_same_order_on_every_device() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    let order = |device: &Computer| -> Vec<String> {
        let all = device.db.list_accounts().unwrap();
        all.iter().map(|account| account.email.split_once('@').unwrap().0.to_owned()).collect()
    };
    let reorder = |device: &Computer, names: &[&str]| {
        let ids: Vec<_> = names.iter().map(|name| device.account(&format!("{name}@example.test")).id).collect();
        device.db.reorder_accounts(&ids).unwrap();
    };
    // Each later than the one before.
    let add = |device: &Computer, name: &str| {
        let account = device.add_mailbox(&format!("{name}@example.test"), "p");
        let at = START - DAY + device.accounts().len() as i64;
        device.db.with_writer(|conn| {
            conn.execute("UPDATE accounts SET created_at = ?2 WHERE id = ?1", rusqlite::params![account.id, at]).map_err(|e| e.to_string())
        }).unwrap();
    };
    for name in ["home", "work", "shop"] {
        add(&mac, name);
    }
    mac.join();
    assert!(icloud.shelf("mailboxes").keys().all(|key| !key.ends_with(" order")), "nobody moved one");

    // A new device takes the order along with the mailboxes.
    reorder(&mac, &["shop", "home", "work"]);
    mac.sync();
    assert!(phone.join().applied.mailboxes);
    assert_eq!(order(&phone), ["shop", "home", "work"]);

    reorder(&phone.after(HOUR), &["work", "shop", "home"]);
    phone.sync();
    let taken = mac.after(HOUR).sync().applied;
    assert_eq!(taken, Applied { mailboxes: true, ..Applied::default() }, "the list is shown again");
    assert_eq!(order(&mac), ["work", "shop", "home"]);

    // A new mailbox is the last one everywhere, until one is moved.
    add(&mac, "club");
    mac.sync();
    phone.sync();
    assert_eq!((order(&mac), order(&phone)), (order(&phone), ["work", "shop", "home", "club"].map(String::from).to_vec()));
    reorder(&phone, &["club", "work", "shop", "home"]);
    phone.sync();
    mac.sync();
    assert_eq!(order(&mac), ["club", "work", "shop", "home"]);

    // Both moved some while they were apart: in the end they agree.
    reorder(&mac.after(HOUR), &["work", "club", "shop", "home"]);
    reorder(&phone.after(2 * HOUR), &["club", "work", "home", "shop"]);
    for device in [&mac, &phone, &mac] {
        device.sync();
    }
    assert_eq!(order(&mac), order(&phone));
    assert_settled(&icloud, &[&mac, &phone]);

    // One that comes back later stands where it stood elsewhere.
    reorder(&mac, &["home", "shop", "work", "club"]);
    mac.sync();
    phone.sync();
    phone.db.delete_account(&phone.account("home@example.test").id).unwrap();
    phone.sync();
    assert_eq!((order(&mac).len(), order(&phone)), (4, ["shop", "work", "club"].map(String::from).to_vec()));
    add(&phone, "home");
    phone.sync();
    assert_eq!(order(&phone), ["home", "shop", "work", "club"]);
    mac.sync();
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn a_device_that_joins_adds_what_is_new_and_takes_the_rest() {
    let icloud = Dir::new();
    let mac = Computer::new("mac", &icloud);
    let there = mac.add_mailbox("anna@work.test", "p");
    mac.db.update_account_profile(&there.id, "Anna Berg", "#E5484D", "").unwrap();
    mac.change_settings(|settings| settings.block_remote_images = true);
    mac.join();

    let phone = Computer::new("iphone", &icloud);
    phone.after(DAY);
    let same = phone.add_mailbox("anna@work.test", "own");
    phone.add_mailbox("anna@home.test", "h");
    phone.db.update_account_profile(&same.id, "A. Berg", "#0090FF", "Sent from my phone").unwrap();
    phone.change_settings(|settings| {
        settings.block_remote_images = false;
        settings.confirm_before_trash = true;
    });
    phone.set_templates(json!([{ "id": "p1", "name": "On my way", "html": "<p>On my way</p>" }]));
    phone.join();
    mac.sync();
    for device in [&mac, &phone] {
        let account = device.account("anna@work.test");
        assert_eq!((account.display_name.as_str(), account.signature.as_str()), ("Anna Berg", "Sent from my phone"));
        assert!(device.settings().block_remote_images && device.settings().confirm_before_trash);
        assert_eq!(device.accounts().len(), 2);
        assert_eq!(device.templates(), ["On my way"]);
    }
    assert_eq!(mac.password("anna@home.test").as_deref(), Some("h"));
    // A password that works is not replaced, and what an app starts with is no choice.
    assert_eq!((mac.password("anna@work.test").as_deref(), phone.password("anna@work.test").as_deref()), (Some("p"), Some("own")));
    assert_eq!((mac.settings().send_delay_seconds, phone.settings().send_delay_seconds), (0, 10));
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn removing_a_mailbox_concerns_one_device_until_it_was_the_last() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    phone.join();
    mac.sync();

    phone.after(HOUR).db.delete_account(&phone.account("anna@work.test").id).unwrap();
    assert_eq!(phone.sync().contents.mailboxes, ["anna@work.test"]);
    assert_settled(&icloud, &[&mac, &phone]);
    assert_eq!((mac.accounts().len(), phone.accounts().len()), (1, 0));

    // A third device still gets it, with the password.
    let pad = Computer::new("ipad", &icloud);
    pad.join();
    assert_eq!(pad.password("anna@work.test").as_deref(), Some("p"));

    for device in [&mac, &pad] {
        device.after(2 * HOUR).db.delete_account(&device.account("anna@work.test").id).unwrap();
        device.sync();
    }
    for device in [&mac, &phone, &pad] {
        assert!(device.sync().contents.mailboxes.is_empty());
    }
    assert!(icloud.shelf("mailboxes").values().all(|entry| entry.value.is_none()), "the password is gone from iCloud too");

    // Added again on one of them, by hand.
    phone.after(DAY).add_mailbox("anna@work.test", "new");
    assert_eq!(phone.sync().contents.mailboxes, ["anna@work.test"]);
    mac.sync();
    assert_eq!((mac.accounts().len(), phone.password("anna@work.test").as_deref()), (0, Some("new")));
    assert_settled(&icloud, &[&mac, &phone, &pad]);
}

#[test]
fn a_mailbox_that_is_still_in_use_stays_though_another_device_took_it_away() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    phone.join();
    // The phone hasn't heard from the Mac's list of mailboxes, and takes it for the last one.
    icloud.change("devices", |shelf| shelf.retain(|_, entry| entry.value.as_ref().is_some_and(|value| value["kind"] != "mac")));
    phone.after(HOUR).db.delete_account(&phone.account("anna@work.test").id).unwrap();
    assert!(phone.sync().contents.mailboxes.is_empty());
    assert_eq!(mac.after(2 * HOUR).sync().contents.mailboxes, ["anna@work.test"]);
    assert_eq!(phone.sync().contents.mailboxes, ["anna@work.test"]);
    let pad = Computer::new("ipad", &icloud);
    pad.join();
    assert_eq!(pad.password("anna@work.test").as_deref(), Some("p"));
}

#[test]
fn a_new_password_reaches_the_devices_that_need_it() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    let there = mac.add_mailbox("anna@work.test", "old");
    mac.join();
    phone.join();
    let here = phone.account("anna@work.test");

    // The server refuses the old one on both; the reader types the new one on the Mac.
    phone.db.set_account_reauth(&here.id, true).unwrap();
    assert_eq!(phone.after(HOUR).sync().applied, Applied::default(), "the refused one is not tried again");
    mac.after(2 * HOUR).set_password(&there.id, "new");
    mac.sync();
    let synced = phone.sync();
    assert_eq!(synced.applied.signed_in, [here.id.clone()]);
    assert_eq!(phone.password("anna@work.test").as_deref(), Some("new"));
    assert!(!phone.account("anna@work.test").needs_reauth);

    // If that is refused as well, once is enough.
    phone.db.set_account_reauth(&here.id, true).unwrap();
    assert!(phone.sync().applied.signed_in.is_empty());
    assert!(phone.account("anna@work.test").needs_reauth);

    // A password never goes to a server it was not typed for.
    let pad = Computer::new("ipad", &icloud);
    let mut own = pad.add_mailbox("anna@work.test", "mine");
    pad.db.delete_account(&own.id).unwrap();
    own.server_config.imap_host = "imap.elsewhere.test".into();
    own.needs_reauth = true;
    pad.insert(&own);
    pad.after(3 * HOUR).join();
    assert_eq!(pad.password("anna@work.test").as_deref(), Some("mine"));
    assert_eq!(pad.account("anna@work.test").server_config.imap_host, "imap.elsewhere.test");
}

#[test]
fn a_device_restored_without_its_passwords_gets_them_again() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.use_assistant(DEEPSEEK, "deepseek-flash", Some("sk-1"));
    mac.join();
    phone.join();
    let before = icloud.files("store");

    // A backup of a phone has everything but what was in its credential store.
    phone.vault.logins.lock().unwrap().clear();
    phone.vault.keys.lock().unwrap().clear();
    let applied = phone.after(HOUR).sync().applied;
    assert_eq!(applied.signed_in, [phone.account("anna@work.test").id]);
    assert_eq!(applied.services, [Service::Assistant]);
    assert_eq!((phone.password("anna@work.test").as_deref(), phone.key().as_deref()), (Some("p"), Some("sk-1")));
    assert!(icloud.files("store") == before, "what is missing here was taken from iCloud too");
    assert_settled(&icloud, &[&mac, &phone]);

    // A key the reader takes away goes from iCloud, and stays on the devices that have it.
    phone.vault.keys.lock().unwrap().clear();
    phone.after(HOUR).use_assistant(DEEPSEEK, "deepseek-flash", None);
    phone.sync();
    assert_eq!(icloud.shelf("ai")["assistant"].value.as_ref().unwrap().get("key"), None);
    mac.sync();
    assert_eq!((mac.key().as_deref(), phone.key()), (Some("sk-1"), None));
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn a_credential_store_that_is_locked_takes_nothing_away() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.use_assistant(DEEPSEEK, "deepseek-flash", Some("sk-1"));
    mac.join();
    mac.vault.locked.store(true, Ordering::SeqCst);
    mac.after(HOUR).sync();
    phone.join();
    assert_eq!((phone.password("anna@work.test").as_deref(), phone.key().as_deref()), (Some("p"), Some("sk-1")));

    // What changed elsewhere in the meantime is newer than what can be read here again.
    phone.after(2 * HOUR).set_password(&phone.account("anna@work.test").id, "new");
    phone.use_assistant(DEEPSEEK, "deepseek-pro", Some("sk-2"));
    phone.sync();
    assert_eq!(mac.after(HOUR).sync().applied, Applied::default());
    mac.vault.locked.store(false, Ordering::SeqCst);
    assert_eq!(mac.after(HOUR).sync().applied.services, [Service::Assistant]);
    assert_eq!((mac.key().as_deref(), mac.db.read_ai_config().unwrap().model.as_str()), (Some("sk-2"), "deepseek-pro"));
    assert_eq!(icloud.shelf("mailboxes")["anna@work.test login"].value.as_ref().unwrap()["password"], "new");
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn a_sign_in_token_that_is_renewed_all_the_time_is_shared_now_and_then() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    let there = mac.add_outlook("anna@outlook.test", "token 1");
    mac.join();
    phone.join();
    let token = || icloud.shelf("mailboxes")["anna@outlook.test login"].value.clone().unwrap()["refresh"].clone();
    for (device, id) in [(&mac, there.id), (&phone, phone.account("anna@outlook.test").id)] {
        device.after(DAY).set_token(&id, "token 2");
        device.sync();
        assert_eq!(token(), "token 1");
    }
    assert_settled(&icloud, &[&mac, &phone]);
    mac.after(20 * DAY).sync();
    assert_eq!(token(), "token 2");
}

#[test]
fn to_dos_are_the_same_everywhere() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    phone.join();
    let (on_mac, _) = mac.letter("anna@work.test", "offer@example.test", "");
    let (on_phone, _) = phone.letter("anna@work.test", "offer@example.test", "");
    let rounds = |time: i64| {
        for device in [&mac, &phone, &mac] {
            device.after(time).sync();
        }
        assert_eq!(mac.todos(), phone.todos());
        mac.todos()
    };

    // Both looked through the letter by themselves, and found it in other words.
    mac.find_todos(&on_mac, &["Answer Ben", "Send the plan"]);
    phone.after(1).find_todos(&on_phone, &["Reply to Ben"]);
    assert_eq!(rounds(HOUR).keys().collect::<Vec<_>>(), ["Answer Ben", "Send the plan"]);

    phone.db.update_mail_todo(&phone.todo("Answer Ben"), Some(true)).unwrap();
    phone.db.rename_mail_todo(&phone.todo("Send the plan"), "Send the new plan").unwrap();
    assert_eq!(rounds(HOUR), BTreeMap::from([("Answer Ben".into(), true), ("Send the new plan".into(), false)]));

    // The letter was archived on the server: it is a new one here, but the same letter.
    mac.letter_in("anna@work.test", "archive", "offer@example.test", "");
    mac.run(&format!("DELETE FROM messages WHERE id = '{on_mac}'"));
    assert!(mac.todos().is_empty());
    assert_eq!(rounds(HOUR).len(), 2);

    // Taken away by the reader, one and then the other.
    mac.db.update_mail_todo(&mac.todo("Answer Ben"), None).unwrap();
    assert_eq!(rounds(HOUR).len(), 1);
    phone.db.update_mail_todo(&phone.todo("Send the new plan"), None).unwrap();
    assert!(rounds(HOUR).is_empty());

    // The reader's own, for one mailbox and for all.
    let account = mac.account("anna@work.test").id;
    let id = mac.db.add_mail_todo("Buy a desk", Some(&account), Some("2026-12-31")).unwrap();
    phone.db.add_mail_todo("Call Mum", None, None).unwrap();
    assert_eq!(rounds(HOUR).len(), 2);
    let here = phone.account("anna@work.test").id;
    assert_eq!(phone.list::<String>("SELECT id, account_id FROM mail_todos WHERE title = 'Buy a desk'"), [(id.clone(), here)]);
    assert_eq!(phone.list::<String>("SELECT id, due_on FROM mail_todos WHERE title = 'Buy a desk'"), [(id.clone(), "2026-12-31".into())]);
    mac.db.update_mail_todo(&mac.todo("Call Mum"), Some(true)).unwrap();
    phone.db.update_mail_todo(&id, None).unwrap();
    assert_eq!(rounds(HOUR), BTreeMap::from([("Call Mum".into(), true)]));

    // What is done leaves iCloud after a while, but not the devices.
    mac.after(100 * DAY).db.add_mail_todo("Water the plants", None, None).unwrap();
    phone.after(100 * DAY);
    assert_eq!(rounds(HOUR).len(), 2);
    assert_eq!(icloud.shelf("todos").values().filter(|entry| entry.value.is_some()).count(), 1);
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn removing_a_mailbox_takes_no_to_dos_away_elsewhere() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    phone.join();
    for device in [&mac, &phone] {
        let (letter, thread) = device.letter("anna@work.test", "offer@example.test", "");
        device.sync();
        if device.kind == "mac" {
            device.find_todos(&letter, &["Answer Ben"]);
            device.put_off(&thread, Some(START + 5 * DAY));
            device.db.add_mail_todo("Buy a desk", Some(&device.account("anna@work.test").id), None).unwrap();
            device.after(HOUR).sync();
        }
    }
    assert_eq!((phone.todos().len(), phone.put_off_until().len()), (2, 1));
    phone.after(2 * HOUR).db.delete_account(&phone.account("anna@work.test").id).unwrap();
    phone.sync();
    mac.sync();
    assert!(phone.todos().is_empty());
    assert_eq!((mac.todos().len(), mac.put_off_until().len()), (2, 1));
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn a_conversation_put_off_on_one_device_is_put_off_on_all() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    phone.join();
    let (_, on_mac) = mac.letter("anna@work.test", "offer@example.test", "");
    let (_, on_phone) = phone.letter("anna@work.test", "offer@example.test", "");
    let until = |device: &Computer| device.put_off_until().first().map(|(_, until)| *until);

    mac.after(HOUR).put_off(&on_mac, Some(START + 3 * DAY));
    mac.sync();
    assert!(phone.sync().applied.later);
    assert_eq!(until(&phone), Some(START + 3 * DAY));

    // An answer came meanwhile, and the phone puts it off for longer.
    phone.after(2 * HOUR).letter("anna@work.test", "answer@example.test", "<offer@example.test>");
    mac.after(2 * HOUR).letter("anna@work.test", "answer@example.test", "<offer@example.test>");
    phone.put_off(&on_phone, Some(START + 6 * DAY));
    phone.sync();
    mac.sync();
    assert_eq!((until(&mac), mac.put_off_until().len()), (Some(START + 6 * DAY), 1));
    assert_settled(&icloud, &[&mac, &phone]);

    mac.after(HOUR).put_off(&on_mac, None);
    mac.sync();
    phone.sync();
    assert_eq!((until(&mac), until(&phone)), (None, None));
    assert_eq!(phone.list::<bool>("SELECT id, in_inbox FROM threads"), [(on_phone, true)]);

    // Both put it off while they were apart, each naming another letter of it.
    mac.after(HOUR).put_off(&on_mac, Some(START + 8 * DAY));
    let changed = |shelf: &mut Shelf| {
        let entry = Entry { at: mac.now.get() + HOUR, device: "x".into(), value: Some(json!(START + 9 * DAY)) };
        shelf.insert("anna@work.test offer@example.test".into(), entry);
    };
    mac.sync();
    icloud.change("later", changed);
    phone.sync();
    mac.sync();
    assert_eq!((until(&mac), until(&phone)), (Some(START + 9 * DAY), Some(START + 9 * DAY)));
    assert_eq!(icloud.shelf("later").values().filter(|entry| entry.value.is_some()).count(), 1);
    assert_settled(&icloud, &[&mac, &phone]);

    // When its time comes, every device brings it back by itself.
    for device in [&mac, &phone] {
        device.after(12 * DAY).run("UPDATE threads SET snooze_until = NULL, in_inbox = 1");
        assert_eq!(device.sync().applied, Applied::default());
    }
    let pad = Computer::new("ipad", &icloud);
    pad.after(12 * DAY).join();
    pad.letter("anna@work.test", "offer@example.test", "");
    pad.sync();
    assert_eq!(until(&pad), None);
}

#[test]
fn templates_keep_their_order_and_a_list_that_cannot_be_read_is_not_a_removal() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    let template = |id: &str, name: &str| json!({ "id": id, "name": name, "html": format!("<p>{name}</p>") });
    mac.set_templates(json!([template("b", "Bye"), template("a", "Hello")]));
    mac.join();
    phone.join();
    assert_eq!(phone.templates().len(), 2);
    mac.after(HOUR).set_templates(json!([template("c", "Later"), template("b", "Bye now"), template("a", "Hello")]));
    mac.sync();
    phone.sync();
    assert_eq!(phone.templates().iter().filter(|name| *name == "Bye now").count(), 1);
    assert_eq!(phone.templates().len(), 3);
    phone.after(2 * HOUR).set_templates(json!([template("c", "Later")]));
    phone.sync();
    mac.sync();
    assert_eq!(mac.templates(), ["Later"]);

    mac.db.in_transaction(|conn| store::store_json(conn, TEMPLATES, &json!("not a list"))).unwrap();
    mac.after(HOUR).sync();
    phone.sync();
    assert_eq!((mac.templates(), phone.templates()), (vec!["Later".to_owned()], vec!["Later".to_owned()]));

    // One with a big picture in it stays where it is, and the reader is told.
    let mut big = template("p", "Poster");
    big["html"] = json!("x".repeat(80_000));
    mac.after(HOUR).set_templates(json!([big, template("c", "Later")]));
    assert_eq!(mac.sync().contents.long_templates, ["Poster"]);
    phone.sync();
    assert_eq!((mac.templates().len(), phone.templates().len()), (2, 1));
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn an_inactive_ai_profile_stays_on_its_device() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.use_assistant("http://localhost:11434/v1", "local-model", None);
    mac.use_assistant(DEEPSEEK, "deepseek-flash", Some("sk-1"));
    mac.join();
    phone.join();
    assert_eq!(mac.db.read_ai_config().unwrap().provider_configs["custom"].model, "local-model");
    let shared = phone.db.read_ai_config().unwrap();
    assert_eq!(shared.model, "deepseek-flash");
    assert!(shared.provider_configs.is_empty());
    let shelf = icloud.shelf("ai");
    assert!(shelf["assistant"].value.as_ref().unwrap()["config"].get("providerConfigs").is_none());
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn an_ai_service_on_this_computer_stays_here() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.use_assistant("http://localhost:11434/v1", "llama", None);
    mac.join();
    assert!(phone.join().applied.services.is_empty());
    assert!(icloud.shelf("ai").is_empty());

    phone.after(HOUR).use_assistant(DEEPSEEK, "deepseek-flash", Some("sk-1"));
    phone.sync();
    assert!(mac.sync().applied.services.is_empty());
    assert_eq!(mac.db.read_ai_config().unwrap().model, "llama");

    // A key that is missing in iCloud is kept here.
    let pad = Computer::new("ipad", &icloud);
    pad.join();
    icloud.change("ai", |shelf| {
        let entry = shelf.get_mut("assistant").unwrap();
        (entry.at, entry.value) = (START + DAY, Some(json!({ "config": { "enabled": true, "providerPreset": "deepseek",
            "baseUrl": DEEPSEEK, "model": "deepseek-pro", "autoAnalyzePhishing": true } })));
    });
    assert_eq!(pad.after(DAY).sync().applied.services, [Service::Assistant]);
    let config = pad.db.read_ai_config().unwrap();
    assert_eq!((config.model.as_str(), config.has_api_key), ("deepseek-pro", true));
}

#[test]
fn what_a_newer_waft_wrote_is_kept_and_not_used() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.change_settings(|settings| settings.send_delay_seconds = 5);
    mac.join();
    phone.join();
    let entry = |value: Value| Entry { at: START + HOUR, device: "new".into(), value: Some(value) };
    icloud.change("settings", |shelf| {
        shelf.insert("sendDelaySeconds".into(), entry(json!({ "after": "lunch" })));
        shelf.insert("moonPhase".into(), entry(json!("full")));
    });
    icloud.change("templates", |shelf| _ = shelf.insert("n".into(), entry(json!({ "blocks": [] }))));
    icloud.change("ai", |shelf| _ = shelf.insert("telepathy".into(), entry(json!({ "config": {} }))));
    for device in [&mac, &phone] {
        assert_eq!(device.sync().applied, Applied::default());
        assert_eq!(device.settings().send_delay_seconds, 5);
    }
    assert_eq!(icloud.shelf("settings")["moonPhase"].value, Some(json!("full")));
    // Until the reader sets it again.
    mac.after(DAY).change_settings(|settings| settings.send_delay_seconds = 20);
    mac.sync();
    phone.sync();
    assert_eq!(phone.settings().send_delay_seconds, 20);
}

#[test]
fn a_device_waits_for_the_key() {
    let (icloud, keychain) = (Dir::new(), Dir::new());
    let mac = Computer::new("mac", &icloud);
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    let phone = Computer::with_keys("iphone", &icloud, &keychain);
    phone.add_mailbox("anna@home.test", "h");
    assert_eq!(round::look(&phone.cloud, &phone.ring).unwrap(), Look::Locked);
    let before = icloud.files("store");
    round::turn_on(phone.device()).unwrap();
    assert_eq!(phone.round(), Outcome::Locked);
    assert!(icloud.files("store") == before);

    icloud.deliver(&keychain, "keys", |_| true);
    assert_eq!(phone.sync().contents.mailboxes, ["anna@home.test", "anna@work.test"]);
    assert_eq!((phone.accounts().len(), icloud.files("keys").len()), (2, 1));
}

#[test]
fn a_device_can_start_over_when_the_key_is_lost() {
    let (icloud, keychain) = (Dir::new(), Dir::new());
    let mac = Computer::new("mac", &icloud);
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    let phone = Computer::with_keys("iphone", &icloud, &keychain);
    phone.add_mailbox("anna@home.test", "h");
    round::turn_on(phone.device()).unwrap();
    assert!(matches!(round::round(phone.device(), true).unwrap(), Outcome::Synced(_)));
    // Now the Mac waits for the phone's key, and then has both.
    assert_eq!(mac.round(), Outcome::Locked);
    keychain.deliver(&icloud, "keys", |_| true);
    assert_eq!(mac.sync().contents.mailboxes, ["anna@home.test", "anna@work.test"]);
    phone.sync();
    assert_eq!(phone.accounts().len(), 2);
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn two_devices_that_begin_at_the_same_moment_find_together() {
    let (first, second) = (Dir::new(), Dir::new());
    let (mac, phone) = (Computer::new("mac", &first), Computer::new("iphone", &second));
    mac.add_mailbox("anna@work.test", "p");
    mac.change_settings(|settings| settings.block_remote_images = true);
    phone.add_mailbox("anna@home.test", "h");
    mac.join();
    phone.join();
    // Each made a key. Of every shelf, iCloud keeps the one it got last.
    for (from, to) in [(&first, &second), (&second, &first)] {
        from.deliver(to, "keys", |_| true);
    }
    first.deliver(&second, "store", |name| name < "v1.m");
    second.deliver(&first, "store", |_| true);
    mac.sync();
    first.deliver(&second, "store", |_| true);
    phone.sync();
    second.deliver(&first, "store", |_| true);
    mac.sync();
    for device in [&mac, &phone] {
        assert_eq!(device.accounts().len(), 2);
        assert!(device.settings().block_remote_images);
    }
    let sealed_with: std::collections::BTreeSet<_> = first.files("store").values().filter_map(|bytes| seal::key_id(bytes)).collect();
    assert_eq!(sealed_with.len(), 1);
    assert_settled(&first, &[&mac]);
}

#[test]
fn turning_off_keeps_everything_and_deleting_turns_every_device_off() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    phone.join();

    round::turn_off(phone.after(HOUR).device(), false).unwrap();
    assert_eq!(phone.round(), Outcome::Off);
    mac.after(2 * HOUR).change_settings(|settings| settings.block_remote_images = true);
    let synced = mac.sync();
    assert_eq!(synced.contents.devices.len(), 1);
    phone.round();
    assert!(!phone.settings().block_remote_images);
    assert_eq!(phone.accounts().len(), 1);
    phone.after(2 * HOUR).join();
    assert!(phone.settings().block_remote_images);

    round::turn_off(mac.after(HOUR).device(), true).unwrap();
    assert_eq!(icloud.files("store").into_keys().collect::<Vec<_>>(), ["v1.erased"]);
    assert!(icloud.files("keys").is_empty());
    assert_eq!((phone.round(), phone.round()), (Outcome::Erased, Outcome::Off));
    assert_eq!((mac.accounts().len(), phone.accounts().len()), (1, 1));
    assert_eq!(round::look(&phone.cloud, &phone.ring).unwrap(), Look::Nothing);

    // Turned on again on one, at once: with a new key, and the other stays off.
    phone.now.set(START);
    assert_eq!(phone.join().contents.devices.len(), 1);
    assert_eq!(mac.round(), Outcome::Off);
    mac.join();
    assert_settled(&icloud, &[&mac, &phone]);
}

#[test]
fn nothing_goes_to_an_icloud_that_was_emptied_without_asking() {
    let icloud = Dir::new();
    let mac = Computer::new("mac", &icloud);
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    let empty = || {
        for name in icloud.files("store").keys() {
            std::fs::remove_file(icloud.0.join("store").join(name)).unwrap();
        }
    };
    // In the first hours it is one that hasn't taken what was written.
    empty();
    mac.after(HOUR).sync();
    assert_eq!(icloud.files("store").len(), 2);
    mac.after(2 * DAY).sync();
    empty();
    assert_eq!((mac.round(), mac.round()), (Outcome::Emptied, Outcome::Emptied));
    assert!(icloud.files("store").is_empty());
    assert!(matches!(round::round(mac.device(), true).unwrap(), Outcome::Synced(_)));
    assert_eq!(icloud.files("store").len(), 2);
    mac.sync();

    // Another Apple account: at any time.
    let phone = Computer::new("iphone", &icloud);
    phone.join();
    empty();
    round::account_changed(&phone.db).unwrap();
    assert_eq!(phone.round(), Outcome::Emptied);
}

#[test]
fn a_round_can_be_cut_off_anywhere() {
    // Three shelves have something: mailboxes, templates and devices.
    for writes in 0..3 {
        let icloud = Dir::new();
        let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
        mac.add_mailbox("anna@work.test", "p");
        mac.set_templates(json!([{ "id": "t1", "name": "Thanks", "html": "<p>Thank you!</p>" }]));
        mac.cloud.writes_left.store(writes, Ordering::SeqCst);
        round::turn_on(mac.device()).unwrap();
        assert_eq!(round::round(mac.device(), false), Err("cut off".into()));
        // The other device joins in between, with something of its own.
        phone.add_mailbox("anna@home.test", "h");
        phone.after(HOUR).join();
        mac.cloud.writes_left.store(usize::MAX, Ordering::SeqCst);
        mac.after(2 * HOUR).sync();
        phone.sync();
        mac.sync();
        for device in [&mac, &phone] {
            assert_eq!((device.accounts().len(), device.templates().len()), (2, 1), "after {writes} writes");
        }
        assert_settled(&icloud, &[&mac, &phone]);
    }
}

#[test]
fn a_database_that_takes_nothing_stays_as_it_was() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.set_templates(json!([{ "id": "t1", "name": "Thanks", "html": "<p>Thank you!</p>" }]));
    mac.join();
    round::turn_on(phone.device()).unwrap();
    phone.run("CREATE TRIGGER full BEFORE INSERT ON accounts BEGIN SELECT RAISE(ABORT, 'disk full'); END");
    let before = icloud.files("store");
    assert!(round::round(phone.device(), false).unwrap_err().contains("disk full"));
    assert!(phone.templates().is_empty() && phone.accounts().is_empty());
    assert_eq!(Memory::read(&phone.db).unwrap().last_synced_at, None);
    assert!(icloud.files("store") == before);
    phone.run("DROP TRIGGER full");
    phone.sync();
    assert_eq!((phone.templates().len(), phone.accounts().len()), (1, 1));
}

#[test]
fn a_damaged_shelf_is_written_again() {
    let icloud = Dir::new();
    let (mac, phone) = (Computer::new("mac", &icloud), Computer::new("iphone", &icloud));
    mac.add_mailbox("anna@work.test", "p");
    mac.join();
    phone.join();
    let place = icloud.0.join("store/v1.mailboxes");
    let mut sealed = std::fs::read(&place).unwrap();
    *sealed.last_mut().unwrap() ^= 1;
    for damaged in [sealed, b"hello".to_vec(), Vec::new()] {
        std::fs::write(&place, damaged).unwrap();
        assert_eq!(mac.sync().contents.mailboxes, ["anna@work.test"]);
        let pad = Computer::new("ipad", &icloud);
        assert_eq!(pad.join().applied.added.len(), 1);
        round::turn_off(pad.device(), false).unwrap();
    }
    // What this device remembers can be damaged too: it then joins anew.
    let memory = mac.db.stored_json("icloud_sync_v1").unwrap().unwrap();
    let mut broken = memory.clone();
    broken["held"] = json!("AAAA");
    mac.db.in_transaction(|conn| store::store_json(conn, "icloud_sync_v1", &broken)).unwrap();
    mac.sync();
    assert_eq!(mac.accounts().len(), 1);
    assert_settled(&icloud, &[&mac, &phone]);
}

/// The whole thing as the apps run it: two copies of the mail code, their loops and events.
#[test]
fn two_running_apps_keep_each_other_up_to_date() {
    let icloud = Dir::new();
    let open = |name: &str| {
        let core = Core::open(icloud.0.join(name)).unwrap();
        if name == "phone" {
            core.set_icloud_device("Anna's iPhone", "iphone");
        }
        core.start_icloud_in(&icloud.0).unwrap();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        core.subscribe(move |event| {
            if let MailEvent::Other { name, .. } = event {
                sink.lock().unwrap().push(name.clone());
            }
        })
        .forever();
        (core, heard)
    };
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    use tauri::async_runtime::block_on as run;
    let ((mac, _), (phone, heard)) = (open("mac"), open("phone"));
    assert_eq!(mac.icloud_status().access, ICloudAccess::Ready);
    assert!(!mac.icloud_status().on);

    let status = run(mac.turn_on_icloud()).unwrap();
    assert!(status.on && status.issue.is_none() && status.last_synced_at.is_some());
    let status = run(phone.turn_on_icloud()).unwrap();
    assert_eq!(status.devices.iter().filter(|device| device.this_device && device.kind == "iphone").count(), 1);
    assert_eq!(status.devices.len(), 2);

    // A template and a setting get to the other one without a word from the reader.
    heard.lock().unwrap().clear();
    let templates = TEMPLATES.strip_prefix("ui.").unwrap();
    mac.set_ui_value(templates, r#"[{"id":"t1","name":"Thanks","html":"<p>Thank you!</p>"}]"#).unwrap();
    mac.update_settings(|settings| settings.block_remote_images = true).unwrap();
    wait("the phone never heard of it", &|| phone.settings().unwrap().block_remote_images);
    wait("the interface was not told", &|| {
        let heard = heard.lock().unwrap();
        [TEMPLATES_CHANGED, crate::webdav::ACCOUNT_SYNC_CHANGED].iter().all(|name| heard.iter().any(|one| one == name))
    });
    assert!(phone.ui_value(templates).unwrap().unwrap().contains("Thanks"));

    // Deleted from iCloud on one: off on the other, by itself.
    heard.lock().unwrap().clear();
    assert!(!run(mac.turn_off_icloud(true)).unwrap().on);
    wait("the phone stayed on", &|| !phone.icloud_status().on);
    wait("the interface was not told", &|| heard.lock().unwrap().iter().any(|name| name == ICLOUD_CHANGED));
    assert!(phone.settings().unwrap().block_remote_images);
}

#[test]
fn a_new_device_asks_for_what_is_new_while_waft_is_in_front() {
    use tauri::async_runtime::block_on as run;
    let icloud = Dir::new();
    let mac = Core::open(icloud.0.join("mac")).unwrap();
    mac.start_icloud_in(&icloud.0).unwrap();
    let phone = Core::open(icloud.0.join("phone")).unwrap();
    let (folder, asked) = (Folder::new(&icloud.0).unwrap(), Arc::new(AtomicUsize::new(0)));
    let cloud = Untold { folder: folder.clone(), here: Mutex::default(), asked: asked.clone(), changed: Mutex::default() };
    start_with(&phone, Some(Platform { cloud: Box::new(cloud), ring: Box::new(folder) }));
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    // The Mac begins while the phone already shows its first page.
    run(mac.turn_on_icloud()).unwrap();
    assert!(phone.icloud_status().devices.is_empty());
    run(phone.sync_icloud()).unwrap();
    wait("the page did not find the Mac", &|| phone.icloud_status().devices.len() == 1);
    assert_eq!(run(phone.turn_on_icloud()).unwrap().devices.len(), 2);

    // Nobody looks at the phone: no need to ask.
    let before = asked.load(Ordering::SeqCst);
    mac.update_settings(|settings| settings.block_remote_images = true).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(asked.load(Ordering::SeqCst), before);
    assert!(!phone.settings().unwrap().block_remote_images);
    phone.set_window_in_use(true);
    wait("the phone did not ask", &|| phone.settings().unwrap().block_remote_images);

    // Once it is told of what is new, it hardly has to.
    let state = phone.icloud().unwrap();
    *lock(&state.new_until) = None;
    std::thread::sleep(Duration::from_millis(1100));
    let before = asked.load(Ordering::SeqCst);
    for _ in 0..3 {
        run(phone.sync_icloud()).unwrap();
    }
    assert_eq!(asked.load(Ordering::SeqCst), before);
}
