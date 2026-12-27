#if DEBUG
import Foundation

/// Opens one state of the lists or of the mailboxes page, for tests and screenshots.
enum MailboxScenes {
    static func show(_ name: String, in app: AppModel) async -> Bool {
        let router = app.router
        switch name {
        // What a finger does on the inbox from here on is up to the test, or to `prepare`.
        case "inbox", "swipe", "swipe2", "peek", "pick", "unread", "otp", "far":
            router.show([.list(.inbox)])
        case "offline":
            app.goOffline()
        case "compact":
            app.updateSettings { $0.listDensity = "list" }
        case "boxes":
            router.show([])
        case "snoozed", "starred", "sent", "drafts", "archive", "spam", "trash":
            guard let role = FolderRole(rawValue: name) else { return false }
            router.show([.list(MailList(role: role))])
        case "label":
            guard let label = app.labels().first else { return true }
            router.show([.list(MailList(role: .label, folderId: label.id))])
        case "scoped":
            app.scope = app.accounts.first(where: \.needsReauth)?.id
        case "snooze", "move":
            guard let thread = await app.sample("评审") else { return true }
            router.present(name == "snooze" ? .snooze([thread]) : .move([thread]))
        case "movefolder":
            guard let thread = await app.sample("评审") else { return true }
            router.present(.move([thread]))
            try? await Task.sleep(for: .milliseconds(900))
            router.present(.newFolder(accountId: thread.accountId, threads: [thread]))
        case "folder":
            guard let label = app.labels().first else { return true }
            router.show([])
            router.present(.folder(label))
        case "newfolder":
            guard let label = app.labels().first else { return true }
            router.show([])
            router.present(.newFolder(accountId: label.accountId))
        case "empty":
            let threads = (try? await app.core.threads(ThreadQuery(folderRole: FolderRole.inbox.rawValue))) ?? []
            try? await app.core.change(threads.map(\.id), .archive)
            app.mailChanged()
        case "dock", "docks":
            let titles = name == "dock" ? ["周三的访谈"] : ["明年续租的事", "周三的访谈"]
            router.docked = titles.map { title in
                let id = UUID()
                return Router.Docked(id: id, title: title, detail: "给 苏黎", resume: {}) { router.docked.removeAll { $0.id == id } }
            }
        default:
            return false
        }
        return true
    }

    private static var isPrepared = false

    /// Brings the inbox into the state of the scene once its mail is there.
    static func prepare(_ page: ListPage, pull: PullToFetch) {
        guard !isPrepared, page.role == .inbox, let scene = Launch.scene, ["pick", "unread", "otp", "far"].contains(scene) else { return }
        isPrepared = true
        Task {
            while page.store.phase == .loading { try? await Task.sleep(for: .milliseconds(20)) }
            switch scene {
            case "pick":
                for words in ["包裹", "冷启动", "Q1"] {
                    if let thread = page.store.threads.first(where: { $0.subject.contains(words) }) { page.pick(thread.id) }
                }
            case "unread":
                page.store.show(.unread)
            case "far":
                try? await Task.sleep(for: .milliseconds(600))
                page.place.scroll(to: 640)
            default:
                let fetch = pull.fetch
                pull.fetch = {
                    try? await page.app.core.demoReceive()
                    _ = await fetch()
                    return .received(1)
                }
                try? await Task.sleep(for: .milliseconds(400))
                pull.startFromMenu()
            }
        }
    }
}
#endif
