#!/usr/bin/env bash
# The whole native reader pipeline against the app's, for the fixture mails. Usage:
#   scripts/compare-mail.sh <theme> [filter]        (theme: light, dark or paper)
#
# - webkit:  target/frames/fixture-*.<theme>.html (export-frames.mjs: the app's sanitizer and,
#            for dark, its dark layers 1 and 2, run in WebKit) drawn by WebKit.
# - native:  fixtures/mail/*.html through the native sanitizer and reader document, drawn
#            natively (waftmail-reader-snapshot --raw-mail). In the dark it gives mails their
#            colours by rules of its own (crates/mail-html/src/dark.rs), so many differ there.
# - baked:   the exported WebKit frame drawn natively, as scripts/compare.sh does.
#
# Prints per fixture the native-vs-WebKit difference, and the native pipeline against the
# baked frame drawn by the same renderer: that column is the pipeline's own difference (the
# port of the sanitizer, and the colours in the dark), without the layout engine's. Run
# `node scripts/export-frames.mjs` first. Leaves scripts/compare.sh and its outputs alone.
set -euo pipefail
cd "$(dirname "$0")/.."
theme="${1:-dark}"; filter="${2:-}"
frames=target/frames; out=target/compare-mail
mkdir -p "$out/baked"
[[ -x target/webkit-snapshot && target/webkit-snapshot -nt scripts/webkit-snapshot.swift ]] \
  || swiftc -O scripts/webkit-snapshot.swift -o target/webkit-snapshot
dark=""; [[ "$theme" != light ]] && dark="--dark"
args=(--width 716 --theme "$theme" --frame-only --max-height 30000 --only "fixture-${filter}")
./target/release/waftmail-reader-snapshot fixtures/mail "$out" --raw-mail "${args[@]}" >/dev/null
./target/release/waftmail-reader-snapshot "$frames" "$out/baked" "${args[@]}" >/dev/null
summary="$out/summary.$theme.jsonl"; : > "$summary"
for frame in "$frames"/fixture-*."$theme".html; do
  slug="$(basename "$frame" ".$theme.html")"
  [[ -n "$filter" && "$slug" != *"$filter"* ]] && continue
  base="$out/$slug.$theme.webkit.png"; native="$out/$slug.$theme.native.png"; baked="$out/baked/$slug.$theme.native.png"
  ./target/webkit-snapshot "$frame" "$base" 716 1 $dark >/dev/null
  [[ -f "$native" && -f "$baked" ]] || { echo "{\"slug\":\"$slug\",\"error\":\"no native image\"}" >> "$summary"; continue; }
  webkit="$(./target/release/image-diff "$base" "$native" "$out/$slug.$theme")"
  pipeline="$(./target/release/image-diff "$baked" "$native" "$out/$slug.$theme.pipeline")"
  same=false; cmp -s "$baked" "$native" && same=true
  echo "{\"slug\":\"$slug\",\"webkit\":$webkit,\"pipeline\":$pipeline,\"pixelIdentical\":$same}" >> "$summary"
done
python3 - "$summary" <<'PY'
import json,sys
rows=[json.loads(l) for l in open(sys.argv[1])]
rows.sort(key=lambda r:r['slug'])
print(f"{'fixture':44} {'native pipeline vs WebKit':<34} native pipeline vs baked frame (native)")
total=[0.0,0.0]
for r in rows:
    if 'error' in r:
        print(f"{r['slug'][:44]:44} {r['error']}"); continue
    w,p=r['webkit'],r['pipeline']
    total[0]+=w.get('differingPct',0); total[1]+=p.get('differingPct',0)
    print(f"{r['slug'][:44]:44} h{w.get('heightDelta','?'):>5} {w.get('differingPct','-'):>7}% mean {w.get('meanAbsDiff','-'):<6}"
          f"   h{p.get('heightDelta','?'):>5} {p.get('differingPct','-'):>7}% mean {p.get('meanAbsDiff','-'):<6}"
          f" {'identical' if r['pixelIdentical'] else ''}")
same=sum(1 for r in rows if r.get('pixelIdentical'))
print(f"total differingPct over {len(rows)} fixtures: vs WebKit {total[0]:.2f}, vs baked frame {total[1]:.2f}"
      f" ({same} PNGs byte-identical to the baked frame's)")
PY
