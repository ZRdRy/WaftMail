import Foundation

/// The text of a message as lines. Lines and marks remember the tags they came from, so a draft
/// written on another device goes back the way it came.
nonisolated struct RichText: Hashable, Sendable {
    var lines: [RichLine] = []

    init(lines: [RichLine] = []) { self.lines = lines }

    /// Plain text, a line for each of its lines.
    init(plain text: String) {
        guard !text.isEmpty else { return }
        lines = HTMLText.lines(HTMLText.normalizingNewlines(text)).map { RichLine(spans: $0.isEmpty ? [] : [RichSpan(text: $0)]) }
    }

    /// Nothing to see in it.
    var isBlank: Bool {
        lines.allSatisfy { line in
            (line.style.kind.isText) && line.spans.allSatisfy { $0.object == nil && HTMLText.trimmed($0.text).isEmpty }
        }
    }
}

nonisolated struct RichLine: Hashable, Sendable {
    var style = LineStyle()
    var spans: [RichSpan] = []

    var text: String { spans.reduce(into: "") { $0 += $1.text } }
    var isEmpty: Bool { spans.allSatisfy { $0.text.isEmpty } }
}

/// What a line is and what it stands in.
nonisolated struct LineStyle: Hashable, Sendable {
    enum Kind: Hashable, Sendable {
        case text
        case heading(Int)
        /// A horizontal line.
        case rule
        /// HTML that cannot be edited here. It is kept as it is, in `tag`.
        case island

        var isText: Bool { self != .rule && self != .island }
    }

    /// The `<br>` at the end of a line, which shows nothing.
    enum Filler: Hashable, Sendable {
        case none
        /// Keeps an empty line open.
        case whenEmpty
        case always
    }

    var kind = Kind.text
    /// Outermost first.
    var boxes: [RichBox] = []
    /// `nil` for text without a tag of its own.
    var tag: RichTag? = .div
    var filler = Filler.whenEmpty

    /// The closest box of the kinds that change what the line looks like.
    var block: RichBox.Kind? { boxes.last { $0.kind != .plain }?.kind }
    var isCode: Bool { boxes.last?.kind == .code }
    var isQuote: Bool { boxes.contains { $0.kind == .quote } }
    var isParagraph: Bool { tag?.open.hasPrefix("<p") == true && tag?.close == "</p>" && kind == .text }
}

/// Something lines stand in: a list, one entry of it, a quote.
nonisolated struct RichBox: Hashable, Sendable {
    enum Kind: Hashable, Sendable {
        case quote, bullets
        case numbers(start: Int)
        case item, code
        /// It only groups lines.
        case plain

        var isList: Bool {
            switch self {
            case .bullets, .numbers: true
            default: false
            }
        }
    }

    /// Lines with the same box stand in the same list or quote.
    var id = Int.random(in: 1...Int.max)
    var kind: Kind
    var tag: RichTag

    static func quote() -> RichBox { RichBox(kind: .quote, tag: .named("blockquote")) }
    static func bullets() -> RichBox { RichBox(kind: .bullets, tag: .named("ul")) }
    static func numbers() -> RichBox { RichBox(kind: .numbers(start: 1), tag: .named("ol")) }
    static func item() -> RichBox { RichBox(kind: .item, tag: .named("li")) }
    static func code() -> RichBox { RichBox(kind: .code, tag: RichTag(open: "<pre><code>", close: "</code></pre>")) }
}

/// A start tag as it was written, and what ends it.
nonisolated struct RichTag: Hashable, Sendable {
    var open: String
    var close: String

    static func named(_ name: String) -> RichTag { RichTag(open: "<\(name)>", close: "</\(name)>") }
    static let div = RichTag.named("div")
    static let paragraph = RichTag.named("p")
}

/// Text that looks the same throughout.
nonisolated struct RichSpan: Hashable, Sendable {
    /// Line breaks inside a line are U+2028. An object is one character, U+FFFC.
    var text: String
    /// Outermost first.
    var marks: [RichMark] = []
    /// The HTML of something that is not text, like a picture.
    var object: String?

    static let lineBreak: Character = "\u{2028}"
    static let objectCharacter = "\u{fffc}"
}

/// What a mark makes of the text.
nonisolated struct RichLooks: OptionSet, Hashable, Sendable {
    var rawValue: Int

    static let bold = RichLooks(rawValue: 1)
    static let italic = RichLooks(rawValue: 2)
    static let underline = RichLooks(rawValue: 4)
    static let strike = RichLooks(rawValue: 8)
    static let code = RichLooks(rawValue: 16)
}

/// A tag around a few words: bold, a link, a colour, or one from another mail program.
nonisolated struct RichMark: Hashable, Sendable {
    var tag: RichTag
    var looks: RichLooks = []
    var link: String?
    var color: String?

    static let bold = RichMark(tag: .named("strong"), looks: .bold)
    static let italic = RichMark(tag: .named("em"), looks: .italic)
    static let underline = RichMark(tag: .named("u"), looks: .underline)
    static let strike = RichMark(tag: .named("s"), looks: .strike)

    static func link(_ address: String) -> RichMark {
        let href = HTMLTree.escape(address, isAttribute: true)
        return RichMark(tag: RichTag(open: "<a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"\(href)\">", close: "</a>"), link: address)
    }

    /// How far out a mark stands: a link holds a colour, a colour holds bold text, and so on.
    var rank: Int {
        if link != nil { return 0 }
        if color != nil { return 1 }
        switch looks {
        case .bold: return 2
        case .code: return 3
        case .italic: return 4
        case .strike: return 5
        case .underline: return 6
        default: return 1
        }
    }
}

nonisolated extension [RichMark] {
    var looks: RichLooks { reduce(into: []) { $0.formUnion($1.looks) } }
    var link: String? { last { $0.link != nil }?.link }
    var color: String? { last { $0.color != nil }?.color }

    /// With `mark` in its place among the others.
    func adding(_ mark: RichMark) -> [RichMark] {
        guard !contains(mark) else { return self }
        var marks = self
        marks.insert(mark, at: (marks.lastIndex { $0.rank <= mark.rank } ?? -1) + 1)
        return marks
    }

    func removing(_ looks: RichLooks) -> [RichMark] { compactMap { $0.without(looks) } }

    func withoutLink() -> [RichMark] { filter { $0.link == nil } }
}

nonisolated private extension RichMark {
    /// The mark without these looks. A tag that does more keeps the rest of its style.
    func without(_ gone: RichLooks) -> RichMark? {
        guard !looks.isDisjoint(with: gone) else { return self }
        var mark = self
        mark.looks.subtract(gone)
        let properties: [(RichLooks, String)] = [
            (.bold, "font-weight"), (.italic, "font-style"), (.underline, "text-decoration"), (.strike, "text-decoration"),
        ]
        let tree = HTMLTree(tag.open)
        guard let id = tree.top.first, let name = tree.name(of: id), let style = tree.attribute("style", of: id) else {
            return link == nil && color == nil ? nil : mark
        }
        let dropped = Set(properties.filter { gone.contains($0.0) }.map(\.1))
        let rest = style.split(separator: ";").filter { declaration in
            let property = HTMLText.trimmed(String(declaration.prefix { $0 != ":" })).lowercased()
            return !property.isEmpty && !dropped.contains(where: { property.hasPrefix($0) })
        }
        guard name == "span" || name == "font" || name == "a" else { return link == nil && color == nil ? nil : mark }
        let attributes = tree.attributes(of: id).compactMap { attribute in
            guard attribute.name == "style" else { return attribute }
            return rest.isEmpty ? nil : HTMLTree.Attribute(name: "style", value: rest.joined(separator: ";"))
        }
        if attributes.isEmpty { return nil }
        mark.tag.open = HTMLTree.tag(name, attributes)
        return mark
    }
}
