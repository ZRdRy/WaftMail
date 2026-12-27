import SwiftUI

/// What the sorting model is doing, as the mail code reports it. One for the whole app, since
/// events are heard for as long as it runs.
@Observable final class SortingStatus {
    static let shared = SortingStatus(app: .shared)

    /// Shown only once it takes a moment: a few messages are sorted before anyone could read it.
    private(set) var isWorking = false
    /// Why sorting stopped, in words the user can act on.
    private(set) var error: String?
    /// When mail was last sorted, and how much.
    private(set) var sortedAt: Date?
    private(set) var sorted = 0
    /// Older mail is being sorted.
    private(set) var isBackfilling = false
    private(set) var isRetrying = false

    @ObservationIgnored private let app: AppModel
    @ObservationIgnored private var working: Task<Void, Never>?

    private init(app: AppModel) {
        self.app = app
        app.onEvent { [weak self] event in
            switch event {
            case .decisionStatus, .other("decision-backfill"): Task { await self?.load() }
            default: break
            }
        }
    }

    func load() async {
        guard let status = try? await app.core.decisionStatus() else { return }
        error = status.error.map(CoreText.localized)
        sortedAt = status.decided > 0 ? status.checkedAt.map(Date.init(ms:)) : nil
        sorted = status.decided
        if !status.working { isRetrying = false }
        show(working: status.working)
        let isBackfilling = (try? await app.core.decisionBackfill()) ?? false
        if self.isBackfilling, !isBackfilling, error == nil { app.toasts.show("补分拣完成", icon: "sparkles") }
        self.isBackfilling = isBackfilling
    }

    private func show(working isWorking: Bool) {
        guard isWorking else {
            working?.cancel()
            working = nil
            self.isWorking = false
            return
        }
        guard working == nil else { return }
        working = Task {
            try? await Task.sleep(for: .milliseconds(400))
            if !Task.isCancelled { self.isWorking = true }
        }
    }

    func retry() {
        isRetrying = true
        app.attempt {
            do { try await self.app.core.retryDecision() } catch {
                self.isRetrying = false
                throw error
            }
        }
    }

    func toggleBackfill() {
        let start = !isBackfilling
        isBackfilling = start
        app.attempt {
            do { _ = try await self.app.core.decisionBackfill(start: start) } catch {
                self.isBackfilling = !start
                throw error
            }
        }
    }
}
