import Observation
import SwiftUI

/// What a list of conversations shows. Which mailbox it covers is `AppModel.scope`, except for a
/// label, which belongs to one mailbox.
nonisolated struct MailList: Hashable, Sendable {
    var role: FolderRole
    /// For a label or a folder of the user's own.
    var folderId: String?

    static let inbox = MailList(role: .inbox)

    init(role: FolderRole, folderId: String? = nil) {
        self.role = role
        self.folderId = folderId
    }
}

/// A conversation to read.
nonisolated struct ThreadRef: Hashable, Sendable {
    var id: String
    /// The part of the conversation that is in the spam folder.
    var spam = false
    /// The message to open at, from a search result or a notification.
    var messageId: String?
    /// The conversations of the list it was opened from, for "previous" and "next".
    var order: [String] = []
}

nonisolated enum SettingsPage: Hashable, Sendable {
    case root, general, notifications, swipes, lock, reading, imageSenders, writing, translation
    case ai, aiReply, todos, contacts, backup, shortcuts, about, accountOrder
    case account(id: String)
}

/// A page pushed on top of the mailboxes page.
nonisolated enum Route: Hashable, Sendable {
    case list(MailList)
    case thread(ThreadRef)
    case search(query: String)
    case todos
    case settings(SettingsPage)
    /// Asking the AI about a passage of the letter beside it. Where there is no such place, a sheet.
    case ask(threadId: String, messageId: String?, quote: String)

    /// Other pages are opened from it. With room for two, it stands on the left and they on the right.
    var isList: Bool {
        switch self {
        case .list, .search, .todos, .settings(.root): true
        case .thread, .settings, .ask: false
        }
    }
}

/// What to write.
nonisolated enum Composition: Hashable, Sendable {
    /// A new message, filled in as far as it is known.
    case new(to: [String] = [], subject: String = "", text: String = "", from: String? = nil)
    /// Without a message id, the answer goes to the conversation's latest message. `text` is put
    /// above the quote.
    case reply(threadId: String, messageId: String? = nil, all: Bool = false, spam: Bool = false, text: String = "")
    case forward(threadId: String, messageId: String? = nil, spam: Bool = false)
    /// A reply the AI drafts first, with the wording chosen in the AI reply sheet.
    case aiReply(threadId: String, messageId: String? = nil, all: Bool = false, intent: AiReplyPreset, tone: AiReplyPreset?, instruction: String = "")
    /// A saved draft. `confirmUncertain`: the reader knows an earlier attempt to send it may
    /// have gone through.
    case draft(messageId: String, confirmUncertain: Bool = false)
    /// A message taken back before it went out.
    case restored(ComposeRequest)
}

nonisolated extension Composition {
    /// It belongs to a conversation, which is good to have in view meanwhile.
    var isAnswer: Bool {
        switch self {
        case .reply, .forward, .aiReply: true
        case .new, .draft, .restored: false
        }
    }
}

/// Where adding a mailbox starts.
nonisolated enum AddMailboxStart: Hashable, Sendable {
    case providers
    case provider(ProviderKind)
    /// Restoring the mailboxes of another device from its backup.
    case backup
}

nonisolated enum SheetRoute: Hashable, Sendable {
    case snooze([ThreadSummary])
    case move([ThreadSummary])
    /// The name and the colour of a folder.
    case folder(Folder)
    /// A new folder in a mailbox. `threads`: what the sheet for moving, below this one, wants to
    /// move; it goes into the folder as soon as that is there.
    case newFolder(accountId: String, name: String = "", threads: [ThreadSummary] = [])
    case security(MessageDetail)
    case ask(threadId: String, messageId: String?, quote: String)
    case aiReply(threadId: String, messageId: String?)
    case compose(Composition)
    case addMailbox(AddMailboxStart)
    case fixAccount(id: String)
    case releaseNotes
    /// The translation of a passage of a message. Without a language, into the one chosen in the settings.
    case sentence(String, messageId: String, language: String? = nil)
    /// Another version of the text of a message that is being written, by the AI.
    case polish(Polish, draftId: String)
    /// A page that is looked at for a moment, on top of a sheet that has no pages of its own.
    case page(Route)
}

nonisolated enum CoverRoute: Hashable, Sendable {
    /// Going through the inbox one conversation at a time.
    case flow
    /// A message beside its translation. The conversation is one that is open.
    case bilingual(ThreadRef, messageId: String)
}

/// Where the user is, and the way anywhere else: pages push on `path`, sheets and covers stack
/// on top of each other.
///
/// The way back leads to the step just left, as it was left. So nothing closes for a page that is
/// only looked at in between: `visit` opens it on top, whatever is there.
@Observable final class Router {
    struct Presented: Identifiable, Equatable {
        enum Content: Hashable { case sheet(SheetRoute), cover(CoverRoute) }

        let id = UUID()
        var content: Content
        /// The pages that were opened from it and lie on top of it.
        var path: [Route] = []

        /// The page it shows itself, if that is all it is there for.
        var page: Route? { if case .sheet(.page(let page)) = content { page } else { nil } }

        /// Whether pages can lie on it.
        var holdsPages: Bool { page != nil || content == .cover(.flow) }

        /// Its pages, the lowest first.
        var pages: [Route] {
            get { [page].compactMap(\.self) + path }
            set { path = Array(newValue.dropFirst(page == nil ? 0 : 1)) }
        }
    }

    /// A message put aside at the bottom of the lists while its writer looks something up.
    struct Docked: Identifiable {
        let id: UUID
        var title: String
        var detail: String
        var resume: () -> Void
        var close: () -> Void
    }

    /// The app opens in the inbox, one step in from the mailboxes page.
    var path: [Route] = [.list(.inbox)] {
        didSet {
            guard path != oldValue else { return }
            stopAsking()
            forget()
        }
    }
    /// There are two pages, as on an iPad or an open iPhone Duo: the lists stand on the left, what
    /// was opened from them on the right. Else each page covers the one before.
    var isSideBySide = false
    /// The mailboxes have a column of their own beside the lists.
    var hasSidebar = false
    /// A message is written on the right page, with the mail in view on the left one. Else on a sheet.
    var writesOnPage = false
    /// The AI is asked on the left page, beside the letter. Else on a sheet.
    var asksOnPage = false
    /// While a message is written, its page took the place of what was open. That is on the left now.
    private(set) var readsOnLeft = false
    /// The conversation on the screen. The reader may have gone on from the one it was opened with.
    var reading: String? {
        didSet {
            guard let reading, case .sheet(.ask(let asked, _, _))? = presented.first?.content, asked != reading else { return }
            stopAsking()
        }
    }
    var presented: [Presented] = [] { didSet { forget() } }
    var docked: [Docked] = []

    /// A page, and the sheet or cover it lies on, if it does.
    private struct Place: Hashable {
        var stack: Presented.ID?
        var page: Route
    }

    @ObservationIgnored private var memory: [Place: AnyObject] = [:]
    @ObservationIgnored private var sheetMemory: [SheetRoute: AnyObject] = [:]

    // MARK: Pages

    /// Every page that is open, also those on sheets and covers.
    var pages: [Route] { path + presented.flatMap(\.pages) }

    /// The sheet or cover in front, if it is one that pages can lie on.
    private var front: Int? { presented.last?.holdsPages == true ? presented.count - 1 : nil }

    /// Opens a page, from another one if that is known: what that one had open makes room.
    func push(_ route: Route, from page: Route? = nil) {
        func open(on pages: inout [Route]) {
            if let page, let at = pages.lastIndex(of: page) { pages.replaceSubrange((at + 1)..., with: [route]) } else { pages.append(route) }
        }
        if let front { return open(on: &presented[front].pages) }
        // Beside a message that is being written.
        if writing != nil { readsOnLeft = true }
        open(on: &path)
    }

    /// Opens a page to look something up, from wherever the user is, a sheet included. Everything
    /// stays as it is below it, down to what was typed.
    func visit(_ route: Route) {
        if showsPages || front != nil { push(route) } else { present(.page(route)) }
    }

    /// Opens the settings on top of what is there, or goes back to their first page.
    func openSettings() {
        if let at = path.lastIndex(of: .settings(.root)) { path.removeSubrange((at + 1)...) } else { push(.settings(.root)) }
    }

    /// Closes a page, wherever it stands; if it is open twice, the upper one.
    func close(_ page: Route) {
        if let level = presented.lastIndex(where: { $0.pages.contains(page) }) {
            // The sheet that is only there for this page goes with it.
            if let at = presented[level].path.lastIndex(of: page) { presented[level].path.remove(at: at) } else { presented.removeSubrange(level...) }
        } else if let at = path.lastIndex(of: page) {
            if isSideBySide, page.isList { lists = lists.filter { $0 != page } } else { path.remove(at: at) }
        }
    }

    /// Closes a page everywhere: what it was about is gone.
    func closeAll(_ page: Route) { while pages.contains(page) { close(page) } }

    /// Whether no other page covers one that was opened. `stack`: the sheet or cover it lies on.
    func isInView(_ page: Route, on stack: Presented.ID? = nil) -> Bool {
        if let stack { return presented.first { $0.id == stack }?.pages.last == page }
        return path.last == page || isSideBySide && (opened.last == page || left.last == page)
    }

    /// The list a page was opened from.
    func list(below page: Route) -> Route? {
        let pages = presented.last { $0.pages.contains(page) }?.pages ?? path
        return pages.lastIndex(of: page).flatMap { pages[..<$0].last(where: \.isList) }
    }

    /// What a page knows, for as long as it is open. A window that changes its shape draws its
    /// pages anew, in other places; there they go on with this.
    func memory<Memory: AnyObject>(of page: Route, on stack: Presented.ID?, _ make: () -> Memory) -> Memory {
        let place = Place(stack: stack, page: page)
        if let known = memory[place] as? Memory { return known }
        let new = make()
        if isOpen(place) { memory[place] = new }
        return new
    }

    /// The same for a page that does not know where it lies: the upper one, if it is open twice.
    func memory<Memory: AnyObject>(of page: Route, _ make: () -> Memory) -> Memory {
        memory(of: page, on: presented.last { $0.pages.contains(page) }?.id, make)
    }

    private func isOpen(_ place: Place) -> Bool {
        guard let stack = place.stack else { return path.contains(place.page) }
        return presented.contains { $0.id == stack && $0.pages.contains(place.page) }
    }

    private func forget() {
        memory = memory.filter { isOpen($0.key) }
        sheetMemory = sheetMemory.filter { isPresented($0.key) }
    }

    // MARK: Sheets and covers

    /// No sheet or cover is in front of the pages.
    var showsPages: Bool { presented.count == (writing == nil ? 0 : 1) }

    /// A page has something of its own in front: a photo, a file, the system's sheet for sharing.
    var isBehind: Bool {
        let window = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
        let first = window?.rootViewController?.presentedViewController
        let shown = first.map { Array(sequence(first: $0, next: \.presentedViewController)).count } ?? 0
        return shown > presented.count - (onPage == nil ? 0 : 1)
    }

    /// The sheet or cover right above the pages, or above those on another one.
    func above(_ stack: Presented.ID?) -> Presented? {
        let level = if let stack { presented.firstIndex { $0.id == stack }.map { $0 + 1 } } else { onPage == nil ? 0 : 1 }
        return level.flatMap { $0 < presented.count ? presented[$0] : nil }
    }

    /// What a sheet knows, which can become a page and a sheet again.
    func memory<Memory: AnyObject>(of sheet: SheetRoute, _ make: () -> Memory) -> Memory {
        if let known = sheetMemory[sheet] as? Memory { return known }
        let new = make()
        if isPresented(sheet) { sheetMemory[sheet] = new }
        return new
    }

    func isPresented(_ sheet: SheetRoute) -> Bool { presented.contains { $0.content == .sheet(sheet) } }

    func present(_ sheet: SheetRoute) {
        // Another passage of the letter takes the place of the one before.
        if case .ask = sheet { stopAsking() }
        presented.append(Presented(content: .sheet(sheet)))
    }

    func present(_ cover: CoverRoute) { presented.append(Presented(content: .cover(cover))) }

    func compose(_ composition: Composition) {
        // The one on the right page makes room, and waits at the bottom of the lists.
        if let onPage { presented.removeAll { $0.id == onPage.id } }
        readsOnLeft = composition.isAnswer
        present(.compose(composition))
    }

    /// Closes the topmost sheet or cover.
    func dismiss() { if !presented.isEmpty { presented.removeLast() } }

    /// Closes a sheet together with everything on it.
    func dismiss(_ sheet: SheetRoute) {
        if let level = presented.firstIndex(where: { $0.content == .sheet(sheet) }) { presented.removeSubrange(level...) }
    }

    /// A sheet has left the screen, with everything on it. One that only became a page beside the
    /// mail, as when a display unfolds, is still open.
    func sheetLeft(at level: Int) {
        guard level < presented.count, presented[level].id != onPage?.id else { return }
        presented.removeSubrange(level...)
    }

    func dismissAll() { presented.removeAll() }

    /// Goes to a page from anywhere, such as from a notification.
    func show(_ path: [Route]) {
        dismissAll()
        self.path = path
    }

    // MARK: Side by side

    /// The message that is written on the right page.
    var writing: Presented? {
        guard writesOnPage, let first = presented.first, case .sheet(.compose) = first.content else { return nil }
        return first
    }

    /// What is asked about the letter on the right, on the left page.
    var asking: Presented? {
        guard asksOnPage, let first = presented.first, case .sheet(.ask) = first.content else { return nil }
        return first
    }

    /// The first of the sheets, if it is a page beside the mail instead.
    var onPage: Presented? { writing ?? asking }

    /// The letter it was about is gone, or another one is asked about.
    private func stopAsking() {
        if case .sheet(.ask)? = presented.first?.content { presented.removeAll() }
    }

    /// What the left page shows, or the only one there is.
    var left: [Route] {
        get { showsAllOnLeft ? path : lists + question }
        set {
            guard !showsAllOnLeft else { return path = newValue }
            // Only going back closes it. While the display unfolds, there can still be the path of
            // the one page that was there before.
            if asking != nil, newValue == Array(lists.prefix(newValue.count)) { stopAsking() }
            lists = newValue.filter(\.isList)
        }
    }

    /// The page on top of the lists where the AI is asked.
    private var question: [Route] {
        guard case .sheet(.ask(let threadId, let messageId, let quote))? = asking?.content else { return [] }
        return [.ask(threadId: threadId, messageId: messageId, quote: quote)]
    }

    private var showsAllOnLeft: Bool { !isSideBySide || writing != nil && readsOnLeft }

    /// The lists of the path, one on top of the other.
    var lists: [Route] {
        get { path.filter(\.isList) }
        set {
            let places = path.indices.filter { path[$0].isList }, now = places.map { path[$0] }
            guard newValue != now else { return }
            var pages = newValue
            // Going back, there is again what was there before, on both sides.
            if newValue.count < now.count, now.starts(with: newValue) { pages = Array(path[..<places[newValue.count]]) }
            // Only a letter stays on the right all the while. Beside the settings are their own pages.
            if case .thread? = opened.first, newValue.last != .settings(.root) {
                pages = pages[..<(pages.lastIndex(where: \.isList).map { $0 + 1 } ?? 0)] + opened
            }
            path = pages
        }
    }

    /// What stands beside the lists: what was opened from the topmost, or still from the one before.
    var opened: [Route] {
        get { Array(path[openedRange]) }
        set { path.replaceSubrange(openedRange, with: newValue) }
    }

    private var openedRange: Range<Int> {
        // A letter that was there before the settings waits below them.
        let own = path[(path.lastIndex(of: .settings(.root)).map { $0 + 1 } ?? 0)...]
        guard let end = own.lastIndex(where: { !$0.isList }) else { return path.endIndex..<path.endIndex }
        let start = own[..<end].lastIndex(where: \.isList).map { $0 + 1 } ?? own.startIndex
        return start..<(end + 1)
    }
}
