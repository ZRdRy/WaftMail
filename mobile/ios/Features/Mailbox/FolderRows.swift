import SwiftUI

/// The user's own folders in one mailbox, under a heading that folds them away.
struct FolderRows: View {
    let account: Account
    @Environment(AppModel.self) private var app
    @State private var isFolded: Bool
    /// Shows the labels that are kept out of the lists, to look into or to bring back.
    @State private var showsHidden = false

    init(account: Account) {
        self.account = account
        _isFolded = State(initialValue: Self.folded.contains(account.id))
    }

    var body: some View {
        let own = app.folders.filter { $0.accountId == account.id && $0.role == FolderRole.label.rawValue }
        let hidden = own.filter(\.isHidden)
        let rows = showsHidden ? own.filter { !$0.isHidden } + hidden : own.filter { !$0.isHidden }
        if !own.isEmpty {
            heading
            if !isFolded {
                ForEach(rows) { folder in
                    row(folder).cardRow(isFirst: folder.id == rows.first?.id, isLast: folder.id == rows.last?.id)
                }
                if !hidden.isEmpty { note(hidden) }
            }
            Color.clear.frame(height: 22)
        } else if account.canHaveFolders, account.lastSyncedAt != nil, app.scope == account.id || app.accounts.count == 1 {
            // The first one of a mailbox, where it is clear which mailbox that is.
            Button(action: create) { Cell(Text("新建文件夹")) { CellIcon("folder.badge.plus") } trailing: { EmptyView() } }
                .buttonStyle(.cell)
                .cardRow(isFirst: true, isLast: true)
            Color.clear.frame(height: 22)
        }
    }

    private var heading: some View {
        HStack(spacing: 12) {
            Button {
                Haptic.tick()
                fold(!isFolded)
            } label: {
                HStack(spacing: 4) {
                    Text(plain: "\(app.name(of: account))的文件夹").font(13, .semibold).lineLimit(1)
                    Image(systemName: "chevron.down").font(.system(size: 10, weight: .bold)).rotationEffect(.degrees(isFolded ? -90 : 0))
                }
                .foregroundStyle(.ink2)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(.rect.inset(by: -8))
            }
            // Mail that is held over it unfolds it.
            .springLoadingBehavior(isFolded ? .enabled : .disabled)
            .accessibilityAddTraits(.isHeader)
            .accessibilityValue(isFolded ? Text("已收起") : Text("已展开"))
            if account.canHaveFolders {
                Button("新建", action: create)
                    .font(14, .medium)
                    .foregroundStyle(.brandText)
                    .fixedSize()
                    .contentShape(.rect.inset(by: -14))
                    .accessibilityLabel("新建文件夹")
            }
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 32)
        .padding(.bottom, 7)
    }

    private func fold(_ folded: Bool) {
        withAnimation(Motion.standard) { isFolded = folded }
        Self.folded = folded ? Self.folded.union([account.id]) : Self.folded.subtracting([account.id])
    }

    private func create() {
        // The new one is to be seen when the sheet has closed.
        if isFolded { fold(false) }
        app.router.present(.newFolder(accountId: account.id))
    }

    private func row(_ folder: Folder) -> some View {
        Button { app.router.path = [.list(MailList(role: .label, folderId: folder.id))] } label: {
            Cell(Text(verbatim: name(folder))) { FolderDot(color: folder.color) } trailing: {
                CellValue(folder.totalCount > 0 ? Text(folder.totalCount, format: .number) : nil)
            }
            .opacity(folder.isHidden ? 0.55 : 1)
        }
        .buttonStyle(.cell)
        .marked(app.router.isOnShow(.list(MailList(role: .label, folderId: folder.id))))
        .background(.card)
        .takesMail(.folder(folder))
        .contentShape(.contextMenuPreview, .rect(cornerRadius: 18, style: .continuous))
        .contextMenu { FolderMenu(folder: folder, app: app) }
        .tint(.ink)
    }

    /// With the folders it is inside of, as far as the server says.
    private func name(_ folder: Folder) -> String {
        MoveTargets.segments(of: folder, gmail: account.capabilities.labels && !folder.isSystem).joined(separator: " › ")
    }

    /// Says that there are labels which are not in the list, and shows them for a while.
    private func note(_ hidden: [Folder]) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            if showsHidden {
                Text(plain: "正在显示系统标签：\(hidden.map(\.name).listed)。")
            } else {
                Text("已收起 \(hidden.count) 个系统标签。")
            }
            Button(showsHidden ? "收起" : "显示") { withAnimation(Motion.standard) { showsHidden.toggle() } }
                .buttonStyle(.plain)
                .fontWeight(.medium)
                .foregroundStyle(.brandText)
                .fixedSize()
                .contentShape(.rect.inset(by: -12))
        }
        .font(13)
        .foregroundStyle(.ink3)
        .padding(.horizontal, 32)
        .padding(.top, 8)
    }

    private static var folded: Set<String> {
        get { Set(Launch.defaults.stringArray(forKey: "foldedMailboxes") ?? []) }
        set { Launch.defaults.set(newValue.sorted(), forKey: "foldedMailboxes") }
    }
}

/// The colours a folder can have.
struct FolderColor: Identifiable {
    var css: String
    var name: LocalizedStringResource
    var id: String { css }

    static let all = [
        FolderColor(css: "#0088FF", name: "天空蓝"),
        FolderColor(css: "#16A34A", name: "草地绿"),
        FolderColor(css: "#F59E0B", name: "暖橙"),
        FolderColor(css: "#8E4EC6", name: "紫"),
        FolderColor(css: "#E5484D", name: "红"),
        FolderColor(css: "#0D9488", name: "湖水青"),
    ]
}

extension Account {
    /// Its server keeps folders that can be made, renamed and deleted.
    var canHaveFolders: Bool { provider != .demo && serverConfig.pop3 == nil }
}

extension Folder {
    /// The user made it, on a server that lets it be renamed and deleted.
    func isEditable(in account: Account?) -> Bool { !isSystem && account?.canHaveFolders == true }
}

/// What can be done with a folder. A label of the service itself can only be hidden and coloured.
struct FolderMenu: View {
    let folder: Folder
    let app: AppModel

    var body: some View {
        let account = app.account(folder.accountId)
        let isEditable = folder.isEditable(in: account)
        if isEditable { Button("重命名", systemImage: "pencil") { app.router.present(.folder(folder)) } }
        Menu("颜色", systemImage: "paintpalette") {
            ForEach(FolderColor.all) { color in
                Toggle(isOn: Binding { folder.color?.uppercased() == color.css } set: { _ in paint(color.css) }) {
                    Label { Text(color.name) } icon: { Image(uiImage: .dot(Color(css: color.css) ?? .brand)) }
                }
            }
        }
        if folder.isSystem {
            Button(folder.isHidden ? "在列表中显示" : "在列表中隐藏", systemImage: folder.isHidden ? "eye" : "eye.slash") { hide(!folder.isHidden) }
        }
        if isEditable {
            Divider()
            Button("删除文件夹", systemImage: "trash", role: .destructive) { askToDelete(isLabel: account?.capabilities.labels == true) }
        }
    }

    private func paint(_ color: String) {
        app.attempt {
            try await app.core.updateFolder(folder.id, color: color)
            await app.reload()
        }
    }

    private func hide(_ hidden: Bool) {
        app.attempt {
            try await app.core.setFolderHidden(folder.id, hidden)
            await app.reload()
            guard hidden else { return }
            app.toasts.show("已隐藏“\(folder.name)”", icon: "eye.slash") { hide(false) }
        }
    }

    private func askToDelete(isLabel: Bool) {
        let text: LocalizedStringResource = isLabel
            ? "这个标签会从 Gmail 的邮件上移除，邮件会保留。"
            : "删除会同步到邮箱服务器。里面的邮件可能会被永久删除，子文件夹也可能受影响。"
        app.toasts.ask(Question(
            title: "删除“\(folder.name)”？", text: text,
            confirm: isLabel ? "删除标签" : "删除文件夹", isDestructive: true
        ) {
            app.attempt {
                try await app.core.deleteFolder(folder.id)
                await app.reload()
                app.mailChanged()
            }
        })
    }
}
