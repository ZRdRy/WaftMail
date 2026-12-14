// Sets the hosted macOS runner's main display to a larger mode for the window tests, for
// .github/workflows/native.yml (only ever run there). The Apple silicon runner's desktop is
// 1024x768, which cannot hold the 1280x820 window system_e2e opens ("frame windowed 0 31 1024
// 674", runs 2 to 7). Only the throwaway runner's display is changed, for its login session.
// Prints the modes the display offers and the mode it ends up with; exits 1 if it is still
// smaller than asked.
//
//   swift scripts/ci/macos-display.swift 1920 1080
import CoreGraphics
import Foundation

let arguments = CommandLine.arguments.dropFirst().compactMap { Int($0) }
let wantWidth = arguments.count > 0 ? arguments[0] : 1920
let wantHeight = arguments.count > 1 ? arguments[1] : 1080

func describe(_ mode: CGDisplayMode) -> String {
    "\(mode.width)x\(mode.height) (\(mode.pixelWidth)x\(mode.pixelHeight) px)"
}
func bigEnough(_ mode: CGDisplayMode) -> Bool {
    mode.width >= wantWidth && mode.height >= wantHeight
}

let display = CGMainDisplayID()
let options = [kCGDisplayShowDuplicateLowResolutionModes: kCFBooleanTrue] as CFDictionary
guard let modes = CGDisplayCopyAllDisplayModes(display, options) as? [CGDisplayMode] else {
    print("the display lists no modes")
    exit(1)
}
print("display modes: " + Set(modes.map(describe)).sorted().joined(separator: ", "))
guard let current = CGDisplayCopyDisplayMode(display) else {
    print("the display has no current mode")
    exit(1)
}
print("before: \(describe(current))")
if bigEnough(current) {
    print("already at least \(wantWidth)x\(wantHeight)")
    exit(0)
}

// The smallest usable mode at least as large as asked for, in points; at 1x where there is one.
let fitting = modes
    .filter { bigEnough($0) && $0.isUsableForDesktopGUI() }
    .sorted { ($0.width * $0.height, $0.pixelWidth) < ($1.width * $1.height, $1.pixelWidth) }
guard let mode = fitting.first else {
    print("no mode of at least \(wantWidth)x\(wantHeight)")
    exit(1)
}
var config: CGDisplayConfigRef?
guard CGBeginDisplayConfiguration(&config) == .success else {
    print("CGBeginDisplayConfiguration failed")
    exit(1)
}
CGConfigureDisplayWithDisplayMode(config, display, mode, nil)
let result = CGCompleteDisplayConfiguration(config, .forSession)
print("set \(describe(mode)): \(result.rawValue)")
Thread.sleep(forTimeInterval: 2)
guard let now = CGDisplayCopyDisplayMode(display) else {
    print("the display has no current mode")
    exit(1)
}
print("after: \(describe(now))")
exit(bigEnough(now) ? 0 : 1)
