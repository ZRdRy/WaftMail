#!/bin/sh
# Runs a command while holding the native workspace's build lock.
#
# The cargo on the development Mac always builds into ./target and a shared
# directory under ~/.cargo/targets, whatever CARGO_TARGET_DIR says. Several
# people (or agents) working in this tree therefore share one waftmail-native
# binary: a build started by one of them replaces the binary another one's
# window test or screenshot run is using, sometimes with different features.
# Wrapping every cargo build, cargo test and binary-launching script in this
# lock runs them one at a time.
#
#   scripts/locked.sh cargo test --release -p waftmail-native --test compose_e2e
#   scripts/locked.sh scripts/compare-ui.sh out t01
#
# Nested calls are fine: an inner call sees WAFT_BUILD_LOCK_HELD and runs directly.
set -eu
if [ "$#" -eq 0 ]; then
  echo "usage: scripts/locked.sh command [arguments...]" >&2
  exit 2
fi
if [ "${WAFT_BUILD_LOCK_HELD:-}" = 1 ]; then
  exec "$@"
fi
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/target"
lock="$root/target/.build.lock"
if ! lockf -s -t 0 "$lock" true 2>/dev/null; then
  echo "[locked] waiting for another build or test run to finish: $(cat "$lock.holder" 2>/dev/null || echo unknown)" >&2
fi
export WAFT_BUILD_LOCK_HELD=1
exec lockf -k "$lock" sh -c 'echo "$$ $(date +%H:%M:%S) $*" > "$0.holder"; "$@"; status=$?; rm -f "$0.holder"; exit $status' "$lock" "$@"
