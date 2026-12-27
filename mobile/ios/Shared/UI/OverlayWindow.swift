import SwiftUI

/// A window above the app's sheets for what must never be covered: the notes at the bottom, the
/// login code at the top, the lock. Touches go through it except on what it shows.
///
/// It is there, empty, before the app has drawn a page: iOS asks the window on top about the status
/// bar, which has to stay as it is on the launch screen.
final class OverlayWindow: UIWindow {
    fileprivate static var touchable: [UUID: CGRect] = [:]
    private(set) static weak var shown: OverlayWindow?

    override init(windowScene: UIWindowScene) {
        super.init(windowScene: windowScene)
        show(EmptyView())
        windowLevel = .alert - 1
        backgroundColor = .clear
        isHidden = false
        Self.shown = self
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    func show(_ content: some View) {
        let host = OverlayController(rootView: content)
        host.view.backgroundColor = .clear
        rootViewController = host
    }

    // The app's own window keeps the keyboard.
    override var canBecomeKey: Bool { rootViewController?.presentedViewController != nil }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        rootViewController?.presentedViewController != nil || Self.touchable.values.contains { $0.contains(point) }
    }
}

extension View {
    /// Lets this part of the overlay window receive touches.
    func overlayTouches() -> some View { modifier(OverlayTouches()) }

    /// The status bar while this page is on the screen. iOS asks the window on top about it, so
    /// `.statusBarHidden` and the colour scheme of a page do nothing: the overlay window answers
    /// for them.
    func statusBar(light: Bool = false, hidden: Bool = false) -> some View {
        modifier(StatusBar(look: .init(isLight: light, isHidden: hidden)))
    }
}

private struct OverlayTouches: ViewModifier {
    /// Its own: a note that leaves must not take the touches of the one in its place along.
    @State private var id = UUID()

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { OverlayWindow.touchable[id] = $0 }
            .onDisappear { OverlayWindow.touchable[id] = nil }
    }
}

private struct StatusBar: ViewModifier {
    struct Look: Equatable {
        var isLight = false
        var isHidden = false
    }

    var look: Look
    @State private var id = UUID()

    /// Of the pages on the screen, the one that came last at the end. Before them all, without an
    /// id, there is the launch screen.
    private static var looks: [(id: UUID?, look: Look)] = [(nil, Look(isLight: true))]
    static var current: Look { looks.last?.look ?? Look() }

    func body(content: Content) -> some View {
        content
            .onAppear { set(look) }
            .onChange(of: look) { set(look) }
            .onDisappear { set(nil) }
    }

    private func set(_ look: Look?) {
        Self.looks.removeAll { $0.id == nil }
        if let look, let at = Self.looks.firstIndex(where: { $0.id == id }) {
            Self.looks[at].look = look
        } else if let look {
            Self.looks.append((id, look))
        } else {
            Self.looks.removeAll { $0.id == id }
        }
        UIView.animate(withDuration: 0.25) { OverlayWindow.shown?.rootViewController?.setNeedsStatusBarAppearanceUpdate() }
    }
}

private final class OverlayController<Content: View>: UIHostingController<Content> {
    override var preferredStatusBarStyle: UIStatusBarStyle { StatusBar.current.isLight ? .lightContent : .default }
    override var prefersStatusBarHidden: Bool { super.prefersStatusBarHidden || StatusBar.current.isHidden }
    override var preferredStatusBarUpdateAnimation: UIStatusBarAnimation { .fade }
}
