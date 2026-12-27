import Foundation

/// A mail service the app can add a mailbox of: the domains of its addresses, what its password
/// is called, and how its users get one that lets a mail app in.
nonisolated struct MailService: Identifiable, Sendable {
    /// The password a mail app signs in with.
    struct Secret: Sendable {
        /// In front of its field.
        var label: LocalizedStringResource
        var name: LocalizedStringResource
        /// Above the steps that lead to it.
        var heading: LocalizedStringResource
        /// In the field for a new one.
        var renewal: LocalizedStringResource
        /// Where a new one comes from.
        var origin: LocalizedStringResource
        /// What to say, and to try, when the server turns it down.
        var refused: LocalizedStringResource
        var refusedAdvice: LocalizedStringResource
        /// Made by the service, which shows it in groups of letters: the spaces between them do
        /// not belong to it.
        var isGenerated = true
    }

    struct Step: Identifiable, Sendable {
        var id: String { text.key }
        var text: LocalizedStringResource
        /// The page this step happens on, when it is not the one of the button below the steps.
        var page: URL?

        init(_ text: LocalizedStringResource, page: String? = nil) {
            self.text = text
            self.page = page.flatMap(URL.init)
        }
    }

    let kind: ProviderKind
    var name: LocalizedStringResource
    /// The domains the service hands out, the usual one first. Companies bring their own.
    var domains: [String] = []
    /// Addresses on other domains can be mailboxes here as well.
    var takesOtherDomains = true
    var secret = Secret.password
    var steps: [Step] = []
    /// A word of caution below the steps.
    var note: LocalizedStringResource?
    /// Where the password is made.
    var page: URL?

    var id: ProviderKind { kind }
}

nonisolated extension MailService.Secret {
    static let password = MailService.Secret(
        label: "密码", name: "密码", heading: "用哪个密码", renewal: "输入新的密码",
        origin: "填这个邮箱现在的密码。",
        refused: "服务器没有接受这个密码",
        refusedAdvice: "核对一下邮箱地址和密码。开启了两步验证或安全登录的邮箱，要用专门的客户端密码。",
        isGenerated: false
    )
    static let appPassword = MailService.Secret(
        label: "专用密码", name: "应用专用密码", heading: "怎么拿到应用专用密码", renewal: "粘贴新的应用专用密码",
        origin: "应用专用密码在邮箱网页版的设置里生成。",
        refused: "服务器没有接受这个密码",
        refusedAdvice: "这里要填应用专用密码，不是账号的登录密码。重新生成一个，再粘贴过来。"
    )
    static let code = MailService.Secret(
        label: "授权码", name: "授权码", heading: "怎么拿到授权码", renewal: "粘贴新的授权码",
        origin: "授权码在邮箱网页版的设置里生成。",
        refused: "服务器没有接受这个授权码",
        refusedAdvice: "授权码不是登录密码，改过密码以后旧的授权码也会失效。重新生成一个，再粘贴过来。"
    )
    /// Of company mail, where the administrator decides whether mail apps may sign in.
    static let clientPassword = MailService.Secret(
        label: "安全密码", name: "三方客户端安全密码", heading: "怎么拿到安全密码", renewal: "粘贴新的安全密码",
        origin: "安全密码在邮箱网页版的设置里生成。",
        refused: "服务器没有接受这个密码",
        refusedAdvice: "这里要填三方客户端安全密码。管理员也可能关闭了第三方客户端，可以问一下。"
    )
}

nonisolated extension MailService {
    /// In the order they are offered.
    static let all: [MailService] = [
        MailService(
            kind: .gmail, name: "Gmail", domains: ["gmail.com", "googlemail.com"], secret: .appPassword,
            steps: [
                Step("打开 Google 账号的“两步验证”", page: "https://myaccount.google.com/signinoptions/two-step-verification"),
                Step("创建“应用专用密码”，名称填 Waft"),
                Step("把 16 位密码粘贴到这里"),
            ],
            note: "有些工作或学校账号，以及开启了高级保护的账号，不能创建应用专用密码。",
            page: URL(string: "https://myaccount.google.com/apppasswords")
        ),
        MailService(kind: .outlook, name: "Outlook", domains: ["outlook.com", "hotmail.com", "live.com", "msn.com"]),
        MailService(
            kind: .icloud, name: "iCloud", domains: ["icloud.com", "me.com", "mac.com"], secret: .appPassword,
            steps: [
                Step("打开 Apple 账户的“登录和安全”"),
                Step("生成一个“App 专用密码”"),
                Step("把密码粘贴到这里"),
            ],
            page: URL(string: "https://account.apple.com/account/manage")
        ),
        MailService(
            kind: .qq, name: "QQ 邮箱", domains: ["qq.com", "foxmail.com", "vip.qq.com"], secret: .code,
            steps: [
                Step("在 QQ 邮箱网页版打开“账号与安全”"),
                Step("开启 IMAP/SMTP 服务，按提示发短信"),
                Step("把 16 位授权码粘贴到这里"),
            ],
            page: URL(string: "https://wx.mail.qq.com/account")
        ),
        MailService(
            kind: .netease163, name: "163 邮箱", domains: ["163.com"], takesOtherDomains: false, secret: .code,
            steps: neteaseSteps, page: URL(string: "https://mail.163.com")
        ),
        MailService(
            kind: .netease126, name: "126 邮箱", domains: ["126.com", "yeah.net"], takesOtherDomains: false, secret: .code,
            steps: neteaseSteps, page: URL(string: "https://mail.126.com")
        ),
        MailService(
            kind: .exmailQq, name: "腾讯企业邮",
            steps: [
                Step("在网页版的“设置 → 收发信设置”里开启 IMAP/SMTP 服务"),
                Step("没有开启安全登录：填邮箱的登录密码"),
                Step("开启了安全登录：在“设置 → 邮箱绑定”里生成客户端专用密码，粘贴到这里"),
            ],
            note: "找不到这些设置时，要先请管理员开启客户端访问。",
            page: URL(string: "https://exmail.qq.com")
        ),
        MailService(
            kind: .aliyunQiye, name: "阿里邮箱", secret: .clientPassword,
            steps: [
                Step("在网页版的设置里打开“账户与安全 → 账户安全”"),
                Step("开启“三方客户端安全密码”，再点“生成新密码”"),
                Step("把 16 位密码粘贴到这里"),
            ],
            note: "找不到这一项时，要先请管理员允许三方客户端登录。",
            page: URL(string: "https://qiye.aliyun.com")
        ),
        MailService(
            kind: .feishu, name: "飞书邮箱", secret: .appPassword,
            steps: [
                Step("在电脑上打开飞书，点头像，进入“设置 → 邮箱”"),
                Step("在“第三方邮箱客户端登录”里生成专用密码"),
                Step("把密码填到这里"),
            ],
            note: "只有飞书电脑版能生成专用密码。找不到这一项时，要先请管理员开启。"
        ),
        MailService(
            kind: .yahoo, name: "Yahoo", domains: ["yahoo.com", "ymail.com", "rocketmail.com"], secret: .appPassword,
            steps: [
                Step("打开 Yahoo 账号的安全页面"),
                Step("在“External connections”下创建一个 App password，名称填 Waft"),
                Step("把密码粘贴到这里"),
            ],
            note: "有些账号的安全页面里没有这一项，这样的账号不能在其他邮件 App 里使用。",
            page: URL(string: "https://login.yahoo.com/account/security")
        ),
        MailService(
            kind: .zoho, name: "Zoho", domains: ["zoho.com", "zohomail.com"],
            steps: [
                Step("在 Zoho 邮箱的设置里开启 IMAP 访问"),
                Step("没有开启两步验证：填账号的密码"),
                Step("开启了两步验证：生成一个应用专用密码，粘贴到这里"),
            ],
            page: URL(string: "https://www.zoho.com/mail/help/imap-access.html")
        ),
        MailService(
            kind: .fastmail, name: "Fastmail", domains: ["fastmail.com", "fastmail.fm"], secret: .appPassword,
            steps: [
                Step("打开 Fastmail 设置里的“Privacy & Security”"),
                Step("在“Connected apps & API tokens”里新建一个 App password"),
                Step("把 16 位密码粘贴到这里"),
            ],
            note: "Fastmail 的 Basic 套餐不支持其他邮件 App。",
            page: URL(string: "https://app.fastmail.com/settings/security/integrations")
        ),
    ]

    /// Any other mailbox: its servers are looked for, or filled in by hand.
    static let other = MailService(kind: .customImap, name: "其他邮箱")

    private static let neteaseSteps = [
        Step("在网页版的“设置”里打开“POP3/SMTP/IMAP”"),
        Step("开启 IMAP/SMTP 服务，按提示用手机验证"),
        Step("把授权码粘贴到这里"),
    ]

    static func of(_ kind: ProviderKind) -> MailService { all.first { $0.kind == kind } ?? other }

    /// The service that hands out addresses on `domain`.
    static func owning(_ domain: String) -> MailService? { all.first { $0.domains.contains(domain) } }

    /// Where an address on `domain` belongs instead, when it cannot be a mailbox of this service.
    func betterMatch(for domain: String) -> MailService? {
        if domains.contains(domain) { return nil }
        return Self.owning(domain) ?? (takesOtherDomains ? nil : .other)
    }

    /// Whose account signs in where the service asks for one on its web page.
    var webAccount: String {
        switch kind {
        case .gmail: "Google"
        case .outlook: "Microsoft"
        default: String(localized: name)
        }
    }

    /// The button that leads to `page`. Chinese sets a space between a Latin name and what follows.
    var pageTitle: LocalizedStringResource {
        if kind == .zoho { return "查看 Zoho 的说明" }
        let name = String(localized: name)
        return name.last?.isASCII == true ? "打开 \(name) 设置页" : "打开 \(name)设置页"
    }

    /// What is left of a pasted password once the spaces that only show it in groups are gone.
    func cleaned(_ typed: String) -> String {
        secret.isGenerated ? typed.filter { !$0.isWhitespace } : typed.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

extension ProviderPreset {
    /// The servers of a mailbox at this service.
    var servers: ServerConfig {
        ServerConfig(
            imapHost: imapHost, imapPort: imapPort, imapTls: imapTls,
            smtpHost: smtpHost, smtpPort: smtpPort, smtpTls: smtpTls, needsImapId: needsImapId
        )
    }

    /// Signs in on the service's web page, with an account the service knows this app by.
    var signsInOnWeb: Bool { authMethod == .oauth || oauthConfigured }
}

/// How many days of mail are kept on the phone.
struct MailRange: Hashable, Identifiable {
    /// `nil` for all of it.
    var days: Int?
    var id: Int { days ?? 0 }

    /// The ones to choose from; one saved on another device stays a choice.
    static func choices(saved: Int?) -> [MailRange] {
        let days = Set([30, 90, 365] + (saved.map { $0 > 0 ? [$0] : [] } ?? []))
        return days.sorted().map { MailRange(days: $0) } + [MailRange(days: nil)]
    }

    var name: LocalizedStringResource {
        switch days {
        case 30: "最近 30 天"
        case 90: "最近 3 个月"
        case 365: "最近 1 年"
        case let days?: "最近 \(days) 天"
        case nil: "全部"
        }
    }

    /// For a segmented control.
    var shortName: LocalizedStringResource {
        switch days {
        case 90: "3 个月"
        case 365: "1 年"
        case let days?: "\(days) 天"
        case nil: "全部"
        }
    }
}
