import Foundation

/// A mail address as it is being typed: a name in front of one of the service's domains or, as
/// soon as it contains an "@", the whole address.
struct AddressDraft: Equatable {
    var text = ""
    private(set) var domains: [String] = []
    /// `nil` while the whole address is written out.
    private var domain: String?

    init(domains: [String] = [], address: String = "") {
        self.domains = domains
        domain = domains.first
        text = address
        settle()
    }

    var address: String {
        let typed = trimmed
        guard let suffix, !typed.isEmpty else { return typed }
        return "\(typed)@\(suffix)"
    }

    /// The domain that stands behind what is typed.
    var suffix: String? { text.contains("@") ? nil : domain }

    var isEmpty: Bool { trimmed.isEmpty }

    var isComplete: Bool { address.wholeMatch(of: #/[^\s@<>]+@[^\s@<>]+/#) != nil }

    /// Its domain, once there is one whose servers can be looked for.
    var mailDomain: String? { isComplete ? Self.domain(of: address) : nil }

    /// The part of an address behind the "@", when it has a dot.
    static func domain(of address: String) -> String? {
        guard let at = address.lastIndex(of: "@") else { return nil }
        var domain = address[address.index(after: at)...].trimmingCharacters(in: .whitespaces).lowercased()
        if domain.hasSuffix(".") { domain.removeLast() }
        return domain.contains(".") ? domain : nil
    }

    /// Once the field is left: an address on one of the service's domains shows in its two parts
    /// again, and an empty field has its usual domain back.
    mutating func settle() {
        if isEmpty {
            domain = domains.first
            text = ""
        } else if let own = Self.domain(of: trimmed), domains.contains(own) {
            domain = own
            text = name
        }
    }

    mutating func choose(_ domain: String) {
        text = name
        self.domain = domain
    }

    /// For an address on a domain that is not on the list.
    mutating func writeOut() {
        if !name.isEmpty { text = "\(name)@" }
        domain = nil
    }

    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var name: String { String(trimmed.prefix { $0 != "@" }) }
}
