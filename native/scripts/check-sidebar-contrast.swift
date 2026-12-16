// Regression check for the *composited* macOS sidebar. --backdrop and single-window
// captures hide changes caused by other windows. Run on an unobstructed test desktop:
//   swift scripts/check-sidebar-contrast.swift "/path/to/Waft Native.app" /path/to/release/examples/seed
// Uses only fresh sample mailboxes. Requires screen recording permission.
import AppKit

enum Failure: Error { case usage, seed, noWindow, obscured, capture, unreadable }
let files = FileManager.default
let args = CommandLine.arguments
let scratch = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)

func pauseUI(_ seconds: Double) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func windows() -> [[String: Any]] {
    let info = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], 0)
    return (info as? [[String: Any]] ?? []).filter { $0[kCGWindowLayer as String] as? Int == 0 }
}

func bounds(_ info: [String: Any]) -> CGRect {
    CGRect(dictionaryRepresentation: info[kCGWindowBounds as String] as! CFDictionary) ?? .zero
}

func capture(_ frame: CGRect, dark: Bool, behind: String) throws {
    let png = scratch.appendingPathComponent("sidebar.png")
    defer { try? files.removeItem(at: png) }
    let shot = Process()
    shot.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    shot.arguments = ["-x", "-R\(Int(frame.minX)),\(Int(frame.minY)),220,820", png.path]
    try shot.run()
    shot.waitUntilExit()
    guard shot.terminationStatus == 0, let image = NSBitmapImageRep(data: try Data(contentsOf: png)),
          image.pixelsWide % 220 == 0, image.pixelsHigh == 820 * (image.pixelsWide / 220) else { throw Failure.capture }
    let scale = image.pixelsWide / 220
    func luminance(_ x: Int, _ y: Int) -> Double {
        let pixel = image.colorAt(x: x, y: y)!.usingColorSpace(.sRGB)!
        let linear = [pixel.redComponent, pixel.greenComponent, pixel.blueComponent].map { c -> Double in
            let v = Double(c)
            return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    }
    // Use the strongest glyph pixels within each fixed Chinese fixture label. Edges
    // are antialiased. The inbox count has its own selected-row background.
    var readable = true
    for (label, x, y, w, h, minRatio) in [
        ("folder", 45, 142, 58, 18, 4.5), ("icon", 20, 142, 16, 18, 3.0),
        ("count", 185, 108, 19, 21, 4.5), ("section", 35, 421, 75, 19, 4.5), ("accounts", 44, 77, 49, 15, 4.5)
    ] {
        let bg = luminance(150 * scale, (y + h / 2) * scale)
        var ratio = 1.0
        for j in y * scale ..< (y + h) * scale {
            for i in x * scale ..< (x + w) * scale {
                let fg = luminance(i, j)
                ratio = max(ratio, dark ? (fg + 0.05) / (bg + 0.05) : (bg + 0.05) / (fg + 0.05))
            }
        }
        print(dark ? "dark" : "light", behind, label, String(format: "%.2f", ratio))
        if ratio < minRatio { readable = false }
    }
    if !readable { throw Failure.unreadable }
}

func check(_ executable: URL, theme: String) throws {
    let data = scratch.appendingPathComponent(theme)
    let seed = Process()
    seed.executableURL = URL(fileURLWithPath: args[2])
    seed.arguments = [data.path]
    seed.standardOutput = FileHandle.nullDevice
    try seed.run()
    seed.waitUntilExit()
    guard seed.terminationStatus == 0 else { throw Failure.seed }
    let child = Process()
    child.executableURL = executable
    child.arguments = ["--data-dir", data.path, "--lang", "zh-CN", "--theme", theme, "--size", "1280x820"]
    try child.run()
    defer { if child.isRunning { child.terminate(); child.waitUntilExit() } }
    let pid = child.processIdentifier
    func client() -> [String: Any]? {
        windows().first { $0[kCGWindowOwnerPID as String] as? Int32 == pid && bounds($0).size == CGSize(width: 1280, height: 820) }
    }
    let deadline = Date().addingTimeInterval(15)
    while child.isRunning && client() == nil && Date() < deadline { pauseUI(0.1) }
    guard let info = client(), let id = info[kCGWindowNumber as String] as? Int else { throw Failure.noWindow }
    let r = bounds(info)
    let frame = NSRect(x: r.minX, y: NSScreen.screens[0].frame.maxY - r.maxY, width: r.width, height: r.height)
    let plate = NSWindow(contentRect: frame.insetBy(dx: -10, dy: -10), styleMask: .borderless, backing: .buffered, defer: false)
    plate.ignoresMouseEvents = true
    plate.hasShadow = false
    plate.orderFrontRegardless()
    defer { plate.orderOut(nil) }
    NSRunningApplication(processIdentifier: pid)?.activate(options: [])
    for (name, color) in [("white", NSColor.white), ("black", NSColor.black)] {
        plate.backgroundColor = color
        plate.order(.below, relativeTo: id)
        pauseUI(name == "white" ? 1.8 : 0.65)
        let order = windows().filter { bounds($0).intersects(r) }.compactMap { $0[kCGWindowNumber as String] as? Int }
        guard Array(order.prefix(2)) == [id, plate.windowNumber], client().map(bounds) == r else { throw Failure.obscured }
        try capture(r, dark: theme == "dark", behind: name)
    }
}

do {
    guard args.count == 3, let bundle = Bundle(path: args[1]), bundle.bundleIdentifier == "app.waft.native",
          let executable = bundle.executableURL else { throw Failure.usage }
    try files.createDirectory(at: scratch, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
    defer { try? files.removeItem(at: scratch) }
    NSApplication.shared.setActivationPolicy(.accessory)
    try check(executable, theme: "dark")
    try check(executable, theme: "light")
} catch {
    print("Sidebar check failed", error)
    exit(1)
}
