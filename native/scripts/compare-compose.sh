#!/bin/bash
# Compares the GPUI compose window with the React one rendered by WebKit, for the synthetic
# fixture (ui-reference/compose-window.tsx): a new message and a reply to t03, in light and dark,
# Chinese and English, plus the expanded quote, Cc/Bcc shown and a forward in light Chinese, at
# 1x and 720×640. Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints the share of
# differing pixels per region. The traffic lights (drawn by macOS on the native window only)
# are outside the "title" region but inside "all".
#
# Usage: scripts/compare-compose.sh <out-dir>
# Needs target/ui-snapshot and target/ui-compare and a release build of the client.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-compose.sh <out-dir>}
mkdir -p "$out"
refdir=target/compose-reference
if [ ! -f "$refdir/compose-forward-light-zh-CN.html" ]; then
  (cd .. && node native/scripts/export-compose-reference.mjs "native/$refdir" >/dev/null)
fi
compare() { # name theme lang regions... (after the client arguments in $args)
  local name=$1 theme=$2 lang=$3
  shift 3
  local dark=()
  if [ "$theme" = dark ]; then dark=(--dark); fi
  ./target/ui-snapshot "$refdir/compose-$name-$theme-$lang.html" "$out/ref-$name-$theme-$lang.png" 720 640 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
  scripts/capture-compose.sh --theme "$theme" --lang "$lang" "${args[@]}" "$out/gpui-$name-$theme-$lang.png"
  echo "== $name $theme $lang"
  ./target/ui-compare "$out/ref-$name-$theme-$lang.png" "$out/gpui-$name-$theme-$lang.png" "$out/cmp-$name-$theme-$lang.png" "$@"
}
# Without the reply notice: address rows from 52, body from 168. With it (replies): 76 and 192.
plain="title:84,0,636,52 address:0,52,720,116 body:0,168,720,423 toolbar:0,591,720,49"
noticed="title:84,0,636,52 notice:0,52,720,24 address:0,76,720,116 body:0,192,720,399 toolbar:0,591,720,49"
for v in light-zh-CN dark-zh-CN light-en dark-en; do
  theme=${v%%-*}
  lang=${v#*-}
  args=(--demo compose)
  # shellcheck disable=SC2086
  compare new "$theme" "$lang" $plain
  args=(--select t03 --demo compose-reply)
  # shellcheck disable=SC2086
  compare reply "$theme" "$lang" $noticed
done
args=(--select t03 --demo compose-reply:quote)
# shellcheck disable=SC2086
compare reply-quote light zh-CN $noticed
args=(--demo compose:cc)
# shellcheck disable=SC2086
compare new-cc light zh-CN title:84,0,636,52 address:0,52,720,188 body:0,240,720,351 toolbar:0,591,720,49
args=(--select t03 --demo compose-forward)
# shellcheck disable=SC2086
compare forward light zh-CN $plain
