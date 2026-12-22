#!/bin/bash
# Compares the reader's 更多 menu export actions and attachment sheets (app/reader/export*.rs,
# app/reader/attachments.rs) with the React window rendered by WebKit
# (ui-reference/reader-export-demos.ts): the menu with 打开退订页面, 查看导出正文, the image preview
# and the risk question, in light and dark, Chinese and English, demo by demo (default: all of
# them). Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints the share of differing
# pixels per region.
#
# Usage: scripts/compare-reader-export.sh <out-dir> [demo...]
# WAFT_BIN picks the client (default ./target/release/waftmail-native); WAFT_VARIANTS the looks
# (default "light-zh-CN dark-zh-CN light-en dark-en"); WAFT_EXPORT_REFDIR a reference directory
# already exported (t01 selected). Needs target/ui-snapshot and target/ui-compare (see
# compare-ui.sh). Launches the client: run it under scripts/locked.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-reader-export.sh <out-dir> [demo...]}
shift
mkdir -p "$out"
demos=("$@")
if [ ${#demos[@]} -eq 0 ]; then
  demos=(reader-export-menu reader-export-source reader-export-preview reader-export-risk)
fi
refdir=${WAFT_EXPORT_REFDIR:-$out/reference}
if [ -z "${WAFT_EXPORT_REFDIR:-}" ]; then
  abs=$(mkdir -p "$refdir" && cd "$refdir" && pwd)
  (cd .. && node native/scripts/export-ui-reference.mjs "$abs" t01 "${demos[@]}" >/dev/null)
fi
# The attachment cards are in every demo (behind a scrim in the modal ones). The React window has
# a 退订 chip beside the sender; here 退订 is in the menu, so reader-head and menu differ by it.
regions_of() {
  case "$1" in
    reader-export-menu) echo "menu:1036,50,230,462 attachments:612,216,488,90 reader-head:588,52,692,160" ;;
    reader-export-source) echo "sheet:270,74,740,672 header:270,74,740,49" ;;
    reader-export-preview) echo "sheet:410,201,460,418" ;;
    reader-export-risk) echo "confirm:430,278,420,264 attachments:612,216,488,90" ;;
  esac
}
for demo in "${demos[@]}"; do
  for v in ${WAFT_VARIANTS:-light-zh-CN dark-zh-CN light-en dark-en}; do
    theme=${v%%-*}
    lang=${v#*-}
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    ./target/ui-snapshot "$refdir/demo-$demo-$v.html" "$out/ref-$demo-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
    scripts/capture-native.sh --theme "$theme" --lang "$lang" --select t01 --demo "$demo" --backdrop "$out/gpui-$demo-$v.png"
    echo "== $demo $v"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/ref-$demo-$v.png" "$out/gpui-$demo-$v.png" "$out/cmp-$demo-$v.png" $(regions_of "$demo")
  done
done
