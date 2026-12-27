import SwiftUI

/// Text with the parts that match a search.
nonisolated struct MarkedString: Hashable, Sendable {
    struct Run: Hashable, Sendable {
        var text: String
        var isMarked = false
    }

    private(set) var runs: [Run]

    var text: String { runs.map(\.text).joined() }

    /// Marks every place in `text` where one of `words` stands.
    init(_ text: String, marking words: [String] = []) {
        var marks: [Range<String.Index>] = []
        for word in words where !word.isEmpty {
            var rest = text.startIndex..<text.endIndex
            while let found = text.range(of: word, options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], range: rest), !found.isEmpty {
                marks.append(found)
                rest = found.upperBound..<text.endIndex
            }
        }
        marks.sort { $0.lowerBound < $1.lowerBound }
        runs = []
        var end = text.startIndex
        for mark in marks where mark.upperBound > end {
            let start = max(mark.lowerBound, end)
            append(String(text[end..<start]), isMarked: false)
            append(String(text[start..<mark.upperBound]), isMarked: true)
            end = mark.upperBound
        }
        append(String(text[end...]), isMarked: false)
    }

    /// A snippet as the mail code writes it: each match stands between the characters 1 and 2.
    /// It becomes one line, cut at its start so that the first match is near the front.
    init(snippet: String) {
        runs = []
        var piece = ""
        var isMarked = false
        for char in snippet.split(whereSeparator: \.isWhitespace).joined(separator: " ") {
            guard char == "\u{1}" || char == "\u{2}" else {
                piece.append(char)
                continue
            }
            append(piece, isMarked: isMarked)
            piece = ""
            isMarked = char == "\u{1}"
        }
        append(piece, isMarked: isMarked)
        cutStart()
    }

    private mutating func append(_ text: String, isMarked: Bool) {
        guard !text.isEmpty else { return }
        if let last = runs.indices.last, runs[last].isMarked == isMarked {
            runs[last].text += text
        } else {
            runs.append(Run(text: text, isMarked: isMarked))
        }
    }

    /// A row shows one line: a match far into the text would not be seen.
    private mutating func cutStart() {
        guard runs.count > 1, !runs[0].isMarked else { return }
        // A Chinese character is as wide as two letters.
        func width(_ char: Character) -> Int { char.utf8.count > 2 ? 2 : 1 }
        guard runs[0].text.reduce(0, { $0 + width($1) }) > 28 else { return }
        var room = 20
        let tail = String(runs[0].text.reversed().prefix { char in
            room -= width(char)
            return room >= 0
        }.reversed())
        // Not from the middle of a word.
        let whole = tail.drop { $0.isASCII && $0.isLetter }.drop { $0 == " " }
        runs[0].text = "…" + (whole.isEmpty ? tail : String(whole))
    }
}

/// Shows a `MarkedString` with its matches on a soft yellow.
struct MarkedText: View {
    var string: MarkedString

    init(_ string: MarkedString) { self.string = string }

    init(_ text: String, marking words: [String]) { string = MarkedString(text, marking: words) }

    var body: some View {
        if string.runs.contains(where: \.isMarked) {
            text.textRenderer(MarkRenderer())
        } else {
            Text(verbatim: string.text)
        }
    }

    private var text: Text {
        var whole = LocalizedStringKey.StringInterpolation(literalCapacity: 0, interpolationCount: string.runs.count)
        for run in string.runs {
            let part = Text(verbatim: run.text)
            whole.appendInterpolation(run.isMarked ? part.foregroundStyle(Color(0x1c1400, 0xffe28a)).customAttribute(Mark()) : part)
        }
        return Text(LocalizedStringKey(stringInterpolation: whole))
    }
}

nonisolated private struct Mark: TextAttribute {}

/// Draws the rounded yellow behind the matches.
nonisolated private struct MarkRenderer: TextRenderer {
    private static let fill = Color(light: Color(hex: 0xffe28a), dark: Color(hex: 0xfacc3c, opacity: 0.28))

    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        for line in layout {
            // A match in two fonts, such as letters and Chinese, comes in several runs.
            var mark: CGRect?
            for run in line {
                if run[Mark.self] != nil {
                    mark = mark?.union(run.typographicBounds.rect) ?? run.typographicBounds.rect
                } else {
                    fill(&mark, in: context)
                }
            }
            fill(&mark, in: context)
            for run in line { context.draw(run) }
        }
    }

    private func fill(_ mark: inout CGRect?, in context: GraphicsContext) {
        guard let rect = mark else { return }
        context.fill(Path(roundedRect: rect, cornerRadius: 3), with: .color(Self.fill))
        mark = nil
    }
}
