import SwiftUI

/// Reading a conversation: its messages, and around them what can be done with it.
struct ReaderPage: View {
    let ref: ThreadRef
    @Environment(AppModel.self) private var app
    @Environment(\.presentedId) private var stack

    var body: some View { ReaderScreen(ref: ref, stack: stack, app: app) }
}

/// What the reader knows, for as long as it is open.
@Observable final class Reading {
    /// How it was opened; `conversation` is the one on show now.
    let ref: ThreadRef
    var conversation: Conversation
    /// The conversations of the list it was opened from.
    var order: [String]

    init(_ ref: ThreadRef) {
        self.ref = ref
        conversation = Conversation(ref)
        order = ref.order
    }
}

private struct ReaderScreen: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.barEdge) private var barEdge
    private let app: AppModel

    /// What is to be on show. Beside a list it changes with every letter that is opened there.
    private let ref: ThreadRef
    /// The sheet or cover it was opened from, if it was one.
    private let stack: UUID?
    @State private var reading: Reading
    /// Which way the last step went: 1 is on to the next one.
    @State private var direction = 0
    /// Counts the steps, so that the page is drawn once more after each. It hears of the next
    /// conversation just before that is there, and what it draws then still has the last one: its
    /// buttons would go on acting on that.
    @State private var steps = 0
    @State private var position = ScrollPosition()
    @State private var isTitleShown = false
    @State private var isLeaving = false
    /// Something is under way that may take the conversation from where it is, such as a sheet
    /// to move it: the page is done with it when that happens.
    @State private var leavesWhenMoved = false
    @State private var patience: Task<Void, Never>?
    @State private var isFinding = false
    @State private var width: CGFloat = 0
    @State private var search = MailSearch()
    @State private var list: MailingList?
    @State private var source: MessageDetail?

    init(ref: ThreadRef, stack: UUID?, app: AppModel) {
        self.app = app
        self.ref = ref
        self.stack = stack
        _reading = State(initialValue: app.router.memory(of: .thread(ref), on: stack) { Reading(ref) })
    }

    private var conversation: Conversation { reading.conversation }

    var body: some View {
        let _ = steps
        ScrollViewReader { reader in
            ScrollView {
                ConversationView(conversation: conversation, list: list, search: search, actions: actions)
                    .padding(EdgeInsets(top: 4, leading: 20, bottom: 30, trailing: 20))
                    .frame(maxWidth: 800)
                    .frame(maxWidth: .infinity)
                    .id(conversation.id)
                    .transition(.asymmetric(insertion: .offset(y: reduceMotion ? 0 : CGFloat(direction) * 90).combined(with: .opacity), removal: .identity))
            }
            .onChange(of: conversation.phase == .ready, initial: true) { _, isReady in
                guard isReady, let start = conversation.distantStart else { return }
                // Once its messages are laid out.
                Task { reader.scrollTo(start, anchor: .top) }
            }
        }
        .scrollPosition($position)
        .scrollDismissesKeyboard(.interactively)
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > 40 } action: { isTitleShown = $1 }
        .background { Color.paper.ignoresSafeArea() }
        .safeAreaInset(edge: .bottom, spacing: 0) { bar }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .toolbar { toolbar }
        .toolbarTitleDisplayMode(.inline)
        .task(id: ref) { await turn(to: ref) }
        .task(id: conversation.id) { await conversation.load(app) }
        .onChange(of: conversation.id) { tellWhatIsRead() }
        .onAppear(perform: tellWhatIsRead)
        // Folding an iPhone Duo draws the page anew, before the old one is gone.
        .onDisappear { if stack == nil, app.router.reading == conversation.id, !app.router.path.contains(.thread(ref)) { app.router.reading = nil } }
        .task(id: conversation.phase == .ready ? conversation.id : nil) { await opened() }
        .onChange(of: app.mailRevision) { seen, _ in
            guard app.changedThreads(since: seen)?.contains(conversation.id) != false else { return }
            Task { await refresh() }
        }
        .onChange(of: app.router.above(stack)) { _, sheet in watch(sheet) }
        .sheet(item: $source) { SourceSheet(message: $0) }
        .modifier(ReaderCommands(
            ref: ref, stack: stack, conversation: conversation, actions: actions, isCovered: source != nil,
            canStep: { neighbour($0) != nil }, step: { way in Task { await step(way) } }
        ))
        .onScene("find") { isFinding = true }
    }

    @ViewBuilder private var bar: some View {
        if isFinding {
            FindBar(conversation: conversation, search: search) { withAnimation(Motion.quick) { isFinding = false } }
                .onAppear { search.showSubject = { withAnimation(Motion.standard) { position.scrollTo(edge: .top) } } }
                .transition(.opacity)
        } else if toolPlace == nil, !isBesideAnswer, let deeds {
            ReaderBar(deeds: deeds).atBottomEdge().transition(.opacity)
        }
    }

    private var deeds: ReaderDeeds? { ReaderDeeds(conversation, app: app, actions: actions) }

    /// The bar of the system that has the buttons, where there is one for them.
    private var toolPlace: ToolbarItemPlacement? { barEdge != nil ? .bottomBar : width >= 600 ? .topBarTrailing : nil }

    /// The answer is being written on the page beside this one.
    private var isBesideAnswer: Bool { stack == nil && app.router.writing != nil }

    /// To the list beside it, and to what is asked about it there.
    private func tellWhatIsRead() { if stack == nil { app.router.reading = conversation.id } }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        // A bar at the side leaves the whole height to the letter.
        if barEdge == nil {
            ToolbarItem(placement: .principal) {
                BarTitle(Text(verbatim: conversation.title), isShown: isTitleShown && conversation.summary != nil)
            }
        }
        if let toolPlace, !isBesideAnswer, let deeds {
            ReaderTools(deeds: deeds, place: toolPlace)
            if barEdge == nil { ToolbarSpacer(.fixed, placement: .topBarTrailing) }
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
            Button("上一封", systemImage: "chevron.up") { Task { await step(-1) } }.disabled(neighbour(-1) == nil).tint(.ink)
            Button("下一封", systemImage: "chevron.down") { Task { await step(1) } }.disabled(neighbour(1) == nil).tint(.ink)
        }
        ToolbarSpacer(.fixed, placement: .topBarTrailing)
        MoreMenu(edge: barEdge, isDisabled: conversation.phase != .ready) {
            if let thread = conversation.summary, let latest = conversation.latest {
                ReaderMenu(conversation: conversation, thread: thread, latest: latest, list: list, actions: actions)
            }
        }
    }

    private var actions: ReaderActions {
        ReaderActions(
            leave: leave,
            perform: { change in
                expectMove()
                change()
                stopExpecting(after: 4)
            },
            find: { withAnimation(Motion.quick) { isFinding = true } },
            showSource: { source = $0 }
        )
    }

    // MARK: From one conversation to the next

    /// Another one was opened from the list beside it. What is on show stays until that one is there.
    private func turn(to ref: ThreadRef) async {
        guard ref != reading.ref else { return }
        let next = app.router.memory(of: .thread(ref), on: stack) { Reading(ref) }
        await next.conversation.load(app)
        guard !Task.isCancelled else { return }
        direction = 0
        startAnew()
        withAnimation(.easeOut(duration: 0.16)) { reading = next }
    }

    /// For another conversation.
    private func startAnew() {
        position.scrollTo(edge: .top)
        list = nil
        isFinding = false
        isLeaving = false
        leavesWhenMoved = false
    }

    private func opened() async {
        guard conversation.phase == .ready else { return }
        let conversation = conversation
        // Not before the page has come in: the list below it would change in full view.
        Task {
            try? await Task.sleep(for: .milliseconds(500))
            conversation.markRead(app)
        }
        let found = await MailingList.of(conversation, in: app)
        if !Task.isCancelled { list = found }
    }

    private func neighbour(_ way: Int) -> String? {
        guard let at = reading.order.firstIndex(of: conversation.id), reading.order.indices.contains(at + way) else { return nil }
        return reading.order[at + way]
    }

    /// Goes on to the next conversation in one direction. `false`: there is none.
    @discardableResult private func step(_ way: Int) async -> Bool {
        while let id = neighbour(way) {
            var next = Conversation(ThreadRef(id: id, spam: ref.spam))
            await next.load(app)
            if next.phase == .gone {
                // Words are found in the spam folder as well as elsewhere.
                next = Conversation(ThreadRef(id: id, spam: !ref.spam))
                await next.load(app)
            }
            // One that was deleted meanwhile is passed over.
            guard next.phase != .gone else {
                reading.order.removeAll { $0 == id }
                continue
            }
            direction = way
            startAnew()
            withAnimation(Motion.standard) {
                reading.conversation = next
                steps += 1
            }
            return true
        }
        return false
    }

    /// The conversation is dealt with: on to the next one or back to the list, as the settings
    /// say, and only then does it move, so that the list shows it go.
    private func leave(_ act: @escaping () -> Void) {
        // The answer of a server may come when the reader has left by hand.
        guard app.router.isInView(.thread(ref), on: stack) else { return act() }
        guard !isLeaving else { return }
        isLeaving = true
        Task {
            if app.prefs.afterDone == .next {
                var isShown = await step(1)
                if !isShown { isShown = await step(-1) }
                if isShown { return act() }
            }
            app.router.close(.thread(ref))
            // Beside it, the list is in view all the time.
            if stack != nil || !app.router.isSideBySide { try? await Task.sleep(for: .milliseconds(reduceMotion ? 50 : 320)) }
            act()
        }
    }

    // MARK: Changes from elsewhere

    private func refresh() async {
        let before = conversation.summary.map(Place.init)
        let isThere = await conversation.refresh(app)
        if leavesWhenMoved, !isThere || conversation.summary.map(Place.init) != before {
            leavesWhenMoved = false
            leave {}
        } else if !isThere {
            conversation.close()
        }
    }

    /// Sheets that can take the conversation elsewhere close before their change arrives; one
    /// that was only closed changes nothing.
    private func watch(_ sheet: Router.Presented?) {
        switch sheet?.content {
        case .sheet(.snooze), .sheet(.move), .sheet(.security):
            if app.router.isInView(.thread(ref), on: stack) { expectMove() }
        case nil where leavesWhenMoved:
            stopExpecting(after: 1.5)
        default: break
        }
    }

    private func expectMove() {
        patience?.cancel()
        leavesWhenMoved = true
    }

    private func stopExpecting(after seconds: Double) {
        patience?.cancel()
        patience = Task {
            try? await Task.sleep(for: .seconds(seconds))
            if !Task.isCancelled { leavesWhenMoved = false }
        }
    }

    /// Where a conversation is kept.
    private struct Place: Equatable {
        var folderId: String
        var flags: [Bool]
        var snoozeUntil: Int?

        init(_ thread: ThreadSummary) {
            folderId = thread.folderId
            flags = [thread.inInbox, thread.isArchived, thread.isTrash, thread.isSpam]
            snoozeUntil = thread.snoozeUntil
        }
    }
}
