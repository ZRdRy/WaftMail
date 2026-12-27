import UIKit
import UniformTypeIdentifiers

/// The text view a message is written in. It grows with its text; the page around it scrolls.
final class ComposeTextView: UITextView {
    weak var editor: Editor?
    private let decorations = EditorDecorations()
    private var wordsDrop: WordsDrop?

    func setUp(_ editor: Editor) {
        self.editor = editor
        delegate = editor
        isScrollEnabled = false
        backgroundColor = .clear
        textContainerInset = .zero
        textContainer.lineFragmentPadding = 0
        textContainer.widthTracksTextView = true
        clipsToBounds = false
        adjustsFontForContentSizeCategory = false
        // Suggested words would stand in the text before anybody chose them, and be saved with it.
        inlinePredictionType = .no
        writingToolsBehavior = .complete
        allowedWritingToolsResultOptions = .plainText
        if let drop = textDropInteraction { removeInteraction(drop) }
        wordsDrop = WordsDrop(self)
        accessibilityLabel = String(localized: "正文")
        addGestureRecognizer(KeyboardTap { [weak editor] in editor?.didTap() })
        decorations.layer.zPosition = -1
        insertSubview(decorations, at: 0)
    }

    // MARK: Keyboard

    override var inputView: UIView? {
        get { editor?.keyboard?.inputView }
        set {}
    }

    override var undoManager: UndoManager? { editor?.history.manager ?? super.undoManager }

    override var keyCommands: [UIKeyCommand]? {
        [
            UIKeyCommand(title: String(localized: "粗体"), action: #selector(toggleBoldface(_:)), input: "b", modifierFlags: .command),
            UIKeyCommand(title: String(localized: "斜体"), action: #selector(toggleItalics(_:)), input: "i", modifierFlags: .command),
            UIKeyCommand(title: String(localized: "下划线"), action: #selector(toggleUnderline(_:)), input: "u", modifierFlags: .command),
            UIKeyCommand(title: String(localized: "删除线"), action: #selector(toggleStrike), input: "x", modifierFlags: [.command, .shift]),
        ]
    }

    override func toggleBoldface(_ sender: Any?) { editor?.toggle(.bold) }
    override func toggleItalics(_ sender: Any?) { editor?.toggle(.italic) }
    override func toggleUnderline(_ sender: Any?) { editor?.toggle(.underline) }
    @objc func toggleStrike() { editor?.toggle(.strike) }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        switch action {
        case #selector(toggleBoldface(_:)), #selector(toggleItalics(_:)), #selector(toggleUnderline(_:)), #selector(toggleStrike):
            // They have a place of their own in the menu.
            return sender is UIKeyCommand
        case #selector(paste(_:)):
            return isEditable && (UIPasteboard.general.hasStrings || UIPasteboard.general.hasImages || UIPasteboard.general.hasURLs)
        default:
            return super.canPerformAction(action, withSender: sender)
        }
    }

    /// The keyboard asks before it types. Dictation and others may not, so they are asked here.
    override func insertText(_ text: String) {
        if editor?.textView(self, shouldChangeTextIn: selectedRange, replacementText: text) != false { super.insertText(text) }
    }

    override func replace(_ range: UITextRange, withText text: String) {
        let start = offset(from: beginningOfDocument, to: range.start)
        let place = NSRange(location: start, length: offset(from: range.start, to: range.end))
        if editor?.textView(self, shouldChangeTextIn: place, replacementText: text) != false { super.replace(range, withText: text) }
    }

    override func deleteBackward() {
        if editor?.leaveFormatOnDelete() != true { super.deleteBackward() }
    }

    override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        if markedTextRange == nil { editor?.willCompose() }
        super.setMarkedText(markedText, selectedRange: selectedRange)
    }

    // MARK: Copying and pasting

    override func copy(_ sender: Any?) { editor?.copySelection() }

    override func cut(_ sender: Any?) {
        editor?.copySelection()
        editor?.deleteSelection()
    }

    override func paste(_ sender: Any?) { editor?.paste(.general) }
    override func pasteAndMatchStyle(_ sender: Any?) { editor?.paste(.general, isPlain: true) }

    // MARK: Drawing

    /// As high as the letters, not as the whole line, and in its place in an empty list entry.
    override func caretRect(for position: UITextPosition) -> CGRect {
        var rect = super.caretRect(for: position)
        guard let editor, rect.height > 0, rect.height.isFinite else { return rect }
        let offset = offset(from: beginningOfDocument, to: position)
        let line = editor.lineStyle(at: offset)
        guard line.kind.isText else { return rect }
        let height = min(rect.height, editor.style.font(of: line).lineHeight * 1.06)
        rect.origin.y = rect.maxY + editor.style.lift - (editor.style.lineHeight(of: line) + height) / 2
        rect.size.height = height
        if editor.isEmptyLine(at: offset) { rect.origin.x = editor.style.indent(of: line) }
        return rect
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if bounds.width > 0 { editor?.didLayOut(width: bounds.width) }
        decorate()
    }

    /// The page asks the view around this one for its height.
    override func invalidateIntrinsicContentSize() {
        super.invalidateIntrinsicContentSize()
        superview?.invalidateIntrinsicContentSize()
    }

    func decorate() {
        guard let editor, bounds.width > 0 else { return }
        decorations.frame = CGRect(origin: CGPoint(x: 0, y: editor.style.lift), size: bounds.size)
        decorations.show(laidOutLines(), editor.style, width: bounds.width)
    }

    /// The lines with a decoration need their place; laying out the others is cheap.
    private func laidOutLines() -> [EditorDecorations.Line] {
        guard let editor, let layout = textLayoutManager, let content = layout.textContentManager else { return [] }
        let styles = editor.lineStyles()
        guard styles.contains(where: { !$0.style.boxes.isEmpty || $0.style.kind == .rule }) else { return [] }
        var lines: [EditorDecorations.Line] = []
        var index = 0
        layout.enumerateTextLayoutFragments(from: content.documentRange.location, options: [.ensuresLayout, .ensuresExtraLineFragment]) { fragment in
            let start = content.offset(from: content.documentRange.location, to: fragment.rangeInElement.location)
            while index < styles.count, styles[index].range.location < start { index += 1 }
            guard index < styles.count else { return false }
            let rows = fragment.textLineFragments
            let origin = fragment.layoutFragmentFrame.origin
            // An empty last line is an extra row of the line before it.
            let hasExtra = rows.count > 1 && rows[rows.count - 1].characterRange.length == 0 && index + 1 < styles.count
            let own = hasExtra ? rows.dropLast() : rows[...]
            if let first = own.first, let last = own.last { lines.append(line(styles[index].style, first, last, origin)) }
            index += 1
            if hasExtra, let extra = rows.last, index < styles.count { lines.append(line(styles[index].style, extra, extra, origin)) }
            return true
        }
        if styles.count == 1, styles[0].range.length == 0, lines.isEmpty {
            let height = editor.style.lineHeight(of: styles[0].style)
            lines = [EditorDecorations.Line(style: styles[0].style, top: 0, bottom: height, middle: height / 2)]
        }
        return lines
    }

    private func line(
        _ style: LineStyle, _ first: NSTextLineFragment, _ last: NSTextLineFragment, _ origin: CGPoint
    ) -> EditorDecorations.Line {
        let top = origin.y + first.typographicBounds.minY
        return EditorDecorations.Line(
            style: style, top: top, bottom: origin.y + last.typographicBounds.maxY, middle: top + first.typographicBounds.height / 2)
    }
}
