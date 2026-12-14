#!/usr/bin/env bash
# Runs the test suites of the vendored text and layout crates (parley_engine, parley,
# parley_web, fontique, harfrust, taffy) with WaftMail's patches.
#
# They aren't workspace members, and their tests need Parley's development fonts and
# `parley_dev` crate, which only ship in the upstream repository. So this copies each crate
# into target/vendor-tests, next to a sparse checkout of those from upstream, and tests the
# copies against each other. HarfRust's package carries its unit tests but not the fonts they
# read, nor the shaping suite, so its upstream repository is checked out at the same version
# and tested with the vendored source; check-harfrust-tests.py then lets through only the
# expectations WaftMail's patches change on purpose. Taffy's package has no tests at all, so its
# upstream repository is used the same way; there every test must pass. GPUI's own suite
# needs Zed's repository (its fonts, examples and test-support crates), not just the published
# package, so only WaftMail's change to it is tested: the self-contained module that places
# glyphs as WebKit does (vendor/gpui/src/text_system/waftmail_glyph_position.rs) and the one
# that lets an image share its decoder's pixels (vendor/gpui/src/waftmail_shared_pixels.rs),
# each built in a crate of its own. blitz-dom and blitz-paint are workspace members: test them with
# `cargo test --release -p blitz-dom -p blitz-paint`. gpui_platform_apple carries its own tests
# (the Metal renderer's, with WaftMail's backdrop filters), run in a standalone copy at the end.
set -euo pipefail
cd "$(dirname "$0")/.."
vendor="$PWD/vendor"
work="$PWD/target/vendor-tests"
upstream="$work/parley-upstream"

mkdir -p "$work"
rustc --edition=2024 --test "$vendor/stylo/traversal_buffer.rs" -o "$work/traversal-buffer"
"$work/traversal-buffer"
if [[ ! -d "$upstream/parley_dev" ]]; then
  rm -rf "$upstream"
  git clone -q --depth 1 --filter=blob:none --sparse https://github.com/linebender/parley "$upstream"
  git -C "$upstream" sparse-checkout set parley_dev
fi

rm -rf "$work/crates" && mkdir -p "$work/crates"
cp -R "$upstream/parley_dev" "$work/crates/parley_dev"
python3 - "$work/crates/parley_dev/Cargo.toml" <<'EOF'
import sys
path = sys.argv[1]
s = open(path).read()
s = (s.replace('edition.workspace = true', 'edition = "2024"')
      .replace('rust-version.workspace = true', '')
      .replace('license.workspace = true', 'license = "Apache-2.0 OR MIT"')
      .replace('repository.workspace = true', '')
      .replace('[lints]\nworkspace = true', '')
      .replace('publish = false', 'publish = false\nversion = "0.0.0"'))
open(path, 'w').write(s)
EOF

for crate in parley_engine parley parley_web fontique; do
  cp -R "$vendor/$crate" "$work/crates/$crate"
done
patches=$'\n[workspace]\n\n[patch.crates-io]\nparley_engine = { path = "../parley_engine" }\nparley = { path = "../parley" }\nfontique = { path = "../fontique" }\n'
printf '%s' "$patches" | grep -v '^parley = ' >> "$work/crates/parley/Cargo.toml"
printf '%s' "$patches" | grep -v '^parley_engine = ' >> "$work/crates/parley_engine/Cargo.toml"
printf '%s' "$patches" >> "$work/crates/parley_web/Cargo.toml"
printf '%s' "$patches" | grep -v '^fontique = ' >> "$work/crates/fontique/Cargo.toml"
printf '\n[dev-dependencies.parley_dev]\npath = "../parley_dev"\n' >> "$work/crates/parley/Cargo.toml"
printf '\n[dev-dependencies.parley_dev]\npath = "../parley_dev"\n' >> "$work/crates/fontique/Cargo.toml"

command -v cargo >/dev/null || { echo "cargo is not on PATH" >&2; exit 1; }

status=0
for crate in parley_engine parley parley_web fontique; do
  echo "== $crate"
  log="$work/$crate.log"
  if (cd "$work/crates/$crate" && CARGO_TARGET_DIR="$work/target" cargo test --release >"$log" 2>&1); then
    grep -E '^test result' "$log"
  else
    status=1
    # Show why: failed tests, or the build error if none ran.
    grep -E '^test result|FAILED|panicked|^error' "$log" || tail -20 "$log"
  fi
done

echo "== harfrust"
hr_version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$vendor/harfrust/Cargo.toml" | head -1)
hr_upstream="$work/harfrust-upstream"
if [[ "$(cat "$hr_upstream/.waftmail-version" 2>/dev/null)" != "$hr_version" ]]; then
  rm -rf "$hr_upstream"
  # The release tags are annotated, which a shallow clone warns about.
  git -c advice.detachedHead=false clone -q --depth 1 --branch "$hr_version" \
    https://github.com/harfbuzz/harfrust "$hr_upstream" 2> >(grep -v 'is not a commit' >&2)
  echo "$hr_version" > "$hr_upstream/.waftmail-version"
fi
rm -rf "$hr_upstream/harfrust/src"
cp -R "$vendor/harfrust/src" "$hr_upstream/harfrust/src"
log="$work/harfrust.log"
(cd "$hr_upstream" && CARGO_TARGET_DIR="$work/target" cargo test --release -p harfrust --no-fail-fast >"$log" 2>&1) || true
python3 scripts/check-harfrust-tests.py "$log" || status=1

echo "== taffy"
taffy_version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$vendor/taffy/Cargo.toml" | head -1)
taffy_upstream="$work/taffy-upstream"
if [[ "$(cat "$taffy_upstream/.waftmail-version" 2>/dev/null)" != "$taffy_version" ]]; then
  rm -rf "$taffy_upstream"
  git -c advice.detachedHead=false clone -q --depth 1 --branch "v$taffy_version" \
    https://github.com/DioxusLabs/taffy "$taffy_upstream"
  echo "$taffy_version" > "$taffy_upstream/.waftmail-version"
fi
rm -rf "$taffy_upstream/src"
cp -R "$vendor/taffy/src" "$taffy_upstream/src"
# The XML fixture loader spells out every `Style` field: add WaftMail's (off, as by default).
git -C "$taffy_upstream" checkout -q -- tests/xml.rs
sed -i.orig 's/^        grid_auto_flow: parse_or_default(xnode.attribute("grid-auto-flow")),$/&\
        table_row_spans: false,/' "$taffy_upstream/tests/xml.rs"
log="$work/taffy.log"
if (cd "$taffy_upstream" && CARGO_TARGET_DIR="$work/target" cargo test --release --no-fail-fast >"$log" 2>&1); then
  grep -E '^test result' "$log" | awk '{p+=$4} END {print "taffy: " p " passed"}'
else
  status=1
  grep -E '^test result|FAILED|panicked|^error' "$log" | head -40 || tail -20 "$log"
fi
echo "== gpui (glyph positions)"
glyph="$work/gpui-glyph-position"
rm -rf "$glyph" && mkdir -p "$glyph/src"
printf '[package]\nname = "gpui-glyph-position"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n[workspace]\n' > "$glyph/Cargo.toml"
printf '#[path = "%s/gpui/src/text_system/waftmail_glyph_position.rs"]\nmod glyph_position;\n' "$vendor" > "$glyph/src/lib.rs"
log="$work/gpui-glyph-position.log"
if (cd "$glyph" && CARGO_TARGET_DIR="$work/target" cargo test --release >"$log" 2>&1); then
  grep -E '^test result' "$log" | head -1
else
  status=1
  grep -E '^test result|FAILED|panicked|^error' "$log" || tail -20 "$log"
fi
echo "== gpui (shared image pixels)"
# WaftMail's other self-contained GPUI module: images drawing pixels shared with their decoder
# (vendor/gpui/src/waftmail_shared_pixels.rs).
shared="$work/gpui-shared-pixels"
rm -rf "$shared" && mkdir -p "$shared/src"
printf '[package]\nname = "gpui-shared-pixels"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n[workspace]\n' > "$shared/Cargo.toml"
printf '#[path = "%s/gpui/src/waftmail_shared_pixels.rs"]\n#[allow(dead_code)]\nmod shared_pixels;\n' "$vendor" > "$shared/src/lib.rs"
log="$work/gpui-shared-pixels.log"
if (cd "$shared" && CARGO_TARGET_DIR="$work/target" cargo test --release >"$log" 2>&1); then
  grep -E '^test result' "$log" | head -1
else
  status=1
  grep -E '^test result|FAILED|panicked|^error' "$log" || tail -20 "$log"
fi
echo "== gpui_platform_apple"
# Its tests (the Metal renderer's among them) are in the package, but it isn't a workspace
# member, so it is tested in a copy that is a workspace of its own, with the workspace's
# patched crates and lock file. Not with `font-kit`: the text system's tests read fonts from
# Zed's repository. The copy also builds examples/backdrop_filter.rs, which
# scripts/compare-backdrop-filter.sh runs.
apple="$work/gpui_platform_apple"
rm -rf "$apple" && cp -R "$vendor/gpui_platform_apple" "$apple"
cp Cargo.lock "$apple/Cargo.lock"
python3 - "$apple/Cargo.toml" Cargo.toml "$vendor" <<'PY'
import re, sys
manifest, workspace, vendor = sys.argv[1:]
patches = re.search(r'^\[patch\.crates-io\]\n(.*?)(?=^\[|\Z)', open(workspace).read(), re.M | re.S).group(1)
patches = [line.replace('path = "vendor/', f'path = "{vendor}/') for line in patches.splitlines()
           if line.strip() and not line.startswith('#') and not line.startswith('gpui_platform_apple ')]
with open(manifest, 'a') as f:
    f.write('\n[workspace]\n\n[patch.crates-io]\n' + '\n'.join(patches) + '\n')
    f.write('\n[[example]]\nname = "backdrop_filter"\npath = "examples/backdrop_filter.rs"\n'
            'required-features = ["test-support", "bench-support"]\n')
PY
log="$work/gpui_platform_apple.log"
if (cd "$apple" && CARGO_TARGET_DIR="$work/target" cargo test --release --features test-support,bench-support >"$log" 2>&1 \
    && CARGO_TARGET_DIR="$work/target" cargo build --release --features test-support,bench-support --example backdrop_filter >>"$log" 2>&1); then
  grep -E '^test result' "$log" | head -1
else
  status=1
  grep -E '^test result|FAILED|panicked|^error' "$log" || tail -20 "$log"
fi
exit $status
