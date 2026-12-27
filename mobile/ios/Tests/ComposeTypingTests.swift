import SwiftUI
import Testing
import UIKit
@testable import Waft

/// What is typed into the page's fields arrives in the message, by the way UIKit reports it.
@MainActor struct ComposeTypingTests {
    let app = AppModel.shared

    /// Types without giving the field the keyboard, which would move what other tests measure.
    private func type(_ text: String, into label: String, of view: some View) throws {
        let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(rootView: view.environment(app))
        window.isHidden = false
        window.layoutIfNeeded()
        defer {
            window.isHidden = true
            window.rootViewController = nil
        }
        let field = try #require(fields(in: window).first { $0.accessibilityLabel == label })
        for letter in text { field.insertText(String(letter)) }
    }

    private func fields(in view: UIView) -> [PanelTextField] {
        (view as? PanelTextField).map { [$0] } ?? view.subviews.flatMap(fields)
    }

    @Test func itArrivesInTheMessage() async throws {
        let model = ComposeModel(app: app)
        await model.open(.new())
        let head = ComposeFields(model: model) { _, _ in }
        try type("bob@example.test ", into: String(localized: "收件人"), of: head)
        #expect(model[.to].map(\.email) == ["bob@example.test"])
        try type("carol@exam", into: String(localized: "收件人"), of: head)
        #expect(model.typed(in: .to) == "carol@exam")
        try type("Plan", into: String(localized: "主题"), of: head)
        #expect(model.subject == "Plan")
        #expect(model.request.to == ["bob@example.test", "carol@exam"])

        model.isAsking = true
        try type("说我周五到", into: String(localized: "告诉 AI 要写什么"), of: ComposeBar(model: model))
        #expect(model.typed(in: .ask) == "说我周五到")
        _ = try await model.discard()
    }
}
