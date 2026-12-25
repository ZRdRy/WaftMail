//! What the native Settings dialog saves: one change at a time onto what is stored, keeping
//! the other settings and any field this build doesn't know; the AI review switch without the
//! rest of the AI configuration; the sender name and signature of an account.

use std::path::{Path, PathBuf};

use waftmail_core::{AccountProfile, Core, MailboxProfile};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("waftmail-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn stored(core: &Core, key: &str) -> Option<serde_json::Value> {
    let conn = rusqlite::Connection::open(core.database_path()).unwrap();
    conn.query_row("SELECT value_json FROM kv_settings WHERE key = ?1", [key], |r| r.get::<_, String>(0))
        .ok()
        .map(|j| serde_json::from_str(&j).unwrap())
}

fn store(core: &Core, key: &str, value: &serde_json::Value) {
    let conn = rusqlite::Connection::open(core.database_path()).unwrap();
    conn.execute(
        "INSERT INTO kv_settings (key, value_json) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        rusqlite::params![key, value.to_string()],
    )
    .unwrap();
}

#[test]
fn a_change_keeps_other_settings_and_unknown_fields() {
    let dir = scratch("settings-update");
    let core = Core::open(&dir).unwrap();

    // Nothing saved yet: the change is saved on top of the defaults.
    let saved = core.update_settings(|s| s.confirm_before_trash = true).unwrap();
    assert!(saved.confirm_before_trash);
    assert!(core.settings().unwrap().confirm_before_trash);
    assert_eq!(core.settings().unwrap().theme, "system");

    // A newer desktop app stored a field this build doesn't know, and other choices.
    let mut json = stored(&core, "app_settings").unwrap();
    json["futureOption"] = serde_json::json!({ "level": 3 });
    json["language"] = "ja".into();
    json["accountOrganization"] = serde_json::json!({ "acct-1": { "alias": "Home", "group": "Personal" } });
    store(&core, "app_settings", &json);

    core.update_settings(|s| s.theme = "dark".into()).unwrap();
    core.update_settings(|s| s.text_zoom = 1.25).unwrap();
    let after = stored(&core, "app_settings").unwrap();
    assert_eq!(after["theme"], "dark");
    assert_eq!(after["textZoom"], 1.25);
    assert_eq!(after["futureOption"], serde_json::json!({ "level": 3 }), "an unknown field is kept");
    assert_eq!(after["language"], "ja");
    assert_eq!(after["confirmBeforeTrash"], true);
    assert_eq!(after["accountOrganization"]["acct-1"]["alias"], "Home");
    let read = core.settings().unwrap();
    assert_eq!((read.theme.as_str(), read.text_zoom, read.language.as_str()), ("dark", 1.25, "ja"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_ai_review_switch_changes_nothing_else() {
    let dir = scratch("settings-ai");
    let core = Core::open(&dir).unwrap();
    assert!(!core.ai_auto_analyze_phishing().unwrap());

    // Never set up: the defaults are saved with the switch on.
    core.set_ai_auto_analyze_phishing(true).unwrap();
    assert!(core.ai_auto_analyze_phishing().unwrap());
    assert_eq!(stored(&core, "ai_config").unwrap()["baseUrl"], "https://api.deepseek.com/v1");

    let custom = serde_json::json!({
        "enabled": true, "providerPreset": "custom", "baseUrl": "http://localhost:11434/v1",
        "model": "qwen", "autoAnalyzePhishing": true, "hasApiKey": false
    });
    store(&core, "ai_config", &custom);
    core.set_ai_auto_analyze_phishing(false).unwrap();
    let after = stored(&core, "ai_config").unwrap();
    assert_eq!(after["autoAnalyzePhishing"], false);
    assert_eq!(after["providerPreset"], "custom");
    assert_eq!(after["model"], "qwen");
    assert_eq!(after["enabled"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_signature_is_saved_unless_the_account_changed_meanwhile() {
    let dir = scratch("settings-profile");
    let core = Core::open(&dir).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (fixture, mail) = waftmail_core::sample::fixture_paths(&root);
    waftmail_core::sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
    let account = core.list_accounts().unwrap().into_iter().next().unwrap();
    let original = AccountProfile { display_name: account.display_name.clone(), signature: account.signature.clone() };
    let updated = AccountProfile { display_name: "Alex C.".into(), signature: "此致\nAlex".into() };

    core.edit_account_profile(&account.id, &original, &updated).unwrap();
    let now = core.list_accounts().unwrap().into_iter().find(|a| a.id == account.id).unwrap();
    assert_eq!((now.display_name.as_str(), now.signature.as_str()), ("Alex C.", "此致\nAlex"));

    // Edited from what was read before the first save: refused, nothing changes.
    let stale = AccountProfile { display_name: "Someone else".into(), signature: String::new() };
    let refused = core.edit_account_profile(&account.id, &original, &stale).unwrap_err();
    assert!(refused.message().contains("邮箱资料已更新"), "{refused}");
    let now = core.list_accounts().unwrap().into_iter().find(|a| a.id == account.id).unwrap();
    assert_eq!(now.display_name, "Alex C.");

    let (messages, bytes) = core.cache_stats().unwrap();
    assert!(messages > 0 && bytes > 0, "{messages} messages, {bytes} bytes");
    assert!(core.allowed_image_senders().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 编辑邮箱 in Settings › 账号: alias and group are kept with the settings
/// (`accountOrganization`), name and signature with the account; each field is merged on its
/// own, so a field changed meanwhile elsewhere refuses only an edit of that field.
#[test]
fn a_mailbox_alias_and_group_are_saved_with_the_profile() {
    let dir = scratch("settings-mailbox-profile");
    let core = Core::open(&dir).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (fixture, mail) = waftmail_core::sample::fixture_paths(&root);
    waftmail_core::sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
    let account = core.list_accounts().unwrap().into_iter().next().unwrap();
    let original = MailboxProfile {
        display_name: account.display_name.clone(),
        signature: account.signature.clone(),
        alias: String::new(),
        group: String::new(),
    };
    let updated = MailboxProfile { alias: "工作".into(), group: "公司".into(), ..original.clone() };
    core.edit_mailbox_profile(&account.id, &original, &updated).unwrap();
    let organization = core.settings().unwrap().account_organization;
    let saved = &organization[&account.id];
    assert_eq!((saved.alias.as_str(), saved.group.as_str()), ("工作", "公司"));
    let now = core.list_accounts().unwrap().into_iter().find(|a| a.id == account.id).unwrap();
    assert_eq!(now.display_name, account.display_name);

    // The compose page's edit leaves alias and group alone.
    let profile = AccountProfile { display_name: account.display_name.clone(), signature: account.signature.clone() };
    let signed = AccountProfile { signature: "Best".into(), ..profile.clone() };
    core.edit_account_profile(&account.id, &profile, &signed).unwrap();
    assert_eq!(core.settings().unwrap().account_organization[&account.id].alias, "工作");

    // An alias edited from a stale read is refused.
    let stale = MailboxProfile { alias: "别的".into(), signature: "Best".into(), ..original.clone() };
    let refused = core.edit_mailbox_profile(&account.id, &MailboxProfile { signature: "Best".into(), ..original.clone() }, &stale).unwrap_err();
    assert!(refused.message().contains("邮箱资料已更新"), "{refused}");
    // Cleared: the mailbox has no alias or group again.
    let current = MailboxProfile { signature: "Best".into(), ..updated.clone() };
    let cleared = MailboxProfile { alias: String::new(), group: String::new(), ..current.clone() };
    core.edit_mailbox_profile(&account.id, &current, &cleared).unwrap();
    assert!(!core.settings().unwrap().account_organization.contains_key(&account.id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn contacts_import_what_the_preview_counted_and_export_them() {
    let dir = scratch("settings-contacts");
    let core = Core::open(&dir).unwrap();
    let csv = "Name,E-mail Address\n林晓,lin.xiao@example.test\nMara Ortiz,mara@example.test\n,not-an-address\nMara again,MARA@example.test\n";

    let preview = core.preview_contact_import(csv).unwrap();
    assert_eq!((preview.added, preview.duplicates, preview.invalid), (2, 1, 1));
    // A preview adds nothing.
    assert_eq!(core.preview_contact_import(csv).unwrap(), preview);

    assert_eq!(core.import_contacts_csv(csv).unwrap(), preview);
    // Imported once, they are duplicates the next time.
    let again = core.preview_contact_import(csv).unwrap();
    assert_eq!((again.added, again.duplicates), (0, 3));

    let exported = String::from_utf8(core.export_contacts_csv().unwrap()).unwrap();
    assert!(exported.starts_with('\u{feff}'), "a BOM, so spreadsheets read UTF-8");
    assert!(exported.contains("lin.xiao@example.test") && exported.contains("林晓"), "{exported}");

    assert_eq!(core.preview_contact_import("Name\nNobody\n").unwrap_err().message(), "联系人 CSV 缺少邮箱列");
}

#[test]
fn agent_access_needs_a_mailbox_that_exists() {
    use waftmail_core::AgentAccess;
    let dir = scratch("settings-agent");
    let core = Core::open(&dir).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (fixture, mail) = waftmail_core::sample::fixture_paths(&root);
    waftmail_core::sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();

    assert_eq!(core.agent_access().unwrap(), AgentAccess::default());
    let none = AgentAccess { enabled: true, all_accounts: false, account_ids: vec![], allow_drafts: false };
    assert_eq!(core.save_agent_access(&none).unwrap_err().message(), "Choose a mailbox first");
    let gone = AgentAccess { enabled: true, all_accounts: false, account_ids: vec!["acct-gone".into()], allow_drafts: false };
    assert_eq!(core.save_agent_access(&gone).unwrap_err().message(), "The selected mailbox is unavailable");
    assert_eq!(core.agent_access().unwrap(), AgentAccess::default(), "nothing saved after a refusal");

    let on = AgentAccess { enabled: true, all_accounts: false, account_ids: vec!["acct-personal".into()], allow_drafts: true };
    store(&core, "agent_access", &serde_json::json!({"enabled": true, "accountId": "acct-personal", "allowDrafts": true}));
    assert_eq!(core.agent_access().unwrap(), on);
    core.save_agent_access(&on).unwrap();
    assert_eq!(core.agent_access().unwrap(), on);
    // Off keeps the mailbox chosen, as the app's switch does.
    let off = AgentAccess { enabled: false, ..on.clone() };
    core.save_agent_access(&off).unwrap();
    assert_eq!(core.agent_access().unwrap(), off);
    assert_eq!(stored(&core, "agent_access").unwrap(), serde_json::json!({"enabled": false, "allAccounts": false, "accountIds": ["acct-personal"], "allowDrafts": true}));
}
