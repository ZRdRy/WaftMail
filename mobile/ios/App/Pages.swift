import SwiftUI

/// Which view shows which page. The areas of the app (Features/) know nothing of each other:
/// they open pages through the router, and only this file names their views.
enum Pages {
    @ViewBuilder static var mailboxes: some View { MailboxesPage() }

    /// In front of the app until it is open, and as long as there is no mailbox.
    @ViewBuilder static var welcome: some View { WelcomePage() }

    static func page(_ route: Route) -> some View { content(of: route).environment(\.page, route) }

    @ViewBuilder private static func content(of route: Route) -> some View {
        switch route {
        case .list(let list): MailListPage(list: list)
        case .thread(let ref): ReaderPage(ref: ref)
        case .search(let query): SearchPage(query: query)
        case .todos: TodosPage()
        case .ask(let threadId, let messageId, let quote): AskSheet(threadId: threadId, messageId: messageId, quote: quote)
        case .settings(.account(let id)): AccountPage(accountId: id)
        case .settings(.backup): BackupPage()
        case .settings(let page): SettingsScreen(page: page)
        }
    }

    /// Beside a list that nothing was opened from yet.
    @ViewBuilder static func nothingOpen(beside list: Route?) -> some View {
        if list == .settings(.root) { SettingsScreen(page: .general) } else { NothingOpen() }
    }

    @ViewBuilder static func sheet(_ route: SheetRoute) -> some View {
        switch route {
        case .snooze(let threads): SnoozeSheet(threads: threads)
        case .move(let threads): MoveSheet(threads: threads)
        case .folder(let folder): FolderSheet(folder: folder)
        case .newFolder(let accountId, let name, let threads): FolderSheet(newIn: accountId, name: name, for: threads)
        case .security(let message): SecuritySheet(message: message)
        case .ask(let threadId, let messageId, let quote): AskSheet(threadId: threadId, messageId: messageId, quote: quote)
        case .aiReply(let threadId, let messageId): AIReplySheet(threadId: threadId, messageId: messageId)
        case .compose(let composition): ComposeSheet(composition: composition)
        case .addMailbox(let start): AddMailboxSheet(start: start)
        case .fixAccount(let id): FixAccountSheet(accountId: id)
        case .releaseNotes: ReleaseNotesSheet()
        case .sentence(let text, let messageId, let language): SentenceSheet(text: text, messageId: messageId, language: language)
        case .polish(let polish, let draftId): PolishSheet(polish: polish, draftId: draftId)
        case .page(let route): page(route)
        }
    }

    @ViewBuilder static func cover(_ route: CoverRoute) -> some View {
        switch route {
        case .flow: FlowPage()
        case .bilingual(let ref, let messageId): BilingualPage(ref: ref, messageId: messageId)
        }
    }

    /// What became of mail that was sent is told on every page, from the start.
    static func listen() { ComposeDesk.shared.listen() }

    /// Above everything, sheets included.
    @ViewBuilder static var overlay: some View {
        IslandLayer()
        LockLayer()
    }

    #if DEBUG
    /// Opens one state of a page, for a screenshot or a test (`-scene <name>`).
    static func showScene(_ name: String, in app: AppModel) async {
        if await MailboxScenes.show(name, in: app) { return }
        if await ReaderScenes.show(name, in: app) { return }
        if await ComposeScenes.show(name, in: app) { return }
        if await SearchScenes.show(name, in: app) { return }
        if await SettingsScenes.show(name, in: app) { return }
        if await AccountScenes.show(name, in: app) { return }
        _ = await SystemScenes.show(name, in: app)
    }
    #endif
}
