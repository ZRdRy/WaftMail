import Foundation

/// What a row shows from inside its conversation: the names of the files, and where a draft was
/// going and what became of it.
nonisolated struct RowDetail: Equatable, Sendable {
    enum Delivery: Sendable { case waiting, failed, uncertain }

    var files: [String] = []
    var photos = 0
    var recipients: [Participant] = []
    var delivery: Delivery?
    /// The draft to go on writing.
    var draftId: String?

    init(_ conversation: ThreadDetail) {
        let attached = conversation.messages.flatMap(\.attachments).filter { !$0.isInline }
        let pictures = attached.filter { $0.mimeType.hasPrefix("image/") }
        // One picture is a file with a name; several are "6 photos".
        photos = pictures.count > 1 ? pictures.count : 0
        files = (photos > 0 ? attached.filter { !$0.mimeType.hasPrefix("image/") } : attached).map(\.filename)
        guard let draft = conversation.messages.last(where: \.isDraft) else { return }
        draftId = draft.id
        recipients = draft.to + draft.cc + draft.bcc
        delivery = switch draft.localState {
        case "queued": .waiting
        case "failed": .failed
        case "uncertain": .uncertain
        default: nil
        }
    }

    /// Mail that is on its way out, or may be out already, cannot be thrown away.
    var canDiscard: Bool { delivery != .waiting && delivery != .uncertain }
}

/// Reads the details of rows and keeps them while their conversations stay the same.
final class RowDetails {
    private struct Entry {
        var lastDate: Int
        var messageCount: Int
        var detail: RowDetail
    }

    private let core: CoreClient
    private let spam: Bool
    private var entries: [String: Entry] = [:]
    /// Drafts that may have changed since they were read.
    private var outdated: Set<String> = []

    init(core: CoreClient, spam: Bool) {
        self.core = core
        self.spam = spam
    }

    subscript(id: String) -> RowDetail? { entries[id]?.detail }

    func isMissing(_ thread: ThreadSummary) -> Bool {
        guard thread.hasAttachments || thread.isDraft else { return false }
        guard let entry = entries[thread.id], !outdated.contains(thread.id) else { return true }
        return entry.lastDate != thread.lastDate || entry.messageCount != thread.messageCount
    }

    /// The state of a draft changes without a new message; `nil` means any may have.
    func invalidate(_ changed: Set<String>?) {
        let drafts = entries.filter { $0.value.detail.draftId != nil }.keys
        outdated.formUnion(changed.map { $0.intersection(drafts) } ?? Set(drafts))
    }

    func read(_ threads: some Sequence<ThreadSummary>) async {
        let missing = threads.filter(isMissing)
        guard !missing.isEmpty else { return }
        let core = core, spam = spam
        await withTaskGroup(of: (ThreadSummary, RowDetail?).self) { group in
            for thread in missing {
                group.addTask { (thread, (try? await core.thread(thread.id, spam: spam)).flatMap { $0 }.map(RowDetail.init)) }
            }
            for await (thread, detail) in group {
                guard let detail else { continue }
                entries[thread.id] = Entry(lastDate: thread.lastDate, messageCount: thread.messageCount, detail: detail)
                outdated.remove(thread.id)
            }
        }
    }
}
