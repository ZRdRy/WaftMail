// WebKit reference for the welcome scene: loads the page from scripts/intro-reference.mjs into the
// system WKWebView (the engine the Tauri app draws the scene with on macOS) and has the app's own
// `drawIntro` draw each frame of frames.tsv into a canvas, written out as <out-dir>/<name>.png
// (the canvas's own pixels, via toDataURL, not a screenshot).
//
// Build: swiftc -O native/scripts/intro-webkit.swift -o native/target/intro-webkit
// Usage: intro-webkit <reference.html> <frames.tsv> <out-dir> [name-filter]
//        intro-webkit <reference.html> --measure        (prints the scene's text widths)
//        intro-webkit <reference.html> --probe [a,b,…]  (prints how faint fills blend, or how
//                                                         colour alphas are rounded)
import Cocoa
import WebKit

let args = CommandLine.arguments
guard args.count >= 3 else {
    FileHandle.standardError.write("usage: intro-webkit <reference.html> <frames.tsv> <out-dir> [filter] | --measure\n".data(using: .utf8)!)
    exit(2)
}
let page = URL(fileURLWithPath: args[1])
let measureOnly = args[2] == "--measure" || args[2] == "--probe"
let probeOnly = args[2] == "--probe"
let alphaProbe = args.count > 3 && args[2] == "--probe" ? args[3] : nil
let framesPath = measureOnly ? "" : args[2]
let outDir = measureOnly ? URL(fileURLWithPath: "/") : URL(fileURLWithPath: args[3])
let filter = args.count > 4 ? args[4] : nil

struct Frame {
    let name: String
    let json: String
}

func loadFrames() -> [Frame] {
    guard let text = try? String(contentsOfFile: framesPath, encoding: .utf8) else { exit(3) }
    var frames: [Frame] = []
    for line in text.split(separator: "\n") {
        let c = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
        guard c.count == 11 else { continue }
        if let filter, !c[0].contains(filter) { continue }
        let exitAt = c[5] == "inf" ? "null" : c[5]
        let tagline = String(data: try! JSONSerialization.data(withJSONObject: [c[10]]), encoding: .utf8)!
        let json = "{\"width\":\(c[1]),\"height\":\(c[2]),\"dpr\":\(c[3]),\"time\":\(c[4]),\"exitAt\":\(exitAt),"
            + "\"drift\":\(c[6]),\"pointerX\":\(c[7]),\"pointerY\":\(c[8]),\"dark\":\(c[9] == "1"),\"tagline\":\(tagline)[0]}"
        frames.append(Frame(name: c[0], json: json))
    }
    return frames
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

final class Runner: NSObject, WKNavigationDelegate {
    let web: WKWebView
    let window: NSWindow
    var frames: [Frame] = []

    override init() {
        let config = WKWebViewConfiguration()
        web = WKWebView(frame: NSRect(x: 0, y: 0, width: 1280, height: 820), configuration: config)
        web.setValue(false, forKey: "drawsBackground")
        window = NSWindow(contentRect: NSRect(x: -10000, y: -10000, width: 1280, height: 820),
                          styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = web
        super.init()
        web.navigationDelegate = self
    }

    func start() {
        if !measureOnly { frames = loadFrames() }
        guard let html = try? String(contentsOf: page, encoding: .utf8) else { exit(3) }
        web.loadHTMLString(html, baseURL: nil)
        window.orderFrontRegardless()
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if probeOnly {
            let js = alphaProbe.map { "introRef.probeAlphas([\($0)])" } ?? "introRef.probe()"
            web.evaluateJavaScript(js) { value, error in
                print(value as? String ?? "error: \(String(describing: error))")
                exit(0)
            }
        } else if measureOnly { measure() } else { next(0) }
    }

    func measure() {
        let u = 1.0789473684210527
        let word = "600 \(46 * u)px ui-rounded, \"SF Pro Rounded\", \"Segoe UI Variable Display\", \"Segoe UI\", system-ui, -apple-system, sans-serif"
        let small = "500 \(15.5 * u)px -apple-system, BlinkMacSystemFont, \"PingFang SC\", \"Hiragino Sans GB\", \"Microsoft YaHei\", \"Segoe UI\", sans-serif"
        let js = """
        JSON.stringify({
          word: introRef.measure(\(jsString(word)), ["W", "Wa", "Waf", "Waft", "a", "f", "t"]),
          tagline: introRef.measure(\(jsString(small)), ["Email, made lighter", "让", "邮", "件", "轻", "一", "点", "あ"]),
          ...Object.fromEntries(["", "zh-CN", "zh-Hant", "ja", "en", ""].map((lang, i) => [`${i}:${lang}`,
            introRef.measure(\(jsString(small)), ["让", "讓", "あ", "メ", "、", "軽"], lang)])),
        })
        """
        web.evaluateJavaScript(js) { value, error in
            print(value as? String ?? "error: \(String(describing: error))")
            exit(0)
        }
    }

    func jsString(_ s: String) -> String {
        String(data: try! JSONSerialization.data(withJSONObject: [s]), encoding: .utf8)! + "[0]"
    }

    func next(_ index: Int) {
        guard index < frames.count else { exit(0) }
        let frame = frames[index]
        web.evaluateJavaScript("introRef.render(\(frame.json))") { value, error in
            guard let url = value as? String, let comma = url.firstIndex(of: ","),
                  let data = Data(base64Encoded: String(url[url.index(after: comma)...])) else {
                FileHandle.standardError.write("\(frame.name): \(String(describing: error))\n".data(using: .utf8)!)
                exit(4)
            }
            try? data.write(to: outDir.appendingPathComponent("\(frame.name).png"))
            print(frame.name)
            self.next(index + 1)
        }
    }
}

try? FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)
let runner = Runner()
runner.start()
DispatchQueue.main.asyncAfter(deadline: .now() + 300) { FileHandle.standardError.write("timeout\n".data(using: .utf8)!); exit(6) }
app.run()
