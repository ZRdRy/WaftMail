// Lists the windows on screen, front to back: order, owner pid, owner name, layer, alpha and
// bounds, one CSV line each. stallwatch.py records it during a stall, to see whether another
// window covered the client's (GPUI stops drawing a window macOS reports as not visible).
// Window titles are not read (they need the screen-recording permission).
//
//   swiftc -O -o windows windows.swift && ./windows
import CoreGraphics
import Foundation

let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
let list = (CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]]) ?? []
print("order,pid,owner,layer,alpha,x,y,width,height,window")
for (order, info) in list.enumerated() {
    let pid = info[kCGWindowOwnerPID as String] as? Int ?? -1
    let owner = (info[kCGWindowOwnerName as String] as? String ?? "").replacingOccurrences(of: ",", with: " ")
    let layer = info[kCGWindowLayer as String] as? Int ?? 0
    let alpha = info[kCGWindowAlpha as String] as? Double ?? 1
    let number = info[kCGWindowNumber as String] as? Int ?? 0
    let b = info[kCGWindowBounds as String] as? [String: Double] ?? [:]
    print("\(order),\(pid),\(owner),\(layer),\(alpha),\(Int(b["X"] ?? 0)),\(Int(b["Y"] ?? 0)),\(Int(b["Width"] ?? 0)),\(Int(b["Height"] ?? 0)),\(number)")
}
