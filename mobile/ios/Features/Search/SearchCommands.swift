import Foundation

/// A page or an action that searching finds too.
struct SearchCommand: Identifiable {
    enum Action {
        case flow
        case compose
        case open(Route)
        case scope(String)
        case addMailbox
    }

    var id: String
    var title: String
    var icon: String
    /// Other words for it, whatever the interface language is.
    var keywords: [String]
    var action: Action

    init(_ id: String, _ title: String, icon: String, keywords: [String] = [], action: Action) {
        self.id = id
        self.title = title
        self.icon = icon
        self.keywords = keywords
        self.action = action
    }

    /// `page`: the search it was found in.
    func run(in app: AppModel, from page: Route) {
        switch action {
        case .flow: app.router.present(.flow)
        case .compose: app.router.compose(.new(from: app.scope))
        case .open(let route): app.router.push(route, from: page)
        case .scope(let id):
            app.scope = id
            app.router.close(page)
        case .addMailbox: app.router.present(.addMailbox(.providers))
        }
    }
}

extension SearchCommand {
    /// The ones every word of a search fits, best first.
    static func matching(_ words: [String], in app: AppModel) -> [SearchCommand] {
        // One letter fits half of them.
        let words = words.map(fold).filter { !$0.isEmpty && !($0.count == 1 && $0.allSatisfy(\.isASCII)) }
        guard let first = words.first else { return [] }
        let found = all(in: app).compactMap { command -> (command: SearchCommand, rank: Int)? in
            let title = fold(command.title)
            let terms = [title] + title.split(separator: " ").map(String.init) + command.keywords.map(fold)
            guard words.allSatisfy({ word in terms.contains { fits($0, word) } }) else { return nil }
            return (command, title == first ? 0 : title.hasPrefix(first) ? 1 : title.contains(first) ? 2 : 3)
        }
        return found.enumerated()
            .sorted { ($0.element.rank, $0.offset) < ($1.element.rank, $1.offset) }
            .map(\.element.command)
    }

    /// Two letters must begin a word; anything longer, or Chinese, may stand anywhere.
    private nonisolated static func fits(_ term: String, _ word: String) -> Bool {
        word.count < 3 && word.allSatisfy(\.isASCII) ? term.hasPrefix(word) : term.contains(word)
    }

    private nonisolated static func fold(_ text: String) -> String {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
    }

    private static func all(in app: AppModel) -> [SearchCommand] {
        var all = [
            SearchCommand("flow", String(localized: "逐封处理"), icon: "square.stack", keywords: ["清空", "待处理", "flow", "focus", "triage", "zfcl"], action: .flow),
            SearchCommand("compose", String(localized: "写新邮件"), icon: "square.and.pencil", keywords: ["写信", "撰写", "compose", "new mail", "write", "xxyj"], action: .compose),
            SearchCommand("todos", String(localized: "待办事项"), icon: "checklist", keywords: ["任务", "to-do", "todo", "tasks", "dbsx"], action: .open(.todos)),
        ]
        all += lists.map { role, keywords in
            SearchCommand(role.rawValue, String(localized: role.name), icon: role.icon, keywords: keywords, action: .open(.list(MailList(role: role))))
        }
        all += app.labels().map { folder in
            SearchCommand(folder.id, folder.name, icon: "folder", keywords: ["文件夹", "标签", "folder", "label"], action: .open(.list(MailList(role: .label, folderId: folder.id))))
        }
        if app.accounts.count > 1 {
            all += app.accounts.map { account in
                let name = app.name(of: account)
                return SearchCommand(account.id, String(localized: "切换到“\(name)”"), icon: "at", keywords: [account.email, account.displayName, "切换账号", "switch account"], action: .scope(account.id))
            }
        }
        all.append(SearchCommand("settings", String(localized: "设置"), icon: "gearshape", keywords: ["偏好设置", "settings", "preferences", "options", "sz"], action: .open(.settings(.root))))
        let pages = app.accounts.count > 1 ? settings : settings.filter { $0.0 != .accountOrder }
        all += pages.map { page, name, keywords in
            let name = String(localized: name)
            return SearchCommand("settings.\(page)", String(localized: "设置 › \(name)"), icon: "gearshape", keywords: keywords, action: .open(.settings(page)))
        }
        all.append(SearchCommand("addMailbox", String(localized: "添加邮箱"), icon: "plus", keywords: ["账号", "登录", "add account", "sign in", "new account", "tjyx"], action: .addMailbox))
        return all
    }

    private static let lists: [(FolderRole, [String])] = [
        (.starred, ["标星", "重要", "starred", "xbyj"]),
        (.snoozed, ["提醒", "snoozed", "later", "shcl"]),
        (.drafts, ["drafts", "cgx"]),
        (.sent, ["发件箱", "sent", "yfs"]),
        (.archive, ["archive", "gdyj"]),
        (.spam, ["spam", "junk", "ljyj"]),
        (.trash, ["回收站", "已删除", "trash", "deleted", "fzl"]),
    ]

    private static let settings: [(SettingsPage, LocalizedStringResource, [String])] = [
        (.general, "通用", ["外观", "主题", "深色", "浅色", "语言", "列表", "密度", "预览", "已读", "归档", "general", "appearance", "theme", "dark", "language", "density", "preview"]),
        (.notifications, "通知", ["提醒", "角标", "声音", "notifications", "badge"]),
        (.swipes, "滑动操作", ["左滑", "右滑", "手势", "swipe", "gestures"]),
        (.accountOrder, "邮箱顺序", ["排序", "账号顺序", "mailbox order", "reorder", "sort"]),
        (.reading, "阅读", ["字号", "文字大小", "字体", "调暗", "隐私", "远程图片", "追踪", "reading", "text size", "font", "privacy", "images", "trackers"]),
        (.writing, "撰写与签名", ["撤销发送", "模板", "compose", "signature", "templates", "undo send"]),
        (.translation, Words.translation, ["译文", "translation", "translate", "deepl"]),
        (.ai, "AI 与安全", ["模型", "钓鱼", "密钥", "分拣", "决策模型", "复核", "model", "security", "phishing", "api key", "sorting"]),
        (.aiReply, "AI 回复", ["快捷回复", "语气", "quick replies", "tone"]),
        (.todos, "待办提取", ["提取规则", "to-do extraction"]),
        (.contacts, "联系人", ["通讯录", "导入", "导出", "contacts", "address book", "csv"]),
        (.backup, "备份与同步", ["恢复", "icloud", "webdav", "backup", "sync", "restore"]),
        (.lock, "应用锁", ["面容", "密码", "face id", "lock", "passcode"]),
        (.shortcuts, "快捷键", ["键盘", "keyboard", "shortcuts"]),
        (.about, "关于", ["版本", "更新", "about", "version", "update"]),
    ]
}
