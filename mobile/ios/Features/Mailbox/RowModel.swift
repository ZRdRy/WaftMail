import SwiftUI

/// One line of a list: the heading of a day, or a conversation.
struct ListLine: Identifiable, Equatable {
    enum Content: Equatable {
        case heading(String)
        case mail(RowModel)
    }

    let id: String
    var content: Content
}

/// What a row shows, worked out once when its mail changes and not while the list scrolls.
struct RowModel: Equatable {
    var thread: ThreadSummary
    var role: FolderRole
    var detail: RowDetail?
    /// Whose name and picture stand at the front.
    var person: Participant
    var who: String
    /// Messages in the conversation, when that is worth a number.
    var count: Int?
    var time: String
    var chips: [RowChip]
    /// The last one under its heading has no line below it.
    var isLast = false

    init(thread: ThreadSummary, role: FolderRole, detail: RowDetail?, labels: LabelIndex, folderId: String?, now: Date) {
        self.thread = thread
        self.role = role
        self.detail = detail
        let recipients = role == .drafts ? detail?.recipients ?? [] : role == .sent ? thread.participants : []
        switch role {
        case .drafts:
            person = recipients.first ?? Participant(name: "", email: "")
            who = detail == nil ? "" : recipients.isEmpty ? String(localized: "还没有收件人") : Self.names(recipients)
        case .sent:
            person = recipients.first ?? Participant(name: "", email: thread.accountEmail)
            who = recipients.isEmpty ? String(localized: "收件人未显示") : String(localized: "发给 \(Self.names(recipients))")
        default:
            // The other side, also in a conversation the user started.
            person = thread.participants.first { $0.email.caseInsensitiveCompare(thread.accountEmail) != .orderedSame }
                ?? thread.participants.first ?? Participant(name: "", email: "")
            who = person.displayName.isEmpty ? String(localized: "未知发件人") : person.displayName
        }
        count = thread.messageCount > 1 && role != .sent && role != .drafts ? thread.messageCount : nil
        time = DateText.short(thread.date, now: now)
        chips = RowChip.all(of: thread, role: role, detail: detail, labels: labels, folderId: folderId, now: now)
    }

    private static func names(_ people: [Participant]) -> String { people.prefix(4).map(\.displayName).listed }

    var risk: Color? {
        switch thread.securityRisk {
        case "danger": .danger
        case "caution": .amber
        default: nil
        }
    }

    /// Everything the row says, as one sentence for VoiceOver.
    var spoken: String {
        var parts: [String] = []
        if thread.isUnread { parts.append(String(localized: "未读")) }
        parts.append(who)
        if let count { parts.append(String(localized: "\(count) 封")) }
        parts.append(thread.title)
        if thread.securityRisk == "danger" { parts.append(String(localized: "有风险")) }
        if thread.securityRisk == "caution" { parts.append(String(localized: "需要核实")) }
        if !thread.snippet.isEmpty { parts.append(thread.snippet.orBlankDraft) }
        parts += chips.map(\.spoken)
        if thread.isStarred { parts.append(String(localized: "已加星标")) }
        if thread.isAnswered { parts.append(String(localized: "已回复")) }
        parts.append(time)
        return parts.joined(separator: ", ")
    }
}

extension [String] {
    /// One after the other, as names are listed in a sentence.
    var listed: String { joined(separator: String(localized: "、", comment: "Between names")) }
}

/// The small labels under a row.
enum RowChip: Hashable {
    case code(String)
    /// What became of sending a draft.
    case sending, failed, uncertain
    case wake(String)
    /// Files whose names are still being read.
    case files
    case file(String)
    case more(Int)
    case photos(Int)
    case label(RowLabel)

    static func all(of thread: ThreadSummary, role: FolderRole, detail: RowDetail?, labels: LabelIndex, folderId: String?, now: Date) -> [RowChip] {
        var chips: [RowChip] = []
        // A login code is of use for a few minutes; next week it is only noise.
        if let code = thread.otpCode, !code.isEmpty, now.timeIntervalSince(thread.date) < 86400, !thread.isTrash, !thread.isSpam {
            chips.append(.code(code))
        }
        switch detail?.delivery {
        case .waiting?: chips.append(.sending)
        case .failed?: chips.append(.failed)
        case .uncertain?: chips.append(.uncertain)
        case nil: break
        }
        if let until = thread.snoozeUntil { chips.append(.wake(DateText.future(Date(ms: until), now: now))) }
        if let detail {
            if let first = detail.files.first { chips.append(.file(first)) }
            if detail.files.count > 1 { chips.append(.more(detail.files.count - 1)) }
            if detail.photos > 0 { chips.append(.photos(detail.photos)) }
        } else if thread.hasAttachments {
            chips.append(.files)
        }
        chips += labels.labels(of: thread, except: folderId).map(RowChip.label)
        return chips
    }

    var spoken: String {
        switch self {
        case .code(let code): String(localized: "验证码 \(code)")
        case .sending: String(localized: "等待投递")
        case .failed: String(localized: "投递失败，已存草稿")
        case .uncertain: String(localized: "投递结果待确认")
        case .wake(let time): String(localized: "\(time) 回到收件箱")
        case .files: String(localized: "有附件")
        case .file(let name): String(localized: "附件 \(name)")
        case .more(let count): String(localized: "另外 \(count) 个附件")
        case .photos(let count): String(localized: "\(count) 张照片")
        case .label(let label): label.name
        }
    }
}

/// A label as a row shows it.
nonisolated struct RowLabel: Hashable {
    var id: String
    var name: String
    var color: String?
}

/// Finds the folders that a conversation's labels name.
nonisolated struct LabelIndex: Equatable {
    private nonisolated struct Key: Hashable {
        var accountId: String
        var name: String
    }

    private var byName: [Key: RowLabel] = [:]
    private var byId: [String: RowLabel] = [:]

    init() {}

    /// Of the labels that lists show; those the user or the service hides stay out of the rows too.
    init(_ folders: [Folder]) {
        for folder in folders where folder.role == FolderRole.label.rawValue && !folder.isHidden && !folder.isSystem {
            let label = RowLabel(id: folder.id, name: folder.name, color: folder.color)
            byName[Key(accountId: folder.accountId, name: folder.remoteName)] = label
            byId[folder.id] = label
        }
    }

    func labels(of thread: ThreadSummary, except folderId: String?) -> [RowLabel] {
        guard !byId.isEmpty else { return [] }
        var found = thread.labels.compactMap { byName[Key(accountId: thread.accountId, name: $0)] }
        if let own = byId[thread.folderId], !found.contains(own) { found.append(own) }
        return found.filter { $0.id != folderId }
    }
}
