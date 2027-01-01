import Foundation
import Testing
@testable import Waft

/// Messages on their way from the page to the drafts and back, in the fictional mailbox. Each test
/// throws away what it wrote.
@MainActor @Suite(.serialized) struct ComposeMessageTests {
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

    private func open(_ composition: Composition) async -> ComposeModel {
        let model = ComposeModel(app: app)
        await model.open(composition)
        #expect(model.phase == .ready)
        return model
    }

    private func drafts(about subject: String) async throws -> [MessageDetail] {
        var found: [MessageDetail] = []
        for thread in try await core.threads(ThreadQuery(folderRole: FolderRole.drafts.rawValue)) {
            found += try await core.thread(thread.id)?.messages.filter { $0.isDraft && $0.subject == subject } ?? []
        }
        return found
    }

    /// A conversation in the inbox whose latest mail has files.
    private func mailWithFiles() async throws -> (thread: String, message: MessageDetail) {
        for thread in try await core.threads(ThreadQuery(folderRole: FolderRole.inbox.rawValue)) where thread.hasAttachments {
            if let message = try await core.thread(thread.id)?.messages.last(where: { !$0.attachments.isEmpty }) { return (thread.id, message) }
        }
        throw CocoaError(.fileNoSuchFile)
    }

    // MARK: Drafts

    @Test func aDraftIsKeptOnceAndComesBackAsItWas() async throws {
        let model = await open(.new(to: ["suli@studio.example"], subject: "草稿 1"))
        #expect(model.isUntouched)
        for word in ["一", "二", "三"] {
            model.editor.insert(RichText(plain: word))
            #expect(await model.save())
        }
        model.editor.view.selectedRange = NSRange(location: 0, length: 1)
        model.editor.toggle(.bold)
        // Not an address yet, and still being typed.
        model.setTyped("chenhe@qichuan", in: .cc)
        model.attach(Data("a,b".utf8), name: "表.csv")
        try await wait("The file is read") { !model.isReadingFiles }
        #expect(await model.save())
        #expect(try await drafts(about: "草稿 1").map(\.id) == [model.id])

        let again = await open(.draft(messageId: model.id))
        #expect(again.request == model.request)
        #expect(again.request.htmlBody.contains("<strong>"))
        #expect(again.request.cc == ["chenhe@qichuan"])
        #expect(again.files.map(\.name) == ["表.csv"])
        #expect(again.isUntouched)

        let gone = try #require(try await again.discard())
        #expect(try await drafts(about: "草稿 1").isEmpty)
        try await core.restore(gone)
        #expect(try await drafts(about: "草稿 1").map(\.id) == [model.id])
        _ = try await core.discardDrafts(threadIds: [], messageId: model.id)
    }

    @Test func aDiscardedMessageStaysAway() async throws {
        let model = await open(.new(subject: "草稿 2", text: "写了一点"))
        #expect(!model.isUntouched)
        #expect(await model.save())
        // A save that is still on its way does not bring it back.
        async let late = model.save()
        _ = try await model.discard()
        _ = await late
        model.subject = "草稿 2"
        model.editor.insert(RichText(plain: "又写了一点"))
        #expect(await model.save())
        #expect(try await drafts(about: "草稿 2").isEmpty)
    }

    /// Every upload carries the whole message with its files.
    @Test func theMailServerWaitsWhileAMessageIsBeingWritten() async throws {
        let model = await open(.new(subject: "草稿 3"))
        for word in ["一", "二"] {
            model.editor.insert(RichText(plain: word))
            try await wait("It is kept in a pause") { model.isSaved }
            #expect(model.isHeldBack)
        }
        // Nothing is new when the page closes, and it goes up all the same.
        #expect(await model.save())
        #expect(!model.isHeldBack)
        #expect(try await drafts(about: "草稿 3").map(\.id) == [model.id])

        model.editor.insert(RichText(plain: "三"))
        #expect(await model.save())
        #expect(!model.isHeldBack)
        _ = try await core.discardDrafts(threadIds: [], messageId: model.id)
    }

    /// Written into a draft, kept by itself, and taken back.
    @Test func whatWasTakenBackDoesNotStayInTheDraft() async throws {
        let first = await open(.new(to: ["suli@studio.example"], subject: "草稿 4", text: "说好的话"))
        #expect(await first.save())
        func kept() async throws -> String? { try await core.editDraft(first.id, confirmUncertain: false)?.textBody }
        let before = try await kept()
        #expect(before?.contains("说好的话") == true)

        let model = ComposeDesk.shared.model(for: .draft(messageId: first.id))
        try await wait("The draft opens") { model.phase == .ready }
        model.editor.insert(RichText(plain: "不该说的话"))
        #expect(await model.save())
        #expect(try await kept()?.contains("不该说的话") == true)
        model.editor.history.undo()
        #expect(model.isUntouched)
        #expect(await model.save())
        #expect(try await kept() == before)

        // Once more, and the page closes before the change can be kept by itself.
        model.editor.insert(RichText(plain: "不该说的话"))
        #expect(await model.save())
        model.editor.history.undo()
        ComposeDesk.shared.didClose(model)
        try await wait("The draft is as it was") { try await kept() == before }
        // Long after the last change it still is.
        try await Task.sleep(for: .seconds(1))
        #expect(try await kept() == before)
        #expect(try await drafts(about: "草稿 4").map(\.id) == [first.id])
        _ = try await core.discardDrafts(threadIds: [], messageId: first.id)
    }

    @Test func anUntouchedMessageLeavesNothing() async throws {
        let before = try await core.threads(ThreadQuery(folderRole: FolderRole.drafts.rawValue)).count
        let model = await open(.new())
        model.isSigned.toggle()
        #expect(await model.save())
        model.subject = "x"
        model.subject = ""
        #expect(model.isEmpty && model.isUntouched)
        #expect(try await core.threads(ThreadQuery(folderRole: FolderRole.drafts.rawValue)).count == before)
    }

    // MARK: Templates

    @Test func aTemplateStandsOnLinesOfItsOwn() async throws {
        let model = await open(.new(subject: "草稿 5"))
        func insert(_ template: String, into html: String, at caret: Int) -> [String] {
            model.editor.load(RichTextReader.read(html))
            model.editor.view.selectedRange = NSRange(location: caret, length: 0)
            model.insert(Prefs.Template(name: "跟进", text: template))
            return model.editor.text.lines.map(\.text)
        }
        let two = "<div>前面后面</div><div>下一行</div>"
        #expect(insert("你好：\n\n请看。", into: two, at: 4) == ["前面后面", "你好：", "", "请看。", "下一行"])
        #expect(insert("你好：\n\n请看。", into: two, at: 0) == ["你好：", "", "请看。", "前面后面", "下一行"])
        #expect(insert("你好：\n\n请看。", into: two, at: 2) == ["前面", "你好：", "", "请看。", "后面", "下一行"])
        // Writing goes on behind it, and it goes away in one step.
        model.editor.insert(RichText(plain: "谢谢。"))
        #expect(model.editor.text.lines[3].text == "请看。谢谢。")
        model.editor.history.undo()
        model.editor.history.undo()
        #expect(model.editor.text.lines.map(\.text) == ["前面后面", "下一行"])
        // A few words stay in the line.
        #expect(insert("你好，", into: two, at: 2) == ["前面你好，后面", "下一行"])
        // An entry of a list that is cut in two stays a list.
        #expect(insert("你好：\n请看。", into: "<ul><li>前面后面</li></ul>", at: 2) == ["前面", "你好：", "请看。", "后面"])
        #expect(model.editor.text.lines.map { $0.style.list != nil } == [true, false, false, true])
        // Into an empty line, and next to a line across the page.
        #expect(insert("你好：\n请看。", into: "<div>前面</div><div><br></div><div>后面</div>", at: 3) == ["前面", "你好：", "请看。", "后面"])
        #expect(insert("你好：\n请看。", into: "<div>前面</div><hr>", at: 4) == ["前面", "", "你好：", "请看。"])
        _ = try await model.discard()
    }

    // MARK: Answers

    @Test func anAnswerBringsTheOriginalAlong() async throws {
        let thread = try #require(await app.sample("评审的材料"))
        let messages = try #require(try await core.thread(thread.id)?.messages)
        let answered = try #require(ReplyFields.latest(of: messages))
        let model = await open(.reply(threadId: thread.id))
        try await wait("The original arrives") { model.originalState != .loading }
        #expect(model.originalState == .settled)
        #expect(model.accountId == answered.accountId)
        #expect(model.subject.lowercased().hasPrefix("re:"))
        #expect(!model.everyone.isEmpty)
        #expect(!model.everyone.contains { $0.id == model.account?.email.lowercased() })
        #expect(model.request.threadId == thread.id)
        #expect(model.request.inReplyTo == answered.rfcMessageId)
        #expect(model.original != nil)
        // The original is not something the writer wrote.
        #expect(model.isUntouched)

        model.editor.insert(RichText(plain: "收到"))
        #expect(!model.isUntouched)
        let request = model.request
        #expect(await model.save())
        let again = await open(.draft(messageId: model.id))
        #expect(again.request == request)
        #expect(again.original == model.original)
        #expect(again.editor.text.plainText == "收到")
        _ = try await again.discard()
    }

    @Test func theOriginalMovesIntoTheTextOnce() async throws {
        let thread = try #require(await app.sample("评审的材料"))
        let model = await open(.reply(threadId: thread.id))
        try await wait("The original arrives") { model.originalState != .loading }
        let original = try #require(model.original)
        model.editor.insert(RichText(plain: "收到"))
        model.moveOriginalIntoText()
        #expect(model.original == nil)
        // What is written, who wrote when, and the mail in one quote.
        let lines = model.editor.text.lines
        #expect(Array(lines.map(\.text).prefix(3)) == ["收到", "", original.title])
        #expect(!original.title.isEmpty && lines.filter { $0.text.contains(original.title) }.count == 1)
        #expect(lines.prefix(3).allSatisfy { !$0.style.isQuote })
        #expect(lines.dropFirst(3).dropLast().allSatisfy { $0.style.boxes.filter { $0.kind == .quote }.count == 1 })
        #expect(lines.last?.isEmpty == true && lines.last?.style.isQuote == false)
        #expect(model.request.htmlBody.components(separatedBy: "<blockquote").count == 2)

        model.editor.history.undo()
        #expect(model.original == original && model.editor.text.plainText == "收到")
        _ = try await model.discard()
    }

    @Test func aForwardedMailBringsItsFiles() async throws {
        let (thread, message) = try await mailWithFiles()
        let model = await open(.forward(threadId: thread, messageId: message.id))
        // Added before the original's files are there.
        model.attach(Data("x".utf8), name: "自己的.txt")
        try await wait("The files arrive") { model.originalState != .loading && !model.isReadingFiles }
        #expect(model.originalState == .settled)
        #expect(model.everyone.isEmpty)
        #expect(model.files.map(\.name) == message.attachments.map(\.filename) + ["自己的.txt"])
        #expect(model.request.attachments.count == model.files.count)
        #expect(model.original != nil)
        _ = try await model.discard()
    }

    // MARK: The AI

    @Test func theWritersTextIsKeptWhileTheAIWritesOverIt() async throws {
        let model = await open(.new(to: ["suli@studio.example"], subject: "草稿 3"))
        model.editor.insert(RichText(plain: "我自己写的"))
        model.drafting.write("写得正式一点")
        try await wait("The AI writes") { !model.editor.isBlank && model.editor.text.plainText != "我自己写的" }
        #expect(model.request.textBody.contains("我自己写的"))
        try await wait("The AI is done") { !model.drafting.isWriting }
        #expect(model.drafting.versions.count == 2)
        #expect(!model.request.textBody.contains("我自己写的"))
        // One step back stands the writer's own text.
        model.editor.history.undo()
        #expect(model.editor.text.plainText == "我自己写的")

        model.drafting.write("再写一次")
        #expect(model.drafting.isWriting)
        // The page closes in the middle.
        model.drafting.leave()
        #expect(model.editor.text.plainText == "我自己写的")
        #expect(!model.drafting.isShown)
        _ = try await model.discard()
    }
}
