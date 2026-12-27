import SwiftUI
import UserNotifications

/// What the system lets the app do about notifications.
nonisolated enum NotificationAccess {
    /// Nobody has been asked yet.
    case askable
    case denied, allowed

    #if DEBUG
    /// What a screenshot pretends the user answered.
    nonisolated(unsafe) static var pretended: NotificationAccess?
    #endif

    static func current() async -> NotificationAccess {
        #if DEBUG
        if let pretended { return pretended }
        #endif
        return switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
        case .notDetermined: .askable
        case .denied: .denied
        default: .allowed
        }
    }

    /// Asks the user, which the system does only once, and returns what they said.
    static func ask() async -> NotificationAccess {
        _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .badge, .sound])
        return await current()
    }
}

/// Which mail the phone tells about, and what it says.
struct NotificationSettings: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase
    @State private var access: NotificationAccess?
    @State private var refreshesInBackground = true
    /// What the switch shows. It goes on under the finger, and off again if the system says no.
    @State private var isOn = false

    var body: some View {
        @Bindable var prefs = app.prefs
        SettingsFrame("通知") {
            CellGroup {
                ToggleCell(
                    Text("新邮件通知"), detail: access == .denied ? Text("系统设置里没有允许 Waft 发通知") : nil,
                    isOn: Binding { isOn } set: { turn($0) }
                )
                if access == .denied {
                    SettingsActionRow(Text("去系统设置里允许")) { open(UIApplication.openNotificationSettingsURLString) }
                }
                if notifies {
                    ToggleCell(Text("显示邮件内容"), detail: Text("关闭后只提示“有新邮件”"), isOn: app.binding(\.showNotificationDetails))
                    ToggleCell(Text("App 图标显示未读数"), isOn: $prefs.badge)
                }
            }
            CellGroup(Text("验证码"), footer: Text("验证码到了，从屏幕顶部弹出，点一下就复制，复制后自动标为已读。锁屏时在通知里直接复制。")) {
                ToggleCell(Text("在顶部显示登录验证码"), isOn: app.binding(\.signInNotch))
            }
            if notifies {
                CellGroup(Text("哪些邮件会提醒")) {
                    ForEach(app.accounts) { account in
                        SettingsMenuRow(Text(verbatim: app.name(of: account)), choices: [
                            SettingsChoice(.all, Text("全部来信")),
                            SettingsChoice(.important, Text("只有往来邮件和验证码")),
                            SettingsChoice(.none, Text("不提醒")),
                        ], selection: scope(of: account))
                    }
                }
            }
            CellGroup(
                Text("关于后台收信"),
                footer: Text("Waft 没有自己的服务器，手机直接从邮箱收信。App 不在前台时，由系统决定多久收一次，提醒可能晚几分钟到几十分钟。")
            ) {
                Button { open(UIApplication.openSettingsURLString) } label: {
                    Cell(Text("后台 App 刷新")) { CellValue(refreshesInBackground ? Text("开") : Text("关")) }
                }
                .buttonStyle(.cell)
                .accessibilityHint("在系统设置里选择")
            }
        }
        .animation(Motion.standard, value: notifies)
        .animation(Motion.standard, value: access)
        .onChange(of: notifies, initial: true) { isOn = notifies }
        // The answer may have changed while the user was in the system's settings.
        .task(id: scenePhase) {
            guard scenePhase == .active else { return }
            refreshesInBackground = UIApplication.shared.backgroundRefreshStatus == .available
            access = await .current()
        }
    }

    /// Whether anything is announced at all.
    private var notifies: Bool {
        app.settings.newMailNotifications && (access == nil || access == .allowed)
    }

    private func turn(_ on: Bool) {
        isOn = on
        app.updateSettings { $0.newMailNotifications = on }
        guard on else { return }
        Task {
            access = await .ask()
            isOn = notifies
        }
    }

    private func scope(of account: Account) -> Binding<Prefs.NotifyScope> {
        Binding { app.prefs.notifyScopes[account.id] ?? .all } set: { app.prefs.notifyScopes[account.id] = $0 }
    }

    private func open(_ settings: String) {
        if let url = URL(string: settings) { openURL(url) }
    }
}
