#!/usr/bin/env bash
# Records what WebKit selects for the selection regression pages in
# crates/mail-html/tests/webkit-selection: for each case of <name>.cases.json (a name and the
# steps of a scenario, see scripts/webkit-selection.swift) on <name>.html, the selected string,
# the copied text, the range's boundary points and client rects, and where it clicked, into
# <name>.webkit.json, which `cargo test -p waftmail-mail-html --test webkit_selection` replays
# natively. macOS only: a WKWebView at the reader's 716px column, synthetic mouse events sent
# to the view (the pointer doesn't move), a private pasteboard (the clipboard isn't touched).
#
# usage: scripts/record-webkit-selection.sh [name ...]   (all pages when no name is given)
set -euo pipefail
cd "$(dirname "$0")/.."
dir=crates/mail-html/tests/webkit-selection
out=${WAFT_WEBKIT_ACTION_DIR:-$dir}
mkdir -p target "$out"
[[ -x target/webkit-selection && target/webkit-selection -nt scripts/webkit-selection.swift ]] \
  || swiftc -O scripts/webkit-selection.swift -o target/webkit-selection
tmp=$(mktemp -d "${TMPDIR:-/tmp}/webkit-selection.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
if [[ $# -eq 0 ]]; then
  set -- $(cd "$dir" && ls *.cases.json | sed 's/\.cases\.json$//')
fi
for name in "$@"; do
  for case in $(python3 -c 'import json,sys; print("\n".join(json.load(open(sys.argv[1]))))' "$dir/$name.cases.json"); do
    python3 -c 'import json,sys; json.dump({"steps": json.load(open(sys.argv[1]))[sys.argv[2]]}, open(sys.argv[3], "w"))' \
      "$dir/$name.cases.json" "$case" "$tmp/$case.json"
    ./target/webkit-selection "$dir/$name.html" "$tmp/$case.json" "$tmp/$name.$case.out.json"
  done
  python3 -c 'import json,sys,os
name, src, tmp, out = sys.argv[1:5]
cases = json.load(open(src))
result = {}
for case in cases:
    d = json.load(open(os.path.join(tmp, name + "." + case + ".out.json")))
    result[case] = {k: d.get(k) for k in ("string", "copy", "startChar", "endChar", "start", "end", "rects", "points", "height")}
json.dump(result, open(out, "w"), indent=1, ensure_ascii=False, sort_keys=True)' \
    "$name" "$dir/$name.cases.json" "$tmp" "$out/$name.webkit.json"
  echo "recorded $name"
done
