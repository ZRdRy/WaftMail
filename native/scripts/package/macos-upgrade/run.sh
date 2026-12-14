#!/bin/bash
# Window phase only, invoked by smoke-macos-upgrade.py under scripts/locked.sh.
set -euo pipefail
[ "${WAFT_BUILD_LOCK_HELD:-}" = 1 ] && [ "${WAFT_LANE:-}" = build ] || exit 2
scripts=$(cd "$(dirname "$0")/../.." && pwd)
read_root() {
  [ -s "$WAFT_TEST_ROOT_FILE" ] || return 1
  root=$(cat "$WAFT_TEST_ROOT_FILE")
  [[ "$root" == "$(dirname "$WAFT_TEST_ROOT_FILE")/target/tmp/update-e2e-"* ]]
}
stop() {
  read_root || return 0
  [ -s "$root/new.pid" ] || return 0
  pid=$(cat "$root/new.pid")
  if [[ $(ps -o comm= -p "$pid" || true) == "$root/Apps With Space/Waft Native.app/Contents/MacOS/waftmail-native" ]]; then
    kill "$pid" || true
  fi
}
trap stop EXIT
"$1" --nocapture
read_root
cat "$root/opener.log"
pid=$(cat "$root/new.pid")
for _ in $(seq 1 30); do
  kill -0 "$pid" || { cat "$root/new.log"; exit 1; }
  window=$(swift "$scripts/window-id.swift" "$pid" 2>/dev/null || true)
  [ -n "$window" ] && break
  sleep 0.5
done
[ -n "$window" ] || { echo "No new app window" >&2; exit 1; }
sleep 2
kill -0 "$pid"
python3 -I "$WAFT_SQLITE_CHECK" "$root" restarted
[ "$(wc -l < "$root/opened.log" | xargs)" = 1 ]
echo "Verified a single restart into $WAFT_TEST_OFFERED with window $window."
