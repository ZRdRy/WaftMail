import UIKit

/// What stands around the text of lines: bullets and numbers, the bar beside a quote, the ground
/// under code, lines across the page.
final class EditorDecorations: UIView {
    /// A line of the text and where it was laid out.
    struct Line {
        var style: LineStyle
        var top: CGFloat
        var bottom: CGFloat
        /// The middle of its first row of letters.
        var middle: CGFloat
    }

    private enum Piece: Equatable {
        case fill(CGRect, UIColor, radius: CGFloat)
        case ring(CGRect, UIColor)
        case number(String, right: CGFloat, middle: CGFloat, UIFont)
    }

    private var pieces: [Piece] = []

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in self.draw() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    func show(_ lines: [Line], _ style: EditorStyle, width: CGFloat) {
        let new = grounds(lines, style, width: width) + markers(lines, style)
        guard new != pieces else { return }
        pieces = new
        draw()
    }

    // MARK: What there is to draw

    /// Bars and grounds run through all lines of their box.
    private func grounds(_ lines: [Line], _ style: EditorStyle, width: CGFloat) -> [Piece] {
        var pieces: [Piece] = []
        var open: [Int: (left: CGFloat, top: CGFloat, bottom: CGFloat, isCode: Bool)] = [:]
        func close(_ id: Int) {
            guard let box = open.removeValue(forKey: id) else { return }
            if box.isCode {
                let padding = EditorStyle.codePadding
                let frame = CGRect(x: box.left, y: box.top - padding, width: width - box.left, height: box.bottom - box.top + 2 * padding)
                pieces.append(.fill(frame, EditorStyle.wash, radius: 12))
            } else {
                let bar = CGRect(x: box.left, y: box.top, width: EditorStyle.quoteBar, height: box.bottom - box.top)
                pieces.append(.fill(bar, EditorStyle.hairline, radius: 0))
            }
        }
        for line in lines {
            let indents = style.indents(of: line.style)
            let ids = Set(line.style.boxes.map(\.id))
            for id in open.keys where !ids.contains(id) { close(id) }
            for (depth, box) in line.style.boxes.enumerated() where box.kind == .quote || box.kind == .code {
                open[box.id, default: (indents[depth], line.top, line.bottom, box.kind == .code)].bottom = line.bottom
            }
            if line.style.kind == .rule {
                let left = indents.last ?? 0
                pieces.append(.fill(CGRect(x: left, y: (line.top + line.bottom) / 2, width: width - left, height: 1), EditorStyle.hairline, radius: 0))
            }
        }
        for id in Array(open.keys) { close(id) }
        return pieces
    }

    private func markers(_ lines: [Line], _ style: EditorStyle) -> [Piece] {
        var numbers = ListNumbers()
        return lines.compactMap { line in
            guard let marker = numbers.marker(of: line.style) else { return nil }
            let left = style.indent(of: line.style)
            switch marker {
            case .number(let number):
                return .number("\(number).", right: left - 6 * style.scale, middle: line.middle, style.font(of: LineStyle()))
            case .bullet(let depth):
                let size = 5.5 * style.scale
                let frame = CGRect(x: left - 14 * style.scale, y: line.middle - size / 2, width: size, height: size)
                return depth == 2 ? .ring(frame, EditorStyle.ink) : .fill(frame, EditorStyle.ink, radius: depth > 2 ? 0 : size / 2)
            }
        }
    }

    // MARK: Drawing

    private func draw() {
        layer.sublayers = pieces.map { piece in
            let layer: CALayer
            switch piece {
            case .fill(let frame, let color, let radius):
                layer = CALayer()
                layer.frame = frame
                layer.backgroundColor = color.resolvedColor(with: traitCollection).cgColor
                layer.cornerRadius = radius
                layer.cornerCurve = .continuous
            case .ring(let frame, let color):
                layer = CALayer()
                layer.frame = frame
                layer.borderColor = color.resolvedColor(with: traitCollection).cgColor
                layer.borderWidth = 1
                layer.cornerRadius = frame.width / 2
            case .number(let text, let right, let middle, let font):
                let label = CATextLayer()
                let size = (text as NSString).size(withAttributes: [.font: font])
                label.string = NSAttributedString(string: text, attributes: [
                    .font: font, .foregroundColor: EditorStyle.ink.resolvedColor(with: traitCollection),
                ])
                label.contentsScale = traitCollection.displayScale
                label.frame = CGRect(x: right - ceil(size.width), y: middle - size.height / 2, width: ceil(size.width), height: ceil(size.height))
                layer = label
            }
            layer.actions = ["position": NSNull(), "bounds": NSNull(), "onOrderIn": NSNull(), "onOrderOut": NSNull()]
            return layer
        }
    }
}
