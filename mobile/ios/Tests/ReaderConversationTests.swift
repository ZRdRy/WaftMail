import PDFKit
import Testing
import UIKit
@testable import Waft

/// Reading the fictional mailbox, without the views. Each test leaves the mail as it was.
@MainActor @Suite(.serialized) struct ReaderConversationTests {
    let app = AppModel.shared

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

    private func open(_ words: String) async throws -> Conversation {
        let thread = try #require(await app.sample(words))
        let conversation = Conversation(ThreadRef(id: thread.id, spam: thread.isSpam))
        await conversation.load(app)
        try #require(conversation.phase == .ready)
        return conversation
    }

    // MARK: Which messages are open

    @Test func theLatestMessageIsUnfolded() async throws {
        let plan = try await open("Q1 发布计划")
        #expect(plan.messages.count == 4)
        #expect(plan.messages.map(\.date) == plan.messages.map(\.date).sorted())
        #expect(plan.unfolded == [plan.messages[3].id])
        #expect(plan.latest?.id == plan.messages[3].id)
        #expect(plan.hiddenMessages.isEmpty)

        plan.toggle(plan.messages[0])
        #expect(plan.unfolded.count == 2)
        // Read again after a change, it stays as the reader left it.
        #expect(await plan.refresh(app))
        #expect(plan.unfolded == [plan.messages[0].id, plan.messages[3].id])
    }

    @Test func itOpensAtTheMessageThatWasFound() async throws {
        let plan = try await open("Q1 发布计划")
        let found = Conversation(ThreadRef(id: plan.id, messageId: plan.messages[1].id))
        await found.load(app)
        #expect(found.unfolded == [plan.messages[1].id])
    }

    /// A conversation of so many messages, named by their numbers.
    private func letters(_ numbers: Range<Int>, like conversation: Conversation) throws -> ThreadDetail {
        let messages = numbers.map { number in
            var letter = MessageDetail.letter("", id: "\(number)")
            letter.date = number
            return letter
        }
        return ThreadDetail(summary: try #require(conversation.summary), messages: messages.shuffled())
    }

    @Test func theMiddleOfALongConversationWaits() async throws {
        let some = try await open("spring issue")
        let short = Conversation(ThreadRef(id: "test"))
        short.take(try letters(0..<7, like: some))
        #expect(short.hiddenMessages.isEmpty && short.unfolded == ["6"])

        let long = Conversation(ThreadRef(id: "test"))
        long.take(try letters(0..<12, like: some))
        #expect(long.hiddenMessages.map(\.id) == ["1", "2", "3", "4", "5", "6", "7", "8"])
        #expect(long.unfolded == ["11"] && long.distantStart == nil)
        // An answer that comes in is unfolded as well.
        long.take(try letters(0..<13, like: some))
        #expect(long.unfolded == ["11", "12"])
        // When all that was unfolded is gone, there is still something to read.
        long.take(try letters(0..<11, like: some))
        #expect(long.unfolded.contains("10"))
    }

    @Test func aMessageFoundInTheMiddleIsInView() async throws {
        let long = Conversation(ThreadRef(id: "test", messageId: "5"))
        long.take(try letters(0..<12, like: try await open("spring issue")))
        #expect(long.unfolded == ["5"] && long.hiddenMessages.isEmpty)
        #expect(long.distantStart == "5")
    }

    @Test func wordsInFoldedMessagesAreFound() async throws {
        let plan = try await open("Q1 发布计划")
        await plan.unfold(with: "no such words", in: app)
        #expect(plan.unfolded == [plan.messages[3].id])
        await plan.unfold(with: "周四全天在外面", in: app)
        #expect(plan.unfolded == [plan.messages[1].id, plan.messages[3].id])
    }

    @Test func wordsAreFoundInTheSubjectFirst() async throws {
        let lars = try await open("spring issue")
        let mail = lars.body(of: try #require(lars.latest))
        await mail.load(app)
        let view = try await mail.drawn()
        let search = MailSearch()
        var isSubjectShown = false
        search.showSubject = { isSubjectShown = true }

        // Once in "Re: Notes on the spring issue", once in "I will send my notes by Thursday".
        await search.look(for: "NOTES", in: lars)
        #expect(search.total == 2 && search.current == 0 && isSubjectShown)
        #expect(search.marked(lars.title).runs.count == 3)
        search.step(1)
        #expect(search.current == 1)
        try await wait("The place in the mail is the current one") {
            await view.run("return CSS.highlights.has('waft-current')") as? Bool == true
        }
        search.step(1)
        #expect(search.current == 0)

        await search.look(for: "no such words", in: lars)
        #expect(search.total == 0)
        search.end()
        #expect(search.marked(lars.title).runs.count == 1)
    }

    @Test func onlyMailOfOnesOwnHasNothingToAnswer() async throws {
        let sent = try #require(try await app.core.threads(ThreadQuery(folderRole: "sent")).first { $0.title == "Notes on the spring issue" })
        let own = Conversation(ThreadRef(id: sent.id))
        await own.load(app)
        #expect(own.isOnlySent)
        // An answer of one's own in between changes nothing.
        let plan = try await open("Q1 发布计划")
        #expect(plan.messages.contains(where: \.isSent) && !plan.isOnlySent)
    }

    @Test func whatIsGoneSaysSo() async throws {
        let conversation = Conversation(ThreadRef(id: "no such conversation"))
        await conversation.load(app)
        #expect(conversation.phase == .gone)
        #expect(await conversation.refresh(app) == false)
    }

    // MARK: What it does by itself

    @Test func mailIsMarkedAsReadOnlyOnce() async throws {
        let lars = try await open("spring issue")
        let thread = try #require(lars.summary)
        try #require(thread.isUnread)
        lars.markRead(app)
        try await wait("It is read") { try await app.core.thread(lars.id)?.summary.isUnread == false }
        // Marked as unread by hand, it stays unread.
        try await app.core.change([lars.id], .unread)
        #expect(await lars.refresh(app))
        lars.markRead(app)
        try await Task.sleep(for: .milliseconds(300))
        #expect(try await app.core.thread(lars.id)?.summary.isUnread == true)
    }

    @Test func theWorstMessageIsWarnedAbout() async throws {
        let phish = try await open("24 小时后停用")
        #expect(phish.risky?.id == phish.messages[0].id)
        #expect(phish.verdict(on: phish.messages[0])?.riskLevel == "danger")
        #expect(try await open("spring issue").risky == nil)
    }

    // MARK: What is to be done

    @Test func itsToDosAreItsOwn() async throws {
        // They come with the mail: the line under the subject is complete when it is first drawn.
        let review = try await open("评审的材料")
        #expect(review.todos.count == 1)
        #expect(review.todos.allSatisfy { $0.threadId == review.id })
        #expect(try await open("spring issue").todos.isEmpty)
    }

    @Test func aTickHoldsUntilTheMailCodeKnowsIt() async throws {
        let review = try await open("评审的材料")
        let before = review.todos, todo = try #require(before.first)
        #expect(!todo.completed)
        func saved() async throws -> Bool? { try await app.core.todos().first { $0.id == todo.id }?.completed }

        review.tick(todo, true, in: app)
        #expect(review.todos.first?.completed == true)
        // What was read before the tick arrived does not take it back.
        review.take(before)
        #expect(review.todos.first?.completed == true)
        try await wait("The tick is saved") { try await saved() == true }
        await review.loadTodos(app)
        #expect(review.todos.first?.completed == true)
        // From then on the mail code has the last word, as when it is taken back on the page of all to-dos.
        review.take(before)
        #expect(review.todos.first?.completed == false)

        review.tick(todo, false, in: app)
        try await wait("The tick is taken back") { try await saved() == false }
    }

    @Test func toDosKeepTheirPlaces() {
        func todo(_ id: String, _ isDone: Bool = false) -> MailTodo { MailTodo(id: id, sourceSubject: "", title: "", completed: isDone) }
        let conversation = Conversation(ThreadRef(id: "test"))
        conversation.take([todo("a"), todo("b"), todo("c", true)])
        conversation.take([todo("b"), todo("a", true), todo("c", true)])
        #expect(conversation.todos == [todo("a", true), todo("b"), todo("c", true)])
        // New ones come last, and one that was removed is gone.
        conversation.take([todo("d"), todo("b"), todo("c", true)])
        #expect(conversation.todos.map(\.id) == ["b", "c", "d"])
    }

    @Test func listsAreLeftInTheirOwnWays() async throws {
        #expect(await MailingList.of(try await open("冷启动"), in: app)?.way == .oneClick)
        #expect(await MailingList.of(try await open("评审的材料"), in: app) == nil)
        var ways: Set<UnsubscribeWay> = []
        for thread in try await app.core.threads(ThreadQuery(folderRole: "inbox")) {
            let conversation = Conversation(ThreadRef(id: thread.id))
            await conversation.load(app)
            if let list = await MailingList.of(conversation, in: app) { ways.insert(list.way) }
        }
        #expect(ways == [.oneClick, .page, .mail])
    }

    // MARK: Bodies

    @Test func aBodyThatCannotBeLoadedSaysWhy() async throws {
        var message = MessageDetail.letter("")
        message.bodyVersion = 7
        let mail = MailBody(message)
        await mail.load(app)
        guard case .failed(let reason) = mail.phase else { return #expect(Bool(false), "It did not fail") }
        #expect(!reason.isEmpty && mail.hasFailed)
    }

    @Test func aLetterIsTranslatedWhereItStands() async throws {
        let lars = try await open("spring issue")
        let latest = try #require(lars.latest)
        let mail = lars.body(of: latest), translation = lars.translation(of: latest)
        await mail.load(app)
        let view = try await mail.drawn()
        let words = "return document.getElementById('mail').innerText"
        let written = await view.run(words) as? String

        await translation.look(app)
        #expect(translation.language == "en")
        translation.translate(app)
        try await wait("It is translated") { if case .translated = translation.state { true } else { false } }
        #expect(translation.subject != nil && translation.subject != latest.subject)
        #expect(lars.title == translation.subject)
        #expect(Languages.of(try #require(await view.run(words) as? String)) == "zh-Hans")

        // Drawn anew, as in the dark, it is still translated.
        var dark = MailPage()
        dark.isDark = true
        let pages = mail.pages
        view.show(dark, of: mail)
        view.layoutIfNeeded()
        try await wait("The page is drawn anew") { mail.pages > pages }
        await translation.putBack()
        #expect(Languages.of(try #require(await view.run(words) as? String)) == "zh-Hans")

        translation.showOriginal()
        try await wait("It is as it was written") { await view.run(words) as? String == written }
        #expect(translation.subject == nil)
    }

    @Test func paperShowsAllOfAMail() async throws {
        let lars = try await open("spring issue")
        let mail = lars.body(of: try #require(lars.latest))
        await mail.load(app)
        let page = try #require(try await PrintedMail.make(of: mail, in: app))
        defer { page.close() }
        let renderer = UIPrintPageRenderer(), paper = CGRect(x: 0, y: 0, width: 595, height: 842)
        renderer.addPrintFormatter(page.formatter, startingAtPageAt: 0)
        renderer.setValue(paper, forKey: "paperRect")
        renderer.setValue(paper, forKey: "printableRect")
        let data = UIGraphicsPDFRenderer(bounds: paper).pdfData { context in
            for number in 0..<renderer.numberOfPages {
                context.beginPage()
                renderer.drawPage(at: number, in: paper)
            }
        }
        let text = try #require(PDFDocument(data: data)?.string)
        #expect(text.contains("Notes on the spring issue"))
        #expect(text.contains("lars@nordlys-press.example"))
        #expect(text.contains("Thanks for the draft"))
        // What is folded away on the screen is there on paper.
        #expect(text.contains("Here is the first draft"))
    }

    @Test func paperHasThePicturesTheReaderSaw() async throws {
        let dispatch = try await open("冷启动")
        let mail = dispatch.body(of: try #require(dispatch.latest))
        await mail.load(app)
        let count = "return [...document.images].filter((image) => image.src.startsWith('waft-picture:') && image.naturalWidth > 1).length"
        let blocked = try #require(try await PrintedMail.make(of: mail, in: app))
        #expect(await blocked.web.run(count) as? Int == 0)
        blocked.close()
        mail.showPictures()
        let shown = try #require(try await PrintedMail.make(of: mail, in: app))
        #expect(await shown.web.run(count) as? Int == 3)
        shown.close()
    }

    // MARK: Files

    @Test func aFileOpensUnderItsOwnName() async throws {
        let review = try await open("评审的材料")
        let attachment = try #require(review.latest?.attachments.first)
        guard case .file(let url) = try await MailFiles.shared.fetch(attachment, confirmed: false, in: app) else {
            return #expect(Bool(false), "Nothing is wrong with this file")
        }
        #expect(url.lastPathComponent == attachment.filename)
        #expect(try Data(contentsOf: url).starts(with: Data("%PDF".utf8)))
        guard case .file(let again) = try await MailFiles.shared.fetch(attachment, confirmed: false, in: app) else { return }
        #expect(again == url)
        #expect(MailFiles.shared.busy.isEmpty)
    }

    @Test(arguments: ["../../etc/passwd", "/etc/passwd", ".hidden", "a\\b:c\u{0}d", "", "   "])
    func aNameCannotLeadElsewhere(_ name: String) {
        let written = MailFiles.fileName(AttachmentInfo(id: "1", messageId: "1", filename: name, mimeType: "text/plain", size: 1, isInline: false))
        #expect(!written.isEmpty && !written.hasPrefix(".") && !written.contains("/") && !written.contains("\0"))
        #expect(URL(filePath: "/files").appending(path: written).deletingLastPathComponent().path() == "/files/")
    }
}
