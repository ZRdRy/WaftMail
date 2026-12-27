import Foundation

/// A place in the text: a line, and how many UTF-16 units into it.
nonisolated struct TextPlace: Hashable, Comparable, Sendable {
    var line: Int
    var offset: Int

    static func < (a: TextPlace, b: TextPlace) -> Bool { (a.line, a.offset) < (b.line, b.offset) }
}

nonisolated extension RichLine {
    /// The length the text view counts: an object is one character.
    var length: Int { style.kind.isText ? spans.reduce(0) { $0 + $1.text.utf16.count } : 1 }

    func spans(from start: Int, to end: Int) -> [RichSpan] {
        var position = 0
        return spans.compactMap { span in
            let length = span.text.utf16.count
            let (from, to) = (max(start - position, 0), min(end - position, length))
            position += length
            guard from < to else { return nil }
            var part = span
            let units = span.text.utf16
            let (first, last) = (units.index(units.startIndex, offsetBy: from), units.index(units.startIndex, offsetBy: to))
            part.text = String(span.text[first..<last])
            return part
        }
    }
}

nonisolated extension RichText {
    var end: TextPlace { TextPlace(line: max(0, lines.count - 1), offset: lines.last?.length ?? 0) }

    /// Replaces a part of the text, as pasting does, and returns where the new text ends. The first
    /// new line continues the line it is put into. Into an empty line it brings its own format.
    mutating func replace(_ range: Range<TextPlace>, with new: RichText) -> TextPlace {
        if lines.isEmpty { lines = [RichLine()] }
        guard !new.lines.isEmpty || range.lowerBound < range.upperBound else { return range.lowerBound }
        let first = lines[range.lowerBound.line], last = lines[range.upperBound.line]
        let before = first.style.kind.isText ? first.spans(from: 0, to: range.lowerBound.offset) : []
        let after = last.style.kind.isText ? last.spans(from: range.upperBound.offset, to: .max) : []

        // Lines that are objects are never joined with text.
        var head: [RichLine] = [], tail: [RichLine] = []
        if !first.style.kind.isText, range.lowerBound.offset > 0 { head = [first] }
        if !last.style.kind.isText, range.upperBound.offset == 0 { tail = [last] }
        let base = first.style.kind.isText ? first.style : LineStyle(boxes: first.style.boxes.filter { $0.kind == .plain || $0.kind == .quote })

        var middle = new.lines
        if middle.isEmpty { middle = [RichLine(style: base)] }
        for index in middle.indices { middle[index].style.boxes = base.boxes.outer + middle[index].style.boxes }
        var end = TextPlace(line: 0, offset: 0)
        if middle[0].style.kind.isText, !before.isEmpty || middle.count == 1 && middle[0].style.isUnformatted {
            middle[0].style = base
            middle[0].spans = before + middle[0].spans
        } else if !before.isEmpty {
            head.append(RichLine(style: base, spans: before))
        }
        if middle[middle.count - 1].style.kind.isText {
            end = TextPlace(line: middle.count - 1, offset: middle[middle.count - 1].length)
            middle[middle.count - 1].spans += after
        } else {
            end = TextPlace(line: middle.count, offset: 0)
            if !after.isEmpty || tail.isEmpty { tail.insert(RichLine(style: LineStyle(boxes: base.boxes.outer), spans: after), at: 0) }
        }
        end.line += range.lowerBound.line + head.count
        lines.replaceSubrange(range.lowerBound.line...range.upperBound.line, with: head + middle + tail)
        separateBoxes()
        return end
    }

    /// Puts whole lines in, and returns where they end. What stands before the place ends its line
    /// there. What comes after it goes on in a line of its own below, which looks as it did.
    mutating func replace(_ range: Range<TextPlace>, withLines new: RichText) -> TextPlace {
        if lines.isEmpty { lines = [RichLine()] }
        let first = lines[range.lowerBound.line], last = lines[range.upperBound.line]
        let isAfterText = first.style.kind.isText && range.lowerBound.offset > 0
        let isBeforeText = last.style.kind.isText && range.upperBound.offset < last.length
        let end = replace(range, with: RichText(lines: (isAfterText ? [RichLine()] : []) + new.lines + (isBeforeText ? [RichLine()] : [])))
        guard isBeforeText else { return end }
        lines[end.line].style = last.style
        separateBoxes()
        return TextPlace(line: end.line - 1, offset: lines[end.line - 1].length)
    }

    private mutating func separateBoxes() {
        let styles = LineFormat.separated(lines.map(\.style))
        for index in lines.indices { lines[index].style = styles[index] }
    }

    /// Without the empty lines at its end.
    var trimmingEnd: RichText {
        var text = self
        while let last = text.lines.last, last.style.kind.isText, HTMLText.trimmed(last.text).isEmpty { text.lines.removeLast() }
        return text
    }
}

nonisolated private extension [RichBox] {
    /// What a pasted line also stands in: the quote or the wrapper around the place, not its list.
    var outer: [RichBox] { Array(prefix { $0.kind == .plain || $0.kind == .quote }) }
}

nonisolated private extension LineStyle {
    var isUnformatted: Bool { kind == .text && boxes.allSatisfy { $0.kind == .plain || $0.kind == .quote } }
}
