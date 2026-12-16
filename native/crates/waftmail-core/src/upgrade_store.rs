//! Cold reads of the desktop account format on disposable CI machines only.
//! Every reader starts from an empty process cache. No account or network is involved.
use crate::credentials::{self, AccountSecret};
use std::process::Command;

#[cfg(not(windows))]
const SERVICE: &str = "app.waftmail.desktop.tests";

fn configure() {
    // In a test build credentials.rs uses the ".tests" service. Windows needs
    // the unredirected LocalAppData root, also with that test-only suffix.
    #[cfg(windows)]
    let service = keyring::DESKTOP_SERVICE;
    #[cfg(not(windows))]
    let service = SERVICE;
    keyring::configure(keyring::CredentialStore::Keychain {
        service: service.into(),
    })
    .unwrap();
}

#[cfg(windows)]
fn desktop_file(id: &str) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    desktop_dirs::data_local_dir()
        .unwrap()
        .join("app.waftmail.desktop.tests")
        .join("account-secrets")
        .join(format!("{:x}.bin", Sha256::digest(id.as_bytes())))
}

fn seed(id: &str, payload: &str) {
    // The desktop uses Entry::set_password directly, the GPUI adapter uses set_secret.
    #[cfg(not(windows))]
    desktop_keyring::Entry::new(SERVICE, id)
        .unwrap()
        .set_password(payload)
        .unwrap();
    #[cfg(windows)]
    {
        // Windows shares the desktop's exact DPAPI implementation. Independently
        // require the encrypted file to land where the desktop looks for it.
        assert!(!desktop_file(id).exists());
        credentials::save_secret(id, &serde_json::from_str(payload).unwrap()).unwrap();
        let encrypted = std::fs::read(desktop_file(id)).unwrap();
        assert!(!encrypted.is_empty() && encrypted != payload.as_bytes());
    }
}

fn verify(id: &str, payload: &str) {
    let expected: AccountSecret = serde_json::from_str(payload).unwrap();
    assert!(credentials::account_has_secret(id).unwrap());
    let actual = credentials::load_secret(id).unwrap();
    assert!(
        actual.password == expected.password
            && actual.access_token == expected.access_token
            && actual.refresh_token == expected.refresh_token
            && actual.expires_at == expected.expires_at
            && actual.client_id == expected.client_id,
        "account fields changed across restart"
    );
    #[cfg(windows)]
    assert!(desktop_file(id).is_file());
}

#[test]
#[ignore = "CI runs explicitly with a disposable OS credential store"]
fn desktop_credentials_survive_cold_launch() {
    const NAME: &str = "upgrade_store::desktop_credentials_survive_cold_launch";
    assert_eq!(std::env::var("WAFT_ISOLATED_STORE").as_deref(), Ok("1"));
    configure();
    let child = std::env::var("WAFT_COLD_READER").ok();
    let nonce = child
        .as_ref()
        .map(|s| uuid::Uuid::parse_str(s).unwrap())
        .unwrap_or_else(uuid::Uuid::new_v4);
    let records = [
        (
            format!("waft-test-{nonce}-password"),
            r#"{"password":"synthetic-口令-1"}"#,
        ),
        (
            format!("waft-test-{nonce}-app"),
            r#"{"password":"synthetic-app-code-2"}"#,
        ),
        (
            format!("waft-test-{nonce}-oauth"),
            r#"{"accessToken":"synthetic-access","refreshToken":"synthetic-refresh","expiresAt":1234567890,"clientId":"synthetic-client"}"#,
        ),
    ];
    if child.is_some() {
        for (id, payload) in &records {
            verify(id, payload);
        }
        println!("COLD_READ_OK 3");
        return;
    }
    struct Cleanup<'a>(&'a [(String, &'a str)]);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            for (id, _) in self.0 {
                let _ = credentials::delete_secret(id);
            }
        }
    }
    let cleanup = Cleanup(&records);
    for (id, payload) in &records {
        seed(id, payload);
    }
    for _ in 0..2 {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", NAME, "--nocapture"])
            .env("WAFT_COLD_READER", nonce.to_string())
            .output()
            .unwrap();
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("COLD_READ_OK 3"),
            "cold credential read failed, no sensitive output retained"
        );
    }
    drop(cleanup);
    for (id, _) in &records {
        assert!(!credentials::account_has_secret(id).unwrap());
    }
    println!("Desktop account formats: 3 entries, 2 cold launches, cleanup confirmed");
}
