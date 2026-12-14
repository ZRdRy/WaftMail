use std::collections::BTreeMap;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

use crate::models::{Account, AuthMethod, ProviderKind, ServerConfig};

use super::super::{crypto, INVALID_DATA};
use super::Key;

const MAGIC: &[u8; 8] = b"WAFTCRD1";
const KEY_PREFIX: &str = "wv1-";

pub(super) fn recovery_code(key: &Key) -> String {
    // Only returned by the explicit creation preview, once.
    let mut code = String::from(KEY_PREFIX);
    URL_SAFE_NO_PAD.encode_string(&**key, &mut code);
    code
}

pub(super) fn parse_recovery_code(code: String) -> Result<Key, String> {
    let code = Zeroizing::new(code);
    let invalid = "恢复密钥格式无效";
    let encoded = code
        .trim()
        .strip_prefix(KEY_PREFIX)
        .filter(|value| value.len() == 43)
        .ok_or(invalid)?;
    let mut key = Zeroizing::new([0; 32]);
    if URL_SAFE_NO_PAD
        .decode_slice(encoded, &mut *key)
        .map_err(|_| invalid)?
        != key.len()
    {
        return Err(invalid.into());
    }
    Ok(key)
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    pub email: String,
    pub provider: ProviderKind,
    pub server: ServerConfig,
}

impl Binding {
    pub fn from_account(account: &Account) -> Option<Self> {
        if account.auth_method != AuthMethod::Password || account.provider == ProviderKind::Demo {
            return None;
        }
        let binding = Self {
            email: account.email.clone(),
            provider: account.provider.clone(),
            server: ServerConfig {
                oauth_client_id: None,
                ..account.server_config.clone()
            },
        };
        binding.valid().then_some(binding)
    }

    fn valid(&self) -> bool {
        fn host(value: &str) -> bool {
            !value.is_empty() && value.len() <= 255 && url::Host::parse(value).is_ok()
        }
        self.provider != ProviderKind::Demo
            && self.email.len() <= 320
            && self
                .email
                .rsplit_once('@')
                .is_some_and(|(user, domain)| !user.is_empty() && host(domain))
            && !self
                .email
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace())
            && self.server.oauth_client_id.is_none()
            && self.server.valid_outgoing_server()
            && match &self.server.pop3 {
                Some(pop3) => host(&pop3.host) && pop3.port != 0,
                None => host(&self.server.imap_host) && self.server.imap_port != 0,
            }
    }

    pub fn identity(&self) -> String {
        let method = if self.server.pop3.is_some() {
            "pop3"
        } else {
            "password"
        };
        format!(
            "{}/{method}/{}",
            self.provider.as_str(),
            self.email.to_ascii_lowercase()
        )
    }

    pub fn fingerprint(&self) -> Result<[u8; 32], String> {
        let bytes = serde_json::to_vec(self).map_err(|_| INVALID_DATA)?;
        Ok(Sha256::digest(bytes).into())
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub(super) struct Password(pub String);

impl Drop for Password {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub binding: Binding,
    pub password: Password,
}

pub(super) type Entries = BTreeMap<String, Entry>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    pub id: String,
    pub revision: u64,
    pub publisher: Option<String>,
    pub scope_id: String,
    pub updated_at: i64,
    pub entries: Entries,
}

impl Snapshot {
    fn valid(&self) -> bool {
        Uuid::parse_str(&self.id).is_ok()
            && Uuid::parse_str(&self.scope_id).is_ok()
            && self.revision > 0
            && (1..=253_402_300_799_999).contains(&self.updated_at)
            && self
                .publisher
                .as_deref()
                .is_none_or(|id| Uuid::parse_str(id).is_ok())
            && (self.publisher.is_some() || self.entries.is_empty())
            && self.entries.len() <= 250
            && self.entries.iter().all(|(id, entry)| {
                *id == entry.binding.identity()
                    && entry.binding.valid()
                    && !entry.password.0.is_empty()
                    && entry.password.0.len() <= 4096
            })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Anchor {
    pub id: String,
    pub revision: u64,
    digest: [u8; 32],
}

impl Anchor {
    fn new(snapshot: &Snapshot, blob: &[u8]) -> Self {
        Self {
            id: snapshot.id.clone(),
            revision: snapshot.revision,
            digest: Sha256::digest(blob).into(),
        }
    }

    pub fn check_against(&self, previous: Option<&Self>) -> Result<(), String> {
        if previous.is_some_and(|old| {
            self.id != old.id
                || self.revision < old.revision
                || self.revision == old.revision && self.digest != old.digest
        }) {
            return Err("网盘上的邮箱凭据版本异常，请检查 WebDAV 文件".into());
        }
        Ok(())
    }
}

pub(super) fn seal(snapshot: &Snapshot, key: &Key) -> Result<(Vec<u8>, Anchor), String> {
    if !snapshot.valid() {
        return Err(INVALID_DATA.into());
    }
    let blob = crypto::seal_value(snapshot, key, MAGIC)?;
    let anchor = Anchor::new(snapshot, &blob);
    Ok((blob, anchor))
}

pub(super) fn open(
    blob: &[u8],
    key: &Key,
    previous: Option<&Anchor>,
) -> Result<(Snapshot, Anchor), String> {
    let snapshot: Snapshot =
        crypto::open_value(blob, key, MAGIC, "恢复密钥错误或邮箱凭据文件损坏")?;
    if !snapshot.valid() {
        return Err(INVALID_DATA.into());
    }
    let anchor = Anchor::new(&snapshot, blob);
    anchor.check_against(previous)?;
    Ok((snapshot, anchor))
}
