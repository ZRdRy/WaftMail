#!/bin/bash
# Copied beside the isolated data. Honor exactly one restart of the expected new bundle.
set -euo pipefail
root=$(cd "$(dirname "$0")" && pwd)
bundle="$root/Apps With Space/Waft Native.app"
printf '%s\n' "$*" >> "$root/opened.log"
[[ $# == 1 && "$1" == "$bundle" ]] || exit 1
mkdir "$root/launched"
exec > "$root/opener.log" 2>&1
plist="$bundle/Contents/Info.plist"
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist")" = app.waft.native ]
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$plist")" = "$WAFT_TEST_OFFERED" ]
bin=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$plist")
[ "$bin" = waftmail-native ]
codesign --verify --deep --strict "$bundle"
python3 -I "$WAFT_SQLITE_CHECK" "$root" installed
env -i PATH="/usr/bin:/bin:/usr/sbin:/sbin" HOME="$root/home" CFFIXED_USER_HOME="$root/home" \
  TMPDIR="$root/tmp" LANG=en_US.UTF-8 "$1/Contents/MacOS/$bin" --data-dir "$root/data" \
  > "$root/new.log" 2>&1 </dev/null &
echo $! > "$root/new.pid"
