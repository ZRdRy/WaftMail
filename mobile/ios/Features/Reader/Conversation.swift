import Observation
import SwiftUI

/// The conversation on screen: its messages, which of them are unfolded, and their bodies.
@Observable
final class Conversation {
    enum Phase: Equatable {
        case loading
        case ready
        /// It is no longer on the phone, deleted here or elsewhere.
        case gone
        case failed(String)
    }

    let ref: ThreadRef
    private(set) var phase = Phase.loading
    private(set) var summary: ThreadSummary?
    /// The oldest first.
    private(set) var messages: [MessageDetail] = []
    private(set) var unfolded: Set<String> = []
    /// The middle of a long conversation stays away until it is asked for.
    private(set) var showsAll = false
    /// What is to be done about it, found in its messages.
    private(set) var todos: [MailTodo] = []
    /// What was ticked here, until the mail code says the same.
    @ObservationIgnored private var ticks: [String: Bool] = [:]
    /// The verdicts of messages that came without one.
    private var verdicts: [String: SecurityAnalysis] = [:]

    @ObservationIgnored private var bodies: [String: MailBody] = [:]
    @ObservationIgnored private var translations: [String: MailTranslation] = [:]
    @ObservationIgnored private var isRead = false

    init(_ ref: ThreadRef) { self.ref = ref }

    var id: String { ref.id }

    /// The message the bars at the top and the bottom act on: the latest that is not a draft.
    var latest: MessageDetail? { messages.last { !$0.isDraft } ?? messages.last }

    /// The subject, translated while the message it came with is.
    var title: String { latest.flatMap { translation(of: $0).subject } ?? summary?.title ?? "" }

    /// Nobody has written back: there is nothing to answer yet, only something to write anew.
    var isOnlySent: Bool { messages.allSatisfy { $0.isSent || $0.isDraft } }

    // MARK: Loading

    func load(_ app: AppModel) async {
        if case .failed = phase { phase = .loading }
        do {
            if try await !read(app) { phase = .gone }
        } catch is CancellationError {
        } catch {
            if phase != .ready { phase = .failed(error.localizedDescription) }
        }
    }

    /// Reads it again after something changed. `false`: there is nothing left of it; what is on
    /// screen stays until the page leaves or calls `close`.
    func refresh(_ app: AppModel) async -> Bool { (try? await read(app)) ?? true }

    func close() { phase = .gone }

    private func read(_ app: AppModel) async throws -> Bool {
        guard let detail = try await app.core.thread(ref.id, spam: ref.spam), !detail.messages.isEmpty else { return false }
        // Before the page is first drawn, so that nothing moves down for them.
        if phase != .ready { await loadTodos(app) }
        take(detail)
        return true
    }

    /// Shows what the mailbox has of it now, and leaves folded and unfolded what the reader did.
    func take(_ detail: ThreadDetail) {
        let sorted = detail.messages.sorted { $0.date < $1.date }
        let known = Set(messages.map(\.id)), now = Set(sorted.map(\.id))
        let latest = sorted.last { !$0.isDraft } ?? sorted.last
        if known.isEmpty {
            let opened = sorted.first { $0.id == ref.messageId } ?? latest
            unfolded = Set([opened?.id].compactMap(\.self))
            if Self.middle(of: sorted).contains(where: { $0.id == opened?.id }) { showsAll = true }
        } else if let latest, !known.contains(latest.id) || unfolded.isDisjoint(with: now) {
            unfolded.insert(latest.id)
        }
        messages = sorted
        summary = detail.summary
        phase = .ready
    }

    /// The message it was opened at, when that stands too far down to be seen at once.
    var distantStart: String? {
        guard showsAll, let at = messages.firstIndex(where: { $0.id == ref.messageId }), at > 2 else { return nil }
        return messages[at].id
    }

    /// Mail that was opened is read. Without a note, and only once: marked as unread again, it
    /// stays that way.
    func markRead(_ app: AppModel) {
        guard let summary, summary.isUnread, !isRead, app.settings.markReadOnOpen else { return }
        isRead = true
        app.attempt {
            try await app.core.change([summary.id], .read, spamScope: summary.isSpam)
            app.mailChanged([summary.id])
        }
    }

    // MARK: What is to be done

    func loadTodos(_ app: AppModel) async {
        guard let all = try? await app.core.todos() else { return }
        take(all.filter { $0.threadId == id })
    }

    func take(_ found: [MailTodo]) {
        ticks = ticks.filter { id, isDone in found.contains { $0.id == id && $0.completed != isDone } }
        let now = found.map { todo in
            var todo = todo
            todo.completed = ticks[todo.id] ?? todo.completed
            return todo
        }
        // The mail code has what is done at the end. Here nothing changes places under a finger.
        let known = todos.compactMap { old in now.first { $0.id == old.id } }
        let all = known + now.filter { new in !todos.contains { $0.id == new.id } }
        if all != todos { todos = all }
    }

    /// Ticks one off, or takes the tick back.
    func tick(_ todo: MailTodo, _ isDone: Bool, in app: AppModel) {
        mark(todo.id, isDone)
        app.attempt {
            do { try await app.core.setTodo(todo.id, completed: isDone) } catch {
                self.mark(todo.id, !isDone)
                self.ticks[todo.id] = nil
                throw error
            }
        }
    }

    private func mark(_ id: String, _ isDone: Bool) {
        guard let at = todos.firstIndex(where: { $0.id == id }) else { return }
        ticks[id] = isDone
        todos[at].completed = isDone
    }

    // MARK: Folding

    func isUnfolded(_ message: MessageDetail) -> Bool { unfolded.contains(message.id) }

    func toggle(_ message: MessageDetail) {
        withAnimation(Motion.standard) {
            if unfolded.remove(message.id) == nil { unfolded.insert(message.id) }
        }
    }

    /// The first message and the last ones say most of what a long conversation is about.
    var hiddenMessages: ArraySlice<MessageDetail> { showsAll ? [] : Self.middle(of: messages) }

    static func middle(of messages: [MessageDetail]) -> ArraySlice<MessageDetail> {
        messages.count > 7 ? messages[1..<(messages.count - 3)] : []
    }

    func showAll() { withAnimation(Motion.standard) { showsAll = true } }

    /// Unfolds the messages in view that have these words in them; of many, the latest.
    func unfold(with words: String, in app: AppModel) async {
        let hidden = Set(hiddenMessages.map(\.id))
        for message in messages.filter({ !isUnfolded($0) && !$0.isDraft && !hidden.contains($0.id) }).suffix(12) {
            let mail = body(of: message)
            await mail.load(app)
            guard !Task.isCancelled else { return }
            if mail.content.text.range(of: words, options: [.caseInsensitive, .widthInsensitive]) != nil { unfolded.insert(message.id) }
        }
    }

    // MARK: What belongs to a message

    /// Kept while the conversation is open, so that folding and unfolding a message loses nothing.
    func body(of message: MessageDetail) -> MailBody {
        if let body = bodies[message.id], body.message.bodyVersion == message.bodyVersion { return body }
        let body = MailBody(message)
        bodies[message.id] = body
        translations[message.id] = nil
        return body
    }

    func translation(of message: MessageDetail) -> MailTranslation {
        let body = body(of: message)
        if let translation = translations[message.id] { return translation }
        let translation = MailTranslation(body)
        translations[message.id] = translation
        return translation
    }

    /// It was left somewhere further down, and is drawn anew on the other side of a display.
    var isHalfRead: Bool { bodies.values.contains { $0.place != nil } }

    /// Counts the times it came back to that place.
    var returns: Int { bodies.values.reduce(0) { $0 + $1.returns } }

    /// Of the messages in view, the oldest first.
    var openBodies: [MailBody] {
        let hidden = Set(hiddenMessages.map(\.id))
        return messages.filter { isUnfolded($0) && !hidden.contains($0.id) }.map(body)
    }

    // MARK: What the mail code thinks of it

    func verdict(on message: MessageDetail) -> SecurityAnalysis? { message.securityAnalysis ?? verdicts[message.id] }

    /// Asks for a verdict on a message that has none yet.
    func judge(_ message: MessageDetail, in app: AppModel) async {
        guard verdict(on: message) == nil, !message.isSent, !message.isDraft else { return }
        verdicts[message.id] = try? await app.core.analyzeSecurity(message.id)
    }

    /// The message to warn about at the top: the worst one, of equals the latest.
    var risky: MessageDetail? {
        let received = messages.reversed().filter { !$0.isSent && !$0.isDraft }
        return received.first { verdict(on: $0)?.riskLevel == "danger" } ?? received.first { verdict(on: $0)?.riskLevel == "caution" }
    }
}
