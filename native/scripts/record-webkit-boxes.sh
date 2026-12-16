#!/usr/bin/env bash
# Records WebKit's element boxes and frame height for the layout regression pages in
# crates/mail-html/tests/webkit-boxes (<name>.html -> <name>.webkit.json), which
# `cargo test -p waftmail-mail-html --test webkit_boxes` compares native layout against.
# macOS only: it lays the pages out in a WKWebView at the reader's 716px column, 1x, or at
# the device scale factor a page asks for with <meta name="device-scale" content="2">.
#
# usage: scripts/record-webkit-boxes.sh [name ...]   (all pages when no name is given)
set -euo pipefail
cd "$(dirname "$0")/.."
dir=crates/mail-html/tests/webkit-boxes
out=${WAFT_WEBKIT_BOX_DIR:-$dir}
mkdir -p target "$out"
[[ -x target/webkit-snapshot && target/webkit-snapshot -nt scripts/webkit-snapshot.swift ]] \
  || swiftc -O scripts/webkit-snapshot.swift -o target/webkit-snapshot
tmp=$(mktemp -d "${TMPDIR:-/tmp}/webkit-boxes.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
if [[ $# -eq 0 ]]; then
  set -- $(cd "$dir" && ls *.html | sed 's/\.html$//')
fi
for name in "$@"; do
  # Prints "<css-width> <css-height>": the frame the reader sizes to the mail's height.
  scale=$(sed -n 's/.*<meta name="device-scale" content="\([0-9.]*\)".*/\1/p' "$dir/$name.html" | head -1)
  if [[ -n "$scale" ]]; then
    size=$(./target/webkit-snapshot "$dir/$name.html" "$tmp/$name.png" 716 "$scale" --hidpi --box-reference)
  else
    size=$(./target/webkit-snapshot "$dir/$name.html" "$tmp/$name.png" 716 1 --hidpi --box-reference)
  fi
  # The frame is recorded after the element boxes as ["#frame", 0, 0, width, height].
  python3 -c 'import json,sys
boxes = json.load(open(sys.argv[1]))
width, height = (float(v) for v in sys.argv[3].split())
json.dump(boxes + [["#frame", 0, 0, width, height]], open(sys.argv[2], "w"))' \
    "$tmp/$name.boxes.json" "$out/$name.webkit.json" "$size"
  echo "recorded $name"
done
