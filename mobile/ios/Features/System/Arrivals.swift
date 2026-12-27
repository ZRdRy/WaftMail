import Foundation

/// Tells which mail came since the user last saw the inbox, also when the app was not running
/// in between. What the inbox held then is kept with the mail.
struct Arrivals {
    private struct Known: Codable {
        /// The conversations by id, with the date of their latest message.
        var threads: [String: Int]
        /// Older ones are not in the list.
        var since: Int
        /// The mailboxes whose mail had arrived. What the first sync of a new one brings is not news.
        var accounts: Set<String>

        func isNews(_ thread: ThreadSummary) -> Bool {
            guard accounts.contains(thread.accountId) else { return false }
            guard let date = threads[thread.id] else { return thread.lastDate > since }
            return date != thread.lastDate
        }
    }

    private static let key = "arrivals.known"
    private static let limit = 300

    let core: CoreClient

    /// Everything in the inbox has been seen.
    func remember() async {
        if let inbox = try? await inbox() { await save(inbox) }
    }

    /// The unread mail that came since, the newest first. It counts as known from now on.
    /// `certain` is new in any case: it may have been stored just before the user looked away.
    func take(certain: String?) async -> [ThreadSummary] {
        guard let inbox = try? await inbox() else { return [] }
        let known = try? await core.value(Self.key).flatMap { try? JSONDecoder().decode(Known.self, from: Data($0.utf8)) }
        await save(inbox)
        return inbox.filter { $0.isUnread && ($0.id == certain || known?.isNews($0) == true) }
    }

    private func inbox() async throws -> [ThreadSummary] {
        try await core.threads(ThreadQuery(folderRole: FolderRole.inbox.rawValue, limit: Self.limit))
    }

    private func save(_ inbox: [ThreadSummary]) async {
        guard let accounts = try? await core.accounts() else { return }
        // Mail that was sent long ago and shows up only now is not news either.
        let week = Date.now.addingTimeInterval(-7 * 86_400).ms
        let known = Known(
            threads: Dictionary(inbox.map { ($0.id, $0.lastDate) }) { $1 },
            since: max(week, inbox.count < Self.limit ? 0 : inbox.last?.lastDate ?? 0),
            accounts: Set(accounts.filter { $0.lastSyncedAt != nil }.map(\.id))
        )
        guard let json = try? JSONEncoder().encode(known) else { return }
        try? await core.setValue(Self.key, String(decoding: json, as: UTF8.self))
    }
}
