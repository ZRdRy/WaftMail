import Foundation

/// Takes HTML apart into lines, the way a browser would lay it out. What the editor cannot show is
/// kept as HTML in its place.
nonisolated struct RichTextReader {
    static func read(_ html: String) -> RichText {
        let tree = HTMLTree(html)
        return read(tree, tree.top)
    }

    static func read(_ tree: HTMLTree, _ nodes: some Sequence<Int>) -> RichText {
        var reader = RichTextReader(tree: tree)
        for node in nodes { reader.read(node) }
        reader.finishLooseLine()
        return RichText(lines: reader.lines)
    }

    private let tree: HTMLTree
    private var lines: [RichLine] = []

    private var boxes: [RichBox] = []
    private var marks: [RichMark] = []
    /// Spaces and line ends count as they are written.
    private var keepsSpace = false

    private var spans: [RichSpan] = []
    /// A space that only counts when something follows it, with the marks it was read under.
    private var pendingSpace: [RichMark]?

    private init(tree: HTMLTree) { self.tree = tree }

    // MARK: Elements

    private mutating func read(_ id: Int) {
        switch tree.nodes[id].content {
        case .hidden:
            return
        case .text(let text):
            add(text)
        case .element(let name, _):
            readElement(id, name)
        }
    }

    private mutating func readElement(_ id: Int, _ name: String) {
        switch name {
        case "br":
            pendingSpace = nil
            append(String(RichSpan.lineBreak), marks)
        case "hr":
            finishLooseLine()
            lines.append(RichLine(style: LineStyle(kind: .rule, boxes: boxes, tag: RichTag(open: tree.source(of: id), close: ""), filler: .none)))
        case _ where Self.invisible.contains(name):
            return
        case _ where Self.objects.contains(name):
            addPendingSpace()
            spans.append(RichSpan(text: RichSpan.objectCharacter, marks: marks, object: tree.source(of: id)))
        case _ where Self.islands.contains(name):
            finishLooseLine()
            lines.append(RichLine(style: LineStyle(kind: .island, boxes: boxes, tag: RichTag(open: tree.source(of: id), close: ""), filler: .none)))
        case "ul", "menu", "dir":
            within(RichBox(kind: .bullets, tag: tag(of: id)), id)
        case "ol":
            within(RichBox(kind: .numbers(start: Int(tree.attribute("start", of: id) ?? "") ?? 1), tag: tag(of: id)), id)
        case "li":
            readItem(id)
        case "blockquote":
            within(RichBox(kind: .quote, tag: tag(of: id)), id)
        case "pre", "listing", "xmp", "plaintext":
            readCode(id)
        case _ where Self.blocks.contains(name):
            if holdsBlocks(id) {
                within(RichBox(kind: .plain, tag: tag(of: id)), id)
            } else {
                readLine(id, name)
            }
        default:
            readMark(id, name)
        }
    }

    private func tag(of id: Int) -> RichTag {
        let name = tree.name(of: id) ?? "div"
        let node = tree.nodes[id]
        return RichTag(open: node.isMoved ? HTMLTree.tag(name, tree.attributes(of: id)) : tree.source(node.openingTag), close: "</\(name)>")
    }

    private func holdsBlocks(_ id: Int) -> Bool {
        tree.children(of: id).contains { child in
            guard let name = tree.name(of: child) else { return false }
            return Self.blocks.contains(name) || Self.containers.contains(name) || Self.islands.contains(name)
                || (!Self.objects.contains(name) && !Self.invisible.contains(name) && holdsBlocks(child))
        }
    }

    private mutating func within(_ box: RichBox, _ id: Int) {
        finishLooseLine()
        boxes.append(box)
        let before = keepsSpace
        keepsSpace = keepsSpace(in: id)
        for child in tree.children(of: id) { read(child) }
        finishLooseLine()
        keepsSpace = before
        boxes.removeLast()
    }

    private func keepsSpace(in id: Int) -> Bool {
        guard let value = CSS.value("white-space", in: tree.attribute("style", of: id)) else { return keepsSpace }
        return value.lowercased().hasPrefix("pre") || value.lowercased() == "break-spaces"
    }

    private mutating func readLine(_ id: Int, _ name: String) {
        finishLooseLine()
        let before = keepsSpace
        keepsSpace = keepsSpace(in: id)
        for child in tree.children(of: id) { read(child) }
        keepsSpace = before
        let level = name.count == 2 && name.hasPrefix("h") ? Int(name.dropFirst()) : nil
        // An empty paragraph or heading is a line somebody left open. Other empty tags show nothing.
        if spans.isEmpty, name != "p", level == nil { return pendingSpace = nil }
        finishLine(kind: level.map { .heading($0) } ?? .text, tag: tag(of: id))
    }

    private mutating func readItem(_ id: Int) {
        finishLooseLine()
        let isLoose = boxes.last?.kind.isList != true
        if isLoose { boxes.append(RichBox(kind: .bullets, tag: RichTag(open: "", close: ""))) }
        let count = lines.count
        within(RichBox(kind: .item, tag: tag(of: id)), id)
        if lines.count == count {
            let box = RichBox(kind: .item, tag: tag(of: id))
            lines.append(RichLine(style: LineStyle(boxes: boxes + [box], tag: nil, filler: .none)))
        }
        if isLoose { boxes.removeLast() }
    }

    private mutating func readCode(_ id: Int) {
        finishLooseLine()
        // The old names mean the same, but would show the marks in their text as they are written.
        let isOld = tree.name(of: id) != "pre"
        var tag = isOld ? .named("pre") : tag(of: id)
        var content = id
        // `<pre><code>` is one box.
        let children = tree.children(of: id).filter { tree.name(of: $0) != nil || !tree.text(in: $0).isEmpty }
        if children.count == 1, tree.name(of: children[0]) == "code" {
            content = children[0]
            let code = self.tag(of: content)
            tag = RichTag(open: tag.open + code.open, close: code.close + tag.close)
        }
        let box = RichBox(kind: .code, tag: tag)
        boxes.append(box)
        let before = keepsSpace
        keepsSpace = true
        for child in tree.children(of: content) { read(child) }
        finishLine(kind: .text, tag: nil)
        keepsSpace = before
        boxes.removeLast()
    }

    private mutating func readMark(_ id: Int, _ name: String) {
        let mark = mark(id, name)
        marks.append(mark)
        let before = keepsSpace
        keepsSpace = keepsSpace(in: id)
        for child in tree.children(of: id) { read(child) }
        keepsSpace = before
        marks.removeLast()
    }

    private func mark(_ id: Int, _ name: String) -> RichMark {
        var mark = RichMark(tag: tag(of: id))
        switch name {
        case "b", "strong": mark.looks = .bold
        case "i", "em", "cite", "dfn", "var": mark.looks = .italic
        case "u", "ins": mark.looks = .underline
        case "s", "strike", "del": mark.looks = .strike
        case "code", "tt", "kbd", "samp": mark.looks = .code
        case "a": mark.link = tree.attribute("href", of: id)
        case "font": mark.color = tree.attribute("color", of: id)
        default: break
        }
        guard let style = tree.attribute("style", of: id) else { return mark }
        if let color = CSS.value("color", in: style) { mark.color = color }
        if let weight = CSS.value("font-weight", in: style)?.lowercased(), weight == "bold" || weight == "bolder" || (Int(weight) ?? 0) >= 600 {
            mark.looks.insert(.bold)
        }
        if let slant = CSS.value("font-style", in: style)?.lowercased(), slant == "italic" || slant == "oblique" { mark.looks.insert(.italic) }
        let decoration = (CSS.value("text-decoration", in: style) ?? CSS.value("text-decoration-line", in: style) ?? "").lowercased()
        if decoration.contains("underline"), name != "a" { mark.looks.insert(.underline) }
        if decoration.contains("line-through") { mark.looks.insert(.strike) }
        return mark
    }

    // MARK: Text

    private mutating func add(_ text: String) {
        if keepsSpace { return addAsWritten(text) }
        var word = ""
        for scalar in text.unicodeScalars {
            if scalar == " " || scalar == "\n" || scalar == "\t" || scalar == "\r" || scalar == "\u{c}" {
                if !word.isEmpty { append(word, marks) }
                word = ""
                if pendingSpace == nil, let last = spans.last, last.text.last != RichSpan.lineBreak { pendingSpace = marks }
            } else {
                if word.isEmpty { addPendingSpace() }
                word.unicodeScalars.append(scalar)
            }
        }
        if !word.isEmpty { append(word, marks) }
    }

    private mutating func addAsWritten(_ text: String) {
        addPendingSpace()
        for (index, part) in HTMLText.lines(text).enumerated() {
            if index > 0 {
                if boxes.last?.kind == .code {
                    finishLine(kind: .text, tag: nil)
                } else {
                    append(String(RichSpan.lineBreak), marks)
                }
            }
            if !part.isEmpty { append(part, marks) }
        }
    }

    private mutating func addPendingSpace() {
        guard let marks = pendingSpace else { return }
        pendingSpace = nil
        append(" ", marks)
    }

    private mutating func append(_ text: String, _ marks: [RichMark]) {
        if let last = spans.indices.last, spans[last].marks == marks, spans[last].object == nil {
            spans[last].text += text
        } else {
            spans.append(RichSpan(text: text, marks: marks))
        }
    }

    // MARK: Lines

    /// Ends text that stands between other tags without one of its own.
    private mutating func finishLooseLine() {
        pendingSpace = nil
        if !spans.isEmpty { finishLine(kind: .text, tag: nil) }
    }

    private mutating func finishLine(kind: LineStyle.Kind, tag: RichTag?) {
        var filler = LineStyle.Filler.none
        // The last `<br>` of a line only ends it.
        if boxes.last?.kind != .code, let last = spans.indices.last, spans[last].text.last == RichSpan.lineBreak {
            spans[last].text.removeLast()
            if spans[last].text.isEmpty { spans.removeLast() }
            filler = spans.isEmpty ? .whenEmpty : .always
        }
        // A fixed space at the very end was typed as an ordinary one.
        if boxes.last?.kind != .code, let last = spans.indices.last, spans[last].text.hasSuffix("\u{a0}"), spans.count > 1 || spans[last].text.count > 1 {
            spans[last].text.removeLast()
            spans[last].text += " "
        }
        lines.append(RichLine(style: LineStyle(kind: kind, boxes: boxes, tag: tag, filler: filler), spans: spans))
        spans = []
        pendingSpace = nil
    }

    // MARK: Kinds of tags

    private static let invisible: Set<String> = [
        "script", "style", "title", "template", "head", "meta", "link", "base", "noscript", "noframes", "noembed", "datalist", "param", "source", "track",
    ]
    /// Things that stand in the text like a letter.
    private static let objects: Set<String> = [
        "img", "picture", "svg", "math", "canvas", "video", "audio", "iframe", "object", "embed", "applet", "input", "select", "textarea", "button",
        "progress", "meter", "keygen",
    ]
    /// Things that stand between lines.
    private static let islands: Set<String> = ["table", "details", "dialog", "marquee", "map", "frameset"]
    private static let containers: Set<String> = ["ul", "ol", "menu", "dir", "li", "blockquote", "pre", "listing", "xmp", "plaintext", "hr"]
    private static let blocks: Set<String> = HTMLParser.headings.union([
        "p", "div", "address", "article", "aside", "center", "dd", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "header",
        "hgroup", "legend", "main", "nav", "search", "section", "summary", "tr", "td", "th", "tbody", "thead", "tfoot", "caption",
    ])
}
