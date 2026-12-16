#!/bin/bash
# Compares the GPUI compose window's AI states with the React ones rendered by WebKit
# (ui-reference/compose-window.tsx's `ai`, compose/window/ai.rs `run_ai_demo`): the drawer
# without AI set up (AiQuickSetup), the drawer set up, 润色优化's preview, a reply AI wrote
# with AI 草稿, and that bar after 换一版. Each in light and dark Chinese and light English at
# 720×640. Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints the share of differing
# pixels per region: the whole window, the lower half (the drawer, or the bar over the body)
# and the toolbar.
#
# Usage: scripts/compare-compose-ai.sh <out-dir> [state…]
# Needs target/ui-snapshot and target/ui-compare and a release build of the client (WAFT_BIN
# picks another one). REFDIR picks where the reference pages are (exported when missing). Run
# it under scripts/locked.sh, as it launches the shared client binary.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-compose-ai.sh <out-dir> [state…]}
shift
mkdir -p "$out"
refdir=${REFDIR:-target/compose-reference}
if [ ! -f "$refdir/compose-ai-bar-versions-light-en.html" ]; then
  (cd .. && node native/scripts/export-compose-reference.mjs "native/$refdir" >/dev/null)
fi
states=("$@")
if [ ${#states[@]} -eq 0 ]; then
  states=(ai-setup ai-drawer ai-preview ai-bar ai-bar-versions)
fi
compare() { # state theme lang
  local state=$1 theme=$2 lang=$3 w=720 h=640
  local dark=() name="$state-$theme-$lang" args
  if [ "$theme" = dark ]; then dark=(--dark); fi
  ./target/ui-snapshot "$refdir/compose-$state-$theme-$lang.html" "$out/ref-$name.png" "$w" "$h" 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
  # The bar is on a reply to t03; the drawer's states start from the filled new message.
  case "$state" in
    ai-bar*) args=(--select t03 --demo "compose-reply:$state") ;;
    *) args=(--demo "compose:filled+$state") ;;
  esac
  scripts/capture-compose.sh --theme "$theme" --lang "$lang" "${args[@]}" "$out/gpui-$name.png"
  echo "== $name"
  ./target/ui-compare "$out/ref-$name.png" "$out/gpui-$name.png" "$out/cmp-$name.png" \
    "all:0,0,$w,$h" "lower:0,$((h - 49 - 300)),$w,300" "toolbar:0,$((h - 49)),$w,49"
}
for state in "${states[@]}"; do
  compare "$state" light zh-CN
  compare "$state" dark zh-CN
  compare "$state" light en
done
