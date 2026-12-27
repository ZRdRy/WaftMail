import Foundation

/// Who an answer goes to, and how it hangs on to the conversation.
nonisolated struct ReplyFields: Hashable, Sendable {
    enum Mode: String, Sendable { case reply, replyAll, forward }

    var to: [String]
    var cc: [String]
    var subject: String
    var inReplyTo: String?
    var references: String?
    /// The answer goes to somebody else than the sender, or may.
    var notice: String?

    /// `own`: the address of the mailbox that answers. `others`: the user's other addresses, which
    /// "reply all" leaves out.
    init(to message: MessageDetail, mode: Mode, own: String, others: [String] = []) {
        let ownKey = Self.key(own)
        let otherKeys = Set(others.map(Self.key))
        var seen: Set<String> = [ownKey]
        func distinct(_ people: [Participant], leavingOut excluded: Set<String> = []) -> [String] {
            people.map { HTMLText.trimmed($0.email) }.filter { address in
                let key = address.lowercased()
                return !key.isEmpty && !excluded.contains(key) && seen.insert(key).inserted
            }
        }

        let isFromSelf = !ownKey.isEmpty && Self.key(message.from.email) == ownKey
        let replyTo = message.replyTo ?? []
        let preferred = isFromSelf ? message.to : replyTo.isEmpty ? [message.from] : replyTo
        to = mode == .forward ? [] : distinct(preferred)
        if mode == .replyAll {
            to += distinct(message.to, leavingOut: otherKeys)
            cc = distinct(message.cc, leavingOut: otherKeys)
        } else {
            cc = []
        }

        let prefix = mode == .forward ? "Fwd:" : "Re:"
        subject = message.subject.lowercased().hasPrefix(prefix.lowercased()) ? message.subject : "\(prefix) \(message.subject)"
        inReplyTo = mode == .forward ? nil : message.rfcMessageId
        references = inReplyTo

        let goesElsewhere = !isFromSelf && replyTo.contains { Self.key($0.email) != Self.key(message.from.email) }
        if mode == .forward {
            notice = nil
        } else if goesElsewhere {
            let targets = replyTo.map(\.email).joined(separator: String(localized: "、", comment: "Between names"))
            notice = String(localized: "原发件人是 \(message.from.email)。这封邮件指定回复到 \(targets)。")
        } else if message.replyTo == nil {
            notice = String(localized: "这封旧邮件的回复地址尚未同步，请核对实际收件人。")
        }
    }

    static func key(_ address: String) -> String { HTMLText.trimmed(address).lowercased() }

    /// The message an answer to a conversation goes to: the latest one that is not a draft.
    static func latest(of messages: [MessageDetail]) -> MessageDetail? {
        messages.last { !$0.isDraft } ?? messages.last
    }
}
