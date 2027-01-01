import Foundation
import Testing
@testable import Waft

struct SearchMarkTests {
    private func marks(_ string: MarkedString) -> [String] { string.runs.filter(\.isMarked).map(\.text) }

    @Test func everyPlaceOfEveryWordIsMarked() {
        let string = MarkedString("Invoice 发票_INVOICE.pdf", marking: ["invoice", "发票"])
        #expect(marks(string) == ["Invoice", "发票", "INVOICE"])
        #expect(string.text == "Invoice 发票_INVOICE.pdf")
    }

    @Test func overlappingWordsMakeOneMark() {
        #expect(marks(MarkedString("电子发票服务", marking: ["发票", "子发"])) == ["子发票"])
        #expect(marks(MarkedString("没有这个词", marking: ["发票", ""])).isEmpty)
    }

    @Test func aSnippetIsReadAsTheMailCodeWritesIt() {
        let string = MarkedString(snippet: "附件为\n  十一月的\u{1}发票\u{2}，抬头和\u{1}税号\u{2}")
        #expect(string.text == "附件为 十一月的发票，抬头和税号")
        #expect(marks(string) == ["发票", "税号"])
    }

    @Test func aMatchFarIntoTheTextMovesToTheFront() {
        let chinese = MarkedString(snippet: String(repeating: "很长的开头", count: 10) + "\u{1}发票\u{2}在后面")
        #expect(chinese.text.hasPrefix("…"))
        #expect(chinese.text.hasSuffix("发票在后面"))
        #expect(chinese.runs[0].text.count < 14)
        let english = MarkedString(snippet: String(repeating: "something else ", count: 8) + "\u{1}invoice\u{2}")
        #expect(english.runs[0].text == "…something else " || english.runs[0].text == "…else something ", "Cut between words: \(english.text)")
    }
}

/// The pages of this area on the fictional mailbox, without their views.
@MainActor @Suite(.serialized) struct SearchTests {
    let app = AppModel.shared
    var core: CoreClient { app.core }

    init() async throws {
        try await wait("The fictional mailbox opens") { if case .ready = app.phase { true } else { false } }
    }

    private func wait(_ what: Comment, until isDone: () async throws -> Bool) async throws {
        let end = Date.now.addingTimeInterval(20)
        while Date.now < end {
            if try await isDone() { return }
            try await Task.sleep(for: .milliseconds(50))
        }
        Issue.record(what)
    }

    private func inbox() async throws -> [ThreadSummary] { try await core.threads(ThreadQuery(folderRole: "inbox")) }

    // MARK: Search

    @Test func pagesAndActionsAreFoundInAnyLanguage() {
        func ids(_ words: String...) -> [String] { SearchCommand.matching(words, in: app).map(\.id) }
        #expect(ids("设置").first == "settings")
        #expect(ids("dark").first == "settings.general")
        #expect(ids("逐封") == ["flow"])
        #expect(ids("ai").first == "settings.ai")
        #expect(ids("s").isEmpty, "One letter fits half of them")
        #expect(ids("发票").isEmpty)
        #expect(ids("设置", "签名") == ["settings.writing"], "Every word counts")
    }

    @Test func aSearchFindsMailPeopleAndFiles() async throws {
        let model = SearchModel(text: " 发票 ")
        await model.look(in: app)
        let answer = try #require(model.answer)
        #expect(answer.mail.count >= 3)
        #expect(Set(answer.mail.map(\.id)).count == answer.mail.count, "One row for each conversation")
        #expect(answer.mail.map(\.date) == answer.mail.map(\.date).sorted(by: >))
        #expect(answer.mail.allSatisfy { !$0.sender.email.isEmpty })
        #expect(answer.mail.contains { $0.snippet.runs.contains(where: \.isMarked) })
        #expect(answer.files.map(\.filename).contains { $0.hasSuffix(".pdf") })

        model.text = "没有这样的邮件"
        await model.look(in: app)
        #expect(model.answer?.mail.isEmpty == true)
        model.clear()
        await model.look(in: app)
        #expect(model.answer == nil)
    }

    @Test func readingAMessageKeepsItAmongTheUnreadOnesFound() async throws {
        let model = SearchModel(text: "")
        model.filters = [.unread]
        await model.look(in: app)
        let found = try #require(model.answer?.mail)
        let first = try #require(found.first)
        try await core.change([first.threadId], .read)
        await model.look(in: app)
        #expect(model.answer?.mail.map(\.id) == found.map(\.id))
        model.filters = [.unread, .week]
        await model.look(in: app)
        #expect(model.answer?.mail.contains { $0.id == first.id } == false, "Another question looks afresh")
        try await core.change([first.threadId], .unread)
    }

    @Test func mailElsewhereSaysWhereItIs() async throws {
        let thread = try #require(try await inbox().first { $0.subject.contains("评审") })
        let model = SearchModel(text: "评审")
        await model.look(in: app)
        #expect(try #require(model.answer?.mail.first { $0.threadId == thread.id }).place == nil)
        try await core.change([thread.id], .archive)
        await model.look(in: app)
        #expect(try #require(model.answer?.mail.first { $0.threadId == thread.id }).place == String(localized: FolderRole.archive.name))
        try await core.change([thread.id], .unarchive)
    }

    // MARK: One by one

    private func pile(includesRead: Bool = false) async throws -> FlowPile {
        let pile = FlowPile(includesRead: includesRead)
        await pile.update(in: app)
        #expect(pile.failure == nil)
        return pile
    }

    @Test func thePileIsTheInboxWithUnreadMailOnTop() async throws {
        let pile = try await pile(includesRead: true)
        let threads = try await inbox()
        #expect(pile.remaining == threads.count)
        let top = pile.queue.prefix { $0.thread.isUnread }.map(\.id)
        #expect(Array(top.prefix(8)) == Array(threads.filter(\.isUnread).map(\.id).prefix(8)))
        try await wait("The next messages are read ahead") { pile.queue.prefix(4).allSatisfy { $0.message != nil } }
        for _ in threads { if let card = pile.top { pile.finish(.archive, in: app); #expect(card.outcome == .archive) } ; await pile.update(in: app) }
        try await wait("Every card was thrown") { await pile.update(in: app); return pile.isFinished }
        #expect(pile.count(.archive) == threads.count)
        for _ in threads { pile.stepBack(in: app) }
        #expect(pile.queue.first?.id == top.first, "Stepping back goes all the way")
        try await wait("Everything is back as it was") {
            let now = try await inbox()
            return now.map(\.id) == threads.map(\.id) && now.map(\.isUnread) == threads.map(\.isUnread)
        }
    }

    @Test func theNoteAndTheButtonAgree() async throws {
        let pile = try await pile()
        let card = try #require(pile.top)
        app.toasts.finish()

        pile.finish(.snooze, in: app)
        #expect(pile.top !== card)
        try await wait("It is put off") { await pile.update(in: app); return try await !inbox().contains { $0.id == card.id } }
        try await wait("The note offers another time") { app.toasts.current?.undo != nil }
        app.toasts.undoCurrent()
        try await wait("It is on top again") { pile.top === card }
        try await wait("The times to choose from are shown") {
            if case .sheet(.snooze(let threads))? = app.router.presented.last?.content { threads.map(\.id) == [card.id] } else { false }
        }
        app.router.dismissAll()
        await pile.update(in: app)
        #expect(pile.top === card, "It stays there")

        for outcome in [FlowOutcome.archive, .snooze, .trash] {
            pile.finish(outcome, in: app)
            try await wait("\(outcome): it left the inbox") { try await !inbox().contains { $0.id == card.id } }
            await pile.update(in: app)
            pile.stepBack(in: app)
            #expect(pile.top === card)
            try await wait("\(outcome): it is in the inbox again") { try await inbox().contains { $0.id == card.id } }
            await pile.update(in: app)
            #expect(pile.top === card)
            #expect(pile.done.isEmpty)
        }
    }

    @Test func aChangeElsewhereMovesTheCard() async throws {
        let pile = try await pile()
        let card = try #require(pile.queue.dropFirst().first)
        try await core.change([card.id], .trash)
        await pile.update(in: app)
        #expect(card.outcome == .trash)
        #expect(pile.count(.trash) == 1)
        try await core.change([card.id], .restore)
        await pile.update(in: app)
        #expect(pile.top === card)
        #expect(card.outcome == nil)
    }

    // MARK: To-dos

    @Test func aToDoIsAddedTickedRemovedAndBroughtBack() async throws {
        let model = TodosModel()
        await model.refresh(in: app)
        let open = model.openCount
        let id = try await model.add("  给栖川   设计回电话 ", in: app)
        let item = try #require(model.rows(done: false).first { $0.id == id })
        #expect(item.title == "给栖川 设计回电话")
        #expect(model.openCount == open + 1)

        model.toggle(item, in: app)
        #expect(model.isTicked(item))
        #expect(model.rows(done: false).contains { $0.id == id }, "It stays until the tick was seen")
        try await wait("Then it goes") { model.rows(done: true).contains { $0.id == id } }
        app.toasts.undoCurrent()
        #expect(model.rows(done: false).contains { $0.id == id })

        model.rename(item, to: "给栖川设计回邮件", in: app)
        try await wait("The new words are kept") { try await core.todos().first { $0.id == id }?.title == "给栖川设计回邮件" }

        func saved() async throws -> MailTodo? { try await core.todos().first { $0.id == id } }
        model.remove([item], note: "已移除待办", in: app)
        #expect(!model.rows(done: false).contains { $0.id == id })
        try await wait("Until the note is gone it only counts as done") { try await saved()?.completed == true }
        app.toasts.undoCurrent()
        #expect(model.rows(done: false).contains { $0.id == id })
        try await wait("It is open again") { try await saved()?.completed == false }

        model.remove([item], note: "已移除待办", in: app)
        try await wait("It counts as done once more") { try await saved()?.completed == true }
        app.toasts.finish()
        try await wait("It is gone for good") { try await saved() == nil }
    }

    @Test func theMailIsLookedThroughOnce() async throws {
        let model = TodosModel()
        await model.refresh(in: app)
        let known = model.openCount
        model.scan(in: app)
        try await wait("The mail was looked through") { !model.isScanning }
        if model.openCount > known {
            app.toasts.undoCurrent()
            #expect(model.openCount == known, "What was found can be taken back")
            try await wait("It is gone") { try await core.todos().count { !$0.completed } == known }
        }
        model.scan(in: app)
        try await wait("The mail was looked through again") { !model.isScanning }
        #expect(model.openCount == known, "The same mail does not count twice")
    }
}
