#!/bin/bash
# Compares the reader's 问 AI panel (app/reader/translation_panel.rs) with React's
# (MailTextActions.tsx) rendered by WebKit, in light and dark Chinese and light English: the word
# at 870,420 in t01 selected, the selection menu opened there and 问 AI chosen, with AI not set
# up (AiQuickSetup), set up, answering 解释这段 (the sample mailbox's answer) and with the key
# refused (AiFailureNotice). Prints the share of differing pixels per region.
#
# Usage: scripts/locked.sh scripts/compare-ask-ai.sh <out-dir> [state...]
# States: setup ready answer failure (default all).
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-ask-ai.sh <out-dir> [state...]}
shift
states=("$@")
if [ ${#states[@]} -eq 0 ]; then states=(setup ready answer failure); fi
at=870,420
react() {
  case $1 in
    setup) echo "reader-ask-ai@$at" ;;
    ready) echo "reader-ask-ai@$at+ready" ;;
    answer) echo "reader-ask-ai@$at+ready+answer" ;;
    failure) echo "reader-ask-ai@$at+ready+failure" ;;
  esac
}
native() {
  case $1 in
    setup) echo "reader-ask-ai@$at" ;;
    ready) echo "reader-ask-ai-ready+reader-ask-ai@$at" ;;
    answer) echo "reader-ask-ai-ready+reader-ask-ai@$at+reader-ask-ai-answer" ;;
    failure) echo "reader-ask-ai-ready+reader-ask-ai@$at+reader-ask-ai-failure" ;;
  esac
}
mkdir -p "$out"
refdir=target/ui-reference-ask-ai
demos=()
for s in "${states[@]}"; do demos+=("$(react "$s")"); done
(cd .. && node native/scripts/export-ui-reference.mjs "native/$refdir" t01 "${demos[@]}" >/dev/null)
regions="reader-body:588,212,692,608 panel:${PANEL_REGION:-860,420,360,400}"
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
