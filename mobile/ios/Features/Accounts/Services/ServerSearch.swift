import SwiftUI

/// Where looking for the servers of a mail domain has got to.
enum ServerSearch: Equatable {
    case idle
    /// One of the services on the list hands out these addresses: there is nothing to look for.
    case known(domain: String, ProviderKind)
    case running(domain: String)
    case finished(domain: String, AutoconfigResult)
    case failed(domain: String, message: String)

    var domain: String? {
        switch self {
        case .idle: nil
        case .known(let domain, _), .running(let domain), .finished(let domain, _), .failed(let domain, _): domain
        }
    }
}

extension ServerSearch {
    var result: AutoconfigResult? {
        if case .finished(_, let result) = self { result } else { nil }
    }

    var hasFailed: Bool {
        if case .failed = self { true } else { false }
    }

    /// Good news about what was found.
    func confirmation(receivesOnly: Bool) -> (title: LocalizedStringResource, detail: LocalizedStringResource)? {
        switch self {
        case .known(let domain, let kind):
            return ("找到了 \(domain) 的服务器", "邮箱服务商：\(String(localized: MailService.of(kind).name))")
        case .finished(let domain, let result) where issue(receivesOnly: receivesOnly) == nil:
            if result.pop3Only { return ("找到了 \(domain) 的 POP3 收信服务器", "已读、归档和删除只在这台手机上生效，服务器上的邮件不动。") }
            if let kind = result.provider { return ("找到了 \(domain) 的服务器", "邮箱服务商：\(String(localized: MailService.of(kind).name))") }
            let servers: LocalizedStringResource = receivesOnly ? "收信 \(result.imapHost)" : "收信 \(result.imapHost)，发信 \(result.smtpHost)"
            return ("找到了 \(domain) 的服务器", servers)
        default:
            return nil
        }
    }

    /// What stands in the way, or has to be decided first.
    func issue(receivesOnly: Bool) -> ConnectionIssue? {
        switch self {
        case .idle, .known, .running:
            return nil
        case .failed(let domain, let message):
            return ConnectionIssue(
                title: "没能查找 \(domain) 的服务器", advice: "检查一下网络，或者直接填写服务器。",
                detail: CoreText.localized(message), remedy: .searchAgain
            )
        case .finished(let domain, let result):
            return result.issue(for: domain, receivesOnly: receivesOnly)
        }
    }
}

private extension AutoconfigResult {
    func issue(for domain: String, receivesOnly: Bool) -> ConnectionIssue? {
        switch unsupported {
        case "proton":
            return ConnectionIssue(
                title: "手机上还加不了这个邮箱",
                advice: "\(domain) 的邮箱由 Proton Mail 托管。它只能通过电脑上的 Proton Mail Bridge 收发，手机连不上。",
                remedy: .chooseAnother
            )
        case "tuta":
            return ConnectionIssue(
                title: "这个邮箱加不了", advice: "\(domain) 的邮箱由 Tuta 托管。它不支持 IMAP，其他邮件 App 也都连不上。", remedy: .chooseAnother
            )
        case .some:
            return ConnectionIssue(title: "这个邮箱加不了", advice: "\(domain) 的邮箱服务不允许邮件 App 收发。", remedy: .chooseAnother)
        case nil:
            break
        }
        switch tlsProblem {
        case "outdated":
            return ConnectionIssue(
                title: "服务器的加密方式太旧", advice: "\(imapHost) 只支持过时的加密方式，所以 Waft 不会把密码发给它。请联系邮箱管理员升级。",
                remedy: .editServers
            )
        case .some:
            return ConnectionIssue(
                title: "服务器的证书无法验证",
                advice: "\(imapHost) 的证书可能是自己签发的，或者已经过期，所以 Waft 不会把密码发给它。请联系邮箱管理员更换证书。",
                remedy: .editServers
            )
        case nil:
            break
        }
        if provider == .outlook {
            return ConnectionIssue(
                title: "这个邮箱要用 Microsoft 账号登录", advice: "\(domain) 的邮箱由 Microsoft 365 托管，不能用密码登录。", remedy: .signInWithMicrosoft
            )
        }
        if pop3Only || source == "builtin" || (imapVerified && (smtpVerified || receivesOnly)) { return nil }
        if imapVerified {
            return ConnectionIssue(
                title: "只找到了收信服务器", advice: "\(imapHost) 能连上，发信服务器还没找到。可以先只收信，或者向邮箱管理员要发信服务器的地址。",
                remedy: .receiveOnly, concernsServers: true
            )
        }
        if found {
            return ConnectionIssue(
                title: "服务器暂时连不上", advice: "找到了 \(domain) 公布的服务器，但它没有回应。检查网络后可以直接连接试试。", remedy: .searchAgain
            )
        }
        return ConnectionIssue(
            title: "没有找到 \(domain) 的服务器", advice: "先看看地址有没有写错。下面填的是常见的服务器名，请向邮箱管理员核对。",
            remedy: .searchAgain, concernsServers: true
        )
    }
}

extension AutoconfigResult {
    /// Trying to connect to these servers makes sense.
    var isWorthTrying: Bool { unsupported == nil && tlsProblem == nil && provider != .outlook && (found || pop3Only) }
}

/// The search for servers, told below the address it is for.
struct ServerSearchNote: View {
    var search: ServerSearch
    var receivesOnly = false

    var body: some View {
        switch search {
        case .running(let domain): SearchingNote(domain: domain)
        default:
            if let news = search.confirmation(receivesOnly: receivesOnly) {
                HStack(alignment: .firstTextBaseline, spacing: 7) {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(.positive)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(plain: news.title).foregroundStyle(.ink2)
                        Text(plain: news.detail).foregroundStyle(.ink3)
                    }
                    Spacer(minLength: 0)
                }
                .font(13)
                .accessibilityElement(children: .combine)
            }
        }
    }
}

private struct SearchingNote: View {
    var domain: String
    @State private var isSlow = false

    var body: some View {
        HStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Group {
                if isSlow { Text(plain: "还在查找 \(domain) 的服务器，有的回应得慢…") } else { Text(plain: "正在查找 \(domain) 的收发服务器…") }
            }
            .contentTransition(.opacity)
            Spacer(minLength: 0)
        }
        .font(13)
        .foregroundStyle(.ink3)
        .accessibilityElement(children: .combine)
        .task {
            try? await Task.sleep(for: .seconds(6))
            if !Task.isCancelled { withAnimation { isSlow = true } }
        }
    }
}
