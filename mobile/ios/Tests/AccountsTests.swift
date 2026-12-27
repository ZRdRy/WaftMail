import Foundation
import Testing
@testable import Waft

/// An address while it is typed into the form of a service.
@MainActor struct AddressDraftTests {
    private let domains = ["qq.com", "foxmail.com", "vip.qq.com"]

    @Test func theServicesDomainStandsBehindTheName() {
        var draft = AddressDraft(domains: domains)
        #expect(draft.isEmpty && draft.address.isEmpty)
        draft.text = " yuan "
        #expect(draft.address == "yuan@qq.com")
        #expect(draft.isComplete)
        draft.choose("foxmail.com")
        #expect(draft.address == "yuan@foxmail.com")
    }

    @Test func aWholeAddressCountsAsItIsTyped() {
        var draft = AddressDraft(domains: domains)
        draft.text = "yuan@studio.example"
        draft.settle()
        #expect(draft.suffix == nil)
        #expect(draft.address == "yuan@studio.example")
    }

    @Test func anAddressOfTheServiceShowsInItsTwoPartsOnceTheFieldIsLeft() {
        var draft = AddressDraft(domains: domains)
        draft.text = "yuan@VIP.qq.com "
        #expect(draft.suffix == nil)
        draft.settle()
        #expect(draft.text == "yuan")
        #expect(draft.suffix == "vip.qq.com")
    }

    @Test func anEmptyFieldHasItsUsualDomainBack() {
        var draft = AddressDraft(domains: domains)
        draft.text = "yuan"
        draft.writeOut()
        #expect(draft.text == "yuan@" && draft.suffix == nil && !draft.isComplete)
        draft.text = ""
        draft.settle()
        #expect(draft.suffix == "qq.com")
    }

    @Test(arguments: [
        ("yuan@Studio.Example", "studio.example"), (" yuan@studio.example. ", "studio.example"), ("yuan@studio", nil),
        ("yuan", nil), ("@studio.example", nil), ("a b@studio.example", nil), ("yuan@@studio.example", nil),
    ] as [(String, String?)])
    func serversAreOnlyLookedForOnceThereIsADomain(typed: String, domain: String?) {
        #expect(AddressDraft(address: typed).mailDomain == domain)
    }
}

/// The servers of a mailbox while they are filled in.
@MainActor struct ServerDraftTests {
    private let studio = ServerConfig(
        imapHost: "imap.studio.example", imapPort: 993, imapTls: true, smtpHost: "smtp.studio.example", smtpPort: 587, smtpTls: "starttls",
        needsImapId: true, loginName: "yuan"
    )

    @Test func openingTheFormChangesNothing() {
        #expect(ServerDraft(studio).config(for: "yuan@studio.example") == studio)
        var old = studio
        old.pop3 = Pop3Config(host: "pop.studio.example", port: 110, security: .startTls)
        #expect(ServerDraft(old).config(for: "yuan@studio.example") == old)
    }

    @Test func theAddressNeedsNoNameOfItsOwn() {
        var draft = ServerDraft(studio)
        draft.loginName = " yuan@studio.example "
        #expect(draft.config(for: "yuan@studio.example").loginName == nil)
        draft.loginName = ""
        #expect(draft.config(for: "yuan@studio.example").loginName == nil)
    }

    @Test func receivingOnlyAsksForNoOutgoingServer() {
        var draft = ServerDraft(studio)
        draft.smtp.host = " "
        #expect(draft.missingField == .outgoing)
        draft.isReceiveOnly = true
        #expect(draft.isComplete)
        let config = draft.config(for: "yuan@studio.example")
        #expect(config.receiveOnly == true && config.smtpHost.isEmpty && config.smtpPort == 0)
    }

    @Test func thePortFollowsTheKindOfEncryption() {
        var server = ServerDraft.Server(.smtp)
        #expect(server.port == "465" && server.isUsualPort)
        server.useUsualPort(.startTls)
        #expect(server.port == "587" && server.isUsualPort)
        server.host = "smtp.studio.example"
        server.port = "2525"
        #expect(!server.isUsualPort && server.isComplete)
        server.port = "70000"
        #expect(!server.isComplete)
    }

    @Test func theFirstGapComesFirst() {
        var draft = ServerDraft()
        #expect(draft.missingField == .incoming)
        draft.usesPop3 = true
        draft.incoming.host = "pop.studio.example"
        draft.incoming.port = ""
        #expect(draft.missingField == .incomingPort)
        draft.incoming.port = "995"
        #expect(draft.missingField == .outgoing)
    }

    @Test func aSearchFillsInWhatItFound() {
        var draft = ServerDraft()
        draft.fill(from: .sample("dns") { $0.needsImapId = true })
        #expect(!draft.usesPop3 && draft.needsImapId)
        #expect(draft.incoming.host == "imap.studio.example" && draft.smtp.host == "smtp.studio.example")
        draft.fill(from: .popOnly)
        #expect(draft.usesPop3)
        #expect(draft.incoming.host == "pop.studio.example" && draft.incoming.port == "110" && draft.incoming.security == .startTls)
    }

    @Test(arguments: [
        ("imap.studio.example", "smtp.studio.example"), ("pop3.studio.example", "smtp.studio.example"), ("mail.studio.example", "mail.studio.example"),
    ])
    func theOutgoingServerStandsBesideTheIncomingOne(incoming: String, outgoing: String) {
        #expect(ServerDraft.usualOutgoingHost(beside: incoming) == outgoing)
    }
}

@MainActor struct MailServiceTests {
    @Test func aCodeMayBePastedInGroups() {
        #expect(MailService.of(.gmail).cleaned(" abcd efgh\u{a0}ijkl mnop\n") == "abcdefghijklmnop")
        #expect(MailService.of(.qq).cleaned("abcd efgh") == "abcdefgh")
    }

    @Test func thePasswordOfAMailboxKeepsItsSpaces() {
        #expect(MailService.other.cleaned(" two words\n") == "two words")
        #expect(MailService.of(.exmailQq).cleaned("two words") == "two words")
    }

    @Test func aServiceIsKnownByItsDomains() {
        #expect(MailService.owning("vip.qq.com")?.kind == .qq)
        #expect(MailService.owning("yeah.net")?.kind == .netease126)
        #expect(MailService.owning("studio.example") == nil)
    }

    @Test func sentencesFollowOneAnotherAsTheLanguageSetsThem() {
        #expect(["邮件会清除。", "服务器不受影响。"].asOneText(in: "zh-Hans") == "邮件会清除。服务器不受影响。")
        #expect(["消去されます。", "影響しません。"].asOneText(in: "ja") == "消去されます。影響しません。")
        for language in ["en", "fr", "es"] {
            // Some translations bring the space along.
            #expect(["Mail is cleared. ", "The server isn’t affected."].asOneText(in: language) == "Mail is cleared. The server isn’t affected.")
        }
        #expect(["One."].asOneText(in: "en") == "One.")
    }

    @Test func anAddressSaysWhereItsMailboxIs() {
        #expect(MailService.of(.netease163).betterMatch(for: "126.com")?.kind == .netease126)
        #expect(MailService.of(.qq).betterMatch(for: "gmail.com")?.kind == .gmail)
        #expect(MailService.of(.netease163).betterMatch(for: "vip.163.com")?.kind == .customImap)
        #expect(MailService.of(.qq).betterMatch(for: "foxmail.com") == nil)
        #expect(MailService.of(.exmailQq).betterMatch(for: "studio.example") == nil)
    }

    @Test func everyServiceSaysHowToGetItsPassword() {
        for service in MailService.all where service.kind != .outlook { #expect(!service.steps.isEmpty, "\(service.kind)") }
        #expect(Set(MailService.all.map(\.kind)).count == MailService.all.count)
    }

    @Test func aRangeFromAnotherDeviceStaysAChoice() {
        #expect(MailRange.choices(saved: nil).map(\.days) == [30, 90, 365, nil])
        #expect(MailRange.choices(saved: 180).map(\.days) == [30, 90, 180, 365, nil])
    }
}

/// What the user is told after a search for servers, and whether connecting makes sense then.
@MainActor struct ServerSearchTests {
    private func issue(_ result: AutoconfigResult, receivesOnly: Bool = false) -> ConnectionIssue? {
        ServerSearch.finished(domain: "studio.example", result).issue(receivesOnly: receivesOnly)
    }

    @Test(arguments: ["autoconfig", "dns", "mx", "probe"])
    func verifiedServersAreGoodNews(source: String) {
        let search = ServerSearch.finished(domain: "studio.example", .sample(source))
        #expect(search.issue(receivesOnly: false) == nil)
        #expect(search.confirmation(receivesOnly: false) != nil)
        #expect(search.result?.isWorthTrying == true)
    }

    @Test func withoutAnOutgoingServerItCanStillReceive() {
        let result = AutoconfigResult.sample("dns") { $0.smtpVerified = false }
        #expect(issue(result)?.remedy == .receiveOnly)
        #expect(issue(result, receivesOnly: true) == nil)
        #expect(result.isWorthTrying)
    }

    @Test func pop3IsEnough() {
        #expect(issue(.popOnly) == nil)
        #expect(AutoconfigResult.popOnly.isWorthTrying)
    }

    @Test(arguments: ["proton", "tuta", "another"])
    func aServiceThatLetsNoAppInIsNotTried(name: String) {
        let result = AutoconfigResult.sample("mx") { $0.unsupported = name }
        #expect(issue(result)?.remedy == .chooseAnother)
        #expect(!result.isWorthTrying)
    }

    @Test(arguments: ["certificate", "outdated"])
    func noPasswordGoesToAServerThatCannotProveItself(problem: String) {
        let result = AutoconfigResult.sample("untrusted") { $0.tlsProblem = problem }
        #expect(issue(result)?.remedy == .editServers)
        #expect(!result.isWorthTrying)
    }

    @Test func microsoftWantsItsOwnSignIn() {
        let result = AutoconfigResult.sample("mx") { $0.provider = .outlook }
        #expect(issue(result)?.remedy == .signInWithMicrosoft)
        #expect(!result.isWorthTrying)
    }

    @Test func aGuessHasToBeChecked() {
        let guess = AutoconfigResult.sample("heuristic") { ($0.found, $0.imapVerified, $0.smtpVerified) = (false, false, false) }
        #expect(issue(guess)?.concernsServers == true)
        #expect(!guess.isWorthTrying)
        let published = AutoconfigResult.sample("autoconfig") { ($0.imapVerified, $0.smtpVerified) = (false, false) }
        #expect(issue(published)?.remedy == .searchAgain)
        #expect(published.isWorthTrying)
    }
}

/// What the words of the mail code and of the servers lead to.
@MainActor struct ConnectionIssueTests {
    private func issue(_ message: String, _ secret: MailService.Secret = .code, isOffline: Bool = false) -> ConnectionIssue {
        ConnectionIssue(CoreError(message: message), secret: secret, isOffline: isOffline)
    }

    @Test(arguments: [
        "邮箱服务器拒绝了密码或授权码: AUTHENTICATIONFAILED", "IMAP 登录暂时失败: LOGIN_NO", "POP3 登录被拒绝，请检查密码或邮箱授权码",
        "SMTP 验证失败: permanent error (535): authentication failed",
    ])
    func aRefusedPasswordSaysWhichOneIsWanted(message: String) {
        #expect(issue(message).title == MailService.Secret.code.refused)
        #expect(issue(message, .appPassword).advice == MailService.Secret.appPassword.refusedAdvice)
        #expect(issue(message).concernsServers == false)
    }

    @Test func mailComesInButDoesNotGoOut() {
        let unreachable = issue("IMAP 已通过，但 SMTP smtp.studio.example 未解析到地址")
        let refused = issue("IMAP 已通过，但 SMTP 验证失败: permanent error (535): authentication failed")
        #expect(unreachable.remedy == .receiveOnly && refused.remedy == .receiveOnly)
        #expect(unreachable.advice != refused.advice)
    }

    @Test(arguments: [
        "IMAP 隐式 TLS 握手超时（192.0.2.1:993）", "SMTP smtp.studio.example 未解析到地址", "IMAP 登录暂时失败: IO", "POP3 TLS 握手超时",
    ])
    func aServerOutOfReachMayBeTheWrongOne(message: String) {
        #expect(issue(message).concernsServers)
        #expect(issue(message).detail == message)
    }

    @Test func aServerAtHomeNeedsTheLocalNetwork() {
        let error = CoreError(message: "无法连接 IMAP 服务器 192.168.1.4:993")
        #expect(ConnectionIssue(error, secret: .password, isOffline: false, isAtHome: true).remedy == .openSettings)
        #expect(ConnectionIssue(error, secret: .password, isOffline: false).remedy == nil)
    }

    @Test func aBadCertificateIsNotMistakenForABadConnection() {
        let expired = issue("IMAP 隐式 TLS 握手失败: invalid peer certificate: Expired")
        #expect(expired.title != issue("IMAP 隐式 TLS 握手失败: connection reset").title)
        #expect(expired.title == issue("无法验证 IMAP 服务器的证书。请检查网络或联系邮箱管理员。").title)
    }

    @Test func eachObstacleHasItsOwnWayOut() {
        #expect(issue("这个 Outlook 服务器需要 Microsoft 浏览器授权，请选择 Outlook 账号连接").remedy == .signInWithMicrosoft)
        let messages = [
            "邮箱服务器拒绝了密码或授权码: APP_PASSWORD_REQUIRED", "邮箱服务器拒绝了密码或授权码: EXPIRED", "IMAP 登录暂时失败: UNAVAILABLE",
            "收信端口返回了 220 欢迎码，请核对 POP3 收信端口。", "数据库暂时不可用",
        ]
        #expect(Set(messages.map { String(localized: issue($0).title) }).count == messages.count)
    }

    @Test func withoutANetworkNothingElseIsBlamed() {
        let offline = issue("邮箱服务器拒绝了密码或授权码: AUTHENTICATIONFAILED", isOffline: true)
        #expect(offline.title != MailService.Secret.code.refused)
        #expect(offline.detail == nil && offline.remedy == nil)
    }

    @Test func theWebPageMayTakeTooLongOrSayNo() {
        func title(_ message: String) -> String { String(localized: ConnectionIssue(webSignIn: CoreError(message: message), isOffline: false).title) }
        let titles = [
            "OAuth 授权超时（120 秒）", "授权未完成。请检查同意授权或组织的访问权限。",
            "邮箱服务未授予离线访问权限。请重新授权并允许 Waft 持续同步邮件。", "请在浏览器中选择原邮箱 yuan@studio.example 重新授权",
            "无法访问这个 Outlook 邮箱的收件箱: 403", "error sending request",
        ].map(title)
        #expect(Set(titles).count == titles.count)
    }
}

/// Connecting to the drive that keeps the set-up of the mailboxes.
@MainActor struct WebDavFormTests {
    @Test func aDriveBringsItsAddress() {
        var form = WebDavForm()
        #expect(form.address == WebDavDrive.nutstore.folder)
        form.drive = .synology
        #expect(form.address.isEmpty)
        form.folder = "nas.local:5006/WaftMail/"
        #expect(form.address == "https://nas.local:5006/WaftMail/")
        form.drive = .nutstore
        #expect(form.folder == "nas.local:5006/WaftMail/")
    }

    @Test func theSyncPasswordIsLongAndNotTheDrivesOwn() {
        var form = WebDavForm()
        #expect(form.missingField == .user)
        form.user = "yuan"
        #expect(form.missingField == .webPassword)
        form.password = "a long enough one"
        form.passphrase = "too short"
        #expect(form.missingField == .passphrase)
        form.passphrase = form.password
        #expect(form.missingField == .passphrase)
        form.passphrase = "wind in the willows"
        #expect(form.missingField == nil)
        #expect(form.setup(trusting: "5f2c").certificate == "5f2c")
    }

    @Test(arguments: [
        ("https://nas.local:5006/", true), ("https://192.168.1.4/dav", true), ("https://172.20.0.2/", true), ("https://10.0.0.2/", true),
        ("https://nas/dav", true), ("https://172.40.0.2/", false), ("https://dav.example.com/", false),
    ])
    func aDeviceAtHomeIsKnownByItsAddress(address: String, isAtHome: Bool) {
        #expect(HomeNetwork.contains(address: address) == isAtHome)
    }

    @Test func aDeviceAtHomeNeedsTheLocalNetwork() {
        func issue(at address: String) -> ConnectionIssue {
            ConnectionIssue(webDav: CoreError(message: "无法连接 WebDAV，请检查地址和网络"), at: address, isOffline: false)
        }
        #expect(issue(at: "https://nas.local:5006/WaftMail/").remedy == .openSettings)
        #expect(issue(at: "https://dav.example.com/WaftMail/").remedy == nil)
        let refused = CoreError(message: "iOS 未允许 Waft 访问本地网络。请在“设置 › 隐私与安全性 › 本地网络”中打开 Waft")
        #expect(ConnectionIssue(webDav: refused, isOffline: false).remedy == .openSettings)
    }

    /// The page of a connected drive has no field for a new password, so it has to say where one goes.
    @Test func aChangedPasswordOfTheDriveHasAWayOut() {
        func advice(isConnected: Bool) -> String {
            let refused = CoreError(message: "WebDAV 登录失败或没有文件夹权限")
            let issue = ConnectionIssue(webDav: refused, at: WebDavDrive.nutstore.folder, isConnected: isConnected, isOffline: false)
            return String(localized: issue.advice)
        }
        #expect(advice(isConnected: true).contains("先关掉上面的同步"))
        #expect(advice(isConnected: false).contains("坚果云"))
    }

    @Test func whatTheDriveSaysIsToldApart() {
        let titles = [
            "WebDAV 登录失败或没有文件夹权限", "WebDAV 文件夹不存在，请先在网盘中创建", "这个地址未提供可用的 WebDAV 文件夹",
            "同步密码错误或 WebDAV 文件已损坏", "恢复密钥格式无效", "未找到邮箱凭据备份", "WebDAV 预览已过期，请重新预览", "另一台设备正在更新此备份",
            "WebDAV 上的配置已更新，请重新预览", "无法读取这台设备的证书，请检查地址和网络",
            "iOS 未允许 Waft 访问本地网络。请在“设置 › 隐私与安全性 › 本地网络”中打开 Waft",
        ].map { String(localized: ConnectionIssue(webDav: CoreError(message: $0), isOffline: false).title) }
        #expect(Set(titles).count == titles.count)
    }
}

private extension AutoconfigResult {
    static func sample(_ source: String, _ change: (inout AutoconfigResult) -> Void = { _ in }) -> AutoconfigResult {
        var result = AutoconfigResult(
            found: true, imapHost: "imap.studio.example", imapPort: 993, imapTls: true, smtpHost: "smtp.studio.example", smtpPort: 465, smtpTls: "tls",
            source: source, imapVerified: true, smtpVerified: true, pop3Only: false, needsImapId: false
        )
        change(&result)
        return result
    }

    static var popOnly: AutoconfigResult {
        sample("pop3") {
            ($0.found, $0.imapVerified, $0.imapHost, $0.pop3Only) = (false, false, "", true)
            ($0.pop3Host, $0.pop3Port, $0.pop3Security) = ("pop.studio.example", 110, .startTls)
        }
    }
}
