import SwiftUI

/// What the security sheet says about a message, by the desktop app's rules.
nonisolated struct SecurityReport {
    enum Risk {
        case safe, caution, danger

        init(level: String) {
            self = switch level {
            case "danger": .danger
            case "caution": .caution
            default: .safe
            }
        }

        var color: Color {
            switch self {
            case .safe: .positive
            case .caution: .amber
            case .danger: .danger
            }
        }

        var title: LocalizedStringResource {
            switch self {
            case .safe: "未发现明显风险"
            case .caution: "需谨慎核实"
            case .danger: "高危钓鱼风险"
            }
        }
    }

    /// One fact about the domain the message comes from.
    struct Fact: Identifiable {
        enum State { case good, bad, unknown }

        var id: String
        var value: LocalizedStringResource
        var state: State
    }

    var analysis: SecurityAnalysis
    /// How the sender proved who they are; `nil` before that was checked.
    var auth: SenderDomainAuth?

    var risk: Risk { Risk(level: analysis.riskLevel) }

    /// The findings worth reading, the worst first.
    var findings: [SecurityFinding] {
        let order = ["danger", "warn"]
        return analysis.findings
            .filter { order.contains($0.severity) }
            .sorted { order.firstIndex(of: $0.severity)! < order.firstIndex(of: $1.severity)! }
    }

    /// The worst of it is about who sent the message, rather than about what is in it.
    private var isAboutSender: Bool {
        let findings = findings
        return findings.contains { $0.severity == findings[0].severity && ["sender", "homoglyph", "domain"].contains($0.category) }
    }

    /// The same in one sentence, for the card above a risky message.
    var warning: LocalizedStringResource {
        switch (risk, isAboutSender) {
        case (.danger, true): "发件人很可能是冒充的。不要点链接，也不要填密码。"
        case (.danger, false): "里面有危险的链接或内容。不要点链接，也不要填密码。"
        case (_, true): "发件人的身份没有得到验证。"
        case (_, false): "里面有需要核实的内容，先别点链接。"
        }
    }

    var advice: LocalizedStringResource {
        switch risk {
        case .danger: "切勿点击链接，或输入密码与付款信息。建议直接移入垃圾邮件。"
        case .caution where isAboutSender: "发件人的身份没有得到验证，请不要提供个人信息。"
        case .caution: "里面有需要核实的内容。请自己打开官方网站核对，不要在邮件的链接里操作。"
        case .safe:
            switch auth {
            case .providerDmarcPass, .alignedDkimPass: "\(analysis.domainHealth.domain) 的发件域已通过验证。"
            case .providerDmarcFail: "收件服务商签名记录为 DMARC 失败。转发可能影响认证，请独立核对敏感请求。"
            case .unknown, nil: "没有找到可疑的地方。涉及密码或付款时，仍请另外核实。"
            }
        }
    }

    var facts: [Fact] {
        let health = analysis.domainHealth
        func known(_ value: Bool?, _ yes: LocalizedStringResource) -> (LocalizedStringResource, Fact.State) {
            switch value {
            case true: return (yes, .good)
            case false: return ("缺失", .bad)
            case nil: return ("未知", .unknown)
            }
        }
        let mx = known(health.hasMx, "正常"), spf = known(health.hasSpf, "已设")
        // Missing only when the lookup succeeded and found nothing.
        let strictness: LocalizedStringResource = health.dmarcPolicy == "reject" ? "严格" : "宽松"
        let dmarc: (LocalizedStringResource, Fact.State) = if health.dmarcPolicy?.isEmpty == false {
            (strictness, .good)
        } else {
            known(health.dmarcFound == false ? false : nil, "已设")
        }
        return [Fact(id: "MX", value: mx.0, state: mx.1), Fact(id: "SPF", value: spf.0, state: spf.1), Fact(id: "DMARC", value: dmarc.0, state: dmarc.1)]
    }

    static func detail(of finding: SecurityFinding) -> String {
        // An attachment's name is the sender's own text; what follows it is the mail code's.
        if finding.id == "active-attachment", let colon = finding.detail.lastIndex(of: "："), CoreText.isTranslating {
            return "\(finding.detail[..<colon]): \(CoreText.localized(String(finding.detail[finding.detail.index(after: colon)...])))"
        }
        return CoreText.localized(finding.detail)
    }
}

/// The AI services the user agreed to send excerpts of suspicious mail to; each is asked about once.
nonisolated enum ReviewConsent {
    private static let key = "aiReviewConsent"

    static func isGiven(for config: AiConfig, core: CoreClient) async -> Bool {
        if config.autoAnalyzePhishing { return true }
        return await services(core).contains(name(of: config))
    }

    static func give(for config: AiConfig, core: CoreClient) async throws {
        let services = await services(core)
        guard !services.contains(name(of: config)) else { return }
        let json = try JSONEncoder().encode(services + [name(of: config)])
        try await core.setValue(key, String(decoding: json, as: UTF8.self))
    }

    private static func services(_ core: CoreClient) async -> [String] {
        guard let json = try? await core.value(key) else { return [] }
        return (try? JSONDecoder().decode([String].self, from: Data(json.utf8))) ?? []
    }

    /// Another model at the same address is the same service.
    private static func name(of config: AiConfig) -> String {
        var url = config.baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        while url.hasSuffix("/") { url.removeLast() }
        return url
    }
}
