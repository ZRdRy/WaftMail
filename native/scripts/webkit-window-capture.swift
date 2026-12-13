// Captures a page as the system WebKit shows it in a window on screen. `takeSnapshot` (and so
// ui-snapshot and webkit-snapshot) paints the page in software and leaves out what Core
// Animation draws when it composites the window, such as `backdrop-filter`; this captures the
// composited window with `screencapture -l` instead.
//
// The window is borderless, without a shadow, at the top left of the main display, so it shows
// briefly on screen. `--zoom N` sets WKWebView's page zoom and makes the window N times larger,
// which lays the page out as at N× on a display that is only 1× (CSS lengths, filter radii and
// text are scaled by N in device pixels).
//
// Usage: webkit-window-capture <in.html> <out.png> <width> <height> [--zoom N] [--dark] [--wait S] [--srgb]
// Build: swiftc -O scripts/webkit-window-capture.swift -o target/webkit-window-capture
import Cocoa
import WebKit

let args = CommandLine.arguments
if args.count < 5 || Double(args[3]) == nil || Double(args[4]) == nil {
    FileHandle.standardError.write("usage: webkit-window-capture <in.html> <out.png> <width> <height> [--zoom N] [--dark] [--wait S] [--srgb]\n".data(using: .utf8)!)
    exit(2)
}
func option(_ name: String) -> Double? {
    guard let i = args.firstIndex(of: name), i + 1 < args.count else { return nil }
    return Double(args[i + 1])
}
let width = Double(args[3])!
let height = Double(args[4])!
let input = URL(fileURLWithPath: args[1])
let output = args[2]
let zoom = option("--zoom") ?? 1
let settle = option("--wait") ?? 1.0
let dark = args.contains("--dark")

let app = NSApplication.shared
app.setActivationPolicy(.accessory)

final class Capturer: NSObject, WKNavigationDelegate {
    let web: WKWebView
    let window: NSWindow

    override init() {
        let size = NSSize(width: width * zoom, height: height * zoom)
        let screen = NSScreen.main!.visibleFrame
        let frame = NSRect(x: screen.minX, y: screen.maxY - size.height, width: size.width, height: size.height)
        web = WKWebView(frame: NSRect(origin: .zero, size: size), configuration: WKWebViewConfiguration())
        web.pageZoom = zoom
        window = NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.hasShadow = false
        // `--srgb`: the window's backing store in sRGB rather than the display's space (the
        // default, as the app's windows have it).
        if args.contains("--srgb") { window.colorSpace = .sRGB }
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
        window.orderFrontRegardless()
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { poll() }

    func poll() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
            self.web.evaluateJavaScript("window.__waftReady === true") { value, _ in
                guard (value as? Bool) == true else { self.poll(); return }
                if let expr = ProcessInfo.processInfo.environment["WAFT_UI_EVAL"] {
                    self.web.evaluateJavaScript(expr) { result, error in
                        print(result.map { "\($0)" } ?? "error: \(String(describing: error))")
                    }
                }
                // Core Animation applies backdrop filters a frame or more after the page paints.
                DispatchQueue.main.asyncAfter(deadline: .now() + settle) { self.capture() }
            }
        }
    }

    func capture() {
        let task = Process()
        task.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        task.arguments = ["-x", "-o", "-l", String(window.windowNumber), output]
        do { try task.run() } catch { exit(4) }
        task.waitUntilExit()
        exit(task.terminationStatus == 0 ? 0 : 5)
    }
}

let capturer = Capturer()
capturer.start()
DispatchQueue.main.asyncAfter(deadline: .now() + 40) { FileHandle.standardError.write("timeout\n".data(using: .utf8)!); exit(6) }
app.run()
