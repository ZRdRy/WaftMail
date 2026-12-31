import SwiftUI

/// A list of conversations: the inbox, every other box, and the user's own folders.
struct MailListPage: View {
    let list: MailList
    @Environment(AppModel.self) private var app

    // A page can be replaced by another list at the same place; each list has its own mail and position.
    var body: some View { MailListScreen(list: list, app: app).id(list) }
}

private struct MailListScreen: View {
    let app: AppModel
    @State private var page: ListPage

    private var scroll: ListScroll { page.scroll }
    private var pull: PullToFetch { page.pull }

    init(list: MailList, app: AppModel) {
        self.app = app
        _page = State(initialValue: app.router.memory(of: .list(list)) { ListPage(list: list, app: app) })
    }

    var body: some View {
        MailRows(page: page, scroll: scroll, pull: pull)
            .background {
                ZStack(alignment: .top) {
                    Color.paper.ignoresSafeArea()
                    ListSky(scroll: scroll, height: page.role == .inbox ? 276 : 202)
                    PullEnvelope(pull: pull, scroll: scroll)
                }
            }
            .safeAreaBar(edge: .bottom, spacing: 0) {
                ZStack {
                    if page.isPicking {
                        PickBar(page: page).transition(.scale(scale: 0.94).combined(with: .opacity))
                    } else {
                        BottomBar { FilterButton(store: page.store) }.transition(.opacity)
                    }
                }
                .atBottomEdge()
            }
            .navigationBarBackButtonHidden(page.isPicking)
            .toolbarTitleDisplayMode(.inline)
            .toolbar { ListToolbar(page: page, scroll: scroll, pull: pull) }
            .background { ListUpdates(page: page) }
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { page.width = $0; page.isNarrow = $0 < 330 }
            .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.top } action: { scroll.top = $0 }
            .task { start() }
            .onDisappear { page.menuRow = nil }
    }

    private func start() {
        pull.fetch = { [app] in
            if app.isOffline { return .offline }
            do {
                let count = try await app.refresh()
                let outcome: PullToFetch.Outcome = count > 0 ? .received(count) : .nothingNew
                AccessibilityNotification.Announcement(count > 0 ? String(localized: "收到 \(count) 封新邮件") : String(localized: "没有新邮件")).post()
                return outcome
            } catch {
                app.toasts.show(error: error)
                return .failed
            }
        }
        if page.store.phase == .loading { page.store.reload() }
        #if DEBUG
        MailboxScenes.prepare(page, pull: pull)
        #endif
    }
}

/// Tells the page what changed elsewhere. A view of its own, so that a change of a folder's
/// count does not work out the whole page again.
private struct ListUpdates: View {
    let page: ListPage
    @Environment(AppModel.self) private var app
    @Environment(\.presentedId) private var stack
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        Color.clear
            .onChange(of: app.mailRevision) { seen, _ in page.mailChanged(since: seen) }
            .onChange(of: app.scope) {
                page.stopPicking()
                if page.store.list.folderId == nil { page.store.restart() }
            }
            .onChange(of: app.folders) {
                // A folder that is gone has no list.
                let route = Route.list(page.store.list)
                if let id = page.store.list.folderId, app.folder(id) == nil, app.router.isInView(route, on: stack) { app.router.close(route) }
                page.store.redraw(folders: app.folders)
            }
            .onChange(of: scenePhase) { if scenePhase == .active { page.store.redraw() } }
            .task {
                for await _ in NotificationCenter.default.notifications(named: .NSCalendarDayChanged) { page.store.redraw() }
            }
    }
}

/// The sky behind the title, which moves with the page.
struct ListSky: View {
    let scroll: ListScroll
    var height: CGFloat
    @Environment(\.barEdge) private var barEdge
    @ScaledMetric private var unit: CGFloat = 1
    /// How much lower than its own place it hangs.
    private static let drop: CGFloat = 24

    // Without a bar at the top the mail begins that much further up.
    var body: some View { Sky(height: min(barEdge == nil ? height : height - 90, clear), scrolled: scroll.offset - Self.drop) }

    /// The rows are paper and would cut it off: it has faded out where the first one begins, below its day.
    private var clear: CGFloat {
        guard scroll.titleHeight > 0 else { return .infinity }
        return max(120, scroll.top + scroll.titleHeight + DayHeading.height(unit) - Self.drop)
    }
}

// MARK: - The list

private struct MailRows: View {
    @Bindable var page: ListPage
    let scroll: ListScroll
    let pull: PullToFetch

    var body: some View {
        ScrollViewReader { proxy in
            List(selection: $page.picked) {
                ListHeader(page: page, pull: pull)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { scroll.titleHeight = $0 }
                    .id("top")
                    .plainRow()
                Lines(page: page)
                ListEnd(store: page.store)
                    .plainRow()
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .environment(\.defaultMinListRowHeight, 0)
            .environment(\.editMode, .constant(page.isPicking ? .active : .inactive))
            .contentMargins(.bottom, 24, for: .scrollContent)
            .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y + $0.contentInsets.top } action: { _, offset in
                scroll.moved(to: offset - pull.held)
            }
            .remembers(page.place)
            .onChange(of: page.store.restarts) { proxy.scrollTo("top", anchor: .top) }
        }
    }
}

private struct Lines: View {
    let page: ListPage
    @Environment(AppModel.self) private var app

    var body: some View {
        let isCompact = app.settings.listDensity == "list"
        let previewLines = app.prefs.previewLines
        let isPicking = page.isPicking
        ForEach(page.store.lines) { line in
            switch line.content {
            case .heading(let day):
                DayHeading(title: day).plainRow()
            case .mail(let row):
                MailRow(row: row, page: page, isCompact: isCompact, previewLines: previewLines, isPicking: isPicking)
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(RowBackground(id: line.id, page: page))
                    .listRowSeparator(.hidden, edges: .top)
                    .listRowSeparator(row.isLast ? .hidden : .visible, edges: .bottom)
                    .listRowSeparatorTint(.hairline)
                    .alignmentGuide(.listRowSeparatorLeading) { _ in MailRow.inset(isCompact: isCompact) }
                    .alignmentGuide(.listRowSeparatorTrailing) { $0.width }
                    .swipeActions(edge: .leading) { SwipeButtons(buttons: page.swipes(row.thread, edge: .leading)) }
                    .swipeActions(edge: .trailing) { SwipeButtons(buttons: page.swipes(row.thread, edge: .trailing)) }
                    .onAppear { page.store.appeared(line.id) }
            }
        }
    }
}

private struct SwipeButtons: View {
    var buttons: [RowSwipe]

    var body: some View {
        ForEach(buttons) { button in
            Button(role: button.leaves ? .destructive : nil, action: button.run) {
                Label { Text(button.title) } icon: { Image(systemName: button.icon) }
            }
            .tint(button.tint)
        }
    }
}

/// Paper, with a tint while the row is picked, or its mail is open beside the list.
private struct RowBackground: View {
    let id: String
    let page: ListPage

    var body: some View {
        let router = page.app.router
        let isTinted = page.picked.contains(id) || router.isSideBySide && router.reading == id && !page.isPicking
        // Not under the column of the mailboxes, which leaves the very edge of the display in view.
        Color.paper.overlay(Color.brand.opacity(isTinted ? 0.09 : 0), ignoresSafeAreaEdges: [])
    }
}

/// What stands below the last row: more to come, nothing at all, or what went wrong.
private struct ListEnd: View {
    let store: MailListStore
    @State private var isSlow = false

    var body: some View {
        switch store.phase {
        case .loading:
            // Reading takes a moment at most; only a longer one is worth a spinner.
            ProgressView()
                .opacity(isSlow ? 1 : 0)
                .frame(maxWidth: .infinity, minHeight: 160)
                .task {
                    try? await Task.sleep(for: .milliseconds(500))
                    isSlow = true
                }
        case .failed(let reason):
            VStack(spacing: 0) {
                BlankState(Text("邮件没有读出来"), detail: Text(verbatim: reason)).padding(.bottom, -36)
                Button("重试") { store.restart() }.buttonStyle(.wide(.soft)).fixedSize()
            }
            .frame(maxWidth: .infinity)
        case .ready where store.lines.isEmpty:
            if store.isFiltered {
                BlankState(Text("这里没有邮件"), detail: store.filter == .unread ? Text("都读过了") : Text("换个分类看看"))
            } else {
                EmptyList(store: store)
            }
        case .ready where store.hasMore:
            ProgressView().frame(maxWidth: .infinity, minHeight: 64).task(id: store.lines.count) { store.loadMore() }
        case .ready:
            Color.clear.frame(height: 0)
        }
    }
}

/// Nothing is listed: all is done, or the first mail of a mailbox is on its way.
private struct EmptyList: View {
    let store: MailListStore
    @State private var isComing = false

    var body: some View {
        let state = SyncState(app: store.app)
        let role = store.list.role
        Group {
            if state.isFirst || isComing {
                BlankState(state.isFirst ? state.text : Text("正在收信…"))
            } else {
                BlankState(Text(role.empty.title), detail: role.empty.detail.map { Text($0) })
            }
        }
        .task(id: state.isFirst) {
            // The mail is here a moment before the list has read it.
            if !state.isFirst { try? await Task.sleep(for: .seconds(1)) }
            isComing = state.isFirst
        }
    }
}

private extension View {
    /// A row that is part of the page rather than of the mail: nothing behind it, nothing to pick.
    func plainRow() -> some View {
        listRowInsets(EdgeInsets())
            .listRowBackground(Color.clear)
            .listRowSeparator(.hidden)
            .selectionDisabled()
    }
}

// MARK: - The bar at the top

private struct ListToolbar: ToolbarContent {
    let page: ListPage
    let scroll: ListScroll
    let pull: PullToFetch
    @Environment(AppModel.self) private var app
    @Environment(\.barEdge) private var barEdge

    var body: some ToolbarContent {
        if page.isPicking {
            ToolbarItem(placement: .topBarLeading) { PickAllButton(page: page) }
            ToolbarItem(placement: .principal) { PickedCount(page: page) }
            ToolbarItem(placement: .topBarTrailing) {
                Button("完成", systemImage: "checkmark", role: .confirm) { page.stopPicking() }.tint(.brand)
            }
        } else if let barEdge {
            if page.role == .inbox { ToolbarItem(placement: .topBarTrailing) { flowButton } }
            MoreMenu(edge: barEdge) { ListMenu(page: page, pull: pull) }
            SideTools { FilterButton(store: page.store) }
        } else {
            ToolbarItem(placement: .principal) { ScrolledTitle(page: page, scroll: scroll) }
            ToolbarItemGroup(placement: .topBarTrailing) {
                // Rows are picked by a tap on the sender's picture, so that needs no button here.
                if page.role == .inbox { flowButton }
                Menu { ListMenu(page: page, pull: pull) } label: { Label("更多", systemImage: "ellipsis") }.tint(.ink)
            }
        }
    }

    private var flowButton: some View {
        Button("逐封处理", systemImage: "square.stack") { app.router.present(.flow) }.tint(.ink)
    }
}

private struct PickAllButton: View {
    let page: ListPage

    var body: some View {
        Button(page.isAllPicked ? "取消全选" : "全选") { page.pickAll() }.tint(.ink)
    }
}

private struct PickedCount: View {
    let page: ListPage

    var body: some View {
        let count = page.picked.count
        BarTitle(count > 0 ? Text("已选择 \(count) 封") : Text("选择邮件"))
    }
}

/// The title once the large one has scrolled away, with what else it said.
private struct ScrolledTitle: View {
    let page: ListPage
    let scroll: ListScroll
    @Environment(AppModel.self) private var app

    var body: some View {
        BarTitle(title, detail: detail, isShown: scroll.isPastTitle)
    }

    private var title: Text {
        page.store.folder.map { Text(verbatim: $0.name) } ?? Text(page.role.name)
    }

    private var detail: Text {
        switch page.store.filter {
        case .unread: return Text("仅看未读")
        case .attachments: return Text("仅看有附件")
        case .all: break
        }
        let account = page.store.folder.flatMap { app.account($0.accountId) } ?? app.account(app.scope)
        let owner = account.map { app.name(of: $0) } ?? String(localized: "全部邮箱")
        guard page.role == .inbox else { return Text(verbatim: owner) }
        let count = String(localized: ListCount(app: app, list: page.store.list).text)
        return Text(verbatim: "\(owner) · \(count)")
    }
}

/// The menu at the top right.
private struct ListMenu: View {
    let page: ListPage
    let pull: PullToFetch
    @Environment(AppModel.self) private var app

    var body: some View {
        // Compact rows have no pictures to tap.
        Button("选择邮件", systemImage: "checkmark.circle") { page.startPicking() }
        if page.role != .drafts, !page.store.isFiltered {
            Button("全部标为已读", systemImage: "envelope.open") { app.mail.markAllRead(in: page.store.list) }
                .disabled(ListCount(app: app, list: page.store.list).unread == 0)
        }
        Button("立即收信", systemImage: "arrow.clockwise") { pull.startFromMenu() }
        Picker("列表", selection: Binding { app.settings.listDensity } set: { value in app.updateSettings { $0.listDensity = value } }) {
            Label("舒适", systemImage: "list.bullet.rectangle").tag("card")
            Label("紧凑", systemImage: "rectangle.grid.1x2").tag("list")
        }
        .pickerStyle(.inline)
        .labelsHidden()
    }
}
