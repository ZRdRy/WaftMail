// Prints the CGWindowID of the on-screen window of a process id that is <width> points wide
// (the compose window, 720, beside the 1280-wide main window).
// Usage: swift window-id-size.swift <pid> <width>
import CoreGraphics
import Foundation

guard CommandLine.arguments.count > 2, let pid = Int32(CommandLine.arguments[1]),
      let width = Double(CommandLine.arguments[2]) else {
    FileHandle.standardError.write("usage: window-id-size.swift <pid> <width>\n".data(using: .utf8)!)
    exit(2)
}
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
for info in list {
    if let owner = info[kCGWindowOwnerPID as String] as? Int32, owner == pid,
       let layer = info[kCGWindowLayer as String] as? Int, layer == 0,
       let bounds = info[kCGWindowBounds as String] as? [String: Any],
       let w = bounds["Width"] as? Double, abs(w - width) < 0.5,
       let id = info[kCGWindowNumber as String] as? Int {
        print(id)
        exit(0)
    }
}
exit(1)
