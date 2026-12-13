// Which `srcset` / `<picture>` source WebKit loads, at a given width and device scale.
//
// Usage: swift webkit-srcset.swift <page.html> <css-width> <scale>
//
// Loads the page in a WKWebView `css-width` CSS px wide with its device scale factor forced to
// `scale` (WebKit's `_setOverrideDeviceScaleFactor:`), the page's `waftimg://img/...` URLs served
// by a scheme handler that logs every request and answers `/png/<w>x<h>/<name>` with a PNG of
// that size. Prints JSON: the device pixel ratio, the paths requested (the handler is the
// "server log"), and each `<img id>`'s `currentSrc` path and bounding box.
// Used to make crates/mail-html/tests/webkit-srcset/webkit-<scale>x.json.
import AppKit
import WebKit

let args = CommandLine.arguments
guard args.count >= 4, Double(args[2]) != nil, Double(args[3]) != nil else {
    FileHandle.standardError.write("usage: webkit-srcset.swift <page.html> <css-width> <scale>\n".data(using: .utf8)!)
    exit(2)
}
let width = Double(args[2])!
let scale = Double(args[3])!
let html = try! String(contentsOfFile: args[1], encoding: .utf8)

func png(width: Int, height: Int) -> Data {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height, bitsPerSample: 8,
                               samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                               bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    NSColor(calibratedRed: 0.2, green: 0.5, blue: 0.8, alpha: 1).setFill()
    NSRect(x: 0, y: 0, width: width, height: height).fill()
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}

final class Pictures: NSObject, WKURLSchemeHandler {
    var requests: [String] = []
    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        let url = task.request.url!
        requests.append(url.path)
        let parts = url.path.split(separator: "/")
        var size = (1, 1)
        if parts.count >= 2, parts[0] == "png" {
            let wh = parts[1].split(separator: "x").compactMap { Int($0) }
            if wh.count == 2 { size = (wh[0], wh[1]) }
        }
        let data = png(width: size.0, height: size.1)
        task.didReceive(URLResponse(url: url, mimeType: "image/png", expectedContentLength: data.count, textEncodingName: nil))
        task.didReceive(data)
        task.didFinish()
    }
    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}

final class Probe: NSObject, WKNavigationDelegate {
    let pictures = Pictures()
    var web: WKWebView!
    var window: NSWindow!

    func start() {
        let cfg = WKWebViewConfiguration()
        cfg.setURLSchemeHandler(pictures, forURLScheme: "waftimg")
        web = WKWebView(frame: NSRect(x: 0, y: 0, width: width, height: 2000), configuration: cfg)
        let sel = NSSelectorFromString("_setOverrideDeviceScaleFactor:")
        if web.responds(to: sel) {
            typealias Setter = @convention(c) (AnyObject, Selector, CGFloat) -> Void
            unsafeBitCast(web.method(for: sel), to: Setter.self)(web, sel, CGFloat(scale))
        } else {
            FileHandle.standardError.write("no _setOverrideDeviceScaleFactor:\n".data(using: .utf8)!)
            exit(1)
        }
        window = NSWindow(contentRect: NSRect(x: -10000, y: 0, width: width, height: 2000), styleMask: [.borderless],
                          backing: .buffered, defer: false)
        window.contentView = web
        window.orderBack(nil)
        web.navigationDelegate = self
        web.loadHTMLString(html, baseURL: URL(string: "waftimg://img/"))
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
            let js = """
            JSON.stringify({dpr: devicePixelRatio, images: Array.from(document.images).map(i => {
              const r = i.getBoundingClientRect();
              return {id: i.id, current: i.currentSrc ? new URL(i.currentSrc).pathname : "", w: r.width, h: r.height};
            })})
            """
            webView.evaluateJavaScript(js) { result, error in
                guard let text = result as? String, let data = text.data(using: .utf8),
                      var json = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                    FileHandle.standardError.write("evaluate failed: \(String(describing: error))\n".data(using: .utf8)!)
                    exit(1)
                }
                json["requests"] = self.pictures.requests.sorted()
                let out = try! JSONSerialization.data(withJSONObject: json, options: [.prettyPrinted, .sortedKeys])
                print(String(data: out, encoding: .utf8)!)
                exit(0)
            }
        }
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let probe = Probe()
probe.start()
app.run()
