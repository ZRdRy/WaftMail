import Foundation
import Testing
@testable import Waft

/// The times 「稍后处理」 offers through the week of Monday, 21 December 2026.
@MainActor struct SnoozeChoiceTests {
    private func at(_ day: Int, _ hour: Int, _ minute: Int = 0) -> Date {
        Calendar.current.date(from: DateComponents(year: 2026, month: 12, day: day, hour: hour, minute: minute)) ?? .distantPast
    }

    private func names(_ now: Date) -> [String] { SnoozeChoice.now(now).map { String(localized: $0.name) } }

    private func dates(_ now: Date) -> [Date] { SnoozeChoice.now(now).map(\.date) }

    @Test func aWednesdayMorning() {
        #expect(names(at(23, 9, 40)) == ["1 小时后", "今晚", "明天早上", "本周六", "下周一"])
        #expect(dates(at(23, 9, 40)) == [at(23, 10, 40), at(23, 20), at(24, 9), at(26, 10), at(28, 9)])
    }

    @Test func theNamesFollowTheClock() {
        #expect(names(at(23, 21))[1] == "明晚")
        #expect(dates(at(23, 21))[1] == at(24, 20))
        #expect(names(at(23, 6))[2] == "今天早上")
        #expect(dates(at(23, 6))[2] == at(23, 9))
    }

    @Test func theWeekendIsTheNextOneOnceItHasBegun() {
        #expect(dates(at(26, 7, 30))[3] == at(26, 10))
        #expect(names(at(26, 12))[3] == "下周六")
        #expect(dates(at(26, 12))[3] == at(33, 10))
    }

    @Test func onASundayTomorrowIsMonday() {
        #expect(names(at(27, 15)) == ["1 小时后", "今晚", "明天早上", "下周六"])
    }

    @Test func nothingHasPassedAndNothingComesTwice() {
        for hour in 0..<168 {
            let now = at(21, hour, 17)
            let dates = dates(now)
            #expect(dates.allSatisfy { $0 > now })
            #expect(Set(dates).count == dates.count)
            #expect(dates.count >= 4)
        }
    }
}

/// Finding a folder by a few letters.
@MainActor struct FolderSearchTests {
    @Test func aBetterFitComesFirst() {
        #expect(MoveChoices.score("产品", "产") == 0)
        #expect(MoveChoices.score("工作 › 产品", "产") == 1)
        #expect(MoveChoices.score("新产品", "产") == 2)
        #expect(MoveChoices.score("Project reports", "REP") == 1)
        #expect(MoveChoices.score("Project reports", "ject") == 2)
        #expect(MoveChoices.score("Project reports", "prt") == 3)
        #expect(MoveChoices.score("Été", "ete") == 0)
        #expect(MoveChoices.score("Project reports", "tax") == nil)
    }
}

/// What the header says while a mailbox receives nothing.
@MainActor struct TroubleTests {
    private func status(_ id: String, _ state: String, _ detail: String = "", needsReview: Bool = false) -> SyncStatusPayload {
        SyncStatusPayload(accountId: id, state: state, detail: detail, pendingOpsCount: 0, needsReview: needsReview, needsReauth: false)
    }

    private func trouble(
        _ statuses: SyncStatusPayload..., in mailboxes: [String] = ["a", "b"], isOne: Bool = false, lockedOut: Set<String> = [], last: Trouble? = nil
    ) -> Trouble? {
        let byId = Dictionary(uniqueKeysWithValues: statuses.map { ($0.accountId, $0) })
        return Trouble.now(in: mailboxes, isOne: isOne, lockedOut: lockedOut, statuses: byId, last: last)
    }

    @Test func aMailboxLockedOutSaysSoWhereItIsTheOneOnShow() {
        #expect(trouble(in: ["a"], isOne: true, lockedOut: ["a"]) == .lockedOut(accountId: "a"))
        #expect(trouble(status("a", "error", "登录失败"), lockedOut: ["a"]) == nil)
    }

    @Test func whatNeedsADecisionComesBeforeWhatCanBeTriedAgain() {
        let failing = status("a", "error", "连接超时")
        #expect(trouble(failing, status("b", "error", "结果未知", needsReview: true)) == .undecided(accountId: "b"))
        #expect(trouble(failing, status("b", "idle", "已同步至最新")) == .failing(accountId: "a", reason: "连接超时"))
        #expect(trouble(status("b", "retrying", "有 2 项邮件操作等待提交")) == .failing(accountId: "b", reason: "有 2 项邮件操作等待提交"))
        #expect(trouble(status("a", "idle", "已同步至最新"), status("b", "syncing")) == nil)
    }

    @Test func theWordStaysWhileItIsTriedAgain() {
        let last = Trouble.failing(accountId: "a", reason: "连接超时")
        #expect(trouble(status("a", "syncing"), last: last) == last)
        #expect(trouble(status("a", "writing"), last: last) == last)
        #expect(trouble(status("a", "idle"), last: last) == nil)
        #expect(trouble(status("a", "syncing"), in: ["b"], isOne: true, last: last) == nil)
        #expect(trouble(status("a", "syncing"), last: .offline) == nil)
    }
}

/// What a row says about its conversation.
@MainActor struct MailRowTests {
    private let now = Date(ms: 1_797_991_200_000)

    private func row(
        _ role: FolderRole = .inbox, detail: RowDetail? = nil, folders: [Folder] = [], folderId: String? = nil,
        _ edit: (inout ThreadSummary) -> Void = { _ in }
    ) -> RowModel {
        RowModel(thread: .letter(now.addingTimeInterval(-3600), edit), role: role, detail: detail, labels: LabelIndex(folders), folderId: folderId, now: now)
    }

    private func detail(_ edit: (inout MessageDetail) -> Void) -> RowDetail {
        var message = MessageDetail(
            id: "m", threadId: "1", accountId: "one", rfcMessageId: "", subject: "", snippet: "", from: Participant(name: "", email: "yuan@example.com"),
            to: [], cc: [], bcc: [], date: now.ms, isUnread: false, isStarred: false, isAnswered: false, isSent: false, isDraft: true, isSpam: false,
            htmlBody: "", textBody: "", trackerCount: 0, trackerVendors: [], attachments: []
        )
        edit(&message)
        return RowDetail(ThreadDetail(summary: .letter(now), messages: [message]))
    }

    @Test func theOtherSideStandsAtTheFront() {
        let mine = Participant(name: "林予安", email: "Yuan@Example.com")
        let other = Participant(name: "陈禾", email: "chen@example.com")
        #expect(row { $0.participants = [mine, other] }.who == "陈禾")
        #expect(row { $0.participants = [mine] }.who == "林予安")
        #expect(row { $0.participants = [Participant(name: "", email: "news@example.com")] }.who == "news")
        #expect(row { $0.participants = [] }.who == "未知发件人")
    }

    @Test func sentMailAndDraftsNameTheirRecipients() {
        let two = [Participant(name: "苏黎", email: "su@example.com"), Participant(name: "陈禾", email: "chen@example.com")]
        #expect(row(.sent) { $0.participants = two }.who == "发给 苏黎、陈禾")
        #expect(row(.sent) { $0.participants = [] }.who == "收件人未显示")
        #expect(row(.drafts, detail: detail { $0.to = two }).who == "苏黎、陈禾")
        #expect(row(.drafts, detail: detail { $0.to = [] }).who == "还没有收件人")
    }

    @Test func aDraftSaysWhatBecameOfIt() {
        #expect(row(.drafts, detail: detail { $0.localState = "failed" }).chips == [.failed])
        #expect(row(.drafts, detail: detail { $0.localState = "queued" }).chips == [.sending])
        #expect(row(.drafts, detail: detail { $0.localState = "uncertain" }).chips == [.uncertain])
        #expect(detail { $0.localState = "failed" }.canDiscard)
        #expect(!detail { $0.localState = "queued" }.canDiscard)
        #expect(!detail { $0.localState = "uncertain" }.canDiscard)
    }

    @Test func aCodeIsShownWhileItIsOfUse() {
        #expect(row { $0.otpCode = "482913" }.chips == [.code("482913")])
        #expect(row { $0.otpCode = "482913"; $0.lastDate -= 2 * 86_400_000 }.chips.isEmpty)
        #expect(row(.spam) { $0.otpCode = "482913"; $0.isSpam = true }.chips.isEmpty)
    }

    @Test func filesAreNamedAndPhotosCounted() {
        func file(_ name: String, _ type: String) -> AttachmentInfo {
            AttachmentInfo(id: name, messageId: "m", filename: name, mimeType: type, size: 1, isInline: false)
        }
        let files = detail { $0.attachments = [file("a.pdf", "application/pdf"), file("b.pdf", "application/pdf"), file("c.zip", "application/zip")] }
        #expect(row(detail: files).chips == [.file("a.pdf"), .more(2)])
        let photos = detail { $0.attachments = (1...6).map { file("\($0).jpg", "image/jpeg") } }
        #expect(row(detail: photos).chips == [.photos(6)])
        #expect(row(detail: detail { $0.attachments = [file("1.jpg", "image/jpeg")] }).chips == [.file("1.jpg")])
        #expect(row { $0.hasAttachments = true }.chips == [.files], "Their names are still being read")
    }

    @Test func labelsAreShownExceptTheOneOfTheList() {
        func label(_ id: String, _ name: String, account: String = "one", isSystem: Bool = false) -> Folder {
            Folder(
                id: id, accountId: account, name: name, remoteName: "Label/" + name, role: "label", color: "#16A34A",
                unreadCount: 0, totalCount: 1, isPinned: false, sortOrder: 0, isSystem: isSystem, isHidden: false
            )
        }
        let folders = [label("a", "旅行"), label("b", "产品"), label("c", "旅行", account: "two"), label("d", "重要", isSystem: true)]
        func names(_ row: RowModel) -> [String] { row.chips.map(\.spoken) }
        #expect(names(row(folders: folders) { $0.labels = ["Label/旅行", "Label/重要"]; $0.folderId = "b" }) == ["旅行", "产品"])
        #expect(names(row(.label, folders: folders, folderId: "a") { $0.labels = ["Label/旅行"]; $0.folderId = "a" }).isEmpty)
    }

    @Test func theCardKeepsParagraphsButNoGaps() {
        #expect(PeekWords.tidy("\n  Hello, \r\n\n\n \u{a0}\n  a parcel\n") == "Hello,\n\na parcel")
        #expect(PeekWords.tidy(" \n ").isEmpty)
        #expect(PeekWords.tidy(String(repeating: "a", count: 5000)).count == 700)
    }

    @Test func voiceOverHearsTheWholeRow() {
        let spoken = row { $0.isStarred = true; $0.messageCount = 3; $0.snippet = "附件是更新后的方案。"; $0.securityRisk = "danger" }.spoken
        #expect(spoken.hasPrefix("未读, 陈禾, 3 封, 周五评审的材料, 有风险, 附件是更新后的方案。, 已加星标, "))
    }
}

private extension ThreadSummary {
    static func letter(_ date: Date, _ edit: (inout ThreadSummary) -> Void = { _ in }) -> ThreadSummary {
        var thread = ThreadSummary(
            id: "1", accountId: "one", accountColor: "#2563eb", accountEmail: "yuan@example.com", subject: "周五评审的材料", snippet: "",
            participants: [Participant(name: "陈禾", email: "chen@example.com")], lastDate: date.ms, messageCount: 1, isUnread: true, isStarred: false,
            isAnswered: false, isImportant: false, inInbox: true, isArchived: false, isTrash: false, isSpam: false, isSent: false, isDraft: false,
            hasAttachments: false, trackerCount: 0, labels: [], folderId: "inbox", needsReply: false
        )
        edit(&thread)
        return thread
    }
}
