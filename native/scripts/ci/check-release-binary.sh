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
#   scripts/ci/check-release-binary.sh --packaged PATH-TO-waftmail-native[.exe]
#
# What goes into an installer (scripts/package/package.sh) is also built without the default
# feature `e2e-drivers` (`--no-default-features`): the end-to-end, screenshot and benchmark
# drivers. `--packaged` checks for those as well. The plain `cargo build` above keeps them (the
# CI screenshots and the compare scripts run its `--demo` modes), so they are only checked here.
#
# Every build carries one identity mark (`IDENTITY_MARK` in apps/waftmail/src/identity.rs): the
# production identity (`production-identity`: the desktop's identifier, data directory and
# keychain) or the development one (app.waft.native). The script prints which it found and fails
# on neither or both; `--identity production|development` also fails on the other one.
#
# Exit status: 0 clean, 1 a test-only feature is present or the identity is wrong, 2 usage or
# unreadable file.
set -u

packaged=0 want_identity=""
while [ $# -gt 1 ]; do
  case "$1" in
    --packaged) packaged=1; shift ;;
    --identity)
      want_identity=${2:-}
      case "$want_identity" in production | development) ;; *) echo "--identity takes production or development" >&2; exit 2 ;; esac
      shift 2 ;;
    *) break ;;
  esac
done
bin=${1:-}
if [ -z "$bin" ] || [ ! -r "$bin" ]; then
  echo "usage: $0 [--packaged] [--identity production|development] PATH-TO-BINARY (readable file)" >&2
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
check "waftmail-core/test-support (WAFT_TEST_ONE_CLICK_ADDR: one-click unsubscribe sent to a loopback server)" "WAFT_TEST_ONE_CLICK_ADDR"
check "waftmail-core/test-support (WAFT_TEST_PRODUCTION_HOME: the production identity's paths under a stand-in home)" "WAFT_TEST_PRODUCTION_HOME"
check "waftmail-tls-roots/test-roots (trusts SSL_CERT_FILE for mail TLS)" "certificate in SSL_CERT_FILE"
check "waftmail-remote-images/test-roots (trusts SSL_CERT_FILE for remote pictures)" "SSL_CERT_FILE: "
# Not "--snapshot": a short literal in a `match` is compiled into integer comparisons and isn't
# in the binary as text (checked: a ui-snapshot build has no "--snapshot" in it).
check "the ui-snapshot feature (off-screen capture for screenshot comparisons)" "could not draw the window: "

if [ "$packaged" = 1 ]; then
  # apps/waftmail's `e2e-drivers` (src/main.rs): each string is only in a driver's code.
  drivers="the e2e-drivers feature (end-to-end, screenshot and benchmark drivers; build with --no-default-features)"
  check "$drivers: app/mail/accounts_e2e.rs" "WAFT_E2E_ACK_DIR"
  check "$drivers: app/settings/webdav/e2e.rs" "WAFT_WEBDAV_E2E_"
  check "$drivers: app/updater/e2e.rs (with a certificate fingerprint)" "WAFT_UPDATE_E2E_DAV_"
  check "$drivers: app.rs and app/thread_reader.rs probes" "WAFT_PROBE_"
  check "$drivers: app/bench.rs (--demo bench:…)" "WAFT_BENCH_PLAN"
  # Nothing in a packaged build reads the source tree (main.rs `source_root`, behind e2e-drivers).
  check "$drivers: the source tree's fixtures (main.rs source_root: --seed, --seed-large, the sample mailbox)" "fixtures/"
fi

# A Windows executable must be a GUI program (PE optional header Subsystem 2), or every launch
# opens a console window that ends the app when closed (issue #110, src/main.rs).
if [ "$(LC_ALL=C head -c 2 "$bin")" = MZ ]; then
  pe=$(od -An -t u4 -j 60 -N 4 "$bin" | tr -d ' ')
  subsystem=$(od -An -t u2 -j $((pe + 92)) -N 2 "$bin" | tr -d ' ')
  if [ "$subsystem" = 2 ]; then
    echo "windows subsystem: GUI"
  else
    echo "FAIL: $bin has Windows subsystem ${subsystem:-unknown}, not 2 (GUI): it opens a console window" >&2
    found=1
  fi
fi

identity=""
if LC_ALL=C grep -a -q -F 'WAFT-IDENTITY:production:app.waftmail.desktop;' "$bin"; then identity=production; fi
if LC_ALL=C grep -a -q -F 'WAFT-IDENTITY:development:app.waft.native;' "$bin"; then
  if [ -n "$identity" ]; then identity=both; else identity=development; fi
fi
case "$identity" in
  production | development) echo "identity: $identity" ;;
  both) echo "FAIL: $bin carries both identity marks" >&2; found=1 ;;
  *) echo "FAIL: $bin carries no identity mark (apps/waftmail/src/identity.rs IDENTITY_MARK)" >&2; found=1 ;;
esac
if [ -n "$want_identity" ] && [ "$identity" != "$want_identity" ]; then
  echo "FAIL: $bin has the $identity identity, not $want_identity" >&2
  found=1
fi

if [ "$found" = 0 ]; then
  if [ "$packaged" = 1 ]; then
    echo "ok: $bin has none of the test-only features and none of the e2e drivers"
  else
    echo "ok: $bin has none of the test-only features"
  fi
fi
exit "$found"
