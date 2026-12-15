#!/usr/bin/env bash
# Disposable GitHub-hosted machines only. Do not change a developer's default keychain.
set -euo pipefail
[[ "${GITHUB_ACTIONS:-}" == true && "${WAFT_RUNNER_ENVIRONMENT:-}" == github-hosted ]] ||
  { echo "Use an isolated GitHub-hosted runner for this check." >&2; exit 1; }

case "$RUNNER_OS" in
  macOS)
    original="$(security default-keychain -d user | sed -E 's/^[[:space:]]*"//;s/"$//')"
    keychain="$RUNNER_TEMP/waft-upgrade.keychain-db"
    security create-keychain -p synthetic-probe "$keychain"
    trap 'security default-keychain -d user -s "$original"; security delete-keychain "$keychain"' EXIT
    security default-keychain -d user -s "$keychain"
    security unlock-keychain -p synthetic-probe "$keychain" ;;
  Linux)
    if [[ "${1:-}" != session ]]; then
      exec dbus-run-session -- bash "$0" session
    fi
    printf '%s\n' synthetic-probe | gnome-keyring-daemon --unlock --components=secrets ;;
  Windows) ;; # DPAPI in this VM's user profile, test service only.
  *) exit 2 ;;
esac

export WAFT_ISOLATED_STORE=1
cargo test --release --locked -p waftmail-core --lib -- \
  --exact upgrade_store::desktop_credentials_survive_cold_launch --ignored --nocapture \
  2>&1 | tee "$RUNNER_TEMP/cold-check.log"
grep -Fq 'Desktop account formats: 3 entries, 2 cold launches, cleanup confirmed' "$RUNNER_TEMP/cold-check.log"
grep -Fq 'test result: ok. 1 passed; 0 failed; 0 ignored;' "$RUNNER_TEMP/cold-check.log"
