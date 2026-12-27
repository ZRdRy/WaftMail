import ActivityKit
import Foundation

/// The login code in the system's Dynamic Island and on the lock screen, for when the user
/// leaves for the page that asks for it. At most one.
enum CodeActivity {
    /// The last thing asked for. Each waits for the one before: an end must not overtake a start.
    private static var work: Task<Void, Never>?

    static var current: Activity<SignInCodeAttributes>? {
        Activity<SignInCodeAttributes>.activities.first { $0.activityState == .active || $0.activityState == .stale }
    }

    /// iOS allows this only while the app is in front.
    static func start(_ arrival: SignInCodes.Arrival) {
        guard !arrival.notch.opensLink, AppModel.shared.settings.showNotificationDetails,
              ActivityAuthorizationInfo().areActivitiesEnabled
        else { return }
        let attributes = SignInCodeAttributes(
            sender: arrival.notch.sender, readable: arrival.notch.value, code: arrival.notch.payload,
            threadId: arrival.letter?.id, messageId: arrival.notch.messageId, accountId: arrival.letter?.accountId
        )
        next { await replace(with: attributes, until: arrival.date.addingTimeInterval(Clipboard.codeLifetime)) }
    }

    /// Says so for a moment, then goes.
    static func showCopied() async {
        guard let activity = current else { return }
        await activity.update(ActivityContent(state: SignInCodeAttributes.ContentState(isCopied: true), staleDate: nil))
        try? await Task.sleep(for: .seconds(1.1))
        await activity.end(nil, dismissalPolicy: .immediate)
    }

    static func end() { next { await end { _ in true } } }

    /// Only if it belongs to this conversation.
    static func end(thread: String) { next { await end { $0.attributes.threadId == thread } } }

    /// Only if its code is no longer good.
    static func endStale() { next { await end { $0.content.staleDate.map { $0 < .now } ?? false } } }

    private static func next(_ step: @escaping () async -> Void) {
        let before = work
        work = Task {
            await before?.value
            await step()
        }
    }

    @concurrent private static func replace(with attributes: SignInCodeAttributes, until staleDate: Date) async {
        await end { _ in true }
        _ = try? Activity.request(attributes: attributes, content: ActivityContent(state: SignInCodeAttributes.ContentState(), staleDate: staleDate))
    }

    @concurrent private static func end(where isMeant: @Sendable (Activity<SignInCodeAttributes>) -> Bool) async {
        for activity in Activity<SignInCodeAttributes>.activities where isMeant(activity) { await activity.end(nil, dismissalPolicy: .immediate) }
    }
}
