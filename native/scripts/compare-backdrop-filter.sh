#!/bin/bash
# Compares GPUI's backdrop filters (WaftMail's patch to vendor/gpui and the Metal renderer)
# with WebKit's, on fixtures/backdrop-filter/page.html: a full-page scrim with blur(4px) and a
# panel with blur(22px) saturate(165%) over busy content, beside the scrim and inside it, at 1x
# and at 2x (WebKit's page zoom on this display).
#
# WebKit is captured on screen (target/webkit-window-capture): its snapshots leave out
# backdrop-filter. GPUI draws the same scene headlessly over WebKit's own capture of the page
# without the scrim and panel (examples/backdrop_filter.rs), so only the filters differ. Both
# are compared in the display's colour values, which is what WebKit captures hold and filters
# in: GPUI's output is tagged with the capture's profile.
#
# Prints, per region, ui-compare's share of pixels off by more than 40 and the mean and largest
# difference of a channel, for the scene with and without the filters (the second shows what
# GPUI's drawing of the scrim and panel themselves contributes). Writes the images to <out-dir>.
#
# Usage: scripts/compare-backdrop-filter.sh <out-dir>
# Needs target/ui-compare (swiftc -O scripts/ui-compare.swift -o target/ui-compare) and the
# example built by scripts/test-vendor.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
out="$1"
mkdir -p "$out"
page=fixtures/backdrop-filter/page.html
capture=target/webkit-window-capture
[[ -x "$capture" ]] || swiftc -O scripts/webkit-window-capture.swift -o "$capture"
example=""
for candidate in target/vendor-tests/target/release/examples/backdrop_filter \
  target/vendor-tests/gpui_platform_apple/target/release/examples/backdrop_filter; do
  [[ -x "$candidate" ]] && example="$candidate"
done
[[ -n "$example" ]] || { echo "build the example first: scripts/test-vendor.sh" >&2; exit 1; }

# The page's variants.
cp "$page" "$out/filters.html"
sed -E 's/(-webkit-)?backdrop-filter:[^;}]*;?//g' "$page" > "$out/no-filters.html"
grep -v -e '^<div class="scrim"></div>$' -e '^<div class="panel"></div>$' "$page" > "$out/base.html"
sed -e 's|^<div class="scrim"></div>$|<div class="scrim"><div class="panel"></div></div>|' \
  -e '/^<div class="panel"><\/div>$/d' "$page" > "$out/nested.html"

stats_dir=$(mktemp -d -t backdrop-stats)
trap 'rm -rf "$stats_dir"' EXIT
stats="$stats_dir/stats.swift"
cat > "$stats" <<'SWIFT'
// Mean and largest difference of a channel per region, in the images' own colour values.
import Cocoa
func load(_ path: String) -> (Int, Int, [UInt8]) {
    let cg = NSImage(contentsOfFile: path)!.cgImage(forProposedRect: nil, context: nil, hints: nil)!
    var px = [UInt8](repeating: 0, count: cg.width * cg.height * 4)
    let ctx = CGContext(data: &px, width: cg.width, height: cg.height, bitsPerComponent: 8,
                        bytesPerRow: cg.width * 4, space: cg.colorSpace ?? CGColorSpace(name: CGColorSpace.sRGB)!,
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(cg, in: CGRect(x: 0, y: 0, width: cg.width, height: cg.height))
    return (cg.width, cg.height, px)
}
let args = CommandLine.arguments
let (w, h, a) = load(args[1]), (_, _, b) = load(args[2])
for spec in args.dropFirst(3) {
    let parts = spec.split(separator: ":"), r = parts[1].split(separator: ",").map { Int($0)! }
    var sum = 0.0, count = 0, largest = 0
    for y in max(0, r[1])..<min(h, r[1] + r[3]) {
        for x in max(0, r[0])..<min(w, r[0] + r[2]) {
            let o = (y * w + x) * 4
            for c in 0..<3 { let d = abs(Int(a[o + c]) - Int(b[o + c])); sum += Double(d); largest = max(largest, d) }
            count += 3
        }
    }
    print(String(format: "  %-12@ mean %.2f  max %d", String(parts[0]) as NSString, sum / Double(max(count, 1)), largest))
}
SWIFT

for scale in 1 2; do
  regions=""
  for region in panel-in:224,174,352,252 edge-top:200,138,400,24 edge-left:188,150,24,300 \
    edge-corner:188,138,40,40 scrim-top:0,0,800,138 scrim-left:0,0,188,600 \
    scrim-bottom:0,462,800,138 scrim-right:612,0,188,600; do
    name=${region%%:*}
    IFS=, read -r x y w h <<< "${region#*:}"
    regions+=" $name:$((x * scale)),$((y * scale)),$((w * scale)),$((h * scale))"
  done
  for variant in base filters no-filters nested; do
    "$capture" "$out/$variant.html" "$out/webkit-$variant-${scale}x.png" 800 600 --zoom "$scale" --wait 1.5
  done
  sips --extractProfile "$out/display.icc" "$out/webkit-base-${scale}x.png" >/dev/null
  for variant in filters no-filters nested; do
    case $variant in
      filters) flags=() ;;
      no-filters) flags=(--plain) ;;
      nested) flags=(--nested) ;;
    esac
    gpui="$out/gpui-$variant-${scale}x.png"
    "$example" render "$out/webkit-base-${scale}x.png" "$gpui" "$scale" ${flags[@]+"${flags[@]}"}
    sips --embedProfile "$out/display.icc" "$gpui" >/dev/null
    echo "== ${scale}x $variant"
    # shellcheck disable=SC2086
    ./target/ui-compare "$out/webkit-$variant-${scale}x.png" "$gpui" "$out/cmp-$variant-${scale}x.png" $regions
    # shellcheck disable=SC2086
    swift "$stats" "$out/webkit-$variant-${scale}x.png" "$gpui" $regions
  done
done
