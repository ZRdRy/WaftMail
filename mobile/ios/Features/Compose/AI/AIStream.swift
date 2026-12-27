import UIKit

/// Following an answer while the AI writes it.
enum AIStream {
    /// Runs a request and hands on the text so far, in order, on the main actor.
    static func follow<Answer: Sendable>(
        _ partial: @escaping (String) -> Void, _ request: @escaping (@escaping @Sendable (String) -> Void) async throws -> Answer
    ) async throws -> Answer {
        let (texts, writer) = AsyncStream<String>.makeStream(bufferingPolicy: .bufferingNewest(1))
        let reading = Task { for await text in texts { partial(text) } }
        defer { writer.finish() }
        let answer = try await request { writer.yield($0) }
        writer.finish()
        await reading.value
        return answer
    }

    /// The words of HTML that is still being written: its last tag or character may be cut off.
    static func readable(_ html: String) -> String {
        HTMLText.readable(html.replacing(#/&[A-Za-z0-9#]{0,8}$/#, with: ""))
    }
}

/// Shows a text that arrives in pieces as if it were typed: it catches up evenly instead of
/// jumping with every piece.
final class TypedText {
    /// All that has arrived.
    var text = "" { didSet { if text != oldValue { type() } } }
    private var shown = 0
    private var isStopped = false
    private var typing: Task<Void, Never>?
    private let show: (String) -> Void

    init(show: @escaping (String) -> Void) { self.show = show }

    /// Waits until everything is on screen.
    func finish() async { await typing?.value }

    /// Nothing more appears, although a last piece may still arrive.
    func stop() {
        isStopped = true
        typing?.cancel()
    }

    private func type() {
        guard typing == nil, !isStopped else { return }
        typing = Task {
            while !Task.isCancelled, shown < text.count {
                let left = text.count - shown
                shown += UIAccessibility.isReduceMotionEnabled ? left : max(2, left / 10)
                show(String(text.prefix(shown)))
                try? await Task.sleep(for: .milliseconds(40))
            }
            if !Task.isCancelled { typing = nil }
        }
    }
}

/// Why the AI could not answer, and what helps.
struct AIProblem: Equatable {
    var text: String
    /// The service has to be set up, or set up differently.
    var needsSettings: Bool

    init?(_ error: any Error) {
        if error is CancellationError { return nil }
        let failure = (error as? CoreError)?.ai
        if failure?.kind == .cancelled { return nil }
        text = error.localizedDescription
        needsSettings = failure.map { [.setup, .key, .quota, .model, .region].contains($0.kind) } ?? false
    }
}
