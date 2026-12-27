import SwiftUI

/// The place of the reader while no mail is open. An iPhone Duo opens the envelope as it unfolds.
struct NothingOpen: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Open where nothing folds. When it comes up because the display is being unfolded, it is
    /// still shut, and follows from there.
    @State private var openness = Fold.isUnfolding ? 0 : Fold.openness
    /// The display takes a moment to light up, and nobody would see it open.
    @State private var isDark = Fold.isUnfolding

    var body: some View {
        VStack(spacing: 6) {
            OpeningEnvelope(openness: reduceMotion ? 1 : openness ?? 1)
            Text("选一封邮件来读").font(17, .medium).foregroundStyle(.ink3)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background { Color.paper.ignoresSafeArea() }
        .onUnfolding { now in if !isDark { follow(now) } }
        .task {
            guard isDark else { return }
            try? await Task.sleep(for: .milliseconds(400))
            isDark = false
            follow(Fold.openness)
        }
    }

    private func follow(_ now: Double?) {
        withAnimation(openness == nil ? nil : .smooth(duration: 0.7)) { openness = now }
    }
}
