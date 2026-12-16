//! `webpki_roots` as the desktop app's `mail/tls.rs` uses it (`TLS_SERVER_ROOTS`), for the
//! native client: `waftmail-core` depends on this crate under the name `webpki-roots`.
//!
//! Without features this is exactly the `webpki-roots` crate, re-exported. With the
//! `test-roots` feature, which `waftmail-core` enables only in its `[dev-dependencies]` (so
//! only test builds have it), `TLS_SERVER_ROOTS` are the certificates of the PEM file named
//! by `SSL_CERT_FILE` when that variable is set, and the bundled roots otherwise. This is the
//! same rule `rustls-native-certs` applies to the SMTP side in those test builds, so a test
//! can trust its own loopback IMAP/POP3/SMTP servers with one variable.

#[cfg(not(feature = "test-roots"))]
pub use webpki_roots::TLS_SERVER_ROOTS;

#[cfg(feature = "test-roots")]
pub static TLS_SERVER_ROOTS: std::sync::LazyLock<Vec<rustls_pki_types::TrustAnchor<'static>>> =
    std::sync::LazyLock::new(test_roots::load);

#[cfg(feature = "test-roots")]
mod test_roots {
    use rustls_pki_types::pem::PemObject;
    use rustls_pki_types::{CertificateDer, TrustAnchor};

    pub(super) fn load() -> Vec<TrustAnchor<'static>> {
        let Some(file) = std::env::var_os("SSL_CERT_FILE") else {
            return webpki_roots::TLS_SERVER_ROOTS.to_vec();
        };
        let certificates = CertificateDer::pem_file_iter(&file)
            .unwrap_or_else(|e| panic!("SSL_CERT_FILE {}: {e:?}", std::path::Path::new(&file).display()));
        certificates
            .map(|cert| {
                // scripts/ci/check-release-binary.sh recognizes this feature by this message.
                let cert = cert.expect("certificate in SSL_CERT_FILE");
                webpki::anchor_from_trusted_cert(&cert).expect("usable trust anchor").to_owned()
            })
            .collect()
    }
}
