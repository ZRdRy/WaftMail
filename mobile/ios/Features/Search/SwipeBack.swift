import SwiftUI

/// Keeps the swipe back on a page that shows no navigation bar, where the system turns it off:
/// the one from the edge of the screen and the one from anywhere on the page.
struct SwipeBack: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> Controller { Controller() }
    func updateUIViewController(_ controller: Controller, context: Context) {}

    final class Controller: UIViewController {
        private var judges: [Judge] = []

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            guard judges.isEmpty, let navigation = navigationController else { return }
            judges = [navigation.interactivePopGestureRecognizer, navigation.interactiveContentPopGestureRecognizer]
                .compactMap { $0 }
                .map { Judge(of: $0, in: navigation) }
        }

        /// The pages around this one have their bar, and the system decides there.
        override func viewWillDisappear(_ animated: Bool) {
            super.viewWillDisappear(animated)
            judges.forEach { $0.leave() }
            judges = []
        }
    }

    /// Decides about one of the two swipes in place of the system.
    private final class Judge: NSObject, UIGestureRecognizerDelegate {
        private weak var swipe: UIGestureRecognizer?
        private weak var usual: UIGestureRecognizerDelegate?
        private weak var navigation: UINavigationController?

        init(of swipe: UIGestureRecognizer, in navigation: UINavigationController) {
            (self.swipe, self.navigation, usual) = (swipe, navigation, swipe.delegate)
            super.init()
            swipe.delegate = self
        }

        func leave() { swipe?.delegate = usual }

        func gestureRecognizerShouldBegin(_ swipe: UIGestureRecognizer) -> Bool { (navigation?.viewControllers.count ?? 0) > 1 }

        /// Scrolling waits until it is clear that the finger is not on its way back.
        func gestureRecognizer(_ swipe: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            isScrolling(other) && !yields(swipe, to: other)
        }

        func gestureRecognizer(_ swipe: UIGestureRecognizer, shouldRequireFailureOf other: UIGestureRecognizer) -> Bool {
            isScrolling(other) && yields(swipe, to: other)
        }

        private func isScrolling(_ other: UIGestureRecognizer) -> Bool { other === (other.view as? UIScrollView)?.panGestureRecognizer }

        /// A row that scrolls sideways goes before the swipe, unless that comes from the edge.
        private func yields(_ swipe: UIGestureRecognizer, to other: UIGestureRecognizer) -> Bool {
            guard swipe !== navigation?.interactivePopGestureRecognizer, let row = other.view as? UIScrollView else { return false }
            return row.contentSize.width > row.bounds.width
        }
    }
}
