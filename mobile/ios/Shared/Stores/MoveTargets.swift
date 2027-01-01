import Foundation

/// Where conversations can be moved to.
nonisolated struct MoveOption: Hashable, Identifiable, Sendable {
    enum Destination: Hashable, Sendable {
        case inbox
        case archive
        /// The folder of each mailbox the conversations come from, by mailbox.
        case folder([String: String])
    }

    var id: String
    var name: String
    var color: String?
    var destination: Destination

    var icon: String {
        switch destination {
        case .inbox: "tray"
        case .archive: "archivebox"
        case .folder: "tag"
        }
    }
}

/// The desktop app's rules for moving mail (native/apps/waftmail/src/move_targets.rs): what is
/// offered, and the way back.
nonisolated enum MoveTargets {
    /// The Inbox when one of them is elsewhere, the archive when one isn't archived, then the
    /// folders whose full path exists exactly once in every mailbox they come from. The folder
    /// they are all in already is left out.
    static func options(for threads: [ThreadSummary], folders: [Folder], accounts: [Account]) -> [MoveOption] {
        guard !threads.isEmpty else { return [] }
        var options: [MoveOption] = []
        if threads.contains(where: { !$0.inInbox || $0.isTrash || $0.isSpam }) {
            options.append(MoveOption(id: "inbox", name: String(localized: "收件箱"), destination: .inbox))
        }
        if threads.contains(where: { !$0.isArchived || $0.isTrash || $0.isSpam }) {
            options.append(MoveOption(id: "archive", name: String(localized: "归档邮件"), destination: .archive))
        }
        let sources = Set(threads.map(\.accountId))
        let gmail = Set(accounts.filter { $0.capabilities.labels }.map(\.id))
        var paths: [[String]] = []
        var owners: [[String]: [String: [Folder]]] = [:]
        for folder in folders where folder.role == FolderRole.label.rawValue && sources.contains(folder.accountId) {
            let isGmailLabel = gmail.contains(folder.accountId) && !folder.isSystem
            // Only a server's listing says whether two mailboxes share a path.
            if sources.count > 1 {
                let listed = folder.pathSegments ?? []
                if listed.contains("") || (listed.isEmpty && !isGmailLabel) { continue }
            }
            let path = segments(of: folder, gmail: isGmailLabel)
            if owners[path] == nil { paths.append(path) }
            owners[path, default: [:]][folder.accountId, default: []].append(folder)
        }
        for path in paths {
            guard let byAccount = owners[path], sources.allSatisfy({ byAccount[$0]?.count == 1 }) else { continue }
            let ids = byAccount.mapValues { $0[0].id }
            if threads.allSatisfy({ ids[$0.accountId] == $0.folderId }) { continue }
            let first = threads.lazy.compactMap { byAccount[$0.accountId]?.first }.first
            options.append(MoveOption(
                id: "folder:" + ids.values.sorted().joined(separator: "|"),
                name: path.joined(separator: " › "),
                color: first?.color,
                destination: .folder(ids)
            ))
        }
        return options
    }

    /// A folder's path: from the server's listing, else from a Gmail label's name, else its name.
    static func segments(of folder: Folder, gmail: Bool) -> [String] {
        let name = folder.imapPath ?? folder.name
        let path = folder.pathSegments ?? (gmail ? name.split(separator: "/", omittingEmptySubsequences: false).map(String.init) : [name])
        return path.isEmpty || path.contains("") ? [name] : path
    }

    /// The changes that take `change` back from a conversation that was like `thread` before it.
    static func undo(_ change: ThreadChange, of thread: ThreadSummary) -> [ThreadChange] {
        let reminder: [ThreadChange] = thread.snoozeUntil.map { [.snooze(until: $0)] } ?? []
        // The mail code noted the folder each message was in, which is not always the inbox.
        switch change {
        case .archive where !thread.isArchived && !thread.isTrash && !thread.isSpam:
            return [.unarchive] + reminder
        case .trash where !thread.isTrash:
            return [.restore] + (thread.isSpam ? [.spam] : reminder)
        case .spam where !thread.isSpam:
            return [.notSpam] + (thread.isTrash ? [.trash] : reminder)
        case .snooze, .unsnooze:
            return reminder.isEmpty ? [.unsnooze] : reminder
        default:
            return returnTrip(thread)
        }
    }

    /// The changes that bring a conversation back to where it is now, once it was moved.
    static func returnTrip(_ thread: ThreadSummary) -> [ThreadChange] {
        if thread.isTrash { return [.trash] }
        if thread.isSpam { return [.spam] }
        if let until = thread.snoozeUntil { return [thread.isArchived ? .archive : .unarchive, .snooze(until: until)] }
        if thread.inInbox { return [.unarchive] }
        if thread.isArchived || thread.folderId.isEmpty { return [.archive] }
        return [.move(folderId: thread.folderId)]
    }
}
