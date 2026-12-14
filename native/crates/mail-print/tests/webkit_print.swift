// The React app's print, for comparing with mail-print's. Two things, in a WKWebView in a
// window that is never shown (no Dock icon, nothing comes to the front):
//
//   swift tests/webkit_print.swift probe
//     Does what handlePrintOrPdf does (a sandboxed iframe, the document written into it,
//     `iframe.contentWindow.print()`) with a UI delegate that implements no print method (as
//     wry's), then with one that implements WebKit's `_webView:printFrame:...`, and says which
//     were asked to print. Nothing is printed and no panel is shown.
//
//   swift tests/webkit_print.swift pdf in.html out.pdf [width height top right bottom left]
//     What WebKit prints for the document: WKWebView's print operation, saved to out.pdf (no
//     panel, no printer). The paper and margins in points (A4 with AppKit's classic margins
//     by default, mail-print's PageSetup::a4()).
import AppKit
import Foundation
import WebKit

final class Loaded: NSObject, WKNavigationDelegate {
    var done = false
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { done = true }
}

/// Implements none of WebKit's print methods (wry's delegate doesn't).
final class Plain: NSObject, WKUIDelegate {}

/// Implements the private print method WebKit asks when a page calls `print()`.
final class Printing: NSObject, WKUIDelegate {
    var asked: [String] = []
    @objc(_webView:printFrame:)
    func printFrame(_ webView: WKWebView, frame: AnyObject) { asked.append("_webView:printFrame:") }
    @objc(_webView:printFrame:pdfFirstPageSize:completionHandler:)
    func printFrame(_ webView: WKWebView, frame: AnyObject, pdfFirstPageSize: CGSize, completionHandler: @escaping () -> Void) {
        asked.append("_webView:printFrame:pdfFirstPageSize:completionHandler:")
        completionHandler()
    }
}

func spin(_ seconds: Double, until: () -> Bool = { false }) {
    let end = Date().addingTimeInterval(seconds)
    while Date() < end && !until() {
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let window = NSWindow(contentRect: NSRect(x: -10000, y: -10000, width: 900, height: 700), styleMask: [.borderless], backing: .buffered, defer: false)

func webView(_ delegate: WKUIDelegate?) -> (WKWebView, Loaded) {
    let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 900, height: 700), configuration: WKWebViewConfiguration())
    let loaded = Loaded()
    view.navigationDelegate = loaded
    view.uiDelegate = delegate
    window.contentView = view
    return (view, loaded)
}

let arguments = CommandLine.arguments
switch arguments.dropFirst().first {
case "probe":
    // handlePrintOrPdf, word for word where it matters.
    let script = """
    (() => {
      const iframe = document.createElement("iframe");
      iframe.setAttribute("sandbox", "allow-same-origin allow-modals");
      iframe.style.position = "fixed"; iframe.style.right = "0"; iframe.style.bottom = "0";
      iframe.style.width = "0"; iframe.style.height = "0"; iframe.style.border = "0";
      document.body.appendChild(iframe);
      const doc = iframe.contentDocument;
      doc.open(); doc.write("<!doctype html><html><body><p>print me</p></body></html>"); doc.close();
      window.setTimeout(() => { iframe.contentWindow?.focus(); iframe.contentWindow?.print(); window.__printed = true; }, 120);
      return "ok";
    })()
    """
    for (name, delegate) in [("no print method (as wry)", Plain() as WKUIDelegate), ("_webView:printFrame:", Printing() as WKUIDelegate)] {
        let (view, loaded) = webView(delegate)
        view.loadHTMLString("<!doctype html><html><body><p>app</p></body></html>", baseURL: nil)
        spin(10) { loaded.done }
        var result: Any?
        view.evaluateJavaScript(script) { value, error in result = value ?? error }
        spin(2)
        let windows = app.windows.filter { $0 !== window }.count
        let asked = (delegate as? Printing)?.asked ?? []
        print("\(name): script \(result ?? "nil"), delegate asked \(asked), modal \(app.modalWindow != nil), other windows \(windows)")
        _ = view
    }
case "pdf":
    guard arguments.count == 4 || arguments.count == 10, let html = try? String(contentsOfFile: arguments[2], encoding: .utf8) else {
        FileHandle.standardError.write("usage: swift webkit_print.swift pdf in.html out.pdf [width height top right bottom left]\n".data(using: .utf8)!)
        exit(2)
    }
    let numbers = arguments.count == 10 ? arguments[4...9].map { CGFloat(Double($0)!) } : [595.28, 841.89, 90, 72, 90, 72]
    let (view, loaded) = webView(nil)
    view.loadHTMLString(html, baseURL: nil)
    spin(10) { loaded.done }
    spin(0.5)
    let info = NSPrintInfo(dictionary: [:])
    info.paperSize = NSSize(width: numbers[0], height: numbers[1])
    info.topMargin = numbers[2]; info.rightMargin = numbers[3]; info.bottomMargin = numbers[4]; info.leftMargin = numbers[5]
    info.jobDisposition = .save
    info.dictionary()[NSPrintInfo.AttributeKey.jobSavingURL] = URL(fileURLWithPath: arguments[3])
    let operation = view.printOperation(with: info)
    operation.showsPrintPanel = false
    operation.showsProgressPanel = false
    // WKWebView prints asynchronously: run as a sheet on the (hidden) window and wait.
    final class Done: NSObject { var done = false; @objc func printed(_ op: NSPrintOperation, success: Bool, contextInfo: UnsafeMutableRawPointer?) { done = true; print("printed: \(success)") } }
    let done = Done()
    operation.view?.frame = view.bounds
    operation.runModal(for: window, delegate: done, didRun: #selector(Done.printed(_:success:contextInfo:)), contextInfo: nil)
    spin(30) { done.done }
    print("pages: \(operation.pageRange)")
default:
    FileHandle.standardError.write("usage: swift webkit_print.swift probe | pdf in.html out.pdf\n".data(using: .utf8)!)
    exit(2)
}
