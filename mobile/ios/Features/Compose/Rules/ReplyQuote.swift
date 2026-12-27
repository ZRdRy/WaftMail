import Foundation

/// The mail that is answered or forwarded, as it stands under the new text. The computer reads and
/// writes the same HTML, so a draft keeps its original on every device.
nonisolated struct ReplyQuote: Hashable, Sendable {
    /// Who wrote when.
    var attribution: String
    var html: String
    var text: String

    /// `nil` when there is nothing to quote.
    init?(of message: MessageDetail, cleaner: HTMLCleaner = .quote, language: String = ReplyQuote.language, timeZone: TimeZone = .current) {
        guard let content = Self.clean(message.htmlBody, fallback: message.textBody, cleaner: cleaner) else { return nil }
        self.init(attribution: Self.attribution(of: message, language: language, timeZone: timeZone), html: content.html, text: content.text)
    }

    init(attribution: String, html: String, text: String) {
        self.attribution = attribution
        self.html = html
        self.text = text
    }

    // MARK: Writing

    private static let marker = "data-waftmail-reply-quote=\"1\""

    /// The block under the text of a message.
    var block: String {
        "<div class=\"gmail_quote\" \(Self.marker) style=\"margin-top:16px\">"
            + "<div class=\"gmail_attr\" data-waftmail-quote-attr=\"1\" style=\"margin-bottom:6px;color:#6e6e73;font-size:12.5px\">"
            + HTMLText.escapeQuote(attribution) + "</div>"
            + "<blockquote type=\"cite\" data-waftmail-quote-body=\"1\" "
            + "style=\"margin:0 0 0 0.8ex;border-left:2px solid #d1d5db;padding-left:1ex\">" + html + "</blockquote></div>"
    }

    /// The same in a plain text mail.
    var plainText: String {
        let lines = HTMLText.lines(HTMLText.trimmingEnd(HTMLText.normalizingNewlines(text))).map { $0.isEmpty ? ">" : "> \($0)" }
        return (attribution.isEmpty ? lines : [attribution] + lines).joined(separator: "\n")
    }

    static func append(_ block: String, toText text: String) -> String {
        let body = HTMLText.trimmingEnd(text)
        return HTMLText.trimmed(body).isEmpty ? block : body + "\n\n" + block
    }

    /// The original as ordinary paragraphs, to be moved into the text.
    var asParagraphs: String {
        var tree = HTMLTree(html)
        let all = tree.elements(in: HTMLTree.root)
        for cell in all where ["td", "th"].contains(tree.name(of: cell)) {
            guard let next = HTMLText.nextElement(after: cell, in: tree), ["td", "th"].contains(tree.name(of: next)) else { continue }
            tree.nodes.append(HTMLTree.Node(content: .text(" · "), parent: cell, source: 0..<0, openingTag: 0..<0))
            tree.nodes[cell].children.append(tree.nodes.count - 1)
        }
        for block in all where ["tr", "div"].contains(tree.name(of: block)) { tree.nodes[block].content = .element("p", []) }
        let inner = HTMLText.trimmed(HTMLCleaner.inlineQuote.clean(tree.innerHTML(of: HTMLTree.root)))
        return (attribution.isEmpty ? "" : "<p>\(HTMLText.escape(attribution))</p>")
            + "<blockquote>\(inner.isEmpty ? HTMLText.paragraphs(text) : inner)</blockquote>"
    }

    // MARK: Reading

    /// The original in a saved draft: `id` is the element that holds it.
    init?(in tree: HTMLTree, at id: Int) {
        guard tree.attribute("data-waftmail-reply-quote", of: id) == "1" else { return nil }
        let elements = tree.elements(in: id)
        let attribution = elements.first { tree.attribute("data-waftmail-quote-attr", of: $0) == "1" }
        let body = elements.first { tree.name(of: $0) == "blockquote" && tree.attribute("data-waftmail-quote-body", of: $0) == "1" }
        guard let body, let content = Self.clean(tree.innerHTML(of: body), fallback: "", cleaner: .forward) else { return nil }
        self.init(attribution: attribution.map { HTMLText.trimmed(tree.text(in: $0)) } ?? "", html: content.html, text: content.text)
    }

    /// The original without what does not belong in an answer, and its text. Without readable HTML,
    /// the text version of the mail stands in.
    static func clean(_ html: String, fallback: String, cleaner: HTMLCleaner = .quote) -> (html: String, text: String)? {
        let fallback = HTMLText.trimmed(fallback)
        let plain = fallback.isEmpty ? nil : (html: HTMLText.paragraphs(fallback), text: fallback)
        if HTMLText.trimmed(html).isEmpty { return plain }
        let tree = cleaner.cleanTree(html)
        let text = HTMLText.readable(tree)
        let hasPicture = tree.nodes.contains { if case .element("img", _) = $0.content { true } else { false } }
        if text.isEmpty, !hasPicture { return plain }
        return (tree.innerHTML(of: HTMLTree.root), fallback.isEmpty ? text : fallback)
    }

    // MARK: Who wrote when

    /// The language the app is shown in.
    static var language: String { Bundle.main.preferredLocalizations.first ?? "zh-Hans" }

    static func attribution(of message: MessageDetail, language: String, timeZone: TimeZone) -> String {
        let sender = self.sender(message.from)
        guard message.date > 0 else { return sender.isEmpty ? "" : "\(sender):" }
        let date = self.date(Date(ms: message.date), language: language, timeZone: timeZone)
        return String(localized: "在 \(date)，\(sender) 写道：")
    }

    static func sender(_ person: Participant) -> String {
        let name = HTMLText.trimmed(person.name), email = HTMLText.trimmed(person.email)
        if !name.isEmpty, !email.isEmpty, name.lowercased() != email.lowercased() { return "\(name) <\(email)>" }
        return email.isEmpty ? name : email
    }

    static func date(_ date: Date, language: String, timeZone: TimeZone) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let parts = calendar.dateComponents([.year, .month, .day, .hour, .minute], from: date)
        let (year, month, day, hour, minute) = (parts.year ?? 1970, parts.month ?? 1, parts.day ?? 1, parts.hour ?? 0, parts.minute ?? 0)
        func two(_ number: Int) -> String { number < 10 ? "0\(number)" : "\(number)" }
        let hour12 = hour % 12 == 0 ? 12 : hour % 12
        let time = "\(two(hour)):\(two(minute))"
        switch language {
        case let code where code.hasPrefix("zh-Hant") || code.hasPrefix("zh-TW") || code.hasPrefix("zh-HK"):
            let period = switch hour {
            case 0...4: "凌晨"
            case 5...7: "清晨"
            case 8...11: "上午"
            case 12: "中午"
            case 13...18: "下午"
            default: "晚上"
            }
            return "\(year)年\(month)月\(day)日 \(period)\(two(hour12)):\(two(minute))"
        case let code where code.hasPrefix("zh") || code.hasPrefix("ja"):
            return "\(year)年\(month)月\(day)日 \(time)"
        case let code where code.hasPrefix("fr"):
            let names = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."]
            return "\(day) \(names[month - 1]) \(year) à \(time)"
        case let code where code.hasPrefix("es"):
            let names = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"]
            return "\(day) \(names[month - 1]) \(year), \(time)"
        default:
            let names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
            return "\(names[month - 1]) \(day), \(year) at \(two(hour12)):\(two(minute)) \(hour < 12 ? "AM" : "PM")"
        }
    }
}
