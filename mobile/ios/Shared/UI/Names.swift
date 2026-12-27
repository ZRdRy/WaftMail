import SwiftUI

/// What the inbox is sorted into. `reply` is not a category of its own: mail waiting for an
/// answer is also one of the others.
nonisolated struct MailCategory: Hashable, Identifiable, Sendable {
    var id: String
    var name: String

    static let reply = MailCategory(id: "reply", name: String(localized: "待回复"))

    static let all = [
        MailCategory(id: "people", name: String(localized: "往来邮件")),
        MailCategory(id: "notification", name: String(localized: "通知")),
        MailCategory(id: "newsletter", name: String(localized: "订阅")),
        MailCategory(id: "receipt", name: String(localized: "账单与订单")),
        MailCategory(id: "verification", name: String(localized: "验证码")),
        MailCategory(id: "promotion", name: String(localized: "推广")),
        MailCategory(id: "other", name: String(localized: "其他")),
    ]
}

extension FolderRole {
    var name: LocalizedStringResource {
        switch self {
        case .inbox: "收件箱"
        case .starred: "星标邮件"
        case .snoozed: Words.snoozed
        case .sent: "已发送"
        case .drafts: "草稿箱"
        case .archive: "归档邮件"
        case .spam: "垃圾邮件"
        case .trash: "废纸篓"
        case .label: "文件夹"
        }
    }

    var icon: String {
        switch self {
        case .inbox: "tray"
        case .starred: "star"
        case .snoozed: "clock"
        case .sent: "paperplane"
        case .drafts: "doc.text"
        case .archive: "archivebox"
        case .spam: "exclamationmark.shield"
        case .trash: "trash"
        case .label: "tag"
        }
    }

    /// What an empty list says. (Without `return`, the compiler collects only the first pair for the
    /// translations.)
    var empty: (title: LocalizedStringResource, detail: LocalizedStringResource?) {
        switch self {
        case .inbox: return ("都处理完了", "新邮件到了会出现在这里")
        case .starred: return ("还没有星标邮件", "重要的邮件点一下星标，就会收在这里")
        case .snoozed: return ("没有稍后处理的邮件", "右滑一封邮件，选个时间让它再回来")
        case .sent: return ("还没有发过邮件", nil)
        case .drafts: return ("没有草稿", "写到一半关掉，会自动存在这里")
        case .archive: return ("没有归档的邮件", nil)
        case .spam: return ("没有垃圾邮件", nil)
        case .trash: return ("废纸篓是空的", nil)
        case .label: return ("这个文件夹还是空的", "长按一封邮件，选“移动到…”")
        }
    }
}

extension SwipeAction {
    var name: LocalizedStringResource {
        switch self {
        case .archive: "归档"
        case .trash: "删除"
        case .read: "已读 / 未读"
        case .snooze: "稍后"
        case .star: "星标"
        case .move: "移动"
        }
    }

    var icon: String {
        switch self {
        case .archive: "archivebox"
        case .trash: "trash"
        case .read: "envelope.open"
        case .snooze: "clock"
        case .star: "star"
        case .move: "folder"
        }
    }

    var tint: Color {
        switch self {
        case .archive: Color(hex: 0x1f9d57)
        case .trash: Color(hex: 0xe5383b)
        case .read: Color(hex: 0x2f74f0)
        case .snooze: Color(hex: 0xe08a0c)
        case .star: Color(hex: 0xd99a08)
        case .move: Color(hex: 0x6d5bd6)
        }
    }
}

nonisolated extension Participant {
    /// What to call them: the name, else what stands before the @.
    var displayName: String {
        name.isEmpty ? String(email.prefix { $0 != "@" }) : name
    }
}

nonisolated extension ThreadSummary {
    var date: Date { Date(ms: lastDate) }

    var title: String { subject.orNoSubject }
}

nonisolated extension String {
    /// A subject as it is shown. The mail code stores words of its own for a missing one, always in Chinese.
    var orNoSubject: String {
        switch self {
        case "", "(无主题)": String(localized: "(无主题)")
        case "(无主题草稿)": String(localized: "(无主题草稿)")
        default: self
        }
    }

    /// The beginning of a message as it is shown, with the same for a draft without text.
    var orBlankDraft: String { self == "(空白草稿)" ? String(localized: "(空白草稿)") : self }
}

/// The symbol for a file, by its kind.
nonisolated func fileIcon(filename: String, mimeType: String) -> String {
    let kind = filename.split(separator: ".").last.map { $0.lowercased() } ?? ""
    if mimeType.hasPrefix("image/") { return "photo" }
    if mimeType.hasPrefix("video/") { return "film" }
    if mimeType.hasPrefix("audio/") { return "waveform" }
    switch kind {
    case "pdf", "doc", "docx", "txt", "md", "rtf", "pages": return "doc.text"
    case "xls", "xlsx", "csv", "numbers": return "tablecells"
    case "ppt", "pptx", "key": return "rectangle.on.rectangle"
    case "zip", "rar", "7z", "gz", "tar": return "doc.zipper"
    case "ics": return "calendar"
    default: return "doc"
    }
}
