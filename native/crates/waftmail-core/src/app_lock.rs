//! 应用锁: a password the window asks for before it shows any mail (when the app starts, when
//! its window comes back, after a while without input).
//!
//! What is kept is a salted Argon2id hash of the password and the two options, as one
//! interface value (`ui.appLock`, [`Core::ui_value`]): it stays on this computer, apart from
//! the settings that the desktop front end and account sync read. The password itself is
//! never stored.
//!
//! The lock is the window's: it keeps someone at the keyboard from reading mail in Waft. The
//! mail database on disk is not encrypted by it.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{Core, Error, Result};

/// The interface value the record is kept in.
const KEY: &str = "appLock";
/// The shortest password taken.
pub const MIN_PASSWORD_CHARS: usize = 4;
/// Argon2id, 19 MiB, 2 passes, 1 lane (the OWASP minimum): a guess costs tens of
/// milliseconds, and unlocking does not make the owner wait.
const MEMORY_KIB: u32 = 19 * 1024;
const PASSES: u32 = 2;
const LANES: u32 = 1;

/// When the window locks by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppLockOptions {
    /// Minutes without a key or the pointer before it locks; 0 for never.
    pub idle_minutes: u32,
    /// Whether closing the window (it hides; the app keeps running) locks it.
    pub lock_on_hide: bool,
}

impl Default for AppLockOptions {
    fn default() -> Self {
        AppLockOptions { idle_minutes: 5, lock_on_hide: true }
    }
}

/// The password as it is kept, with the options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppLockRecord {
    version: u32,
    salt: String,
    hash: String,
    memory_kib: u32,
    passes: u32,
    lanes: u32,
    #[serde(flatten)]
    pub options: AppLockOptions,
}

fn digest(password: &str, salt: &[u8], memory_kib: u32, passes: u32, lanes: u32) -> Result<Zeroizing<[u8; 32]>> {
    // A record from the file is not trusted with the machine's memory.
    if !(8 * 1024..=256 * 1024).contains(&memory_kib) || !(1..=8).contains(&passes) || !(1..=8).contains(&lanes) || salt.len() < 8 {
        return Err(Error::from("应用锁数据无效"));
    }
    let params = Params::new(memory_kib, passes, lanes, Some(32)).map_err(|_| Error::from("应用锁数据无效"))?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut *out)
        .map_err(|_| Error::from("无法处理应用锁密码"))?;
    Ok(out)
}

impl AppLockRecord {
    /// A record for `password`, with a salt of its own.
    pub fn new(password: &str, options: AppLockOptions) -> Result<Self> {
        if password.chars().count() < MIN_PASSWORD_CHARS {
            return Err(Error::from("应用锁密码至少需要 4 个字符"));
        }
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).map_err(|_| Error::from("无法生成应用锁密码的随机盐"))?;
        let hash = digest(password, &salt, MEMORY_KIB, PASSES, LANES)?;
        let b64 = base64::engine::general_purpose::STANDARD;
        Ok(AppLockRecord {
            version: 1,
            salt: b64.encode(salt),
            hash: b64.encode(*hash),
            memory_kib: MEMORY_KIB,
            passes: PASSES,
            lanes: LANES,
            options,
        })
    }

    /// Whether `password` is the one the record was made with. A record that can't be read
    /// takes no password: the window stays locked rather than open.
    pub fn verify(&self, password: &str) -> bool {
        let b64 = base64::engine::general_purpose::STANDARD;
        let (Ok(salt), Ok(expected)) = (b64.decode(&self.salt), b64.decode(&self.hash)) else { return false };
        let Ok(given) = digest(password, &salt, self.memory_kib, self.passes, self.lanes) else { return false };
        // Every byte compared, whatever the first difference.
        expected.len() == given.len() && expected.iter().zip(given.iter()).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_json(json: &str) -> Option<Self> {
        serde_json::from_str::<Self>(json).ok().filter(|r| r.version == 1)
    }
}

impl Core {
    /// The lock as it is set, or none. A stored value that can't be read is an error, not
    /// "no lock": the window then stays shut.
    pub fn app_lock(&self) -> Result<Option<AppLockRecord>> {
        match self.ui_value(KEY)? {
            None => Ok(None),
            Some(json) if json.is_empty() => Ok(None),
            Some(json) => AppLockRecord::from_json(&json).map(Some).ok_or_else(|| Error::from("应用锁数据无效")),
        }
    }

    /// Saves the lock, written before this returns (call it off the window's thread).
    pub fn save_app_lock(&self, record: &AppLockRecord) -> Result<()> {
        self.set_ui_value(KEY, &record.to_json())
    }

    /// Turns the lock off.
    pub fn clear_app_lock(&self) -> Result<()> {
        self.set_ui_value(KEY, "")
    }

    /// 忘记密码: there is no way round the password, so the mail it guards goes first. Every
    /// mailbox of the user's is removed from this computer (`remove_account`: its mail,
    /// drafts, cached attachments and saved credentials; nothing changes on the servers),
    /// and only with all of them gone is the lock turned off. A mailbox that can't be
    /// removed leaves the lock on. The sample mailboxes hold no mail of the user's and stay.
    pub fn forget_app_lock(&self) -> impl std::future::Future<Output = Result<()>> + Send + 'static {
        // The seeded sample mailboxes (a preview's `--seed`): mail does not run for them.
        fn own(account: &crate::models::Account) -> bool {
            !matches!(account.provider, crate::models::ProviderKind::Demo) && !crate::sample::is_sample_account(&account.id, &account.email)
        }
        let core = self.clone();
        async move {
            for account in core.list_accounts()?.iter().filter(|a| own(a)) {
                if !core.mail_started() {
                    return Err(Error::from("邮件服务尚未启动，暂时无法移除邮箱。请重新打开 Waft 后再试。"));
                }
                core.remove_account(&account.id).await?;
            }
            if core.list_accounts()?.iter().any(own) {
                return Err(Error::from("还有邮箱未能移除，应用锁保持开启。"));
            }
            core.clear_app_lock()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_takes_its_password_and_no_other() {
        let record = AppLockRecord::new("correct horse", AppLockOptions::default()).unwrap();
        assert!(record.verify("correct horse"));
        for wrong in ["", "correct hors", "correct horse ", "Correct horse", "другой"] {
            assert!(!record.verify(wrong), "{wrong:?}");
        }
        // Nothing of the password is in what is stored, and two records of one password differ.
        let json = record.to_json();
        assert!(!json.contains("correct") && !json.contains("horse"), "{json}");
        let again = AppLockRecord::new("correct horse", AppLockOptions::default()).unwrap();
        assert_ne!(record.salt, again.salt);
        assert_ne!(record.hash, again.hash);
    }

    #[test]
    fn the_record_reads_back_with_its_options() {
        let options = AppLockOptions { idle_minutes: 15, lock_on_hide: false };
        let record = AppLockRecord::new("密码一二三四", options).unwrap();
        let back = AppLockRecord::from_json(&record.to_json()).unwrap();
        assert_eq!(back, record);
        assert_eq!(back.options, options);
        assert!(back.verify("密码一二三四"));
        assert!(record.to_json().contains("\"idleMinutes\":15"));
    }

    #[test]
    fn short_passwords_and_damaged_records_are_refused() {
        assert!(AppLockRecord::new("abc", AppLockOptions::default()).is_err());
        assert!(AppLockRecord::new("四个字符", AppLockOptions::default()).is_ok());
        assert!(AppLockRecord::from_json("{}").is_none());
        assert!(AppLockRecord::from_json("not json").is_none());
        let record = AppLockRecord::new("abcd", AppLockOptions::default()).unwrap();
        // A record asking for more memory than a lock ever uses opens nothing.
        let greedy = AppLockRecord { memory_kib: 4 * 1024 * 1024, ..record.clone() };
        assert!(!greedy.verify("abcd"));
        let no_salt = AppLockRecord { salt: String::new(), ..record.clone() };
        assert!(!no_salt.verify("abcd"));
        let other_version = record.to_json().replace("\"version\":1", "\"version\":2");
        assert!(AppLockRecord::from_json(&other_version).is_none());
    }

    #[test]
    fn the_lock_is_kept_with_the_data_and_cleared() {
        let dir = std::env::temp_dir().join(format!("waft-app-lock-{}", uuid::Uuid::new_v4()));
        let core = Core::open(&dir).unwrap();
        assert_eq!(core.app_lock().unwrap(), None);
        let record = AppLockRecord::new("open sesame", AppLockOptions { idle_minutes: 0, lock_on_hide: true }).unwrap();
        core.save_app_lock(&record).unwrap();
        drop(core);
        let core = Core::open(&dir).unwrap();
        let stored = core.app_lock().unwrap().expect("kept between runs");
        assert!(stored.verify("open sesame") && !stored.verify("open sesam"));
        assert_eq!(stored.options.idle_minutes, 0);
        core.clear_app_lock().unwrap();
        assert_eq!(core.app_lock().unwrap(), None);
        // What can't be read is not "no lock".
        core.set_ui_value("appLock", "{\"version\":1}").unwrap();
        assert!(core.app_lock().is_err());
        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A preview's seeded sample mailboxes (mail does not run for them): 忘记密码 turns the
    /// lock off and leaves them, instead of leaving the window shut for good.
    #[test]
    fn forgetting_the_password_on_sample_mail_only_turns_the_lock_off() {
        use futures::executor::block_on;
        let dir = std::env::temp_dir().join(format!("waft-app-lock-sample-{}", uuid::Uuid::new_v4()));
        let core = Core::open(&dir).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (fixture, mail) = crate::sample::fixture_paths(&root);
        crate::sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
        let accounts = core.list_accounts().unwrap().len();
        assert!(accounts > 0 && !core.mail_started());
        core.save_app_lock(&AppLockRecord::new("forgotten", AppLockOptions::default()).unwrap()).unwrap();
        block_on(core.forget_app_lock()).unwrap();
        assert_eq!(core.app_lock().unwrap(), None);
        assert_eq!(core.list_accounts().unwrap().len(), accounts);
        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
