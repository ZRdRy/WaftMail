// Prints, for each rect, the bounding box of "ink" pixels (luminance below the rect's
// background by more than 60) in each given image, to compare where elements sit.
// Usage: ui-bbox <a.png> <b.png> name:x,y,w,h ...
// Both images are read colour-matched into sRGB by their PNG profiles (on-screen captures carry
// the display's); WAFT_REF_SPACE=display reads them into the main display's space, as ui-compare.
import Cocoa
let space = ProcessInfo.processInfo.environment["WAFT_REF_SPACE"] == "display"
    ? CGDisplayCopyColorSpace(CGMainDisplayID()) : CGColorSpace(name: CGColorSpace.sRGB)!

func load(_ path: String) -> (Int, Int, [UInt8]) {
    let cg = NSImage(contentsOfFile: path)!.cgImage(forProposedRect: nil, context: nil, hints: nil)!
    let w = cg.width, h = cg.height
    var px = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
    return (w, h, px)
}
let args = CommandLine.arguments
let images = [load(args[1]), load(args[2])]
for spec in args.dropFirst(3) {
    let parts = spec.split(separator: ":"); let n = parts[1].split(separator: ",").compactMap { Int($0) }
    var line = String(parts[0]).padding(toLength: 12, withPad: " ", startingAt: 0)
    for (w, _, px) in images {
        func lum(_ x: Int, _ y: Int) -> Int { let i = (y * w + x) * 4; return (Int(px[i]) * 3 + Int(px[i+1]) * 6 + Int(px[i+2])) / 10 }
        let bg = lum(n[0], n[1])
        var x0 = Int.max, y0 = Int.max, x1 = -1, y1 = -1
        for y in n[1]..<(n[1]+n[3]) { for x in n[0]..<(n[0]+n[2]) where abs(lum(x, y) - bg) > 60 { x0 = min(x0, x); y0 = min(y0, y); x1 = max(x1, x); y1 = max(y1, y) } }
        line += x1 < 0 ? "   (none)            " : String(format: "  x %4d-%4d y %4d-%4d", x0, x1, y0, y1)
    }
    print(line)
}
