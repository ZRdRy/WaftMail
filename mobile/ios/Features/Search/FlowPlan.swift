import SwiftUI

/// How going through the inbox is laid out on a display: its shape, and the two areas of it.
struct FlowPlan: Equatable {
    enum Shape {
        /// Everything below each other, as on a phone.
        case column
        /// On a display that is wide and low, the buttons stand beside the cards.
        case side
        /// The cards on the left page; on the right one what comes next, and the buttons.
        case pages
        /// Half folded on a table: the cards face the reader, the buttons lie under the hand.
        case laptop
    }

    let shape: Shape
    /// For the cards and what stands above them.
    let cards: CGRect
    /// For the hand: the right page, the end of a low display, or the half on the table.
    let hand: CGRect
    /// Between the edge and the row at the top.
    let top: CGFloat

    init(_ size: CGSize, fold: Fold? = nil, safeTop: CGFloat = 20) {
        // Without the bar of the system it would touch the edge of the display.
        top = max(2, 14 - safeTop)
        let whole = CGRect(origin: .zero, size: size)
        if let fold, fold.isBent, !fold.isUpright {
            shape = .laptop
            cards = Self.middle(of: CGRect(x: 0, y: 0, width: size.width, height: fold.frame.minY))
            hand = CGRect(x: 0, y: fold.frame.maxY, width: size.width, height: max(0, size.height - fold.frame.maxY))
        } else if size.width >= 740 {
            shape = .pages
            let ends = whole.insetBy(dx: max(0, (size.width - Self.widest) / 2), dy: 0)
            let strip = fold.flatMap { $0.isUpright ? $0.frame : nil } ?? CGRect(x: size.width / 2 - 12, y: 0, width: 24, height: 0)
            cards = CGRect(x: ends.minX, y: 0, width: strip.minX - ends.minX, height: size.height)
            hand = CGRect(x: strip.maxX, y: 0, width: ends.maxX - strip.maxX, height: size.height)
        } else if size.height < 480, size.width > size.height {
            shape = .side
            (hand, cards) = whole.divided(atDistance: 116, from: .maxXEdge)
        } else {
            shape = .column
            (cards, hand) = (Self.middle(of: whole), .zero)
        }
    }

    /// Two pages wider than this would be too far apart to see both at once.
    private static let widest: CGFloat = 1132

    /// A letter is easy to read up to this width.
    private static func middle(of area: CGRect) -> CGRect { area.insetBy(dx: max(0, (area.width - 632) / 2), dy: 0) }
}

/// The parts of the page that the layout puts in their places.
nonisolated enum FlowPart { case close, progress, undo, cards, buttons, heading, next, pad }

private nonisolated struct FlowPartKey: LayoutValueKey { static let defaultValue = FlowPart.cards }

extension View {
    func flowPart(_ part: FlowPart) -> some View { layoutValue(key: FlowPartKey.self, value: part) }
}

/// Puts the parts where the plan has room for them. They stay the same views when a display is
/// folded or turned, and only move.
struct FlowLayout: Layout {
    var plan: FlowPlan
    /// Everything is gone through, and nothing is left for the buttons to do.
    var isOver = false

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { proposal.replacingUnspecifiedDimensions() }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        func height(of part: FlowPart, width: CGFloat) -> CGFloat {
            subviews.last { $0[FlowPartKey.self] == part }?.sizeThatFits(ProposedViewSize(width: width, height: nil)).height ?? 0
        }
        let frames = frames(progress: height(of: .progress, width: 200)) { height(of: .buttons, width: $0) }
        for view in subviews {
            let frame = frames[view[FlowPartKey.self]] ?? .zero
            view.place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY), proposal: ProposedViewSize(frame.size))
        }
    }

    /// Where everything goes. `buttons`: how high they are at a width.
    func frames(progress: CGFloat, buttons: (CGFloat) -> CGFloat) -> [FlowPart: CGRect] {
        let cards = plan.cards, hand = plan.hand
        let row = max(44, progress), top = plan.top + row + 20
        func round(at x: CGFloat) -> CGRect { CGRect(x: x, y: plan.top + (row - 44) / 2, width: 44, height: 44) }
        func between(_ from: CGFloat, _ to: CGFloat) -> CGRect { CGRect(x: from, y: plan.top + (row - progress) / 2, width: max(0, to - from), height: progress) }
        func below(_ area: CGRect, from left: CGFloat, to right: CGFloat, until bottom: CGFloat) -> CGRect {
            CGRect(x: left, y: area.minY + top, width: max(0, right - left), height: max(0, bottom - area.minY - top))
        }
        func atBottom(of area: CGRect, from left: CGFloat, to right: CGFloat) -> CGRect {
            let height = buttons(right - left)
            return CGRect(x: left, y: area.maxY - height, width: right - left, height: height)
        }

        var frames: [FlowPart: CGRect] = [.close: round(at: cards.minX + 16)]
        switch plan.shape {
        case .column:
            let keys = atBottom(of: cards, from: cards.minX + 16, to: cards.maxX - 16)
            frames[.undo] = round(at: cards.maxX - 60)
            frames[.progress] = between(cards.minX + 74, cards.maxX - 74)
            frames[.buttons] = keys
            frames[.cards] = below(cards, from: cards.minX + 16, to: cards.maxX - 16, until: keys.minY - 26)
        case .side:
            frames[.undo] = round(at: hand.midX - 22)
            frames[.progress] = between(cards.minX + 74, cards.maxX)
            frames[.buttons] = CGRect(x: hand.minX + 14, y: top - 6, width: hand.width - 28, height: max(0, hand.height - top + 6))
            frames[.cards] = below(cards, from: cards.minX + 16, to: cards.maxX, until: cards.maxY - 20)
        case .pages:
            let keys = atBottom(of: hand, from: hand.minX + 4, to: hand.maxX - 16)
            frames[.undo] = round(at: hand.maxX - 60)
            frames[.progress] = between(cards.minX + 74, cards.maxX - 4)
            frames[.buttons] = keys
            frames[.cards] = below(cards, from: cards.minX + 16, to: cards.maxX - 4, until: cards.maxY - 20)
            frames[.heading] = CGRect(x: hand.minX + 10, y: plan.top, width: max(0, hand.width - 84), height: row)
            frames[.next] = CGRect(x: hand.minX + 4, y: top - 12, width: hand.width - 20, height: max(0, (isOver ? hand.maxY : keys.minY) - 16 - top + 12))
        case .laptop:
            let keys = atBottom(of: hand, from: hand.minX + 16, to: hand.maxX - 16)
            frames[.undo] = round(at: cards.maxX - 60)
            frames[.progress] = between(cards.minX + 74, cards.maxX - 74)
            frames[.buttons] = keys
            frames[.cards] = below(cards, from: cards.minX + 16, to: cards.maxX - 16, until: cards.maxY - 28)
            frames[.pad] = CGRect(x: hand.minX + 16, y: hand.minY + 8, width: hand.width - 32, height: max(0, keys.minY - 14 - hand.minY - 8))
        }
        return frames
    }
}

/// The buttons: in a row, two by two, or below each other over the whole height there is.
struct FlowKeys: Layout {
    var columns: Int
    /// No button is wider than this.
    var widest = CGFloat.infinity
    private let gap: CGFloat = 12

    private func width(in whole: CGFloat) -> CGFloat { min(widest, (whole - gap * CGFloat(columns - 1)) / CGFloat(columns)) }
    private func rows(_ subviews: Subviews) -> CGFloat { CGFloat((subviews.count + columns - 1) / columns) }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let whole = proposal.width ?? 400, rows = rows(subviews)
        let height = subviews.map { $0.sizeThatFits(ProposedViewSize(width: width(in: whole), height: nil)).height }.max() ?? 0
        let least = rows * height + (rows - 1) * gap
        return CGSize(width: whole, height: columns == 1 ? max(least, proposal.height ?? least) : least)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let rows = rows(subviews), width = width(in: bounds.width), height = (bounds.height - (rows - 1) * gap) / rows
        let start = bounds.midX - (width * CGFloat(columns) + gap * CGFloat(columns - 1)) / 2
        for (at, view) in subviews.enumerated() {
            let place = CGPoint(x: start + CGFloat(at % columns) * (width + gap), y: bounds.minY + CGFloat(at / columns) * (height + gap))
            view.place(at: place, proposal: ProposedViewSize(width: width, height: height))
        }
    }
}
