#!/usr/bin/env bash
# Starts the release build on the seeded sample mailbox and saves a screenshot of each case, for
# .github/workflows/native.yml. GPUI draws with Metal, so this needs a session with a window
# server and a Metal device; it says so when the runner has none. Everything stays on this
# machine: a new data directory holds only the made-up sample mailbox, whose accounts have no
# servers, so no mail code runs.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
binary="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
out="$(mkdir -p "$2" && cd "$2" && pwd)"

# The Metal devices this machine has, as GPUI will see them.
swift -e 'import Metal; let all = MTLCopyAllDevices(); print("Metal devices: \(all.isEmpty ? "none" : all.map(\.name).joined(separator: ", "))")' || true

failed=0
shoot() {
  local name="$1"; shift
  local data pid window=""
  data="$(mktemp -d "${RUNNER_TEMP:-/tmp}/waft-smoke-$name.XXXXXX")"
  "$binary" --data-dir "$data" --seed --size 1280x820 "$@" >"$out/$name.log" 2>&1 &
  pid=$!
  for _ in $(seq 1 90); do
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "::error::$name: the app exited before showing its window"
      cat "$out/$name.log"
      failed=1
      return
    fi
    window="$(swift "$here/../window-id.swift" "$pid" 2>/dev/null || true)"
    [[ -n "$window" ]] && break
    sleep 1
  done
  if [[ -z "$window" ]]; then
    echo "::error::$name: no window within 90 s"
    kill "$pid" 2>/dev/null || true
    cat "$out/$name.log"
    failed=1
    return
  fi
  # Time to open the database, lay out the list and the first mail, and run the demo.
  sleep 8
  screencapture -x -o -l "$window" "$out/$name.png" || { echo "::warning::$name: screencapture failed"; failed=1; }
  kill -0 "$pid" 2>/dev/null || { echo "::error::$name: the app exited while it was shown"; failed=1; }
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  echo "$name: window $window, log in $name.log"
}

shoot main-window
shoot palette --demo palette-command
shoot dark-en --theme dark --lang en
exit "$failed"
