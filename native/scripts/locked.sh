#!/bin/sh
# Runs a command while holding the native workspace's build lock.
#
# The cargo on the development Mac always builds into ./target and a shared
# directory under ~/.cargo/targets, whatever CARGO_TARGET_DIR says. Several
# people (or agents) working in this tree therefore share one waftmail-native
# binary: a build started by one of them replaces the binary another one's
# window test or screenshot run is using, sometimes with different features.
# Wrapping every cargo build, cargo test and binary-launching script in this
# lock runs them one at a time, in the order they asked (lockf alone lets any
# waiter in next, so with many waiting some waited very long).
#
#   scripts/locked.sh cargo test --release -p waftmail-native --test compose_e2e
#   scripts/locked.sh scripts/compare-ui.sh out t01
#
# Type checks don't need it: scripts/check-tree.sh runs in a target directory
# of its own. Nested calls are fine: an inner call sees WAFT_BUILD_LOCK_HELD
# and runs directly.
set -eu
if [ "$#" -eq 0 ]; then
  echo "usage: scripts/locked.sh command [arguments...]" >&2
  exit 2
fi
if [ "${WAFT_BUILD_LOCK_HELD:-}" = 1 ]; then
  exec "$@"
fi
root=$(cd "$(dirname "$0")/.." && pwd)
lock="$root/target/.build.lock"
queue="$root/target/.build.queue"
mkdir -p "$queue"
# A ticket one higher than any handed out before, and a place in the line named by it and
# by this process, which stays the same through the exec below until the command is done.
ticket=$(lockf -k "$queue/.counter.lock" sh -c 'n=$(cat "$0" 2>/dev/null || echo 0); n=$((n + 1)); echo "$n" > "$0"; echo "$n"' "$queue/.counter")
place="$queue/$(printf '%010d' "$ticket").$$"
: > "$place"
told=0
while :; do
  first=""
  for entry in "$queue"/[0-9]*; do
    [ -e "$entry" ] || continue
    if kill -0 "${entry##*.}" 2>/dev/null; then
      first=$entry
      break
    fi
    rm -f "$entry" # whoever held this place has gone
  done
  [ "$first" = "$place" ] && break
  if [ "$told" = 0 ]; then
    ahead=$(ls "$queue" | awk -v me="$(basename "$place")" '$0 < me' | wc -l | tr -d ' ')
    echo "[locked] waiting, $ahead ahead in line; running now: $(cat "$lock.holder" 2>/dev/null || echo unknown)" >&2
    told=1
  fi
  sleep 1
done
export WAFT_BUILD_LOCK_HELD=1 WAFT_BUILD_LOCK_PLACE="$place"
exec lockf -k "$lock" sh -c 'echo "$$ $(date +%H:%M:%S) $*" > "$0.holder"; "$@"; status=$?; rm -f "$0.holder" "$WAFT_BUILD_LOCK_PLACE"; exit $status' "$lock" "$@"
