import SwiftUI
import UIKit

/// Something in the text that is not text: a picture, a line across the page, or HTML that cannot
/// be edited here. It keeps its HTML.
final class EditorObject: NSTextAttachment {
    enum Kind: Equatable { case inline, rule, island }

    let html: String
    let kind: Kind

    init(html: String, kind: Kind, style: EditorStyle) {
        self.html = html
        self.kind = kind
        super.init(data: nil, ofType: nil)
        redraw(style)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    /// Draws the object for the current width, text size and appearance.
    func redraw(_ style: EditorStyle) {
        switch kind {
        case .rule:
            // The line itself is drawn behind the text.
            image = UIImage()
            bounds = CGRect(x: 0, y: 0, width: max(20, style.width), height: 1)
        case .island:
            let words = HTMLText.readable(html).split(whereSeparator: \.isWhitespace).prefix(20).joined(separator: " ")
            draw(card: words.isEmpty ? String(localized: "原来的排版") : words, icon: "tablecells", width: style.width - 1, style)
        case .inline:
            if let picture = Self.picture(in: html) {
                let shown = Self.size(of: picture, in: html, width: style.width)
                image = picture
                bounds = CGRect(origin: .zero, size: shown)
            } else {
                let tree = HTMLTree(html)
                let name = tree.top.first.flatMap { tree.attribute("alt", of: $0) } ?? ""
                draw(card: name.isEmpty ? String(localized: "图片") : name, icon: "photo", width: nil, style)
            }
        }
    }

    /// A small card that stands for what cannot be shown.
    private func draw(card text: String, icon: String, width: CGFloat?, _ style: EditorStyle) {
        let font = UIFont.systemFont(ofSize: 14 * style.scale)
        let height = (width == nil ? 30 : 46) * style.scale
        let symbol = UIImage(systemName: icon, withConfiguration: UIImage.SymbolConfiguration(font: font))
        let symbolWidth = symbol?.size.width ?? 0
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        let traits = UITraitCollection(userInterfaceStyle: style.isDark ? .dark : .light)
        let colour = EditorStyle.quiet.resolvedColor(with: traits)
        let label = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: colour, .paragraphStyle: paragraph])
        let size = CGSize(width: width ?? min(style.width - 1, 12 + symbolWidth + 7 + ceil(label.size().width) + 12), height: height)
        image = UIGraphicsImageRenderer(size: size).image { _ in
            EditorStyle.wash.resolvedColor(with: traits).setFill()
            UIBezierPath(roundedRect: CGRect(origin: .zero, size: size), cornerRadius: width == nil ? height / 2 : 12).fill()
            if let symbol = symbol?.withTintColor(colour, renderingMode: .alwaysOriginal) {
                symbol.draw(at: CGPoint(x: 12, y: (height - symbol.size.height) / 2))
            }
            let left = 12 + symbolWidth + 7
            label.draw(with: CGRect(x: left, y: (height - font.lineHeight) / 2, width: size.width - left - 12, height: font.lineHeight + 2),
                       options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine], context: nil)
        }
        bounds = CGRect(x: 0, y: width == nil ? -9 * style.scale : 0, width: size.width, height: size.height)
        accessibilityLabel = text
    }

    /// A picture that is part of the mail itself. Pictures on the web are not fetched.
    private static func picture(in html: String) -> UIImage? {
        let tree = HTMLTree(html)
        guard let id = tree.top.first, tree.name(of: id) == "img", let source = tree.attribute("src", of: id), source.lowercased().hasPrefix("data:image/"),
              let comma = source.firstIndex(of: ","), source[..<comma].lowercased().hasSuffix(";base64"),
              let data = Data(base64Encoded: String(source[source.index(after: comma)...]), options: .ignoreUnknownCharacters) else { return nil }
        return UIImage(data: data)
    }

    private static func size(of picture: UIImage, in html: String, width: CGFloat) -> CGSize {
        let tree = HTMLTree(html)
        let written = tree.top.first.flatMap { tree.attribute("width", of: $0) }.flatMap { Double($0.replacingOccurrences(of: "px", with: "")) }
        let natural = max(1, picture.size.width)
        let shown = min(width - 1, written.map { CGFloat($0) } ?? natural)
        return CGSize(width: shown, height: picture.size.height * shown / natural)
    }
}
