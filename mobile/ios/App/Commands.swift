import SwiftUI

/// The menu bar of an iPad. An iPhone with a keyboard has no menus, but the same keys.
struct WaftCommands: Commands {
    private let app = AppModel.shared
    private let pages = OpenPages.shared

    /// The app looks for words in its own way, so the system's entries for that go.
    static func prepare() {
        let menus = UIMainMenuSystem.Configuration()
        menus.findingPreference = .removed
        UIMainMenuSystem.shared.setBuildConfiguration(menus)
    }

    var body: some Commands {
        CommandGroup(replacing: .appSettings) {
            item(Text("设置"), icon: "gearshape", .settings, run: app.router.openSettings)
        }
        CommandGroup(replacing: .newItem) {
            item(Text("写新邮件"), icon: "square.and.pencil", .compose) { app.router.compose(.new(from: app.scope)) }
            item(Text("立即收信"), icon: "arrow.clockwise", .receive, run: receive)
        }
        CommandGroup(after: .pasteboard) {
            item(Text("搜索邮件"), icon: "magnifyingglass", .search, run: search)
            deed("在邮件里查找", icon: "text.magnifyingglass", .find)
        }
        CommandGroup(after: .sidebar) {
            Divider()
            place("收件箱", icon: "tray", .inbox, .list(.inbox))
            place(Words.starred, icon: "star", .starred, .list(MailList(role: .starred)))
            place("稍后", icon: "clock", .later, .list(MailList(role: .snoozed)))
            place("待办", icon: "checklist", .todos, .todos)
            Divider()
            deed("上一封", icon: "chevron.up", .previous)
            deed("下一封", icon: "chevron.down", .next)
        }
        CommandMenu("邮件") {
            Button("发送", systemImage: "arrow.up") { pages.message?.send() }
                .keyboardShortcut(Shortcut.send.menuKey)
                .disabled(pages.message?.canSend != true || isCovered)
            Divider()
            deed("回复", icon: "arrowshape.turn.up.left", .reply)
            deed("全部回复", icon: "arrowshape.turn.up.left.2", .replyAll)
            deed("转发", icon: "arrowshape.turn.up.right", .forward)
            if app.aiEnabled { deed("AI 回复", icon: "sparkles", .aiReply) }
            Divider()
            deed("归档", icon: "archivebox", .archive)
            deed("稍后处理", icon: "clock", .snooze)
            deed("移动到…", icon: "folder", .move)
            Divider()
            deed("标为未读", icon: "envelope.badge", .unread)
            deed("加星标", icon: "star", .star)
            deed("移入垃圾邮件", icon: "exclamationmark.shield", .spam)
            Divider()
            deed("翻译", icon: "translate", .translate)
            Divider()
            deed("删除", icon: "trash", .trash)
        }
    }

    // MARK: Entries

    /// Something that can be done as long as nothing is in front of the pages.
    private func item(_ name: Text, icon: String, _ shortcut: Shortcut, run: @escaping () -> Void) -> some View {
        item(name, icon: icon, shortcut, isPossible: app.router.showsPages, run: run)
    }

    private func item(_ name: Text, icon: String, _ shortcut: Shortcut, isPossible: Bool, run: @escaping () -> Void) -> some View {
        let isPossible = isPossible && isFree
        return Button { if isPossible, !app.router.isBehind { run() } } label: { Label { name } icon: { Image(systemName: icon) } }
            .keyboardShortcut(shortcut.menuKey)
            .disabled(!isPossible)
    }

    /// One of the places looked at most.
    private func place(_ name: LocalizedStringResource, icon: String, _ shortcut: Shortcut, _ route: Route) -> some View {
        item(Text(name), icon: icon, shortcut) { app.router.path = [route] }
    }

    /// Something that can be done with the letter on show, wherever that lies.
    private func deed(_ name: LocalizedStringKey, icon: String, _ shortcut: Shortcut) -> some View {
        let own = pages.letter?.deeds[shortcut]
        return item(Text(own ?? name), icon: icon, shortcut, isPossible: own != nil) { pages.letter?.run(shortcut) }
    }

    private func search() {
        if case .search? = app.router.left.last { return }
        app.router.push(.search(query: ""))
    }

    private func receive() {
        app.attempt {
            let count = try await app.refresh()
            app.toasts.show(count > 0 ? "收到 \(count) 封新邮件" : "没有新邮件", icon: "arrow.clockwise")
        }
    }

    // MARK: When

    /// The lock or a question is above everything.
    private var isCovered: Bool { AppLock.shared.isCovered || app.toasts.question != nil }

    private var isFree: Bool {
        guard case .ready = app.phase else { return false }
        return !app.accounts.isEmpty && !isCovered
    }
}
