import Foundation

/// A piece of HTML as a tree. Each node knows where it stands in the source, so that a part can
/// be kept exactly as it was written.
nonisolated struct HTMLTree: Sendable {
    struct Attribute: Hashable, Sendable {
        var name: String
        var value: String
    }

    enum Content: Hashable, Sendable {
        case element(String, [Attribute])
        case text(String)
        /// A comment or a declaration: nothing to see.
        case hidden
    }

    struct Node: Sendable {
        var content: Content
        var parent: Int?
        var children: [Int] = []
        /// Where it stands in the source, its end tag included.
        var source: Range<Int>
        var openingTag: Range<Int>
        /// Not where it was written, or without something that was written in it: browsers move
        /// misplaced tags.
        var isMoved = false
        /// Has an end tag of its own.
        var isClosed = false
    }

    static let root = 0

    var nodes: [Node]
    let bytes: [UInt8]
    /// The part of the source that is the body, when it is a whole document.
    var body: Range<Int>

    init(_ html: String) {
        var parser = HTMLParser(Array(html.utf8))
        self = parser.parse()
    }

    init(bytes: [UInt8]) {
        self.bytes = bytes
        body = 0..<bytes.count
        nodes = [Node(content: .element("body", []), parent: nil, source: 0..<bytes.count, openingTag: 0..<0)]
    }

    // MARK: Looking

    var top: [Int] { nodes[Self.root].children }

    func children(of id: Int) -> [Int] { nodes[id].children }

    func name(of id: Int) -> String? {
        if case .element(let name, _) = nodes[id].content { name } else { nil }
    }

    func attributes(of id: Int) -> [Attribute] {
        if case .element(_, let attributes) = nodes[id].content { attributes } else { [] }
    }

    func attribute(_ name: String, of id: Int) -> String? {
        attributes(of: id).first { $0.name == name }?.value
    }

    /// The elements inside `id`, in the order they are written.
    func elements(in id: Int) -> [Int] {
        var found: [Int] = []
        func walk(_ id: Int) {
            for child in nodes[id].children where name(of: child) != nil {
                found.append(child)
                walk(child)
            }
        }
        walk(id)
        return found
    }

    /// All text inside `id`, tags left out.
    func text(in id: Int) -> String {
        if case .text(let text) = nodes[id].content { return text }
        return nodes[id].children.reduce(into: "") { $0 += text(in: $1) }
    }

    func source(_ range: Range<Int>) -> String { String(decoding: bytes[range], as: UTF8.self) }

    /// `id` as it was written, or written anew when it is not in one piece in the source.
    func source(of id: Int) -> String {
        isInOnePiece(id) ? source(nodes[id].source) : html(of: id)
    }

    private func isInOnePiece(_ id: Int) -> Bool {
        guard !nodes[id].isMoved else { return false }
        if let name = name(of: id), !nodes[id].isClosed, !Self.voidTags.contains(name), !Self.closedByOthers.contains(name) { return false }
        return nodes[id].children.allSatisfy { isInOnePiece($0) }
    }

    /// Whether everything in `ids` was written before `position`, or everything after it.
    func stand(_ ids: ArraySlice<Int>, before position: Int) -> Bool {
        ids.allSatisfy { id in
            guard name(of: id) != nil else { return nodes[id].source.upperBound <= position }
            return nodes[id].source.lowerBound <= position && stand(nodes[id].children[...], before: position)
        }
    }

    func stand(_ ids: ArraySlice<Int>, after position: Int) -> Bool {
        ids.allSatisfy { nodes[$0].source.lowerBound >= position && stand(nodes[$0].children[...], after: position) }
    }

    // MARK: Writing

    static let voidTags: Set<String> = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param", "source", "track", "wbr",
    ]
    /// Tags that are complete without an end tag.
    private static let closedByOthers: Set<String> = [
        "p", "li", "dt", "dd", "tr", "td", "th", "tbody", "thead", "tfoot", "colgroup", "caption", "option", "optgroup", "rt", "rp",
    ]
    static let rawTextTags: Set<String> = ["script", "style", "xmp", "iframe", "noembed", "noframes", "plaintext"]

    func html(of id: Int) -> String {
        var out = ""
        write(id, to: &out)
        return out
    }

    func innerHTML(of id: Int) -> String {
        var out = ""
        for child in nodes[id].children { write(child, to: &out) }
        return out
    }

    private func write(_ id: Int, to out: inout String) {
        switch nodes[id].content {
        case .text(let text):
            let parent = nodes[id].parent.flatMap { name(of: $0) } ?? ""
            out += Self.rawTextTags.contains(parent) ? text : Self.escape(text)
        case .hidden:
            break
        case .element(let name, let attributes):
            out += Self.tag(name, attributes)
            guard !Self.voidTags.contains(name) else { return }
            for child in nodes[id].children { write(child, to: &out) }
            out += "</\(name)>"
        }
    }

    static func tag(_ name: String, _ attributes: [Attribute]) -> String {
        "<\(name)" + attributes.map { " \($0.name)=\"\(escape($0.value, isAttribute: true))\"" }.joined() + ">"
    }

    static func escape(_ text: String, isAttribute: Bool = false) -> String {
        var out = ""
        out.reserveCapacity(text.utf8.count)
        for scalar in text.unicodeScalars {
            switch scalar {
            case "&": out += "&amp;"
            case "<": out += "&lt;"
            case ">": out += "&gt;"
            case "\u{a0}": out += "&nbsp;"
            case "\"" where isAttribute: out += "&quot;"
            default: out.unicodeScalars.append(scalar)
            }
        }
        return out
    }
}

/// Styles written on a tag.
nonisolated enum CSS {
    /// The last value of a property in a `style` attribute.
    static func value(_ property: String, in style: String?) -> String? {
        guard let style else { return nil }
        for declaration in style.split(separator: ";").reversed() {
            let parts = declaration.split(separator: ":", maxSplits: 1)
            guard parts.count == 2, parts[0].trimmingCharacters(in: .whitespacesAndNewlines).lowercased() == property else { continue }
            let value = parts[1].trimmingCharacters(in: .whitespacesAndNewlines)
            return value.isEmpty ? nil : value
        }
        return nil
    }
}
