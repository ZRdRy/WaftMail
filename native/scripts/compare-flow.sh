#!/bin/bash
# Compares 逐封处理 (app/flow.rs) with the React reference, demo by demo: each
# <out>/ref-<demo>-<theme>-<lang>.png already there (WebKit captures of the ui-reference demos
# flow, flow-mid, flow-long, flow-done, flow-snooze, flow-loading, flow-error) is matched by a
# capture of the client's `--demo <demo>` on the seeded sample mailbox, and the share of
# differing pixels is printed.
#
# Usage: scripts/compare-flow.sh <out-dir> [demo-filter]
# Make the references with scripts/compare-flow.sh --refs <out-dir> first (node and
# target/ui-snapshot). WAFT_BIN picks the client binary. Opens windows: run it in the build lane
# (scripts/locked.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${1:-}" = --refs ]; then
  out=${2:?usage: scripts/compare-flow.sh --refs <out-dir>}
  mkdir -p "$out/html"
  (cd .. && node native/scripts/export-ui-reference.mjs "native/$out/html" t01 \
    flow flow-mid flow-long flow-done flow-snooze flow-loading flow-error >/dev/null)
  for html in "$out"/html/demo-flow*.html; do
    name=$(basename "$html" .html)
    name=${name#demo-}
    dark=()
    case "$name" in *-dark-*) dark=(--dark) ;; esac
    ./target/ui-snapshot "$html" "$out/ref-$name.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null
  done
  exit 0
fi
out=${1:?usage: scripts/compare-flow.sh <out-dir> [demo-filter]}
filter=${2:-}
for ref in "$out"/ref-flow*.png; do
  name=$(basename "$ref" .png)
  name=${name#ref-}
  [ -z "$filter" ] || case "$name" in *"$filter"*) ;; *) continue ;; esac
  demo=$(echo "$name" | sed -E 's/-(light|dark)-.*//')
  rest=${name#"$demo"-}
  theme=${rest%%-*}
  lang=${rest#*-}
  WAFT_CAPTURE_WAIT=${WAFT_CAPTURE_WAIT:-6} scripts/capture-native.sh --backdrop --seed --select t01 --demo "$demo" \
    --theme "$theme" --lang "$lang" --size 1280x820 "$out/gpui-$name.png" >/dev/null 2>&1
  echo "$name $(./target/ui-compare "$ref" "$out/gpui-$name.png" "$out/diff-$name.png" 2>&1 | tail -1)"
done
