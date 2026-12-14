#!/bin/bash
# Compares the reader toolbar's translate icon (app/reader/translation.rs, React's
# TranslateToggleIcon) with WebKit's at 1x and 2x, light and dark Chinese, over t01:
#
# - as the mail opens: compare-ui.sh (1x, on screen) and compare-ui-2x.sh (2x, off screen), whose
#   toolbar region holds the icon;
# - translated (`--demo reader-translate`, the glyphs swapped): React's demo in WebKit and the
#   app drawn off screen by compare-ui-2x.sh's snapshot build, at scale 1 and 2.
#
# Prints the share of differing pixels in the icon's region (the 15px icon with 5px around it)
# and the toolbar's. Usage: scripts/locked.sh scripts/compare-translate-icon.sh <out-dir>
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${WAFT_BUILD_LOCK_HELD:-}" != 1 ]; then
  exec scripts/locked.sh scripts/compare-translate-icon.sh "$@"
fi
out=${1:?usage: scripts/compare-translate-icon.sh <out-dir>}
mkdir -p "$out"
icon=1189,12,26,26
toolbar=588,0,692,52
scaled() {
  local s=$1 r=$2
  IFS=, read -r x y w h <<<"$r"
  awk -v s="$s" -v x="$x" -v y="$y" -v w="$w" -v h="$h" 'BEGIN { printf "%d,%d,%d,%d", x * s, y * s, w * s, h * s }'
}
echo "#### as opened, 1x (compare-ui.sh)"
scripts/compare-ui.sh "$out/opened-1x" t01 | grep -E "^==|toolbar"
echo "#### as opened, 2x (compare-ui-2x.sh, which also builds the snapshot binary)"
scripts/compare-ui-2x.sh "$out/opened-2x" t01 | grep -E "^==|toolbar"
for scale in 1 2; do
  for v in light-zh-CN dark-zh-CN; do
    echo "== opened-$v-${scale}x icon"
    ./target/ui-compare "$out/opened-${scale}x/ref-$v.png" "$out/opened-${scale}x/gpui-$v.png" "$out/opened-${scale}x/cmp-icon-$v.png" \
      "icon:$(scaled "$scale" "$icon")" | grep icon
  done
done
snapshot=target/hidpi/waftmail-native-snapshot
refdir=target/ui-reference-translate-icon
(cd .. && node native/scripts/export-ui-reference.mjs "native/$refdir" t01 reader-translate >/dev/null)
for scale in 1 2; do
  hidpi=()
  if [ "$scale" != 1 ]; then hidpi=(--hidpi); fi
  for v in light-zh-CN dark-zh-CN; do
    theme=${v%%-*}
    lang=${v#*-}
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    name=translated-$v-${scale}x
    ./target/ui-snapshot "$refdir/demo-reader-translate-$v.html" "$out/ref-$name.png" 1280 820 "$scale" ${dark[@]+"${dark[@]}"} ${hidpi[@]+"${hidpi[@]}"} >/dev/null 2>&1
    "$snapshot" --theme "$theme" --lang "$lang" --select t01 --backdrop --demo reader-translate --snapshot "$out/gpui-$name.png" --scale "$scale"
    echo "== $name"
    ./target/ui-compare "$out/ref-$name.png" "$out/gpui-$name.png" "$out/cmp-$name.png" \
      "icon:$(scaled "$scale" "$icon")" "toolbar:$(scaled "$scale" "$toolbar")"
  done
done
