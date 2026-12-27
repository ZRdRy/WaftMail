import LocalAuthentication
import SwiftUI

/// Whether Waft asks who is holding the phone, and after how long away.
struct LockSettings: View {
    @Environment(AppModel.self) private var app
    @Environment(\.scenePhase) private var scenePhase
    @State private var method: OwnerCheck?
    /// What the switch shows. It moves under the finger, and back if the owner does not confirm.
    @State private var isOn = false

    var body: some View {
        @Bindable var prefs = app.prefs
        SettingsFrame("应用锁") {
            if let method {
                CellGroup(footer: Text(method.explanation)) {
                    ToggleCell(Text(method.lockTitle), isOn: Binding { isOn } set: { turn($0, method) }).disabled(method == .none && !isOn)
                    if prefs.lock {
                        SettingsMenuRow(Text("自动锁定"), choices: [
                            SettingsChoice(0, Text("立即")), SettingsChoice(1, Text("离开 1 分钟后")),
                            SettingsChoice(5, Text("离开 5 分钟后")), SettingsChoice(15, Text("离开 15 分钟后")),
                        ], selection: $prefs.autoLockMinutes)
                    }
                }
                if prefs.lock {
                    CellGroup { SettingsActionRow(Text("现在锁定")) { app.lockNow() } }
                }
            }
        }
        .animation(Motion.standard, value: prefs.lock)
        .onChange(of: prefs.lock, initial: true) { isOn = prefs.lock }
        // A passcode or a face may have been added in the system's settings meanwhile.
        .task(id: scenePhase) {
            guard scenePhase == .active else { return }
            let found = await OwnerCheck.current()
            withTransaction(.still) { method = found }
        }
    }

    /// Asked in both directions: whoever borrows the phone should not be able to turn it off.
    private func turn(_ on: Bool, _ method: OwnerCheck) {
        isOn = on
        Task {
            if await method.confirms(on ? "确认是你本人，再打开应用锁" : "确认是你本人，再关闭应用锁") { app.prefs.lock = on }
            isOn = app.prefs.lock
        }
    }
}

/// How this phone recognises its owner.
nonisolated enum OwnerCheck {
    case faceID, touchID, passcode, none

    /// Asking the system takes a moment.
    @concurrent static func current() async -> OwnerCheck {
        let context = LAContext()
        if context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil) {
            return context.biometryType == .touchID ? .touchID : .faceID
        }
        return context.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) ? .passcode : .none
    }

    var name: LocalizedStringResource {
        switch self {
        case .faceID: "面容 ID"
        case .touchID: "触控 ID"
        case .passcode, .none: "手机密码"
        }
    }

    var lockTitle: LocalizedStringResource {
        switch self {
        case .faceID: "用面容 ID 锁定 Waft"
        case .touchID: "用触控 ID 锁定 Waft"
        case .passcode, .none: "用密码锁定 Waft"
        }
    }

    var explanation: LocalizedStringResource {
        switch self {
        case .faceID: "打开 Waft 时先看一眼面容 ID。它保护的是 App 界面，不会额外加密手机上的文件。"
        case .touchID: "打开 Waft 时先按一下触控 ID。它保护的是 App 界面，不会额外加密手机上的文件。"
        case .passcode: "打开 Waft 时先输入手机密码。它保护的是 App 界面，不会额外加密手机上的文件。"
        case .none: "先在系统设置里给手机设一个密码，才能锁定 Waft。"
        }
    }

    /// Asks the owner to show their face or finger, or to enter the passcode of the phone. Once
    /// that has been taken off the phone there is nothing to ask for.
    @concurrent func confirms(_ reason: LocalizedStringResource) async -> Bool {
        guard self != .none else { return true }
        return (try? await LAContext().evaluatePolicy(.deviceOwnerAuthentication, localizedReason: String(localized: reason))) ?? false
    }
}
