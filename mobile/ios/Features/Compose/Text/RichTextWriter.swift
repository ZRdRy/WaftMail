import Foundation

nonisolated extension RichText {
    /// The text as HTML, with the tags it came with. New lines are one `<div>` each, which every
    /// mail program shows without a gap.
    var html: String {
        guard !lines.isEmpty else { return "" }
        var writer = RichTextWriter()
        for line in lines { writer.write(line) }
        return writer.finish()
    }

    /// The text without any markup, for the plain version of the mail.
    var plainText: String {
        var out = ""
        var numbers = ListNumbers()
        var previous: LineStyle?
        for line in lines {
            if let previous { out += previous.isParagraph && line.style.isParagraph && previous.boxes == line.style.boxes ? "\n\n" : "\n" }
            previous = line.style
            switch line.style.kind {
            case .rule:
                out += "———"
            case .island:
                out += HTMLText.readable(line.style.tag?.open ?? "")
            case .text, .heading:
                out += numbers.marker(of: line.style).map { indent(line.style) + $0.text + " " } ?? ""
                out += line.spans.map { $0.object.map(Self.description(of:)) ?? HTMLText.replacing($0.text, ["\u{2028}": "\n", "\u{a0}": " "]) }.joined()
            }
        }
        return out
    }

    private func indent(_ style: LineStyle) -> String {
        String(repeating: "  ", count: max(0, style.boxes.filter(\.kind.isList).count - 1))
    }

    private static func description(of object: String) -> String {
        let tree = HTMLTree(object)
        return tree.top.first.flatMap { tree.attribute("alt", of: $0) } ?? ""
    }
}

/// Counts the entries of lists from line to line.
nonisolated struct ListNumbers {
    enum Marker: Hashable, Sendable {
        case bullet(depth: Int)
        case number(Int)

        var text: String {
            switch self {
            case .bullet: "•"
            case .number(let number): "\(number)."
            }
        }
    }

    private var counts: [Int: Int] = [:]
    private var seen: Set<Int> = []

    /// What stands in front of a line, when it is the first one of a list entry.
    mutating func marker(of line: LineStyle) -> Marker? {
        guard let index = line.boxes.lastIndex(where: { $0.kind == .item }), index > 0, seen.insert(line.boxes[index].id).inserted else { return nil }
        let list = line.boxes[index - 1]
        if case .numbers(let start) = list.kind {
            let number = counts[list.id].map { $0 + 1 } ?? start
            counts[list.id] = number
            return .number(number)
        }
        return .bullet(depth: line.boxes[..<index].filter { $0.kind == .bullets }.count)
    }
}

private nonisolated struct RichTextWriter {
    private var out = ""
    private var open: [RichBox] = []
    /// Whether the line before was text without a tag, in the same box.
    private var followsLooseText = false
    private var followsText = false

    mutating func write(_ line: RichLine) {
        let boxes = line.style.boxes
        let shared = zip(open, boxes).prefix { $0.id == $1.id }.count
        let isSameBox = shared == open.count && shared == boxes.count
        if isSameBox, line.style.isCode, line.style.kind.isText, followsText { out += "\n" }
        followsText = line.style.kind.isText
        if !isSameBox { followsLooseText = false }
        close(to: shared)
        for box in boxes[shared...] {
            out += box.tag.open
            open.append(box)
        }
        switch line.style.kind {
        case .rule, .island:
            out += line.style.tag?.open ?? ""
            followsLooseText = false
        case .text, .heading:
            if line.style.isCode { return out += Self.html(of: line.spans, isCode: true) }
            let isLoose = line.style.tag == nil
            let tag = line.style.tag ?? (followsLooseText ? .div : RichTag(open: "", close: ""))
            followsLooseText = isLoose && !followsLooseText
            out += tag.open + Self.html(of: line.spans, isCode: false)
            switch line.style.filler {
            case .always: out += "<br>"
            // Without anything in it, a line with a tag would not be seen at all.
            case .whenEmpty where line.isEmpty, .none where line.isEmpty && !tag.open.isEmpty: out += "<br>"
            default: break
            }
            out += tag.close
        }
    }

    mutating func finish() -> String {
        close(to: 0)
        return out
    }

    private mutating func close(to count: Int) {
        while open.count > count { out += open.removeLast().tag.close }
    }

    private static func html(of spans: [RichSpan], isCode: Bool) -> String {
        var out = ""
        var open: [RichMark] = []
        var followsSpace = true
        for span in spans where !span.text.isEmpty {
            let shared = zip(open, span.marks).prefix { $0 == $1 }.count
            while open.count > shared { out += open.removeLast().tag.close }
            for mark in span.marks[shared...] {
                out += mark.tag.open
                open.append(mark)
            }
            if let object = span.object {
                out += object
                followsSpace = false
            } else {
                out += isCode ? HTMLTree.escape(span.text) : escape(span.text, followsSpace: &followsSpace)
            }
        }
        // A space at the end of a line would not count.
        if !isCode, open.isEmpty, out.hasSuffix(" ") { out = out.dropLast() + "&nbsp;" }
        let end = open.reversed().map(\.tag.close).joined()
        if !isCode, !open.isEmpty, out.hasSuffix(" ") { out = out.dropLast() + "&nbsp;" }
        return out + end
    }

    /// Only the first of several spaces counts in HTML. The others are written as fixed spaces.
    private static func escape(_ text: String, followsSpace: inout Bool) -> String {
        var out = ""
        for scalar in text.unicodeScalars {
            switch scalar {
            case " ":
                out += followsSpace ? "&nbsp;" : " "
                followsSpace.toggle()
                continue
            case "\u{2028}":
                if out.hasSuffix(" ") { out = out.dropLast() + "&nbsp;" }
                out += "<br>"
                followsSpace = true
                continue
            case "&": out += "&amp;"
            case "<": out += "&lt;"
            case ">": out += "&gt;"
            case "\u{a0}": out += "&nbsp;"
            case "\t": out += "&nbsp;&nbsp; "
            default: out.unicodeScalars.append(scalar)
            }
            followsSpace = false
        }
        return out
    }
}
