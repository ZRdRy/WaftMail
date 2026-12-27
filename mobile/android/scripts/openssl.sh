#!/bin/sh
# Stands in for perl when the crate openssl-src configures OpenSSL ("perl ./Configure …"). Waft reaches a
# few old mail servers with it (src-tauri/src/mail/tls.rs); what that never takes stays out of the app.
exec perl "$@" \
    no-argon2 no-aria no-bf no-blake2 no-cast no-cmp no-cms no-ct no-dtls no-ec2m no-gost no-http no-lms \
    no-md4 no-mdc2 no-ml-dsa no-ml-kem no-ocb no-ocsp no-psk no-quic no-rc2 no-rc4 no-rfc3779 no-rmd160 \
    no-scrypt no-siphash no-siv no-slh-dsa no-sm2 no-sm3 no-sm4 no-srp no-srtp no-ssl-trace no-ts \
    no-ui-console no-whirlpool
