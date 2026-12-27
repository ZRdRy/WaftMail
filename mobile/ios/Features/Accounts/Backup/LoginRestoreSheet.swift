import SwiftUI

/// Signing in to many mailboxes at once with the logins another device has backed up.
struct LoginRestoreSheet: View {
    var model: BackupModel
    @State private var key = ""
    @State private var clipboard = ClipboardWatch(includingEarlier: true)
    /// What the backup holds for this phone, before anything is signed in.
    @State private var found: WebDavCredentialRestore?
    @State private var result: [WebDavCredentialRow]?
    @State private var isOpen = true
    @State private var job = SheetJob()
    @FocusState private var focus: EntryField?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(result == nil ? Text("恢复邮箱登录") : Text("恢复结果"))
            if let result {
                outcomes(result, footer: nil)
                SheetFooter { Button("完成") { dismiss() }.buttonStyle(.wide()) }
            } else if let found {
                let ready = found.rows.count { $0.outcome == .ready }
                outcomes(found.rows, footer: Text("备份于 \(DateText.full(Date(ms: found.updatedAt)))"))
                issueCard
                SheetFooter {
                    Button(action: restore) { BusyLabel(Text("恢复并登录 \(ready) 个邮箱"), busy: Text("正在逐个验证登录…"), isBusy: job.isRunning) }
                        .buttonStyle(.wide())
                        .disabled(ready == 0 || found.token == nil || job.isRunning)
                }
            } else {
                CellGroup(footer: Text("第一次备份邮箱登录时生成的那一串，以 wv1- 开头。")) {
                    SecretCell(
                        Text("恢复密钥"), text: $key, prompt: Text(verbatim: "wv1-…"), clipboard: clipboard, focus: $focus, submit: .go, onSubmit: look
                    )
                }
                issueCard
                SheetFooter {
                    Button(action: look) { BusyLabel(Text("查看备份里的邮箱"), busy: Text("正在解密…"), isBusy: job.isRunning) }
                        .buttonStyle(.wide())
                        .disabled(job.isRunning)
                }
            }
        }
        .fittedSheet()
        .interactiveDismissDisabled(job.isRunning)
        .task { focus = .secret }
        .onDisappear {
            isOpen = false
            if let token = found?.token { cancel(token) }
        }
    }

    @ViewBuilder private var issueCard: some View {
        if let issue = job.issue { IssueCard(issue: issue).padding(.bottom, 14) }
    }

    @ViewBuilder private func outcomes(_ rows: [WebDavCredentialRow], footer: Text?) -> some View {
        if rows.isEmpty {
            BlankState(Text("备份里没有可以恢复的邮箱"), isSmall: true)
        } else {
            CellGroup(footer: footer) {
                ForEach(rows) { row in
                    Cell(Text(verbatim: row.email), detail: Text(row.outcome.text)) {
                        Image(systemName: row.outcome.icon)
                            .font(.system(size: 20))
                            .foregroundStyle(row.outcome.color)
                    }
                }
            }
        }
    }

    private func look() {
        let typed = key.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !typed.isEmpty else { return focus = .secret }
        job.run {
            let found = try await model.app.core.previewWebDavRestore(recoveryKey: typed)
            key = ""
            guard isOpen else { return found.token.map(cancel) ?? () }
            focus = nil
            withAnimation(Motion.standard) { self.found = found }
        } explain: { model.explain($0) }
    }

    private func restore() {
        guard let token = found?.token else { return }
        job.run {
            found?.token = nil
            do {
                let rows = try await model.app.core.confirmWebDavRestore(token: token)
                Haptic.success()
                withAnimation(Motion.standard) { result = rows }
            } catch {
                // What was unsealed is spent either way: the key is needed again.
                found = nil
                throw error
            }
            await model.app.reload()
            await model.load()
        } explain: { model.explain($0) }
    }

    private func cancel(_ token: String) { Task { [core = model.app.core] in try? await core.cancelWebDavRestore(token: token) } }
}

private extension WebDavCredentialOutcome {
    var text: LocalizedStringResource {
        switch self {
        case .ready: "可以恢复"
        case .restored: "已登录"
        case .alreadyConnected: "已经登录，保留这台手机上的密码"
        case .missingAccount: "先同步账号配置，再来恢复"
        case .serverChanged: "服务器和备份里的不同，请手动登录"
        case .loginFailed: "密码可能改过了，请手动登录"
        case .unavailable: "暂时没有恢复，稍后再试"
        }
    }

    var icon: String {
        switch self {
        case .ready: "circle.dashed"
        case .restored, .alreadyConnected: "checkmark.circle.fill"
        case .missingAccount, .serverChanged, .loginFailed, .unavailable: "exclamationmark.circle"
        }
    }

    var color: Color {
        switch self {
        case .ready: .brand
        case .restored, .alreadyConnected: .positive
        case .missingAccount, .serverChanged, .loginFailed, .unavailable: .amber
        }
    }
}
