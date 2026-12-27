import SwiftUI

/// The part of the backup page about iCloud: the switch, what is shared, and with which devices.
/// Nothing is shown in a copy of Waft that was not signed for iCloud.
struct ICloudGroups: View {
    @Environment(AppModel.self) private var app
    /// The question about stopping is on the screen.
    @State private var isStopping = false

    var body: some View {
        let iCloud = app.iCloud
        VStack(spacing: 0) {
            if let status = iCloud.status, status.access != .unsupported {
                switchGroup(status)
                if status.on, iCloud.work != .turningOff {
                    if let hold = status.hold {
                        HoldGroup(hold: hold).transition(.opacity)
                    } else if !status.devices.isEmpty {
                        DevicesGroup(devices: status.devices).transition(.opacity)
                    }
                }
            }
        }
        .animation(Motion.standard, value: iCloud.status)
        .animation(Motion.standard, value: iCloud.work)
        .onChange(of: app.toasts.question == nil) { if app.toasts.question == nil { isStopping = false } }
        .task { await iCloud.follow() }
    }

    private func switchGroup(_ status: ICloudStatus) -> some View {
        let iCloud = app.iCloud, waiting = iCloud.waiting.count
        let isOn = switch iCloud.work {
        case .turningOn: true
        case .turningOff: false
        default: status.on && !isStopping
        }
        let isSignedOut = status.access == .signedOut
        return CellGroup(footer: isSignedOut ? Text("请先在系统设置里登录 iCloud。") : Self.explanation) {
            ToggleCell(
                Text("用 iCloud 同步"), detail: waiting > 0 && !isOn ? Text("打开后会带回 \(waiting) 个邮箱") : nil,
                isOn: Binding { isOn } set: { turn($0) }
            )
            .disabled(iCloud.work != nil || isSignedOut && !status.on)
            if isOn {
                if iCloud.work != nil {
                    Cell(Text("正在同步…")) { ProgressView() }
                } else if status.hold == nil {
                    Cell(Text("\(status.mailboxes.count) 个邮箱")) {
                        if let synced = status.lastSyncedAt { CellValue(BackupContent.synced(Date(ms: synced)), mark: .none) }
                    }
                }
                ForEach(problems(of: status), id: \.self) { Cell(Text(verbatim: $0).font(.subheadline).foregroundStyle(.amber)) }
            }
        }
    }

    private static let explanation = Text("你的 iPhone、iPad 和 Mac 会用同一套邮箱、签名、模板、待办和 AI 设置，新设备不用再登录一遍。内容加密后才存进你的 iCloud，邮件本身不会存进去。")

    private func problems(of status: ICloudStatus) -> [String] {
        let tooLong = status.longTemplates.map { String(localized: "模板“\($0)”") } + status.longSignatures.map { String(localized: "\($0) 的签名") }
        return [
            status.issue.map(CoreText.localized),
            tooLong.isEmpty ? nil : String(localized: "太长，没有同步：\(tooLong.joined(separator: String(localized: "、")))"),
        ].compactMap(\.self)
    }

    private func turn(_ on: Bool) {
        guard !on else { return app.iCloud.turnOn() }
        isStopping = true
        app.toasts.ask(Question(
            title: "停止用 iCloud 同步？", text: "这台手机上的邮箱和设置都会保留，其他设备照常同步。", confirm: "停止同步", isDestructive: true
        ) { app.iCloud.turnOff() })
    }
}

/// The devices that share the same mailboxes, and the way to end it for all of them.
private struct DevicesGroup: View {
    var devices: [ICloudStatus.Device]
    @Environment(AppModel.self) private var app

    var body: some View {
        CellGroup(Text("正在同步的设备")) {
            ForEach(Array(devices.enumerated()), id: \.offset) { _, device in
                Cell(Text(verbatim: device.name)) {
                    CellIcon(icon(of: device), .ink2)
                } trailing: {
                    CellValue(device.thisDevice ? Text("这台手机") : Text(verbatim: Self.lastSeen(device)), mark: .none)
                }
                .containerValue(\.cellInset, 58)
            }
            Button { eraseAll() } label: { Cell(Text("删除 iCloud 里的数据").foregroundStyle(.danger)) }
                .buttonStyle(.cell)
                .disabled(app.iCloud.work != nil)
        }
    }

    private func icon(of device: ICloudStatus.Device) -> String {
        switch device.kind {
        case "iphone": "iphone"
        case "ipad": "ipad"
        default: "macbook"
        }
    }

    /// Only the day is known, as counted in Greenwich.
    private static func lastSeen(_ device: ICloudStatus.Device) -> String {
        let noon = Date(ms: device.lastSeen).addingTimeInterval(12 * 3600)
        return switch DateText.days(from: noon, to: .now) {
        case ..<1: String(localized: "今天")
        case 1: String(localized: "昨天")
        default: DateText.day(noon)
        }
    }

    private func eraseAll() {
        app.toasts.ask(Question(
            title: "删除 iCloud 里的数据？", text: "所有设备都会停止同步，各自的邮箱和设置都会保留。", confirm: "删除", isDestructive: true
        ) { app.iCloud.turnOff(erasing: true) })
    }
}

/// Why sync waits, and what can be done about it.
private struct HoldGroup: View {
    var hold: ICloudStatus.Hold
    @Environment(AppModel.self) private var app

    var body: some View {
        CellGroup {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 10) {
                    Text(hold == .key ? "正在等 iCloud 钥匙串" : "iCloud 里的数据不见了").font(17, .semibold)
                    Spacer(minLength: 0)
                    if hold == .key { ProgressView() }
                }
                Text(
                    hold == .key
                        ? "解密用的钥匙由 iCloud 钥匙串送来，通常只要几分钟。一直没有来的话，请在每台设备的系统设置里打开 iCloud 的“密码”。"
                        : "可能是在系统设置里删除了，或者换了 Apple 账户。这台手机上的邮箱和设置都还在。"
                )
                .font(14.5)
                .foregroundStyle(.ink2)
                .lineSpacing(2.5)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 13)
            .accessibilityElement(children: .combine)
            Button { hold == .key ? startOver() : app.iCloud.upload() } label: {
                Cell(Text(hold == .key ? "用这台手机上的内容重新开始" : "重新存入 iCloud").foregroundStyle(.brandText))
            }
            .buttonStyle(.cell)
            .disabled(app.iCloud.work != nil)
        }
    }

    private func startOver() {
        app.toasts.ask(Question(
            title: "用这台手机上的内容重新开始？", text: "iCloud 里现有的内容会被换掉。", confirm: "重新开始", isDestructive: true
        ) { app.iCloud.upload() })
    }
}
