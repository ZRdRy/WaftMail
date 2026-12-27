import SwiftUI
import Testing
import UIKit
@testable import Waft

private struct Sheet: Identifiable {
    let id = UUID()
    var name: String
    var isCover = false
}

@Observable private final class Stack {
    var sheets: [Sheet] = []
}

/// Keeps the name it came up with: a page that only got other contents is found out by it.
private struct Page: UIViewRepresentable {
    var name: String

    func makeUIView(context: Context) -> UILabel {
        let label = UILabel()
        label.text = name
        return label
    }

    func updateUIView(_ label: UILabel, context: Context) {}
}

/// Each sheet is presented from the one below it, as in the app.
private struct Level: ViewModifier {
    var stack: Stack
    var level = 0
    var page: Sheet.ID?

    func body(content: Content) -> some View {
        let isPageLeaving = page != nil && !stack.sheets.contains { $0.id == page }
        content.sheets(item, isPageLeaving: isPageLeaving, isCover: \.isCover) {
            Page(name: $0.name).modifier(Level(stack: stack, level: level + 1, page: $0.id))
        }
    }

    private var item: Binding<Sheet?> {
        Binding { level < stack.sheets.count ? stack.sheets[level] : nil } set: { value in
            if value == nil, level < stack.sheets.count { stack.sheets.removeSubrange(level...) }
        }
    }
}

/// Sheets that are asked for faster than the ones before them can leave the screen.
@MainActor struct SheetsInTurnTests {
    /// The names on the pages, the lowest first.
    private func names(on window: UIWindow) -> [String] {
        func labels(in view: UIView) -> [String] { (view as? UILabel)?.text.map { [$0] } ?? view.subviews.flatMap(labels) }
        var names: [String] = []
        var controller = window.rootViewController?.presentedViewController
        while let shown = controller {
            if !shown.isBeingDismissed { names += labels(in: shown.view) }
            controller = shown.presentedViewController
        }
        return names
    }

    private func expect(_ wanted: [String], on window: UIWindow, _ when: Comment) async throws {
        let end = Date.now.addingTimeInterval(6)
        while names(on: window) != wanted, Date.now < end { try await Task.sleep(for: .milliseconds(50)) }
        try await Task.sleep(for: .milliseconds(700))
        #expect(names(on: window) == wanted, when)
    }

    @Test(arguments: [0, 150]) func theNextOneWaitsForTheOneBefore(milliseconds: Int) async throws {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let stack = Stack(), window = UIWindow(windowScene: scene), pause = Duration.milliseconds(milliseconds)
        window.rootViewController = UIHostingController(rootView: Color.white.modifier(Level(stack: stack)))
        window.isHidden = false
        defer {
            window.isHidden = true
            window.rootViewController = nil
        }

        stack.sheets = [Sheet(name: "first")]
        try await expect(["first"], on: window, "The first sheet")
        stack.sheets = []
        try await Task.sleep(for: pause)
        stack.sheets = [Sheet(name: "second")]
        try await expect(["second"], on: window, "One right after another")

        stack.sheets.append(Sheet(name: "cover", isCover: true))
        try await expect(["second", "cover"], on: window, "A cover on top of it")
        stack.sheets = []
        try await Task.sleep(for: pause)
        stack.sheets = [Sheet(name: "third", isCover: true)]
        try await expect(["third"], on: window, "One after both have closed")

        // Closed again before it is there.
        stack.sheets = [Sheet(name: "fourth")]
        try await Task.sleep(for: pause)
        stack.sheets = [Sheet(name: "fifth"), Sheet(name: "sixth")]
        try await expect(["fifth", "sixth"], on: window, "Two at once, in a hurry")
        stack.sheets = []
        try await expect([], on: window, "All closed")
    }
}
