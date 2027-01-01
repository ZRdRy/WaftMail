#if DEBUG
/// The states of the pages in this folder, for screenshots.
enum SearchScenes {
    static func show(_ name: String, in app: AppModel) async -> Bool {
        switch name {
        case "search":
            app.prefs.recentSearches = ["发票", "陈禾 评审", "灯塔"]
            app.router.push(.search(query: ""))
        case "results":
            app.router.push(.search(query: "发票"))
        case "todo":
            app.router.push(.todos)
        case "flow":
            app.router.present(.flow)
        case "flowread":
            // Everything was read before.
            let unread = (try? await app.core.threads(ThreadQuery(folderRole: FolderRole.inbox.rawValue, onlyUnread: true))) ?? []
            try? await app.core.change(unread.map(\.id), .read)
            app.mailChanged()
            app.router.present(.flow)
        default:
            return false
        }
        return true
    }
}
#endif
