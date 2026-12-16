//! Which Waft this build is, and where it keeps its mail when no `--data-dir` is given
//! (waftmail_core::identity has the rules; this adds the app's side).
//!
//! | build                                   | identifier             | no `--data-dir` opens                     | account secrets |
//! |-----------------------------------------|------------------------|-------------------------------------------|-----------------|
//! | production (`production-identity`)      | `app.waftmail.desktop` | the desktop's data directory              | keychain service `app.waftmail.desktop` (Windows: its DPAPI files) |
//! | installed test copy (packaged, no feature) | `app.waft.native`   | `<platform data dir>/app.waft.native`     | keychain service `app.waftmail.native-dev` |
//! | anything run where cargo built it       | `app.waft.native`      | the sample mailbox, as always (a build without `e2e-drivers` has none and asks for `--data-dir`) | memory          |
//! | test build with `WAFT_TEST_PRODUCTION_HOME` | `app.waftmail.desktop` (paths only) | the desktop's data directory laid out under that folder | memory |
//!
//! The production build also brings the desktop's WebView `localStorage` over once
//! (web_storage.rs, the same import `--web-storage` runs), and its autostart entry is the
//! desktop's (no `--data-dir`).

use std::path::{Path, PathBuf};

pub use waftmail_core::identity::{production, DESKTOP_IDENTIFIER, DEVELOPMENT_IDENTIFIER, IDENTIFIER, PRODUCTION_BUILD};

// The app's own test-only features. (waftmail-core and waftmail-remote-images refuse theirs.)
#[cfg(all(feature = "production-identity", any(feature = "ui-snapshot", feature = "e2e-drivers")))]
compile_error!("waftmail-native: `production-identity` cannot be built with a test feature (ui-snapshot, e2e-drivers)");

/// The product name: the desktop's for the production build, the packaged test flavour's
/// otherwise.
#[allow(dead_code)] // For the packaging (bundle names) and the release-binary check.
pub const PRODUCT_NAME: &str = if PRODUCTION_BUILD { "Waft" } else { "Waft Native" };

/// What scripts/ci/check-release-binary.sh reads to tell which identity a binary has. Kept in
/// the binary by `#[used]` and [`keep_mark`]; change both together.
#[used]
static IDENTITY_MARK: &[u8] = if PRODUCTION_BUILD {
    b"WAFT-IDENTITY:production:app.waftmail.desktop;"
} else {
    b"WAFT-IDENTITY:development:app.waft.native;"
};

/// Reads [`IDENTITY_MARK`] once at start. `#[used]` keeps it only as far as the object file:
/// the MSVC linker's `/OPT:REF` still dropped it, and Windows release binaries carried no mark
/// (CI run 49266508162).
pub fn keep_mark() {
    std::hint::black_box(IDENTITY_MARK);
}

/// Where a run with no `--data-dir` keeps its mail, and how.
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub data_dir: PathBuf,
    /// The desktop's WebView data directory, whose `localStorage` is brought over once.
    pub web_storage: Option<PathBuf>,
    pub credentials: waftmail_core::CredentialStore,
}

/// The data directory for a run with no `--data-dir`, see the table at the top. `None`: the
/// sample mailbox.
pub fn default_location() -> Option<Location> {
    if let Some(data_dir) = waftmail_core::identity::production_data_dir() {
        return Some(match waftmail_core::identity::stand_in_home() {
            // A test's stand-in: nothing of the user's, secrets in memory.
            Some(home) => Location {
                data_dir,
                web_storage: Some(stand_in_web_storage(&home)),
                credentials: waftmail_core::CredentialStore::Memory,
            },
            None => Location {
                data_dir,
                web_storage: crate::web_storage::default_root(DESKTOP_IDENTIFIER),
                credentials: waftmail_core::CredentialStore::Keychain { service: waftmail_core::DESKTOP_SERVICE.to_owned() },
            },
        });
    }
    let exe = std::env::current_exe().ok()?;
    if !installed_copy(&exe) {
        return None;
    }
    Some(Location {
        data_dir: waftmail_core::identity::platform_data_dir()?.join(DEVELOPMENT_IDENTIFIER),
        web_storage: None,
        credentials: waftmail_core::CredentialStore::native_dev_keychain(),
    })
}

/// Whether `dir` is where a run with no `--data-dir` keeps its mail (links resolved).
pub fn is_default_data_dir(dir: &Path) -> bool {
    let Some(location) = default_location() else { return false };
    let resolve = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    resolve(dir) == resolve(&location.data_dir)
}

/// Whether `exe` is an installed copy, not one where cargo put it: no folder up from it holds
/// cargo's `CACHEDIR.TAG` (development and test runs, and the copies scripts/e2e.sh runs) and,
/// on the Mac, it is inside an app bundle.
pub fn installed_copy(exe: &Path) -> bool {
    let in_build = exe.ancestors().skip(1).any(|dir| dir.join("CACHEDIR.TAG").is_file());
    let bundled = !cfg!(target_os = "macos") || exe.to_string_lossy().contains(".app/Contents/MacOS/");
    !in_build && bundled
}

/// The desktop's WebView data directory laid out under a stand-in home, as web_storage.rs
/// finds it under the real one.
fn stand_in_web_storage(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/WebKit").join(DESKTOP_IDENTIFIER).join("WebsiteData")
    } else if cfg!(target_os = "windows") {
        home.join("AppData/Local").join(DESKTOP_IDENTIFIER).join("EBWebView")
    } else {
        home.join(".local/share").join(DESKTOP_IDENTIFIER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The updater compares this crate's version with the release's: it must be the desktop's,
    /// or a native build would offer an older Tauri release as an update.
    #[test]
    fn the_version_is_the_desktop_s() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../../../src-tauri/tauri.conf.json")).unwrap();
        assert_eq!(Some(env!("CARGO_PKG_VERSION")), conf["version"].as_str(), "apps/waftmail/Cargo.toml version");
    }

    #[test]
    fn a_development_build_keeps_its_own_identity() {
        assert!(!PRODUCTION_BUILD);
        assert_eq!(IDENTIFIER, "app.waft.native");
        assert_eq!(PRODUCT_NAME, "Waft Native");
        assert!(IDENTITY_MARK.starts_with(b"WAFT-IDENTITY:development:"));
    }

    #[test]
    fn a_run_from_the_build_folder_has_no_default_data_dir() {
        // `cargo test` runs from target/, which holds CACHEDIR.TAG.
        let exe = std::env::current_exe().unwrap();
        assert!(!installed_copy(&exe));
        if !production() {
            assert_eq!(default_location(), None);
        }
    }

    #[test]
    fn an_installed_copy_is_told_apart() {
        let root = std::env::temp_dir().join(format!("identity-installed-{}", std::process::id()));
        let bundle = root.join("Waft Native.app/Contents/MacOS/waftmail-native");
        std::fs::create_dir_all(bundle.parent().unwrap()).unwrap();
        assert!(installed_copy(&bundle));
        std::fs::write(root.join("CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55").unwrap();
        assert!(!installed_copy(&bundle));
        if cfg!(target_os = "macos") {
            std::fs::remove_file(root.join("CACHEDIR.TAG")).unwrap();
            assert!(!installed_copy(&root.join("bin/waftmail-native")));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
