import SwiftUI

/// The message's text on the page. The text view belongs to the message, so it comes back as it
/// was left when the page is opened again.
struct EditorView: UIViewRepresentable {
    var editor: Editor

    func makeUIView(context: Context) -> EditorHost { EditorHost(editor) }

    func updateUIView(_ view: EditorHost, context: Context) {}

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: EditorHost, context: Context) -> CGSize? {
        guard let width = proposal.width, width > 0, width.isFinite else { return nil }
        let height = editor.view.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        return CGSize(width: width, height: ceil(max(height, editor.style.lineHeight(of: LineStyle()))))
    }
}

/// Holds the text view a little above its place, so that the letters are in the middle of their lines.
final class EditorHost: UIView {
    private let editor: Editor

    init(_ editor: Editor) {
        self.editor = editor
        super.init(frame: .zero)
        addSubview(editor.view)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override func layoutSubviews() {
        super.layoutSubviews()
        if editor.view.superview === self { editor.view.frame = bounds.offsetBy(dx: 0, dy: -editor.style.lift) }
    }
}

extension UIView {
    /// The scroll view around it.
    var enclosingScrollView: UIScrollView? {
        var view = superview
        while let current = view {
            if let scroll = current as? UIScrollView, !(current is UITextView) { return scroll }
            view = current.superview
        }
        return nil
    }
}

extension UIView {
    /// Scrolls the page so that a part of the view can be seen, with some room around it.
    func reveal(_ rect: CGRect, margin: CGFloat = 18, animated: Bool = true) {
        guard window != nil, let scroll = enclosingScrollView, rect.origin.y.isFinite, rect.height.isFinite else { return }
        let page = CGRect(origin: .zero, size: scroll.contentSize)
        scroll.scrollRectToVisible(convert(rect, to: scroll).insetBy(dx: 0, dy: -margin).intersection(page), animated: animated)
    }
}

extension Editor {
    /// Keeps the caret in view, once the page has made room for a change.
    func follow() {
        Task {
            try? await Task.sleep(for: .milliseconds(30))
            guard isFocused, let position = view.selectedTextRange?.end else { return }
            view.reveal(view.caretRect(for: position), animated: !UIAccessibility.isReduceMotionEnabled)
        }
    }

    /// Keeps the end in view while something is written there.
    func followEnd() { view.reveal(view.caretRect(for: view.endOfDocument), margin: 60) }
}
