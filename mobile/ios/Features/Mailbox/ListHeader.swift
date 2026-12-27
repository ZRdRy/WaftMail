import SwiftUI

/// The top of a list: its large title, the line that says what is on show, the categories, and a
/// word of warning when mail cannot come.
struct ListHeader: View {
    let page: ListPage
    let pull: PullToFetch
    @Environment(AppModel.self) private var app

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ListTitle(list: page.store.list)
                .font(34, .bold)
                .kerning(-0.2)
                .lineLimit(1)
                .minimumScaleFactor(0.6)
                .foregroundStyle(.ink)
                .accessibilityAddTraits(.isHeader)
                .frame(minHeight: 42)
                .padding(.top, 2)
                .padding(.horizontal, 20)
            ListStatusLine(page: page, pull: pull)
                .padding(.top, 3)
                .padding(.horizontal, 20)
            if page.role == .inbox { CategoryStrip(store: page.store) } else { Color.clear.frame(height: 12) }
            ListNotices(app: app, pull: pull)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            ScrollFinder {
                pull.attach(to: $0)
                page.place.follow($0)
            }
        }
    }
}

/// The name of a list: of the box, or of the user's folder.
struct ListTitle: View {
    let list: MailList
    @Environment(AppModel.self) private var app

    var body: some View {
        if let folder = app.folder(list.folderId) { Text(verbatim: folder.name) } else { Text(list.role.name) }
    }
}

// MARK: - The line under the title

/// "All mailboxes · 6 unread · just updated".
private struct ListStatusLine: View {
    let page: ListPage
    let pull: PullToFetch
    @Environment(AppModel.self) private var app
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric private var unit: CGFloat = 1

    var body: some View {
        let isInbox = page.role == .inbox
        // In large type one line has no room for all of it, and the name would be cut short.
        let isSplit = isInbox && typeSize >= .xxLarge
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 7) {
                if page.store.list.folderId == nil { MailboxMenu() } else { owner }
                separator
                what.layoutPriority(1)
                if !isSplit, isInbox && !page.isNarrow || pull.phase != .idle || pull.outcome != nil {
                    separator
                    state.layoutPriority(1)
                }
            }
            .frame(height: 22 * unit)
            if isSplit { state.frame(height: 22 * unit) }
        }
        .font(14.5)
        .foregroundStyle(.ink2)
        .lineLimit(1)
        .minimumScaleFactor(0.8)
    }

    private var separator: some View { Text(verbatim: "·").foregroundStyle(.ink3).accessibilityHidden(true) }

    private var state: some View {
        TimelineView(.everyMinute) { timeline in
            SyncState(app: app, pull: pull, now: timeline.date).text.monospacedDigit().foregroundStyle(.ink3)
        }
    }

    /// The one mailbox a label belongs to.
    private var owner: some View {
        Text(verbatim: app.account(page.store.folder?.accountId).map(app.name) ?? "").fontWeight(.medium).foregroundStyle(.ink)
    }

    @ViewBuilder private var what: some View {
        if page.store.filter == .all {
            Text(ListCount(app: app, list: page.store.list).text)
        } else {
            Menu { FilterChoices(store: page.store) } label: {
                Text(page.store.filter == .unread ? "仅看未读" : "仅看有附件").fontWeight(.semibold).foregroundStyle(.brandText)
            }
            .buttonStyle(.plain)
            .tint(.ink)
        }
    }
}

/// How much mail a list has, as its header says it.
struct ListCount {
    let app: AppModel
    let list: MailList

    var text: LocalizedStringResource {
        if list.role == .inbox {
            let unread = app.unread(in: app.scope)
            return unread > 0 ? "\(unread) 封未读" : "没有未读"
        }
        return "\(total) 封"
    }

    var total: Int { folders.reduce(0) { $0 + $1.totalCount } }

    var unread: Int { folders.reduce(0) { $0 + $1.unreadCount } }

    private var folders: [Folder] {
        if let folderId = list.folderId { return app.folders.filter { $0.id == folderId } }
        return app.folders.filter { $0.role == list.role.rawValue && (app.scope == nil || $0.accountId == app.scope) }
    }
}

/// The name of the mailbox on show; a tap offers the others.
struct MailboxMenu: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        Menu {
            Section {
                choice(nil, title: String(localized: "全部邮箱"), detail: nil)
                ForEach(app.accounts) { account in
                    choice(account.id, title: app.name(of: account), detail: app.isLockedOut(account) ? String(localized: "需要更新密码") : account.email)
                }
            }
            Section {
                Button("添加邮箱…", systemImage: "plus") { app.router.present(.addMailbox(.providers)) }
            }
        } label: {
            HStack(spacing: 3) {
                (app.account(app.scope).map { Text(verbatim: app.name(of: $0)) } ?? Text("全部邮箱"))
                    .fontWeight(.medium)
                    .foregroundStyle(.ink)
                    .truncationMode(.middle)
                Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold)).foregroundStyle(.ink2)
            }
            .contentShape(.rect.inset(by: -11))
        }
        .buttonStyle(.plain)
        .tint(.ink)
        .accessibilityLabel(Text("邮箱"))
        .accessibilityValue(app.account(app.scope).map { Text(verbatim: app.name(of: $0)) } ?? Text("全部邮箱"))
    }

    private func choice(_ id: String?, title: String, detail: String?) -> some View {
        Toggle(isOn: Binding { app.scope == id } set: { _ in
            Haptic.tick()
            app.scope = id
        }) {
            Text(verbatim: title)
            if let detail { Text(verbatim: detail) }
        }
    }
}

/// All mail, unread mail, mail with files.
struct FilterChoices: View {
    let store: MailListStore

    var body: some View {
        Picker("筛选", selection: Binding { store.filter } set: { store.show($0) }) {
            Text("全部").tag(MailListStore.Filter.all)
            Text(Words.unread).tag(MailListStore.Filter.unread)
            Text("有附件").tag(MailListStore.Filter.attachments)
        }
        .pickerStyle(.inline)
        .labelsHidden()
    }
}
