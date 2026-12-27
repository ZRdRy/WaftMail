import Foundation

/// HTML as plain text, and plain text as HTML.
nonisolated enum HTMLText {
    private static let blocks: Set<String> = [
        "p", "div", "tr", "li", "blockquote", "pre", "hr", "h1", "h2", "h3", "h4", "h5", "h6",
    ]

    /// The text people see: a line for each block, at most one empty line between them.
    static func readable(_ html: String) -> String {
        html.utf8.contains(UInt8(ascii: "<")) || html.utf8.contains(UInt8(ascii: "&")) ? readable(HTMLTree(html)) : tidy(html)
    }

    static func readable(_ tree: HTMLTree, in root: Int = HTMLTree.root) -> String {
        var text = ""
        for child in tree.children(of: root) { write(child, of: tree, to: &text) }
        return tidy(text)
    }

    private static func write(_ id: Int, of tree: HTMLTree, to text: inout String) {
        switch tree.nodes[id].content {
        case .hidden:
            return
        case .text(let content):
            text += content
        case .element("br", _):
            text += "\n"
        case .element(let name, _):
            let isBlock = blocks.contains(name)
            if isBlock, !text.isEmpty, !text.hasSuffix("\n") { text += "\n" }
            for child in tree.children(of: id) { write(child, of: tree, to: &text) }
            if name == "td" || name == "th", nextElement(after: id, in: tree) != nil {
                text += " "
            } else if isBlock, !text.isEmpty, !text.hasSuffix("\n") {
                text += "\n"
            }
        }
    }

    static func nextElement(after id: Int, in tree: HTMLTree) -> Int? {
        guard let parent = tree.nodes[id].parent, let index = tree.children(of: parent).firstIndex(of: id) else { return nil }
        return tree.children(of: parent)[(index + 1)...].first { tree.name(of: $0) != nil }
    }

    private static func tidy(_ text: String) -> String {
        var out = String.UnicodeScalarView()
        var spaces = String.UnicodeScalarView()
        var breaks = 0
        for scalar in text.unicodeScalars {
            switch scalar {
            case " ", "\t":
                spaces.append(scalar)
                continue
            case "\n":
                breaks += 1
                if breaks <= 2 { out.append(scalar) }
            default:
                out.append(contentsOf: spaces)
                out.append(scalar)
                breaks = 0
            }
            spaces.removeAll()
        }
        return String(out).trimmingCharacters(in: .javaScriptSpace)
    }

    static func normalizingNewlines(_ text: String) -> String {
        guard text.utf8.contains(UInt8(ascii: "\r")) else { return text }
        var out = String.UnicodeScalarView()
        var last: Unicode.Scalar?
        for scalar in text.unicodeScalars {
            if scalar == "\r" { out.append("\n") } else if scalar != "\n" || last != "\r" { out.append(scalar) }
            last = scalar
        }
        return String(out)
    }

    /// The lines of a text. Whatever invisible character follows a line end, it still is one.
    static func lines(_ text: String) -> [String] {
        text.unicodeScalars.split(separator: "\n", omittingEmptySubsequences: false).map { String($0) }
    }

    static func trimmingEnd(_ text: String) -> String {
        var scalars = text.unicodeScalars[...]
        while let last = scalars.last, CharacterSet.javaScriptSpace.contains(last) { scalars.removeLast() }
        return String(scalars)
    }

    static func trimmed(_ text: String) -> String { text.trimmingCharacters(in: .javaScriptSpace) }

    static func escape(_ text: String) -> String { replacing(text, ["&": "&amp;", "<": "&lt;", ">": "&gt;", "\"": "&quot;"]) }

    static func escapeQuote(_ text: String) -> String {
        replacing(text, ["&": "&amp;", "<": "&lt;", ">": "&gt;", "\"": "&quot;", "'": "&#39;"])
    }

    /// Replaces single characters, also where an accent or a joiner clings to them.
    static func replacing(_ text: String, _ replacements: [Unicode.Scalar: String]) -> String {
        var out = String.UnicodeScalarView()
        for scalar in text.unicodeScalars {
            if let replacement = replacements[scalar] { out.append(contentsOf: replacement.unicodeScalars) } else { out.append(scalar) }
        }
        return String(out)
    }

    /// Plain text as paragraphs, one for each group of lines.
    static func paragraphs(_ text: String) -> String {
        let text = trimmingEnd(normalizingNewlines(text))
        guard !trimmed(text).isEmpty else { return "" }
        let lines = lines(text)
        var groups: [[String]] = []
        var index = 0
        while index < lines.count {
            // Two line ends in a row start a new paragraph, however many follow.
            var group = [lines[index]]
            index += 1
            while index < lines.count, !lines[index].isEmpty {
                group.append(lines[index])
                index += 1
            }
            groups.append(group)
            while index < lines.count, lines[index].isEmpty { index += 1 }
        }
        return groups.map(paragraph).joined()
    }

    private static func paragraph(_ lines: [String]) -> String { "<p>\(lines.map(escapeQuote).joined(separator: "<br>"))</p>" }
}
