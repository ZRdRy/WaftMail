import SwiftUI
import WebKit

/// Shows a mail body in a web view that cannot reach anything: the page runs no script, loads
/// nothing but the pictures the app hands it, and goes nowhere when a link is tapped. It is as
/// tall as the mail and scrolls with the page around it.
struct MailWebPage: UIViewRepresentable {
    var mail: MailBody
    var page: MailPage
    var actions: MailWebActions

    func makeUIView(context: Context) -> MailWebView { MailWebView.next() }

    func updateUIView(_ view: MailWebView, context: Context) {
        view.actions = actions
        view.show(page, of: mail)
    }

    static func dismantleUIView(_ view: MailWebView, coordinator: ()) { view.close() }
}

/// What the reader can do inside a mail.
struct MailWebActions {
    /// A link was tapped; with the words it was behind.
    var open: (_ address: String, _ words: String) -> Void
    var translate: (String) -> Void
    /// `nil` while AI is off.
    var ask: ((String) -> Void)?
}

final class MailWebView: WKWebView {
    /// Our scripts live here, out of reach of the page.
    private static let world = WKContentWorld.world(name: "waft")
    private static let store = WKWebsiteDataStore.nonPersistent()
    /// Web views that are ready to draw: the first mail opens without waiting for one.
    private static var spares: [MailWebView] = []
    /// One rule for each kind of address: the language they are written in has no "or".
    private static let blocker = Task { () -> WKContentRuleList? in
        let rules = ["https?", "wss?", "ftp", "file"].map { #"{"trigger":{"url-filter":"^\#($0):"},"action":{"type":"block"}}"# }
        return try? await WKContentRuleListStore.default()
            .compileContentRuleList(forIdentifier: "mail", encodedContentRuleList: "[\(rules.joined(separator: ","))]")
    }

    var actions: MailWebActions?

    private let pictures = MailPictures()
    private(set) var mail: MailBody?
    private var page = MailPage()
    /// Set until the page on screen is the wanted one.
    private var needsLoad = false
    /// The page is drawn.
    private(set) var isReady = false
    private var width: CGFloat = 0
    private lazy var keeper = PlaceKeeper(self)
    private var scrolling: NSKeyValueObservation?
    /// The parts of the page around this view that scrolls it.
    private weak var scroller: UIScrollView?

    static func next() -> MailWebView {
        let view = spares.popLast() ?? MailWebView()
        Task {
            try? await Task.sleep(for: .seconds(1))
            prepareSpare()
        }
        return view
    }

    /// One, or as many as a page that may come next will need.
    static func prepareSpare(for mails: Int = 1) {
        while spares.count < mails {
            let view = MailWebView()
            view.loadHTMLString("", baseURL: nil)
            spares.append(view)
        }
    }

    private init() {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = Self.store
        configuration.suppressesIncrementalRendering = true
        configuration.dataDetectorTypes = []
        configuration.allowsAirPlayForMediaPlayback = false
        configuration.allowsPictureInPictureMediaPlayback = false
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
        // As on an iPhone: the wide pages of an iPad would pass over the size chosen for the text.
        configuration.defaultWebpagePreferences.preferredContentMode = .mobile
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        configuration.setURLSchemeHandler(pictures, forURLScheme: MailPage.pictures)
        let script = WKUserScript(source: MailPage.script, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: Self.world)
        configuration.userContentController.addUserScript(script)
        super.init(frame: .zero, configuration: configuration)

        configuration.userContentController.add(Listener(self), contentWorld: Self.world, name: "waft")
        navigationDelegate = self
        uiDelegate = self
        allowsLinkPreview = true
        isOpaque = false
        backgroundColor = .clear
        scrollView.backgroundColor = .clear
        scrollView.isScrollEnabled = false
        scrollView.scrollsToTop = false
        scrollView.contentInsetAdjustmentBehavior = .never
        // The page around it scrolls, and has these. Here they would only blur the first and last lines of a mail.
        for edge in [scrollView.topEdgeEffect, scrollView.bottomEdgeEffect] { edge.isHidden = true }
        alpha = 0
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError("not used") }

    // MARK: Showing a mail

    func show(_ page: MailPage, of mail: MailBody) {
        let isSame = self.mail === mail
        let before = self.page
        if !isSame { self.mail?.isGone(from: self) }
        self.mail = mail
        mail.isShown(in: self)
        pictures.mail = mail
        var page = page
        page.id = before.id
        guard !isSame || page != before else { return }
        self.page = page
        // These change the page in place, or have already; for anything else it is drawn anew.
        var inPlace = before
        inPlace.showsRemote = page.showsRemote
        inPlace.textSize = page.textSize
        inPlace.openQuotes = page.openQuotes
        if isSame, !needsLoad, inPlace == page, page.showsRemote || !before.showsRemote {
            if page.showsRemote != before.showsRemote { Task { await run("waft.showPictures()") } }
            if page.textSize != before.textSize { Task { await run("waft.setTextSize(percent)", ["percent": page.textSize]) } }
            return
        }
        drawAnew()
    }

    func drawAnew() {
        needsLoad = true
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if needsLoad, bounds.width > 0 {
            needsLoad = false
            isReady = false
            page.id += 1
            Task { await load() }
        } else if isReady, bounds.width != width {
            keeper.comeBack()
        }
        width = bounds.width
    }

    private func load() async {
        let wanted = page.id
        if let rules = await Self.blocker.value { configuration.userContentController.add(rules) }
        guard wanted == page.id, let mail else { return }
        let content = mail.content
        loadHTMLString(page.document(content.html, style: content.pageStyle, isStandard: content.isStandard), baseURL: nil)
    }

    func close() {
        scrolling = nil
        keeper.stop()
        stopLoading()
        mail?.isGone(from: self)
        mail = nil
        actions = nil
    }

    /// Runs one of our own scripts in the page.
    @discardableResult func run(_ script: String, _ values: [String: Any] = [:]) async -> Any? {
        try? await callAsyncJavaScript(script, arguments: values, in: nil, contentWorld: Self.world)
    }

    /// Until the pictures of the mail are there, as before it is printed.
    func waitForPictures() async { await run("return waft.pictures()") }

    fileprivate func hear(_ message: [String: Any]) {
        guard let mail, message["page"] as? Int == page.id else { return }
        if let link = message["link"] as? String {
            actions?.open(link, message["text"] as? String ?? "")
        } else if let quotes = message["openQuotes"] as? [Int] {
            mail.openQuotes = quotes
        } else if let height = message["height"] as? Double {
            if message["ready"] != nil { isReady = true }
            // One that is about to go has another width.
            guard mail.web === self else { return }
            guard message["ready"] != nil else { return mail.resize(height) }
            mail.pageIsReady(height: height, isSheet: message["isSheet"] as? Bool ?? false)
            keeper.comeBack()
            guard alpha < 1 else { return }
            UIView.animate(withDuration: 0.18) { self.alpha = 1 }
        }
    }

    // MARK: Scrolling with the page around it

    override func didMoveToWindow() {
        super.didMoveToWindow()
        scrolling = nil
        scroller = nil
        guard window != nil else { return keeper.follow(nil) }
        var view = superview
        while let current = view, !(current is UIScrollView) { view = current.superview }
        scroller = view as? UIScrollView
        keeper.follow(scroller)
        // Only what is in view of a long mail is drawn, and only layout tells it what that is.
        scrolling = scroller?.observe(\.contentOffset) { [weak self] _, _ in
            MainActor.assumeIsolated {
                self?.setNeedsLayout()
                self?.keeper.moved()
            }
        }
    }

    /// What stands at a height of the mail, and at which height that stands now.
    func place(at y: CGFloat) async -> MailPlace? {
        guard let place = await run("return waft.placeAt(y)", ["y": Double(y)]) as? [Double], place.count == 2 else { return nil }
        return .text(Int(place[0]), place[1])
    }

    func top(of place: MailPlace) async -> CGFloat? {
        switch place {
        case .above(let distance): -distance
        case .below(let distance): bounds.height + distance
        case .text(let block, let share): (await run("return waft.topOf(block, share)", ["block": block, "share": share]) as? Double).map { CGFloat($0) }
        }
    }

    /// Scrolls the page so that a place in the mail stands in its upper third.
    func reveal(top: CGFloat, height: CGFloat) {
        guard let scroller else { return }
        // The page may still be on its way to another place.
        scroller.setContentOffset(scroller.contentOffset, animated: false)
        let place = convert(CGRect(x: 0, y: top, width: bounds.width, height: height), to: scroller)
        let insets = scroller.adjustedContentInset
        let seen = CGRect(origin: scroller.contentOffset, size: scroller.bounds.size).inset(by: insets)
        if place.minY > seen.minY + 60, place.maxY < seen.maxY - 90 { return }
        let lowest = max(-insets.top, scroller.contentSize.height + insets.bottom - scroller.bounds.height)
        let offset = min(max(place.minY - insets.top - 110, -insets.top), lowest)
        scroller.setContentOffset(CGPoint(x: scroller.contentOffset.x, y: offset), animated: !UIAccessibility.isReduceMotionEnabled)
    }

    // MARK: What to do with selected words

    override func buildMenu(with builder: any UIMenuBuilder) {
        super.buildMenu(with: builder)
        guard builder.system == .context, actions != nil else { return }
        var ours = [UIAction(title: String(localized: "翻译"), image: UIImage(systemName: "translate")) { [weak self] _ in
            self?.withSelection { $0.translate }
        }]
        if actions?.ask != nil {
            ours.append(UIAction(title: String(localized: "问 AI"), image: UIImage(systemName: "sparkles")) { [weak self] _ in
                self?.withSelection { $0.ask }
            })
        }
        // The system has its own translation behind "look up"; ours keeps to the chosen service.
        builder.remove(menu: .lookup)
        builder.insertSibling(UIMenu(options: .displayInline, children: ours), afterMenu: .standardEdit)
    }

    private func withSelection(_ action: @escaping (MailWebActions) -> ((String) -> Void)?) {
        Task {
            guard let text = await run("return waft.selection()") as? String, !text.isEmpty, let actions else { return }
            action(actions)?(text)
        }
    }
}

// MARK: - The page goes nowhere

extension MailWebView: WKNavigationDelegate, WKUIDelegate {
    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction, preferences: WKWebpagePreferences,
        decisionHandler: @escaping @MainActor (WKNavigationActionPolicy, WKWebpagePreferences) -> Void
    ) {
        preferences.allowsContentJavaScript = false
        let isOurs = action.navigationType == .other && action.targetFrame?.isMainFrame == true && action.request.url?.absoluteString == "about:blank"
        decisionHandler(isOurs ? .allow : .cancel, preferences)
    }

    func webView(
        _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures
    ) -> WKWebView? { nil }

    /// The system ends web processes to get memory back; the mail is drawn again.
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        if mail != nil { drawAnew() }
    }

    func webView(
        _ webView: WKWebView, contextMenuConfigurationForElement element: WKContextMenuElementInfo,
        completionHandler: @escaping @MainActor (UIContextMenuConfiguration?) -> Void
    ) {
        guard let link = element.linkURL else { return completionHandler(nil) }
        completionHandler(UIContextMenuConfiguration(identifier: nil, previewProvider: { nil }) { [weak self] _ in
            UIMenu(title: link.absoluteString, children: [
                UIAction(title: String(localized: "打开链接"), image: UIImage(systemName: "safari")) { _ in
                    self?.actions?.open(link.absoluteString, "")
                },
                UIAction(title: String(localized: "拷贝链接"), image: UIImage(systemName: "link")) { _ in
                    UIPasteboard.general.string = link.absoluteString
                    AppModel.shared.toasts.show("链接地址已拷贝")
                },
            ])
        })
    }
}

/// Hears the page without keeping its view alive.
private final class Listener: NSObject, WKScriptMessageHandler {
    private weak var view: MailWebView?

    init(_ view: MailWebView) { self.view = view }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let words = message.body as? [String: Any] else { return }
        view?.hear(words)
    }
}
