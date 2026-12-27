import SwiftUI

/// Opens the mailbox behind Waft's sky, then shows the app, with the notes and the lock in a window
/// above it.
struct RootView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        ZStack {
            switch app.phase {
            case .opening: EmptyView()
            case .failed(let issue): OpeningFailure(issue: issue)
            case .ready: ReadyView()
            }
            Pages.welcome
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .foregroundStyle(.ink)
        .background(.paper)
        .tint(.brand)
        .background { OverlayHost(app: app) }
        .onChange(of: theme, initial: true) { applyTheme() }
        .onChange(of: scenePhase) {
            guard case .ready = app.phase else { return }
            Task { try? await app.core.setInUse(scenePhase == .active) }
        }
        .task {
            Pages.listen()
            await app.start()
            #if DEBUG
            if let scene = Launch.scene { await Pages.showScene(scene, in: app) }
            #endif
        }
    }

    private var theme: String {
        #if DEBUG
        if let theme = Launch.theme { return theme }
        #endif
        return app.settings.theme
    }

    /// On the windows, so that sheets and the notes above them follow.
    private func applyTheme() {
        let style: UIUserInterfaceStyle = switch theme {
        case "light": .light
        case "dark": .dark
        default: .unspecified
        }
        for scene in UIApplication.shared.connectedScenes {
            (scene as? UIWindowScene)?.windows.forEach { window in
                window.overrideUserInterfaceStyle = style
                #if DEBUG
                // As the system has it beside another app.
                if let width = Launch.width, width < 600 { window.traitOverrides.horizontalSizeClass = .compact }
                #endif
            }
        }
    }
}

/// The app once the mailbox is open.
private struct ReadyView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        GeometryReader { MainPages(size: $0.size, fold: $0.fold) }
            #if DEBUG
            .frame(maxWidth: Launch.width)
            #endif
            // Without a mailbox the welcome page is in front.
            .accessibilityHidden(app.accounts.isEmpty)
            .modifier(PresentedStack(level: app.router.onPage == nil ? 0 : 1))
            // So that the first message opens at once; from then on one is always ready. It takes a
            // moment that nothing may move in.
            .task(id: app.accounts.isEmpty || !app.router.presented.isEmpty) {
                guard !app.accounts.isEmpty, app.router.presented.isEmpty else { return }
                try? await Task.sleep(for: .seconds(1))
                if !Task.isCancelled { MailWebView.prepareSpare() }
            }
    }
}

/// One page at a time on a phone. Where there is room, the lists on the left and what was opened
/// from them on the right; on a large display the mailboxes have a column of their own.
private struct MainPages: View {
    let size: CGSize
    let fold: Fold?
    @Environment(AppModel.self) private var app
    @Environment(\.horizontalSizeClass) private var widthClass
    @State private var shown = NavigationSplitViewVisibility.all
    @State private var isSlender = Display.isSlender()

    private enum Shape { case onePage, twoPages, laptop, threeColumns }

    private var shape: Shape {
        if isSlender { return .onePage }
        guard widthClass == .regular else { return .twoPages }
        if let fold, fold.isBent, !fold.isUpright { return .laptop }
        return size.width < 1000 ? .twoPages : .threeColumns
    }

    var body: some View {
        @Bindable var router = app.router
        let shape = shape, isWide = widthClass == .regular && !isSlender
        Group {
            switch shape {
            case .onePage: lists
            case .twoPages:
                // Folded up, it has one page too, and is still the same view: nothing in the
                // lists is lost. An iPhone Duo gives them the width it thinks best.
                NavigationSplitView(columnVisibility: .constant(.all), preferredCompactColumn: .constant(.sidebar)) {
                    lists.navigationSplitViewColumnWidth(min: 280, ideal: 360, max: 420)
                } detail: {
                    RightPage()
                }
            case .laptop:
                // The mail faces the reader, the lists lie under the hand.
                TwoPages(isStacked: true, ends: fold?.frame.minY ?? 0, begins: fold?.frame.maxY ?? 0) {
                    lists
                    RightPage()
                }
            case .threeColumns:
                let first = router.lists.first ?? .list(.inbox)
                NavigationSplitView(columnVisibility: $shown) {
                    Pages.mailboxes.knowsItsBars().navigationSplitViewColumnWidth(min: 280, ideal: 320, max: 360)
                } content: {
                    PageStack(path: $router.left.after(first)) { Pages.page(first).id(first.place) }
                        .navigationSplitViewColumnWidth(min: 320, ideal: 375, max: 430)
                } detail: {
                    RightPage()
                }
            }
        }
        .navigationSplitViewStyle(.balanced)
        .animation(Motion.standard, value: router.writing?.id)
        // A laptop has its keyboard on the lower page, and nothing beside it.
        .onChange(of: [isWide, shape == .threeColumns, isWide && shape != .laptop, size.width >= 740], initial: true) { _, has in
            router.isSideBySide = has[0]
            router.hasSidebar = has[1]
            router.asksOnPage = has[2]
            // On less, the letter that is answered would be too narrow beside the answer.
            router.writesOnPage = has[2] && has[3]
        }
    }

    private var lists: some View {
        @Bindable var router = app.router
        return PageStack(path: $router.left, hidesSidebarButton: true) { Pages.mailboxes }
    }
}

/// What was opened from the lists, or the message that is being written.
private struct RightPage: View {
    @Environment(AppModel.self) private var app
    /// The page for writing has come in, so nothing below it is seen.
    @State private var isCovered = false

    var body: some View {
        let writing = app.router.writing
        ZStack {
            if app.router.isSideBySide, !isCovered || writing == nil { opened }
            if let writing, case .sheet(let route) = writing.content {
                Pages.sheet(route)
                    .environment(\.presentedId, writing.id)
                    .id(writing.id)
                    .zIndex(1)
                    .transition(.move(edge: .trailing))
            }
        }
        .task(id: writing != nil) {
            isCovered = false
            guard writing != nil, (try? await Task.sleep(for: .milliseconds(600))) != nil else { return }
            isCovered = true
        }
    }

    @ViewBuilder private var opened: some View {
        @Bindable var router = app.router
        if let first = router.opened.first {
            PageStack(path: $router.opened.after(first)) { Pages.page(first).id(first.place) }
        } else {
            NavigationStack { Pages.nothingOpen(beside: router.lists.last).knowsItsBars() }
        }
    }
}

private extension Binding<[Route]> {
    /// The rest of the pages, on top of the first one.
    func after(_ first: Route) -> Binding { Binding { Array(wrappedValue.dropFirst()) } set: { wrappedValue = [first] + $0 } }
}

private extension Route {
    /// A page that takes the place of another starts afresh; the reader goes on to the next letter.
    var place: Route { if case .thread = self { .thread(ThreadRef(id: "")) } else { self } }
}

/// Pages on top of each other. The one at the bottom is none of the path.
private struct PageStack<Bottom: View>: View {
    @Binding var path: [Route]
    /// The mailboxes are one of the pages, and no column of their own that could be hidden.
    var hidesSidebarButton = false
    @ViewBuilder var bottom: Bottom

    var body: some View {
        NavigationStack(path: $path) {
            withBars(bottom)
                // A page that takes the place of another, as when a notification opens, starts afresh.
                .navigationDestination(for: Route.self) { withBars(Pages.page($0)).id($0) }
        }
    }

    private func withBars(_ page: some View) -> some View { page.toolbar(removing: hidesSidebarButton ? .sidebarToggle : nil).knowsItsBars() }
}

/// The sheets and covers of the router, each presented from the one below it.
private struct PresentedStack: ViewModifier {
    var level = 0
    /// The one all this stands on.
    var page: Router.Presented.ID?
    @Environment(AppModel.self) private var app

    func body(content: Content) -> some View {
        let isPageLeaving = page != nil && !app.router.presented.contains { $0.id == page }
        content.sheets(item, isPageLeaving: isPageLeaving) { if case .cover = $0.content { true } else { false } } page: { presented in
            PresentedPage(presented: presented)
                .environment(\.presentedId, presented.id)
                .modifier(PresentedStack(level: level + 1, page: presented.id))
        }
    }

    private var item: Binding<Router.Presented?> {
        Binding { level < app.router.presented.count ? app.router.presented[level] : nil } set: { value in
            if value == nil { app.router.sheetLeft(at: level) }
        }
    }
}

/// One of them, with the pages that were opened from it on top.
private struct PresentedPage: View {
    var presented: Router.Presented
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        switch presented.content {
        case .sheet(.page(let route)):
            PageStack(path: path) {
                Pages.page(route).toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button(role: .close) { dismiss() }.tint(.ink) }
                }
            }
            .pageSheetStyle()
        case .sheet(let route): Pages.sheet(route)
        // It has buttons of its own at the top.
        case .cover(.flow): PageStack(path: path) { Pages.cover(.flow).toolbar(.hidden, for: .navigationBar) }
        case .cover(let route): Pages.cover(route)
        }
    }

    /// On its way out it keeps the pages it had.
    private var path: Binding<[Route]> {
        Binding { level.map { app.router.presented[$0].path } ?? presented.path } set: { if let level { app.router.presented[level].path = $0 } }
    }

    private var level: Int? { app.router.presented.firstIndex { $0.id == presented.id } }
}

private struct OpeningFailure: View {
    var issue: StartupIssue

    var body: some View {
        VStack(spacing: 0) {
            Envelope(paper: Color(0xe2edff, 0xdfe9ff)).padding(.bottom, 22)
            Text("打不开这台手机上的邮件").font(20, .semibold)
            Text("邮件还在，没有被删除。先完全退出 Waft 再打开试试；还是不行的话，把下面这段话发给我们。")
                .font(15).foregroundStyle(.ink2).lineSpacing(3).balanced().padding(.top, 8)
            Text(CoreText.localized(issue.detail))
                .font(13, design: .monospaced).foregroundStyle(.ink3).textSelection(.enabled)
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.wash, in: .rect(cornerRadius: 16, style: .continuous))
                .padding(.top, 20)
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, 32)
    }
}

/// Fills the overlay window on the scene this view lands in.
private struct OverlayHost: UIViewRepresentable {
    var app: AppModel

    final class Anchor: UIView {
        var app: AppModel?
        private var overlay: OverlayWindow?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard overlay == nil, let app, let window, let scene = window.windowScene else { return }
            overlay = .shown ?? OverlayWindow(windowScene: scene)
            overlay?.show(ZStack { ToastLayer(); Pages.overlay }.environment(app).foregroundStyle(.ink).tint(.brand))
            overlay?.overrideUserInterfaceStyle = window.overrideUserInterfaceStyle
        }
    }

    func makeUIView(context: Context) -> Anchor {
        let anchor = Anchor()
        anchor.app = app
        anchor.isUserInteractionEnabled = false
        return anchor
    }

    func updateUIView(_ anchor: Anchor, context: Context) {}
}
