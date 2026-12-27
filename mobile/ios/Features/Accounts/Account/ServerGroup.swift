import SwiftUI

/// How the app signs in to the mailbox, where its mail comes from and where it goes.
struct ServerGroup: View {
    var account: Account
    @Environment(AppModel.self) private var app
    @State private var editsOutgoing = false

    var body: some View {
        let config = account.serverConfig
        CellGroup(Text("服务器")) {
            if account.authMethod == .oauth {
                Cell(Text("登录方式")) { CellValue(Text(verbatim: account.connectionName), mark: .none) }
                signIn("重新授权")
            } else {
                ServerLine(label: Text("收信"), value: config.incomingLine)
                if !config.receivesOnly {
                    Button { editsOutgoing = true } label: { ServerLine(label: Text("发信"), value: config.outgoingLine, leadsOn: true) }
                        .buttonStyle(.cell)
                }
                ServerLine(label: Text("用户名"), value: config.loginName ?? account.email)
                signIn("更新密码")
            }
        }
        .sheet(isPresented: $editsOutgoing) { OutgoingSheet(account: account, server: config.outgoing) }
    }

    private func signIn(_ title: LocalizedStringResource) -> some View {
        Button { app.router.present(.fixAccount(id: account.id)) } label: { Cell(Text(title).foregroundStyle(.brandText)) }.buttonStyle(.cell)
    }
}

private struct ServerLine: View {
    var label: Text
    var value: String
    var leadsOn = false

    var body: some View {
        EntryCell(label) {
            Text(verbatim: value)
                .font(17)
                .lineLimit(1)
                .truncationMode(.middle)
                .minimumScaleFactor(0.8)
                .frame(maxWidth: .infinity, alignment: .leading)
            if leadsOn { CellValue() }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
        .accessibilityValue(Text(verbatim: value))
    }
}

/// Whether the mailbox only receives. It starts sending once an outgoing server has let it in.
struct ReceiveOnlyCell: View {
    var account: Account
    @Environment(AppModel.self) private var app
    /// What the switch shows while the change is on its way.
    @State private var wanted: Bool?
    /// The server that was tried, and why it did not work.
    @State private var refusal: Refusal?

    private struct Refusal: Identifiable {
        var id: String { server.host }
        var server: OutgoingServer
        var issue: ConnectionIssue
    }

    var body: some View {
        let saved = account.serverConfig.receivesOnly
        ToggleCell(
            Text("只收信，不发信"), detail: wanted == false ? Text("正在验证发信服务器…") : nil,
            isOn: Binding { wanted ?? saved } set: { change(to: $0) }
        )
        .disabled(wanted != nil)
        .animation(Motion.standard, value: wanted)
        .sheet(item: $refusal) { OutgoingSheet(account: account, server: $0.server, issue: $0.issue) }
    }

    private func change(to receivesOnly: Bool) {
        let before = account.serverConfig.outgoing
        wanted = receivesOnly
        app.attempt {
            defer { wanted = nil }
            if receivesOnly {
                _ = try await app.core.updateOutgoing(account.id, nil)
                await app.reload()
                app.toasts.show("\(app.name(of: account)) · 只收信，不发信", undo: before.map { server in { restore(server) } })
                return
            }
            let presets = (try? await app.core.providerPresets()) ?? []
            let server = account.serverConfig.likelyOutgoing(presets)
            do {
                _ = try await app.core.updateOutgoing(account.id, server)
                await app.reload()
                app.toasts.show("\(app.name(of: account)) · 可以发信了")
            } catch {
                refusal = Refusal(server: server, issue: ConnectionIssue(error, sendingThrough: server.host, from: account, in: app))
            }
        }
    }

    private func restore(_ server: OutgoingServer) {
        wanted = false
        app.attempt {
            defer { wanted = nil }
            _ = try await app.core.updateOutgoing(account.id, server)
            await app.reload()
        }
    }
}

/// Where the mail of a mailbox goes out. Nothing is saved before the server has let it in.
struct OutgoingSheet: View {
    var account: Account
    @State private var server: ServerDraft.Server
    @State private var job: SheetJob
    @FocusState private var focus: EntryField?
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    init(account: Account, server: OutgoingServer?, issue: ConnectionIssue? = nil) {
        self.account = account
        var draft = ServerDraft.Server(.smtp)
        if let server { draft.set(server.host, server.port, ServerDraft.Security(rawValue: server.tls) ?? .tls) }
        _server = State(initialValue: draft)
        let job = SheetJob()
        job.issue = issue
        _job = State(initialValue: job)
    }

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(Text("发信服务器"))
            CellGroup(footer: Text("会用保存的密码登录一次，通过后才保存。")) {
                ServerHostCell(Text("发信"), server: $server, prompt: "smtp.example.com", field: .outgoing, focus: $focus, onSubmit: save)
                if !server.isUsualPort { ServerPortCell(server: $server, field: .outgoingPort, focus: $focus) }
            }
            if let issue = job.issue { IssueCard(issue: issue).padding(.bottom, 14) }
            SheetFooter {
                Button(action: save) { BusyLabel(Text("验证并保存"), busy: Text("正在验证…"), isBusy: job.isRunning) }
                    .buttonStyle(.wide())
                    .disabled(job.isRunning)
            }
        }
        .fittedSheet()
        .interactiveDismissDisabled(job.isRunning)
    }

    private func save() {
        guard server.isComplete else { return focus = server.trimmedHost.isEmpty ? .outgoing : .outgoingPort }
        focus = nil
        job.run {
            let changed = OutgoingServer(host: server.trimmedHost, port: server.portNumber, tls: server.security.rawValue)
            _ = try await app.core.updateOutgoing(account.id, changed)
            await app.reload()
            app.toasts.show("\(app.name(of: account)) · 可以发信了")
            dismiss()
        } explain: {
            ConnectionIssue($0, sendingThrough: server.host, from: account, in: app)
        }
    }
}

private extension ConnectionIssue {
    init(_ error: any Error, sendingThrough host: String, from account: Account, in app: AppModel) {
        let secret = MailService.of(account.provider).secret
        self.init(error, secret: secret, isOffline: app.isOffline, isAtHome: HomeNetwork.contains(host))
    }
}

private extension ServerConfig {
    var outgoing: OutgoingServer? { receivesOnly || smtpHost.isEmpty ? nil : OutgoingServer(host: smtpHost, port: smtpPort, tls: smtpTls) }

    /// Where a mailbox that has only received so far probably sends.
    func likelyOutgoing(_ presets: [ProviderPreset]) -> OutgoingServer {
        let incoming = pop3?.host ?? imapHost
        if let known = presets.first(where: { $0.imapHost == incoming }) {
            return OutgoingServer(host: known.smtpHost, port: known.smtpPort, tls: known.smtpTls)
        }
        return OutgoingServer(host: ServerDraft.usualOutgoingHost(beside: incoming), port: 465, tls: ServerDraft.Security.tls.rawValue)
    }
}
