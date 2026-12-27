import UIKit

/// Keeps iOS from suspending the app while something is being finished: about half a minute
/// after it left the screen.
final class BackgroundTime {
    private var id = UIBackgroundTaskIdentifier.invalid

    /// `isUp` runs when the time is over before `end()` was called.
    init(_ name: String, isUp: @escaping () -> Void = {}) {
        id = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in
            isUp()
            self?.end()
        }
    }

    func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }
}
