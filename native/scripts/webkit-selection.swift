// Measures text selection in the system WKWebView (the engine the current Tauri reader uses on
// macOS), for comparisons with the native reader: loads a reader frame document at the reader's
// width, sizes the view to the whole document (as the reader sizes its iframe), performs the
// selection steps of a scenario with synthetic mouse events sent straight to the view (the real
// pointer never moves) or WebKit's own Select All, and reports what WebKit selected:
//
// - "copy": the text a copy would put on the pasteboard (`Editor::stringSelectionForPasteboard`,
//   read through the Services interface into a private pasteboard, so the user's clipboard is
//   never touched; image alt text, which a real copy adds, is not in it);
// - "string": `getSelection().toString()`;
// - "rects": the selection range's client rects (`Range.getClientRects`), in CSS px;
// - "points": where each step clicked, in CSS px from the frame's top-left;
// - "start", "end": the selection range's boundary points, each [kind, index, offset]: kind
//   "text" with the index of the text node among all text nodes under <body> (in tree order) and
//   a UTF-16 offset, or "element" with the element's index among all elements under <body> (body
//   itself is -1) and a child offset;
// - "startChar", "endChar": the same points as the number of UTF-16 code units of text under
//   <body> before them (equal for equivalent points such as the end of one text node and the
//   start of the next).
//
// Usage: swift webkit-selection.swift <frame.html> <scenario.json> <out.json> [--png out.png]
//        [--dark] [--width 716]
// A scenario is {"steps": [step, ...]}; a step is one of
//   {"op": "selectAll"}
//   {"op": "click", "x": 10, "y": 20, "count": 1, "shift": false}
//   {"op": "drag", "x0": 10, "y0": 20, "x1": 300, "y1": 80}
//   {"op": "clickText", "text": "项目", "nth": 0, "char": 0, "count": 2, "shift": false, "dx": 0.5}
//      (clicks character `char` of the `nth` occurrence of `text`, `dx` of the way across it,
//      half way by default)
//   {"op": "dragText", "from": "Hello", "fromChar": 1, "to": "world", "toChar": 3}
// With --png the frame is also captured with the selection, as webkit-snapshot.swift captures.
import Cocoa
import WebKit

let args = CommandLine.arguments
func flag(_ name: String) -> String? {
    guard let i = args.firstIndex(of: name), i + 1 < args.count else { return nil }
    return args[i + 1]
}
if args.count < 4 {
    FileHandle.standardError.write("usage: webkit-selection.swift <frame.html> <scenario.json> <out.json> [--png out.png] [--dark] [--width 716]\n".data(using: .utf8)!)
    exit(2)
}
let input = URL(fileURLWithPath: args[1])
let scenarioURL = URL(fileURLWithPath: args[2])
let output = URL(fileURLWithPath: args[3])
let pngOut = flag("--png").map { URL(fileURLWithPath: $0) }
let dark = args.contains("--dark")
let cssWidth = Double(flag("--width") ?? "716") ?? 716

func loadSteps() -> [[String: Any]] {
    guard let scenarioData = try? Data(contentsOf: scenarioURL),
          let scenario = try? JSONSerialization.jsonObject(with: scenarioData) as? [String: Any],
          let steps = scenario["steps"] as? [[String: Any]] else {
        FileHandle.standardError.write("bad scenario\n".data(using: .utf8)!)
        exit(2)
    }
    return steps
}
let steps = loadSteps()

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

final class Selector: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
    let web: WKWebView
    let window: NSWindow
    var height: Double = 300
    var points: [[Double]] = []
    private var dragDelivered: (() -> Void)?

    override init() {
        let config = WKWebViewConfiguration()
        config.suppressesIncrementalRendering = true
        web = WKWebView(frame: NSRect(x: 0, y: 0, width: cssWidth, height: 300), configuration: config)
        web.setValue(false, forKey: "drawsBackground")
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

    func measure(attempt: Int, last: Double) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            self.web.evaluateJavaScript("Math.max(40, Math.ceil(Math.max(document.body.getBoundingClientRect().height, document.body.scrollHeight)) + 16)") { value, _ in
                let height = max(1, (value as? NSNumber)?.doubleValue ?? 300)
                if abs(height - last) > 0.5 && attempt < 20 {
                    self.window.setContentSize(NSSize(width: cssWidth, height: height))
                    self.web.frame = NSRect(x: 0, y: 0, width: cssWidth, height: height)
                    self.measure(attempt: attempt + 1, last: height)
                } else {
                    self.height = height
                    self.run(steps[...])
                }
            }
        }
    }

    // A synthetic mouse event at CSS point (x, y), delivered to the view directly.
    func mouse(_ type: NSEvent.EventType, _ x: Double, _ y: Double, count: Int, shift: Bool) {
        let location = NSPoint(x: x, y: height - y)
        guard let event = NSEvent.mouseEvent(with: type, location: location,
                                             modifierFlags: shift ? [.shift] : [],
                                             timestamp: ProcessInfo.processInfo.systemUptime,
                                             windowNumber: window.windowNumber, context: nil,
                                             eventNumber: 0, clickCount: count, pressure: 1) else { return }
        switch type {
        case .leftMouseDown: web.mouseDown(with: event)
        case .leftMouseUp: web.mouseUp(with: event)
        case .leftMouseDragged: web.mouseDragged(with: event)
        default: break
        }
    }

    func click(_ x: Double, _ y: Double, count: Int, shift: Bool, then: @escaping () -> Void) {
        points.append([x, y])
        // A double or triple click is the earlier clicks of the sequence followed by this one.
        var events: [(NSEvent.EventType, Int)] = []
        for n in 1...max(1, count) {
            events.append((.leftMouseDown, n))
            events.append((.leftMouseUp, n))
        }
        func next(_ i: Int) {
            if i == events.count {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.4, execute: then)
                return
            }
            mouse(events[i].0, x, y, count: events[i].1, shift: shift)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.03) { next(i + 1) }
        }
        next(0)
    }

    // WKWebView queues mouseDragged across processes. A timer alone can release
    // the button while the last move is still pending. Observe its actual DOM
    // coordinates, independently of the selection the caller will compare.
    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, let done = dragDelivered else { return }
        controller.removeScriptMessageHandler(forName: "dragDelivered")
        dragDelivered = nil
        // Preserve the normal inter-event interval after the delivered move.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.03, execute: done)
    }

    func finalMove(_ x: Double, _ y: Double, then: @escaping () -> Void) {
        web.configuration.userContentController.add(self, name: "dragDelivered")
        let js = """
        (() => {
          // MouseEvent.clientX/Y may be rounded to integral CSS pixels.
          const same = (actual, target) => actual === target ||
            actual === Math.floor(target) || actual === Math.ceil(target);
          function moved(event) {
            if (!same(event.clientX, \(x)) || !same(event.clientY, \(y))) return;
            window.removeEventListener("mousemove", moved, true);
            window.webkit.messageHandlers.dragDelivered.postMessage(true);
          }
          window.addEventListener("mousemove", moved, true);
        })()
        """
        web.evaluateJavaScript(js) { _, error in
            guard error == nil else {
                FileHandle.standardError.write(Data("could not observe WebKit drag delivery\n".utf8))
                exit(8)
            }
            self.dragDelivered = then
            self.mouse(.leftMouseDragged, x, y, count: 1, shift: false)
        }
    }

    var awaitingDrag: Bool { dragDelivered != nil }

    func drag(_ x0: Double, _ y0: Double, _ x1: Double, _ y1: Double, then: @escaping () -> Void) {
        points.append([x0, y0])
        points.append([x1, y1])
        mouse(.leftMouseDown, x0, y0, count: 1, shift: false)
        let n = 12
        func step(_ i: Int) {
            if i == n {
                finalMove(x1, y1) {
                    self.mouse(.leftMouseUp, x1, y1, count: 1, shift: false)
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.4, execute: then)
                }
                return
            }
            let t = Double(i) / Double(n)
            mouse(.leftMouseDragged, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, count: 1, shift: false)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.03) { step(i + 1) }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { step(1) }
    }

    // The middle of character `char` of the `nth` occurrence of `text`, in CSS px.
    func locate(_ text: String, nth: Int, char: Int, dx: Double = 0.5, then: @escaping (Double, Double) -> Void) {
        let quoted = String(data: try! JSONSerialization.data(withJSONObject: [text]), encoding: .utf8)!
        let js = """
        (() => { const [needle] = \(quoted); let seen = 0;
          const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
          for (let n = walker.nextNode(); n; n = walker.nextNode()) {
            let from = 0, at;
            while ((at = n.data.indexOf(needle, from)) >= 0) {
              if (seen++ === \(nth)) {
                const r = document.createRange(); const i = at + \(char);
                r.setStart(n, i); r.setEnd(n, i + 1);
                const b = r.getBoundingClientRect();
                return JSON.stringify([b.left + b.width * \(dx), b.top + b.height / 2]);
              }
              from = at + 1;
            }
          }
          return null; })()
        """
        web.evaluateJavaScript(js) { value, _ in
            guard let s = value as? String, let d = s.data(using: .utf8),
                  let p = try? JSONSerialization.jsonObject(with: d) as? [Double] else {
                FileHandle.standardError.write("text not found: \(text)\n".data(using: .utf8)!)
                exit(7)
            }
            then(p[0], p[1])
        }
    }

    func run(_ rest: ArraySlice<[String: Any]>) {
        guard let step = rest.first else { report(); return }
        let more = rest.dropFirst()
        let num = { (k: String) -> Double in (step[k] as? NSNumber)?.doubleValue ?? 0 }
        let count = (step["count"] as? NSNumber)?.intValue ?? 1
        let shift = (step["shift"] as? Bool) ?? false
        switch step["op"] as? String {
        case "selectAll":
            web.selectAll(nil)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { self.run(more) }
        case "click":
            click(num("x"), num("y"), count: count, shift: shift) { self.run(more) }
        case "drag":
            drag(num("x0"), num("y0"), num("x1"), num("y1")) { self.run(more) }
        case "clickText":
            let dx = (step["dx"] as? NSNumber)?.doubleValue ?? 0.5
            locate(step["text"] as? String ?? "", nth: Int(num("nth")), char: Int(num("char")), dx: dx) { x, y in
                self.click(x, y, count: count, shift: shift) { self.run(more) }
            }
        case "dragText":
            locate(step["from"] as? String ?? "", nth: Int(num("fromNth")), char: Int(num("fromChar"))) { x0, y0 in
                self.locate(step["to"] as? String ?? "", nth: Int(num("toNth")), char: Int(num("toChar"))) { x1, y1 in
                    self.drag(x0, y0, x1, y1) { self.run(more) }
                }
            }
        default:
            FileHandle.standardError.write("unknown step \(step)\n".data(using: .utf8)!)
            exit(2)
        }
    }

    func report() {
        let js = """
        JSON.stringify((() => { const s = getSelection();
          const r = s.rangeCount ? s.getRangeAt(0) : null;
          const rects = r ? [...r.getClientRects()].map(r => [r.left, r.top, r.width, r.height]) : [];
          const point = (node, offset) => {
            if (node.nodeType === Node.TEXT_NODE) {
              const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
              let i = 0; for (let n = w.nextNode(); n; n = w.nextNode(), i++) if (n === node) return ["text", i, offset];
              return ["text", -2, offset];
            }
            if (node === document.body) return ["element", -1, offset];
            const all = [...document.body.querySelectorAll("*")];
            return ["element", all.indexOf(node), offset];
          };
          const chars = (node, offset) => { const p = document.createRange(); p.setStart(document.body, 0);
            p.setEnd(node, offset); return p.cloneContents().textContent.length; };
          return { string: s.toString(), rects, collapsed: r ? r.collapsed : true,
                   startChar: r ? chars(r.startContainer, r.startOffset) : null,
                   endChar: r ? chars(r.endContainer, r.endOffset) : null,
                   start: r ? point(r.startContainer, r.startOffset) : null,
                   end: r ? point(r.endContainer, r.endOffset) : null }; })())
        """
        web.evaluateJavaScript(js) { value, error in
            guard error == nil, let s = value as? String, let d = s.data(using: .utf8),
                  let selection = try? JSONSerialization.jsonObject(with: d) as? [String: Any],
                  let text = selection["string"] as? String else {
                FileHandle.standardError.write(Data("selection snapshot unavailable\n".utf8))
                exit(9)
            }
            self.recordCopy(selection, retryIfEmpty: !text.isEmpty)
        }
    }

    private func recordCopy(_ selection: [String: Any], retryIfEmpty: Bool) {
        // Sample WebKit after the DOM round trip. Parallel probes must never
        // clear each other's pasteboard, or touch the user's clipboard.
        let board = NSPasteboard(name: NSPasteboard.Name("app.waftmail.native.selection-test.\(UUID().uuidString)"))
        board.clearContents()
        let legacy = NSPasteboard.PasteboardType("NSStringPboardType")
        _ = web.perform(NSSelectorFromString("writeSelectionToPasteboard:types:"), with: board, with: [legacy])
        let copy = board.string(forType: legacy) ?? board.string(forType: .string)
        board.releaseGlobally()
        if retryIfEmpty && (copy?.isEmpty ?? true) {
            FileHandle.standardError.write(Data("empty WebKit pasteboard for selected text, sampling once more\n".utf8))
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
                self.recordCopy(selection, retryIfEmpty: false)
            }
            return
        }
        // Keep the actual pasteboard result, including a persistent empty read.
        var result = selection
        result["copy"] = copy ?? NSNull()
        result["points"] = points
        result["height"] = height
        let data = try! JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted, .sortedKeys])
        try! data.write(to: output)
        if let png = pngOut { snapshot(png) } else { exit(0) }
    }

    func snapshot(_ url: URL) {
        let cfg = WKSnapshotConfiguration()
        cfg.rect = NSRect(x: 0, y: 0, width: cssWidth, height: height)
        cfg.snapshotWidth = NSNumber(value: cssWidth / (NSScreen.main?.backingScaleFactor ?? 1.0))
        cfg.afterScreenUpdates = true
        web.takeSnapshot(with: cfg) { image, error in
            guard let image, let tiff = image.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff) else {
                FileHandle.standardError.write("snapshot failed: \(String(describing: error))\n".data(using: .utf8)!)
                exit(4)
            }
            let pw = Int(cssWidth.rounded()), ph = Int(self.height.rounded())
            guard let out = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pw, pixelsHigh: ph, bitsPerSample: 8,
                                             samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                             colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { exit(5) }
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: out)
            (dark ? NSColor(srgbRed: 0x17/255.0, green: 0x18/255.0, blue: 0x1c/255.0, alpha: 1) : NSColor.white).setFill()
            NSRect(x: 0, y: 0, width: pw, height: ph).fill()
            rep.draw(in: NSRect(x: 0, y: 0, width: pw, height: ph), from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            NSGraphicsContext.restoreGraphicsState()
            try? out.representation(using: .png, properties: [:])?.write(to: url)
            exit(0)
        }
    }
}

let selector = Selector()
selector.start()
DispatchQueue.main.asyncAfter(deadline: .now() + 60) {
    let reason = selector.awaitingDrag ? "timeout waiting for WebKit drag endpoint\n" : "timeout\n"
    FileHandle.standardError.write(Data(reason.utf8))
    exit(6)
}
app.run()
