#!/usr/bin/env bash
# Build a genuinely lower-version test binary and NSIS installer from the same
# revision, to test upgrades even when there is no published native client.
# Only the temporary checkout's manifests change. Reuse the package job's target.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_ENVIRONMENT:-} == github-hosted && ${RUNNER_OS:-} == Windows ]] || exit 2
unset TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD WAFT_UPDATER_PUBLIC_KEY
repo=$(cd "$(dirname "$0")/../../.." && pwd)
out=$(cygpath -u "$1")
version=$2
old=$3
mkdir -p "$out/root"
git -C "$repo" archive HEAD native src src-tauri | tar -x -C "$out/root"
export CARGO_TARGET_DIR="$repo/native/target"
cd "$out/root/native"
python - "$version" "$old" <<'PY'
import pathlib, sys
version, old = sys.argv[1:]
def replace(file, before, after):
    path = pathlib.Path(file)
    text = path.read_text(encoding='utf8')
    if text.count(before) != 1:
        raise ValueError(f"unexpected version in {file}")
    path.write_bytes(text.replace(before, after).encode('utf8'))
for file, prefix in [('apps/waftmail/Cargo.toml', ''), ('Cargo.lock', 'name = "waftmail-native"\n')]:
    replace(file, prefix + f'version = "{version}"', prefix + f'version = "{old}"')
replace('../src-tauri/tauri.conf.json', f'"version": "{version}"', f'"version": "{old}"')
PY
# Use the original checkout's pinned CLI without a second pnpm install.
mkdir -p ../node_modules/@tauri-apps/cli
node -e 'require("fs").writeFileSync("../node_modules/@tauri-apps/cli/tauri.js","require("+JSON.stringify(process.argv[1])+")\n")' "$(cygpath -m "$repo/node_modules/@tauri-apps/cli/tauri.js")"
bash scripts/package/package.sh --flavour test --target x86_64-pc-windows-msvc --out "$out/previous"
