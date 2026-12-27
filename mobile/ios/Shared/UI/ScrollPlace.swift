import SwiftUI

/// Where a page is scrolled to. A window that changes its shape, as when an iPhone Duo is folded,
/// draws its pages anew in other places. A page that keeps this goes on where it was.
final class ScrollPlace {
    private enum Place {
        case row(IndexPath, above: CGFloat)
        case offset(CGFloat)
    }

    private weak var scrollView: UIScrollView?
    private var place: Place?
    /// The scroll view is not at its place yet; it was only just drawn.
    private var isOnItsWay = false

    /// The page is in this scroll view from now on.
    func follow(_ scrollView: UIScrollView) {
        guard scrollView !== self.scrollView else { return }
        remember()
        self.scrollView = scrollView
        guard let place else { return }
        isOnItsWay = true
        // Its rows are only there after this turn.
        DispatchQueue.main.async { [self] in
            guard scrollView === self.scrollView else { return }
            isOnItsWay = false
            Self.go(to: place, in: scrollView)
        }
    }

    /// To be called when the scrolling has come to rest.
    func remember() {
        guard let scrollView, scrollView.window != nil, !isOnItsWay else { return }
        let edge = scrollView.contentOffset.y + scrollView.adjustedContentInset.top
        guard edge > 1 else { return place = nil }
        if let list = scrollView as? UICollectionView {
            // The row at the edge: on a page of another width it is at another height.
            let rows = list.indexPathsForVisibleItems.compactMap(list.layoutAttributesForItem).filter { $0.frame.maxY > edge }
            guard let first = rows.min(by: { $0.frame.minY < $1.frame.minY }) else { return }
            place = .row(first.indexPath, above: edge - first.frame.minY)
        } else {
            place = .offset(edge)
        }
    }

    #if DEBUG
    func scroll(to offset: CGFloat) {
        guard let scrollView else { return }
        scrollView.contentOffset.y = offset - scrollView.adjustedContentInset.top
        remember()
    }
    #endif

    private static func go(to place: Place, in scrollView: UIScrollView) {
        scrollView.layoutIfNeeded()
        let top = scrollView.adjustedContentInset.top
        switch place {
        case .offset(let edge):
            let end = scrollView.contentSize.height + scrollView.adjustedContentInset.bottom - scrollView.bounds.height
            scrollView.contentOffset.y = max(-top, min(edge - top, end))
        case .row(let row, let above):
            guard let list = scrollView as? UICollectionView, row.section < list.numberOfSections, row.item < list.numberOfItems(inSection: row.section)
            else { return }
            list.scrollToItem(at: row, at: .top, animated: false)
            list.layoutIfNeeded()
            if let frame = list.layoutAttributesForItem(at: row)?.frame { list.contentOffset.y = frame.minY + min(above, frame.height) - top }
        }
    }
}

extension View {
    /// Goes on where the page was scrolled to. There has to be a `ScrollFinder` in it.
    func remembers(_ place: ScrollPlace) -> some View {
        onScrollPhaseChange { _, phase in if phase == .idle { place.remember() } }
    }
}

/// Finds the scroll view it is in.
struct ScrollFinder: UIViewRepresentable {
    var found: (UIScrollView) -> Void

    init(_ found: @escaping (UIScrollView) -> Void) { self.found = found }

    init(_ place: ScrollPlace) { found = { place.follow($0) } }

    final class Finder: UIView {
        var found: (UIScrollView) -> Void = { _ in }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard window != nil else { return }
            var view = superview
            while let current = view {
                if let scrollView = current as? UIScrollView { return found(scrollView) }
                view = current.superview
            }
        }
    }

    func makeUIView(context: Context) -> Finder {
        let finder = Finder()
        finder.found = found
        finder.isUserInteractionEnabled = false
        finder.isAccessibilityElement = false
        return finder
    }

    func updateUIView(_ finder: Finder, context: Context) {}
}
