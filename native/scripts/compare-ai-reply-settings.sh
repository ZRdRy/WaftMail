#!/bin/bash
# Compares AI 与安全 → AI 回复 (app/settings/ai_reply_page.rs) with React's AiReplySettings
# rendered by WebKit, over t01 in light and dark Chinese and light English: the page as it
# opens (`settings-aiReply`) and with the first quick reply open for editing
# (`settings-aiReply-edit`). Prints the share of differing pixels in the dialog and the page.
#
# Usage: scripts/locked.sh scripts/compare-ai-reply-settings.sh <out-dir> [demo...]
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-ai-reply-settings.sh <out-dir> [demo...]}
shift
demos=("$@")
if [ ${#demos[@]} -eq 0 ]; then demos=(settings-aiReply settings-aiReply-edit); fi
mkdir -p "$out"
refdir=target/ui-reference-ai-reply-settings
(cd .. && node native/scripts/export-ui-reference.mjs "native/$refdir" t01 "${demos[@]}" >/dev/null)
for d in "${demos[@]}"; do
  for v in light-zh-CN dark-zh-CN light-en; do
    theme=${v%%-*}
    lang=${v#*-}
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    ./target/ui-snapshot "$refdir/demo-$d-$v.html" "$out/ref-$d-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
    scripts/capture-native.sh --theme "$theme" --lang "$lang" --select t01 --backdrop --demo "$d" "$out/gpui-$d-$v.png"
    echo "== $d $v"
    ./target/ui-compare "$out/ref-$d-$v.png" "$out/gpui-$d-$v.png" "$out/cmp-$d-$v.png" dialog:230,115,820,590 page:426,163,624,542
  done
done
