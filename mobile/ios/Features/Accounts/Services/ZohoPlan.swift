import Foundation

/// Where Zoho keeps a mailbox: several places, and only its owner knows in which.
enum ZohoPlan: CaseIterable, Hashable {
    case standard, organisation, other

    var incoming: String {
        switch self {
        case .standard: "imap.zoho.com"
        case .organisation: "imappro.zoho.com"
        case .other: ""
        }
    }

    var outgoing: String {
        switch self {
        case .standard: "smtp.zoho.com"
        case .organisation: "smtppro.zoho.com"
        case .other: ""
        }
    }

    var name: LocalizedStringResource {
        switch self {
        case .standard: "个人邮箱（.com）"
        case .organisation: "付费组织（.com）"
        case .other: "其他数据中心"
        }
    }

    static func using(_ servers: ServerDraft) -> ZohoPlan {
        allCases.first { $0 != .other && $0.incoming == servers.imap.trimmedHost } ?? .other
    }
}
