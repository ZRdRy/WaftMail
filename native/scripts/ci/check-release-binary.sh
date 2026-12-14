#!/bin/sh
# Checks that an app binary meant to be shipped was built without the test-only features.
#
#   scripts/ci/check-release-binary.sh PATH-TO-waftmail-native[.exe]
#
# `cargo test` builds the app with its dev-dependencies' features (apps/waftmail/Cargo.toml):
# waftmail-core's `test-updater` (the updater takes its endpoint and public key from
# WAFT_TEST_UPDATER_*, so a test can sign its own packages) and `test-tls-roots` (mail and HTTPS
# trust the certificate authority in SSL_CERT_FILE), and remote-images' `test-roots`. A binary
# left in target/ by `cargo test` has them, and one built with `--features ui-snapshot` has the
# off-screen capture. None of these may ever be packaged: build the binary you package with a
# plain `cargo build --release -p waftmail-native --locked` in a clean target directory, and run
# this script on that exact file before packaging or signing it.
#
# Each feature is recognized by a string only its code contains; the plain release build has
# none of them (checked on this file's introduction against a clean build, a `cargo test` build
# and a `--features ui-snapshot` build, see docs/native-rewrite/06-platform-ci.md). The code
# that holds each string says so; change both together.
#
# Exit status: 0 clean, 1 a test-only feature is present, 2 usage or unreadable file.
set -u

bin=${1:-}
if [ -z "$bin" ] || [ ! -r "$bin" ]; then
  echo "usage: $0 PATH-TO-BINARY (readable file)" >&2
  exit 2
fi

found=0
check() {
  # $1: the feature, $2: a string only that feature's code contains.
  if LC_ALL=C grep -a -q -F -- "$2" "$bin"; then
    echo "FAIL: $bin contains \"$2\": built with $1, which must never be shipped" >&2
    found=1
  fi
}

check "waftmail-core/test-updater (WAFT_TEST_UPDATER_*: test endpoint and signing key)" "WAFT_TEST_UPDATER_"
check "waftmail-tls-roots/test-roots (trusts SSL_CERT_FILE for mail TLS)" "certificate in SSL_CERT_FILE"
check "waftmail-remote-images/test-roots (trusts SSL_CERT_FILE for remote pictures)" "SSL_CERT_FILE: "
# Not "--snapshot": a short literal in a `match` is compiled into integer comparisons and isn't
# in the binary as text (checked: a ui-snapshot build has no "--snapshot" in it).
check "the ui-snapshot feature (off-screen capture for screenshot comparisons)" "could not draw the window: "

if [ "$found" = 0 ]; then
  echo "ok: $bin has none of the test-only features"
fi
exit "$found"
