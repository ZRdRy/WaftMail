import SwiftUI

/// What kept a mailbox from connecting, in plain words, with what to do about it.
struct ConnectionIssue: Equatable {
    /// What the button on it does.
    enum Remedy: Equatable {
        case receiveOnly, signInWithMicrosoft, searchAgain, editServers, chooseAnother
        case renewLogin(accountId: String, onWeb: Bool)
        case showMailbox(accountId: String)
        /// The app's page in the system's settings.
        case openSettings
    }

    var title: LocalizedStringResource
    var advice: LocalizedStringResource
    /// The mail code's own words, for whoever has to look further.
    var detail: String?
    var remedy: Remedy?
    /// The servers may be wrong: their fields should be open.
    var concernsServers = false
}

extension ConnectionIssue {
    /// Reads the mail code's message. `secret` is what the user filled in; `isAtHome`: the server
    /// is in the user's own network.
    init(_ error: any Error, secret: MailService.Secret, isOffline: Bool, isAtHome: Bool = false) {
        let message = (error as? CoreError)?.message ?? error.localizedDescription
        func says(_ words: String...) -> Bool { words.contains { message.contains($0) } }

        if isOffline {
            self.init(title: "手机没有联网", advice: "连上网络后再点一次，填好的内容都还在。")
        } else if says(" 已通过，但 ") {
            let isRefused = says("AUTH", "(535)", "(534)")
            self.init(
                title: "能收信，但发不了信",
                advice: isRefused
                    ? "收信服务器已经登录成功，发信服务器没有接受同一个密码。可以先只收信，以后随时在这个邮箱的设置里打开发信。"
                    : "收信服务器已经登录成功，发信服务器没有连上。可以先只收信，以后随时在这个邮箱的设置里打开发信。",
                remedy: .receiveOnly, concernsServers: true
            )
        } else if says("Microsoft 浏览器授权") {
            self.init(title: "这个邮箱要用 Microsoft 账号登录", advice: "它由 Microsoft 托管，不能用密码登录。", remedy: .signInWithMicrosoft)
        } else if says("APP_PASSWORD_REQUIRED") {
            self.init(title: "这个邮箱要用应用专用密码", advice: "账号的登录密码在这里不能用。到账号的安全设置里生成一个应用专用密码，再粘贴过来。")
        } else if says(": EXPIRED") {
            self.init(title: "这个密码已经过期", advice: "到邮箱网页版换一个新密码，再回来填上。")
        } else if says("拒绝了密码或授权码", "LOGIN_NO", "登录被拒绝", "未接受登录", "AUTH 535", "(535)") {
            self.init(title: secret.refused, advice: secret.refusedAdvice)
        } else if says("UNAVAILABLE", ": LIMIT", ": INUSE", "SERVERBUG") {
            self.init(title: "邮箱服务器现在不让登录", advice: "可能是登录太频繁，或者服务器正忙。过几分钟再试，填好的内容都还在。")
        } else if says("证书", "certificate", "Certificate") {
            self.init(title: "服务器的证书有问题", advice: "证书过期、不属于这个地址，或者是自己签发的，所以没有连接。请联系邮箱管理员。", concernsServers: true)
        } else if says("SMTP 发信服务", "220 欢迎码", "请填写有效的") {
            self.init(title: "服务器或端口不对", advice: "\(CoreText.localized(message))", concernsServers: true)
            return
        } else if says("超时", "无法连接", "握手", "DNS", "未解析到地址", ": IO", "验证失败", "error sending request") {
            self.init(
                title: "连不上邮箱服务器",
                advice: isAtHome
                    ? "手机要和它在同一个网络里，并且在系统设置里允许 Waft 访问本地网络。刚刚才允许的话，再连接一次就好。"
                    : "核对一下网络和服务器地址。有些公司和校园网络会拦截收发邮件的端口，可以换成蜂窝网络再试。",
                remedy: isAtHome ? .openSettings : nil, concernsServers: true
            )
        } else {
            self.init(title: "没有连上", advice: "\(CoreText.localized(message))")
            return
        }
        if !isOffline { detail = CoreText.localized(message) }
    }

    /// Reads why signing in on the web page of `provider` did not work.
    init(webSignIn error: any Error, isOffline: Bool) {
        let message = (error as? CoreError)?.message ?? error.localizedDescription
        func says(_ words: String...) -> Bool { words.contains { message.contains($0) } }

        if isOffline {
            self.init(title: "手机没有联网", advice: "连上网络后再试一次。")
        } else if says("授权超时") {
            self.init(title: "登录页面等得太久", advice: "登录要在 2 分钟内完成。再试一次，登录页面会重新打开。")
        } else if says("授权未完成") {
            self.init(title: "没有得到授权", advice: "登录时需要同意 Waft 收发邮件。工作或学校账号可能要先由管理员同意。")
        } else if says("离线访问权限") {
            self.init(title: "少了一项权限", advice: "登录时需要允许 Waft 持续访问邮件，否则收不到新邮件。")
        } else if says("请在浏览器中选择原邮箱") {
            self.init(title: "登录的不是这个邮箱", advice: "\(CoreText.localized(message))")
        } else if says("的收件箱", "Gmail 邮箱:", "未返回可用的邮箱地址") {
            self.init(title: "打不开这个账号的收件箱", advice: "这个账号可能没有开通邮箱，或者管理员不允许其他 App 访问。", detail: CoreText.localized(message))
        } else {
            self.init(title: "没有登录成功", advice: "请再试一次。", detail: CoreText.localized(message))
        }
    }
}

/// Shows an issue below the fields it is about.
struct IssueCard: View {
    var issue: ConnectionIssue
    var act: (ConnectionIssue.Remedy) -> Void = { _ in }
    @Environment(\.openURL) private var openURL

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: "exclamationmark.circle").font(.system(size: 16, weight: .medium)).foregroundStyle(.amber)
            VStack(alignment: .leading, spacing: 3) {
                Text(plain: issue.title).font(15, .semibold)
                Text(plain: issue.advice).font(14).foregroundStyle(.ink2).lineSpacing(2)
                if let detail = issue.detail {
                    Text(verbatim: detail).font(12).foregroundStyle(.ink3).textSelection(.enabled).padding(.top, 2)
                }
                if let remedy = issue.remedy {
                    Button { remedy == .openSettings ? openURL.waftSettings() : act(remedy) } label: {
                        Text(remedy.title).font(15, .semibold).foregroundStyle(.brandText).frame(minHeight: 34).contentShape(.rect.inset(by: -6))
                    }
                    .buttonStyle(.pressable)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(.amberSoft, in: .rect(cornerRadius: 18, style: .continuous))
        .padding(.horizontal, 16)
        .accessibilityElement(children: .contain)
        .onAppear { AccessibilityNotification.Announcement(String(localized: issue.title)).post() }
    }
}

extension OpenURLAction {
    /// Opens Waft's own page in the system's settings.
    func waftSettings() { if let url = URL(string: UIApplication.openSettingsURLString) { self(url) } }
}

private extension ConnectionIssue.Remedy {
    var title: LocalizedStringResource {
        switch self {
        case .receiveOnly: "先只收信"
        case .signInWithMicrosoft: "用 Microsoft 账号登录"
        case .searchAgain: "再查找一次"
        case .editServers: "核对服务器"
        case .chooseAnother: "添加别的邮箱"
        case .renewLogin(_, let onWeb): onWeb ? "重新登录" : "更新它的密码"
        case .showMailbox: "去看看"
        case .openSettings: "打开系统设置"
        }
    }
}
