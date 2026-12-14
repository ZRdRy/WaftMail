// Prints the pixel colours of a vertical (or horizontal) line in two images side by side,
// one row per pixel where either image changes, to compare where edges fall.
// Usage: ui-scan <a.png> <b.png> v|h <fixed> <from> <to>
// Both images are read colour-matched into sRGB by their PNG profiles (on-screen captures carry
// the display's); WAFT_REF_SPACE=display reads them into the main display's space, as ui-compare.
import Cocoa
let space = ProcessInfo.processInfo.environment["WAFT_REF_SPACE"] == "display"
    ? CGDisplayCopyColorSpace(CGMainDisplayID()) : CGColorSpace(name: CGColorSpace.sRGB)!
func load(_ path: String) -> (Int, [UInt8]) {
    let cg = NSImage(contentsOfFile: path)!.cgImage(forProposedRect: nil, context: nil, hints: nil)!
    var px = [UInt8](repeating: 0, count: cg.width * cg.height * 4)
    let ctx = CGContext(data: &px, width: cg.width, height: cg.height, bitsPerComponent: 8, bytesPerRow: cg.width * 4,
                        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(cg, in: CGRect(x: 0, y: 0, width: cg.width, height: cg.height))
    return (cg.width, px)
}
let a = CommandLine.arguments
let (wa, pa) = load(a[1]), (wb, pb) = load(a[2])
let vertical = a[3] == "v", fixed = Int(a[4])!, from = Int(a[5])!, to = Int(a[6])!
func hex(_ w: Int, _ p: [UInt8], _ i: Int) -> String {
    let (x, y) = vertical ? (fixed, i) : (i, fixed); let o = (y * w + x) * 4
    return String(format: "%02x%02x%02x", p[o], p[o+1], p[o+2])
}
var last = ("", "")
for i in from...to {
    let cur = (hex(wa, pa, i), hex(wb, pb, i))
    if cur != last { print(String(format: "%4d", i), cur.0, cur.1, cur.0 == cur.1 ? "" : "  *"); last = cur }
}
