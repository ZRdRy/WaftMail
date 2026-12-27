import UIKit
import UniformTypeIdentifiers

/// What the buttons, the return and backspace keys, and the clipboard do to the text.
extension Editor {
    // MARK: Words

    func toggle(_ look: RichLooks) {
        guard !isLocked, !formats.line.isCode else { return }
        let isOn = formats.looks.contains(look)
        let mark: RichMark = switch look {
        case .bold: .bold
        case .italic: .italic
        case .underline: .underline
        default: .strike
        }
        guard view.selectedRange.length > 0 else {
            typingMarks = isOn ? typingMarks.removing(look) : typingMarks.adding(mark)
            updateFormats(keepingMarks: true)
            return
        }
        changeMarks(in: view.selectedRange) { isOn ? $0.removing(look) : $0.adding(mark) }
    }

    /// Makes the selected words a link, or an ordinary text again.
    func setLink(_ address: String?) {
        changeMarks(in: linkRange) { marks in
            address.map { marks.withoutLink().adding(.link($0)) } ?? marks.withoutLink()
        }
    }

    var selectedLink: String? { typingMarks.link ?? marks(in: view.selectedRange).compactMap(\.link).first }

    private func marks(in range: NSRange) -> [[RichMark]] {
        var found: [[RichMark]] = []
        storage.enumerateAttribute(.marks, in: range) { value, _, _ in found.append((value as? MarksBox)?.marks ?? []) }
        return found
    }

    /// The selection, or the whole link the caret stands in.
    private var linkRange: NSRange {
        let selection = view.selectedRange
        guard selection.length == 0, let link = typingMarks.link, storage.length > 0 else { return selection }
        var range = selection
        func isLink(at location: Int) -> Bool {
            storage.length > location && location >= 0 && (storage.attribute(.marks, at: location, effectiveRange: nil) as? MarksBox)?.marks.link == link
        }
        while isLink(at: range.location - 1) { range = NSRange(location: range.location - 1, length: range.length + 1) }
        while isLink(at: NSMaxRange(range)) { range.length += 1 }
        return range
    }

    private func changeMarks(in range: NSRange, _ change: ([RichMark]) -> [RichMark]) {
        guard range.length > 0 else { return }
        history.willChange(.command, at: range.location)
        self.change {
            storage.beginEditing()
            storage.enumerateAttribute(.marks, in: range) { value, range, _ in
                storage.addAttribute(.marks, value: MarksBox(change((value as? MarksBox)?.marks ?? [])), range: range)
            }
            storage.endEditing()
        }
        noteEdit(range)
        view.selectedRange = range
        changed()
    }

    // MARK: Lines

    func toggle(_ format: LineFormat) {
        guard !isLocked else { return }
        history.willChange(.command, at: view.selectedRange.location)
        let lines = lineStyles()
        let selected = selectedLines(in: lines)
        if format == .code, !selected.allSatisfy({ lines[$0].style.isCode }) {
            // Code has no bold words or links.
            let start = lines[selected.lowerBound].range.location
            let range = NSRange(location: start, length: NSMaxRange(lines[selected.upperBound - 1].range) - start)
            change { storage.addAttribute(.marks, value: MarksBox([]), range: range) }
            typingMarks = []
        }
        setStyles(format.toggled(in: lines.map(\.style), selected), for: lines)
        changed()
    }

    /// A line across the page at the caret, with an empty line under it to go on.
    func insertRule() {
        guard !isLocked else { return }
        let rule = RichLine(style: LineStyle(kind: .rule, tag: RichTag(open: "<hr>", close: ""), filler: .none))
        insert(RichText(lines: [rule, RichLine()]), at: view.selectedRange)
    }

    /// Puts text at the caret or over the selection, as one step. `asLines`: it does not go on in
    /// the line it is put into, and nothing goes on in its last one.
    func insert(_ new: RichText, at range: NSRange? = nil, asLines: Bool = false) {
        let range = range ?? view.selectedRange
        history.willChange(.command, at: range.location)
        var text = text
        let places = place(at: range.location)..<place(at: NSMaxRange(range))
        let end = asLines ? text.replace(places, withLines: new) : text.replace(places, with: new)
        show(text, caret: end)
        changed()
    }

    func splitLine(_ range: NSRange) {
        let lines = lineStyles()
        let first = lines.lastIndex { $0.range.location <= range.location } ?? 0
        let last = lines.lastIndex { $0.range.location <= NSMaxRange(range) } ?? first
        let line = lines[first]
        guard line.style.kind.isText, lines[last].style.kind.isText else { return insert(RichText(lines: [RichLine(), RichLine()]), at: range) }
        history.willChange(.command, at: range.location)
        let marks = typingMarks.withoutLink()
        var styles = lines.map(\.style)
        if range.length == 0, line.range.length == 0, LineFormat.leavesOnReturn(line.style, next: last + 1 < lines.count ? styles[last + 1] : nil) {
            styles[first] = line.style.isCode || line.style.list != nil ? line.style.withoutBlock : line.style.withoutInnermostQuote
            setStyles(LineFormat.separated(styles), for: lines)
        } else {
            let parts = LineFormat.split(
                line.style, isUpperEmpty: range.location == line.range.location, isLowerEmpty: NSMaxRange(range) == NSMaxRange(lines[last].range))
            let paragraph = style.paragraph(of: parts.upper, after: nil, before: nil)
            change {
                let isLast = NSMaxRange(range) == storage.length
                storage.replaceCharacters(
                    in: range, with: NSAttributedString(string: "\n", attributes: style.attributes(of: parts.upper, marks: [], paragraph: paragraph)))
                if isLast { tail = parts.lower }
            }
            styles.replaceSubrange(first...last, with: [parts.upper, parts.lower])
            let now = lineStyles()
            for index in [first, first + 1] { noteEdit(now[index].range) }
            setStyles(LineFormat.separated(styles), for: now)
            view.selectedRange = NSRange(location: range.location + 1, length: 0)
        }
        changed()
        typingMarks = formats.line.isCode ? [] : marks
        updateFormats(keepingMarks: true)
    }

    /// Backspace at the beginning of a list entry, a quote or a heading makes it ordinary text
    /// first, and only then joins it with the line above.
    func leaveFormatOnDelete() -> Bool {
        guard !isLocked, view.markedTextRange == nil, view.selectedRange.length == 0 else { return false }
        let lines = lineStyles()
        let caret = view.selectedRange.location
        guard let index = lines.lastIndex(where: { $0.range.location <= caret }), lines[index].range.location == caret else {
            return false
        }
        let line = lines[index].style
        let previous = index > 0 ? lines[index - 1].style : nil
        let item = line.boxes.last { $0.kind == .item }
        let isFirstOfItem = item.map { item in previous?.boxes.contains { $0.id == item.id } != true } ?? false
        if let previous, !previous.kind.isText, line.kind.isText {
            // The line or picture above goes as a whole.
            let start = lines[index - 1].range.location
            deleteRange(NSRange(location: start, length: lines[index].range.location - start))
            return true
        }
        guard let changed = LineFormat.outdented(line, isFirstOfItem: isFirstOfItem) else { return false }
        history.willChange(.command, at: view.selectedRange.location)
        var styles = lines.map(\.style)
        styles[index] = changed
        setStyles(LineFormat.separated(styles), for: lines)
        self.changed()
        return true
    }

    func deleteSelection() { if view.selectedRange.length > 0 { deleteRange(view.selectedRange) } }

    private func deleteRange(_ range: NSRange) {
        history.willChange(.command, at: range.location)
        var text = text
        let end = text.replace(place(at: range.location)..<place(at: NSMaxRange(range)), with: RichText())
        show(text, caret: end)
        changed()
    }

    /// After a deletion that joined text with an object, or left a line without its object: each
    /// stands in a line of its own again.
    func repair() {
        let lines = lineStyles()
        let isBroken = lines.contains { line in
            var objects = 0
            storage.enumerateAttribute(.attachment, in: line.range) { value, _, _ in
                if let object = value as? EditorObject, object.kind != .inline { objects += 1 }
            }
            return line.style.kind.isText ? objects > 0 : objects != 1 || line.range.length != 1
        }
        guard isBroken else { return }
        var text = RichText()
        var caret: TextPlace?
        let position = view.selectedRange.location
        for line in lines {
            let base = line.style.kind.isText ? line.style : LineStyle(boxes: line.style.boxes.filter { $0.kind == .plain || $0.kind == .quote })
            var start = line.range.location
            func add(until end: Int) {
                if position >= start, position <= end { caret = TextPlace(line: text.lines.count, offset: position - start) }
                text.lines.append(RichLine(style: base, spans: EditorText.spans(in: storage, NSRange(location: start, length: end - start))))
            }
            storage.enumerateAttribute(.attachment, in: line.range) { value, range, _ in
                guard let object = value as? EditorObject, object.kind != .inline else { return }
                if range.location > start { add(until: range.location) }
                let kind: LineStyle.Kind = object.kind == .rule ? .rule : .island
                let boxes = base.isCode ? base.boxes.dropLast() : base.boxes
                text.lines.append(RichLine(style: LineStyle(kind: kind, boxes: boxes, tag: RichTag(open: object.html, close: ""), filler: .none)))
                start = NSMaxRange(range)
            }
            if start < NSMaxRange(line.range) || start == line.range.location { add(until: NSMaxRange(line.range)) }
        }
        show(text, caret: caret ?? TextPlace(line: text.lines.count - 1, offset: 0))
    }

    /// Takes words to another place in the text, as one step.
    func move(_ range: NSRange, to location: Int) {
        guard !isLocked, range.length > 0, location < range.location || location > NSMaxRange(range) else { return }
        history.willChange(.command, at: range.location)
        let words = part(range), target = place(at: location)
        let source = place(at: range.location)..<place(at: NSMaxRange(range))
        var text = text
        // First what comes later in the text: the other place stays where it is.
        if location < range.location {
            _ = text.replace(source, with: RichText())
            let end = text.replace(target..<target, with: words)
            show(text, caret: end)
        } else {
            _ = text.replace(target..<target, with: words)
            _ = text.replace(source, with: RichText())
            show(text, caret: nil)
            view.selectedRange = NSRange(location: min(location, storage.length), length: 0)
        }
        changed()
    }

    // MARK: Clipboard

    func copySelection() {
        let range = view.selectedRange
        guard range.length > 0 else { return }
        let part = part(range)
        UIPasteboard.general.setItems([[UTType.html.identifier: Data(part.html.utf8), UTType.utf8PlainText.identifier: part.plainText]])
    }

    private func part(_ range: NSRange) -> RichText {
        let (start, end) = (place(at: range.location), place(at: NSMaxRange(range)))
        let text = text
        guard text.lines.indices.contains(end.line) else { return text }
        return RichText(lines: (start.line...end.line).map { index in
            var line = text.lines[index]
            if line.style.kind.isText { line.spans = line.spans(from: index == start.line ? start.offset : 0, to: index == end.line ? end.offset : .max) }
            return line
        })
    }

    func paste(_ pasteboard: UIPasteboard, isPlain: Bool = false) {
        guard !isLocked else { return }
        if !pasteboard.hasStrings, pasteboard.hasImages { return onPictures(pasteboard.itemProviders) }
        let plain = pasteboard.string ?? pasteboard.url?.absoluteString ?? ""
        put(plain, html: isPlain || formats.line.isCode ? nil : html(on: pasteboard), isPlain: isPlain)
    }

    /// Puts in words from elsewhere, looking as they do there if there is HTML of them.
    func put(_ plain: String, html: String?, isPlain: Bool = false) {
        guard !isLocked else { return }
        let address = HTMLText.trimmed(plain)
        if view.selectedRange.length > 0, !isPlain, !formats.line.isCode, address.wholeMatch(of: #/https?:\/\/\S+/#) != nil {
            return setLink(address)
        }
        var text = RichText(plain: plain)
        if let html, !formats.line.isCode {
            let rich = RichTextReader.read(HTMLCleaner.editor.clean(html))
            if !rich.isBlank { text = rich }
        }
        if !text.lines.isEmpty { insert(text) }
    }

    private func html(on pasteboard: UIPasteboard) -> String? {
        switch pasteboard.value(forPasteboardType: UTType.html.identifier) {
        case let text as String: text
        case let data as Data: String(data: data, encoding: .utf8) ?? String(data: data, encoding: .utf16)
        default: nil
        }
    }

    // MARK: Menu

    /// Bold and the others where the words are selected, and what the panel has no room for.
    func formatMenu(for range: NSRange) -> [UIMenuElement] {
        func action(_ title: String, _ icon: String, _ look: RichLooks) -> UIAction {
            UIAction(title: title, image: UIImage(systemName: icon), state: formats.looks.contains(look) ? .on : .off) { [weak self] _ in
                self?.toggle(look)
            }
        }
        let looks = UIMenu(title: String(localized: "格式"), image: UIImage(systemName: "bold.italic.underline"), children: [
            action(String(localized: "粗体"), "bold", .bold), action(String(localized: "斜体"), "italic", .italic),
            action(String(localized: "下划线"), "underline", .underline), action(String(localized: "删除线"), "strikethrough", .strike),
        ])
        let link = selectedLink == nil
            ? UIAction(title: String(localized: "添加链接"), image: UIImage(systemName: "link")) { [weak self] _ in self?.onLinkRequest() }
            : UIAction(title: String(localized: "移除链接"), image: UIImage(systemName: "link")) { [weak self] _ in self?.setLink(nil) }
        return [looks, link]
    }
}
