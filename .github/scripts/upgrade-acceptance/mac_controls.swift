// Disposable test guest only. Observe this app's window, never the desktop or other apps.
// Use existing accessibility privileges only. Do not ask for TCC grants or change input sources.
import AppKit
import ApplicationServices
import Security

func stop(_ code: String) -> Never {
    print("proof mac_control=" + code)
    exit(1)
}

guard ProcessInfo.processInfo.environment["WAFT_LOCAL_ONLY"] == "mac",
      ProcessInfo.processInfo.environment["RUNNER_ENVIRONMENT"] == "github-hosted",
      CommandLine.arguments.count == 3,
      let pid = Int32(CommandLine.arguments[1]),
      let app = NSRunningApplication(processIdentifier: pid),
      app.bundleIdentifier == "app.waftmail.desktop" else { stop("guest") }
if CommandLine.arguments[2] == "vault" {
    // Only metadata for this application's disposable keychain. No returned data.
    guard let location = readLine(), let expected = readLine() else { stop("vault_input") }
    var store: SecKeychain?
    guard SecKeychainOpen(location, &store) == errSecSuccess, let chain = store else { stop("vault_open") }
    let q: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "app.waftmail.desktop",
        kSecMatchSearchList as String: [chain],
        kSecMatchLimit as String: kSecMatchLimitAll,
        kSecReturnAttributes as String: true,
        kSecReturnData as String: false
    ]
    var result: CFTypeRef?
    let status = SecItemCopyMatching(q as CFDictionary, &result)
    if status == errSecItemNotFound && expected.isEmpty { exit(0) }
    guard status == errSecSuccess, let rows = result as? [[String: Any]] else { stop("vault_metadata") }
    let wanted = expected.split(separator: ",").map(String.init)
    let ids = rows.compactMap { $0[kSecAttrAccount as String] as? String }
    guard ids.count == rows.count && ids.count == wanted.count && Set(ids) == Set(wanted)
    else { stop("vault_identity") }
    exit(0)
}
let access = AXIsProcessTrusted()
let post = CGPreflightPostEventAccess()
if CommandLine.arguments[2] == "preflight" {
    print("proof accessibility=\(Int(access ? 1 : 0)) key_events=\(Int(post ? 1 : 0))")
    exit(access && post ? 0 : 77)
}
guard access && post else { stop("unavailable") }
let root = AXUIElementCreateApplication(pid)
_ = AXUIElementSetMessagingTimeout(root, 2)
_ = AXUIElementSetAttributeValue(root, "AXManualAccessibility" as CFString, kCFBooleanTrue)

func attribute(_ el: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(el, key as CFString, &value) == .success else { return nil }
    return value
}

func children(_ el: AXUIElement) -> [AXUIElement] {
    return attribute(el, "AXChildren") as? [AXUIElement] ?? []
}
func text(_ el: AXUIElement, _ key: String) -> String {
    return attribute(el, key) as? String ?? ""
}
func sleepBriefly(_ seconds: Double = 0.25) {
    Thread.sleep(forTimeInterval: seconds)
}

func controls() -> [AXUIElement] {
    guard let window = attribute(root, "AXMainWindow"),
          CFGetTypeID(window) == AXUIElementGetTypeID() else { return [] }
    var found: [AXUIElement] = []
    var stack = [window as! AXUIElement]
    var seen = 0
    while let node = stack.popLast() {
        seen += 1
        guard seen <= 4096 else { stop("tree_limit") }
        let role = text(node, "AXRole")
        if ["AXButton", "AXTextField", "AXCheckBox", "AXComboBox", "AXIncrementor"].contains(role) {
            found.append(node)
        }
        stack += children(node).reversed()
    }
    return found
}

func labeled(_ node: AXUIElement, _ labels: [String]) -> Bool {
    var names = ["AXTitle", "AXDescription", "AXHelp"].map { text(node, $0) }
    if let title = attribute(node, "AXTitleUIElement"), CFGetTypeID(title) == AXUIElementGetTypeID() {
        names.append(text(title as! AXUIElement, "AXValue"))
    }
    if text(node, "AXRole") == "AXButton" {
        var level = children(node)
        for _ in 0..<4 {
            var sub: [AXUIElement] = []
            for child in level.prefix(24) {
                if text(child, "AXRole") == "AXStaticText" { names.append(text(child, "AXValue")) }
                else if text(child, "AXRole") == "AXGroup" { sub += children(child) }
            }
            level = sub
        }
    }
    return names.contains { value in
        let n = value.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
        return labels.contains { n == $0 || n.hasPrefix($0 + " ") }
    }
}

func find(_ marker: String, _ labels: [String], _ roles: [String], _ token: String = "") -> AXUIElement {
    let limit = Date().addingTimeInterval(22)
    repeat {
        var byLabel: [AXUIElement] = []
        for el in controls() where roles.contains(text(el, "AXRole")) {
            if token != "" && [text(el, "AXDOMIdentifier"), text(el, "AXIdentifier")].contains(token) {
                return el
            }
            if labeled(el, labels) { byLabel.append(el) }
        }
        if byLabel.count == 1 { return byLabel[0] }
        sleepBriefly()
    } while Date() < limit
    stop("missing_" + marker)
}

func press(_ node: AXUIElement, _ marker: String) {
    guard !app.isTerminated && AXUIElementPerformAction(node, kAXPressAction as CFString) == .success
    else { stop("press_" + marker) }
    sleepBriefly(0.65)
}

func key(_ code: CGKeyCode, _ chars: String = "", command: Bool = false) {
    guard !app.isTerminated else { stop("app_closed") }
    for isDown in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: isDown)
        else { stop("key_event") }
        event.flags = command ? .maskCommand : []
        if !chars.isEmpty {
            let units = Array(chars.utf16)
            event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
        }
        event.postToPid(pid)
        sleepBriefly(0.015)
    }
}

func fill(_ marker: String, _ label: [String], _ token: String, _ value: String, secret: Bool = false) {
    let fields = marker == "port" ? ["AXTextField", "AXComboBox", "AXIncrementor"] : ["AXTextField", "AXComboBox"]
    let target = find(marker, label, fields, token)
    let node = text(target, "AXRole") == "AXIncrementor"
        ? (children(target).first(where: { text($0, "AXRole") == "AXTextField" }) ?? target)
        : target
    if secret && text(node, "AXSubrole") != "AXSecureTextField" { stop("no_secure_control") }
    guard AXUIElementSetAttributeValue(node, kAXFocusedAttribute as CFString, kCFBooleanTrue) == .success
    else { stop("focus_" + marker) }
    let focusLimit = Date().addingTimeInterval(4)
    while attribute(node, "AXFocused") as? Bool != true {
        guard Date() < focusLimit else { stop("lost_focus_" + marker) }
        sleepBriefly(0.08)
    }
    key(0, command: true)
    key(51)
    for character in value { key(0, String(character)) }
    sleepBriefly()
    guard attribute(node, "AXFocused") as? Bool == true else { stop("changed_focus_" + marker) }
    if !secret {
        let current = attribute(node, "AXValue")
        guard (current as? String) == value || (current as? NSNumber)?.stringValue == value
        else { stop("binding_" + marker) }
    }
}

guard ["1","2"].contains(CommandLine.arguments[2]),
      let email = readLine(), let port = readLine(), let password = readLine(),
      email == (CommandLine.arguments[2] == "1" ? "password@waft.invalid" : "appcode@waft.invalid"),
      let p = Int(port), (1024...65535).contains(p), password.utf8.count == 32,
      password.allSatisfy({ $0.isHexDigit }) else { stop("fixture_input") }
_ = app.activate(options: [])
sleepBriefly()
if CommandLine.arguments[2] == "1" {
    // The released welcome control exists from the first frame. showButton()
    // focuses it when buttonShown becomes true. Earlier presses are ignored.
    let labels = ["Get started", "开始使用"]
    let intro = find("intro", labels, ["AXButton"])
    let ready = Date().addingTimeInterval(24)
    while attribute(intro, "AXFocused") as? Bool != true {
        if let focused = attribute(root, "AXFocusedUIElement"), CFEqual(focused, intro) { break }
        guard Date() < ready else { stop("intro_not_focused") }
        sleepBriefly(0.15)
    }
    print("proof intro_focused=1")
    press(intro, "intro")
    let gone = Date().addingTimeInterval(12)
    while controls().contains(where: { text($0, "AXRole") == "AXButton" && labeled($0, labels) }) {
        guard Date() < gone else { stop("intro_not_dismissed") }
        sleepBriefly()
    }
    print("proof intro_dismissed=1")
} else {
    press(find("tour", ["Skip tour", "跳过引导"], ["AXButton"]), "tour")
    press(find("add", ["Add account", "添加邮箱"], ["AXButton"]), "add")
}
press(find("custom", ["Custom mailbox", "自定义邮箱"], ["AXButton"]), "custom")
let only = find("receive_only", ["Receive only, without SMTP", "仅收信，不配置 SMTP"],
                ["AXCheckBox"], "waft-receive-only")
press(only, "receive_only")
guard (attribute(only, "AXValue") as? NSNumber)?.intValue == 1 else { stop("not_receive_only") }
fill("host", ["IMAP host", "IMAP 主机"], "waft-incoming-host", "127.0.0.1")
fill("port", ["IMAP port", "IMAP 端口"], "waft-imap-port", port)
fill("account", ["Email address", "邮箱地址"], "waft-account-email", email)
fill("secret", ["Password or app password", "密码 / 授权码 / App 专用密码"],
     "waft-account-password", password, secret: true)
key(36)
print("proof mac_control=submitted receive_only=1")
