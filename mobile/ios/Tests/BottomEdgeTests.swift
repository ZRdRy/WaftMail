import SwiftUI
import Testing
import UIKit
@testable import Waft

/// Where the bar at the bottom stands.
@MainActor struct BottomEdgeTests {
    /// How far a bar ends above the bottom of a window, and the space the home indicator takes there.
    private func distance(in size: CGSize? = nil) async throws -> (toEdge: CGFloat, indicator: CGFloat) {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: size ?? scene.effectiveGeometry.coordinateSpace.bounds.size)
        var bottom: CGFloat = 0
        window.rootViewController = UIHostingController(rootView: Color.clear.safeAreaBar(edge: .bottom, spacing: 0) {
            Color.clear.frame(height: 48).onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY } action: { bottom = $0 }.atBottomEdge()
        })
        window.isHidden = false
        defer { window.isHidden = true }
        window.layoutIfNeeded()
        try await Task.sleep(for: .milliseconds(200))
        return (window.frame.height - bottom, window.safeAreaInsets.bottom)
    }

    @Test func itReachesIntoTheSpaceOfTheHomeIndicatorButKeepsClearOfTheEdge() async throws {
        let whole = try await distance()
        #expect(whole.toEdge == (whole.indicator > 0 ? whole.indicator - 6 : 16))
        // A window that ends above the bottom of the screen is like a phone without a home indicator.
        let part = try await distance(in: CGSize(width: 375, height: 500))
        #expect(part.indicator == 0)
        #expect(part.toEdge == 16)
    }
}
