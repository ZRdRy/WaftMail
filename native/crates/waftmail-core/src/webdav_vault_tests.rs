//! The credential backup's file (`waftmail-credentials.v1.enc`) and recovery key are the
//! desktop's, byte for byte; see src/webdav_tests.rs for how and why.
//!
//! The format, as `vault/format.rs` writes it: `WAFTCRD1` ‖ nonce (24 bytes) ‖
//! XChaCha20-Poly1305(key, nonce, snapshot JSON, associated data = magic ‖ nonce), the key being
//! the 32 random bytes the recovery key spells out (`wv1-` and their unpadded URL-safe base64).

use base64::Engine;

use super::format::{self, Binding, Entry};
use super::super::format_tests::independent;
use super::Key;

const PASSWORD: &str = "synthetic-mail-app-password";

fn snapshot_json() -> serde_json::Value {
    serde_json::json!({
        "id": "6f1c9a52-3d0e-4c1b-9a43-0f6b7d2e8a10",
        "revision": 4,
        "publisher": "0b8f3d1e-2c4a-4f5e-8a9b-1c2d3e4f5a6b",
        "scope_id": "a3e5c7d9-1b2f-4a6c-8e0d-2f4b6d8a0c1e",
        "updated_at": 1_765_000_000_000i64,
        "entries": {
            "customImap/password/fixture@example.test": {
                "binding": {
                    "email": "fixture@example.test",
                    "provider": "customImap",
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
                },
                "password": PASSWORD
            }
        }
    })
}

fn key() -> Key {
    zeroize::Zeroizing::new(*b"0123456789abcdef0123456789ABCDEF")
}

#[test]
fn the_recovery_key_spells_out_the_32_byte_key() {
    let key = key();
    let code = format::recovery_code(&key);
    let independent_code = format!("wv1-{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(*key));
    assert_eq!(code, independent_code);
    assert_eq!(code.len(), 4 + 43);
    assert_eq!(*format::parse_recovery_code(format!("  {code}\n")).unwrap(), *key);
    assert_eq!(format::parse_recovery_code("wv1-short".into()).err().as_deref(), Some("恢复密钥格式无效"));
}

#[test]
fn the_other_implementation_opens_the_desktop_backup_and_reseals_it_to_the_same_bytes() {
    let snapshot: format::Snapshot = serde_json::from_value(snapshot_json()).unwrap();
    let (blob, _) = format::seal(&snapshot, &key()).unwrap();
    assert_eq!(&blob[..8], independent::CREDENTIALS_MAGIC);
    let (nonce, plain) = independent::open(&key(), independent::CREDENTIALS_MAGIC, &blob).expect("opens");
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&plain).unwrap(), snapshot_json());
    assert_eq!(independent::seal(&key(), independent::CREDENTIALS_MAGIC, &nonce, &plain), blob);
    assert!(!blob.windows(PASSWORD.len()).any(|w| w == PASSWORD.as_bytes()), "the password is readable in the file");
}

#[test]
fn the_desktop_code_opens_a_backup_the_other_implementation_wrote() {
    let plain = serde_json::to_vec(&snapshot_json()).unwrap();
    let blob = independent::seal(&key(), independent::CREDENTIALS_MAGIC, b"credential nonce, 24 b..", &plain);
    let (snapshot, anchor) = format::open(&blob, &key(), None).unwrap();
    assert_eq!(snapshot.revision, 4);
    let entry: &Entry = &snapshot.entries["customImap/password/fixture@example.test"];
    assert_eq!(entry.password.0, PASSWORD);
    let binding: &Binding = &entry.binding;
    assert_eq!(binding.identity(), "customImap/password/fixture@example.test");
    assert_eq!(anchor.revision, 4);
    // The anchor (what a later file is checked against) is the file's own SHA-256.
    let (_, again) = format::open(&blob, &key(), Some(&anchor)).unwrap();
    assert!(again == anchor);

    let wrong = zeroize::Zeroizing::new([7u8; 32]);
    assert_eq!(format::open(&blob, &wrong, None).err().as_deref(), Some("恢复密钥错误或邮箱凭据文件损坏"));
}
