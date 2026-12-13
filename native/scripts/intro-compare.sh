#!/bin/bash
# Compares the Rust port of the welcome scene (crates/launch-intro) with WebKit's canvas, frame by
# frame: builds the reference page, draws every frame of frames.tsv with both, and prints
# ui-compare's share of differing pixels (largest channel difference > 40) per region plus finer
# statistics from intro-diff.
#
# Usage: native/scripts/locked.sh native/scripts/intro-compare.sh [name-filter]
# (it builds with cargo, so run it under the workspace's build lock)
# Output: native/target/intro/{webkit,rust,cmp}/<frame>.png, native/target/intro/compare.txt
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
out=target/intro
filter="${1:-}"
mkdir -p "$out/cmp"

node scripts/intro-reference.mjs "$out" >/dev/null
[ target/intro-webkit -nt scripts/intro-webkit.swift ] || swiftc -O scripts/intro-webkit.swift -o target/intro-webkit
[ target/intro-diff -nt scripts/intro-diff.swift ] || swiftc -O scripts/intro-diff.swift -o target/intro-diff
[ -x target/ui-compare ] || swiftc -O scripts/ui-compare.swift -o target/ui-compare
target/intro-webkit "$out/reference.html" "$out/frames.tsv" "$out/webkit" $filter >/dev/null
cargo build --release -p waftmail-launch-intro --example frames 2>&1 | grep -E "^(warning|error)" || true
target/release/examples/frames "$out/frames.tsv" "$out/rust" $filter >/dev/null

# Regions in device pixels at 1280x820, dpr 2: the letter (with its shadow and swoosh), the
# wordmark and the tagline at rest. Frames of other sizes are compared whole.
regions=(letter:920,280,720,560 word:1040,870,480,130 tagline:900,1000,760,70)
{
  printf "%-24s %8s %8s %8s %8s | %8s %8s %8s %4s %7s\n" frame all letter word tagline ">8" ">2" ">0" max mean
  grep -- "$filter" "$out/frames.tsv" | while IFS=$'\t' read -r name width height dpr _; do
    if [ "$width $height $dpr" = "1280 820 2" ]; then
      shares=$(target/ui-compare "$out/webkit/$name.png" "$out/rust/$name.png" "$out/cmp/$name.png" "${regions[@]}" \
        | awk '{print $2}' | tr '\n' ' ')
    else
      shares="$(target/ui-compare "$out/webkit/$name.png" "$out/rust/$name.png" "$out/cmp/$name.png" | awk '{print $2}') - - -"
    fi
    fine=$(target/intro-diff "$out/webkit/$name.png" "$out/rust/$name.png" | awk '/^all/ {print $5, $7, $9, $11, $13}')
    # shellcheck disable=SC2086
    printf "%-24s %8s %8s %8s %8s | %8s %8s %8s %4s %7s\n" "$name" $shares $fine
  done
} | tee "$out/compare.txt"
