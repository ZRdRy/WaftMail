// Disposable test guest only. Observe this app's window, never the desktop or other apps.
// Use existing accessibility privileges only. Do not ask for TCC grants or change input sources.
import AppKit
import ApplicationServices
import Security
import Vision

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
if ["vault", "store_status"].contains(CommandLine.arguments[2]) {
    // Only metadata for this application's disposable keychain. No returned data.
    guard let location = readLine(), let expected = readLine() else { stop("vault_input") }
    var store: SecKeychain?
    guard SecKeychainOpen(location, &store) == errSecSuccess, let chain = store else { stop("vault_open") }
    if CommandLine.arguments[2] == "store_status" {
        var state: UInt32 = 0
        guard SecKeychainGetStatus(chain, &state) == errSecSuccess else { stop("vault_status_error") }
        let unlocked = (state & UInt32(kSecUnlockStateStatus)) != 0
        print(unlocked ? "proof mac_control=vault_unlocked" : "proof mac_control=vault_locked")
        exit(0)
    }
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

func controls(includingText: Bool = false) -> [AXUIElement] {
    guard let window = attribute(root, "AXFocusedWindow") ?? attribute(root, "AXMainWindow"),
          CFGetTypeID(window) == AXUIElementGetTypeID() else { return [] }
    var found: [AXUIElement] = []
    var stack = [window as! AXUIElement]
    var seen = 0
    while let node = stack.popLast() {
        seen += 1
        guard seen <= 4096 else { stop("tree_limit") }
        let role = text(node, "AXRole")
        if ["AXButton", "AXTextField", "AXCheckBox", "AXComboBox", "AXIncrementor"].contains(role)
            || (includingText && role == "AXStaticText") {
            found.append(node)
        }
        stack += children(node).reversed()
    }
    return found
}

func labeled(_ node: AXUIElement, _ labels: [String], exact: Bool = false) -> Bool {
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
        return labels.contains { n == $0 || (!exact && n.hasPrefix($0 + " ")) }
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

// Only during onboarding, before typing anything in this form. Restrict the
// image to the installed bundle's window, and retain no pixels or strings.
func visibleCustomMailbox() -> Bool {
    guard CGPreflightScreenCaptureAccess(), app.isActive, !app.isTerminated,
          let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
                as? [[String: Any]],
          let win = windows.first(where: { ($0[kCGWindowOwnerPID as String] as? Int32) == pid
              && ($0[kCGWindowLayer as String] as? Int) == 0 }),
          let id = win[kCGWindowNumber as String] as? Int,
          let box = win[kCGWindowBounds as String] as? [String: CGFloat],
          let x = box["X"], let y = box["Y"], let width = box["Width"], let height = box["Height"],
          width >= 600, height >= 400 else { return false }
    let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
    defer { try? FileManager.default.removeItem(at: tmp) }
    let snap = Process()
    snap.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    snap.arguments = ["-x","-o","-l",String(id),tmp.path]
    do { try snap.run() } catch { return false }
    snap.waitUntilExit()
    guard snap.terminationStatus == 0 else { return false }
    let request = VNRecognizeTextRequest()
    request.recognitionLanguages = ["en-US","zh-Hans"]
    request.recognitionLevel = .accurate
    request.customWords = ["Custom mailbox", "Add email account", "自定义邮箱", "添加邮箱账号"]
    do { try VNImageRequestHandler(url: tmp).perform([request]) } catch { return false }
    var title = false
    var buttons: [CGPoint] = []
    for item in request.results ?? [] {
        guard let candidate = item.topCandidates(1).first, candidate.confidence >= 0.55 else { continue }
        let value = candidate.string.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if ["add email account","添加邮箱账号"].contains(value) { title = true }
        let rect = item.boundingBox
        if ["custom mailbox","自定义邮箱"].contains(value) {
            buttons.append(CGPoint(x: x + width * rect.midX, y: y + height * (1 - rect.midY)))
        }
    }
    guard title && buttons.count == 1, app.isActive, !app.isTerminated else { return false }
    var hit: AXUIElement?
    guard AXUIElementCopyElementAtPosition(root, Float(buttons[0].x), Float(buttons[0].y), &hit) == .success,
          var target = hit else { return false }
    for _ in 0..<6 {
        if text(target, "AXRole") == "AXButton" {
            press(target, "custom")
            print("proof provider=verified_window")
            return true
        }
        guard let parent = attribute(target, "AXParent"), CFGetTypeID(parent) == AXUIElementGetTypeID()
        else { return false }
        target = parent as! AXUIElement
    }
    return false
}

func knownCustom(_ node: AXUIElement) -> Bool {
    guard text(node, "AXRole") == "AXButton" else { return false }
    let labels = ["Custommailbox", "自定义邮箱"]
    let subtitles = ["Findsyourserversandconnectstoconfirmthem", "自动查找服务器，并实际连接确认收发地址"]
    for field in ["AXTitle","AXDescription","AXHelp","AXValue"] {
        var value = text(node, field).filter { !$0.isWhitespace }
        // ProviderIcon labels its SVG with "IMAP / SMTP". WebKit may
        // combine its name, the title and the subtitle in one AX name.
        if value.hasPrefix("IMAP/SMTP") { value.removeFirst("IMAP/SMTP".count) }
        if zip(labels, subtitles).contains(where: { value == $0.0 || value == $0.0 + $0.1 }) { return true }
    }
    return labeled(node, ["Custom mailbox","自定义邮箱"])
}

func chooseCustom() {
    let until = Date().addingTimeInterval(22)
    var dialog = false, provider = false, extras = false
    var lastCount = 0, buttonCount = 0
    repeat {
        let buttons = controls().filter { text($0, "AXRole") == "AXButton" }
        buttonCount = buttons.count
        let closedBy = buttons.contains { labeled($0, ["Close account setup", "关闭添加邮箱"]) }
        let gmail = buttons.contains { labeled($0, ["Gmail", "Google"]) }
        let outlook = buttons.contains { labeled($0, ["Outlook", "Microsoft"]) }
        dialog = closedBy
        provider = gmail && outlook
        var matches: [AXUIElement] = []
        for item in buttons where knownCustom(item) {
            if !matches.contains(where: { CFEqual(item, $0) }) { matches.append(item) }
        }
        lastCount = matches.count
        if lastCount == 1 && (dialog || provider) {
            press(matches[0], "custom")
            print("proof provider=unique_button")
            return
        }
        if !extras && until.timeIntervalSinceNow < 17 && matches.count < 2 {
            extras = true
            if visibleCustomMailbox() { return }
        }
        sleepBriefly()
    } while Date() < until
    print("proof dialog=\(dialog ? 1 : 0) provider_pair=\(provider ? 1 : 0) custom_count=\(lastCount) buttons=\(buttonCount)")
    stop("missing_custom")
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
    func focused() {
        guard app.isActive, !app.isTerminated, attribute(node, "AXFocused") as? Bool == true
        else { stop("changed_focus_" + marker) }
    }
    func visibleValue() -> String? {
        guard !secret else { stop("private_field") }
        let raw = attribute(node, "AXValue")
        return (raw as? String) ?? (raw as? NSNumber)?.stringValue
    }
    // WebKit updates the focused editor asynchronously. Don't send select-all
    // into an empty host field or move on to the email field on stale AX data.
    sleepBriefly(0.12)
    focused()
    for attempt in 0..<(marker == "host" && !secret ? 2 : 1) {
        if secret || marker != "host" || visibleValue() != "" {
            key(0, command: true)
            key(51)
            if marker == "host" && !secret {
                let limit = Date().addingTimeInterval(2)
                while visibleValue() != "" {
                    focused()
                    guard Date() < limit else { stop("host_not_cleared") }
                    sleepBriefly(0.08)
                }
            }
        }
        for character in value {
            focused()
            key(0, String(character))
            if attempt > 0 { sleepBriefly(0.08) }
        }
        sleepBriefly()
        focused()
        if secret { return }
        let limit = Date().addingTimeInterval(3)
        repeat {
            focused()
            if visibleValue() == value {
                sleepBriefly(0.10)
                focused()
                if visibleValue() == value { return }
            }
            sleepBriefly(0.08)
        } while Date() < limit
        if attempt == 0 && marker == "host" {
            print("proof mac_control=refill_host")
            continue
        }
        stop("binding_" + marker + (visibleValue() == nil ? "_unavailable" : "_mismatch"))
    }
    stop("binding_" + marker)
}

// A separate data-only proof. The only payload is a recipient-free local
// draft on this disposable desktop. No send commands or system panels.
if CommandLine.arguments[2] == "draft" {
    let env = ProcessInfo.processInfo.environment
    guard env["WAFT_EDITOR_ONLY"] == "1",
          let directory = env["RUNNER_TEMP"],
          app.bundleURL?.standardizedFileURL.path == directory + "/Waft Install/Waft.app",
          app.executableURL?.lastPathComponent == "Waft" else { stop("editor_owner") }
    let file = URL(fileURLWithPath: directory).appendingPathComponent("offline-attachment.txt")
    guard let bytes = try? Data(contentsOf: file), bytes == Data("Offline sample · 附件\n".utf8)
    else { stop("editor_input") }
    _ = app.activate(options: [])
    sleepBriefly()
    let names = ["Compose", "写邮件", "寫郵件", "Redactar", "Rédiger", "新規作成"]
    let titles = ["邮件主题", "Message subject", "Asunto del mensaje", "Objet du message", "メールの件名", "郵件主題"]
    func choose(_ role: String, _ choices: [String], _ id: String) -> AXUIElement {
        let deadline = ProcessInfo.processInfo.systemUptime + 20
        repeat {
            let matching = controls().filter { n in
                text(n, "AXRole") == role &&
                    ["AXDescription", "AXTitle", "AXPlaceholderValue"].contains { choices.contains(text(n, $0)) }
            }
            if matching.count > 1 { stop("ambiguous_" + id) }
            if let target = matching.first, app.isActive { return target }
            sleepBriefly()
        } while !app.isTerminated && ProcessInfo.processInfo.systemUptime < deadline
        stop("missing_" + id)
    }
    let compose = choose("AXButton", names, "compose")
    press(compose, "compose")
    let title = choose("AXTextField", titles, "subject")
    guard text(title,"AXValue").isEmpty,
          AXUIElementSetAttributeValue(title, kAXFocusedAttribute as CFString, kCFBooleanTrue) == .success
    else { stop("editor_not_blank") }
    func requireFocus(_ node: AXUIElement, _ which: String) {
        guard app.isActive && !app.isTerminated, attribute(node, "AXFocused") as? Bool == true
        else { stop("editor_focus_" + which) }
    }
    sleepBriefly()
    for c in "Offline draft preservation" {
        requireFocus(title, "subject")
        key(0, String(c))
    }
    sleepBriefly()
    requireFocus(title, "subject")
    guard text(title, "AXValue") == "Offline draft preservation" else { stop("editor_subject") }
    key(48)
    sleepBriefly(0.5)
    guard let focused = attribute(root, "AXFocusedUIElement"),
          CFGetTypeID(focused) == AXUIElementGetTypeID() else { stop("editor_no_focus") }
    let body = focused as! AXUIElement
    guard text(body, "AXRole") == "AXTextArea" else { stop("editor_not_body") }
    for c in "Local editor retention check" {
        requireFocus(body, "body")
        key(0, String(c))
    }
    sleepBriefly()
    requireFocus(body, "body")
    // Never read another clipboard item or replace pre-existing contents.
    // Use the installed WebKit paste handler on this private GitHub guest.
    let board = NSPasteboard.general
    guard (board.types ?? []).isEmpty else { stop("pasteboard_in_use") }
    requireFocus(body, "paste")
    board.clearContents()
    guard board.writeObjects([file as NSURL]) else { stop("pasteboard_file") }
    let revision = board.changeCount
    guard app.isActive && !app.isTerminated, attribute(body, "AXFocused") as? Bool == true else {
        if board.changeCount == revision { board.clearContents() }
        stop("editor_changed")
    }
    print("proof mac_control=draft_body")
    key(9, command: true)
    sleepBriefly(2)
    guard board.changeCount == revision else { stop("pasteboard_changed") }
    board.clearContents()
    print("proof mac_control=draft_file")
    exit(0)
}

// One normal Quit command to this copy of Waft, never a generic keypress
// on the desktop. The caller must independently observe a clean exit.
if CommandLine.arguments[2] == "quit_gpui" {
    let env = ProcessInfo.processInfo.environment
    guard env["WAFT_DIRECT_ROLLBACK"] == "1", env["DELIVERY"] == "intel",
          let directory = env["RUNNER_TEMP"],
          app.bundleURL?.standardizedFileURL.path == directory + "/Waft Install/Waft.app",
          app.executableURL?.lastPathComponent == "Waft",
          !app.isTerminated else { stop("quit_owner") }
    _ = app.activate(options: [])
    let limit = ProcessInfo.processInfo.systemUptime + 3
    while !app.isActive && !app.isTerminated && ProcessInfo.processInfo.systemUptime < limit {
        sleepBriefly(0.1)
    }
    guard app.isActive && !app.isTerminated else { stop("quit_inactive") }
    key(12, command: true)
    print("proof mac_control=quit_requested")
    exit(0)
}

// Only the released app, with external connections blocked. The manual
// failure notice is distinct from a background check (no user message).
if CommandLine.arguments[2] == "check_update" {
    let env = ProcessInfo.processInfo.environment
    guard env["WAFT_OFFLINE_UPDATE"] == "1",
          let directory = env["RUNNER_TEMP"],
          app.bundleURL?.standardizedFileURL.path == directory + "/Waft Install/Waft.app",
          app.executableURL?.lastPathComponent == "Waft" else { stop("updater_owner") }
    let versionLabels = ["Version 0.4.8 · A quiet desktop email client", "版本 0.4.8 · 安静的桌面邮箱客户端",
                         "版本 0.4.8 · 安靜的桌面電子郵件用戶端"]
    let errorLabels = ["Couldn't check for updates. Try again later.", "无法检查更新，请稍后重试",
                       "無法檢查更新，請稍後重試"]
    let checkLabels = ["Check for updates", "检查更新", "檢查更新"]
    let settingsLabels = ["Settings", "设置", "設定"]
    let closeLabels = ["Close settings", "关闭设置", "關閉設定"]
    _ = app.activate(options: [])
    sleepBriefly()
    func verifyOwner(_ node: AXUIElement) {
        var owner: pid_t = 0
        guard app.isActive && !app.isTerminated,
              AXUIElementGetPid(node, &owner) == .success, owner == pid else { stop("updater_owner") }
    }
    func button(_ names: [String], _ code: String, within: Double = 10) -> AXUIElement {
        let end = ProcessInfo.processInfo.systemUptime + within
        repeat {
            let choices = controls().filter { text($0, "AXRole") == "AXButton" && labeled($0, names, exact: true) }
            guard choices.count < 2 else { stop("ambiguous_" + code) }
            if let item = choices.first, attribute(item, "AXEnabled") as? Bool == true {
                verifyOwner(item)
                return item
            }
            sleepBriefly(0.1)
        } while ProcessInfo.processInfo.systemUptime < end
        stop("missing_" + code)
    }
    func visibleText(_ names: [String]) -> Bool {
        for item in controls(includingText: true) where text(item, "AXRole") == "AXStaticText" {
            let value = text(item, "AXValue").split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
            if names.contains(value) {
                verifyOwner(item)
                return true
            }
        }
        return false
    }
    func waitText(_ names: [String], _ present: Bool, _ code: String, within: Double) {
        let end = ProcessInfo.processInfo.systemUptime + within
        repeat {
            if visibleText(names) == present { return }
            sleepBriefly(0.12)
        } while ProcessInfo.processInfo.systemUptime < end
        stop(code)
    }
    for attempt in ["first", "second"] {
        let settings = button(settingsLabels, "settings")
        guard !visibleText(errorLabels) else { stop("existing_update_error") }
        verifyOwner(settings)
        press(settings, "settings")
        press(button(["About", "关于", "關於"], "about"), "about")
        waitText(versionLabels, true, "wrong_update_version", within: 8)
        let check = button(checkLabels, "check", within: 25)
        guard !visibleText(errorLabels) else { stop("unexpected_notice") }
        verifyOwner(check)
        guard AXUIElementPerformAction(check, kAXPressAction as CFString) == .success else { stop("press_update") }
        print("proof mac_control=check_" + attempt)
        sleepBriefly(0.25)
        // The modal can hide the application's sibling live region from
        // assistive technology. Close only Waft settings to observe it.
        _ = button(checkLabels, "reenabled", within: 25)
        let close = button(closeLabels, "close_settings")
        guard AXUIElementPerformAction(close, kAXPressAction as CFString) == .success else { stop("press_close") }
        waitText(errorLabels, true, "offline_notice_" + attempt, within: 6)
        print("proof mac_control=error_" + attempt)
        _ = button(settingsLabels, "returned")
        waitText(errorLabels, false, "notice_remaining", within: 12)
    }
    print("proof mac_control=offline_retry_complete")
    exit(0)
}

// Only after an observed timeout in the restored, signed 0.4.8 process.
// Do not touch any system dialog. At most one press, on Waft itself.
if CommandLine.arguments[2] == "recover" {
    guard app.bundleURL?.lastPathComponent == "Waft.app",
          app.bundleURL?.deletingLastPathComponent().lastPathComponent == "Waft Install",
          app.executableURL?.lastPathComponent == "Waft" else { stop("recovery_owner") }
    let labels = ["Sync mail", "同步邮箱", "同步信箱", "Sincronizar correo",
                  "Synchroniser le courrier", "メールを同期"]
    // Like provisioning, let the verified Waft window expose its web view.
    // Never activate a system prompt or press a guessed toolbar position.
    _ = app.activate(options: [])
    let deadline = ProcessInfo.processInfo.systemUptime + 3.5
    var reason = "recovery_no_window"
    repeat {
        sleepBriefly(0.2)
        guard !app.isTerminated else { stop("recovery_terminated") }
        let buttons = controls().filter { text($0, "AXRole") == "AXButton" }
        let matches = buttons.filter { node in
            ["AXTitle", "AXDescription"].contains(where: { labels.contains(text(node, $0)) })
        }
        guard matches.count < 2 else { stop("recovery_ambiguous") }
        if let button = matches.first {
            guard attribute(button, "AXEnabled") as? Bool == true else {
                print("proof mac_control=recovery_disabled")
                exit(0)
            }
            var owner: pid_t = 0
            guard AXUIElementGetPid(button, &owner) == .success, owner == pid,
                  app.isActive else { stop("recovery_owner") }
            press(button, "recover")
            print("proof mac_control=recovery_pressed")
            exit(0)
        }
        if !buttons.isEmpty { reason = "recovery_no_match" }
        else if attribute(root, "AXMainWindow") != nil { reason = "recovery_no_buttons" }
    } while ProcessInfo.processInfo.systemUptime < deadline
    print("proof mac_control=" + reason)
    exit(0)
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
chooseCustom()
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
