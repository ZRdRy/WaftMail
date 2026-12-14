// Compares two window captures of the same size: writes <out> as reference | native | diff
// (pixels whose largest channel difference exceeds 40 in red), and prints the share of such
// pixels per named region.
//
// Usage: ui-compare <reference.png> <native.png> <out.png> [name:x,y,w,h ...]
//
// Both images are compared in one colour space: each is colour-matched by its PNG's profile into
// sRGB. WebKit's references (takeSnapshot) are tagged sRGB; on-screen captures (screencapture,
// webkit-window-capture) are tagged with the display's profile, so they are turned back into
// sRGB. WAFT_REF_SPACE=display compares in the main display's colour space instead (references
// matched into it, captures as they were stored); it depends on the display, so sRGB stays the
// default. Never compare a capture's stored bytes with sRGB values: see
// docs/native-rewrite/01-ui-and-feature-inventory.md, 2.2, "对比要在同一个色彩空间里做".
import Cocoa

let space = ProcessInfo.processInfo.environment["WAFT_REF_SPACE"] == "display"
    ? CGDisplayCopyColorSpace(CGMainDisplayID()) : CGColorSpace(name: CGColorSpace.sRGB)!

func load(_ path: String) -> (Int, Int, [UInt8]) {
    guard let image = NSImage(contentsOfFile: path),
          let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
        FileHandle.standardError.write("cannot read \(path)\n".data(using: .utf8)!); exit(2)
    }
    let w = cg.width, h = cg.height
    var px = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
    return (w, h, px)
}

let args = CommandLine.arguments
guard args.count >= 4 else { print("usage: ui-compare <ref> <new> <out> [name:x,y,w,h ...]"); exit(2) }
let (w, h, a) = load(args[1])
let (w2, h2, b) = load(args[2])
guard w == w2 && h == h2 else { print("size mismatch \(w)x\(h) vs \(w2)x\(h2)"); exit(3) }
let gap = 8
let ow = w * 3 + gap * 2
var out = [UInt8](repeating: 255, count: ow * h * 4)
var bad = [Bool](repeating: false, count: w * h)
for y in 0..<h {
    for x in 0..<w {
        let i = (y * w + x) * 4
        var m = 0
        for c in 0..<3 { m = max(m, abs(Int(a[i + c]) - Int(b[i + c]))) }
        bad[y * w + x] = m > 40
        for (k, src) in [a, b].enumerated() {
            let o = (y * ow + x + k * (w + gap)) * 4
            for c in 0..<4 { out[o + c] = src[i + c] }
        }
        let o = (y * ow + x + 2 * (w + gap)) * 4
        let g = UInt8((Int(a[i]) + Int(a[i + 1]) + Int(a[i + 2])) / 3 / 3 + 170)
        if m > 40 { out[o] = 230; out[o + 1] = 30; out[o + 2] = 30 } else { out[o] = g; out[o + 1] = g; out[o + 2] = g }
        out[o + 3] = 255
    }
}
let ctx = CGContext(data: &out, width: ow, height: h, bitsPerComponent: 8, bytesPerRow: ow * 4,
                    space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
let rep = NSBitmapImageRep(cgImage: ctx.makeImage()!)
try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: args[3]))
var regions: [(String, Int, Int, Int, Int)] = [("all", 0, 0, w, h)]
for spec in args.dropFirst(4) {
    let parts = spec.split(separator: ":")
    let n = parts[1].split(separator: ",").compactMap { Int($0) }
    if parts.count == 2 && n.count == 4 { regions.append((String(parts[0]), n[0], n[1], n[2], n[3])) }
}
for (name, rx, ry, rw, rh) in regions {
    var count = 0, total = 0
    for y in max(0, ry)..<min(h, ry + rh) { for x in max(0, rx)..<min(w, rx + rw) { total += 1; if bad[y * w + x] { count += 1 } } }
    print(String(format: "%-10@ %6.2f%%  (%d of %d px)", name as NSString, total > 0 ? Double(count) * 100 / Double(total) : 0, count, total))
}
