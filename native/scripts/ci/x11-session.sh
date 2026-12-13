#!/usr/bin/env bash
# Runs a command in a desktop session of its own on Linux, for the window tests and the
# screenshots in .github/workflows/native.yml: an X server without a screen (Xvfb, 1440x960),
# a D-Bus session bus, and Openbox as the window manager, which decides, as on a desktop, which
# window is active and draws its title bar.
#
#   scripts/ci/x11-session.sh <command> [arguments...]
set -euo pipefail
if [[ -z "${WAFT_X11_SESSION:-}" ]]; then
  export WAFT_X11_SESSION=1
  exec xvfb-run -a -s "-screen 0 1440x960x24" dbus-run-session -- "$0" "$@"
fi
openbox --sm-disable > /dev/null 2>&1 &
# Until the window manager has taken over the screen.
for _ in $(seq 50); do
  xprop -root _NET_SUPPORTING_WM_CHECK 2> /dev/null | grep -q 'window id' && break
  sleep 0.1
done
"$@"
