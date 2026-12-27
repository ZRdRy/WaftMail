import Foundation
import Testing
import UIKit
import UniformTypeIdentifiers
@testable import Waft

/// Which mail a place among the mailboxes takes, in the fictional mailbox.
@MainActor @Suite(.serialized) struct DraggingMailTests {
    let app = AppModel.shared

    init() async throws {
        try #require(try await comesTrue(within: 20) { if case .ready = app.phase { !app.folders.isEmpty } else { false } })
    }

    private func page(_ role: FolderRole) -> ListPage { ListPage(list: MailList(role: role), app: app) }

    /// The boxes that would light up under one letter.
    private func boxes(_ page: ListPage, _ edit: (inout ThreadSummary) -> Void = { _ in }) -> [FolderRole] {
        let roles: [FolderRole] = [.inbox, .starred, .snoozed, .drafts, .sent, .archive, .spam, .trash]
        return roles.filter { !page.movable([.sample(edit)], to: .box($0)).isEmpty }
    }

    @Test func aBoxTakesWhatIsNotThereYet() {
        #expect(boxes(page(.inbox)) == [.starred, .archive, .spam, .trash])
        #expect(boxes(page(.inbox)) { $0.isStarred = true } == [.archive, .spam, .trash])
        #expect(boxes(page(.archive)) { ($0.inInbox, $0.isArchived) = (false, true) } == [.inbox, .starred, .spam, .trash])
        #expect(boxes(page(.spam)) { ($0.inInbox, $0.isSpam) = (false, true) } == [.inbox, .starred, .archive, .trash])
        #expect(boxes(page(.trash)) { ($0.inInbox, $0.isTrash) = (false, true) } == [.inbox, .starred, .archive])
        #expect(boxes(page(.snoozed)) { $0.snoozeUntil = 9 } == [.inbox, .starred, .archive, .spam, .trash])
        // What the user wrote is no spam.
        #expect(!boxes(page(.sent)) { ($0.inInbox, $0.isSent) = (false, true) }.contains(.spam))
    }

    @Test func ofSeveralLettersThoseGoThatCan() {
        let threads = [ThreadSummary.sample(), .sample { ($0.id, $0.isStarred) = ("2", true) }]
        #expect(page(.inbox).movable(threads, to: .box(.starred)).map(\.id) == ["1"])
        #expect(page(.inbox).movable(threads, to: .box(.archive)).map(\.id) == ["1", "2"])
    }

    @Test func aFolderTakesTheMailOfItsMailbox() throws {
        let folder = try #require(app.folders.first { folder in
            !folder.isSystem && !app.folders.contains { $0.accountId != folder.accountId && $0.name == folder.name }
        })
        let other = try #require(app.accounts.first { $0.id != folder.accountId })
        let letter = ThreadSummary.sample { $0.accountId = folder.accountId }
        let stranger = ThreadSummary.sample { ($0.id, $0.accountId) = ("2", other.id) }
        let inbox = page(.inbox)
        #expect(inbox.movable([letter], to: .folder(folder)) == [letter])
        #expect(inbox.movable([stranger], to: .folder(folder)).isEmpty)
        // All or none: half of them would be somewhere else than the others.
        #expect(inbox.movable([letter, stranger], to: .folder(folder)).isEmpty)
        #expect(inbox.movable([.sample { ($0.accountId, $0.folderId) = (folder.accountId, folder.id) }], to: .folder(folder)).isEmpty)
    }

    @Test func aPageOfABoxIsAPlace() {
        #expect(BoxPlace(.list(.inbox)) == .box(.inbox))
        #expect(BoxPlace(.list(MailList(role: .inbox, folderId: "a"))) == nil)
        #expect(BoxPlace(.todos) == nil)
    }

    @Test func pickedRowsGoTogether() async throws {
        let inbox = page(.inbox)
        inbox.store.reload()
        try #require(try await comesTrue(within: 20) { inbox.store.phase == .ready })
        let threads = Array(inbox.store.threads.prefix(3))
        try #require(threads.count == 3)
        #expect(inbox.dragged(with: threads[0]) == [threads[0]])
        inbox.pick(threads[2].id)
        inbox.pick(threads[0].id)
        #expect(inbox.dragged(with: threads[0]).map(\.id) == [threads[0].id, threads[2].id])
        #expect(inbox.dragged(with: threads[2]).map(\.id) == [threads[0].id, threads[2].id])
        // A row that was not picked goes alone.
        #expect(inbox.dragged(with: threads[1]) == [threads[1]])
    }

    @Test func aDropMovesTheMailAndEndsThePicking() async throws {
        let inbox = page(.inbox), drag = MailDrag()
        inbox.store.reload()
        try #require(try await comesTrue(within: 20) { inbox.store.phase == .ready })
        let letter = try #require(inbox.store.threads.first { !$0.isStarred })
        inbox.pick(letter.id)
        #expect(!drag.canLand(on: .box(.starred)))
        drag.begin(inbox.dragged(with: letter), from: inbox)
        #expect(!drag.land(on: .box(.inbox)) && inbox.isPicking && drag.rows == [letter.id])
        #expect(drag.canLand(on: .box(.starred)))
        #expect(drag.land(on: .box(.starred)))
        #expect(!inbox.isPicking && !drag.canLand(on: .box(.archive)))
        #expect(try await comesTrue { drag.rows.isEmpty })
        #expect(try await comesTrue { try await app.core.thread(letter.id)?.summary.isStarred == true })
        try await app.core.change([letter.id], .unstar)
    }
}

/// Files and words on their way between pages and apps.
@MainActor @Suite(.serialized) struct DraggingFileTests {
    private func provider(_ name: String?, _ types: UTType...) -> NSItemProvider {
        let provider = NSItemProvider()
        provider.suggestedName = name
        for type in types {
            provider.registerDataRepresentation(for: type) { done in
                done(Data("x".utf8), nil)
                return nil
            }
        }
        return provider
    }

    @Test func wordsAndLinksAreNoFiles() throws {
        let link = try #require(URL(string: "https://example.com/a"))
        for provider in [NSItemProvider(object: "你好" as NSString), NSItemProvider(object: link as NSURL), provider(nil, .rtf, .html, .utf8PlainText)] {
            #expect(provider.isWords && provider.fileType == nil)
        }
    }

    @Test func aPictureWithItsAddressIsAPicture() throws {
        let picture = provider("lighthouse", .png)
        picture.registerObject(try #require(NSURL(string: "https://example.com/lighthouse.png")), visibility: .all)
        #expect(!picture.isWords && picture.fileType == .png)
    }

    @Test func aTextFileIsAFile() {
        #expect(provider("会议记录", .utf8PlainText).fileType == .utf8PlainText)
        #expect(provider("评审方案", .pdf).fileType == .pdf)
    }

    @Test func photosComeAsWhatEverybodyCanOpen() {
        #expect(provider("IMG_1", .heic, .jpeg).fileType == .jpeg)
        #expect(provider("IMG_1", .heic).fileType == .heic)
        #expect(provider("IMG_1", .png, .jpeg).fileType == .png)
    }

    @Test func aFileKeepsItsNameAndHasItsEnding() {
        #expect(provider("评审方案", .pdf).fileName(as: .pdf) == "评审方案.pdf")
        #expect(provider("评审方案.PDF", .pdf).fileName(as: .pdf) == "评审方案.PDF")
        #expect(provider("v3.1", .pdf).fileName(as: .pdf) == "v3.1.pdf")
        #expect(provider("a/b:c.pdf", .pdf).fileName(as: .pdf) == "a_b_c.pdf")
        #expect(provider(nil, .png).fileName(as: .png) == String(localized: "图片") + ".png")
        #expect(provider(".pdf", .pdf).fileName(as: .pdf) == String(localized: Words.oneAttachment) + ".pdf")
    }

    @Test func wordsBringTheirLook() async {
        let words = NSItemProvider(object: "一 二" as NSString)
        words.registerDataRepresentation(for: .html) { done in
            done(Data("<b>一</b> 二".utf8), nil)
            return nil
        }
        let (plain, html) = await words.words().value
        #expect(plain == "一 二" && html == "<b>一</b> 二")
    }

    /// From the letter into the message beside it, without the touches.
    @Test func anAttachmentGoesIntoAMessage() async throws {
        let app = AppModel.shared
        try #require(try await comesTrue(within: 20) { if case .ready = app.phase { true } else { false } })
        let thread = try #require(await app.sample("周五评审的材料"))
        let attachment = try #require(try await app.core.thread(thread.id)?.messages.last?.attachments.first)
        let file = MailFiles.shared.provider(for: attachment, in: app)
        #expect(file.suggestedName == attachment.filename && file.registeredContentTypes == [.pdf] && !file.isWords)

        let model = ComposeModel(app: app)
        await model.open(.new())
        model.attach(dropped: [file, NSItemProvider(object: "只是文字" as NSString)])
        #expect(model.files.map(\.name) == [attachment.filename])
        #expect(try await comesTrue(within: 20) { !model.isReadingFiles })
        #expect(model.files.count == 1 && (model.files.first?.size ?? 0) > 0)
        _ = try await model.discard()
    }
}

/// Words dragged to another place of the text.
@MainActor struct DraggingWordsTests {
    private let editor = Editor()

    init() { editor.view.frame = CGRect(x: 0, y: 0, width: 360, height: 400) }

    @Test func wordsMoveInOneStep() {
        editor.load(RichTextReader.read("<div>一<b>二</b>三四</div>"))
        editor.move(NSRange(location: 1, length: 1), to: 4)
        #expect(editor.text.html == "<div>一三四<b>二</b></div>")
        #expect(editor.view.selectedRange == NSRange(location: 4, length: 0))
        editor.history.undo()
        #expect(editor.text.html == "<div>一<b>二</b>三四</div>")
        editor.move(NSRange(location: 2, length: 2), to: 0)
        #expect(editor.text.html == "<div>三四一<b>二</b></div>")
        #expect(editor.view.selectedRange == NSRange(location: 2, length: 0))
    }

    @Test func wordsDroppedOnThemselvesStay() {
        editor.load(RichText(plain: "一二三"))
        editor.move(NSRange(location: 0, length: 2), to: 1)
        editor.move(NSRange(location: 0, length: 2), to: 2)
        #expect(editor.text.plainText == "一二三")
    }

    @Test func wordsGoToAnotherLine() {
        editor.load(RichTextReader.read("<div>一二</div><div>三</div>"))
        editor.move(NSRange(location: 0, length: 1), to: 4)
        #expect(editor.text.html == "<div>二</div><div>三一</div>")
    }
}

/// The keys of a keyboard.
@MainActor struct DraggingKeysTests {
    @Test func noKeyDoesTwoThings() {
        let keys = Shortcut.allCases.flatMap { [$0.key, $0.menuKey].compactMap(\.self) }
        #expect(Set(keys).count == keys.count)
    }

    @Test func everythingInTheMenusCanBeReached() {
        for shortcut in Shortcut.allCases where ![.snooze, .move, .aiReply, .translate].contains(shortcut) { #expect(shortcut.menuKey != nil) }
    }
}
