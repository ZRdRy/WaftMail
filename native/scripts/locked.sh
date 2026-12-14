#!/bin/sh
# Runs a command while holding one of the native workspace's two build locks, in the order
# the commands asked (lockf alone lets any waiter in next, so some waited very long).
#
# The build lane: the cargo on the development Mac always builds into ./target and a shared
# directory under ~/.cargo/targets, whatever CARGO_TARGET_DIR says, so everyone using it shares
# one waftmail-native binary, and a build replaces the binary another run is using. Scripts
# that run target/release/waftmail-native (compare-*.sh, capture scripts) need this lane.
#
# The test lane: tests that open no window, run with the stock cargo (scripts/lane-bin) and a
# target directory of their own, at the same time as the build lane. Anything that opens an app
# or WebKit window stays in the build lane: a window that comes to the front takes the focus
# from the other lane's window, which blurs its fields mid-test or mid-capture. Every test in
# apps/waftmail/tests opens one. So a `cargo test` comes here only when it builds without
# running (--no-run), tests packages other than waftmail-native, or picks only waftmail-native's
# --lib/--bin/--doc tests. Put WAFT_LANE=test in front of a script or loop that only runs such
# tests (with plain `cargo`, not ~/.cargo/bin/cargo, which is the fork) to run it here too.
#
#   scripts/locked.sh cargo test --release -p waftmail-native --test compose_e2e
#   WAFT_LANE=test scripts/locked.sh sh -c 'for n in 1 2 3; do cargo test --release ...; done'
#   scripts/locked.sh scripts/compare-ui.sh out t01
#
# Type checks need neither: scripts/check-tree.sh runs in a target directory of its own.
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
lane=${WAFT_LANE:-}
# Whether `cargo test <arguments>` opens no window (see above).
headless_test() {
  native=0 targets=0 windows=0 packages=0 prev=""
  for arg in "$@"; do
    [ "$arg" = -- ] && break
    case "$prev" in
      -p | --package)
        packages=1
        [ "$arg" = waftmail-native ] && native=1
        ;;
      --test) windows=1 ;;
    esac
    case "$arg" in
      --no-run) return 0 ;;
      --package=*)
        packages=1
        [ "$arg" = --package=waftmail-native ] && native=1
        ;;
      --lib | --bin | --bins | --doc) targets=1 ;;
      --tests | --test=* | --all-targets | --workspace | --examples | --benches) windows=1 ;;
    esac
    prev=$arg
  done
  [ "$windows" = 1 ] && return 1
  [ "$packages" = 0 ] && return 1 # the whole workspace
  [ "$native" = 0 ] || [ "$targets" = 1 ]
}
if [ -z "$lane" ]; then
  lane=build
  if [ "$(basename "$1")" = cargo ] && [ "${2:-}" = test ]; then
    cmd=$1
    shift 2
    if headless_test "$@"; then lane=test; fi
    set -- "$cmd" test "$@"
  fi
fi
case "$lane" in
  build)
    lock="$root/target/.build.lock"
    queue="$root/target/.build.queue"
    ;;
  test)
    lock="$root/target/.test.lock"
    queue="$root/target/.test.queue"
    export CARGO_TARGET_DIR="$HOME/.cargo/targets/WaftMail-native-test-lane"
    export PATH="$root/scripts/lane-bin:$PATH"
    if [ "$(basename "$1")" = cargo ]; then
      shift
      set -- cargo "$@"
    fi
    ;;
  *)
    echo "scripts/locked.sh: WAFT_LANE must be build or test, not $lane" >&2
    exit 2
    ;;
esac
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
    echo "[locked] $lane lane: waiting, $ahead ahead in line; running now: $(cat "$lock.holder" 2>/dev/null || echo unknown)" >&2
    told=1
  fi
  sleep 1
done
export WAFT_BUILD_LOCK_HELD=1 WAFT_BUILD_LOCK_PLACE="$place" WAFT_LANE="$lane"
export WAFT_LANE_NAME="$lane"
# target/.lock-history: one line per job (lane, start, seconds held, exit status, command), to
# see where the time goes.
exec lockf -k "$lock" sh -c 'echo "$$ $(date +%H:%M:%S) $*" > "$0.holder"; start=$(date +%s); "$@"; status=$?; rm -f "$0.holder" "$WAFT_BUILD_LOCK_PLACE"; printf "%s %s %ss exit %s %s\n" "$WAFT_LANE_NAME" "$(date -r "$start" +%H:%M:%S)" "$(( $(date +%s) - start ))" "$status" "$(echo "$*" | tr "\n" " " | cut -c1-200)" >> "${0%/*}/.lock-history"; exit $status' "$lock" "$@"
