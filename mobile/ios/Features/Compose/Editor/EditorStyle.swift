import SwiftUI
import UIKit

/// The sizes and colours of the text being written.
struct EditorStyle: Equatable {
    /// Grows with the reader's text size.
    var scale: CGFloat = 1
    var width: CGFloat = 362
    var isDark = false
    /// For a text that is only quoted.
    var isQuiet = false

    static let quoteBar: CGFloat = 3
    private static let quoteIndent: CGFloat = 15, listIndent: CGFloat = 24, codeIndent: CGFloat = 12
    static let codePadding: CGFloat = 10
    static let ruleHeight: CGFloat = 29

    private struct Metrics {
        var size: CGFloat, height: CGFloat
        var weight = UIFont.Weight.regular
        var isMono = false
    }

    private func metrics(of line: LineStyle) -> Metrics {
        switch line.kind {
        case .heading(1): Metrics(size: 25, height: 33, weight: .bold)
        case .heading(2): Metrics(size: 21, height: 29, weight: .bold)
        case .heading: Metrics(size: 18, height: 27, weight: .bold)
        default: line.isCode ? Metrics(size: 14, height: 21, isMono: true) : Metrics(size: 17, height: 27)
        }
    }

    func lineHeight(of line: LineStyle) -> CGFloat { (metrics(of: line).height * scale).rounded() }

    /// The text view puts letters at the bottom of a line that is higher than they need. Moved up by
    /// this much, they stand in its middle.
    var lift: CGFloat { ((lineHeight(of: LineStyle()) - font(of: LineStyle()).lineHeight) / 2).rounded() }

    func font(of line: LineStyle, _ looks: RichLooks = []) -> UIFont {
        let metrics = metrics(of: line)
        let isMono = metrics.isMono || looks.contains(.code)
        let size = metrics.size * scale * (isMono && !metrics.isMono ? 0.9 : 1)
        let weight = looks.contains(.bold) ? UIFont.Weight.bold : metrics.weight
        let font = isMono ? UIFont.monospacedSystemFont(ofSize: size, weight: weight) : UIFont.systemFont(ofSize: size, weight: weight)
        guard looks.contains(.italic), let slanted = font.fontDescriptor.withSymbolicTraits(font.fontDescriptor.symbolicTraits.union(.traitItalic)) else {
            return font
        }
        return UIFont(descriptor: slanted, size: size)
    }

    /// Where the text of a line begins, and what stands in front of it.
    func indent(of line: LineStyle) -> CGFloat { indents(of: line).last ?? 0 }

    /// The text's beginning inside each of the line's boxes, outermost first, after 0 for none.
    func indents(of line: LineStyle) -> [CGFloat] {
        line.boxes.reduce(into: [0]) { indents, box in
            let step: CGFloat = switch box.kind {
            case .quote: Self.quoteIndent
            case .bullets, .numbers: (Self.listIndent * scale).rounded()
            case .code: Self.codeIndent
            case .item, .plain: 0
            }
            indents.append((indents.last ?? 0) + step)
        }
    }

    func paragraph(of line: LineStyle, after previous: LineStyle?, before next: LineStyle?) -> NSParagraphStyle {
        let paragraph = NSMutableParagraphStyle()
        let height = line.kind == .rule ? Self.ruleHeight : line.kind == .island ? 0 : lineHeight(of: line)
        paragraph.minimumLineHeight = height
        paragraph.maximumLineHeight = height
        paragraph.firstLineHeadIndent = indent(of: line)
        paragraph.headIndent = paragraph.firstLineHeadIndent
        if line.isCode { paragraph.tailIndent = -Self.codeIndent }
        paragraph.lineBreakStrategy = [.standard, .pushOut]
        if let previous, previous.isParagraph, line.isParagraph, previous.boxes == line.boxes { paragraph.paragraphSpacingBefore = 12 }
        paragraph.paragraphSpacingBefore += edge(of: line, towards: previous)
        paragraph.paragraphSpacing = edge(of: line, towards: next)
        return paragraph
    }

    /// The room a quote or a code block keeps at its first and last line.
    private func edge(of line: LineStyle, towards other: LineStyle?) -> CGFloat {
        let ids = Set(other?.boxes.map(\.id) ?? [])
        let ending = line.boxes.filter { !ids.contains($0.id) }
        if ending.contains(where: { $0.kind == .code }) { return Self.codePadding + 6 }
        return ending.contains { $0.kind == .quote } ? 6 : 0
    }

    func attributes(of line: LineStyle, marks: [RichMark], paragraph: NSParagraphStyle) -> [NSAttributedString.Key: Any] {
        let looks = marks.looks
        var attributes: [NSAttributedString.Key: Any] = [
            .line: LineBox(line), .marks: MarksBox(marks), .font: font(of: line, looks), .paragraphStyle: paragraph,
            .foregroundColor: line.isQuote || isQuiet ? Self.quiet : Self.ink,
        ]
        if looks.contains(.underline) { attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue }
        if looks.contains(.strike) { attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
        if let color = marks.color.flatMap(CSSColor.init) { attributes[.foregroundColor] = color.readable(isDark: isDark) }
        if marks.link != nil {
            attributes[.foregroundColor] = Self.link
            attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue
        }
        if looks.contains(.code) { attributes[.backgroundColor] = Self.wash }
        return attributes
    }

    nonisolated static let ink = UIColor(Color.ink), quiet = UIColor(Color.ink2)
    nonisolated static let link = UIColor(Color.brandText), wash = UIColor(Color.wash), hairline = UIColor(Color.hairline)
}

extension NSAttributedString.Key {
    /// What the line is, a `LineBox`. All characters of a line carry the same one.
    static let line = NSAttributedString.Key("waft.line")
    /// The marks around a character, a `MarksBox`.
    static let marks = NSAttributedString.Key("waft.marks")
}

/// Values of the text model as attributes: equal ones count as one run.
nonisolated final class LineBox: NSObject {
    let style: LineStyle
    init(_ style: LineStyle) { self.style = style }
    override func isEqual(_ object: Any?) -> Bool { (object as? LineBox)?.style == style }
    override var hash: Int { style.hashValue }
}

nonisolated final class MarksBox: NSObject {
    let marks: [RichMark]
    init(_ marks: [RichMark]) { self.marks = marks }
    override func isEqual(_ object: Any?) -> Bool { (object as? MarksBox)?.marks == marks }
    override var hash: Int { marks.hashValue }
}

/// A colour written in HTML.
nonisolated struct CSSColor: Hashable {
    var red: Double, green: Double, blue: Double
    var opacity = 1.0

    init?(_ text: String) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if text.hasPrefix("#") {
            var digits = Array(text.dropFirst())
            if digits.count == 3 || digits.count == 4 { digits = digits.flatMap { [$0, $0] } }
            guard digits.count == 6 || digits.count == 8, let value = UInt64(String(digits.prefix(6)), radix: 16) else { return nil }
            (red, green, blue) = (Double(value >> 16 & 255) / 255, Double(value >> 8 & 255) / 255, Double(value & 255) / 255)
        } else if text.hasPrefix("rgb"), let open = text.firstIndex(of: "("), let close = text.lastIndex(of: ")"), open < close {
            let parts = text[text.index(after: open)..<close].split { " ,/".contains($0) }.map { part in
                part.hasSuffix("%") ? (Double(part.dropLast()) ?? 0) / 100 * 255 : Double(part) ?? 0
            }
            guard parts.count >= 3 else { return nil }
            (red, green, blue) = (parts[0] / 255, parts[1] / 255, parts[2] / 255)
            if parts.count > 3 { opacity = parts[3] }
        } else if let value = Self.names[text] {
            (red, green, blue) = (Double(value >> 16 & 255) / 255, Double(value >> 8 & 255) / 255, Double(value & 255) / 255)
        } else {
            return nil
        }
    }

    /// The colour as it can be read on the page. Black text is written for white paper: on dark
    /// paper it takes the colour of the text, and dark colours get lighter.
    func readable(isDark: Bool) -> UIColor {
        let (high, low) = (max(red, green, blue), min(red, green, blue))
        if high - low < 0.12 { return high < 0.35 || (isDark && high < 0.6) || (!isDark && high > 0.85) ? EditorStyle.ink : color }
        let brightness = 0.3 * red + 0.59 * green + 0.11 * blue
        if isDark, brightness < 0.5 { return mixed(with: 1, (0.5 - brightness) / (1 - brightness)) }
        if !isDark, brightness > 0.8 { return mixed(with: 0, (brightness - 0.6) / brightness) }
        return color
    }

    private var color: UIColor { UIColor(red: red, green: green, blue: blue, alpha: max(opacity, 0.5)) }

    private func mixed(with other: Double, _ part: Double) -> UIColor {
        func mix(_ value: Double) -> Double { value + (other - value) * part }
        return UIColor(red: mix(red), green: mix(green), blue: mix(blue), alpha: 1)
    }

    private static let names: [String: Int] = [
        "black": 0x000000, "white": 0xffffff, "gray": 0x808080, "grey": 0x808080, "silver": 0xc0c0c0, "red": 0xff0000, "maroon": 0x800000,
        "orange": 0xffa500, "yellow": 0xffff00, "olive": 0x808000, "green": 0x008000, "lime": 0x00ff00, "teal": 0x008080, "aqua": 0x00ffff,
        "cyan": 0x00ffff, "blue": 0x0000ff, "navy": 0x000080, "purple": 0x800080, "fuchsia": 0xff00ff, "magenta": 0xff00ff, "pink": 0xffc0cb,
        "brown": 0xa52a2a, "darkgray": 0xa9a9a9, "darkgrey": 0xa9a9a9, "dimgray": 0x696969, "darkblue": 0x00008b, "darkred": 0x8b0000,
        "darkgreen": 0x006400, "crimson": 0xdc143c, "tomato": 0xff6347, "gold": 0xffd700, "indigo": 0x4b0082, "violet": 0xee82ee,
    ]
}
