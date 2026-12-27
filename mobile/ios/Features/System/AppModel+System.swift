import Observation
import UIKit

extension AppModel {
    var isReady: Bool { if case .ready = phase { true } else { false } }

    /// Waits for the mailbox to be open, and opens it where the app runs without its pages, as it
    /// does in the background. False when it cannot be opened.
    func isOpened() async -> Bool {
        await start()
        for await phase in Observations({ self.phase }) {
            switch phase {
            case .opening: continue
            case .failed: return false
            case .ready: return true
            }
        }
        return false
    }

    /// Goes to a conversation from outside the pages, over whatever is open; without one, to the inbox.
    func open(thread: String?, message: String?, of account: String?) {
        if let scope, let account, scope != account { self.scope = nil }
        let ref = thread.map { Route.thread(ThreadRef(id: $0, messageId: message)) }
        router.show([.list(.inbox)] + [ref].compactMap(\.self))
    }

    /// Waits until what the user did has reached the servers, as far as it does right now.
    func sendsOut() async {
        var last = [0, 0]
        var changedAt = ContinuousClock.now
        while !Task.isCancelled, !isOffline {
            let left = [(try? await core.outboxCount()) ?? 0, (try? await core.pendingChanges()) ?? 0]
            if left == [0, 0] { return }
            if left != last { (last, changedAt) = (left, .now) }
            // What a server refuses for now stays in line. Mail to send is worth all the time there is.
            if left[0] == 0, ContinuousClock.now - changedAt > .seconds(10) { return }
            try? await Task.sleep(for: .milliseconds(400))
        }
    }
}

extension UIApplication {
    /// Waits until the app is in front, for a few seconds at most.
    func becomesActive() async {
        for _ in 0..<80 where applicationState != .active { try? await Task.sleep(for: .milliseconds(50)) }
    }
}
