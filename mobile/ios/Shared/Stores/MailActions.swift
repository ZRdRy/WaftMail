import SwiftUI

/// What a swipe on a row can do.
nonisolated enum SwipeAction: String, CaseIterable, Identifiable, Sendable {
    case archive, trash, read, snooze, star, move

    var id: Self { self }
}

/// Everything the user can do to conversations. Each can be taken back from the note at the
/// bottom, so nothing asks first (deleting does, for those who turned that on).
final class MailActions {
    private unowned let app: AppModel

    init(app: AppModel) { self.app = app }

    // MARK: Moving

    /// `quiet`: without a note, for a page that has its own way back.
    func archive(_ threads: [ThreadSummary], quiet: Bool = false) {
        relocate(threads, .archive, "已归档", many: "已归档 \(threads.count) 封", icon: "archivebox", quiet: quiet)
    }

    /// From wherever they are. What was put off for later is there at once.
    func moveToInbox(_ threads: [ThreadSummary]) {
        relocate(threads, .moveToInbox, "已移回收件箱", many: "已移回收件箱 \(threads.count) 封", icon: "tray")
    }

    /// `asked`: the user already confirmed.
    func trash(_ threads: [ThreadSummary], asked: Bool = false, quiet: Bool = false) {
        if app.settings.confirmBeforeTrash && !asked {
            app.toasts.ask(Question(
                title: "移到废纸篓？", text: "之后还能在废纸篓里找回。",
                confirm: "移到废纸篓", isDestructive: true
            ) { self.trash(threads, asked: true, quiet: quiet) })
            return
        }
        relocate(threads, .trash, "已移到废纸篓", many: "已移到废纸篓 \(threads.count) 封", icon: "trash", quiet: quiet)
    }

    func spam(_ threads: [ThreadSummary]) {
        relocate(threads, .spam, "已移入垃圾邮件", many: "已移入垃圾邮件 \(threads.count) 封", icon: "exclamationmark.shield")
    }

    /// Only this message, for a warning that is about one letter: the rest of its conversation stays.
    func spam(_ message: MessageDetail) {
        Haptic.tap()
        app.attempt {
            try await self.app.core.setSpam(message.id, true)
            self.app.mailChanged([message.threadId])
            self.app.toasts.show("已移入垃圾邮件", icon: "exclamationmark.shield", seconds: 7) {
                self.app.attempt {
                    let isBack = try await self.app.core.undoSpam(message.id)
                    self.app.mailChanged([message.threadId])
                    if !isBack { self.app.toasts.show("已经来不及撤销，可以到垃圾邮件里移回来", icon: "exclamationmark.shield") }
                }
            }
        }
    }

    /// Back to the folder it was in, which is not always the inbox.
    func notSpam(_ threads: [ThreadSummary]) {
        relocate(threads, .notSpam, "已移出垃圾邮件", many: "已移出垃圾邮件 \(threads.count) 封", icon: "tray")
    }

    /// `onUndo` runs once it was taken back, for a page that offers something else then.
    func snooze(_ threads: [ThreadSummary], until date: Date, undoTitle: LocalizedStringResource = "撤销", onUndo: (() -> Void)? = nil) {
        relocate(threads, .snooze(until: date.ms), "\(DateText.future(date)) 回到收件箱", icon: "clock", undoTitle: undoTitle, onUndo: onUndo)
        app.attempt { try await self.app.core.setValue("snooze.last", String(date.ms)) }
    }

    func move(_ threads: [ThreadSummary], to option: MoveOption) {
        switch option.destination {
        case .inbox: moveToInbox(threads)
        case .archive: archive(threads)
        case .folder(let folders):
            perform(threads, "已归入“\(option.name)”", icon: "tag") { thread in
                folders[thread.accountId].map { [.move(folderId: $0)] } ?? []
            } undo: { MoveTargets.returnTrip($0) }
        }
        remember(option)
    }

    /// Makes a folder; the answer is what moves mail there.
    func makeFolder(_ name: String, color: String, in accountId: String) async throws -> MoveOption {
        let id = try await app.core.createFolder(in: accountId, name: name)
        // The server has it from here on: a colour that isn't kept must not have it made once more.
        try? await app.core.updateFolder(id, color: color)
        await app.reload()
        return MoveOption(id: "folder:" + id, name: name, color: color, destination: .folder([accountId: id]))
    }

    // MARK: Marking

    func setRead(_ threads: [ThreadSummary], _ read: Bool, quiet: Bool = false) {
        let note: LocalizedStringResource = read ? "已标为已读" : "已标为未读"
        perform(threads, quiet ? nil : note, icon: read ? "envelope.open" : "envelope") { _ in
            [read ? .read : .unread]
        } undo: { [$0.isUnread ? .unread : .read] }
    }

    func setStarred(_ threads: [ThreadSummary], _ starred: Bool) {
        let note: LocalizedStringResource = starred ? "已加星标" : "已取消星标"
        perform(threads, note, icon: "star") { _ in
            [starred ? .star : .unstar]
        } undo: { [$0.isStarred ? .star : .unstar] }
    }

    /// Files conversations under a category; later mail like them follows.
    func setCategory(_ threads: [ThreadSummary], _ category: MailCategory) {
        let before = threads.map { ($0.id, $0.triageCategory) }
        let ids = threads.map(\.id)
        Haptic.tap()
        app.attempt {
            _ = try await self.app.core.setTriage(TriageChange(threadIds: ids, category: category.id))
            self.app.mailChanged(Set(ids))
            self.app.toasts.show("以后这类邮件归到“\(category.name)”", icon: "tag") {
                self.app.attempt {
                    for (id, old) in before { _ = try await self.app.core.setTriage(TriageChange(threadIds: [id], category: old ?? "other")) }
                    self.app.mailChanged(Set(ids))
                }
            }
        }
    }

    func setNeedsReply(_ threads: [ThreadSummary], _ needed: Bool) {
        let ids = threads.map(\.id)
        Haptic.tap()
        app.attempt {
            _ = try await self.app.core.setTriage(TriageChange(threadIds: ids, needsReply: needed))
            self.app.mailChanged(Set(ids))
            self.app.toasts.show(needed ? "已标为待回复" : "已移出待回复", icon: "arrowshape.turn.up.left") {
                self.app.attempt {
                    _ = try await self.app.core.setTriage(TriageChange(threadIds: ids, needsReply: !needed))
                    self.app.mailChanged(Set(ids))
                }
            }
        }
    }

    func markAllRead(in list: MailList) {
        Haptic.tap()
        app.attempt {
            let result = try await self.app.core.markFolderRead(accountId: self.app.scope, role: list.role.rawValue, folderId: list.folderId)
            guard !result.messageIds.isEmpty else { return self.app.toasts.show("没有未读邮件", icon: "envelope.open") }
            self.app.mailChanged()
            self.app.toasts.show("已将 \(result.threadCount) 封标为已读", icon: "envelope.open") {
                self.app.attempt {
                    try await self.app.core.restoreUnread(result.messageIds)
                    self.app.mailChanged()
                }
            }
        }
    }

    // MARK: Drafts

    func discardDrafts(_ threads: [ThreadSummary]) {
        Haptic.tap()
        app.attempt {
            let gone = try await self.app.core.discardDrafts(threadIds: threads.map(\.id))
            self.app.mailChanged()
            self.app.toasts.show(threads.count > 1 ? "已舍弃 \(threads.count) 封草稿" : "已舍弃草稿", icon: "trash") {
                self.app.attempt {
                    try await self.app.core.restore(gone)
                    self.app.mailChanged()
                }
            }
        }
    }

    // MARK: Swipes

    /// What a swipe does to a row, given where the row is. Among the drafts, deleting throws a
    /// draft away; elsewhere a conversation with a half-written reply goes to the trash as it is.
    func perform(_ action: SwipeAction, on thread: ThreadSummary, in role: FolderRole? = nil) {
        switch action {
        case .archive: thread.isArchived || thread.isTrash ? moveToInbox([thread]) : archive([thread])
        case .trash: role == .drafts ? discardDrafts([thread]) : thread.isTrash ? moveToInbox([thread]) : trash([thread])
        case .read: setRead([thread], thread.isUnread, quiet: true)
        case .star: setStarred([thread], !thread.isStarred)
        case .snooze: app.router.present(.snooze([thread]))
        case .move: app.router.present(.move([thread]))
        }
    }

    // MARK: Recent folders

    /// Destinations chosen before, latest first (shared with the desktop app's own list).
    func recentTargets() async -> [String] {
        guard let json = try? await app.core.value(Self.recentKey) else { return [] }
        return (try? JSONDecoder().decode([String].self, from: Data(json.utf8))) ?? []
    }

    private static let recentKey = "moveTargets.v1"

    private func remember(_ option: MoveOption) {
        let keys = switch option.destination {
        case .inbox: ["inbox"]
        case .archive: ["archive"]
        case .folder(let folders): folders.values.sorted()
        }
        Task {
            let recent = Array((keys + (await recentTargets()).filter { !keys.contains($0) }).prefix(12))
            guard let json = try? JSONEncoder().encode(recent) else { return }
            try? await app.core.setValue(Self.recentKey, String(decoding: json, as: UTF8.self))
        }
    }

    // MARK: Doing and undoing

    private func relocate(
        _ threads: [ThreadSummary], _ change: ThreadChange, _ text: LocalizedStringResource, many: LocalizedStringResource? = nil, icon: String,
        quiet: Bool = false, undoTitle: LocalizedStringResource = "撤销", onUndo: (() -> Void)? = nil
    ) {
        perform(threads, quiet ? nil : threads.count > 1 ? many ?? text : text, icon: icon, undoTitle: undoTitle, onUndo: onUndo) { _ in
            [change]
        } undo: { MoveTargets.undo(change, of: $0) }
    }

    /// Takes `change` back from a conversation that was like `thread` before it. Without a note,
    /// for a page that has its own way back.
    func takeBack(_ change: ThreadChange, from thread: ThreadSummary) {
        Haptic.tap()
        app.attempt {
            try await self.apply([thread], spam: { self.isSpam($0.isSpam, after: [change]) }) { MoveTargets.undo(change, of: $0) }
        }
    }

    /// Applies `change` to each conversation, and `undo` when the user takes it back.
    private func perform(
        _ threads: [ThreadSummary], _ text: LocalizedStringResource?, icon: String,
        undoTitle: LocalizedStringResource = "撤销", onUndo: (() -> Void)? = nil,
        change: @escaping (ThreadSummary) -> [ThreadChange], undo: @escaping (ThreadSummary) -> [ThreadChange]
    ) {
        guard !threads.isEmpty else { return }
        Haptic.tap()
        app.attempt {
            try await self.apply(threads, spam: \.isSpam, change)
            guard let text else { return }
            self.app.toasts.show(text, icon: icon, undoTitle: undoTitle) {
                self.app.attempt {
                    try await self.apply(threads, spam: { self.isSpam($0.isSpam, after: change($0)) }, undo)
                    onUndo?()
                }
            }
        }
    }

    private func apply(_ threads: [ThreadSummary], spam: (ThreadSummary) -> Bool, _ changes: (ThreadSummary) -> [ThreadChange]) async throws {
        struct Batch: Hashable { var spam: Bool; var changes: [ThreadChange] }
        for (batch, members) in Dictionary(grouping: threads, by: { Batch(spam: spam($0), changes: changes($0)) }) {
            var spam = batch.spam
            for change in batch.changes {
                try await app.core.change(members.map(\.id), change, spamScope: spam)
                spam = isSpam(spam, after: [change])
            }
        }
        app.mailChanged(Set(threads.map(\.id)))
    }

    /// Whether mail is spam once `changes` were made to it: the mail code wants to know which
    /// part of a conversation is meant.
    private func isSpam(_ spam: Bool, after changes: [ThreadChange]) -> Bool {
        changes.reduce(spam) { spam, change in
            switch change {
            case .spam: true
            case .notSpam, .unarchive, .moveToInbox, .trash: false
            default: spam
            }
        }
    }
}
