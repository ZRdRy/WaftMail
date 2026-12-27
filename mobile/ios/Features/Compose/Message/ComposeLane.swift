/// Lets saving, sending and discarding a message happen one after the other, in the order they
/// were asked for: an earlier save must never come after a later one.
final class ComposeLane {
    private var last: Task<Void, Never>?

    func run<Value: Sendable>(_ work: @escaping () async throws -> Value) async throws -> Value {
        let before = last
        let task = Task {
            await before?.value
            return try await work()
        }
        last = Task { _ = await task.result }
        return try await task.value
    }

    /// When nothing is going on any more.
    func settle() async { await last?.value }
}
