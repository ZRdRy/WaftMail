// Finer comparison of two renders of the welcome scene than ui-compare's single threshold:
// per region, the share of pixels whose largest channel difference (premultiplied RGBA, 0-255)
// exceeds 40 (ui-compare's measure), 8, 2 and 0, the largest difference and the mean.
//
// Build: swiftc -O native/scripts/intro-diff.swift -o native/target/intro-diff
// Usage: intro-diff <reference.png> <other.png> [name:x,y,w,h ...]
import Cocoa

func load(_ path: String) -> (Int, Int, [UInt8]) {
    guard let image = NSImage(contentsOfFile: path),
          let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
        FileHandle.standardError.write("cannot read \(path)\n".data(using: .utf8)!); exit(2)
    }
    let w = cg.width, h = cg.height
    var px = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                        space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
    return (w, h, px)
}

let args = CommandLine.arguments
guard args.count >= 3 else { print("usage: intro-diff <ref> <other> [name:x,y,w,h ...]"); exit(2) }
let (w, h, a) = load(args[1])
let (w2, h2, b) = load(args[2])
guard w == w2 && h == h2 else { print("size mismatch \(w)x\(h) vs \(w2)x\(h2)"); exit(3) }
var regions: [(String, Int, Int, Int, Int)] = [("all", 0, 0, w, h)]
for spec in args.dropFirst(3) {
    let parts = spec.split(separator: ":")
    let n = parts.count == 2 ? parts[1].split(separator: ",").compactMap { Int($0) } : []
    if n.count == 4 { regions.append((String(parts[0]), n[0], n[1], n[2], n[3])) }
}
for (name, rx, ry, rw, rh) in regions {
    var over40 = 0, over8 = 0, over2 = 0, over0 = 0, total = 0, largest = 0, sum = 0
    for y in max(0, ry)..<min(h, ry + rh) {
        for x in max(0, rx)..<min(w, rx + rw) {
            let i = (y * w + x) * 4
            var m = 0
            for c in 0..<4 { m = max(m, abs(Int(a[i + c]) - Int(b[i + c]))) }
            total += 1; sum += m; largest = max(largest, m)
            if m > 40 { over40 += 1 }
            if m > 8 { over8 += 1 }
            if m > 2 { over2 += 1 }
            if m > 0 { over0 += 1 }
        }
    }
    let share = { (n: Int) in total > 0 ? Double(n) * 100 / Double(total) : 0 }
    print(String(format: "%-8@ >40 %6.3f%%  >8 %6.3f%%  >2 %6.3f%%  >0 %6.3f%%  max %3d  mean %.4f",
                 name as NSString, share(over40), share(over8), share(over2), share(over0), largest, total > 0 ? Double(sum) / Double(total) : 0))
}
