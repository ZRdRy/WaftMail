import Foundation

/// Something about a message that looks like a slip.
nonisolated enum SendWarning: Hashable, Sendable {
    /// The answer goes to somebody else than the sender.
    case replyNotice(String)
    case accountChanged(from: String, to: String)
    /// An address that is nearly, but not quite, one already known.
    case lookalike(written: String, known: Recipient)
    case missingAttachment
    case emptySubject
}

/// The look at a message before it goes out. It only speaks up when something seems wrong.
nonisolated enum SendCheck {
    /// The message as it was opened.
    struct Opened: Hashable, Sendable {
        var account = ""
        var recipients: [Recipient] = []
        var isReply = false
        var notice: String?
    }

    struct Sending: Hashable, Sendable {
        var account: String
        var recipients: [Recipient]
        var subject: String
        var text: String
        var hasAttachments: Bool
    }

    static func warnings(opened: Opened, sending: Sending, contacts: [Recipient] = []) -> [SendWarning] {
        var warnings: [SendWarning] = []
        if opened.isReply {
            if let notice = opened.notice, !notice.isEmpty { warnings.append(.replyNotice(notice)) }
            if !opened.account.isEmpty, opened.account.lowercased() != sending.account.lowercased() {
                warnings.append(.accountChanged(from: opened.account, to: sending.account))
            }
        }
        let known = Set(opened.recipients.map(\.id)).union(contacts.map(\.id))
        for person in sending.recipients where !known.contains(person.id) {
            let similar = (opened.isReply ? opened.recipients.first { looksLike(person.email, $0.email) } : nil)
                ?? contacts.first { isSlip(person.email, for: $0.email) }
            if let similar { warnings.append(.lookalike(written: person.email, known: similar)) }
        }
        if !sending.hasAttachments, mentionsAttachment("\(sending.subject) \(sending.text)") { warnings.append(.missingAttachment) }
        if HTMLText.trimmed(sending.subject).isEmpty { warnings.append(.emptySubject) }
        return warnings
    }

    static func mentionsAttachment(_ text: String) -> Bool {
        let lower = text.lowercased()
        return ["附件", "附上", "attached", "attachment", "添付", "ci-joint", "pièce jointe", "pièces jointes", "adjunt"].contains { lower.contains($0) }
    }

    /// In a conversation: a domain that is nearly the same, or the same name somewhere else.
    private static func looksLike(_ written: String, _ known: String) -> Bool {
        let (written, known) = (parts(written), parts(known))
        guard !written.domain.isEmpty, !known.domain.isEmpty, written.domain != known.domain else { return false }
        return distance(written.domain, known.domain) <= 2 || (written.name.count >= 3 && written.name == known.name)
    }

    /// Among all contacts: the same name with a letter or two wrong after the `@`.
    private static func isSlip(_ written: String, for known: String) -> Bool {
        let (written, known) = (parts(written), parts(known))
        guard !written.domain.isEmpty, !known.domain.isEmpty, written.domain != known.domain else { return false }
        return written.name == known.name && distance(written.domain, known.domain) <= 2
    }

    private static func parts(_ address: String) -> (name: [UInt16], domain: [UInt16]) {
        let lower = Array(address.lowercased().utf16)
        guard let at = lower.lastIndex(of: 0x40) else { return (Array(lower.dropLast()), lower) }
        return (Array(lower[..<at]), Array(lower[(at + 1)...]))
    }

    /// How many letters have to change to get from one word to the other.
    static func distance(_ a: [UInt16], _ b: [UInt16]) -> Int {
        var row = Array(0...b.count)
        for i in a.indices {
            var diagonal = row[0]
            row[0] = i + 1
            for j in b.indices {
                let above = row[j + 1]
                row[j + 1] = min(above + 1, row[j] + 1, diagonal + (a[i] == b[j] ? 0 : 1))
                diagonal = above
            }
        }
        return row[b.count]
    }
}
