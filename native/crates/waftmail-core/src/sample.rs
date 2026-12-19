//! Fills an empty database with the synthetic mailbox in `native/fixtures/ui/main-window.json`
//! (the data the React reference capture and the GPUI client's sample mode show), through the
//! database's own `insert_account`, `ensure_default_folders`, `upsert_folder`,
//! `update_folder_meta` and `upsert_message`. Message ids, folder locations, labels and
//! threading keys follow what Gmail sync (`mail/gmail.rs`) and IMAP sync (`mail/imap.rs`)
//! write; threading, counts, one-time codes and security verdicts are worked out by the app's
//! own database code.
//!
//! Everything is fictional (example.test / *.example addresses). Nothing is sent anywhere.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{Local, TimeZone};
use serde::Deserialize;

use crate::db::UpsertMessageInput;
use crate::models::{Account, AttachmentInfo, AuthMethod, Participant, ProviderKind, ServerConfig};
use crate::providers::presets::capabilities_for;
use crate::{Core, Error, Result};

/// The fixture file and the directory of mail bodies, under the `native/` directory.
pub fn fixture_paths(native_root: &Path) -> (PathBuf, PathBuf) {
    (native_root.join("fixtures/ui/main-window.json"), native_root.join("fixtures/mail"))
}

/// What was stored.
#[derive(Debug, Clone)]
pub struct Seeded {
    /// The fixture's clock ("now"), local time, in milliseconds.
    pub now_ms: i64,
    pub account_ids: Vec<String>,
    pub threads: Vec<SeededThread>,
}

#[derive(Debug, Clone)]
pub struct SeededThread {
    /// `t01` … `t16`.
    pub fixture_id: String,
    pub account_id: String,
    /// The conversation id the database gave it.
    pub thread_id: String,
    /// Oldest first; the last one is the fixture's message, with its body file.
    pub message_ids: Vec<String>,
    pub body_file: PathBuf,
}

/// Which sync path's row shapes an account gets.
#[derive(Clone, Copy)]
enum Shape {
    /// Gmail with OAuth: the Gmail API (`mail/gmail.rs`).
    GmailApi,
    /// Everything else here: IMAP (`mail/imap.rs`).
    Imap,
}

const IMAP_UID_VALIDITY: i64 = 1;

#[derive(Deserialize)]
struct Fixture {
    now: [u32; 5],
    accounts: Vec<FixtureAccount>,
    folders: Vec<FixtureFolder>,
    threads: Vec<FixtureThread>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureAccount {
    id: String,
    email: String,
    display_name: String,
    provider: String,
    auth_method: String,
    color: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureFolder {
    account_id: String,
    role: String,
    name: String,
    #[serde(default)]
    color: Option<String>,
}

#[derive(Deserialize)]
struct FixtureThread {
    id: String,
    account: String,
    fixture: String,
    from: (String, String),
    subject: String,
    snippet: String,
    /// Minutes before `now`.
    ago: i64,
    #[serde(default)]
    unread: bool,
    #[serde(default)]
    starred: bool,
    #[serde(default)]
    attachments: bool,
    /// Messages in the conversation; 1 when absent.
    #[serde(default)]
    count: Option<usize>,
    #[serde(default)]
    labels: Vec<String>,
}

/// Seeds `core`'s database from the fixture. Refuses a database that already has an account,
/// so it can never mix sample mail into a real mailbox.
pub fn seed_ui_fixture(core: &Core, fixture_json: &Path, mail_dir: &Path) -> Result<Seeded> {
    let text = std::fs::read_to_string(fixture_json)
        .map_err(|e| Error::from(format!("cannot read {}: {e}", fixture_json.display())))?;
    let fixture: Fixture = serde_json::from_str(&text)
        .map_err(|e| Error::from(format!("cannot parse {}: {e}", fixture_json.display())))?;
    if !core.list_accounts()?.is_empty() {
        return Err("the database already has accounts; sample mail is only seeded into an empty one".into());
    }
    let db = core.database();
    let [y, mo, d, h, mi] = fixture.now;
    let now_ms = Local
        .with_ymd_and_hms(y as i32, mo, d, h, mi, 0)
        .single()
        .ok_or("the fixture's clock is not a valid local time")?
        .timestamp_millis();

    let mut accounts = BTreeMap::new();
    for a in &fixture.accounts {
        let provider = ProviderKind::from_str(&a.provider);
        let auth_method = AuthMethod::from_str(&a.auth_method);
        let shape = if provider == ProviderKind::Gmail && auth_method == AuthMethod::Oauth {
            Shape::GmailApi
        } else {
            Shape::Imap
        };
        // A password account keeps its servers; OAuth accounts store none (as the demo).
        let server_config = match auth_method {
            AuthMethod::Password => ServerConfig {
                imap_host: "imap.example.test".into(),
                imap_port: 993,
                imap_tls: true,
                pop3: None,
                receive_only: false,
                smtp_host: "smtp.example.test".into(),
                smtp_port: 465,
                smtp_tls: "tls".into(),
                needs_imap_id: false,
                oauth_client_id: None,
                login_name: None,
            },
            _ => ServerConfig::default(),
        };
        db.insert_account(&Account {
            id: a.id.clone(),
            email: a.email.clone(),
            display_name: a.display_name.clone(),
            capabilities: capabilities_for(&provider),
            provider,
            auth_method,
            color: a.color.clone(),
            signature: String::new(),
            server_config,
            needs_reauth: false,
            last_synced_at: Some(now_ms - 60_000),
            unread_count: 0,
            created_at: now_ms - 400 * 86_400_000,
        })?;
        db.ensure_default_folders(&a.id)?;
        let owner = Participant { name: a.display_name.clone(), email: a.email.clone() };
        accounts.insert(a.id.clone(), (shape, owner, BTreeMap::new()));
    }

    // System folders take the fixture's names (the app creates them with Chinese names).
    // Labels: a Gmail label is a folder whose remote name is the label id, as Gmail sync
    // stores it; the colour is then set as `update_folder_meta` does. On IMAP a label is a
    // folder of its own, named by its path.
    for (order, f) in fixture.folders.iter().enumerate() {
        let (shape, _, labels) = accounts
            .get_mut(&f.account_id)
            .ok_or_else(|| Error::from(format!("folder {} names an unknown account {}", f.name, f.account_id)))?;
        if f.role == "label" {
            let remote = match shape {
                Shape::GmailApi => format!("Label_{}", labels.len() + 1),
                Shape::Imap => f.name.clone(),
            };
            let id = db.upsert_folder(&f.account_id, &f.name, &remote, "label", None, order as i64 + 10)?;
            if let Some(color) = &f.color {
                db.update_folder_meta(&id, Some(color), None)?;
            }
            labels.insert(f.name.clone(), remote);
            continue;
        }
        let existing = db.list_folders(Some(&f.account_id))?;
        let folder = existing
            .iter()
            .find(|folder| folder.role == f.role && folder.is_system)
            .ok_or_else(|| Error::from(format!("no {} folder for {}", f.role, f.account_id)))?;
        if folder.name != f.name {
            db.upsert_folder(&f.account_id, &f.name, &folder.remote_name, &f.role, f.color.as_deref(), folder.sort_order)?;
        }
    }

    let mut threads = Vec::new();
    let mut next_uid: BTreeMap<String, i64> = BTreeMap::new();
    for t in &fixture.threads {
        let (shape, owner, labels) = accounts
            .get(&t.account)
            .ok_or_else(|| Error::from(format!("thread {} names an unknown account {}", t.id, t.account)))?;
        let body_file = mail_dir.join(format!("{}.html", t.fixture));
        let html = std::fs::read_to_string(&body_file)
            .map_err(|e| Error::from(format!("cannot read {}: {e}", body_file.display())))?;
        let text = mail_parser::decoders::html::html_to_text(&html);
        let sender = Participant { name: t.from.0.clone(), email: t.from.1.clone() };
        let domain = sender.email.rsplit_once('@').map_or("example.test", |(_, d)| d).to_owned();
        let latest = now_ms - t.ago * 60_000;
        let count = t.count.unwrap_or(1).max(1);
        let mut message_ids = Vec::new();
        let mut rfc_ids: Vec<String> = Vec::new();
        let mut thread_id = String::new();
        for index in 0..count {
            // Earlier messages alternate with the account owner's replies, so the message
            // before the fixture's own is a reply from the owner (kept in Sent).
            let from_end = count - 1 - index;
            let is_last = from_end == 0;
            let by_owner = from_end % 2 == 1;
            let (from, to) = if by_owner { (owner, &sender) } else { (&sender, owner) };
            let rfc_message_id = format!("<{}.{}@{domain}>", t.id, index + 1);
            let folder_id = format!("{}:{}", t.account, if by_owner { "sent" } else { "inbox" });
            // Ids, locations and labels as each sync path writes them (mail/gmail.rs,
            // mail/imap.rs): Gmail threads by its thread id, IMAP by the References chain.
            let (id, remote_uid, uid_validity, provider_msg_id, provider_thread_id, message_labels) = match shape {
                Shape::GmailApi => {
                    let gmail_id = format!("{}-{}", t.id, index + 1);
                    let label_ids = if is_last {
                        t.labels
                            .iter()
                            .map(|name| {
                                labels.get(name).cloned().ok_or_else(|| {
                                    Error::from(format!("thread {} has label {name}, which is not a folder", t.id))
                                })
                            })
                            .collect::<Result<Vec<_>>>()?
                    } else {
                        Vec::new()
                    };
                    (format!("{}:gmail:{gmail_id}", t.account), None, None, Some(gmail_id), Some(t.id.clone()), label_ids)
                }
                Shape::Imap => {
                    let uid = next_uid.entry(folder_id.clone()).or_insert(0);
                    *uid += 1;
                    let id = format!("{folder_id}:imap:{IMAP_UID_VALIDITY}:{uid}");
                    let key = format!("{folder_id}:{IMAP_UID_VALIDITY}:{uid}");
                    (id, Some(*uid), Some(IMAP_UID_VALIDITY), Some(key), None, Vec::new())
                }
            };
            let (html_body, text_body, snippet) = if is_last {
                // Sent as HTML with a plain-text alternative made from it, as most senders do.
                (html.clone(), text.clone(), t.snippet.clone())
            } else {
                earlier_message(&from.name, &to.name, &t.subject, index + 1, count)
            };
            let input = UpsertMessageInput {
                id: id.clone(),
                account_id: t.account.clone(),
                folder_id,
                remote_uid,
                uid_validity,
                provider_msg_id,
                provider_thread_id,
                rfc_message_id: rfc_message_id.clone(),
                in_reply_to: rfc_ids.last().cloned().unwrap_or_default(),
                references_header: rfc_ids.join(" "),
                subject: t.subject.clone(),
                snippet,
                from: from.clone(),
                reply_to: Vec::new(),
                to: vec![to.clone()],
                cc: Vec::new(),
                bcc: Vec::new(),
                date: latest - from_end as i64 * 47 * 60_000,
                is_unread: is_last && t.unread,
                is_starred: is_last && t.starred,
                is_answered: !is_last && !by_owner,
                is_draft: false,
                is_sent: by_owner,
                is_trash: false,
                is_spam: false,
                in_inbox: !by_owner,
                html_body,
                text_body,
                list_unsubscribe: None,
                list_unsubscribe_post: None,
                labels: message_labels,
                attachments: if is_last && t.attachments { sample_attachments(&id, &t.fixture) } else { Vec::new() },
                local_state: None,
            };
            thread_id = db.upsert_message(input)?;
            message_ids.push(id);
            rfc_ids.push(rfc_message_id);
        }
        threads.push(SeededThread {
            fixture_id: t.id.clone(),
            account_id: t.account.clone(),
            thread_id,
            message_ids,
            body_file,
        });
    }

    Ok(Seeded { now_ms, account_ids: fixture.accounts.iter().map(|a| a.id.clone()).collect(), threads })
}

/// A short earlier message of a conversation: (html, text, snippet).
fn earlier_message(from: &str, to: &str, subject: &str, number: usize, count: usize) -> (String, String, String) {
    let text = format!("Hi {to}, a note on \"{subject}\" ({number} of {count} in this conversation). Thanks, {from}");
    let html = format!(
        "<div style=\"font-family:-apple-system,sans-serif;line-height:1.6\"><p>Hi {to},</p>\
         <p>A note on “{subject}” ({number} of {count} in this conversation).</p><p>Thanks,<br>{from}</p></div>"
    );
    (html, text.clone(), text)
}

/// Attachment metadata for a conversation the fixture marks as having attachments. No files.
fn sample_attachments(message_id: &str, fixture: &str) -> Vec<AttachmentInfo> {
    let files: &[(&str, &str, i64)] = if fixture.contains("fapiao") || fixture.contains("invoice") {
        &[
            ("dzfp_26330000000012345678.pdf", "application/pdf", 182_340),
            ("dzfp_26330000000012345678.ofd", "application/ofd", 96_112),
        ]
    } else if fixture.contains("gallery") {
        &[
            ("coast-01.jpg", "image/jpeg", 2_481_664),
            ("coast-02.jpg", "image/jpeg", 2_210_816),
            ("coast-03.jpg", "image/jpeg", 2_734_080),
        ]
    } else {
        &[("attachment.pdf", "application/pdf", 48_000)]
    };
    files
        .iter()
        .enumerate()
        .map(|(n, (filename, mime_type, size))| AttachmentInfo {
            id: format!("{message_id}:att:{n}"),
            message_id: message_id.to_owned(),
            filename: (*filename).to_owned(),
            mime_type: (*mime_type).to_owned(),
            size: *size,
            is_inline: false,
            content_id: None,
            local_path: None,
            preview_data_url: None,
        })
        .collect()
}

/// The mailbox [`seed_large_mailbox`] adds to the fixture's two: (id, address).
pub const LARGE_EXTRA_ACCOUNT: (&str, &str) = ("acct-team", "team@lumen.example");

/// The fixture's accounts (`fixtures/ui/main-window.json`), (id, address), known without
/// reading the file: a packaged app must never read the build machine's source tree at start.
/// The test below keeps the two the same.
pub const FIXTURE_ACCOUNTS: [(&str, &str); 2] =
    [("acct-personal", "alex.chen@example.test"), ("acct-work", "alex@lumen.example")];

/// Whether an account is one the sample mailbox seeds (`--seed`, `--seed-large`): made-up
/// addresses whose servers don't exist.
pub fn is_sample_account(id: &str, email: &str) -> bool {
    FIXTURE_ACCOUNTS.iter().chain([&LARGE_EXTRA_ACCOUNT]).any(|(i, e)| *i == id && *e == email)
}

/// What [`seed_large_mailbox`] stored besides the fixture.
#[derive(Debug, Clone, Copy)]
pub struct LargeSeed {
    pub conversations: usize,
    pub messages: usize,
}

/// The fixture (see [`seed_ui_fixture`]), then `conversations` more made-up conversations
/// spread over three mailboxes (the fixture's two and [`LARGE_EXTRA_ACCOUNT`]) and their
/// folders and labels, older than the fixture's: for trying the list on a large mailbox.
/// Written in batches through the database's own sync write (`upsert_received_messages_batch`),
/// so threading, counts and labels are the app's. Deterministic: the same count gives the same
/// mailbox. Refuses a database that already has an account.
pub fn seed_large_mailbox(core: &Core, fixture_json: &Path, mail_dir: &Path, conversations: usize) -> Result<LargeSeed> {
    let seeded = seed_ui_fixture(core, fixture_json, mail_dir)?;
    let db = core.database();
    let (team_id, team_email) = LARGE_EXTRA_ACCOUNT;
    db.insert_account(&Account {
        id: team_id.into(),
        email: team_email.into(),
        display_name: "Lumen Team".into(),
        capabilities: capabilities_for(&ProviderKind::CustomImap),
        provider: ProviderKind::CustomImap,
        auth_method: AuthMethod::Password,
        color: "#0d9488".into(),
        signature: String::new(),
        server_config: ServerConfig {
            imap_host: "imap.example.test".into(),
            imap_port: 993,
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "smtp.example.test".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
            login_name: None,
        },
        needs_reauth: false,
        last_synced_at: Some(seeded.now_ms - 60_000),
        unread_count: 0,
        created_at: seeded.now_ms - 900 * 86_400_000,
    })?;
    db.ensure_default_folders(team_id)?;
    // A few more folders: IMAP folders of their own, and nested ones.
    for (account, name) in [
        ("acct-work", "Clients"),
        ("acct-work", "Invoices"),
        (team_id, "Projects"),
        (team_id, "Receipts"),
        (team_id, "Travel/2026"),
    ] {
        db.upsert_folder(account, name, name, "label", None, 40)?;
    }

    struct Mailbox {
        id: String,
        owner: Participant,
        gmail: bool,
        /// Folder id by role, and the labels: (folder id, remote name).
        roles: BTreeMap<String, String>,
        labels: Vec<(String, String)>,
    }
    let accounts = core.list_accounts()?;
    let mut mailboxes = Vec::new();
    for id in ["acct-personal", "acct-work", team_id] {
        let account = accounts.iter().find(|a| a.id == id).ok_or_else(|| Error::from(format!("no account {id}")))?;
        let folders = db.list_folders(Some(id))?;
        mailboxes.push(Mailbox {
            id: id.into(),
            owner: Participant { name: account.display_name.clone(), email: account.email.clone() },
            gmail: account.provider == ProviderKind::Gmail && account.auth_method == AuthMethod::Oauth,
            roles: folders.iter().filter(|f| f.is_system).map(|f| (f.role.clone(), f.id.clone())).collect(),
            labels: folders.iter().filter(|f| f.role == "label").map(|f| (f.id.clone(), f.remote_name.clone())).collect(),
        });
    }

    const SENDERS: [(&str, &str); 12] = [
        ("Mira Okafor", "mira@northwind.example"),
        ("陈思远", "siyuan.chen@example.test"),
        ("Lumen Cloud", "billing@lumen-cloud.example"),
        ("Jonas Weber", "jonas@atelier.example"),
        ("Priya Raman", "priya@studio.example"),
        ("顺丰速运", "notice@sf.example"),
        ("Harbor Bank", "alerts@harbor-bank.example"),
        ("Sofia Marín", "sofia@ventana.example"),
        ("GitHub", "noreply@code.example"),
        ("刘晓", "liuxiao@example.test"),
        ("Tomás Lindqvist", "tomas@fjord.example"),
        ("Calendar", "calendar@lumen.example"),
    ];
    const TOPICS: [&str; 10] = [
        "Weekly sync notes",
        "Invoice for November",
        "项目进度更新",
        "Your order has shipped",
        "Design review feedback",
        "出差报销单",
        "Quarterly report draft",
        "Security alert for your account",
        "Team offsite planning",
        "会议纪要",
    ];
    // SplitMix64: the same numbers on every run.
    fn mix(mut z: u64) -> u64 {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    // From two days before the fixture's clock back over three years, newest first.
    let newest = seeded.now_ms - 2 * 86_400_000;
    let span: i64 = 3 * 365 * 86_400_000;
    let step = span / conversations.max(1) as i64;
    let mut next_uid: BTreeMap<String, i64> = BTreeMap::new();
    let mut batch: Vec<(UpsertMessageInput, Option<i64>)> = Vec::new();
    let mut messages = 0;
    for k in 0..conversations {
        let r = mix(k as u64);
        let mailbox = &mailboxes[k % mailboxes.len()];
        let (name, email) = SENDERS[(r % SENDERS.len() as u64) as usize];
        let sender = Participant { name: name.into(), email: email.into() };
        let topic = TOPICS[((r >> 8) % TOPICS.len() as u64) as usize];
        let subject = format!("{topic} #{}", conversations - k);
        let latest = newest - k as i64 * step - ((r >> 16) % 3_600_000) as i64;
        let place = (r >> 24) % 100;
        // (folder role, in the Inbox, a label)
        let label = (!mailbox.labels.is_empty()).then(|| &mailbox.labels[((r >> 32) % mailbox.labels.len() as u64) as usize]);
        let (role, in_inbox, label) = match place {
            0..=61 => ("inbox", true, None),
            62..=75 => ("archive", false, None),
            76..=81 => ("sent", false, None),
            82..=84 => ("drafts", false, None),
            85..=87 => ("trash", false, None),
            88..=89 => ("spam", false, None),
            // Filed in a label: a Gmail label on mail in the Inbox, an IMAP folder of its own.
            _ => match label {
                Some(label) if mailbox.gmail => ("inbox", true, Some(label)),
                Some(label) => ("label", false, Some(label)),
                None => ("inbox", true, None),
            },
        };
        let unread = role != "sent" && role != "drafts" && (r >> 40) % 100 < 25;
        let starred = (r >> 44) % 100 < 4;
        let attachments = (r >> 48) % 100 < 8;
        let count = if (r >> 52) % 100 < 20 { 2 + ((r >> 56) % 2) as usize } else { 1 };
        let mut rfc_ids: Vec<String> = Vec::new();
        for index in 0..count {
            let from_end = count - 1 - index;
            let is_last = from_end == 0;
            // The owner's own messages: a sent conversation, or the replies before the last.
            let by_owner = role == "sent" || role == "drafts" || (!is_last && from_end % 2 == 1);
            let (from, to) = if by_owner { (&mailbox.owner, &sender) } else { (&sender, &mailbox.owner) };
            let folder_role = match role {
                "label" if !by_owner => "label",
                "inbox" | "label" if by_owner => "sent",
                other => other,
            };
            let folder_id = match (folder_role, label) {
                ("label", Some((id, _))) => id.clone(),
                (role, _) => mailbox.roles.get(role).or_else(|| mailbox.roles.get("inbox")).cloned().unwrap_or_default(),
            };
            let rfc_message_id = format!("<large.{k}.{index}@{}>", email.rsplit_once('@').map_or("example.test", |(_, d)| d));
            let gmail_id = format!("large-{k}-{index}");
            let (id, remote_uid, uid_validity, provider_msg_id, provider_thread_id, labels) = if mailbox.gmail {
                let labels = label.filter(|_| is_last).map(|(_, remote)| vec![remote.clone()]).unwrap_or_default();
                (format!("{}:gmail:{gmail_id}", mailbox.id), None, None, Some(gmail_id), Some(format!("large-{k}")), labels)
            } else {
                let uid = next_uid.entry(folder_id.clone()).or_insert(0);
                *uid += 1;
                let key = format!("{folder_id}:{IMAP_UID_VALIDITY}:{uid}");
                (format!("{folder_id}:imap:{IMAP_UID_VALIDITY}:{uid}"), Some(*uid), Some(IMAP_UID_VALIDITY), Some(key), None, Vec::new())
            };
            let text = format!("Hi {}, a note on \"{subject}\" ({} of {count}). Thanks, {}", to.name, index + 1, from.name);
            let html = format!("<div style=\"font-family:-apple-system,sans-serif\"><p>Hi {},</p><p>A note on “{subject}” ({} of {count}).</p><p>Thanks,<br>{}</p></div>", to.name, index + 1, from.name);
            batch.push((
                UpsertMessageInput {
                    id: id.clone(),
                    account_id: mailbox.id.clone(),
                    folder_id,
                    remote_uid,
                    uid_validity,
                    provider_msg_id,
                    provider_thread_id,
                    rfc_message_id: rfc_message_id.clone(),
                    in_reply_to: rfc_ids.last().cloned().unwrap_or_default(),
                    references_header: rfc_ids.join(" "),
                    subject: subject.clone(),
                    snippet: text.clone(),
                    from: from.clone(),
                    reply_to: Vec::new(),
                    to: vec![to.clone()],
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    date: latest - from_end as i64 * 53 * 60_000,
                    is_unread: is_last && unread,
                    is_starred: is_last && starred,
                    is_answered: false,
                    is_draft: role == "drafts" && is_last,
                    is_sent: by_owner && role != "drafts",
                    is_trash: role == "trash",
                    is_spam: role == "spam",
                    in_inbox: in_inbox && !by_owner,
                    html_body: html,
                    text_body: text,
                    list_unsubscribe: None,
                    list_unsubscribe_post: None,
                    labels,
                    attachments: if is_last && attachments { sample_attachments(&id, "large") } else { Vec::new() },
                    local_state: None,
                },
                None,
            ));
            rfc_ids.push(rfc_message_id);
            messages += 1;
        }
        if batch.len() >= 500 {
            db.upsert_received_messages_batch(std::mem::take(&mut batch))?;
        }
    }
    db.upsert_received_messages_batch(batch)?;
    Ok(LargeSeed { conversations, messages })
}

#[cfg(test)]
mod fixture_account_tests {
    use super::*;

    #[test]
    fn the_fixture_accounts_are_the_fixture_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (fixture, _) = fixture_paths(&root);
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(fixture).unwrap()).unwrap();
        let accounts: Vec<(String, String)> = json["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| (a["id"].as_str().unwrap().to_owned(), a["email"].as_str().unwrap().to_owned()))
            .collect();
        let known: Vec<(String, String)> = FIXTURE_ACCOUNTS.iter().map(|(i, e)| (i.to_string(), e.to_string())).collect();
        assert_eq!(accounts, known, "FIXTURE_ACCOUNTS must list fixtures/ui/main-window.json's accounts");
        assert!(is_sample_account(LARGE_EXTRA_ACCOUNT.0, LARGE_EXTRA_ACCOUNT.1));
        assert!(!is_sample_account("acct-personal", "someone@else.example"));
    }
}
