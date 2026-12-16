// Baseline renderer for comparisons: loads a mail frame document into the system WKWebView
// (the engine the current Tauri reader uses on macOS), sizes the view to the document height
// the way the reader sizes its iframe, and writes a PNG snapshot plus the measured size.
//
// Usage: swift webkit-snapshot.swift <frame.html> <out.png> <css-width> [scale] [--dark] [--hidpi] [--fit]
// Prints: "<css-width> <css-height>" on success.
//
// --hidpi renders at `scale` as a Retina screen does (the web view's device scale factor set to
// it, `_setOverrideDeviceScaleFactor:`) instead of painting the 1x page larger; see
// scripts/ui-snapshot.swift.
import Cocoa
import WebKit

let args = CommandLine.arguments
if args.count < 4 || Double(args[3]) == nil {
    FileHandle.standardError.write("usage: webkit-snapshot.swift <in.html> <out.png> <width> [scale] [--dark]\n".data(using: .utf8)!)
    exit(2)
}
let cssWidth: Double = Double(args[3]) ?? 716
let input = URL(fileURLWithPath: args[1])
let output = URL(fileURLWithPath: args[2])
let scale = args.count > 4 ? Double(args[4]) ?? 2.0 : 2.0
let dark = args.contains("--dark")
let hidpi = args.contains("--hidpi")

// --fit takes the final, expanded column width. Follow the desktop reader's
// keepWideTablesReachable and recomputeScale before reading the height.
let measurement = args.contains("--fit") ? """
(() => {
const OVERFLOW_TOLERANCE = 4;
function keepWideTablesReachable(doc, viewportWidth) {
  const view = doc.defaultView;
  if (!view) return;
  const clipped = new Set();
  const centered = new Set();
  for (const table of doc.querySelectorAll("table")) {
    const bounds = table.getBoundingClientRect();
    if (bounds.width <= viewportWidth + OVERFLOW_TOLERANCE || bounds.height === 0) continue;
    for (let wrapper = table.parentElement; wrapper && wrapper !== doc.body; wrapper = wrapper.parentElement) {
      if (clipped.has(wrapper) || !wrapper.clientWidth || !wrapper.clientHeight) continue;
      const left = wrapper.getBoundingClientRect().left + wrapper.clientLeft;
      const right = left + wrapper.clientWidth;
      if (bounds.left >= left - OVERFLOW_TOLERANCE && bounds.right <= right + OVERFLOW_TOLERANCE) continue;
      const style = view.getComputedStyle(wrapper);
      if (wrapper === table.parentElement &&
          (style.display === "flex" || style.display === "inline-flex") &&
          style.flexDirection === "row" && style.justifyContent === "center") {
        centered.add(wrapper);
      }
      if ((style.overflowX === "hidden" || style.overflowX === "clip") &&
          style.overflowY !== "auto" && style.overflowY !== "scroll" &&
          wrapper.scrollHeight <= wrapper.clientHeight + OVERFLOW_TOLERANCE) {
        clipped.add(wrapper);
      }
    }
  }
  // A fixed-width table can otherwise be cut off before it reaches the iframe's scroll area.
  for (const wrapper of clipped) wrapper.style.setProperty("overflow", "visible", "important");
  // A centered flex child can protrude past the start of the scroll area.
  for (const wrapper of centered) wrapper.style.setProperty("justify-content", "safe center", "important");
}


const doc=document, width=window.innerWidth;
doc.documentElement.style.zoom="1";
keepWideTablesReachable(doc, width);
const natural=Math.max(doc.documentElement.scrollWidth,doc.body.scrollWidth);
const scale=width > 120 && natural > width + 4 && width / natural >= 0.55 ? width / natural : 1;
doc.documentElement.style.zoom=String(scale);
return Math.max(40, Math.ceil(Math.max(document.body.getBoundingClientRect().height, document.body.scrollHeight*scale)) + 16)
})()
""" : "Math.max(40, Math.ceil(Math.max(document.body.getBoundingClientRect().height, document.body.scrollHeight)) + 16)"

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

final class Snapshotter: NSObject, WKNavigationDelegate {
    let web: WKWebView
    let window: NSWindow
    var finished = false

    override init() {
        let config = WKWebViewConfiguration()
        config.suppressesIncrementalRendering = true
        if args.contains("--box-reference") {
            // The native reader scrolls outside the mail frame. A non-overlay
            // vertical scrollbar in this standalone view can steal 17px from
            // the 716px comparison, even if only the final margin overflows.
            let script = "document.documentElement.style.setProperty('scrollbar-width','none','important')"
            config.userContentController.addUserScript(WKUserScript(
                source: script, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        }
        web = WKWebView(frame: NSRect(x: 0, y: 0, width: cssWidth, height: 300), configuration: config)
        web.setValue(false, forKey: "drawsBackground")
        if hidpi {
            let setter = Selector(("_setOverrideDeviceScaleFactor:"))
            guard web.responds(to: setter) else {
                FileHandle.standardError.write("this WebKit has no _setOverrideDeviceScaleFactor:\n".data(using: .utf8)!)
                exit(7)
            }
            typealias SetScale = @convention(c) (AnyObject, Selector, CGFloat) -> Void
            unsafeBitCast(web.method(for: setter), to: SetScale.self)(web, setter, CGFloat(scale))
        }
        window = NSWindow(contentRect: NSRect(x: -10000, y: -10000, width: cssWidth, height: 300),
                          styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.backgroundColor = dark ? NSColor(srgbRed: 0x17/255.0, green: 0x18/255.0, blue: 0x1c/255.0, alpha: 1) : .white
        window.contentView = web
        super.init()
        web.navigationDelegate = self
    }

    func start() {
        guard let html = try? String(contentsOf: input, encoding: .utf8) else { exit(3) }
        web.loadHTMLString(html, baseURL: nil)
        window.orderFrontRegardless()
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        measure(attempt: 0, last: -1)
    }

    // Re-measure until the height is stable (images decode, fonts load), as the reader's
    // resize observer would.
    func measure(attempt: Int, last: Double) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            self.web.evaluateJavaScript(measurement) { value, _ in
                let height = max(1, (value as? NSNumber)?.doubleValue ?? 300)
                if abs(height - last) > 0.5 && attempt < 20 {
                    self.window.setContentSize(NSSize(width: cssWidth, height: height))
                    self.web.frame = NSRect(x: 0, y: 0, width: cssWidth, height: height)
                    self.measure(attempt: attempt + 1, last: height)
                } else {
                    self.measureBreaks {
                        self.dumpBoxes { self.snapshot(height: height) }
                    }
                }
            }
        }
    }

    // Heights alone cannot show which punctuation changed a line break.
    // Use ranges so the synthetic text is never split into new layout boxes.
    func measureBreaks(then: @escaping () -> Void) {
        guard args.contains("--box-reference"), input.lastPathComponent == "break-all.html" else {
            then()
            return
        }
        let script = """
        (() => {
            const nodes = [document.body, ...document.body.querySelectorAll('*')];
            const range = document.createRange();
            return JSON.stringify([44, 51, 52].map(index => {
                const text = nodes[index].firstChild;
                const starts = [];
                let top;
                for (let i = 0; i < text.length; ++i) {
                    range.setStart(text, i);
                    range.setEnd(text, i + 1);
                    // A range spanning a wrap may also include a zero-width
                    // rectangle at the preceding line's end. Use the glyph.
                    const glyph = Array.from(range.getClientRects()).find(rect => rect.width > 0);
                    const y = (glyph || range.getBoundingClientRect()).top;
                    if (top === undefined || Math.abs(y - top) > 5) {
                        starts.push(i);
                        top = y;
                    }
                }
                return [index, starts];
            }));
        })()
        """
        web.evaluateJavaScript(script) { result, _ in
            let offsets = (result as? String) ?? "unavailable"
            if let path = ProcessInfo.processInfo.environment["WAFT_BOX_SUMMARY"], let json = result as? String {
                let file = URL(fileURLWithPath: path).deletingPathExtension().appendingPathExtension("webkit-lines.json")
                do {
                    try Data(json.utf8).write(to: file, options: .atomic)
                } catch {
                    FileHandle.standardError.write(Data("Cannot write WebKit line offsets\n".utf8))
                    exit(1)
                }
            }
            FileHandle.standardError.write(Data("WebKit break-all UTF-16 line starts: \(offsets)\n".utf8))
            then()
        }
    }

    // Writes every element's bounding client rect from <body> down, in document order,
    // next to the PNG (`<out>.boxes.json`), for box-by-box layout comparison.
    func dumpBoxes(then: @escaping () -> Void) {
        let js = "JSON.stringify([document.body, ...document.body.querySelectorAll('*')].map(e => { const r = e.getBoundingClientRect(); return [e.localName, r.x, r.y, r.width, r.height]; }))"
        // With WAFT_BOX_HTML set, also writes each element's opening markup (`<out>.markup.json`,
        // same order), so a box index from box-diff.py can be traced back to the source.
        let markupJs = "JSON.stringify([document.body, ...document.body.querySelectorAll('*')].map(e => e.outerHTML.slice(0, 240)))"
        web.evaluateJavaScript(js) { value, _ in
            if let text = value as? String {
                let url = output.deletingPathExtension().appendingPathExtension("boxes.json")
                try? text.write(to: url, atomically: true, encoding: .utf8)
            }
            guard ProcessInfo.processInfo.environment["WAFT_BOX_HTML"] != nil else { then(); return }
            self.web.evaluateJavaScript(markupJs) { value, _ in
                if let text = value as? String {
                    let url = output.deletingPathExtension().appendingPathExtension("markup.json")
                    try? text.write(to: url, atomically: true, encoding: .utf8)
                }
                then()
            }
        }
    }

    func snapshot(height: Double) {
        let cfg = WKSnapshotConfiguration()
        cfg.rect = NSRect(x: 0, y: 0, width: cssWidth, height: height)
        // The snapshot's pixels are its width times the view's device scale factor.
        cfg.snapshotWidth = NSNumber(value: hidpi ? cssWidth : cssWidth * scale / (NSScreen.main?.backingScaleFactor ?? 1.0))
        cfg.afterScreenUpdates = true
        web.takeSnapshot(with: cfg) { image, error in
            guard let image, let tiff = image.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff) else {
                FileHandle.standardError.write("snapshot failed: \(String(describing: error))\n".data(using: .utf8)!)
                exit(4)
            }
            // Resample to exactly css * scale pixels so both renderers compare 1:1.
            let pw = Int((cssWidth * scale).rounded()), ph = Int((height * scale).rounded())
            guard let out = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pw, pixelsHigh: ph, bitsPerSample: 8,
                                             samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                             colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { exit(5) }
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: out)
            (dark ? NSColor(srgbRed: 0x17/255.0, green: 0x18/255.0, blue: 0x1c/255.0, alpha: 1) : NSColor.white).setFill()
            NSRect(x: 0, y: 0, width: pw, height: ph).fill()
            rep.draw(in: NSRect(x: 0, y: 0, width: pw, height: ph), from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            NSGraphicsContext.restoreGraphicsState()
            try? out.representation(using: .png, properties: [:])?.write(to: output)
            print("\(Int(cssWidth)) \(Int(height))")
            exit(0)
        }
    }
}

let snapshotter = Snapshotter()
snapshotter.start()
DispatchQueue.main.asyncAfter(deadline: .now() + 30) { FileHandle.standardError.write("timeout\n".data(using: .utf8)!); exit(6) }
app.run()
