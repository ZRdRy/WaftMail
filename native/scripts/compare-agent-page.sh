#!/bin/bash
# Compares Settings › Agent 访问 (app/settings/agent.rs) with the React page rendered by WebKit
# (ui-reference/main-window.tsx), in light and dark, Chinese and English, in its three states:
#   off    - a fresh seeded data directory (`--demo settings-agent`),
#   ready  - access turned on through the page with the socket really listening
#            (`--demo settings-agent-on` on a seeded data directory; React `settings-agent-ready`),
#   halted - on, but nothing listening ("接入未启动"): the sample mailbox, which has no database
#            to serve (`--demo settings-agent-on` without --data-dir; React `settings-agent-on`).
# Each native capture gets a data directory of its own under $TMPDIR, removed afterwards.
# Writes ref-*, gpui-* and cmp-* PNGs to <out-dir> and prints the share of differing pixels of
# the dialog and of its page.
#
# Usage: scripts/compare-agent-page.sh <out-dir>
# WAFT_BIN picks the client (default ./target/release/waftmail-native). Needs target/ui-snapshot
# and target/ui-compare (see compare-ui.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-agent-page.sh <out-dir>}
mkdir -p "$out"
refdir=target/ui-reference-agent
(cd .. && node native/scripts/export-ui-reference.mjs "native/$refdir" t01 settings-agent settings-agent-on settings-agent-ready >/dev/null)
regions="dialog:230,115,820,590 page:427,115,623,590"
for state in off ready halted; do
  case $state in
    off) ref=settings-agent; demo=settings-agent; seeded=1 ;;
    ready) ref=settings-agent-ready; demo=settings-agent-on; seeded=1 ;;
    halted) ref=settings-agent-on; demo=settings-agent-on; seeded=0 ;;
  esac
  for v in light-zh-CN dark-zh-CN light-en dark-en; do
    theme=${v%%-*}
    lang=${v#*-}
    dark=()
    if [ "$theme" = dark ]; then dark=(--dark); fi
    ./target/ui-snapshot "$refdir/demo-$ref-$v.html" "$out/ref-$state-$v.png" 1280 820 1 ${dark[@]+"${dark[@]}"} >/dev/null 2>&1
    data=()
    dir=""
    if [ "$seeded" = 1 ]; then
      # Short: the socket path has to fit in 104 bytes.
      dir=$(mktemp -d "${TMPDIR:-/tmp}/wac.XXXXXX")
      data=(--data-dir "$dir" --seed)
    fi
    scripts/capture-native.sh ${data[@]+"${data[@]}"} --theme "$theme" --lang "$lang" --select t01 --demo "$demo" --backdrop "$out/gpui-$state-$v.png"
    # capture-native.sh ends the client with SIGTERM, which skips quitting: a socket file may
    # be left, as after a crash (the next start reclaims it). The directory goes either way.
    if [ -n "$dir" ]; then rm -rf "$dir"; fi
    echo "== $state $v"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/ref-$state-$v.png" "$out/gpui-$state-$v.png" "$out/cmp-$state-$v.png" $regions
  done
done
