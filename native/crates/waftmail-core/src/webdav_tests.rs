//! The files on WebDAV are the desktop's, byte for byte.
//!
//! The account sync here is the desktop's own code (`src-tauri/src/account_sync`, compiled in
//! place), so what decides the bytes is that code and the crates it is built with. These tests
//! check both ends of that:
//!
//! - **The crates.** The versions behind the files (Argon2 and BLAKE2 for the key,
//!   XChaCha20-Poly1305 and what it is made of, SHA-256 for the credential backup's anchors,
//!   base64 for the recovery key) resolve to exactly the versions in `src-tauri/Cargo.lock`.
//! - **The format.** A second implementation that shares no code with the desktop's (the key from
//!   `rust-argon2`, the cipher from `orion`), written from the format alone, opens what the
//!   desktop code writes, writes what the desktop code opens, and seals the same plaintext with
//!   the same nonce into the very same bytes.
//! - **Old files.** `tests/fixtures/webdav/` holds files written with this format; they must keep
//!   opening, in either app.
//!
//! The format, as `crypto.rs` writes it: `WAFTDAV1` ‖ salt (16 bytes) ‖ nonce (24 bytes) ‖
//! XChaCha20-Poly1305(key, nonce, snapshot JSON, associated data = everything before it), the key
//! being Argon2id v1.3 (64 MiB, 3 passes, 4 lanes, 32 bytes) of the 同步密码 with that salt.

use super::*;

/// The other implementation, written from the format and nothing else.
pub(crate) mod independent {
    use orion::hazardous::aead::xchacha20poly1305;
    use orion::hazardous::stream::chacha20::SecretKey;
    use orion::hazardous::stream::xchacha20::Nonce;

    pub(crate) const ACCOUNTS_MAGIC: &[u8; 8] = b"WAFTDAV1";
    pub(crate) const CREDENTIALS_MAGIC: &[u8; 8] = b"WAFTCRD1";

    /// Argon2id v1.3, 64 MiB, 3 passes, 4 lanes, 32 bytes (RFC 9106's second recommendation).
    pub(crate) fn derive(passphrase: &str, salt: &[u8; 16]) -> [u8; 32] {
        let config = independent_argon2::Config {
            variant: independent_argon2::Variant::Argon2id,
            version: independent_argon2::Version::Version13,
            mem_cost: 64 * 1024,
            time_cost: 3,
            lanes: 4,
            secret: &[],
            ad: &[],
            hash_length: 32,
            thread_mode: independent_argon2::ThreadMode::Sequential,
        };
        independent_argon2::hash_raw(passphrase.as_bytes(), salt, &config).unwrap().try_into().unwrap()
    }

    /// `prefix ‖ nonce ‖ ciphertext ‖ tag`, the associated data being `prefix ‖ nonce`.
    pub(crate) fn seal(key: &[u8; 32], prefix: &[u8], nonce: &[u8; 24], plaintext: &[u8]) -> Vec<u8> {
        let mut blob = Vec::new();
        blob.extend_from_slice(prefix);
        blob.extend_from_slice(nonce);
        let mut sealed = vec![0; plaintext.len() + 16];
        xchacha20poly1305::seal(
            &SecretKey::from_slice(key).unwrap(),
            &Nonce::from_slice(nonce).unwrap(),
            plaintext,
            Some(&blob),
            &mut sealed,
        )
        .unwrap();
        blob.extend_from_slice(&sealed);
        blob
    }

    /// The nonce and the plaintext, if `blob` starts with `prefix` and authenticates.
    pub(crate) fn open(key: &[u8; 32], prefix: &[u8], blob: &[u8]) -> Option<([u8; 24], Vec<u8>)> {
        let header = prefix.len() + 24;
        if blob.len() < header + 16 || !blob.starts_with(prefix) {
            return None;
        }
        let nonce: [u8; 24] = blob[prefix.len()..header].try_into().unwrap();
        let mut plain = vec![0; blob.len() - header - 16];
        xchacha20poly1305::open(
            &SecretKey::from_slice(key).unwrap(),
            &Nonce::from_slice(&nonce).unwrap(),
            &blob[header..],
            Some(&blob[..header]),
            &mut plain,
        )
        .ok()?;
        Some((nonce, plain))
    }
}

const PASSPHRASE: &str = "synthetic sync passphrase";
const SALT: [u8; 16] = *b"waft-fixture-slt";

/// A mailbox as both apps keep it in the file (`Profile`), written out by hand.
fn profile_json() -> serde_json::Value {
    serde_json::json!({
        "email": "Fixture@Example.test",
        "provider": "customImap",
        "authMethod": "password",
        "displayName": "Fixture Office",
        "color": "#0090FF",
        "signature": "Regards,\nFixture",
        "organization": { "alias": "Office", "group": "Work" },
        "server": {
            "imapHost": "imap.example.test",
            "imapPort": 993,
            "imapTls": true,
            "smtpHost": "smtp.example.test",
            "smtpPort": 587,
            "smtpTls": "starttls",
            "needsImapId": false,
            "oauthClientId": null
        }
    })
}

fn snapshot_json(revision: u64) -> serde_json::Value {
    serde_json::json!({
        "revision": revision,
        "profiles": { "customImap/password/fixture@example.test": profile_json() }
    })
}

#[test]
fn the_key_is_the_one_the_format_specifies() {
    let desktop = crypto::derive(PASSPHRASE, &SALT).unwrap();
    assert_eq!(*desktop, independent::derive(PASSPHRASE, &SALT));
    assert_ne!(*desktop, independent::derive("another synthetic passphrase", &SALT));
}

#[test]
fn the_other_implementation_opens_what_the_desktop_code_writes_and_reseals_it_to_the_same_bytes() {
    let key = crypto::derive(PASSPHRASE, &SALT).unwrap();
    let snapshot: Snapshot = serde_json::from_value(snapshot_json(7)).unwrap();
    let blob = crypto::seal(&snapshot, &key, &SALT).unwrap();

    // The header: magic, then the salt, then the nonce.
    assert_eq!(&blob[..8], independent::ACCOUNTS_MAGIC);
    assert_eq!(blob[8..24], SALT);
    let prefix = &blob[..24];
    let (nonce, plain) = independent::open(&independent::derive(PASSPHRASE, &SALT), prefix, &blob).expect("opens");
    let read: serde_json::Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(read, snapshot_json(7));
    // Sealing the same plaintext with the same nonce gives the desktop's bytes exactly.
    assert_eq!(independent::seal(&key, prefix, &nonce, &plain), blob);
    // And nothing of the mailbox is readable in the file.
    for secret in ["Fixture@Example.test", "fixture@example.test", "Fixture Office", "imap.example.test"] {
        assert!(!blob.windows(secret.len()).any(|w| w == secret.as_bytes()), "{secret} in the file");
    }
}

#[test]
fn the_desktop_code_opens_what_the_other_implementation_writes() {
    let key = independent::derive(PASSPHRASE, &SALT);
    let mut prefix = independent::ACCOUNTS_MAGIC.to_vec();
    prefix.extend_from_slice(&SALT);
    let plain = serde_json::to_vec(&snapshot_json(3)).unwrap();
    let blob = independent::seal(&key, &prefix, b"an independent nonce: 24", &plain);

    assert_eq!(crypto::salt(&blob).unwrap(), SALT, "the salt is read from the file, as on a second device");
    let desktop_key = crypto::derive(PASSPHRASE, &crypto::salt(&blob).unwrap()).unwrap();
    let snapshot = crypto::open(&blob, &desktop_key, &SALT).unwrap();
    assert_eq!(snapshot.revision, 3);
    let profile = &snapshot.profiles["customImap/password/fixture@example.test"];
    assert_eq!(profile.identity(), "customImap/password/fixture@example.test");
    assert_eq!(profile.display_name, "Fixture Office");
    assert_eq!(profile.organization.group, "Work");
    assert_eq!(serde_json::to_value(&snapshot).unwrap(), snapshot_json(3));

    // A wrong passphrase, another salt or one changed byte is refused with the desktop's words.
    let wrong = crypto::derive("another synthetic passphrase", &SALT).unwrap();
    assert_eq!(crypto::open(&blob, &wrong, &SALT).err().as_deref(), Some("同步密码错误或 WebDAV 文件已损坏"));
    assert_eq!(crypto::open(&blob, &desktop_key, &[0; 16]).err().as_deref(), Some("WebDAV 加密配置已更改，请重新连接"));
    let mut changed = blob.clone();
    *changed.last_mut().unwrap() ^= 1;
    assert!(crypto::open(&changed, &desktop_key, &SALT).is_err());
}

/// `tests/fixtures/webdav/waftmail-accounts.v1.enc`: written once with this format (the
/// snapshot of `snapshot_json(2)`, the passphrase above). Both apps must keep opening it.
#[test]
fn a_file_written_earlier_still_opens() {
    let blob = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/webdav/waftmail-accounts.v1.enc")).unwrap();
    let salt = crypto::salt(&blob).unwrap();
    let key = crypto::derive(PASSPHRASE, &salt).unwrap();
    let snapshot = crypto::open(&blob, &key, &salt).unwrap();
    assert_eq!(serde_json::to_value(&snapshot).unwrap(), snapshot_json(2));
    let (_, plain) = independent::open(&independent::derive(PASSPHRASE, &salt), &blob[..24], &blob).unwrap();
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&plain).unwrap(), snapshot_json(2));
}

/// Wrote the fixture above (run by hand with `--ignored`); kept for the day the format gets a
/// new version, whose file goes next to the old one.
#[test]
#[ignore = "writes tests/fixtures/webdav/waftmail-accounts.v1.enc when it is missing"]
fn write_the_accounts_fixture() {
    let key = crypto::derive(PASSPHRASE, &SALT).unwrap();
    let snapshot: Snapshot = serde_json::from_value(snapshot_json(2)).unwrap();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/webdav");
    std::fs::create_dir_all(dir).unwrap();
    // Never replaces the file already there (`--include-ignored` runs this too).
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new().write(true).create_new(true).open(format!("{dir}/waftmail-accounts.v1.enc")) {
        file.write_all(&crypto::seal(&snapshot, &key, &SALT).unwrap()).unwrap();
    }
}

/// The crates that decide the bytes resolve to the desktop's versions.
#[test]
fn the_crates_behind_the_files_are_the_desktops_versions() {
    let native = Lock::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"));
    let desktop = Lock::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src-tauri/Cargo.lock"));
    // What the account sync code names in its Cargo.toml, followed through what each uses.
    for direct in ["argon2", "chacha20poly1305", "sha2", "base64", "getrandom", "uuid"] {
        let ours = native.closure("waftmail-core", direct);
        let theirs = desktop.closure("waftmail", direct);
        assert!(!ours.is_empty(), "{direct} is not a dependency here");
        // getrandom only fills the salt, the nonces and new keys; uuid names the vault. Their
        // own versions may differ as long as the major version matches.
        if matches!(direct, "getrandom" | "uuid") {
            let major = |v: &str| v.split('.').take(2).collect::<Vec<_>>().join(".");
            assert_eq!(major(&ours[direct]), major(&theirs[direct]), "{direct}");
            continue;
        }
        assert_eq!(ours, theirs, "{direct} and what it uses resolve to other versions than in src-tauri/Cargo.lock");
    }
}

/// A `Cargo.lock`, as package -> version -> dependencies.
struct Lock(Vec<(String, String, Vec<String>)>);

impl Lock {
    fn read(path: &str) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let mut packages = Vec::new();
        for block in text.split("[[package]]").skip(1) {
            let field = |name: &str| {
                block.lines().find_map(|l| l.strip_prefix(&format!("{name} = \""))).map(|v| v.trim_end_matches('"').to_owned())
            };
            let deps = block
                .split_once("dependencies = [")
                .map(|(_, rest)| {
                    rest.split(']').next().unwrap_or_default().lines().filter_map(|l| {
                        let l = l.trim().trim_end_matches(',').trim_matches('"');
                        (!l.is_empty()).then(|| l.to_owned())
                    })
                    .collect()
                })
                .unwrap_or_default();
            packages.push((field("name").unwrap(), field("version").unwrap(), deps));
        }
        Lock(packages)
    }

    /// The version a dependency entry (`name` or `name version`) refers to.
    fn resolve(&self, entry: &str) -> (String, String) {
        let mut parts = entry.split(' ');
        let name = parts.next().unwrap().to_owned();
        let version = match parts.next() {
            Some(v) => v.to_owned(),
            None => self.0.iter().find(|(n, ..)| *n == name).map(|(_, v, _)| v.clone()).unwrap(),
        };
        (name, version)
    }

    /// `direct` as `root` uses it, and everything it uses, by name and version.
    fn closure(&self, root: &str, direct: &str) -> std::collections::BTreeMap<String, String> {
        let mut found = std::collections::BTreeMap::new();
        let Some((_, _, deps)) = self.0.iter().find(|(n, ..)| n == root) else { return found };
        let Some(start) = deps.iter().find(|d| d.split(' ').next() == Some(direct)) else { return found };
        // Platform glue and randomness, which do not decide any byte of the files.
        const NOT_FORMAT: &[&str] = &[
            "libc", "cfg-if", "version_check", "wasi", "wasip2", "wasip3", "wit-bindgen", "r-efi", "js-sys",
            "wasm-bindgen", "windows-sys", "windows-targets", "windows-link", "rand_core", "getrandom",
        ];
        let mut queue = vec![self.resolve(start)];
        while let Some((name, version)) = queue.pop() {
            if name != direct && NOT_FORMAT.contains(&name.as_str()) {
                continue;
            }
            if found.insert(name.clone(), version.clone()).is_some() {
                continue;
            }
            if let Some((_, _, deps)) = self.0.iter().find(|(n, v, _)| *n == name && *v == version) {
                queue.extend(deps.iter().map(|d| self.resolve(d)));
            }
        }
        found
    }
}
