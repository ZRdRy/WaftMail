import Foundation
import Testing
import UIKit
@testable import Waft

/// The window above the app: a note has to be there for the finger as well as for the eye.
@MainActor @Suite(.serialized) struct OverlayTests {
    let toasts = AppModel.shared.toasts

    private func window() async throws -> OverlayWindow {
        let end = Date.now.addingTimeInterval(20)
        while Date.now < end {
            let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
            if let window = windows.lazy.compactMap({ $0 as? OverlayWindow }).first { return window }
            try await Task.sleep(for: .milliseconds(50))
        }
        throw CancellationError()
    }

    /// Where on the middle line of the screen the window takes touches, from top to bottom.
    private func touchable(_ window: OverlayWindow) -> ClosedRange<CGFloat>? {
        let rows = stride(from: CGFloat(0), to: window.bounds.height, by: 1).filter { window.point(inside: CGPoint(x: window.bounds.midX, y: $0), with: nil) }
        guard let first = rows.first, let last = rows.last else { return nil }
        return first...last
    }

    private func expectNote(in window: OverlayWindow, _ what: Comment) throws {
        let rows = try #require(touchable(window), what)
        // It stands 62 points above the line on which the bars at the bottom stand.
        let indicator = window.safeAreaInsets.bottom
        let bottom = window.bounds.height - (indicator > 0 ? indicator - 6 : 16) - 62
        #expect(abs(rows.upperBound - bottom) < 3, what)
        #expect((40...60).contains(rows.upperBound - rows.lowerBound), what)
    }

    @Test func everyNoteCanBeTouched() async throws {
        let window = try await window()
        toasts.finish()
        try await Task.sleep(for: .seconds(1))
        #expect(touchable(window) == nil)

        toasts.show("One") {}
        try await Task.sleep(for: .seconds(1))
        try expectNote(in: window, "The first note")

        toasts.finish()
        try await Task.sleep(for: .seconds(1))
        #expect(touchable(window) == nil)

        toasts.show("Two") {}
        try await Task.sleep(for: .seconds(1))
        try expectNote(in: window, "A note after another")

        toasts.show("Three") {}
        try await Task.sleep(for: .seconds(1))
        try expectNote(in: window, "A note that takes the place of another")

        toasts.finish()
        try await Task.sleep(for: .milliseconds(80))
        toasts.show("Four") {}
        try await Task.sleep(for: .seconds(1))
        try expectNote(in: window, "A note while the last one still leaves")
        toasts.finish()
    }
}
