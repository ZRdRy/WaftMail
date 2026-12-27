import SwiftUI
import UIKit

/// A field of one line whose keyboard gives way to the panels, as the text's does.
struct ComposeField: UIViewRepresentable {
    var model: ComposeModel
    var field: ComposeModel.Field
    @Binding var text: String
    var label: String
    var prompt = ""
    var weight = UIFont.Weight.regular
    /// Takes the keyboard as soon as it is on screen.
    var startsAtOnce = false
    /// After every change. `isChoosing`: the letters are still being chosen, as in Chinese.
    var onChange: (_ text: String, _ isChoosing: Bool) -> Void = { _, _ in }
    var onReturn: () -> Void = {}
    var onDeleteInEmpty: () -> Void = {}
    /// Returns whether it took the pasted text.
    var onPaste: (String) -> Bool = { _ in false }
    @ScaledMetric private var scale: CGFloat = 1

    func makeUIView(context: Context) -> PanelTextField {
        let view = PanelTextField()
        view.keyboard = model.keyboard
        view.startsAtOnce = startsAtOnce
        view.delegate = context.coordinator
        view.addTarget(context.coordinator, action: #selector(Coordinator.textChanged(_:)), for: .editingChanged)
        view.setContentHuggingPriority(.defaultLow, for: .horizontal)
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.textColor = UIColor(Color.ink)
        view.tintColor = UIColor(Color.brand)
        view.accessibilityLabel = label
        view.returnKeyType = field == .ask ? .go : .next
        view.enablesReturnKeyAutomatically = field == .ask
        if ComposeModel.Field.people.contains(field) {
            view.keyboardType = .emailAddress
            view.autocapitalizationType = .none
            view.autocorrectionType = .no
            view.spellCheckingType = .no
        }
        // The shortcuts above the keyboard would push the tools up.
        view.inputAssistantItem.leadingBarButtonGroups = []
        view.inputAssistantItem.trailingBarButtonGroups = []
        model.register(view, as: field)
        return view
    }

    func updateUIView(_ view: PanelTextField, context: Context) {
        context.coordinator.owner = self
        view.onDeleteInEmpty = onDeleteInEmpty
        view.onPaste = onPaste
        let font = UIFont.systemFont(ofSize: 16.5 * scale, weight: weight)
        if view.font != font { view.font = font }
        view.attributedPlaceholder = NSAttributedString(string: prompt, attributes: [
            .foregroundColor: UIColor(Color.ink3), .font: UIFont.systemFont(ofSize: 16.5 * scale),
        ])
        if view.markedTextRange == nil, view.text != text { view.text = text }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: PanelTextField, context: Context) -> CGSize? {
        CGSize(width: proposal.replacingUnspecifiedDimensions().width, height: (24 * scale).rounded())
    }

    func makeCoordinator() -> Coordinator { Coordinator(owner: self) }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var owner: ComposeField

        init(owner: ComposeField) { self.owner = owner }

        @objc func textChanged(_ view: UITextField) {
            let text = view.text ?? ""
            owner.text = text
            owner.onChange(text, view.markedTextRange != nil)
        }

        func textFieldDidBeginEditing(_ view: UITextField) {
            owner.model.didFocus(owner.field)
            owner.onChange(view.text ?? "", false)
        }

        func textFieldDidEndEditing(_ view: UITextField) { owner.model.didBlur(owner.field) }

        func textFieldShouldReturn(_ view: UITextField) -> Bool {
            owner.onReturn()
            return false
        }

        func textField(_ view: UITextField, shouldChangeCharactersIn range: NSRange, replacementString text: String) -> Bool {
            // Typing with a hardware keyboard while a panel is open.
            owner.model.keyboard.showKeyboard()
            return true
        }
    }
}

final class PanelTextField: UITextField {
    var keyboard: Keyboard?
    var startsAtOnce = false
    var onDeleteInEmpty: () -> Void = {}
    var onPaste: (String) -> Bool = { _ in false }

    override init(frame: CGRect) {
        super.init(frame: frame)
        addGestureRecognizer(KeyboardTap { [weak self] in self?.keyboard?.showKeyboard() })
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard startsAtOnce, window != nil else { return }
        startsAtOnce = false
        DispatchQueue.main.async { self.becomeFirstResponder() }
    }

    override var inputView: UIView? {
        get { keyboard?.inputView }
        set {}
    }

    override func deleteBackward() {
        if text?.isEmpty != false { onDeleteInEmpty() }
        super.deleteBackward()
    }

    override func paste(_ sender: Any?) {
        if let text = UIPasteboard.general.string, onPaste(text) { return }
        super.paste(sender)
    }
}

/// Notices a tap on something that is typed in, without taking it away from it.
final class KeyboardTap: UITapGestureRecognizer, UIGestureRecognizerDelegate {
    private let run: () -> Void

    init(_ run: @escaping () -> Void) {
        self.run = run
        super.init(target: nil, action: nil)
        addTarget(self, action: #selector(didTap))
        cancelsTouchesInView = false
        delegate = self
    }

    @objc private func didTap() { run() }

    func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}
