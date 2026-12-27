import SwiftUI
import UniformTypeIdentifiers

/// The sheets about the sealed copy of the mailboxes' passwords.
enum LoginBackupSheet: String, Identifiable {
    /// Which mailboxes are in it.
    case choose
    case restore
    /// Going on with something that needs the recovery key after all.
    case retry, withdraw

    var id: String { rawValue }

    @ViewBuilder func view(for model: BackupModel) -> some View {
        switch self {
        case .choose: LoginBackupChoice(model: model)
        case .restore: LoginRestoreSheet(model: model)
        case .retry:
            RecoveryKeySheet(title: Text("重试备份"), confirm: Text("继续备份"), model: model) {
                _ = try await model.app.core.retryWebDavPasswords(recoveryKey: $0)
            }
        case .withdraw:
            RecoveryKeySheet(title: Text("撤回备份"), confirm: Text("继续撤回"), model: model) {
                _ = try await model.app.core.disableWebDavPasswords(recoveryKey: $0)
            }
        }
    }
}

/// The part of the page about the logins: whether they are backed up, and getting them back.
struct LoginBackupGroup: View {
    var model: BackupModel
    @Binding var sheet: LoginBackupSheet?
    @State private var job = SheetJob()
    /// The question about stopping is on the screen.
    @State private var isStopping = false

    var body: some View {
        let state = model.passwords
        let isOn = sheet == .choose || (state?.enabled == true && !isStopping && !job.isRunning)
        VStack(spacing: 0) {
            CellGroup(Text("登录凭据"), footer: Text("恢复密钥只在第一次备份时显示，请存在密码管理器里，换手机时要用。")) {
                ToggleCell(Text("一起备份邮箱登录"), detail: detail, isOn: Binding { isOn } set: { turn($0) })
                    .disabled(state == nil || state?.operation != nil || job.isRunning)
                switch state?.operation {
                case .backup:
                    action("重试备份") { finish(.retry) }
                    action("撤回备份") { askToWithdraw() }
                case .withdraw:
                    action("继续撤回") { finish(.withdraw) }
                case nil:
                    if state?.enabled == true { action("选择要备份的邮箱") { sheet = .choose } }
                    action("从备份恢复邮箱") { sheet = .restore }
                }
            }
            if let problem = state?.issue, issue == nil {
                Text(CoreText.localized(problem)).font(13).foregroundStyle(.amber)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 32)
                    .padding(.bottom, 22)
            }
            if let issue { IssueCard(issue: issue).padding(.bottom, 22) }
        }
        .animation(Motion.standard, value: state)
        .onChange(of: model.app.toasts.question == nil) { if model.app.toasts.question == nil { isStopping = false } }
    }

    private var issue: ConnectionIssue? { job.issue ?? model.loginIssue }

    private var detail: Text {
        switch model.passwords?.operation {
        case .backup: return Text("上次备份还没有得到确认").foregroundStyle(.amber)
        case .withdraw: return Text("还没有撤回完").foregroundStyle(.amber)
        case nil: break
        }
        guard let state = model.passwords, state.enabled else { return Text("换手机时一次登录所选的邮箱") }
        return Text("已备份 \(state.selectedIds.count) 个邮箱")
    }

    private func action(_ title: LocalizedStringResource, run: @escaping () -> Void) -> some View {
        Button {
            model.loginIssue = nil
            run()
        } label: {
            Cell(Text(title).foregroundStyle(.brandText))
        }
        .buttonStyle(.cell)
        .disabled(job.isRunning)
    }

    /// Turning it on starts with the choice of mailboxes.
    private func turn(_ on: Bool) {
        model.loginIssue = nil
        if on { sheet = .choose } else { askToWithdraw() }
    }

    private func askToWithdraw() {
        isStopping = true
        model.app.toasts.ask(Question(
            title: "关闭登录备份？", text: "会删掉这台手机存到网盘里的登录备份。已经登录的邮箱照常使用。", confirm: "关闭备份", isDestructive: true
        ) { finish(.withdraw) })
    }

    /// Goes on with what was interrupted. If this phone no longer has the key, it is asked for.
    private func finish(_ step: LoginBackupSheet) {
        job.run {
            let core = model.app.core
            let isDone = step == .retry
                ? try await core.retryWebDavPasswords(recoveryKey: nil)
                : try await core.disableWebDavPasswords(recoveryKey: nil)
            await model.load()
            if !isDone { sheet = step }
        } explain: { model.explain($0) }
    }
}

/// Choosing the mailboxes whose logins are backed up, and keeping the key they are sealed with.
private struct LoginBackupChoice: View {
    var model: BackupModel
    @State private var chosen: Set<String>
    /// The drive has a backup already, sealed with a key this phone does not have.
    @State private var needsKey = false
    @State private var key = ""
    @State private var clipboard = ClipboardWatch(includingEarlier: true)
    /// What the mail code has prepared; nothing is on the drive before it is confirmed.
    @State private var offer: WebDavCredentialBackup?
    @State private var hasSaved = false
    @State private var isOpen = true
    @State private var job = SheetJob()
    @FocusState private var focus: EntryField?
    @Environment(\.dismiss) private var dismiss

    init(model: BackupModel) {
        self.model = model
        let saved = model.passwords?.selectedIds ?? []
        _chosen = State(initialValue: Set(saved.isEmpty ? Self.eligible(model.app).map(\.id) : saved))
    }

    /// Only a password can be backed up; signing in on a web page has to be done on each device.
    private static func eligible(_ app: AppModel) -> [Account] {
        app.accounts.filter { $0.authMethod == .password && $0.provider != .demo && !$0.needsReauth }
    }

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(offer?.recoveryKey == nil ? Text("备份邮箱登录") : Text("保存恢复密钥"))
            if let key = offer?.recoveryKey { keep(key) } else { choose }
        }
        .fittedSheet()
        .interactiveDismissDisabled(job.isRunning)
        .onDisappear {
            isOpen = false
            if let token = offer?.token { cancel(token) }
        }
    }

    @ViewBuilder private var choose: some View {
        let accounts = Self.eligible(model.app)
        if accounts.isEmpty {
            BlankState(Text("没有可以备份的邮箱"), detail: Text("只有用密码或授权码登录的邮箱能备份。用网页登录的邮箱，换手机后重新登录一次就好。"), isSmall: true)
        } else {
            CellGroup(footer: Text("密码会先在手机上加密，再存到网盘。用网页登录的邮箱不在其中，换手机后重新登录一次就好。")) {
                ForEach(accounts) { account in
                    let isChosen = chosen.contains(account.id)
                    Button {
                        Haptic.tick()
                        if isChosen { chosen.remove(account.id) } else { chosen.insert(account.id) }
                    } label: {
                        Cell(Text(verbatim: model.app.name(of: account)), detail: Text(verbatim: account.email)) {
                            ProviderIcon(provider: account.provider, email: account.email)
                        } trailing: {
                            Image(systemName: isChosen ? "checkmark.circle.fill" : "circle")
                                .font(.system(size: 22))
                                .foregroundStyle(isChosen ? .brand : .ink4)
                        }
                    }
                    .buttonStyle(.cell)
                    .containerValue(\.cellInset, 58)
                    .accessibilityAddTraits(isChosen ? .isSelected : [])
                }
            }
            if needsKey {
                CellGroup(footer: Text("网盘里已经有一份登录备份。填上原来的恢复密钥，才能更新它。")) {
                    SecretCell(
                        Text("恢复密钥"), text: $key, prompt: Text(verbatim: "wv1-…"), clipboard: clipboard, focus: $focus, submit: .go,
                        onSubmit: prepare
                    )
                }
            }
            if offer?.replacesOtherDevice == true {
                Text("这份备份原来由另一台设备更新。继续后改由这台手机更新。")
                    .font(14).foregroundStyle(.ink2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 32)
                    .padding(.bottom, 14)
            }
            if let issue = job.issue { IssueCard(issue: issue).padding(.bottom, 14) }
            SheetFooter {
                Button { if let token = offer?.token { confirm(token) } else { prepare() } } label: {
                    BusyLabel(offer == nil ? Text("备份") : Text("改由这台手机备份"), busy: Text("正在备份…"), isBusy: job.isRunning)
                }
                .buttonStyle(.wide())
                .disabled(job.isRunning || chosen.isDisjoint(with: accounts.map(\.id)))
            }
        }
    }

    private func keep(_ key: String) -> some View {
        VStack(spacing: 0) {
            Text("换手机时要用它恢复登录。它只在这里显示一次，丢了谁也找不回来，请存到密码管理器里。")
                .font(15).foregroundStyle(.ink2).lineSpacing(3)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 24)
                .padding(.bottom, 16)
            CellGroup {
                Text(verbatim: key)
                    .font(17, .medium, design: .monospaced)
                    .lineSpacing(4)
                    .textSelection(.enabled)
                    .privacySensitive()
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(16)
                Button { copy(key) } label: { Cell(Text("拷贝").foregroundStyle(.brandText)) { CellIcon("doc.on.doc") } trailing: {} }
                    .buttonStyle(.cell)
                ShareLink(item: key) {
                    Cell(Text("存到密码管理器或文件…").foregroundStyle(.brandText)) { CellIcon("square.and.arrow.up") } trailing: {}
                }
                .buttonStyle(.cell)
            }
            CellGroup { ToggleCell(Text("我已经把恢复密钥存好了"), isOn: $hasSaved) }
            if let issue = job.issue { IssueCard(issue: issue).padding(.bottom, 14) }
            SheetFooter {
                Button { if let token = offer?.token { confirm(token) } } label: {
                    BusyLabel(Text("备份邮箱登录"), busy: Text("正在备份…"), isBusy: job.isRunning)
                }
                .buttonStyle(.wide())
                .disabled(!hasSaved || job.isRunning)
            }
        }
    }

    /// On this phone only, and not for long.
    private func copy(_ key: String) {
        UIPasteboard.general.setItems(
            [[UTType.utf8PlainText.identifier: key]], options: [.localOnly: true, .expirationDate: Date.now.addingTimeInterval(300)]
        )
        Haptic.success()
        model.app.toasts.show("已拷贝，5 分钟后自动清除", icon: "doc.on.doc")
    }

    private func prepare() {
        let accounts = Self.eligible(model.app).map(\.id).filter(chosen.contains)
        let typed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        if needsKey, typed.isEmpty { return focus = .secret }
        job.run {
            let offer = try await model.app.core.prepareWebDavPasswords(accounts, recoveryKey: needsKey ? typed : nil)
            guard let token = offer.token else {
                withAnimation(Motion.standard) { needsKey = true }
                focus = .secret
                return
            }
            guard isOpen else { return cancel(token) }
            key = ""
            withAnimation(Motion.standard) { self.offer = offer }
            // Without anything to decide or to write down, it goes on.
            if offer.recoveryKey == nil, !offer.replacesOtherDevice { try await finish(token) }
        } explain: { model.explain($0) }
    }

    private func confirm(_ token: String) {
        job.run { try await finish(token) } explain: { model.explain($0) }
    }

    private func finish(_ token: String) async throws {
        offer?.token = nil
        do {
            try await model.app.core.confirmWebDavPasswords(token: token)
            model.app.toasts.show("邮箱登录已加密备份", icon: "lock")
        } catch {
            // The page goes on from here: it knows whether the backup may have arrived after all.
            model.loginIssue = model.explain(error)
        }
        await model.load()
        dismiss()
    }

    private func cancel(_ token: String) { Task { [core = model.app.core] in try? await core.cancelWebDavRestore(token: token) } }
}

/// Asks for the recovery key and goes on with it.
private struct RecoveryKeySheet: View {
    var title: Text
    var confirm: Text
    var model: BackupModel
    var goOn: (String) async throws -> Void
    @State private var key = ""
    @State private var clipboard = ClipboardWatch(includingEarlier: true)
    @State private var job = SheetJob()
    @FocusState private var focus: EntryField?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(title)
            CellGroup(footer: Text("这台手机上没有保存恢复密钥。填上它才能继续。")) {
                SecretCell(
                    Text("恢复密钥"), text: $key, prompt: Text(verbatim: "wv1-…"), clipboard: clipboard, focus: $focus, submit: .go, onSubmit: run
                )
            }
            if let issue = job.issue { IssueCard(issue: issue).padding(.bottom, 14) }
            SheetFooter {
                Button(action: run) { BusyLabel(confirm, busy: Text("请稍候…"), isBusy: job.isRunning) }.buttonStyle(.wide()).disabled(job.isRunning)
            }
        }
        .fittedSheet()
        .interactiveDismissDisabled(job.isRunning)
        .task { focus = .secret }
    }

    private func run() {
        let typed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !typed.isEmpty else { return focus = .secret }
        job.run {
            try await goOn(typed)
            await model.load()
            dismiss()
        } explain: { model.explain($0) }
    }
}
