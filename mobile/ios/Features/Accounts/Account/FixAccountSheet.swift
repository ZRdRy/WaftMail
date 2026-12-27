import SwiftUI

/// Lets a mailbox in again: its server no longer takes the saved password, or the sign-in on the
/// web has run out. The mail that came meanwhile is fetched right after.
struct FixAccountSheet: View {
    var accountId: String
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            if let account = app.account(accountId) {
                if account.authMethod == .oauth { WebSignInAgain(account: account) } else { NewPassword(account: account) }
            } else {
                // Removed meanwhile, here or on another page.
                Color.clear.frame(height: 1).onAppear { dismiss() }
            }
        }
        .fittedSheet()
    }
}

/// Which mailbox the sheet is about.
private struct MailboxMark: View {
    var account: Account

    var body: some View {
        VStack(spacing: 16) {
            LogoTile(provider: account.provider, email: account.email)
            Text(verbatim: account.email).font(15.5).foregroundStyle(.ink2).lineLimit(1).truncationMode(.middle)
        }
        .padding(.top, 26)
        .padding(.horizontal, 30)
        .padding(.bottom, 14)
    }
}

private struct NewPassword: View {
    var account: Account
    @State private var secret = ""
    @State private var loginName: String
    @State private var page: WebPage?
    @State private var clipboard = ClipboardWatch()
    @State private var job = SheetJob()
    @FocusState private var focus: EntryField?
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    init(account: Account) {
        self.account = account
        _loginName = State(initialValue: account.serverConfig.loginName ?? "")
    }

    private var service: MailService { .of(account.provider) }
    /// Only a mailbox whose servers were filled in may sign in with something else than its address.
    private var asksForName: Bool { account.provider == .customImap }

    var body: some View {
        SheetHeader(Text("更新密码"))
        MailboxMark(account: account)
        CellGroup(footer: footer) {
            if asksForName {
                EntryTextCell(
                    Text("用户名"), text: $loginName, prompt: Text(verbatim: account.email), field: .loginName, focus: $focus
                ) { focus = .secret }
            }
            SecretCell(
                Text(service.secret.label), text: $secret, prompt: Text(service.secret.renewal), clipboard: clipboard,
                focus: $focus, submit: .go, onSubmit: save
            )
        }
        .sharesLabelWidth()
        .environment(\.openURL, OpenURLAction { url in
            focus = nil
            page = WebPage(url)
            return .handled
        })
        if let issue = job.issue { IssueCard(issue: issue).padding(.bottom, 14) }
        SheetFooter {
            Button(action: save) { BusyLabel(Text("验证并保存"), busy: Text("正在验证…"), isBusy: job.isRunning) }
                .buttonStyle(.wide())
                .disabled(job.isRunning)
        }
        .servicePage($page) { clipboard.look() }
        .interactiveDismissDisabled(job.isRunning)
    }

    /// Where a new one comes from, with the way there.
    private var footer: Text {
        guard service.secret.isGenerated, let page = service.page else { return Text(service.secret.origin) }
        let link = String(localized: "去生成")
        var text = AttributedString([String(localized: service.secret.origin), link].asOneText())
        if let place = text.range(of: link, options: .backwards) {
            text[place].link = page
            text[place].foregroundColor = .brandText
        }
        return Text(text)
    }

    private func save() {
        let typed = service.cleaned(secret)
        guard !typed.isEmpty else { return focus = .secret }
        focus = nil
        job.run {
            let name = asksForName ? loginName.trimmingCharacters(in: .whitespacesAndNewlines) : nil
            _ = try await app.core.updatePassword(account.id, typed, loginName: name)
            secret = ""
            await app.welcomeBack(account)
            dismiss()
        } explain: {
            ConnectionIssue(
                $0, secret: service.secret, isOffline: app.isOffline,
                isAtHome: HomeNetwork.contains(account.serverConfig.pop3?.host ?? account.serverConfig.imapHost)
            )
        }
    }
}

private struct WebSignInAgain: View {
    var account: Account
    @State private var canSignIn = true
    @State private var job = SheetJob()
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let name = MailService.of(account.provider).webAccount
        SheetHeader(Text("重新登录"))
        MailboxMark(account: account)
        Group {
            if canSignIn {
                Text("会打开 \(name) 的登录页面，请选择这个邮箱的账号。Waft 看不到你的密码。")
            } else {
                Text("这个版本的 Waft 没有开通 \(name) 登录。\n已经收到的邮件还在，但收不到新邮件。")
            }
        }
        .font(15)
        .foregroundStyle(.ink3)
        .lineSpacing(3)
        .balanced()
        .padding(.horizontal, 30)
        .padding(.bottom, 14)
        if let issue = job.issue { IssueCard(issue: issue).padding(.bottom, 14) }
        SheetFooter {
            if canSignIn {
                Button(action: signIn) { BusyLabel(Text("用 \(name) 账号登录"), busy: Text("正在登录…"), isBusy: job.isRunning) }
                    .buttonStyle(.wide())
                    .disabled(job.isRunning)
            } else {
                Button("知道了") { dismiss() }.buttonStyle(.wide(.soft))
            }
        }
        .webSignInPage(while: job.isRunning)
        .interactiveDismissDisabled(job.isRunning)
        .task {
            let preset = try? await app.core.providerPresets().first { $0.id == account.provider }
            canSignIn = preset?.oauthConfigured != false
        }
    }

    private func signIn() {
        job.run {
            guard try await WebSignIn.shared.run(account.provider, reauthorizing: account.id, in: app) != nil else { return }
            await app.welcomeBack(account)
            dismiss()
        } explain: {
            ConnectionIssue(webSignIn: $0, isOffline: app.isOffline)
        }
    }
}

private extension AppModel {
    /// The mailbox receives again; the mail code has begun to fetch what it missed.
    func welcomeBack(_ account: Account) async {
        await reload()
        let name = name(of: account)
        toasts.show(name.last?.isASCII == true ? "\(name) 已恢复收信" : "\(name)已恢复收信", icon: "envelope.open")
    }
}
