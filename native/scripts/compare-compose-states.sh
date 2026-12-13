#!/bin/bash
# Compares the GPUI compose window's states with the React ones rendered by WebKit
# (ui-reference/compose-window.tsx, compose/window/demo.rs): recipients filled in, attachment
# chips, the recipient suggestions, an incomplete address, the account picker, and the dialog
# of each check before sending (no subject, an attachment spoken of, a reply to check). Each
# in light and dark Chinese and light English at the default 720×640, and in light Chinese at
# the smallest window, 520×420. Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints the
# share of differing pixels per region.
#
# Usage: scripts/compare-compose-states.sh <out-dir> [state…]
# Needs target/ui-snapshot and target/ui-compare and a release build of the client (WAFT_BIN
# picks another one). REFDIR picks where the reference pages are (exported when missing). Run
# it under scripts/locked.sh, as it launches the shared client binary.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-compose-states.sh <out-dir> [state…]}
shift
mkdir -p "$out"
refdir=${REFDIR:-target/compose-reference}
if [ ! -f "$refdir/compose-check-reply-light-en.html" ]; then
  (cd .. && node native/scripts/export-compose-reference.mjs "native/$refdir" >/dev/null)
fi
states=("$@")
if [ ${#states[@]} -eq 0 ]; then
  states=(filled attachments suggest invalid from check-subject check-attachment check-reply)
fi
compare() { # state theme lang width height
  local state=$1 theme=$2 lang=$3 w=$4 h=$5
  local dark=() name="$state-$theme-$lang" demo args
  if [ "$theme" = dark ]; then dark=(--dark); fi
  if [ "$w" != 720 ]; then name="$name-min"; fi
  ./target/ui-snapshot "$refdir/compose-$state-$theme-$lang.html" "$out/ref-$name.png" "$w" "$h" 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
  demo="$state"
  if [ "$w" != 720 ]; then demo="$demo+min"; fi
  # The reply's check answers t03; the other states start from a new message.
  if [ "$state" = check-reply ]; then args=(--select t03 --demo "compose-reply:$demo"); else args=(--demo "compose:$demo"); fi
  WAFT_COMPOSE_WIDTH=$w scripts/capture-compose.sh --theme "$theme" --lang "$lang" "${args[@]}" "$out/gpui-$name.png"
  echo "== $name"
  local bottom=$((h - 49))
  ./target/ui-compare "$out/ref-$name.png" "$out/gpui-$name.png" "$out/cmp-$name.png" \
    "all:0,0,$w,$h" "title:84,0,$((w - 84)),52" "toolbar:0,$bottom,$w,49"
}
# COMPOSE_LANGS="zh-Hant ja fr es" also compares each state in those languages (light, 720×640),
# the copy check.
for state in "${states[@]}"; do
  compare "$state" light zh-CN 720 640
  compare "$state" dark zh-CN 720 640
  compare "$state" light en 720 640
  compare "$state" light zh-CN 520 420
  for lang in ${COMPOSE_LANGS:-}; do
    compare "$state" light "$lang" 720 640
  done
done
