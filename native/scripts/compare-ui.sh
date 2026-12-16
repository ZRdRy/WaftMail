#!/bin/bash
# Compares the GPUI main window with the React one rendered by WebKit, for the synthetic
# fixture (ui-reference/main-window.tsx), in light and dark Chinese and light English, at 1x
# and 1280×820, with the same fixed regions every time so numbers can be compared between
# runs. Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints the share of differing
# pixels per region.
#
# Usage: scripts/compare-ui.sh <out-dir> [thread-id, default t01]
# Needs target/ui-snapshot and target/ui-compare (swiftc -O scripts/ui-*.swift -o target/ui-*)
# and a release build of the client.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-ui.sh <out-dir> [thread-id]}
select=${2:-t01}
mkdir -p "$out"
refdir=target/ui-reference-$select
if [ ! -f "$refdir/main-light-zh-CN.html" ]; then
  (cd .. && node native/scripts/export-ui-reference.mjs "native/$refdir" "$select" >/dev/null)
fi
regions="sidebar:0,40,220,780 list:220,0,368,820 toolbar:588,0,692,52 reader-head:588,52,692,160 reader-body:588,212,692,608"
for v in light-zh-CN dark-zh-CN light-en; do
  theme=${v%%-*}
  lang=${v#*-}
  dark=()
  if [ "$theme" = dark ]; then dark=(--dark); fi
  ./target/ui-snapshot "$refdir/main-$v.html" "$out/ref-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
  scripts/capture-native.sh --theme "$theme" --lang "$lang" --select "$select" --backdrop "$out/gpui-$v.png"
  echo "== $v"
  # shellcheck disable=SC2086
  ./target/ui-compare "$out/ref-$v.png" "$out/gpui-$v.png" "$out/cmp-$v.png" $regions
done
