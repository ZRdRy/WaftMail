import Observation
import SwiftUI

/// The mail of one list: pages of conversations from the mail code, and the lines drawn from them.
///
/// Reads run one after the other, and what is on screen stays until the next answer is complete,
/// so the list never flickers or jumps while mail arrives.
@Observable final class MailListStore {
    enum Filter { case all, unread, attachments }

    enum Phase: Equatable {
        case loading
        case ready
        case failed(String)
    }

    let list: MailList
    @ObservationIgnored let app: AppModel

    private(set) var lines: [ListLine] = []
    private(set) var phase = Phase.loading
    private(set) var hasMore = false
    /// The category on show; `nil` shows them all.
    private(set) var category: String?
    private(set) var filter = Filter.all
    /// Fades new contents in after the filter, the category or the mailbox changed.
    private(set) var reveal: CGFloat = 1
    /// Goes up when the list shows other mail than before and should start at its top.
    private(set) var restarts = 0

    @ObservationIgnored private(set) var threads: [ThreadSummary] = []
    @ObservationIgnored private var models: [String: RowModel] = [:]
    @ObservationIgnored let details: RowDetails
    @ObservationIgnored private var labels = LabelIndex()
    @ObservationIgnored private var drawnOn = Date.distantPast

    /// Conversations the user just sent away: off the screen before the mail code has moved them.
    @ObservationIgnored private var leaving: Set<String> = []
    /// Those the mail code has moved by now: the next answer says where they are.
    @ObservationIgnored private var settled: Set<String> = []
    @ObservationIgnored private var wantsReload = false
    /// How many more rows to read.
    @ObservationIgnored private var wantsMore = 0
    @ObservationIgnored private var working: Task<Void, Never>?
    @ObservationIgnored private var isFresh = true
    @ObservationIgnored private var detailWork: Task<Void, Never>?
    /// The row whose appearance asks for the next page.
    @ObservationIgnored private var moreAt: String?

    private static let page = 60
    /// More than anyone means to pick at once.
    private static let most = 1000
    private static let firstScreen = 14

    init(list: MailList, app: AppModel) {
        self.list = list
        self.app = app
        details = RowDetails(core: app.core, spam: list.role == .spam)
    }

    /// The folder of a label's list.
    var folder: Folder? { app.folder(list.folderId) }

    /// The conversations as they are listed.
    var ids: [String] { shown.map(\.id) }

    private var shown: [ThreadSummary] { leaving.isEmpty ? threads : threads.filter { !leaving.contains($0.id) } }

    func threads(_ ids: Set<String>) -> [ThreadSummary] { shown.filter { ids.contains($0.id) } }

    var isFiltered: Bool { filter != .all || category != nil }

    // MARK: Choosing what to show

    func show(category: String?) {
        guard category != self.category else { return }
        self.category = category
        restart()
    }

    func show(_ filter: Filter) {
        guard filter != self.filter else { return }
        self.filter = filter
        restarts += 1
        restart()
    }

    /// Reads the list from its beginning: another mailbox, category or filter.
    func restart() {
        isFresh = true
        reload()
    }

    // MARK: Loading

    /// Reads the pages on show again.
    func reload() {
        wantsReload = true
        work()
    }

    /// Called as a row comes on screen.
    func appeared(_ id: String) {
        if id == moreAt { loadMore() }
    }

    func loadMore() {
        guard hasMore else { return }
        moreAt = nil
        wantsMore = Self.page
        work()
    }

    /// Reads the rest of the list too.
    func loadAll() async {
        guard hasMore else { return }
        wantsMore = Self.most
        work()
        await working?.value
    }

    /// Mail changed somewhere. What this list hid ahead of time will be as the mail code says.
    func mailChanged(_ changed: Set<String>?) {
        if let changed { settled.formUnion(changed.intersection(leaving)) }
        details.invalidate(changed)
        reload()
    }

    /// Labels were renamed or recoloured, or a new day began: the same mail, drawn again.
    func redraw(folders: [Folder]? = nil) {
        let next = folders.map(LabelIndex.init) ?? labels
        let isSameDay = Calendar.current.isDateInToday(drawnOn)
        guard next != labels || !isSameDay else { return }
        labels = next
        models.removeAll()
        if phase == .ready { draw(animated: false) }
    }

    private func work() {
        guard working == nil else { return }
        working = Task {
            while wantsReload || wantsMore > 0 {
                if wantsReload {
                    wantsReload = false
                    await read()
                } else {
                    let count = wantsMore
                    wantsMore = 0
                    await readMore(count)
                }
            }
            working = nil
        }
    }

    private func query(limit: Int) -> ThreadQuery {
        ThreadQuery(
            accountId: folder?.accountId ?? app.scope,
            folderRole: list.role.rawValue,
            folderId: list.folderId,
            onlyUnread: filter == .unread,
            hasAttachment: filter == .attachments,
            limit: limit,
            triage: list.role == .inbox ? category : nil
        )
    }

    private func read() async {
        let isFresh = isFresh
        let query = query(limit: 0)
        let settled = settled
        do {
            var found = try await readPages(isFresh ? nil : threads)
            if !isFresh, filter == .unread { found.threads = try await keepingJustRead(found.threads) }
            await details.read(neededFirst(found.threads))
            // Something else was asked for meanwhile, or newer mail is about to be read.
            guard query == self.query(limit: 0) else { return }
            if wantsReload, !isFresh, drawnOn.timeIntervalSinceNow > -1 { return }
            let isFirst = phase == .loading
            if isFirst { labels = LabelIndex(app.folders) }
            self.isFresh = false
            leaving.subtract(settled)
            leaving.formIntersection(found.threads.map(\.id))
            self.settled.subtract(settled)
            threads = found.threads
            hasMore = found.hasMore
            phase = .ready
            draw(animated: !isFresh)
            if isFresh, !isFirst { revealNew() }
            readRemainingDetails()
        } catch {
            guard query == self.query(limit: 0) else { return }
            if threads.isEmpty || isFresh { phase = .failed(error.localizedDescription) } else { app.toasts.show(error: error) }
        }
    }

    /// The first page, or as many rows as `loaded` has, which stay even when new mail comes above them.
    private func readPages(_ loaded: [ThreadSummary]?) async throws -> (threads: [ThreadSummary], hasMore: Bool) {
        // The mail code lists by date; what sleeps is listed by when it wakes, so all of it is needed.
        if list.role == .snoozed {
            var all: [ThreadSummary] = []
            var next = query(limit: 200)
            while all.count < 2000 {
                let page = try await app.core.threads(next)
                all += page
                guard page.count == 200, let last = page.last else { break }
                next = next.after(last)
            }
            return (all.sorted { ($0.snoozeUntil ?? 0, $0.id) < ($1.snoozeUntil ?? 0, $1.id) }, false)
        }
        let wanted = max(Self.page, loaded?.count ?? 0)
        // More than is shown tells whether there are others.
        let found = try await app.core.threads(query(limit: wanted + (loaded == nil ? 1 : 30)))
        let last = loaded?.last.flatMap { last in found.lastIndex { $0.id == last.id } } ?? 0
        let count = min(found.count, max(wanted, last + 1))
        return (Array(found.prefix(count)), found.count > count)
    }

    private func readMore(_ count: Int) async {
        guard hasMore, let last = threads.last else { return }
        let query = query(limit: count + 1)
        do {
            let found = try await app.core.threads(query.after(last))
            await details.read(neededFirst(found))
            guard query == self.query(limit: count + 1), last.id == threads.last?.id else { return }
            let known = Set(threads.map(\.id))
            threads += found.prefix(count).filter { !known.contains($0.id) }
            hasMore = found.count > count
            draw(animated: false)
            readRemainingDetails()
        } catch {
            app.toasts.show(error: error)
        }
    }

    /// The rows whose files are read before they are shown, so nothing on the screen shifts later:
    /// as many as it holds, and every draft, which has no name to show without.
    private func neededFirst(_ threads: [ThreadSummary]) -> ArraySlice<ThreadSummary> {
        list.role == .drafts ? threads[...] : threads.prefix(Self.firstScreen)
    }

    /// With only unread mail on show, what is read meanwhile stays until the filter changes.
    private func keepingJustRead(_ found: [ThreadSummary]) async throws -> [ThreadSummary] {
        let present = Set(found.map(\.id))
        let missing = threads.map(\.id).filter { !present.contains($0) && !leaving.contains($0) }
        guard !missing.isEmpty else { return found }
        var query = query(limit: missing.count)
        query.onlyUnread = false
        query.threadIds = missing
        let kept = try await app.core.threads(query)
        return (found + kept).sorted { ($0.lastDate, $0.id) > ($1.lastDate, $1.id) }
    }

    /// The files of the rows further down, while the user looks at the first ones.
    private func readRemainingDetails() {
        detailWork?.cancel()
        let waiting = threads.filter(details.isMissing)
        guard !waiting.isEmpty else { return }
        detailWork = Task {
            for part in stride(from: 0, to: waiting.count, by: 20) {
                await details.read(waiting[part..<min(part + 20, waiting.count)])
                guard !Task.isCancelled else { return }
                draw(animated: false)
            }
        }
    }

    // MARK: Drawing

    private func draw(animated: Bool) {
        let next = drawLines()
        guard next != lines else { return }
        withAnimation(animated ? Motion.standard : nil) { lines = next }
    }

    private func drawLines() -> [ListLine] {
        let now = Date.now
        drawnOn = now
        var next: [ListLine] = []
        var heading: String?
        var fresh: [String: RowModel] = [:]
        for thread in shown {
            let detail = details[thread.id]
            var row: RowModel
            if let old = models[thread.id], old.thread == thread, old.detail == detail {
                row = old
            } else {
                row = RowModel(thread: thread, role: list.role, detail: detail, labels: labels, folderId: list.folderId, now: now)
            }
            row.isLast = false
            fresh[thread.id] = row
            let day = list.role == .snoozed ? nil : DateText.group(thread.date, now: now)
            if let day, day != heading {
                endGroup(&next)
                next.append(ListLine(id: "day:" + day, content: .heading(day)))
                heading = day
            }
            next.append(ListLine(id: thread.id, content: .mail(row)))
        }
        endGroup(&next)
        models = fresh
        moreAt = hasMore ? next.dropLast(min(20, next.count / 2)).last?.id : nil
        return next
    }

    private func endGroup(_ lines: inout [ListLine]) {
        guard let last = lines.indices.last, case .mail(var row) = lines[last].content else { return }
        row.isLast = true
        lines[last].content = .mail(row)
    }

    private func revealNew() {
        guard !lines.isEmpty else { return }
        reveal = 0
        Task {
            try? await Task.sleep(for: .milliseconds(16))
            withAnimation(.timingCurve(0.22, 1, 0.36, 1, duration: 0.26)) { reveal = 1 }
        }
    }

    // MARK: Leaving

    /// Takes rows away at once, for a change that surely moves them out of this list.
    func leave(_ ids: some Sequence<String>) {
        let ids = Set(ids)
        leaving.formUnion(ids)
        draw(animated: true)
        // If the change failed, they are still here.
        Task {
            try? await Task.sleep(for: .seconds(5))
            guard !leaving.isDisjoint(with: ids) else { return }
            leaving.subtract(ids)
            reload()
        }
    }
}
