import Foundation
import WaftCore

/// Why a call to the mail code failed.
nonisolated struct CoreError: LocalizedError, Hashable, Sendable {
    /// What to show, in the mail code's own (Chinese) words; `localizedDescription` translates it.
    var message: String
    /// Set for the AI calls: what went wrong and what can be done about it.
    var ai: AiFailure?

    var errorDescription: String? { CoreText.localized(message) }
}

/// Why the mailbox could not be opened.
nonisolated struct StartupIssue: Error, Codable, Hashable, Sendable {
    var stage: String
    var detail: String
}

/// How the mail code is started.
nonisolated struct CoreOptions: Codable, Sendable {
    var dataDir: String
    /// Where saved attachments and exports go.
    var filesDir: String
    var language: String
    /// The fictional mailbox (Debug builds only).
    var demo = false
    /// `nil` keeps passwords in memory only.
    var keychainService: String?
    var backgroundSync = true
    /// What the user's other devices call this one, and its kind: `iphone` or `ipad`.
    var deviceName = ""
    var deviceKind = ""
}

/// The one connection to the mail code: JSON calls out, answers and events back.
///
/// Answers arrive on the mail code's own threads, so everything here is guarded by a lock and
/// nothing touches the interface.
nonisolated final class CoreBridge: @unchecked Sendable {
    static let shared = CoreBridge()

    private struct Waiting {
        var finish: @Sendable (Result<Data, CoreError>) -> Void
        var partial: (@Sendable (String) -> Void)?
    }

    private let lock = NSLock()
    private var lastId: UInt64 = 0
    private var waiting: [UInt64: Waiting] = [:]
    private var eventSink: AsyncStream<CoreEvent>.Continuation?

    /// What the mail code reports on its own: new mail, sync progress, changed data. One reader.
    let events: AsyncStream<CoreEvent>

    private init() {
        var sink: AsyncStream<CoreEvent>.Continuation?
        events = AsyncStream(bufferingPolicy: .unbounded) { sink = $0 }
        eventSink = sink
    }

    /// Opens the mailbox. Upgrading an older one takes a moment, so this runs off the main thread.
    func start(_ options: CoreOptions) async throws {
        let json = String(decoding: try JSONEncoder().encode(options), as: UTF8.self)
        try await Task.detached(priority: .userInitiated) {
            guard let text = waft_start(json, coreListener) else { return }
            defer { waft_free(text) }
            let data = Data(bytes: text, count: strlen(text))
            throw (try? JSONDecoder().decode(StartupIssue.self, from: data))
                ?? StartupIssue(stage: "", detail: String(decoding: data, as: UTF8.self))
        }.value
    }

    /// Runs `method` and returns its JSON answer. `partial` receives the text so far of an
    /// answer that is written bit by bit.
    func call(_ method: String, _ params: Data?, partial: (@Sendable (String) -> Void)? = nil) async throws -> Data {
        try await withCheckedThrowingContinuation { continuation in
            let id = lock.withLock {
                lastId += 1
                waiting[lastId] = Waiting(finish: { continuation.resume(with: $0) }, partial: partial)
                return lastId
            }
            if let params {
                params.withUnsafeBytes { waft_call(id, method, $0.bindMemory(to: UInt8.self).baseAddress, UInt(params.count)) }
            } else {
                waft_call(id, method, nil, 0)
            }
        }
    }

    fileprivate func receive(kind: Int32, id: UInt64, data: Data) {
        switch Int(kind) {
        case WAFT_EVENT:
            if let event = CoreEvent(json: data) { eventSink?.yield(event) }
        case WAFT_PARTIAL:
            let partial = lock.withLock { waiting[id]?.partial }
            if let text = try? JSONDecoder().decode(String.self, from: data) { partial?(text) }
        default:
            guard let call = lock.withLock({ waiting.removeValue(forKey: id) }) else { return }
            call.finish(Int(kind) == WAFT_RESULT ? .success(data) : .failure(CoreError(json: data)))
        }
    }
}

nonisolated private func coreListener(kind: Int32, id: UInt64, json: UnsafePointer<UInt8>?, length: UInt) {
    let data = json.map { Data(bytes: $0, count: Int(length)) } ?? Data()
    CoreBridge.shared.receive(kind: kind, id: id, data: data)
}

nonisolated extension CoreError {
    init(json: Data) {
        if let failure = try? JSONDecoder().decode(AiFailure.self, from: json) {
            self.init(message: failure.message, ai: failure)
        } else if let text = try? JSONDecoder().decode(String.self, from: json) {
            self.init(message: text)
        } else {
            self.init(message: String(decoding: json, as: UTF8.self))
        }
    }
}
