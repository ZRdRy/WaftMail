#!/bin/sh
# Checks that the native app's version (apps/waftmail/Cargo.toml) is the desktop app's
# (src-tauri/tauri.conf.json `version`). The updater compares its own version with the
# release's; a native build numbered below the desktop would offer an older Tauri release as an
# update, and one numbered above would never take the desktop's next one.
#
#   scripts/ci/check-version.sh        (from native/ or the repository root)
#
# The unit test identity::tests::the_version_is_the_desktop_s checks the same in `cargo test`.
# Exit status: 0 the same, 1 different, 2 a file could not be read.
set -u
here=$(cd "$(dirname "$0")/../.." && pwd)
cargo_toml="$here/apps/waftmail/Cargo.toml"
tauri_conf="$here/../src-tauri/tauri.conf.json"

native=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$cargo_toml" | head -1)
desktop=$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$tauri_conf" | head -1)
if [ -z "$native" ] || [ -z "$desktop" ]; then
  echo "could not read the versions (native: '$native' from $cargo_toml, desktop: '$desktop' from $tauri_conf)" >&2
  exit 2
fi
if [ "$native" != "$desktop" ]; then
  echo "::error file=native/apps/waftmail/Cargo.toml::waftmail-native is $native but the desktop app (src-tauri/tauri.conf.json) is $desktop; set the same version" >&2
  exit 1
fi
echo "ok: waftmail-native and the desktop app are both $native"
