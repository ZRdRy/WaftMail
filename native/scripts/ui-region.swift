// Cuts one region out of a ui-compare image (reference | new | diff, side by side) and
// stacks the three versions vertically, optionally scaled up, to look at a detail.
// Usage: ui-region <compare.png> <out.png> <panel-width> x,y,w,h [scale]
import Cocoa
let a = CommandLine.arguments
let src = NSImage(contentsOfFile: a[1])!.cgImage(forProposedRect: nil, context: nil, hints: nil)!
let panel = Int(a[3])!, r = a[4].split(separator: ",").map { Int($0)! }, k = a.count > 5 ? Int(a[5])! : 1
let gap = 8 // ui-compare puts 8px between panels
let w = r[2] * k, h = (r[3] * 3 + 8) * k
let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
ctx.interpolationQuality = .none
ctx.setFillColor(red: 0.5, green: 0.5, blue: 0.5, alpha: 1); ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
for i in 0..<3 {
    let crop = src.cropping(to: CGRect(x: i * (panel + gap) + r[0], y: r[1], width: r[2], height: r[3]))!
    let top = (r[3] + 4) * i * k
    ctx.draw(crop, in: CGRect(x: 0, y: h - top - r[3] * k, width: r[2] * k, height: r[3] * k))
}
try! NSBitmapImageRep(cgImage: ctx.makeImage()!).representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: a[2]))
