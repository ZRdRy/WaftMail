// Captures a whole-window page (the React reference UI) in the system WKWebView at a fixed
// window size, after the page sets `window.__waftReady = true`.
//
// Usage: ui-snapshot <in.html> <out.png> <width> <height> [scale] [--dark] [--hidpi]
//
// Without --hidpi a scale above 1 paints the 1x page larger (devicePixelRatio stays 1, so a
// 0.5px border is snapped to one CSS pixel and drawn two device pixels wide). With --hidpi the
// web view's device scale factor is set to the scale (WKWebView's `_setOverrideDeviceScaleFactor:`,
// as WebKit's own test runner does on 1x screens), so the page is laid out, snapped and its text
// rasterised as on a Retina screen (devicePixelRatio 2, `-webkit-min-device-pixel-ratio: 2`
// matches, 0.5px borders are one device pixel), and the snapshot is taken at that resolution.
import Cocoa
import WebKit

let args = CommandLine.arguments
if args.count < 5 || Double(args[3]) == nil || Double(args[4]) == nil {
    FileHandle.standardError.write("usage: ui-snapshot <in.html> <out.png> <width> <height> [scale] [--dark]\n".data(using: .utf8)!)
    exit(2)
}
let width: Double = Double(args[3]) ?? 1280
let height: Double = Double(args[4]) ?? 820
let input = URL(fileURLWithPath: args[1])
let output = URL(fileURLWithPath: args[2])
let scale = args.count > 5 ? Double(args[5]) ?? 1 : 1
let dark = args.contains("--dark")
let hidpi = args.contains("--hidpi")

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

final class Snapshotter: NSObject, WKNavigationDelegate {
    let web: WKWebView
    let window: NSWindow

    override init() {
        let config = WKWebViewConfiguration()
        web = WKWebView(frame: NSRect(x: 0, y: 0, width: width, height: height), configuration: config)
        web.setValue(false, forKey: "drawsBackground")
        window = NSWindow(contentRect: NSRect(x: -12000, y: -12000, width: width, height: height),
                          styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        // Stands in for the main window's vibrancy, so the translucent sidebar has the same
        // backdrop in both captures.
        window.backgroundColor = dark ? NSColor(srgbRed: 0x1e/255.0, green: 0x1f/255.0, blue: 0x24/255.0, alpha: 1)
                                      : NSColor(srgbRed: 0xe4/255.0, green: 0xe6/255.0, blue: 0xea/255.0, alpha: 1)
        window.contentView = web
        // The window is off screen; without this WebKit treats the page as hidden and pauses
        // animation frames and CSS transitions, leaving them at their start values.
        if hidpi {
            let setter = Selector(("_setOverrideDeviceScaleFactor:"))
            guard web.responds(to: setter) else {
                FileHandle.standardError.write("this WebKit has no _setOverrideDeviceScaleFactor:\n".data(using: .utf8)!)
                exit(7)
            }
            typealias SetScale = @convention(c) (AnyObject, Selector, CGFloat) -> Void
            unsafeBitCast(web.method(for: setter), to: SetScale.self)(web, setter, CGFloat(scale))
        }
        let occlusion = Selector(("_setWindowOcclusionDetectionEnabled:"))
        if web.responds(to: occlusion) { web.perform(occlusion, with: false) }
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
                // WAFT_UI_EVAL: an expression to print before capturing, for debugging layout.
                if let expr = ProcessInfo.processInfo.environment["WAFT_UI_EVAL"] {
                    self.web.evaluateJavaScript(expr) { result, error in
                        print(result.map { "\($0)" } ?? "error: \(String(describing: error))")
                        self.snapshot()
                    }
                } else { self.snapshot() }
            }
        }
    }

    func snapshot() {
        let cfg = WKSnapshotConfiguration()
        cfg.rect = NSRect(x: 0, y: 0, width: width, height: height)
        // The snapshot's pixels are its width times the view's device scale factor.
        cfg.snapshotWidth = NSNumber(value: hidpi ? width : width * scale / (NSScreen.main?.backingScaleFactor ?? 1.0))
        cfg.afterScreenUpdates = true
        web.takeSnapshot(with: cfg) { image, error in
            guard let image, let tiff = image.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff) else {
                FileHandle.standardError.write("snapshot failed: \(String(describing: error))\n".data(using: .utf8)!)
                exit(4)
            }
            let pw = Int((width * scale).rounded()), ph = Int((height * scale).rounded())
            guard let out = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pw, pixelsHigh: ph, bitsPerSample: 8,
                                             samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                             colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { exit(5) }
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: out)
            self.window.backgroundColor.setFill()
            NSRect(x: 0, y: 0, width: pw, height: ph).fill()
            rep.draw(in: NSRect(x: 0, y: 0, width: pw, height: ph), from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            NSGraphicsContext.restoreGraphicsState()
            try? out.representation(using: .png, properties: [:])?.write(to: output)
            exit(0)
        }
    }
}

let snapshotter = Snapshotter()
snapshotter.start()
DispatchQueue.main.asyncAfter(deadline: .now() + 40) { FileHandle.standardError.write("timeout\n".data(using: .utf8)!); exit(6) }
app.run()
