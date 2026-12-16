#!/bin/bash
# Compares the card a window shows when it fails to draw (`AppErrorBoundary` in src/main.tsx;
# src/startup.rs `guard_render`, `--demo render-error`) with the React one rendered by WebKit
# (ui-reference/startup.tsx's `render-error` demo, whose list_accounts answer makes the app
# throw), in light and dark, Chinese and English. Writes ref-*, gpui-* and cmp-* PNGs to
# <out-dir> and prints the share of differing pixels in the card and the whole window.
#
# Usage: scripts/compare-render-error.sh <out-dir>
# WAFT_BIN picks the client (default ./target/release/waftmail-native). Needs target/ui-snapshot
# and target/ui-compare (see compare-ui.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-render-error.sh <out-dir>}
mkdir -p "$out"
refdir=target/ui-reference-startup
(cd .. && WAFT_REFERENCE_ENTRY=startup.tsx node native/scripts/export-ui-reference.mjs "native/$refdir" t01 render-error >/dev/null)
regions="card:400,300,480,220 all:0,0,1280,820"
for lang in zh-CN en; do
  for theme in light dark; do
    v=$theme-$lang
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    ./target/ui-snapshot "$refdir/demo-render-error-$v.html" "$out/ref-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
    scripts/capture-native.sh --theme "$theme" --lang "$lang" --demo render-error --backdrop "$out/gpui-$v.png"
    echo "== render-error $v"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/ref-$v.png" "$out/gpui-$v.png" "$out/cmp-$v.png" $regions
  done
done
