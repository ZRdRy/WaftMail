import SwiftUI

/// The bar at the bottom of the mailboxes page and of every list: searching and writing, with
/// room for one more button at the front, and above it a message put aside.
///
/// In a bar at the edge of a list, glass inside the label of a control takes the taps meant for it,
/// and in a `GlassEffectContainer` those of its neighbours too. So the glass lies around each
/// control, and there is no container.
struct BottomBar<Leading: View>: View {
    @ViewBuilder var leading: Leading
    @Environment(AppModel.self) private var app
    @Environment(\.barEdge) private var barEdge

    var body: some View {
        VStack(spacing: 10) {
            DockBar()
            // Else they are in `SideTools`.
            if barEdge == nil {
                HStack(spacing: 10) {
                    leading
                    searchPill
                    ComposeButton()
                }
            }
        }
        .padding(.horizontal, 20)
        .animation(Motion.thrown, value: app.router.docked.map(\.id))
    }

    private var searchPill: some View {
        Button { app.router.push(.search(query: "")) } label: {
            HStack(spacing: 9) {
                Image(systemName: "magnifyingglass").font(.system(size: 18, weight: .medium)).foregroundStyle(.ink)
                ViewThatFits(in: .horizontal) {
                    Text("搜索邮件")
                    Text("搜索")
                    Color.clear.frame(width: 1, height: 1)
                }
                .font(17)
                .foregroundStyle(.ink2)
                .lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 16)
            .frame(height: 48)
            .contentShape(.capsule)
        }
        .buttonStyle(.plain)
        .shortcut(.search)
        .glassEffect(.regular.interactive(), in: .capsule)
    }
}

/// The same buttons in the bar that an iPhone Duo has at the side.
struct SideTools<Leading: View>: ToolbarContent {
    @ViewBuilder var leading: Leading
    @Environment(AppModel.self) private var app

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .bottomBar) {
            leading
            Button("搜索邮件", systemImage: "magnifyingglass") { app.router.push(.search(query: "")) }.tint(.ink).shortcut(.search)
        }
        ToolbarSpacer(.fixed, placement: .bottomBar)
        ToolbarItem(placement: .bottomBar) {
            Button("写邮件", systemImage: "square.and.pencil") { app.router.compose(.new(from: app.scope)) }
                .buttonStyle(.glassProminent)
                .tint(.brand)
                .shortcut(.compose)
        }
        .staysInView()
    }
}

/// A round button of the bar: a tap acts, holding it down offers choices.
private struct HoldButton<Choices: View>: View {
    let label: LocalizedStringKey
    let icon: String
    var isProminent = false
    /// Shows that what it switches is on: the icon turns blue.
    var isOn = false
    let action: () -> Void
    @ViewBuilder var choices: Choices
    @Environment(\.barEdge) private var barEdge

    var body: some View {
        if barEdge == nil {
            round
        } else {
            // In the bar at the side the system gives it its shape.
            Menu { choices } label: { Label(label, systemImage: icon) } primaryAction: { action() }
                .menuOrder(.fixed)
                .tint(isOn ? .brand : .ink)
                .accessibilityAddTraits(isOn ? .isSelected : [])
        }
    }

    private var round: some View {
        Menu { choices } label: { Color.clear.frame(width: 48, height: 48).contentShape(.circle) } primaryAction: { action() }
            .buttonStyle(.plain)
            .menuOrder(.fixed)
            .tint(.ink)
            .accessibilityLabel(label)
            .accessibilityAddTraits(isOn ? .isSelected : [])
            .glassEffect(isProminent ? .regular.tint(.brand).interactive() : .regular.interactive(), in: .circle)
            // Not in the label: there the bar would give it a view of its own, which takes the taps.
            .overlay {
                Image(systemName: icon)
                    .font(.system(size: 20, weight: .medium))
                    .foregroundStyle(isProminent ? .white : isOn ? .brand : .ink)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
    }
}

/// Writes a new message; held down, it offers the drafts to go on with.
struct ComposeButton: View {
    @Environment(AppModel.self) private var app
    @State private var drafts: [Draft] = []

    private struct Draft: Identifiable {
        var thread: ThreadSummary
        var detail: RowDetail
        var id: String { thread.id }
    }

    var body: some View {
        HoldButton(label: "写邮件", icon: "square.and.pencil", isProminent: true, action: write) {
            Button("写新邮件", systemImage: "square.and.pencil", action: write)
            if !drafts.isEmpty {
                Section("继续写") {
                    ForEach(drafts) { draft in
                        Button { resume(draft) } label: {
                            Text(verbatim: draft.thread.title)
                            if let first = draft.detail.recipients.first { Text(plain: "给 \(first.displayName)") }
                            Image(systemName: "doc.text")
                        }
                    }
                }
            }
        }
        .background { Button("", action: write).shortcut(.compose).opacity(0).accessibilityHidden(true) }
        .task(id: app.mailRevision) { await loadDrafts() }
    }

    private func write() { app.router.compose(.new(from: app.scope)) }

    private func resume(_ draft: Draft) {
        guard let id = draft.detail.draftId else { return }
        app.router.compose(.draft(messageId: id))
    }

    /// The latest ones that can be written on.
    private func loadDrafts() async {
        let query = ThreadQuery(accountId: nil, folderRole: FolderRole.drafts.rawValue, limit: 5)
        guard let threads = try? await app.core.threads(query), !Task.isCancelled else { return }
        var found: [Draft] = []
        for thread in threads {
            guard let conversation = try? await app.core.thread(thread.id) else { continue }
            let detail = RowDetail(conversation)
            if detail.draftId != nil, detail.canDiscard { found.append(Draft(thread: thread, detail: detail)) }
        }
        if !Task.isCancelled { drafts = found }
    }
}

/// A message put aside while its writer looks something up, just above the bar.
private struct DockBar: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        let docked = app.router.docked
        if let latest = docked.last {
            HStack(spacing: 0) {
                if docked.count > 1 {
                    Menu {
                        ForEach(docked.reversed()) { message in
                            Button(action: message.resume) {
                                Text(verbatim: Self.title(message))
                                if !message.detail.isEmpty { Text(verbatim: message.detail) }
                                Image(systemName: "square.and.pencil")
                            }
                        }
                    } label: { summary(latest) }
                    .menuOrder(.fixed)
                    .tint(.ink)
                    Text(docked.count, format: .number)
                        .font(12.5, .semibold)
                        .foregroundStyle(.white)
                        .padding(.horizontal, 6)
                        .frame(minWidth: 21, minHeight: 21)
                        .background(.brand, in: .capsule)
                        .accessibilityHidden(true)
                } else {
                    Button(action: latest.resume) { summary(latest) }
                }
                Button(action: latest.close) {
                    Image(systemName: "xmark")
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(.ink2)
                        .frame(width: 44, height: 46)
                        .contentShape(.rect)
                }
                .accessibilityLabel("收起")
            }
            .buttonStyle(.plain)
            .frame(height: 46)
            .glassEffect(.regular.interactive(), in: .capsule)
            .transition(.move(edge: .bottom).combined(with: .opacity))
        }
    }

    private static func title(_ message: Router.Docked) -> String { message.title.isEmpty ? String(localized: "新邮件") : message.title }

    private func summary(_ message: Router.Docked) -> some View {
        HStack(spacing: 9) {
            Image(systemName: "square.and.pencil").font(.system(size: 16, weight: .medium)).foregroundStyle(.brand)
            Text(verbatim: Self.title(message)).font(15.5, .semibold).foregroundStyle(.ink).layoutPriority(1)
            Text(verbatim: message.detail).font(14).foregroundStyle(.ink2)
            Spacer(minLength: 0)
        }
        .lineLimit(1)
        .padding(.leading, 16)
        .padding(.trailing, 4)
        .frame(height: 46)
        .contentShape(.rect)
    }
}

/// Shows only unread mail; held down, it offers the other choices.
struct FilterButton: View {
    let store: MailListStore

    var body: some View {
        HoldButton(label: "仅看未读", icon: "line.3.horizontal.decrease", isOn: store.filter != .all) {
            Haptic.tick()
            store.show(store.filter == .all ? .unread : .all)
        } choices: {
            FilterChoices(store: store)
        }
    }
}

/// What can be done with the rows picked.
struct PickBar: View {
    let page: ListPage
    @Environment(AppModel.self) private var app

    var body: some View {
        let picked = page.store.threads(page.picked)
        HStack(spacing: 0) {
            if page.role == .drafts {
                item("舍弃", icon: "trash", color: .danger) { page.withPicked(page.discard) }
            } else {
                if picked.isEmpty ? page.role != .archive && page.role != .spam && page.role != .trash : picked.contains(where: page.canArchive) {
                    item("归档", icon: "archivebox") { page.withPicked(page.archive) }
                } else {
                    item("移回", icon: "tray") { page.withPicked(page.putBack) }
                }
                if ![.spam, .trash, .sent].contains(page.role) {
                    item("稍后", icon: "clock") { page.present { .snooze($0) } }
                }
                Menu { marks(picked) } label: { face("标记", icon: "tag", color: .ink) }.menuOrder(.fixed).tint(.ink)
                item("移动", icon: "folder") { page.present { .move($0) } }
                if page.role != .trash { item("删除", icon: "trash", color: .danger) { page.withPicked(page.trash) } }
            }
        }
        .buttonStyle(.pressable(1.08))
        .disabled(picked.isEmpty)
        .padding(.horizontal, 8)
        .frame(height: 60)
        .glassEffect(.regular, in: .capsule)
        .padding(.horizontal, 20)
    }

    @ViewBuilder private func marks(_ picked: [ThreadSummary]) -> some View {
        let anyUnread = picked.contains(where: \.isUnread), anyPlain = picked.contains { !$0.isStarred }
        Button(anyUnread ? "标为已读" : "标为未读", systemImage: anyUnread ? "envelope.open" : "envelope") {
            page.withPicked { app.mail.setRead($0, anyUnread) }
        }
        Button(anyPlain ? "加星标" : "取消星标", systemImage: anyPlain ? "star" : "star.slash") { page.withPicked { page.star($0, anyPlain) } }
        if picked.contains(where: page.canReport) {
            Button("移入垃圾邮件", systemImage: "exclamationmark.shield") { page.withPicked(page.spam) }
        }
    }

    private func item(_ title: LocalizedStringKey, icon: String, color: Color = .ink, action: @escaping () -> Void) -> some View {
        Button(action: action) { face(title, icon: icon, color: color) }
    }

    private func face(_ title: LocalizedStringKey, icon: String, color: Color) -> some View {
        VStack(spacing: 3) {
            Image(systemName: icon).font(.system(size: 19)).frame(height: 23)
            Text(title).font(11)
        }
        .foregroundStyle(color)
        .frame(maxWidth: .infinity, minHeight: 52)
        .contentShape(.rect)
        .opacity(page.picked.isEmpty ? 0.35 : 1)
        .animation(.easeOut(duration: 0.2), value: page.picked.isEmpty)
    }
}
