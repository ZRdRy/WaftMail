import BackgroundTasks
import Observation
import UIKit

/// What happens around the time the app is on the screen: it receives mail as soon as it is
/// back and now and then while it is away, and what the user did last is finished after it left.
final class Presence {
    static let shared = Presence()

    private static let refreshId = "app.waftmail.ios.refresh"

    private let app = AppModel.shared
    private var leaving: Task<Void, Never>?
    private var isOnScreen = false

    /// Before the launch ends: iOS takes no background task later.
    func start() {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: Self.refreshId, using: .main) { task in
            MainActor.assumeIsolated { self.refresh(task) }
        }
        Task {
            // The page tells the mail code when the app comes and goes, but not that it was opened.
            for await isReady in Observations({ self.app.isReady }) where isReady {
                if isOnScreen { try? await app.core.setInUse(true) }
                break
            }
            for await isOffline in Observations({ self.app.isOffline }) where !isOffline { await receive() }
        }
    }

    // MARK: Leaving and coming back

    func didLeaveScreen() {
        isOnScreen = false
        scheduleRefresh()
        guard app.isReady else { return }
        let time = BackgroundTime("Finish") {
            // No time to wait for the countdown of a message: what it would have done happens now.
            // The message itself is safe in the outbox either way.
            self.app.toasts.finish()
            self.leaving?.cancel()
        }
        let end = ContinuousClock.now + .seconds(25)
        leaving = Task {
            await MailNotices.shared.remember()
            await SignInCodes.shared.tellHeld()
            await MailNotices.shared.tidy()
            await app.sendsOut()
            // Whoever left for a page that mails a login code gets it as a notification, while iOS
            // still lets the app run.
            try? await Task.sleep(until: end)
            time.end()
        }
    }

    func willReturnToScreen() {
        isOnScreen = true
        leaving?.cancel()
        MailNotices.shared.didReturn()
        CodeActivity.endStale()
        guard app.isReady else { return }
        Task { await receive() }
        if app.iCloud.isOn { Task { await app.iCloud.sync() } }
    }

    /// Mail that came while the app was away. The connections did not survive that: a mailbox
    /// that still tried an old one gets a second chance.
    private func receive() async {
        guard isOnScreen, app.isReady, !Launch.isDemo else { return }
        try? await app.core.setInUse(true)
        guard (try? await app.core.sync()) == nil else { return }
        try? await Task.sleep(for: .seconds(1.5))
        for status in app.syncStatuses.values where status.state == "error" && !status.needsReauth {
            if isOnScreen, !app.isOffline { _ = try? await app.core.sync(accountId: status.accountId) }
        }
    }

    // MARK: While it is away

    /// iOS decides when, by how the app is used; this is only the earliest time.
    private func scheduleRefresh() {
        let request = BGAppRefreshTaskRequest(identifier: Self.refreshId)
        let quarter = Date.now.addingTimeInterval(15 * 60)
        // A login code on the lock screen should not stay much longer than it is good for.
        request.earliestBeginDate = min(quarter, CodeActivity.current?.content.staleDate ?? quarter)
        Task.detached(priority: .utility) { [request] in try? BGTaskScheduler.shared.submit(request) }
    }

    private func refresh(_ task: BGTask) {
        scheduleRefresh()
        var isDone = false
        func finish(_ success: Bool) {
            guard !isDone else { return }
            isDone = true
            task.setTaskCompleted(success: success)
        }
        let work = Task {
            let received = await receiveInBackground()
            finish(received)
        }
        // Called on any thread.
        task.expirationHandler = { @Sendable in
            Task { @MainActor in
                work.cancel()
                finish(false)
            }
        }
    }

    /// A mailbox that cannot be reached now is tried again next time, without a word about it.
    private func receiveInBackground() async -> Bool {
        CodeActivity.endStale()
        guard await app.isOpened() else { return false }
        // One slow server must not cost the news from the others.
        let received = await within(.seconds(20)) { try? await self.app.core.sync() } ?? nil
        guard !Task.isCancelled else { return false }
        await MailNotices.shared.postArrivals()
        await MailNotices.shared.tidy()
        await app.sendsOut()
        return received != nil
    }
}
