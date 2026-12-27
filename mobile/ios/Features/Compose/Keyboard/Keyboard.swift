import Observation
import SwiftUI
import UIKit

/// The keyboard and the four panels that take its place. Whatever field is being typed in, the
/// panels come up exactly where its keyboard was, as high as it was. On an iPad there is room for
/// both: a panel opens beside its button, and the keyboard stays.
@Observable
final class Keyboard {
    enum Panel: Int, CaseIterable {
        case format, attachments, ai, insert
    }

    /// The panels open beside their buttons.
    static let floats = UIDevice.current.userInterfaceIdiom == .pad

    /// The open panel. `nil` while the keyboard itself is there.
    private(set) var panel: Panel?
    /// The panel before, so that a new one comes in from its side.
    private(set) var isForward = true
    /// Whether the keyboard or a panel is on screen.
    private(set) var isUp = false

    /// What the panels show.
    @ObservationIgnored var content: () -> AnyView = { AnyView(EmptyView()) }
    /// The keyboard or a panel comes up, or gets another height.
    @ObservationIgnored var onShow: () -> Void = {}
    /// The field to type in when a panel needs the message's text.
    @ObservationIgnored var focusEditor: () -> Void = {}
    /// Whether the message's text is being typed in.
    @ObservationIgnored var isInEditor: () -> Bool = { false }
    @ObservationIgnored private weak var field: UIResponder?
    @ObservationIgnored private var isShownByPanel = false
    /// A page lies over the message, and the panel stays open below it.
    @ObservationIgnored private var isBelow = false
    @ObservationIgnored private var host: PanelHost?
    @ObservationIgnored private var observers: [NSObjectProtocol] = []

    init() {
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: UIResponder.keyboardWillShowNotification, object: nil, queue: .main) { [weak self] note in
                let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
                MainActor.assumeIsolated { self?.willShow(frame) }
            },
            center.addObserver(forName: UIResponder.keyboardWillHideNotification, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.willHide() }
            },
        ]
    }

    isolated deinit { observers.forEach(NotificationCenter.default.removeObserver) }

    // MARK: Fields

    /// What stands in the keyboard's place, for the field that is typed in.
    var inputView: UIView? {
        guard panel != nil, !Self.floats else { return nil }
        let host = host ?? PanelHost(content: content())
        self.host = host
        host.height = Self.height
        // The keyboard's window does not know about an appearance chosen in the settings.
        host.overrideUserInterfaceStyle = (field as? UIView)?.traitCollection.userInterfaceStyle ?? .unspecified
        return host
    }

    /// Lets go of the panels once the page is gone.
    func dropPanels() {
        host = nil
        forgetPanel()
    }

    func didFocus(_ field: UIResponder) { self.field = field }

    func didBlur(_ field: UIResponder) { if self.field === field { self.field = nil } }

    // MARK: Panels

    /// The button of a panel: opens it, or closes it when it is open.
    func toggle(_ new: Panel) {
        if panel == new { return closePanel() }
        open(new)
    }

    func open(_ new: Panel) {
        if panel == nil { isShownByPanel = field == nil }
        isForward = new.rawValue >= (panel ?? new).rawValue
        let isSwitch = panel != nil
        withAnimation(isSwitch ? Motion.quick : nil) { panel = new }
        // Attachments go with any field. The others are about the text.
        if field == nil && !Self.floats || new != .attachments && !isInEditor() { focusEditor() }
        if !isSwitch, !Self.floats { field?.reloadInputViews() }
    }

    /// Goes back to what was there before the panel.
    func closePanel() {
        if isShownByPanel, !Self.floats { hide() } else { showKeyboard() }
    }

    /// Opens a page over the message. A panel in the keyboard's place is still there afterwards.
    func goBelow(_ open: @escaping () -> Void) {
        guard !Self.floats else { return closePanel(then: open) }
        isBelow = panel != nil
        open()
    }

    /// The page over the message has closed. After typing on it, the panel has no field any more.
    func comeBack() {
        guard isBelow else { return }
        isBelow = false
        if panel != nil, field?.isFirstResponder != true { focusEditor() }
    }

    /// Closes the panel for something else that opens over the page.
    func closePanel(then open: @escaping () -> Void) {
        let isLeaving = Self.floats && panel != nil
        closePanel()
        guard isLeaving else { return open() }
        Task {
            // Nothing can come up while a panel beside its button is still leaving.
            try? await Task.sleep(for: .milliseconds(400))
            open()
        }
    }

    func showKeyboard() {
        guard panel != nil else { return }
        forgetPanel()
        guard !Self.floats else { return }
        guard let field else { return focusEditor() }
        field.reloadInputViews()
        // Otherwise a Chinese keyboard comes back without its row of words, which is a little lower.
        guard let input = field as? UITextInput else { return }
        input.inputDelegate?.selectionWillChange(input)
        input.inputDelegate?.selectionDidChange(input)
    }

    /// The next field that is typed in gets the keyboard.
    func forgetPanel() {
        panel = nil
        (isShownByPanel, isBelow) = (false, false)
    }

    func hide() {
        field?.resignFirstResponder()
        forgetPanel()
    }

    // MARK: Height

    /// Every display has its own, and another one when it is turned.
    private static var key: String { "compose.keyboardHeight.\(Int(screen.width))x\(Int(screen.height))" }

    /// As high as the keyboard was the last time. Before the first time, as high as it usually is.
    static var height: CGFloat {
        let saved = UserDefaults.standard.double(forKey: key)
        if saved > 0 { return saved }
        return screen.height < 740 ? 268 : 336
    }

    private static var screen: CGSize {
        UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.screen.bounds.size }.first ?? CGSize(width: 402, height: 874)
    }

    private func willShow(_ frame: CGRect?) {
        isUp = true
        onShow()
        // With a hardware keyboard there is only a small bar, which says nothing about a panel. Nor
        // does a small keyboard that floats.
        guard panel == nil, let frame, frame.height > 200, frame.height < Self.screen.height * 0.6, frame.width > Self.screen.width * 0.9 else { return }
        UserDefaults.standard.set(Double(frame.height), forKey: Self.key)
    }

    private func willHide() {
        isUp = false
        if !Self.floats, !isBelow { forgetPanel() }
    }
}

/// Holds a panel in the keyboard's place.
private final class PanelHost: UIInputView {
    var height: CGFloat = 0 {
        didSet { if height != oldValue { invalidateIntrinsicContentSize() } }
    }
    private let controller: UIHostingController<AnyView>

    init(content: AnyView) {
        controller = UIHostingController(rootView: content)
        super.init(frame: CGRect(x: 0, y: 0, width: 0, height: Keyboard.height), inputViewStyle: .default)
        allowsSelfSizing = true
        controller.view.backgroundColor = .clear
        controller.view.translatesAutoresizingMaskIntoConstraints = false
        addSubview(controller.view)
        NSLayoutConstraint.activate([
            controller.view.topAnchor.constraint(equalTo: topAnchor), controller.view.bottomAnchor.constraint(equalTo: bottomAnchor),
            controller.view.leadingAnchor.constraint(equalTo: leadingAnchor), controller.view.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override var intrinsicContentSize: CGSize { CGSize(width: UIView.noIntrinsicMetric, height: height) }
}
