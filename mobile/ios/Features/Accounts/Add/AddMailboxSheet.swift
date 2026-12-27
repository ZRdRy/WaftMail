import SwiftUI

/// Adding a mailbox: pick the service, sign in, and mail starts coming in.
struct AddMailboxSheet: View {
    var start: AddMailboxStart
    @Environment(AppModel.self) private var app

    var body: some View { AddMailboxFlow(app: app, start: start) }
}

private struct AddMailboxFlow: View {
    var start: AddMailboxStart
    @State private var model: AddMailboxModel
    @Environment(\.dismiss) private var dismiss

    init(app: AppModel, start: AddMailboxStart) {
        self.start = start
        let model = AddMailboxModel(app: app)
        if start == .backup { model.restore() }
        _model = State(initialValue: model)
    }

    var body: some View {
        NavigationStack(path: $model.path) {
            ProviderGrid(model: model)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button(role: .close) { dismiss() }.tint(.ink) }
                }
                .navigationDestination(for: AddMailboxModel.Page.self) { page in
                    switch page {
                    case .form: MailboxForm(model: model)
                    case .connecting: ConnectingPage(model: model)
                    case .connected: ConnectedPage(model: model)
                    // Once there are mailboxes, all that can be done with the backup.
                    case .backup(let isFirst):
                        SheetPage(isFirst ? Text("从备份恢复") : Text("备份与同步")) { BackupContent(model: model.backup, isRestoring: isFirst) }
                    }
                }
        }
        .webSignInPage(while: model.isConnecting)
        .interactiveDismissDisabled(model.holdsSheet)
        .sheetStyle()
        .onChange(of: model.app.iCloud.work) { before, _ in
            // The mailboxes of the other devices are here: there is nothing left to add.
            if before == .turningOn, model.path.isEmpty, model.app.iCloud.isOn, !model.app.accounts.isEmpty { dismiss() }
        }
        // The welcome page does so itself.
        .task { if !model.app.accounts.isEmpty { await model.app.iCloud.follow() } }
        .task {
            if case .provider(let kind) = start { model.pick(.of(kind)) }
            await model.load()
            #if DEBUG
            if let scene = Launch.scene { model.show(scene) }
            #endif
        }
    }
}

/// The services to choose from.
private struct ProviderGrid: View {
    var model: AddMailboxModel

    var body: some View {
        let iCloud = model.app.iCloud, waiting = iCloud.waiting.count
        SheetPage(Text("添加邮箱")) {
            Text(iCloud.isOn
                ? "选一个邮箱服务。密码和令牌存在钥匙串里，也会加密后同步到你的其他设备。"
                : "选一个邮箱服务。密码和令牌只存在这台手机的钥匙串里。")
                .font(15).foregroundStyle(.ink2).lineSpacing(3)
                .balanced()
                .padding(.horizontal, 24)
                .padding(.bottom, 14)
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 10), count: 3), spacing: 10) {
                ForEach(model.services) { service in
                    Button { model.pick(service) } label: { ServiceCard(service: service) }.buttonStyle(.pressable)
                }
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 20)
            CellGroup {
                if waiting > 0 || iCloud.work == .turningOn {
                    Button { iCloud.turnOn() } label: {
                        Cell(
                            Text(iCloud.work == nil ? "从 iCloud 带回 \(waiting) 个邮箱" : "正在带回邮箱…"),
                            detail: Text("和你的其他设备用同一套邮箱和设置")
                        ) { CellIcon("icloud") } trailing: { if iCloud.work == nil { CellValue() } else { ProgressView() } }
                    }
                    .disabled(iCloud.work != nil)
                }
                Button { model.pick(.other) } label: {
                    Cell(Text("其他邮箱"), detail: Text("自动查找服务器，支持 IMAP 和 POP3")) { CellIcon("at") } trailing: { CellValue() }
                }
                Button(action: model.restore) {
                    Cell(Text("从备份恢复"), detail: Text("用 WebDAV 里的备份一次登录所有邮箱")) {
                        CellIcon("clock.arrow.circlepath")
                    } trailing: {
                        CellValue()
                    }
                }
            }
            .buttonStyle(.cell)
        }
    }
}

private struct ServiceCard: View {
    var service: MailService

    var body: some View {
        VStack(spacing: 9) {
            ProviderIcon(provider: service.kind, size: 40, radius: 13)
            Text(service.name).font(14).lineLimit(1).minimumScaleFactor(0.8)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, minHeight: 96)
        .background(.sheetCard, in: .rect(cornerRadius: 24, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}
