#!/usr/bin/env bash
# compare.sh at a Retina scale factor (2 by default) on any display: renders every exported
# reader frame with WebKit at that device scale factor (webkit-snapshot --hidpi: devicePixelRatio
# S, device-pixel snapping and text as on a Retina screen) and with the native reader drawn off
# screen at scale factor S (waftmail-reader-snapshot --scale S, src/headless.rs), then diffs them
# as compare.sh does. Sizes and heightDelta are in device pixels.
#
# Usage: scripts/compare-2x.sh <theme> [filter] [--scale S] [--width W]
# Pass --width for narrow mail. It enables WebKit fitting at the final column width.
# WAFT_COMPARE_OUT=dir writes there instead of target/compare-2x.
# --scale 1 gives compare.sh's numbers (the off-screen drawing adds no difference of its own).
# Uses waftmail-reader-snapshot and image-diff as built, from target/release, or from
# $WAFT_ARTIFACTS when set (the test lane's own build: it opens no window, so it may run there
# with WAFT_LANE=test); WAFT_READER_BIN=<path> picks another reader-snapshot. The run holds a
# scripts/locked.sh lane.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "${WAFT_BUILD_LOCK_HELD:-}" != 1 ]]; then
  exec scripts/locked.sh scripts/compare-2x.sh "$@"
fi
theme=light; filter=""; scale=2; positional=0; width=716; fit=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --scale) scale=$2; shift 2 ;;
    --width) width=$2; fit="--fit"; shift 2 ;;
    *) if [[ $positional == 0 ]]; then theme=$1; else filter=$1; fi; positional=$((positional + 1)); shift ;;
  esac
done
frames=target/frames; out="${WAFT_COMPARE_OUT:-target/compare-2x}"
bins=${WAFT_ARTIFACTS:-target/release}
reader=${WAFT_READER_BIN:-$bins/waftmail-reader-snapshot}
mkdir -p "$out"
[[ -x target/webkit-snapshot && target/webkit-snapshot -nt scripts/webkit-snapshot.swift ]] \
  || swiftc -O scripts/webkit-snapshot.swift -o target/webkit-snapshot
dark=""; [[ "$theme" != light ]] && dark="--dark"
# compare.sh's 30000px cap, lowered to what fits a Metal texture (32768 device pixels); a frame
# cut there is compared over the native height (image-diff compares the common part) and shows
# a negative heightDelta.
max_height=$(awk -v s="$scale" 'BEGIN { m = int(32000 / s); print (m < 30000 ? m : 30000) }')
args=(--width "$width" --theme "$theme" --frame-only --max-height "$max_height" --scale "$scale"); [[ -n "$filter" ]] && args+=(--only "$filter")
"$reader" "$frames" "$out" "${args[@]}" >/dev/null
summary="$out/summary.$theme.jsonl"; : > "$summary"
for frame in "$frames"/*."$theme".html; do
  slug="$(basename "$frame" ".$theme.html")"
  [[ -n "$filter" && "$slug" != *"$filter"* ]] && continue
  base="$out/$slug.$theme.webkit.png"; native="$out/$slug.$theme.native.png"
  ./target/webkit-snapshot "$frame" "$base" "$width" "$scale" $dark --hidpi $fit >/dev/null
  [[ -f "$native" ]] || { echo "{\"slug\":\"$slug\",\"error\":\"no native image\"}" >> "$summary"; continue; }
  result="$("$bins/image-diff" "$base" "$native" "$out/$slug.$theme")"
  echo "{\"slug\":\"$slug\",${result#\{}" >> "$summary"
done
python3 - "$summary" "$out/native-unresolved-fonts.json" <<'PY'
import json,sys
rows=[json.loads(l) for l in open(sys.argv[1])]
rows.sort(key=lambda r:-r.get('differingPct',100))
for r in rows:
    print(f"{r['slug'][:44]:44} h{r.get('heightDelta','?'):>6} diff {r.get('differingPct','-'):>7}% mean {r.get('meanAbsDiff','-')}")
print(f"total {sum(r.get('differingPct', 0) for r in rows):.2f} over {len(rows)} samples, {sum(1 for r in rows if r.get('differingPct', 100) >= 1)} at 1% or more")
try:
    unresolved = json.load(open(sys.argv[2]))
except FileNotFoundError:
    unresolved = []
if unresolved:
    print("WARNING: the native renderer drew no text for these font faces:", ", ".join(unresolved))
PY
