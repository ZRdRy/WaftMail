import Foundation

/// Reads HTML the way browsers do: tags left open are closed, crossed ones are untangled, and
/// nothing that can be seen is lost.
nonisolated struct HTMLParser {
    private let bytes: [UInt8]
    private var at = 0
    private var tree: HTMLTree
    /// The elements still open, outermost first. The first is the root.
    private var open = [HTMLTree.root]
    /// Open tags like `<b>`, which carry on when another element closes them early. `nil` marks
    /// the start of a table cell, which they do not cross.
    private var formatting: [Int?] = []
    /// Still before the body of a document: styles and titles there are not part of the mail.
    private var isBeforeBody = true

    init(_ bytes: [UInt8]) {
        self.bytes = bytes
        tree = HTMLTree(bytes: bytes)
    }

    mutating func parse() -> HTMLTree {
        while at < bytes.count {
            if bytes[at] != Self.less || !readMarkup() { readText() }
        }
        close(to: 1, tagStart: bytes.count, tagEnd: bytes.count)
        return tree
    }

    // MARK: Pieces of the source

    private static let less = UInt8(ascii: "<"), greater = UInt8(ascii: ">")

    private func byte(_ offset: Int) -> UInt8? { at + offset < bytes.count ? bytes[at + offset] : nil }

    private static func isSpace(_ byte: UInt8) -> Bool { byte == 32 || (9...13).contains(byte) && byte != 11 }

    private static func isLetter(_ byte: UInt8) -> Bool { (65...90).contains(byte) || (97...122).contains(byte) }

    private func startsMarkup(_ index: Int) -> Bool {
        guard bytes[index] == Self.less, index + 1 < bytes.count else { return false }
        let next = bytes[index + 1]
        return Self.isLetter(next) || next == UInt8(ascii: "/") || next == UInt8(ascii: "!") || next == UInt8(ascii: "?")
    }

    private func text(_ range: Range<Int>, decoding: Bool = true) -> String {
        var text = String(decoding: bytes[range], as: UTF8.self)
        text = HTMLText.normalizingNewlines(text)
        if text.utf8.contains(0) { text.unicodeScalars.removeAll { $0 == "\0" } }
        return decoding ? HTMLEntities.decode(text) : text
    }

    private mutating func readText() {
        let start = at
        repeat { at += 1 } while at < bytes.count && !startsMarkup(at)
        addText(text(start..<at), source: start..<at)
    }

    /// Reads a tag or a comment. `false`: the `<` is an ordinary character.
    private mutating func readMarkup() -> Bool {
        guard startsMarkup(at) else { return false }
        let start = at
        let next = bytes[at + 1]
        if next == UInt8(ascii: "!") || next == UInt8(ascii: "?") {
            skipHidden()
            if !isBeforeBody { append(node(.hidden, start..<at), to: open[open.count - 1]) }
            return true
        }
        let isEnd = next == UInt8(ascii: "/")
        at += isEnd ? 2 : 1
        guard let letter = byte(0), Self.isLetter(letter) else {
            // `</>` is nothing, `</ x>` a comment.
            while at < bytes.count, bytes[at] != Self.greater { at += 1 }
            at = min(at + 1, bytes.count)
            return true
        }
        let name = readTagName()
        // A tag cut off by the end of the text is not one.
        guard let (attributes, closesItself) = readAttributes() else { return true }
        if isEnd {
            endTag(name, start: start)
        } else {
            startTag(name, attributes, closesItself: closesItself, start: start)
        }
        return true
    }

    private mutating func skipHidden() {
        if byte(2) == UInt8(ascii: "-"), byte(3) == UInt8(ascii: "-") {
            at += 2
            repeat { at += 1 } while at < bytes.count && !(bytes[at] == Self.greater && bytes[at - 1] == 45 && bytes[at - 2] == 45)
        } else {
            while at < bytes.count, bytes[at] != Self.greater { at += 1 }
        }
        at = min(at + 1, bytes.count)
    }

    private mutating func readTagName() -> String {
        let start = at
        while at < bytes.count, !Self.isSpace(bytes[at]), bytes[at] != UInt8(ascii: "/"), bytes[at] != Self.greater { at += 1 }
        return String(decoding: bytes[start..<at], as: UTF8.self).lowercased()
    }

    private mutating func readAttributes() -> ([HTMLTree.Attribute], closesItself: Bool)? {
        var attributes: [HTMLTree.Attribute] = []
        var closesItself = false
        while at < bytes.count {
            let byte = bytes[at]
            if byte == Self.greater {
                at += 1
                return (attributes, closesItself)
            }
            if Self.isSpace(byte) || byte == UInt8(ascii: "/") {
                closesItself = byte == UInt8(ascii: "/")
                at += 1
                continue
            }
            closesItself = false
            let start = at
            repeat { at += 1 } while at < bytes.count && !Self.isSpace(bytes[at]) && ![47, 61, 62].contains(bytes[at])
            let name = String(decoding: bytes[start..<at], as: UTF8.self).lowercased()
            let value = readAttributeValue()
            if !attributes.contains(where: { $0.name == name }) { attributes.append(HTMLTree.Attribute(name: name, value: value)) }
        }
        return nil
    }

    private mutating func readAttributeValue() -> String {
        var next = at
        while next < bytes.count, Self.isSpace(bytes[next]) { next += 1 }
        guard next < bytes.count, bytes[next] == UInt8(ascii: "=") else { return "" }
        next += 1
        while next < bytes.count, Self.isSpace(bytes[next]) { next += 1 }
        at = next
        guard at < bytes.count else { return "" }
        let quote = bytes[at]
        guard quote == UInt8(ascii: "\"") || quote == UInt8(ascii: "'") else {
            while at < bytes.count, !Self.isSpace(bytes[at]), bytes[at] != Self.greater { at += 1 }
            return text(next..<at)
        }
        at += 1
        while at < bytes.count, bytes[at] != quote { at += 1 }
        let value = text((next + 1)..<at)
        at = min(at + 1, bytes.count)
        return value
    }

    /// What stands between a tag like `<style>` and its end, which is not HTML.
    private mutating func readRaw(until name: String) -> Range<Int> {
        let start = at
        let end = Array("</\(name)".utf8)
        while at < bytes.count {
            if bytes[at] == Self.less, at + end.count <= bytes.count,
               zip(bytes[at..<(at + end.count)], end).allSatisfy({ $0 == $1 || $0 | 32 == $1 }) { break }
            at += 1
        }
        return start..<at
    }

    // MARK: Building

    private var current: Int { open[open.count - 1] }

    private func name(_ id: Int) -> String { tree.name(of: id) ?? "" }

    private mutating func node(_ content: HTMLTree.Content, _ source: Range<Int>) -> Int {
        tree.nodes.append(HTMLTree.Node(content: content, parent: nil, source: source, openingTag: source))
        return tree.nodes.count - 1
    }

    private mutating func append(_ id: Int, to parent: Int) {
        tree.nodes[id].parent = parent
        tree.nodes[parent].children.append(id)
    }

    /// Puts a node where the writing is. What cannot stand in a table goes in front of it.
    private mutating func place(_ id: Int, in parent: Int? = nil, belongsInTable: Bool = false) {
        var target = parent ?? current
        // As in browsers, nesting has an end: what is deeper stands side by side.
        if parent == nil, open.count > Self.deepest, let up = tree.nodes[target].parent { target = up }
        guard !belongsInTable, Self.tableParts.contains(name(target)), let table = open.last(where: { name($0) == "table" }),
              let outer = tree.nodes[table].parent, let index = tree.nodes[outer].children.firstIndex(of: table) else {
            return append(id, to: target)
        }
        tree.nodes[id].parent = outer
        tree.nodes[id].isMoved = true
        tree.nodes[table].isMoved = true
        tree.nodes[outer].children.insert(id, at: index)
    }

    private mutating func addText(_ text: String, source: Range<Int>) {
        let isBlank = text.utf8.allSatisfy(Self.isSpace)
        if isBeforeBody {
            if isBlank { return }
            startBody(at: source.lowerBound)
        }
        if !isBlank { tree.body = tree.body.lowerBound..<bytes.count }
        if isBlank, Self.tableParts.contains(name(current)) { return append(node(.text(text), source), to: current) }
        reopenFormatting()
        place(node(.text(text), source))
    }

    private mutating func startBody(at position: Int) {
        isBeforeBody = false
        tree.body = position..<bytes.count
    }

    private mutating func insert(_ name: String, _ attributes: [HTMLTree.Attribute] = [], source: Range<Int>) -> Int {
        let id = node(.element(name, attributes), source)
        place(id, belongsInTable: Self.tableOnly.contains(name))
        if open.count > 2 * Self.deepest { close(to: open.count - 1, tagStart: source.lowerBound, tagEnd: source.lowerBound) }
        open.append(id)
        return id
    }

    /// Closes the elements from `index` in `open` on. The outermost ends with the tag that closed
    /// it, the ones inside just before.
    private mutating func close(to index: Int, tagStart: Int, tagEnd: Int) {
        while open.count > index {
            let id = open.removeLast()
            let source = tree.nodes[id].source
            tree.nodes[id].source = source.lowerBound..<max(source.lowerBound, open.count == index ? tagEnd : tagStart)
            tree.nodes[id].isClosed = open.count == index && tagEnd > tagStart
            if ["td", "th", "caption"].contains(name(id)), let marker = formatting.lastIndex(where: { $0 == nil }) {
                formatting.removeSubrange(marker...)
            }
        }
    }

    /// Where in `open` the nearest `names` is, unless something it cannot reach through is nearer.
    private func scope(_ names: Set<String>, barriers: Set<String> = Self.barriers) -> Int? {
        for index in open.indices.reversed() {
            let name = name(open[index])
            if names.contains(name) { return index }
            if index == 0 || barriers.contains(name) { return nil }
        }
        return nil
    }

    // MARK: Tags

    private mutating func startTag(_ name: String, _ attributes: [HTMLTree.Attribute], closesItself: Bool, start: Int) {
        if isBeforeBody {
            switch name {
            case "html", "head", "meta", "link", "base": return
            case "style", "script", "title", "noscript", "template":
                _ = readRaw(until: name)
                return
            case "body": return startBody(at: at)
            default: startBody(at: start)
            }
        }
        if ["html", "head", "body"].contains(name) { return }
        tree.body = tree.body.lowerBound..<bytes.count
        if let foreign = open.firstIndex(where: { ["svg", "math"].contains(self.name($0)) }) {
            if Self.leavesDrawings.contains(name), scope(["foreignobject", "desc", "annotation-xml"], barriers: ["svg", "math"]) == nil {
                close(to: foreign, tagStart: start, tagEnd: start)
            } else {
                _ = insert(name, attributes, source: start..<at)
                if closesItself { close(to: open.count - 1, tagStart: at, tagEnd: at) }
                return
            }
        }
        makeRoom(for: name, start: start)
        if Self.tableOnly.contains(name), scope(["table"], barriers: []) == nil { return }
        if name == "a", let link = formatting.reversed().prefix(while: { $0 != nil }).compactMap({ $0 }).first(where: { self.name($0) == "a" }) {
            endFormatting("a", tagStart: start, tagEnd: start)
            formatting.removeAll { $0 == link }
            open.removeAll { $0 == link }
        }
        if !Self.special.contains(name) || ["img", "br", "input", "area", "embed", "wbr", "button"].contains(name) { reopenFormatting() }
        let id = insert(name, attributes, source: start..<at)
        if Self.formattingTags.contains(name) { rememberFormatting(id) }
        if ["td", "th", "caption"].contains(name) { formatting.append(nil) }
        if HTMLTree.voidTags.contains(name) || (closesItself && name == "svg") {
            close(to: open.count - 1, tagStart: at, tagEnd: at)
        } else if HTMLTree.rawTextTags.contains(name) || name == "title" || name == "textarea" {
            let range = readRaw(until: name)
            if !range.isEmpty { append(node(.text(text(range, decoding: !HTMLTree.rawTextTags.contains(name))), range), to: id) }
        } else if name == "pre" || name == "listing" {
            if byte(0) == 10 { at += 1 } else if byte(0) == 13 { at += byte(1) == 10 ? 2 : 1 }
        }
    }

    /// Closes what cannot contain the tag that comes now, and opens what it cannot do without.
    private mutating func makeRoom(for name: String, start: Int) {
        if Self.closesParagraph.contains(name), let index = scope(["p"], barriers: Self.barriers.union(["button"])) {
            close(to: index, tagStart: start, tagEnd: start)
        }
        switch name {
        case "h1", "h2", "h3", "h4", "h5", "h6":
            if Self.headings.contains(self.name(current)) { close(to: open.count - 1, tagStart: start, tagEnd: start) }
        case "li", "dd", "dt":
            let same: Set<String> = name == "li" ? ["li"] : ["dd", "dt"]
            for index in open.indices.reversed() where index > 0 {
                let open = self.name(open[index])
                if same.contains(open) { return close(to: index, tagStart: start, tagEnd: start) }
                if Self.special.contains(open), !["address", "div", "p"].contains(open) { return }
            }
        case "table":
            if Self.tableParts.contains(self.name(current)), let index = scope(["table"], barriers: []) {
                close(to: index, tagStart: start, tagEnd: start)
            }
        case "caption", "colgroup", "tbody", "thead", "tfoot":
            guard let table = scope(["table"], barriers: []) else { return }
            close(to: table + 1, tagStart: start, tagEnd: start)
        case "col":
            guard self.name(current) != "colgroup", let table = scope(["table"], barriers: []) else { return }
            close(to: table + 1, tagStart: start, tagEnd: start)
            _ = insert("colgroup", source: start..<start)
        case "tr":
            guard let section = scope(["table", "tbody", "thead", "tfoot"], barriers: []) else { return }
            close(to: section + 1, tagStart: start, tagEnd: start)
            if self.name(current) == "table" { _ = insert("tbody", source: start..<start) }
        case "td", "th":
            guard let row = scope(["table", "tbody", "thead", "tfoot", "tr"], barriers: []) else { return }
            close(to: row + 1, tagStart: start, tagEnd: start)
            if self.name(current) == "table" { _ = insert("tbody", source: start..<start) }
            if self.name(current) != "tr" { _ = insert("tr", source: start..<start) }
        default:
            break
        }
    }

    private mutating func endTag(_ name: String, start: Int) {
        if name == "p" || name == "br", let foreign = open.firstIndex(where: { ["svg", "math"].contains(self.name($0)) }) {
            close(to: foreign, tagStart: start, tagEnd: start)
        }
        switch name {
        case "body", "html":
            if !isBeforeBody { tree.body = tree.body.lowerBound..<min(start, tree.body.upperBound) }
        case "head":
            break
        case "br":
            startTag("br", [], closesItself: false, start: start)
        case "p":
            if let index = scope(["p"], barriers: Self.barriers.union(["button"])) {
                close(to: index, tagStart: start, tagEnd: at)
            } else if !isBeforeBody {
                // A `</p>` without a beginning is an empty paragraph.
                let id = insert("p", source: start..<at)
                tree.nodes[id].isMoved = true
                close(to: open.count - 1, tagStart: at, tagEnd: at)
            }
        case _ where Self.headings.contains(name):
            if let index = scope(Self.headings) { close(to: index, tagStart: start, tagEnd: at) }
        case "li":
            if let index = scope(["li"], barriers: Self.barriers.union(["ol", "ul"])) { close(to: index, tagStart: start, tagEnd: at) }
        case _ where Self.tableOnly.contains(name) || name == "table":
            if let index = scope([name], barriers: ["table"]) { close(to: index, tagStart: start, tagEnd: at) }
        case _ where Self.formattingTags.contains(name):
            endFormatting(name, tagStart: start, tagEnd: at)
        case _ where Self.special.contains(name):
            if let index = scope([name]) { close(to: index, tagStart: start, tagEnd: at) }
        default:
            endOther(name, tagStart: start, tagEnd: at)
        }
    }

    private mutating func endOther(_ name: String, tagStart: Int, tagEnd: Int) {
        for index in open.indices.reversed() where index > 0 {
            let open = self.name(open[index])
            if open == name { return close(to: index, tagStart: tagStart, tagEnd: tagEnd) }
            if Self.special.contains(open) { return }
        }
    }

    // MARK: Formatting that crosses other tags

    private mutating func rememberFormatting(_ id: Int) {
        let same = formatting.indices.reversed().prefix { formatting[$0] != nil }
            .filter { formatting[$0].map { tree.nodes[$0].content } == tree.nodes[id].content }
        if same.count >= 3, let oldest = same.last { formatting.remove(at: oldest) }
        formatting.append(id)
    }

    /// Opens again what another element closed too early: after `<p><b>a</p>`, `b` is still on.
    private mutating func reopenFormatting() {
        guard let last = formatting.last, let last, !open.contains(last) else { return }
        if open.count > 2 * Self.deepest { return formatting.removeAll() }
        var first = formatting.count - 1
        while first > 0, let before = formatting[first - 1], !open.contains(before) { first -= 1 }
        for index in first..<formatting.count {
            guard let old = formatting[index] else { continue }
            let copy = copy(of: old)
            place(copy)
            open.append(copy)
            formatting[index] = copy
        }
    }

    private mutating func copy(of id: Int) -> Int {
        let new = node(tree.nodes[id].content, at..<at)
        tree.nodes[new].isMoved = true
        return new
    }

    private mutating func move(_ id: Int, to parent: Int) {
        if let old = tree.nodes[id].parent { tree.nodes[old].children.removeAll { $0 == id } }
        tree.nodes[id].isMoved = true
        place(id, in: parent)
    }

    /// Ends a tag like `</b>`, also where it crosses other elements (`<b><p>a</b>b</p>`): the
    /// procedure every browser follows, step by step.
    private mutating func endFormatting(_ name: String, tagStart: Int, tagEnd: Int) {
        if self.name(current) == name, !formatting.contains(current) {
            return close(to: open.count - 1, tagStart: tagStart, tagEnd: tagEnd)
        }
        for _ in 0..<8 {
            let recent = formatting.indices.reversed().prefix { formatting[$0] != nil }
            guard let listed = recent.first(where: { formatting[$0].map(self.name) == name }), let element = formatting[listed] else {
                return endOther(name, tagStart: tagStart, tagEnd: tagEnd)
            }
            guard let stacked = open.lastIndex(of: element) else {
                formatting.remove(at: listed)
                return
            }
            guard scope([name]) != nil else { return }
            guard let block = open[(stacked + 1)...].first(where: { Self.special.contains(self.name($0)) }) else {
                close(to: stacked, tagStart: tagStart, tagEnd: tagEnd)
                formatting.remove(at: listed)
                return
            }
            var bookmark = listed
            var last = block
            var index = open.firstIndex(of: block) ?? open.count - 1
            var steps = 0
            while true {
                steps += 1
                index -= 1
                let inner = open[index]
                if inner == element { break }
                if steps > 3, let old = formatting.firstIndex(of: inner) {
                    formatting.remove(at: old)
                    if old < bookmark { bookmark -= 1 }
                }
                guard let old = formatting.firstIndex(of: inner) else {
                    open.remove(at: index)
                    continue
                }
                let copy = copy(of: inner)
                formatting[old] = copy
                open[index] = copy
                if last == block { bookmark = old + 1 }
                move(last, to: copy)
                last = copy
            }
            move(last, to: open[stacked - 1])
            let copy = copy(of: element)
            let children = tree.nodes[block].children
            tree.nodes[block].children = []
            for child in children { append(child, to: copy) }
            tree.nodes[block].isMoved = true
            append(copy, to: block)
            if let old = formatting.firstIndex(of: element) {
                formatting.remove(at: old)
                if old < bookmark { bookmark -= 1 }
            }
            formatting.insert(copy, at: min(bookmark, formatting.count))
            let start = tree.nodes[element].source.lowerBound
            tree.nodes[element].source = start..<max(start, tagStart)
            open.removeAll { $0 == element }
            open.insert(copy, at: (open.firstIndex(of: block) ?? open.count - 1) + 1)
        }
    }

    // MARK: Kinds of tags

    private static let deepest = 300
    static let headings: Set<String> = ["h1", "h2", "h3", "h4", "h5", "h6"]
    private static let formattingTags: Set<String> = [
        "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u",
    ]
    private static let tableOnly: Set<String> = ["caption", "col", "colgroup", "tbody", "td", "tfoot", "th", "thead", "tr"]
    private static let tableParts: Set<String> = ["table", "tbody", "tfoot", "thead", "tr"]
    /// Elements a closing tag cannot reach through.
    private static let barriers: Set<String> = ["applet", "caption", "html", "marquee", "object", "table", "td", "template", "th"]
    private static let closesParagraph: Set<String> = headings.union([
        "address", "article", "aside", "blockquote", "center", "details", "dialog", "dd", "dir", "div", "dl", "dt", "fieldset",
        "figcaption", "figure", "footer", "form", "header", "hgroup", "hr", "li", "listing", "main", "menu", "nav", "ol", "p",
        "plaintext", "pre", "search", "section", "summary", "ul", "xmp",
    ])
    private static let special: Set<String> = closesParagraph.union(tableOnly).union([
        "applet", "area", "base", "basefont", "bgsound", "body", "br", "button", "embed", "frame", "frameset", "head", "html",
        "iframe", "img", "input", "keygen", "link", "marquee", "meta", "noembed", "noframes", "noscript", "object", "param",
        "script", "select", "source", "style", "table", "template", "textarea", "title", "track", "wbr",
    ])
    /// Tags that end a drawing (`<svg>`) they are found in.
    private static let leavesDrawings: Set<String> = headings.union([
        "b", "big", "blockquote", "body", "br", "center", "code", "dd", "div", "dl", "dt", "em", "embed", "head", "hr", "i", "img",
        "li", "listing", "menu", "meta", "nobr", "ol", "p", "pre", "ruby", "s", "small", "span", "strong", "strike", "sub", "sup",
        "table", "tt", "u", "ul", "var",
    ])
}
