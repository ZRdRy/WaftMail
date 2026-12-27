import Observation
import UIKit

/// The message's text while it is written: the text view, the formats at the caret, and undo. The
/// text view holds the text; `text` reads it out.
@Observable
final class Editor: NSObject {
    /// What is on at the caret or in the whole selection.
    struct Formats: Equatable {
        var looks: RichLooks = []
        var line = LineStyle()
    }

    private(set) var formats = Formats()
    /// Nothing to see in the text.
    private(set) var isBlank = true
    /// Not even an empty list entry: the placeholder may stand here.
    private(set) var isEmpty = true
    private(set) var isFocused = false
    /// Where the text ends, while something else writes into it.
    private(set) var end = CGPoint.zero
    /// While something else writes into the text.
    var isLocked = false {
        didSet { if isLocked != oldValue { view.isEditable = !isLocked } }
    }

    @ObservationIgnored var onChange: () -> Void = {}
    @ObservationIgnored var onFocus: () -> Void = {}
    @ObservationIgnored var onBlur: () -> Void = {}
    /// Pictures that were pasted.
    @ObservationIgnored var onPictures: ([NSItemProvider]) -> Void = { _ in }
    @ObservationIgnored var onLinkRequest: () -> Void = {}
    @ObservationIgnored weak var keyboard: Keyboard?
    /// The original below the text goes along with undo.
    @ObservationIgnored var readOriginal: () -> KeptOriginal? = { nil }
    @ObservationIgnored var restoreOriginal: (KeptOriginal?) -> Void = { _ in }

    @ObservationIgnored let history = EditorHistory()
    @ObservationIgnored private(set) var style = EditorStyle()
    @ObservationIgnored private let zoom: CGFloat
    @ObservationIgnored private let isQuiet: Bool
    /// What the empty last line is. A line with text says so itself.
    @ObservationIgnored var tail = LineStyle()
    @ObservationIgnored var typingMarks: [RichMark] = []
    /// What changed since the lines were last dressed.
    @ObservationIgnored private var edited: NSRange?
    @ObservationIgnored private var isChanging = false

    @ObservationIgnored private(set) lazy var view: ComposeTextView = {
        let view = ComposeTextView(frame: .zero, textContainer: nil)
        view.setUp(self)
        view.textStorage.delegate = self
        style = currentStyle(of: view, width: view.bounds.width)
        view.registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitPreferredContentSizeCategory.self]) { [weak self] (view: ComposeTextView, _) in
            self?.restyle(width: view.bounds.width)
        }
        view.typingAttributes = typingAttributes
        history.read = { [unowned self] in snapshot }
        history.restore = { [unowned self] in restore($0) }
        return view
    }()

    /// `zoom` and `isQuiet` are for a text that is only shown, like a quoted mail.
    init(zoom: CGFloat = 1, isQuiet: Bool = false) {
        self.zoom = zoom
        self.isQuiet = isQuiet
        super.init()
    }

    // MARK: The text

    var storage: NSTextStorage { view.textStorage }

    var text: RichText { EditorText.read(storage, tail: tail) }

    /// Puts a text in without a way back, as when a message is opened.
    func load(_ text: RichText) {
        show(text, caret: nil)
        history.clear()
    }

    /// Changes the whole text in one step that can be undone.
    func replace(with text: RichText, caret: TextPlace? = nil) {
        history.willChange(.command, at: 0)
        show(text, caret: caret)
        changed()
    }

    func show(_ text: RichText, caret: TextPlace?) {
        change {
            let (attributed, tail) = EditorText.attributed(text, style)
            storage.setAttributedString(attributed)
            self.tail = tail
            edited = nil
        }
        view.selectedRange = NSRange(location: caret.map { location(of: $0) } ?? 0, length: 0)
        refresh()
    }

    /// Changes the text view's content behind the keyboard's back, and tells it so.
    func change(_ body: () -> Void) {
        isChanging = true
        view.inputDelegate?.selectionWillChange(view)
        view.inputDelegate?.textWillChange(view)
        body()
        view.inputDelegate?.textDidChange(view)
        view.inputDelegate?.selectionDidChange(view)
        isChanging = false
    }

    /// After any change to the text: its looks, its height, what the buttons show.
    func changed() {
        if let edited {
            repair()
            EditorText.dress(storage, edited, tail: tail, style, newMarks: typingMarks)
        }
        edited = nil
        refresh()
        onChange()
    }

    private func refresh() {
        let string = storage.string
        let isBlank = !string.unicodeScalars.contains { !CharacterSet.whitespacesAndNewlines.contains($0) }
        if self.isBlank != isBlank { self.isBlank = isBlank }
        let isEmpty = storage.length == 0 && LineFormat.body.isOn(tail)
        if self.isEmpty != isEmpty { self.isEmpty = isEmpty }
        updateFormats()
        view.invalidateIntrinsicContentSize()
        view.setNeedsLayout()
    }

    // MARK: Looks

    private func currentStyle(of view: UIView, width: CGFloat) -> EditorStyle {
        let traits = view.traitCollection
        return EditorStyle(
            scale: UIFontMetrics.default.scaledValue(for: 100, compatibleWith: traits) / 100 * zoom, width: width > 0 ? width : style.width,
            isDark: traits.userInterfaceStyle == .dark, isQuiet: isQuiet)
    }

    func didLayOut(width: CGFloat) {
        if width != style.width { restyle(width: width) }
        guard isLocked else { return }
        let caret = view.caretRect(for: view.endOfDocument)
        let end = CGPoint(x: caret.maxX, y: caret.midY - style.lift)
        if end != self.end, end.x.isFinite, end.y.isFinite { self.end = end }
    }

    private func restyle(width: CGFloat) {
        let new = currentStyle(of: view, width: width)
        guard new != style else { return }
        style = new
        view.superview?.setNeedsLayout()
        storage.enumerateAttribute(.attachment, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard let object = value as? EditorObject else { return }
            object.redraw(new)
            storage.edited(.editedAttributes, range: range, changeInLength: 0)
        }
        EditorText.dress(storage, NSRange(location: 0, length: storage.length), tail: tail, new)
        edited = nil
        updateFormats()
        view.invalidateIntrinsicContentSize()
    }

    var typingAttributes: [NSAttributedString.Key: Any] {
        let line = formats.line.kind.isText ? formats.line : LineStyle()
        return style.attributes(of: line, marks: typingMarks, paragraph: style.paragraph(of: line, after: nil, before: nil))
    }

    // MARK: Lines

    func lineStyles() -> [(range: NSRange, style: LineStyle)] {
        EditorText.lineRanges(in: storage.string as NSString).map { ($0, EditorText.lineStyle(of: $0, in: storage, tail: tail)) }
    }

    /// The lines the selection touches.
    func selectedLines(in lines: [(range: NSRange, style: LineStyle)]) -> Range<Int> {
        let selection = view.selectedRange
        let first = lines.firstIndex { NSMaxRange($0.range) >= selection.location } ?? 0
        let last = lines.lastIndex { $0.range.location < max(NSMaxRange(selection), selection.location + 1) } ?? first
        return first..<max(first, last) + 1
    }

    private func lineRange(at location: Int) -> NSRange {
        let string = storage.string as NSString
        let before = string.range(of: "\n", options: [.literal, .backwards], range: NSRange(location: 0, length: min(location, string.length))).location
        let start = before == NSNotFound ? 0 : before + 1
        let end = string.range(of: "\n", options: .literal, range: NSRange(location: start, length: string.length - start)).location
        return NSRange(location: start, length: (end == NSNotFound ? string.length : end) - start)
    }

    func lineStyle(at location: Int) -> LineStyle { EditorText.lineStyle(of: lineRange(at: location), in: storage, tail: tail) }

    func isEmptyLine(at location: Int) -> Bool { lineRange(at: location).length == 0 }

    func location(of place: TextPlace) -> Int {
        let ranges = EditorText.lineRanges(in: storage.string as NSString)
        let range = ranges[min(place.line, ranges.count - 1)]
        return min(range.location + place.offset, NSMaxRange(range))
    }

    func place(at location: Int) -> TextPlace {
        let ranges = EditorText.lineRanges(in: storage.string as NSString)
        let line = ranges.lastIndex { $0.location <= location } ?? 0
        return TextPlace(line: line, offset: location - ranges[line].location)
    }

    /// Gives lines new styles, without touching their text.
    func setStyles(_ styles: [LineStyle], for lines: [(range: NSRange, style: LineStyle)]) {
        change {
            storage.beginEditing()
            for (line, style) in zip(lines, styles) where line.style != style {
                let end = min(storage.length, NSMaxRange(line.range) + 1)
                let range = NSRange(location: line.range.location, length: end - line.range.location)
                storage.addAttribute(.line, value: LineBox(style), range: range)
                noteEdit(range)
            }
            storage.endEditing()
        }
        if let last = lines.last, last.range.length == 0, let style = styles.last {
            tail = style
            noteEdit(last.range)
        }
    }

    // MARK: Undo

    private var snapshot: EditorHistory.State {
        EditorHistory.State(
            text: NSAttributedString(attributedString: storage), tail: tail, selection: view.selectedRange, original: readOriginal())
    }

    private func restore(_ state: EditorHistory.State) {
        change {
            storage.setAttributedString(state.text)
            tail = state.tail
        }
        // The text size or the appearance may have changed since.
        edited = NSRange(location: 0, length: storage.length)
        view.selectedRange = state.selection
        restoreOriginal(state.original)
        changed()
    }

    // MARK: Formats at the caret

    /// The marks typing goes on with: those of the letter before, but a link ends where it ends.
    private func marksAtCaret() -> [RichMark] {
        let selection = view.selectedRange
        let line = lineRange(at: selection.location)
        guard line.length > 0, selection.location <= storage.length else { return typingMarks.withoutLink() }
        func marks(at location: Int) -> [RichMark] { (storage.attribute(.marks, at: location, effectiveRange: nil) as? MarksBox)?.marks ?? [] }
        guard selection.location > line.location else { return marks(at: line.location).withoutLink() }
        let before = marks(at: selection.location - 1)
        let isInside = selection.location < NSMaxRange(line) && marks(at: selection.location).link == before.link
        return isInside ? before : before.withoutLink()
    }

    func updateFormats(keepingMarks: Bool = false) {
        let selection = view.selectedRange
        guard view.markedTextRange == nil, selection.location != NSNotFound, NSMaxRange(selection) <= storage.length else { return }
        if !keepingMarks { typingMarks = marksAtCaret() }
        var new = Formats(looks: typingMarks.looks, line: lineStyle(at: selection.location))
        if selection.length > 0 {
            var shared: RichLooks = [.bold, .italic, .underline, .strike, .code]
            storage.enumerateAttribute(.marks, in: selection) { value, range, _ in
                if (storage.string as NSString).substring(with: range) != "\n" { shared.formIntersection((value as? MarksBox)?.marks.looks ?? []) }
            }
            new.looks = shared
        }
        if new != formats { formats = new }
        view.typingAttributes = typingAttributes
    }

    func willCompose() { history.willChange(.typing, at: view.selectedRange.location) }

    /// A tap into the text goes back from a panel to the keyboard. Formats are for the words that
    /// get selected, so their panel only gives way when nothing is.
    func didTap() {
        guard let keyboard, let panel = keyboard.panel else { return }
        guard panel == .format else { return keyboard.showKeyboard() }
        Task {
            try? await Task.sleep(for: .milliseconds(280))
            if keyboard.panel == .format, view.selectedRange.length == 0 { keyboard.showKeyboard() }
        }
    }

    func focus(atEnd: Bool? = nil) {
        if let atEnd { view.selectedRange = NSRange(location: atEnd ? storage.length : 0, length: 0) }
        view.becomeFirstResponder()
    }
}

// MARK: - What the text view reports

extension Editor: UITextViewDelegate, NSTextStorageDelegate {
    func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
        if isLocked { return false }
        // Typing with a hardware keyboard while a panel is open.
        keyboard?.showKeyboard()
        // Letters that are still being chosen, as in Chinese, go in as the system wants them.
        if textView.markedTextRange != nil { return true }
        if text == "\n" {
            splitLine(range)
            return false
        }
        if text.unicodeScalars.contains(where: { $0 == "\n" || $0 == "\r" || $0 == "\u{2029}" }) {
            insert(RichText(plain: HTMLText.replacing(text, ["\u{2029}": "\n"])), at: range)
            return false
        }
        if !text.isEmpty, !lineStyle(at: range.location).kind.isText {
            insert(RichText(plain: text), at: range)
            return false
        }
        history.willChange(text.isEmpty ? .deleting : .typing, at: range.location)
        if !text.isEmpty { textView.typingAttributes = typingAttributes }
        return true
    }

    func textViewDidChange(_ textView: UITextView) {
        // While letters are being chosen, the text belongs to the keyboard.
        guard textView.markedTextRange == nil else { return refresh() }
        history.didChange(to: textView.selectedRange.location)
        changed()
    }

    func textViewDidChangeSelection(_ textView: UITextView) {
        guard !isChanging, textView.markedTextRange == nil else { return }
        updateFormats()
    }

    func textViewDidBeginEditing(_ textView: UITextView) {
        isFocused = true
        updateFormats()
        onFocus()
    }

    func textViewDidEndEditing(_ textView: UITextView) {
        isFocused = false
        history.pause()
        if edited != nil { changed() }
        onBlur()
    }

    func textView(_ textView: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
        guard range.length > 0, !isLocked, !formats.line.isCode else { return nil }
        return UIMenu(children: formatMenu(for: range) + suggestedActions)
    }

    nonisolated func textStorage(
        _ textStorage: NSTextStorage, didProcessEditing editedMask: NSTextStorage.EditActions, range editedRange: NSRange, changeInLength delta: Int
    ) {
        guard editedMask.contains(.editedCharacters) else { return }
        MainActor.assumeIsolated {
            // What was noted before moves along with the text in front of it.
            if let old = edited, old.location >= editedRange.location + max(0, editedRange.length - delta) {
                edited = NSRange(location: old.location + delta, length: old.length)
            }
            noteEdit(editedRange)
        }
    }

    func noteEdit(_ range: NSRange) {
        let all = NSRange(location: 0, length: storage.length)
        let new = edited.map { NSUnionRange($0, range) } ?? range
        edited = NSRange(location: min(new.location, all.length), length: max(0, min(NSMaxRange(new), all.length) - min(new.location, all.length)))
    }
}
