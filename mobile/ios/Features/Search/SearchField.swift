import SwiftUI

/// Where the user types a search. It is UIKit's field: the keyboard comes up together with the
/// page, and deleting in an empty field is told, to take away the last filter before it.
struct SearchField: UIViewRepresentable {
    @Binding var text: String
    @Binding var isEditing: Bool
    var prompt: String
    var onDeleteInEmpty: () -> Void
    var onSubmit: () -> Void

    func makeUIView(context: Context) -> Field {
        let field = Field()
        field.delegate = context.coordinator
        field.addTarget(context.coordinator, action: #selector(Coordinator.changed), for: .editingChanged)
        field.font = UIFontMetrics(forTextStyle: .body).scaledFont(for: .systemFont(ofSize: 17))
        field.adjustsFontForContentSizeCategory = true
        field.textColor = UIColor(.ink)
        field.returnKeyType = .search
        field.autocapitalizationType = .none
        field.autocorrectionType = .no
        field.spellCheckingType = .no
        field.smartQuotesType = .no
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return field
    }

    func updateUIView(_ field: Field, context: Context) {
        context.coordinator.parent = self
        if context.coordinator.known != text {
            context.coordinator.known = text
            field.text = text
        }
        if field.attributedPlaceholder?.string != prompt {
            field.attributedPlaceholder = NSAttributedString(string: prompt, attributes: [.foregroundColor: UIColor(.ink3)])
            field.accessibilityLabel = String(localized: "搜索邮件、联系人、附件")
        }
        field.onDeleteInEmpty = onDeleteInEmpty
        field.wantsEditing = isEditing
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: Field, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 160, height: uiView.intrinsicContentSize.height)
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: SearchField
        /// The text both sides agree on.
        var known = ""

        init(_ parent: SearchField) { self.parent = parent }

        @objc func changed(_ field: UITextField) {
            // Letters still being turned into Chinese or Japanese are not the word yet.
            guard field.markedTextRange == nil else { return }
            known = field.text ?? ""
            if parent.text != known { parent.text = known }
        }

        func textFieldDidBeginEditing(_ field: UITextField) { if !parent.isEditing { parent.isEditing = true } }

        func textFieldDidEndEditing(_ field: UITextField) {
            changed(field)
            if parent.isEditing { parent.isEditing = false }
        }

        func textFieldShouldReturn(_ field: UITextField) -> Bool {
            parent.onSubmit()
            return true
        }
    }

    final class Field: UITextField {
        var onDeleteInEmpty: (() -> Void)?
        var wantsEditing = false { didSet { if wantsEditing != oldValue { follow() } } }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            follow()
        }

        override func deleteBackward() {
            let wasEmpty = (text ?? "").isEmpty
            super.deleteBackward()
            if wasEmpty { onDeleteInEmpty?() }
        }

        /// The wish comes in the middle of an update of the views. Taking or leaving the keyboard
        /// asks the views around the field, which cannot answer until that update is over.
        private func follow() {
            DispatchQueue.main.async { [weak self] in
                guard let self, window != nil, wantsEditing != isFirstResponder else { return }
                if wantsEditing { becomeFirstResponder() } else { resignFirstResponder() }
            }
        }
    }
}

extension UIApplication {
    /// Puts the keyboard away right now, before another page comes: a page that is covered while
    /// the keyboard is up gets it back when it returns.
    func endEditing() { sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil) }
}

/// A field in a glass capsule and a round button beside it, above the keyboard or at the
/// bottom of the screen.
///
/// The two are not in a `GlassEffectContainer`: around a field, that takes the touches meant for
/// its other shapes.
struct FieldBar<Field: View, Trailing: View>: View {
    /// The keyboard is up.
    var isRaised: Bool
    @ViewBuilder var field: Field
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(spacing: 10) {
            HStack(spacing: 9) { field }
                .padding(.horizontal, 16)
                .frame(maxWidth: .infinity, minHeight: 48)
                .glassEffect(.regular.interactive(), in: .capsule)
            trailing
        }
        .padding(.horizontal, 20)
        .padding(.top, 10)
        .atBottomEdge(isRaised: isRaised)
    }
}
