import Observation
import SwiftUI

/// Where a card goes when it leaves the pile.
enum FlowOutcome {
    case archive, snooze, trash
}

/// One conversation of the pile.
@Observable final class FlowCard: Identifiable {
    let id: String
    fileprivate(set) var thread: ThreadSummary
    /// The latest message someone sent, read before the card comes to the top.
    fileprivate(set) var message: MessageDetail?
    /// Its text, and that in the reader's own language.
    fileprivate(set) var translation: MailTranslation?
    /// `nil` while the card is on the pile.
    fileprivate(set) var outcome: FlowOutcome?
    /// Where a finger or a throw has taken it, from its place on the pile.
    fileprivate(set) var offset = CGSize.zero
    /// Where it is on screen while it is still on its way to `offset`.
    @ObservationIgnored var shown = CGSize.zero

    /// Where the pile last sent its mail. Until that was seen there, finding it elsewhere means
    /// nothing.
    @ObservationIgnored fileprivate var belongsInInbox = true
    @ObservationIgnored fileprivate var isSettled = true
    @ObservationIgnored fileprivate var sending: Task<Void, Never>?
    @ObservationIgnored fileprivate var wasUnread: Bool
    /// Counts its flights, so that the end of an old one means nothing.
    @ObservationIgnored fileprivate var flight = 0
    fileprivate(set) var isFlying = false
    @ObservationIgnored fileprivate var preparedFor: Int?

    fileprivate init(_ thread: ThreadSummary) {
        id = thread.id
        self.thread = thread
        wasUnread = thread.isUnread
    }

    /// Until its message is read: the last one who takes part, other than the reader.
    var sender: Participant {
        let others = thread.participants.filter { $0.email.caseInsensitiveCompare(thread.accountEmail) != .orderedSame }
        return message?.from ?? others.last ?? thread.participants.last ?? Participant(name: "", email: "")
    }

    /// Somebody waits for an answer, and it can be written for the reader.
    func canBeAnswered(in app: AppModel) -> Bool { app.aiEnabled && thread.needsReply }
}

/// The unread mail of the inbox as a pile of cards, the newest first. What was read before only
/// follows when the reader asks for it at the end.
///
/// A card leaves the moment it is thrown and the mail follows through `MailActions`. After every
/// change of mail the pile looks where its conversations really are: one that is back in the
/// inbox (taken back from the note, say) returns to the top, one that left it some other way
/// (archived after a reply) goes. So there is one truth, whichever button was used.
@Observable final class FlowPile {
    /// Still to go through, the top one first.
    private(set) var queue: [FlowCard] = []
    /// Gone through, the latest last.
    private(set) var done: [FlowCard] = []
    private(set) var failure: String?
    private(set) var isLoaded = false
    /// The room the cards move in.
    @ObservationIgnored var room = CGSize(width: 402, height: 874)

    /// Read mail is gone through as well.
    private(set) var includesRead = false
    /// Read mail is left in the inbox when the unread is done.
    private(set) var hasRead = false

    /// What to load next; `nil` once everything it is about is known.
    private var next: ThreadQuery?
    /// How many at once.
    private let step: Int
    /// Conversations there were to go through when they began to load.
    private var total = 0

    init(step: Int = 50, includesRead: Bool = false) {
        self.step = step
        self.includesRead = includesRead
    }

    var top: FlowCard? { queue.first }
    var remaining: Int { next == nil ? queue.count : max(queue.count, total - done.count) }
    var progress: Double { Double(done.count) / Double(max(1, done.count + remaining)) }
    var isFinished: Bool { isLoaded && queue.isEmpty && next == nil }

    /// Three cards of the pile, those in the air, and the last one that left, ready to come back.
    var drawn: [FlowCard] { done.filter { $0.isFlying || $0 === done.last } + queue.prefix(3) }

    func depth(of card: FlowCard) -> Int { queue.firstIndex { $0 === card } ?? 0 }
    func count(_ outcome: FlowOutcome) -> Int { done.count { $0.outcome == outcome } }

    // MARK: Loading

    /// Loads the pile the first time, and looks where its conversations are from then on.
    func update(in app: AppModel) async {
        do {
            if isLoaded {
                try await follow(in: app)
            } else {
                next = inbox(app, onlyUnread: true, limit: step)
                total = inboxes(app).reduce(0) { $0 + (includesRead ? $1.totalCount : $1.unreadCount) }
            }
            try await loadMore(in: app)
            if next == nil, !includesRead {
                let finds = try await findsRead(in: app)
                // The reader may have asked for it meanwhile.
                hasRead = finds && !includesRead
            }
            failure = nil
            isLoaded = true
        } catch {
            if !Task.isCancelled { failure = error.localizedDescription }
        }
        prepare(in: app)
    }

    /// Goes on with what was read before, once the unread is done.
    func goOn(in app: AppModel) async {
        guard isFinished, hasRead else { return }
        (includesRead, hasRead) = (true, false)
        next = inbox(app, onlyUnread: true, limit: step)
        total = done.count + inboxes(app).reduce(0) { $0 + $1.totalCount }
        await update(in: app)
    }

    private func inboxes(_ app: AppModel) -> [Folder] {
        app.folders.filter { $0.role == FolderRole.inbox.rawValue && (app.scope == nil || $0.accountId == app.scope) }
    }

    private func inbox(_ app: AppModel, onlyUnread: Bool = false, limit: Int) -> ThreadQuery {
        ThreadQuery(accountId: app.scope, folderRole: FolderRole.inbox.rawValue, onlyUnread: onlyUnread, limit: limit)
    }

    /// Whether there is anything in the inbox that is not on the pile.
    private func findsRead(in app: AppModel) async throws -> Bool {
        let known = Set((queue + done).map(\.id))
        return try await app.core.threads(inbox(app, limit: known.count + 1)).contains { !known.contains($0.id) }
    }

    /// Shows more of what comes next than the few cards that are always there.
    func readOn(in app: AppModel) async { try? await loadMore(in: app, atLeast: queue.count + 1) }

    private func loadMore(in app: AppModel, atLeast count: Int = 8) async throws {
        while queue.count < count, let query = next {
            let page = try await app.core.threads(query)
            try Task.checkCancellation()
            add(page)
            if page.count == query.limit, let last = page.last {
                next = query.after(last)
            } else if query.onlyUnread, includesRead {
                next = inbox(app, limit: query.limit)
            } else {
                next = nil
            }
        }
    }

    private func add(_ threads: [ThreadSummary]) {
        let known = Set((queue + done).map(\.id))
        queue += threads.filter { !known.contains($0.id) }.map { FlowCard($0) }
    }

    /// Reads the messages of the next cards, before they are needed.
    private func prepare(in app: AppModel) {
        let own = Set(app.accounts.map { $0.email.lowercased() })
        for card in queue.prefix(4) where card.preparedFor != card.thread.lastDate {
            card.preparedFor = card.thread.lastDate
            Task {
                guard let messages = try? await app.core.thread(card.id)?.messages.filter({ !$0.isDraft }) else {
                    // Tried again with the next change.
                    return card.preparedFor = nil
                }
                let message = messages.last { !own.contains($0.from.email.lowercased()) } ?? messages.last
                (card.message, card.translation) = (message, message.map { MailTranslation(MailBody($0)) })
            }
        }
    }

    // MARK: Following the mail

    private func follow(in app: AppModel) async throws {
        let inbox = ThreadQuery(accountId: app.scope, folderRole: FolderRole.inbox.rawValue, limit: 20)
        let cards = queue + done
        var known = inbox
        known.threadIds = cards.map(\.id)
        known.limit = max(1, cards.count)
        let here = Dictionary(try await app.core.threads(known).map { ($0.id, $0) }) { $1 }
        let latest = next == nil ? try await app.core.threads(self.inbox(app, onlyUnread: !includesRead, limit: 20)) : []
        try Task.checkCancellation()
        var gone: [FlowCard] = []
        for card in cards {
            let isHere = here[card.id] != nil
            if let thread = here[card.id], card.outcome == nil { card.thread = thread }
            if isHere == card.belongsInInbox {
                card.isSettled = true
            } else if card.isSettled {
                card.belongsInInbox = isHere
                if isHere { putBack(card) } else { gone.append(card) }
            }
        }
        if !gone.isEmpty {
            let elsewhere = ThreadQuery(folderRole: "all", limit: gone.count, threadIds: gone.map(\.id))
            let places = Dictionary(try await app.core.threads(elsewhere).map { ($0.id, $0) }) { $1 }
            for card in gone where card.outcome == nil {
                let place = places[card.id]
                leave(card, as: place?.isTrash ?? true ? .trash : place?.snoozeUntil != nil ? .snooze : .archive)
            }
        }
        // Mail that came in the meantime goes to the bottom.
        add(latest)
    }

    /// Changes the mail of a card and waits until that was seen, one change after the other: the
    /// mail code may run two calls in any order.
    private func send(_ card: FlowCard, toInbox: Bool, in app: AppModel, _ change: @escaping () -> Void) {
        let before = card.sending
        card.sending = Task {
            await before?.value
            card.belongsInInbox = toInbox
            card.isSettled = false
            change()
            let end = Date.now.addingTimeInterval(4)
            while !card.isSettled, Date.now < end { try? await Task.sleep(for: .milliseconds(30)) }
            guard !card.isSettled else { return }
            // It could not be changed: the card goes where its mail still is.
            card.isSettled = true
            await update(in: app)
        }
    }

    // MARK: By hand

    /// Sends the top card away. `velocity`: sideways, of the finger that threw it.
    func finish(_ outcome: FlowOutcome, velocity: CGFloat = 0, in app: AppModel) {
        guard let card = top else { return }
        let thread = card.thread
        if outcome == .trash, app.settings.confirmBeforeTrash {
            // Asks first; the card goes when the mail has.
            return app.mail.trash([thread], quiet: true)
        }
        leave(card, as: outcome, velocity: velocity)
        send(card, toInbox: false, in: app) { [self] in
            switch outcome {
            case .archive: app.mail.archive([thread], quiet: true)
            case .trash: app.mail.trash([thread], asked: true, quiet: true)
            case .snooze:
                // At once until tomorrow morning; the note offers another time.
                app.mail.snooze([thread], until: Self.tomorrow, undoTitle: "换个时间") { [self] in
                    card.belongsInInbox = true
                    putBack(card)
                    app.router.present(.snooze([thread]))
                }
            }
            if thread.isUnread, outcome != .snooze { app.mail.setRead([thread], true, quiet: true) }
        }
        Task { try? await loadMore(in: app); prepare(in: app) }
    }

    /// Brings the last card back.
    func stepBack(in app: AppModel) {
        guard let card = done.last else { return }
        // The note about it has nothing to offer any more.
        if card.outcome == .snooze, app.toasts.current?.isCountdown == false { app.toasts.finish() }
        let thread = card.thread
        let change: ThreadChange = switch card.outcome {
        case .trash: .trash
        case .snooze: .snooze(until: Self.tomorrow.ms)
        default: .archive
        }
        putBack(card)
        send(card, toInbox: true, in: app) {
            app.mail.takeBack(change, from: thread)
            if card.wasUnread { app.mail.setRead([thread], false, quiet: true) }
        }
        prepare(in: app)
    }

    /// Takes a card out of the pile and lays it on top. `flies`: from the right, where it was chosen.
    func bring(_ card: FlowCard, flies: Bool, in app: AppModel) {
        guard let at = queue.firstIndex(where: { $0 === card }), at > 0 else { return }
        Haptic.tick()
        card.flight += 1
        if flies { card.offset = CGSize(width: room.width, height: 0) }
        withAnimation(Self.settling) { queue.insert(queue.remove(at: at), at: 0) }
        // One turn later, for a card that was not drawn until now to start from there.
        if flies { Task { withAnimation(.spring(response: 0.44, dampingFraction: 1)) { card.offset = .zero } } }
        prepare(in: app)
    }

    // MARK: With the top card

    // A key is heard by the first button that has it, which may be on the card that has just gone.
    // So the buttons of a card do not say which one they mean.

    func toggleStar(in app: AppModel) {
        guard let card = top else { return }
        app.mail.setStarred([card.thread], !card.thread.isStarred)
        card.thread.isStarred.toggle()
    }

    /// Shows it in the reader's own language, or again as it was written.
    func toggleTranslation(in app: AppModel) {
        guard let translation = top?.translation, translation.language != nil else { return }
        if translation.state == .original { translation.translate(app) } else { translation.showOriginal() }
    }

    func reply(in app: AppModel) {
        guard let card = top else { return }
        app.router.compose(.reply(threadId: card.id, messageId: card.message?.id))
    }

    /// Has the answer written.
    func answer(in app: AppModel) {
        guard let card = top, card.canBeAnswered(in: app) else { return }
        app.router.present(.aiReply(threadId: card.id, messageId: card.message?.id))
    }

    private static var tomorrow: Date {
        let calendar = Calendar.current
        let day = calendar.date(byAdding: .day, value: 1, to: .now) ?? .now
        return calendar.date(bySettingHour: 9, minute: 0, second: 0, of: day) ?? day
    }

    // MARK: Moving

    /// Follows a finger from where the card is, or stops it there.
    func drag(_ card: FlowCard, to offset: CGSize) {
        card.flight += 1
        card.offset = offset
    }

    /// Lets go of a card that was not thrown far enough.
    func release(_ card: FlowCard, velocity: CGFloat) {
        withAnimation(Self.spring(from: card.offset.width, to: 0, velocity: velocity, response: 0.38, damping: 0.8)) { card.offset = .zero }
    }

    private func leave(_ card: FlowCard, as outcome: FlowOutcome, velocity: CGFloat = 0) {
        card.wasUnread = card.thread.isUnread
        card.outcome = outcome
        card.isFlying = true
        card.flight += 1
        let flight = card.flight
        withAnimation(Self.settling) {
            queue.removeAll { $0 === card }
            done.append(card)
        }
        let target = away(outcome)
        let animation = switch outcome {
        case .trash: Self.spring(from: card.offset.height, to: target.height, velocity: 600, response: 0.5, damping: 1)
        case .archive: Self.spring(from: card.offset.width, to: target.width, velocity: max(velocity, 900), response: 0.5, damping: 1)
        case .snooze: Self.spring(from: card.offset.width, to: target.width, velocity: min(velocity, -900), response: 0.5, damping: 1)
        }
        withAnimation(animation) { card.offset = target } completion: { [self] in
            if card.flight == flight { card.isFlying = false }
            // Far down the way back, a message can be read again when it is needed.
            for old in done.dropLast(3) where old.message != nil { (old.message, old.translation, old.preparedFor) = (nil, nil, nil) }
        }
    }

    private func putBack(_ card: FlowCard) {
        guard let outcome = card.outcome else { return }
        card.flight += 1
        if !card.isFlying { card.offset = away(outcome) }
        card.outcome = nil
        card.isFlying = false
        withAnimation(Self.settling) {
            done.removeAll { $0 === card }
            queue.insert(card, at: 0)
        }
        // One turn later, for a card that was not drawn until now to start from outside.
        Task { withAnimation(.spring(response: 0.44, dampingFraction: 1)) { card.offset = .zero } }
    }

    private func away(_ outcome: FlowOutcome) -> CGSize {
        switch outcome {
        case .archive: CGSize(width: room.width * 1.5, height: 0)
        case .snooze: CGSize(width: -room.width * 1.5, height: 0)
        case .trash: CGSize(width: 0, height: room.height)
        }
    }

    private static let settling = Animation.spring(response: 0.4, dampingFraction: 1)

    /// A spring that starts with the speed (points per second) something already has.
    private static func spring(from: CGFloat, to: CGFloat, velocity: CGFloat, response: Double, damping: Double) -> Animation {
        let distance = to - from
        return .interpolatingSpring(Spring(response: response, dampingRatio: damping), initialVelocity: abs(distance) < 1 ? 0 : velocity / distance)
    }
}
