#!/usr/bin/env bash
# Renders every exported reader frame with the current WebKit reader frame (baseline) and
# with the native renderer, then diffs them. Usage: scripts/compare.sh <theme> [filter]
# WAFT_COMPARE_OUT=dir writes there instead of target/compare (for runs side by side).
set -euo pipefail
cd "$(dirname "$0")/.."
theme="${1:-light}"; filter="${2:-}"
frames=target/frames; out="${WAFT_COMPARE_OUT:-target/compare}"
mkdir -p "$out"
[[ -x target/webkit-snapshot && target/webkit-snapshot -nt scripts/webkit-snapshot.swift ]] \
  || swiftc -O scripts/webkit-snapshot.swift -o target/webkit-snapshot
dark=""; [[ "$theme" != light ]] && dark="--dark"
args=(--width 716 --theme "$theme" --frame-only --max-height 30000); [[ -n "$filter" ]] && args+=(--only "$filter")
./target/release/waftmail-reader-snapshot "$frames" "$out" "${args[@]}" >/dev/null
summary="$out/summary.$theme.jsonl"; : > "$summary"
for frame in "$frames"/*."$theme".html; do
  slug="$(basename "$frame" ".$theme.html")"
  [[ -n "$filter" && "$slug" != *"$filter"* ]] && continue
  base="$out/$slug.$theme.webkit.png"; native="$out/$slug.$theme.native.png"
  ./target/webkit-snapshot "$frame" "$base" 716 1 $dark >/dev/null
  [[ -f "$native" ]] || { echo "{\"slug\":\"$slug\",\"error\":\"no native image\"}" >> "$summary"; continue; }
  result="$(./target/release/image-diff "$base" "$native" "$out/$slug.$theme")"
  echo "{\"slug\":\"$slug\",${result#\{}" >> "$summary"
done
python3 - "$summary" "$out/native-unresolved-fonts.json" <<'PY'
import json,sys
rows=[json.loads(l) for l in open(sys.argv[1])]
rows.sort(key=lambda r:-r.get('differingPct',100))
for r in rows:
    print(f"{r['slug'][:44]:44} h{r.get('heightDelta','?'):>6} diff {r.get('differingPct','-'):>7}% mean {r.get('meanAbsDiff','-')}")
try:
    unresolved = json.load(open(sys.argv[2]))
except FileNotFoundError:
    unresolved = []
if unresolved:
    print("WARNING: the native renderer drew no text for these font faces:", ", ".join(unresolved))
PY
