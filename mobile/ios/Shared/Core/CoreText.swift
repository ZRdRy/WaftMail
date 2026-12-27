import Foundation

/// The mail code writes its messages in Chinese. The table "Core" holds them in the other
/// languages under the same words, with `{0}` for a value (the desktop app's own translations).
nonisolated struct CoreText {
    static func localized(_ message: String) -> String { app.translate(message) }
    /// Whether the mail code's words are shown in another language than its own.
    static var isTranslating: Bool { !app.texts.isEmpty }

    /// Empty in Simplified Chinese, where nothing has to be translated.
    private static let app: CoreText = {
        guard Bundle.main.preferredLocalizations.first != "zh-Hans",
              let file = Bundle.main.url(forResource: "Core", withExtension: "strings"),
              let data = try? Data(contentsOf: file) else { return CoreText(texts: [:]) }
        return CoreText(texts: (try? PropertyListDecoder().decode([String: String].self, from: data)) ?? [:])
    }()

    private struct Pattern {
        var expression: NSRegularExpression
        /// `{0}`, `{1}`… in the order the message says them.
        var values: [String]
        var text: String
    }

    private var texts: [String: String]
    /// The texts with values, the most specific first.
    private var patterns: [Pattern]

    init(texts: [String: String]) {
        self.texts = texts
        patterns = texts.compactMap { key, text -> Pattern? in
            let values = key.matches(of: #/\{\d\}/#)
            guard !values.isEmpty, !key.hasPrefix("{") else { return nil }
            var source = "^", last = key.startIndex
            for value in values {
                source += NSRegularExpression.escapedPattern(for: String(key[last..<value.range.lowerBound])) + "(.+?)"
                last = value.range.upperBound
            }
            source += NSRegularExpression.escapedPattern(for: String(key[last...])) + "$"
            guard let expression = try? NSRegularExpression(pattern: source, options: .dotMatchesLineSeparators) else { return nil }
            return Pattern(expression: expression, values: values.map { String($0.output) }, text: text)
        }
        .sorted { $0.expression.pattern.count > $1.expression.pattern.count }
    }

    func translate(_ message: String) -> String {
        guard !texts.isEmpty, message.contains(where: \.isHan) else { return message }
        if let text = texts[message] { return text }
        // A text with values, "连接成功（模型：deepseek）": each value is a message of its own.
        let whole = NSRange(message.startIndex..., in: message)
        for pattern in patterns {
            guard let match = pattern.expression.firstMatch(in: message, range: whole) else { continue }
            var text = pattern.text
            for (group, value) in pattern.values.enumerated() {
                guard let range = Range(match.range(at: group + 1), in: message) else { continue }
                text = text.replacing(value, with: translate(String(message[range])))
            }
            return text
        }
        // A heading and a detail from elsewhere: "收信失败：connection reset".
        guard let colon = message.firstIndex(where: { $0 == ":" || $0 == "：" }) else { return message }
        let heading = String(message[..<colon])
        let detail = message[message.index(after: colon)...].trimmingCharacters(in: .whitespaces)
        if !heading.contains(where: \.isHan) { return "\(heading): \(translate(detail))" }
        return texts[heading].map { "\($0) · \(translate(detail))" } ?? message
    }
}

nonisolated private extension Character {
    var isHan: Bool { unicodeScalars.contains { (0x3400...0x9FFF).contains($0.value) || (0x20000...0x323AF).contains($0.value) } }
}
