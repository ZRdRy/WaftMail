import Foundation

/// Mail that came as text alone, as HTML for the mail page: paragraphs instead of lines, and what
/// is quoted from earlier mail marked as such.
nonisolated enum PlainMail {
    /// The mail code keeps text-only mail in a `<pre>` of its own, or without any HTML.
    static func isPlain(_ html: String) -> Bool {
        html.isEmpty || html.hasPrefix("<pre style=\"white-space:pre-wrap")
    }

    static func html(_ text: String) -> String {
        let lines = text.replacingOccurrences(of: "\r\n", with: "\n").split(separator: "\n", omittingEmptySubsequences: false)
        let history = historyStart(lines)
        let width = lines[..<history].filter { !isQuoted($0) }.map(\.count).max() ?? 0
        var html = "<div class=\"text\">" + blocks(lines[..<history], width: width) + "</div>"
        if history < lines.count {
            html += "<div class=\"text waftmail-quote-block\">" + blocks(lines[history...], width: 0) + "</div>"
        }
        return html
    }

    // MARK: Quoted mail

    private static func isQuoted(_ line: Substring) -> Bool { line.utf8.first == UInt8(ascii: ">") }

    private static func isBlank(_ line: Substring) -> Bool { line.allSatisfy(\.isWhitespace) }

    /// Where the mail this one answers begins: at the line some programs put above it, or with the
    /// quoted lines at the end and the words that introduce them.
    private static func historyStart(_ lines: [Substring]) -> Int {
        if let divider = lines.firstIndex(where: isDivider) { return divider }
        guard let last = lines.lastIndex(where: { !isBlank($0) }), isQuoted(lines[last]) else { return lines.count }
        var start = last
        while start > 0, isQuoted(lines[start - 1]) || isBlank(lines[start - 1]) { start -= 1 }
        guard start > 0, let end = lines[start - 1].last(where: { !$0.isWhitespace }), end == ":" || end == "：" else { return start }
        // "On Monday, Ana <ana@example.com> wrote:" may have been broken into two lines.
        let isComplete = lines[start - 1].contains(where: \.isNumber)
        let isBroken = !isComplete && start > 1 && !isBlank(lines[start - 2]) && lines[start - 2].contains(where: \.isNumber)
        return isBroken ? start - 2 : start - 1
    }

    private static func isDivider(_ line: Substring) -> Bool {
        guard line.utf8.count < 200, line.first(where: { !$0.isWhitespace }) == "-" else { return false }
        return line.contains(divider)
    }

    private static var divider: Regex<Substring> {
        #/^\s*-{2,}\s*(?:Original Message|Forwarded message|原始邮件|回复的原邮件|转发的邮件|转发邮件信息|Ursprüngliche Nachricht|Message d'origine|Mensaje original|元のメッセージ)\s*-{2,}/#
            .ignoresCase()
    }

    // MARK: Paragraphs

    private static func blocks(_ lines: ArraySlice<Substring>, width: Int) -> String {
        var html = ""
        var paragraph: [Substring] = []
        var quote: [Substring] = []
        func finishParagraph() {
            if !paragraph.isEmpty { html += "<p>" + joined(paragraph, width: width) + "</p>" }
            paragraph = []
        }
        func finishQuote() {
            if !quote.isEmpty { html += "<blockquote>" + blocks(quote[...], width: 0) + "</blockquote>" }
            quote = []
        }
        for line in lines {
            if isQuoted(line) {
                finishParagraph()
                let inner = line.dropFirst()
                quote.append(inner.first == " " ? inner.dropFirst() : inner)
            } else {
                finishQuote()
                if isBlank(line) { finishParagraph() } else { paragraph.append(line) }
            }
        }
        finishParagraph()
        finishQuote()
        return html
    }

    /// Old programs break lines at a fixed width. Where the next word would not have fitted, the
    /// break is one of those, and the paragraph goes on.
    private static func joined(_ lines: [Substring], width: Int) -> String {
        var html = ""
        for (n, line) in lines.enumerated() {
            html += MailPage.escaped(String(line))
            guard n + 1 < lines.count else { break }
            let next = lines[n + 1]
            let word = next.prefix { !$0.isWhitespace }
            let isBroken = (55...100).contains(width) && line.count > 40 && line.count + 1 + word.count > width
                && line.last?.isASCII == true && next.first?.isASCII == true && next.first?.isLetter == true
            html += isBroken ? " " : "<br>"
        }
        return html
    }
}
