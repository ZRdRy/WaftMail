/// What `work` gives, or nil when that takes longer. The work itself goes on.
func within<Result>(_ time: Duration, _ work: @escaping () async -> Result) async -> Result? {
    let (results, sink) = AsyncStream<Result?>.makeStream()
    Task { sink.yield(await work()) }
    let timer = Task {
        try? await Task.sleep(for: time)
        sink.yield(nil)
    }
    defer { timer.cancel() }
    for await result in results { return result }
    return nil
}
