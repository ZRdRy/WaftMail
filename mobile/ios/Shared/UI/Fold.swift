import SwiftUI

/// Where a display folds, as a view sees it.
nonisolated struct Fold: Equatable {
    /// The strip along the fold that nothing should lie on, in the view's own coordinates.
    var frame: CGRect
    /// The display is folded, as a book or a laptop is. While it lies flat, the fold is only its middle.
    var isBent: Bool

    /// How far the display was open when its hinge was last heard: 0 closed, 1 flat. `nil` before
    /// that, and where nothing folds.
    @MainActor static fileprivate(set) var openness: Double? {
        didSet { if let oldValue, let openness, oldValue < 0.2, openness >= 0.2 { unfolded = .now } }
    }

    @MainActor private static var unfolded = Date.distantPast
    /// Somebody is opening the display, or just has.
    @MainActor static var isUnfolding: Bool { Date.now.timeIntervalSince(unfolded) < 2 }

    /// It runs from top to bottom, with a page on the left and one on the right.
    var isUpright: Bool { frame.height > frame.width }

    /// The part of a view, across, that something in the middle can float in without lying on the
    /// fold: of a display that is folded as a book the page on the right, else all of it.
    static func floor(_ width: CGFloat, fold: Fold?) -> ClosedRange<CGFloat> {
        guard let fold, fold.isBent, fold.isUpright, fold.frame.maxX < width else { return 0...max(0, width) }
        return max(0, fold.frame.maxX)...width
    }

    /// As seen from a view around this one, which begins that much further up and to the left.
    func moved(x: CGFloat, y: CGFloat) -> Fold { Fold(frame: frame.offsetBy(dx: x, dy: y), isBent: isBent) }
}

extension GeometryProxy {
    /// The fold that crosses this view; `nil` on a display that does not fold.
    var fold: Fold? {
        guard #available(iOS 27.1, *), let region = reservedRegions(kind: .division, options: .includeInactive).first else { return nil }
        return Fold(frame: region.frame, isBent: region.isActive)
    }

    /// How far what the system itself shows reaches into this view from its two sides: the time and
    /// the signal stand there on an iPhone Duo.
    var taken: EdgeInsets {
        guard #available(iOS 27.1, *) else { return EdgeInsets() }
        return Self.taken(from: size, by: reservedRegions(kind: .occlusion).map(\.frame))
    }

    static func taken(from size: CGSize, by frames: [CGRect]) -> EdgeInsets {
        let own = CGRect(origin: .zero, size: size)
        let near = frames.filter { $0.intersects(own) && $0.width < own.width / 2 }
        return EdgeInsets(
            top: 0, leading: near.filter { $0.minX <= 0 }.map(\.maxX).max() ?? 0,
            bottom: 0, trailing: near.filter { $0.maxX >= own.maxX }.map { own.maxX - $0.minX }.max() ?? 0
        )
    }
}

/// Two pages that share the room: beside each other, or one above the other. They stay the same
/// views when a display is folded or turned, and only move.
struct TwoPages: Layout {
    /// The second page is above the first one, instead of beside it.
    var isStacked = false
    /// Where one page ends and the other begins, on the way across or down. Between them lies the fold.
    var ends: CGFloat
    var begins: CGFloat

    var animatableData: AnimatablePair<CGFloat, CGFloat> {
        get { AnimatablePair(ends, begins) }
        set { (ends, begins) = (newValue.first, newValue.second) }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { proposal.replacingUnspecifiedDimensions() }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let before = isStacked ? CGRect(x: 0, y: 0, width: bounds.width, height: ends) : CGRect(x: 0, y: 0, width: ends, height: bounds.height)
        let after = isStacked
            ? CGRect(x: 0, y: begins, width: bounds.width, height: max(0, bounds.height - begins))
            : CGRect(x: begins, y: 0, width: max(0, bounds.width - begins), height: bounds.height)
        for (view, place) in zip(subviews, isStacked ? [after, before] : [before, after]) {
            view.place(at: CGPoint(x: bounds.minX + place.minX, y: bounds.minY + place.minY), proposal: ProposedViewSize(place.size))
        }
    }
}

extension View {
    /// Follows how far a display is folded open: 0 closed, 1 flat; `nil` where nothing folds. For
    /// effects only, never for where things are.
    @ViewBuilder func onUnfolding(_ act: @escaping (_ openness: Double?) -> Void) -> some View {
        if #available(iOS 27.1, *) {
            onHingeChange { _, now in
                Fold.openness = now.hinge.map { min(max($0.angle.degrees / 180, 0), 1) }
                act(Fold.openness)
            }
        } else {
            self
        }
    }
}
