import SwiftUI

/// Runs one thing at a time for a page or a sheet, and keeps what went wrong with it.
@Observable final class SheetJob {
    private(set) var isRunning = false
    var issue: ConnectionIssue?

    /// `explain` puts an error into plain words.
    func run(_ work: @escaping () async throws -> Void, explain: @escaping (any Error) -> ConnectionIssue) {
        guard !isRunning else { return }
        isRunning = true
        issue = nil
        Task {
            do {
                try await work()
            } catch is CancellationError {
            } catch {
                issue = explain(error)
                Haptic.warning()
            }
            isRunning = false
        }
    }
}

/// The label of a button that says so while it is at work.
struct BusyLabel: View {
    var title: Text
    var busy: Text
    var isBusy: Bool
    var tint: Color

    init(_ title: Text, busy: Text, isBusy: Bool, tint: Color = .white) {
        self.title = title
        self.busy = busy
        self.isBusy = isBusy
        self.tint = tint
    }

    var body: some View {
        if isBusy {
            HStack(spacing: 8) {
                ProgressView().tint(tint)
                busy
            }
        } else {
            title
        }
    }
}
