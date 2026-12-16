#!/bin/bash
# Compares the list's states (app/list_view.rs) with the React list rendered by WebKit from the
# synthetic fixture (ui-reference/main-window.tsx), in light and dark, Chinese and English:
# the skeleton, the read error (centered and over the rows), an empty folder, and the filters
# on (未读, 有附件, both: nothing matches), and the reader waiting for the conversation opened
# (ReaderSkeleton, app/detail.rs). Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and
# prints the share of differing pixels per region, as scripts/compare-ui.sh does.
#
# Usage: scripts/compare-list-states.sh <out-dir> [demo...]
# Needs target/ui-snapshot and target/ui-compare (see compare-ui.sh) and a release build.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-list-states.sh <out-dir> [demo...]}
shift
demos=("$@")
if [ ${#demos[@]} -eq 0 ]; then
  demos=(list-loading list-error list-error-inline list-empty-archive list-filter-unread list-filter-attachment list-filter-both list-reader-loading)
fi
mkdir -p "$out"
refdir=target/ui-reference-list-states
(cd .. && node native/scripts/export-ui-reference.mjs "native/$refdir" t01 "${demos[@]}" >/dev/null)
regions="sidebar:0,40,220,780 list:220,0,368,820 list-head:220,0,368,90 list-body:220,90,368,730 reader:588,0,692,820"
for demo in "${demos[@]}"; do
  for v in light-zh-CN dark-zh-CN light-en dark-en; do
    theme=${v%%-*}
    lang=${v#*-}
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    ./target/ui-snapshot "$refdir/demo-$demo-$v.html" "$out/ref-$demo-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
    scripts/capture-native.sh --theme "$theme" --lang "$lang" --select t01 --demo "$demo" --backdrop "$out/gpui-$demo-$v.png"
    echo "== $demo $v"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/ref-$demo-$v.png" "$out/gpui-$demo-$v.png" "$out/cmp-$demo-$v.png" $regions
  done
done
