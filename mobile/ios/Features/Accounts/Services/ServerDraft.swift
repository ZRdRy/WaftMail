import Foundation

/// The servers of a mailbox as they are being filled in.
struct ServerDraft: Equatable {
    enum Role: Hashable { case imap, pop3, smtp }

    enum Security: String, CaseIterable, Hashable {
        case tls
        case startTls = "starttls"

        var name: String { self == .tls ? "SSL/TLS" : "STARTTLS" }
    }

    struct Server: Equatable {
        let role: Role
        var host = ""
        var port: String
        var security = Security.tls

        init(_ role: Role) {
            self.role = role
            port = String(Self.usualPort(role, .tls))
        }

        static func usualPort(_ role: Role, _ security: Security) -> Int {
            switch (role, security) {
            case (.imap, .tls): 993
            case (.imap, .startTls): 143
            case (.pop3, .tls): 995
            case (.pop3, .startTls): 110
            case (.smtp, .tls): 465
            case (.smtp, .startTls): 587
            }
        }

        var portNumber: Int { Int(port.trimmingCharacters(in: .whitespaces)) ?? 0 }
        var isUsualPort: Bool { portNumber == Self.usualPort(role, security) }
        var isComplete: Bool { !trimmedHost.isEmpty && (1...65535).contains(portNumber) }
        var trimmedHost: String { host.trimmingCharacters(in: .whitespacesAndNewlines) }

        mutating func useUsualPort(_ security: Security) {
            self.security = security
            port = String(Self.usualPort(role, security))
        }

        mutating func set(_ host: String, _ port: Int, _ security: Security) {
            self.host = host
            self.port = port > 0 ? String(port) : String(Self.usualPort(role, security))
            self.security = security
        }
    }

    var usesPop3 = false
    var imap = Server(.imap)
    var pop3 = Server(.pop3)
    var smtp = Server(.smtp)
    /// Only receives: nothing is asked about an outgoing server.
    var isReceiveOnly = false
    /// What signs in when it is not the address.
    var loginName = ""
    /// The server wants to know which app is calling.
    var needsImapId = false

    var incoming: Server {
        get { usesPop3 ? pop3 : imap }
        set { if usesPop3 { pop3 = newValue } else { imap = newValue } }
    }

    var isComplete: Bool { missingField == nil }

    /// The first field that still needs something.
    var missingField: EntryField? {
        if !incoming.isComplete { return incoming.trimmedHost.isEmpty ? .incoming : .incomingPort }
        if !isReceiveOnly, !smtp.isComplete { return smtp.trimmedHost.isEmpty ? .outgoing : .outgoingPort }
        return nil
    }

    init() {}

    init(_ config: ServerConfig) {
        imap.set(config.imapHost, config.imapPort, config.imapTls ? .tls : .startTls)
        if let pop3 = config.pop3 {
            usesPop3 = true
            self.pop3.set(pop3.host, pop3.port, pop3.security == .tls ? .tls : .startTls)
        }
        smtp.set(config.smtpHost, config.smtpPort, Security(rawValue: config.smtpTls) ?? .tls)
        isReceiveOnly = config.receiveOnly == true
        loginName = config.loginName ?? ""
        needsImapId = config.needsImapId
    }

    /// Takes over what a search found.
    mutating func fill(from found: AutoconfigResult) {
        imap.set(found.imapHost, found.imapPort, found.imapTls ? .tls : .startTls)
        smtp.set(found.smtpHost, found.smtpPort, Security(rawValue: found.smtpTls) ?? .tls)
        needsImapId = found.needsImapId
        if let host = found.pop3Host, let port = found.pop3Port {
            pop3.set(host, port, (found.pop3Security ?? (port == 110 ? .startTls : .tls)) == .tls ? .tls : .startTls)
        } else {
            pop3 = Server(.pop3)
        }
        usesPop3 = found.pop3Only && !pop3.host.isEmpty
    }

    func config(for address: String) -> ServerConfig {
        let name = loginName.trimmingCharacters(in: .whitespacesAndNewlines)
        return ServerConfig(
            imapHost: imap.trimmedHost, imapPort: imap.portNumber, imapTls: imap.security == .tls,
            pop3: usesPop3 ? Pop3Config(host: pop3.trimmedHost, port: pop3.portNumber, security: pop3.security == .tls ? .tls : .startTls) : nil,
            receiveOnly: isReceiveOnly ? true : nil,
            smtpHost: isReceiveOnly ? "" : smtp.trimmedHost, smtpPort: isReceiveOnly ? 0 : smtp.portNumber,
            smtpTls: isReceiveOnly ? "" : smtp.security.rawValue,
            needsImapId: needsImapId,
            loginName: name.isEmpty || name == address ? nil : name
        )
    }

    /// The outgoing server that usually stands beside an incoming one: `smtp.` for `imap.`.
    static func usualOutgoingHost(beside incoming: String) -> String {
        for prefix in ["imap.", "pop3.", "pop."] where incoming.hasPrefix(prefix) {
            return "smtp." + incoming.dropFirst(prefix.count)
        }
        return incoming
    }
}

extension ServerConfig {
    /// Where mail comes from and where it goes, as `host : port`.
    var incomingLine: String { pop3.map { "\($0.host) : \($0.port)" } ?? "\(imapHost) : \(imapPort)" }
    var outgoingLine: String { "\(smtpHost) : \(smtpPort)" }
    var receivesOnly: Bool { receiveOnly == true }
}
