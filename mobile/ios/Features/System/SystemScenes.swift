#if DEBUG
import UIKit

/// The states of this area for screenshots and tests.
enum SystemScenes {
    static func show(_ name: String, in app: AppModel) async -> Bool {
        switch name {
        case "otp":
            try? await app.core.demoReceive()
        case "facelock":
            app.lockNow()
        case "lockscreen":
            // Allow notifications and leave the app: they come a few seconds later.
            await UIApplication.shared.isLeft()
            for words in ["包裹", "周五评审"] {
                if let letter = await app.sample(words) { await MailNotices.shared.post(letter) }
            }
            try? await app.core.demoReceive()
        default:
            return false
        }
        return true
    }
}

private extension UIApplication {
    /// Waits until the app has left the screen, and a moment more.
    func isLeft() async {
        let time = BackgroundTime("Scene")
        while applicationState != .background { try? await Task.sleep(for: .milliseconds(200)) }
        try? await Task.sleep(for: .seconds(2))
        Task {
            try? await Task.sleep(for: .seconds(15))
            time.end()
        }
    }
}
#endif
