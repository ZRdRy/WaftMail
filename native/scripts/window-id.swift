// Prints the CGWindowID of the first on-screen window owned by a process id.
// Usage: swift window-id.swift <pid>
import CoreGraphics
import Foundation

guard CommandLine.arguments.count > 1, let pid = Int32(CommandLine.arguments[1]) else {
    FileHandle.standardError.write("usage: window-id.swift <pid>\n".data(using: .utf8)!)
    exit(2)
}
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
for info in list {
    if let owner = info[kCGWindowOwnerPID as String] as? Int32, owner == pid,
       let layer = info[kCGWindowLayer as String] as? Int, layer == 0,
       let id = info[kCGWindowNumber as String] as? Int {
        print(id)
        exit(0)
    }
}
exit(1)
