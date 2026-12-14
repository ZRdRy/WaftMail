#!/bin/bash
# Compares Settings › 账号's WebDAV 同步 card (app/settings/webdav*) with the React card rendered
# by WebKit (ui-reference/webdav-demos.ts), in light and dark, Chinese and English, in each of
# its states (`settings-webdav…`, see app/settings/webdav/demo.rs; default: all of them).
# Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints the share of differing pixels of
# the dialog and of its page.
#
# Usage: scripts/compare-webdav.sh <out-dir> [state...]   (state: "", form, cred-backup, …)
# WAFT_BIN picks the client (default ./target/release/waftmail-native); WAFT_VARIANTS the
# looks (default "light-zh-CN dark-zh-CN light-en dark-en"). Needs target/ui-snapshot and
# target/ui-compare (see compare-ui.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-webdav.sh <out-dir> [state...]}
shift
mkdir -p "$out"
states=("$@")
if [ ${#states[@]} -eq 0 ]; then
  states=(base opened form services busy error certificate waiting denied preview preview-chosen preview-empty connected syncing
    issue conflict disconnect cred-select cred-key cred-backup cred-update cred-on cred-unlock cred-preview cred-result
    cred-disable cred-pending)
fi
demo_of() { if [ "$1" = base ]; then echo settings-webdav; else echo "settings-webdav-$1"; fi; }
refdir=${WAFT_WEBDAV_REFDIR:-$out/reference}
demos=()
for state in "${states[@]}"; do demos+=("$(demo_of "$state")"); done
(cd .. && node native/scripts/export-ui-reference.mjs "$(cd native && cd "$(dirname "$refdir")" && pwd)/$(basename "$refdir")" t01 "${demos[@]}" >/dev/null)
regions="dialog:230,115,820,590 page:427,115,623,590"
for state in "${states[@]}"; do
  demo=$(demo_of "$state")
  for v in ${WAFT_VARIANTS:-light-zh-CN dark-zh-CN light-en dark-en}; do
    theme=${v%%-*}
    lang=${v#*-}
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    ./target/ui-snapshot "$refdir/demo-$demo-$v.html" "$out/ref-$state-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
    scripts/capture-native.sh --theme "$theme" --lang "$lang" --select t01 --demo "$demo" --backdrop "$out/gpui-$state-$v.png"
    echo "== $state $v"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/ref-$state-$v.png" "$out/gpui-$state-$v.png" "$out/cmp-$state-$v.png" $regions
  done
done
