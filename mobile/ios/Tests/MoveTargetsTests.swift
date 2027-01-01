import Testing
@testable import Waft

/// What 「移动到…」 offers, and the way back of a move.
struct MoveTargetsTests {
    private func folder(_ id: String, _ account: String, _ path: [String], system: Bool = false) -> Folder {
        Folder(
            id: id, accountId: account, name: path.last ?? "", remoteName: path.joined(separator: "/"), pathSegments: path,
            role: "label", unreadCount: 0, totalCount: 0, isPinned: false, sortOrder: 0, isSystem: system, isHidden: false
        )
    }

    private func names(_ threads: [ThreadSummary], _ folders: [Folder]) -> [String] {
        MoveTargets.options(for: threads, folders: folders, accounts: []).map(\.id)
    }

    @Test func aLetterInTheInboxIsNotOfferedTheInbox() {
        #expect(names([.sample()], []) == ["archive"])
        #expect(names([.sample { $0.inInbox = false; $0.isArchived = true }], []) == ["inbox"])
        #expect(names([.sample { $0.inInbox = false; $0.isTrash = true }], []) == ["inbox", "archive"])
    }

    @Test func theFolderItIsInIsLeftOut() {
        let folders = [folder("a", "one", ["产品"]), folder("b", "one", ["财务"])]
        #expect(names([.sample { $0.folderId = "a" }], folders) == ["archive", "folder:b"])
    }

    @Test func mailOfTwoMailboxesOnlyMovesToAFolderBothHave() {
        let folders = [
            folder("a", "one", ["工作", "产品"]), folder("b", "one", ["财务"]),
            folder("c", "two", ["工作", "产品"]), folder("d", "two", ["旅行"]),
        ]
        let threads = [ThreadSummary.sample(), .sample { $0.id = "2"; $0.accountId = "two" }]
        let options = MoveTargets.options(for: threads, folders: folders, accounts: [])
        #expect(options.map(\.name).last == "工作 › 产品")
        #expect(options.last?.destination == .folder(["one": "a", "two": "c"]))
        #expect(options.count == 2)
    }

    @Test func eachChangeIsTakenBackItsOwnWay() {
        let inbox = ThreadSummary.sample()
        #expect(MoveTargets.undo(.archive, of: inbox) == [.unarchive])
        #expect(MoveTargets.undo(.trash, of: inbox) == [.restore])
        #expect(MoveTargets.undo(.spam, of: inbox) == [.notSpam])
        #expect(MoveTargets.undo(.snooze(until: 9), of: inbox) == [.unsnooze])

        let snoozed = ThreadSummary.sample { $0.inInbox = false; $0.snoozeUntil = 5 }
        #expect(MoveTargets.undo(.snooze(until: 9), of: snoozed) == [.snooze(until: 5)])
        #expect(MoveTargets.undo(.unsnooze, of: snoozed) == [.snooze(until: 5)])
        #expect(MoveTargets.undo(.trash, of: snoozed) == [.restore, .snooze(until: 5)])
        #expect(MoveTargets.undo(.archive, of: snoozed) == [.unarchive, .snooze(until: 5)])
        #expect(MoveTargets.undo(.spam, of: snoozed) == [.notSpam, .snooze(until: 5)])

        // The mail code knows the folder, and every label the mail had there.
        let filed = ThreadSummary.sample { $0.inInbox = false; $0.folderId = "a" }
        #expect(MoveTargets.undo(.archive, of: filed) == [.unarchive])
        #expect(MoveTargets.undo(.spam, of: filed) == [.notSpam])
        let archived = ThreadSummary.sample { $0.inInbox = false; $0.isArchived = true }
        #expect(MoveTargets.undo(.archive, of: archived) == [.archive])
        #expect(MoveTargets.undo(.moveToInbox, of: archived) == [.archive])
        #expect(MoveTargets.undo(.moveToInbox, of: filed) == [.move(folderId: "a")])
        #expect(MoveTargets.undo(.trash, of: .sample { $0.isSpam = true }) == [.restore, .spam])
        #expect(MoveTargets.undo(.notSpam, of: .sample { $0.isSpam = true }) == [.spam])
    }

    @Test func aMoveGoesBackToWhereItWas() {
        #expect(MoveTargets.returnTrip(.sample()) == [.unarchive])
        #expect(MoveTargets.returnTrip(.sample { $0.isTrash = true }) == [.trash])
        #expect(MoveTargets.returnTrip(.sample { $0.isSpam = true }) == [.spam])
        #expect(MoveTargets.returnTrip(.sample { $0.inInbox = false; $0.snoozeUntil = 9 }) == [.unarchive, .snooze(until: 9)])
        #expect(MoveTargets.returnTrip(.sample { $0.inInbox = false; $0.isArchived = true; $0.snoozeUntil = 9 }) == [.archive, .snooze(until: 9)])
        #expect(MoveTargets.returnTrip(.sample { $0.inInbox = false; $0.isArchived = true }) == [.archive])
        #expect(MoveTargets.returnTrip(.sample { $0.inInbox = false; $0.folderId = "a" }) == [.move(folderId: "a")])
    }
}

extension ThreadSummary {
    /// A letter in the inbox of the mailbox "one", changed by `edit`.
    static func sample(_ edit: (inout ThreadSummary) -> Void = { _ in }) -> ThreadSummary {
        var thread = ThreadSummary(
            id: "1", accountId: "one", accountColor: "#2563eb", accountEmail: "yuan@example.com", subject: "周五评审的材料", snippet: "",
            participants: [Participant(name: "陈禾", email: "chen@example.com")], lastDate: 0, messageCount: 1, isUnread: true, isStarred: false,
            isAnswered: false, isImportant: false, inInbox: true, isArchived: false, isTrash: false, isSpam: false, isSent: false, isDraft: false,
            hasAttachments: false, trackerCount: 0, labels: [], folderId: "inbox", needsReply: false
        )
        edit(&thread)
        return thread
    }
}
