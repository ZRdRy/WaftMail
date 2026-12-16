#!/bin/bash
# Compares the in-app update's sidebar card, its notes dialog and Settings › 关于's 检查更新
# (app/updater/view.rs, `--demo update-…`) with the React ones rendered by WebKit
# (ui-reference/update-demos.ts, the same update in ui-reference/update-demos.json), in light
# and dark, in the languages of WAFT_REFERENCE_LANGS (default zh-CN and en; the six:
# zh-CN,zh-Hant,en,ja,fr,es). Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints the
# share of differing pixels per region.
#
# Usage: scripts/compare-update.sh <out-dir> [demo...]
# WAFT_BIN picks the client (default ./target/release/waftmail-native). Needs target/ui-snapshot
# and target/ui-compare (see compare-ui.sh). Nothing checks or downloads anything.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-update.sh <out-dir> [demo...]}
shift
demos=("$@")
if [ ${#demos[@]} -eq 0 ]; then
  demos=(update-ready update-downloading update-failed update-installing update-collapsed update-later
    update-notes update-notes-plain update-notes-link update-notes-failed update-about update-about-checking)
fi
langs=${WAFT_REFERENCE_LANGS:-zh-CN,en}
mkdir -p "$out"
refdir=target/ui-reference-update
(cd .. && WAFT_REFERENCE_LANGS="$langs" node native/scripts/export-ui-reference.mjs "native/$refdir" t01 "${demos[@]}" >/dev/null)
for demo in "${demos[@]}"; do
  case $demo in
    # The card above the sidebar's footer, and the footer.
    update-collapsed | update-later) regions="card:0,700,220,120" ;;
    # The notes' panel. Around it the backdrop blurs the window (`backdrop-blur-xs`), which
    # WebKit's snapshot leaves sharp: that part is counted in `all` only.
    update-notes | update-notes-failed) regions="panel:360,199,560,422" ;;
    update-notes-plain) regions="panel:360,314,560,192" ;;
    update-notes-link) regions="panel:360,328,560,162" ;;
    update-about*) regions="dialog:230,115,820,590 page:427,115,623,590" ;;
    *) regions="card:0,560,220,260" ;;
  esac
  for lang in ${langs//,/ }; do
    for theme in light dark; do
      v=$theme-$lang
      dark=()
      if [ "$theme" = dark ]; then dark=(--dark); fi
      ./target/ui-snapshot "$refdir/demo-$demo-$v.html" "$out/ref-$demo-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
      scripts/capture-native.sh --theme "$theme" --lang "$lang" --select t01 --demo "$demo" --backdrop "$out/gpui-$demo-$v.png"
      echo "== $demo $v"
      # shellcheck disable=SC2086
      ./target/ui-compare "$out/ref-$demo-$v.png" "$out/gpui-$demo-$v.png" "$out/cmp-$demo-$v.png" $regions
    done
  done
done
