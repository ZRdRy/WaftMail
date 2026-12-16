// Shows a page in the system WebKit in a key window on screen and acts on it as a person would,
// for references that need real input: WebKit opens a datalist's suggestions only for typing
// or a click on its list button (not for a value set by script), and draws them in a window of
// its own, which `--region` captures with the page. Like webkit-window-capture, the window is
// borderless, without a shadow, at the top left of the main display; this one also takes the
// keyboard while it runs.
//
// Usage: webkit-interact <in.html> <width> <height> [--dark] step...
// Steps, run in order once the page says `window.__waftReady`:
//   --wait S          let S seconds pass
//   --js EXPR         evaluate EXPR; prints `[js] <result>` (JSON.stringify it for objects)
//   --type TEXT       type TEXT into the focused element, a key press per character
//   --key NAME        press down, up, enter, escape, tab, shift-tab or backspace (⌘ keys need a menu this
//                     tool hasn't; select text with --js "….select()")
//   --click X,Y       click at page coordinates (CSS px from the top left)
//   --click-top X,Y   click there in whichever of the tool's windows is on top at that point
//                     (WebKit's own, such as a date field's calendar, or else the page's)
//   --move X,Y        move the pointer there (what it hovers), without a click
//   --down X,Y        press the button there and hold it (what is `:active`); --up X,Y lets go
//   --shot OUT.png    capture the page's window (`screencapture -l`)
//   --region OUT.png  capture the page's window with WebKit's own windows over it (each
//                     captured alone and drawn where it is; prints those other windows' frames)
// Build: swiftc -O scripts/webkit-interact.swift -o target/webkit-interact
import Cocoa
import WebKit

let args = CommandLine.arguments
if args.count < 4 || Double(args[2]) == nil || Double(args[3]) == nil {
    FileHandle.standardError.write("usage: webkit-interact <in.html> <width> <height> [--dark] step...\n".data(using: .utf8)!)
    exit(2)
}
let width = Double(args[2])!
let height = Double(args[3])!
let input = URL(fileURLWithPath: args[1])
let dark = args.contains("--dark")

enum Step {
    case wait(Double), js(String), type(String), key(String), click(Double, Double), clickTop(Double, Double), move(Double, Double), down(Double, Double), up(Double, Double), shot(String), region(String)
}
var steps: [Step] = []
var i = 4
while i < args.count {
    let name = args[i]
    let value = i + 1 < args.count ? args[i + 1] : ""
    switch name {
    case "--dark": i += 1; continue
    case "--wait": steps.append(.wait(Double(value) ?? 0))
    case "--js": steps.append(.js(value))
    case "--type": steps.append(.type(value))
    case "--key": steps.append(.key(value))
    case "--click":
        let xy = value.split(separator: ",").compactMap { Double($0) }
        guard xy.count == 2 else { FileHandle.standardError.write("--click X,Y\n".data(using: .utf8)!); exit(2) }
        steps.append(.click(xy[0], xy[1]))
    case "--click-top":
        let xy = value.split(separator: ",").compactMap { Double($0) }
        guard xy.count == 2 else { FileHandle.standardError.write("--click-top X,Y\n".data(using: .utf8)!); exit(2) }
        steps.append(.clickTop(xy[0], xy[1]))
    case "--move":
        let xy = value.split(separator: ",").compactMap { Double($0) }
        guard xy.count == 2 else { FileHandle.standardError.write("--move X,Y\n".data(using: .utf8)!); exit(2) }
        steps.append(.move(xy[0], xy[1]))
    case "--down", "--up":
        let xy = value.split(separator: ",").compactMap { Double($0) }
        guard xy.count == 2 else { FileHandle.standardError.write("\(name) X,Y\n".data(using: .utf8)!); exit(2) }
        steps.append(name == "--down" ? .down(xy[0], xy[1]) : .up(xy[0], xy[1]))
    case "--shot": steps.append(.shot(value))
    case "--region": steps.append(.region(value))
    default: FileHandle.standardError.write("unknown step \(name)\n".data(using: .utf8)!); exit(2)
    }
    i += 2
}

/// A borderless window that can take the keyboard.
final class KeyWindow: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
// WebKit's own windows (a datalist's suggestions) take the app's appearance, not the page
// window's: both follow --dark rather than the system's.
app.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)

final class Driver: NSObject, WKNavigationDelegate {
    let web: WKWebView
    let window: KeyWindow

    override init() {
        let size = NSSize(width: width, height: height)
        let screen = NSScreen.main!.visibleFrame
        let frame = NSRect(x: screen.minX, y: screen.maxY - size.height, width: size.width, height: size.height)
        web = WKWebView(frame: NSRect(origin: .zero, size: size), configuration: WKWebViewConfiguration())
        window = KeyWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.hasShadow = false
        window.level = .floating
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.backgroundColor = dark ? .black : .white
        window.contentView = web
        super.init()
        web.navigationDelegate = self
    }

    func start() {
        guard let html = try? String(contentsOf: input, encoding: .utf8) else { exit(3) }
        web.loadHTMLString(html, baseURL: URL(string: "http://localhost/"))
        app.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(web)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { poll() }

    func poll() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
            self.web.evaluateJavaScript("window.__waftReady === true") { value, _ in
                guard (value as? Bool) == true else { self.poll(); return }
                self.run(0)
            }
        }
    }

    func run(_ index: Int) {
        guard index < steps.count else { exit(0) }
        let next = { DispatchQueue.main.async { self.run(index + 1) } }
        switch steps[index] {
        case .wait(let s):
            DispatchQueue.main.asyncAfter(deadline: .now() + s) { self.run(index + 1) }
        case .js(let expr):
            web.evaluateJavaScript(expr) { result, error in
                if let error { print("[js] error: \(error)") } else { print("[js] \(result.map { "\($0)" } ?? "null")") }
                fflush(stdout)
                next()
            }
        case .type(let text):
            for ch in text { press(String(ch), keyCode: 0) }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.run(index + 1) }
        case .key(let name):
            let keys: [String: (String, UInt16, NSEvent.ModifierFlags)] = [
                "down": (String(UnicodeScalar(NSDownArrowFunctionKey)!), 125, [.numericPad, .function]),
                "up": (String(UnicodeScalar(NSUpArrowFunctionKey)!), 126, [.numericPad, .function]),
                "left": (String(UnicodeScalar(NSLeftArrowFunctionKey)!), 123, [.numericPad, .function]),
                "right": (String(UnicodeScalar(NSRightArrowFunctionKey)!), 124, [.numericPad, .function]),
                "enter": ("\r", 36, []),
                "escape": ("\u{1b}", 53, []),
                "tab": ("\t", 48, []),
                // AppKit's Shift+Tab: the back-tab character with Shift down.
                "shift-tab": ("\u{19}", 48, [.shift]),
                "backspace": ("\u{7f}", 51, []),
            ]
            guard let (chars, code, flags) = keys[name] else { FileHandle.standardError.write("unknown key \(name)\n".data(using: .utf8)!); exit(2) }
            press(chars, keyCode: code, flags: flags)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.run(index + 1) }
        case .click(let x, let y):
            let point = NSPoint(x: x, y: height - y)
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                               windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)!
                window.sendEvent(event)
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.run(index + 1) }
        case .clickTop(let x, let y):
            // The point on screen, then the frontmost of this tool's windows that holds it.
            let f = window.frame
            let screenPoint = NSPoint(x: f.minX + x, y: f.maxY - y)
            // WebKit's windows are the page window's children (or, failing that, any other of the
            // app's visible windows there).
            let others = (window.childWindows ?? []) + app.windows.filter { $0 !== window }
            let target = others.first { $0.isVisible && $0.frame.contains(screenPoint) } ?? window
            let point = NSPoint(x: screenPoint.x - target.frame.minX, y: screenPoint.y - target.frame.minY)
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                               windowNumber: target.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)!
                target.sendEvent(event)
            }
            print("[click] \(type(of: target)) at \(Int(point.x)),\(Int(target.frame.height - point.y))"); fflush(stdout)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.run(index + 1) }
        case .move(let x, let y):
            refocus()
            let event = NSEvent.mouseEvent(with: .mouseMoved, location: NSPoint(x: x, y: height - y), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                           windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 0, pressure: 0)!
            // WebKit drops a mouse move handed to `mouseMoved:` that the system didn't send (no
            // hover, no mousemove); its testing hook delivers it as the system's would.
            let simulate = NSSelectorFromString("_simulateMouseMove:")
            if web.responds(to: simulate) { web.perform(simulate, with: event) } else { web.mouseMoved(with: event) }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.run(index + 1) }
        case .down(let x, let y), .up(let x, let y):
            refocus()
            let down: Bool
            if case .down = steps[index] { down = true } else { down = false }
            let event = NSEvent.mouseEvent(with: down ? .leftMouseDown : .leftMouseUp, location: NSPoint(x: x, y: height - y), modifierFlags: [],
                                           timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                                           eventNumber: 0, clickCount: 1, pressure: down ? 1 : 0)!
            window.sendEvent(event)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.run(index + 1) }
        case .shot(let out):
            capture(["-x", "-o", "-l", String(window.windowNumber), out])
            next()
        case .region(let out):
            // `screencapture -R` and display captures don't show this tool's windows here; each
            // of its visible windows (the page's, WebKit's suggestions…) is captured on its own
            // and drawn where it is on screen, in the page window's frame.
            let f = window.frame
            let scale = window.backingScaleFactor
            let size = CGSize(width: f.width * scale, height: f.height * scale)
            guard let context = CGContext(data: nil, width: Int(size.width), height: Int(size.height), bitsPerComponent: 8, bytesPerRow: 0,
                                          space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            else { exit(5) }
            let shown = [window] + app.windows.filter { $0 !== window && $0.isVisible && $0.frame.intersects(f) }
                .sorted { $0.level.rawValue < $1.level.rawValue || ($0.level == $1.level && $0.orderedIndex > $1.orderedIndex) }
            for (n, w) in shown.enumerated() {
                let file = out + ".window\(n).png"
                // The page's window without its shadow (it has none); WebKit's windows with
                // theirs, as on screen.
                capture(w === window ? ["-x", "-o", "-l", String(w.windowNumber), file] : ["-x", "-l", String(w.windowNumber), file])
                defer { if ProcessInfo.processInfo.environment["WAFT_KEEP_WINDOWS"] == nil { try? FileManager.default.removeItem(atPath: file) } }
                guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: file) as CFURL, nil),
                      let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else { continue }
                // CoreGraphics' origin is at the bottom left, as the window frames'.
                let r = w.frame
                var place = CGRect(x: (r.minX - f.minX) * scale, y: (r.minY - f.minY) * scale, width: r.width * scale, height: r.height * scale)
                // A child window (WebKit's suggestions) comes back at its parent's size, drawn
                // with its shadow over the page as it was a moment before. Its part is taken with
                // the shadow at its sides and below it (32px), from its top edge down, so the
                // page above it stays as the page's own capture has it (the field's focus ring).
                var part = image
                if w !== window, image.width == Int(size.width), image.height == Int(size.height) {
                    let margin = 32 * scale
                    let wide = CGRect(x: place.minX - margin, y: place.minY - margin, width: place.width + 2 * margin, height: place.height + margin)
                        .intersection(CGRect(origin: .zero, size: size))
                    if let cut = image.cropping(to: CGRect(x: wide.minX, y: size.height - wide.maxY, width: wide.width, height: wide.height)) {
                        part = cut
                        place = wide
                    }
                }
                context.draw(part, in: place)
                if w !== window { print("[region] \(type(of: w)) #\(w.windowNumber) (page #\(window.windowNumber)) \(Int(r.minX - f.minX)),\(Int(f.maxY - r.maxY)) \(Int(r.width))x\(Int(r.height)) image \(image.width)x\(image.height)"); fflush(stdout) }
            }
            guard let cut = context.makeImage(),
                  let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: out) as CFURL, "public.png" as CFString, 1, nil)
            else { exit(5) }
            CGImageDestinationAddImage(dest, cut, nil)
            CGImageDestinationFinalize(dest)
            window.makeKeyAndOrderFront(nil)
            next()
        }
    }

    /// Takes the keyboard back if another app's window took it: WebKit only acts on the
    /// pointer (hover, presses) in the key window of the active app.
    func refocus() {
        guard !window.isKeyWindow || !app.isActive else { return }
        app.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
    }

    func press(_ chars: String, keyCode: UInt16, flags: NSEvent.ModifierFlags = []) {
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            let event = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
                                         windowNumber: window.windowNumber, context: nil, characters: chars,
                                         charactersIgnoringModifiers: chars, isARepeat: false, keyCode: keyCode)!
            window.sendEvent(event)
        }
    }

    func capture(_ arguments: [String]) {
        let task = Process()
        task.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        task.arguments = arguments
        do { try task.run() } catch { exit(4) }
        task.waitUntilExit()
        if task.terminationStatus != 0 { exit(5) }
    }
}

let driver = Driver()
driver.start()
DispatchQueue.main.asyncAfter(deadline: .now() + 90) { FileHandle.standardError.write("timeout\n".data(using: .utf8)!); exit(6) }
app.run()
