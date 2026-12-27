import Foundation
import Testing
@testable import Waft

/// The typed client against the mail code itself. The test run opens the app with the fictional
/// mailbox (`-demo`), so a type that no longer matches what Rust answers fails here.
@MainActor @Suite(.serialized) struct CoreClientTests {
    let app = AppModel.shared
    var core: CoreClient { app.core }

    init() async throws {
        let end = Date.now.addingTimeInterval(20)
        while Date.now < end {
            if case .ready = app.phase { return }
            try await Task.sleep(for: .milliseconds(50))
        }
        Issue.record("The fictional mailbox did not open")
    }

    @Test func everythingThatIsReadDecodes() async throws {
        let accounts = try await core.accounts()
        #expect(accounts.count == 3)
        let folders = try await core.folders()
        #expect(!folders.isEmpty)
        #expect(try await core.syncStatuses().count == accounts.count)
        _ = try await core.settings()
        _ = try await core.triageCounts(accountId: nil)
        _ = try await core.todos()
        _ = try await core.aiConfig()
        _ = try await core.translationConfig()
        _ = try await core.decisionConfig()
        _ = try await core.decisionStatus()
        _ = try await core.webDavStatus()
        _ = try await core.iCloudStatus()
        _ = try await core.providerPresets()
        _ = try await core.cacheStats()
        _ = try await core.allowedImageSenders()
        _ = try await core.reviewItems()
        _ = try await core.unreadInboxCount()
        for account in accounts {
            _ = try await core.storageInfo(account.id)
            _ = try await core.removalCounts(account.id)
        }
        #expect(try await !core.contacts(matching: "chen").isEmpty)
    }

    @Test func everyLetterCanBeOpened() async throws {
        for role in [FolderRole.inbox, .starred, .snoozed, .sent, .drafts, .archive, .spam, .trash] {
            for summary in try await core.threads(ThreadQuery(folderRole: role.rawValue)) {
                let thread = try #require(try await core.thread(summary.id, spam: summary.isSpam), "\(role) \(summary.subject)")
                for message in thread.messages {
                    let body = try #require(try await core.body(of: message.id, version: message.bodyVersion ?? 0), "\(summary.subject)")
                    let page = try await core.prepareHTML(body.htmlBody, showRemoteImages: false, blockTrackers: true)
                    #expect(!page.html.contains(" src=\"http"), "\(summary.subject) loads something from the web")
                    _ = try await core.triage(of: message.id)
                    _ = try await core.unsubscribeWay(message)
                    _ = try await core.analyzeSecurity(message.id)
                }
            }
        }
    }

    @Test func aListIsReadPageByPage() async throws {
        var query = ThreadQuery(folderRole: "inbox")
        let all = try await core.threads(query)
        query.limit = 5
        var pages: [ThreadSummary] = []
        while true {
            let page = try await core.threads(query)
            pages += page
            guard page.count == 5, let last = page.last else { break }
            query = query.after(last)
        }
        #expect(pages.map(\.id) == all.map(\.id))
    }

    @Test func movedMailComesBackWithUndo() async throws {
        for change in [ThreadChange.archive, .trash, .spam, .snooze(until: Date.now.addingTimeInterval(86_400).ms)] {
            let before = try await core.threads(ThreadQuery(folderRole: "inbox"))
            let thread = try #require(before.first)
            try await core.change([thread.id], change)
            #expect(try await !core.threads(ThreadQuery(folderRole: "inbox")).contains { $0.id == thread.id }, "\(change)")
            for back in MoveTargets.undo(change, of: thread) { try await core.change([thread.id], back, spamScope: change == .spam) }
            let after = try await core.threads(ThreadQuery(folderRole: "inbox"))
            #expect(after.map(\.id) == before.map(\.id), "\(change)")
        }
    }

    @Test func draftsAreKeptDiscardedAndBroughtBack() async throws {
        let account = try #require(try await core.accounts().first)
        var letter = ComposeRequest(
            accountId: account.id, to: ["chen@example.com"], cc: [], bcc: [], subject: "测试草稿", htmlBody: "<p>第一稿</p>", textBody: "第一稿", attachments: []
        )
        let id = try await core.saveDraft(letter)
        letter.draftId = id
        letter.textBody = "第二稿"
        letter.htmlBody = "<p>第二稿</p>"
        #expect(try await core.saveDraft(letter) == id, "Saving again keeps one draft")
        let saved = try #require(try await core.editDraft(id))
        #expect(saved.textBody.contains("第二稿"))
        #expect(saved.to == ["chen@example.com"])

        func drafts() async throws -> [ThreadSummary] {
            try await core.threads(ThreadQuery(folderRole: "drafts")).filter { $0.subject == "测试草稿" }
        }
        let thread = try #require(try await drafts().first)
        let gone = try await core.discardDrafts(threadIds: [thread.id])
        #expect(try await drafts().isEmpty)
        try await core.restore(gone)
        let back = try await drafts()
        #expect(back.count == 1)
        _ = try await core.discardDrafts(threadIds: back.map(\.id))
    }

    @Test func aMessageCanBeTakenBackBeforeItGoesOut() async throws {
        let account = try #require(try await core.accounts().first)
        let letter = ComposeRequest(
            accountId: account.id, to: ["chen@example.com"], cc: ["zhou@example.com"], bcc: [], subject: "测试撤回", htmlBody: "<p>你好</p>", textBody: "你好", attachments: []
        )
        let queued = try await core.queueSend(letter, delay: 30)
        #expect(try await core.outboxCount() == 1)
        let back = try #require(try await core.undoSend(queued.deliveryId))
        #expect(back.subject == letter.subject)
        #expect(back.cc == letter.cc)
        #expect(try await core.outboxCount() == 0)
    }
}
