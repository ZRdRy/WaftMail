import Observation
import SwiftUI

/// One message that is being written: who it goes to, its text, its files, and whether it is
/// kept. The page shows it; while the page is closed it waits at the `ComposeDesk`.
@Observable
final class ComposeModel {
    enum Kind { case new, reply, forward, draft }

    enum Phase: Equatable {
        case opening, ready
        case failed(String)
        /// An earlier attempt to send this draft may have worked.
        case unsure
    }

    /// What can be typed in.
    enum Field: Hashable {
        case to, cc, bcc, subject, body, ask

        static let people: [Field] = [.to, .cc, .bcc]
    }

    /// What became of the mail that is answered or forwarded.
    enum OriginalState: Equatable {
        case settled, loading
        case failed(String)
    }

    @ObservationIgnored let app: AppModel
    @ObservationIgnored let core: CoreClient
    let editor = Editor()
    let keyboard = Keyboard()

    @ObservationIgnored var composition: Composition?
    /// The draft keeps this id from its first save until it is sent.
    var id = "draft:\(UUID().uuidString.lowercased())"
    var kind = Kind.new
    var phase = Phase.opening

    // MARK: Fields

    var accountId = "" { didSet { if accountId != oldValue { touch() } } }
    private var people: [Field: [Recipient]] = [:]
    /// Typed in a field, but not an address yet.
    private var typed: [Field: String] = [:]
    var subject = "" { didSet { if subject != oldValue { touch() } } }
    var files: [ComposeFile] = [] { didSet { if files != oldValue { touch() } } }
    /// The signature of the mailbox stands under the text.
    var isSigned = false { didSet { if isSigned != oldValue { touch() } } }
    /// Copies and the sender are unfolded.
    var showsAllFields = false

    /// The message's HTML around the text: what stood there when it was opened.
    @ObservationIgnored var body = ComposeBody()
    var original: KeptOriginal? { didSet { if original != oldValue { touch() } } }
    var originalState = OriginalState.settled
    @ObservationIgnored var answered: MessageDetail?

    // MARK: Belonging to a conversation

    var threadId: String?
    var inReplyTo: String?
    var references: String?
    /// The answer goes to somebody else than the sender, or may.
    var notice: String?
    /// Sending it did not work before.
    var failure: ComposeFailure?

    // MARK: Being kept

    /// The latest changes are kept.
    var isSaved = false
    var saveProblem: String?
    /// Counts the changes.
    @ObservationIgnored private(set) var changes = 0
    /// The message as it was opened.
    @ObservationIgnored var opened: ComposeRequest?
    /// There is a draft with the message's id, and this is in it.
    @ObservationIgnored var hasDraft = false
    @ObservationIgnored var kept: ComposeRequest?
    /// It was kept in a pause while typing: the mail server gets it later, or when its page closes.
    @ObservationIgnored var isHeldBack = false
    /// It came with a text that is nowhere else, such as an answer the AI wrote.
    @ObservationIgnored var cameWithText = false
    /// A draft on the server that this message takes the place of.
    @ObservationIgnored var replacedDraft: String?
    /// It was thrown away. A file that arrives afterwards must not bring it back.
    @ObservationIgnored var isDiscarded = false
    @ObservationIgnored var pause: Task<Void, Never>?
    @ObservationIgnored let lane = ComposeLane()

    // MARK: Being sent

    @ObservationIgnored var openedCheck = SendCheck.Opened()
    /// The conversation that went to the archive with the answer.
    @ObservationIgnored var archived: ThreadSummary?
    var isSending = false
    /// What the look before sending found.
    var doubts: Doubts?
    /// Goes up when somebody to write to is missing.
    var shakes = 0
    /// Mailboxes to send from instead of one that cannot.
    var senderChoices: [Account] = []

    // MARK: Its page

    /// What is open over the page.
    enum Extra { case contacts, camera, scanner, files, photos, link }

    var extra: Extra?
    /// The writer is telling the AI what to write.
    var isAsking = false

    /// What becomes of the message when its page closes.
    enum Ending {
        /// It waits at the bottom of the lists.
        case waiting
        case drafts, discarded, sent
    }

    @ObservationIgnored var ending = Ending.waiting
    @ObservationIgnored let dockId = UUID()
    @ObservationIgnored private(set) lazy var drafting = Drafting(model: self)
    @ObservationIgnored private(set) lazy var lookup = RecipientLookup(model: self)

    /// Typing goes on here.
    private(set) var focus: Field?
    /// Where the keyboard was the last time.
    @ObservationIgnored private(set) var lastFocus: Field?
    @ObservationIgnored private var inputs: [Field: WeakView] = [:]
    private struct WeakView { weak var view: UIView? }

    init(app: AppModel) {
        self.app = app
        core = app.core
        editor.keyboard = keyboard
        editor.onChange = { [weak self] in
            self?.touch()
            self?.editor.follow()
        }
        editor.onFocus = { [weak self] in self?.didFocus(.body) }
        editor.onBlur = { [weak self] in self?.didBlur(.body) }
        editor.readOriginal = { [weak self] in self?.original }
        editor.restoreOriginal = { [weak self] in self?.original = $0 }
        editor.onPictures = { [weak self] in self?.attach(pasted: $0) }
        editor.onLinkRequest = { [weak self] in self?.extra = .link }
        keyboard.focusEditor = { [weak self] in self?.editor.focus() }
        keyboard.isInEditor = { [weak self] in self?.editor.isFocused ?? false }
        keyboard.onShow = { [weak self] in self?.follow() }
        keyboard.content = { [weak self] in
            guard let self else { return AnyView(EmptyView()) }
            return AnyView(ComposePanels(model: self).environment(self.app))
        }
    }

    // MARK: People

    subscript(field: Field) -> [Recipient] {
        get { people[field] ?? [] }
        set {
            guard newValue != people[field] ?? [] else { return }
            people[field] = newValue
            touch()
        }
    }

    var everyone: [Recipient] { Field.people.flatMap { self[$0] } }

    func typed(in field: Field) -> String { typed[field] ?? "" }

    func setTyped(_ text: String, in field: Field) {
        guard text != typed(in: field) else { return }
        typed[field] = text
        if field != .ask { touch() }
    }

    /// Adds people who are not there yet.
    func add(_ new: [Recipient], to field: Field) {
        var people = self[field]
        for person in new where !people.contains(where: { $0.id == person.id }) { people.append(person) }
        self[field] = people
    }

    func remove(_ person: Recipient, from field: Field) { self[field].removeAll { $0.id == person.id } }

    /// Puts a better name or address in the place of a person.
    func replace(_ person: Recipient, with other: Recipient) {
        for field in Field.people {
            guard let index = self[field].firstIndex(where: { $0.id == person.id }) else { continue }
            let isThere = self[field].contains { $0.id == other.id && $0.id != person.id }
            if isThere { self[field].remove(at: index) } else { self[field][index] = other }
        }
    }

    /// Makes addresses of everything that is still being typed.
    func commitTyped() {
        for field in Field.people {
            let people = AddressRules.parse(typed(in: field))
            typed[field] = nil
            if !people.isEmpty { add(people, to: field) }
        }
    }

    // MARK: The sender

    var account: Account? { app.account(accountId) }

    var signature: String {
        guard isSigned else { return "" }
        return body.signature ?? account?.signature.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    }

    func setAccount(_ id: String) {
        guard id != accountId else { return }
        // The signature belongs to the mailbox.
        body.signature = nil
        accountId = id
    }

    // MARK: The whole message

    /// The message as it is now. What is half typed in a field goes along, so that it is kept.
    var request: ComposeRequest {
        func addresses(_ field: Field) -> [String] { (self[field] + AddressRules.parse(typed(in: field))).map(\.email) }
        var body = body
        body.text = drafting.replaced ?? editor.text
        body.signature = signature
        body.original = original
        return ComposeRequest(
            accountId: accountId, to: addresses(.to), cc: addresses(.cc), bcc: addresses(.bcc), subject: subject,
            htmlBody: body.html, textBody: body.plainText, inReplyTo: inReplyTo, references: references, threadId: threadId, draftId: id,
            attachments: files.compactMap(\.attachment))
    }

    /// Nothing in it at all.
    var isEmpty: Bool {
        everyone.isEmpty && Field.people.allSatisfy { HTMLText.trimmed(typed(in: $0)).isEmpty } && HTMLText.trimmed(subject).isEmpty
            && editor.isBlank && files.isEmpty
    }

    /// Nobody would miss it: it is empty, or just as it was when it was opened.
    var isUntouched: Bool { isEmpty || (!cameWithText && request == opened) }

    var title: LocalizedStringKey {
        switch kind {
        case .new: "新邮件"
        case .reply: "回复"
        case .forward: "转发"
        case .draft: "草稿"
        }
    }

    // MARK: Changing

    /// After every change: the message is not kept any more, and will be in a moment.
    func touch() {
        guard phase == .ready else { return }
        changes += 1
        if isSaved { isSaved = false }
        saveSoon()
    }

    // MARK: Focus

    func register(_ view: UIView, as field: Field) { inputs[field] = WeakView(view: view) }

    func setFocus(_ field: Field) {
        if field == .body { editor.focus() } else { inputs[field]?.view?.becomeFirstResponder() }
    }

    func didFocus(_ field: Field) {
        if focus != field { focus = field }
        if field != .ask { lastFocus = field }
        if field != .ask, isAsking { withAnimation(Motion.quick) { isAsking = false } }
        if let view = view(of: field) { keyboard.didFocus(view) }
    }

    func didBlur(_ field: Field) {
        if focus == field { focus = nil }
        if let view = view(of: field) { keyboard.didBlur(view) }
    }

    /// Keeps what is being typed in view.
    func follow() {
        guard let focus else { return }
        if focus == .body { editor.follow() } else if let view = view(of: focus) { view.reveal(view.bounds) }
    }

    private func view(of field: Field) -> UIView? { field == .body ? editor.view : inputs[field]?.view }
}

/// Why a message could not be sent, and when.
nonisolated struct ComposeFailure: Codable, Hashable, Sendable {
    var date: Date
    /// What the server said, if anything.
    var detail = ""
}
