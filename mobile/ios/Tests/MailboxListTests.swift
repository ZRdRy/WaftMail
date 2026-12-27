import SwiftUI
import Testing
@testable import Waft

/// The lists on the fictional mailbox, without their views. Each test leaves the mail as it was.
@MainActor @Suite(.serialized) struct MailListTests {
    let app = AppModel.shared
    var core: CoreClient { app.core }

    init() async throws {
        try await wait("The fictional mailbox opens") { if case .ready = app.phase { true } else { false } }
    }

    private func wait(_ what: Comment, until isDone: () async throws -> Bool) async throws {
        let end = Date.now.addingTimeInterval(20)
        while Date.now < end {
            if try await isDone() { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        Issue.record(what)
    }

    private func open(_ list: MailList) async throws -> MailListStore {
        let store = MailListStore(list: list, app: app)
        store.reload()
        try await wait("The list is read") { store.phase == .ready }
        return store
    }

    private func headings(_ store: MailListStore) -> [String] {
        store.lines.compactMap { if case .heading(let day) = $0.content { day } else { nil } }
    }

    @Test func mailStandsUnderItsDay() async throws {
        let store = try await open(.inbox)
        #expect(!store.ids.isEmpty)
        #expect(Set(store.lines.map(\.id)).count == store.lines.count)
        #expect(store.threads.map(\.lastDate) == store.threads.map(\.lastDate).sorted(by: >))
        let days = headings(store)
        #expect(Set(days).count == days.count)
        #expect(days == Array(NSOrderedSet(array: store.threads.map { DateText.group($0.date) })) as? [String])
        #expect(store.lines.first?.id == "day:" + days[0])
    }

    /// Until the first mail of a mailbox is here, an empty list must not say that all is done.
    @Test func theFirstMailOfAMailboxIsStillToCome() throws {
        let known = try #require(app.accounts.first)
        var new = known
        (new.id, new.lastSyncedAt) = ("new", nil)
        #expect(SyncState.last([known]) != nil)
        #expect(SyncState.last([known, new]) == nil)
        // One that cannot get any leaves the word to the others.
        #expect(SyncState.last([known, new], failing: ["new"]) == SyncState.last([known]))
        #expect(SyncState.last([new], failing: ["new"]) == nil)
    }

    /// A page that is told once must not miss what the earlier of two changes was to.
    @Test func changesCloseTogetherAreAllSeen() {
        let seen = app.mailRevision
        app.mailChanged(["a"])
        app.mailChanged(["b"])
        #expect(app.changedThreads(since: seen) == ["a", "b"])
        #expect(app.changedThreads(since: seen + 1) == ["b"])
        #expect(app.changedThreads(since: app.mailRevision) == [])
        app.mailChanged()
        #expect(app.changedThreads(since: seen) == nil)
        // Longer ago than is remembered, it may have been any.
        for _ in 0..<40 { app.mailChanged([]) }
        #expect(app.changedThreads(since: seen + 3) == nil)
    }

    @Test func whatSleepsIsListedByWhenItWakes() async throws {
        let store = try await open(MailList(role: .snoozed))
        let times = store.threads.compactMap(\.snoozeUntil)
        #expect(times.count == store.threads.count)
        #expect(times == times.sorted())
        #expect(headings(store).isEmpty)
    }

    @Test func mailReadMeanwhileStaysAmongTheUnread() async throws {
        let store = try await open(.inbox)
        store.show(.unread)
        try await wait("Only unread mail is on show") { !store.threads.isEmpty && store.threads.allSatisfy(\.isUnread) }
        let first = try #require(store.threads.first)
        let before = store.ids

        try await core.change([first.id], .read)
        store.mailChanged([first.id])
        try await wait("The row is no longer bold") { store.threads.first { $0.id == first.id }?.isUnread == false }
        #expect(store.ids == before)

        store.show(.all)
        try await wait("All mail is back") { store.threads.count > before.count }
        store.show(.unread)
        try await wait("Unread mail once more") { store.threads.count == before.count - 1 }
        #expect(!store.ids.contains(first.id))
        try await core.change([first.id], .unread)
    }

    @Test func aCategoryShowsItsMail() async throws {
        let store = try await open(.inbox)
        let id = try #require(app.triage.categories.first { $0.value > 0 }?.key)
        store.show(category: id)
        try await wait("The category is on show") { !store.threads.isEmpty && store.threads.allSatisfy { $0.triageCategory == id } }
        #expect(store.threads.count == app.triage.categories[id])
        store.show(category: MailCategory.reply.id)
        try await wait("What waits for an answer is on show") { !store.threads.isEmpty && store.threads.allSatisfy(\.needsReply) }
    }

    @Test func aRowLeavesAtOnceAndReturnsWithTheUndo() async throws {
        let store = try await open(.inbox)
        let before = store.ids
        let gone = try #require(before.first)
        store.leave([gone])
        #expect(store.ids == Array(before.dropFirst()))
        try await core.change([gone], .archive)
        store.mailChanged([gone])
        try await wait("The mail code agrees") { !store.threads.map(\.id).contains(gone) }
        try await core.change([gone], .unarchive)
        store.mailChanged([gone])
        try await wait("The undo brings it back") { store.ids == before }
    }

    @Test func aLongListComesPageByPageAndKeepsItsPages() async throws {
        // Drafts are the one kind of mail that can be made here in numbers.
        let account = try #require(app.accounts.first?.id)
        for number in 1...150 {
            _ = try await core.saveDraft(ComposeRequest(
                accountId: account, to: [], cc: [], bcc: [], subject: "草稿 \(number)", htmlBody: "<p>\(number)</p>", textBody: "\(number)", attachments: []
            ))
        }
        let list = MailList(role: .drafts)
        let store = try await open(list)
        #expect(store.threads.count == 60)
        #expect(store.hasMore)
        store.loadMore()
        try await wait("The second page is there") { store.threads.count == 120 }

        let first = try #require(store.threads.first)
        try await core.change([first.id], .star)
        store.mailChanged([first.id])
        try await wait("The change is on show") { store.threads.first?.isStarred == true }
        #expect(store.threads.count == 120, "What was scrolled to is still there")

        store.loadMore()
        try await wait("The last page is there") { !store.hasMore }
        #expect(store.threads.count >= 150)
        #expect(Set(store.ids).count == store.ids.count)
        let all = try await core.threads(ThreadQuery(folderRole: list.role.rawValue, limit: 1000))
        _ = try await core.discardDrafts(threadIds: all.filter { $0.subject.hasPrefix("草稿 ") }.map(\.id))
        store.mailChanged(nil)
        try await wait("They are gone") { store.threads.count < 60 && !store.hasMore }
    }

    /// The conversations whose rows are on screen.
    private func onScreen() -> Set<String> {
        func rows(_ view: UIView) -> [String] {
            ((view as? RowSurfaceView)?.row.map { [$0.thread.id] } ?? []) + view.subviews.flatMap(rows)
        }
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        return Set(windows.flatMap(rows))
    }

    @Test func aListInThePlaceOfAnotherShowsItsOwnMail() async throws {
        let inbox = try await open(.inbox).ids
        app.router.show([.list(.inbox)])
        try await wait("The inbox is on screen") { !onScreen().isEmpty && onScreen().isSubset(of: inbox) }
        let sent = MailList(role: .sent)
        let ids = try await open(sent).ids
        app.router.show([.list(sent)])
        try await wait("What was sent has taken its place") { !onScreen().isEmpty && onScreen().isSubset(of: ids) }
        app.router.show([.list(.inbox)])
        try await wait("The inbox is back") { !onScreen().isEmpty && onScreen().isSubset(of: inbox) }
    }

    @Test func theSheetForMovingKnowsWhereMailIs() async throws {
        let thread = try #require(try await core.threads(ThreadQuery(folderRole: "inbox")).first { !app.labels(of: $0.accountId).isEmpty })
        let choices = await MoveChoices([thread], app: app)
        #expect(choices.places.map(\.id) == ["inbox", "archive", "spam", "trash"])
        #expect(choices.places.map(\.isHere) == [true, false, false, false])
        #expect(choices.folders.map(\.name) == app.labels(of: thread.accountId).map(\.name))
        #expect(!choices.needsSearch)
        #expect(choices.owner == app.account(thread.accountId).map(app.name))
        let label = try #require(app.labels(of: thread.accountId).first)
        #expect(choices.matches(" \(label.name.prefix(1)) ").first?.name == label.name)
    }

    @Test func aFolderMadeForMailTakesItInAndGivesItBack() async throws {
        let thread = try #require(try await core.threads(ThreadQuery(folderRole: "inbox")).first { !app.labels(of: $0.accountId).isEmpty })
        let made = try await app.mail.makeFolder("出差", color: "#16A34A", in: thread.accountId)
        let id = try #require(app.folders.first { $0.accountId == thread.accountId && $0.name == "出差" }?.id)
        #expect(made.destination == .folder([thread.accountId: id]))
        #expect(app.folder(id)?.color == "#16A34A")
        let choices = await MoveChoices([thread], app: app)
        #expect(choices.folders.contains { $0.name == "出差" }, "The sheet for moving offers it from now on")
        await #expect(throws: CoreError.self, "Two of the same name") {
            _ = try await app.mail.makeFolder("出差", color: "#0088FF", in: thread.accountId)
        }

        let list = MailList(role: .label, folderId: id)
        app.mail.move([thread], to: made)
        try await wait("The mail is in it") { try await open(list).ids == [thread.id] }
        try await wait("The way back is offered") { app.toasts.current?.undo != nil }
        app.toasts.current?.undo?()
        try await wait("The mail is back") { try await open(list).ids.isEmpty }
        #expect(try await core.threads(ThreadQuery(folderRole: "inbox")).contains { $0.id == thread.id })
        try await core.deleteFolder(id)
        await app.reload()
        #expect(app.folder(id) == nil)
    }
}
