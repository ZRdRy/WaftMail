import Foundation
import Observation

/// What narrows a search beside its words.
nonisolated enum SearchFilter: String, CaseIterable, Identifiable, Sendable {
    case unread, files, starred, week

    var id: Self { self }

    var name: LocalizedStringResource {
        switch self {
        case .unread: Words.unread
        case .files: "有附件"
        case .starred: Words.starred
        case .week: "近 7 天"
        }
    }

    var icon: String {
        switch self {
        case .unread: "envelope"
        case .files: "paperclip"
        case .starred: "star"
        case .week: "calendar"
        }
    }
}

nonisolated struct SearchQuestion: Hashable, Sendable {
    var text = ""
    var filters: [SearchFilter] = []
    /// The mailbox to look in; `nil` looks in all.
    var scope: String?

    var words: [String] { text.split(whereSeparator: \.isWhitespace).map(String.init) }
    var isEmpty: Bool { text.isEmpty && filters.isEmpty }

    /// Mail from before this is left out: today and the six days before it stay.
    var since: Date? {
        guard filters.contains(.week) else { return nil }
        return Calendar.current.date(byAdding: .day, value: -6, to: Calendar.current.startOfDay(for: .now))
    }
}

/// A conversation found, at its newest message that matches.
nonisolated struct MailHit: Identifiable, Hashable, Sendable {
    var threadId: String
    var messageId: String?
    var isSpam = false
    var sender: Participant
    var subject: String
    var snippet: MarkedString
    var date: Date
    /// Where it is, unless that is the inbox.
    var place: String?
    /// It is a draft and nothing else: it opens to be written on.
    var isDraft = false

    /// The part of a conversation in the spam folder is read by itself.
    var id: String { isSpam ? "\(threadId)/spam" : threadId }
}

struct SearchAnswer {
    var question: SearchQuestion
    var commands: [SearchCommand] = []
    var people: [ContactSuggestion] = []
    var files: [FoundAttachment] = []
    var mail: [MailHit] = []
    /// There is more mail than was asked for.
    var isCut = false
}

/// The state of the search page. It outlives a visit to a result, so going back finds the
/// words, the results and the place in them unchanged.
@Observable final class SearchModel {
    var text: String
    var filters: [SearchFilter] = []
    var scope: String?
    /// It looks in the mailbox it was opened from.
    @ObservationIgnored var hasStarted = false
    @ObservationIgnored let place = ScrollPlace()

    /// To the latest question that was answered; it stays on screen while the next is looked up.
    private(set) var answer: SearchAnswer?
    private(set) var failure: String?
    /// The people written with most.
    private(set) var frequent: [ContactSuggestion] = []

    init(text: String) { self.text = text }

    var question: SearchQuestion {
        SearchQuestion(text: text.trimmingCharacters(in: .whitespacesAndNewlines), filters: filters, scope: scope)
    }

    func clear() {
        text = ""
        filters = []
    }

    /// Answers the current question. The caller cancels it when the question changes.
    func look(in app: AppModel) async {
        let question = question
        guard !question.isEmpty else {
            answer = nil
            failure = nil
            return
        }
        // Not for every letter of someone who types fast.
        if let answer, answer.question.text != question.text { try? await Task.sleep(for: .milliseconds(120)) }
        guard !Task.isCancelled else { return }
        do {
            let found = try await Finder(app: app, question: question).answer(keeping: answer?.question == question ? answer?.mail ?? [] : [])
            guard !Task.isCancelled else { return }
            answer = found
            failure = nil
        } catch {
            // What the same question found before is still right.
            guard !Task.isCancelled, answer?.question != question else { return }
            answer = nil
            failure = error.localizedDescription
        }
    }

    func loadFrequent(in app: AppModel) async {
        guard let people = try? await app.core.contacts(matching: "") else { return }
        let own = app.ownAddresses
        frequent = Array(people.filter { $0.score > 0 && !own.contains($0.email.lowercased()) }.sorted { $0.score > $1.score }.prefix(7))
    }

    /// Keeps the words for the next visit, once they led somewhere.
    func remember(in prefs: Prefs) {
        let text = question.text
        guard !text.isEmpty else { return }
        prefs.recentSearches = Array(([text] + prefs.recentSearches.filter { $0.caseInsensitiveCompare(text) != .orderedSame }).prefix(8))
    }
}

/// Looks one question up.
private struct Finder {
    static let limit = 200

    var app: AppModel
    var question: SearchQuestion

    /// `shown`: what the same question found before. Reading a message must not take it out of
    /// the unread ones the reader is going through.
    func answer(keeping shown: [MailHit]) async throws -> SearchAnswer {
        async let people = people()
        async let files = files()
        let items = try await items()
        let hits = conversations(items)
        let found = Set(hits.map(\.id))
        let wanted = hits + shown.filter { !found.contains($0.id) }
        let attachments = await files
        let threads = try await threads(Set(wanted.map(\.threadId) + attachments.map(\.threadId)))
        let mail = placed(wanted, in: threads, writtenTo: await recipients(of: Array(threads.values)))
        return SearchAnswer(
            question: question,
            commands: Array(SearchCommand.matching(question.words, in: app).prefix(3)),
            people: await people,
            files: Array(attachments.filter { passes(threads[$0.threadId], date: Date(ms: $0.date)) }.prefix(3)),
            mail: mail,
            isCut: items.count == Self.limit
        )
    }

    // MARK: Mail

    /// The newest messages with every word that pass the filters. Without words, the filters decide.
    private func items() async throws -> [SearchResultItem] {
        try await app.core.find(FindRequest(
            query: question.text, accountId: question.scope,
            onlyUnread: question.filters.contains(.unread), hasAttachment: question.filters.contains(.files),
            onlyStarred: question.filters.contains(.starred), since: question.since?.ms, limit: Self.limit
        ))
    }

    /// One hit for each conversation: its newest message among `items`.
    private func conversations(_ items: [SearchResultItem]) -> [MailHit] {
        var seen: Set<String> = []
        return items.compactMap { item in
            let hit = MailHit(
                threadId: item.threadId, messageId: item.messageId, isSpam: item.isSpam,
                sender: Participant(name: item.fromName, email: item.fromEmail), subject: item.subject,
                snippet: MarkedString(snippet: item.highlightedSnippet), date: Date(ms: item.date)
            )
            return seen.insert(hit.id).inserted ? hit : nil
        }
    }

    private func threads(_ ids: Set<String>) async throws -> [String: ThreadSummary] {
        guard !ids.isEmpty else { return [:] }
        let threads = try await app.core.threads(ThreadQuery(folderRole: "all", limit: ids.count, threadIds: Array(ids)))
        return Dictionary(threads.map { ($0.id, $0) }) { $1 }
    }

    /// Adds where each conversation is and who it is with, and drops those that are gone.
    private func placed(_ hits: [MailHit], in threads: [String: ThreadSummary], writtenTo recipients: [String: Participant]) -> [MailHit] {
        let own = app.ownAddresses
        return hits.compactMap { hit in
            guard let thread = threads[hit.threadId] else { return nil }
            var hit = hit
            if own.contains(hit.sender.email.lowercased()) {
                hit.sender = thread.participants.first { !own.contains($0.email.lowercased()) } ?? recipients[thread.id] ?? hit.sender
            }
            hit.place = app.place(of: thread, isSpam: hit.isSpam)
            hit.isDraft = thread.isDraftAlone
            return hit
        }
        .sorted { $0.date > $1.date }
    }

    /// Who the user's own mail without an answer went to: its senders name only the user.
    private func recipients(of threads: [ThreadSummary]) async -> [String: Participant] {
        let own = app.ownAddresses
        let ids = threads.filter { $0.isSent && $0.participants.allSatisfy { own.contains($0.email.lowercased()) } }.map(\.id)
        guard !ids.isEmpty else { return [:] }
        let query = ThreadQuery(folderRole: FolderRole.sent.rawValue, limit: ids.count, threadIds: ids)
        let sent = (try? await app.core.threads(query)) ?? []
        return Dictionary(sent.compactMap { thread in thread.participants.first.map { (thread.id, $0) } }) { $1 }
    }

    // MARK: Files and people

    /// More than are shown: the filters are about the mail they came with.
    private func files() async -> [FoundAttachment] {
        guard !question.words.isEmpty else { return [] }
        return (try? await app.core.findAttachments(question.text, accountId: question.scope)) ?? []
    }

    private func passes(_ thread: ThreadSummary?, date: Date) -> Bool {
        guard let thread else { return false }
        if question.filters.contains(.unread), !thread.isUnread { return false }
        if question.filters.contains(.starred), !thread.isStarred { return false }
        return date >= question.since ?? .distantPast
    }

    private func people() async -> [ContactSuggestion] {
        var people: [ContactSuggestion] = []
        // One letter fits nearly everyone.
        for word in question.words.prefix(3) where word.count > 1 || !word.allSatisfy(\.isASCII) {
            let found = (try? await app.core.contacts(matching: word)) ?? []
            people += found.filter { person in !people.contains { $0.email == person.email } }
        }
        // Tapping a person looks for their address: with that in the field there is nothing left to tap.
        return Array(people.filter { $0.email.caseInsensitiveCompare(question.text) != .orderedSame }.prefix(2))
    }
}

private extension AppModel {
    var ownAddresses: Set<String> { Set(accounts.map { $0.email.lowercased() }) }

    /// The name of the place a conversation is in, `nil` for the inbox.
    func place(of thread: ThreadSummary, isSpam: Bool) -> String? {
        func name(_ role: FolderRole) -> String { String(localized: role.name) }
        if thread.isTrash { return name(.trash) }
        if thread.isSpam || isSpam { return name(.spam) }
        if thread.snoozeUntil != nil { return name(.snoozed) }
        if thread.inInbox { return nil }
        if thread.isDraftAlone { return name(.drafts) }
        if thread.isArchived { return name(.archive) }
        if thread.isSent { return name(.sent) }
        return folder(thread.folderId)?.name
    }
}

private extension ThreadSummary {
    /// A draft that belongs to no conversation yet.
    var isDraftAlone: Bool { isDraft && messageCount <= 1 }
}
