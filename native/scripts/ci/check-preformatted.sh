#!/usr/bin/env bash
# Only fixture 27's four 1x cases exceeded the existing 1% comparison line.
set -euo pipefail
cargo build --release --locked -p waftmail-reader-snapshot
for theme in light dark; do
  for width in 375 521; do
    out="$RESULTS/pre-$theme-$width"
    WAFT_COMPARE_OUT="$out" scripts/compare-2x.sh "$theme" fixture-27- --width "$width" --scale 1
  done
done
python3 - <<'PY'
import json, math, os
from pathlib import Path

failed = []
for theme in ("light", "dark"):
    for width in (375, 521):
        key = f"pre-{theme}-{width}"
        summary = Path(os.environ["RESULTS"]) / key / f"summary.{theme}.jsonl"
        row, = [json.loads(line) for line in summary.read_text().splitlines()]
        dimensions, pct = row["native"], row["differingPct"]
        print(key, "WebKit", row["baseline"], "GPUI", dimensions, "diff %", pct)
        if (row["slug"] != "fixture-27-plain-text-pre-en" or dimensions != row["baseline"]
                or dimensions[0] != width or dimensions[1] <= 0 or row["heightDelta"] != 0
                or not math.isfinite(pct) or not 0 <= pct < 1):
            failed.append(key)
if failed:
    raise SystemExit(f"Outstanding preformatted differences: {failed}")
PY
