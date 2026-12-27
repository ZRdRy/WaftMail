import SwiftUI

/// Settings › Backup: sync with the user's other devices through iCloud, and the mailboxes'
/// set-up, and if wanted their logins, on a drive of the user's own.
struct BackupPage: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        AccountFrame(Text("备份与同步")) { BackupContent(model: BackupModel(app: app)) }
    }
}

/// Connecting to the drive and everything after that. While there is no mailbox yet, it gets
/// back those of another device.
struct BackupContent: View {
    var isRestoring: Bool
    @State private var model: BackupModel
    /// The switch is on, but no drive is connected yet.
    @State private var wantsSync = false
    /// The question about stopping is on the screen.
    @State private var isStopping = false
    @State private var logins: LoginBackupSheet?

    init(model: BackupModel, isRestoring: Bool = false) {
        self.isRestoring = isRestoring
        _model = State(initialValue: model)
    }

    var body: some View {
        let isOn = model.isConnected ? !isStopping && model.work != .disconnecting : wantsSync
        VStack(spacing: 0) {
            if isRestoring, !model.isConnected {
                Text("连上另一台设备同步用的网盘，邮箱会一次恢复到这台手机。")
                    .font(15).foregroundStyle(.ink2).lineSpacing(3)
                    .balanced()
                    .padding(.horizontal, 24)
                    .padding(.bottom, 20)
            }
            if !isRestoring {
                ICloudGroups()
                CellGroup(footer: Text("把邮箱账号配置加密后存到你自己的网盘，换手机或在电脑上装 Waft 时一次恢复。")) {
                    ToggleCell(Text("用 WebDAV 同步"), isOn: Binding { isOn } set: { turn($0) }).disabled(model.status == nil)
                }
            }
            if model.isConnected {
                if isRestoring { RestoredMailboxes(model: model) { logins = .restore } } else { connected.transition(.opacity) }
            } else if isRestoring || isOn {
                WebDavFormView(model: model, isRestoring: isRestoring).transition(.opacity)
            }
        }
        .animation(Motion.standard, value: model.isConnected)
        .animation(Motion.standard, value: isOn)
        .onChange(of: model.isConnected) { wantsSync = false }
        .onChange(of: model.app.toasts.question == nil) { if model.app.toasts.question == nil { isStopping = false } }
        .sheets(sheet) {
            switch $0 {
            case .certificate(let certificate): CertificateSheet(certificate: certificate) { model.trust($0, isRestoring: isRestoring) }
            case .plan(let plan): SyncPlanSheet(model: model, plan: plan)
            case .logins(let sheet): sheet.view(for: model)
            }
        }
        .task(id: AccountSyncWatch.shared.changes) {
            AccountSyncWatch.shared.listen(to: model.app)
            await model.load()
        }
        #if DEBUG
        .task { if let scene = Launch.scene { wantsSync = model.show(scene) } }
        #endif
    }

    /// What stands in front of the page. A drive at home can answer before the question about its
    /// certificate has left, so they take turns.
    private enum Sheet: Identifiable {
        case certificate(WebDavCertificate)
        case plan(BackupModel.Plan)
        case logins(LoginBackupSheet)

        var id: String {
            switch self {
            case .certificate(let certificate): "certificate \(certificate.id)"
            case .plan(let plan): "plan \(plan.id)"
            case .logins(let sheet): "logins \(sheet.id)"
            }
        }
    }

    private var sheet: Binding<Sheet?> {
        Binding {
            if let certificate = model.certificate { return .certificate(certificate) }
            if let plan = model.plan { return .plan(plan) }
            return logins.map(Sheet.logins)
        } set: { value in
            guard value == nil else { return }
            if model.certificate != nil { model.certificate = nil } else if model.plan != nil { model.plan = nil } else { logins = nil }
        }
    }

    private func turn(_ on: Bool) {
        model.job.issue = nil
        guard model.isConnected else { return wantsSync = on }
        guard !on else { return }
        isStopping = true
        model.app.toasts.ask(Question(
            title: "停止同步？", text: "这台手机上的邮箱和网盘里的加密备份都会保留。", confirm: "停止同步", isDestructive: true
        ) { model.disconnect() })
    }

    @ViewBuilder private var connected: some View {
        let status = model.status
        CellGroup(Text("网盘")) {
            Cell(Text("地址")) { CellValue(Text(verbatim: Self.place(status?.url)), mark: .none).truncationMode(.middle) }
        }
        CellGroup(Text("状态")) {
            Cell(Text("\(status?.accountCount ?? 0) 个邮箱")) {
                CellValue(status?.lastSyncedAt.map { Self.synced(Date(ms: $0)) } ?? Text("还没有同步过"), mark: .none)
            }
            if let problem = status?.issue {
                Cell(Text(CoreText.localized(problem)).font(.subheadline).foregroundStyle(.amber))
            }
            Button { model.syncNow() } label: {
                Cell(Text(model.work == .syncing ? "正在同步…" : "立即同步").foregroundStyle(.brandText)) {
                    if model.work == .syncing { ProgressView() }
                }
            }
            .buttonStyle(.cell)
            .disabled(model.work != nil)
        }
        if AccountSyncWatch.shared.isAskingForNetwork { NetworkQuestionNote() }
        if let issue = model.job.issue { IssueCard(issue: issue).padding(.bottom, 22) }
        LoginBackupGroup(model: model, sheet: $logins)
    }

    /// The folder without what every address starts with.
    private static func place(_ url: String?) -> String {
        guard let url else { return "" }
        return String(url.trimmingPrefix("https://")).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
    }

    static func synced(_ date: Date) -> Text {
        -date.timeIntervalSinceNow < 60 ? Text("刚刚同步") : Text("同步于 \(DateText.full(date))")
    }
}

/// What connecting to a drive asks for.
private struct WebDavFormView: View {
    @Bindable var model: BackupModel
    var isRestoring: Bool
    @FocusState private var focus: EntryField?
    @State private var page: WebPage?
    @State private var clipboard = ClipboardWatch()

    var body: some View {
        VStack(spacing: 0) {
            CellGroup(Text("网盘"), footer: advice) {
                Picker(selection: $model.form.drive) {
                    ForEach(WebDavDrive.allCases, id: \.self) { Text($0.name).tag($0) }
                } label: {
                    Text("网盘")
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 16)
                .frame(minHeight: 52)
                .sensoryFeedback(.selection, trigger: model.form.drive)
                EntryTextCell(
                    Text("地址"), text: $model.form.folder, prompt: Text(verbatim: model.form.drive.folderPrompt), kind: .host,
                    field: .folder, focus: $focus
                ) { focus = .user }
                EntryTextCell(
                    Text("用户名"), text: $model.form.user, prompt: Text(model.form.drive.userPrompt), kind: .user, field: .user, focus: $focus
                ) { focus = .webPassword }
                SecretCell(
                    Text(model.form.drive.passwordLabel), text: $model.form.password, prompt: Text(model.form.drive.passwordLabel),
                    clipboard: clipboard, field: .webPassword, isOneOfSeveral: true, focus: $focus, submit: .next
                ) { focus = .passphrase }
                SecretCell(
                    Text("同步密码"), text: $model.form.passphrase, prompt: Text("至少 12 个字符"), field: .passphrase, isOneOfSeveral: true,
                    focus: $focus, submit: .go, onSubmit: connect
                )
            }
            .padding(.bottom, model.form.drive.guide == nil ? 0 : -14)
            if let guide = model.form.drive.guide {
                LinkButton("查看设置方法", size: 13) {
                    focus = nil
                    page = WebPage(guide)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 32)
                .padding(.bottom, 14)
            }
            if let issue = model.job.issue { IssueCard(issue: issue).padding(.bottom, 22) }
            Button(action: connect) { BusyLabel(Text("连接并预览"), busy: Text("正在连接…"), isBusy: model.work == .connecting) }
                .buttonStyle(.wide())
                .disabled(model.work != nil)
                .padding(.horizontal, 16)
                .padding(.bottom, 22)
            if AccountSyncWatch.shared.isAskingForNetwork { NetworkQuestionNote() }
        }
        .servicePage($page) { clipboard.look() }
    }

    private var advice: Text {
        isRestoring
            ? Text("和另一台设备上填的一样：同一个文件夹，同一个同步密码。")
            : Text("\(String(localized: model.form.drive.preparation))\n同步密码由你来定，换设备时用它解密。忘了就解不开，请记在密码管理器里。")
    }

    private func connect() { focus = model.connect(isRestoring: isRestoring) }
}

/// While iOS asks whether Waft may use the local network: the connection goes on by itself once
/// that is allowed, there or in the system's settings.
private struct NetworkQuestionNote: View {
    private let hint: LocalizedStringResource = "请在系统提示中点“允许”，Waft 会接着连接。"
    @Environment(\.openURL) private var openURL

    var body: some View {
        VStack(spacing: 0) {
            Text(hint).font(14).foregroundStyle(.ink2).lineSpacing(2).balanced()
            LinkButton("没看到提示？去系统设置打开", size: 14) { openURL.waftSettings() }
        }
        .frame(maxWidth: .infinity)
        .padding(.horizontal, 24)
        .padding(.top, -10)
        .padding(.bottom, 20)
        .transition(.opacity)
        .onAppear { AccessibilityNotification.Announcement(String(localized: hint)).post() }
    }
}

/// The mailboxes that came back, and what they still need.
private struct RestoredMailboxes: View {
    var model: BackupModel
    var signIn: () -> Void

    var body: some View {
        let app = model.app, waiting = Set(model.waiting.map(\.id))
        VStack(spacing: 4) {
            Image(systemName: "checkmark")
                .font(.system(size: 34, weight: .bold))
                .foregroundStyle(.white)
                .frame(width: 74, height: 74)
                .background(.positive, in: .circle)
                .padding(.bottom, 14)
                .accessibilityHidden(true)
            Text("\(app.accounts.count) 个邮箱已恢复").font(24, .semibold).accessibilityAddTraits(.isHeader)
            Text(waiting.isEmpty ? "都已经登录，正在收信。" : "密码不在账号配置里。有恢复密钥就能一次登录，也可以逐个登录。")
                .font(15.5).foregroundStyle(.ink2).lineSpacing(3)
                .balanced()
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, 30)
        .padding(.bottom, 26)
        CellGroup {
            ForEach(app.accounts) { account in
                let isWaiting = waiting.contains(account.id)
                Button { app.router.present(.fixAccount(id: account.id)) } label: {
                    Cell(Text(verbatim: app.name(of: account)), detail: Text(verbatim: account.email)) {
                        ProviderIcon(provider: account.provider, email: account.email)
                    } trailing: {
                        if isWaiting { CellValue(Text("待登录")) } else { CellValue(mark: .tick) }
                    }
                }
                .buttonStyle(.cell)
                .disabled(!isWaiting)
                .containerValue(\.cellInset, 58)
            }
        }
        VStack(spacing: 8) {
            if !waiting.isEmpty { Button("用恢复密钥一次登录", action: signIn).buttonStyle(.wide()) }
            Button("进入收件箱") {
                app.scope = nil
                app.router.show([.list(.inbox)])
            }
            .buttonStyle(.wide(waiting.isEmpty ? .prominent : .plain))
        }
        .padding(.horizontal, 16)
    }
}
