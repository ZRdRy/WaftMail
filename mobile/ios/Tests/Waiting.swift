/// Looks again and again until something is true. `false`: it did not come true in time.
@MainActor func comesTrue(within seconds: Double = 3, _ condition: () async throws -> Bool) async throws -> Bool {
    for _ in 0..<Int(seconds * 20) {
        if try await condition() { return true }
        try await Task.sleep(for: .milliseconds(50))
    }
    return false
}
