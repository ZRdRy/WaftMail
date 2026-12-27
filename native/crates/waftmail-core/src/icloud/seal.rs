//! The encryption of everything Waft puts into iCloud.
//!
//! iCloud's key-value store is not end-to-end encrypted, and a shelf can hold a mailbox's
//! password. So every shelf is sealed (XChaCha20-Poly1305) with a random key, and that key goes
//! from device to device through iCloud Keychain only, which is end-to-end encrypted.
//!
//! A sealed shelf: `WIC1`, the id of the key, the nonce, the ciphertext. The first two and the
//! name it is stored under are authenticated, so a shelf can't be passed off as another one.

use std::fmt;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

const MAGIC: &[u8; 4] = b"WIC1";
const ID_LEN: usize = 8;
const NONCE_LEN: usize = 24;
const SECRET_LEN: usize = 32;
const HEADER_LEN: usize = MAGIC.len() + ID_LEN + NONCE_LEN;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct CloudKey {
    id: [u8; ID_LEN],
    secret: Zeroizing<[u8; SECRET_LEN]>,
}

/// The id only: a key never gets into a log.
impl fmt::Debug for CloudKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CloudKey({})", self.id())
    }
}

impl CloudKey {
    pub fn new() -> Result<Self, String> {
        let mut key = Self { id: [0; ID_LEN], secret: Zeroizing::new([0; SECRET_LEN]) };
        getrandom::fill(&mut key.id)
            .and_then(|()| getrandom::fill(&mut *key.secret))
            .map_err(|_| "无法生成 iCloud 加密密钥")?;
        Ok(key)
    }

    /// The name the key is kept under.
    pub fn id(&self) -> String {
        hex(&self.id)
    }

    /// What is kept: the id and the secret together, so a mixed-up item is noticed.
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new([&self.id[..], &self.secret[..]].concat())
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (id, secret) = bytes.split_at_checked(ID_LEN)?;
        Some(Self { id: id.try_into().ok()?, secret: Zeroizing::new(secret.try_into().ok()?) })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What is authenticated along with a shelf: the header without the nonce, and its name.
fn bound(id: &[u8], name: &str) -> Vec<u8> {
    [MAGIC, id, name.as_bytes()].concat()
}

/// The id of the key `sealed` was made with; `None` if it is none of ours.
pub(crate) fn key_id(sealed: &[u8]) -> Option<String> {
    (sealed.len() > HEADER_LEN && sealed.starts_with(MAGIC)).then(|| hex(&sealed[MAGIC.len()..MAGIC.len() + ID_LEN]))
}

pub(crate) fn seal(key: &CloudKey, name: &str, plain: &[u8]) -> Result<Vec<u8>, String> {
    const FAILED: &str = "无法加密要放进 iCloud 的内容";
    let mut nonce = [0; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| FAILED)?;
    let aad = bound(&key.id, name);
    let text = XChaCha20Poly1305::new_from_slice(&*key.secret)
        .map_err(|_| FAILED)?
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad: &aad })
        .map_err(|_| FAILED)?;
    Ok([MAGIC, &key.id[..], &nonce, &text].concat())
}

/// `None`: made with another key, under another name, or damaged.
pub(crate) fn open(key: &CloudKey, name: &str, sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if key_id(sealed)? != key.id() {
        return None;
    }
    let nonce = XNonce::from_slice(&sealed[HEADER_LEN - NONCE_LEN..HEADER_LEN]);
    let aad = bound(&key.id, name);
    let cipher = XChaCha20Poly1305::new_from_slice(&*key.secret).ok()?;
    cipher.decrypt(nonce, Payload { msg: &sealed[HEADER_LEN..], aad: &aad }).ok().map(Zeroizing::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_with_its_key_and_name_only() {
        let key = CloudKey::new().unwrap();
        let sealed = seal(&key, "v1.mailboxes", b"{\"secret\":\"hunter2\"}").unwrap();
        assert!(!sealed.windows(7).any(|part| part == b"hunter2"));
        assert_eq!(key_id(&sealed), Some(key.id()));
        assert_eq!(open(&key, "v1.mailboxes", &sealed).unwrap().as_slice(), b"{\"secret\":\"hunter2\"}");
        assert!(open(&key, "v1.settings", &sealed).is_none());
        assert!(open(&CloudKey::new().unwrap(), "v1.mailboxes", &sealed).is_none());
        // A key that claims the same id is still another key.
        let mut other = CloudKey::new().unwrap();
        other.id = key.id;
        assert!(open(&other, "v1.mailboxes", &sealed).is_none());
        // Any changed byte is noticed; so is a shortened one.
        for i in 0..sealed.len() {
            let mut changed = sealed.clone();
            changed[i] ^= 1;
            assert!(open(&key, "v1.mailboxes", &changed).is_none(), "byte {i}");
        }
        for length in 0..sealed.len() {
            assert!(open(&key, "v1.mailboxes", &sealed[..length]).is_none(), "{length} bytes");
        }
        assert_ne!(seal(&key, "a", b"same").unwrap(), seal(&key, "a", b"same").unwrap());
    }

    #[test]
    fn a_key_keeps_its_id() {
        let key = CloudKey::new().unwrap();
        let bytes = key.to_bytes();
        assert_eq!(CloudKey::from_bytes(&bytes), Some(key.clone()));
        assert_eq!(CloudKey::from_bytes(&bytes[1..]), None);
        assert_eq!(CloudKey::from_bytes(&[]), None);
        assert_eq!(format!("{key:?}"), format!("CloudKey({})", key.id()));
        assert_eq!(key.id().len(), 16);
    }
}
