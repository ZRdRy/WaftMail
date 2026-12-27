import ActivityKit
import AppIntents
import Foundation

/// A login code that stays in the Dynamic Island and on the lock screen while the user is at the
/// page that asks for it. Compiled into the app, which starts it, and into the extension, which
/// draws it.
nonisolated struct SignInCodeAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        var isCopied = false
    }

    var sender: String
    /// The code in groups, as it is read.
    var readable: String
    /// The code as it is pasted.
    var code: String
    /// The letter it came in.
    var threadId: String?
    var messageId: String?
    var accountId: String?

    /// What a tap on it opens: that letter.
    static let url = URL(string: "waft:code")!
}

/// The button on it. iOS runs this in the app, and starts the app in the background if it has to.
nonisolated struct CopySignInCode: LiveActivityIntent {
    static let title: LocalizedStringResource = "复制验证码"
    static let isDiscoverable = false
    /// It comes to the front only where the clipboard cannot be reached without that.
    static let supportedModes: IntentModes = [.background, .foreground(.dynamic)]

    /// Does the copying; set by the app when it starts.
    @MainActor static var run: ((CopySignInCode) async throws -> Void)?

    func perform() async throws -> some IntentResult {
        try await Self.run?(self)
        return .result()
    }
}
