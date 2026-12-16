#!/bin/bash
# Compares the decision model's pieces and 待办事项 (app/triage*, app/todos*,
# app/settings/decision*) with the React window rendered by WebKit (ui-reference/triage-demos.ts),
# in light and dark, Chinese and English, demo by demo (default: all of them). Writes ref-*,
# gpui-* and cmp-* PNGs to <out-dir> and prints the share of differing pixels per region.
#
# Usage: scripts/compare-triage.sh <out-dir> [demo...]
# WAFT_BIN picks the client (default ./target/release/waftmail-native); WAFT_VARIANTS the looks
# (default "light-zh-CN dark-zh-CN light-en dark-en"); WAFT_TRIAGE_REFDIR a reference directory
# already exported; WAFT_TRIAGE_REUSE_REFS=1 keeps reference PNGs already in <out-dir> (render
# them first without the build lock, then capture the client under it). Needs target/ui-snapshot and target/ui-compare (see compare-ui.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-triage.sh <out-dir> [demo...]}
shift
mkdir -p "$out"
demos=("$@")
if [ ${#demos[@]} -eq 0 ]; then
  demos=(triage-chips triage-reply triage-category triage-dropdown triage-tag-menu triage-menu triage-compact
    triage-settings triage-settings-ready triage-settings-key triage-settings-working triage-settings-failure
    triage-settings-backfill triage-settings-custom triage-settings-refused
    todos todos-filled todos-done todos-editing todos-typing todos-open todo-settings todo-settings-noai)
fi
refdir=${WAFT_TRIAGE_REFDIR:-$out/reference}
if [ -z "${WAFT_TRIAGE_REFDIR:-}" ]; then
  (cd .. && node native/scripts/export-ui-reference.mjs "$(cd native && mkdir -p "$refdir" && cd "$refdir" && pwd)" t01 "${demos[@]}" >/dev/null)
fi
regions_of() {
  case "$1" in
    triage-settings*|todo-settings*) echo "dialog:230,115,820,590 page:427,115,623,590" ;;
    triage-dropdown) echo "list:220,0,368,820 menu:440,78,186,240" ;;
    triage-tag-menu) echo "reader-head:588,52,692,110 menu:1012,128,188,282" ;;
    triage-menu) echo "list:220,0,368,820 menu:420,198,372,430" ;;
    todos*) echo "todos:220,0,368,820 reader:588,0,692,820" ;;
    *) echo "list:220,0,368,820 reader-head:588,52,692,160" ;;
  esac
}
for demo in "${demos[@]}"; do
  for v in ${WAFT_VARIANTS:-light-zh-CN dark-zh-CN light-en dark-en}; do
    theme=${v%%-*}
    lang=${v#*-}
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    if [ -z "${WAFT_TRIAGE_REUSE_REFS:-}" ] || [ ! -s "$out/ref-$demo-$v.png" ]; then
      ./target/ui-snapshot "$refdir/demo-$demo-$v.html" "$out/ref-$demo-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
    fi
    scripts/capture-native.sh --theme "$theme" --lang "$lang" --select t01 --demo "$demo" --backdrop "$out/gpui-$demo-$v.png"
    echo "== $demo $v"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/ref-$demo-$v.png" "$out/gpui-$demo-$v.png" "$out/cmp-$demo-$v.png" $(regions_of "$demo")
  done
done
