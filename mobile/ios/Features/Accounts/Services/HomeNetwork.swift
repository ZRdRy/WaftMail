import Foundation

/// The network the user is in, at home or at work. The phone only reaches devices there if iOS
/// has been told that Waft may.
nonisolated enum HomeNetwork {
    /// Whether a server's name or address is that of such a device.
    static func contains(_ host: String) -> Bool {
        let host = host.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !host.isEmpty else { return false }
        if host.hasSuffix(".local") || !host.contains(".") { return true }
        let parts = host.split(separator: ".").compactMap { Int($0) }
        guard parts.count == 4 else { return false }
        return parts[0] == 10 || (parts[0] == 192 && parts[1] == 168) || (parts[0] == 172 && (16...31).contains(parts[1]))
    }

    /// The same for a web address.
    static func contains(address: String) -> Bool { URL(string: address)?.host().map { contains($0) } ?? false }
}
