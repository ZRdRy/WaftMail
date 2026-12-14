// Captures a process's window together with the windows it shows over it (a date field's
// calendar, which is a child window of its own), drawn where they are on screen, as
// webkit-interact's `--region` does for WebKit's: the main window without its shadow, the
// others with theirs.
// Usage: native-windows <pid> <out.png>
// Build: swiftc -O scripts/native-windows.swift -o target/native-windows
import Cocoa

let args = CommandLine.arguments
guard args.count == 3, let pid = Int32(args[1]) else {
    FileHandle.standardError.write("usage: native-windows <pid> <out.png>\n".data(using: .utf8)!)
    exit(2)
}
let out = args[2]

struct Shown { let id: Int; let bounds: CGRect }
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
// Front to back, as the list comes.
var windows: [Shown] = []
for info in list {
    guard let owner = info[kCGWindowOwnerPID as String] as? Int32, owner == pid,
          let id = info[kCGWindowNumber as String] as? Int,
          let b = info[kCGWindowBounds as String] as? [String: Double] else { continue }
    windows.append(Shown(id: id, bounds: CGRect(x: b["X"] ?? 0, y: b["Y"] ?? 0, width: b["Width"] ?? 0, height: b["Height"] ?? 0)))
}
guard let main = windows.max(by: { $0.bounds.width * $0.bounds.height < $1.bounds.width * $1.bounds.height }) else { exit(1) }

func capture(_ args: [String]) {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = args
    try? p.run()
    p.waitUntilExit()
}
func load(_ file: String) -> CGImage? {
    guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: file) as CFURL, nil) else { return nil }
    return CGImageSourceCreateImageAtIndex(source, 0, nil)
}


/// Where a window capture with its shadow turns opaque: the window's top left in the image.
func opaqueOrigin(_ image: CGImage) -> (Int, Int)? {
    let w = image.width, h = image.height
    guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                              space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
          let data = ctx.data else { return nil }
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    let px = data.bindMemory(to: UInt8.self, capacity: w * h * 4)
    // Rows from the top of the image (the context's memory starts at the top row).
    func alpha(_ x: Int, _ y: Int) -> UInt8 { px[(y * w + x) * 4 + 3] }
    guard let top = (0..<h).first(where: { alpha(w / 2, $0) == 255 }),
          let left = (0..<w).first(where: { alpha($0, h / 2) == 255 }) else { return nil }
    return (left, top)
}

let mainFile = out + ".main.png"
capture(["-x", "-o", "-l", String(main.id), mainFile])
defer { try? FileManager.default.removeItem(atPath: mainFile) }
guard let base = load(mainFile) else { exit(5) }
let scale = CGFloat(base.width) / main.bounds.width
let size = CGSize(width: base.width, height: base.height)
guard let context = CGContext(data: nil, width: base.width, height: base.height, bitsPerComponent: 8, bytesPerRow: 0,
                              space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
else { exit(5) }
context.draw(base, in: CGRect(origin: .zero, size: size))
// Back to front over the main window.
for w in windows.reversed() where w.id != main.id && w.bounds.intersects(main.bounds) {
    let file = out + ".window\(w.id).png"
    capture(["-x", "-l", String(w.id), file])
    defer { if ProcessInfo.processInfo.environment["WAFT_KEEP_WINDOWS"] == nil { try? FileManager.default.removeItem(atPath: file) } }
    guard let image = load(file) else { continue }
    // The window in the main window's pixels, CoreGraphics' origin at the bottom left.
    let r = CGRect(x: (w.bounds.minX - main.bounds.minX) * scale, y: (main.bounds.maxY - w.bounds.maxY) * scale,
                   width: w.bounds.width * scale, height: w.bounds.height * scale)
    var part = image
    var place = r
    // A child window comes back as its parent's window, drawn with its shadow (and the
    // parent's own shadow round it) over the parent as it was a moment before. The parent's
    // frame is where the image turns opaque; the child's part is taken with its shadow at its
    // sides and below it (32pt), from its top edge down, as webkit-interact's `--region` takes
    // WebKit's.
    if image.width >= base.width, image.height >= base.height, let (left, top) = opaqueOrigin(image) {
        let margin = 32 * scale
        let wide = CGRect(x: r.minX - margin, y: r.minY - margin, width: r.width + 2 * margin, height: r.height + margin)
            .intersection(CGRect(origin: .zero, size: size))
        // `wide` in the image's pixels, from its top left.
        let cut = CGRect(x: CGFloat(left) + wide.minX, y: CGFloat(top) + (size.height - wide.maxY), width: wide.width, height: wide.height)
        if let piece = image.cropping(to: cut) {
            part = piece
            place = wide
        }
    }
    context.draw(part, in: place)
    print("[window] origin \(String(describing: opaqueOrigin(image))) #\(w.id) \(Int(w.bounds.minX - main.bounds.minX)),\(Int(w.bounds.minY - main.bounds.minY)) \(Int(w.bounds.width))x\(Int(w.bounds.height)) image \(image.width)x\(image.height)")
}
guard let image = context.makeImage(),
      let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: out) as CFURL, "public.png" as CFString, 1, nil) else { exit(5) }
CGImageDestinationAddImage(dest, image, nil)
CGImageDestinationFinalize(dest)
