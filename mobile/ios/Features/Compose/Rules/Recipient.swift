import Foundation

/// Somebody a message goes to.
nonisolated struct Recipient: Hashable, Sendable, Identifiable {
    var email: String
    var name = ""

    var id: String { email.lowercased() }
    /// The name, or the address when nobody knows one.
    var title: String { name.isEmpty ? email : name }
    var isSendable: Bool { AddressRules.isSendable(email) }

    init(email: String, name: String = "") {
        self.email = email
        self.name = name.lowercased() == email.lowercased() ? "" : name
    }
}

/// Reading and completing typed mail addresses.
nonisolated enum AddressRules {
    /// The people in typed or pasted text: `a@example.com; Lin <lin@example.com>`. Words that are
    /// not an address are kept as they are, so that they can be corrected.
    static func parse(_ text: String) -> [Recipient] {
        pieces(of: text).flatMap(people(in:))
    }

    /// Splits at commas, semicolons and line ends that are not part of a quoted name.
    private static func pieces(of text: String) -> [String] {
        var pieces = [""]
        var isQuoted = false
        for character in text {
            if character == "\"" { isQuoted.toggle() }
            if !isQuoted, character.isNewline || ",;，；、\t".contains(character) {
                pieces.append("")
            } else {
                pieces[pieces.count - 1].append(character)
            }
        }
        return pieces.map(HTMLText.trimmed).filter { !$0.isEmpty }
    }

    private static func people(in piece: String) -> [Recipient] {
        if let open = piece.lastIndex(of: "<"), let close = piece[open...].firstIndex(of: ">") {
            let email = HTMLText.trimmed(String(piece[piece.index(after: open)..<close]))
            let rest = String(piece[piece.index(after: close)...])
            guard !email.isEmpty else { return people(in: String(piece[..<open]) + rest) }
            return [Recipient(email: withoutScheme(email), name: tidyName(String(piece[..<open])))] + (rest.contains("@") ? parse(rest) : [])
        }
        let words = piece.split(whereSeparator: \.isWhitespace).map(String.init)
        guard words.contains(where: { $0.contains("@") }) else { return [Recipient(email: piece)] }
        var people: [Recipient] = []
        var name: [String] = []
        for word in words {
            if word.contains("@") {
                let email = withoutScheme(word.trimmingCharacters(in: CharacterSet(charactersIn: "()<>[]\"'")))
                people.append(Recipient(email: email, name: tidyName(name.joined(separator: " "))))
                name = []
            } else {
                name.append(word)
            }
        }
        return people
    }

    private static func withoutScheme(_ address: String) -> String {
        guard address.lowercased().hasPrefix("mailto:") else { return address }
        let rest = address.dropFirst(7)
        return String(rest.prefix { $0 != "?" })
    }

    private static func tidyName(_ name: String) -> String {
        name.trimmingCharacters(in: CharacterSet(charactersIn: "\"'()（）").union(.javaScriptSpace))
    }

    /// Nothing before or after the `@`, or none at all.
    static func isIncomplete(_ address: String) -> Bool {
        let mailbox = mailbox(of: address)
        guard let at = mailbox.lastIndex(of: "@"), at != mailbox.startIndex else { return true }
        return mailbox.index(after: at) == mailbox.endIndex
    }

    /// Whether mail can be sent there as it stands. `name@example` without the end cannot.
    static func isSendable(_ address: String) -> Bool {
        guard !isIncomplete(address), !address.contains(where: \.isWhitespace) || address.contains("<") else { return false }
        return domain(of: address) != nil
    }

    private static func mailbox(of address: String) -> Substring {
        guard address.hasSuffix(">"), let open = address.lastIndex(of: "<") else { return address[...] }
        let inner = address[address.index(after: open)...].dropLast()
        return inner.isEmpty || inner.contains(">") ? address[...] : inner
    }

    /// The part after the `@`, when it is complete.
    static func domain(of address: String) -> String? {
        let mailbox = mailbox(of: HTMLText.trimmed(address))
        guard let at = mailbox.lastIndex(of: "@") else { return nil }
        let domain = mailbox[mailbox.index(after: at)...]
        return isDeliverable(domain) ? String(domain) : nil
    }

    private static func isDeliverable(_ domain: Substring) -> Bool {
        if domain.hasPrefix("[") { return domain.count > 2 && domain.hasSuffix("]") }
        let labels = domain.split(separator: ".", omittingEmptySubsequences: false)
        return labels.count >= 2 && labels.allSatisfy { !$0.isEmpty }
    }

    /// The address and what there is of its domain, while one address is being typed.
    static func typedDomain(_ text: String) -> (name: String, domain: String)? {
        let text = HTMLText.trimmed(text)
        guard !text.contains(where: { $0.isWhitespace || "<>,;，；、".contains($0) }),
              let at = text.lastIndex(of: "@"), at != text.startIndex else { return nil }
        return (String(text[..<at]), String(text[text.index(after: at)...]))
    }

    /// Addresses that complete `name@exam` with the domains already known, in their order.
    static func completions(of text: String, domains: some Sequence<String>, limit: Int) -> [String] {
        guard let typed = typedDomain(text) else { return [] }
        let partial = typed.domain.lowercased()
        var seen: Set<String> = []
        var found: [String] = []
        for domain in domains where found.count < limit {
            let lower = domain.lowercased()
            guard lower != partial, lower.hasPrefix(partial), isDeliverable(domain[...]), seen.insert(lower).inserted else { continue }
            found.append("\(typed.name)@\(domain)")
        }
        return found
    }
}
