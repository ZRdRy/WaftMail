import SwiftUI

/// A finger that moves something sideways. When it sets out up or down it is left to whatever
/// scrolls there, which in turn waits until this is decided.
struct SidewaysPan: UIGestureRecognizerRepresentable {
    var onBegan: () -> Void
    var onMoved: (_ translation: CGSize) -> Void
    /// `velocity`: sideways, in points per second; `nil` when something else took the touch away.
    var onEnded: (_ velocity: CGFloat?) -> Void

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let pan = UIPanGestureRecognizer()
        pan.maximumNumberOfTouches = 1
        pan.delegate = context.coordinator
        return pan
    }

    func handleUIGestureRecognizerAction(_ pan: UIPanGestureRecognizer, context: Context) {
        switch pan.state {
        case .began:
            // What moved until it was recognized would be a jump.
            pan.setTranslation(.zero, in: nil)
            onBegan()
        case .changed:
            let moved = pan.translation(in: nil)
            onMoved(CGSize(width: moved.x, height: moved.y))
        case .ended:
            onEnded(pan.velocity(in: nil).x)
        case .cancelled, .failed:
            onEnded(nil)
        default:
            break
        }
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let pan = recognizer as? UIPanGestureRecognizer else { return true }
            let moved = pan.translation(in: nil), velocity = pan.velocity(in: nil)
            return abs(moved.x) + abs(velocity.x) > abs(moved.y) + abs(velocity.y)
        }

        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            other.view is UIScrollView && other is UIPanGestureRecognizer
        }
    }
}
