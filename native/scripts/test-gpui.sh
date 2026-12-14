#!/usr/bin/env bash
# Runs the vendored GPUI's own unit tests (`--lib`), WaftMail's patches among them: the paint-time
# scale (scene.rs, window.rs), files dropped after typing (window.rs), the line-layout cache, and
# the rest of upstream's suite as patched.
#
# GPUI isn't a workspace member (it's patched in through [patch.crates-io]), so it is tested in a
# copy that is a workspace of its own, with the workspace's other patched crates and lock file,
# as scripts/test-vendor.sh tests gpui_platform_apple. A few tests `include_bytes!` files that
# live in the package's repository (zed-industries/gpui) but not in the published package (two
# fonts and an EXIF photo); a sparse checkout of that repository puts them where the copy reads
# them from.
#   scripts/test-gpui.sh                 # the whole suite
#   scripts/test-gpui.sh paint_scale     # arguments are passed to the test binary
set -euo pipefail
cd "$(dirname "$0")/.."
vendor="$PWD/vendor"
work="$PWD/target/vendor-tests/gpui-ws"
zed="$PWD/target/vendor-tests/gpui-upstream"

# The copy sits at $work/crates/gpui so that its `../../../assets` is $work/assets.
mkdir -p "$work"
if [[ ! -f "$zed/crates/gpui/examples/image/exif-orientation-rotate-180.jpg" ]]; then
  rm -rf "$zed"
  git clone -q --depth 1 --filter=blob:none --sparse https://github.com/zed-industries/gpui "$zed"
  git -C "$zed" sparse-checkout set --no-cone /assets/fonts/ibm-plex-sans /assets/fonts/lilex \
    /crates/gpui/examples/image/exif-orientation-rotate-180.jpg
fi
# rsync keeps the copy's timestamps, so a second run only rebuilds what changed; without it
# (Git Bash on Windows) the copy is made afresh.
mkdir -p "$work/assets"
if command -v rsync >/dev/null; then
  mkdir -p "$work/crates/gpui"
  rsync -a --delete --exclude /target "$vendor/gpui/" "$work/crates/gpui/"
  rsync -a --delete "$zed/assets/fonts/" "$work/assets/fonts/"
else
  rm -rf "$work/crates/gpui" "$work/assets/fonts"
  mkdir -p "$work/crates"
  cp -R "$vendor/gpui" "$work/crates/gpui"
  cp -R "$zed/assets/fonts" "$work/assets/fonts"
fi
mkdir -p "$work/crates/gpui/examples/image"
cp "$zed/crates/gpui/examples/image/exif-orientation-rotate-180.jpg" "$work/crates/gpui/examples/image/"
cp Cargo.lock "$work/crates/gpui/Cargo.lock"
python3 - "$work/crates/gpui/Cargo.toml" Cargo.toml "$vendor" <<'PY'
import re, sys
manifest, workspace, vendor = sys.argv[1:]
patches = re.search(r'^\[patch\.crates-io\]\n(.*?)(?=^\[|\Z)', open(workspace).read(), re.M | re.S).group(1)
patches = [line.replace('path = "vendor/', f'path = "{vendor}/') for line in patches.splitlines()
           if line.strip() and not line.startswith('#') and not line.startswith('gpui ')]
with open(manifest, 'a') as f:
    f.write('\n[workspace]\n\n[patch.crates-io]\n' + '\n'.join(patches) + '\n')
PY

# The toolchain's stock cargo where there is one: it honours CARGO_TARGET_DIR.
cargo=cargo
[ -x "$HOME/.cargo/bin/cargo.rustup" ] && cargo="$HOME/.cargo/bin/cargo.rustup"
command -v "$cargo" >/dev/null || { echo "cargo is not on PATH" >&2; exit 1; }
log="$work/gpui.log"
echo "== gpui"
if (cd "$work/crates/gpui" && CARGO_TARGET_DIR="$work/target" \
      "$cargo" test --release --lib --features test-support -- "$@" >"$log" 2>&1); then
  grep -E '^test result' "$log"
else
  grep -E '^test result|FAILED|panicked|^error' "$log" | head -60 || tail -20 "$log"
  # On CI the runner (and the log with it) is gone after the job: the whole log, then.
  if [ -n "${CI:-}" ]; then echo "== gpui: full log"; cat "$log"; fi
  exit 1
fi
