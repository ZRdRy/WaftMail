#!/usr/bin/env bash
# Starts the release build on the seeded sample mailbox in a virtual X display and saves a
# screenshot of each case, for .github/workflows/native.yml. Run it under Xvfb, for example
#   xvfb-run -a -s "-screen 0 1440x960x24" dbus-run-session -- scripts/ci/smoke-linux.sh BIN OUT
# With no GPU, GPUI's wgpu renderer gets Mesa's software Vulkan driver (lavapipe), or llvmpipe
# through OpenGL. Everything stays on this machine: a new data directory holds only the made-up
# sample mailbox, whose accounts have no servers, so no mail code runs.
set -euo pipefail
binary="$(realpath "$1")"
out="$(mkdir -p "$2" && realpath "$2")"
: "${DISPLAY:?run this under Xvfb (xvfb-run)}"

failed=0
shoot() {
  local name="$1"; shift
  local data
  data="$(mktemp -d "${RUNNER_TEMP:-/tmp}/waft-smoke-$name.XXXXXX")"
  RUST_LOG="${RUST_LOG:-info}" "$binary" --data-dir "$data" --seed --size 1280x820 "$@" >"$out/$name.log" 2>&1 &
  local pid=$! window=""
  for _ in $(seq 1 90); do
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "::error::$name: the app exited before showing its window"
      cat "$out/$name.log"
      failed=1
      return
    fi
    window="$(xdotool search --onlyvisible --pid "$pid" 2>/dev/null | head -n 1 || true)"
    [[ -n "$window" ]] && break
    sleep 1
  done
  if [[ -z "$window" ]]; then
    echo "::error::$name: no window within 90 s"
    import -window root "$out/$name.screen.png" || true
    kill "$pid" 2>/dev/null || true
    cat "$out/$name.log"
    failed=1
    return
  fi
  # Time to open the database, lay out the list and the first mail, and run the demo.
  sleep 8
  import -window "$window" "$out/$name.png"
  import -window root "$out/$name.screen.png"
  kill -0 "$pid" 2>/dev/null || { echo "::error::$name: the app exited while it was shown"; failed=1; }
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  echo "$name: $(identify -format '%wx%h' "$out/$name.png") window, log in $name.log"
}

shoot main-window
shoot palette --demo palette-command
shoot dark-en --theme dark --lang en
# A text field's and the compose body's menu (WebKitGTK's items, src/text_menu.rs), left open;
# the menu is a window of its own, so it shows in the .screen.png.
shoot text-menu --demo text-menu-show
shoot text-menu-rich --theme dark --demo text-menu-show-rich
exit "$failed"
