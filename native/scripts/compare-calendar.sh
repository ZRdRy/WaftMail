#!/bin/bash
# Compares the calendar under the custom snooze time field (src/datetime_popover.m) with
# WebKit's own `datetime-local` calendar, in light and dark Chinese at 1280×820: the React
# dialog (ui-reference demo custom-snooze) with a click on its field, captured with WebKit's
# calendar window over the page, beside the client's `--demo custom-snooze-calendar` captured
# with its calendar window. Prints the share of differing pixels for the calendar, the calendar
# with its shadow, and the dialog round it.
#
# Usage: scripts/compare-calendar.sh <out-dir>
# Needs target/webkit-interact, target/native-windows and target/ui-compare
# (swiftc -O scripts/<name>.swift -o target/<name>) and a release build of the client; WAFT_BIN
# picks another client binary. macOS only.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?usage: scripts/compare-calendar.sh <out-dir>}
mkdir -p "$out"
ref=target/calendar-ref
if [ ! -f "$ref/demo-custom-snooze-light-zh-CN.html" ]; then
  (cd .. && node native/scripts/export-ui-reference.mjs "native/$ref" t01 custom-snooze >/dev/null)
fi
regions="picker:497,421,139,148 shadow:465,421,203,180 dialog:367,256,546,190"
for theme in light dark; do
  dark=()
  if [ "$theme" = dark ]; then dark=(--dark); fi
  # A click on the field opens WebKit's calendar; the first click after the page loads
  # sometimes only focuses the window, so it is tried again until the calendar is there.
  for _ in 1 2 3; do
    if ./target/webkit-interact "$ref/demo-custom-snooze-$theme-zh-CN.html" 1280 820 ${dark[@]+"${dark[@]}"} \
        --wait 1.2 --click 640,402 --wait 1.5 --region "$out/ref-$theme.png" | grep -q DateTimePicker; then
      break
    fi
  done
  "${WAFT_BIN:-./target/release/waftmail-native}" --lang zh-CN --theme "$theme" --backdrop --size 1280x820 --select t01 \
    --demo custom-snooze-calendar >/dev/null 2>&1 &
  pid=$!
  sleep "${WAFT_CAPTURE_WAIT:-5}"
  ./target/native-windows "$pid" "$out/gpui-$theme.png" >/dev/null
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  echo "== $theme"
  # shellcheck disable=SC2086
  ./target/ui-compare "$out/ref-$theme.png" "$out/gpui-$theme.png" "$out/cmp-$theme.png" $regions
done
