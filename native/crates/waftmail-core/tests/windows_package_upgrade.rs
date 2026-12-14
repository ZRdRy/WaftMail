//! The Windows package job passes an actual test-flavour NSIS installer and
//! stages it here. The ephemeral private key never leaves this process.
#![cfg(feature = "test-updater")]

use std::{io::Write, path::Path};
use waftmail_core::updater::{is_update, testing::TestSigner, verify_signature};

fn check_package(source: &[u8], downloaded: &[u8], filename: &str, version: &str, previous: &str) {
    let installed = semver::Version::parse(previous).expect("installed NSIS version");
    let offered = semver::Version::parse(version).expect("offered NSIS version");
    assert!(is_update(&installed, &offered, false), "expected an upgrade from {installed} to {offered}");
    let signer = TestSigner::generate();
    let key = signer.public_key();
    let signature = signer.sign(source, filename, Some(version));
    verify_signature(downloaded, &signature, &key, version, true)
        .expect("NSIS package and version match");
    assert!(verify_signature(downloaded, &signature, &key, previous, true).is_err());
    let mut tampered = downloaded.to_vec();
    let last = tampered.last_mut().expect("nonempty package");
    *last ^= 1;
    assert!(verify_signature(&tampered, &signature, &key, version, true).is_err());
}

#[test]
fn package_signature_binds_the_version_and_downloaded_bytes() {
    check_package(
        b"synthetic",
        b"synthetic",
        "Waft Native_0.4.8_x64-setup.exe",
        "0.4.8",
        "0.4.7",
    );
}

#[test]
#[ignore = "scripts/package/smoke-windows.ps1 supplies the two files on a hosted runner"]
fn verify_windows_test_installer() {
    let var = |name| std::env::var(name).expect("Windows package job input");
    assert_eq!(var("RUNNER_ENVIRONMENT"), "github-hosted");
    let version = var("WAFT_NSIS_VERSION");
    let previous = var("WAFT_NSIS_PREVIOUS");
    let package = var("WAFT_NSIS_TEST_PACKAGE");
    let filename = format!("Waft Native_{version}_x64-setup.exe");
    assert_eq!(Path::new(&package).file_name().unwrap(), filename.as_str());
    let bytes = std::fs::read(package).expect("test flavour");
    assert!(bytes.starts_with(b"MZ"));
    let staged = var("WAFT_NSIS_DOWNLOAD");
    let installer_name = format!("Waft Native-{version}-installer.exe");
    assert!(Path::new(&staged).is_absolute());
    assert_eq!(Path::new(&staged).file_name().unwrap(), installer_name.as_str());
    std::fs::File::create_new(&staged)
        .expect("fresh temporary installer path")
        .write_all(&bytes)
        .expect("write temporary installer");
    let downloaded = std::fs::read(staged).expect("staged update");
    check_package(&bytes, &downloaded, &filename, &version, &previous);
    println!(
        "Verified {} signed bytes for {version}. Wrong versions and modified packages were refused.",
        bytes.len()
    );
}
