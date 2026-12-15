import AppKit
import ApplicationServices
import CoreImage
import Vision

let afterLanguageChange = CommandLine.arguments.last == "--after-language-change"
guard CommandLine.arguments.count == (afterLanguageChange ? 4 : 3),
      let pid = Int32(CommandLine.arguments[1]),
      let app = NSRunningApplication(processIdentifier: pid) else {
    fatalError("Supply the installed Waft process and the screenshot directory.")
}
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
let snapshot = output.appendingPathComponent("failure.png")
let sink = FileHandle.standardError
let input = CGEventSource(stateID: .hidSystemState)
let accessibility = AXUIElementCreateApplication(pid)
let accessibilityAvailable = AXIsProcessTrusted()
var recognitionLanguages = afterLanguageChange ? ["zh-Hans", "en-US"] : ["en-US", "zh-Hans"]
if accessibilityAvailable {
    _ = AXUIElementSetMessagingTimeout(accessibility, 1)
    _ = AXUIElementSetAttributeValue(accessibility, "AXManualAccessibility" as CFString, kCFBooleanTrue)
}

func fail(_ message: String) -> Never {
    sink.write(Data((message + "\n").utf8))
    exit(1)
}

struct VisibleText {
    let candidate: VNRecognizedText
    let box: CGRect
    let frame: CGRect
    var name: String { candidate.string }
    var point: CGPoint { CGPoint(x: box.midX, y: box.midY) }
}

func capture(_ name: String = "failure", desktop: Bool = false) -> [VisibleText] {
    let path = output.appendingPathComponent(name + ".png")
    var args = ["-x", "-o"]
    var frame = CGDisplayBounds(CGMainDisplayID())
    if !desktop {
        guard let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
            as? [[String: Any]],
            let window = windows.first(where: { ($0[kCGWindowOwnerPID as String] as? Int32) == pid
                && ($0[kCGWindowLayer as String] as? Int) == 0 }),
            let id = window[kCGWindowNumber as String] as? Int,
            let box = window[kCGWindowBounds as String] as? [String: CGFloat],
            let x = box["X"], let y = box["Y"], let width = box["Width"], let height = box["Height"],
            width >= 600, height >= 400 else { return [] }
        frame = CGRect(x: x, y: y, width: width, height: height)
        args += ["-l", String(id)]
    }
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    process.arguments = args + [path.path]
    guard (try? process.run()) != nil else { fail("Could not run screencapture.") }
    process.waitUntilExit()
    guard process.terminationStatus == 0 else { fail("Could not capture the installed Waft window.") }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.recognitionLanguages = recognitionLanguages
    request.customWords = ["Waft", "Ask AI", "Configure AI", "API", "Paste API key"]
    do {
        try VNImageRequestHandler(url: path).perform([request])
    } catch {
        fail("Could not read the installed window capture: \(error)")
    }
    return (request.results ?? []).compactMap { item in
        guard let candidate = item.topCandidates(1).first else { return nil }
        let rect = item.boundingBox
        return VisibleText(candidate: candidate, box: CGRect(
            x: frame.minX + frame.width * rect.minX,
            y: frame.minY + frame.height * (1 - rect.maxY),
            width: frame.width * rect.width,
            height: frame.height * rect.height
        ), frame: frame)
    }
}

// On a 1x desktop Vision can confuse the capital I in the API field with
// a lowercase L. Read the same pixels at higher resolution inside the card.
// Keep the exact field labels, and never count the Ask AI title as proof.
func magnifiedCard(_ title: VisibleText) -> [VisibleText] {
    guard let image = CIImage(contentsOf: snapshot) else { return [] }
    let capturedFrame = title.frame
    let scale = image.extent.width / capturedFrame.width
    let rect = CGRect(x: (title.box.minX - capturedFrame.minX - 48) * scale,
                      y: (capturedFrame.maxY - title.box.maxY - 220) * scale,
                      width: 348 * scale, height: 246 * scale).intersection(image.extent)
    guard !rect.isEmpty else { return [] }
    let zoom = image.cropped(to: rect).transformed(by: CGAffineTransform(
        translationX: -rect.minX, y: -rect.minY)).applyingFilter(
            "CILanczosScaleTransform", parameters: ["inputScale": 3.0, "inputAspectRatio": 1.0])
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.recognitionLanguages = recognitionLanguages
    request.customWords = ["Configure AI", "Paste API key", "API"]
    do {
        try VNImageRequestHandler(ciImage: zoom).perform([request])
    } catch {
        fail("Could not read the selected card: \(error)")
    }
    return (request.results ?? []).compactMap { item in
        guard let candidate = item.topCandidates(1).first else { return nil }
        let b = item.boundingBox
        let box = CGRect(x: capturedFrame.minX + (rect.minX + b.minX * rect.width) / scale,
                         y: capturedFrame.maxY - (rect.minY + b.maxY * rect.height) / scale,
                         width: b.width * rect.width / scale, height: b.height * rect.height / scale)
        return VisibleText(candidate: candidate, box: box, frame: capturedFrame)
    }
}

func mouse(
    _ type: CGEventType,
    _ point: CGPoint,
    _ button: CGMouseButton = .left,
    control: Bool = false,
    count: Int64 = 1,
    deltaX: Int64 = 0
) {
    guard let event = CGEvent(mouseEventSource: input, mouseType: type, mouseCursorPosition: point, mouseButton: button)
        else { fail("Could not create a pointer event.") }
    event.flags = control ? .maskControl : []
    event.setIntegerValueField(.mouseEventClickState, value: count)
    event.setIntegerValueField(.mouseEventDeltaX, value: deltaX)
    event.post(tap: .cghidEventTap)
    Thread.sleep(forTimeInterval: 0.07)
}

func click(_ point: CGPoint, right: Bool = false, control: Bool = false, count: Int64 = 1) {
    mouse(.mouseMoved, point)
    let button: CGMouseButton = right ? .right : .left
    for click in 1...count {
        mouse(right ? .rightMouseDown : .leftMouseDown, point, button, control: control, count: click)
        mouse(right ? .rightMouseUp : .leftMouseUp, point, button, control: control, count: click)
    }
}

func key(_ code: CGKeyCode, flags: CGEventFlags = []) {
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: input, virtualKey: code, keyDown: down)
            else { fail("Could not create a keyboard event.") }
        event.flags = flags
        event.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.06)
    }
    Thread.sleep(forTimeInterval: 0.35)
}

func hasLabel(_ line: VisibleText, _ labels: Set<String>) -> Bool {
    let text = line.name.lowercased().split(whereSeparator: \.isWhitespace).joined(separator: " ")
    return labels.contains { text == $0 || text.hasSuffix(" " + $0) }
}

func accessibleMenuItem(_ labels: Set<String>) -> CGPoint? {
    guard accessibilityAvailable else { return nil }
    func attribute(_ node: AXUIElement, _ key: String) -> CFTypeRef? {
        var value: CFTypeRef?
        return AXUIElementCopyAttributeValue(node, key as CFString, &value) == .success ? value : nil
    }
    guard let window = attribute(accessibility, "AXMainWindow"), CFGetTypeID(window) == AXUIElementGetTypeID()
        else { return nil }
    var nodes = [window as! AXUIElement]
    var visited = Set<CFHashCode>()
    while let node = nodes.popLast(), visited.count < 1000 {
        guard visited.insert(CFHash(node)).inserted else { continue }
        if attribute(node, "AXRole") as? String == "AXMenuItem",
           ["AXTitle", "AXDescription"].compactMap({ attribute(node, $0) as? String }).contains(where: labels.contains),
           let position = attribute(node, "AXPosition"), CFGetTypeID(position) == AXValueGetTypeID(),
           let size = attribute(node, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID() {
            var origin = CGPoint.zero
            var bounds = CGSize.zero
            if AXValueGetValue(position as! AXValue, .cgPoint, &origin),
               AXValueGetValue(size as! AXValue, .cgSize, &bounds), bounds.width > 0, bounds.height > 0 {
                return CGPoint(x: origin.x + bounds.width / 2, y: origin.y + bounds.height / 2)
            }
        }
        nodes += (attribute(node, "AXChildren") as? [AXUIElement]) ?? []
    }
    return nil
}

func menu(_ lines: [VisibleText]) -> VisibleText? {
    // At 1x Vision sometimes reads the final capital I as a lower-case L.
    guard let ai = lines.first(where: { hasLabel($0, ["ask ai", "ask al", "问 ai", "问 al"]) }),
          lines.contains(where: { hasLabel($0, ["copy", "复制"]) }),
          lines.contains(where: { hasLabel($0, ["translation", "translate", "翻译"]) }) else { return nil }
    return ai
}

func settled(_ description: String, desktop: Bool = false, find: ([VisibleText]) -> VisibleText?) -> VisibleText {
    for _ in 0..<15 {
        let lines = capture(desktop: desktop)
        if let found = find(lines) { return found }
        Thread.sleep(forTimeInterval: 0.4)
    }
    fail(description + ": " + capture(desktop: desktop).map(\.name).joined(separator: " | "))
}

_ = app.activate(options: [.activateAllWindows])
if afterLanguageChange {
    _ = settled("The restarted Waft did not keep Simplified Chinese") {
        $0.first { $0.name.filter { !$0.isWhitespace }.contains("收件箱") }
    }
    _ = capture("macos-restart-zh-CN")
    try? FileManager.default.removeItem(at: snapshot)
    print("Waft reopened in Simplified Chinese after changing the interface language.")
    exit(0)
}
_ = settled("The installed Waft welcome screen did not follow the English system language") {
    $0.first { hasLabel($0, ["get started"]) }
}
_ = capture("macos-first-launch-en")
print("The installed Waft welcome screen followed the English system language.")

let otp = settled("Could not open the synthetic inbox") { lines in
    if let onboarding = lines.first(where: {
        ["get started", "skip tour", "开始使用", "跳过引导"].contains($0.name.lowercased())
    }) {
        click(onboarding.point)
        return nil
    }
    if lines.contains(where: { ["add email account", "添加邮箱账号"].contains($0.name.lowercased()) }) {
        key(53)
        return nil
    }
    return lines.first(where: { $0.name.contains("849201") && $0.name.contains("Linear") })
}
click(otp.point)
let greeting = settled("Could not find the selectable greeting") { lines in
    if let onboarding = lines.first(where: {
        ["get started", "skip tour", "开始使用", "跳过引导"].contains($0.name.lowercased())
    }) {
        click(onboarding.point)
        return nil
    }
    if lines.contains(where: { ["add email account", "添加邮箱账号"].contains($0.name.lowercased()) }) {
        key(53)
        if let row = lines.first(where: { $0.name.contains("849201") && $0.name.contains("Linear") }) {
            click(row.point)
        } else {
            click(otp.point)
        }
        return nil
    }
    if let found = lines.last(where: { $0.name.lowercased().contains("alex") && $0.name.count < 19 && $0.point.x > otp.point.x }) {
        return found
    }
    if let row = lines.first(where: { $0.name.contains("849201") && $0.name.contains("Linear") }) {
        click(row.point)
    }
    return nil
}
let start = CGPoint(x: greeting.box.minX + 0.5, y: greeting.point.y)
let end = CGPoint(x: greeting.box.maxX + 0.5, y: greeting.point.y)
// The fixture greeting ends in the word Alex. Use the center of those
// letters for both the word-selection fallback and the secondary click.
let word = CGPoint(x: greeting.box.minX + 0.75 * greeting.box.width, y: greeting.point.y)
print("Selecting the sample greeting at \(word) in \(greeting.box).")

func copiedGreeting(since previous: Int) -> Bool {
    for _ in 0..<5 {
        if NSPasteboard.general.changeCount > previous
            && NSPasteboard.general.string(forType: .string)?.lowercased().contains("alex") == true {
            return true
        }
        Thread.sleep(forTimeInterval: 0.05)
    }
    return false
}

func selectGreeting() {
    for attempt in 1...3 {
        _ = app.activate(options: [.activateAllWindows])
        if attempt > 1 {
            Thread.sleep(forTimeInterval: 0.25)
            click(CGPoint(x: greeting.box.minX + 2, y: greeting.point.y))
            Thread.sleep(forTimeInterval: 0.15)
        }

        mouse(.mouseMoved, start)
        mouse(.leftMouseDown, start)
        mouse(.leftMouseDragged, word, deltaX: Int64(word.x - start.x))
        mouse(.leftMouseDragged, end, deltaX: Int64(end.x - word.x))
        mouse(.leftMouseUp, end)
        Thread.sleep(forTimeInterval: 0.12)
        let dragCopy = NSPasteboard.general.changeCount
        key(8, flags: .maskCommand)
        if copiedGreeting(since: dragCopy) {
            print("Confirmed the sample greeting after the pointer drag.")
            return
        }

        click(word, count: 2)
        Thread.sleep(forTimeInterval: 0.12)
        let wordCopy = NSPasteboard.general.changeCount
        key(8, flags: .maskCommand)
        if copiedGreeting(since: wordCopy) {
            print("Confirmed the sample greeting after the native double-click.")
            return
        }
    }
    _ = capture("macos-selection-failure", desktop: true)
    fail("Neither the pointer drag nor double-click selected the synthetic greeting.")
}

selectGreeting()
let selected = capture("macos-text-highlight")
guard !selected.isEmpty, menu(selected) == nil else { fail("Selecting text opened the context menu before a click.") }

click(word, right: true)
let ai = accessibleMenuItem(["Ask AI", "问 AI"])
    ?? settled("The secondary click did not open the Waft menu", find: menu).point
_ = capture("macos-right-click")
let nativeEntries = ["look up", "search with", "reload", "查找", "重新加载"]
let nativeMenu = { (lines: [VisibleText]) in
    lines.contains { line in
        nativeEntries.contains(where: { line.name.lowercased().hasPrefix($0) })
    }
}
guard !nativeMenu(capture(desktop: true)) else { fail("A WebKit menu covered the Waft menu.") }
click(ai)
// With no AI service yet, the card sets one up in place (a key field); otherwise it links to settings.
let cardLabels: Set<String> = ["configure ai", "configure al", "配置 ai", "配置 al",
                               "paste api key", "paste al key", "粘贴 api 密钥", "粘贴 al 密钥"]
_ = settled("Ask AI did not open its compact card") { lines in
    if let field = lines.first(where: { hasLabel($0, cardLabels) }) { return field }
    guard let title = lines.first(where: { hasLabel($0, ["ask ai", "ask al", "问 ai", "问 al"]) })
        else { return nil }
    return magnifiedCard(title).first { hasLabel($0, cardLabels) }
}
_ = capture("macos-ask-ai")
key(53)

selectGreeting()
click(word, control: true)
let controlMenu = accessibleMenuItem(["Ask AI", "问 AI"])
    ?? settled("Control-click did not open the Waft menu", find: menu).point
let menuLines = capture("macos-control-click")
// Choose the menu row nearest Ask AI. The demo message also has an OTP Copy button.
guard let copy = accessibleMenuItem(["Copy", "复制"])
    ?? menuLines.filter({ hasLabel($0, ["copy", "复制"]) && $0.point.y < controlMenu.y })
        .max(by: { $0.point.y < $1.point.y })?.point else {
    fail("The Copy menu item is not visible.")
}
NSPasteboard.general.clearContents()
NSPasteboard.general.setString("waft-menu-fixture", forType: .string)
let beforeCopy = NSPasteboard.general.changeCount
click(copy)
Thread.sleep(forTimeInterval: 0.35)
guard copiedGreeting(since: beforeCopy) else {
    fail("Copy did not put the selected greeting on the clipboard.")
}

let starred = settled("Could not find the ordinary sidebar entry") {
    $0.first { hasLabel($0, ["starred", "星标邮件"]) }
}
click(starred.point, right: true)
Thread.sleep(forTimeInterval: 0.4)
guard !nativeMenu(capture("macos-sidebar-right-click", desktop: true)) else {
    fail("The ordinary sidebar entry opened WebKit's fallback context menu.")
}
try? FileManager.default.removeItem(at: snapshot)
print("Installed macOS reader passed native selection, right-click, Control-click, Copy, Ask AI, and the sidebar check.")

key(43, flags: .maskCommand) // Command-comma opens Settings.
let language = settled("Could not find Interface language in Settings") {
    $0.first { hasLabel($0, ["interface language"]) }
}
let currentChoice = settled("Could not find English in the language field") { lines in
    lines.first { hasLabel($0, ["english"]) && abs($0.point.y - language.point.y) < 20 }
}
click(currentChoice.point)
// The picker opens on English, below Simplified and Traditional Chinese.
key(126)
key(126)
key(36)
recognitionLanguages = ["zh-Hans", "en-US"]
_ = settled("The Settings screen did not switch to Simplified Chinese") {
    $0.first { $0.name.filter { !$0.isWhitespace } == "界面语言" }
}
_ = capture("macos-language-zh-CN")
try? FileManager.default.removeItem(at: snapshot)
