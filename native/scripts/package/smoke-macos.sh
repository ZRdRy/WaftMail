#!/usr/bin/env bash
# Checks a native client DMG made by scripts/package/package.sh, as the desktop's
# .github/scripts/verify-macos-installer.sh checks the desktop's:
#
#   scripts/package/smoke-macos.sh DMG ARCH [--branded] [--ci-install OUT | --isolated-install OUT]
#
# Always (any Mac, nothing installed or started): the disk image holds one app and the
# Applications link, the app is ARCH (arm64 or x86_64) with the system icon and the ICNS
# fallback, its binary has no test features or e2e drivers, and its Agent command line answers.
# --branded: the Finder layout and the desktop's artwork are there (a DMG made with
# TAURI_BUNDLER_DMG_IGNORE_CI=true, as the release makes it).
# --ci-install OUT (GitHub-hosted runners only, test flavour only): the app is installed by
# copying it out of the image into a folder of the runner's temporary directory (never
# /Applications), started on a new data directory until its window shows, started again with no
# arguments, when an installed copy opens <Application Support>/app.waft.native; then upgraded
# over the top as the native updater upgrades it (the updater archive next to the DMG, unpacked
# beside the installed app and swapped in for it: waftmail-core's install_app_bundle), which
# must leave both data directories as they were and start on the same data; then removed with
# its data. Screenshots go to OUT.
# --isolated-install OUT: a local test of the same install, swap, restart and removal.
# Every launch uses an explicit temporary --data-dir and credentials in memory. The
# no-argument launch and checks of the real platform directories remain CI-only.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
native=$(cd "$here/../.." && pwd)
repo=$(cd "$native/.." && pwd)

fail() { echo "::error::$*" >&2; exit 1; }
dmg=${1:-}
arch=${2:-}
[[ -f "$dmg" && "$arch" =~ ^(arm64|x86_64)$ ]] || fail "usage: $0 DMG arm64|x86_64 [--branded] [--ci-install OUT | --isolated-install OUT]"
shift 2
branded=0 install_out="" install_mode=""
while [ $# -gt 0 ]; do
  case "$1" in
    --branded) branded=1; shift ;;
    --ci-install|--isolated-install)
      [ -z "$install_mode" ] || fail "choose one install mode"
      install_mode=$1 install_out=${2:?}; shift 2 ;;
    *) fail "unknown option $1" ;;
  esac
done
if [ "$install_mode" = --ci-install ] && [[ "${GITHUB_ACTIONS:-}" != true || "${RUNNER_ENVIRONMENT:-}" != github-hosted || ! -d "${RUNNER_TEMP:-}" || "$(uname -m)" != "$arch" ]]; then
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
# The bundle claims the macOS the binary is built for (11.0 on Apple silicon, 10.14 on Intel; see
# package.sh), and the binary needs nothing newer without a weak reference.
want_min=10.14
[ "$arch" = arm64 ] && want_min=11.0
min=$(/usr/libexec/PlistBuddy -c 'Print LSMinimumSystemVersion' "$plist")
minos=$(otool -l "$exe" | awk '/cmd LC_BUILD_VERSION/ { b = 1 } /cmd LC_VERSION_MIN_MACOSX/ { v = 1 }
  b && $1 == "minos" { print $2; exit } v && $1 == "version" { print $2; exit }')
[ "$min" = "$want_min" ] && [ "$minos" = "$want_min" ] \
  || fail "LSMinimumSystemVersion is $min and the binary's minos is $minos; both must be $want_min"
python3 -I "$(dirname "$0")/check-macos-imports.py" "$exe"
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

# An Intel binary on Apple silicon needs Rosetta; without it (a development Mac) the inspection
# above stands and the Agent check is left to the Intel runner.
if [ "$(uname -m)" = "$arch" ] || arch -x86_64 /usr/bin/true 2> /dev/null; then
  help=$("$exe" agent --help 2>&1 || true)
  [[ "$help" == *'Usage: Waft agent'* && "$help" == *'draft reply'* ]] || fail "the Agent command line did not answer: $help"
  echo "Verified the Agent command line in the app's binary."
else
  [ -z "$install_out" ] || fail "an $arch app can't be started on this $(uname -m) Mac"
  echo "Skipped the Agent command line: no Rosetta to run the $arch binary on this $(uname -m) Mac."
fi

[ -n "$install_out" ] || exit 0
[ "$flavour" = test ] || fail "only the test flavour can be installed and started"
[ "$(uname -m)" = "$arch" ] || fail "install tests must run on the package's architecture"

mkdir -p "$install_out"
work=${TMPDIR:-/tmp}
if [ "$install_mode" = --ci-install ]; then
  work="$RUNNER_TEMP"
  data_home="$HOME/Library/Application Support"
  default_dir="$data_home/$identifier"
  [ ! -e "$default_dir" ] || fail "$default_dir exists already; use a fresh runner"
  desktop_before=$([ -e "$data_home/app.waftmail.desktop" ] && echo yes || echo no)
fi
install_dir=$(mktemp -d "$work/waft-native-installed.XXXXXX")
data="$install_dir/data"
mkdir "$data" "$install_dir/home"
ditto "$app" "$install_dir/$product.app"
installed="$install_dir/$product.app/Contents/MacOS/$bin"
pid=""
stop() { if [ -n "$pid" ]; then kill "$pid" 2> /dev/null || true; wait "$pid" 2> /dev/null || true; pid=""; fi; }
trap 'stop; rm -rf "$install_dir"; cleanup' EXIT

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

HOME="$install_dir/home" CFFIXED_USER_HOME="$install_dir/home" "$installed" --data-dir "$data" > "$install_out/data-dir.log" 2>&1 &
pid=$!
await_window data-dir
stop
[ -s "$data/waftmail.sqlite" ] || fail "the installed app made no database in its --data-dir"

# No arguments: only on a fresh CI runner.
if [ "$install_mode" = --ci-install ]; then
"$installed" > "$install_out/default.log" 2>&1 &
pid=$!
await_window default
stop
[ -s "$default_dir/waftmail.sqlite" ] || fail "the installed app made no database in $default_dir"
desktop_after=$([ -e "$data_home/app.waftmail.desktop" ] && echo yes || echo no)
[ "$desktop_before" = "$desktop_after" ] || fail "the test flavour created the desktop app's data directory"
echo "Verified the installed copy opens $default_dir and leaves the desktop app's data alone."
fi

# Upgraded over the top, as the native updater does it: the updater archive made with this DMG
# (`<Product>.app.tar.gz`, `<Product>_x64.app.tar.gz` on Intel) unpacked next to the installed
# app, then swapped in for it. The data directories are checked before anything starts again.
archive="$(dirname "$dmg")/$product.app.tar.gz"
[ "$arch" = x86_64 ] && archive="$(dirname "$dmg")/${product}_x64.app.tar.gz"
[ -s "$archive" ] || fail "no updater archive $archive next to the DMG"
snapshot() { (cd "$1" && find . -type f -print0 | sort -z | xargs -0 shasum -a 256); }
data_before=$(snapshot "$data")
if [ "$install_mode" = --ci-install ]; then default_before=$(snapshot "$default_dir"); fi
staging=$(mktemp -d "$install_dir/.update.XXXXXX")
tar -xzf "$archive" -C "$staging"
[ -x "$staging/$product.app/Contents/MacOS/$bin" ] || fail "the updater archive has no $product.app/Contents/MacOS/$bin"
mv "$install_dir/$product.app" "$staging/replaced.app"
mv "$staging/$product.app" "$install_dir/$product.app"
rm -rf "$staging"
installed_apps=("$install_dir"/*.app)
[ "${#installed_apps[@]}" = 1 ] || fail "the upgrade left ${#installed_apps[@]} apps where one was installed"
codesign --verify --deep --strict "$install_dir/$product.app"
[ "$(snapshot "$data")" = "$data_before" ] || fail "the upgrade changed the --data-dir"
if [ "$install_mode" = --ci-install ]; then
  [ "$(snapshot "$default_dir")" = "$default_before" ] || fail "the upgrade changed $default_dir"
fi
HOME="$install_dir/home" CFFIXED_USER_HOME="$install_dir/home" "$installed" --data-dir "$data" > "$install_out/upgraded.log" 2>&1 &
pid=$!
await_window upgraded
stop
[ -s "$data/waftmail.sqlite" ] || fail "the upgraded app lost the database in its --data-dir"
echo "Verified the upgrade over the installed copy: one app, data untouched, starts on the same data."

# Removed, with what it made.
rm -rf "$install_dir"
if [ "$install_mode" = --ci-install ]; then rm -rf "$default_dir"; fi
[ ! -e "$installed" ] || fail "the app could not be removed"
echo "Removed the installed copy and its data."
