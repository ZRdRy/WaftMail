import Observation
import SwiftUI

/// A list page at work: its mail, the rows picked, and what can be done with mail where it is.
@Observable final class ListPage {
    let store: MailListStore
    @ObservationIgnored let app: AppModel
    @ObservationIgnored let scroll = ListScroll()
    @ObservationIgnored let pull = PullToFetch()
    @ObservationIgnored let place = ScrollPlace()

    var isPicking = false
    var picked: Set<String> = []
    /// The row whose menu opens, after its 更多 button was tapped.
    var menuRow: String?
    /// Of the page, for the card that rises from a row.
    @ObservationIgnored var width: CGFloat = 402
    /// Narrower than any phone, beside a letter.
    var isNarrow = false
    /// The rows a sheet was opened for; picking ends once it has done something to them.
    @ObservationIgnored private var handedOver: Set<String> = []
    @ObservationIgnored private var isOpening = false

    init(list: MailList, app: AppModel) {
        self.app = app
        store = MailListStore(list: list, app: app)
    }

    var role: FolderRole { store.list.role }

    // MARK: Opening

    func open(_ thread: ThreadSummary) {
        if role == .drafts { return continueWriting(thread) }
        // The row says at once that it was tapped.
        if app.router.isSideBySide { app.router.reading = thread.id }
        app.router.push(.thread(ThreadRef(id: thread.id, spam: role == .spam, order: store.ids)), from: .list(store.list))
    }

    func continueWriting(_ thread: ThreadSummary) {
        guard !isOpening else { return }
        isOpening = true
        Task {
            defer { isOpening = false }
            await store.details.read([thread])
            let detail = store.details[thread.id]
            guard let detail, let draft = detail.draftId else { return store.reload() }
            switch detail.delivery {
            case .waiting?:
                app.toasts.show("这封信正在等待投递，还不能修改", icon: "paperplane")
            case .uncertain?:
                app.toasts.ask(Question(
                    title: "可能已经发出去了", text: "上次投递结果未知。请先到“已发送”核对，没有的话再继续编辑，重新发送。",
                    confirm: "继续编辑"
                ) { [router = app.router] in router.compose(.draft(messageId: draft, confirmUncertain: true)) })
            case .failed?, nil:
                app.router.compose(.draft(messageId: draft))
            }
        }
    }

    // MARK: Picking

    /// Starts picking with this row, or adds it.
    func pick(_ id: String) {
        Haptic.tick()
        withAnimation(Motion.standard) {
            isPicking = true
            picked.insert(id)
        }
    }

    func startPicking() { withAnimation(Motion.standard) { isPicking = true } }

    func stopPicking() {
        guard isPicking else { return }
        withAnimation(Motion.standard) {
            isPicking = false
            picked = []
        }
        handedOver = []
    }

    func toggle(_ id: String) {
        if picked.remove(id) == nil { picked.insert(id) }
    }

    var isAllPicked: Bool { !picked.isEmpty && picked.count == store.ids.count }

    /// Everything in the list, also what was not scrolled to yet; or nothing again.
    func pickAll() {
        Haptic.tick()
        guard !isAllPicked else { return picked = [] }
        let shown = Set(store.ids)
        picked = shown
        guard store.hasMore else { return }
        Task {
            await store.loadAll()
            if isPicking, picked == shown { picked = Set(store.ids) }
        }
    }

    /// Runs something on the rows picked, which ends the picking.
    func withPicked(_ work: ([ThreadSummary]) -> Void) {
        let threads = store.threads(picked)
        guard !threads.isEmpty else { return }
        stopPicking()
        work(threads)
    }

    /// Opens a sheet for the rows picked; they stay picked if it is closed without a choice.
    func present(_ sheet: ([ThreadSummary]) -> SheetRoute) {
        let threads = store.threads(picked)
        guard !threads.isEmpty else { return }
        handedOver = picked
        app.router.present(sheet(threads))
    }

    /// Mail changed somewhere since `revision`: here, in the reader, on another device.
    func mailChanged(since revision: Int) {
        let changed = app.changedThreads(since: revision)
        if let changed, !handedOver.isEmpty, !changed.isDisjoint(with: handedOver) { stopPicking() }
        store.mailChanged(changed)
        if isPicking {
            let left = picked.intersection(store.ids)
            if left != picked { picked = left }
        }
    }

    // MARK: Changing mail

    func archive(_ threads: [ThreadSummary]) {
        if role == .inbox || role == .snoozed { store.leave(threads.map(\.id)) }
        app.mail.archive(threads)
    }

    /// Back to the inbox, from wherever they are.
    func putBack(_ threads: [ThreadSummary]) {
        if [.archive, .snoozed, .spam, .trash].contains(role) { store.leave(threads.map(\.id)) }
        let spam = threads.filter { $0.isSpam && !$0.isTrash }
        let others = threads.filter { !$0.isSpam || $0.isTrash }
        if !spam.isEmpty { app.mail.notSpam(spam) }
        if !others.isEmpty { app.mail.moveToInbox(others) }
    }

    func trash(_ threads: [ThreadSummary]) {
        if role != .trash, !app.settings.confirmBeforeTrash { store.leave(threads.map(\.id)) }
        app.mail.trash(threads)
    }

    func spam(_ threads: [ThreadSummary]) {
        if [.inbox, .starred, .snoozed, .archive].contains(role) { store.leave(threads.map(\.id)) }
        app.mail.spam(threads)
    }

    func star(_ threads: [ThreadSummary], _ starred: Bool) {
        if role == .starred, !starred { store.leave(threads.map(\.id)) }
        app.mail.setStarred(threads, starred)
    }

    func discard(_ threads: [ThreadSummary]) {
        store.leave(threads.map(\.id))
        app.mail.discardDrafts(threads)
    }

    /// A login code that was used needs no more attention.
    func codeCopied(_ thread: ThreadSummary) {
        guard thread.isUnread else { return }
        Task {
            try? await Task.sleep(for: .milliseconds(700))
            app.mail.setRead([thread], true, quiet: true)
        }
    }
}

// MARK: - What is possible where

extension ListPage {
    func canArchive(_ thread: ThreadSummary) -> Bool {
        switch role {
        case .archive, .spam, .trash, .drafts: false
        case .sent: thread.inInbox
        default: !thread.isArchived
        }
    }

    func canPutBack(_ thread: ThreadSummary) -> Bool {
        switch role {
        case .drafts: false
        case .sent: thread.isArchived
        default: !thread.isInInbox
        }
    }

    func canSnooze(_ thread: ThreadSummary) -> Bool {
        switch role {
        case .spam, .trash, .drafts: false
        case .sent: thread.inInbox
        default: true
        }
    }

    func canReport(_ thread: ThreadSummary) -> Bool { ![.spam, .trash, .sent, .drafts].contains(role) }

    func canDiscard(_ thread: ThreadSummary) -> Bool { store.details[thread.id]?.canDiscard ?? true }
}

extension ThreadSummary {
    /// In the inbox now, and not put away anywhere.
    var isInInbox: Bool { inInbox && !isTrash && !isSpam && snoozeUntil == nil }
}

// MARK: - Swipes

/// A button behind a row that is swiped.
struct RowSwipe: Identifiable {
    var id: String
    var title: LocalizedStringResource
    var icon: String
    var tint: Color
    /// The row surely goes away, and slides out with the swipe.
    var leaves = false
    var run: () -> Void
}

extension ListPage {
    /// The buttons at one side of a row, the outermost first: the kinds chosen in the settings,
    /// as far as they make sense where the mail is.
    func swipes(_ thread: ThreadSummary, edge: HorizontalEdge) -> [RowSwipe] {
        let prefs = app.prefs
        let kinds = edge == .leading ? [prefs.swipeRightFull, prefs.swipeRightSecond] : [prefs.swipeLeftFull, prefs.swipeLeftSecond]
        var buttons: [RowSwipe] = []
        for kind in kinds {
            if let button = swipe(kind, on: thread), !buttons.contains(where: { $0.id == button.id }) { buttons.append(button) }
        }
        if edge == .trailing {
            buttons.append(RowSwipe(id: "more", title: "更多", icon: "ellipsis", tint: Color(hex: 0x7d8290)) { self.menuRow = thread.id })
        }
        return buttons
    }

    private func swipe(_ kind: SwipeAction, on thread: ThreadSummary) -> RowSwipe? {
        let back = RowSwipe(id: "back", title: "移回", icon: "tray", tint: SwipeAction.archive.tint, leaves: [.archive, .spam, .trash].contains(role)) {
            self.putBack([thread])
        }
        switch kind {
        case .archive:
            if canArchive(thread) {
                return RowSwipe(id: "archive", title: "归档", icon: kind.icon, tint: kind.tint, leaves: role == .inbox || role == .snoozed) {
                    self.archive([thread])
                }
            }
            return canPutBack(thread) ? back : nil
        case .trash:
            if role == .trash { return back }
            if role == .drafts {
                guard canDiscard(thread) else { return nil }
                return RowSwipe(id: "discard", title: "舍弃", icon: kind.icon, tint: kind.tint, leaves: true) { self.discard([thread]) }
            }
            return RowSwipe(id: "trash", title: "删除", icon: kind.icon, tint: kind.tint, leaves: !app.settings.confirmBeforeTrash) {
                self.trash([thread])
            }
        case .read:
            guard role != .drafts else { return nil }
            return RowSwipe(id: "read", title: thread.isUnread ? "已读" : "未读", icon: thread.isUnread ? "envelope.open" : "envelope", tint: kind.tint) {
                self.app.mail.setRead([thread], thread.isUnread, quiet: true)
            }
        case .star:
            return RowSwipe(
                id: "star", title: thread.isStarred ? "取消星标" : "星标", icon: thread.isStarred ? "star.slash" : "star", tint: kind.tint,
                leaves: role == .starred && thread.isStarred
            ) { self.star([thread], !thread.isStarred) }
        case .snooze:
            guard canSnooze(thread) else { return nil }
            return RowSwipe(id: "snooze", title: "稍后", icon: kind.icon, tint: kind.tint) { self.app.router.present(.snooze([thread])) }
        case .move:
            guard role != .drafts else { return nil }
            return RowSwipe(id: "move", title: "移动", icon: kind.icon, tint: kind.tint) { self.app.router.present(.move([thread])) }
        }
    }
}
