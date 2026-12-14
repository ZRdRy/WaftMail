#!/bin/bash
# Compares the GPUI main window with the React one at a Retina scale factor (2 by default) on a
# Mac whose display is 1x, for the synthetic fixture (ui-reference/main-window.tsx), in light and
# dark Chinese and light English, 1280×820 CSS pixels (2560×1640 device pixels at 2x), with
# compare-ui.sh's regions scaled. Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints the
# share of differing pixels per region (largest channel difference over 40, as ui-compare counts).
#
# Usage: scripts/compare-ui-2x.sh <out-dir> [thread-id, default t01] [--scale S] [--onscreen]
#
# - WebKit: target/ui-snapshot with --hidpi, which sets the web view's device scale factor
#   (devicePixelRatio S, device-pixel snapping and text at S) rather than painting the 1x page
#   larger. See scripts/ui-snapshot.swift.
# - GPUI: the app's own window (WaftApp, the same sample mailbox and arguments as
#   capture-native.sh) drawn by the Metal renderer off screen at scale factor S, through the
#   hidden `--snapshot OUT --scale S` of a build with the `ui-snapshot` feature
#   (apps/waftmail/src/ui_snapshot.rs). That build is copied to
#   target/hidpi/waftmail-native-snapshot, and the normal release binary is built again
#   afterwards (cargo puts both at target/release/waftmail-native).
# - --onscreen (meant for --scale 1): also captures the on-screen window as compare-ui.sh does
#   (scripts/capture-native.sh) and compares the off-screen drawing with it, to show the harness
#   adds no differences of its own. The on-screen window has rounded corners and traffic lights
#   that a drawing of the window's content doesn't.
#
# WAFT_NO_BUILD=1 uses the binaries as they are; WAFT_SNAPSHOT_BIN=<path> uses that --snapshot
# build instead (and builds nothing). The whole run holds a scripts/locked.sh lane: the build lane
# by default, so no other build replaces target/release/waftmail-native while it runs. Without
# --onscreen it opens no window (the app draws off screen and target/ui-snapshot's activation
# policy is .prohibited), so it may run in the test lane (WAFT_LANE=test): there the
# ui-snapshot build goes to that lane's own directory ($WAFT_ARTIFACTS/hidpi), not target/hidpi.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${WAFT_BUILD_LOCK_HELD:-}" != 1 ]; then
  exec scripts/locked.sh scripts/compare-ui-2x.sh "$@"
fi
out=${1:?usage: scripts/compare-ui-2x.sh <out-dir> [thread-id] [--scale S] [--onscreen]}
shift
select=t01
scale=2
onscreen=0
while [ $# -gt 0 ]; do
  case "$1" in
    --scale) scale=$2; shift 2 ;;
    --onscreen) onscreen=1; shift ;;
    *) select=$1; shift ;;
  esac
done
if [ "$onscreen" = 1 ] && [ "${WAFT_LANE:-build}" = test ]; then
  echo "--onscreen captures a real window: run it in the build lane" >&2
  exit 2
fi
hidpi=target/hidpi
if [ "${WAFT_LANE:-build}" = test ]; then hidpi=${WAFT_ARTIFACTS:?}/hidpi; fi
mkdir -p "$out" "$hidpi"
snapshot=${WAFT_SNAPSHOT_BIN:-$hidpi/waftmail-native-snapshot}
marker="could not draw the window"
if [ "${WAFT_NO_BUILD:-0}" != 1 ] && [ -z "${WAFT_SNAPSHOT_BIN:-}" ]; then
  log=$(mktemp)
  # Compiler errors arrive as JSON messages; they are printed if no executable came out.
  exe=$(cargo build --release -p waftmail-native --features ui-snapshot --message-format=json 2>"$log" \
    | python3 -c 'import json, sys
errors = []
for line in sys.stdin:
    try:
        message = json.loads(line)
    except ValueError:
        continue
    if message.get("executable"):
        print(message["executable"])
    elif message.get("reason") == "compiler-message" and message["message"].get("level") == "error":
        errors.append(message["message"].get("rendered") or message["message"]["message"])
if errors:
    sys.stderr.write("".join(errors))' || true)
  [ -n "$exe" ] || { echo "cargo build --features ui-snapshot failed:" >&2; tail -5 "$log" >&2; rm -f "$log"; exit 1; }
  rm -f "$log"
  cp "$exe" "$snapshot.new"
  grep -q "$marker" "$snapshot.new" || { echo "the build at $exe has no --snapshot (another build replaced it); run again" >&2; exit 1; }
  mv "$snapshot.new" "$snapshot"
  cargo build --release -p waftmail-native >/dev/null 2>&1
fi
[ -x "$snapshot" ] || { echo "no $snapshot; run without WAFT_NO_BUILD" >&2; exit 1; }
[[ -x target/ui-snapshot && target/ui-snapshot -nt scripts/ui-snapshot.swift ]] \
  || swiftc -O scripts/ui-snapshot.swift -o target/ui-snapshot
[[ -x target/ui-compare && target/ui-compare -nt scripts/ui-compare.swift ]] \
  || swiftc -O scripts/ui-compare.swift -o target/ui-compare
refdir=target/ui-reference-$select
if [ ! -f "$refdir/main-light-zh-CN.html" ]; then
  (cd .. && node native/scripts/export-ui-reference.mjs "native/$refdir" "$select" >/dev/null)
fi
# compare-ui.sh's regions, in device pixels.
regions=""
for r in sidebar:0,40,220,780 list:220,0,368,820 toolbar:588,0,692,52 reader-head:588,52,692,160 reader-body:588,212,692,608; do
  name=${r%%:*}
  IFS=, read -r x y w h <<<"${r#*:}"
  regions+=" $name:$(awk -v s="$scale" -v x="$x" -v y="$y" -v w="$w" -v h="$h" \
    'BEGIN { printf "%d,%d,%d,%d", x * s, y * s, w * s, h * s }')"
done
for v in light-zh-CN dark-zh-CN light-en; do
  theme=${v%%-*}
  lang=${v#*-}
  dark=()
  if [ "$theme" = dark ]; then dark=(--dark); fi
  ./target/ui-snapshot "$refdir/main-$v.html" "$out/ref-$v.png" 1280 820 "$scale" ${dark[@]+"${dark[@]}"} --hidpi >/dev/null 2>&1
  "$snapshot" --theme "$theme" --lang "$lang" --select "$select" --backdrop --snapshot "$out/gpui-$v.png" --scale "$scale"
  echo "== $v (scale $scale)"
  # shellcheck disable=SC2086
  ./target/ui-compare "$out/ref-$v.png" "$out/gpui-$v.png" "$out/cmp-$v.png" $regions
  if [ "$onscreen" = 1 ]; then
    scripts/capture-native.sh --theme "$theme" --lang "$lang" --select "$select" --backdrop "$out/screen-$v.png"
    echo "-- on screen (compare-ui.sh's capture) against WebKit"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/ref-$v.png" "$out/screen-$v.png" "$out/cmp-screen-$v.png" $regions
    echo "-- off screen against on screen"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/screen-$v.png" "$out/gpui-$v.png" "$out/cmp-harness-$v.png" $regions
  fi
done
