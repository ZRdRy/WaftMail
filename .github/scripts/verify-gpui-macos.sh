#!/usr/bin/env bash
# Check the notarized GPUI DMG and the app inside the updater archive before
# opening the installed copy on a disposable runner. This is not a migration test.
set -euo pipefail

fail() { echo "::error::$*" >&2; exit 1; }
# The candidate must let the published app create the database first. Only the
# dedicated tag job can use this path. The release still runs --ci-install.
install=(--ci-install)
if [[ $# == 3 && "$3" == --before-upgrade &&
      "${GITHUB_REF:-}" == refs/tags/v*-rc.* &&
      "${GITHUB_WORKFLOW_REF:-}" == "peng2132/WaftMail/.github/workflows/gpui-candidate.yml@$GITHUB_REF" ]]; then
  install=()
  set -- "$1" "$2"
fi
if [[ $# != 2 || ! -s "$1" || ! "$2" =~ ^(arm64|x86_64)$ ]]; then
  fail "Expected the signed Waft DMG and its architecture."
fi
if [[ ${GITHUB_ACTIONS:-} != true || ${RUNNER_ENVIRONMENT:-} != github-hosted ||
      ! -d ${RUNNER_TEMP:-} || $(uname -m) != "$2" || -z ${APPLE_TEAM_ID:-} ]]; then
  fail "A fresh GitHub-hosted Mac of the target architecture and the expected signing team are required."
fi

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
dmg=$1
archive="$(dirname "$dmg")/Waft.app.tar.gz"
if [[ "$2" == x86_64 ]]; then archive="$(dirname "$dmg")/Waft_x64.app.tar.gz"; fi
[[ -s "$archive" ]] || fail "Missing the updater archive beside the installer."
codesign --verify --strict "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature "$dmg"

stage=$(mktemp -d "$RUNNER_TEMP/waft-gpui-check.XXXXXX")
trap 'rm -rf "$stage"' EXIT
tar -xzf "$archive" -C "$stage"
app="$stage/Waft.app"
plist="$app/Contents/Info.plist"
exe="$app/Contents/MacOS/Waft"
codesign --verify --deep --strict "$app"
codesign --display --verbose=2 "$app" 2>&1 | grep -F 'Authority=Developer ID Application:' >/dev/null
codesign --display --verbose=2 "$app" 2>&1 | grep -Fqx "TeamIdentifier=$APPLE_TEAM_ID"
xcrun stapler validate "$app"
spctl --assess --type execute "$app"
[[ $(lipo -archs "$exe") == "$2" ]] || fail "Wrong updater architecture."
[[ $(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$plist") == app.waftmail.desktop ]] || fail "Wrong production identity."
[[ $(/usr/libexec/PlistBuddy -c 'Print CFBundleExecutable' "$plist") == Waft ]] || fail "Wrong production executable."
version=$(node -p 'require(process.argv[1]).version' "$repo/package.json")
[[ $(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$plist") == "$version" ]] || fail "Wrong updater version."
sh "$repo/native/scripts/ci/check-release-binary.sh" --packaged --identity production "$exe"
python3 -I "$repo/native/scripts/package/check-macos-imports.py" "$exe"

# The installation check requires the same signed executable and Info.plist on the DMG.
GPUI_ARCHIVE_APP="$app" bash "$repo/.github/scripts/verify-macos-installer.sh" "$dmg" "$2" ${install[@]+"${install[@]}"}
