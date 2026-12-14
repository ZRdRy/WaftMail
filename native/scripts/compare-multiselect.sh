#!/bin/bash
# Compares ticking, the batch bar, the row focus ring and the narrow window layouts
# (app/multiselect.rs, app/batch_bar.rs, app/layout.rs) with the React app rendered by WebKit
# from the synthetic fixture (ui-reference/main-window.tsx), in light and dark, Chinese and
# English. Writes ref-*, gpui-* and cmp-* PNGs (reference | native | differences) to <out-dir>
# and prints the share of differing pixels per region, as scripts/compare-ui.sh does.
#
# - widths: 1280, 963, 800, 740 and 640px wide, 820 high, with t01 open ("sel") and with nothing
#   open ("none"), each laid out as after a resize to that width (the "resized" demo: 740 or
#   less folds the sidebar, as setViewportWidth does; a window that opens that narrow doesn't);
# - multiselect: the second to fourth rows ⌘-clicked, at 1280 (the batch bar);
# - row-focus: the first row focused from the keyboard (its focus ring), at 1280. WebKit draws
#   the ring only in a key window after a key press, so the reference is captured on screen by
#   target/webkit-interact (a click on the row, then Escape, then the pointer moved off it to
#   the reader, so the row shows no hover actions), the native window by
#   capture-native.sh (whose window is the key window).
#
# Usage: scripts/compare-multiselect.sh <out-dir> [widths|multiselect|row-focus ...]
# (WAFT_WIDTHS="963 740" limits the widths.)
# Needs target/ui-snapshot, target/ui-compare, target/webkit-interact (swiftc -O
# scripts/<name>.swift -o target/<name>) and a release build. Holds scripts/locked.sh's lock
# while it captures the client, so no build replaces the binary meanwhile.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${WAFT_BUILD_LOCK_HELD:-}" != 1 ]; then
  exec scripts/locked.sh scripts/compare-multiselect.sh "$@"
fi
out=${1:?usage: scripts/compare-multiselect.sh <out-dir> [widths|multiselect|row-focus ...]}
shift
parts=("$@")
if [ ${#parts[@]} -eq 0 ]; then parts=(widths multiselect row-focus); fi
mkdir -p "$out"
ref=target/ui-reference-multiselect
(cd .. && node native/scripts/export-ui-reference.mjs "native/$ref/sel" t01 resized multiselect >/dev/null)
(cd .. && node native/scripts/export-ui-reference.mjs "native/$ref/none" "" resized >/dev/null)
variants=(light-zh-CN dark-zh-CN light-en dark-en)

compare() { # <name> <regions...>
  local name=$1
  shift
  local r g
  r=$(sips -g pixelWidth -g pixelHeight "$out/ref-$name.png" | awk '/pixel/ {printf "%s ", $2}')
  g=$(sips -g pixelWidth -g pixelHeight "$out/gpui-$name.png" | awk '/pixel/ {printf "%s ", $2}')
  echo "== $name"
  if [ "$r" != "$g" ]; then
    echo "   sizes differ: reference $r, native $g"
    return
  fi
  ./target/ui-compare "$out/ref-$name.png" "$out/gpui-$name.png" "$out/cmp-$name.png" "$@"
}

for part in "${parts[@]}"; do
  case "$part" in
    widths)
      for w in ${WAFT_WIDTHS:-1280 963 800 740 640}; do
        # The sidebar folds at 740 or less; one column below 964.
        side=220
        if [ "$w" -le 740 ]; then side=92; fi
        main=$((w - side))
        for open in sel none; do
          for v in "${variants[@]}"; do
            theme=${v%%-*}
            lang=${v#*-}
            dark=()
            if [ "$theme" = dark ]; then dark=(--dark); fi
            select=()
            if [ "$open" = sel ]; then select=(--select t01); fi
            name=$open-$w-$v
            ./target/ui-snapshot "$ref/$open/demo-resized-$v.html" "$out/ref-$name.png" "$w" 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
            scripts/capture-native.sh --theme "$theme" --lang "$lang" --size "${w}x820" ${select[@]+"${select[@]}"} --demo resized --backdrop "$out/gpui-$name.png"
            if [ "$w" -ge 964 ]; then
              compare "$name" "sidebar:0,40,220,780" "list:220,0,368,820" "toolbar:588,0,$((w - 588)),52" "reader:588,52,$((w - 588)),768"
            else
              compare "$name" "sidebar:0,40,$side,780" "top:$side,0,$main,52" "pane:$side,52,$main,768"
            fi
          done
        done
      done
      ;;
    multiselect)
      for v in "${variants[@]}"; do
        theme=${v%%-*}
        lang=${v#*-}
        dark=()
        if [ "$theme" = dark ]; then dark=(--dark); fi
        ./target/ui-snapshot "$ref/sel/demo-multiselect-$v.html" "$out/ref-multiselect-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
        scripts/capture-native.sh --theme "$theme" --lang "$lang" --select t01 --demo multiselect --backdrop "$out/gpui-multiselect-$v.png"
        compare "multiselect-$v" "list:220,0,368,820" "bar:228,76,352,48" "rows:220,130,368,420" "reader:588,0,692,820"
      done
      ;;
    row-focus)
      for v in "${variants[@]}"; do
        theme=${v%%-*}
        lang=${v#*-}
        dark=()
        if [ "$theme" = dark ]; then dark=(--dark); fi
        ./target/webkit-interact "$ref/sel/main-$v.html" 1280 820 ${dark[@]+"${dark[@]}"} --wait 0.5 --click 420,250 --wait 0.3 --key escape --move 900,700 --wait 0.6 --shot "$out/ref-row-focus-$v.png" >/dev/null 2>&1
        scripts/capture-native.sh --theme "$theme" --lang "$lang" --select t01 --demo row-focus --backdrop "$out/gpui-row-focus-$v.png"
        compare "row-focus-$v" "list:220,90,368,730" "row:224,170,360,92"
      done
      ;;
    *) echo "unknown part $part" >&2; exit 2 ;;
  esac
done
