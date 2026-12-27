import Foundation

/// Takes everything out of a piece of HTML that is not allowed. The text of a tag that has to go
/// stays, unless the tag holds no text for people, like `<script>`.
nonisolated struct HTMLCleaner: Sendable {
    var tags: Set<String>
    var attributes: Set<String>
    /// Data for programs (`data-…`, `aria-…`) stays.
    var keepsData = true

    /// The original under a reply.
    static let quote = HTMLCleaner(
        tags: [
            "div", "span", "p", "br", "hr", "strong", "em", "u", "b", "i", "s", "del", "code", "pre", "blockquote", "ol", "ul",
            "li", "a", "table", "thead", "tbody", "tfoot", "tr", "td", "th", "h1", "h2", "h3", "h4", "h5", "h6",
        ],
        attributes: ["href", "colspan", "rowspan"])

    /// An original that is moved into the text.
    static let inlineQuote = HTMLCleaner(
        tags: [
            "p", "br", "strong", "em", "u", "b", "i", "s", "code", "pre", "blockquote", "ol", "ul", "li", "a", "h1", "h2", "h3", "h4",
        ],
        attributes: ["href"])

    /// A forwarded mail: it keeps its looks and its pictures from the web, and nothing that acts.
    static let forward = HTMLCleaner(
        tags: quote.tags.union([
            "abbr", "address", "article", "aside", "big", "caption", "center", "cite", "col", "colgroup", "dd", "details", "dfn", "dl", "dt",
            "figcaption", "figure", "font", "footer", "header", "img", "ins", "kbd", "main", "mark", "nav", "q", "samp", "section", "small",
            "strike", "sub", "summary", "sup", "time", "tt", "var", "wbr",
        ]),
        attributes: quote.attributes.union([
            "align", "alt", "bgcolor", "border", "cellpadding", "cellspacing", "color", "dir", "face", "height", "lang", "size", "span",
            "src", "start", "style", "title", "type", "valign", "width",
        ]),
        keepsData: false)

    /// What the editor can show: pasted text and suggestions.
    static let editor = HTMLCleaner(
        tags: [
            "p", "br", "hr", "strong", "em", "u", "b", "i", "s", "del", "strike", "code", "pre", "blockquote", "ol", "ul", "li", "a",
            "h1", "h2", "h3", "h4", "h5", "h6", "div", "tr",
        ],
        attributes: ["href", "start"],
        keepsData: false)

    /// The cleaned HTML.
    func clean(_ html: String) -> String {
        guard html.utf8.contains(UInt8(ascii: "<")) else { return html }
        return cleanTree(html).innerHTML(of: HTMLTree.root)
    }

    func cleanTree(_ html: String) -> HTMLTree {
        let source = HTMLTree(html)
        var out = HTMLTree(bytes: [])
        let leading = html.prefix { $0 == " " || $0 == "\n" || $0 == "\t" || $0 == "\r" || $0 == "\r\n" }
        if !leading.isEmpty { add(.text(String(leading)), to: HTMLTree.root, of: &out) }
        for child in source.top { copy(child, of: source, to: HTMLTree.root, of: &out) }
        return out
    }

    @discardableResult
    private func add(_ content: HTMLTree.Content, to parent: Int, of tree: inout HTMLTree) -> Int {
        tree.nodes.append(HTMLTree.Node(content: content, parent: parent, source: 0..<0, openingTag: 0..<0, isMoved: true))
        tree.nodes[parent].children.append(tree.nodes.count - 1)
        return tree.nodes.count - 1
    }

    private func copy(_ id: Int, of source: HTMLTree, to parent: Int, of out: inout HTMLTree) {
        switch source.nodes[id].content {
        case .hidden:
            return
        case .text:
            add(source.nodes[id].content, to: parent, of: &out)
        case .element(let name, let attributes):
            var target = parent
            if tags.contains(name) || name == "tbody" && tags.contains("table") {
                let kept = attributes.compactMap { allowed($0, on: name) }
                if name == "img", !kept.contains(where: { $0.name == "src" }) || isInvisible(kept) { return }
                target = add(.element(name, kept), to: parent, of: &out)
            } else if Self.hasNoText.contains(name) {
                return
            }
            for child in source.children(of: id) { copy(child, of: source, to: target, of: &out) }
        }
    }

    private func allowed(_ attribute: HTMLTree.Attribute, on tag: String) -> HTMLTree.Attribute? {
        let name = attribute.name
        let value = attribute.value.trimmingCharacters(in: .javaScriptSpace)
        let lower = value.lowercased()
        if value.contains("-->") || value.contains("--!>") || value.contains("]>") { return nil }
        if lower.contains("</"), Self.rawTags.contains(where: { lower.contains("</\($0)") }) { return nil }
        if isData(name) { return keepsData ? HTMLTree.Attribute(name: name, value: value) : nil }
        guard attributes.contains(name) else { return nil }
        switch name {
        case "href" where tag != "a" && tag != "area": return nil
        case "href": return Self.isSafeLink(value) ? HTMLTree.Attribute(name: name, value: value) : nil
        case "src":
            let isPicture = lower.hasPrefix("https:") || lower.hasPrefix("http:") || lower.hasPrefix("data:image/")
            return isPicture ? HTMLTree.Attribute(name: name, value: value) : nil
        case "style":
            let style = Self.safeStyle(value)
            return style.isEmpty ? nil : HTMLTree.Attribute(name: name, value: style)
        default: return HTMLTree.Attribute(name: name, value: value)
        }
    }

    private func isData(_ name: String) -> Bool {
        guard name.hasPrefix("data-") || name.hasPrefix("aria-"), name.count > 5 else { return false }
        return name.unicodeScalars.dropFirst(5).allSatisfy {
            $0 == "-" || $0 == "_" || ("0"..."9").contains($0) || ("a"..."z").contains($0) || (name.hasPrefix("data-") && ($0 == "." || $0.value >= 0xb7))
        }
    }

    /// A picture of one dot is there to count who reads the mail.
    private func isInvisible(_ attributes: [HTMLTree.Attribute]) -> Bool {
        let sizes = attributes.filter { $0.name == "width" || $0.name == "height" }.compactMap { Int($0.value.replacingOccurrences(of: "px", with: "")) }
        return sizes.count == 2 && sizes.allSatisfy { $0 <= 1 }
    }

    /// Links that open a page or a mail. One without `https:` counts, as it does in a page.
    static func isSafeLink(_ link: String) -> Bool {
        let link = String(link.unicodeScalars.filter { $0 != "\t" && $0 != "\n" && $0 != "\r" })
            .drop { $0.unicodeScalars.allSatisfy { $0.value <= 0x20 } }
        guard let colon = link.firstIndex(of: ":") else { return true }
        let scheme = link[..<colon]
        guard let first = scheme.unicodeScalars.first, first.isASCII, first.properties.isAlphabetic,
              scheme.unicodeScalars.allSatisfy({
                  $0.isASCII && ($0.properties.isAlphabetic || ("0"..."9").contains($0) || "+-.".unicodeScalars.contains($0))
              })
        else { return true }
        switch scheme.lowercased() {
        case "mailto": return true
        case "http", "https":
            let rest = link[link.index(after: colon)...].drop { $0 == "/" || $0 == "\\" }
            let host = rest.prefix { !"/\\?#".contains($0) }.split(separator: "@", omittingEmptySubsequences: false).last ?? ""
            return !host.isEmpty && !host.contains { " <>^|%".contains($0) } && host.hasPrefix("[") == host.contains("]")
        default: return false
        }
    }

    /// A style without the parts that could cover the rest of the mail or load something odd.
    private static func safeStyle(_ style: String) -> String {
        style.split(separator: ";").filter { declaration in
            let lower = declaration.lowercased().filter { !$0.isWhitespace }
            return !lower.isEmpty && !lower.hasPrefix("position:") && !lower.hasPrefix("behavior:") && !lower.hasPrefix("-moz-binding")
                && !lower.contains("expression(") && !lower.contains("javascript:") && !lower.contains("url(cid:")
        }
        .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        .joined(separator: "; ")
    }

    private static let rawTags = ["style", "script", "title", "xmp", "textarea", "noscript", "iframe", "noembed", "noframes"]

    /// Tags whose content goes with them.
    private static let hasNoText: Set<String> = [
        "annotation-xml", "audio", "colgroup", "desc", "foreignobject", "head", "iframe", "math", "mi", "mn", "mo", "ms", "mtext", "noembed",
        "noframes", "noscript", "plaintext", "script", "selectedcontent", "style", "svg", "template", "thead", "title", "video", "xmp",
    ]
}

nonisolated extension CharacterSet {
    /// What counts as space at the ends of a text in mail written by the computer.
    static let javaScriptSpace = CharacterSet(
        charactersIn: "\t\n\u{0b}\u{0c}\r \u{a0}\u{1680}\u{2000}\u{2001}\u{2002}\u{2003}\u{2004}\u{2005}\u{2006}\u{2007}\u{2008}\u{2009}\u{200a}"
            + "\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}")
}
