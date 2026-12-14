#!/bin/sh
# Builds the benchmark copy of the desktop app (Tauri + React) outside the repository.
#
#   native/scripts/bench/desktop/prepare.sh [workdir]
#
# The workdir defaults to ${WAFT_BENCH_WORK:-${TMPDIR:-/tmp}/waft-bench}/desktop. The script
# copies the desktop app's sources there (the repository's own src/ and src-tauri/ are never
# edited), applies bench.patch next to this script, and builds the release binary the way the
# shipped app is built (`tauri build`: the release profile with LTO and one codegen unit, the
# frontend embedded through the custom protocol) without a bundle, signing or updater
# artifacts. It prints the binary's path on its last line.
#
# What the patch changes, all for benchmarking only:
#   - identifier dev.waftbench.desktop and binary WaftBench, so WebKit data, preferences and
#     notification settings are its own; the updater never checks;
#   - keychain service dev.waftbench.desktop instead of the installed app's;
#   - the data directory comes from WAFT_BENCH_DATA_DIR (required; a path under app.waftmail*
#     is refused before anything is opened);
#   - no mail sync, to-do scan, WebDAV sync or website icons (nothing leaves the machine; the
#     native client runs no sync for the seeded sample accounts either);
#   - no launch intro or guided tour (the native client has neither);
#   - the PROTOCOL.md driver (src/bench/), started only when WAFT_BENCH names a scenario.
#
# Needs the repository's node_modules (pnpm install) and the Rust toolchain the desktop app
# pins (rust-toolchain.toml), whose cargo is used directly so CARGO_TARGET_DIR is honoured.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../.." && pwd)
work=${1:-${WAFT_BENCH_WORK:-${TMPDIR:-/tmp}/waft-bench}/desktop}
work=${work%/}
case "$work" in
  "$repo"|"$repo"/src|"$repo"/src/*|"$repo"/src-tauri|"$repo"/src-tauri/*)
    echo "refusing to build inside the repository's own sources: $work" >&2; exit 1 ;;
esac
case "$work" in *app.waftmail*) echo "refusing a path under the installed app's data: $work" >&2; exit 1 ;; esac

channel=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$repo/rust-toolchain.toml")
toolchain=$(ls -d "$HOME"/.rustup/toolchains/"$channel"-* 2>/dev/null | head -1)
if [ -z "$toolchain" ] || [ ! -x "$toolchain/bin/cargo" ]; then
  echo "the Rust toolchain $channel is not installed (rustup toolchain install $channel)" >&2
  exit 1
fi
[ -d "$repo/node_modules" ] || { echo "run pnpm install in the repository first" >&2; exit 1; }

mkdir -p "$work"
# The sources, as they are in the working tree now; the build output and links stay.
rsync -a --delete \
  --exclude /node_modules --exclude /target --exclude /dist --exclude /src-tauri/target \
  --exclude /src-tauri/gen/schemas \
  --include /src/ --include '/src/**' --include /src-tauri/ --include '/src-tauri/**' \
  --include /package.json --include /pnpm-lock.yaml --include /index.html \
  --include /vite.config.ts --include '/tsconfig*.json' --exclude '*' \
  "$repo/" "$work/"
ln -sfn "$repo/node_modules" "$work/node_modules"
# What was copied: the commit and the uncommitted changes to the desktop sources at this moment.
(cd "$repo" && {
  git rev-parse HEAD; date
  echo "uncommitted files under src/ and src-tauri/: $(git status --porcelain -- src src-tauri | wc -l | tr -d ' ')"
  echo "diff hash: $(git diff HEAD -- src src-tauri | shasum -a 256 | cut -c1-16)"
}) > "$work/desktop-commit.txt"
(cd "$work" && patch -p1 --forward --silent < "$here/bench.patch")

export PATH="$toolchain/bin:$PATH"
export CARGO_TARGET_DIR="$work/target"
(cd "$work" && pnpm tauri build --no-bundle >&2)
binary="$work/target/release/WaftBench"
[ -x "$binary" ] || { echo "no binary at $binary" >&2; exit 1; }
echo "$binary"
