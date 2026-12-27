import UIKit

/// The message's text in the text view: lines as paragraphs, and back again.
enum EditorText {
    /// The text for the text view. An empty last line has no character that could say what it is,
    /// so its style comes along separately.
    static func attributed(_ text: RichText, _ style: EditorStyle) -> (text: NSAttributedString, tail: LineStyle) {
        let out = NSMutableAttributedString()
        for (index, line) in text.lines.enumerated() {
            let paragraph = style.paragraph(
                of: line.style, after: index > 0 ? text.lines[index - 1].style : nil,
                before: index + 1 < text.lines.count ? text.lines[index + 1].style : nil)
            switch line.style.kind {
            case .rule, .island:
                out.append(attributed(object: line.style.tag?.open ?? "", line.style.kind == .rule ? .rule : .island, line.style, [], paragraph, style))
            case .text, .heading:
                for span in line.spans {
                    if let html = span.object {
                        out.append(attributed(object: html, .inline, line.style, span.marks, paragraph, style))
                    } else {
                        out.append(attributed(span.text, line.style, span.marks, paragraph, style))
                    }
                }
            }
            if index + 1 < text.lines.count { out.append(attributed("\n", line.style, [], paragraph, style)) }
        }
        return (out, text.lines.last?.style ?? LineStyle())
    }

    private static func attributed(
        _ text: String, _ line: LineStyle, _ marks: [RichMark], _ paragraph: NSParagraphStyle, _ style: EditorStyle
    ) -> NSAttributedString {
        let out = NSMutableAttributedString(string: text, attributes: style.attributes(of: line, marks: marks, paragraph: paragraph))
        if marks.looks.contains(.italic) { slantHan(in: out, NSRange(location: 0, length: out.length)) }
        return out
    }

    private static func attributed(
        object html: String, _ kind: EditorObject.Kind, _ line: LineStyle, _ marks: [RichMark], _ paragraph: NSParagraphStyle, _ style: EditorStyle
    ) -> NSAttributedString {
        var attributes = style.attributes(of: line, marks: marks, paragraph: paragraph)
        attributes[.attachment] = EditorObject(html: html, kind: kind, style: style)
        return NSAttributedString(string: RichSpan.objectCharacter, attributes: attributes)
    }

    /// Chinese letters have no italics. They are slanted, or the button would seem to do nothing.
    private static func slantHan(in text: NSMutableAttributedString, _ range: NSRange) {
        let string = text.string as NSString
        string.enumerateSubstrings(in: range, options: .byComposedCharacterSequences) { character, range, _, _ in
            guard let scalar = character?.unicodeScalars.first, scalar.value >= 0x2e80 else { return }
            text.addAttribute(.obliqueness, value: 0.2, range: range)
        }
    }

    // MARK: Reading

    /// The lines of the text, as ranges without their line ends.
    static func lineRanges(in text: NSString) -> [NSRange] {
        var ranges: [NSRange] = []
        var start = 0
        while true {
            let end = text.range(of: "\n", options: .literal, range: NSRange(location: start, length: text.length - start)).location
            if end == NSNotFound {
                ranges.append(NSRange(location: start, length: text.length - start))
                return ranges
            }
            ranges.append(NSRange(location: start, length: end - start))
            start = end + 1
        }
    }

    /// What a line is: what its first character says. `tail` is the style of an empty last line.
    static func lineStyle(of line: NSRange, in text: NSAttributedString, tail: LineStyle) -> LineStyle {
        let end = min(text.length, NSMaxRange(line) + 1)
        guard line.location < end else { return tail }
        var found: LineStyle?
        text.enumerateAttribute(.line, in: NSRange(location: line.location, length: end - line.location)) { value, _, stop in
            guard let box = value as? LineBox else { return }
            found = box.style
            stop.pointee = true
        }
        return found ?? tail
    }

    static func read(_ text: NSAttributedString, tail: LineStyle) -> RichText {
        if text.length == 0, tail == LineStyle() { return RichText() }
        return RichText(lines: lineRanges(in: text.string as NSString).map { range in
            RichLine(style: lineStyle(of: range, in: text, tail: tail), spans: spans(in: text, range))
        })
    }

    static func spans(in text: NSAttributedString, _ range: NSRange) -> [RichSpan] {
        var spans: [RichSpan] = []
        text.enumerateAttributes(in: range) { attributes, range, _ in
            let marks = (attributes[.marks] as? MarksBox)?.marks ?? []
            if let object = attributes[.attachment] as? EditorObject {
                if object.kind == .inline { spans.append(RichSpan(text: RichSpan.objectCharacter, marks: marks, object: object.html)) }
                return
            }
            let part = (text.string as NSString).substring(with: range)
            if let last = spans.indices.last, spans[last].object == nil, spans[last].marks == marks {
                spans[last].text += part
            } else {
                spans.append(RichSpan(text: part, marks: marks))
            }
        }
        return spans
    }

    // MARK: Dressing

    /// Gives the lines that touch `range` the looks of their style, and the lines next to them,
    /// whose distance may change. Only what differs is touched, so typing stays undisturbed.
    /// `newMarks` are for letters that came without any, as from another keyboard.
    static func dress(_ storage: NSTextStorage, _ range: NSRange, tail: LineStyle, _ style: EditorStyle, newMarks: [RichMark] = []) {
        let string = storage.string as NSString
        let ranges = lineRanges(in: string)
        guard let first = ranges.firstIndex(where: { NSMaxRange($0) >= range.location }) else { return }
        let last = ranges.lastIndex { $0.location <= NSMaxRange(range) } ?? first
        let styles = ranges.map { lineStyle(of: $0, in: storage, tail: tail) }
        storage.beginEditing()
        for index in max(0, first - 1)...min(ranges.count - 1, last + 1) {
            let line = styles[index]
            let paragraph = style.paragraph(
                of: line, after: index > 0 ? styles[index - 1] : nil, before: index + 1 < styles.count ? styles[index + 1] : nil)
            // The line end belongs to the line.
            let whole = NSRange(location: ranges[index].location, length: ranges[index].length + (index + 1 < ranges.count ? 1 : 0))
            dress(storage, line: whole, line, paragraph, style, newMarks)
        }
        storage.endEditing()
    }

    private static func dress(
        _ storage: NSTextStorage, line range: NSRange, _ line: LineStyle, _ paragraph: NSParagraphStyle, _ style: EditorStyle, _ newMarks: [RichMark]
    ) {
        var changes: [(NSRange, [NSAttributedString.Key: Any])] = []
        storage.enumerateAttributes(in: range) { current, range, _ in
            let marks = (current[.marks] as? MarksBox)?.marks ?? newMarks
            var wanted = style.attributes(of: line, marks: marks, paragraph: paragraph)
            if let object = current[.attachment] as? EditorObject { wanted[.attachment] = object }
            var bare = current
            bare[.obliqueness] = nil
            let isSame = bare.count == wanted.count && bare.allSatisfy { key, value in
                wanted[key].map { ($0 as AnyObject).isEqual(value as AnyObject) } ?? false
            }
            if !isSame { changes.append((range, wanted)) }
        }
        for (range, attributes) in changes {
            storage.setAttributes(attributes, range: range)
            if (attributes[.marks] as? MarksBox)?.marks.looks.contains(.italic) == true { slantHan(in: storage, range) }
        }
        // Newly typed italics, whose attributes already fit otherwise.
        storage.enumerateAttribute(.marks, in: range) { value, range, _ in
            guard (value as? MarksBox)?.marks.looks.contains(.italic) == true else { return }
            var needsSlant = false
            storage.enumerateAttribute(.obliqueness, in: range) { value, range, _ in
                let letters = (storage.string as NSString).substring(with: range).unicodeScalars
                if value == nil, letters.contains(where: { $0.value >= 0x2e80 }) { needsSlant = true }
            }
            if needsSlant { slantHan(in: storage, range) }
        }
    }
}
