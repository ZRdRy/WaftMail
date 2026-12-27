use keyring::Entry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};
use zeroize::Zeroizing;

#[cfg(windows)]
mod windows_store;
#[cfg(windows)]
use windows_store::{
    account_has_secret as backend_account_has_secret, delete_secret as backend_delete_secret,
    load_secret as backend_load_secret, save_secret as backend_save_secret,
};

#[cfg(not(test))]
const SERVICE_NAME: &str = "app.waftmail.desktop";
// Tests keep to their own service name, so a test run can never read, overwrite or delete a
// real user's saved passwords and keys.
#[cfg(test)]
const SERVICE_NAME: &str = "app.waftmail.desktop.tests";
pub fn ai_endpoint(base: &str) -> Result<url::Url, String> {
    let url = url::Url::parse(base.trim()).map_err(|_| "AI 服务地址无效")?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.host().is_none()
        || !(url.scheme() == "https" || url.scheme() == "http" && loopback(&url))
    {
        return Err("AI 服务需使用 HTTPS，本机服务可使用 HTTP".into());
    }
    Ok(url)
}

fn loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

pub fn local_ai(base: &str) -> bool {
    ai_endpoint(base).is_ok_and(|u| loopback(&u))
}

fn ai_entry_id(provider: &str, base: &str) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let parsed = ai_endpoint(base)?;
    let canonical = parsed
        .as_str()
        .trim_end_matches('/')
        .trim_end_matches("/chat/completions");
    Ok(format!(
        "ai:{:x}",
        Sha256::digest(format!("{provider}\\n{canonical}").as_bytes())
    ))
}

fn ai_entry_by_id(id: &str) -> Result<Entry, String> {
    Entry::new(SERVICE_NAME, id).map_err(|e| e.to_string())
}

const WEBDAV_VAULT_ERROR: &str = "无法访问系统凭据存储，请解锁后重试";

static ACCOUNT_SECRET_CACHE: OnceLock<RwLock<HashMap<String, Zeroizing<AccountSecret>>>> =
    OnceLock::new();
static WEBDAV_SECRET_CACHE: OnceLock<RwLock<HashMap<String, Zeroizing<Vec<u8>>>>> =
    OnceLock::new();
static AI_KEY_CACHE: OnceLock<RwLock<HashMap<String, Option<Zeroizing<String>>>>> =
    OnceLock::new();
static DECISION_KEY_CACHE: OnceLock<RwLock<HashMap<String, Option<Zeroizing<String>>>>> =
    OnceLock::new();
static TRANSLATION_KEY_CACHE: OnceLock<RwLock<HashMap<String, Option<Zeroizing<String>>>>> =
    OnceLock::new();

fn account_cache() -> &'static RwLock<HashMap<String, Zeroizing<AccountSecret>>> {
    ACCOUNT_SECRET_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn webdav_cache() -> &'static RwLock<HashMap<String, Zeroizing<Vec<u8>>>> {
    WEBDAV_SECRET_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn ai_key_cache() -> &'static RwLock<HashMap<String, Option<Zeroizing<String>>>> {
    AI_KEY_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn decision_key_cache() -> &'static RwLock<HashMap<String, Option<Zeroizing<String>>>> {
    DECISION_KEY_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn translation_key_cache() -> &'static RwLock<HashMap<String, Option<Zeroizing<String>>>> {
    TRANSLATION_KEY_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

pub fn invalidate_account_secret(account_id: &str) {
    if let Ok(mut guard) = account_cache().write() {
        guard.remove(account_id);
    }
}

/// `Ok(None)`: there is none. An error: it can't be read now.
fn read_cached_optional_key(
    cache: &RwLock<HashMap<String, Option<Zeroizing<String>>>>,
    key_id: &str,
    read_entry: impl FnOnce() -> Result<Entry, String>,
) -> Result<Option<String>, String> {
    if let Ok(guard) = cache.read() {
        if let Some(cached) = guard.get(key_id) {
            return Ok(cached.as_ref().map(|s| (**s).clone()));
        }
    }
    match read_entry()?.get_password() {
        Ok(raw) => {
            let raw = Zeroizing::new(raw);
            let trimmed = raw.trim();
            let val = (!trimmed.is_empty()).then(|| Zeroizing::new(trimmed.to_string()));
            if let Ok(mut guard) = cache.write() {
                guard.insert(key_id.to_string(), val.clone());
            }
            Ok(val.map(|s| (*s).clone()))
        }
        Err(keyring::Error::NoEntry) => {
            if let Ok(mut guard) = cache.write() {
                guard.insert(key_id.to_string(), None);
            }
            Ok(None)
        }
        Err(e) => Err(format!("Failed to read an API key from the system credential store: {e}")),
    }
}

fn webdav_entry(id: &str) -> Result<Entry, String> {
    Entry::new(SERVICE_NAME, &format!("webdav:{id}")).map_err(|_| WEBDAV_VAULT_ERROR.into())
}

pub(crate) fn save_webdav_secret(id: &str, value: &[u8]) -> Result<(), String> {
    webdav_entry(id)?
        .set_secret(value)
        .map_err(|_| String::from(WEBDAV_VAULT_ERROR))?;
    if let Ok(mut guard) = webdav_cache().write() {
        guard.insert(id.to_string(), Zeroizing::new(value.to_vec()));
    }
    Ok(())
}

pub(crate) fn load_webdav_secret(id: &str) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
    if let Ok(guard) = webdav_cache().read() {
        if let Some(cached) = guard.get(id) {
            return Ok(cached.clone());
        }
    }
    let raw = webdav_entry(id)?
        .get_secret()
        .map(zeroize::Zeroizing::new)
        .map_err(|_| String::from(WEBDAV_VAULT_ERROR))?;
    if let Ok(mut guard) = webdav_cache().write() {
        guard.insert(id.to_string(), raw.clone());
    }
    Ok(raw)
}

pub(crate) fn delete_webdav_secret(id: &str) -> Result<(), String> {
    let res = match webdav_entry(id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(WEBDAV_VAULT_ERROR.into()),
    };
    if let Ok(mut guard) = webdav_cache().write() {
        guard.remove(id);
    }
    res
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountSecret {
    pub password: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub expires_at: Option<i64>,
    pub client_id: Option<String>,
}

impl zeroize::Zeroize for AccountSecret {
    fn zeroize(&mut self) {
        self.password.zeroize();
        self.access_token.zeroize();
        self.refresh_token.zeroize();
        self.expires_at.zeroize();
        self.client_id.zeroize();
    }
}

#[cfg(not(windows))]
fn backend_account_has_secret(account_id: &str) -> Result<bool, String> {
    let entry = Entry::new(SERVICE_NAME, account_id).map_err(|_| WEBDAV_VAULT_ERROR)?;
    match entry.get_secret() {
        Ok(raw) => {
            let _raw = zeroize::Zeroizing::new(raw);
            Ok(true)
        }
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(_) => Err(WEBDAV_VAULT_ERROR.into()),
    }
}

#[cfg(not(windows))]
fn backend_save_secret(account_id: &str, secret: &AccountSecret) -> Result<(), String> {
    let entry = Entry::new(SERVICE_NAME, account_id)
        .map_err(|e| format!("Keychain init failed: {e}"))?;
    let json = zeroize::Zeroizing::new(serde_json::to_string(secret).map_err(|e| e.to_string())?);
    entry
        .set_password(&json)
        .map_err(|e| format!("Failed to store credential in Keychain: {e}"))
}

#[cfg(not(windows))]
fn backend_load_secret(account_id: &str) -> Result<AccountSecret, String> {
    let entry = Entry::new(SERVICE_NAME, account_id)
        .map_err(|e| format!("Keychain init failed: {e}"))?;
    let json = entry
        .get_password()
        .map_err(|e| format!("Credential not found in Keychain: {e}"))?;
    let json = zeroize::Zeroizing::new(json);
    serde_json::from_str(&json).map_err(|e| format!("Corrupted credential payload: {e}"))
}

#[cfg(not(windows))]
fn backend_delete_secret(account_id: &str) -> Result<(), String> {
    let entry = Entry::new(SERVICE_NAME, account_id)
        .map_err(|e| format!("Keychain init failed: {e}"))?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to delete Keychain credential: {e}")),
    }
}

pub(crate) fn account_has_secret(account_id: &str) -> Result<bool, String> {
    if let Ok(guard) = account_cache().read() {
        if guard.contains_key(account_id) {
            return Ok(true);
        }
    }
    backend_account_has_secret(account_id)
}

pub fn save_secret(account_id: &str, secret: &AccountSecret) -> Result<(), String> {
    backend_save_secret(account_id, secret)?;
    if let Ok(mut guard) = account_cache().write() {
        guard.insert(account_id.to_string(), Zeroizing::new(secret.clone()));
    }
    Ok(())
}

pub fn load_secret(account_id: &str) -> Result<AccountSecret, String> {
    if let Ok(guard) = account_cache().read() {
        if let Some(cached) = guard.get(account_id) {
            return Ok((**cached).clone());
        }
    }
    let secret = backend_load_secret(account_id)?;
    if let Ok(mut guard) = account_cache().write() {
        guard.insert(account_id.to_string(), Zeroizing::new(secret.clone()));
    }
    Ok(secret)
}

pub fn delete_secret(account_id: &str) -> Result<(), String> {
    let res = backend_delete_secret(account_id);
    invalidate_account_secret(account_id);
    res
}

pub fn save_ai_api_key(provider: &str, base: &str, api_key: &str) -> Result<(), String> {
    let id = ai_entry_id(provider, base)?;
    let entry = ai_entry_by_id(&id)?;
    entry
        .set_password(api_key)
        .map_err(|e| format!("Failed to store AI API key in the system credential store: {e}"))?;
    if let Ok(mut guard) = ai_key_cache().write() {
        let trimmed = api_key.trim();
        let val = (!trimmed.is_empty()).then(|| Zeroizing::new(trimmed.to_string()));
        guard.insert(id, val);
    }
    Ok(())
}

pub fn load_ai_api_key(provider: &str, base: &str) -> Option<String> {
    read_ai_api_key(provider, base).ok().flatten()
}

/// `Ok(None)`: there is none. An error: it can't be read now.
pub fn read_ai_api_key(provider: &str, base: &str) -> Result<Option<String>, String> {
    let Ok(id) = ai_entry_id(provider, base) else { return Ok(None) };
    read_cached_optional_key(ai_key_cache(), &id, || ai_entry_by_id(&id))
}

pub fn delete_ai_api_key(provider: &str, base: &str) -> Result<(), String> {
    let id = ai_entry_id(provider, base)?;
    let entry = ai_entry_by_id(&id)?;
    let res = match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to delete AI API key: {e}")),
    };
    if let Ok(mut guard) = ai_key_cache().write() {
        guard.remove(&id);
    }
    res
}

/// The decision model's key is kept apart from the AI model's, even when both happen to
/// use the same service: either can be changed or removed without touching the other.
fn decision_entry_id(provider: &str, base: &str) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let parsed = ai_endpoint(base)?;
    let canonical = parsed.as_str().trim_end_matches('/');
    Ok(format!(
        "decision:{:x}",
        Sha256::digest(format!("{provider}\n{canonical}").as_bytes())
    ))
}

fn decision_entry_by_id(id: &str) -> Result<Entry, String> {
    Entry::new(SERVICE_NAME, id).map_err(|e| e.to_string())
}

pub fn save_decision_api_key(provider: &str, base: &str, api_key: &str) -> Result<(), String> {
    let id = decision_entry_id(provider, base)?;
    decision_entry_by_id(&id)?
        .set_password(api_key)
        .map_err(|e| format!("Failed to store the decision model key in the system credential store: {e}"))?;
    if let Ok(mut guard) = decision_key_cache().write() {
        let trimmed = api_key.trim();
        let val = (!trimmed.is_empty()).then(|| Zeroizing::new(trimmed.to_string()));
        guard.insert(id, val);
    }
    Ok(())
}

pub fn load_decision_api_key(provider: &str, base: &str) -> Option<String> {
    read_decision_api_key(provider, base).ok().flatten()
}

/// `Ok(None)`: there is none. An error: it can't be read now.
pub fn read_decision_api_key(provider: &str, base: &str) -> Result<Option<String>, String> {
    let Ok(id) = decision_entry_id(provider, base) else { return Ok(None) };
    read_cached_optional_key(decision_key_cache(), &id, || decision_entry_by_id(&id))
}

pub fn delete_decision_api_key(provider: &str, base: &str) -> Result<(), String> {
    let id = decision_entry_id(provider, base)?;
    let res = match decision_entry_by_id(&id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to delete the decision model key: {e}")),
    };
    if let Ok(mut guard) = decision_key_cache().write() {
        guard.remove(&id);
    }
    res
}

fn translation_entry(provider: &str) -> Result<Entry, String> {
    Entry::new(SERVICE_NAME, &format!("translate:{provider}")).map_err(|e| e.to_string())
}

pub fn save_translation_api_key(provider: &str, api_key: &str) -> Result<(), String> {
    let entry = translation_entry(provider)?;
    entry
        .set_password(api_key)
        .map_err(|e| format!("Failed to store translation API key in the system credential store: {e}"))?;
    if let Ok(mut guard) = translation_key_cache().write() {
        let trimmed = api_key.trim();
        let val = (!trimmed.is_empty()).then(|| Zeroizing::new(trimmed.to_string()));
        guard.insert(provider.to_string(), val);
    }
    Ok(())
}

pub fn load_translation_api_key(provider: &str) -> Option<String> {
    read_translation_api_key(provider).ok().flatten()
}

/// `Ok(None)`: there is none. An error: it can't be read now.
pub fn read_translation_api_key(provider: &str) -> Result<Option<String>, String> {
    read_cached_optional_key(translation_key_cache(), provider, || {
        translation_entry(provider)
    })
}

pub fn delete_translation_api_key(provider: &str) -> Result<(), String> {
    let entry = translation_entry(provider)?;
    let res = match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Failed to delete translation API key: {e}")),
    };
    if let Ok(mut guard) = translation_key_cache().write() {
        guard.remove(provider);
    }
    res
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    use zeroize::Zeroize;

    #[test]
    fn account_secret_cache_updates_and_evicts_and_zeroizes() {
        let key = format!("cache-test-{}", uuid::Uuid::new_v4());
        let mut secret = AccountSecret {
            password: Some("app-password".into()),
            access_token: Some("access-token".into()),
            refresh_token: Some("refresh-token".into()),
            expires_at: Some(1_700_000_000_000),
            client_id: Some("client".into()),
        };

        {
            let mut guard = account_cache().write().unwrap();
            guard.insert(key.clone(), Zeroizing::new(secret.clone()));
        }
        assert!(account_has_secret(&key).unwrap());
        assert_eq!(load_secret(&key).unwrap().password.as_deref(), Some("app-password"));

        invalidate_account_secret(&key);
        assert!(account_cache().read().unwrap().get(&key).is_none());

        secret.zeroize();
        assert!(secret.password.is_none());
        assert!(secret.access_token.is_none());
        assert_eq!(secret.expires_at, None);
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
#[ignore = "requires an unlocked Secret Service session"]
fn linux_account_store_round_trips_credentials() {
    let account_id = format!("waftmail-test-{}", uuid::Uuid::new_v4());
    let token = "synthetic-refresh-token".repeat(200);
    let secret = AccountSecret {
        password: None,
        access_token: None,
        refresh_token: Some(token.clone()),
        expires_at: None,
        client_id: None,
    };

    save_secret(&account_id, &secret).expect("save to Secret Service");
    let restored = load_secret(&account_id);
    delete_secret(&account_id).expect("delete from Secret Service");

    assert_eq!(
        restored.expect("read from a fresh keyring entry").refresh_token,
        Some(token)
    );
    assert!(load_secret(&account_id).is_err());
}
