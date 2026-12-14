#!/usr/bin/env bash
# Checks a native client DMG made by scripts/package/package.sh, as the desktop's
# .github/scripts/verify-macos-installer.sh checks the desktop's:
#
#   scripts/package/smoke-macos.sh DMG ARCH [--branded] [--ci-install OUT]
#
# Always (any Mac, nothing installed or started): the disk image holds one app and the
# Applications link, the app is ARCH (arm64 or x86_64) with the system icon and the ICNS
# fallback, its binary has no test features or e2e drivers, and its Agent command line answers.
# --branded: the Finder layout and the desktop's artwork are there (a DMG made with
# TAURI_BUNDLER_DMG_IGNORE_CI=true, as the release makes it).
# --ci-install OUT (GitHub-hosted runners only, test flavour only): the app is installed by
# copying it out of the image into a folder of the runner's temporary directory (never
# /Applications), started on a new data directory until its window shows, started again with no
# arguments, when an installed copy opens <Application Support>/app.waft.native, then removed
# with its data. Screenshots go to OUT.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
native=$(cd "$here/../.." && pwd)
repo=$(cd "$native/.." && pwd)

fail() { echo "::error::$*" >&2; exit 1; }
dmg=${1:-}
arch=${2:-}
[[ -f "$dmg" && "$arch" =~ ^(arm64|x86_64)$ ]] || fail "usage: $0 DMG arm64|x86_64 [--branded] [--ci-install OUT]"
shift 2
branded=0 install_out=""
while [ $# -gt 0 ]; do
  case "$1" in
    --branded) branded=1; shift ;;
    --ci-install) install_out=${2:?}; shift 2 ;;
    *) fail "unknown option $1" ;;
  esac
done
if [ -n "$install_out" ] && [[ "${GITHUB_ACTIONS:-}" != true || "${RUNNER_ENVIRONMENT:-}" != github-hosted || ! -d "${RUNNER_TEMP:-}" || "$(uname -m)" != "$arch" ]]; then
  fail "--ci-install runs on a GitHub-hosted runner of the package's architecture only"
fi

mount_dir=$(hdiutil attach "$dmg" -readonly -nobrowse -noautoopen -plist | python3 -c '
import plistlib, sys
mounts = [e["mount-point"] for e in plistlib.loads(sys.stdin.buffer.read())["system-entities"] if "mount-point" in e]
if len(mounts) != 1:
    sys.exit("Expected one mounted installer volume.")
print(mounts[0])
')
cleanup() { hdiutil detach "$mount_dir" > /dev/null || true; }
trap cleanup EXIT

shopt -s nullglob
apps=("$mount_dir"/*.app)
[ "${#apps[@]}" = 1 ] || fail "the disk image must hold one app"
app=${apps[0]}
product=$(basename "$app" .app)
plist="$app/Contents/Info.plist"
bin=$(/usr/libexec/PlistBuddy -c 'Print CFBundleExecutable' "$plist")
identifier=$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$plist")
exe="$app/Contents/MacOS/$bin"
[[ -x "$exe" && -L "$mount_dir/Applications" && "$(readlink "$mount_dir/Applications")" == /Applications ]] ||
  fail "the disk image must hold $product.app and the Applications link"
[ "$(lipo -archs "$exe")" = "$arch" ] || fail "$product.app must hold the $arch binary"
# The bundle claims no older macOS than the binary (and its Metal shaders) need: 12.0, see package.sh.
min=$(/usr/libexec/PlistBuddy -c 'Print LSMinimumSystemVersion' "$plist")
minos=$(vtool -show-build "$exe" | awk '$1 == "minos" { print $2 }')
[ "$min" = 12.0 ] && [ "$minos" = 12.0 ] \
  || fail "LSMinimumSystemVersion is $min and the binary's minos is $minos; both must be 12.0"
[[ -s "$app/Contents/Resources/Assets.car" && -s "$app/Contents/Resources/icon.icns" ]] ||
  fail "$product.app must have the system app icon and the ICNS fallback"
[ "$(/usr/libexec/PlistBuddy -c 'Print CFBundleIconName' "$plist")" = Icon ] || fail "CFBundleIconName is not Icon"
codesign --verify --deep --strict "$app" || fail "$product.app's signature does not verify"
case "$identifier" in
  app.waft.native) flavour=test identity=development ;;
  app.waftmail.desktop) flavour=production identity=production ;;
  *) fail "unexpected identifier $identifier" ;;
esac
sh "$native/scripts/ci/check-release-binary.sh" --packaged --identity "$identity" "$exe"
echo "Verified $product.app ($identifier, $flavour flavour, $arch) and the Applications link."

if [ "$branded" = 1 ]; then
  artwork=waftmail-dmg.tiff
  if [[ ! -s "$mount_dir/.DS_Store" ]] || ! LC_ALL=C grep -aFq backgroundImageAlias "$mount_dir/.DS_Store" ||
    ! cmp -s "$repo/src-tauri/installer/macos/$artwork" "$mount_dir/.background/$artwork"; then
    fail "the disk image is missing its Finder layout or the desktop's artwork"
  fi
  echo "Verified the Finder layout and artwork."
fi

help=$("$exe" agent --help 2>&1 || true)
[[ "$help" == *'Usage: Waft agent'* && "$help" == *'draft reply'* ]] || fail "the Agent command line did not answer: $help"
echo "Verified the Agent command line in the app's binary."

[ -n "$install_out" ] || exit 0
[ "$flavour" = test ] || fail "only the test flavour is installed and started on a runner"

mkdir -p "$install_out"
data_home="$HOME/Library/Application Support"
default_dir="$data_home/$identifier"
[ ! -e "$default_dir" ] || fail "$default_dir exists already; use a fresh runner"
desktop_before=$([ -e "$data_home/app.waftmail.desktop" ] && echo yes || echo no)
install_dir=$(mktemp -d "$RUNNER_TEMP/waft-native-installed.XXXXXX")
ditto "$app" "$install_dir/$product.app"
installed="$install_dir/$product.app/Contents/MacOS/$bin"
pid=""
stop() { if [ -n "$pid" ]; then kill "$pid" 2> /dev/null || true; wait "$pid" 2> /dev/null || true; pid=""; fi; }
trap 'stop; cleanup' EXIT

# Started from its installed place, until its window is on screen; then a screenshot.
await_window() {
  local name=$1 window=""
  for _ in $(seq 1 90); do
    kill -0 "$pid" 2> /dev/null || { cat "$install_out/$name.log"; fail "$name: the installed app exited before showing its window"; }
    window=$(swift "$native/scripts/window-id.swift" "$pid" 2> /dev/null || true)
    [ -n "$window" ] && break
    sleep 1
  done
  [ -n "$window" ] || { cat "$install_out/$name.log"; fail "$name: no window within 90 s"; }
  sleep 6
  screencapture -x -o -l "$window" "$install_out/$name.png" || echo "::warning::$name: screencapture failed"
  kill -0 "$pid" 2> /dev/null || fail "$name: the installed app exited while it was shown"
  echo "$name: the installed app showed its window $window"
}

data=$(mktemp -d "$RUNNER_TEMP/waft-native-data.XXXXXX")
"$installed" --data-dir "$data" > "$install_out/data-dir.log" 2>&1 &
pid=$!
await_window data-dir
stop
[ -s "$data/waftmail.sqlite" ] || fail "the installed app made no database in its --data-dir"

# No arguments: an installed copy of the test flavour keeps its mail in its own folder.
"$installed" > "$install_out/default.log" 2>&1 &
pid=$!
await_window default
stop
[ -s "$default_dir/waftmail.sqlite" ] || fail "the installed app made no database in $default_dir"
desktop_after=$([ -e "$data_home/app.waftmail.desktop" ] && echo yes || echo no)
[ "$desktop_before" = "$desktop_after" ] || fail "the test flavour created the desktop app's data directory"
echo "Verified the installed copy opens $default_dir and leaves the desktop app's data alone."

# Removed, with what it made.
rm -rf "$install_dir" "$data" "$default_dir"
[ ! -e "$installed" ] || fail "the app could not be removed"
echo "Removed the installed copy and its data."
