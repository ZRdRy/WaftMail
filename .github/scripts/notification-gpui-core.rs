// Only compiled in the hosted notification VM. Use the GPUI core's own event bridge.
use crate::credentials::AccountSecret;
use crate::models::{AuthMethod, ProviderKind, ServerConfig};
use crate::Core;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) const ACCOUNT: &str = "notification-acceptance";
pub(crate) static MESSAGES: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn secret() -> AccountSecret {
    AccountSecret { password: Some("fixture".into()), access_token: None, refresh_token: None, expires_at: None, client_id: None }
}

pub fn prepare(core: &Core) {
    let db = core.database();
    assert!(db.list_accounts().unwrap().is_empty());
    db.seed_demo_if_empty().unwrap();
    let mut account = db.list_accounts().unwrap().remove(0);
    account.id = ACCOUNT.into();
    account.email = "inbox@example.invalid".into();
    account.provider = ProviderKind::CustomImap;
    account.auth_method = AuthMethod::Password;
    account.server_config = ServerConfig { imap_host: "127.0.0.1".into(), imap_port: 1, ..Default::default() };
    account.last_synced_at = None;
    db.insert_account(&account).unwrap();
    db.ensure_default_folders(ACCOUNT).unwrap();
    let mut settings = db.get_settings().unwrap();
    settings.language = "en".into();
    db.save_settings(&settings).unwrap();
}

pub async fn sync(core: Core, count: usize) {
    MESSAGES.store(count, Ordering::SeqCst);
    tauri::async_runtime::spawn(async move {
        let db = core.database();
        let result = crate::mail::sync::sync_account_now(core.host(), db, ACCOUNT).await;
        assert!(result.unwrap_err().contains("Other"));
        let rows = db.list_threads(Some(ACCOUNT), "inbox", None, false, false, 10, None).unwrap();
        assert_eq!(rows.len(), count);
    }).await.unwrap();
}
