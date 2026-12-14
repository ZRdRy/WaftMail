#!/bin/bash
# Compares the reader's mail security (app/security*) with the React window rendered by WebKit
# (ui-reference/security-demos.ts): the card in each tone, its details, the Junk confirmation,
# the AI consent question and the list's shields, in light and dark, Chinese and English, demo
# by demo (default: all of them). Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints
# the share of differing pixels per region.
#
# Usage: scripts/compare-security.sh <out-dir> [demo...]
# WAFT_BIN picks the client (default ./target/release/waftmail-native); WAFT_VARIANTS the looks
# (default "light-zh-CN dark-zh-CN light-en dark-en"); WAFT_SECURITY_REFDIR a reference
# directory already exported (with t09 selected; security-list with t01). Needs
# target/ui-snapshot and target/ui-compare (see compare-ui.sh). Launches the client: run it
# under scripts/locked.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-security.sh <out-dir> [demo...]}
shift
mkdir -p "$out"
demos=("$@")
if [ ${#demos[@]} -eq 0 ]; then
  demos=(security-safe security-caution security-danger security-checking security-hints security-pass security-fail
    security-danger-modal security-caution-modal security-hints-modal security-danger-spam security-danger-consent security-list)
fi
refdir=${WAFT_SECURITY_REFDIR:-$out/reference}
# The list demo keeps t01 open (its shields are on other rows); the others open t09.
select_of() { case "$1" in security-list) echo t01 ;; *) echo t09 ;; esac; }
if [ -z "${WAFT_SECURITY_REFDIR:-}" ]; then
  abs=$(mkdir -p "$refdir" && cd "$refdir" && pwd)
  card=() list=()
  for d in "${demos[@]}"; do
    if [ "$(select_of "$d")" = t01 ]; then list+=("$d"); else card+=("$d"); fi
  done
  if [ ${#card[@]} -gt 0 ]; then (cd .. && node native/scripts/export-ui-reference.mjs "$abs" t09 "${card[@]}" >/dev/null); fi
  if [ ${#list[@]} -gt 0 ]; then (cd .. && node native/scripts/export-ui-reference.mjs "$abs/t01" t01 "${list[@]}" >/dev/null); fi
fi
regions_of() {
  case "$1" in
    *-modal) echo "dialog:400,88,480,644" ;;
    *-spam|*-consent) echo "confirm:390,250,500,330 card:600,160,660,70" ;;
    security-list) echo "list:220,0,368,820" ;;
    *) echo "card:600,160,660,70 reader-head:588,52,692,160" ;;
  esac
}
for demo in "${demos[@]}"; do
  select=$(select_of "$demo")
  ref=$refdir
  if [ "$select" = t01 ] && [ -z "${WAFT_SECURITY_REFDIR:-}" ]; then ref=$refdir/t01; fi
  for v in ${WAFT_VARIANTS:-light-zh-CN dark-zh-CN light-en dark-en}; do
    theme=${v%%-*}
    lang=${v#*-}
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    ./target/ui-snapshot "$ref/demo-$demo-$v.html" "$out/ref-$demo-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
    scripts/capture-native.sh --theme "$theme" --lang "$lang" --select "$select" --demo "$demo" --backdrop "$out/gpui-$demo-$v.png"
    echo "== $demo $v"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/ref-$demo-$v.png" "$out/gpui-$demo-$v.png" "$out/cmp-$demo-$v.png" $(regions_of "$demo")
  done
done
