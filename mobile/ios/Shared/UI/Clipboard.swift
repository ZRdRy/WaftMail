import UIKit
import UniformTypeIdentifiers

/// The clipboard, for login codes: they leave it when they are no longer good. Also compiled
/// into CodeNotice.
enum Clipboard {
    /// How long a code is good for, as a rule.
    static let codeLifetime: TimeInterval = 600

    /// Returns whether iOS let it through: it keeps apps in the background away from it, without
    /// saying so.
    @discardableResult static func put(_ code: String) -> Bool {
        let board = UIPasteboard.general
        let before = board.changeCount
        board.setItems(
            [[UTType.utf8PlainText.identifier: code]],
            options: [.expirationDate: Date.now.addingTimeInterval(codeLifetime)]
        )
        // Reading what another app put there would ask the user, so the count comes first.
        return board.changeCount != before && board.string == code
    }
}
