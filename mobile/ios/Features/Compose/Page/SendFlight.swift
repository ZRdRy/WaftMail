import SwiftUI
import UIKit

/// The letter that flies off when a message is sent, above everything on screen.
enum SendFlight {
    static func fly() {
        guard !UIAccessibility.isReduceMotionEnabled,
              let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first(where: { $0.activationState == .foregroundActive })
        else { return }
        let window = UIWindow(windowScene: scene)
        window.windowLevel = .alert - 2
        window.isUserInteractionEnabled = false
        let sky = UIHostingController(rootView: FlyingLetter {
            window.isHidden = true
            // It holds this closure, and the closure the window.
            window.rootViewController = nil
        })
        sky.view.backgroundColor = .clear
        window.rootViewController = sky
        window.isHidden = false
    }
}

private struct FlyingLetter: View {
    var onEnd: () -> Void
    @State private var progress = 0.0

    var body: some View {
        GeometryReader { space in
            Envelope().modifier(Flight(progress: progress, space: space.size))
        }
        .ignoresSafeArea()
        .accessibilityHidden(true)
        .onAppear {
            withAnimation(.spring(response: 0.9, dampingFraction: 1).delay(0.09)) { progress = 1 } completion: { onEnd() }
        }
    }
}

/// From the middle of the screen past its upper right corner, smaller and tilting on the way.
private struct Flight: ViewModifier, Animatable {
    var progress: Double
    var space: CGSize

    var animatableData: Double {
        get { progress }
        set { progress = newValue }
    }

    func body(content: Content) -> some View {
        func between(_ start: Double, _ end: Double, _ part: Double) -> Double { start + (end - start) * part }
        return content
            .scaleEffect(between(1, 0.5, progress))
            .rotationEffect(.degrees(-16 * progress))
            .position(
                x: between(space.width / 2, space.width + 112, progress * progress),
                y: between(space.height * 0.42 + 41, 81, progress))
            .opacity(min(1, progress * 16))
    }
}
