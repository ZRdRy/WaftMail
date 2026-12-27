import Foundation

/// A message's HTML taken apart: the text to edit, the signature, and what stays as it is.
nonisolated struct ComposeBody: Hashable, Sendable {
    var text = RichText()
    var signature: String?
    /// The mail that is answered or forwarded, under the text.
    var original: KeptOriginal?

    /// What stands around the content of a whole document.
    private var prefix = "", suffix = ""
    /// Styles written among the text.
    private var styles = ""
    /// The text as it was read. As long as nobody touches it, it goes back byte for byte.
    private var source: Source?

    private struct Source: Hashable, Sendable {
        var text: RichText
        var html: String
    }

    init(text: RichText = RichText(), signature: String? = nil, original: KeptOriginal? = nil) {
        self.text = text
        self.signature = signature
        self.original = original
    }

    init(html: String) {
        let tree = HTMLTree(html)
        var top = tree.top[...]
        var end = tree.body.upperBound
        prefix = tree.source(0..<tree.body.lowerBound)
        suffix = tree.source(end..<tree.bytes.count)
        if let start = KeptOriginal.start(in: tree), let split = Self.split(tree, at: start) {
            original = KeptOriginal(html: tree.source(split..<end), tree: tree, nodes: Array(top[start...]))
            top = top[..<start]
            end = split
        }
        if let (count, signature) = Signature.find(in: tree, top), let split = Self.split(tree, at: top.count - count) {
            self.signature = signature
            top = top.dropLast(count)
            end = split
        }
        text = RichTextReader.read(tree, top)
        styles = top.flatMap { [$0] + tree.elements(in: $0) }.filter { tree.name(of: $0) == "style" }.map(tree.html(of:)).joined()
        source = Source(text: text, html: tree.source(tree.body.lowerBound..<end))
    }

    /// Where the source can be cut in front of an outermost node. Where tags are crossed so badly
    /// that text of one part was written in the other, it cannot.
    private static func split(_ tree: HTMLTree, at index: Int) -> Int? {
        let position = tree.nodes[tree.top[index]].source.lowerBound
        return tree.stand(tree.top[..<index], before: position) && tree.stand(tree.top[index...], after: position) ? position : nil
    }

    var html: String {
        let isUntouched = source?.text == text
        return prefix + (isUntouched ? source?.html ?? "" : styles + text.html) + Signature.html(signature) + (original?.html ?? "") + suffix
    }

    /// For the plain version of the mail.
    var plainText: String {
        let body = [text.plainText, signature ?? ""].filter { !$0.isEmpty }.joined(separator: "\n\n")
        return original.map { ReplyQuote.append($0.plainText, toText: body) } ?? body
    }
}

/// The part of a message under the text that is not edited here: a quoted or forwarded mail. It is
/// sent as it is, byte for byte.
nonisolated struct KeptOriginal: Hashable, Sendable {
    var html: String
    /// Who wrote when, if the original says so.
    var title: String
    var plainText: String
    private var quote: ReplyQuote

    init(_ quote: ReplyQuote) {
        self.quote = quote
        html = quote.block
        title = quote.attribution
        plainText = quote.plainText
    }

    init(html: String, tree: HTMLTree, nodes: [Int]) {
        self.html = html
        let elements = nodes.filter { tree.name(of: $0) != nil }
        if elements.count == 1, let quote = ReplyQuote(in: tree, at: elements[0]) {
            self.quote = quote
            title = quote.attribution
            plainText = quote.plainText
        } else {
            plainText = HTMLText.readable(html)
            title = ""
            quote = ReplyQuote(attribution: "", html: HTMLCleaner.forward.clean(html), text: plainText)
        }
    }

    /// What it looks like when it is unfolded, without the line that says who wrote it.
    var content: String { quote.html }

    /// The original as ordinary lines of the text.
    var asText: RichText { RichTextReader.read(quote.asParagraphs) }

    /// Where the original starts among the outermost nodes: it is the last thing in the mail.
    static func start(in tree: HTMLTree) -> Int? {
        if let rest = tree.top.firstIndex(where: { restMarkers.contains(tree.attribute("id", of: $0) ?? "") }) { return rest }
        var start: Int?
        for index in tree.top.indices.reversed() {
            let id = tree.top[index]
            if isOriginal(id, in: tree) {
                start = index
            } else if !isBlank(id, in: tree) {
                break
            }
        }
        return start
    }

    private static func isOriginal(_ id: Int, in tree: HTMLTree) -> Bool {
        guard let name = tree.name(of: id) else { return false }
        if tree.attribute("data-waftmail-reply-quote", of: id) == "1" { return true }
        if name == "blockquote", tree.attribute("type", of: id)?.lowercased() == "cite" { return true }
        let classes = (tree.attribute("class", of: id) ?? "").split(whereSeparator: \.isWhitespace).map(String.init)
        return !quoteClasses.isDisjoint(with: classes)
    }

    private static func isBlank(_ id: Int, in tree: HTMLTree) -> Bool {
        switch tree.nodes[id].content {
        case .hidden: true
        case .text(let text): HTMLText.trimmed(text).isEmpty
        case .element("br", _): true
        case .element: tree.elements(in: id).allSatisfy { tree.name(of: $0) == "br" } && HTMLText.trimmed(tree.text(in: id)).isEmpty
        }
    }

    /// How other mail programs mark the original.
    private static let quoteClasses: Set<String> = [
        "gmail_quote", "gmail_quote_container", "gmail_extra", "yahoo_quoted", "moz-cite-prefix", "moz-forward-container", "protonmail_quote",
        "OutlookMessageHeader", "zmail_extra",
    ]
    /// After an element with one of these ids everything belongs to the original.
    private static let restMarkers: Set<String> = ["divRplyFwdMsg", "appendonsend", "isReplyContent", "isForwardContent"]
}

/// The signature at the end of the text. It stands in the mail the way the computer writes it.
nonisolated enum Signature {
    private static let style = "color:#6e6e73;font-size:13px;"

    static func html(_ signature: String?) -> String {
        guard let signature, !signature.isEmpty else { return "" }
        return "<br/><br/><div style=\"\(style)\">\(HTMLText.lines(signature).map(HTMLText.escape).joined(separator: "<br/>"))</div>"
    }

    /// The signature at the end of `nodes`, and how many of them it takes up.
    static func find(in tree: HTMLTree, _ nodes: ArraySlice<Int>) -> (count: Int, text: String)? {
        guard nodes.count >= 3, let last = nodes.last, tree.name(of: last) == "div", tree.attribute("style", of: last) == style,
              nodes.suffix(3).dropLast().allSatisfy({ tree.name(of: $0) == "br" }) else { return nil }
        var text = ""
        for child in tree.children(of: last) {
            switch tree.nodes[child].content {
            case .text(let part): text += part
            case .element("br", _): text += "\n"
            default: return nil
            }
        }
        return text.isEmpty ? nil : (3, text)
    }
}
