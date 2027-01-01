import Foundation
import Testing
@testable import Waft

/// The mailboxes in the order the user gives them, in the fictional mailbox.
@MainActor @Suite(.serialized) struct AccountOrderTests {
    let app = AppModel.shared

    init() async throws {
        try #require(try await comesTrue(within: 20) { if case .ready = app.phase { app.accounts.count > 1 } else { false } })
    }

    private var ids: [String] { app.accounts.map(\.id) }

    /// As the mail code has them: what every other page and the next start of the app get.
    private func kept() async throws -> [String] { try await app.core.accounts().map(\.id) }

    /// Leaves them to the next test as it found them.
    private func putBack(_ before: [String]) async throws {
        app.arrangeAccounts(before)
        #expect(try await comesTrue { try await kept() == before })
    }

    @Test func anotherOrderShowsAtOnceAndIsKept() async throws {
        let before = ids, wanted = Array(before.reversed())
        app.arrangeAccounts(wanted)
        #expect(ids == wanted)
        #expect(try await comesTrue { try await kept() == wanted })
        await app.reload()
        #expect(ids == wanted)
        try await putBack(before)
    }

    @Test func whatWasAskedForBeforeDoesNotBringTheOldOrderBack() async throws {
        let before = ids, wanted = Array(before.reversed())
        // They are on their way when the mailboxes change places.
        let loads = (0..<6).map { _ in Task { await app.reload() } }
        await Task.yield()
        app.arrangeAccounts(wanted)
        app.mailChanged()
        for load in loads {
            await load.value
            #expect(ids == wanted)
        }
        #expect(try await comesTrue { try await kept() == wanted })
        #expect(ids == wanted)
        try await putBack(before)
    }

    @Test func theLastOfSeveralOrdersStays() async throws {
        let before = ids, last = Array(before.dropFirst()) + before.prefix(1)
        app.arrangeAccounts(before.reversed())
        app.arrangeAccounts(before)
        app.arrangeAccounts(last)
        #expect(ids == last)
        #expect(try await comesTrue { try await kept() == last })
        await app.reload()
        #expect(ids == last)
        try await putBack(before)
    }

    @Test func aMailboxLeftOutStaysAtTheEnd() throws {
        let accounts = app.accounts
        try #require(accounts.count > 2)
        #expect(accounts.arranged(by: [accounts[2].id]).map(\.id) == [accounts[2].id, accounts[0].id, accounts[1].id] + accounts.dropFirst(3).map(\.id))
        #expect(accounts.arranged(by: ["gone"]) == accounts)
    }

    @Test(arguments: [
        ("a", "c", "b a c d"), ("d", "a", "d a b c"), ("b", nil, "a c d b"),
        // It was put back where it was taken from, or next to something that left meanwhile.
        ("b", "c", "a b c d"), ("d", nil, "a b c d"), ("a", "x", "b c d a"),
    ])
    func whatIsDraggedGoesInFrontOfWhatItIsPutOn(moved: String, next: String?, order: String) {
        #expect(["a", "b", "c", "d"].moved([moved], before: next).joined(separator: " ") == order)
    }

    /// The order is for looking at. A message must not go out from another address because of it.
    @Test func newMailGoesOutFromTheSameMailboxAsBefore() async throws {
        let (before, chosen, scope) = (ids, app.prefs.defaultFrom, app.scope)
        defer { (app.prefs.defaultFrom, app.scope) = (chosen, scope) }
        (app.prefs.defaultFrom, app.scope) = (nil, nil)
        func sender() async -> String {
            let model = ComposeModel(app: app)
            await model.open(.new())
            return model.accountId
        }
        let first = await sender()
        #expect(first == before.first)
        app.arrangeAccounts(before.reversed())
        #expect(ids.first != first)
        #expect(await sender() == first)
        try await putBack(before)
    }

    @Test func thePageIsFoundByWhatItDoes() {
        func finds(_ words: String...) -> Bool { SearchCommand.matching(words, in: app).contains { $0.id == "settings.accountOrder" } }
        #expect(finds("邮箱顺序") && finds("排序") && finds("reorder"))
        #expect(!finds("签名"))
    }
}
