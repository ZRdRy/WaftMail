import UIKit
import UserNotifications
import UserNotificationsUI

/// The notification of a login code when it is pulled open: the code in large figures, and a
/// button that copies it on the spot. The app itself would have to come to the front for that.
final class CodeNoticeController: UIViewController, UNNotificationContentExtension {
    private let figures = UILabel()
    private var code: String?

    override func viewDidLoad() {
        super.viewDidLoad()
        figures.font = .rounded(38)
        figures.textAlignment = .center
        figures.adjustsFontSizeToFitWidth = true
        figures.minimumScaleFactor = 0.5
        figures.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(figures)
        preferredContentSize = CGSize(width: view.bounds.width, height: 88)
        NSLayoutConstraint.activate([
            figures.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            figures.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 20),
            figures.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -20),
        ])
    }

    func didReceive(_ notification: UNNotification) {
        let info = NoticeInfo(notification.request.content.userInfo)
        code = info.code
        figures.attributedText = NSAttributedString(
            string: info.readable ?? info.code ?? "", attributes: [.kern: 2, .accessibilitySpeechSpellOut: true]
        )
        extensionContext?.notificationActions = [NoticeAction.copied, .archive, .read].map(\.button)
    }

    /// The app hears of it afterwards, and marks the letter read.
    func didReceive(_ response: UNNotificationResponse, completionHandler done: @escaping (UNNotificationContentExtensionResponseOption) -> Void) {
        guard response.actionIdentifier == NoticeAction.copied.rawValue, let code else { return done(.dismissAndForwardAction) }
        guard Clipboard.put(code) else {
            // Then the app's own button has to do it.
            extensionContext?.notificationActions = NoticeKind.code.actions.map(\.button)
            return done(.doNotDismiss)
        }
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        figures.textColor = .systemGreen
        figures.attributedText = NSAttributedString(string: String(localized: "已复制"))
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { done(.dismissAndForwardAction) }
    }
}

private extension UIFont {
    static func rounded(_ size: CGFloat) -> UIFont {
        let font = UIFont.systemFont(ofSize: UIFontMetrics(forTextStyle: .title1).scaledValue(for: size), weight: .semibold)
        return font.fontDescriptor.withDesign(.rounded).map { UIFont(descriptor: $0, size: 0) } ?? font
    }
}
