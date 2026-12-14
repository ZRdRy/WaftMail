#!/bin/bash
# Compares the reader's AI 智能回复 popover (app/ai_reply.rs) with React's AiReplyPopover rendered
# by WebKit, in light and dark Chinese and light English, opened with I on t01: with AI not set
# up (AiQuickSetup in the popover) and set up (the tones, quick replies and the points field).
# Prints the share of differing pixels per region.
#
# Usage: scripts/locked.sh scripts/compare-ai-reply.sh <out-dir> [state...]
# States: setup ready (default both).
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-ai-reply.sh <out-dir> [state...]}
shift
states=("$@")
if [ ${#states[@]} -eq 0 ]; then states=(setup ready); fi
react() {
  case $1 in
    setup) echo "reader-ai-reply" ;;
    ready) echo "reader-ai-reply+ready" ;;
  esac
}
native() {
  case $1 in
    setup) echo "reader-ai-reply" ;;
    ready) echo "reader-ask-ai-ready+reader-ai-reply" ;;
  esac
}
mkdir -p "$out"
refdir=target/ui-reference-ai-reply
demos=()
for s in "${states[@]}"; do demos+=("$(react "$s")"); done
(cd .. && node native/scripts/export-ui-reference.mjs "native/$refdir" t01 "${demos[@]}" >/dev/null)
regions="reader-body:588,212,692,608 popover:${POPOVER_REGION:-950,40,330,500}"
for s in "${states[@]}"; do
  for v in light-zh-CN dark-zh-CN light-en; do
    theme=${v%%-*}
    lang=${v#*-}
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    ./target/ui-snapshot "$refdir/demo-$(react "$s")-$v.html" "$out/ref-$s-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
    WAFT_CAPTURE_WAIT=${WAFT_CAPTURE_WAIT:-8} scripts/capture-native.sh --theme "$theme" --lang "$lang" --select t01 --demo "$(native "$s")" --backdrop "$out/gpui-$s-$v.png"
    echo "== $s $v"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/ref-$s-$v.png" "$out/gpui-$s-$v.png" "$out/cmp-$s-$v.png" $regions
  done
done
