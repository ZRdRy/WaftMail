import SwiftUI

/// Keeping the message among the drafts: by itself when typing pauses, and when its page closes.
extension ComposeModel {
    /// Between two attempts, after one that failed.
    static let retryDelay = Duration.seconds(5)

    func saveSoon(after delay: Duration = .milliseconds(600)) {
        pause?.cancel()
        pause = Task {
            try? await Task.sleep(for: delay)
            if !Task.isCancelled { await save(isTyping: true) }
        }
    }

    /// Keeps what is new in the message. Returns whether everything is safe now. The mail server
    /// gets it at once, unless it `isTyping`.
    @discardableResult
    func save(isTyping: Bool = false) async -> Bool {
        pause?.cancel()
        guard phase == .ready, !isSending, !isDiscarded else { return true }
        let request = request, changes = changes
        guard request != kept || !hasDraft || (isHeldBack && !isTyping) else {
            isSaved = true
            return true
        }
        // Nobody would miss a message that is as it came. A draft is kept as it is now all the
        // same: what was written meanwhile and taken back must not stay in it.
        guard !isUntouched || (kind == .draft && hasDraft && !isEmpty) else { return true }
        do {
            let id = try await lane.run { [core] in try await core.saveDraft(request, isTyping: isTyping) }
            (self.id, hasDraft, kept, isHeldBack, saveProblem) = (id, true, request, isTyping, nil)
            if changes == self.changes { isSaved = true }
            await dropReplacedDraft()
            return true
        } catch {
            saveProblem = error.localizedDescription
            if ComposeDesk.shared.holds(self) { saveSoon(after: Self.retryDelay) }
            return false
        }
    }

    /// Keeps the message before the app may be stopped.
    func saveBeforeSleep() {
        guard phase == .ready else { return }
        let time = UIApplication.shared.beginBackgroundTask()
        Task {
            await save()
            UIApplication.shared.endBackgroundTask(time)
        }
    }

    /// A draft that was only on the server lives on here, once it is safe. There must not be two.
    func dropReplacedDraft() async {
        guard let old = replacedDraft else { return }
        replacedDraft = nil
        _ = try? await lane.run { [core] in try await core.discardDrafts(threadIds: [], messageId: old) }
    }

    /// Takes the message out of the drafts. The result brings it back.
    func discard() async throws -> DiscardedDrafts? {
        pause?.cancel()
        isDiscarded = true
        guard let draft = hasDraft ? id : replacedDraft else { return nil }
        do {
            let gone = try await lane.run { [core] in try await core.discardDrafts(threadIds: [], messageId: draft) }
            (hasDraft, kept, isSaved) = (false, nil, false)
            return gone
        } catch {
            isDiscarded = false
            throw error
        }
    }
}
